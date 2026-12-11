mod appsignal;
mod calendar;
mod claude;
mod config;
mod db;
mod github;
mod google;
mod idle;
mod inputs;
mod local;
mod poller;
mod runner;
mod scheduler;
mod sessions;
mod state;
mod stats;
mod telegram;
mod terminal;
mod topics;
mod watch;

use config::Config;
use db::{InboxItem, Run, RunEvent, Source, Todo};
use github::Overview;
use runner::RunRequest;
use serde_json::Value;
use state::{AppState, Shared};
use std::sync::Arc;
use tauri::{Manager, State};

type CmdResult<T> = Result<T, String>;

fn err(e: impl std::fmt::Display) -> String {
    format!("{e:#}")
}

#[tauri::command]
fn get_config(state: State<'_, Shared>) -> Config {
    state.config()
}

#[tauri::command]
async fn save_config(state: State<'_, Shared>, config: Config) -> CmdResult<Config> {
    state.save_config(config).await.map_err(err)?;
    Ok(state.config())
}

/// Saved on its own so switching themes never commits unsaved settings edits.
#[tauri::command]
async fn set_theme(state: State<'_, Shared>, theme: String) -> CmdResult<()> {
    let mut cfg = state.config();
    cfg.theme = theme;
    state.save_config(cfg).await.map_err(err)
}

#[tauri::command]
async fn get_viewer(state: State<'_, Shared>) -> CmdResult<String> {
    state.viewer().await.map_err(|e| format!("{e:#}"))
}

#[tauri::command]
async fn github_status(state: State<'_, Shared>) -> CmdResult<github::Status> {
    Ok(state.github_status().await)
}

#[tauri::command]
async fn get_overview(state: State<'_, Shared>, target_id: String) -> CmdResult<Overview> {
    let target = state.require_target(&target_id).map_err(err)?;
    state::sector_overview(state.inner(), &target)
        .await
        .map_err(err)
}

/// Your activity in a sector over the last `days`, and the `days` before.
#[tauri::command]
async fn sector_stats(
    state: State<'_, Shared>,
    target_id: String,
    days: i64,
) -> CmdResult<stats::Stats> {
    let target = state.require_target(&target_id).map_err(err)?;
    let gh = state.gh().await.map_err(err)?;
    let login = state.viewer().await.map_err(err)?;
    let mut out = stats::fetch(&gh, &login, &target, days.clamp(1, 365))
        .await
        .map_err(err)?;
    out.runs = state.db.runs_since(&target.id, &out.since).map_err(err)?;
    Ok(out)
}

/// Today's events from Google Calendar, if connected, and every iCal feed.
#[tauri::command]
async fn calendar_today(state: State<'_, Shared>) -> CmdResult<calendar::Today> {
    let cfg = state.config();
    let http = reqwest::Client::new();
    let mut out = calendar::Today::default();
    if let Some(session) = google::session(&state.data_dir) {
        match google::today(
            &http,
            &session,
            &cfg.google_client_id,
            &cfg.google_client_secret,
            &cfg.google_calendars,
        )
        .await
        {
            Ok(google) => out = google,
            Err(e) => out.errors.push(err(e)),
        }
    }
    for (i, feed) in cfg.calendars.iter().enumerate() {
        if feed.url.trim().is_empty() {
            continue;
        }
        match calendar::today(&http, feed).await {
            Ok(events) => calendar::merge(&mut out.events, events),
            Err(e) => {
                let name = match feed.name.trim() {
                    "" => format!("Calendar {}", i + 1),
                    name => name.to_string(),
                };
                out.errors.push(format!("{name}: {}", err(e)));
            }
        }
    }
    calendar::sort(&mut out.events);
    Ok(out)
}

/// A sector's header picture as a data URL, so it can come from anywhere on
/// disk. Falls back to the global picture when the sector has none; a sector
/// set to `builtin` always gets the built-in scene.
#[tauri::command]
fn header_image(state: State<'_, Shared>, target_id: Option<String>) -> CmdResult<Option<String>> {
    use base64::Engine;
    let cfg = state.config();
    let own = target_id
        .and_then(|id| {
            cfg.targets
                .iter()
                .find(|t| t.id == id)
                .map(|t| t.header_image.trim().to_string())
        })
        .unwrap_or_default();
    if own == config::BUILTIN_HEADER {
        return Ok(None);
    }
    let path = if own.is_empty() {
        cfg.header_image.trim().to_string()
    } else {
        own
    };
    if path.is_empty() {
        return Ok(None);
    }
    let path = config::expand_home(&path);
    let mime = match path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("png") => "image/png",
        Some("webp") => "image/webp",
        Some("gif") => "image/gif",
        Some("avif") => "image/avif",
        Some("svg") => "image/svg+xml",
        _ => {
            return Err("The header image must be a JPEG, PNG, WebP, GIF, AVIF or SVG file".into());
        }
    };
    let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(Some(format!(
        "data:{mime};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    )))
}

/// Lets the user choose a picture; returns its path, or None when cancelled.
#[tauri::command]
async fn pick_image(app: tauri::AppHandle) -> Option<String> {
    use tauri_plugin_dialog::DialogExt;
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .set_title("Choose a header image")
        .add_filter(
            "Images",
            &["jpg", "jpeg", "png", "webp", "gif", "avif", "svg"],
        )
        .pick_file(move |file| {
            let _ = tx.send(file);
        });
    rx.await
        .ok()
        .flatten()
        .and_then(|f| f.into_path().ok())
        .map(|p| p.display().to_string())
}

/// Lets the user choose a folder; returns its path, or None when cancelled.
#[tauri::command]
async fn pick_folder(app: tauri::AppHandle, title: String) -> Option<String> {
    use tauri_plugin_dialog::DialogExt;
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .set_title(title)
        .pick_folder(move |dir| {
            let _ = tx.send(dir);
        });
    rx.await
        .ok()
        .flatten()
        .and_then(|f| f.into_path().ok())
        .map(|p| p.display().to_string())
}

/// The signed-in Google address, if any.
#[tauri::command]
fn google_status(state: State<'_, Shared>) -> Option<String> {
    google::session(&state.data_dir).map(|s| s.email)
}

#[tauri::command]
async fn google_connect(
    app: tauri::AppHandle,
    state: State<'_, Shared>,
    client_id: String,
    client_secret: String,
) -> CmdResult<String> {
    use tauri_plugin_opener::OpenerExt;
    google::connect(
        &reqwest::Client::new(),
        &state.data_dir,
        &client_id,
        &client_secret,
        |url| {
            app.opener()
                .open_url(url, None::<&str>)
                .map_err(|e| anyhow::anyhow!("{e}"))
        },
    )
    .await
    .map_err(err)
}

#[tauri::command]
async fn google_disconnect(state: State<'_, Shared>) -> CmdResult<()> {
    google::disconnect(&reqwest::Client::new(), &state.data_dir)
        .await
        .map_err(err)
}

#[tauri::command]
async fn google_calendars(state: State<'_, Shared>) -> CmdResult<Vec<google::CalendarInfo>> {
    let cfg = state.config();
    let session =
        google::session(&state.data_dir).ok_or_else(|| "Not connected to Google".to_string())?;
    google::calendars(
        &reqwest::Client::new(),
        &session,
        &cfg.google_client_id,
        &cfg.google_client_secret,
    )
    .await
    .map_err(err)
}

#[tauri::command]
async fn local_repos(
    state: State<'_, Shared>,
    target_id: String,
) -> CmdResult<Vec<local::LocalRepo>> {
    let target = state.require_target(&target_id).map_err(err)?;
    Ok(local::scan(&target).await)
}

#[tauri::command]
async fn delete_gone_branches(
    state: State<'_, Shared>,
    target_id: String,
    repo: String,
    branches: Vec<String>,
) -> CmdResult<Vec<String>> {
    let target = state.require_target(&target_id).map_err(err)?;
    local::delete_gone(&target, &repo, &branches)
        .await
        .map_err(err)
}

#[tauri::command]
async fn owner_meta(state: State<'_, Shared>, owner: String) -> CmdResult<github::OwnerMeta> {
    let gh = state.gh().await.map_err(|e| format!("{e:#}"))?;
    gh.owner_meta(&owner).await.map_err(|e| format!("{e:#}"))
}

#[tauri::command]
fn list_inbox(state: State<'_, Shared>, include_done: bool) -> CmdResult<Vec<InboxItem>> {
    state.db.list_inbox(include_done, 500).map_err(err)
}

#[tauri::command]
fn schedule_status(
    state: State<'_, Shared>,
) -> std::collections::HashMap<String, scheduler::ScheduleStatus> {
    scheduler::status(state.inner())
}

#[tauri::command]
async fn run_schedule(state: State<'_, Shared>, id: String) -> CmdResult<Run> {
    let schedule = state
        .config()
        .schedules
        .into_iter()
        .find(|s| s.id == id)
        .ok_or("unknown schedule")?;
    scheduler::start(state.inner(), &schedule)
        .await
        .map_err(err)
}

#[tauri::command]
async fn inbox_context(state: State<'_, Shared>, id: String) -> CmdResult<String> {
    inputs::run_context(state.inner(), &id).await.map_err(err)
}

#[tauri::command]
fn set_inbox_state(
    state: State<'_, Shared>,
    ids: Vec<String>,
    read: Option<bool>,
    done: Option<bool>,
) -> CmdResult<()> {
    state.db.set_inbox_state(&ids, read, done).map_err(err)?;
    state.emit("inbox-changed", ());
    Ok(())
}

#[tauri::command]
fn input_status(
    state: State<'_, Shared>,
) -> std::collections::HashMap<String, inputs::InputStatus> {
    state.input_status.lock().unwrap().clone()
}

#[tauri::command]
async fn appsignal_apps(token: String) -> CmdResult<Vec<appsignal::AppChoice>> {
    appsignal::list_apps(&token)
        .await
        .map_err(|e| format!("{e:#}"))
}

#[tauri::command]
async fn test_input(
    state: State<'_, Shared>,
    input: config::Input,
) -> CmdResult<inputs::TestResult> {
    inputs::test(state.inner(), &input)
        .await
        .map_err(|e| format!("{e:#}"))
}

#[tauri::command]
fn list_todos(state: State<'_, Shared>, include_done: bool) -> CmdResult<Vec<Todo>> {
    state.db.list_todos(include_done).map_err(err)
}

#[tauri::command]
fn add_todo(
    state: State<'_, Shared>,
    text: String,
    notes: Option<String>,
    target_id: Option<String>,
    link: Option<String>,
    epic: Option<String>,
) -> CmdResult<Todo> {
    if text.trim().is_empty() {
        return Err("a todo needs text".into());
    }
    let todo = state
        .db
        .add_todo(
            &text,
            notes.as_deref().unwrap_or(""),
            target_id.as_deref(),
            link.as_deref(),
            epic.as_deref(),
        )
        .map_err(err)?;
    state.emit("todos-changed", ());
    Ok(todo)
}

#[tauri::command]
fn update_todo(state: State<'_, Shared>, todo: Todo) -> CmdResult<Todo> {
    let todo = state.db.update_todo(&todo).map_err(err)?;
    state.emit("todos-changed", ());
    Ok(todo)
}

#[tauri::command]
fn delete_todo(state: State<'_, Shared>, id: String) -> CmdResult<()> {
    state.db.delete_todo(&id).map_err(err)?;
    state.emit("todos-changed", ());
    Ok(())
}

/// Turns a todo that outgrew the list into a GitHub issue and closes it. A
/// todo of an epic becomes one of its sub-issues.
#[tauri::command]
async fn promote_todo(state: State<'_, Shared>, id: String, repo: String) -> CmdResult<Todo> {
    let mut todo = state
        .db
        .find_todo(&id)
        .map_err(err)?
        .ok_or("unknown todo")?;
    let gh = state.gh().await.map_err(|e| format!("{e:#}"))?;
    let url = gh
        .create_issue(&repo, &todo.text, &todo.notes)
        .await
        .map_err(|e| format!("{e:#}"))?;
    todo.link = Some(url.clone());
    todo.done = true;
    let todo = state.db.update_todo(&todo).map_err(err)?;
    state.emit("todos-changed", ());
    if let Some((epic_repo, number)) = todo.epic.as_deref().and_then(github::issue_ref) {
        gh.add_sub_issue(&epic_repo, number, &url)
            .await
            .map_err(|e| format!("Created {url}, but could not add it to the epic: {e:#}"))?;
    }
    Ok(todo)
}

#[tauri::command]
fn get_topics(state: State<'_, Shared>) -> CmdResult<topics::Topics> {
    topics::load(state.inner()).map_err(err)
}

#[tauri::command]
fn set_topics(state: State<'_, Shared>, topics: topics::Topics) -> CmdResult<()> {
    topics::save(state.inner(), &topics).map_err(err)
}

/// Creates an issue, as a sub-issue of `epic` (its web address) when given.
#[tauri::command]
async fn create_issue(
    state: State<'_, Shared>,
    repo: String,
    title: String,
    epic: Option<String>,
) -> CmdResult<String> {
    let gh = state.gh().await.map_err(err)?;
    let url = gh.create_issue(&repo, &title, "").await.map_err(err)?;
    if let Some((epic_repo, number)) = epic.as_deref().and_then(github::issue_ref) {
        gh.add_sub_issue(&epic_repo, number, &url)
            .await
            .map_err(|e| format!("Created {url}, but could not add it to the epic: {e:#}"))?;
    }
    Ok(url)
}

/// An epic with everything below it.
#[tauri::command]
async fn get_epic(
    state: State<'_, Shared>,
    repo: String,
    number: i64,
) -> CmdResult<github::EpicTree> {
    let gh = state.gh().await.map_err(err)?;
    gh.epic_tree(&repo, number).await.map_err(err)
}

/// Every sector's open epics, as (sector id, epics). A sector that fails is
/// left out unless all of them do.
#[tauri::command]
async fn list_epics(state: State<'_, Shared>) -> CmdResult<Vec<(String, Vec<github::Item>)>> {
    let gh = state.gh().await.map_err(err)?;
    let mut out = Vec::new();
    let mut failed = None;
    for target in state.config().targets {
        match gh.sector_epics(&target).await {
            Ok(epics) => out.push((target.id, epics)),
            Err(e) => failed = Some(err(e)),
        }
    }
    match failed {
        Some(e) if out.is_empty() => Err(e),
        _ => Ok(out),
    }
}

#[tauri::command]
async fn get_releases(
    state: State<'_, Shared>,
    target_id: String,
) -> CmdResult<Vec<github::RepoReleases>> {
    let target = state.require_target(&target_id).map_err(err)?;
    let gh = state.gh().await.map_err(|e| format!("{e:#}"))?;
    gh.releases(&target).await.map_err(|e| format!("{e:#}"))
}

#[tauri::command]
async fn get_dependabot(
    state: State<'_, Shared>,
    target_id: String,
) -> CmdResult<Vec<github::Item>> {
    let target = state.require_target(&target_id).map_err(err)?;
    let gh = state.gh().await.map_err(|e| format!("{e:#}"))?;
    gh.dependabot(&target).await.map_err(|e| format!("{e:#}"))
}

#[tauri::command]
async fn list_runs(state: State<'_, Shared>) -> CmdResult<Vec<Run>> {
    let mut runs = state.db.list_runs(100).map_err(err)?;
    for run in &mut runs {
        if runner::forget_missing_worktree(state.inner(), run).await {
            run.worktree = None;
        }
    }
    Ok(runs)
}

#[tauri::command]
fn get_run_events(state: State<'_, Shared>, id: String) -> CmdResult<Vec<RunEvent>> {
    state.db.events(&id).map_err(err)
}

#[tauri::command]
async fn start_run(
    state: State<'_, Shared>,
    target_id: String,
    repo: String,
    number: Option<i64>,
    prompt: String,
    context: Option<String>,
) -> CmdResult<Run> {
    let req = RunRequest {
        target_id,
        repo,
        number,
        prompt,
        source: Source::Dashboard,
        resume: None,
        context,
    };
    runner::start(state.inner().clone(), req)
        .await
        .map_err(|e| format!("{e:#}"))
}

#[tauri::command]
async fn reply_run(state: State<'_, Shared>, id: String, prompt: String) -> CmdResult<Run> {
    let prev = state.db.get_run(&id).map_err(err)?.ok_or("unknown run")?;
    let req = RunRequest {
        target_id: prev.target_id.clone(),
        repo: prev.repo.clone(),
        number: prev.number,
        prompt,
        source: Source::Dashboard,
        resume: Some(prev),
        context: None,
    };
    runner::start(state.inner().clone(), req)
        .await
        .map_err(|e| format!("{e:#}"))
}

/// Runs a failed, stopped or interrupted run again in place: it resumes the
/// session when there is one, else starts over with the original request.
#[tauri::command]
async fn retry_run(state: State<'_, Shared>, id: String) -> CmdResult<Run> {
    let prev = state.db.get_run(&id).map_err(err)?.ok_or("unknown run")?;
    let prompt = if prev.session_id.is_some() {
        "The previous attempt ended before it was done. Continue where you stopped.".to_string()
    } else {
        prev.prompt.clone()
    };
    let req = RunRequest {
        target_id: prev.target_id.clone(),
        repo: prev.repo.clone(),
        number: prev.number,
        prompt,
        source: prev.source.clone(),
        resume: Some(prev),
        context: None,
    };
    runner::start(state.inner().clone(), req)
        .await
        .map_err(|e| format!("{e:#}"))
}

/// Adds rules to the run's sector and resumes the session so it can retry.
#[tauri::command]
async fn allow_and_continue(
    state: State<'_, Shared>,
    id: String,
    rules: Vec<String>,
) -> CmdResult<Run> {
    runner::allow_and_continue(state.inner(), &id, Some(rules))
        .await
        .map_err(|e| format!("{e:#}"))
}

/// Continues the run's session interactively in a terminal, in its worktree.
#[tauri::command]
async fn open_terminal(state: State<'_, Shared>, id: String) -> CmdResult<()> {
    let run = state.db.get_run(&id).map_err(err)?.ok_or("unknown run")?;
    let target = state.require_target(&run.target_id).map_err(err)?;
    let dir = run
        .worktree
        .as_deref()
        .map(std::path::PathBuf::from)
        .filter(|d| d.exists())
        .ok_or("the run's worktree is gone")?;
    let cfg = state.config();
    if terminal::show_existing(&cfg.terminal, &dir).await {
        return Ok(());
    }
    let command = terminal::claude_command(&cfg.claude_bin, &target, &run, None, None);
    terminal::open(&cfg.terminal, &dir, &command, &terminal::title(&run))
        .await
        .map_err(|e| format!("{e:#}"))
}

/// The sector's terminal sessions: remembered ones whose worktree still exists,
/// and ones found in its checkouts' worktrees.
#[tauri::command]
async fn terminal_sessions(
    state: State<'_, Shared>,
    target_id: String,
) -> CmdResult<Vec<sessions::TerminalSession>> {
    Ok(sessions::list(state.inner(), &target_id).await)
}

/// Starts a conversation straight in a terminal, in a fresh worktree, or
/// reopens the one already started on the same item.
#[tauri::command]
async fn start_terminal(
    state: State<'_, Shared>,
    target_id: String,
    repo: String,
    number: Option<i64>,
    prompt: String,
) -> CmdResult<String> {
    runner::open_in_terminal(state.inner(), &target_id, &repo, number, &prompt)
        .await
        .map(|dir| dir.to_string_lossy().to_string())
        .map_err(|e| format!("{e:#}"))
}

#[tauri::command]
async fn stop_run(state: State<'_, Shared>, id: String) -> CmdResult<bool> {
    Ok(runner::stop(state.inner(), &id).await)
}

#[tauri::command]
async fn remove_worktree(state: State<'_, Shared>, id: String) -> CmdResult<()> {
    let run = state.db.get_run(&id).map_err(err)?.ok_or("unknown run")?;
    runner::remove_worktree(state.inner(), &run)
        .await
        .map_err(|e| format!("{e:#}"))
}

#[tauri::command]
fn watched_green(state: State<'_, Shared>) -> CmdResult<Vec<String>> {
    Ok(watch::load(state.inner())
        .map_err(err)?
        .into_keys()
        .collect())
}

#[tauri::command]
fn set_watch_green(
    state: State<'_, Shared>,
    url: String,
    repo: String,
    number: i64,
    title: String,
    on: bool,
) -> CmdResult<()> {
    let mut watched = watch::load(state.inner()).map_err(err)?;
    if on {
        watched.insert(
            url,
            watch::WatchedPr {
                repo,
                number,
                title,
            },
        );
    } else {
        watched.remove(&url);
    }
    watch::save(state.inner(), &watched).map_err(err)
}

#[tauri::command]
fn poll_now(state: State<'_, Shared>) {
    state.poke.notify_one();
}

#[tauri::command]
async fn claude_account(state: State<'_, Shared>, config_dir: Option<String>) -> CmdResult<Value> {
    let dir = config_dir.as_deref().and_then(claude::expand);
    claude::auth_status(&state.config().claude_bin, dir.as_deref())
        .await
        .map_err(err)
}

#[tauri::command]
fn login_command(state: State<'_, Shared>, config_dir: String) -> String {
    claude::login_command(
        &state.config().claude_bin,
        claude::expand(&config_dir).as_deref(),
    )
}

/// GUI launches on macOS/Linux get a minimal PATH; borrow the login shell's so
/// `git`, `gh` and `claude` resolve the same way they do in a terminal.
fn inherit_login_path() {
    #[cfg(unix)]
    {
        let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".into());
        if let Ok(out) = std::process::Command::new(shell)
            .args(["-l", "-c", "printf %s \"$PATH\""])
            .output()
        {
            let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if out.status.success() && !path.is_empty() {
                // SAFETY: called once at startup before any other thread exists.
                unsafe { std::env::set_var("PATH", path) };
            }
        }
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    inherit_login_path();
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .setup(|app| {
            let config_dir = app.path().app_config_dir()?;
            let data_dir = app.path().app_data_dir()?;
            let state: Shared =
                Arc::new(AppState::new(app.handle().clone(), config_dir, data_dir)?);
            app.manage(state.clone());
            tauri::async_runtime::spawn(poller::run_loop(state.clone()));
            tauri::async_runtime::spawn(inputs::run_loop(state.clone()));
            tauri::async_runtime::spawn(scheduler::run_loop(state.clone()));
            tauri::async_runtime::spawn(telegram::run_loop(state));
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::Focused(focused) = event
                && let Some(state) = window.try_state::<Shared>()
            {
                state.set_focused(*focused);
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_config,
            save_config,
            set_theme,
            get_viewer,
            local_repos,
            calendar_today,
            google_status,
            header_image,
            pick_image,
            pick_folder,
            terminal_sessions,
            sector_stats,
            google_connect,
            google_disconnect,
            google_calendars,
            delete_gone_branches,
            github_status,
            get_overview,
            owner_meta,
            get_releases,
            get_dependabot,
            list_inbox,
            list_todos,
            add_todo,
            update_todo,
            delete_todo,
            promote_todo,
            get_topics,
            set_topics,
            create_issue,
            get_epic,
            list_epics,
            set_inbox_state,
            inbox_context,
            schedule_status,
            run_schedule,
            input_status,
            test_input,
            appsignal_apps,
            list_runs,
            get_run_events,
            start_run,
            reply_run,
            retry_run,
            allow_and_continue,
            stop_run,
            open_terminal,
            start_terminal,
            remove_worktree,
            poll_now,
            watched_green,
            set_watch_green,
            claude_account,
            login_command,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
