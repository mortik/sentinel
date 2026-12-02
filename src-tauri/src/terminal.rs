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
/// starts on `prompt` when given.
pub fn claude_command(claude_bin: &str, target: &Target, run: &Run, prompt: Option<&str>) -> String {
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
        bail!("the terminal command failed ({}): {}", out.status, err.trim());
    }
    Ok(())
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
        let mut run = crate::db::new_run(&target.id, "acme/app", Some(7), "x", crate::db::Source::Dashboard);
        run.session_id = Some("abc".into());
        assert_eq!(
            claude_command("claude", &target, &run, None),
            "CLAUDE_CONFIG_DIR='/tmp/claude-work' 'claude' --resume 'abc' --model 'opus'"
        );
        assert_eq!(title(&run), "app#7");
    }
}
