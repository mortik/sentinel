use super::{NewItem, Rejected, TestResult, ingest, set_failure, set_status};
use crate::config::{DiscordConfig, Input};
use crate::state::Shared;
use anyhow::{Result, anyhow, bail};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::time::Duration;
use tokio_tungstenite::tungstenite::Message;

const API: &str = "https://discord.com/api/v10";
const INTENT_GUILDS: u64 = 1 << 0;
const INTENT_GUILD_MESSAGES: u64 = 1 << 9;
const INTENT_DIRECT_MESSAGES: u64 = 1 << 12;
const INTENT_MESSAGE_CONTENT: u64 = 1 << 15;

fn http() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .expect("http client")
}

async fn get(token: &str, path: &str) -> Result<Value> {
    let res = http()
        .get(format!("{API}{path}"))
        .header("Authorization", format!("Bot {}", token.trim()))
        .send()
        .await?;
    let status = res.status();
    let v: Value = res.json().await.unwrap_or(Value::Null);
    if status == reqwest::StatusCode::UNAUTHORIZED {
        return Err(Rejected(
            "Discord rejected the bot token (401): reset it in the developer portal → Bot and paste the new one".into(),
        )
        .into());
    }
    if !status.is_success() {
        bail!(
            "Discord {path}: HTTP {status} {}",
            v["message"].as_str().unwrap_or_default()
        );
    }
    Ok(v)
}

fn author_name(a: &Value) -> String {
    a["global_name"]
        .as_str()
        .or(a["username"].as_str())
        .unwrap_or("unknown")
        .to_string()
}

fn message_item(input: &Input, m: &Value, channel: Option<String>) -> Option<crate::db::InboxItem> {
    let id = m["id"].as_str()?;
    let channel_id = m["channel_id"].as_str()?;
    let guild = m["guild_id"].as_str().unwrap_or("@me");
    let mut body = m["content"].as_str().unwrap_or_default().to_string();
    for a in m["attachments"].as_array().into_iter().flatten() {
        if let Some(u) = a["url"].as_str() {
            body.push_str(&format!("\n[attachment] {u}"));
        }
    }
    Some(
        NewItem {
            external_id: id.to_string(),
            channel,
            title: None,
            body,
            url: Some(format!(
                "https://discord.com/channels/{guild}/{channel_id}/{id}"
            )),
            author: Some(author_name(&m["author"])),
            created_at: m["timestamp"]
                .as_str()
                .map(String::from)
                .unwrap_or_else(|| chrono::Utc::now().to_rfc3339()),
            revision: None,
            source_state: None,
            source_done: None,
        }
        .into_item(input),
    )
}

/// Keeps one gateway session alive for an input until the task is aborted.
pub async fn run(state: Shared, input_id: String, label: String, cfg: DiscordConfig) {
    loop {
        let wait = match session(&state, &input_id, &cfg).await {
            Ok(()) => 2,
            // Saving or toggling the input restarts this task, which is the retry.
            Err(e) if set_failure(&state, &input_id, &label, &e) => 24 * 3600,
            Err(_) => 15,
        };
        tokio::time::sleep(Duration::from_secs(wait)).await;
    }
}

async fn session(state: &Shared, input_id: &str, cfg: &DiscordConfig) -> Result<()> {
    let gw = get(&cfg.bot_token, "/gateway/bot").await?;
    let url = gw["url"]
        .as_str()
        .ok_or_else(|| anyhow!("no gateway url"))?;
    let (ws, _) = tokio_tungstenite::connect_async(format!("{url}/?v=10&encoding=json")).await?;
    let (mut tx, mut rx) = ws.split();

    let hello = loop {
        match rx.next().await {
            Some(Ok(Message::Text(t))) => break serde_json::from_str::<Value>(t.as_str())?,
            Some(Ok(_)) => continue,
            Some(Err(e)) => return Err(e.into()),
            None => bail!("gateway closed before hello"),
        }
    };
    let interval_ms = hello["d"]["heartbeat_interval"].as_u64().unwrap_or(41_250);
    let identify = json!({
        "op": 2,
        "d": {
            "token": cfg.bot_token.trim(),
            "intents": INTENT_GUILDS | INTENT_GUILD_MESSAGES | INTENT_DIRECT_MESSAGES | INTENT_MESSAGE_CONTENT,
            "properties": { "os": std::env::consts::OS, "browser": "sentinel", "device": "sentinel" }
        }
    });
    tx.send(Message::Text(identify.to_string().into())).await?;

    let mut heartbeat = tokio::time::interval(Duration::from_millis(interval_ms));
    heartbeat.tick().await;
    let mut seq: Option<i64> = None;
    let mut bot_id = String::new();
    let mut channels: HashMap<String, String> = HashMap::new();

    loop {
        tokio::select! {
            _ = heartbeat.tick() => {
                tx.send(Message::Text(json!({ "op": 1, "d": seq }).to_string().into())).await?;
            }
            msg = rx.next() => {
                let text = match msg {
                    Some(Ok(Message::Text(t))) => t.to_string(),
                    Some(Ok(Message::Close(frame))) => {
                        let (code, reason) = frame.map(|f| (u16::from(f.code), f.reason.to_string())).unwrap_or((0, String::new()));
                        match code {
                            4004 => return Err(Rejected(format!("Discord rejected the bot token ({code}): reset it in the developer portal → Bot and paste the new one")).into()),
                            4014 => return Err(Rejected(format!("Discord refused a privileged intent ({code}): enable Message Content Intent in the developer portal → Bot, then save this input")).into()),
                            _ => bail!("gateway closed {code} {reason}"),
                        }
                    }
                    Some(Ok(_)) => continue,
                    Some(Err(e)) => return Err(e.into()),
                    None => bail!("gateway connection ended"),
                };
                let v: Value = serde_json::from_str(&text)?;
                if let Some(s) = v["s"].as_i64() {
                    seq = Some(s);
                }
                match v["op"].as_i64() {
                    Some(1) => tx.send(Message::Text(json!({ "op": 1, "d": seq }).to_string().into())).await?,
                    Some(7) => return Ok(()),
                    Some(9) => bail!("session invalidated"),
                    Some(0) => {
                        let d = &v["d"];
                        match v["t"].as_str() {
                            Some("READY") => {
                                bot_id = d["user"]["id"].as_str().unwrap_or_default().to_string();
                                set_status(state, input_id, true, format!("Connected as {}", author_name(&d["user"])));
                            }
                            Some("GUILD_CREATE") => {
                                for c in d["channels"].as_array().into_iter().flatten().chain(d["threads"].as_array().into_iter().flatten()) {
                                    if let (Some(id), Some(name)) = (c["id"].as_str(), c["name"].as_str()) {
                                        channels.insert(id.to_string(), format!("#{name}"));
                                    }
                                }
                            }
                            Some("CHANNEL_CREATE" | "CHANNEL_UPDATE" | "THREAD_CREATE") => {
                                if let (Some(id), Some(name)) = (d["id"].as_str(), d["name"].as_str()) {
                                    channels.insert(id.to_string(), format!("#{name}"));
                                }
                            }
                            Some("MESSAGE_CREATE") => {
                                let channel_id = d["channel_id"].as_str().unwrap_or_default();
                                if d["author"]["id"].as_str() == Some(bot_id.as_str()) {
                                    continue;
                                }
                                let watched = cfg.channel_ids.iter().any(|c| c.trim() == channel_id);
                                let me = cfg.user_id.trim();
                                let mentioned = cfg.mentions
                                    && !me.is_empty()
                                    && d["author"]["id"].as_str() != Some(me)
                                    && (d["mentions"].as_array().into_iter().flatten().any(|m| m["id"].as_str() == Some(me))
                                        || d["content"].as_str().is_some_and(|c| c.contains(&format!("<@{me}>"))));
                                let is_dm = d["guild_id"].is_null();
                                if !(watched || mentioned || (cfg.mentions && is_dm)) {
                                    continue;
                                }
                                let Some(input) = state.config().inputs.into_iter().find(|i| i.id == input_id) else { return Ok(()) };
                                let channel = if is_dm { Some("DM".to_string()) } else { channels.get(channel_id).cloned() };
                                if let Some(mut item) = message_item(&input, d, channel) {
                                    if mentioned {
                                        item.title = Some("Mention".into());
                                    }
                                    ingest(state, &input, vec![item], false).await?;
                                }
                            }
                            _ => {}
                        }
                    }
                    _ => {}
                }
            }
        }
    }
}

pub async fn test(input: &Input, cfg: &DiscordConfig) -> Result<TestResult> {
    let me = get(&cfg.bot_token, "/users/@me").await?;
    let mut items = Vec::new();
    let mut names = Vec::new();
    for c in cfg.channel_ids.iter().filter(|c| !c.trim().is_empty()) {
        let ch = get(&cfg.bot_token, &format!("/channels/{}", c.trim())).await?;
        let name = format!("#{}", ch["name"].as_str().unwrap_or(c));
        names.push(name.clone());
        let msgs = get(
            &cfg.bot_token,
            &format!("/channels/{}/messages?limit=3", c.trim()),
        )
        .await?;
        for m in msgs.as_array().into_iter().flatten() {
            items.extend(message_item(input, m, Some(name.clone())));
        }
    }
    Ok(TestResult {
        message: format!(
            "Bot {} can read {}. Mentions arrive live once the app is connected.",
            author_name(&me),
            if names.is_empty() {
                "no watched channels".into()
            } else {
                names.join(", ")
            }
        ),
        items,
    })
}
