//! Checks on a loaded configuration and on feed names and prefixes.

use crate::error::{Error, Result};

use super::{Config, FeedConfig, RetentionConfig};

impl Config {
    /// Reject combinations that parse but cannot mean what they say.
    ///
    /// Runs after both layers, so a TOML value and an environment value are
    /// held to the same rules.
    pub fn validate(&self) -> Result<()> {
        if self.rate_limit.enabled && self.rate_limit.window_secs == 0 {
            // A zero-length window resets on every request, so no client ever
            // reaches the limit: the throttle is on in name only.
            return Err(Error::Config(
                "rate_limit.window_secs must be at least 1 (set rate_limit.enabled = false \
                 to turn the limiter off)"
                    .into(),
            ));
        }
        if self.tls_enabled && self.tls_cert_path.is_some() != self.tls_key_path.is_some() {
            // Half a pair used to fall back to the self-signed certificate,
            // silently serving something other than what was configured.
            return Err(Error::Config(
                "tls_cert_path and tls_key_path must be set together".into(),
            ));
        }
        if self.monitoring.token.is_some() && self.monitoring.token().is_none() {
            // What a template writes for an empty variable: as for
            // `YANUGET_MONITORING_TOKEN`, a blank token would quietly serve
            // /metrics to anyone instead of requiring one.
            return Err(Error::Config(
                "monitoring.token is set but blank; give it a token, or remove it to \
                 serve /metrics and /health/status without one"
                    .into(),
            ));
        }
        self.check_blank_keys()?;
        if let Some(base) = &self.base_url {
            check_base_url(base)?;
        }
        if self.files.max_upload_space_percent > 100 {
            return Err(Error::Config(
                "files.max_upload_space_percent is a share of the free space: 1 to 100 \
                 (0 or 100 for no cap)"
                    .into(),
            ));
        }
        Ok(())
    }

    /// Refuse a key that is set but blank, in the file as in the environment
    /// (`SEC-31`). What a template writes for an empty value would otherwise
    /// read as no key at all: a read-gated feed served to anyone, or a feed
    /// without the admin area its operator set a key for.
    fn check_blank_keys(&self) -> Result<()> {
        let blank = |k: &Option<String>| k.as_deref().is_some_and(|k| k.trim().is_empty());
        let blank_in = |ks: &[String]| ks.iter().any(|k| k.trim().is_empty());
        let mut found: Vec<String> = Vec::new();
        if blank(&self.api_key) {
            found.push("api_key".into());
        }
        if blank_in(&self.api_keys) {
            found.push("api_keys".into());
        }
        if blank(&self.admin_api_key) {
            found.push("admin_api_key".into());
        }
        for f in &self.feeds {
            for (key, is_blank) in [
                ("api_key", blank(&f.api_key)),
                ("api_keys", blank_in(&f.api_keys)),
                ("read_api_key", blank(&f.read_api_key)),
                ("preview_api_key", blank(&f.preview_api_key)),
                ("admin_api_key", blank(&f.admin_api_key)),
            ] {
                if is_blank {
                    found.push(format!("feed {}: {key}", f.name));
                }
            }
        }
        match found.first() {
            None => Ok(()),
            Some(first) => Err(Error::Config(format!(
                "{first} is set but blank; give it a key, or remove the line{}",
                if found.len() > 1 {
                    format!(" (also blank: {})", found[1..].join(", "))
                } else {
                    String::new()
                }
            ))),
        }
    }
}

/// `base_url` is pasted in front of every URL handed to a client, so it has
/// to be an absolute `http(s)` URL that a path can follow: no query, no
/// fragment, no credentials. `nuget.example.com` used to be taken as it was
/// and advertised `nuget.example.com/v3/package/`, a relative URL no client
/// resolves.
fn check_base_url(base: &str) -> Result<()> {
    base_url(base).map(|_| ())
}

/// `base` checked as [`check_base_url`] does, and in the form clients are
/// given: trimmed, encoded (a space in the path is `%20`), host lower-cased,
/// without a trailing `/`. Only checking the trimmed value let
/// `" https://nuget.example.com/a b "` through to be handed out as it was.
pub(super) fn base_url(base: &str) -> Result<String> {
    let url = http_url("base_url", base, || format!("{base:?}"))?;
    let extra = if url.query().is_some() {
        Some("a query")
    } else if url.fragment().is_some() {
        Some("a fragment")
    } else if !url.username().is_empty() || url.password().is_some() {
        Some("credentials")
    } else {
        None
    };
    match extra {
        Some(what) => Err(Error::Config(format!(
            "base_url {} has {what}, and every URL clients are given is built by appending a \
             path to it; use only scheme, host, port and path",
            crate::mirror::redact_url(base)
        ))),
        None => Ok(url.as_str().trim_end_matches('/').to_string()),
    }
}

/// `value` parsed as an absolute `http` or `https` URL, or a configuration
/// error naming `key`. `shown` renders the value for the message, so a
/// setting that may carry credentials is not printed whole.
pub(super) fn http_url(key: &str, value: &str, shown: impl Fn() -> String) -> Result<reqwest::Url> {
    let value = value.trim();
    // `host:8080` parses, with `host` as its scheme; it is still a URL without
    // one as far as anyone writing it is concerned.
    let parsed = value
        .contains("://")
        .then(|| reqwest::Url::parse(value).ok())
        .flatten();
    let Some(url) = parsed else {
        return Err(Error::Config(format!(
            "{key} {} is not an absolute URL; write it with its scheme, such as \
             https://nuget.example.com",
            shown()
        )));
    };
    if !matches!(url.scheme(), "http" | "https") {
        return Err(Error::Config(format!(
            "{key} {} uses {}://; only http:// and https:// are supported",
            shown(),
            url.scheme()
        )));
    }
    if url.host_str().is_none_or(str::is_empty) {
        return Err(Error::Config(format!("{key} {} names no host", shown())));
    }
    Ok(url)
}

/// A feed's `reserved_id_prefixes`, checked: made of package-id characters
/// and starting with a letter, digit or `_`, so each can match real ids.
pub(super) fn reserved_prefixes(feed: &FeedConfig) -> Result<Vec<String>> {
    id_prefixes(
        &feed.reserved_id_prefixes,
        &feed.name,
        "reserved_id_prefixes",
    )
}

/// A feed's retention with its `exclude_id_prefixes` checked and trimmed.
///
/// `max_age_days = 0` is refused: it makes every version too old the moment
/// it arrives, which no one wants, while `0` means "off" for nearly every
/// other number in the configuration.
pub(super) fn checked_retention(
    retention: &RetentionConfig,
    feed: &str,
) -> Result<RetentionConfig> {
    if retention.max_age_days == Some(0) {
        return Err(Error::Config(format!(
            "feed {feed:?}: retention.max_age_days = 0 would delete every version that is not \
             pinned at the next cleanup; leave it unset to keep versions of any age"
        )));
    }
    Ok(RetentionConfig {
        exclude_id_prefixes: id_prefixes(
            &retention.exclude_id_prefixes,
            feed,
            "retention.exclude_id_prefixes",
        )?,
        ..retention.clone()
    })
}

/// Package-id prefixes, trimmed and checked: made of package-id characters
/// and starting with a letter, digit or `_`, so each can match real ids.
fn id_prefixes(raw: &[String], feed: &str, key: &str) -> Result<Vec<String>> {
    let mut prefixes = Vec::with_capacity(raw.len());
    for entry in raw {
        let prefix = entry.trim();
        let valid = prefix
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_')
            && prefix
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'));
        if !valid || prefix.len() > crate::validation::MAX_ID_LENGTH {
            return Err(Error::Config(format!(
                "feed {feed:?}: invalid {key} entry {entry:?}"
            )));
        }
        prefixes.push(prefix.to_string());
    }
    Ok(prefixes)
}

/// Route path segments a feed may not shadow. A feed is mounted at `/{name}`,
/// so a feed called `health` or `v3` would collide with (or mask) a real route.
/// `_assets` is where the gallery's font is served, at the root.
const RESERVED_FEED_NAMES: [&str; 13] = [
    "health", "admin", "docs", "packages", "stats", "settings", "v3", "api", "download", "metrics",
    "_assets", "tags", "files",
];

/// Validate a feed name: non-empty, made only of URL-path-safe characters (so it
/// can be a path segment and a storage/database key), not a relative-path token,
/// and not the name of an existing route.
pub(super) fn validate_feed_name(name: &str) -> Result<()> {
    if name.is_empty()
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        return Err(Error::Config(format!(
            "invalid feed name {name:?}: use only letters, digits, '-', '_' or '.'"
        )));
    }
    // `.` and `..` pass the character check but are path traversal tokens, and
    // the name becomes a URL prefix (`/..`).
    if name.chars().all(|c| c == '.') {
        return Err(Error::Config(format!(
            "invalid feed name {name:?}: a name of only dots is a relative path"
        )));
    }
    let lower = name.to_ascii_lowercase();
    if RESERVED_FEED_NAMES.contains(&lower.as_str()) {
        return Err(Error::Config(format!(
            "feed name {name:?} is reserved: it would shadow the /{lower} route"
        )));
    }
    Ok(())
}
