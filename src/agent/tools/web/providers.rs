//! Search provider adapters: SearXNG (default, Folk-managed), Brave, Tavily, and Exa.
use super::html::{collapse_ws, decode_html_entities, strip_all_tags};
use super::{curl_request, url_encode, SearchResult};
use crate::json::{self, Value};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

pub(super) struct SearxngOutput {
    pub(super) results: Vec<SearchResult>,
    pub(super) answers: Vec<String>,
    pub(super) infobox: Option<(String, String)>,
}

impl SearxngOutput {
    pub(super) fn cacheable(&self) -> bool {
        if self.results.is_empty() && self.answers.is_empty() && self.infobox.is_none() {
            return false;
        }
        let bytes = self
            .results
            .iter()
            .map(|r| r.title.len() + r.url.len() + r.snippet.len() + r.source.len())
            .sum::<usize>()
            + self.answers.iter().map(String::len).sum::<usize>()
            + self
                .infobox
                .as_ref()
                .map_or(0, |(title, body)| title.len() + body.len());
        bytes <= 64 * 1024
    }
}

pub(super) fn search_searxng(
    base_url: &str,
    query: &str,
    domain: Option<&str>,
    category: Option<&str>,
    time_range: Option<&str>,
    cancel: Option<&AtomicBool>,
) -> Result<Arc<SearxngOutput>, String> {
    let q = match domain {
        Some(d) => format!("site:{d} {query}"),
        None => query.to_string(),
    };
    let mut path = format!("/search?q={}&format=json", url_encode(&q));
    if let Some(cat) = category.filter(|s| !s.is_empty() && *s != "general") {
        path.push_str("&categories=");
        path.push_str(&url_encode(cat));
    }
    if let Some(tr) = time_range {
        path.push_str("&time_range=");
        path.push_str(&url_encode(tr));
    }
    let url = format!("{base_url}{path}");
    super::cache::cached_searxng(&url, cancel, || {
        let request = || super::searxng::get(base_url, &path, 15, cancel);
        let resp = match request() {
            Err(e)
                if super::looks_like_connection_error(&e)
                    && super::is_local_searxng_url(base_url)
                    && super::parse_local_port(base_url) >= 1024 =>
            {
                super::ensure_searxng_running(base_url, cancel)?;
                request()?
            }
            other => other?,
        };
        parse_searxng(resp)
    })
}

fn parse_searxng((status, body): (u16, Vec<u8>)) -> Result<SearxngOutput, String> {
    if status != 200 {
        return Err(format!("HTTP {status}"));
    }
    let parsed = json::parse(&String::from_utf8_lossy(&body))?;

    let items = parsed
        .get("results")
        .and_then(Value::as_arr)
        .ok_or_else(|| {
            "expected SearXNG JSON results. Check the endpoint and enable JSON search.".to_string()
        })?;
    let mut answers = Vec::new();
    for a in parsed.get("answers").and_then(Value::as_arr).unwrap_or(&[]) {
        let text = a
            .as_str()
            .or_else(|| a.get_str("answer"))
            .unwrap_or("")
            .trim();
        if !text.is_empty() {
            answers.push(decode_html_entities(&strip_all_tags(text)));
            if answers.len() == 2 {
                break;
            }
        }
    }

    let infobox = parsed
        .get("infoboxes")
        .and_then(Value::as_arr)
        .and_then(|arr| arr.first())
        .and_then(|ib| {
            let title = ib.get_str("infobox").unwrap_or("").trim();
            let content = ib.get_str("content").unwrap_or("").trim();
            if title.is_empty() || content.is_empty() {
                None
            } else {
                Some((
                    collapse_ws(&decode_html_entities(title)),
                    collapse_ws(&decode_html_entities(&strip_all_tags(content))),
                ))
            }
        });

    let mut results = Vec::new();
    for item in items {
        let title = item.get_str("title").unwrap_or("").trim();
        let u = item.get_str("url").unwrap_or("").trim();
        if title.is_empty() || u.is_empty() {
            continue;
        }
        let snippet = item.get_str("content").unwrap_or("");
        let engines: Vec<&str> = item
            .get("engines")
            .and_then(Value::as_arr)
            .map(|arr| arr.iter().filter_map(Value::as_str).take(3).collect())
            .unwrap_or_default();
        let mut source = if !engines.is_empty() {
            engines.join(", ")
        } else {
            item.get_str("engine").unwrap_or("searxng").to_string()
        };
        if let Some(pub_date) = item.get_str("publishedDate").and_then(|s| s.get(..10)) {
            source.push_str(&format!(" · {pub_date}"));
        }
        results.push(SearchResult {
            title: decode_html_entities(&strip_all_tags(title)),
            url: u.to_string(),
            snippet: decode_html_entities(&strip_all_tags(snippet)),
            source,
        });
        if results.len() >= 15 {
            break;
        }
    }
    if results.is_empty() && answers.is_empty() && infobox.is_none() {
        if let Some(failed) = parsed
            .get("unresponsive_engines")
            .and_then(Value::as_arr)
            .filter(|a| !a.is_empty())
        {
            return Err(format!(
                "No results and {} upstream engines failed to respond. Retry later.",
                failed.len()
            ));
        }
    }
    Ok(SearxngOutput {
        results,
        answers,
        infobox,
    })
}

pub(super) fn search_brave(
    api_key: &str,
    query: &str,
    domain: Option<&str>,
    max_results: usize,
    cancel: Option<&AtomicBool>,
) -> Result<Vec<SearchResult>, String> {
    let q = match domain {
        Some(d) => format!("site:{d} {query}"),
        None => query.to_string(),
    };
    let url = format!(
        "https://api.search.brave.com/res/v1/web/search?q={}&count={}",
        url_encode(&q),
        max_results.min(20)
    );
    let resp = curl_request(
        "GET",
        &url,
        &[
            ("Accept", "application/json"),
            ("X-Subscription-Token", api_key),
        ],
        None,
        12,
        cancel,
    )?;
    if resp.status >= 400 {
        return Err(format!("HTTP {}", resp.status));
    }
    let parsed = json::parse(&String::from_utf8_lossy(&resp.body))?;
    let mut out = Vec::new();
    for item in parsed
        .get("web")
        .and_then(|w| w.get("results"))
        .and_then(Value::as_arr)
        .unwrap_or(&[])
    {
        let title = item.get_str("title").unwrap_or("").trim();
        let u = item.get_str("url").unwrap_or("").trim();
        if title.is_empty() || u.is_empty() {
            continue;
        }
        let snippet = item.get_str("description").unwrap_or("");
        out.push(SearchResult {
            title: title.to_string(),
            url: u.to_string(),
            snippet: decode_html_entities(&strip_all_tags(snippet)),
            source: "brave".to_string(),
        });
    }
    Ok(out)
}

pub(super) fn search_tavily(
    api_key: &str,
    query: &str,
    domain: Option<&str>,
    max_results: usize,
    cancel: Option<&AtomicBool>,
) -> Result<Vec<SearchResult>, String> {
    let mut fields = vec![
        ("api_key".into(), Value::str(api_key)),
        ("query".into(), Value::str(query)),
        ("max_results".into(), Value::num(max_results as f64)),
    ];
    if let Some(d) = domain {
        fields.push(("include_domains".into(), Value::arr(vec![Value::str(d)])));
    }
    let body = Value::obj(fields).to_json();
    let resp = curl_request(
        "POST",
        "https://api.tavily.com/search",
        &[
            ("Content-Type", "application/json"),
            ("Accept", "application/json"),
        ],
        Some(&body),
        15,
        cancel,
    )?;
    if resp.status >= 400 {
        return Err(format!("HTTP {}", resp.status));
    }
    let parsed = json::parse(&String::from_utf8_lossy(&resp.body))?;
    let mut out = Vec::new();
    for item in parsed.get("results").and_then(Value::as_arr).unwrap_or(&[]) {
        let title = item.get_str("title").unwrap_or("").trim();
        let u = item.get_str("url").unwrap_or("").trim();
        if title.is_empty() || u.is_empty() {
            continue;
        }
        let snippet = item.get_str("content").unwrap_or("");
        out.push(SearchResult {
            title: title.to_string(),
            url: u.to_string(),
            snippet: snippet.to_string(),
            source: "tavily".to_string(),
        });
    }
    Ok(out)
}

pub(super) fn search_exa(
    api_key: &str,
    query: &str,
    domain: Option<&str>,
    max_results: usize,
    cancel: Option<&AtomicBool>,
) -> Result<Vec<SearchResult>, String> {
    let mut fields = vec![
        ("query".into(), Value::str(query)),
        ("numResults".into(), Value::num(max_results as f64)),
        (
            "contents".into(),
            Value::obj(vec![("highlights".into(), Value::Bool(true))]),
        ),
    ];
    if let Some(d) = domain {
        fields.push(("includeDomains".into(), Value::arr(vec![Value::str(d)])));
    }
    let body = Value::obj(fields).to_json();
    let resp = curl_request(
        "POST",
        "https://api.exa.ai/search",
        &[
            ("Content-Type", "application/json"),
            ("Accept", "application/json"),
            ("x-api-key", api_key),
        ],
        Some(&body),
        15,
        cancel,
    )?;
    if resp.status >= 400 {
        return Err(format!("HTTP {}", resp.status));
    }
    let parsed = json::parse(&String::from_utf8_lossy(&resp.body))?;
    let mut out = Vec::new();
    for item in parsed.get("results").and_then(Value::as_arr).unwrap_or(&[]) {
        let title = item.get_str("title").unwrap_or("").trim();
        let u = item.get_str("url").unwrap_or("").trim();
        if title.is_empty() || u.is_empty() {
            continue;
        }
        let snippet = item
            .get("highlights")
            .and_then(Value::as_arr)
            .and_then(|arr| arr.first())
            .and_then(Value::as_str)
            .or_else(|| item.get_str("text"))
            .unwrap_or("");
        out.push(SearchResult {
            title: title.to_string(),
            url: u.to_string(),
            snippet: snippet.to_string(),
            source: "exa".to_string(),
        });
    }
    Ok(out)
}
