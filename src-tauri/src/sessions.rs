//! Interactive Claude sessions started in a terminal from the dashboard. They
//! are not runs, so they are remembered here: starting the same item again
//! reopens the same conversation in the same worktree. Sessions started
//! elsewhere are found too, from a checkout's worktrees whose branch names
//! the issue (`feat/15729-…`) and that have a Claude transcript.

use crate::config::Target;
use crate::state::Shared;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const KEY: &str = "terminal-sessions";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalSession {
    pub target_id: String,
    pub repo: String,
    pub number: Option<i64>,
    pub dir: String,
    pub session_id: String,
    pub started_at: String,
}

impl TerminalSession {
    fn is_for(&self, target_id: &str, repo: &str, number: Option<i64>) -> bool {
        self.target_id == target_id && self.repo.eq_ignore_ascii_case(repo) && self.number == number
    }
}

fn load_all(state: &Shared) -> Vec<TerminalSession> {
    state
        .db
        .kv_get(KEY)
        .ok()
        .flatten()
        .and_then(|v| serde_json::from_str(&v).ok())
        .unwrap_or_default()
}

fn save_all(state: &Shared, sessions: &[TerminalSession]) -> Result<()> {
    state.db.kv_set(KEY, &serde_json::to_string(sessions)?)?;
    state.emit("terminal-sessions-changed", ());
    Ok(())
}

fn stored(state: &Shared, target_id: &str) -> Vec<TerminalSession> {
    let all = load_all(state);
    let (alive, gone): (Vec<_>, Vec<_>) = all.into_iter().partition(|s| Path::new(&s.dir).exists());
    if !gone.is_empty() {
        let _ = save_all(state, &alive);
    }
    alive
        .into_iter()
        .filter(|s| s.target_id == target_id)
        .collect()
}

/// A sector's sessions: the remembered ones whose worktree still exists (the
/// others are forgotten), then ones found in its checkouts' worktrees.
pub async fn list(state: &Shared, target_id: &str) -> Vec<TerminalSession> {
    let mut out = stored(state, target_id);
    let Some(target) = state.target(target_id) else {
        return out;
    };
    for found in discover(&target).await {
        if !out
            .iter()
            .any(|s| s.is_for(target_id, &found.repo, found.number) || s.dir == found.dir)
        {
            out.push(found);
        }
    }
    out
}

pub async fn find(
    state: &Shared,
    target_id: &str,
    repo: &str,
    number: Option<i64>,
) -> Option<TerminalSession> {
    list(state, target_id)
        .await
        .into_iter()
        .find(|s| s.is_for(target_id, repo, number))
}

/// Worktrees of the sector's checkouts whose branch names an issue number and
/// that Claude has a conversation in.
async fn discover(target: &Target) -> Vec<TerminalSession> {
    let mut out = Vec::new();
    for (repo, checkout) in &target.repo_paths {
        let base = checkout.path_buf();
        let Ok(output) = tokio::process::Command::new("git")
            .arg("-C")
            .arg(&base)
            .args(["worktree", "list", "--porcelain"])
            .output()
            .await
        else {
            continue;
        };
        let text = String::from_utf8_lossy(&output.stdout);
        // The first entry is the checkout itself.
        for (dir, branch) in parse_worktrees(&text).into_iter().skip(1) {
            let Some(number) = issue_number(&branch) else {
                continue;
            };
            let Some((session_id, at)) = latest_transcript(target.claude_dir(), &dir) else {
                continue;
            };
            out.push(TerminalSession {
                target_id: target.id.clone(),
                repo: repo.clone(),
                number: Some(number),
                dir,
                session_id,
                started_at: at,
            });
        }
    }
    out
}

fn parse_worktrees(porcelain: &str) -> Vec<(String, String)> {
    porcelain
        .split("\n\n")
        .filter_map(|block| {
            let dir = block.lines().find_map(|l| l.strip_prefix("worktree "))?;
            let branch = block
                .lines()
                .find_map(|l| l.strip_prefix("branch refs/heads/"))
                .unwrap_or_default();
            Some((dir.to_string(), branch.to_string()))
        })
        .collect()
}

/// The issue a branch is for: the number its last segment starts with, as in
/// `feat/15729-track-onboarding` or Sentinel's own `claude/15729-<run>`.
fn issue_number(branch: &str) -> Option<i64> {
    let last = branch.rsplit('/').next()?;
    let digits: String = last.chars().take_while(char::is_ascii_digit).collect();
    let rest = &last[digits.len()..];
    if digits.is_empty() || !(rest.is_empty() || rest.starts_with(['-', '_', '.'])) {
        return None;
    }
    digits.parse().ok()
}

fn claude_home(claude_dir: Option<PathBuf>) -> Option<PathBuf> {
    claude_dir
        .or_else(|| std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from))
        .or_else(|| std::env::home_dir().map(|h| h.join(".claude")))
}

/// Claude keeps a folder's conversations under `projects/` in a folder named
/// after its path, with every character but letters and digits turned to `-`.
fn project_folder(claude_dir: Option<PathBuf>, dir: &str) -> Option<PathBuf> {
    let name: String = dir
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    Some(claude_home(claude_dir)?.join("projects").join(name))
}

/// The most recently written conversation in `dir`: its session id and time.
pub fn latest_transcript(claude_dir: Option<PathBuf>, dir: &str) -> Option<(String, String)> {
    std::fs::read_dir(project_folder(claude_dir, dir)?)
        .ok()?
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "jsonl"))
        .filter_map(|e| {
            let modified = e.metadata().ok()?.modified().ok()?;
            let id = e.path().file_stem()?.to_string_lossy().to_string();
            Some((modified, id))
        })
        .max_by_key(|(modified, _)| *modified)
        .map(|(modified, id)| {
            let at: chrono::DateTime<chrono::Utc> = modified.into();
            (id, at.to_rfc3339())
        })
}

pub fn remember(state: &Shared, session: TerminalSession) -> Result<()> {
    let mut all = load_all(state);
    all.retain(|s| !s.is_for(&session.target_id, &session.repo, session.number));
    all.push(session);
    save_all(state, &all)
}

/// Whether Claude has saved the conversation, i.e. it can be resumed. A
/// session closed before its first message never is.
pub fn has_transcript(claude_dir: Option<PathBuf>, session_id: &str) -> bool {
    let Some(projects) = claude_home(claude_dir).map(|d| d.join("projects")) else {
        return false;
    };
    let file = format!("{session_id}.jsonl");
    std::fs::read_dir(projects)
        .into_iter()
        .flatten()
        .flatten()
        .any(|project| project.path().join(&file).exists())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    #[ignore = "reads a local checkout named in SENTINEL_CHECKOUT"]
    async fn live_discovers_sessions() {
        let path = std::env::var("SENTINEL_CHECKOUT").unwrap();
        let mut target = Target::default();
        target.repo_paths.insert(
            "acme/app".into(),
            crate::config::Checkout {
                path,
                ..Default::default()
            },
        );
        for s in discover(&target).await {
            println!("#{:?} {} {}", s.number, s.dir, s.session_id);
        }
    }

    #[test]
    fn reads_issue_numbers_from_branch_names() {
        assert_eq!(
            issue_number("feat/15729-track-onboarding-flow-events"),
            Some(15729)
        );
        assert_eq!(issue_number("claude/42-ab12cd34ef"), Some(42));
        assert_eq!(issue_number("15286"), Some(15286));
        assert_eq!(issue_number("fix/csrf-token-refresh-on-422"), None);
        assert_eq!(issue_number("feat/in-app-browser-tab"), None);
        assert_eq!(issue_number("feat/2fa-setup"), None);
    }

    #[test]
    fn parses_worktree_porcelain() {
        let text = "worktree /r\nHEAD 1\nbranch refs/heads/main\n\nworktree /r/.worktrees/a\nHEAD 2\nbranch refs/heads/feat/1234-x\n\nworktree /r/b\nHEAD 3\ndetached\n";
        assert_eq!(
            parse_worktrees(text),
            vec![
                ("/r".to_string(), "main".to_string()),
                ("/r/.worktrees/a".to_string(), "feat/1234-x".to_string()),
                ("/r/b".to_string(), String::new()),
            ]
        );
    }

    #[test]
    fn names_project_folders_like_claude() {
        let folder = project_folder(
            Some(PathBuf::from("/c")),
            "/Users/me/dev/app/.worktrees/sentinel-4f0d",
        )
        .unwrap();
        assert_eq!(
            folder,
            PathBuf::from("/c/projects/-Users-me-dev-app--worktrees-sentinel-4f0d")
        );
    }

    #[test]
    fn finds_a_transcript_in_any_project_folder() {
        let dir = std::env::temp_dir().join(format!("sentinel-sessions-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("projects/-Users-me-dev-app")).unwrap();
        std::fs::write(dir.join("projects/-Users-me-dev-app/abc.jsonl"), "{}").unwrap();
        assert!(has_transcript(Some(dir.clone()), "abc"));
        assert!(!has_transcript(Some(dir.clone()), "missing"));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
