//! PRs you asked to hear about once their checks finish green. Each one is
//! notified once and then forgotten.

use crate::state::Shared;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const KEY: &str = "watch-green";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WatchedPr {
    pub repo: String,
    pub number: i64,
    pub title: String,
}

/// Watched PRs by URL.
pub type Watched = BTreeMap<String, WatchedPr>;

pub fn load(state: &Shared) -> Result<Watched> {
    Ok(state
        .db
        .kv_get(KEY)?
        .and_then(|v| serde_json::from_str(&v).ok())
        .unwrap_or_default())
}

pub fn save(state: &Shared, watched: &Watched) -> Result<()> {
    state.db.kv_set(KEY, &serde_json::to_string(watched)?)?;
    state.emit("watch-green-changed", watched.keys().collect::<Vec<_>>());
    Ok(())
}
