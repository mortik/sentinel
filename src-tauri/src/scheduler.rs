use crate::config::{Every, Schedule};
use crate::db::Source;
use crate::runner::{self, RunRequest};
use crate::state::Shared;
use anyhow::{Result, anyhow};
use chrono::{DateTime, Datelike, Duration, Local, NaiveTime, TimeZone, Utc};
use serde::Serialize;

/// The latest slot at or before `now`. Hourly schedules count from midnight,
/// so their slots stay put across restarts.
pub fn last_slot(s: &Schedule, now: DateTime<Local>) -> Option<DateTime<Local>> {
    let at = |day: chrono::NaiveDate, time: NaiveTime| {
        Local.from_local_datetime(&day.and_time(time)).earliest()
    };
    match s.every {
        Every::Hours => {
            let step = i64::from(s.every_hours.clamp(1, 24 * 7));
            let midnight = at(now.date_naive(), NaiveTime::MIN)?;
            let since = (now - midnight).num_hours();
            Some(midnight + Duration::hours(since - since % step))
        }
        Every::Day | Every::Week => {
            let time = NaiveTime::parse_from_str(s.time.trim(), "%H:%M").ok()?;
            (0..8).find_map(|back| {
                let day = now.date_naive() - Duration::days(back);
                let weekday = day.weekday().num_days_from_monday() as u8;
                if s.every == Every::Week && !s.days.contains(&weekday) {
                    return None;
                }
                at(day, time).filter(|t| *t <= now)
            })
        }
    }
}

pub fn next_slot(s: &Schedule, now: DateTime<Local>) -> Option<DateTime<Local>> {
    // Search forward in steps finer than any schedule's period.
    (1..=24 * 8 * 4)
        .map(|q| now + Duration::minutes(15 * q))
        .find_map(|t| last_slot(s, t).filter(|slot| *slot > now))
}

/// What is due: the latest slot, when it is newer than the last one run. A
/// schedule seen for the first time only records its slot, so creating one
/// never starts a run straight away; missed slots collapse into one run.
pub fn due(
    s: &Schedule,
    last_run: Option<DateTime<Local>>,
    now: DateTime<Local>,
) -> (Option<DateTime<Local>>, bool) {
    let slot = last_slot(s, now);
    match (slot, last_run) {
        (Some(slot), Some(last)) => (Some(slot), slot > last),
        (slot, _) => (slot, false),
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleStatus {
    pub last_run_at: Option<String>,
    pub last_run_id: Option<String>,
    pub next_at: Option<String>,
}

fn kv_key(id: &str) -> String {
    format!("schedule:{id}")
}

pub fn status(state: &Shared) -> std::collections::HashMap<String, ScheduleStatus> {
    let now = Local::now();
    state
        .config()
        .schedules
        .iter()
        .map(|s| {
            let last_run_id = state
                .db
                .kv_get(&format!("{}:run", kv_key(&s.id)))
                .ok()
                .flatten();
            let last_run_at = state
                .db
                .kv_get(&format!("{}:ran", kv_key(&s.id)))
                .ok()
                .flatten();
            let next_at = s
                .enabled
                .then(|| next_slot(s, now))
                .flatten()
                .map(|t| t.to_rfc3339());
            (
                s.id.clone(),
                ScheduleStatus {
                    last_run_at,
                    last_run_id,
                    next_at,
                },
            )
        })
        .collect()
}

pub async fn run_loop(state: Shared) {
    loop {
        tick(&state).await;
        tokio::time::sleep(std::time::Duration::from_secs(30)).await;
    }
}

async fn tick(state: &Shared) {
    let now = Local::now();
    for s in state.config().schedules.iter().filter(|s| s.enabled) {
        let key = kv_key(&s.id);
        let last = state
            .db
            .kv_get(&key)
            .ok()
            .flatten()
            .and_then(|v| DateTime::parse_from_rfc3339(&v).ok())
            .map(|t| t.with_timezone(&Local));
        let (slot, fire) = due(s, last, now);
        let Some(slot) = slot else { continue };
        if last.is_none_or(|l| slot > l) {
            let _ = state.db.kv_set(&key, &slot.to_rfc3339());
        }
        if fire && let Err(e) = start(state, s).await {
            state.notify(
                &format!("Schedule \"{}\" could not start", s.name),
                &format!("{e:#}"),
            );
        }
    }
}

/// Starts a schedule's run now, whether or not it is due.
pub async fn start(state: &Shared, s: &Schedule) -> Result<crate::db::Run> {
    let target = state
        .target(&s.target_id)
        .ok_or_else(|| anyhow!("the schedule's sector no longer exists"))?;
    let repo = match s.repo.trim() {
        "" if target.scope.contains('/') => target.scope.clone(),
        "" => target
            .repo_paths
            .keys()
            .next()
            .cloned()
            .ok_or_else(|| anyhow!("pick a repo for the schedule"))?,
        repo => repo.to_string(),
    };
    let context = if s.include_overview {
        Some(overview_context(state, &target).await)
    } else {
        None
    };
    let run = runner::start(
        state.clone(),
        RunRequest {
            target_id: target.id.clone(),
            repo,
            number: None,
            prompt: s.prompt.clone(),
            source: Source::Schedule {
                schedule_id: s.id.clone(),
                name: s.name.clone(),
                permission_mode: s.permission_mode.clone(),
                telegram: s.telegram,
                notify: s.notify,
            },
            resume: None,
            context,
        },
    )
    .await?;
    let key = kv_key(&s.id);
    let _ = state.db.kv_set(&format!("{key}:run"), &run.id);
    let _ = state
        .db
        .kv_set(&format!("{key}:ran"), &Utc::now().to_rfc3339());
    state.emit("schedules-changed", ());
    Ok(run)
}

/// The sector's dashboard as text, so a summary starts from what Sentinel
/// already knows.
async fn overview_context(state: &Shared, target: &crate::config::Target) -> String {
    let mut out = vec![format!(
        "--- Sector {} ({}), as of {} ---",
        target.label,
        target.scope,
        Local::now().format("%Y-%m-%d %H:%M")
    )];
    match crate::state::sector_overview(state, target).await {
        Ok(o) => {
            let list = |title: &str, items: &[crate::github::Item]| {
                let mut lines = vec![format!("\n{title} ({}):", items.len())];
                for i in items {
                    let mut flags = Vec::new();
                    if i.is_draft {
                        flags.push("draft".to_string());
                    }
                    if let Some(c) = &i.checks {
                        flags.push(format!("checks {}", c.to_lowercase()));
                    }
                    if let Some(r) = &i.review_decision {
                        flags.push(r.to_lowercase().replace('_', " "));
                    }
                    if i.auto_merge.is_some() {
                        flags.push("auto-merge".into());
                    }
                    let flags = if flags.is_empty() {
                        String::new()
                    } else {
                        format!(" [{}]", flags.join(", "))
                    };
                    lines.push(format!(
                        "- {}#{} {} (by {}, updated {}){flags} {}",
                        i.repo, i.number, i.title, i.author, i.updated_at, i.url
                    ));
                }
                lines.join("\n")
            };
            out.push(list("Review requested from me", &o.reviews));
            out.push(list("My open pull requests", &o.my_prs));
            out.push(list("Mentions I have not answered", &o.mentioned));
            out.push(list("Assigned to me", &o.assigned));
            for r in &o.next_release {
                out.push(list(
                    &format!("{} since {}: shipped", r.repo, r.since_tag),
                    &r.shipped,
                ));
                out.push(list(
                    &format!("{} since {}: PR open", r.repo, r.since_tag),
                    &r.in_progress,
                ));
            }
            if let Some(e) = &o.errors {
                let head = match &e.deploy {
                    Some(d) => format!(
                        "\nErrors since deploy {} ({}):",
                        d.short_revision, d.deployed_at
                    ),
                    None => "\nOpen errors:".into(),
                };
                out.push(head);
                for i in &e.incidents {
                    out.push(format!(
                        "- #{} {}{} ({}× total, {}× this deploy){}",
                        i.number,
                        i.name,
                        i.message
                            .as_deref()
                            .map(|m| format!(": {m}"))
                            .unwrap_or_default(),
                        i.total,
                        i.in_deploy,
                        i.url
                            .as_deref()
                            .map(|u| format!(" {u}"))
                            .unwrap_or_default()
                    ));
                }
            }
            if let Some(e) = &o.errors_error {
                out.push(format!("\n(Errors could not be loaded: {e})"));
            }
        }
        Err(e) => out.push(format!("(The dashboard could not be loaded: {e:#})")),
    }
    let inputs = state.config().inputs;
    if let Ok(items) = state.db.list_inbox(false, 50) {
        let mine: Vec<_> = items
            .iter()
            .filter(|i| {
                target.inbox_input_ids.contains(&i.input_id)
                    || inputs
                        .iter()
                        .any(|x| x.id == i.input_id && x.target_id.as_deref() == Some(&target.id))
            })
            .collect();
        if !mine.is_empty() {
            out.push(format!("\nOpen inbox items ({}):", mine.len()));
            for i in mine {
                let label = inputs
                    .iter()
                    .find(|x| x.id == i.input_id)
                    .map(|x| x.label.as_str())
                    .unwrap_or(&i.kind);
                let text = i
                    .title
                    .clone()
                    .filter(|t| t != "Mention")
                    .unwrap_or_else(|| i.body.lines().next().unwrap_or("").to_string());
                out.push(format!(
                    "- [{label}] {}{}{}",
                    text,
                    i.author
                        .as_deref()
                        .map(|a| format!(" (from {a})"))
                        .unwrap_or_default(),
                    i.source_state
                        .as_deref()
                        .map(|s| format!(" [{s}]"))
                        .unwrap_or_default()
                ));
            }
        }
    }
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn local(y: i32, m: u32, d: u32, h: u32, min: u32) -> DateTime<Local> {
        Local.with_ymd_and_hms(y, m, d, h, min, 0).unwrap()
    }

    #[test]
    fn daily_slot_is_today_once_the_time_passed() {
        let s = Schedule {
            time: "08:00".into(),
            ..Schedule::default()
        };
        assert_eq!(
            last_slot(&s, local(2026, 12, 3, 9, 0)),
            Some(local(2026, 12, 3, 8, 0))
        );
        assert_eq!(
            last_slot(&s, local(2026, 12, 3, 7, 0)),
            Some(local(2026, 12, 2, 8, 0))
        );
        assert_eq!(
            next_slot(&s, local(2026, 12, 3, 9, 0)),
            Some(local(2026, 12, 4, 8, 0))
        );
    }

    #[test]
    fn weekly_slot_falls_on_a_picked_day() {
        // 2026-12-03 is a Thursday; Monday is 0.
        let s = Schedule {
            every: Every::Week,
            time: "09:00".into(),
            days: vec![0],
            ..Schedule::default()
        };
        assert_eq!(
            last_slot(&s, local(2026, 12, 3, 12, 0)),
            Some(local(2026, 11, 30, 9, 0))
        );
        assert_eq!(
            next_slot(&s, local(2026, 12, 3, 12, 0)),
            Some(local(2026, 12, 7, 9, 0))
        );
    }

    #[test]
    fn hourly_slots_count_from_midnight() {
        let s = Schedule {
            every: Every::Hours,
            every_hours: 6,
            ..Schedule::default()
        };
        assert_eq!(
            last_slot(&s, local(2026, 12, 3, 13, 30)),
            Some(local(2026, 12, 3, 12, 0))
        );
    }

    #[test]
    fn missed_slots_run_once_and_a_new_schedule_waits() {
        let s = Schedule {
            time: "08:00".into(),
            ..Schedule::default()
        };
        let now = local(2026, 12, 3, 9, 0);
        assert!(!due(&s, None, now).1, "first sight only records");
        assert!(
            due(&s, Some(local(2026, 11, 28, 8, 0)), now).1,
            "days missed: one run"
        );
        assert!(
            !due(&s, Some(local(2026, 12, 3, 8, 0)), now).1,
            "already ran"
        );
    }
}
