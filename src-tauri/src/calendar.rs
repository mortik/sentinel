//! Today's events from iCal feeds (a calendar's secret iCal address).

use crate::config::CalendarFeed;
use anyhow::{Context, Result};
use chrono::{DateTime, Duration, Local, NaiveDate, NaiveDateTime, TimeZone, Utc};
use rrule::{RRuleSet, Tz};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::Instant;

const CACHE_SECS: u64 = 300;
const MAX_OCCURRENCES: u16 = 50;
const MEETING_HOSTS: &[&str] = &[
    "meet.google.com",
    "zoom.us",
    "teams.microsoft.com",
    "teams.live.com",
    "webex.com",
    "whereby.com",
    "meet.jit.si",
    "meet.goto.com",
    "chime.aws",
];

#[derive(Debug, Clone, Copy, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum EventKind {
    Event,
    Meeting,
    Task,
    Focus,
}

impl EventKind {
    /// Neither iCal nor the Calendar API marks Google Tasks; they show up as
    /// private, free, timed entries without guests.
    pub fn infer(private: bool, free: bool, all_day: bool, guests: usize, call: bool) -> Self {
        if guests > 1 || call {
            Self::Meeting
        } else if private && free && !all_day && guests == 0 {
            Self::Task
        } else {
            Self::Event
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub title: String,
    pub kind: EventKind,
    pub start: String,
    pub end: String,
    pub all_day: bool,
    pub location: Option<String>,
    /// A video-call link found in the event.
    pub link: Option<String>,
    /// Name of the calendar the event is from.
    pub calendar: String,
}

/// Events of every calendar, with a message for each one that could not be read.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Today {
    pub events: Vec<Event>,
    pub errors: Vec<String>,
}

/// Adds `new` to `events`, once per event that is in several calendars.
pub fn merge(events: &mut Vec<Event>, new: Vec<Event>) {
    for e in new {
        match events
            .iter_mut()
            .find(|x| x.title == e.title && x.start == e.start && x.end == e.end)
        {
            Some(x) => {
                if x.link.is_none() {
                    x.link = e.link;
                }
            }
            None => events.push(e),
        }
    }
}

pub fn sort(events: &mut [Event]) {
    events.sort_by(|a, b| (!a.all_day, &a.start).cmp(&(!b.all_day, &b.start)));
}

static CACHE: Mutex<Option<HashMap<String, (Instant, String)>>> = Mutex::new(None);

pub async fn today(http: &reqwest::Client, feed: &CalendarFeed) -> Result<Vec<Event>> {
    let body = fetch(http, feed.url.trim()).await?;
    let now = Local::now();
    let day_start = Local
        .from_local_datetime(&now.date_naive().and_hms_opt(0, 0, 0).unwrap())
        .earliest()
        .unwrap_or(now);
    let mut events = events_between(&body, day_start, day_start + Duration::days(1));
    if !feed.name.trim().is_empty() {
        for e in &mut events {
            e.calendar = feed.name.trim().to_string();
        }
    }
    Ok(events)
}

async fn fetch(http: &reqwest::Client, url: &str) -> Result<String> {
    if let Some((at, body)) = CACHE.lock().unwrap().as_ref().and_then(|c| c.get(url))
        && at.elapsed().as_secs() < CACHE_SECS
    {
        return Ok(body.clone());
    }
    let fetch_url = url
        .strip_prefix("webcal://")
        .map(|r| format!("https://{r}"))
        .unwrap_or_else(|| url.to_string());
    // The address is a secret, so errors must not repeat it.
    let body = async {
        http.get(&fetch_url)
            .timeout(std::time::Duration::from_secs(20))
            .send()
            .await?
            .error_for_status()?
            .text()
            .await
    }
    .await
    .map_err(reqwest::Error::without_url)
    .context("fetching the calendar")?;
    CACHE
        .lock()
        .unwrap()
        .get_or_insert_default()
        .insert(url.to_string(), (Instant::now(), body.clone()));
    Ok(body)
}

#[derive(Default)]
struct Prop {
    params: HashMap<String, String>,
    value: String,
    raw: String,
}

fn unfold(ics: &str) -> String {
    ics.replace("\r\n", "\n")
        .replace("\n ", "")
        .replace("\n\t", "")
}

fn parse_line(line: &str) -> Option<(String, Prop)> {
    let (head, value) = line.split_once(':')?;
    let mut parts = head.split(';');
    let name = parts.next()?.to_ascii_uppercase();
    let params = parts
        .filter_map(|p| p.split_once('='))
        .map(|(k, v)| (k.to_ascii_uppercase(), v.trim_matches('"').to_string()))
        .collect();
    Some((
        name,
        Prop {
            params,
            value: value.to_string(),
            raw: line.to_string(),
        },
    ))
}

fn unescape(s: &str) -> String {
    s.replace(r"\n", "\n")
        .replace(r"\N", "\n")
        .replace(r"\,", ",")
        .replace(r"\;", ";")
        .replace(r"\\", "\\")
}

/// A DTSTART/DTEND-style value as an instant; floating times and unknown zones count as local.
fn parse_time(p: &Prop) -> Option<(DateTime<Local>, bool)> {
    let v = p.value.trim();
    if p.params.get("VALUE").is_some_and(|x| x == "DATE") || v.len() == 8 {
        let d = NaiveDate::parse_from_str(v, "%Y%m%d").ok()?;
        return Some((
            Local
                .from_local_datetime(&d.and_hms_opt(0, 0, 0)?)
                .earliest()?,
            true,
        ));
    }
    if let Some(utc) = v.strip_suffix('Z') {
        let n = NaiveDateTime::parse_from_str(utc, "%Y%m%dT%H%M%S").ok()?;
        return Some((Utc.from_utc_datetime(&n).with_timezone(&Local), false));
    }
    let n = NaiveDateTime::parse_from_str(v, "%Y%m%dT%H%M%S").ok()?;
    let zoned = p
        .params
        .get("TZID")
        .and_then(|z| z.parse::<chrono_tz::Tz>().ok())
        .and_then(|tz| tz.from_local_datetime(&n).earliest())
        .map(|d| d.with_timezone(&Local));
    Some((
        zoned.or_else(|| Local.from_local_datetime(&n).earliest())?,
        false,
    ))
}

/// `PT1H30M`, `P1D`: enough of ISO 8601 for event durations.
fn parse_duration(s: &str) -> Option<Duration> {
    let s = s.trim().trim_start_matches('+');
    let rest = s.strip_prefix('P')?;
    let (date, time) = rest.split_once('T').unwrap_or((rest, ""));
    let mut total = Duration::zero();
    let mut num = String::new();
    for (part, is_time) in [(date, false), (time, true)] {
        for c in part.chars() {
            if c.is_ascii_digit() {
                num.push(c);
                continue;
            }
            let n: i64 = num.parse().ok()?;
            num.clear();
            total += match (c, is_time) {
                ('W', false) => Duration::weeks(n),
                ('D', false) => Duration::days(n),
                ('H', true) => Duration::hours(n),
                ('M', true) => Duration::minutes(n),
                ('S', true) => Duration::seconds(n),
                _ => return None,
            };
        }
    }
    Some(total)
}

fn urls(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| {
        c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\'' | '(' | ')' | '[' | ']')
    })
    .filter_map(|w| {
        w.find("https://")
            .or_else(|| w.find("http://"))
            .map(|i| &w[i..])
    })
    .map(|u| u.trim_end_matches(['.', ',', ';']))
}

fn on_host(url: &str, hosts: &[&str]) -> bool {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let host = rest.split(['/', '?', '#', ':']).next().unwrap_or_default();
    hosts.iter().any(|h| {
        host.strip_suffix(h)
            .is_some_and(|sub| sub.is_empty() || sub.ends_with('.'))
    })
}

pub fn meeting_link(texts: &[&str]) -> Option<String> {
    texts
        .iter()
        .flat_map(|t| urls(t))
        .find(|u| on_host(u, MEETING_HOSTS))
        .map(|u| u.replace("&amp;", "&"))
}

/// Occurrences of `dtstart`'s recurrence starting in `[from, to)`, using the
/// event's own DTSTART/RRULE/EXDATE lines. A zone rrule does not know is
/// retried as local time.
fn occurrences(
    lines: &[&Prop],
    from: DateTime<Local>,
    to: DateTime<Local>,
) -> Vec<DateTime<Local>> {
    let expand = |text: String| -> Option<Vec<DateTime<Local>>> {
        let set: RRuleSet = text.parse().ok()?;
        let tz = Tz::LOCAL;
        let r = set
            .after(from.with_timezone(&tz))
            .before(to.with_timezone(&tz))
            .all(MAX_OCCURRENCES);
        Some(
            r.dates
                .into_iter()
                .map(|d| d.with_timezone(&Local))
                .collect(),
        )
    };
    let text = lines
        .iter()
        .map(|p| p.raw.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    expand(text)
        .or_else(|| {
            let floating = lines
                .iter()
                .map(|p| match p.raw.split_once(':') {
                    Some((head, v))
                        if head.starts_with("DTSTART") || head.starts_with("EXDATE") =>
                    {
                        let name = head.split(';').next().unwrap_or(head);
                        let value = if head.contains("VALUE=DATE") && !head.contains("DATE-TIME") {
                            format!(";VALUE=DATE:{v}")
                        } else {
                            format!(":{v}")
                        };
                        format!("{name}{value}")
                    }
                    _ => p.raw.clone(),
                })
                .collect::<Vec<_>>()
                .join("\n");
            expand(floating)
        })
        .unwrap_or_default()
}

pub fn events_between(ics: &str, from: DateTime<Local>, to: DateTime<Local>) -> Vec<Event> {
    let text = unfold(ics);
    let calendar = text
        .lines()
        .filter_map(parse_line)
        .find(|(n, _)| n == "X-WR-CALNAME")
        .map(|(_, p)| unescape(p.value.trim()))
        .unwrap_or_default();
    let mut vevents: Vec<Vec<(String, Prop)>> = Vec::new();
    let mut current: Option<Vec<(String, Prop)>> = None;
    let mut depth = 0;
    for line in text.lines() {
        match line.trim_end() {
            "BEGIN:VEVENT" => current = Some(Vec::new()),
            "END:VEVENT" => vevents.extend(current.take()),
            "BEGIN:VALARM" => depth += 1,
            "END:VALARM" => depth -= 1,
            l if depth == 0 => {
                if let (Some(ev), Some(p)) = (current.as_mut(), parse_line(l)) {
                    ev.push(p);
                }
            }
            _ => {}
        }
    }
    // Moved or edited single occurrences replace the generated ones.
    let overridden: HashSet<(String, i64)> = vevents
        .iter()
        .filter_map(|ev| {
            let uid = ev.iter().find(|(n, _)| n == "UID")?.1.value.clone();
            let rid = parse_time(&ev.iter().find(|(n, _)| n == "RECURRENCE-ID")?.1)?.0;
            Some((uid, rid.timestamp()))
        })
        .collect();

    let mut out = Vec::new();
    for ev in &vevents {
        let get = |name: &str| ev.iter().find(|(n, _)| n == name).map(|(_, p)| p);
        if get("STATUS").is_some_and(|p| p.value.eq_ignore_ascii_case("CANCELLED")) {
            continue;
        }
        let Some((start, all_day)) = get("DTSTART").and_then(parse_time) else {
            continue;
        };
        let length = get("DTEND")
            .and_then(parse_time)
            .map(|(e, _)| e - start)
            .or_else(|| get("DURATION").and_then(|p| parse_duration(&p.value)))
            .unwrap_or(if all_day {
                Duration::days(1)
            } else {
                Duration::zero()
            });
        let uid = get("UID").map(|p| p.value.clone()).unwrap_or_default();
        let starts = if get("RRULE").is_some() && get("RECURRENCE-ID").is_none() {
            let lines: Vec<&Prop> = ev
                .iter()
                .filter(|(n, _)| matches!(n.as_str(), "DTSTART" | "RRULE" | "EXDATE" | "RDATE"))
                .map(|(_, p)| p)
                .collect();
            occurrences(&lines, from - length, to)
                .into_iter()
                .filter(|s| !overridden.contains(&(uid.clone(), s.timestamp())))
                .collect()
        } else {
            vec![start]
        };
        let title = get("SUMMARY")
            .map(|p| unescape(&p.value))
            .unwrap_or_else(|| "(no title)".into());
        let location = get("LOCATION")
            .map(|p| unescape(&p.value))
            .filter(|l| !l.trim().is_empty());
        let texts: Vec<String> = [
            "X-GOOGLE-CONFERENCE",
            "X-MICROSOFT-SKYPETEAMSMEETINGURL",
            "CONFERENCE",
            "URL",
            "LOCATION",
            "DESCRIPTION",
            "X-ALT-DESC",
        ]
        .iter()
        .filter_map(|n| get(n).map(|p| unescape(&p.value)))
        .collect();
        let link = meeting_link(&texts.iter().map(String::as_str).collect::<Vec<_>>());
        let is = |name: &str, value: &str| {
            get(name).is_some_and(|p| p.value.eq_ignore_ascii_case(value))
        };
        let kind = EventKind::infer(
            is("CLASS", "PRIVATE"),
            is("TRANSP", "TRANSPARENT"),
            all_day,
            ev.iter().filter(|(n, _)| n == "ATTENDEE").count(),
            link.is_some(),
        );
        for s in starts {
            let e = s + length;
            let overlaps = if length.is_zero() {
                s >= from && s < to
            } else {
                s < to && e > from
            };
            if overlaps {
                out.push(Event {
                    title: title.clone(),
                    kind,
                    start: s.to_rfc3339(),
                    end: e.to_rfc3339(),
                    all_day,
                    location: location.clone(),
                    link: link.clone(),
                    calendar: calendar.clone(),
                });
            }
        }
    }
    sort(&mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn local(y: i32, m: u32, d: u32, h: u32, min: u32) -> DateTime<Local> {
        Local.with_ymd_and_hms(y, m, d, h, min, 0).unwrap()
    }

    const ICS: &str = "BEGIN:VCALENDAR\r
BEGIN:VEVENT\r
UID:standup\r
DTSTART:20261201T090000\r
DTEND:20261201T091500\r
RRULE:FREQ=DAILY;BYDAY=MO,TU,WE,TH,FR\r
EXDATE:20261208T090000\r
SUMMARY:Standup\r
DESCRIPTION:Join https://meet.google.com/abc-defg-hij\\, see you\r
END:VEVENT\r
BEGIN:VEVENT\r
UID:standup\r
RECURRENCE-ID:20261210T090000\r
DTSTART:20261210T100000\r
DTEND:20261210T101500\r
SUMMARY:Standup (moved)\r
END:VEVENT\r
BEGIN:VEVENT\r
UID:review\r
DTSTART:20261209T140000\r
DURATION:PT1H30M\r
SUMMARY:Design review\r
LOCATION:Room 4\r
BEGIN:VALARM\r
SUMMARY:ignored alarm\r
END:VALARM\r
END:VEVENT\r
BEGIN:VEVENT\r
UID:off\r
DTSTART;VALUE=DATE:20261209\r
DTEND;VALUE=DATE:20261210\r
SUMMARY:Release day\r
END:VEVENT\r
BEGIN:VEVENT\r
UID:gone\r
DTSTART:20261209T160000\r
DTEND:20261209T170000\r
STATUS:CANCELLED\r
SUMMARY:Cancelled\r
END:VEVENT\r
END:VCALENDAR\r
";

    fn titles(day: u32) -> Vec<String> {
        events_between(
            ICS,
            local(2026, 12, day, 0, 0),
            local(2026, 12, day + 1, 0, 0),
        )
        .into_iter()
        .map(|e| e.title)
        .collect()
    }

    #[test]
    fn expands_recurrence_with_exceptions_and_overrides() {
        assert_eq!(titles(9), ["Release day", "Standup", "Design review"]);
        assert!(titles(8).is_empty());
        assert_eq!(titles(10), ["Standup (moved)"]);
    }

    #[test]
    fn keeps_links_and_lengths() {
        let e = events_between(ICS, local(2026, 12, 9, 0, 0), local(2026, 12, 10, 0, 0));
        assert_eq!(
            e[1].link.as_deref(),
            Some("https://meet.google.com/abc-defg-hij")
        );
        assert_eq!(e[2].location.as_deref(), Some("Room 4"));
        assert_eq!(e[2].end, local(2026, 12, 9, 15, 30).to_rfc3339());
    }

    #[test]
    fn labels_tasks_meetings_and_events() {
        let kind = |props: &str| {
            let ics = format!(
                "BEGIN:VEVENT\nDTSTART:20261209T100000\nDTEND:20261209T103000\n{props}\nEND:VEVENT\n"
            );
            events_between(&ics, local(2026, 12, 9, 0, 0), local(2026, 12, 10, 0, 0))[0].kind
        };
        assert_eq!(kind("CLASS:PRIVATE\nTRANSP:TRANSPARENT"), EventKind::Task);
        assert_eq!(kind("TRANSP:TRANSPARENT"), EventKind::Event);
        assert_eq!(kind("CLASS:PRIVATE\nTRANSP:OPAQUE"), EventKind::Event);
        assert_eq!(
            kind("ATTENDEE:mailto:a@example.com\nATTENDEE:mailto:b@example.com"),
            EventKind::Meeting
        );
        assert_eq!(kind("URL:https://zoom.us/j/1"), EventKind::Meeting);
    }

    #[test]
    fn finds_call_links() {
        assert_eq!(
            meeting_link(&[
                "https://example.com/agenda",
                "Call: <a href='https://us02.zoom.us/j/1?a=1&amp;pwd=2'>"
            ])
            .as_deref(),
            Some("https://us02.zoom.us/j/1?a=1&pwd=2")
        );
        assert_eq!(
            meeting_link(&["Link:https://meet.google.com/abc."]).as_deref(),
            Some("https://meet.google.com/abc")
        );
        assert_eq!(meeting_link(&["https://example.com/?to=zoom.us"]), None);
        assert_eq!(meeting_link(&["https://notzoom.us/j/1"]), None);
    }

    #[test]
    fn merges_calendars_and_keeps_shared_events_once() {
        let feed = |name: &str, extra: &str| {
            let ics = format!(
                "X-WR-CALNAME:{name}\nBEGIN:VEVENT\nDTSTART:20261209T100000\nDTEND:20261209T103000\nSUMMARY:Sync\n{extra}END:VEVENT\n"
            );
            events_between(&ics, local(2026, 12, 9, 0, 0), local(2026, 12, 10, 0, 0))
        };
        let mut events = feed("Work", "");
        merge(&mut events, feed("Private", "URL:https://zoom.us/j/1\n"));
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].calendar, "Work");
        assert!(events[0].link.is_some());
        let other = Event {
            title: "Other".into(),
            ..events[0].clone()
        };
        merge(&mut events, vec![other]);
        assert_eq!(events.len(), 2);
    }

    #[test]
    fn durations() {
        assert_eq!(parse_duration("PT1H30M"), Some(Duration::minutes(90)));
        assert_eq!(parse_duration("P1D"), Some(Duration::days(1)));
        assert_eq!(parse_duration("P1W"), Some(Duration::weeks(1)));
    }
}
