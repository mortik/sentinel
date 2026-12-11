use crate::config::{Target, expand_home};
use crate::db::{self, Denial, Run, Source};
use crate::state::Shared;
use crate::telegram;
use anyhow::{Context, Result, anyhow, bail};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::oneshot;

pub const MARKER: &str = "<!-- sentinel -->";

pub struct RunRequest {
    pub target_id: String,
    pub repo: String,
    pub number: Option<i64>,
    pub prompt: String,
    pub source: Source,
    pub resume: Option<Run>,
    /// Sent after the request on the first turn only.
    pub context: Option<String>,
}

/// Starts a run, or continues `req.resume` in place: a follow-up resumes the
/// same session and worktree, so it stays one run with one log.
pub async fn start(state: Shared, req: RunRequest) -> Result<Run> {
    let target = state.require_target(&req.target_id)?;
    let (run, resume_session, follow_up) = match req.resume {
        Some(mut prev) => {
            if state.stoppers.lock().await.contains_key(&prev.id) {
                bail!("run {} is still running", prev.id);
            }
            prev.status = "queued".into();
            prev.result = None;
            prev.denials.clear();
            prev.finished_at = None;
            prev.source = req.source;
            state.db.update_run(&prev)?;
            log(&state, &prev.id, "directive", &req.prompt);
            let session = prev.session_id.clone();
            (prev, session, Some(req.prompt))
        }
        None => {
            let mut run = db::new_run(&target.id, &req.repo, req.number, &req.prompt, req.source);
            run.context = req.context.filter(|c| !c.trim().is_empty());
            state.db.insert_run(&run)?;
            (run, None, None)
        }
    };
    state.emit("run-updated", run.clone());

    let (tx, rx) = oneshot::channel();
    state.stoppers.lock().await.insert(run.id.clone(), tx);
    let st = state.clone();
    let initial = run.clone();
    tauri::async_runtime::spawn(async move {
        let mut run = initial;
        if let Err(e) = execute(&st, &target, &mut run, resume_session, follow_up, rx).await {
            log(&st, &run.id, "error", &format!("{e:#}"));
            run.status = "failed".into();
            run.result
                .get_or_insert_with(|| format!("Run failed: {e:#}"));
        }
        run.finished_at = Some(chrono::Utc::now().to_rfc3339());
        let _ = st.db.update_run(&run);
        st.stoppers.lock().await.remove(&run.id);
        st.emit("run-updated", run.clone());
        deliver(&st, &run).await;
    });
    Ok(run)
}

pub async fn stop(state: &Shared, id: &str) -> bool {
    match state.stoppers.lock().await.remove(id) {
        Some(tx) => tx.send(()).is_ok(),
        None => false,
    }
}

fn log(state: &Shared, run_id: &str, kind: &str, text: &str) {
    if let Ok(ev) = state.db.add_event(run_id, kind, text) {
        state.emit("run-event", ev);
    }
}

async fn git(dir: &Path, args: &[&str]) -> Result<String> {
    let out = Command::new("git")
        .current_dir(dir)
        .args(args)
        .output()
        .await?;
    if !out.status.success() {
        bail!(
            "git {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Gives a spawned git, gh or claude the Sentinel token and routes GitHub git
/// traffic over HTTPS with gh as credential helper. A checkout cloned over SSH
/// otherwise needs the SSH agent, which a GUI app often cannot reach or which
/// wants an approval nobody is there to give.
fn github_auth(cmd: &mut Command, token: &str) {
    let config = [
        ("url.https://github.com/.insteadOf", "git@github.com:"),
        ("url.https://github.com/.insteadOf", "ssh://git@github.com/"),
        ("credential.https://github.com.helper", ""),
        (
            "credential.https://github.com.helper",
            "!gh auth git-credential",
        ),
    ];
    cmd.env("GH_TOKEN", token)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_CONFIG_COUNT", config.len().to_string());
    for (i, (key, value)) in config.iter().enumerate() {
        cmd.env(format!("GIT_CONFIG_KEY_{i}"), key)
            .env(format!("GIT_CONFIG_VALUE_{i}"), value);
    }
}

async fn git_fetch(dir: &Path, token: &str) -> Result<()> {
    let mut cmd = Command::new("git");
    cmd.current_dir(dir).args(["fetch", "--quiet", "origin"]);
    github_auth(&mut cmd, token);
    let out = cmd.output().await.context("running git fetch")?;
    if !out.status.success() {
        bail!("git fetch: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(())
}

/// The PR's head branch, or None when the number is an issue.
async fn pr_head(state: &Shared, repo: &str, number: i64) -> Option<String> {
    let gh = state.gh().await.ok()?;
    let (owner, name) = repo.split_once('/')?;
    gh.graphql(
        "query($o: String!, $n: String!, $num: Int!) { repository(owner: $o, name: $n) { issueOrPullRequest(number: $num) { ... on PullRequest { headRefName } } } }",
        serde_json::json!({ "o": owner, "n": name, "num": number }),
    )
    .await
    .ok()
    .and_then(|d| d.pointer("/repository/issueOrPullRequest/headRefName").and_then(Value::as_str).map(String::from))
}

/// A worktree of `base` that has `branch` checked out.
async fn worktree_for_branch(base: &Path, branch: &str) -> Option<PathBuf> {
    let list = git(base, &["worktree", "list", "--porcelain"]).await.ok()?;
    let wanted = format!("branch refs/heads/{branch}");
    list.split("\n\n").find_map(|block| {
        let path = block.lines().find_map(|l| l.strip_prefix("worktree "))?;
        block
            .lines()
            .any(|l| l == wanted)
            .then(|| PathBuf::from(path))
            .filter(|p| p.exists())
    })
}

fn is_own_worktree(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.starts_with("sentinel-"))
}

/// `interactive` is a terminal session: it may borrow a PR's worktree even
/// with uncommitted changes, since you are there to see them. Also returns the
/// checkout's setup command when the worktree is new and still needs it.
async fn prepare_worktree(
    state: &Shared,
    target: &Target,
    run: &mut Run,
    token: &str,
    interactive: bool,
) -> Result<(PathBuf, Option<String>)> {
    if let Some(existing) = run
        .worktree
        .as_ref()
        .map(PathBuf::from)
        .filter(|p| p.exists())
    {
        return Ok((existing, None));
    }
    let checkout = target.checkout(&run.repo).unwrap_or_default();
    let base = if checkout.path.trim().is_empty() {
        managed_checkout(state, &run.repo, &run.id, token).await?
    } else {
        checkout.path_buf()
    };
    let head = match run.number {
        Some(n) => pr_head(state, &run.repo, n).await,
        None => None,
    };
    if let Some(head) = &head
        && let Some(existing) = worktree_for_branch(&base, head).await
    {
        let dirty = git(&existing, &["status", "--porcelain"])
            .await
            .map(|out| !out.trim().is_empty())
            .unwrap_or(true);
        let shown = existing.to_string_lossy().to_string();
        if interactive || !dirty {
            run.branch = Some(head.clone());
            log(
                state,
                &run.id,
                "system",
                &format!("Using the existing worktree {shown} on {head}"),
            );
            return Ok((existing, None));
        }
        log(
            state,
            &run.id,
            "system",
            &format!(
                "{shown} has {head} checked out with uncommitted changes; checking the PR out separately"
            ),
        );
    }
    let root = worktree_root(&base, &checkout.worktree_dir).await;
    std::fs::create_dir_all(&root)?;
    let path = root.join(format!("sentinel-{}", run.id));
    let path_s = path.to_string_lossy().to_string();
    // Left over from an earlier attempt of this run that failed while setting
    // up; the path is named after the run, so nothing else lives there.
    if path.exists() {
        let _ = git(&base, &["worktree", "remove", "--force", &path_s]).await;
        if path.exists() {
            std::fs::remove_dir_all(&path)?;
        }
        let _ = git(&base, &["worktree", "prune"]).await;
    }
    if let Err(e) = git_fetch(&base, token).await {
        log(state, &run.id, "error", &format!("{e:#}"));
    }
    let start = if git(&base, &["rev-parse", "--verify", "--quiet", "origin/HEAD"])
        .await
        .is_ok()
    {
        "origin/HEAD"
    } else {
        "HEAD"
    };
    match run.number {
        Some(n) if head.is_some() => {
            git(&base, &["worktree", "add", "--detach", &path_s, start]).await?;
            let checkout_pr = |branch: Option<String>| {
                let mut cmd = Command::new("gh");
                github_auth(&mut cmd, token);
                cmd.current_dir(&path)
                    .args(["pr", "checkout", &n.to_string()]);
                if let Some(b) = branch {
                    cmd.args(["--branch", &b]);
                }
                cmd.output()
            };
            let mut out = checkout_pr(None).await.context("running gh pr checkout")?;
            // git allows a branch in one worktree only; when the PR's branch is
            // already checked out elsewhere, use a local branch that tracks it.
            if !out.status.success()
                && String::from_utf8_lossy(&out.stderr).contains("is already used by worktree")
            {
                out = checkout_pr(Some(format!("sentinel/pr-{n}-{}", run.id)))
                    .await
                    .context("running gh pr checkout")?;
            }
            if !out.status.success() {
                bail!(
                    "gh pr checkout {n}: {}",
                    String::from_utf8_lossy(&out.stderr).trim()
                );
            }
            run.branch = git(&path, &["branch", "--show-current"]).await.ok();
        }
        n => {
            let branch = match n {
                Some(n) => format!("claude/{n}-{}", run.id),
                None => format!("claude/run-{}", run.id),
            };
            git(&base, &["worktree", "add", "-B", &branch, &path_s, start]).await?;
            run.branch = Some(branch);
        }
    }
    log(
        state,
        &run.id,
        "system",
        &format!(
            "Worktree {} on {}",
            path_s,
            run.branch.as_deref().unwrap_or("?")
        ),
    );
    let setup = Some(checkout.setup).filter(|s| !s.trim().is_empty());
    Ok((path, setup))
}

/// Where this repo keeps its worktrees: the configured dir, else the common
/// parent of the linked worktrees it already has, else `.worktrees/`.
pub async fn worktree_root(base: &Path, configured: &str) -> PathBuf {
    let configured = configured.trim();
    if !configured.is_empty() {
        let p = expand_home(configured);
        return if p.is_absolute() { p } else { base.join(p) };
    }
    let listing = git(base, &["worktree", "list", "--porcelain"])
        .await
        .unwrap_or_default();
    let mut parents: HashMap<PathBuf, usize> = HashMap::new();
    let canonical = std::fs::canonicalize(base).unwrap_or_else(|_| base.to_path_buf());
    // The first entry is always the main worktree.
    for line in listing
        .lines()
        .filter(|l| l.starts_with("worktree "))
        .skip(1)
    {
        let p = PathBuf::from(&line["worktree ".len()..]);
        if p == canonical || p.starts_with(canonical.join(".claude")) {
            continue;
        }
        if let Some(parent) = p.parent() {
            *parents.entry(parent.to_path_buf()).or_default() += 1;
        }
    }
    parents
        .into_iter()
        .max_by_key(|(_, n)| *n)
        .map(|(p, _)| p)
        .unwrap_or_else(|| base.join(".worktrees"))
}

/// Runs a checkout's setup or teardown command in a worktree; failures are
/// logged, not fatal, so a broken hook never strands a run or a worktree.
async fn run_hook(state: &Shared, run_id: &str, dir: &Path, command: &str, token: &str) {
    log(
        state,
        run_id,
        "system",
        &format!("Running `{command}` in the worktree"),
    );
    let mut cmd = if cfg!(windows) {
        let mut c = Command::new("cmd");
        c.args(["/C", command]);
        c
    } else {
        let mut c = Command::new(std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into()));
        c.args(["-l", "-c", command]);
        c
    };
    github_auth(&mut cmd, token);
    match cmd.current_dir(dir).stdin(Stdio::null()).output().await {
        Ok(out) => {
            let mut text = String::from_utf8_lossy(&out.stdout).to_string();
            text.push_str(&String::from_utf8_lossy(&out.stderr));
            let tail: String = text
                .lines()
                .rev()
                .take(15)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect::<Vec<_>>()
                .join("\n");
            let kind = if out.status.success() {
                "system"
            } else {
                "error"
            };
            log(
                state,
                run_id,
                kind,
                &format!("`{command}` exited with {}\n{tail}", out.status),
            );
        }
        Err(e) => log(
            state,
            run_id,
            "error",
            &format!("`{command}` could not start: {e}"),
        ),
    }
}

fn managed_path(state: &Shared, repo: &str) -> PathBuf {
    repo.split('/')
        .fold(state.data_dir.join("repos"), |p, part| p.join(part))
}

/// Clones repos without a configured checkout into the app's data dir, over
/// HTTPS with gh as credential helper so GH_TOKEN covers fetch and push.
async fn managed_checkout(
    state: &Shared,
    repo: &str,
    run_id: &str,
    token: &str,
) -> Result<PathBuf> {
    let base = managed_path(state, repo);
    if base.join(".git").exists() {
        return Ok(base);
    }
    log(
        state,
        run_id,
        "system",
        &format!(
            "No local checkout configured for {repo}; cloning it into {}",
            base.display()
        ),
    );
    if let Some(parent) = base.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let helper = "credential.https://github.com.helper=!gh auth git-credential";
    let out = Command::new("git")
        .env("GH_TOKEN", token)
        .args([
            "-c",
            "credential.https://github.com.helper=",
            "-c",
            helper,
            "clone",
            "--quiet",
        ])
        .arg(format!("https://github.com/{repo}.git"))
        .arg(&base)
        .output()
        .await
        .context("running git clone")?;
    if !out.status.success() {
        let _ = std::fs::remove_dir_all(&base);
        bail!(
            "git clone {repo}: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    git(
        &base,
        &["config", "credential.https://github.com.helper", ""],
    )
    .await?;
    git(
        &base,
        &[
            "config",
            "--add",
            "credential.https://github.com.helper",
            "!gh auth git-credential",
        ],
    )
    .await?;
    Ok(base)
}

fn repo_base(state: &Shared, target: &Target, repo: &str) -> PathBuf {
    let checkout = target.checkout(repo).unwrap_or_default();
    if checkout.path.trim().is_empty() {
        managed_path(state, repo)
    } else {
        checkout.path_buf()
    }
}

/// Lets go of a finished run's worktree when its folder no longer exists, so
/// the run stops offering to remove it. Returns whether it was gone.
pub async fn forget_missing_worktree(state: &Shared, run: &Run) -> bool {
    let Some(wt) = run.worktree.as_deref() else {
        return false;
    };
    if Path::new(wt).exists() || matches!(run.status.as_str(), "running" | "queued") {
        return false;
    }
    if is_own_worktree(Path::new(wt))
        && let Some(target) = state.target(&run.target_id)
    {
        let _ = git(
            &repo_base(state, &target, &run.repo),
            &["worktree", "prune"],
        )
        .await;
    }
    log(
        state,
        &run.id,
        "system",
        &format!("Worktree {wt} is already gone"),
    );
    let mut run = run.clone();
    run.worktree = None;
    if state.db.update_run(&run).is_ok() {
        state.emit("run-updated", run);
    }
    true
}

pub async fn remove_worktree(state: &Shared, run: &Run) -> Result<()> {
    let Some(wt) = run.worktree.as_deref() else {
        return Ok(());
    };
    if forget_missing_worktree(state, run).await {
        return Ok(());
    }
    let target = state.require_target(&run.target_id)?;
    if Path::new(wt).starts_with(state.data_dir.join("scratch")) {
        let _ = std::fs::remove_dir_all(wt);
    } else if !is_own_worktree(Path::new(wt)) {
        // A borrowed worktree (the PR's own) is yours; Sentinel only lets go of it.
    } else {
        let checkout = target.checkout(&run.repo).unwrap_or_default();
        let base = repo_base(state, &target, &run.repo);
        if !checkout.teardown.trim().is_empty() && Path::new(wt).exists() {
            let token = state.gh_token().await.unwrap_or_default();
            run_hook(state, &run.id, Path::new(wt), &checkout.teardown, &token).await;
        }
        git(&base, &["worktree", "remove", "--force", wt]).await?;
    }
    let mut run = run.clone();
    run.worktree = None;
    state.db.update_run(&run)?;
    state.emit("run-updated", run);
    Ok(())
}

/// Suggests the narrowest allow rule that would have let the call through.
pub fn suggest_rule(tool: &str, input: &Value) -> String {
    match tool {
        "Bash" => {
            let cmd = input["command"].as_str().unwrap_or_default();
            let words: Vec<&str> = cmd.split_whitespace().take(2).collect();
            match words.as_slice() {
                [first, second, ..]
                    if !second.starts_with('-') && !second.contains(['/', '.', '"', '\'', '$']) =>
                {
                    format!("Bash({first} {second} *)")
                }
                [first, ..] => format!("Bash({first} *)"),
                [] => "Bash".into(),
            }
        }
        "WebFetch" => input["url"]
            .as_str()
            .and_then(|u| u.split("://").nth(1))
            .and_then(|rest| rest.split('/').next())
            .map(|host| format!("WebFetch(domain:{host})"))
            .unwrap_or_else(|| "WebFetch".into()),
        other => other.to_string(),
    }
}

fn parse_denials(result: &Value) -> Vec<Denial> {
    let mut out: Vec<Denial> = Vec::new();
    for d in result["permission_denials"]
        .as_array()
        .into_iter()
        .flatten()
    {
        let tool = d["tool_name"].as_str().unwrap_or("?").to_string();
        let input = &d["tool_input"];
        let rule = suggest_rule(&tool, input);
        if out.iter().any(|x| x.rule == rule) {
            continue;
        }
        out.push(Denial {
            detail: describe_tool(&tool, input),
            tool,
            rule,
        });
    }
    out
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(max).collect::<String>())
    }
}

fn describe_tool(name: &str, input: &Value) -> String {
    let arg = [
        "command",
        "file_path",
        "pattern",
        "url",
        "description",
        "prompt",
    ]
    .iter()
    .find_map(|k| input.get(*k).and_then(Value::as_str))
    .unwrap_or("");
    format!("{name} {}", truncate(arg, 200))
}

fn system_prompt(run: &Run) -> String {
    let reply_to = match &run.source {
        Source::GithubComment { .. } => "posted as a GitHub comment on the issue/PR",
        Source::Telegram { .. } => "sent as a Telegram message",
        Source::Dashboard => "shown in the dashboard",
        Source::Schedule { telegram: true, .. } => {
            "sent to Telegram as a scheduled report, so lead with what matters most"
        }
        Source::Schedule { .. } => "shown in the dashboard as a scheduled report",
    };
    format!(
        "You are running unattended, started from Sentinel. Nobody can answer questions during the run, \
         so make reasonable decisions and state assumptions. Work inside the current directory. \
         Do not push, open pull requests or comment on GitHub unless the request asks for it. \
         When you push and the current branch's name differs from its upstream, push with \
         `git push origin HEAD:<upstream branch>`. \
         End with a concise markdown summary of what you did or found; it will be {reply_to}."
    )
}

/// Scheduled runs are read-only unless their schedule names a mode.
fn permission_mode(target: &Target, run: &Run) -> String {
    match &run.source {
        Source::Schedule {
            permission_mode, ..
        } => permission_mode
            .clone()
            .filter(|m| !m.trim().is_empty())
            .unwrap_or_else(|| "plan".into()),
        _ => target.permission_mode.clone(),
    }
}

/// A new session on an issue or PR gets told where it is.
pub fn initial_prompt(repo: &str, number: Option<i64>, request: &str) -> String {
    match number {
        Some(n) => format!(
            "Context: GitHub issue/PR {repo}#{n} (https://github.com/{repo}/issues/{n}). \
             Read it, its comments and, for a PR, its diff with the `gh` CLI before acting.\n\nRequest:\n{request}"
        ),
        None => request.to_string(),
    }
}

/// Sets up a worktree as a run would and opens an interactive claude in it,
/// without recording a run: the conversation lives in the terminal. A second
/// start on the same item reopens that conversation, with `prompt` as the
/// next message when given.
pub async fn open_in_terminal(
    state: &Shared,
    target_id: &str,
    repo: &str,
    number: Option<i64>,
    prompt: &str,
) -> Result<PathBuf> {
    let target = state.require_target(target_id)?;
    let cfg = state.config();
    let mut run = db::new_run(&target.id, repo, number, prompt, Source::Dashboard);
    let first_prompt = if prompt.trim().is_empty() && number.is_none() {
        None
    } else {
        Some(initial_prompt(repo, number, prompt.trim()))
    };

    if let Some(mut session) = crate::sessions::find(state, &target.id, repo, number).await {
        // The newest conversation in the worktree, in case it was cleared or restarted there.
        if let Some((latest, _)) =
            crate::sessions::latest_transcript(target.claude_dir(), &session.dir)
        {
            session.session_id = latest;
        }
        crate::sessions::remember(state, session.clone())?;
        let dir = PathBuf::from(&session.dir);
        // Nothing new to say: show the terminal it is already open in, if any.
        if prompt.trim().is_empty() && crate::terminal::show_existing(&cfg.terminal, &dir).await {
            return Ok(dir);
        }
        let command = if crate::sessions::has_transcript(target.claude_dir(), &session.session_id) {
            run.session_id = Some(session.session_id.clone());
            let next = Some(prompt.trim()).filter(|p| !p.is_empty());
            crate::terminal::claude_command(&cfg.claude_bin, &target, &run, next, None)
        } else {
            crate::terminal::claude_command(
                &cfg.claude_bin,
                &target,
                &run,
                first_prompt.as_deref(),
                Some(&session.session_id),
            )
        };
        crate::terminal::open(&cfg.terminal, &dir, &command, &crate::terminal::title(&run)).await?;
        return Ok(dir);
    }

    let token = state.gh_token().await?;
    let (dir, setup) = prepare_worktree(state, &target, &mut run, &token, true).await?;
    let session_id = uuid::Uuid::new_v4().to_string();
    let mut command = crate::terminal::claude_command(
        &cfg.claude_bin,
        &target,
        &run,
        first_prompt.as_deref(),
        Some(&session_id),
    );
    // Setup can take minutes; in the terminal its progress shows.
    if let Some(setup) = setup {
        command = crate::terminal::after_setup(&setup, &command);
    }
    crate::terminal::open(&cfg.terminal, &dir, &command, &crate::terminal::title(&run)).await?;
    crate::sessions::remember(
        state,
        crate::sessions::TerminalSession {
            target_id: target.id.clone(),
            repo: repo.to_string(),
            number,
            dir: dir.to_string_lossy().to_string(),
            session_id,
            started_at: chrono::Utc::now().to_rfc3339(),
        },
    )?;
    Ok(dir)
}

async fn execute(
    state: &Shared,
    target: &Target,
    run: &mut Run,
    resume: Option<String>,
    follow_up: Option<String>,
    mut stop_rx: oneshot::Receiver<()>,
) -> Result<()> {
    let sector = if target.label.is_empty() {
        &target.scope
    } else {
        &target.label
    };
    crate::claude::ensure_logged_in(
        &state.config().claude_bin,
        target.claude_dir().as_deref(),
        sector,
    )
    .await?;
    let token = state.gh_token().await?;
    let (dir, setup) = prepare_worktree(state, target, run, &token, false).await?;
    if let Some(setup) = setup {
        run_hook(state, &run.id, &dir, &setup, &token).await;
    }
    run.worktree = Some(dir.to_string_lossy().to_string());
    run.status = "running".into();
    state.db.update_run(run)?;
    state.emit("run-updated", run.clone());

    let request = follow_up.unwrap_or_else(|| run.prompt.clone());
    let prompt = match (&resume, &run.context) {
        (None, Some(context)) => format!(
            "{}\n\n{context}",
            initial_prompt(&run.repo, run.number, &request)
        ),
        (None, None) => initial_prompt(&run.repo, run.number, &request),
        (Some(_), _) => request,
    };
    let earlier_cost = run.cost_usd.unwrap_or(0.0);

    let cfg = state.config();
    let mut cmd = Command::new(&cfg.claude_bin);
    cmd.current_dir(&dir)
        .arg("-p")
        .arg(&prompt)
        .args(["--output-format", "stream-json", "--verbose"])
        .args(["--permission-mode", &permission_mode(target, run)])
        .args(["--append-system-prompt", &system_prompt(run)])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    github_auth(&mut cmd, &token);
    if !target.allowed_tools.is_empty() {
        cmd.arg("--allowedTools").args(&target.allowed_tools);
    }
    if let Some(model) = target.model.as_deref().filter(|m| !m.is_empty()) {
        cmd.args(["--model", model]);
    }
    if let Some(sid) = &resume {
        cmd.args(["--resume", sid]);
    }
    if let Some(dir) = target.claude_dir() {
        cmd.env("CLAUDE_CONFIG_DIR", dir);
    }

    log(
        state,
        &run.id,
        "system",
        &format!(
            "Starting claude ({}){}",
            target.permission_mode,
            if resume.is_some() {
                ", resuming previous session"
            } else {
                ""
            }
        ),
    );
    let mut child = cmd
        .spawn()
        .with_context(|| format!("starting `{}`", cfg.claude_bin))?;
    let mut stdout = BufReader::new(child.stdout.take().unwrap()).lines();
    let stderr = child.stderr.take().unwrap();
    let stderr_task = tokio::spawn(async move {
        let mut lines = BufReader::new(stderr).lines();
        let mut tail = Vec::new();
        while let Ok(Some(l)) = lines.next_line().await {
            tail.push(l);
            if tail.len() > 20 {
                tail.remove(0);
            }
        }
        tail.join("\n")
    });

    let mut got_result = false;
    loop {
        tokio::select! {
            _ = &mut stop_rx => {
                let _ = child.kill().await;
                run.status = "stopped".into();
                run.result = Some("Run was stopped.".into());
                log(state, &run.id, "system", "Stopped");
                return Ok(());
            }
            line = stdout.next_line() => {
                let Some(line) = line? else { break };
                let Ok(v) = serde_json::from_str::<Value>(&line) else {
                    log(state, &run.id, "stdout", &line);
                    continue;
                };
                if let Some(sid) = v.get("session_id").and_then(Value::as_str)
                    && run.session_id.as_deref() != Some(sid) {
                        run.session_id = Some(sid.to_string());
                        state.db.update_run(run)?;
                    }
                match v.get("type").and_then(Value::as_str) {
                    Some("assistant") => {
                        for c in v.pointer("/message/content").and_then(Value::as_array).into_iter().flatten() {
                            match c.get("type").and_then(Value::as_str) {
                                Some("text") => log(state, &run.id, "assistant", c["text"].as_str().unwrap_or("")),
                                Some("tool_use") => log(state, &run.id, "tool", &describe_tool(c["name"].as_str().unwrap_or("?"), &c["input"])),
                                _ => {}
                            }
                        }
                    }
                    Some("user") => {
                        for c in v.pointer("/message/content").and_then(Value::as_array).into_iter().flatten() {
                            if c.get("type").and_then(Value::as_str) == Some("tool_result") {
                                let text = match &c["content"] {
                                    Value::String(s) => s.clone(),
                                    Value::Array(parts) => parts.iter().filter_map(|p| p.get("text").and_then(Value::as_str)).collect::<Vec<_>>().join("\n"),
                                    _ => String::new(),
                                };
                                log(state, &run.id, "tool_result", &truncate(&text, 600));
                            }
                        }
                    }
                    Some("result") => {
                        got_result = true;
                        let is_error = v.get("is_error").and_then(Value::as_bool).unwrap_or(false);
                        run.status = if is_error { "failed" } else { "done" }.into();
                        run.result = v.get("result").and_then(Value::as_str).map(String::from);
                        run.cost_usd = v
                            .get("total_cost_usd")
                            .and_then(Value::as_f64)
                            .map(|c| earlier_cost + c);
                        run.denials = parse_denials(&v);
                        for d in &run.denials {
                            log(state, &run.id, "denied", &format!("{} — needs approval ({})", d.detail, d.rule));
                        }
                        log(state, &run.id, "result", run.result.as_deref().unwrap_or(""));
                    }
                    _ => {}
                }
            }
        }
    }
    let status = child.wait().await?;
    let stderr_tail = stderr_task.await.unwrap_or_default();
    if !got_result {
        run.status = "failed".into();
        run.result = Some(format!(
            "claude exited with {status} without a result.\n\n{stderr_tail}"
        ));
        if !stderr_tail.is_empty() {
            log(state, &run.id, "stderr", &stderr_tail);
        }
    }
    Ok(())
}

/// Adds rules to the run's sector and resumes its session so it can retry.
/// Without explicit rules, the ones suggested for its blocked calls are used.
pub async fn allow_and_continue(
    state: &Shared,
    id: &str,
    rules: Option<Vec<String>>,
) -> Result<Run> {
    let prev = state
        .db
        .get_run(id)?
        .ok_or_else(|| anyhow!("unknown run {id}"))?;
    let rules: Vec<String> = rules
        .unwrap_or_else(|| prev.denials.iter().map(|d| d.rule.clone()).collect())
        .into_iter()
        .map(|r| r.trim().to_string())
        .filter(|r| !r.is_empty())
        .collect();
    if rules.is_empty() {
        bail!("run {id} has nothing to allow");
    }
    let mut cfg = state.config();
    let target = cfg
        .targets
        .iter_mut()
        .find(|t| t.id == prev.target_id)
        .ok_or_else(|| anyhow!("the run's sector no longer exists"))?;
    for rule in &rules {
        if !target.allowed_tools.iter().any(|t| t == rule) {
            target.allowed_tools.push(rule.clone());
        }
    }
    state.save_config(cfg).await?;
    let req = RunRequest {
        target_id: prev.target_id.clone(),
        repo: prev.repo.clone(),
        number: prev.number,
        prompt: format!(
            "These are allowed now: {}. Continue where you stopped.",
            rules.join(", ")
        ),
        source: prev.source.clone(),
        resume: Some(prev),
        context: None,
    };
    start(state.clone(), req).await
}

async fn deliver(state: &Shared, run: &Run) {
    let cfg = state.config();
    let mut result = run.result.clone().unwrap_or_default();
    if !run.denials.is_empty() {
        let list: Vec<String> = run
            .denials
            .iter()
            .map(|d| format!("- `{}` ({})", d.detail, d.rule))
            .collect();
        result.push_str(&format!(
            "\n\n**Blocked: these tool calls need approval.** Allow them in Sentinel to continue:\n{}",
            list.join("\n")
        ));
    }
    let location = match run.number {
        Some(n) => format!("{}#{n}", run.repo),
        None => run.repo.clone(),
    };
    let blocked: Vec<&str> = run.denials.iter().map(|d| d.rule.as_str()).collect();
    if let Source::Schedule { name, notify, .. } = &run.source {
        if *notify && blocked.is_empty() {
            state.notify(&format!("{name} — {}", run.status), &truncate(&result, 180));
        }
    } else if blocked.is_empty() {
        state.notify(
            &format!("Claude run {} — {location}", run.status),
            &truncate(&result, 180),
        );
    }
    if !blocked.is_empty() {
        // The ordinary summary would cut the blocked calls off at its end.
        state.notify(
            &format!("Claude run needs approval — {location}"),
            &truncate(
                &format!(
                    "Blocked: {}. Allow them in Runs to continue.",
                    blocked.join(", ")
                ),
                180,
            ),
        );
        if !matches!(run.source, Source::Telegram { .. }) {
            telegram::broadcast(
                state,
                &telegram::Reply::new(
                    format!(
                        "Run {} needs approval — {location}\nBlocked: {}",
                        run.id,
                        blocked.join(", "),
                    ),
                    telegram::run_buttons(run),
                ),
            )
            .await;
        }
    }
    match &run.source {
        Source::GithubComment { .. } => {
            let Some(n) = run.number else { return };
            let body = format!(
                "{result}\n\n<sub>Sentinel run `{}` · {}{}</sub> {}\n{MARKER}",
                run.id,
                run.status,
                run.branch
                    .as_deref()
                    .map(|b| format!(" · branch `{b}`"))
                    .unwrap_or_default(),
                cfg.comment_signature
            );
            if let Ok(gh) = state.gh().await
                && let Err(e) = gh.comment(&run.repo, n, &body).await
            {
                log(
                    state,
                    &run.id,
                    "error",
                    &format!("Posting reply failed: {e:#}"),
                );
            }
        }
        Source::Telegram { chat_id } => {
            let text = format!("Run {} {} — {location}\n\n{result}", run.id, run.status);
            telegram::send(
                state,
                *chat_id,
                &telegram::Reply::new(text, telegram::run_buttons(run)),
            )
            .await;
        }
        Source::Schedule {
            name,
            telegram: true,
            ..
        } => {
            let text = format!("🗓 {name} — {}\n\n{result}", run.status);
            telegram::broadcast(
                state,
                &telegram::Reply::new(text, telegram::run_buttons(run)),
            )
            .await;
        }
        Source::Schedule { .. } | Source::Dashboard => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn github_auth_rewrites_ssh_remotes_to_https() {
        for remote in ["git@github.com:a/b.git", "ssh://git@github.com/a/b.git"] {
            let mut cmd = Command::new("git");
            cmd.args(["ls-remote", "--get-url", remote]);
            github_auth(&mut cmd, "t");
            let out = cmd.output().await.unwrap();
            assert_eq!(
                String::from_utf8_lossy(&out.stdout).trim(),
                "https://github.com/a/b.git"
            );
        }
    }

    #[test]
    fn rules_for_bash() {
        let r = |c: &str| suggest_rule("Bash", &json!({ "command": c }));
        assert_eq!(
            r("git clone -q https://github.com/a/b.git repo"),
            "Bash(git clone *)"
        );
        assert_eq!(r("curl -sI https://example.com"), "Bash(curl *)");
        assert_eq!(r("bin/rails test test/models"), "Bash(bin/rails test *)");
        assert_eq!(r("npm ./x"), "Bash(npm *)");
    }

    #[test]
    fn rules_for_other_tools() {
        assert_eq!(
            suggest_rule(
                "WebFetch",
                &json!({ "url": "https://docs.rs/serde/latest" })
            ),
            "WebFetch(domain:docs.rs)"
        );
        assert_eq!(suggest_rule("Write", &json!({})), "Write");
    }

    #[tokio::test]
    async fn finds_the_worktree_that_has_a_branch() {
        let tmp = std::env::temp_dir().join(format!("sentinel-wtb-{}", uuid::Uuid::new_v4()));
        let base = tmp.join("repo");
        std::fs::create_dir_all(&base).unwrap();
        git(&base, &["init", "-q"]).await.unwrap();
        git(
            &base,
            &[
                "-c",
                "user.email=t@t",
                "-c",
                "user.name=t",
                "commit",
                "-q",
                "--allow-empty",
                "-m",
                "init",
            ],
        )
        .await
        .unwrap();
        let wt = tmp.join("feature");
        git(
            &base,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "feat/x",
                wt.to_str().unwrap(),
            ],
        )
        .await
        .unwrap();
        let found = worktree_for_branch(&base, "feat/x").await.unwrap();
        assert_eq!(
            std::fs::canonicalize(found).unwrap(),
            std::fs::canonicalize(&wt).unwrap()
        );
        assert!(worktree_for_branch(&base, "feat/y").await.is_none());
        assert!(!is_own_worktree(&wt));
        assert!(is_own_worktree(Path::new("/r/.worktrees/sentinel-abc")));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[tokio::test]
    async fn worktree_root_follows_existing_worktrees() {
        let tmp = std::env::temp_dir().join(format!("sentinel-wt-{}", uuid::Uuid::new_v4()));
        let base = tmp.join("repo");
        std::fs::create_dir_all(&base).unwrap();
        git(&base, &["init", "-q"]).await.unwrap();
        git(
            &base,
            &[
                "-c",
                "user.email=t@t",
                "-c",
                "user.name=t",
                "commit",
                "-q",
                "--allow-empty",
                "-m",
                "init",
            ],
        )
        .await
        .unwrap();
        assert_eq!(worktree_root(&base, "").await, base.join(".worktrees"));

        let sibling = tmp.join("repo-trees").join("one");
        git(
            &base,
            &[
                "worktree",
                "add",
                "-q",
                "--detach",
                sibling.to_str().unwrap(),
            ],
        )
        .await
        .unwrap();
        assert_eq!(
            worktree_root(&base, "").await,
            std::fs::canonicalize(tmp.join("repo-trees")).unwrap()
        );

        assert_eq!(worktree_root(&base, "wt").await, base.join("wt"));
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
