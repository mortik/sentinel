//! Your own activity in a sector over a time window, as dated events the
//! dashboard buckets into periods. One fetch covers twice the window, so the
//! previous period of the same length comes along for comparison.

use crate::config::Target;
use crate::github::Gh;
use anyhow::Result;
use chrono::{DateTime, Duration, Utc};
use serde::Serialize;
use serde_json::{Value, json};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub repo: String,
    pub number: i64,
    pub title: String,
    pub url: String,
    pub at: String,
    /// When the PR was opened, for merged PRs.
    pub opened_at: Option<String>,
    /// The review's state, for reviews.
    pub state: Option<String>,
}

/// How long a review request to you waited for your review.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Response {
    pub repo: String,
    pub number: i64,
    pub requested_at: String,
    pub secs: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunStat {
    pub created_at: String,
    pub status: String,
    pub cost_usd: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Stats {
    pub login: String,
    pub since: String,
    pub fetched_at: String,
    /// Searches that hit their result cap, so their older events are missing.
    pub truncated: Vec<String>,
    pub prs_opened: Vec<Event>,
    pub prs_merged: Vec<Event>,
    pub reviews: Vec<Event>,
    pub responses: Vec<Response>,
    pub issues_opened: Vec<Event>,
    pub issues_closed: Vec<Event>,
    pub comments: Vec<Event>,
    pub open_prs: usize,
    pub runs: Vec<RunStat>,
}

const BASE: &str = "number title url repository { nameWithOwner }";

fn query() -> String {
    format!(
        r#"query($opened: String!, $merged: String!, $reviewed: String!, $issuesOpened: String!, $issuesClosed: String!, $commented: String!, $openPrs: String!, $login: String!) {{
          opened: search(type: ISSUE, query: $opened, first: 100) {{ issueCount nodes {{ ... on PullRequest {{ {BASE} createdAt }} }} }}
          merged: search(type: ISSUE, query: $merged, first: 100) {{ issueCount nodes {{ ... on PullRequest {{ {BASE} createdAt mergedAt }} }} }}
          reviewed: search(type: ISSUE, query: $reviewed, first: 100) {{ issueCount nodes {{ ... on PullRequest {{
            {BASE}
            reviews(author: $login, first: 30) {{ nodes {{ state submittedAt }} }}
            timelineItems(itemTypes: [REVIEW_REQUESTED_EVENT], last: 20) {{ nodes {{ ... on ReviewRequestedEvent {{ createdAt requestedReviewer {{ ... on User {{ login }} }} }} }} }}
          }} }} }}
          issuesOpened: search(type: ISSUE, query: $issuesOpened, first: 100) {{ issueCount nodes {{ ... on Issue {{ {BASE} createdAt }} }} }}
          issuesClosed: search(type: ISSUE, query: $issuesClosed, first: 100) {{ issueCount nodes {{ ... on Issue {{ {BASE} closedAt }} }} }}
          commented: search(type: ISSUE, query: $commented, first: 100) {{ issueCount nodes {{
            ... on Issue {{ {BASE} comments(last: 30) {{ nodes {{ author {{ login }} createdAt }} }} }}
            ... on PullRequest {{ {BASE} comments(last: 30) {{ nodes {{ author {{ login }} createdAt }} }} }}
          }} }}
          openPrs: search(type: ISSUE, query: $openPrs, first: 100) {{ nodes {{ ... on PullRequest {{ repository {{ nameWithOwner }} }} }} }}
        }}"#
    )
}

fn str_at(v: &Value, ptr: &str) -> String {
    v.pointer(ptr)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn nodes(v: &Value) -> Vec<Value> {
    v.get("nodes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|n| n.get("number").is_some() || n.get("repository").is_some())
        .collect()
}

fn time(s: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(s)
        .ok()
        .map(|t| t.with_timezone(&Utc))
}

fn event(n: &Value, at: &str) -> Event {
    Event {
        repo: str_at(n, "/repository/nameWithOwner"),
        number: n.get("number").and_then(Value::as_i64).unwrap_or_default(),
        title: str_at(n, "/title"),
        url: str_at(n, "/url"),
        at: at.to_string(),
        opened_at: None,
        state: None,
    }
}

/// Pairs each review request to `login` with your first review after it.
fn responses(n: &Value, login: &str, reviews: &[(DateTime<Utc>, String)]) -> Vec<Response> {
    let mut requests: Vec<DateTime<Utc>> = n
        .pointer("/timelineItems/nodes")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|e| str_at(e, "/requestedReviewer/login").eq_ignore_ascii_case(login))
        .filter_map(|e| time(&str_at(e, "/createdAt")))
        .collect();
    requests.sort();
    let mut out: Vec<Response> = Vec::new();
    for (i, req) in requests.iter().enumerate() {
        let Some((reviewed, _)) = reviews.iter().find(|(t, _)| t > req) else {
            continue;
        };
        // A re-request before that review answers to the same review; keep the later one.
        if requests.get(i + 1).is_some_and(|next| next < reviewed) {
            continue;
        }
        out.push(Response {
            repo: str_at(n, "/repository/nameWithOwner"),
            number: n.get("number").and_then(Value::as_i64).unwrap_or_default(),
            requested_at: req.to_rfc3339(),
            secs: (*reviewed - *req).num_seconds(),
        });
    }
    out
}

pub async fn fetch(gh: &Gh, login: &str, target: &Target, days: i64) -> Result<Stats> {
    let now = Utc::now();
    let since = now - Duration::days(days * 2);
    let day = since.format("%Y-%m-%d").to_string();
    let qualifier = target.search_qualifier();
    let q = |rest: &str| format!("{rest} {qualifier}");
    let data = gh
        .graphql(
            &query(),
            json!({
                "opened": q(&format!("is:pr author:@me created:>={day}")),
                "merged": q(&format!("is:pr author:@me merged:>={day}")),
                "reviewed": q(&format!("is:pr reviewed-by:@me -author:@me updated:>={day} sort:updated-desc")),
                "issuesOpened": q(&format!("is:issue author:@me created:>={day}")),
                "issuesClosed": q(&format!("is:issue assignee:@me closed:>={day}")),
                "commented": q(&format!("commenter:@me updated:>={day} sort:updated-desc")),
                "openPrs": q("is:pr is:open author:@me archived:false"),
                "login": login,
            }),
        )
        .await?;

    let in_window = |at: &str| time(at).is_some_and(|t| t >= since);
    let covered = |n: &Value| target.covers(&str_at(n, "/repository/nameWithOwner"));
    let mut truncated = Vec::new();
    let mut check = |key: &str, label: &str| {
        let total = data[key]
            .get("issueCount")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let got = data[key]
            .get("nodes")
            .and_then(Value::as_array)
            .map_or(0, Vec::len) as u64;
        if total > got {
            truncated.push(label.to_string());
        }
    };
    check("opened", "PRs opened");
    check("merged", "PRs merged");
    check("reviewed", "reviews");
    check("issuesOpened", "issues opened");
    check("issuesClosed", "issues closed");
    check("commented", "comments");

    let dated = |key: &str, field: &str| -> Vec<Event> {
        nodes(&data[key])
            .iter()
            .filter(|n| covered(n))
            .map(|n| event(n, &str_at(n, field)))
            .filter(|e| in_window(&e.at))
            .collect()
    };

    let prs_merged = nodes(&data["merged"])
        .iter()
        .filter(|n| covered(n))
        .map(|n| Event {
            opened_at: Some(str_at(n, "/createdAt")),
            ..event(n, &str_at(n, "/mergedAt"))
        })
        .filter(|e| in_window(&e.at))
        .collect();

    let mut reviews = Vec::new();
    let mut waits = Vec::new();
    for n in nodes(&data["reviewed"]).iter().filter(|n| covered(n)) {
        let mut mine: Vec<(DateTime<Utc>, String)> = n
            .pointer("/reviews/nodes")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|r| Some((time(&str_at(r, "/submittedAt"))?, str_at(r, "/state"))))
            .collect();
        mine.sort_by_key(|(t, _)| *t);
        waits.extend(
            responses(n, login, &mine)
                .into_iter()
                .filter(|r| in_window(&r.requested_at)),
        );
        for (at, state) in mine.iter().filter(|(t, _)| *t >= since) {
            reviews.push(Event {
                state: Some(state.clone()),
                ..event(n, &at.to_rfc3339())
            });
        }
    }

    let mut comments = Vec::new();
    for n in nodes(&data["commented"]).iter().filter(|n| covered(n)) {
        for c in n
            .pointer("/comments/nodes")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|c| str_at(c, "/author/login").eq_ignore_ascii_case(login))
        {
            let at = str_at(c, "/createdAt");
            if in_window(&at) {
                comments.push(event(n, &at));
            }
        }
    }

    let open_prs = nodes(&data["openPrs"])
        .iter()
        .filter(|n| covered(n))
        .count();

    Ok(Stats {
        login: login.to_string(),
        since: since.to_rfc3339(),
        fetched_at: now.to_rfc3339(),
        truncated,
        prs_opened: dated("opened", "/createdAt"),
        prs_merged,
        reviews,
        responses: waits,
        issues_opened: dated("issuesOpened", "/createdAt"),
        issues_closed: dated("issuesClosed", "/closedAt"),
        comments,
        open_prs,
        runs: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> DateTime<Utc> {
        time(s).unwrap()
    }

    #[tokio::test]
    #[ignore = "hits the live GitHub API"]
    async fn live_stats_query_parses() {
        let gh = Gh::new(crate::github::resolve_token(None).await.unwrap(), None);
        let login = gh.viewer().await.unwrap();
        let target = Target {
            scope: std::env::var("GHD_SCOPE").unwrap_or_else(|_| "fleetyards".into()),
            ..Default::default()
        };
        let s = fetch(&gh, &login, &target, 30).await.unwrap();
        println!(
            "opened {} merged {} reviews {} responses {} issues {}/{} comments {} open {} truncated {:?}",
            s.prs_opened.len(),
            s.prs_merged.len(),
            s.reviews.len(),
            s.responses.len(),
            s.issues_opened.len(),
            s.issues_closed.len(),
            s.comments.len(),
            s.open_prs,
            s.truncated
        );
    }

    #[test]
    fn pairs_review_requests_with_the_next_review() {
        let pr = json!({
            "number": 5,
            "repository": { "nameWithOwner": "acme/app" },
            "timelineItems": { "nodes": [
                { "createdAt": "2026-12-01T10:00:00Z", "requestedReviewer": { "login": "Me" } },
                { "createdAt": "2026-12-01T11:00:00Z", "requestedReviewer": { "login": "other" } },
                { "createdAt": "2026-12-03T09:00:00Z", "requestedReviewer": { "login": "me" } },
                { "createdAt": "2026-12-03T10:00:00Z", "requestedReviewer": { "login": "me" } }
            ] }
        });
        let reviews = vec![
            (t("2026-12-01T12:00:00Z"), "COMMENTED".to_string()),
            (t("2026-12-03T10:30:00Z"), "APPROVED".to_string()),
        ];
        let got = responses(&pr, "me", &reviews);
        let secs: Vec<i64> = got.iter().map(|r| r.secs).collect();
        assert_eq!(secs, vec![2 * 3600, 30 * 60]);
    }
}
