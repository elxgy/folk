//! Search provider adapters: SearXNG, Brave, Tavily, Exa, GitHub, Stack Overflow, HN, Wikipedia, crates.io.
use super::html::{decode_html_entities, strip_all_tags};
use super::{curl_request, url_encode, SearchResult};
use crate::json::{self, Value};
use std::sync::atomic::AtomicBool;

pub(super) fn search_searxng(
    base_url: &str,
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
        "{}/search?q={}&format=json",
        base_url.trim_end_matches('/'),
        url_encode(&q)
    );
    let resp = curl_request("GET", &url, &[("Accept", "application/json")], None, 12, cancel)?;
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
        let engine = item.get_str("engine").unwrap_or("searxng");
        out.push(SearchResult {
            title: title.to_string(),
            url: u.to_string(),
            snippet: decode_html_entities(&strip_all_tags(snippet)),
            source: engine.to_string(),
        });
        if out.len() >= max_results {
            break;
        }
    }
    Ok(out)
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
        &[("Accept", "application/json"), ("X-Subscription-Token", api_key)],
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
        &[("Content-Type", "application/json"), ("Accept", "application/json")],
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

pub(super) fn search_github(
    query: &str,
    limit: usize,
    cancel: Option<&AtomicBool>,
) -> Result<Vec<SearchResult>, String> {
    let url = format!(
        "https://api.github.com/search/repositories?q={}&per_page={}",
        url_encode(query),
        limit.min(10)
    );
    let resp = curl_request(
        "GET",
        &url,
        &[("Accept", "application/vnd.github+json")],
        None,
        10,
        cancel,
    )?;
    if resp.status >= 400 {
        return Err(format!("HTTP {}", resp.status));
    }
    let parsed = json::parse(&String::from_utf8_lossy(&resp.body))?;
    let mut out = Vec::new();
    for item in parsed.get("items").and_then(Value::as_arr).unwrap_or(&[]) {
        let name = item.get_str("full_name").unwrap_or("").trim();
        let u = item.get_str("html_url").unwrap_or("").trim();
        if name.is_empty() || u.is_empty() {
            continue;
        }
        let stars = item.get_num("stargazers_count").unwrap_or(0.0) as usize;
        let lang = item.get_str("language").unwrap_or("");
        let desc = item.get_str("description").unwrap_or("");
        let mut src = format!("github · ★{stars}");
        if !lang.is_empty() {
            src.push_str(&format!(" · {lang}"));
        }
        out.push(SearchResult {
            title: name.to_string(),
            url: u.to_string(),
            snippet: desc.to_string(),
            source: src,
        });
    }
    Ok(out)
}

pub(super) fn search_stackoverflow(
    query: &str,
    limit: usize,
    cancel: Option<&AtomicBool>,
) -> Result<Vec<SearchResult>, String> {
    let url = format!(
        "https://api.stackexchange.com/2.3/search/advanced?order=desc&sort=relevance&q={}&site=stackoverflow&pagesize={}",
        url_encode(query),
        limit.min(10)
    );
    let resp = curl_request("GET", &url, &[("Accept", "application/json")], None, 10, cancel)?;
    if resp.status >= 400 {
        return Err(format!("HTTP {}", resp.status));
    }
    let parsed = json::parse(&String::from_utf8_lossy(&resp.body))?;
    let mut out = Vec::new();
    for item in parsed.get("items").and_then(Value::as_arr).unwrap_or(&[]) {
        let title = decode_html_entities(item.get_str("title").unwrap_or("").trim());
        let u = item.get_str("link").unwrap_or("").trim();
        if title.is_empty() || u.is_empty() {
            continue;
        }
        let score = item.get_num("score").unwrap_or(0.0) as i64;
        let answers = item.get_num("answer_count").unwrap_or(0.0) as usize;
        let tags: Vec<&str> = item
            .get("tags")
            .and_then(Value::as_arr)
            .unwrap_or(&[])
            .iter()
            .filter_map(Value::as_str)
            .take(4)
            .collect();
        let snippet = if tags.is_empty() {
            format!("score {score}, {answers} answers")
        } else {
            format!("tags: {} · score {score}, {answers} answers", tags.join(", "))
        };
        out.push(SearchResult {
            title,
            url: u.to_string(),
            snippet,
            source: "stackoverflow".to_string(),
        });
    }
    Ok(out)
}

pub(super) fn search_hn(
    query: &str,
    limit: usize,
    cancel: Option<&AtomicBool>,
) -> Result<Vec<SearchResult>, String> {
    let url = format!(
        "https://hn.algolia.com/api/v1/search?query={}&tags=story&hitsPerPage={}",
        url_encode(query),
        limit.min(10)
    );
    let resp = curl_request("GET", &url, &[("Accept", "application/json")], None, 10, cancel)?;
    if resp.status >= 400 {
        return Err(format!("HTTP {}", resp.status));
    }
    let parsed = json::parse(&String::from_utf8_lossy(&resp.body))?;
    let mut out = Vec::new();
    for item in parsed.get("hits").and_then(Value::as_arr).unwrap_or(&[]) {
        let title = item.get_str("title").unwrap_or("").trim();
        let oid = item.get_str("objectID").unwrap_or("");
        let ext_url = item.get_str("url").map(str::trim).filter(|s| !s.is_empty());
        let hn_url = if !oid.is_empty() {
            format!("https://news.ycombinator.com/item?id={oid}")
        } else {
            String::new()
        };
        let target_url = ext_url.unwrap_or(hn_url.as_str());
        if title.is_empty() || target_url.is_empty() {
            continue;
        }
        let pts = item.get_num("points").unwrap_or(0.0) as usize;
        let comments = item.get_num("num_comments").unwrap_or(0.0) as usize;
        let snippet = if ext_url.is_some() && !hn_url.is_empty() {
            format!("{pts} pts · {comments} comments · discussion: {hn_url}")
        } else {
            format!("{pts} pts · {comments} comments")
        };
        out.push(SearchResult {
            title: title.to_string(),
            url: target_url.to_string(),
            snippet,
            source: "hn".to_string(),
        });
    }
    Ok(out)
}

pub(super) fn search_wikipedia(
    query: &str,
    limit: usize,
    cancel: Option<&AtomicBool>,
) -> Result<Vec<SearchResult>, String> {
    let url = format!(
        "https://en.wikipedia.org/w/api.php?action=query&list=search&srsearch={}&srlimit={}&format=json",
        url_encode(query),
        limit.min(10)
    );
    let resp = curl_request("GET", &url, &[("Accept", "application/json")], None, 10, cancel)?;
    if resp.status >= 400 {
        return Err(format!("HTTP {}", resp.status));
    }
    let parsed = json::parse(&String::from_utf8_lossy(&resp.body))?;
    let mut out = Vec::new();
    for item in parsed
        .get("query")
        .and_then(|q| q.get("search"))
        .and_then(Value::as_arr)
        .unwrap_or(&[])
    {
        let title = item.get_str("title").unwrap_or("").trim();
        if title.is_empty() {
            continue;
        }
        let slug = url_encode(&title.replace(' ', "_"));
        let snippet = decode_html_entities(&strip_all_tags(item.get_str("snippet").unwrap_or("")));
        out.push(SearchResult {
            title: title.to_string(),
            url: format!("https://en.wikipedia.org/wiki/{slug}"),
            snippet,
            source: "wikipedia".to_string(),
        });
    }
    Ok(out)
}

pub(super) fn search_crates(
    query: &str,
    limit: usize,
    cancel: Option<&AtomicBool>,
) -> Result<Vec<SearchResult>, String> {
    let url = format!(
        "https://crates.io/api/v1/crates?q={}&per_page={}",
        url_encode(query),
        limit.min(10)
    );
    let resp = curl_request("GET", &url, &[("Accept", "application/json")], None, 10, cancel)?;
    if resp.status >= 400 {
        return Err(format!("HTTP {}", resp.status));
    }
    let parsed = json::parse(&String::from_utf8_lossy(&resp.body))?;
    let mut out = Vec::new();
    for item in parsed.get("crates").and_then(Value::as_arr).unwrap_or(&[]) {
        let name = item.get_str("name").unwrap_or("").trim();
        if name.is_empty() {
            continue;
        }
        let ver = item.get_str("max_version").unwrap_or("");
        let docs = item
            .get_str("documentation")
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("https://docs.rs/{name}"));
        let desc = item.get_str("description").unwrap_or("");
        out.push(SearchResult {
            title: format!("{name} {ver}").trim().to_string(),
            url: docs,
            snippet: desc.to_string(),
            source: "crates.io".to_string(),
        });
    }
    Ok(out)
}

