use crate::db::Source;
use crate::runner::{self, RunRequest};
use crate::state::Shared;
use serde_json::{Value, json};
use std::time::Duration;

const HELP: &str = "Commands:
/overview — what needs you, per target
/runs — recent Claude runs
/run owner/repo[#123] <request> — start a run
/reply <run-id> <text> — continue a run's session
/log <run-id> — result or latest output of a run
/stop <run-id> — stop a running run
/allow <run-id> — allow a run's blocked tool calls and continue it
/targets — configured targets
/todo <text> — add a todo
/todos — open todos
/done <todo-id> — tick a todo off";

fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(60))
        .build()
        .expect("http client")
}

fn chunks(text: &str, max: usize) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    chars.chunks(max).map(|c| c.iter().collect()).collect()
}

pub async fn send(state: &Shared, chat_id: i64, text: &str) {
    let token = state.config().telegram.bot_token;
    if token.is_empty() {
        return;
    }
    for part in chunks(text, 4000) {
        let _ = client()
            .post(format!("https://api.telegram.org/bot{token}/sendMessage"))
            .json(&json!({ "chat_id": chat_id, "text": part, "disable_web_page_preview": true }))
            .send()
            .await;
    }
}

pub async fn broadcast(state: &Shared, text: &str) {
    let tg = state.config().telegram;
    if !tg.enabled || !state.is_away() {
        return;
    }
    for chat in tg.allowed_chat_ids {
        send(state, chat, text).await;
    }
}

/// Key of the bot's entry in the input status map.
pub const STATUS_ID: &str = "telegram";

pub async fn run_loop(state: Shared) {
    let http = client();
    let mut offset: i64 = 0;
    let mut connected = false;
    // A token Telegram rejected is not tried again until it changes.
    let mut rejected: Option<String> = None;
    loop {
        let tg = state.config().telegram;
        if !tg.enabled
            || tg.bot_token.is_empty()
            || rejected.as_deref() == Some(tg.bot_token.as_str())
        {
            tokio::time::sleep(Duration::from_secs(10)).await;
            continue;
        }
        rejected = None;
        let res = http
            .get(format!(
                "https://api.telegram.org/bot{}/getUpdates",
                tg.bot_token.trim()
            ))
            .query(&[("timeout", "45"), ("offset", &offset.to_string())])
            .send()
            .await;
        let updates = match res {
            Ok(r) => r.json::<Value>().await.ok(),
            // The error would print the URL, which carries the token.
            Err(e) => Some(json!({ "ok": false, "description": e.without_url().to_string() })),
        };
        let Some(list) = updates
            .as_ref()
            .and_then(|u| u.get("result"))
            .and_then(Value::as_array)
        else {
            let code = updates.as_ref().and_then(|u| u["error_code"].as_i64());
            let description = updates
                .as_ref()
                .and_then(|u| u["description"].as_str())
                .unwrap_or("no answer")
                .to_string();
            let error = match code {
                Some(401 | 404) => {
                    rejected = Some(tg.bot_token.clone());
                    anyhow::Error::new(crate::inputs::Rejected(format!(
                        "Telegram rejected the bot token ({description}): get a new one from @BotFather and save"
                    )))
                }
                Some(409) => anyhow::anyhow!(
                    "another client is polling this bot ({description}): quit the other Sentinel or remove the bot's webhook"
                ),
                _ => anyhow::anyhow!("Telegram: {description}"),
            };
            crate::inputs::set_failure(&state, STATUS_ID, "Telegram bot", &error);
            connected = false;
            tokio::time::sleep(Duration::from_secs(10)).await;
            continue;
        };
        if !connected {
            connected = true;
            crate::inputs::set_status(&state, STATUS_ID, true, "Connected");
        }
        for u in list {
            offset = offset.max(u["update_id"].as_i64().unwrap_or(0) + 1);
            let (Some(chat), Some(text)) = (
                u.pointer("/message/chat/id").and_then(Value::as_i64),
                u.pointer("/message/text").and_then(Value::as_str),
            ) else {
                continue;
            };
            // Read now, not from `tg`: the long poll may have started before
            // this chat id was added.
            let allowed = state.config().telegram.allowed_chat_ids;
            let reply = if allowed.contains(&chat) {
                handle(&state, chat, text).await
            } else {
                format!("Not authorised. Add chat id {chat} in Sentinel → Settings → Telegram.")
            };
            if !reply.is_empty() {
                send(&state, chat, &reply).await;
            }
        }
    }
}

async fn handle(state: &Shared, chat: i64, text: &str) -> String {
    let text = text.trim();
    let (cmd, rest) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
    let cmd = cmd.split('@').next().unwrap_or(cmd).to_lowercase();
    let rest = rest.trim();
    match cmd.as_str() {
        "/start" | "/help" => HELP.into(),
        "/targets" => state
            .config()
            .targets
            .iter()
            .map(|t| format!("• {} ({})", t.label, t.scope))
            .collect::<Vec<_>>()
            .join("\n"),
        "/overview" => overview(state).await,
        "/todo" if !rest.is_empty() => match state.db.add_todo(rest, "", None, None) {
            Ok(t) => {
                state.emit("todos-changed", ());
                format!("Added todo {}.", t.id)
            }
            Err(e) => format!("Could not add: {e:#}"),
        },
        "/todo" => "Usage: /todo <text>".into(),
        "/todos" => match state.db.list_todos(false) {
            Ok(list) if !list.is_empty() => list
                .iter()
                .map(|t| format!("{} {}", t.id, t.text))
                .collect::<Vec<_>>()
                .join("\n"),
            _ => "No open todos.".into(),
        },
        "/done" => match state.db.find_todo(rest) {
            Ok(Some(mut t)) if !rest.is_empty() => {
                t.done = true;
                match state.db.update_todo(&t) {
                    Ok(_) => {
                        state.emit("todos-changed", ());
                        format!("Done: {}", t.text)
                    }
                    Err(e) => format!("Could not update: {e:#}"),
                }
            }
            _ => format!("No todo {rest}."),
        },
        "/runs" => match state.db.list_runs(10) {
            Ok(runs) if !runs.is_empty() => runs
                .iter()
                .map(|r| {
                    format!(
                        "{} {} {}{} — {}",
                        r.id,
                        r.status,
                        r.repo,
                        r.number.map(|n| format!("#{n}")).unwrap_or_default(),
                        r.prompt.chars().take(60).collect::<String>()
                    )
                })
                .collect::<Vec<_>>()
                .join("\n"),
            _ => "No runs yet.".into(),
        },
        "/run" => start_run(state, chat, rest).await,
        "/reply" => {
            let (id, prompt) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
            let Ok(Some(prev)) = state.db.find_run_prefix(id) else {
                return format!("No run {id}.");
            };
            if prompt.trim().is_empty() {
                return "Usage: /reply <run-id> <text>".into();
            }
            let req = RunRequest {
                target_id: prev.target_id.clone(),
                repo: prev.repo.clone(),
                number: prev.number,
                prompt: prompt.trim().into(),
                source: Source::Telegram { chat_id: chat },
                resume: Some(prev),
            };
            match runner::start(state.clone(), req).await {
                Ok(run) => format!("Continuing run {}.", run.id),
                Err(e) => format!("Could not start: {e:#}"),
            }
        }
        "/allow" => match state.db.find_run_prefix(rest) {
            Ok(Some(run)) if !rest.is_empty() && !run.denials.is_empty() => {
                let rules: Vec<String> = run.denials.iter().map(|d| d.rule.clone()).collect();
                match runner::allow_and_continue(state, &run.id, None).await {
                    Ok(next) => format!(
                        "Allowed {}. Continuing as run {}.",
                        rules.join(", "),
                        next.id
                    ),
                    Err(e) => format!("Could not continue: {e:#}"),
                }
            }
            Ok(Some(run)) if !rest.is_empty() => {
                format!("Run {} has no blocked tool calls.", run.id)
            }
            _ => format!("No run {rest}."),
        },
        "/stop" => match state.db.find_run_prefix(rest) {
            Ok(Some(run)) if runner::stop(state, &run.id).await => format!("Stopping {}.", run.id),
            _ => format!("No running run {rest}."),
        },
        "/log" => match state.db.find_run_prefix(rest) {
            Ok(Some(run)) => match run.result {
                Some(r) => format!("{} {}\n\n{r}", run.id, run.status),
                None => {
                    let events = state.db.events(&run.id).unwrap_or_default();
                    let tail: Vec<String> = events
                        .iter()
                        .rev()
                        .take(8)
                        .rev()
                        .map(|e| format!("[{}] {}", e.kind, e.text))
                        .collect();
                    format!("{} {}\n\n{}", run.id, run.status, tail.join("\n"))
                }
            },
            _ => format!("No run {rest}."),
        },
        _ => format!("Unknown command.\n\n{HELP}"),
    }
}

async fn start_run(state: &Shared, chat: i64, rest: &str) -> String {
    let (spec, prompt) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
    let (repo, number) = match spec.split_once('#') {
        Some((r, n)) => match n.parse::<i64>() {
            Ok(n) => (r, Some(n)),
            Err(_) => return "Usage: /run owner/repo[#123] <request>".into(),
        },
        None => (spec, None),
    };
    if !repo.contains('/') || prompt.trim().is_empty() {
        return "Usage: /run owner/repo[#123] <request>".into();
    }
    let Some(target) = state.target_for_repo(repo) else {
        return format!("No target covers {repo}.");
    };
    let req = RunRequest {
        target_id: target.id,
        repo: repo.into(),
        number,
        prompt: prompt.trim().into(),
        source: Source::Telegram { chat_id: chat },
        resume: None,
    };
    match runner::start(state.clone(), req).await {
        Ok(run) => format!("Started run {}. I'll message you when it finishes.", run.id),
        Err(e) => format!("Could not start: {e:#}"),
    }
}

async fn overview(state: &Shared) -> String {
    let Ok(gh) = state.gh().await else {
        return "GitHub is not connected.".into();
    };
    let mut out = Vec::new();
    for t in state.config().targets {
        match gh.overview(&t).await {
            Ok(o) => {
                let open_issues = if o.views.is_empty() {
                    format!("Unassigned: {}", o.unassigned.len())
                } else {
                    o.views
                        .iter()
                        .map(|v| format!("{}: {}", v.title, v.items.len()))
                        .collect::<Vec<_>>()
                        .join(" · ")
                };
                out.push(format!(
                    "■ {}\nReviews: {} · My PRs: {} · Assigned: {} · Mentions: {} · {open_issues}",
                    t.label,
                    o.reviews.len(),
                    o.my_prs.len(),
                    o.assigned.len(),
                    o.mentioned.len()
                ));
                for i in o.reviews.iter().chain(o.assigned.iter()).take(6) {
                    out.push(format!("  {}#{} {}", i.repo, i.number, i.title));
                }
            }
            Err(e) => out.push(format!("■ {} — error: {e:#}", t.label)),
        }
    }
    if out.is_empty() {
        "No targets configured.".into()
    } else {
        out.join("\n")
    }
}
