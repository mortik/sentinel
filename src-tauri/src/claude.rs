use crate::config;
use anyhow::{Result, bail};
use serde_json::Value;
use std::path::Path;

/// `claude auth status --json`, with the sector's config dir when it has one.
pub async fn auth_status(bin: &str, config_dir: Option<&Path>) -> Result<Value> {
    let mut cmd = tokio::process::Command::new(bin);
    cmd.args(["auth", "status", "--json"]);
    if let Some(dir) = config_dir {
        cmd.env("CLAUDE_CONFIG_DIR", dir);
    }
    let out = cmd.output().await?;
    match serde_json::from_slice(&out.stdout) {
        Ok(v) => Ok(v),
        Err(_) => bail!("{}", String::from_utf8_lossy(&out.stderr).trim()),
    }
}

pub fn login_command(bin: &str, config_dir: Option<&Path>) -> String {
    let Some(dir) = config_dir else {
        return format!("{bin} auth login");
    };
    let dir = dir.to_string_lossy();
    if cfg!(windows) {
        format!("$env:CLAUDE_CONFIG_DIR=\"{dir}\"; {bin} auth login")
    } else {
        format!("CLAUDE_CONFIG_DIR=\"{dir}\" {bin} auth login")
    }
}

/// Fails only when the CLI says the account is logged out; a CLI too old for
/// `auth status` gets the benefit of the doubt.
pub async fn ensure_logged_in(bin: &str, config_dir: Option<&Path>, sector: &str) -> Result<()> {
    let Ok(status) = auth_status(bin, config_dir).await else {
        return Ok(());
    };
    if status["loggedIn"].as_bool() == Some(false) {
        bail!(
            "the Claude account for {sector} is logged out: run `{}` and retry",
            login_command(bin, config_dir)
        );
    }
    Ok(())
}

pub fn expand(dir: &str) -> Option<std::path::PathBuf> {
    Some(dir.trim())
        .filter(|d| !d.is_empty())
        .map(config::expand_home)
}
