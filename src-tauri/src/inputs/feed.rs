use super::NewItem;
use crate::config::{FeedConfig, Input};
use crate::db::InboxItem;
use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};
use std::time::Duration;

pub fn lookup<'a>(v: &'a Value, path: &str) -> Option<&'a Value> {
    let path = path.trim();
    if path.is_empty() {
        return Some(v);
    }
    path.split('.').try_fold(v, |cur, seg| match cur {
        Value::Array(a) => seg.parse::<usize>().ok().and_then(|i| a.get(i)),
        _ => cur.get(seg),
    })
}

fn text(v: &Value, path: &str) -> Option<String> {
    if path.trim().is_empty() {
        return None;
    }
    match lookup(v, path)? {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// Replaces `{path}` placeholders with values from the item.
pub fn render(template: &str, item: &Value) -> String {
    let mut out = String::new();
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let Some(end) = rest[start..].find('}') else {
            out.push_str(&rest[start..]);
            return out;
        };
        let key = &rest[start + 1..start + end];
        out.push_str(&text(item, key).unwrap_or_default());
        rest = &rest[start + end + 1..];
    }
    out.push_str(rest);
    out
}

/// A mapping is a dotted path, or a template when it contains `{…}`.
pub fn field(item: &Value, spec: &str) -> Option<String> {
    if spec.contains('{') {
        Some(render(spec.trim(), item)).filter(|s| !s.trim().is_empty())
    } else {
        text(item, spec)
    }
}

/// None when no done field is set, so the item's state stays yours to manage.
fn done_at_source(item: &Value, cfg: &FeedConfig) -> Option<bool> {
    let spec = cfg.done_field.trim();
    if spec.is_empty() {
        return None;
    }
    let value = field(item, spec)
        .map(|v| v.trim().to_lowercase())
        .filter(|v| !v.is_empty());
    let wanted: Vec<String> = cfg
        .done_values
        .split(',')
        .map(|v| v.trim().to_lowercase())
        .filter(|v| !v.is_empty())
        .collect();
    Some(match value {
        None => false,
        Some(v) => wanted.is_empty() || wanted.contains(&v),
    })
}

pub(crate) fn percent_encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// `{token}` and every parameter, by name.
pub(crate) fn substitutions(cfg: &FeedConfig) -> Vec<(String, String)> {
    let mut subs = vec![("{token}".to_string(), cfg.token.trim().to_string())];
    for p in cfg.params.iter().filter(|p| !p.name.trim().is_empty()) {
        subs.push((format!("{{{}}}", p.name.trim()), p.value.trim().to_string()));
    }
    subs
}

pub(crate) fn fill(
    text: &str,
    subs: &[(String, String)],
    encode: impl Fn(&str) -> String,
) -> String {
    subs.iter().fold(text.to_string(), |acc, (key, value)| {
        acc.replace(key, &encode(value))
    })
}

fn json_escape(value: &str) -> String {
    let quoted = serde_json::to_string(value).unwrap_or_default();
    quoted[1..quoted.len() - 1].to_string()
}

/// Fills `{token}` and the parameters into the request parts: URL-encoded in
/// the URL, JSON-escaped in the body, verbatim in headers.
pub fn with_token(cfg: &FeedConfig) -> (String, String, Vec<(String, String)>) {
    let subs = substitutions(cfg);
    let url = fill(cfg.url.trim(), &subs, percent_encode);
    let body = fill(&cfg.body, &subs, json_escape);
    let headers = cfg
        .headers
        .iter()
        .filter(|h| !h.name.trim().is_empty())
        .map(|h| {
            (
                h.name.trim().to_string(),
                fill(h.value.trim(), &subs, str::to_string),
            )
        })
        .collect();
    (url, body, headers)
}

/// One item's full record from `detail_url`, with `{id}` as its id at the source.
pub async fn detail(cfg: &FeedConfig, id: &str) -> Result<Value> {
    let mut subs = substitutions(cfg);
    subs.push(("{id}".into(), id.to_string()));
    let url = fill(cfg.detail_url.trim(), &subs, percent_encode);
    let headers = with_token(cfg).2;
    let http = reqwest::Client::builder()
        .user_agent("sentinel")
        .timeout(Duration::from_secs(30))
        .build()?;
    let mut req = http.get(&url).header("Accept", "application/json");
    for (name, value) in headers {
        req = req.header(name, value);
    }
    // reqwest errors print the URL, which may carry the token.
    let res = req.send().await.map_err(|e| e.without_url())?;
    let status = res.status();
    if !status.is_success() {
        bail!("HTTP {status}");
    }
    res.json().await.context("the record is not JSON")
}

pub async fn fetch(input: &Input, cfg: &FeedConfig) -> Result<Vec<InboxItem>> {
    if cfg.url.trim().is_empty() {
        return Err(anyhow!("no URL configured"));
    }
    let http = reqwest::Client::builder()
        .user_agent("sentinel")
        .timeout(Duration::from_secs(30))
        .build()?;
    let (url, body, headers) = with_token(cfg);
    let mut req = if cfg.method.eq_ignore_ascii_case("POST") {
        let body: Value = if body.trim().is_empty() {
            json!({})
        } else {
            serde_json::from_str(&body).context("the request body is not valid JSON")?
        };
        http.post(&url).json(&body)
    } else {
        http.get(&url)
    }
    .header("Accept", "application/json");
    for (name, value) in headers {
        req = req.header(name, value);
    }
    // reqwest errors print the URL, which may carry the token.
    let res = req.send().await.map_err(|e| e.without_url())?;
    let status = res.status();
    if !status.is_success() {
        let body: String = res
            .text()
            .await
            .unwrap_or_default()
            .chars()
            .take(300)
            .collect();
        if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
            return Err(super::Rejected(format!(
                "HTTP {status}: the token was rejected, paste a new one: {body}"
            ))
            .into());
        }
        return Err(anyhow!("HTTP {status}: {body}"));
    }
    let v: Value = res.json().await.context("response is not JSON")?;
    let list = lookup(&v, &cfg.items_path)
        .and_then(Value::as_array)
        .ok_or_else(|| match v.get("errors").filter(|e| !e.is_null()) {
            Some(errors) => anyhow!("the API returned errors: {errors}"),
            None => anyhow!(
                "`{}` does not point at an array in the response",
                cfg.items_path
            ),
        })?;
    let now = chrono::Utc::now().to_rfc3339();
    // Parameters first, so the item's own `{field}` placeholders stay for render.
    let params: Vec<(String, String)> = substitutions(cfg).into_iter().skip(1).collect();
    let link_template = fill(cfg.url_template.trim(), &params, percent_encode);
    Ok(list
        .iter()
        .filter_map(|it| {
            let id = field(it, &cfg.id_field)?;
            let title = field(it, &cfg.title_field);
            let body = field(it, &cfg.body_field)
                .or_else(|| title.clone())
                .unwrap_or_default();
            let url = field(it, &cfg.url_field).or_else(|| {
                (!cfg.url_template.trim().is_empty()).then(|| render(&link_template, it))
            });
            Some(
                NewItem {
                    external_id: id,
                    channel: None,
                    title,
                    body,
                    url,
                    author: field(it, &cfg.author_field),
                    created_at: field(it, &cfg.created_field).unwrap_or_else(|| now.clone()),
                    revision: field(it, &cfg.revision_field),
                    source_state: field(it, cfg.done_field.trim()),
                    source_done: done_at_source(it, cfg),
                }
                .into_item(input),
            )
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn lookup_nested_and_indexed() {
        let v = json!({ "data": { "items": [{ "id": 7, "user": { "name": "ana" } }] } });
        assert_eq!(lookup(&v, "data.items.0.user.name"), Some(&json!("ana")));
        assert_eq!(lookup(&v, ""), Some(&v));
        assert_eq!(lookup(&v, "data.missing"), None);
    }

    #[test]
    fn field_path_or_template() {
        let v = json!({ "count": 4, "namespace": "web", "actionNames": ["Ships#index"] });
        assert_eq!(field(&v, "count").as_deref(), Some("4"));
        assert_eq!(
            field(&v, "{count}× in {namespace} · {actionNames.0}").as_deref(),
            Some("4× in web · Ships#index")
        );
        assert_eq!(field(&v, "{missing}"), None);
        assert_eq!(field(&v, ""), None);
    }

    /// SENTINEL_CONFIG=<config.json> cargo test live_detail -- --ignored
    #[tokio::test]
    #[ignore]
    async fn live_detail_includes_the_discussion() {
        let cfg = crate::config::load(std::path::Path::new(
            &std::env::var("SENTINEL_CONFIG").unwrap(),
        ));
        let (input, feed) = cfg
            .inputs
            .iter()
            .find_map(|i| match &i.source {
                crate::config::InputSource::Feed(f) if !f.detail_url.is_empty() => Some((i, f)),
                _ => None,
            })
            .expect("a feed with a detail URL");
        let items = fetch(input, feed).await.unwrap();
        let external = items[0].id.strip_prefix(&format!("{}:", input.id)).unwrap();
        let record = detail(feed, external).await.unwrap();
        println!(
            "replies: {}",
            record["replies"].as_array().map_or(0, Vec::len)
        );
        assert!(record.get("replies").is_some());
    }

    #[test]
    fn done_at_source_by_value_or_presence() {
        let cfg = |field: &str, values: &str| FeedConfig {
            done_field: field.into(),
            done_values: values.into(),
            ..FeedConfig::default()
        };
        let open = json!({ "state": "open", "resolvedAt": null });
        let resolved = json!({ "state": "Resolved", "resolvedAt": "2026-12-03T10:00:00Z" });
        assert_eq!(done_at_source(&open, &cfg("", "")), None);
        assert_eq!(
            done_at_source(&open, &cfg("state", "resolved, closed")),
            Some(false)
        );
        assert_eq!(
            done_at_source(&resolved, &cfg("state", "resolved, closed")),
            Some(true)
        );
        assert_eq!(done_at_source(&open, &cfg("resolvedAt", "")), Some(false));
        assert_eq!(
            done_at_source(&resolved, &cfg("resolvedAt", "")),
            Some(true)
        );
    }

    #[test]
    fn params_fill_request_and_link() {
        let cfg = FeedConfig {
            url: "https://x.test/graphql?token={token}".into(),
            token: "secret".into(),
            body: r#"{"variables":{"appId":"{appId}"}}"#.into(),
            params: vec![
                crate::config::Header {
                    name: "appId".into(),
                    value: "5f1a".into(),
                },
                crate::config::Header {
                    name: "orgSlug".into(),
                    value: "my org".into(),
                },
            ],
            ..Default::default()
        };
        let (url, body, _) = with_token(&cfg);
        assert_eq!(url, "https://x.test/graphql?token=secret");
        assert_eq!(
            serde_json::from_str::<Value>(&body).unwrap()["variables"]["appId"],
            "5f1a"
        );

        let params: Vec<(String, String)> = substitutions(&cfg).into_iter().skip(1).collect();
        let link = fill(
            "https://x.test/{orgSlug}/sites/{appId}/incidents/{number}",
            &params,
            percent_encode,
        );
        assert_eq!(
            render(&link, &json!({ "number": 42 })),
            "https://x.test/my%20org/sites/5f1a/incidents/42"
        );
    }

    #[test]
    fn token_is_filled_per_context() {
        let cfg = FeedConfig {
            url: "https://x.test/graphql?token={token}".into(),
            token: "a b&\"c".into(),
            body: r#"{"auth":"{token}"}"#.into(),
            headers: vec![crate::config::Header {
                name: "Authorization".into(),
                value: "Bearer {token}".into(),
            }],
            ..Default::default()
        };
        let (url, body, headers) = with_token(&cfg);
        assert_eq!(url, "https://x.test/graphql?token=a%20b%26%22c");
        assert_eq!(
            serde_json::from_str::<Value>(&body).unwrap()["auth"],
            "a b&\"c"
        );
        assert_eq!(
            headers,
            vec![("Authorization".to_string(), "Bearer a b&\"c".to_string())]
        );
    }

    #[test]
    fn render_template() {
        let v = json!({ "id": "abc", "meta": { "n": 3 } });
        assert_eq!(
            render("https://x.test/f/{id}?n={meta.n}", &v),
            "https://x.test/f/abc?n=3"
        );
        assert_eq!(render("no placeholders", &v), "no placeholders");
    }
}

#[cfg(test)]
mod live {
    use super::*;
    use crate::config::InputSource;

    #[tokio::test]
    #[ignore = "hits a live public API"]
    async fn maps_a_real_json_api() {
        let cfg = FeedConfig {
            url: "https://api.github.com/repos/fleetyards/fleetyards/issues?per_page=3".into(),
            items_path: String::new(),
            id_field: "id".into(),
            title_field: "title".into(),
            body_field: "body".into(),
            author_field: "user.login".into(),
            created_field: "created_at".into(),
            url_field: "html_url".into(),
            ..Default::default()
        };
        let input = Input {
            label: "test".into(),
            source: InputSource::Feed(Box::new(cfg.clone())),
            ..Default::default()
        };
        let items = fetch(&input, &cfg).await.unwrap();
        assert_eq!(items.len(), 3);
        for i in &items {
            println!(
                "{} | {:?} | {:?} | {} | {:?}",
                i.id, i.title, i.author, i.created_at, i.url
            );
        }
        assert!(items.iter().all(|i| i.author.is_some() && i.url.is_some()));
    }
}
