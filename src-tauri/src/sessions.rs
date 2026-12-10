//! Interactive Claude sessions started in a terminal from the dashboard. They
//! are not runs, so they are remembered here: starting the same item again
//! reopens the same conversation in the same worktree.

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

/// A sector's sessions whose worktree still exists; the others are forgotten.
pub fn list(state: &Shared, target_id: &str) -> Vec<TerminalSession> {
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

pub fn find(
    state: &Shared,
    target_id: &str,
    repo: &str,
    number: Option<i64>,
) -> Option<TerminalSession> {
    list(state, target_id)
        .into_iter()
        .find(|s| s.is_for(target_id, repo, number))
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
    let dir = claude_dir
        .or_else(|| std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from))
        .or_else(|| std::env::home_dir().map(|h| h.join(".claude")));
    let Some(projects) = dir.map(|d| d.join("projects")) else {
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
