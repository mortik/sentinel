pub mod discord;
pub mod feed;
pub mod slack;

use crate::config::{DiscordConfig, Input, InputSource};
use crate::db::InboxItem;
use crate::state::Shared;
use crate::telegram;
use anyhow::Result;
use serde::Serialize;
use std::collections::HashMap;
use std::time::{Duration, Instant};
use tauri::async_runtime::JoinHandle;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InputStatus {
    pub ok: bool,
    pub message: String,
    pub at: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TestResult {
    pub message: String,
    pub items: Vec<InboxItem>,
}

pub struct NewItem {
    pub external_id: String,
    pub channel: Option<String>,
    pub title: Option<String>,
    pub body: String,
    pub url: Option<String>,
    pub author: Option<String>,
    pub created_at: String,
    pub revision: Option<String>,
}

impl NewItem {
    pub fn into_item(self, input: &Input) -> InboxItem {
        InboxItem {
            id: format!("{}:{}", input.id, self.external_id),
            input_id: input.id.clone(),
            kind: input.source.kind().into(),
            channel: self.channel,
            title: self.title,
            body: self.body,
            url: self.url,
            author: self.author,
            created_at: self.created_at,
            received_at: chrono::Utc::now().to_rfc3339(),
            read: false,
            done: false,
            revision: self.revision,
        }
    }
}

pub fn set_status(state: &Shared, input_id: &str, ok: bool, message: impl Into<String>) {
    let status = InputStatus {
        ok,
        message: message.into(),
        at: chrono::Utc::now().to_rfc3339(),
    };
    state
        .input_status
        .lock()
        .unwrap()
        .insert(input_id.to_string(), status.clone());
    state.emit("input-status", (input_id.to_string(), status));
}

/// Stores items; the first batch of a polled input is history and stays silent.
pub async fn ingest(
    state: &Shared,
    input: &Input,
    items: Vec<InboxItem>,
    baseline: bool,
) -> Result<usize> {
    let key = format!("inbox-baseline:{}", input.id);
    let silent = baseline && state.db.kv_get(&key)?.is_none();
    let mut fresh = 0;
    for mut item in items {
        if silent {
            item.read = true;
        }
        let stored = state.db.store_inbox(&item)?;
        if stored == crate::db::Stored::Unchanged || silent {
            continue;
        }
        fresh += 1;
        let mut source = item
            .channel
            .as_deref()
            .map(|c| format!("{} · {c}", input.label))
            .unwrap_or_else(|| input.label.clone());
        if stored == crate::db::Stored::Resurfaced {
            source.push_str(" · again");
        }
        let line = match (&item.author, &item.title) {
            (Some(a), Some(t)) => format!("{a}: {t}"),
            (Some(a), None) => format!("{a}: {}", item.body),
            (None, Some(t)) => t.clone(),
            (None, None) => item.body.clone(),
        };
        let announce = stored != crate::db::Stored::Resurfaced || input.notify_again;
        if announce && input.notify {
            state.notify(&source, &line.chars().take(180).collect::<String>());
        }
        if announce && input.forward_telegram {
            let link = item
                .url
                .as_deref()
                .map(|u| format!("\n{u}"))
                .unwrap_or_default();
            telegram::broadcast(state, &format!("{source}\n{line}{link}")).await;
        }
        state.emit("inbox-item", item);
    }
    if silent {
        state.db.kv_set(&key, &chrono::Utc::now().to_rfc3339())?;
    }
    state.emit("inbox-changed", ());
    Ok(fresh)
}

pub async fn test(state: &Shared, input: &Input) -> Result<TestResult> {
    match &input.source {
        InputSource::Slack(c) => slack::test(input, c).await,
        InputSource::Discord(c) => discord::test(input, c).await,
        InputSource::Feed(c) => {
            let items = feed::fetch(input, c).await?;
            let _ = state;
            Ok(TestResult {
                message: format!("{} items in the response", items.len()),
                items: items.into_iter().take(5).collect(),
            })
        }
    }
}

pub async fn run_loop(state: Shared) {
    let mut gateways: HashMap<String, (DiscordConfig, JoinHandle<()>)> = HashMap::new();
    let mut last_poll: HashMap<String, Instant> = HashMap::new();
    loop {
        let cfg = state.config();

        let wanted: HashMap<String, DiscordConfig> = cfg
            .inputs
            .iter()
            .filter(|i| i.enabled)
            .filter_map(|i| match &i.source {
                InputSource::Discord(c) if !c.bot_token.is_empty() => {
                    Some((i.id.clone(), c.clone()))
                }
                _ => None,
            })
            .collect();
        gateways.retain(|id, (c, handle)| {
            let keep = wanted.get(id) == Some(c);
            if !keep {
                handle.abort();
            }
            keep
        });
        for (id, c) in wanted {
            if let std::collections::hash_map::Entry::Vacant(slot) = gateways.entry(id.clone()) {
                let handle =
                    tauri::async_runtime::spawn(discord::run(state.clone(), id, c.clone()));
                slot.insert((c, handle));
            }
        }

        for input in cfg.inputs.iter().filter(|i| i.enabled) {
            let interval = match &input.source {
                InputSource::Slack(_) => cfg.poll_interval_secs.max(30),
                InputSource::Feed(f) => f.interval_secs.max(30),
                InputSource::Discord(_) => continue,
            };
            if last_poll
                .get(&input.id)
                .is_some_and(|t| t.elapsed().as_secs() < interval)
            {
                continue;
            }
            last_poll.insert(input.id.clone(), Instant::now());
            let fetched = match &input.source {
                InputSource::Slack(c) => slack::fetch(&state, input, c).await,
                InputSource::Feed(c) => feed::fetch(input, c).await,
                InputSource::Discord(_) => unreachable!(),
            };
            match fetched {
                Ok(items) => {
                    let total = items.len();
                    match ingest(&state, input, items, true).await {
                        Ok(fresh) => set_status(
                            &state,
                            &input.id,
                            true,
                            format!("{total} items checked, {fresh} new"),
                        ),
                        Err(e) => set_status(&state, &input.id, false, format!("{e:#}")),
                    }
                }
                Err(e) => set_status(&state, &input.id, false, format!("{e:#}")),
            }
        }

        tokio::select! {
            _ = tokio::time::sleep(Duration::from_secs(15)) => {}
            _ = state.inputs_poke.notified() => last_poll.clear(),
        }
    }
}
