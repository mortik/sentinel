use anyhow::{Context, Result, anyhow, bail};
use reqwest::{RequestBuilder, Response, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, RwLock};

const API: &str = "https://api.github.com";

/// Classic OAuth scopes the dashboard needs, each with the scopes that imply it.
const REQUIRED_SCOPES: &[(&str, &[&str])] = &[
    ("repo", &["repo"]),
    ("read:org", &["read:org", "write:org", "admin:org"]),
    ("read:project", &["read:project", "project"]),
];

#[derive(Clone)]
pub struct Gh {
    http: reqwest::Client,
    token: Arc<RwLock<String>>,
    configured: Option<String>,
    health: Arc<Mutex<Health>>,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Health {
    /// None for fine-grained tokens, which do not report scopes.
    pub scopes: Option<Vec<String>>,
    pub rate_remaining: Option<i64>,
    pub rate_limit: Option<i64>,
    pub rate_reset: Option<i64>,
    pub blocked_until: Option<i64>,
}

impl Health {
    pub fn missing_scopes(&self) -> Vec<String> {
        let Some(have) = &self.scopes else {
            return Vec::new();
        };
        REQUIRED_SCOPES
            .iter()
            .filter(|(_, any)| !any.iter().any(|s| have.iter().any(|h| h == s)))
            .map(|(name, _)| name.to_string())
            .collect()
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub source: &'static str,
    pub login: Option<String>,
    pub error: Option<String>,
    pub missing_scopes: Vec<String>,
    pub health: Option<Health>,
}

#[derive(Debug, Clone)]
pub enum AuthError {
    Unauthorized {
        configured: bool,
    },
    Sso {
        url: Option<String>,
    },
    RateLimited {
        reset: i64,
    },
    MissingScope {
        scope: Option<String>,
        message: String,
    },
    Forbidden {
        message: String,
    },
}

impl std::fmt::Display for AuthError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unauthorized { configured: true } => write!(
                f,
                "GitHub rejected the token from Settings (401): paste a new one, or clear the field to use `gh auth token`"
            ),
            Self::Unauthorized { configured: false } => write!(
                f,
                "GitHub rejected the `gh` token (401): run `gh auth login` and press Scan"
            ),
            Self::Sso { url: Some(url) } => write!(
                f,
                "this organization enforces SAML SSO and the token is not authorized for it: authorize it at {url}"
            ),
            Self::Sso { url: None } => write!(
                f,
                "this organization enforces SAML SSO and the token is not authorized for it: run `gh auth refresh`, or authorize the token under github.com/settings/tokens"
            ),
            Self::RateLimited { reset } => {
                let at = chrono::DateTime::from_timestamp(*reset, 0)
                    .map(|t| t.with_timezone(&chrono::Local).format("%H:%M").to_string())
                    .unwrap_or_else(|| "later".into());
                write!(f, "GitHub rate limit reached: requests resume at {at}")
            }
            Self::MissingScope {
                scope: Some(scope),
                message,
            } => write!(
                f,
                "the token lacks the `{scope}` scope: run `gh auth refresh -s {scope}` ({message})"
            ),
            Self::MissingScope {
                scope: None,
                message,
            } => write!(f, "the token lacks a required scope: {message}"),
            Self::Forbidden { message } => write!(f, "GitHub refused the request (403): {message}"),
        }
    }
}

impl std::error::Error for AuthError {}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

fn header_i64(res: &Response, name: &str) -> Option<i64> {
    res.headers().get(name)?.to_str().ok()?.trim().parse().ok()
}

/// Pulls `read:project` out of "... requires one of ['read:project'] ...".
fn scope_in(message: &str) -> Option<String> {
    let start = message.find("['")? + 2;
    let len = message[start..].find('\'')?;
    Some(message[start..start + len].to_string())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Label {
    pub name: String,
    pub color: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Comment {
    pub id: i64,
    pub author: String,
    pub body: String,
    pub url: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub kind: String,
    pub repo: String,
    pub number: i64,
    pub title: String,
    pub url: String,
    pub author: String,
    pub created_at: String,
    pub updated_at: String,
    pub is_draft: bool,
    pub review_decision: Option<String>,
    pub checks: Option<String>,
    pub labels: Vec<Label>,
    pub assignees: Vec<String>,
    pub comment_count: i64,
    /// Lines a pull request adds and deletes.
    #[serde(default)]
    pub changed_lines: Option<i64>,
    pub issue_type: Option<String>,
    /// Merge method when auto-merge is on, e.g. `SQUASH`.
    #[serde(default)]
    pub auto_merge: Option<String>,
    #[serde(default)]
    pub merge_queue: Option<QueueEntry>,
    /// MERGEABLE, CONFLICTING or UNKNOWN (GitHub computes it lazily).
    #[serde(default)]
    pub mergeable: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub projects: Vec<ProjectStatus>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub rereview: Option<Rereview>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub sub_issues: Option<SubIssues>,
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub comments: Vec<Comment>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueEntry {
    pub position: Option<i64>,
    /// AWAITING_CHECKS, QUEUED, MERGEABLE, UNMERGEABLE or LOCKED.
    pub state: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubIssues {
    pub total: i64,
    pub completed: i64,
}

/// An open milestone with its open issues: yours first, then unassigned ones, then the rest.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Milestone {
    pub repo: String,
    pub title: String,
    pub url: String,
    pub due_on: Option<String>,
    pub open: i64,
    pub closed: i64,
    pub issues: Vec<Item>,
}

/// Someone else's PR you reviewed or commented on, with activity since.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rereview {
    /// Your latest review or comment.
    pub since: String,
    pub new_commits: bool,
    /// Reviews, thread replies and comments by people other than you since then.
    pub replies: i64,
    /// Your latest verdict, when it was one.
    pub verdict: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectStatus {
    pub number: i64,
    pub status: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewResult {
    pub id: String,
    pub title: String,
    pub query: String,
    pub items: Vec<Item>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectMeta {
    pub number: i64,
    pub title: String,
    pub statuses: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnerMeta {
    pub issue_types: Vec<String>,
    pub projects: Vec<ProjectMeta>,
    pub repos: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Overview {
    pub reviews: Vec<Item>,
    pub rereviews: Vec<Item>,
    pub my_prs: Vec<Item>,
    pub assigned: Vec<Item>,
    pub mentioned: Vec<Item>,
    pub unassigned: Vec<Item>,
    pub views: Vec<ViewResult>,
    pub next_release: Vec<NextRelease>,
    pub merged: Vec<MergedPr>,
    pub epics: Vec<Item>,
    pub milestones: Vec<Milestone>,
    pub errors: Option<crate::appsignal::AppErrors>,
    pub errors_error: Option<String>,
    pub fetched_at: String,
}

/// An epic with every issue below it, each parent directly before its children.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EpicTree {
    pub epic: Item,
    pub closed: bool,
    pub children: Vec<EpicChild>,
    pub tasks: Vec<EpicTask>,
}

/// A checklist line of the epic's text that is not also a sub-issue.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EpicTask {
    pub text: String,
    pub done: bool,
    /// Web address of the first issue or pull request the line mentions.
    pub url: Option<String>,
    /// That issue or pull request.
    pub item: Option<Item>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EpicChild {
    #[serde(flatten)]
    pub item: Item,
    /// 0 for the epic's own sub-issues.
    pub depth: usize,
    pub closed: bool,
    pub closed_at: Option<String>,
    /// Closed as not planned or as a duplicate.
    pub dropped: bool,
    /// Open pull requests that will close it.
    pub prs: Vec<Item>,
    /// Every pull request linked to it, merged ones included.
    #[serde(skip)]
    pub linked_prs: Vec<(String, i64)>,
}

/// Your PR merged into its repo's default branch, with the CI of its merge commit.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MergedPr {
    pub repo: String,
    pub number: i64,
    pub title: String,
    pub url: String,
    pub merged_at: String,
    /// `red`: this merge turned the branch red and it has not been green since.
    /// `alreadyRed`, `fixed`, `pending` or `green` otherwise.
    pub status: String,
}

/// What the next release of a repo will carry: issues completed since its
/// latest release, and open issues that already have a pull request.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NextRelease {
    pub repo: String,
    pub since_tag: String,
    pub since: String,
    pub shipped: Vec<Item>,
    pub in_progress: Vec<Item>,
}

const ITEM_FIELDS: &str = r#"
  __typename
  ... on PullRequest {
    number title url isDraft createdAt updatedAt reviewDecision mergeable additions deletions
    author { login } repository { nameWithOwner }
    labels(first: 6) { nodes { name color } }
    assignees(first: 5) { nodes { login } }
    comments { totalCount }
    commits(last: 1) { nodes { commit { statusCheckRollup { state } } } }
    autoMergeRequest { mergeMethod }
    mergeQueueEntry { position state }
  }
  ... on Issue {
    number title url createdAt updatedAt issueType { name }
    author { login } repository { nameWithOwner }
    labels(first: 6) { nodes { name color } }
    assignees(first: 5) { nodes { login } }
    comments { totalCount }
  }
"#;

/// Enough history to tell whether you answered since you were last mentioned.
/// Aliased because `comments` and `body` already appear with other arguments.
const MENTION_FIELDS: &str = r#"
  ... on Issue {
    mentionBody: body
    mentionComments: comments(last: 30) { nodes { body createdAt author { login __typename } } }
  }
  ... on PullRequest {
    mentionBody: body
    mentionComments: comments(last: 30) { nodes { body createdAt author { login __typename } } }
    mentionReviews: reviews(last: 30) { nodes { body createdAt author { login __typename } } }
  }
"#;

fn mentions_login(text: &str, login: &str) -> bool {
    let text = text.to_lowercase();
    let needle = format!("@{}", login.to_lowercase());
    text.match_indices(&needle).any(|(i, _)| {
        text[i + needle.len()..]
            .chars()
            .next()
            .is_none_or(|c| !(c.is_alphanumeric() || c == '-'))
    })
}

/// An item that mentions you still needs you unless you commented or reviewed
/// after the latest mention. A mention outside the fetched history (an inline
/// review comment, or older than the last 30) counts as answered once you
/// took part at all.
fn mention_still_open(node: &Value, login: &str) -> bool {
    // A bot (e.g. a review app addressing the PR author) doesn't need you.
    let author = |v: &Value| match s(v, "/author/__typename").as_str() {
        "Bot" => String::new(),
        _ => s(v, "/author/login"),
    };
    let mut events = vec![(s(node, "/createdAt"), author(node), s(node, "/mentionBody"))];
    for list in ["/mentionComments/nodes", "/mentionReviews/nodes"] {
        for c in node
            .pointer(list)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            events.push((s(c, "/createdAt"), author(c), s(c, "/body")));
        }
    }
    let mine = |a: &str| a.eq_ignore_ascii_case(login);
    let last_mention = events
        .iter()
        .filter(|(_, a, body)| !a.is_empty() && !mine(a) && mentions_login(body, login))
        .map(|(at, ..)| at)
        .max();
    let last_mine = events
        .iter()
        .filter(|(_, a, _)| mine(a))
        .map(|(at, ..)| at)
        .max();
    match (last_mention, last_mine) {
        (Some(m), Some(a)) => m > a,
        (None, Some(_)) => false,
        _ => true,
    }
}

/// Needs the `read:project` scope, so only views that filter by project ask for it.
/// Aliased because `comments` and `commits` already appear with other arguments.
/// A reply in a review thread is a review of its own, so `reviews` covers threads.
const REREVIEW_FIELDS: &str = r#"
  ... on PullRequest {
    rrReviews: reviews(last: 30) { nodes { state submittedAt author { login __typename } } }
    rrComments: comments(last: 30) { nodes { createdAt author { login __typename } } }
    rrHead: commits(last: 1) { nodes { commit { committedDate } } }
    rrPushes: timelineItems(last: 1, itemTypes: [HEAD_REF_FORCE_PUSHED_EVENT]) { nodes { ... on HeadRefForcePushedEvent { createdAt } } }
  }
"#;

/// Whether a PR you took part in moved on since your latest review or comment.
/// None once you approved, or when nothing happened since.
fn rereview(node: &Value, login: &str) -> Option<Rereview> {
    let list = |ptr: &str| -> Vec<Value> {
        node.pointer(ptr)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    };
    // (time, author, is_bot, review state)
    let mut events: Vec<(String, String, bool, String)> = Vec::new();
    for r in list("/rrReviews/nodes") {
        events.push((
            s(&r, "/submittedAt"),
            s(&r, "/author/login"),
            s(&r, "/author/__typename") == "Bot",
            s(&r, "/state"),
        ));
    }
    for c in list("/rrComments/nodes") {
        events.push((
            s(&c, "/createdAt"),
            s(&c, "/author/login"),
            s(&c, "/author/__typename") == "Bot",
            String::new(),
        ));
    }
    events.retain(|(at, author, ..)| !at.is_empty() && !author.is_empty());
    events.sort_by(|a, b| a.0.cmp(&b.0));
    let mine = |a: &str| a.eq_ignore_ascii_case(login);
    let since = events.iter().rfind(|e| mine(&e.1))?.0.clone();
    let verdict = events
        .iter()
        .rfind(|e| mine(&e.1) && matches!(e.3.as_str(), "APPROVED" | "CHANGES_REQUESTED"))
        .map(|e| e.3.clone());
    if verdict.as_deref() == Some("APPROVED") {
        return None;
    }
    let replies = events
        .iter()
        .filter(|(at, author, bot, _)| *at > since && !mine(author) && !bot)
        .count() as i64;
    let after = |ptr: &str| {
        node.pointer(ptr)
            .and_then(Value::as_str)
            .is_some_and(|at| at > since.as_str())
    };
    let new_commits =
        after("/rrHead/nodes/0/commit/committedDate") || after("/rrPushes/nodes/0/createdAt");
    (replies > 0 || new_commits).then_some(Rereview {
        since,
        new_commits,
        replies,
        verdict,
    })
}

const EPIC_CHILD_FIELDS: &str = r#"
  __typename id number title url createdAt updatedAt issueType { name }
  author { login } repository { nameWithOwner }
  assignees(first: 3) { nodes { login } }
  comments { totalCount }
  state stateReason closedAt
  subIssuesSummary { total completed }
  closedByPullRequestsReferences(first: 5, includeClosedPrs: true) { nodes {
    __typename number title url isDraft createdAt updatedAt reviewDecision mergeable state
    author { login } repository { nameWithOwner }
    commits(last: 1) { nodes { commit { statusCheckRollup { state } } } }
    autoMergeRequest { mergeMethod }
    mergeQueueEntry { position state }
  } }
"#;

/// GitHub allows eight levels of sub-issues with 100 issues each.
const EPIC_DEPTH: usize = 8;
const EPIC_PAGE: i64 = 100;
const EPIC_PARENTS_PER_QUERY: usize = 20;

/// `(owner/repo, number)` of an issue's web address.
pub fn issue_ref(url: &str) -> Option<(String, i64)> {
    let mut parts = url.strip_prefix("https://github.com/")?.split('/');
    let (owner, repo) = (parts.next()?, parts.next()?);
    if parts.next()? != "issues" {
        return None;
    }
    let number = parts.next()?.split(['#', '?']).next()?.parse().ok()?;
    Some((format!("{owner}/{repo}"), number))
}

/// The first issue or pull request a text mentions, as `#1`, `owner/repo#1`
/// or a web address. A bare `#1` is in `repo`.
fn mentioned(text: &str, repo: &str) -> Option<(String, i64)> {
    for word in text.split(|c: char| c.is_whitespace() || "()[]<>,;`*".contains(c)) {
        if let Some((owner_repo, number)) = word.split_once('#') {
            let digits: String = number.chars().take_while(char::is_ascii_digit).collect();
            let number = digits.parse::<i64>();
            match (owner_repo.split('/').count(), number) {
                (_, Ok(n)) if owner_repo.is_empty() => return Some((repo.to_string(), n)),
                (2, Ok(n)) => return Some((owner_repo.to_string(), n)),
                _ => {}
            }
        }
        if let Some(found) = issue_ref(&word.replacen("/pull/", "/issues/", 1)) {
            return Some(found);
        }
    }
    None
}

/// Headings whose checklists say when the epic is done, not what is left to do.
const CRITERIA_HEADINGS: [&str; 4] = ["done when", "acceptance", "definition of done", "akzeptanz"];

/// The `- [ ]` lines of an issue's text as (ticked, text).
fn checklist(body: &str) -> Vec<(bool, String)> {
    let mut out = Vec::new();
    let mut fenced = false;
    let mut criteria = false;
    for line in body.lines().map(str::trim) {
        if line.starts_with("```") {
            fenced = !fenced;
        }
        if fenced {
            continue;
        }
        if line.starts_with('#') && line.trim_start_matches('#').starts_with(' ') {
            let heading = line.to_lowercase();
            criteria = CRITERIA_HEADINGS.iter().any(|h| heading.contains(h));
            continue;
        }
        let bullet = line.strip_prefix(['-', '*', '+']).or_else(|| {
            line.split_once(". ")
                .filter(|(n, _)| n.parse::<u32>().is_ok())
                .map(|(_, r)| r)
        });
        let Some(rest) = bullet.map(str::trim_start).filter(|_| !criteria) else {
            continue;
        };
        let (done, text) = match (
            rest.strip_prefix("[ ]"),
            rest.strip_prefix("[x]").or(rest.strip_prefix("[X]")),
        ) {
            (Some(t), _) => (false, t),
            (_, Some(t)) => (true, t),
            _ => continue,
        };
        let text = text.replace(['`', '*'], "").trim().to_string();
        if !text.is_empty() {
            out.push((done, text));
        }
    }
    out
}

fn parse_epic_child(n: &Value, depth: usize) -> Option<EpicChild> {
    let linked = n
        .pointer("/closedByPullRequestsReferences/nodes")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    Some(EpicChild {
        item: parse_item(n)?,
        depth,
        closed: s(n, "/state") == "CLOSED",
        closed_at: n.get("closedAt").and_then(Value::as_str).map(String::from),
        dropped: matches!(s(n, "/stateReason").as_str(), "NOT_PLANNED" | "DUPLICATE"),
        prs: linked
            .iter()
            .filter(|p| s(p, "/state") == "OPEN")
            .filter_map(parse_item)
            .collect(),
        linked_prs: linked
            .iter()
            .filter_map(parse_item)
            .map(|p| (p.repo, p.number))
            .collect(),
    })
}

/// Flattens issues fetched by parent id into reading order.
fn flatten_epic(
    parent: &str,
    depth: usize,
    below: &HashMap<String, Vec<Value>>,
    out: &mut Vec<EpicChild>,
) {
    for n in below.get(parent).map(Vec::as_slice).unwrap_or_default() {
        out.extend(parse_epic_child(n, depth));
        flatten_epic(&s(n, "/id"), depth + 1, below, out);
    }
}

const MERGED_RED_DAYS: i64 = 3;
const MILESTONE_MAX: usize = 10;

/// Inside an `issues` connection, where a PullRequest fragment would not type-check.
const ISSUE_FIELDS: &str = r#"
  __typename number title url createdAt updatedAt issueType { name }
  author { login } repository { nameWithOwner }
  labels(first: 6) { nodes { name color } }
  assignees(first: 5) { nodes { login } }
  comments { totalCount }
"#;

/// Whether the default branch passed on any commit after the merge. The tip
/// alone won't do: its checks are pending after every push. Follows first
/// parents, since history also lists commits that only passed on a side branch.
fn green_since_merge(n: &Value) -> bool {
    let target = "/repository/defaultBranchRef/target";
    let merge = s(n, "/mergeCommit/oid");
    let commits = n
        .pointer(&format!("{target}/history/nodes"))
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    let mut oid = s(n, &format!("{target}/oid"));
    for c in commits {
        if oid == merge {
            return false;
        }
        if s(c, "/oid") != oid {
            continue;
        }
        if s(c, "/statusCheckRollup/state") == "SUCCESS" {
            return true;
        }
        oid = s(c, "/parents/nodes/0/oid");
    }
    false
}

fn merged_status(n: &Value) -> Option<&'static str> {
    let state = |ptr: &str| n.pointer(ptr).and_then(Value::as_str);
    let red = |st: Option<&str>| matches!(st, Some("FAILURE" | "ERROR"));
    let merge = state("/mergeCommit/statusCheckRollup/state");
    n.pointer("/mergeCommit/oid")?;
    Some(match merge {
        Some("PENDING" | "EXPECTED") => "pending",
        st if red(st) => {
            if red(state(
                "/mergeCommit/parents/nodes/0/statusCheckRollup/state",
            )) {
                "alreadyRed"
            } else if green_since_merge(n) {
                "fixed"
            } else {
                "red"
            }
        }
        _ => "green",
    })
}

const PROJECT_FIELDS: &str = r#"
  ... on Issue {
    projectItems(first: 10) { nodes {
      project { number }
      status: fieldValueByName(name: "Status") { ... on ProjectV2ItemFieldSingleSelectValue { name } }
    } }
  }
"#;

const COMMENT_FIELDS: &str = r#"
  ... on PullRequest { recentComments: comments(last: 20) { nodes { databaseId body url createdAt author { login } } } }
  ... on Issue { recentComments: comments(last: 20) { nodes { databaseId body url createdAt author { login } } } }
"#;

fn s(v: &Value, ptr: &str) -> String {
    v.pointer(ptr)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn parse_item(n: &Value) -> Option<Item> {
    let kind = match n.get("__typename")?.as_str()? {
        "PullRequest" => "pr",
        "Issue" => "issue",
        _ => return None,
    };
    let nodes = |ptr: &str| -> Vec<Value> {
        n.pointer(ptr)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    };
    Some(Item {
        kind: kind.into(),
        repo: s(n, "/repository/nameWithOwner"),
        number: n.get("number")?.as_i64()?,
        title: s(n, "/title"),
        url: s(n, "/url"),
        author: s(n, "/author/login"),
        created_at: s(n, "/createdAt"),
        updated_at: s(n, "/updatedAt"),
        is_draft: n.get("isDraft").and_then(Value::as_bool).unwrap_or(false),
        review_decision: n
            .get("reviewDecision")
            .and_then(Value::as_str)
            .map(String::from),
        checks: n
            .pointer("/commits/nodes/0/commit/statusCheckRollup/state")
            .and_then(Value::as_str)
            .map(String::from),
        labels: nodes("/labels/nodes")
            .iter()
            .map(|l| Label {
                name: s(l, "/name"),
                color: s(l, "/color"),
            })
            .collect(),
        assignees: nodes("/assignees/nodes")
            .iter()
            .map(|a| s(a, "/login"))
            .collect(),
        comment_count: n
            .pointer("/comments/totalCount")
            .and_then(Value::as_i64)
            .unwrap_or(0),
        changed_lines: n
            .get("additions")
            .and_then(Value::as_i64)
            .zip(n.get("deletions").and_then(Value::as_i64))
            .map(|(added, deleted)| added + deleted),
        issue_type: n
            .pointer("/issueType/name")
            .and_then(Value::as_str)
            .map(String::from),
        auto_merge: n
            .pointer("/autoMergeRequest/mergeMethod")
            .and_then(Value::as_str)
            .map(String::from),
        merge_queue: n
            .get("mergeQueueEntry")
            .filter(|e| e.is_object())
            .map(|e| QueueEntry {
                position: e.get("position").and_then(Value::as_i64),
                state: s(e, "/state"),
            }),
        rereview: None,
        sub_issues: n
            .get("subIssuesSummary")
            .filter(|v| v.is_object())
            .map(|v| SubIssues {
                total: v.get("total").and_then(Value::as_i64).unwrap_or(0),
                completed: v.get("completed").and_then(Value::as_i64).unwrap_or(0),
            }),
        mergeable: n.get("mergeable").and_then(Value::as_str).map(String::from),
        projects: nodes("/projectItems/nodes")
            .iter()
            .filter_map(|p| {
                Some(ProjectStatus {
                    number: p.pointer("/project/number")?.as_i64()?,
                    status: p
                        .pointer("/status/name")
                        .and_then(Value::as_str)
                        .map(String::from),
                })
            })
            .collect(),
        comments: nodes("/recentComments/nodes")
            .iter()
            .filter_map(|c| {
                Some(Comment {
                    id: c.get("databaseId")?.as_i64()?,
                    author: s(c, "/author/login"),
                    body: s(c, "/body"),
                    url: s(c, "/url"),
                    created_at: s(c, "/createdAt"),
                })
            })
            .collect(),
    })
}

fn parse_search(v: &Value) -> Vec<Item> {
    v.get("nodes")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(parse_item).collect())
        .unwrap_or_default()
}

impl Gh {
    pub fn new(token: String, configured: Option<String>) -> Self {
        let http = reqwest::Client::builder()
            .user_agent("sentinel")
            .build()
            .expect("http client");
        Self {
            http,
            token: Arc::new(RwLock::new(token)),
            configured,
            health: Arc::default(),
        }
    }

    pub fn health(&self) -> Health {
        self.health.lock().unwrap().clone()
    }

    pub fn token(&self) -> String {
        self.token.read().unwrap().clone()
    }

    /// Sends with the current token. A 401 re-resolves the token once, so a
    /// `gh auth login` or a rotated token is picked up without a restart.
    async fn send(&self, build: impl Fn() -> RequestBuilder) -> Result<Response> {
        if let Some(until) = self.health().blocked_until.filter(|u| *u > now()) {
            return Err(AuthError::RateLimited { reset: until }.into());
        }
        let token = self.token();
        let res = build().bearer_auth(&token).send().await?;
        if res.status() == StatusCode::UNAUTHORIZED
            && let Ok(fresh) = resolve_token(self.configured.as_deref()).await
            && fresh != token
        {
            *self.token.write().unwrap() = fresh.clone();
            let res = build().bearer_auth(&fresh).send().await?;
            return self.inspect(res).await;
        }
        self.inspect(res).await
    }

    async fn inspect(&self, res: Response) -> Result<Response> {
        let status = res.status();
        {
            let mut h = self.health.lock().unwrap();
            if let Some(v) = res
                .headers()
                .get("x-oauth-scopes")
                .and_then(|v| v.to_str().ok())
            {
                h.scopes = Some(
                    v.split(',')
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect(),
                );
            }
            if let Some(v) = header_i64(&res, "x-ratelimit-remaining") {
                h.rate_remaining = Some(v);
            }
            if let Some(v) = header_i64(&res, "x-ratelimit-limit") {
                h.rate_limit = Some(v);
            }
            if let Some(v) = header_i64(&res, "x-ratelimit-reset") {
                h.rate_reset = Some(v);
            }
        }
        if status.is_success() {
            return Ok(res);
        }
        if status == StatusCode::UNAUTHORIZED {
            return Err(AuthError::Unauthorized {
                configured: self.configured.is_some(),
            }
            .into());
        }
        if status == StatusCode::FORBIDDEN || status == StatusCode::TOO_MANY_REQUESTS {
            if let Some(sso) = res
                .headers()
                .get("x-github-sso")
                .and_then(|v| v.to_str().ok())
            {
                let url = sso
                    .split(';')
                    .find_map(|p| p.trim().strip_prefix("url="))
                    .map(str::to_string);
                return Err(AuthError::Sso { url }.into());
            }
            let retry_after = header_i64(&res, "retry-after");
            let exhausted = header_i64(&res, "x-ratelimit-remaining") == Some(0);
            if retry_after.is_some() || exhausted {
                let reset = retry_after
                    .map(|s| now() + s)
                    .or_else(|| header_i64(&res, "x-ratelimit-reset"))
                    .unwrap_or_else(|| now() + 60);
                self.health.lock().unwrap().blocked_until = Some(reset);
                return Err(AuthError::RateLimited { reset }.into());
            }
        }
        let body: Value = res.json().await.unwrap_or(Value::Null);
        let message = body["message"].as_str().unwrap_or("").to_string();
        if status == StatusCode::FORBIDDEN {
            return Err(AuthError::Forbidden { message }.into());
        }
        bail!("GitHub {status}: {message}")
    }

    fn graphql_error(&self, errors: &Value) -> anyhow::Error {
        let list = errors.as_array().cloned().unwrap_or_default();
        for e in &list {
            let kind = e["type"].as_str().unwrap_or("");
            let message = e["message"].as_str().unwrap_or("").to_string();
            if is_rate_limit(e) {
                let reset = self.health().rate_reset.unwrap_or_else(|| now() + 60);
                self.health.lock().unwrap().blocked_until = Some(reset);
                return AuthError::RateLimited { reset }.into();
            }
            if kind == "INSUFFICIENT_SCOPES" {
                return AuthError::MissingScope {
                    scope: scope_in(&message),
                    message,
                }
                .into();
            }
            if message.contains("SAML enforcement") {
                return AuthError::Sso { url: None }.into();
            }
        }
        anyhow!("GitHub GraphQL error: {errors}")
    }

    pub async fn graphql(&self, query: &str, variables: Value) -> Result<Value> {
        let body = json!({ "query": query, "variables": variables });
        let res: Value = self
            .send(|| self.http.post(format!("{API}/graphql")).json(&body))
            .await?
            .json()
            .await?;
        if let Some(errors) = res.get("errors").filter(|e| !e.is_null()) {
            return Err(self.graphql_error(errors));
        }
        res.get("data")
            .cloned()
            .ok_or_else(|| anyhow!("GraphQL response without data"))
    }

    pub async fn viewer(&self) -> Result<String> {
        let data = self
            .graphql("query { viewer { login } }", json!({}))
            .await?;
        Ok(s(&data, "/viewer/login"))
    }

    pub async fn overview(&self, target: &crate::config::Target) -> Result<Overview> {
        let qualifier = target.search_qualifier();
        let (main, views, next_release, merged, epics, milestones) = tokio::join!(
            self.main_sections(&qualifier),
            async {
                let mut out = Vec::new();
                for v in &target.views {
                    out.push(self.view(target, v).await);
                }
                out
            },
            self.next_release(target, None),
            self.recent_merges(&qualifier),
            self.epics(&qualifier),
            self.milestones(target)
        );
        let mut o = main?;
        o.merged = merged.unwrap_or_default();
        o.merged.retain(|m| target.covers(&m.repo));
        o.epics = epics.unwrap_or_default();
        o.epics.retain(|i| target.covers(&i.repo));
        o.milestones = milestones.unwrap_or_default();
        o.views = views;
        // A section of its own; failing to fetch it must not blank the rest.
        o.next_release = next_release.unwrap_or_default();
        let keep = |items: &mut Vec<Item>| items.retain(|i| target.covers(&i.repo));
        keep(&mut o.reviews);
        keep(&mut o.rereviews);
        keep(&mut o.my_prs);
        keep(&mut o.assigned);
        keep(&mut o.mentioned);
        keep(&mut o.unassigned);
        for v in &mut o.views {
            keep(&mut v.items);
        }
        Ok(o)
    }

    /// Review requests, unanswered mentions and assigned issues: worth a
    /// notification when new.
    pub async fn needs_you(
        &self,
        target: &crate::config::Target,
    ) -> Result<Vec<(&'static str, Item)>> {
        let o = self.main_sections(&target.search_qualifier()).await?;
        Ok([
            ("Review requested", o.reviews),
            ("Mentioned", o.mentioned),
            ("Assigned", o.assigned),
        ]
        .into_iter()
        .flat_map(|(why, items)| items.into_iter().map(move |i| (why, i)))
        .filter(|(_, i)| target.covers(&i.repo))
        .collect())
    }

    pub async fn sector_epics(&self, target: &crate::config::Target) -> Result<Vec<Item>> {
        let mut epics = self.epics(&target.search_qualifier()).await?;
        epics.retain(|i| target.covers(&i.repo));
        Ok(epics)
    }

    async fn issue_node(&self, repo: &str, number: i64, fields: &str) -> Result<Value> {
        let (owner, name) = repo.split_once('/').context("repo must be owner/name")?;
        let data = self
            .graphql(
                &format!(
                    "query($o: String!, $r: String!, $n: Int!) {{ repository(owner: $o, name: $r) {{ issue(number: $n) {{ {fields} }} }} }}"
                ),
                json!({ "o": owner, "r": name, "n": number }),
            )
            .await?;
        data.pointer("/repository/issue")
            .filter(|v| v.is_object())
            .cloned()
            .with_context(|| format!("no issue {repo}#{number}"))
    }

    /// Fetched level by level, asking for exactly as many children as each
    /// issue has: the rate limit charges for what a query could return.
    pub async fn epic_tree(&self, repo: &str, number: i64) -> Result<EpicTree> {
        let root = self
            .issue_node(repo, number, &format!("{EPIC_CHILD_FIELDS} body"))
            .await?;
        let mut below: HashMap<String, Vec<Value>> = HashMap::new();
        let mut level = vec![root.clone()];
        for _ in 0..EPIC_DEPTH {
            let parents: Vec<(String, i64)> = level
                .iter()
                .filter_map(|n| {
                    let total = n.pointer("/subIssuesSummary/total")?.as_i64()?;
                    (total > 0).then(|| (s(n, "/id"), total.min(EPIC_PAGE)))
                })
                .collect();
            level.clear();
            for chunk in parents.chunks(EPIC_PARENTS_PER_QUERY) {
                let parts: Vec<String> = chunk
                    .iter()
                    .enumerate()
                    .map(|(i, (id, total))| {
                        format!(
                            r#"p{i}: node(id: "{id}") {{ ... on Issue {{ subIssues(first: {total}) {{ nodes {{ {EPIC_CHILD_FIELDS} }} }} }} }}"#
                        )
                    })
                    .collect();
                let data = self
                    .graphql(&format!("query {{ {} }}", parts.join("\n")), json!({}))
                    .await?;
                for (i, (id, _)) in chunk.iter().enumerate() {
                    let nodes: Vec<Value> = data
                        .pointer(&format!("/p{i}/subIssues/nodes"))
                        .and_then(Value::as_array)
                        .map(|a| a.iter().filter(|n| n.is_object()).cloned().collect())
                        .unwrap_or_default();
                    level.extend(nodes.iter().cloned());
                    below.insert(id.clone(), nodes);
                }
            }
            if level.is_empty() {
                break;
            }
        }
        let mut children = Vec::new();
        flatten_epic(&s(&root, "/id"), 0, &below, &mut children);
        let tasks = self.epic_tasks(&s(&root, "/body"), repo, &children).await;
        Ok(EpicTree {
            tasks,
            epic: parse_item(&root).context("unreadable epic")?,
            closed: s(&root, "/state") == "CLOSED",
            children,
        })
    }

    /// The epic's checklist, without lines about its sub-issues or their PRs.
    /// A line is done once ticked, or once its issue is closed or PR merged.
    async fn epic_tasks(&self, body: &str, repo: &str, children: &[EpicChild]) -> Vec<EpicTask> {
        let same = |repo: &str, number: i64, r: &(String, i64)| {
            number == r.1 && repo.eq_ignore_ascii_case(&r.0)
        };
        let lines: Vec<_> = checklist(body)
            .into_iter()
            .map(|(done, text)| (done, mentioned(&text, repo), text))
            .filter(|(_, r, _)| {
                !r.as_ref().is_some_and(|r| {
                    children.iter().any(|c| {
                        same(&c.item.repo, c.item.number, r)
                            || c.linked_prs
                                .iter()
                                .any(|(repo, number)| same(repo, *number, r))
                    })
                })
            })
            .collect();
        let parts: Vec<String> = lines
            .iter()
            .enumerate()
            .filter_map(|(i, (_, r, _))| {
                let (repo, number) = r.as_ref()?;
                let (owner, name) = repo.split_once('/')?;
                Some(format!(
                    r#"r{i}: repository(owner: {}, name: {}) {{ issueOrPullRequest(number: {number}) {{
                      {ITEM_FIELDS}
                      ... on Issue {{ issueState: state }}
                      ... on PullRequest {{ prState: state }}
                    }} }}"#,
                    json!(owner),
                    json!(name)
                ))
            })
            .collect();
        // One mention that leads nowhere fails the query; the list still shows.
        let data = match parts.is_empty() {
            true => Value::Null,
            false => self
                .graphql(&format!("query {{ {} }}", parts.join("\n")), json!({}))
                .await
                .unwrap_or_default(),
        };
        lines
            .into_iter()
            .enumerate()
            .map(|(i, (ticked, r, text))| {
                let n = &data[format!("r{i}")]["issueOrPullRequest"];
                EpicTask {
                    text,
                    done: ticked || s(n, "/issueState") == "CLOSED" || s(n, "/prState") == "MERGED",
                    url: r
                        .map(|(repo, number)| format!("https://github.com/{repo}/issues/{number}")),
                    item: parse_item(n),
                }
            })
            .collect()
    }

    pub async fn add_sub_issue(&self, repo: &str, number: i64, url: &str) -> Result<()> {
        let parent = s(&self.issue_node(repo, number, "id").await?, "/id");
        self.graphql(
            "mutation($id: ID!, $url: String!) { addSubIssue(input: { issueId: $id, subIssueUrl: $url }) { issue { id } } }",
            json!({ "id": parent, "url": url }),
        )
        .await?;
        Ok(())
    }

    /// Open issues of type Epic with their sub-issue progress and project
    /// Status. Without the `read:project` scope they come without a Status.
    async fn epics(&self, qualifier: &str) -> Result<Vec<Item>> {
        let q = format!("is:open is:issue type:Epic {qualifier} archived:false sort:updated-desc");
        let query = |project: &str| {
            format!(
                r#"query($q: String!) {{ search(type: ISSUE, query: $q, first: 50) {{ nodes {{
                  {f}
                  ... on Issue {{ subIssuesSummary {{ total completed }} }}
                  {project}
                }} }} }}"#,
                f = ITEM_FIELDS
            )
        };
        let data = match self
            .graphql(&query(PROJECT_FIELDS), json!({ "q": q }))
            .await
        {
            Ok(d) => d,
            Err(_) => self.graphql(&query(""), json!({ "q": q })).await?,
        };
        Ok(parse_search(&data["search"]))
    }

    /// The next open milestones by due date across the sector's repos.
    async fn milestones(&self, target: &crate::config::Target) -> Result<Vec<Milestone>> {
        let repos = self.sector_repos(target).await?;
        if repos.is_empty() {
            return Ok(Vec::new());
        }
        let parts: Vec<String> = repos
            .iter()
            .enumerate()
            .filter_map(|(i, r)| {
                let (owner, name) = r.split_once('/')?;
                Some(format!(
                    r#"r{i}: repository(owner: "{owner}", name: "{name}") {{
                      milestones(states: OPEN, first: 5, orderBy: {{ field: DUE_DATE, direction: ASC }}) {{ nodes {{
                        title url dueOn
                        closed: issues(states: CLOSED) {{ totalCount }}
                        issues(states: OPEN, first: 30) {{ totalCount nodes {{ {f} }} }}
                      }} }}
                    }}"#,
                    f = ISSUE_FIELDS
                ))
            })
            .collect();
        let data = self
            .graphql(
                &format!("query {{ viewer {{ login }} {} }}", parts.join("\n")),
                json!({}),
            )
            .await?;
        let login = s(&data, "/viewer/login");
        let mut out = Vec::new();
        for (i, repo) in repos.iter().enumerate() {
            let nodes = data
                .pointer(&format!("/r{i}/milestones/nodes"))
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            for m in nodes {
                let open = m
                    .pointer("/issues/totalCount")
                    .and_then(Value::as_i64)
                    .unwrap_or(0);
                if open == 0 {
                    continue;
                }
                let mut issues = parse_search(&m["issues"]);
                let rank = |i: &Item| {
                    if i.assignees.iter().any(|a| a.eq_ignore_ascii_case(&login)) {
                        0
                    } else if i.assignees.is_empty() {
                        1
                    } else {
                        2
                    }
                };
                issues.sort_by_key(rank);
                out.push(Milestone {
                    repo: repo.clone(),
                    title: s(&m, "/title"),
                    url: s(&m, "/url"),
                    due_on: m.get("dueOn").and_then(Value::as_str).map(String::from),
                    open,
                    closed: m
                        .pointer("/closed/totalCount")
                        .and_then(Value::as_i64)
                        .unwrap_or(0),
                    issues,
                });
            }
        }
        // Dated milestones by due date, undated ones after them.
        out.sort_by(|a, b| match (&a.due_on, &b.due_on) {
            (Some(x), Some(y)) => x.cmp(y),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => a.title.cmp(&b.title),
        });
        out.truncate(MILESTONE_MAX);
        Ok(out)
    }

    /// Your PRs merged into the default branch: the last day, and up to three
    /// days while their merge commit's CI is red or still running.
    async fn recent_merges(&self, qualifier: &str) -> Result<Vec<MergedPr>> {
        let now = chrono::Utc::now();
        let since = (now - chrono::Duration::days(MERGED_RED_DAYS))
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        let data = self
            .graphql(
                r#"query($q: String!) {
                  search(type: ISSUE, query: $q, first: 30) { nodes { ... on PullRequest {
                    number title url mergedAt baseRefName
                    repository { nameWithOwner defaultBranchRef { name target { ... on Commit { oid history(first: 20) { nodes { oid statusCheckRollup { state } parents(first: 1) { nodes { oid } } } } } } } }
                    mergeCommit { oid statusCheckRollup { state } parents(first: 1) { nodes { statusCheckRollup { state } } } }
                  } } }
                }"#,
                json!({ "q": format!("is:pr is:merged author:@me merged:>={since} {qualifier} archived:false sort:updated-desc") }),
            )
            .await?;
        let day_ago =
            (now - chrono::Duration::days(1)).to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        let mut out: Vec<MergedPr> = data
            .pointer("/search/nodes")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|n| s(n, "/baseRefName") == s(n, "/repository/defaultBranchRef/name"))
            .filter_map(|n| {
                let status = merged_status(n)?;
                let merged_at = s(n, "/mergedAt");
                if merged_at < day_ago && !matches!(status, "red" | "pending") {
                    return None;
                }
                Some(MergedPr {
                    repo: s(n, "/repository/nameWithOwner"),
                    number: n.get("number")?.as_i64()?,
                    title: s(n, "/title"),
                    url: s(n, "/url"),
                    merged_at,
                    status: status.into(),
                })
            })
            .collect();
        out.sort_by(|a, b| b.merged_at.cmp(&a.merged_at));
        Ok(out)
    }

    /// A PR's state (`OPEN`, `MERGED` or `CLOSED`) and its head commit's
    /// check rollup.
    pub async fn pr_checks(&self, repo: &str, number: i64) -> Result<(String, Option<String>)> {
        let (owner, name) = repo
            .split_once('/')
            .ok_or_else(|| anyhow!("not an owner/repo: {repo}"))?;
        let data = self
            .graphql(
                r#"query($owner: String!, $name: String!, $number: Int!) {
                  repository(owner: $owner, name: $name) {
                    pullRequest(number: $number) {
                      state
                      commits(last: 1) { nodes { commit { statusCheckRollup { state } } } }
                    }
                  }
                }"#,
                json!({ "owner": owner, "name": name, "number": number }),
            )
            .await?;
        let pr = data
            .pointer("/repository/pullRequest")
            .filter(|v| v.is_object())
            .ok_or_else(|| anyhow!("{repo}#{number} not found"))?;
        Ok((
            s(pr, "/state"),
            pr.pointer("/commits/nodes/0/commit/statusCheckRollup/state")
                .and_then(Value::as_str)
                .map(String::from),
        ))
    }

    async fn main_sections(&self, qualifier: &str) -> Result<Overview> {
        let query = format!(
            r#"query($reviews: String!, $mine: String!, $assigned: String!, $mentioned: String!, $unassigned: String!, $reviewed: String!, $commented: String!) {{
              viewer {{ login }}
              reviews: search(type: ISSUE, query: $reviews, first: 50) {{ nodes {{ {f} }} }}
              reviewed: search(type: ISSUE, query: $reviewed, first: 30) {{ nodes {{ {f} {r} }} }}
              commented: search(type: ISSUE, query: $commented, first: 30) {{ nodes {{ {f} {r} }} }}
              mine: search(type: ISSUE, query: $mine, first: 50) {{ nodes {{ {f} }} }}
              assigned: search(type: ISSUE, query: $assigned, first: 50) {{ nodes {{ {f} }} }}
              mentioned: search(type: ISSUE, query: $mentioned, first: 30) {{ nodes {{ {f} {m} }} }}
              unassigned: search(type: ISSUE, query: $unassigned, first: 30) {{ nodes {{ {f} }} }}
            }}"#,
            f = ITEM_FIELDS,
            m = MENTION_FIELDS,
            r = REREVIEW_FIELDS
        );
        let q = |rest: &str| format!("{rest} {qualifier} archived:false sort:updated-desc");
        let data = self
            .graphql(
                &query,
                json!({
                    "reviews": q("is:open is:pr review-requested:@me"),
                    "mine": q("is:open is:pr author:@me"),
                    "assigned": q("is:open is:issue assignee:@me"),
                    "mentioned": q("is:open mentions:@me -assignee:@me -author:@me"),
                    "unassigned": q("is:open is:issue no:assignee"),
                    "reviewed": q("is:open is:pr reviewed-by:@me -author:@me -review-requested:@me"),
                    "commented": q("is:open is:pr commenter:@me -author:@me -review-requested:@me"),
                }),
            )
            .await?;
        let login = s(&data, "/viewer/login");
        // Dependency bumps have their own page, even when they request your review.
        let not_dependabot = |i: &Item| i.author != "dependabot";
        let reviews: Vec<Item> = parse_search(&data["reviews"])
            .into_iter()
            .filter(not_dependabot)
            .collect();
        let mentioned: Vec<Item> = data
            .pointer("/mentioned/nodes")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|n| mention_still_open(n, &login))
            .filter_map(parse_item)
            .filter(not_dependabot)
            .filter(|i| !reviews.iter().any(|r| r.url == i.url))
            .collect();
        let mut rereviews: Vec<Item> = Vec::new();
        for n in ["/reviewed/nodes", "/commented/nodes"]
            .iter()
            .filter_map(|p| data.pointer(p).and_then(Value::as_array))
            .flatten()
        {
            let Some(mut item) = parse_item(n) else {
                continue;
            };
            if !not_dependabot(&item)
                || rereviews.iter().any(|r| r.url == item.url)
                || reviews.iter().chain(&mentioned).any(|r| r.url == item.url)
            {
                continue;
            }
            if let Some(rr) = rereview(n, &login) {
                item.rereview = Some(rr);
                rereviews.push(item);
            }
        }
        Ok(Overview {
            reviews,
            rereviews,
            my_prs: parse_search(&data["mine"]),
            assigned: parse_search(&data["assigned"]),
            mentioned,
            unassigned: parse_search(&data["unassigned"]),
            views: Vec::new(),
            next_release: Vec::new(),
            merged: Vec::new(),
            epics: Vec::new(),
            milestones: Vec::new(),
            errors: None,
            errors_error: None,
            fetched_at: chrono::Utc::now().to_rfc3339(),
        })
    }

    /// Search cannot filter on a project's Status field, so status filtering
    /// happens here on up to 100 results.
    async fn view(
        &self,
        target: &crate::config::Target,
        v: &crate::config::IssueView,
    ) -> ViewResult {
        let query = v.search_query(target);
        let mut result = ViewResult {
            id: v.id.clone(),
            title: if v.title.trim().is_empty() {
                "Open issues".into()
            } else {
                v.title.clone()
            },
            query: query.clone(),
            items: Vec::new(),
            error: None,
        };
        let fields = if v.project.is_some() {
            format!("{ITEM_FIELDS} {PROJECT_FIELDS}")
        } else {
            ITEM_FIELDS.to_string()
        };
        let first = if v.statuses.is_empty() { 50 } else { 100 };
        let gql = format!(
            r#"query($q: String!) {{ search(type: ISSUE, query: $q, first: {first}) {{ nodes {{ {fields} }} }} }}"#
        );
        match self.graphql(&gql, json!({ "q": query })).await {
            Ok(data) => {
                let mut items = parse_search(&data["search"]);
                if let Some(project) = v.project {
                    items.retain_mut(|i| {
                        i.projects.retain(|p| p.number == project as i64);
                        v.statuses.is_empty()
                            || i.projects.iter().any(|p| {
                                p.status.as_deref().is_some_and(|s| {
                                    v.statuses.iter().any(|w| w.eq_ignore_ascii_case(s))
                                })
                            })
                    });
                }
                result.items = items;
            }
            Err(e) => result.error = Some(format!("{e:#}")),
        }
        result
    }

    /// Issue types and projects (with their Status options) of an org or user.
    pub async fn owner_meta(&self, owner: &str) -> Result<OwnerMeta> {
        let projects = r#"repositories(first: 100, isArchived: false, orderBy: { field: PUSHED_AT, direction: DESC }) { nodes { nameWithOwner } }
        projectsV2(first: 50, orderBy: { field: UPDATED_AT, direction: DESC }) { nodes {
            number title closed
            field(name: "Status") { ... on ProjectV2SingleSelectField { options { name } } }
        } }"#;
        let data = self
            .graphql(
                &format!(
                    r#"query($login: String!) {{ repositoryOwner(login: $login) {{
                        ... on Organization {{ issueTypes(first: 50) {{ nodes {{ name }} }} {projects} }}
                        ... on User {{ {projects} }}
                    }} }}"#
                ),
                json!({ "login": owner }),
            )
            .await?;
        let o = &data["repositoryOwner"];
        let arr = |ptr: &str| {
            o.pointer(ptr)
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default()
        };
        Ok(OwnerMeta {
            repos: arr("/repositories/nodes")
                .iter()
                .map(|r| s(r, "/nameWithOwner"))
                .collect(),
            issue_types: arr("/issueTypes/nodes")
                .iter()
                .map(|t| s(t, "/name"))
                .collect(),
            projects: arr("/projectsV2/nodes")
                .iter()
                .filter(|p| !p["closed"].as_bool().unwrap_or(false))
                .map(|p| ProjectMeta {
                    number: p["number"].as_i64().unwrap_or(0),
                    title: s(p, "/title"),
                    statuses: p
                        .pointer("/field/options")
                        .and_then(Value::as_array)
                        .map(|a| a.iter().map(|x| s(x, "/name")).collect())
                        .unwrap_or_default(),
                })
                .collect(),
        })
    }

    /// Issues and PRs updated since `since`, with their latest comments.
    pub async fn updated_since(&self, qualifier: &str, since: &str) -> Result<Vec<Item>> {
        let query = format!(
            r#"query($q: String!) {{ search(type: ISSUE, query: $q, first: 50) {{ nodes {{ {ITEM_FIELDS} {COMMENT_FIELDS} }} }} }}"#
        );
        let data = self
            .graphql(
                &query,
                json!({ "q": format!("{qualifier} updated:>={since} sort:updated-asc") }),
            )
            .await?;
        Ok(parse_search(&data["search"]))
    }

    pub async fn comment(&self, repo: &str, number: i64, body: &str) -> Result<String> {
        let payload = json!({ "body": body });
        let res: Value = self
            .send(|| {
                self.http
                    .post(format!("{API}/repos/{repo}/issues/{number}/comments"))
                    .header("Accept", "application/vnd.github+json")
                    .json(&payload)
            })
            .await
            .context("posting comment")?
            .json()
            .await?;
        Ok(s(&res, "/html_url"))
    }

    pub async fn create_issue(&self, repo: &str, title: &str, body: &str) -> Result<String> {
        let payload = json!({ "title": title, "body": body });
        let res: Value = self
            .send(|| {
                self.http
                    .post(format!("{API}/repos/{repo}/issues"))
                    .header("Accept", "application/vnd.github+json")
                    .json(&payload)
            })
            .await
            .context("creating issue")?
            .json()
            .await?;
        Ok(s(&res, "/html_url"))
    }

    pub async fn react(&self, repo: &str, comment_id: i64, content: &str) -> Result<()> {
        let payload = json!({ "content": content });
        self.send(|| {
            self.http
                .post(format!(
                    "{API}/repos/{repo}/issues/comments/{comment_id}/reactions"
                ))
                .header("Accept", "application/vnd.github+json")
                .json(&payload)
        })
        .await?;
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseInfo {
    pub tag: String,
    pub name: Option<String>,
    pub url: String,
    pub published_at: Option<String>,
    pub prerelease: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvStatus {
    pub environment: String,
    pub state: Option<String>,
    pub ref_name: Option<String>,
    pub sha: String,
    pub created_at: String,
    pub creator: Option<String>,
    pub log_url: Option<String>,
    pub environment_url: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowRun {
    pub name: String,
    pub status: String,
    pub conclusion: Option<String>,
    pub url: String,
    pub branch: Option<String>,
    pub event: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrRef {
    pub number: i64,
    pub title: String,
    pub url: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoReleases {
    pub repo: String,
    pub url: String,
    pub default_branch: Option<String>,
    pub latest_release: Option<ReleaseInfo>,
    /// Commits on the default branch since the latest release.
    pub unreleased_commits: Option<i64>,
    /// Issues the next release carries; empty without a release to count from.
    pub shipped_issues: Vec<Item>,
    pub in_progress_issues: Vec<Item>,
    pub release_pr: Option<PrRef>,
    /// Latest deployment per environment.
    pub environments: Vec<EnvStatus>,
    /// Recent runs of workflows whose name mentions deploy or release.
    pub workflow_runs: Vec<WorkflowRun>,
}

fn safe_name(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
}

impl Gh {
    async fn rest(&self, path: &str) -> Result<Value> {
        Ok(self
            .send(|| {
                self.http
                    .get(format!("{API}{path}"))
                    .header("Accept", "application/vnd.github+json")
            })
            .await?
            .json()
            .await?)
    }

    async fn sector_repos(&self, target: &crate::config::Target) -> Result<Vec<String>> {
        let selected = target.selected_repos();
        let mut repos: Vec<String> = if target.is_repo() {
            vec![target.scope.clone()]
        } else if !selected.is_empty() {
            selected.iter().map(|r| r.to_string()).collect()
        } else {
            let data = self
                .graphql(
                    r#"query($login: String!) { repositoryOwner(login: $login) {
                        repositories(first: 20, isArchived: false, orderBy: { field: PUSHED_AT, direction: DESC }) {
                          nodes { nameWithOwner }
                        } } }"#,
                    json!({ "login": target.scope }),
                )
                .await?;
            data.pointer("/repositoryOwner/repositories/nodes")
                .and_then(Value::as_array)
                .map(|a| a.iter().map(|r| s(r, "/nameWithOwner")).collect())
                .unwrap_or_default()
        };
        for r in target.repo_paths.keys().filter(|r| target.covers(r)) {
            if !repos.iter().any(|x| x.eq_ignore_ascii_case(r)) {
                repos.push(r.clone());
            }
        }
        Ok(repos)
    }

    /// Releases, deployments and deploy workflow runs for a sector's repos.
    /// Org sectors only list repos that release or deploy at all.
    /// Open Dependabot PRs in the sector, passing ones first.
    pub async fn dependabot(&self, target: &crate::config::Target) -> Result<Vec<Item>> {
        let query = format!(
            "query($q: String!) {{ search(type: ISSUE, query: $q, first: 100) {{ nodes {{ {ITEM_FIELDS} }} }} }}"
        );
        let q = format!(
            "is:open is:pr author:app/dependabot {} archived:false sort:updated-desc",
            target.search_qualifier()
        );
        let data = self.graphql(&query, json!({ "q": q })).await?;
        let mut items: Vec<Item> = parse_search(&data["search"])
            .into_iter()
            .filter(|i| target.covers(&i.repo))
            .collect();
        items.sort_by_key(|i| (i.repo.clone(), i.checks.as_deref() != Some("SUCCESS")));
        Ok(items)
    }

    pub async fn releases(&self, target: &crate::config::Target) -> Result<Vec<RepoReleases>> {
        let repos: Vec<(String, String)> = self
            .sector_repos(target)
            .await?
            .into_iter()
            .filter_map(|r| {
                let (o, n) = r.split_once('/')?;
                (safe_name(o) && safe_name(n)).then(|| (o.to_string(), n.to_string()))
            })
            .collect();
        if repos.is_empty() {
            return Ok(Vec::new());
        }
        let fields = r#"
            nameWithOwner url
            defaultBranchRef { name }
            latestRelease { tagName name url publishedAt isPrerelease }
            deployments(first: 40, orderBy: { field: CREATED_AT, direction: DESC }) { nodes {
              environment createdAt commitOid ref { name } creator { login }
              latestStatus { state logUrl environmentUrl }
            } }"#;
        let query = format!(
            "query {{ {} }}",
            repos
                .iter()
                .enumerate()
                .map(|(i, (o, n))| format!(
                    r#"r{i}: repository(owner: "{o}", name: "{n}") {{ {fields} }}"#
                ))
                .collect::<Vec<_>>()
                .join("\n")
        );
        let data = self.graphql(&query, json!({})).await?;

        let pr_search = format!(
            r#"is:pr is:open label:"autorelease: pending" {}"#,
            target.search_qualifier()
        );
        let prs = self
            .graphql(
                r#"query($q: String!) { search(type: ISSUE, query: $q, first: 50) { nodes {
                    ... on PullRequest { number title url repository { nameWithOwner } } } } }"#,
                json!({ "q": pr_search }),
            )
            .await
            .ok();

        let mut out = Vec::new();
        for i in 0..repos.len() {
            let r = &data[format!("r{i}")];
            if r.is_null() {
                continue;
            }
            let repo = s(r, "/nameWithOwner");
            let latest_release =
                r.get("latestRelease")
                    .filter(|v| !v.is_null())
                    .map(|l| ReleaseInfo {
                        tag: s(l, "/tagName"),
                        name: l["name"].as_str().map(String::from),
                        url: s(l, "/url"),
                        published_at: l["publishedAt"].as_str().map(String::from),
                        prerelease: l["isPrerelease"].as_bool().unwrap_or(false),
                    });
            let mut environments: Vec<EnvStatus> = Vec::new();
            for d in r
                .pointer("/deployments/nodes")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let env = s(d, "/environment");
                if env.is_empty() || environments.iter().any(|e| e.environment == env) {
                    continue;
                }
                environments.push(EnvStatus {
                    environment: env,
                    state: d
                        .pointer("/latestStatus/state")
                        .and_then(Value::as_str)
                        .map(String::from),
                    ref_name: d
                        .pointer("/ref/name")
                        .and_then(Value::as_str)
                        .map(String::from),
                    sha: s(d, "/commitOid"),
                    created_at: s(d, "/createdAt"),
                    creator: d
                        .pointer("/creator/login")
                        .and_then(Value::as_str)
                        .map(String::from),
                    log_url: d
                        .pointer("/latestStatus/logUrl")
                        .and_then(Value::as_str)
                        .map(String::from),
                    environment_url: d
                        .pointer("/latestStatus/environmentUrl")
                        .and_then(Value::as_str)
                        .map(String::from),
                });
            }
            let default_branch = r
                .pointer("/defaultBranchRef/name")
                .and_then(Value::as_str)
                .map(String::from);
            let unreleased_commits = match (&latest_release, &default_branch) {
                (Some(rel), Some(branch)) => self
                    .rest(&format!("/repos/{repo}/compare/{}...{branch}", rel.tag))
                    .await
                    .ok()
                    .and_then(|c| c["ahead_by"].as_i64()),
                _ => None,
            };
            let workflow_runs: Vec<WorkflowRun> = self
                .rest(&format!("/repos/{repo}/actions/runs?per_page=40"))
                .await
                .ok()
                .and_then(|v| v["workflow_runs"].as_array().cloned())
                .unwrap_or_default()
                .iter()
                .filter(|w| {
                    let name = w["name"].as_str().unwrap_or_default().to_lowercase();
                    name.contains("deploy") || name.contains("release")
                })
                .take(6)
                .map(|w| WorkflowRun {
                    name: s(w, "/name"),
                    status: s(w, "/status"),
                    conclusion: w["conclusion"].as_str().map(String::from),
                    url: s(w, "/html_url"),
                    branch: w["head_branch"].as_str().map(String::from),
                    event: s(w, "/event"),
                    created_at: s(w, "/created_at"),
                })
                .collect();
            let release_pr = prs
                .as_ref()
                .and_then(|p| p.pointer("/search/nodes").and_then(Value::as_array))
                .and_then(|nodes| {
                    nodes
                        .iter()
                        .find(|n| s(n, "/repository/nameWithOwner").eq_ignore_ascii_case(&repo))
                })
                .map(|n| PrRef {
                    number: n["number"].as_i64().unwrap_or(0),
                    title: s(n, "/title"),
                    url: s(n, "/url"),
                });

            let relevant =
                latest_release.is_some() || !environments.is_empty() || !workflow_runs.is_empty();
            if target.is_repo() || relevant {
                out.push(RepoReleases {
                    url: s(r, "/url"),
                    repo,
                    default_branch,
                    latest_release,
                    unreleased_commits,
                    shipped_issues: Vec::new(),
                    in_progress_issues: Vec::new(),
                    release_pr,
                    environments,
                    workflow_runs,
                });
            }
        }

        let known: Vec<(String, String, String)> = out
            .iter()
            .filter_map(|r| {
                let rel = r.latest_release.as_ref()?;
                Some((r.repo.clone(), rel.tag.clone(), rel.published_at.clone()?))
            })
            .collect();
        if let Ok(next) = self.next_release(target, Some(known)).await {
            for n in next {
                if let Some(r) = out.iter_mut().find(|r| r.repo == n.repo) {
                    r.shipped_issues = n.shipped;
                    r.in_progress_issues = n.in_progress;
                }
            }
        }
        Ok(out)
    }

    /// `(repo, tag, published_at)` of each sector repo's latest release.
    async fn latest_releases(
        &self,
        target: &crate::config::Target,
    ) -> Result<Vec<(String, String, String)>> {
        let repos: Vec<(String, String)> = self
            .sector_repos(target)
            .await?
            .into_iter()
            .filter_map(|r| {
                let (o, n) = r.split_once('/')?;
                (safe_name(o) && safe_name(n)).then(|| (o.to_string(), n.to_string()))
            })
            .collect();
        if repos.is_empty() {
            return Ok(Vec::new());
        }
        let query = format!(
            "query {{ {} }}",
            repos
                .iter()
                .enumerate()
                .map(|(i, (o, n))| {
                    format!(r#"r{i}: repository(owner: "{o}", name: "{n}") {{ nameWithOwner latestRelease {{ tagName publishedAt }} }}"#)
                })
                .collect::<Vec<_>>()
                .join("\n")
        );
        let data = self.graphql(&query, json!({})).await?;
        Ok((0..repos.len())
            .filter_map(|i| {
                let r = &data[format!("r{i}")];
                let tag = r.pointer("/latestRelease/tagName")?.as_str()?;
                let published = r.pointer("/latestRelease/publishedAt")?.as_str()?;
                Some((
                    s(r, "/nameWithOwner"),
                    tag.to_string(),
                    published.to_string(),
                ))
            })
            .collect())
    }

    /// Issues completed since each repo's latest release, plus open issues
    /// with a linked pull request, in one request for the whole sector.
    pub async fn next_release(
        &self,
        target: &crate::config::Target,
        known: Option<Vec<(String, String, String)>>,
    ) -> Result<Vec<NextRelease>> {
        let releases = match known {
            Some(k) => k,
            None => self.latest_releases(target).await?,
        };
        if releases.is_empty() {
            return Ok(Vec::new());
        }
        let mut defs = vec!["$open: String!".to_string()];
        let mut parts = vec![format!(
            "open: search(type: ISSUE, query: $open, first: 50) {{ nodes {{ {ITEM_FIELDS} }} }}"
        )];
        let mut vars = serde_json::Map::new();
        vars.insert(
            "open".into(),
            json!(format!(
                "{} is:issue is:open linked:pr archived:false sort:updated-desc",
                target.search_qualifier()
            )),
        );
        for (i, (repo, _, since)) in releases.iter().enumerate() {
            defs.push(format!("$q{i}: String!"));
            parts.push(format!(
                "s{i}: search(type: ISSUE, query: $q{i}, first: 30) {{ nodes {{ {ITEM_FIELDS} }} }}"
            ));
            vars.insert(
                format!("q{i}"),
                json!(format!("repo:{repo} is:issue is:closed reason:completed closed:>={since} sort:updated-desc")),
            );
        }
        let query = format!("query({}) {{ {} }}", defs.join(", "), parts.join("\n"));
        let data = self.graphql(&query, Value::Object(vars)).await?;
        let open: Vec<Item> = parse_search(&data["open"])
            .into_iter()
            .filter(|i| target.covers(&i.repo))
            .collect();

        Ok(releases
            .into_iter()
            .enumerate()
            .filter_map(|(i, (repo, tag, since))| {
                let shipped = parse_search(&data[format!("s{i}")]);
                let in_progress: Vec<Item> = open
                    .iter()
                    .filter(|o| o.repo.eq_ignore_ascii_case(&repo))
                    .cloned()
                    .collect();
                (!shipped.is_empty() || !in_progress.is_empty()).then_some(NextRelease {
                    repo,
                    since_tag: tag,
                    since,
                    shipped,
                    in_progress,
                })
            })
            .collect())
    }
}

pub async fn resolve_token(configured: Option<&str>) -> Result<String> {
    if let Some(t) = configured.map(str::trim).filter(|t| !t.is_empty()) {
        return Ok(t.to_string());
    }
    let out = tokio::process::Command::new("gh")
        .args(["auth", "token"])
        .output()
        .await
        .context("no GitHub token configured and `gh` is not available")?;
    let token = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if token.is_empty() {
        bail!("no GitHub token configured and `gh auth token` returned nothing");
    }
    Ok(token)
}

/// GitHub has reported GraphQL rate limits as `RATE_LIMITED` and, more
/// recently, as `RATE_LIMIT` with code `graphql_rate_limit`.
fn is_rate_limit(error: &Value) -> bool {
    matches!(error["type"].as_str(), Some("RATE_LIMITED" | "RATE_LIMIT"))
        || error["code"].as_str() == Some("graphql_rate_limit")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_graphql_rate_limit_errors() {
        assert!(is_rate_limit(&json!({"type": "RATE_LIMITED"})));
        assert!(is_rate_limit(&json!({
            "code": "graphql_rate_limit",
            "message": "API rate limit already exceeded for user ID 1.",
            "type": "RATE_LIMIT"
        })));
        assert!(!is_rate_limit(&json!({"type": "NOT_FOUND"})));
    }

    #[test]
    fn issue_refs_from_web_addresses() {
        let expected = Some(("fleetyards/fleetyards".to_string(), 4959));
        let url = "https://github.com/fleetyards/fleetyards/issues/4959";
        assert_eq!(issue_ref(url), expected);
        assert_eq!(issue_ref(&format!("{url}#issuecomment-1")), expected);
        assert_eq!(
            issue_ref("https://github.com/fleetyards/fleetyards/pull/1"),
            None
        );
        assert_eq!(issue_ref("https://example.com/a/b/issues/1"), None);
    }

    #[test]
    fn checklist_reads_work_and_skips_criteria() {
        let body = "## Work\n- [x] Page `transitions` (#6706)\n  * [ ] Raffle draw\n1. [X] Third\n- plain\n```\n- [ ] code\n```\n## Done when\n- [ ] All merged\n## Later\n- [ ] More";
        assert_eq!(
            checklist(body),
            vec![
                (true, "Page transitions (#6706)".to_string()),
                (false, "Raffle draw".to_string()),
                (true, "Third".to_string()),
                (false, "More".to_string()),
            ]
        );
    }

    #[test]
    fn mentions_in_checklist_lines() {
        let m = |t: &str| mentioned(t, "o/r").map(|(r, n)| format!("{r}#{n}"));
        assert_eq!(m("Opens (#6709). Then #6714").as_deref(), Some("o/r#6709"));
        assert_eq!(m("see a/b#3").as_deref(), Some("a/b#3"));
        assert_eq!(m("https://github.com/a/b/pull/7").as_deref(), Some("a/b#7"));
        assert_eq!(m("C# and colour #fff"), None);
    }

    #[test]
    fn epic_children_come_in_reading_order() {
        let issue = |id: &str, number: i64, state: &str| {
            json!({
                "__typename": "Issue", "id": id, "number": number, "state": state,
                "stateReason": if state == "CLOSED" { Some("NOT_PLANNED") } else { None },
                "closedByPullRequestsReferences": { "nodes": [
                    { "__typename": "PullRequest", "number": 90, "state": "OPEN" },
                    { "__typename": "PullRequest", "number": 91, "state": "MERGED" }
                ] }
            })
        };
        let below = HashMap::from([
            (
                "epic".to_string(),
                vec![issue("a", 1, "OPEN"), issue("b", 2, "CLOSED")],
            ),
            ("a".to_string(), vec![issue("c", 3, "OPEN")]),
        ]);
        let mut out = Vec::new();
        flatten_epic("epic", 0, &below, &mut out);
        let seen: Vec<_> = out
            .iter()
            .map(|c| (c.item.number, c.depth, c.closed, c.dropped))
            .collect();
        assert_eq!(
            seen,
            vec![
                (1, 0, false, false),
                (3, 1, false, false),
                (2, 0, true, true)
            ]
        );
        assert_eq!(
            out[0].linked_prs.iter().map(|p| p.1).collect::<Vec<_>>(),
            vec![90, 91]
        );
        assert_eq!(
            out[0].prs.iter().map(|p| p.number).collect::<Vec<_>>(),
            vec![90]
        );
    }

    #[tokio::test]
    #[ignore = "hits the live GitHub API"]
    async fn live_epic_tree() {
        let gh = Gh::new(resolve_token(None).await.unwrap(), None);
        for (repo, number) in [
            ("fleetyards/fleetyards", 4959),
            ("fleetyards/fleetyards", 6721),
            ("101skills-gmbh/fobizz-rails", 4199),
        ] {
            let t = gh.epic_tree(repo, number).await.unwrap();
            println!(
                "{} {:?}: {} below, {} open, depth {:?}, prs {}, tasks {:?}",
                t.epic.title,
                t.epic.sub_issues,
                t.children.len(),
                t.children.iter().filter(|c| !c.closed).count(),
                t.children.iter().map(|c| c.depth).max(),
                t.children.iter().map(|c| c.prs.len()).sum::<usize>(),
                t.tasks
                    .iter()
                    .map(|k| (&k.text, k.done, k.item.as_ref().map(|i| &i.kind)))
                    .collect::<Vec<_>>()
            );
        }
        println!("{:?}", gh.health().rate_remaining);
    }

    #[test]
    fn scope_from_insufficient_scopes_message() {
        let msg = "Your token has not been granted the required scopes to execute this query. The 'id' field requires one of the following scopes: ['read:project'], but your token has only been granted the: ['repo'] scopes.";
        assert_eq!(scope_in(msg).as_deref(), Some("read:project"));
        assert_eq!(scope_in("no list here"), None);
    }

    #[test]
    fn missing_scopes_honour_implying_scopes() {
        let health = |scopes: &[&str]| Health {
            scopes: Some(scopes.iter().map(|s| s.to_string()).collect()),
            ..Health::default()
        };
        assert_eq!(
            health(&["repo", "admin:org", "project"]).missing_scopes(),
            Vec::<String>::new()
        );
        assert_eq!(
            health(&["repo", "read:org"]).missing_scopes(),
            vec!["read:project"]
        );
        assert!(Health::default().missing_scopes().is_empty());
    }

    #[tokio::test]
    #[ignore = "hits the live GitHub API"]
    async fn live_queries_parse() {
        let gh = Gh::new(resolve_token(None).await.unwrap(), None);
        let target = crate::config::Target {
            scope: std::env::var("GHD_SCOPE").unwrap_or_else(|_| "fleetyards".into()),
            views: vec![crate::config::IssueView {
                title: "Features in Inbox".into(),
                issue_types: vec!["Feature".into()],
                project: Some(3),
                statuses: vec!["Inbox".into()],
                ..Default::default()
            }],
            ..Default::default()
        };
        let scope = target.search_qualifier();
        let o = gh.overview(&target).await.unwrap();
        for v in &o.views {
            println!(
                "view {:?}: {} items, error={:?}, first={:?}",
                v.query,
                v.items.len(),
                v.error,
                v.items
                    .first()
                    .map(|i| (i.number, &i.issue_type, &i.projects))
            );
        }
        for n in &o.next_release {
            println!(
                "next {} since {}: shipped={} in_progress={} first={:?}",
                n.repo,
                n.since_tag,
                n.shipped.len(),
                n.in_progress.len(),
                n.shipped.first().map(|i| (i.number, &i.title))
            );
        }
        let rel = gh.releases(&target).await.unwrap();
        for r in &rel {
            println!(
                "release {} latest={:?} unreleased={:?} pr={:?} envs={:?} runs={}",
                r.repo,
                r.latest_release.as_ref().map(|l| &l.tag),
                r.unreleased_commits,
                r.release_pr.as_ref().map(|p| p.number),
                r.environments
                    .iter()
                    .map(|e| (&e.environment, &e.state))
                    .collect::<Vec<_>>(),
                r.workflow_runs.len()
            );
        }
        let meta = gh.owner_meta(target.owner()).await.unwrap();
        println!(
            "types={:?} projects={:?}",
            meta.issue_types,
            meta.projects
                .iter()
                .map(|p| (p.number, &p.title, p.statuses.len()))
                .collect::<Vec<_>>()
        );
        println!(
            "epics={} milestones={:?} merged={:?} reviews={} rereviews={} mine={} assigned={} mentioned={} unassigned={}",
            o.epics.len(),
            o.milestones
                .iter()
                .map(|m| (&m.title, m.open, m.issues.len()))
                .collect::<Vec<_>>(),
            o.merged
                .iter()
                .map(|m| (m.number, &m.status))
                .collect::<Vec<_>>(),
            o.reviews.len(),
            o.rereviews.len(),
            o.my_prs.len(),
            o.assigned.len(),
            o.mentioned.len(),
            o.unassigned.len()
        );
        if let Some(i) = o.my_prs.first().or(o.unassigned.first()) {
            println!(
                "{} {}#{} checks={:?} review={:?} labels={}",
                i.kind,
                i.repo,
                i.number,
                i.checks,
                i.review_decision,
                i.labels.len()
            );
        }
        let since = (chrono::Utc::now() - chrono::Duration::days(1))
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        let items = gh.updated_since(&scope, &since).await.unwrap();
        let comments: usize = items.iter().map(|i| i.comments.len()).sum();
        println!("updated_since: items={} comments={comments}", items.len());
    }

    #[test]
    fn mention_matches_whole_login_only() {
        assert!(mentions_login("thanks @Mortik!", "mortik"));
        assert!(!mentions_login("ping @mortik-bot", "mortik"));
        assert!(!mentions_login("mortik@example.com", "mortik"));
    }

    #[test]
    fn mention_is_open_until_you_answer_after_it() {
        let node = |mine_at: &str| {
            serde_json::json!({
                "createdAt": "2026-12-01T09:00:00Z", "author": { "login": "anne" }, "mentionBody": "",
                "mentionComments": { "nodes": [
                    { "createdAt": "2026-12-01T10:00:00Z", "author": { "login": "anne" }, "body": "@mortik can you look?" },
                    { "createdAt": mine_at, "author": { "login": "mortik" }, "body": "on it" }
                ] }
            })
        };
        assert!(mention_still_open(&node("2026-12-01T09:30:00Z"), "mortik"));
        assert!(!mention_still_open(&node("2026-12-01T11:00:00Z"), "mortik"));
    }

    fn pr(reviews: Value, comments: Value, head: &str) -> Value {
        json!({
            "rrReviews": { "nodes": reviews },
            "rrComments": { "nodes": comments },
            "rrHead": { "nodes": [{ "commit": { "committedDate": head } }] },
            "rrPushes": { "nodes": [] }
        })
    }

    fn ev(at: &str, login: &str, kind: &str, state: &str) -> Value {
        json!({ "submittedAt": at, "createdAt": at, "state": state, "author": { "login": login, "__typename": kind } })
    }

    #[test]
    fn rereview_counts_human_activity_after_yours() {
        let n = pr(
            json!([
                ev(
                    "2026-12-01T10:00:00Z",
                    "mortik",
                    "User",
                    "CHANGES_REQUESTED"
                ),
                ev("2026-12-02T10:00:00Z", "alice", "User", "COMMENTED")
            ]),
            json!([
                ev("2026-12-02T11:00:00Z", "ci-bot", "Bot", ""),
                ev("2026-11-30T10:00:00Z", "alice", "User", "")
            ]),
            "2026-12-01T09:00:00Z",
        );
        let rr = rereview(&n, "Mortik").unwrap();
        assert_eq!(rr.since, "2026-12-01T10:00:00Z");
        assert_eq!(rr.replies, 1);
        assert!(!rr.new_commits);
        assert_eq!(rr.verdict.as_deref(), Some("CHANGES_REQUESTED"));
    }

    #[test]
    fn rereview_sees_new_commits_and_skips_approved_or_quiet() {
        let commented = json!([ev("2026-12-01T10:00:00Z", "mortik", "User", "")]);
        let rr = rereview(
            &pr(json!([]), commented.clone(), "2026-12-02T08:00:00Z"),
            "mortik",
        )
        .unwrap();
        assert!(rr.new_commits && rr.replies == 0);
        assert!(rereview(&pr(json!([]), commented, "2026-12-01T09:00:00Z"), "mortik").is_none());
        let approved = json!([ev("2026-12-01T10:00:00Z", "mortik", "User", "APPROVED")]);
        assert!(rereview(&pr(approved, json!([]), "2026-12-02T08:00:00Z"), "mortik").is_none());
        assert!(rereview(&pr(json!([]), json!([]), "2026-12-02T08:00:00Z"), "mortik").is_none());
    }

    /// `since` holds the states of the commits after the merge, newest first.
    fn merged(merge: &str, parent: &str, since: &[&str]) -> Value {
        let oid = |i: usize| {
            if i == since.len() {
                "abc".to_string()
            } else {
                format!("c{i}")
            }
        };
        let mut history: Vec<Value> = since
            .iter()
            .enumerate()
            .map(|(i, st)| {
                json!({ "oid": oid(i), "statusCheckRollup": { "state": st },
                    "parents": { "nodes": [{ "oid": oid(i + 1) }] } })
            })
            .collect();
        history.push(
            json!({ "oid": "abc", "statusCheckRollup": { "state": merge },
            "parents": { "nodes": [{ "oid": "before" }] } }),
        );
        history.push(json!({ "oid": "before", "statusCheckRollup": { "state": parent } }));
        json!({
            "mergeCommit": { "oid": "abc", "statusCheckRollup": { "state": merge },
                "parents": { "nodes": [{ "statusCheckRollup": { "state": parent } }] } },
            "repository": { "defaultBranchRef": { "name": "main", "target": { "oid": oid(0), "history": { "nodes": history } } } }
        })
    }

    #[test]
    fn merged_status_blames_only_a_merge_that_broke_main() {
        assert_eq!(
            merged_status(&merged("FAILURE", "SUCCESS", &["FAILURE"])),
            Some("red")
        );
        assert_eq!(
            merged_status(&merged("FAILURE", "SUCCESS", &["PENDING"])),
            Some("red")
        );
        assert_eq!(
            merged_status(&merged("FAILURE", "FAILURE", &[])),
            Some("alreadyRed")
        );
        assert_eq!(
            merged_status(&merged("ERROR", "SUCCESS", &["SUCCESS"])),
            Some("fixed")
        );
        assert_eq!(
            merged_status(&merged("PENDING", "SUCCESS", &["SUCCESS"])),
            Some("pending")
        );
        assert_eq!(
            merged_status(&merged("SUCCESS", "FAILURE", &["SUCCESS"])),
            Some("green")
        );
        assert_eq!(merged_status(&json!({})), None);
    }

    #[test]
    fn merged_status_counts_any_green_since_the_merge() {
        assert_eq!(
            merged_status(&merged("FAILURE", "SUCCESS", &[])),
            Some("red")
        );
        assert_eq!(
            merged_status(&merged(
                "FAILURE",
                "SUCCESS",
                &["PENDING", "FAILURE", "SUCCESS"]
            )),
            Some("fixed")
        );
    }

    #[test]
    fn merged_status_ignores_green_side_branch_commits() {
        let mut n = merged("FAILURE", "SUCCESS", &["PENDING"]);
        n.pointer_mut("/repository/defaultBranchRef/target/history/nodes")
            .and_then(Value::as_array_mut)
            .unwrap()
            .insert(
                1,
                json!({ "oid": "side", "statusCheckRollup": { "state": "SUCCESS" } }),
            );
        assert_eq!(merged_status(&n), Some("red"));
    }
}
