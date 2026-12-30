use super::providers::SearxngOutput;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, TryLockError};
use std::time::{Duration, Instant};

const CACHE_TTL: Duration = Duration::from_secs(180);
const MAX_SEARCH_CACHE: usize = 64;
const MAX_FETCH_CACHE: usize = 32;
const MAX_CACHED_PAGE_BYTES: usize = 256 * 1024;

pub(super) type CachedPage = (String, String, Arc<String>, bool);

#[derive(Default)]
struct WebCache {
    searxng: HashMap<String, Arc<SearchEntry>>,
    search: HashMap<String, (Instant, String)>,
    fetch: HashMap<String, (Instant, CachedPage)>,
}

static WEB_CACHE: OnceLock<Mutex<WebCache>> = OnceLock::new();

fn web_cache() -> &'static Mutex<WebCache> {
    WEB_CACHE.get_or_init(|| Mutex::new(WebCache::default()))
}

pub(super) fn cache_get_search(key: &str) -> Option<String> {
    let mut g = web_cache().lock().ok()?;
    let (at, val) = g.search.get(key)?;
    if at.elapsed() < CACHE_TTL {
        Some(val.clone())
    } else {
        g.search.remove(key);
        None
    }
}

pub(super) fn cache_put_search(key: String, val: String) {
    if val.len() > 64 * 1024 || key.len() > 8192 {
        return;
    }
    if let Ok(mut g) = web_cache().lock() {
        g.search.retain(|_, (at, _)| at.elapsed() < CACHE_TTL);
        if g.search.len() >= MAX_SEARCH_CACHE {
            if let Some(oldest) = g
                .search
                .iter()
                .min_by_key(|(_, (at, _))| *at)
                .map(|(k, _)| k.clone())
            {
                g.search.remove(&oldest);
            }
        }
        g.search.insert(key, (Instant::now(), val));
    }
}

pub(super) fn cache_get_fetch(key: &str) -> Option<CachedPage> {
    let mut g = web_cache().lock().ok()?;
    let (at, val) = g.fetch.get(key)?;
    if at.elapsed() < CACHE_TTL {
        Some(val.clone())
    } else {
        g.fetch.remove(key);
        None
    }
}

pub(super) fn cache_put_fetch(key: String, val: CachedPage) {
    if val.2.len() > MAX_CACHED_PAGE_BYTES {
        return;
    }
    if let Ok(mut g) = web_cache().lock() {
        g.fetch.retain(|_, (at, _)| at.elapsed() < CACHE_TTL);
        if g.fetch.len() >= MAX_FETCH_CACHE {
            if let Some(oldest) = g
                .fetch
                .iter()
                .min_by_key(|(_, (at, _))| *at)
                .map(|(k, _)| k.clone())
            {
                g.fetch.remove(&oldest);
            }
        }
        g.fetch.insert(key, (Instant::now(), val));
    }
}

#[derive(Default)]
struct SearchEntry {
    result: Mutex<Option<(Instant, Arc<SearxngOutput>)>>,
}

pub(super) fn cached_searxng(
    url: &str,
    cancel: Option<&AtomicBool>,
    lookup: impl FnOnce() -> Result<SearxngOutput, String>,
) -> Result<Arc<SearxngOutput>, String> {
    if url.len() > 8192 {
        return lookup().map(Arc::new);
    }
    let entry = {
        let mut cache = web_cache().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = cache.searxng.get(url) {
            Arc::clone(entry)
        } else {
            if cache.searxng.len() >= MAX_SEARCH_CACHE {
                let oldest = cache
                    .searxng
                    .iter()
                    .filter(|(_, entry)| Arc::strong_count(entry) == 1)
                    .min_by_key(|(_, entry)| {
                        entry
                            .result
                            .try_lock()
                            .ok()
                            .and_then(|result| result.as_ref().map(|(time, _)| *time))
                    })
                    .map(|(key, _)| key.clone());
                if let Some(key) = oldest {
                    cache.searxng.remove(&key);
                }
            }
            let entry = Arc::new(SearchEntry::default());
            if cache.searxng.len() < MAX_SEARCH_CACHE {
                cache.searxng.insert(url.to_owned(), Arc::clone(&entry));
            }
            entry
        }
    };
    // Only callers asking for the same URL wait for one another.
    let mut result = loop {
        if cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
            return Err("[stopped by user]".into());
        }
        match entry.result.try_lock() {
            Ok(guard) => break guard,
            Err(TryLockError::Poisoned(e)) => break e.into_inner(),
            Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(20)),
        }
    };
    if let Some((at, hit)) = result.as_ref() {
        if at.elapsed() < CACHE_TTL {
            return Ok(Arc::clone(hit));
        }
    }
    let out = Arc::new(lookup()?);
    if out.cacheable() {
        *result = Some((Instant::now(), Arc::clone(&out)));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{atomic::AtomicUsize, Barrier};

    #[test]
    fn simultaneous_matching_queries_share_one_lookup() {
        let attempts = AtomicUsize::new(0);
        let barrier = Barrier::new(4);
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    barrier.wait();
                    let output = cached_searxng("test:shared", None, || {
                        attempts.fetch_add(1, Ordering::Relaxed);
                        std::thread::sleep(Duration::from_millis(30));
                        Ok(SearxngOutput {
                            results: vec![],
                            answers: vec!["shared".into()],
                            infobox: None,
                        })
                    })
                    .unwrap();
                    assert_eq!(output.answers[0], "shared");
                });
            }
        });
        assert_eq!(attempts.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn errors_and_oversized_pages_are_not_cached() {
        for _ in 0..2 {
            assert!(cached_searxng("test:failed", None, || Err("offline".into())).is_err());
        }
        cache_put_fetch(
            "large".into(),
            (
                String::new(),
                String::new(),
                Arc::new("x".repeat(MAX_CACHED_PAGE_BYTES + 1)),
                false,
            ),
        );
        assert!(cache_get_fetch("large").is_none());
    }
}
