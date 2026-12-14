//! HTTP: a small transport trait, the real client, and a disk cache.

use crate::model::RequestRecord;
use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The only hosts requests may go to. Anything else is refused before a
/// connection is made, and redirects are not followed.
pub const ALLOWED_HOSTS: &[&str] = &[
    "api.steampowered.com",
    "store.steampowered.com",
    "catalog.gog.com",
    "store-site-backend-static.ak.epicgames.com",
];

/// Least time between two requests to the same host.
pub const MIN_GAP: Duration = Duration::from_millis(1000);

/// Largest response body read, in bytes.
const MAX_BODY: u64 = 16 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub enum FetchError {
    /// No connection: offline, DNS failure, timeout, TLS failure.
    Network(String),
    /// The server answered with a status other than 200.
    Status(u16),
    /// The URL is not https or its host is not in [`ALLOWED_HOSTS`].
    NotAllowed(String),
    /// The answer could not be read or understood.
    Body(String),
}

impl fmt::Display for FetchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FetchError::Network(e) => write!(f, "could not connect ({e})"),
            FetchError::Status(429) => f.write_str("the store asked us to slow down (HTTP 429)"),
            FetchError::Status(code) => write!(f, "the store answered HTTP {code}"),
            FetchError::NotAllowed(url) => write!(f, "refused to contact {url}"),
            FetchError::Body(e) => write!(f, "unreadable answer ({e})"),
        }
    }
}

impl std::error::Error for FetchError {}

/// Fetches a URL and returns the body. Implemented by [`HttpTransport`]
/// and by test fixtures.
pub trait Transport: Sync {
    fn get(&self, url: &str) -> Result<String, FetchError>;
}

/// Returns the host of an https URL when it is allowed.
pub fn allowed_host(url: &str) -> Result<&str, FetchError> {
    let rest = url
        .strip_prefix("https://")
        .ok_or_else(|| FetchError::NotAllowed(url.to_string()))?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let host = &rest[..end];
    if ALLOWED_HOSTS.contains(&host) {
        Ok(host)
    } else {
        Err(FetchError::NotAllowed(url.to_string()))
    }
}

/// Hosts cover images may come from. Covers elsewhere are dropped, so the
/// screen only ever loads images from hosts named in the disclosure.
pub const COVER_HOSTS: &[&str] = &[
    "shared.fastly.steamstatic.com",
    "images.gog-statics.com",
    "cdn1.epicgames.com",
];

/// Keeps a cover URL only when it is https on one of [`COVER_HOSTS`].
pub fn cover_url(url: Option<&str>) -> Option<String> {
    let url = url?;
    let rest = url.strip_prefix("https://")?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    COVER_HOSTS.contains(&&rest[..end]).then(|| url.to_string())
}

/// The real client: rustls, no cookies, no redirects, one request per
/// second per host at most.
pub struct HttpTransport {
    agent: ureq::Agent,
    next_slot: Mutex<HashMap<String, Instant>>,
}

impl HttpTransport {
    pub fn new(user_agent: &str) -> Self {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(20)))
            .max_redirects(0)
            .http_status_as_error(false)
            .user_agent(user_agent)
            .build()
            .into();
        HttpTransport {
            agent,
            next_slot: Mutex::new(HashMap::new()),
        }
    }

    fn wait_turn(&self, host: &str) {
        let now = Instant::now();
        let slot = {
            let mut slots = self.next_slot.lock().unwrap_or_else(|e| e.into_inner());
            let slot = slots.get(host).copied().unwrap_or(now).max(now);
            slots.insert(host.to_string(), slot + MIN_GAP);
            slot
        };
        if slot > now {
            std::thread::sleep(slot - now);
        }
    }
}

impl Transport for HttpTransport {
    fn get(&self, url: &str) -> Result<String, FetchError> {
        let host = allowed_host(url)?;
        self.wait_turn(host);
        let mut response = self
            .agent
            .get(url)
            .header("Accept", "application/json")
            .call()
            .map_err(|e| FetchError::Network(e.to_string()))?;
        let status = response.status().as_u16();
        if status != 200 {
            return Err(FetchError::Status(status));
        }
        response
            .body_mut()
            .with_config()
            .limit(MAX_BODY)
            .read_to_string()
            .map_err(|e| FetchError::Body(e.to_string()))
    }
}

/// How an answer was obtained.
#[derive(Debug, Clone, PartialEq)]
pub enum Freshness {
    Fresh,
    Cached,
    /// Network failed; this is older cached data. Holds the failure.
    Stale(String),
}

/// Cached answers older than this are not used even when offline.
const STALE_LIMIT: u64 = 14 * 24 * 3600;

/// Statuses after which a host is left alone for the rest of the run.
fn is_refusal(err: &FetchError) -> bool {
    matches!(err, FetchError::Status(403 | 429 | 503))
}

/// Wraps a transport with the host allowlist, a disk cache, a back-off
/// after refusals and a log of every request, for one recommendation run.
pub struct Fetcher<'a> {
    transport: &'a dyn Transport,
    cache_dir: Option<PathBuf>,
    now: u64,
    log: Mutex<Vec<RequestRecord>>,
    refused: Mutex<HashMap<String, FetchError>>,
    oldest: Mutex<Option<u64>>,
}

impl<'a> Fetcher<'a> {
    pub fn new(transport: &'a dyn Transport, cache_dir: Option<PathBuf>, now: u64) -> Self {
        Fetcher {
            transport,
            cache_dir,
            now,
            log: Mutex::new(Vec::new()),
            refused: Mutex::new(HashMap::new()),
            oldest: Mutex::new(None),
        }
    }

    /// The request log and the time of the oldest answer used.
    pub fn finish(self) -> (Vec<RequestRecord>, Option<u64>) {
        (
            self.log.into_inner().unwrap_or_else(|e| e.into_inner()),
            self.oldest.into_inner().unwrap_or_else(|e| e.into_inner()),
        )
    }

    fn record(&self, url: &str, sent: bool, ok: bool) {
        self.log
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(RequestRecord {
                url: url.to_string(),
                sent,
                ok,
            });
    }

    fn used(&self, fetched_at: u64) {
        let mut oldest = self.oldest.lock().unwrap_or_else(|e| e.into_inner());
        *oldest = Some(oldest.map_or(fetched_at, |o| o.min(fetched_at)));
    }

    /// Fetches `url`, reusing a cached answer younger than `max_age`.
    /// After a host refuses (403, 429, 503) it is not asked again this run.
    pub fn get(&self, url: &str, max_age: Duration) -> Result<(String, Freshness), FetchError> {
        let host = allowed_host(url)?.to_string();
        let cached = self.read_cache(url);
        if let Some((fetched_at, body)) = &cached {
            if self.now.saturating_sub(*fetched_at) < max_age.as_secs() {
                self.record(url, false, true);
                self.used(*fetched_at);
                return Ok((body.clone(), Freshness::Cached));
            }
        }
        let earlier = self
            .refused
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&host)
            .cloned();
        let result = match earlier {
            Some(err) => {
                self.record(url, false, false);
                Err(err)
            }
            None => {
                let result = self.transport.get(url);
                self.record(url, true, result.is_ok());
                result
            }
        };
        match result {
            Ok(body) => {
                self.write_cache(url, &body);
                self.used(self.now);
                Ok((body, Freshness::Fresh))
            }
            Err(err) => {
                if is_refusal(&err) {
                    self.refused
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .insert(host, err.clone());
                }
                match cached {
                    Some((fetched_at, body))
                        if self.now.saturating_sub(fetched_at) < STALE_LIMIT =>
                    {
                        self.used(fetched_at);
                        Ok((body, Freshness::Stale(err.to_string())))
                    }
                    _ => Err(err),
                }
            }
        }
    }

    fn cache_path(&self, url: &str) -> Option<PathBuf> {
        let dir = self.cache_dir.as_ref()?;
        Some(dir.join(format!("{:016x}.json", fnv1a(url))))
    }

    fn read_cache(&self, url: &str) -> Option<(u64, String)> {
        let text = fs::read_to_string(self.cache_path(url)?).ok()?;
        let entry: serde_json::Value = serde_json::from_str(&text).ok()?;
        if entry.get("url")?.as_str()? != url {
            return None;
        }
        let fetched_at = entry.get("fetched_at")?.as_u64()?;
        let body = entry.get("body")?.as_str()?.to_string();
        Some((fetched_at, body))
    }

    fn write_cache(&self, url: &str, body: &str) {
        let Some(path) = self.cache_path(url) else {
            return;
        };
        if let Some(dir) = path.parent() {
            let _ = fs::create_dir_all(dir);
        }
        let entry = serde_json::json!({ "url": url, "fetched_at": self.now, "body": body });
        let tmp = path.with_extension("tmp");
        if fs::write(&tmp, entry.to_string()).is_ok() && fs::rename(&tmp, &path).is_err() {
            let _ = fs::remove_file(&tmp);
        }
    }
}

fn fnv1a(text: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in text.bytes() {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fails;
    impl Transport for Fails {
        fn get(&self, _url: &str) -> Result<String, FetchError> {
            Err(FetchError::Network("offline".into()))
        }
    }

    struct Answers;
    impl Transport for Answers {
        fn get(&self, _url: &str) -> Result<String, FetchError> {
            Ok("{\"x\":1}".into())
        }
    }

    struct Refuses(Mutex<usize>);
    impl Transport for Refuses {
        fn get(&self, _url: &str) -> Result<String, FetchError> {
            *self.0.lock().unwrap() += 1;
            Err(FetchError::Status(429))
        }
    }

    #[test]
    fn stops_asking_a_host_that_refused() {
        let t = Refuses(Mutex::new(0));
        let f = Fetcher::new(&t, None, 0);
        let day = Duration::from_secs(86_400);
        assert!(f.get("https://catalog.gog.com/a", day).is_err());
        assert!(f.get("https://catalog.gog.com/b", day).is_err());
        assert!(f.get("https://api.steampowered.com/c", day).is_err());
        assert_eq!(*t.0.lock().unwrap(), 2);
        let log = f.finish().0;
        assert_eq!(log.iter().filter(|r| r.sent).count(), 2);
    }

    #[test]
    fn covers_only_from_known_hosts() {
        let ok = "https://images.gog-statics.com/x.png";
        assert_eq!(cover_url(Some(ok)).as_deref(), Some(ok));
        assert!(cover_url(Some("https://cdn2.unrealengine.com/x.png")).is_none());
        assert!(cover_url(Some("http://images.gog-statics.com/x.png")).is_none());
        assert!(cover_url(None).is_none());
    }

    #[test]
    fn allowlist() {
        assert!(allowed_host("https://catalog.gog.com/v1/catalog?x=1").is_ok());
        assert!(allowed_host("http://catalog.gog.com/").is_err());
        assert!(allowed_host("https://catalog.gog.com.evil.example/").is_err());
        assert!(allowed_host("https://example.com/?https://catalog.gog.com/").is_err());
    }

    #[test]
    fn cache_serves_fresh_then_stale_when_offline() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/test-tmp/http-cache");
        let _ = fs::remove_dir_all(&dir);
        let url = "https://catalog.gog.com/v1/catalog?limit=1";
        let day = Duration::from_secs(86_400);

        let f = Fetcher::new(&Answers, Some(dir.clone()), 1_000_000);
        assert_eq!(f.get(url, day).unwrap().1, Freshness::Fresh);

        let f = Fetcher::new(&Fails, Some(dir.clone()), 1_000_000 + 3600);
        assert_eq!(f.get(url, day).unwrap().1, Freshness::Cached);
        assert!(!f.finish().0[0].sent);

        let f = Fetcher::new(&Fails, Some(dir.clone()), 1_000_000 + 2 * 86_400);
        assert!(matches!(f.get(url, day).unwrap().1, Freshness::Stale(_)));

        let f = Fetcher::new(&Fails, Some(dir.clone()), 1_000_000 + 30 * 86_400);
        assert!(f.get(url, day).is_err());
        let _ = fs::remove_dir_all(&dir);
    }
}
