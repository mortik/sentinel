use crate::config::Target;
use crate::db::Run;
use anyhow::{Context, Result, bail};
use std::path::Path;
use tokio::process::Command;

#[cfg(not(windows))]
pub fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

#[cfg(windows)]
pub fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

/// The interactive `claude` for a run: it resumes the run's session, if any,
/// with the same config directory (sessions are stored there) and model, and
/// starts on `prompt` when given. `new_session` fixes the id of a fresh
/// session so it can be resumed later.
pub fn claude_command(
    claude_bin: &str,
    target: &Target,
    run: &Run,
    prompt: Option<&str>,
    new_session: Option<&str>,
) -> String {
    let mut parts = Vec::new();
    if let Some(dir) = target.claude_dir() {
        let dir = quote(&dir.to_string_lossy());
        #[cfg(not(windows))]
        parts.push(format!("CLAUDE_CONFIG_DIR={dir}"));
        #[cfg(windows)]
        parts.push(format!("set CLAUDE_CONFIG_DIR={dir} &&"));
    }
    parts.push(quote(claude_bin));
    if let Some(sid) = &run.session_id {
        parts.push("--resume".into());
        parts.push(quote(sid));
    } else if let Some(sid) = new_session {
        parts.push("--session-id".into());
        parts.push(quote(sid));
    }
    if let Some(model) = target.model.as_deref().filter(|m| !m.is_empty()) {
        parts.push("--model".into());
        parts.push(quote(model));
    }
    if let Some(prompt) = prompt.filter(|p| !p.trim().is_empty()) {
        parts.push(quote(prompt));
    }
    parts.join(" ")
}

/// `command` preceded by a checkout's setup command. A failing setup does not
/// keep `command` from running.
pub fn after_setup(setup: &str, command: &str) -> String {
    let setup = setup.trim();
    #[cfg(not(windows))]
    {
        // Its own shell, so an `exit` or `cd` in it does not affect the terminal's.
        let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into());
        format!("{} -l -c {}; {command}", quote(&shell), quote(setup))
    }
    #[cfg(windows)]
    format!("cmd /C {} & {command}", quote(setup))
}

pub fn title(run: &Run) -> String {
    let repo = run.repo.rsplit('/').next().unwrap_or(&run.repo);
    match run.number {
        Some(n) => format!("{repo}#{n}"),
        None => repo.to_string(),
    }
}

/// Opens `command` in `dir`, through the configured template (`{dir}`,
/// `{command}`, `{title}`) or else the platform's own terminal.
pub async fn open(template: &str, dir: &Path, command: &str, title: &str) -> Result<()> {
    let dir_str = dir.to_string_lossy();
    let mut cmd = if template.trim().is_empty() {
        system_terminal(&dir_str, command)
    } else if template.trim() == WARP {
        warp(&dir_str, command, title)?
    } else {
        let line = template
            .replace("{dir}", &quote(&dir_str))
            .replace("{command}", &quote(command))
            .replace("{title}", &quote(title));
        shell(&line)
    };
    let out = cmd
        .current_dir(dir)
        .output()
        .await
        .context("starting the terminal")?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        bail!(
            "the terminal command failed ({}): {}",
            out.status,
            err.trim()
        );
    }
    bring_to_front(template).await;
    Ok(())
}

/// The terminal setting that means Warp rather than a command template.
pub const WARP: &str = "warp";

fn is_orca(template: &str) -> bool {
    template.trim_start().starts_with("orca ")
}

/// The live Orca terminal in `dir` that printed most recently, from
/// `orca terminal list --json`.
fn orca_terminal_in(list: &serde_json::Value, dir: &Path) -> Option<String> {
    list.pointer("/result/terminals")?
        .as_array()?
        .iter()
        .filter(|t| t["connected"].as_bool() == Some(true))
        .filter(|t| t["worktreePath"].as_str().map(Path::new) == Some(dir))
        .max_by_key(|t| t["lastOutputAt"].as_i64().unwrap_or(0))
        .and_then(|t| t["handle"].as_str())
        .map(str::to_string)
}

/// Shows the terminal already open in `dir` instead of opening another, where
/// the configured terminal can tell (Orca). Returns whether it did.
pub async fn show_existing(template: &str, dir: &Path) -> bool {
    if !is_orca(template) {
        return false;
    }
    let list = format!(
        "orca terminal list --worktree {} --json",
        quote(&format!("path:{}", dir.to_string_lossy()))
    );
    let Ok(out) = shell(&list).output().await else {
        return false;
    };
    let Some(handle) = serde_json::from_slice(&out.stdout)
        .ok()
        .and_then(|v: serde_json::Value| orca_terminal_in(&v, dir))
    else {
        return false;
    };
    let switched = shell(&format!(
        "orca terminal switch --terminal {}",
        quote(&handle)
    ))
    .output()
    .await
    .is_ok_and(|o| o.status.success());
    if switched {
        bring_to_front(template).await;
    }
    switched
}

/// Orca opens and switches tabs without coming forward itself.
async fn bring_to_front(template: &str) {
    #[cfg(target_os = "macos")]
    if is_orca(template) {
        let _ = Command::new("open").args(["-a", "Orca"]).output().await;
    }
    #[cfg(not(target_os = "macos"))]
    let _ = template;
}

const WARP_CONFIG: &str = "sentinel.yaml";

/// Warp has no CLI that runs a command in a new tab, but a launch
/// configuration can, so each open rewrites one and launches it.
fn warp(dir: &str, command: &str, title: &str) -> Result<Command> {
    let configs =
        warp_config_dir().context("no home directory for Warp's launch configurations")?;
    std::fs::create_dir_all(&configs)?;
    let yaml = warp_yaml(dir, command, title);
    std::fs::write(configs.join(WARP_CONFIG), yaml)?;
    let url = format!("warp://launch/{WARP_CONFIG}");
    #[cfg(target_os = "macos")]
    let mut cmd = Command::new("open");
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut cmd = Command::new("xdg-open");
    #[cfg(windows)]
    let mut cmd = {
        let mut c = Command::new("cmd");
        c.args(["/C", "start", "\"\""]);
        c
    };
    cmd.arg(url);
    Ok(cmd)
}

fn warp_yaml(dir: &str, command: &str, title: &str) -> String {
    // JSON strings are valid YAML double-quoted scalars, so this quotes safely.
    let q = |s: &str| serde_json::to_string(s).unwrap_or_default();
    format!(
        "---\nname: Sentinel\nwindows:\n  - tabs:\n      - title: {}\n        layout:\n          cwd: {}\n          commands:\n            - exec: {}\n",
        q(title),
        q(dir),
        q(command)
    )
}

fn warp_config_dir() -> Option<std::path::PathBuf> {
    #[cfg(target_os = "macos")]
    return std::env::home_dir().map(|h| h.join(".warp/launch_configurations"));
    #[cfg(all(unix, not(target_os = "macos")))]
    return std::env::home_dir()
        .map(|h| h.join(".local/share/warp-terminal/launch_configurations"));
    #[cfg(windows)]
    return std::env::var_os("APPDATA")
        .map(|d| std::path::PathBuf::from(d).join("warp/Warp/data/launch_configurations"));
}

#[cfg(not(windows))]
fn shell(line: &str) -> Command {
    let mut cmd = Command::new("sh");
    cmd.args(["-c", line]);
    cmd
}

#[cfg(windows)]
fn shell(line: &str) -> Command {
    let mut cmd = Command::new("cmd");
    cmd.args(["/C", line]);
    cmd
}

#[cfg(target_os = "macos")]
fn system_terminal(dir: &str, command: &str) -> Command {
    let line = format!("cd {} && {command}", quote(dir));
    let script = format!(
        "tell application \"Terminal\"\nactivate\ndo script \"{}\"\nend tell",
        line.replace('\\', "\\\\").replace('"', "\\\"")
    );
    let mut cmd = Command::new("osascript");
    cmd.args(["-e", &script]);
    cmd
}

#[cfg(all(unix, not(target_os = "macos")))]
fn system_terminal(dir: &str, command: &str) -> Command {
    // Keeps a shell open once claude exits, as a terminal window would.
    let line = format!("cd {} && {command}; exec \"${{SHELL:-sh}}\"", quote(dir));
    let mut cmd = Command::new("x-terminal-emulator");
    cmd.args(["-e", "sh", "-c", &line]);
    cmd
}

#[cfg(windows)]
fn system_terminal(dir: &str, command: &str) -> Command {
    let line = format!("cd /d {} && {command}", quote(dir));
    let mut cmd = Command::new("cmd");
    cmd.args(["/C", "start", "\"\"", "cmd", "/K", &line]);
    cmd
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(windows))]
    #[test]
    fn quotes_single_quotes() {
        assert_eq!(quote("it's"), r"'it'\''s'");
    }

    #[cfg(not(windows))]
    #[test]
    fn resumes_the_session_in_the_targets_config_dir() {
        let target = Target {
            claude_config_dir: Some("/tmp/claude-work".into()),
            model: Some("opus".into()),
            ..Default::default()
        };
        let mut run = crate::db::new_run(
            &target.id,
            "acme/app",
            Some(7),
            "x",
            crate::db::Source::Dashboard,
        );
        run.session_id = Some("abc".into());
        assert_eq!(
            claude_command("claude", &target, &run, None, None),
            "CLAUDE_CONFIG_DIR='/tmp/claude-work' 'claude' --resume 'abc' --model 'opus'"
        );
        assert_eq!(title(&run), "app#7");
    }

    #[cfg(not(windows))]
    #[test]
    fn runs_after_setup_even_when_it_fails() {
        let out = std::process::Command::new("sh")
            .args(["-c", &after_setup("echo 'it'\\''s'; exit 3", "echo ran")])
            .output()
            .unwrap();
        assert!(out.status.success());
        assert!(String::from_utf8_lossy(&out.stdout).ends_with("it's\nran\n"));
    }

    #[test]
    fn picks_the_live_orca_terminal_of_a_worktree() {
        let list = serde_json::json!({ "result": { "terminals": [
            { "handle": "old", "connected": true, "worktreePath": "/r/wt", "lastOutputAt": 1 },
            { "handle": "gone", "connected": false, "worktreePath": "/r/wt", "lastOutputAt": 9 },
            { "handle": "other", "connected": true, "worktreePath": "/r/other", "lastOutputAt": 9 },
            { "handle": "new", "connected": true, "worktreePath": "/r/wt", "lastOutputAt": 5 }
        ] } });
        assert_eq!(
            orca_terminal_in(&list, Path::new("/r/wt")).as_deref(),
            Some("new")
        );
        assert_eq!(orca_terminal_in(&list, Path::new("/r/none")), None);
    }

    #[test]
    fn warp_launch_configuration_quotes_values() {
        assert_eq!(
            warp_yaml("/w/it's", "claude 'fix \"x\"'", "app#7"),
            "---\nname: Sentinel\nwindows:\n  - tabs:\n      - title: \"app#7\"\n        layout:\n          cwd: \"/w/it's\"\n          commands:\n            - exec: \"claude 'fix \\\"x\\\"'\"\n"
        );
    }
}
