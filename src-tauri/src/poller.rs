use crate::db::Source;
use crate::runner::{self, MARKER, RunRequest};
use crate::state::Shared;
use crate::telegram;
use anyhow::Result;
use chrono::{DateTime, Duration, SecondsFormat, Utc};
use std::collections::HashSet;
use std::path::Path;

/// Search indexing lags behind writes; re-scan this window and rely on dedupe.
const OVERLAP_SECS: i64 = 300;

pub async fn run_loop(state: Shared) {
    loop {
        match poll_once(&state).await {
            Ok(()) => state.emit("poll-done", Utc::now().to_rfc3339()),
            Err(e) => state.emit("poll-error", format!("{e:#}")),
        }
        let secs = state.config().poll_interval_secs.max(15);
        tokio::select! {
            _ = tokio::time::sleep(std::time::Duration::from_secs(secs)) => {}
            _ = state.poke.notified() => {}
        }
    }
}

/// Extracts the request from the first line that starts with the trigger.
pub fn parse_trigger(body: &str, trigger: &str) -> Option<String> {
    let trigger = trigger.trim();
    if trigger.is_empty() {
        return None;
    }
    let lines: Vec<&str> = body.lines().collect();
    let idx = lines.iter().position(|l| {
        l.trim_start()
            .get(..trigger.len())
            .is_some_and(|p| p.eq_ignore_ascii_case(trigger))
    })?;
    let first = lines[idx].trim_start()[trigger.len()..].trim();
    let rest = lines[idx + 1..].join("\n");
    let prompt = format!("{first}\n{rest}").trim().to_string();
    Some(if prompt.is_empty() {
        "Take a look at this and do what is needed.".into()
    } else {
        prompt
    })
}

fn ts(dt: DateTime<Utc>) -> String {
    dt.to_rfc3339_opts(SecondsFormat::Secs, true)
}

fn parse_ts(s: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(s)
        .ok()
        .map(|d| d.with_timezone(&Utc))
}

/// Notifies about review requests, mentions and assignments that were not
/// there on the previous poll. The first poll only records what is there, and
/// something that leaves and comes back (a review requested again) notifies
/// again.
async fn notify_needs_you(
    state: &Shared,
    gh: &crate::github::Gh,
    target: &crate::config::Target,
) -> Result<()> {
    let key = format!("needs-you:{}", target.id);
    let seen: Option<HashSet<String>> = state
        .db
        .kv_get(&key)?
        .and_then(|v| serde_json::from_str(&v).ok());
    let current = gh.needs_you(target).await?;
    let now: HashSet<String> = current
        .iter()
        .map(|(why, i)| format!("{why}|{}", i.url))
        .collect();
    if let Some(seen) = seen {
        for (why, item) in current
            .iter()
            .filter(|(why, i)| !seen.contains(&format!("{why}|{}", i.url)))
        {
            let title = format!("{why}: {}#{}", item.repo, item.number);
            let body = format!("{} (by {})", item.title, item.author);
            state.notify(&title, &body);
            telegram::broadcast(
                state,
                &telegram::Reply::new(
                    format!("{title}\n{body}"),
                    vec![vec![telegram::Button::link("🔗 Open", &item.url)]],
                ),
            )
            .await;
            state.emit("new-item", item.clone());
        }
    }
    state.db.kv_set(&key, &serde_json::to_string(&now)?)?;
    Ok(())
}

/// What a watched PR's poll leads to: notify and stop watching once its
/// checks are green, stop quietly once it is merged or closed, otherwise wait.
#[derive(Debug, PartialEq)]
enum WatchOutcome {
    Green,
    Gone,
    Waiting,
}

fn watch_outcome(pr_state: &str, checks: Option<&str>) -> WatchOutcome {
    if pr_state != "OPEN" {
        WatchOutcome::Gone
    } else if checks == Some("SUCCESS") {
        WatchOutcome::Green
    } else {
        WatchOutcome::Waiting
    }
}

async fn notify_watched_green(state: &Shared, gh: &crate::github::Gh) -> Result<()> {
    let watched = crate::watch::load(state)?;
    if watched.is_empty() {
        return Ok(());
    }
    let mut keep = watched.clone();
    for (url, pr) in &watched {
        let (pr_state, checks) = match gh.pr_checks(&pr.repo, pr.number).await {
            Ok(v) => v,
            Err(e) => {
                state.emit("poll-error", format!("{}#{}: {e:#}", pr.repo, pr.number));
                continue;
            }
        };
        match watch_outcome(&pr_state, checks.as_deref()) {
            WatchOutcome::Waiting => continue,
            WatchOutcome::Gone => {}
            WatchOutcome::Green => {
                let title = format!("Checks green: {}#{}", pr.repo, pr.number);
                state.notify(&title, &pr.title);
                telegram::broadcast(
                    state,
                    &telegram::Reply::new(
                        format!("✅ {title}\n{}", pr.title),
                        vec![vec![telegram::Button::link("🔗 Open", url)]],
                    ),
                )
                .await;
            }
        }
        keep.remove(url);
    }
    if keep.len() != watched.len() {
        crate::watch::save(state, &keep)?;
    }
    Ok(())
}

async fn poll_once(state: &Shared) -> Result<()> {
    let cfg = state.config();
    if cfg.targets.is_empty() && crate::watch::load(state)?.is_empty() {
        return Ok(());
    }
    let gh = state.gh().await?;
    notify_watched_green(state, &gh).await?;
    if cfg.targets.is_empty() {
        return Ok(());
    }
    let viewer = state.viewer().await?;
    let started = Utc::now();

    for target in &cfg.targets {
        if target.scope.is_empty() || !(target.watch_comments || target.notify_new_items) {
            continue;
        }
        if target.notify_new_items {
            notify_needs_you(state, &gh, target).await?;
        }
        let key = format!("since:{}", target.id);
        let Some(since) = state.db.kv_get(&key)?.as_deref().and_then(parse_ts) else {
            // First poll for this target: start from now, never act on history.
            state.db.kv_set(&key, &ts(started))?;
            continue;
        };
        let items = gh
            .updated_since(
                &target.search_qualifier(),
                &ts(since - Duration::seconds(OVERLAP_SECS)),
            )
            .await?;

        for item in items.into_iter().filter(|i| target.covers(&i.repo)) {
            if !target.watch_comments {
                continue;
            }
            // A repo target overrides its org for trigger, account and checkout.
            let effective = state
                .target_for_repo(&item.repo)
                .unwrap_or_else(|| target.clone());
            if effective.id != target.id {
                continue;
            }
            for c in &item.comments {
                if c.body.contains(MARKER)
                    || parse_ts(&c.created_at)
                        .is_none_or(|t| t < since - Duration::seconds(OVERLAP_SECS))
                {
                    continue;
                }
                let Some(prompt) = parse_trigger(&c.body, &target.trigger) else {
                    continue;
                };
                if !state.db.mark_processed(&format!("comment:{}", c.id))? {
                    continue;
                }
                if !target.may_trigger(&c.author, &viewer) {
                    continue;
                }
                let _ = gh.react(&item.repo, c.id, "eyes").await;
                let resume = state
                    .db
                    .latest_run_for(&item.repo, item.number)?
                    .filter(|r| r.worktree.as_deref().is_some_and(|w| Path::new(w).exists()))
                    .filter(|r| r.status != "running" && r.status != "queued");
                runner::start(
                    state.clone(),
                    RunRequest {
                        target_id: target.id.clone(),
                        repo: item.repo.clone(),
                        number: Some(item.number),
                        prompt,
                        source: Source::GithubComment {
                            comment_url: c.url.clone(),
                            author: c.author.clone(),
                        },
                        resume,
                        context: None,
                    },
                )
                .await?;
            }
        }
        state.db.kv_set(&key, &ts(started))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{WatchOutcome, parse_trigger, watch_outcome};

    #[test]
    fn watched_pr_notifies_once_green_and_drops_when_gone() {
        assert_eq!(watch_outcome("OPEN", Some("SUCCESS")), WatchOutcome::Green);
        assert_eq!(
            watch_outcome("OPEN", Some("PENDING")),
            WatchOutcome::Waiting
        );
        assert_eq!(
            watch_outcome("OPEN", Some("FAILURE")),
            WatchOutcome::Waiting
        );
        assert_eq!(watch_outcome("OPEN", None), WatchOutcome::Waiting);
        assert_eq!(watch_outcome("MERGED", Some("SUCCESS")), WatchOutcome::Gone);
        assert_eq!(watch_outcome("CLOSED", Some("PENDING")), WatchOutcome::Gone);
    }

    #[test]
    fn trigger_on_first_line() {
        assert_eq!(
            parse_trigger("/claude fix the typo", "/claude").as_deref(),
            Some("fix the typo")
        );
    }

    #[test]
    fn trigger_mid_body_keeps_following_lines() {
        let body = "Thanks!\n/Claude review this\nfocus on tests";
        assert_eq!(
            parse_trigger(body, "/claude").as_deref(),
            Some("review this\nfocus on tests")
        );
    }

    #[test]
    fn no_trigger() {
        assert_eq!(parse_trigger("looks good", "/claude"), None);
    }
}
