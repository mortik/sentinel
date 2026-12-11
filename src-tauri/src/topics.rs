//! The epic you are working on, and the ones you parked.

use crate::state::Shared;
use anyhow::Result;
use serde::{Deserialize, Serialize};

const KEY: &str = "topics";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Topic {
    pub url: String,
    pub repo: String,
    pub number: i64,
    pub title: String,
    pub target_id: Option<String>,
    /// Where you left off.
    #[serde(default)]
    pub note: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Topics {
    pub current: Option<Topic>,
    pub parked: Vec<Topic>,
}

pub fn load(state: &Shared) -> Result<Topics> {
    Ok(state
        .db
        .kv_get(KEY)?
        .and_then(|v| serde_json::from_str(&v).ok())
        .unwrap_or_default())
}

pub fn save(state: &Shared, topics: &Topics) -> Result<()> {
    state.db.kv_set(KEY, &serde_json::to_string(topics)?)?;
    state.emit("topics-changed", topics.clone());
    Ok(())
}
