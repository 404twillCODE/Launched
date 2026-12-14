//! Network access: a host allowlist, per-host pacing, cancellation and error classes.
//!
//! Every request goes through [`Net`], which refuses anything that is not https to a host
//! in [`ALLOWED_HOSTS`], waits its turn per host, and stops early when cancelled.
//! Redirects are not followed, cookies are not kept, and nothing is posted.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Every host this crate may contact, and what it is for.
pub const ALLOWED_HOSTS: &[(&str, &str)] = &[
    (
        "store.steampowered.com",
        "Steam store search (title) and app details (app id)",
    ),
    ("api.steampowered.com", "Steam store asset list (app id)"),
    ("shared.steamstatic.com", "Steam images"),
    (
        "cdn1.epicgames.com",
        "Epic images named by the Epic launcher's cache",
    ),
    (
        "cdn2.epicgames.com",
        "Epic images named by the Epic launcher's cache",
    ),
    (
        "cdn1.unrealengine.com",
        "Epic images named by the Epic launcher's cache",
    ),
    (
        "cdn2.unrealengine.com",
        "Epic images named by the Epic launcher's cache",
    ),
    (
        "displaycatalog.mp.microsoft.com",
        "Microsoft Store catalogue (store id or package family name)",
    ),
    (
        "store-images.s-microsoft.com",
        "Microsoft Store and Xbox images",
    ),
    (
        "gamesdb.gog.com",
        "GOG game database (GOG product id or Epic app name)",
    ),
    ("images.gog.com", "GOG images"),
    (
        "www.steamgriddb.com",
        "SteamGridDB API, only with the user's key",
    ),
    (
        "cdn2.steamgriddb.com",
        "SteamGridDB images, only with the user's key",
    ),
];

/// Hosts that only serve images. A 401/403 there means "no such file", not "go away".
const IMAGE_HOSTS: &[&str] = &[
    "shared.steamstatic.com",
    "cdn1.epicgames.com",
    "cdn2.epicgames.com",
    "cdn1.unrealengine.com",
    "cdn2.unrealengine.com",
    "store-images.s-microsoft.com",
    "images.gog.com",
    "cdn2.steamgriddb.com",
];

/// Least time between two requests to one host.
fn gap(host: &str) -> Duration {
    match host {
        // The store's public endpoints allow about 200 requests in five minutes.
        "store.steampowered.com" => Duration::from_millis(1500),
        h if IMAGE_HOSTS.contains(&h) => Duration::from_millis(250),
        _ => Duration::from_millis(1000),
    }
}

/// Largest JSON answer read.
pub const MAX_JSON: u64 = 8 << 20;
/// Largest image read.
pub const MAX_IMAGE: u64 = 25 << 20;

/// What a transport returns: the status and, for 200, the body.
#[derive(Debug, Clone)]
pub struct Response {
    pub status: u16,
    pub body: Vec<u8>,
}

/// A failure below HTTP.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransportError {
    /// No connection, timeout, TLS failure, or the connection dropped mid-answer.
    Connection(String),
    /// The body was longer than the limit.
    TooLarge,
}

/// Sends one GET. Implemented by [`HttpTransport`] and by test fixtures.
pub trait Transport: Send + Sync {
    /// `headers` are extra request headers. The body is read only for status 200 and
    /// at most `limit` bytes; a longer body is an error.
    fn get(
        &self,
        url: &str,
        headers: &[(&str, &str)],
        limit: u64,
    ) -> Result<Response, TransportError>;
}

/// The real client: rustls, 20 second timeout, no redirects, no cookies.
pub struct HttpTransport {
    agent: ureq::Agent,
}

impl HttpTransport {
    pub fn new(user_agent: &str) -> HttpTransport {
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(20)))
            .max_redirects(0)
            .http_status_as_error(false)
            .user_agent(user_agent)
            .build()
            .into();
        HttpTransport { agent }
    }
}

impl Transport for HttpTransport {
    fn get(
        &self,
        url: &str,
        headers: &[(&str, &str)],
        limit: u64,
    ) -> Result<Response, TransportError> {
        let mut req = self.agent.get(url);
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let mut resp = req
            .call()
            .map_err(|e| TransportError::Connection(e.to_string()))?;
        let status = resp.status().as_u16();
        if status != 200 {
            return Ok(Response {
                status,
                body: Vec::new(),
            });
        }
        let body = resp
            .body_mut()
            .with_config()
            .limit(limit)
            .read_to_vec()
            .map_err(|e| match e {
                ureq::Error::BodyExceedsLimit(_) => TransportError::TooLarge,
                other => TransportError::Connection(other.to_string()),
            })?;
        Ok(Response { status, body })
    }
}

/// Why a request gave nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetError {
    /// A definite "not there" (404, 410, a redirect, or 401/403 from an image host).
    /// Try the next candidate; do not retry later.
    Missing,
    /// The host refused or failed (401/403 from an API, 429, 5xx). The host is left
    /// alone for the rest of the run and the game is retried on a later run.
    Refused {
        host: String,
        status: u16,
    },
    /// No connection at all. Nothing more is fetched this run.
    Offline(String),
    /// Not https, or not an allowed host. Never sent.
    NotAllowed(String),
    /// The answer was not what was expected (bad JSON, too large).
    Bad(String),
    Cancelled,
}

impl NetError {
    /// True when the same request might work on a later run.
    pub fn is_transient(&self) -> bool {
        matches!(
            self,
            NetError::Refused { .. } | NetError::Offline(_) | NetError::Cancelled
        )
    }
}

impl fmt::Display for NetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NetError::Missing => f.write_str("not found"),
            NetError::Refused { host, status } => write!(f, "{host} answered HTTP {status}"),
            NetError::Offline(e) => write!(f, "could not connect ({e})"),
            NetError::NotAllowed(u) => write!(f, "refused to contact {u}"),
            NetError::Bad(e) => write!(f, "unexpected answer ({e})"),
            NetError::Cancelled => f.write_str("cancelled"),
        }
    }
}

/// Returns the host of an https URL when it is on the allowlist.
pub fn allowed_host(url: &str) -> Option<&'static str> {
    let rest = url.strip_prefix("https://")?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..end];
    if authority.contains(['@', ':', '\\']) {
        return None;
    }
    if url.contains(['\r', '\n', ' ', '\t']) {
        return None;
    }
    ALLOWED_HOSTS
        .iter()
        .map(|(h, _)| *h)
        .find(|h| h.eq_ignore_ascii_case(authority))
}

/// A shared stop flag. Cloning shares it.
#[derive(Debug, Clone, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    pub fn new() -> Cancel {
        Cancel::default()
    }
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
    /// Sleeps up to `d`, waking early when cancelled. Returns false when cancelled.
    pub(crate) fn sleep(&self, d: Duration) -> bool {
        let end = Instant::now() + d;
        loop {
            if self.is_cancelled() {
                return false;
            }
            let now = Instant::now();
            if now >= end {
                return true;
            }
            std::thread::sleep((end - now).min(Duration::from_millis(50)));
        }
    }
}

/// One run's view of the network.
pub(crate) struct Net<'a> {
    transport: &'a dyn Transport,
    cancel: Cancel,
    pace: bool,
    enabled: bool,
    next_slot: HashMap<&'static str, Instant>,
    refused: HashSet<&'static str>,
    pub offline: Option<String>,
    pub requests: BTreeMap<String, u32>,
}

impl<'a> Net<'a> {
    pub fn new(transport: &'a dyn Transport, cancel: Cancel, pace: bool, enabled: bool) -> Net<'a> {
        Net {
            transport,
            cancel,
            pace,
            enabled,
            next_slot: HashMap::new(),
            refused: HashSet::new(),
            offline: None,
            requests: BTreeMap::new(),
        }
    }

    pub fn cancelled(&self) -> bool {
        self.cancel.is_cancelled()
    }

    /// Online, not cancelled, and the network has not failed this run.
    pub fn usable(&self) -> bool {
        self.enabled && self.offline.is_none() && !self.cancelled()
    }

    pub fn host_usable(&self, url: &str) -> bool {
        self.usable() && allowed_host(url).is_some_and(|h| !self.refused.contains(h))
    }

    /// GET with optional bearer token. Returns the body of a 200 answer.
    pub fn get(
        &mut self,
        url: &str,
        bearer: Option<&str>,
        limit: u64,
    ) -> Result<Vec<u8>, NetError> {
        if self.cancelled() {
            return Err(NetError::Cancelled);
        }
        let host = allowed_host(url).ok_or_else(|| NetError::NotAllowed(url.to_string()))?;
        if !self.enabled {
            return Err(NetError::Offline("online lookups are off".into()));
        }
        if let Some(why) = &self.offline {
            return Err(NetError::Offline(why.clone()));
        }
        if self.refused.contains(host) {
            return Err(NetError::Refused {
                host: host.to_string(),
                status: 0,
            });
        }
        if self.pace {
            let now = Instant::now();
            let slot = self.next_slot.get(host).copied().unwrap_or(now).max(now);
            self.next_slot.insert(host, slot + gap(host));
            if slot > now && !self.cancel.sleep(slot - now) {
                return Err(NetError::Cancelled);
            }
        }
        let auth;
        let mut headers: Vec<(&str, &str)> = Vec::with_capacity(2);
        if let Some(key) = bearer {
            auth = format!("Bearer {key}");
            headers.push(("Authorization", &auth));
        }
        if limit == MAX_JSON {
            headers.push(("Accept", "application/json"));
        }
        *self.requests.entry(host.to_string()).or_default() += 1;
        let resp = match self.transport.get(url, &headers, limit) {
            Ok(r) => r,
            Err(TransportError::TooLarge) => return Err(NetError::Bad("answer too large".into())),
            Err(TransportError::Connection(e)) => {
                self.offline = Some(e.clone());
                return Err(NetError::Offline(e));
            }
        };
        match resp.status {
            200 => Ok(resp.body),
            300..=399 | 404 | 410 => Err(NetError::Missing),
            400 => Err(NetError::Missing),
            401 | 403 if IMAGE_HOSTS.contains(&host) => Err(NetError::Missing),
            status => {
                self.refused.insert(host);
                Err(NetError::Refused {
                    host: host.to_string(),
                    status,
                })
            }
        }
    }

    pub fn json(&mut self, url: &str, bearer: Option<&str>) -> Result<serde_json::Value, NetError> {
        let body = self.get(url, bearer, MAX_JSON)?;
        serde_json::from_slice(&body).map_err(|e| NetError::Bad(format!("bad JSON: {e}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    struct Fixed(Mutex<Vec<(u16, Result<(), String>)>>);
    impl Transport for Fixed {
        fn get(&self, _: &str, _: &[(&str, &str)], _: u64) -> Result<Response, TransportError> {
            let (status, r) = self.0.lock().unwrap().remove(0);
            r.map_err(TransportError::Connection)?;
            Ok(Response {
                status,
                body: b"{}".to_vec(),
            })
        }
    }

    #[test]
    fn only_allowed_https_hosts() {
        assert_eq!(
            allowed_host("https://store.steampowered.com/api/x"),
            Some("store.steampowered.com")
        );
        assert_eq!(allowed_host("http://store.steampowered.com/"), None);
        assert_eq!(
            allowed_host("https://store.steampowered.com.evil.test/"),
            None
        );
        assert_eq!(allowed_host("https://user@store.steampowered.com/"), None);
        assert_eq!(allowed_host("https://store.steampowered.com:444/"), None);
        assert_eq!(allowed_host("https://example.com/"), None);
        assert_eq!(allowed_host("file:///C:/x"), None);
        assert_eq!(allowed_host("https://shared.steamstatic.com/a b"), None);
    }

    #[test]
    fn statuses_are_classified() {
        let t = Fixed(Mutex::new(vec![
            (404, Ok(())),
            (403, Ok(())),
            (429, Ok(())),
            (200, Ok(())),
        ]));
        let mut net = Net::new(&t, Cancel::new(), false, true);
        let img = "https://shared.steamstatic.com/x.jpg";
        assert_eq!(net.get(img, None, 10), Err(NetError::Missing));
        assert_eq!(net.get(img, None, 10), Err(NetError::Missing));
        let api = "https://store.steampowered.com/api/x";
        assert!(matches!(
            net.get(api, None, 10),
            Err(NetError::Refused { status: 429, .. })
        ));
        // refused hosts are not asked again this run; other hosts still are
        assert!(matches!(
            net.get(api, None, 10),
            Err(NetError::Refused { status: 0, .. })
        ));
        assert!(net.get(img, None, 10).is_ok());
        assert_eq!(net.requests.values().sum::<u32>(), 4);
    }

    #[test]
    fn a_lost_connection_stops_all_requests() {
        let t = Fixed(Mutex::new(vec![(0, Err("dns failure".into()))]));
        let mut net = Net::new(&t, Cancel::new(), false, true);
        assert!(matches!(
            net.get("https://api.steampowered.com/x", None, 10),
            Err(NetError::Offline(_))
        ));
        assert!(!net.usable());
        assert!(matches!(
            net.get("https://shared.steamstatic.com/x", None, 10),
            Err(NetError::Offline(_))
        ));
        assert_eq!(net.requests.values().sum::<u32>(), 1);
    }

    #[test]
    fn cancelled_and_disallowed_requests_are_never_sent() {
        let t = Fixed(Mutex::new(vec![]));
        let cancel = Cancel::new();
        let mut net = Net::new(&t, cancel.clone(), true, true);
        assert!(matches!(
            net.get("https://example.com/", None, 10),
            Err(NetError::NotAllowed(_))
        ));
        cancel.cancel();
        assert_eq!(
            net.get("https://shared.steamstatic.com/x", None, 10),
            Err(NetError::Cancelled)
        );
        assert!(net.requests.is_empty());
    }

    #[test]
    fn pacing_waits_between_requests_to_one_host() {
        let t = Fixed(Mutex::new(vec![(200, Ok(())), (200, Ok(()))]));
        let mut net = Net::new(&t, Cancel::new(), true, true);
        let start = Instant::now();
        net.get("https://shared.steamstatic.com/a", None, 10)
            .unwrap();
        net.get("https://shared.steamstatic.com/b", None, 10)
            .unwrap();
        assert!(start.elapsed() >= Duration::from_millis(240));
    }
}
