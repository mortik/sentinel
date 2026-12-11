use crate::db::{Run, Source};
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
Reply to a run's message to continue it, or use its buttons
/schedules — scheduled runs and when they run next
/schedule <name> — run a schedule now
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

/// The text Sentinel's reply prompt starts with; an answer to that message
/// continues the run named after it.
const REPLY_PROMPT: &str = "Reply to run ";

pub enum Button {
    /// Sends the command back as if it had been typed.
    Command(String, String),
    Link(String, String),
}

impl Button {
    pub fn command(label: &str, command: impl Into<String>) -> Self {
        Self::Command(label.into(), command.into())
    }

    pub fn link(label: &str, url: &str) -> Self {
        Self::Link(label.into(), url.into())
    }
}

#[derive(Default)]
pub struct Reply {
    pub text: String,
    pub buttons: Vec<Vec<Button>>,
    force_reply: bool,
}

impl Reply {
    pub fn new(text: impl Into<String>, buttons: Vec<Vec<Button>>) -> Self {
        Self {
            text: text.into(),
            buttons,
            force_reply: false,
        }
    }

    fn markup(&self) -> Option<Value> {
        if self.force_reply {
            return Some(json!({ "force_reply": true, "input_field_placeholder": "Your reply" }));
        }
        if self.buttons.is_empty() {
            return None;
        }
        let rows: Vec<Vec<Value>> = self
            .buttons
            .iter()
            .map(|row| {
                row.iter()
                    .filter_map(|b| match b {
                        Button::Command(label, data) => {
                            Some(json!({ "text": label, "callback_data": data }))
                        }
                        // Telegram refuses the whole message over a link button
                        // that is not http(s).
                        Button::Link(label, url) if url.starts_with("http") => {
                            Some(json!({ "text": label, "url": url }))
                        }
                        Button::Link(..) => None,
                    })
                    .collect::<Vec<_>>()
            })
            .filter(|row| !row.is_empty())
            .collect();
        if rows.is_empty() {
            return None;
        }
        Some(json!({ "inline_keyboard": rows }))
    }
}

impl From<String> for Reply {
    fn from(text: String) -> Self {
        Self::new(text, Vec::new())
    }
}

impl From<&str> for Reply {
    fn from(text: &str) -> Self {
        Self::new(text, Vec::new())
    }
}

/// The actions that fit a run in its current state.
pub fn run_buttons(run: &Run) -> Vec<Vec<Button>> {
    let id = &run.id;
    let mut first = Vec::new();
    if !run.denials.is_empty() {
        first.push(Button::command(
            "✅ Allow & continue",
            format!("/allow {id}"),
        ));
    }
    if matches!(run.status.as_str(), "running" | "queued") {
        first.push(Button::command("⏹ Stop", format!("/stop {id}")));
    } else {
        first.push(Button::command("💬 Reply", format!("/answer {id}")));
    }
    vec![
        first,
        vec![
            Button::command("📜 Log", format!("/log {id}")),
            Button::command("📋 Runs", "/runs"),
        ],
    ]
}

pub async fn send(state: &Shared, chat_id: i64, reply: &Reply) {
    let token = state.config().telegram.bot_token;
    if token.is_empty() || reply.text.is_empty() {
        return;
    }
    let parts = chunks(&reply.text, 4000);
    let last = parts.len() - 1;
    for (i, part) in parts.into_iter().enumerate() {
        let mut body =
            json!({ "chat_id": chat_id, "text": part, "disable_web_page_preview": true });
        if i == last
            && let Some(markup) = reply.markup()
        {
            body["reply_markup"] = markup;
        }
        let _ = client()
            .post(format!("https://api.telegram.org/bot{token}/sendMessage"))
            .json(&body)
            .send()
            .await;
    }
}

pub async fn broadcast(state: &Shared, reply: &Reply) {
    let tg = state.config().telegram;
    if !tg.enabled || !state.is_idle().await {
        return;
    }
    for chat in tg.allowed_chat_ids {
        send(state, chat, reply).await;
    }
}

/// Key of the bot's entry in the input status map.
pub const STATUS_ID: &str = "telegram";

async fn answer_callback(token: &str, id: &str) {
    let _ = client()
        .post(format!(
            "https://api.telegram.org/bot{token}/answerCallbackQuery"
        ))
        .json(&json!({ "callback_query_id": id }))
        .send()
        .await;
}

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
            let (chat, command) = if let Some(cb) = u.get("callback_query") {
                answer_callback(tg.bot_token.trim(), cb["id"].as_str().unwrap_or("")).await;
                (
                    cb.pointer("/message/chat/id").and_then(Value::as_i64),
                    cb["data"].as_str().map(String::from),
                )
            } else {
                let text = u.pointer("/message/text").and_then(Value::as_str);
                let answering = u
                    .pointer("/message/reply_to_message/text")
                    .and_then(Value::as_str)
                    .and_then(|t| t.strip_prefix(REPLY_PROMPT))
                    .and_then(|t| t.split_whitespace().next());
                (
                    u.pointer("/message/chat/id").and_then(Value::as_i64),
                    text.map(|t| match answering {
                        Some(id) if !t.starts_with('/') => format!("/reply {id} {t}"),
                        _ => t.to_string(),
                    }),
                )
            };
            let (Some(chat), Some(command)) = (chat, command) else {
                continue;
            };
            // Read now, not from `tg`: the long poll may have started before
            // this chat id was added.
            let allowed = state.config().telegram.allowed_chat_ids;
            let reply = if allowed.contains(&chat) {
                handle(&state, chat, &command).await
            } else {
                format!("Not authorised. Add chat id {chat} in Sentinel → Settings → Telegram.")
                    .into()
            };
            send(&state, chat, &reply).await;
        }
    }
}

async fn handle(state: &Shared, chat: i64, text: &str) -> Reply {
    let text = text.trim();
    let (cmd, rest) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
    let cmd = cmd.split('@').next().unwrap_or(cmd).to_lowercase();
    let rest = rest.trim();
    match cmd.as_str() {
        "/start" | "/help" => Reply::new(
            HELP,
            vec![vec![
                Button::command("📋 Runs", "/runs"),
                Button::command("🗂 Overview", "/overview"),
                Button::command("☑️ Todos", "/todos"),
            ]],
        ),
        "/schedules" => {
            let cfg = state.config();
            if cfg.schedules.is_empty() {
                "No schedules. Add them in Sentinel → Schedules.".into()
            } else {
                let status = crate::scheduler::status(state);
                Reply::new(
                    cfg.schedules
                        .iter()
                        .map(|s| {
                            let next = status
                                .get(&s.id)
                                .and_then(|st| st.next_at.as_deref())
                                .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok())
                                .map(|t| {
                                    t.with_timezone(&chrono::Local)
                                        .format("%a %H:%M")
                                        .to_string()
                                });
                            format!(
                                "• {}{}",
                                s.name,
                                match (s.enabled, next) {
                                    (false, _) => " — paused".to_string(),
                                    (true, Some(n)) => format!(" — next {n}"),
                                    (true, None) => String::new(),
                                }
                            )
                        })
                        .collect::<Vec<_>>()
                        .join("\n"),
                    cfg.schedules
                        .iter()
                        .take(8)
                        .map(|s| {
                            vec![Button::command(
                                &format!("▶️ {}", s.name),
                                format!("/schedule {}", s.name),
                            )]
                        })
                        .collect(),
                )
            }
        }
        "/schedule" => {
            let wanted = rest.to_lowercase();
            match state
                .config()
                .schedules
                .into_iter()
                .find(|s| !wanted.is_empty() && s.name.to_lowercase() == wanted)
            {
                Some(s) => match crate::scheduler::start(state, &s).await {
                    Ok(run) => format!("Started {} as run {}.", s.name, run.id).into(),
                    Err(e) => format!("Could not start {}: {e:#}", s.name).into(),
                },
                None => "Usage: /schedule <name> (see /schedules)".into(),
            }
        }
        "/targets" => state
            .config()
            .targets
            .iter()
            .map(|t| format!("• {} ({})", t.label, t.scope))
            .collect::<Vec<_>>()
            .join("\n")
            .into(),
        "/overview" => overview(state).await.into(),
        "/todo" if !rest.is_empty() => match state.db.add_todo(rest, "", None, None, None) {
            Ok(t) => {
                state.emit("todos-changed", ());
                Reply::new(
                    format!("Added todo {}.", t.id),
                    vec![vec![
                        Button::command("✔️ Done", format!("/done {}", t.id)),
                        Button::command("☑️ Todos", "/todos"),
                    ]],
                )
            }
            Err(e) => format!("Could not add: {e:#}").into(),
        },
        "/todo" => "Usage: /todo <text>".into(),
        "/todos" => match state.db.list_todos(false) {
            Ok(list) if !list.is_empty() => Reply::new(
                list.iter()
                    .map(|t| format!("{} {}", t.id, t.text))
                    .collect::<Vec<_>>()
                    .join("\n"),
                list.iter()
                    .take(10)
                    .map(|t| {
                        vec![Button::command(
                            &format!("✔️ {}", t.text.chars().take(40).collect::<String>()),
                            format!("/done {}", t.id),
                        )]
                    })
                    .collect(),
            ),
            _ => "No open todos.".into(),
        },
        "/done" => match state.db.find_todo(rest) {
            Ok(Some(mut t)) if !rest.is_empty() => {
                t.done = true;
                match state.db.update_todo(&t) {
                    Ok(_) => {
                        state.emit("todos-changed", ());
                        format!("Done: {}", t.text).into()
                    }
                    Err(e) => format!("Could not update: {e:#}").into(),
                }
            }
            _ => format!("No todo {rest}.").into(),
        },
        "/runs" => match state.db.list_runs(10) {
            Ok(runs) if !runs.is_empty() => Reply::new(
                runs.iter()
                    .map(|r| {
                        format!(
                            "{} {}{} {}{} — {}",
                            r.id,
                            r.status,
                            if r.denials.is_empty() {
                                ""
                            } else {
                                " · needs approval"
                            },
                            r.repo,
                            r.number.map(|n| format!("#{n}")).unwrap_or_default(),
                            r.prompt.chars().take(60).collect::<String>()
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n"),
                runs.iter()
                    .map(|r| {
                        let label = format!(
                            "📜 {}{}",
                            r.repo.rsplit('/').next().unwrap_or(&r.repo),
                            r.number.map(|n| format!("#{n}")).unwrap_or_default()
                        );
                        let mut row = vec![Button::command(&label, format!("/log {}", r.id))];
                        if !r.denials.is_empty() {
                            row.push(Button::command("✅ Allow", format!("/allow {}", r.id)));
                        }
                        if matches!(r.status.as_str(), "running" | "queued") {
                            row.push(Button::command("⏹ Stop", format!("/stop {}", r.id)));
                        }
                        row
                    })
                    .collect(),
            ),
            _ => "No runs yet.".into(),
        },
        "/answer" => match state.db.find_run_prefix(rest) {
            Ok(Some(run)) if !rest.is_empty() => Reply {
                text: format!("{REPLY_PROMPT}{} — what should Claude do next?", run.id),
                force_reply: true,
                ..Reply::default()
            },
            _ => format!("No run {rest}.").into(),
        },
        "/run" => start_run(state, chat, rest).await,
        "/reply" => {
            let (id, prompt) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
            let Ok(Some(prev)) = state.db.find_run_prefix(id) else {
                return format!("No run {id}.").into();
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
                context: None,
            };
            match runner::start(state.clone(), req).await {
                Ok(run) => Reply::new(format!("Continuing run {}.", run.id), run_buttons(&run)),
                Err(e) => format!("Could not start: {e:#}").into(),
            }
        }
        "/allow" => match state.db.find_run_prefix(rest) {
            Ok(Some(run)) if !rest.is_empty() && !run.denials.is_empty() => {
                let rules: Vec<String> = run.denials.iter().map(|d| d.rule.clone()).collect();
                match runner::allow_and_continue(state, &run.id, None).await {
                    Ok(next) => Reply::new(
                        format!(
                            "Allowed {}. Continuing as run {}.",
                            rules.join(", "),
                            next.id
                        ),
                        run_buttons(&next),
                    ),
                    Err(e) => format!("Could not continue: {e:#}").into(),
                }
            }
            Ok(Some(run)) if !rest.is_empty() => {
                format!("Run {} has no blocked tool calls.", run.id).into()
            }
            _ => format!("No run {rest}.").into(),
        },
        "/stop" => match state.db.find_run_prefix(rest) {
            Ok(Some(run)) if runner::stop(state, &run.id).await => {
                format!("Stopping {}.", run.id).into()
            }
            _ => format!("No running run {rest}.").into(),
        },
        "/log" => match state.db.find_run_prefix(rest) {
            Ok(Some(run)) => {
                let text = match &run.result {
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
                };
                Reply::new(text, run_buttons(&run))
            }
            _ => format!("No run {rest}.").into(),
        },
        _ => format!("Unknown command.\n\n{HELP}").into(),
    }
}

async fn start_run(state: &Shared, chat: i64, rest: &str) -> Reply {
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
        return format!("No target covers {repo}.").into();
    };
    let req = RunRequest {
        target_id: target.id,
        repo: repo.into(),
        number,
        prompt: prompt.trim().into(),
        source: Source::Telegram { chat_id: chat },
        resume: None,
        context: None,
    };
    match runner::start(state.clone(), req).await {
        Ok(run) => Reply::new(
            format!("Started run {}. I'll message you when it finishes.", run.id),
            run_buttons(&run),
        ),
        Err(e) => format!("Could not start: {e:#}").into(),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Denial;

    fn commands(buttons: &[Vec<Button>]) -> Vec<&str> {
        buttons
            .iter()
            .flatten()
            .filter_map(|b| match b {
                Button::Command(_, data) => Some(data.as_str()),
                Button::Link(..) => None,
            })
            .collect()
    }

    fn run(status: &str, blocked: bool) -> Run {
        let mut run: Run = serde_json::from_value(json!({
            "id": "abc", "targetId": "t", "repo": "o/r", "number": 1, "prompt": "p",
            "source": { "kind": "dashboard" }, "status": status, "createdAt": "now",
            "denials": []
        }))
        .unwrap();
        if blocked {
            run.denials.push(Denial {
                tool: "Bash".into(),
                rule: "Bash(git push *)".into(),
                detail: "Bash git push".into(),
            });
        }
        run
    }

    #[test]
    fn blocked_run_offers_allow_and_reply() {
        assert_eq!(
            commands(&run_buttons(&run("done", true))),
            ["/allow abc", "/answer abc", "/log abc", "/runs"]
        );
    }

    #[test]
    fn running_run_offers_stop() {
        assert_eq!(
            commands(&run_buttons(&run("running", false))),
            ["/stop abc", "/log abc", "/runs"]
        );
    }

    #[test]
    fn non_http_links_are_dropped() {
        let reply = Reply::new("x", vec![vec![Button::link("Open", "slack://channel")]]);
        assert!(reply.markup().is_none());
    }
}
