use super::{NewItem, Rejected, TestResult};
use crate::config::{Input, SlackConfig};
use crate::db::InboxItem;
use crate::state::Shared;
use anyhow::{Result, anyhow, bail};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

/// Slack user and channel names rarely change; cache them across polls.
fn names() -> &'static Mutex<HashMap<String, String>> {
    static NAMES: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    NAMES.get_or_init(Default::default)
}

struct Slack {
    http: reqwest::Client,
    token: String,
}

struct Auth {
    user_id: String,
    team_url: String,
    user: String,
    team: String,
}

impl Slack {
    fn new(token: &str) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .build()
            .expect("http client");
        Self {
            http,
            token: token.trim().to_string(),
        }
    }

    async fn call(&self, method: &str, params: &[(&str, &str)]) -> Result<Value> {
        let res = self
            .http
            .get(format!("https://slack.com/api/{method}"))
            .bearer_auth(&self.token)
            .query(params)
            .send()
            .await?;
        if res.status().as_u16() == 429 {
            bail!("Slack rate limit hit on {method}");
        }
        let v: Value = res.json().await?;
        if v["ok"].as_bool() != Some(true) {
            let err = v["error"].as_str().unwrap_or("unknown error");
            let needed = v["needed"]
                .as_str()
                .map(|n| format!(" (needs scope {n})"))
                .unwrap_or_default();
            let rejected = match err {
                "invalid_auth" | "not_authed" | "token_revoked" | "token_expired"
                | "account_inactive" => Some(
                    "Slack rejected the token: paste a new one from the app's OAuth & Permissions page",
                ),
                "missing_scope" => Some(
                    "add the scope under OAuth & Permissions, reinstall the app and paste the new token",
                ),
                _ => None,
            };
            if let Some(hint) = rejected {
                return Err(Rejected(format!("Slack {method}: {err}{needed}: {hint}")).into());
            }
            bail!("Slack {method}: {err}{needed}");
        }
        Ok(v)
    }

    async fn auth(&self) -> Result<Auth> {
        let v = self.call("auth.test", &[]).await?;
        Ok(Auth {
            user_id: v["user_id"].as_str().unwrap_or_default().into(),
            team_url: v["url"]
                .as_str()
                .unwrap_or_default()
                .trim_end_matches('/')
                .into(),
            user: v["user"].as_str().unwrap_or_default().into(),
            team: v["team"].as_str().unwrap_or_default().into(),
        })
    }

    async fn user_name(&self, id: &str) -> String {
        let cached = names().lock().unwrap().get(id).cloned();
        if let Some(n) = cached {
            return n;
        }
        let name = self
            .call("users.info", &[("user", id)])
            .await
            .ok()
            .and_then(|v| {
                let p = &v["user"]["profile"];
                [&p["display_name"], &p["real_name"], &v["user"]["name"]]
                    .iter()
                    .find_map(|x| x.as_str().filter(|s| !s.is_empty()).map(String::from))
            })
            .unwrap_or_else(|| id.to_string());
        names().lock().unwrap().insert(id.to_string(), name.clone());
        name
    }

    /// Accepts a channel id (C…/G…) or a name with or without `#`.
    async fn resolve_channel(&self, channel: &str) -> Result<(String, String)> {
        let channel = channel.trim();
        let looks_like_id = channel.len() >= 9
            && channel.starts_with(['C', 'G'])
            && channel
                .chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit());
        let key = format!("#{}", channel.trim_start_matches('#'));
        if looks_like_id {
            let cached = names().lock().unwrap().get(channel).cloned();
            let name = match cached {
                Some(n) => n,
                None => {
                    let v = self
                        .call("conversations.info", &[("channel", channel)])
                        .await?;
                    let n = format!("#{}", v["channel"]["name"].as_str().unwrap_or(channel));
                    names()
                        .lock()
                        .unwrap()
                        .insert(channel.to_string(), n.clone());
                    n
                }
            };
            return Ok((channel.to_string(), name));
        }
        let cached = names().lock().unwrap().get(&key).cloned();
        if let Some(id) = cached {
            return Ok((id, key));
        }
        let mut cursor = String::new();
        loop {
            let v = self
                .call(
                    "conversations.list",
                    &[
                        ("types", "public_channel,private_channel"),
                        ("limit", "1000"),
                        ("exclude_archived", "true"),
                        ("cursor", &cursor),
                    ],
                )
                .await?;
            for c in v["channels"].as_array().into_iter().flatten() {
                let (Some(id), Some(name)) = (c["id"].as_str(), c["name"].as_str()) else {
                    continue;
                };
                names()
                    .lock()
                    .unwrap()
                    .insert(format!("#{name}"), id.to_string());
                names()
                    .lock()
                    .unwrap()
                    .insert(id.to_string(), format!("#{name}"));
            }
            let found = names().lock().unwrap().get(&key).cloned();
            if let Some(id) = found {
                return Ok((id, key));
            }
            cursor = v
                .pointer("/response_metadata/next_cursor")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            if cursor.is_empty() {
                return Err(anyhow!(
                    "Slack channel {key} not found or not visible to this token"
                ));
            }
        }
    }

    /// Turns `<@U123>` into `@name` and `<url|label>` into `label`.
    async fn readable(&self, text: &str) -> String {
        let mut out = String::new();
        let mut rest = text;
        while let Some(start) = rest.find('<') {
            out.push_str(&rest[..start]);
            let Some(end) = rest[start..].find('>') else {
                break;
            };
            let inner = &rest[start + 1..start + end];
            if let Some(id) = inner.strip_prefix('@') {
                out.push('@');
                out.push_str(&self.user_name(id.split('|').next().unwrap_or(id)).await);
            } else if let Some((_, label)) = inner.split_once('|') {
                out.push_str(label);
            } else if let Some(chan) = inner.strip_prefix('#') {
                out.push('#');
                out.push_str(chan);
            } else {
                out.push_str(inner);
            }
            rest = &rest[start + end + 1..];
        }
        out.push_str(rest);
        out
    }
}

fn ts_to_rfc3339(ts: &str) -> String {
    let secs = ts
        .split('.')
        .next()
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(0);
    chrono::DateTime::from_timestamp(secs, 0)
        .unwrap_or_else(chrono::Utc::now)
        .to_rfc3339()
}

fn permalink(team_url: &str, channel: &str, ts: &str) -> String {
    format!("{team_url}/archives/{channel}/p{}", ts.replace('.', ""))
}

async fn collect(
    state: Option<&Shared>,
    input: &Input,
    cfg: &SlackConfig,
) -> Result<Vec<InboxItem>> {
    let slack = Slack::new(&cfg.token);
    let auth = slack.auth().await?;
    let mut items = Vec::new();

    if cfg.mentions {
        let query = format!("<@{}>", auth.user_id);
        let v = slack
            .call(
                "search.messages",
                &[
                    ("query", &query),
                    ("sort", "timestamp"),
                    ("sort_dir", "desc"),
                    ("count", "20"),
                ],
            )
            .await?;
        for m in v
            .pointer("/messages/matches")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let (Some(ts), Some(chan)) = (m["ts"].as_str(), m["channel"]["id"].as_str()) else {
                continue;
            };
            if m["user"].as_str() == Some(auth.user_id.as_str()) {
                continue;
            }
            let author = match m["user"].as_str() {
                Some(u) => slack.user_name(u).await,
                None => m["username"].as_str().unwrap_or("unknown").to_string(),
            };
            let channel_name = m["channel"]["name"].as_str().map(|n| {
                if m["channel"]["is_im"].as_bool() == Some(true) {
                    "DM".to_string()
                } else {
                    format!("#{n}")
                }
            });
            items.push(
                NewItem {
                    external_id: format!("{chan}:{ts}"),
                    channel: channel_name,
                    title: Some("Mention".into()),
                    body: slack.readable(m["text"].as_str().unwrap_or_default()).await,
                    url: m["permalink"]
                        .as_str()
                        .map(String::from)
                        .or_else(|| Some(permalink(&auth.team_url, chan, ts))),
                    author: Some(author),
                    created_at: ts_to_rfc3339(ts),
                    revision: None,
                    source_state: None,
                    source_done: None,
                }
                .into_item(input),
            );
        }
    }

    for channel in cfg.channels.iter().filter(|c| !c.trim().is_empty()) {
        let (id, name) = slack.resolve_channel(channel).await?;
        let key = format!("slack:{}:{id}", input.id);
        let oldest = match state {
            Some(st) => st.db.kv_get(&key)?,
            None => None,
        }
        .unwrap_or_else(|| (chrono::Utc::now().timestamp() - 86_400).to_string());
        let v = slack
            .call(
                "conversations.history",
                &[("channel", &id), ("oldest", &oldest), ("limit", "50")],
            )
            .await?;
        let mut newest = oldest.clone();
        for m in v["messages"].as_array().into_iter().flatten() {
            let Some(ts) = m["ts"].as_str() else { continue };
            if ts.parse::<f64>().unwrap_or(0.0) > newest.parse::<f64>().unwrap_or(0.0) {
                newest = ts.to_string();
            }
            if m["subtype"]
                .as_str()
                .is_some_and(|s| s != "thread_broadcast" && s != "bot_message")
            {
                continue;
            }
            let author = match m["user"].as_str() {
                Some(u) => slack.user_name(u).await,
                None => m["username"]
                    .as_str()
                    .or(m["bot_profile"]["name"].as_str())
                    .unwrap_or("bot")
                    .to_string(),
            };
            items.push(
                NewItem {
                    external_id: format!("{id}:{ts}"),
                    channel: Some(name.clone()),
                    title: None,
                    body: slack.readable(m["text"].as_str().unwrap_or_default()).await,
                    url: Some(permalink(&auth.team_url, &id, ts)),
                    author: Some(author),
                    created_at: ts_to_rfc3339(ts),
                    revision: None,
                    source_state: None,
                    source_done: None,
                }
                .into_item(input),
            );
        }
        if let Some(st) = state {
            st.db.kv_set(&key, &newest)?;
        }
    }
    Ok(items)
}

pub async fn fetch(state: &Shared, input: &Input, cfg: &SlackConfig) -> Result<Vec<InboxItem>> {
    collect(Some(state), input, cfg).await
}

pub async fn test(input: &Input, cfg: &SlackConfig) -> Result<TestResult> {
    let auth = Slack::new(&cfg.token).auth().await?;
    let mut items = collect(None, input, cfg).await?;
    items.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    Ok(TestResult {
        message: format!(
            "Signed in as {} on {}; {} messages found",
            auth.user,
            auth.team,
            items.len()
        ),
        items: items.into_iter().take(5).collect(),
    })
}
