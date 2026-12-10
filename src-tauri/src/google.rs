//! Google Calendar through the Calendar API: a loopback OAuth sign-in with
//! PKCE, read-only access, and today's events from the chosen calendars.

use crate::calendar::{self, Event, EventKind};
use anyhow::{Context, Result, anyhow, bail};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{DateTime, Duration, Local, NaiveDate, TimeZone};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Instant;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

const AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const REVOKE_URL: &str = "https://oauth2.googleapis.com/revoke";
const API: &str = "https://www.googleapis.com/calendar/v3";
const SCOPE: &str = "https://www.googleapis.com/auth/calendar.readonly";
const SIGN_IN_TIMEOUT_SECS: u64 = 300;
const CACHE_SECS: u64 = 120;
/// Calendar entries that are not meetings.
const SKIPPED_TYPES: &[&str] = &["workingLocation", "outOfOffice", "birthday"];

/// Kept out of config.json so saving Settings never overwrites it.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub refresh_token: String,
    pub email: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CalendarInfo {
    pub id: String,
    pub name: String,
    pub primary: bool,
}

static ACCESS: Mutex<Option<(String, Instant, String)>> = Mutex::new(None);
type EventsCache = (Instant, Vec<String>, Vec<Event>);

static EVENTS: Mutex<Option<EventsCache>> = Mutex::new(None);

fn session_path(data_dir: &Path) -> PathBuf {
    data_dir.join("google.json")
}

pub fn session(data_dir: &Path) -> Option<Session> {
    let s: Session = serde_json::from_slice(&std::fs::read(session_path(data_dir)).ok()?).ok()?;
    (!s.refresh_token.is_empty()).then_some(s)
}

fn save_session(data_dir: &Path, s: &Session) -> Result<()> {
    let path = session_path(data_dir);
    std::fs::write(&path, serde_json::to_vec_pretty(s)?)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

fn random_token() -> String {
    format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}

fn pkce_challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

fn query_param(path: &str, key: &str) -> Option<String> {
    let query = path.split_once('?')?.1;
    query.split('&').find_map(|pair| {
        let (k, v) = pair.split_once('=')?;
        (k == key).then(|| urlencoding_decode(v))
    })
}

fn urlencoding_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < bytes.len() => {
                if let Ok(b) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                    out.push(b);
                    i += 2;
                } else {
                    out.push(b'%');
                }
            }
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Waits for Google's redirect to the loopback address and answers the browser.
async fn receive_code(listener: TcpListener, state: &str) -> Result<String> {
    loop {
        let (mut stream, _) = listener.accept().await?;
        let mut buf = vec![0u8; 8192];
        let n = stream.read(&mut buf).await?;
        let request = String::from_utf8_lossy(&buf[..n]);
        let path = request
            .split_whitespace()
            .nth(1)
            .unwrap_or_default()
            .to_string();
        if !path.contains("code=") && !path.contains("error=") {
            let _ = stream
                .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n")
                .await;
            continue;
        }
        let ok = query_param(&path, "state").as_deref() == Some(state)
            && query_param(&path, "code").is_some();
        let body = if ok {
            "<h2>Sentinel is connected to Google Calendar.</h2><p>You can close this tab.</p>"
        } else {
            "<h2>Google sign-in did not complete.</h2><p>Go back to Sentinel and try again.</p>"
        };
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = stream.write_all(response.as_bytes()).await;
        if let Some(err) = query_param(&path, "error") {
            bail!("Google sign-in failed: {err}");
        }
        if !ok {
            bail!("Google sign-in returned an unexpected answer");
        }
        return Ok(query_param(&path, "code").unwrap_or_default());
    }
}

/// Runs the sign-in: opens Google in the browser via `open`, waits for the
/// redirect, and stores the refresh token. Returns the signed-in address.
pub async fn connect(
    http: &reqwest::Client,
    data_dir: &Path,
    client_id: &str,
    client_secret: &str,
    open: impl FnOnce(&str) -> Result<()>,
) -> Result<String> {
    if client_id.trim().is_empty() {
        bail!("Add the OAuth client ID first");
    }
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let redirect = format!("http://127.0.0.1:{}", listener.local_addr()?.port());
    let verifier = random_token();
    let state = random_token();
    let url = reqwest::Url::parse_with_params(
        AUTH_URL,
        &[
            ("client_id", client_id.trim()),
            ("redirect_uri", redirect.as_str()),
            ("response_type", "code"),
            ("scope", SCOPE),
            ("access_type", "offline"),
            ("prompt", "consent"),
            ("code_challenge", pkce_challenge(&verifier).as_str()),
            ("code_challenge_method", "S256"),
            ("state", state.as_str()),
        ],
    )?;
    open(url.as_str())?;
    let code = tokio::time::timeout(
        std::time::Duration::from_secs(SIGN_IN_TIMEOUT_SECS),
        receive_code(listener, &state),
    )
    .await
    .map_err(|_| anyhow!("Google sign-in timed out"))??;
    let token: Value = http
        .post(TOKEN_URL)
        .form(&[
            ("client_id", client_id.trim()),
            ("client_secret", client_secret.trim()),
            ("code", code.as_str()),
            ("code_verifier", verifier.as_str()),
            ("grant_type", "authorization_code"),
            ("redirect_uri", redirect.as_str()),
        ])
        .send()
        .await?
        .json()
        .await?;
    let refresh_token = token["refresh_token"]
        .as_str()
        .ok_or_else(|| {
            anyhow!(
                "Google returned no refresh token: {}",
                token["error_description"]
                    .as_str()
                    .unwrap_or("unknown error")
            )
        })?
        .to_string();
    let access = token["access_token"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    let primary: Value = http
        .get(format!("{API}/calendars/primary"))
        .bearer_auth(&access)
        .send()
        .await?
        .json()
        .await?;
    let email = primary["id"].as_str().unwrap_or_default().to_string();
    save_session(
        data_dir,
        &Session {
            refresh_token,
            email: email.clone(),
        },
    )?;
    *ACCESS.lock().unwrap() = None;
    *EVENTS.lock().unwrap() = None;
    Ok(email)
}

pub async fn disconnect(http: &reqwest::Client, data_dir: &Path) -> Result<()> {
    if let Some(s) = session(data_dir) {
        let _ = http
            .post(REVOKE_URL)
            .form(&[("token", s.refresh_token.as_str())])
            .send()
            .await;
    }
    let _ = std::fs::remove_file(session_path(data_dir));
    *ACCESS.lock().unwrap() = None;
    *EVENTS.lock().unwrap() = None;
    Ok(())
}

async fn access_token(
    http: &reqwest::Client,
    s: &Session,
    client_id: &str,
    client_secret: &str,
) -> Result<String> {
    if let Some((token, expires, owner)) = ACCESS.lock().unwrap().as_ref()
        && owner == &s.refresh_token
        && Instant::now() < *expires
    {
        return Ok(token.clone());
    }
    let res: Value = http
        .post(TOKEN_URL)
        .form(&[
            ("client_id", client_id.trim()),
            ("client_secret", client_secret.trim()),
            ("refresh_token", s.refresh_token.as_str()),
            ("grant_type", "refresh_token"),
        ])
        .send()
        .await?
        .json()
        .await?;
    let token = res["access_token"]
        .as_str()
        .ok_or_else(|| {
            anyhow!(
                "Google access expired; connect again in Settings ({})",
                res["error"].as_str().unwrap_or("no token")
            )
        })?
        .to_string();
    let ttl = res["expires_in"]
        .as_u64()
        .unwrap_or(3600)
        .saturating_sub(60);
    *ACCESS.lock().unwrap() = Some((
        token.clone(),
        Instant::now() + std::time::Duration::from_secs(ttl),
        s.refresh_token.clone(),
    ));
    Ok(token)
}

pub async fn calendars(
    http: &reqwest::Client,
    s: &Session,
    client_id: &str,
    client_secret: &str,
) -> Result<Vec<CalendarInfo>> {
    let token = access_token(http, s, client_id, client_secret).await?;
    let res: Value = http
        .get(format!("{API}/users/me/calendarList"))
        .query(&[("minAccessRole", "reader")])
        .bearer_auth(token)
        .send()
        .await?
        .error_for_status()
        .context("listing calendars")?
        .json()
        .await?;
    Ok(res["items"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|c| CalendarInfo {
            id: c["id"].as_str().unwrap_or_default().into(),
            name: c["summaryOverride"]
                .as_str()
                .or(c["summary"].as_str())
                .unwrap_or_default()
                .into(),
            primary: c["primary"].as_bool().unwrap_or(false),
        })
        .collect())
}

fn parse_when(v: &Value) -> Option<(DateTime<Local>, bool)> {
    if let Some(dt) = v["dateTime"].as_str() {
        return Some((
            DateTime::parse_from_rfc3339(dt).ok()?.with_timezone(&Local),
            false,
        ));
    }
    let d = NaiveDate::parse_from_str(v["date"].as_str()?, "%Y-%m-%d").ok()?;
    Some((
        Local
            .from_local_datetime(&d.and_hms_opt(0, 0, 0)?)
            .earliest()?,
        true,
    ))
}

/// One API event as a dashboard event; None for cancelled, declined or non-meeting entries.
fn to_event(e: &Value) -> Option<Event> {
    if e["status"].as_str() == Some("cancelled")
        || SKIPPED_TYPES.contains(&e["eventType"].as_str().unwrap_or("default"))
    {
        return None;
    }
    let declined = e["attendees"].as_array().into_iter().flatten().any(|a| {
        a["self"].as_bool() == Some(true) && a["responseStatus"].as_str() == Some("declined")
    });
    if declined {
        return None;
    }
    let (start, all_day) = parse_when(&e["start"])?;
    let end = parse_when(&e["end"])
        .map(|(t, _)| t)
        .unwrap_or(start + Duration::hours(1));
    let link = e["hangoutLink"].as_str().map(String::from).or_else(|| {
        e["conferenceData"]["entryPoints"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|p| p["entryPointType"].as_str() == Some("video"))
            .and_then(|p| p["uri"].as_str())
            .map(String::from)
    });
    let link = link.or_else(|| {
        calendar::meeting_link(&[
            e["location"].as_str().unwrap_or_default(),
            e["description"].as_str().unwrap_or_default(),
        ])
    });
    let kind = if e["eventType"].as_str() == Some("focusTime") {
        EventKind::Focus
    } else {
        EventKind::infer(
            e["visibility"].as_str() == Some("private"),
            e["transparency"].as_str() == Some("transparent"),
            all_day,
            e["attendees"].as_array().map_or(0, Vec::len),
            link.is_some(),
        )
    };
    Some(Event {
        kind,
        title: e["summary"].as_str().unwrap_or("(no title)").to_string(),
        start: start.to_rfc3339(),
        end: end.to_rfc3339(),
        all_day,
        location: e["location"]
            .as_str()
            .filter(|l| !l.trim().is_empty())
            .map(String::from),
        link,
        calendar: String::new(),
    })
}

/// Today's events across `calendar_ids` (the primary calendar when empty).
pub async fn today(
    http: &reqwest::Client,
    s: &Session,
    client_id: &str,
    client_secret: &str,
    calendar_ids: &[String],
) -> Result<calendar::Today> {
    let ids: Vec<String> = if calendar_ids.is_empty() {
        vec!["primary".into()]
    } else {
        calendar_ids.to_vec()
    };
    if let Some((at, cached_ids, events)) = EVENTS.lock().unwrap().as_ref()
        && cached_ids == &ids
        && at.elapsed().as_secs() < CACHE_SECS
    {
        return Ok(calendar::Today {
            events: events.clone(),
            errors: Vec::new(),
        });
    }
    let token = access_token(http, s, client_id, client_secret).await?;
    let now = Local::now();
    let from = Local
        .from_local_datetime(&now.date_naive().and_hms_opt(0, 0, 0).unwrap())
        .earliest()
        .unwrap_or(now);
    let to = from + Duration::days(1);
    let mut out = calendar::Today::default();
    for id in &ids {
        match calendar_events(http, &token, id, from, to).await {
            Ok(events) => calendar::merge(&mut out.events, events),
            Err(e) => out.errors.push(format!("{e:#}")),
        }
    }
    calendar::sort(&mut out.events);
    if out.errors.is_empty() {
        *EVENTS.lock().unwrap() = Some((Instant::now(), ids, out.events.clone()));
    }
    Ok(out)
}

async fn calendar_events(
    http: &reqwest::Client,
    token: &str,
    id: &str,
    from: DateTime<Local>,
    to: DateTime<Local>,
) -> Result<Vec<Event>> {
    let res: Value = http
        .get(format!("{API}/calendars/{}/events", urlencode(id)))
        .query(&[
            ("timeMin", from.to_rfc3339()),
            ("timeMax", to.to_rfc3339()),
            ("singleEvents", "true".into()),
            ("orderBy", "startTime".into()),
            ("maxResults", "100".into()),
        ])
        .bearer_auth(token)
        .send()
        .await?
        .error_for_status()
        .with_context(|| format!("reading calendar {id}"))?
        .json()
        .await?;
    let name = res["summary"].as_str().unwrap_or_default();
    Ok(res["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(to_event)
        .map(|e| Event {
            calendar: name.to_string(),
            ..e
        })
        .collect())
}

fn urlencode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn pkce_matches_rfc_7636_example() {
        assert_eq!(
            pkce_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn reads_the_redirect() {
        let path = "/?state=abc&code=4%2F0Ab_x&scope=x";
        assert_eq!(query_param(path, "code").as_deref(), Some("4/0Ab_x"));
        assert_eq!(query_param(path, "state").as_deref(), Some("abc"));
        assert_eq!(query_param(path, "error"), None);
    }

    #[test]
    fn maps_events_and_skips_declined_cancelled_and_non_meetings() {
        let meet = json!({ "summary": "Standup", "start": { "dateTime": "2026-12-09T09:00:00+01:00" }, "end": { "dateTime": "2026-12-09T09:15:00+01:00" },
            "hangoutLink": "https://meet.google.com/abc-defg-hij", "attendees": [{ "self": true, "responseStatus": "accepted" }] });
        let e = to_event(&meet).unwrap();
        assert_eq!(
            e.link.as_deref(),
            Some("https://meet.google.com/abc-defg-hij")
        );
        assert!(!e.all_day);
        assert_eq!(e.kind, EventKind::Meeting);
        let focus =
            json!({ "eventType": "focusTime", "start": { "dateTime": "2026-12-09T10:00:00Z" } });
        assert_eq!(to_event(&focus).unwrap().kind, EventKind::Focus);
        let declined = json!({ "summary": "x", "start": { "dateTime": "2026-12-09T10:00:00Z" }, "attendees": [{ "self": true, "responseStatus": "declined" }] });
        assert!(to_event(&declined).is_none());
        assert!(
            to_event(&json!({ "status": "cancelled", "start": { "date": "2026-12-09" } }))
                .is_none()
        );
        assert!(
            to_event(&json!({ "eventType": "workingLocation", "start": { "date": "2026-12-09" } }))
                .is_none()
        );
        let zoom = json!({ "summary": "Call", "start": { "date": "2026-12-09" }, "end": { "date": "2026-12-10" },
            "conferenceData": { "entryPoints": [{ "entryPointType": "phone", "uri": "tel:1" }, { "entryPointType": "video", "uri": "https://zoom.us/j/1" }] } });
        let z = to_event(&zoom).unwrap();
        assert!(z.all_day);
        assert_eq!(z.link.as_deref(), Some("https://zoom.us/j/1"));
        let noted = json!({ "summary": "Sync", "start": { "dateTime": "2026-12-09T18:00:00Z" },
            "description": "Join: https://teams.microsoft.com/l/1" });
        let n = to_event(&noted).unwrap();
        assert_eq!(n.link.as_deref(), Some("https://teams.microsoft.com/l/1"));
        assert_eq!(n.kind, EventKind::Meeting);
    }
}
