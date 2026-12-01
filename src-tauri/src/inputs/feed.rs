use super::NewItem;
use crate::config::{FeedConfig, Input};
use crate::db::InboxItem;
use anyhow::{Context, Result, anyhow};
use serde_json::Value;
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

pub async fn fetch(input: &Input, cfg: &FeedConfig) -> Result<Vec<InboxItem>> {
    if cfg.url.trim().is_empty() {
        return Err(anyhow!("no URL configured"));
    }
    let http = reqwest::Client::builder()
        .user_agent("sentinel")
        .timeout(Duration::from_secs(30))
        .build()?;
    let mut req = http
        .get(cfg.url.trim())
        .header("Accept", "application/json");
    for h in cfg.headers.iter().filter(|h| !h.name.trim().is_empty()) {
        req = req.header(h.name.trim(), h.value.trim());
    }
    let res = req.send().await?;
    let status = res.status();
    if !status.is_success() {
        let body: String = res
            .text()
            .await
            .unwrap_or_default()
            .chars()
            .take(300)
            .collect();
        return Err(anyhow!("HTTP {status}: {body}"));
    }
    let v: Value = res.json().await.context("response is not JSON")?;
    let list = lookup(&v, &cfg.items_path)
        .and_then(Value::as_array)
        .ok_or_else(|| {
            anyhow!(
                "`{}` does not point at an array in the response",
                cfg.items_path
            )
        })?;
    let now = chrono::Utc::now().to_rfc3339();
    Ok(list
        .iter()
        .filter_map(|it| {
            let id = text(it, &cfg.id_field)?;
            let title = text(it, &cfg.title_field);
            let body = text(it, &cfg.body_field)
                .or_else(|| title.clone())
                .unwrap_or_default();
            let url = text(it, &cfg.url_field).or_else(|| {
                (!cfg.url_template.trim().is_empty()).then(|| render(cfg.url_template.trim(), it))
            });
            Some(
                NewItem {
                    external_id: id,
                    channel: None,
                    title,
                    body,
                    url,
                    author: text(it, &cfg.author_field),
                    created_at: text(it, &cfg.created_field).unwrap_or_else(|| now.clone()),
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
            source: InputSource::Feed(cfg.clone()),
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
