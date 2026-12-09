//! What the sector's local checkouts hold that GitHub can't see: uncommitted
//! work, branches never pushed, and branches whose remote is gone.

use crate::config::{Target, expand_home};
use anyhow::{Result, bail};
use serde::Serialize;
use std::path::Path;
use tokio::process::Command;

const BRANCH_MAX: usize = 40;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalBranch {
    pub name: String,
    pub committed_at: String,
    /// Commits on no remote.
    pub unpushed: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalRepo {
    pub repo: String,
    pub path: String,
    pub branch: String,
    pub dirty: i64,
    pub ahead: i64,
    pub behind: i64,
    pub unpushed: Vec<LocalBranch>,
    /// Their upstream branch was deleted, usually after the PR merged.
    pub gone: Vec<LocalBranch>,
    pub error: Option<String>,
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
    Ok(String::from_utf8_lossy(&out.stdout).trim_end().to_string())
}

/// `## main...origin/main [ahead 1, behind 2]` → (branch, ahead, behind).
fn parse_status_head(line: &str) -> (String, i64, i64) {
    let head = line.trim_start_matches("## ");
    let (names, track) = head.split_once(" [").unwrap_or((head, ""));
    let branch = names.split("...").next().unwrap_or(names).to_string();
    let count = |key: &str| {
        track
            .split(", ")
            .find_map(|p| {
                p.trim_end_matches(']')
                    .strip_prefix(key)?
                    .trim()
                    .parse()
                    .ok()
            })
            .unwrap_or(0)
    };
    (branch, count("ahead "), count("behind "))
}

async fn scan_one(repo: &str, path: &Path) -> Result<LocalRepo> {
    let status = git(path, &["status", "--porcelain=v1", "-b"]).await?;
    let mut lines = status.lines();
    let (branch, ahead, behind) = parse_status_head(lines.next().unwrap_or_default());
    let dirty = lines.count() as i64;
    let refs = git(
        path,
        &[
            "for-each-ref",
            "--sort=-committerdate",
            "--format=%(refname:short)\t%(upstream:track)\t%(committerdate:iso-strict)",
            "refs/heads",
        ],
    )
    .await?;
    let mut unpushed = Vec::new();
    let mut gone = Vec::new();
    for line in refs.lines().take(BRANCH_MAX) {
        let mut f = line.split('\t');
        let (Some(name), Some(track), Some(at)) = (f.next(), f.next(), f.next()) else {
            continue;
        };
        let count = git(path, &["rev-list", "--count", name, "--not", "--remotes"]).await?;
        let b = LocalBranch {
            name: name.into(),
            committed_at: at.into(),
            unpushed: count.trim().parse().unwrap_or(0),
        };
        if track == "[gone]" {
            gone.push(b);
        } else if b.unpushed > 0 {
            unpushed.push(b);
        }
    }
    Ok(LocalRepo {
        repo: repo.into(),
        path: path.display().to_string(),
        branch,
        dirty,
        ahead,
        behind,
        unpushed,
        gone,
        error: None,
    })
}

/// Every checkout configured for the sector, in config order.
pub async fn scan(target: &Target) -> Vec<LocalRepo> {
    let mut out = Vec::new();
    let mut repos: Vec<_> = target
        .repo_paths
        .iter()
        .filter(|(_, c)| !c.path.trim().is_empty())
        .collect();
    repos.sort_by(|a, b| a.0.cmp(b.0));
    for (repo, checkout) in repos {
        let path = expand_home(&checkout.path);
        out.push(scan_one(repo, &path).await.unwrap_or_else(|e| LocalRepo {
            repo: repo.clone(),
            path: path.display().to_string(),
            branch: String::new(),
            dirty: 0,
            ahead: 0,
            behind: 0,
            unpushed: Vec::new(),
            gone: Vec::new(),
            error: Some(format!("{e:#}")),
        }));
    }
    out
}

/// Deletes branches whose upstream is gone, but only ones that still are:
/// anything else named here is left alone. Returns the deleted names.
pub async fn delete_gone(target: &Target, repo: &str, names: &[String]) -> Result<Vec<String>> {
    let checkout = target
        .checkout(repo)
        .ok_or_else(|| anyhow::anyhow!("no checkout configured for {repo}"))?;
    let path = expand_home(&checkout.path);
    let current = scan_one(repo, &path).await?;
    let mut deleted = Vec::new();
    for b in current
        .gone
        .iter()
        .filter(|b| names.contains(&b.name) && b.name != current.branch)
    {
        if git(&path, &["branch", "-D", &b.name]).await.is_ok() {
            deleted.push(b.name.clone());
        }
    }
    Ok(deleted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_head() {
        assert_eq!(
            parse_status_head("## main...origin/main [ahead 1, behind 2]"),
            ("main".into(), 1, 2)
        );
        assert_eq!(
            parse_status_head("## main...origin/main [behind 3]"),
            ("main".into(), 0, 3)
        );
        assert_eq!(parse_status_head("## feat/x"), ("feat/x".into(), 0, 0));
        assert_eq!(
            parse_status_head("## main...origin/main"),
            ("main".into(), 0, 0)
        );
    }
}
