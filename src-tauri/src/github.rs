use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const API: &str = "https://api.github.com";

#[derive(Clone)]
pub struct Gh {
    http: reqwest::Client,
    token: String,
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
    pub issue_type: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub projects: Vec<ProjectStatus>,
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub comments: Vec<Comment>,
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
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Overview {
    pub reviews: Vec<Item>,
    pub my_prs: Vec<Item>,
    pub assigned: Vec<Item>,
    pub mentioned: Vec<Item>,
    pub unassigned: Vec<Item>,
    pub views: Vec<ViewResult>,
    pub fetched_at: String,
}

const ITEM_FIELDS: &str = r#"
  __typename
  ... on PullRequest {
    number title url isDraft createdAt updatedAt reviewDecision
    author { login } repository { nameWithOwner }
    labels(first: 6) { nodes { name color } }
    assignees(first: 5) { nodes { login } }
    comments { totalCount }
    commits(last: 1) { nodes { commit { statusCheckRollup { state } } } }
  }
  ... on Issue {
    number title url createdAt updatedAt issueType { name }
    author { login } repository { nameWithOwner }
    labels(first: 6) { nodes { name color } }
    assignees(first: 5) { nodes { login } }
    comments { totalCount }
  }
"#;

/// Needs the `read:project` scope, so only views that filter by project ask for it.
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
        issue_type: n
            .pointer("/issueType/name")
            .and_then(Value::as_str)
            .map(String::from),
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
    pub fn new(token: String) -> Self {
        let http = reqwest::Client::builder()
            .user_agent("sentinel")
            .build()
            .expect("http client");
        Self { http, token }
    }

    pub async fn graphql(&self, query: &str, variables: Value) -> Result<Value> {
        let res: Value = self
            .http
            .post(format!("{API}/graphql"))
            .bearer_auth(&self.token)
            .json(&json!({ "query": query, "variables": variables }))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        if let Some(errors) = res.get("errors").filter(|e| !e.is_null()) {
            bail!("GitHub GraphQL error: {errors}");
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
        let (main, views) = tokio::join!(self.main_sections(&qualifier), async {
            let mut out = Vec::new();
            for v in &target.views {
                out.push(self.view(target, v).await);
            }
            out
        });
        let mut o = main?;
        o.views = views;
        Ok(o)
    }

    async fn main_sections(&self, qualifier: &str) -> Result<Overview> {
        let query = format!(
            r#"query($reviews: String!, $mine: String!, $assigned: String!, $mentioned: String!, $unassigned: String!) {{
              reviews: search(type: ISSUE, query: $reviews, first: 50) {{ nodes {{ {f} }} }}
              mine: search(type: ISSUE, query: $mine, first: 50) {{ nodes {{ {f} }} }}
              assigned: search(type: ISSUE, query: $assigned, first: 50) {{ nodes {{ {f} }} }}
              mentioned: search(type: ISSUE, query: $mentioned, first: 30) {{ nodes {{ {f} }} }}
              unassigned: search(type: ISSUE, query: $unassigned, first: 30) {{ nodes {{ {f} }} }}
            }}"#,
            f = ITEM_FIELDS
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
                }),
            )
            .await?;
        Ok(Overview {
            reviews: parse_search(&data["reviews"]),
            my_prs: parse_search(&data["mine"]),
            assigned: parse_search(&data["assigned"]),
            mentioned: parse_search(&data["mentioned"]),
            unassigned: parse_search(&data["unassigned"]),
            views: Vec::new(),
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
        let projects = r#"projectsV2(first: 50, orderBy: { field: UPDATED_AT, direction: DESC }) { nodes {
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
        let res: Value = self
            .http
            .post(format!("{API}/repos/{repo}/issues/{number}/comments"))
            .bearer_auth(&self.token)
            .header("Accept", "application/vnd.github+json")
            .json(&json!({ "body": body }))
            .send()
            .await?
            .error_for_status()
            .context("posting comment")?
            .json()
            .await?;
        Ok(s(&res, "/html_url"))
    }

    pub async fn create_issue(&self, repo: &str, title: &str, body: &str) -> Result<String> {
        let res: Value = self
            .http
            .post(format!("{API}/repos/{repo}/issues"))
            .bearer_auth(&self.token)
            .header("Accept", "application/vnd.github+json")
            .json(&json!({ "title": title, "body": body }))
            .send()
            .await?
            .error_for_status()
            .context("creating issue")?
            .json()
            .await?;
        Ok(s(&res, "/html_url"))
    }

    pub async fn react(&self, repo: &str, comment_id: i64, content: &str) -> Result<()> {
        self.http
            .post(format!(
                "{API}/repos/{repo}/issues/comments/{comment_id}/reactions"
            ))
            .bearer_auth(&self.token)
            .header("Accept", "application/vnd.github+json")
            .json(&json!({ "content": content }))
            .send()
            .await?
            .error_for_status()?;
        Ok(())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    #[ignore = "hits the live GitHub API"]
    async fn live_queries_parse() {
        let gh = Gh::new(resolve_token(None).await.unwrap());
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
            "reviews={} mine={} assigned={} mentioned={} unassigned={}",
            o.reviews.len(),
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
}
