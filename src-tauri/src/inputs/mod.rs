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
    /// The service rejected the credentials; polling waits for a save.
    pub needs_auth: bool,
}

/// The service rejected the credentials or the access they grant, so retrying
/// with the same settings cannot succeed.
#[derive(Debug)]
pub struct Rejected(pub String);

impl std::fmt::Display for Rejected {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Rejected {}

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
    pub source_state: Option<String>,
    pub source_done: Option<bool>,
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
            source_state: self.source_state,
            source_done: self.source_done,
        }
    }
}

pub fn set_status(state: &Shared, input_id: &str, ok: bool, message: impl Into<String>) {
    store_status(state, input_id, ok, message.into(), false);
}

/// Records a failure and returns whether it needs new credentials. The first
/// rejection of a run also raises a notification, since nothing retries it.
pub fn set_failure(state: &Shared, input_id: &str, label: &str, e: &anyhow::Error) -> bool {
    let needs_auth = e.downcast_ref::<Rejected>().is_some();
    let message = format!("{e:#}");
    if needs_auth {
        let was = state
            .input_status
            .lock()
            .unwrap()
            .get(input_id)
            .is_some_and(|s| s.needs_auth);
        if !was {
            state.notify(&format!("{label} needs attention"), &message);
        }
    }
    store_status(state, input_id, false, message, needs_auth);
    needs_auth
}

fn store_status(state: &Shared, input_id: &str, ok: bool, message: String, needs_auth: bool) {
    let status = InputStatus {
        ok,
        message,
        at: chrono::Utc::now().to_rfc3339(),
        needs_auth,
    };
    state
        .input_status
        .lock()
        .unwrap()
        .insert(input_id.to_string(), status.clone());
    state.emit("input-status", (input_id.to_string(), status));
}

pub fn needs_auth(state: &Shared, input_id: &str) -> bool {
    state
        .input_status
        .lock()
        .unwrap()
        .get(input_id)
        .is_some_and(|s| s.needs_auth)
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
        if matches!(
            stored,
            crate::db::Stored::Unchanged | crate::db::Stored::Closed
        ) || silent
        {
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
            let buttons = item
                .url
                .as_deref()
                .map(|u| vec![vec![telegram::Button::link("🔗 Open", u)]])
                .unwrap_or_default();
            telegram::broadcast(
                state,
                &telegram::Reply::new(format!("{source}\n{line}"), buttons),
            )
            .await;
        }
        state.emit("inbox-item", item);
    }
    if silent {
        state.db.kv_set(&key, &chrono::Utc::now().to_rfc3339())?;
    }
    state.emit("inbox-changed", ());
    Ok(fresh)
}

/// Writes a JSON record as indented `key: value` lines, with strings kept as
/// real text: easier to read than JSON, for people and for Claude alike.
fn readable(value: &serde_json::Value, indent: usize, out: &mut String) {
    use serde_json::Value;
    let pad = " ".repeat(indent);
    let scalar = |v: &Value| match v {
        Value::String(s) => s.trim().to_string(),
        other => other.to_string(),
    };
    let write_text = |out: &mut String, lead: &str, text: &str| {
        let mut lines = text.lines();
        out.push_str(&format!("{lead} {}\n", lines.next().unwrap_or_default()));
        for line in lines {
            out.push_str(&format!("{pad}  {line}\n"));
        }
    };
    match value {
        Value::Object(map) => {
            for (key, v) in map {
                match v {
                    Value::Null => {}
                    Value::Object(m) if m.is_empty() => {}
                    Value::Array(a) if a.is_empty() => {}
                    Value::Object(_) | Value::Array(_) => {
                        out.push_str(&format!("{pad}{key}:\n"));
                        readable(v, indent + 2, out);
                    }
                    _ => write_text(out, &format!("{pad}{key}:"), &scalar(v)),
                }
            }
        }
        Value::Array(items) => {
            for v in items {
                match v {
                    Value::Object(_) | Value::Array(_) => {
                        out.push_str(&format!("{pad}-\n"));
                        readable(v, indent + 2, out);
                    }
                    _ => write_text(out, &format!("{pad}-"), &scalar(v)),
                }
            }
        }
        Value::Null => {}
        other => write_text(out, &pad, &scalar(other)),
    }
}

/// Records longer than this are cut, so one huge thread cannot fill the prompt.
const MAX_RECORD_CHARS: usize = 40_000;

/// What a Claude run started from an inbox item gets to know about it: the
/// stored fields and, when the input has a detail URL, the full record with
/// its discussion.
pub async fn run_context(state: &Shared, item_id: &str) -> Result<String> {
    let item = state
        .db
        .get_inbox(item_id)?
        .ok_or_else(|| anyhow::anyhow!("unknown inbox item"))?;
    let input = state
        .config()
        .inputs
        .into_iter()
        .find(|i| i.id == item.input_id);
    let label = input
        .as_ref()
        .map(|i| i.label.clone())
        .unwrap_or(item.kind.clone());
    let source = [Some(label), item.channel.clone()]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" ");
    let mut lines = vec![format!(
        "Source: {source}{}, {}",
        item.author
            .as_deref()
            .map(|a| format!(", from {a}"))
            .unwrap_or_default(),
        item.created_at
    )];
    if let Some(t) = &item.title {
        lines.push(format!("Title: {t}"));
    }
    if let Some(s) = &item.source_state {
        lines.push(format!("Status at the source: {s}"));
    }
    if let Some(u) = &item.url {
        lines.push(format!("Link: {u}"));
    }
    lines.push(String::new());
    lines.push(item.body.clone());

    if let Some(InputSource::Feed(cfg)) = input.as_ref().map(|i| &i.source)
        && !cfg.detail_url.trim().is_empty()
    {
        let external = item_id
            .strip_prefix(&format!("{}:", item.input_id))
            .unwrap_or(item_id);
        lines.push(String::new());
        match feed::detail(cfg, external).await {
            Ok(record) => {
                let mut text = String::new();
                readable(&record, 0, &mut text);
                if text.chars().count() > MAX_RECORD_CHARS {
                    text = text.chars().take(MAX_RECORD_CHARS).collect::<String>() + "\n… (cut)";
                }
                lines.push("Full record from the source, including any discussion:".into());
                lines.push(text);
            }
            Err(e) => lines.push(format!(
                "(The full record with its discussion could not be loaded: {e:#}. Fetch it yourself if you need it.)"
            )),
        }
    }
    Ok(format!("--- Inbox item ---\n{}", lines.join("\n")))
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
    let mut retry_rejected = false;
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
            let keep = wanted.get(id) == Some(c) && !(retry_rejected && needs_auth(&state, id));
            if !keep {
                handle.abort();
            }
            keep
        });
        for (id, c) in wanted {
            if let std::collections::hash_map::Entry::Vacant(slot) = gateways.entry(id.clone()) {
                let label = cfg
                    .inputs
                    .iter()
                    .find(|i| i.id == id)
                    .map(|i| i.label.clone())
                    .unwrap_or_default();
                let handle =
                    tauri::async_runtime::spawn(discord::run(state.clone(), id, label, c.clone()));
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
                || (!retry_rejected && needs_auth(&state, &input.id))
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
                        Err(e) => {
                            set_failure(&state, &input.id, &input.label, &e);
                        }
                    }
                }
                Err(e) => {
                    set_failure(&state, &input.id, &input.label, &e);
                }
            }
        }

        retry_rejected = tokio::select! {
            _ = tokio::time::sleep(Duration::from_secs(15)) => false,
            _ = state.inputs_poke.notified() => {
                last_poll.clear();
                true
            }
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_read_as_text() {
        let record = serde_json::json!({
            "message": "Is there no way to track progress?",
            "state": "open",
            "resolvedAt": null,
            "replies": [
                { "adminName": "Admin", "body": "There is:\n\n1. Open the inventory", "fromAdmin": true },
                { "body": "Thanks", "fromAdmin": false }
            ]
        });
        let mut text = String::new();
        readable(&record, 0, &mut text);
        assert_eq!(
            text,
            "message: Is there no way to track progress?\n\
             replies:\n\
             \x20 -\n\
             \x20   adminName: Admin\n\
             \x20   body: There is:\n\
             \x20     \n\
             \x20     1. Open the inventory\n\
             \x20   fromAdmin: true\n\
             \x20 -\n\
             \x20   body: Thanks\n\
             \x20   fromAdmin: false\n\
             state: open\n"
        );
    }

    #[test]
    fn rejection_survives_added_context() {
        let e = anyhow::Error::new(Rejected("bad token".into())).context("polling Slack");
        assert!(e.downcast_ref::<Rejected>().is_some());
        assert!(
            anyhow::anyhow!("timeout")
                .downcast_ref::<Rejected>()
                .is_none()
        );
    }
}
