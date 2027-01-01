//! A small per-IP request rate limiter (brute-force mitigation).
//!
//! A fixed window of `window` allows at most `max` requests per client IP; once
//! exceeded, requests are rejected with `429 Too Many Requests` until the window
//! rolls over. State is held per limiter instance (one per built router) rather
//! than in a global, so independently built apps — including each integration
//! test's server — never share counters.
//!
//! The client is the connection's peer address, unless that peer is a trusted
//! proxy: then `X-Forwarded-For` is walked from the right, past every hop that
//! is itself a trusted proxy, to the first address nobody vouched for (see
//! [`client_ip`]). IPv6 clients are bucketed by their /64, since that is what
//! one subscriber is routinely handed. When no peer is known the request is
//! allowed through, so the limiter never returns false positives for a
//! deployment that has not wired connection info.
//!
//! A second, much smaller budget counts failed authentications: responses of
//! `401` to requests that carried a credential. Guessing a key is the one
//! thing a client does that is both cheap for it and worth bounding tightly,
//! and the general budget has to clear a large restore.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv6Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::{ConnectInfo, Request, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::middleware::Next;
use axum::response::{Html, IntoResponse, Response};
use axum::Json;

use crate::proxy::TrustedProxies;

#[derive(Debug)]
struct Bucket {
    window_start: Instant,
    count: u32,
}

#[derive(Debug, Default)]
struct Inner {
    buckets: HashMap<IpAddr, Bucket>,
    /// Sweep expired buckets once the map grows to at least this size.
    sweep_at: usize,
}

/// A cloneable, per-IP fixed-window rate limiter.
#[derive(Debug, Clone)]
pub struct RateLimiter {
    inner: Arc<Mutex<Inner>>,
    max: u32,
    window: Duration,
}

impl RateLimiter {
    /// Build a limiter allowing `max_requests` (clamped to at least 1) per
    /// `window`.
    pub fn new(max_requests: u32, window: Duration) -> Self {
        Self {
            inner: Arc::new(Mutex::new(Inner::default())),
            max: max_requests.max(1),
            window,
        }
    }

    /// Window length in whole seconds, for the `Retry-After` header.
    pub fn window_secs(&self) -> u64 {
        self.window.as_secs().max(1)
    }

    /// Record a request from `ip`; returns `true` if it is within the limit.
    pub fn check(&self, ip: IpAddr) -> bool {
        self.check_at(ip, Instant::now())
    }

    /// Record a request from `ip`, saying whether it was within the limit and,
    /// if so, whether it used up the last of the budget.
    pub fn spend(&self, ip: IpAddr) -> Spent {
        self.spend_at(ip, Instant::now())
    }

    /// Whole seconds until the window of `ip` rolls over (at least 1), for the
    /// `Retry-After` of a refusal: the time left, not the window's length.
    pub fn retry_after_secs(&self, ip: IpAddr) -> u64 {
        self.retry_after_at(ip, Instant::now())
    }

    fn retry_after_at(&self, ip: IpAddr, now: Instant) -> u64 {
        let inner = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let left = inner
            .buckets
            .get(&bucket_key(ip))
            .map(|b| {
                self.window
                    .saturating_sub(now.duration_since(b.window_start))
            })
            .unwrap_or(self.window);
        // Rounded up: a client that waits the whole number given must find the
        // window over.
        let secs = left.as_secs() + u64::from(left.subsec_nanos() > 0);
        secs.max(1)
    }

    /// Whether `ip` has used up its budget, without spending any of it.
    pub fn is_exhausted(&self, ip: IpAddr) -> bool {
        let now = Instant::now();
        let inner = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        inner.buckets.get(&bucket_key(ip)).is_some_and(|b| {
            now.duration_since(b.window_start) < self.window && b.count >= self.max
        })
    }

    fn check_at(&self, ip: IpAddr, now: Instant) -> bool {
        self.spend_at(ip, now) != Spent::Over
    }

    fn spend_at(&self, ip: IpAddr, now: Instant) -> Spent {
        let ip = bucket_key(ip);
        // Never `expect`: this runs on every request when the limiter is on,
        // and a poisoned mutex is permanent. One panic anywhere under this
        // guard would turn every subsequent request into a panic in
        // middleware, with the process still answering `/health/live` while
        // serving nothing. The guarded data is a plain map — a panic mid-update
        // leaves it merely stale, which is a far better outcome than a server
        // that is up and refuses everything.
        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        // Amortised cleanup of expired buckets keeps the map bounded.
        if inner.buckets.len() >= inner.sweep_at {
            let window = self.window;
            inner
                .buckets
                .retain(|_, b| now.duration_since(b.window_start) < window);
            inner.sweep_at = inner.buckets.len() * 2 + 64;
        }
        let bucket = inner.buckets.entry(ip).or_insert(Bucket {
            window_start: now,
            count: 0,
        });
        if now.duration_since(bucket.window_start) >= self.window {
            bucket.window_start = now;
            bucket.count = 0;
        }
        if bucket.count >= self.max {
            return Spent::Over;
        }
        bucket.count += 1;
        if bucket.count == self.max {
            Spent::Last
        } else {
            Spent::Within
        }
    }
}

/// What [`RateLimiter::spend`] made of a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spent {
    /// Within the limit, with budget to spare.
    Within,
    /// Within the limit, and it took the last of the budget: the next request
    /// in this window is refused.
    Last,
    /// Over the limit.
    Over,
}

/// The bucket a client address counts against.
///
/// An IPv4-mapped IPv6 address (what a dual-stack listener reports for an IPv4
/// peer) is the IPv4 client it maps. Any other IPv6 address counts as its /64:
/// a single subscriber is routinely handed a whole /64, so bucketing per /128
/// gave one client 2^64 separate budgets to rotate through.
fn bucket_key(ip: IpAddr) -> IpAddr {
    match ip.to_canonical() {
        IpAddr::V6(v6) => {
            let s = v6.segments();
            IpAddr::V6(Ipv6Addr::new(s[0], s[1], s[2], s[3], 0, 0, 0, 0))
        }
        v4 => v4,
    }
}

/// Parse one `X-Forwarded-For` entry: an address, optionally with a port.
fn forwarded_addr(entry: &str) -> Option<IpAddr> {
    let entry = entry.trim();
    entry
        .parse::<IpAddr>()
        .or_else(|_| entry.parse::<SocketAddr>().map(|s| s.ip()))
        .ok()
        .map(|ip| ip.to_canonical())
}

/// Resolve the client a request is throttled as.
///
/// Forwarding headers only count when the connection peer is a trusted proxy.
/// Then `X-Forwarded-For` is read **from the right**: each proxy appends the
/// address it received the request from, so the rightmost entries were written
/// by proxies we trust and the leftmost by whoever sent the request first —
/// possibly the client itself, choosing a fresh value per request (nginx's
/// usual `$proxy_add_x_forwarded_for` keeps what the client sent). The client
/// is the first address, walking leftwards, that is not itself a trusted proxy.
/// An entry that does not parse ends the walk at the last hop that did.
///
/// `X-Real-IP` is only consulted when there is no `X-Forwarded-For`, and
/// without a known peer nothing is (such a request has had its forwarding
/// headers stripped anyway).
pub fn client_ip(
    headers: &HeaderMap,
    peer: Option<IpAddr>,
    trusted: &TrustedProxies,
) -> Option<IpAddr> {
    let peer = peer?.to_canonical();
    if !trusted.trusts(peer) {
        return Some(peer);
    }
    // Several header lines are one list, in order.
    let chain: Vec<&str> = headers
        .get_all("x-forwarded-for")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .filter(|e| !e.trim().is_empty())
        .collect();
    if !chain.is_empty() {
        let mut client = peer;
        for entry in chain.iter().rev() {
            let Some(ip) = forwarded_addr(entry) else {
                break;
            };
            client = ip;
            if !trusted.trusts(ip) {
                break;
            }
        }
        return Some(client);
    }
    if let Some(ip) = headers
        .get("x-real-ip")
        .and_then(|v| v.to_str().ok())
        .and_then(forwarded_addr)
    {
        return Some(ip);
    }
    Some(peer)
}

/// Everything [`enforce`] needs: the general budget, the failed-auth budget,
/// and who may speak for a client.
#[derive(Debug, Clone)]
pub struct Throttle {
    /// Requests per client per window.
    pub requests: RateLimiter,
    /// Failed authentications per client per window, when that budget is on.
    pub auth_failures: Option<RateLimiter>,
    /// Peers whose `X-Forwarded-For` is believed.
    pub trusted: std::sync::Arc<TrustedProxies>,
}

/// Whether a request presents a credential of any kind.
///
/// Only those can be a guess. A `401` to a request that carried none is the
/// challenge a NuGet client waits for before it sends its key — a restore
/// against a read-gated feed produces one per package — and must not count.
fn carries_credential(headers: &HeaderMap) -> bool {
    headers.contains_key(header::AUTHORIZATION)
        || headers.contains_key(crate::auth::API_KEY_HEADER)
        || headers.contains_key(crate::auth::ADMIN_KEY_HEADER)
}

/// A response extension saying that the request presented this many
/// credentials that are wrong, though the answer is not a `401`: [`enforce`]
/// counts each against the failed-auth budget all the same.
///
/// A refusal to change the files of an approved version is a `403` (the
/// push key was right, and the message names the feeds whose admin key is
/// missing), but the admin keys it was offered may be guesses. Counted only
/// by its status, such guesses had the general budget (by default over 300
/// times as large), and each one was compared with the admin key of every
/// feed. Counted once per request, each of the many admin keys one request
/// can offer would be a guess for free (`SEC-55`).
#[derive(Debug, Clone, Copy)]
pub struct FailedAuth(pub u32);

/// Why a request was refused with a `429`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// The general request budget is spent.
    TooManyRequests,
    /// The failed sign-in budget is spent: requests with a key are refused.
    LockedOut,
}

impl Refusal {
    /// The message, for the JSON body and the reason phrase. The lockout reads
    /// apart from the general limit because the cure differs: a correct key is
    /// refused too, and the fix is to find the client still sending a wrong
    /// one. "Too Many Requests" alone points at load instead.
    pub fn message(self, retry_after: u64) -> String {
        match self {
            Refusal::TooManyRequests => format!(
                "too many requests from this address (rate_limit.max_requests); \
                 try again in {retry_after} s"
            ),
            Refusal::LockedOut => format!(
                "too many failed sign-ins from this address: every key, a correct one \
                 included, is refused for the next {retry_after} s; look for a client \
                 still sending an old or wrong key"
            ),
        }
    }
}

/// A `429` for `refusal`, retryable after `retry_after` seconds.
///
/// NuGet and Chocolatey print only the status line, so the message goes in
/// the reason phrase as well as the JSON body, as it does for every other
/// client error (see [`crate::error`]). A browser gets a page instead of JSON:
/// a person whose mistyped admin password locked them out should read why,
/// and for how long.
fn refused(refusal: Refusal, retry_after: u64, headers: &HeaderMap) -> Response {
    let message = refusal.message(retry_after);
    let retry = [(header::RETRY_AFTER, retry_after.to_string())];
    let mut response = if accepts_html(headers) {
        let page = crate::web::throttled_page(refusal, retry_after);
        (StatusCode::TOO_MANY_REQUESTS, retry, Html(page)).into_response()
    } else {
        (
            StatusCode::TOO_MANY_REQUESTS,
            retry,
            Json(serde_json::json!({ "error": message })),
        )
            .into_response()
    };
    if let Some(reason) = crate::error::reason_phrase(&message) {
        response.extensions_mut().insert(reason);
    }
    response
}

/// Whether the client is a browser: it names `text/html` in `Accept`. NuGet
/// clients and scripts do not.
fn accepts_html(headers: &HeaderMap) -> bool {
    headers
        .get_all(header::ACCEPT)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .any(|t| {
            t.split(';')
                .next()
                .unwrap_or("")
                .trim()
                .eq_ignore_ascii_case("text/html")
        })
}

/// Axum middleware enforcing a [`Throttle`]. Wire it with
/// `from_fn_with_state(throttle, enforce)`.
pub async fn enforce(State(throttle): State<Throttle>, req: Request, next: Next) -> Response {
    let peer = req
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|c| c.0.ip());
    let Some(ip) = client_ip(req.headers(), peer, &throttle.trusted) else {
        return next.run(req).await;
    };
    if !throttle.requests.check(ip) {
        let retry = throttle.requests.retry_after_secs(ip);
        return refused(Refusal::TooManyRequests, retry, req.headers());
    }
    let failures = throttle
        .auth_failures
        .as_ref()
        .filter(|_| carries_credential(req.headers()));
    if let Some(failures) = failures {
        // Out of guesses: refuse before the credential is even compared.
        if failures.is_exhausted(ip) {
            let retry = failures.retry_after_secs(ip);
            return refused(Refusal::LockedOut, retry, req.headers());
        }
    }
    // Set by the forwarding-header filter when it dropped headers this
    // client's peer sent: the lockout then likely covers a whole proxy.
    let forwarding_ignored = req
        .extensions()
        .get::<crate::proxy::ForwardingIgnored>()
        .is_some();
    let response = next.run(req).await;
    if let Some(failures) = failures {
        let failed = match response.extensions().get::<FailedAuth>() {
            Some(FailedAuth(n)) => *n,
            None => u32::from(response.status() == StatusCode::UNAUTHORIZED),
        };
        for _ in 0..failed {
            match failures.spend(ip) {
                Spent::Within => {}
                // The failure that used up the budget logs the lockout, once:
                // the next requests with a key are refused before they get
                // here, and a request racing this one finds it `Over`.
                Spent::Last => {
                    log_lockout(ip, failures, forwarding_ignored);
                    break;
                }
                // Past the budget the rest would change nothing.
                Spent::Over => break,
            }
        }
    }
    response
}

fn log_lockout(ip: IpAddr, failures: &RateLimiter, forwarding_ignored: bool) {
    let secs = failures.retry_after_secs(ip);
    if forwarding_ignored {
        tracing::warn!(
            client = %ip,
            locked_for_secs = secs,
            "client locked out after too many failed sign-ins \
             (rate_limit.max_failed_auth); requests with a key, a correct one \
             included, are refused until the window passes. This address sent \
             X-Forwarded-* headers that were ignored because trusted_proxies does \
             not list it: if it is a reverse proxy, every client behind it is \
             locked out too"
        );
    } else {
        tracing::warn!(
            client = %ip,
            locked_for_secs = secs,
            "client locked out after too many failed sign-ins \
             (rate_limit.max_failed_auth); requests with a key, a correct one \
             included, are refused until the window passes"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(n: u8) -> IpAddr {
        IpAddr::from([127, 0, 0, n])
    }

    #[test]
    fn blocks_after_limit_and_resets_after_window() {
        let limiter = RateLimiter::new(3, Duration::from_secs(60));
        let start = Instant::now();
        // First three from one IP pass, the fourth is blocked.
        assert!(limiter.check_at(ip(1), start));
        assert!(limiter.check_at(ip(1), start));
        assert!(limiter.check_at(ip(1), start));
        assert!(!limiter.check_at(ip(1), start));
        // A different IP has its own budget.
        assert!(limiter.check_at(ip(2), start));
        // After the window elapses, the first IP is allowed again.
        let later = start + Duration::from_secs(61);
        assert!(limiter.check_at(ip(1), later));
    }

    /// `T1-1`: the request that takes the last of the budget is the one that
    /// can say so. The next is refused before it is counted, so a lockout
    /// noticed only on `Over` was never noticed at all.
    #[test]
    fn the_request_that_spends_the_budget_is_told() {
        let limiter = RateLimiter::new(3, Duration::from_secs(60));
        let now = Instant::now();
        assert_eq!(limiter.spend_at(ip(1), now), Spent::Within);
        assert_eq!(limiter.spend_at(ip(1), now), Spent::Within);
        assert_eq!(limiter.spend_at(ip(1), now), Spent::Last);
        assert_eq!(limiter.spend_at(ip(1), now), Spent::Over);
        // A budget of one is spent by its first request.
        let one = RateLimiter::new(1, Duration::from_secs(60));
        assert_eq!(one.spend_at(ip(1), now), Spent::Last);
    }

    /// `Retry-After` is the time left in the window, rounded up, not the
    /// window's whole length.
    #[test]
    fn retry_after_is_the_time_left() {
        let limiter = RateLimiter::new(1, Duration::from_secs(60));
        let start = Instant::now();
        // An address never seen waits at most a window.
        assert_eq!(limiter.retry_after_at(ip(1), start), 60);
        limiter.spend_at(ip(1), start);
        assert_eq!(limiter.retry_after_at(ip(1), start), 60);
        let later = start + Duration::from_millis(45_500);
        assert_eq!(limiter.retry_after_at(ip(1), later), 15);
        // Never 0, which would say "now" while the window still runs.
        let end = start + Duration::from_secs(60);
        assert_eq!(limiter.retry_after_at(ip(1), end), 1);
    }

    #[test]
    fn max_zero_is_clamped_to_one() {
        let limiter = RateLimiter::new(0, Duration::from_secs(60));
        let now = Instant::now();
        assert!(limiter.check_at(ip(1), now));
        assert!(!limiter.check_at(ip(1), now));
    }

    fn trusting(specs: &[&str]) -> TrustedProxies {
        TrustedProxies::new(specs.iter().copied())
    }

    fn xff(values: &[&str]) -> HeaderMap {
        let mut h = HeaderMap::new();
        for v in values {
            h.append("x-forwarded-for", v.parse().unwrap());
        }
        h
    }

    fn addr(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn the_client_is_the_first_untrusted_hop_from_the_right() {
        let proxies = trusting(&["10.0.0.0/8"]);
        let peer = Some(addr("10.0.0.1"));
        // nginx appends the address it saw to whatever the client sent; the
        // client's own entry must not choose the bucket.
        let h = xff(&["6.6.6.6, 203.0.113.9"]);
        assert_eq!(client_ip(&h, peer, &proxies), Some(addr("203.0.113.9")));
        // Trusted hops in the chain are skipped.
        let h = xff(&["6.6.6.6, 203.0.113.9, 10.0.0.2"]);
        assert_eq!(client_ip(&h, peer, &proxies), Some(addr("203.0.113.9")));
        // Several header lines are one list.
        let h = xff(&["6.6.6.6", "203.0.113.9"]);
        assert_eq!(client_ip(&h, peer, &proxies), Some(addr("203.0.113.9")));
        // Garbage stops the walk at the last hop that parsed.
        let h = xff(&["203.0.113.9, junk, 10.0.0.2"]);
        assert_eq!(client_ip(&h, peer, &proxies), Some(addr("10.0.0.2")));
        // Ports and mapped addresses are normalised.
        let h = xff(&["[::ffff:198.51.100.7]:4711"]);
        assert_eq!(client_ip(&h, peer, &proxies), Some(addr("198.51.100.7")));
    }

    #[test]
    fn an_untrusted_peer_is_the_client_whatever_it_claims() {
        let proxies = trusting(&["10.0.0.0/8"]);
        let h = xff(&["203.0.113.9"]);
        assert_eq!(
            client_ip(&h, Some(addr("198.51.100.1")), &proxies),
            Some(addr("198.51.100.1"))
        );
        // No peer, no identity.
        assert_eq!(client_ip(&h, None, &proxies), None);
    }

    #[test]
    fn ipv6_clients_share_their_64() {
        let limiter = RateLimiter::new(2, Duration::from_secs(60));
        let now = Instant::now();
        assert!(limiter.check_at(addr("2001:db8:1:2::1"), now));
        assert!(limiter.check_at(addr("2001:db8:1:2:ffff::9"), now));
        assert!(!limiter.check_at(addr("2001:db8:1:2::abcd"), now));
        // The next /64 over is someone else.
        assert!(limiter.check_at(addr("2001:db8:1:3::1"), now));
        // A mapped IPv4 peer is that IPv4 client.
        assert!(limiter.check_at(addr("192.0.2.1"), now));
        assert!(limiter.check_at(addr("::ffff:192.0.2.1"), now));
        assert!(!limiter.check_at(addr("192.0.2.1"), now));
    }

    #[test]
    fn expired_buckets_are_swept() {
        let limiter = RateLimiter::new(5, Duration::from_secs(1));
        let mut now = Instant::now();
        // Touch many distinct IPs, each well past the window before the next.
        for n in 0..=200u32 {
            now += Duration::from_secs(2);
            let octets = n.to_be_bytes();
            limiter.check_at(IpAddr::from(octets), now);
        }
        let inner = limiter.inner.lock().unwrap();
        assert!(inner.buckets.len() <= inner.sweep_at);
    }
}
