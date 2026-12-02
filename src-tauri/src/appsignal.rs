use crate::config::FeedConfig;
use crate::inputs::feed::{fill, percent_encode, render, substitutions, with_token};
use anyhow::{Context, Result, anyhow, bail};
use serde::Serialize;
use serde_json::{Value, json};
use std::time::Duration;

/// Errors that occurred since the latest deploy, which is the current release
/// when each release notifies AppSignal of its deploy.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseErrors {
    pub revision: String,
    pub short_revision: String,
    pub deployed_at: String,
    pub exception_count: i64,
    pub incidents: Vec<ErrorIncident>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ErrorIncident {
    pub number: i64,
    pub name: String,
    pub message: Option<String>,
    pub state: String,
    /// Occurrences in the current deploy.
    pub in_deploy: i64,
    pub total: i64,
    /// First seen in the current deploy.
    pub new: bool,
    pub last_occurred_at: Option<String>,
    pub namespace: Option<String>,
    pub action: Option<String>,
    pub url: Option<String>,
}

const MARKER_QUERY: &str = r#"query($appId: String!) {
  app(id: $appId) { deployMarkers(limit: 1) { id revision shortRevision createdAt exceptionCount } }
}"#;

const INCIDENTS_QUERY: &str = r#"query($appId: String!, $marker: String!) {
  app(id: $appId) {
    exceptionIncidents(marker: $marker, limit: 50, order: LAST) {
      number exceptionName exceptionMessage state count lastOccurredAt namespace actionNames
      perMarkerCount(marker: $marker)
      firstMarker { id }
    }
  }
}"#;

const APPS_QUERY: &str = r#"query {
  viewer { organizations { slug name apps { id name environment } } }
}"#;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppChoice {
    pub id: String,
    pub name: String,
    pub environment: String,
    pub org_slug: String,
    pub org_name: String,
}

/// Every app the personal API token can see, so setup is a pick from a list.
pub async fn list_apps(token: &str) -> Result<Vec<AppChoice>> {
    let token = token.trim();
    if token.is_empty() {
        bail!("paste your AppSignal personal API token first");
    }
    let feed = FeedConfig {
        url: "https://appsignal.com/graphql?token={token}".into(),
        token: token.into(),
        ..Default::default()
    };
    let data = query(&feed, APPS_QUERY, json!({})).await?;
    let mut apps: Vec<AppChoice> = data
        .pointer("/viewer/organizations")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .flat_map(|org| {
            let org_slug = str_at(org, "/slug").unwrap_or_default();
            let org_name = str_at(org, "/name").unwrap_or_else(|| org_slug.clone());
            org["apps"]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .filter_map(move |app| {
                    Some(AppChoice {
                        id: str_at(&app, "/id")?,
                        name: str_at(&app, "/name").unwrap_or_default(),
                        environment: str_at(&app, "/environment").unwrap_or_default(),
                        org_slug: org_slug.clone(),
                        org_name: org_name.clone(),
                    })
                })
        })
        .collect();
    apps.sort_by(|a, b| {
        (&a.org_name, &a.name, &a.environment).cmp(&(&b.org_name, &b.name, &b.environment))
    });
    Ok(apps)
}

fn str_at(v: &Value, ptr: &str) -> Option<String> {
    v.pointer(ptr).and_then(Value::as_str).map(String::from)
}

async fn query(feed: &FeedConfig, query: &str, variables: Value) -> Result<Value> {
    let (url, _, headers) = with_token(feed);
    let http = reqwest::Client::builder()
        .user_agent("sentinel")
        .timeout(Duration::from_secs(30))
        .build()?;
    let mut req = http
        .post(&url)
        .json(&json!({ "query": query, "variables": variables }));
    for (name, value) in headers {
        req = req.header(name, value);
    }
    // The URL carries the token; reqwest would print it in the error.
    let res = req.send().await.map_err(|e| e.without_url())?;
    let status = res.status();
    let body: Value = res
        .json()
        .await
        .context("AppSignal did not answer with JSON")?;
    if let Some(errors) = body.get("errors").filter(|e| !e.is_null()) {
        bail!("AppSignal ({status}): {errors}");
    }
    body.get("data")
        .cloned()
        .ok_or_else(|| anyhow!("AppSignal ({status}) returned no data"))
}

/// Uses an AppSignal feed input's token, its `appId` parameter and its link
/// template, so the credentials live in one place.
pub async fn release_errors(feed: &FeedConfig) -> Result<Option<ReleaseErrors>> {
    let app_id = feed
        .params
        .iter()
        .find(|p| p.name.trim() == "appId")
        .map(|p| p.value.trim().to_string())
        .filter(|v| !v.is_empty())
        .ok_or_else(|| anyhow!("the AppSignal input has no appId parameter"))?;

    let data = query(feed, MARKER_QUERY, json!({ "appId": app_id })).await?;
    if data["app"].is_null() {
        bail!("AppSignal has no app with that appId for this token");
    }
    let Some(marker) = data
        .pointer("/app/deployMarkers/0")
        .filter(|m| !m.is_null())
    else {
        return Ok(None);
    };
    let marker_id = str_at(marker, "/id").unwrap_or_default();

    let data = query(
        feed,
        INCIDENTS_QUERY,
        json!({ "appId": app_id, "marker": marker_id }),
    )
    .await?;
    let params: Vec<(String, String)> = substitutions(feed).into_iter().skip(1).collect();
    let link = fill(feed.url_template.trim(), &params, percent_encode);

    let mut incidents: Vec<ErrorIncident> = data
        .pointer("/app/exceptionIncidents")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|i| {
            let in_deploy = i["perMarkerCount"].as_i64().unwrap_or(0);
            (in_deploy > 0).then(|| ErrorIncident {
                number: i["number"].as_i64().unwrap_or(0),
                name: str_at(i, "/exceptionName").unwrap_or_else(|| "Error".into()),
                message: str_at(i, "/exceptionMessage").filter(|m| !m.is_empty()),
                state: str_at(i, "/state").unwrap_or_default(),
                in_deploy,
                total: i["count"].as_i64().unwrap_or(0),
                new: str_at(i, "/firstMarker/id").as_deref() == Some(marker_id.as_str()),
                last_occurred_at: str_at(i, "/lastOccurredAt"),
                namespace: str_at(i, "/namespace"),
                action: i
                    .pointer("/actionNames/0")
                    .and_then(Value::as_str)
                    .map(String::from),
                url: (!link.is_empty()).then(|| render(&link, i)),
            })
        })
        .collect();
    // New errors first, then the busiest.
    incidents.sort_by(|a, b| b.new.cmp(&a.new).then(b.in_deploy.cmp(&a.in_deploy)));

    Ok(Some(ReleaseErrors {
        revision: str_at(marker, "/revision").unwrap_or_default(),
        short_revision: str_at(marker, "/shortRevision").unwrap_or_default(),
        deployed_at: str_at(marker, "/createdAt").unwrap_or_default(),
        exception_count: marker["exceptionCount"].as_i64().unwrap_or(0),
        incidents,
    }))
}
