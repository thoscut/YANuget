//! `yanuget config check`: everything the server would refuse to start on, or
//! start with and then fail at, found before it starts — so a rollout (Puppet,
//! a CI job, a unit's `ExecStartPre=`) can stop on a bad configuration instead
//! of discovering it in a restart loop.
//!
//! It loads the configuration exactly as the server does (TOML, then the
//! environment, key files included), resolves the feeds, and then opens the
//! files the server would only open later: the TLS certificate and key, and
//! each mirror's CA bundle.

use std::path::{Path, PathBuf};

use crate::config::{Config, ResolvedFeed};

/// What the check found, most serious first when printed.
#[derive(Debug, Default)]
pub struct Report {
    /// The server would not start, or would start and fail.
    pub errors: Vec<String>,
    /// The server starts, but probably not as intended.
    pub warnings: Vec<String>,
    /// Worth knowing; nothing to fix.
    pub notes: Vec<String>,
    /// The configuration did not load, so the check stopped at its first
    /// error: there may be more behind it.
    pub stopped: bool,
}

impl Report {
    pub fn is_ok(&self) -> bool {
        self.errors.is_empty()
    }
}

/// Keys shorter than this are guessable online at the rate limiter's pace;
/// the server warns about them at startup, and the check reports them.
pub const MIN_KEY_CHARS: usize = 32;

/// Check the configuration at `path` (or the defaults), with the process
/// environment overlaid, as the server would load it.
pub fn check(path: Option<&str>) -> Report {
    let mut report = Report::default();
    let config = match Config::load(path) {
        Ok(c) => c,
        Err(e) => {
            report.errors.push(e.to_string());
            report.stopped = true;
            return report;
        }
    };
    check_loaded(&config, &mut report);
    for name in config.unknown_env() {
        report.warnings.push(format!(
            "environment variable {name} is not a setting and is ignored"
        ));
    }
    report
}

/// "feed dev", "feeds dev, stable" (`P3-12`).
fn feed_list(names: &[&str]) -> String {
    match names {
        [one] => format!("feed {one}"),
        _ => format!("feeds {}", names.join(", ")),
    }
}

/// The checks after loading, on an already loaded configuration.
pub fn check_loaded(config: &Config, report: &mut Report) {
    let feeds = match config.resolved_feeds() {
        Ok(f) => f,
        Err(e) => {
            report.errors.push(e.to_string());
            report.stopped = true;
            return;
        }
    };
    report.warnings.extend(startup_warnings(config, &feeds));
    for feed in &feeds {
        check_feed(feed, report);
        if config.files.enabled {
            check_file_types(feed, report);
        }
    }
    check_tls(config, report);
    // What the router reads: a blank token is no token (and `validate`
    // refuses it when the configuration is loaded).
    match config.monitoring.token() {
        None if config.monitoring.enabled => report.warnings.push(
            "monitoring is enabled without a token: anyone who can reach the server \
             reads /metrics and /health/status (feed names, mirror upstreams)"
                .into(),
        ),
        Some(token) if token.chars().count() < MIN_KEY_CHARS => report.warnings.push(format!(
            "monitoring.token is shorter than {MIN_KEY_CHARS} characters"
        )),
        _ => {}
    }

    if config.data_dir.exists() && !config.data_dir.is_dir() {
        report.errors.push(format!(
            "data_dir {} exists but is not a directory",
            config.data_dir.display()
        ));
    } else if !config.data_dir.exists() {
        report.notes.push(format!(
            "data_dir {} does not exist yet; the server creates it",
            config.data_dir.display()
        ));
    }
    check_relative_paths(config, report);
}

/// Warn about a data path that depends on the directory a command runs in.
/// The service finds it from its working directory, but `yanuget backup`,
/// `restore` and `feeds` run by hand look in theirs, and `restore` refuses
/// one outright.
fn check_relative_paths(config: &Config, report: &mut Report) {
    let relative = |path: &Path| !path.is_absolute();
    let mut paths: Vec<(&str, PathBuf)> = Vec::new();
    if relative(&config.data_dir) {
        paths.push(("data_dir", config.data_dir.clone()));
    }
    // Set apart from `data_dir`; derived from it, it is covered above.
    if let Some(p) = config.storage_path.as_ref().filter(|p| relative(p)) {
        paths.push(("storage_path", p.clone()));
    }
    if let Some(p) = config
        .database_path
        .as_ref()
        .map(PathBuf::from)
        .filter(|p| relative(p))
    {
        paths.push(("database_path", p));
    }
    for (key, path) in paths {
        report.warnings.push(format!(
            "{key} {} is relative: the server and every command (`yanuget backup`, \
             `restore`, `feeds`) resolve it against the directory they run in, and \
             `restore` refuses it; set an absolute path",
            path.display()
        ));
    }
}

/// Report the feeds the database holds versions for that the configuration
/// does not have (see [`crate::feed_data`]). The database is only read, and
/// when it cannot be, that is a note: the configuration may well be checked
/// on a machine without the data.
pub async fn check_stored_feeds(config: &Config, report: &mut Report) {
    let Ok(feeds) = config.resolved_feeds() else {
        // Already an error of `check_loaded`.
        return;
    };
    let path = config.database_path();
    if !std::path::Path::new(&path).exists() {
        report.notes.push(format!(
            "no database at {path} yet, so stored feeds were not compared with the configured ones"
        ));
        return;
    }
    let stored = match crate::database::SqliteDatabase::open_read_only(&path).await {
        Ok(db) => {
            use crate::database::PackageDatabase;
            db.stored_feeds().await
        }
        Err(e) => Err(e),
    };
    match stored {
        Ok(stored) => {
            for feed in crate::feed_data::unconfigured(&stored, &feeds) {
                report.warnings.push(crate::feed_data::warning(feed));
            }
        }
        Err(e) => report.notes.push(format!(
            "could not read the database at {path}, so stored feeds were not compared with \
             the configured ones: {e}"
        )),
    }
}

/// A file type no file name can have is a typo, and an empty list refuses
/// every file: both are legal, and both are worth a warning.
fn check_file_types(feed: &ResolvedFeed, report: &mut Report) {
    let name = &feed.name;
    if feed.allowed_extensions.is_empty() {
        report.warnings.push(format!(
            "feed {name}: no file types are allowed, so it refuses every attached file"
        ));
    }
    for ext in &feed.allowed_extensions {
        let bare = ext.trim_start_matches('.');
        if bare.is_empty()
            || !bare
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        {
            report.warnings.push(format!(
                "feed {name}: file type {ext:?} can never match a file name \
                 (letters, digits, '_' and '-' only, without the dot)"
            ));
        }
    }
}

/// The warnings about keys and retention that both `config check` and the
/// server's startup give, from one list so that neither forgets one the
/// other has, and neither words one differently.
///
/// A warning that comes out the same for several feeds is given once, naming
/// them all: ten feeds sharing the global `[retention]` gave ten lines that
/// differed in the name alone, and a new line among them went unread.
pub fn startup_warnings(config: &Config, feeds: &[ResolvedFeed]) -> Vec<String> {
    let mut warnings = short_key_warnings(config, feeds);
    // In the order first given, with the feeds each applies to.
    let mut grouped: Vec<(FeedWarning, Vec<&str>)> = Vec::new();
    for feed in feeds {
        let mut found = open_feed_warnings(feed);
        found.extend(shared_key_warnings(feed));
        found.extend(retention_warnings(config, feed));
        for warning in found {
            match grouped.iter_mut().find(|(w, _)| *w == warning) {
                Some((_, names)) => names.push(&feed.name),
                None => grouped.push((warning, vec![feed.name.as_str()])),
            }
        }
    }
    for (warning, names) in grouped {
        warnings.push(match warning.global {
            Some(setting) => format!(
                "{setting} (global, used by {}): {}",
                feed_list(&names),
                warning.text
            ),
            None if names.len() == 1 => format!("feed {}: {}", names[0], warning.text),
            None => format!("feeds {}: {}", names.join(", "), warning.text),
        });
    }
    warnings
}

/// A warning about one feed, before the feed is named.
#[derive(Debug, PartialEq, Eq)]
struct FeedWarning {
    /// The global setting it comes from, when the feed has none of its own
    /// and `[[feeds]]` lists the feeds that share it; it is named instead of
    /// the feeds' own settings, which do not exist.
    global: Option<&'static str>,
    text: String,
}

impl FeedWarning {
    fn own(text: impl Into<String>) -> Self {
        FeedWarning {
            global: None,
            text: text.into(),
        }
    }
}

/// What a feed without a push key means, in the same words wherever it is
/// said: this warning, the startup banner and the first-run page (`D3-10`).
pub const OPEN_FEED: &str = "push and delete are open to anyone who can reach the server";

/// A feed anyone may push to and delete from.
fn open_feed_warnings(feed: &ResolvedFeed) -> Vec<FeedWarning> {
    if feed.api_keys.is_empty() {
        vec![FeedWarning::own(format!("no push key, so {OPEN_FEED}"))]
    } else {
        Vec::new()
    }
}

/// Where a feed's push and admin keys come from: its own settings, or the
/// global ones it falls back to.
struct KeyOrigin {
    push_global: bool,
    admin_global: bool,
}

fn key_origin(config: &Config, feed: &ResolvedFeed) -> KeyOrigin {
    let blank = |k: &Option<String>| k.as_deref().is_none_or(|k| k.trim().is_empty());
    match config.feeds.iter().find(|f| f.name == feed.name) {
        Some(own) => KeyOrigin {
            push_global: blank(&own.api_key) && own.api_keys.iter().all(|k| k.trim().is_empty()),
            admin_global: own.admin_api_key.is_none(),
        },
        // The implicit feed has nothing but the global settings.
        None => KeyOrigin {
            push_global: true,
            admin_global: true,
        },
    }
}

/// Keys shorter than [`MIN_KEY_CHARS`], named by role but never shown. A
/// global key several feeds fall back to is reported once, under its own
/// setting: "feed dev: an admin key" sent people looking for an
/// `admin_api_key` under `[[feeds]]` that was never there.
fn short_key_warnings(config: &Config, feeds: &[ResolvedFeed]) -> Vec<String> {
    let short = |k: &str| k.chars().count() < MIN_KEY_CHARS;
    let mut warnings = Vec::new();
    let (mut global_push, mut global_admin) = (Vec::new(), Vec::new());
    for feed in feeds {
        let origin = key_origin(config, feed);
        let push_short = feed.api_keys.iter().any(|k| short(k));
        let admin_short = feed.admin_api_key.as_deref().is_some_and(short);
        let mut own = Vec::new();
        if push_short {
            if origin.push_global {
                global_push.push(feed.name.as_str());
            } else {
                own.push("a push key");
            }
        }
        if feed.read_api_key.as_deref().is_some_and(short) {
            own.push("the read key");
        }
        if feed.preview_api_key.as_deref().is_some_and(short) {
            own.push("the preview key");
        }
        if admin_short {
            if origin.admin_global {
                global_admin.push(feed.name.as_str());
            } else {
                own.push("the admin key");
            }
        }
        for role in own {
            warnings.push(format!(
                "feed {}: {role} is shorter than {MIN_KEY_CHARS} characters; use a long random one",
                feed.name
            ));
        }
    }
    let push_setting = match (config.api_key.is_some(), config.api_keys.is_empty()) {
        (true, true) => "api_key",
        (false, _) => "api_keys",
        (true, false) => "api_key/api_keys",
    };
    // Without `[[feeds]]` there is only the one feed, and nothing to list.
    let used_by = |names: &[&str]| {
        if config.feeds.is_empty() {
            String::new()
        } else {
            format!(" (global, used by {})", feed_list(names))
        }
    };
    if !global_push.is_empty() {
        warnings.insert(
            0,
            format!(
                "a push key in {push_setting}{} is shorter than {MIN_KEY_CHARS} characters; \
                 use a long random one",
                used_by(&global_push)
            ),
        );
    }
    if !global_admin.is_empty() {
        warnings.insert(
            usize::from(!global_push.is_empty()),
            format!(
                "admin_api_key{} is shorter than {MIN_KEY_CHARS} characters; use a long random one",
                used_by(&global_admin)
            ),
        );
    }
    warnings
}

/// One key in two roles: whoever holds it for the lesser role has the
/// greater one too. Named by role, never shown.
fn shared_key_warnings(feed: &ResolvedFeed) -> Vec<FeedWarning> {
    let mut warnings = Vec::new();
    let read = feed.read_api_key.as_deref();
    let preview = feed.preview_api_key.as_deref();
    let is_push = |key: &str| feed.api_keys.iter().any(|k| k == key);
    if let Some(admin) = feed.admin_api_key.as_deref() {
        if is_push(admin) {
            let consequence = if feed.requires_approval {
                "whoever can push can approve their own versions, and requires_approval \
                 checks nothing"
            } else {
                "whoever can push also has the admin area (delete for good, approve, promote)"
            };
            warnings.push(FeedWarning::own(format!(
                "the admin key is also a push key, so {consequence}; give the admin key its \
                 own value"
            )));
        }
        if read == Some(admin) {
            warnings.push(FeedWarning::own(
                "the admin key is also the read key, so everyone who can download has the \
                 admin area; give the admin key its own value",
            ));
        }
        if preview == Some(admin) {
            warnings.push(FeedWarning::own(
                "the admin key is also the preview key, so everyone who may preview pending \
                 versions has the admin area; give the admin key its own value",
            ));
        }
    }
    if let Some(read) = read {
        if is_push(read) {
            warnings.push(FeedWarning::own(
                "the read key is also a push key, so everyone who can download can push; \
                 give the read key its own value",
            ));
        }
        if preview == Some(read) {
            warnings.push(FeedWarning::own(
                "the read key is also the preview key, so everyone who can download sees \
                 pending versions; give the preview key its own value",
            ));
        }
    }
    if let Some(preview) = preview {
        if is_push(preview) {
            warnings.push(FeedWarning::own(
                "the preview key is also a push key, so everyone who may preview pending \
                 versions can push; give the preview key its own value",
            ));
        }
    }
    warnings
}

/// Retention set to do what it probably was not meant to: a `keep_latest_*`
/// of `0` is legal, and keeps only the floor retention never goes below,
/// while everywhere else in the configuration `0` means "off"; and an
/// enabled policy without a limit deletes nothing. (`max_age_days = 0` is
/// refused outright when the feeds are resolved.)
fn retention_warnings(config: &Config, feed: &ResolvedFeed) -> Vec<FeedWarning> {
    let r = &feed.retention;
    // Shared with other feeds only where `[[feeds]]` lists them; the
    // implicit feed's settings are the global ones by definition.
    let global = config
        .feeds
        .iter()
        .find(|f| f.name == feed.name)
        .is_some_and(|f| f.retention.is_none())
        .then_some("[retention]");
    let key = |name: &str| match global {
        Some(_) => name.to_string(),
        None => format!("retention.{name}"),
    };
    let mut texts = Vec::new();
    if r.keep_latest_stable == Some(0) {
        texts.push(format!(
            "{} = 0 keeps only the newest stable version of each package, the floor \
             retention never goes below, and deletes every older one; 0 is not \
             \"no limit\", leave it unset for that",
            key("keep_latest_stable")
        ));
    }
    if r.keep_latest_prerelease == Some(0) {
        texts.push(format!(
            "{} = 0 deletes every pre-release of a package that has a stable version, \
             and all but the newest of one that has none; 0 is not \"no limit\", leave it \
             unset for that",
            key("keep_latest_prerelease")
        ));
    }
    if r.enabled && !r.has_limits() {
        texts.push(format!(
            "{} = true, but it sets no limit (keep_latest_stable, keep_latest_prerelease, \
             max_age_days), so it deletes nothing",
            key("enabled")
        ));
    }
    texts
        .into_iter()
        .map(|text| FeedWarning { global, text })
        .collect()
}

/// What the startup log notes for a feed that prunes on push, and
/// `config check` with it (`P3-1`): previewing the rules with
/// `interval_hours = 0` still deletes on every push.
pub fn prune_on_push_note(feed: &ResolvedFeed) -> Option<String> {
    (feed.retention.enabled && feed.retention.prune_on_push && feed.retention.has_limits()).then(
        || {
            format!(
                "prune_on_push: each push removes the older versions of its package right \
                 away; {}/admin/retention previews the rules, so set prune_on_push = false \
                 while previewing",
                feed.prefix
            )
        },
    )
}

fn check_feed(feed: &ResolvedFeed, report: &mut Report) {
    let name = &feed.name;
    if let Some(note) = prune_on_push_note(feed) {
        report.notes.push(format!("feed {name}: {note}"));
    }
    // A preview key in another role is among the startup warnings.
    if feed.preview_api_key.is_some() && !feed.requires_approval {
        report.notes.push(format!(
            "feed {name}: a preview key without requires_approval only matters for \
             versions promoted in while pending"
        ));
    }
    if feed.allow_overwrite == crate::config::OverwriteMode::PendingOnly && !feed.requires_approval
    {
        report.warnings.push(format!(
            "feed {name}: allow_overwrite = \"pending-only\" without requires_approval; \
             only versions promoted in while pending elsewhere can be replaced"
        ));
    }
    if feed.admin_api_key.is_none() {
        report.notes.push(format!(
            "feed {name}: no admin key, so it has no /admin area"
        ));
    }
    if feed.mirror.enabled {
        if feed.mirror.proxy.is_some() && !feed.mirror.allow_private_upstream {
            report.warnings.push(format!(
                "feed {name}: the mirror goes through a proxy, which resolves the upstream's \
                 host names itself; the server resolves each one too and refuses private \
                 addresses, but a DNS answer that changes in between gets past that, so \
                 have the proxy refuse private destinations as well"
            ));
        }
        if let Some(ca) = &feed.mirror.ca_cert_path {
            match std::fs::read(ca) {
                Err(e) => report.errors.push(format!(
                    "feed {name}: mirror ca_cert_path {}: {e}",
                    ca.display()
                )),
                Ok(pem) => match reqwest::Certificate::from_pem_bundle(&pem) {
                    Ok(certs) if !certs.is_empty() => {}
                    Ok(_) => report.errors.push(format!(
                        "feed {name}: mirror ca_cert_path {} holds no certificate",
                        ca.display()
                    )),
                    Err(e) => report.errors.push(format!(
                        "feed {name}: mirror ca_cert_path {}: {e}",
                        ca.display()
                    )),
                },
            }
        }
    }
}

fn check_tls(config: &Config, report: &mut Report) {
    if !config.tls_enabled {
        report
            .notes
            .push("TLS is off: the server speaks plain HTTP".to_string());
        return;
    }
    let Some((cert, key)) = config.tls_pair() else {
        report.notes.push(format!(
            "no tls_cert_path/tls_key_path: the server uses a self-signed certificate under {}",
            config.data_dir.join("tls").display()
        ));
        return;
    };
    match crate::tls::check_pair(&cert, &key, &certificate_hosts(config)) {
        Err(e) => report.errors.push(e),
        Ok(pair) => {
            for host in pair.uncovered {
                report.warnings.push(format!(
                    "the TLS certificate does not name {host}; clients that reach the server \
                     by that name will refuse it (add it as a subject alternative name)"
                ));
            }
        }
    }
}

/// The names clients are configured to use: the base URL's host and every
/// allowed host. A wildcard entry names nothing to check.
fn certificate_hosts(config: &Config) -> Vec<String> {
    let mut hosts: Vec<String> = Vec::new();
    if let Some(host) = config.base_url.as_deref().and_then(crate::tls::host_of) {
        hosts.push(host);
    }
    for h in &config.allowed_hosts {
        let h = h.trim();
        // `host:port` → `host`; a bracketed IPv6 literal keeps its colons.
        let host = match h.strip_prefix('[') {
            Some(rest) => rest.split(']').next().unwrap_or(""),
            None if h.matches(':').count() == 1 => h.split(':').next().unwrap_or(""),
            None => h,
        };
        if !host.is_empty() && host != "*" && !host.starts_with("*.") {
            hosts.push(host.to_ascii_lowercase());
        }
    }
    hosts.sort();
    hosts.dedup();
    hosts
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::FeedConfig;

    fn checked(config: Config) -> Report {
        let mut report = Report::default();
        check_loaded(&config, &mut report);
        report
    }

    /// `P3-1`: what the startup log notes about pruning on push, the check
    /// notes too, for the feeds that do.
    #[test]
    fn prune_on_push_is_noted_as_the_startup_log_does() {
        let config = Config {
            tls_enabled: false,
            retention: crate::config::RetentionConfig {
                enabled: true,
                prune_on_push: true,
                keep_latest_stable: Some(3),
                ..Default::default()
            },
            feeds: vec![
                FeedConfig {
                    name: "dev".into(),
                    ..Default::default()
                },
                FeedConfig {
                    name: "kept".into(),
                    retention: Some(crate::config::RetentionConfig::default()),
                    ..Default::default()
                },
            ],
            ..Config::default()
        };
        let report = checked(config);
        let noted: Vec<&String> = report
            .notes
            .iter()
            .filter(|n| n.contains("prune_on_push"))
            .collect();
        assert_eq!(noted.len(), 1, "{report:?}");
        assert!(
            noted[0].starts_with(
                "feed dev: prune_on_push: each push removes the older versions of its package"
            ),
            "{report:?}"
        );
        assert!(noted[0].contains("/dev/admin/retention"), "{report:?}");
    }

    #[test]
    fn pending_only_without_a_gate_is_warned_about() {
        use crate::config::OverwriteMode;
        let feed = |name: &str, gated: bool| FeedConfig {
            name: name.into(),
            allow_overwrite: Some(OverwriteMode::PendingOnly),
            requires_approval: gated,
            ..Default::default()
        };
        let config = Config {
            tls_enabled: false,
            feeds: vec![feed("intake", true), feed("open", false)],
            ..Config::default()
        };
        let report = checked(config);
        assert!(report.is_ok(), "{report:?}");
        let pending = |f: &str| {
            report
                .warnings
                .iter()
                .any(|w| w.starts_with(&format!("feed {f}: ")) && w.contains("pending-only"))
        };
        assert!(!pending("intake"), "{report:?}");
        assert!(pending("open"), "{report:?}");
    }

    #[test]
    fn a_feeds_own_file_types_are_checked() {
        let feed = |name: &str, exts: &[&str]| FeedConfig {
            name: name.into(),
            files: crate::config::FeedFilesConfig {
                allowed_extensions: Some(exts.iter().map(|e| e.to_string()).collect()),
            },
            ..Default::default()
        };
        let config = Config {
            tls_enabled: false,
            feeds: vec![
                feed("choco", &["exe", ".msi"]),
                feed("typo", &["exe msi", "."]),
                feed("none", &[]),
            ],
            ..Config::default()
        };
        let report = checked(config);
        assert!(report.is_ok(), "{report:?}");
        let about = |feed: &str| {
            report
                .warnings
                .iter()
                .filter(|w| w.starts_with(&format!("feed {feed}: ")) && w.contains("file"))
                .count()
        };
        assert_eq!(about("choco"), 0, "{report:?}");
        assert_eq!(about("typo"), 2, "{report:?}");
        assert_eq!(about("none"), 1, "{report:?}");
    }

    #[test]
    fn open_feeds_and_short_keys_are_warned_about() {
        let config = Config {
            tls_enabled: false,
            api_key: Some("short".into()),
            feeds: vec![
                FeedConfig {
                    name: "stage".into(),
                    ..Default::default()
                },
                FeedConfig {
                    name: "production".into(),
                    api_key: Some("p".repeat(32)),
                    ..Default::default()
                },
            ],
            ..Config::default()
        };
        let report = checked(config);
        assert!(report.is_ok(), "{report:?}");
        assert!(
            report
                .warnings
                .iter()
                .any(|w| w
                    .starts_with("a push key in api_key (global, used by feed stage) is shorter")),
            "{report:?}"
        );
        assert!(!report.warnings.iter().any(|w| w.contains("production")));
    }

    #[test]
    fn a_global_key_is_reported_once_under_its_own_setting() {
        let feed = |name: &str| FeedConfig {
            name: name.into(),
            ..Default::default()
        };
        let config = Config {
            tls_enabled: false,
            api_key: Some("short-push".into()),
            admin_api_key: Some("short-admin".into()),
            feeds: vec![
                feed("dev"),
                feed("stable"),
                FeedConfig {
                    admin_api_key: Some("own-short".into()),
                    ..feed("prod")
                },
            ],
            ..Config::default()
        };
        let report = checked(config);
        let short: Vec<&String> = report
            .warnings
            .iter()
            .filter(|w| w.contains("shorter than"))
            .collect();
        assert_eq!(short.len(), 3, "{short:?}");
        assert!(short[0].starts_with(
            "a push key in api_key (global, used by feeds dev, stable, prod) is shorter"
        ));
        assert!(
            short[1].starts_with("admin_api_key (global, used by feeds dev, stable) is shorter")
        );
        assert!(short[2].starts_with("feed prod: the admin key is shorter"));
        // No key is ever shown.
        assert!(!report.warnings.iter().any(|w| w.contains("short-")));

        // Without `[[feeds]]` there is nothing to list.
        let single = checked(Config {
            tls_enabled: false,
            admin_api_key: Some("short-admin".into()),
            ..Config::default()
        });
        assert!(single
            .warnings
            .iter()
            .any(|w| w.starts_with("admin_api_key is shorter")));
    }

    #[test]
    fn one_key_in_two_roles_is_warned_about() {
        let key = "k".repeat(40);
        let gated = FeedConfig {
            name: "stable".into(),
            requires_approval: true,
            api_key: Some(key.clone()),
            admin_api_key: Some(key.clone()),
            read_api_key: Some(key.clone()),
            ..Default::default()
        };
        let separate = FeedConfig {
            name: "dev".into(),
            api_key: Some("p".repeat(40)),
            admin_api_key: Some("a".repeat(40)),
            read_api_key: Some("r".repeat(40)),
            ..Default::default()
        };
        let report = checked(Config {
            tls_enabled: false,
            feeds: vec![gated, separate],
            ..Config::default()
        });
        assert!(report.is_ok(), "{report:?}");
        let about = |text: &str| {
            report
                .warnings
                .iter()
                .any(|w| w.starts_with("feed stable: ") && w.contains(text))
        };
        assert!(about("admin key is also a push key"), "{report:?}");
        assert!(about("requires_approval checks nothing"), "{report:?}");
        assert!(about("admin key is also the read key"), "{report:?}");
        assert!(about("read key is also a push key"), "{report:?}");
        assert!(!report.warnings.iter().any(|w| w.contains("feed dev")));
        assert!(!report.warnings.iter().any(|w| w.contains(&key)));
    }

    /// `T2-6`: the preview key is checked with the others, at startup too,
    /// and each pairing says what it gives away.
    #[test]
    fn a_preview_key_in_another_role_says_what_that_gives_away() {
        let with_preview = |name: &str, other: &str| {
            let mut feed = FeedConfig {
                name: name.into(),
                requires_approval: true,
                api_key: Some("p".repeat(40)),
                admin_api_key: Some("a".repeat(40)),
                read_api_key: Some("r".repeat(40)),
                ..Default::default()
            };
            feed.preview_api_key = Some(other.repeat(40));
            feed
        };
        let config = Config {
            tls_enabled: false,
            feeds: vec![
                with_preview("f-admin", "a"),
                with_preview("f-push", "p"),
                with_preview("f-read", "r"),
                with_preview("f-own", "v"),
            ],
            ..Config::default()
        };
        let feeds = config.resolved_feeds().unwrap();
        let warnings = startup_warnings(&config, &feeds);
        let about = |feed: &str| -> Vec<&String> {
            warnings
                .iter()
                .filter(|w| w.starts_with(&format!("feed {feed}: ")))
                .collect()
        };
        assert_eq!(about("f-admin").len(), 1, "{warnings:?}");
        assert!(
            about("f-admin")[0]
                .contains("everyone who may preview pending versions has the admin area"),
            "{warnings:?}"
        );
        assert!(about("f-push")[0].contains("can push"), "{warnings:?}");
        assert!(
            about("f-read")[0].contains("everyone who can download sees pending versions"),
            "{warnings:?}"
        );
        assert!(about("f-own").is_empty(), "{warnings:?}");
        // `config check` gives the same lines, and only once.
        let report = checked(config);
        let preview: Vec<&String> = report
            .warnings
            .iter()
            .filter(|w| w.contains("preview key"))
            .collect();
        assert_eq!(preview.len(), 3, "{report:?}");
    }

    /// `P2-2`: a warning several feeds share is given once, naming them, and
    /// the one from a global setting names that setting.
    #[test]
    fn a_warning_shared_by_feeds_is_given_once() {
        let feed = |name: &str| FeedConfig {
            name: name.into(),
            ..Default::default()
        };
        let key = "k".repeat(40);
        let config = Config {
            tls_enabled: false,
            api_key: Some(key.clone()),
            admin_api_key: Some(key),
            retention: crate::config::RetentionConfig {
                enabled: true,
                keep_latest_stable: Some(0),
                ..Default::default()
            },
            feeds: vec![
                feed("dev"),
                feed("test"),
                FeedConfig {
                    retention: Some(crate::config::RetentionConfig {
                        enabled: true,
                        keep_latest_stable: Some(0),
                        ..Default::default()
                    }),
                    ..feed("stable")
                },
            ],
            ..Config::default()
        };
        let feeds = config.resolved_feeds().unwrap();
        let warnings = startup_warnings(&config, &feeds);
        assert_eq!(warnings.len(), 3, "{warnings:?}");
        assert!(
            warnings[0].starts_with("feeds dev, test, stable: the admin key is also a push key"),
            "{warnings:?}"
        );
        assert!(
            warnings[1].starts_with(
                "[retention] (global, used by feeds dev, test): keep_latest_stable = 0 keeps only"
            ),
            "{warnings:?}"
        );
        assert!(
            warnings[2].starts_with("feed stable: retention.keep_latest_stable = 0 keeps only"),
            "{warnings:?}"
        );
    }

    /// `P2-11`: retention switched on without a limit does nothing, and
    /// says so.
    #[test]
    fn retention_without_a_limit_is_warned_about() {
        let report = checked(Config {
            tls_enabled: false,
            api_key: Some("k".repeat(40)),
            retention: crate::config::RetentionConfig {
                enabled: true,
                ..Default::default()
            },
            ..Config::default()
        });
        assert!(
            report.warnings.iter().any(|w| w
                == "feed default: retention.enabled = true, but it sets no limit \
                    (keep_latest_stable, keep_latest_prerelease, max_age_days), so it \
                    deletes nothing"),
            "{report:?}"
        );
        // Off, or with a limit, it says nothing.
        let quiet = checked(Config {
            tls_enabled: false,
            api_key: Some("k".repeat(40)),
            retention: crate::config::RetentionConfig {
                enabled: true,
                max_age_days: Some(30),
                ..Default::default()
            },
            ..Config::default()
        });
        assert!(
            !quiet.warnings.iter().any(|w| w.contains("retention")),
            "{quiet:?}"
        );
    }

    #[test]
    fn a_retention_limit_of_zero_is_warned_about_or_refused() {
        let retention = |keep: Option<usize>, age: Option<u64>| crate::config::RetentionConfig {
            enabled: true,
            keep_latest_prerelease: keep,
            max_age_days: age,
            ..Default::default()
        };
        let report = checked(Config {
            tls_enabled: false,
            retention: retention(Some(0), None),
            ..Config::default()
        });
        assert!(report.is_ok(), "{report:?}");
        assert!(
            report.warnings.iter().any(|w| w.contains(
                "retention.keep_latest_prerelease = 0 deletes every pre-release of a package \
                 that has a stable version"
            )),
            "{report:?}"
        );
        assert!(!report
            .warnings
            .iter()
            .any(|w| w.contains("keep_latest_stable")));

        let report = checked(Config {
            tls_enabled: false,
            retention: retention(None, Some(0)),
            ..Config::default()
        });
        assert!(
            report
                .errors
                .iter()
                .any(|e| e.contains("retention.max_age_days = 0")),
            "{report:?}"
        );
    }

    #[test]
    fn monitoring_without_a_token_is_warned_about() {
        let mut config = Config {
            tls_enabled: false,
            ..Config::default()
        };
        config.monitoring.enabled = true;
        let open = |r: &Report| r.warnings.iter().any(|w| w.contains("monitoring"));
        assert!(open(&checked(config.clone())));
        // A blank token, as a template with an empty variable writes it, is
        // no token: the router serves the endpoints to anyone.
        config.monitoring.token = Some("  ".into());
        assert!(open(&checked(config.clone())));
        config.monitoring.token = Some("short".into());
        let report = checked(config.clone());
        assert!(
            report
                .warnings
                .iter()
                .any(|w| w.contains("monitoring.token is shorter")),
            "{report:?}"
        );
        config.monitoring.token = Some("t".repeat(32));
        assert!(!open(&checked(config)));
    }

    #[test]
    fn relative_data_paths_are_warned_about() {
        let about = |r: &Report, key: &str| {
            r.warnings
                .iter()
                .filter(|w| w.starts_with(&format!("{key} ")) && w.contains("is relative"))
                .count()
        };
        let mut config = Config {
            tls_enabled: false,
            data_dir: PathBuf::from("./data"),
            ..Config::default()
        };
        let report = checked(config.clone());
        assert!(report.is_ok(), "{report:?}");
        assert_eq!(about(&report, "data_dir"), 1, "{report:?}");
        assert_eq!(about(&report, "storage_path"), 0, "{report:?}");

        let dir = tempfile::tempdir().unwrap();
        config.data_dir = dir.path().to_path_buf();
        config.storage_path = Some(PathBuf::from("packages"));
        config.database_path = Some("db/yanuget.db".into());
        let report = checked(config.clone());
        assert_eq!(about(&report, "data_dir"), 0, "{report:?}");
        assert_eq!(about(&report, "storage_path"), 1, "{report:?}");
        assert_eq!(about(&report, "database_path"), 1, "{report:?}");

        config.storage_path = Some(dir.path().join("packages"));
        config.database_path = Some(dir.path().join("yanuget.db").display().to_string());
        let report = checked(config);
        assert!(
            !report.warnings.iter().any(|w| w.contains("is relative")),
            "{report:?}"
        );
    }

    #[test]
    fn an_unknown_promotion_target_is_an_error() {
        let config = Config {
            feeds: vec![FeedConfig {
                name: "stage".into(),
                promotes_to: Some("prod".into()),
                ..Default::default()
            }],
            ..Config::default()
        };
        let report = checked(config);
        assert!(!report.is_ok());
        assert!(report.errors[0].contains("unknown feed"), "{report:?}");
    }

    #[test]
    fn a_missing_certificate_and_a_missing_mirror_ca_are_errors() {
        let dir = tempfile::tempdir().unwrap();
        let config = Config {
            data_dir: dir.path().to_path_buf(),
            tls_cert_path: Some(dir.path().join("cert.pem")),
            tls_key_path: Some(dir.path().join("key.pem")),
            feeds: vec![FeedConfig {
                name: "production".into(),
                mirror: crate::config::MirrorConfig {
                    enabled: true,
                    upstream: "https://upstream.example.com/v3/index.json".into(),
                    ca_cert_path: Some(dir.path().join("ca.pem")),
                    ..Default::default()
                },
                ..Default::default()
            }],
            ..Config::default()
        };
        let report = checked(config);
        assert_eq!(report.errors.len(), 2, "{report:?}");
        assert!(report
            .errors
            .iter()
            .any(|e| e.contains("mirror ca_cert_path")));
        assert!(report.errors.iter().any(|e| e.contains("TLS certificate")));
    }

    #[test]
    fn a_mirror_behind_a_proxy_is_warned_about() {
        let feed = |name: &str, allow_private_upstream: bool| FeedConfig {
            name: name.into(),
            mirror: crate::config::MirrorConfig {
                enabled: true,
                upstream: "https://upstream.example.com/v3/index.json".into(),
                proxy: Some("http://proxy.internal:3128".into()),
                allow_private_upstream,
                ..Default::default()
            },
            ..Default::default()
        };
        let config = Config {
            tls_enabled: false,
            feeds: vec![feed("guarded", false), feed("private", true)],
            ..Config::default()
        };
        let report = checked(config);
        let proxied = |f: &str| {
            report
                .warnings
                .iter()
                .any(|w| w.starts_with(&format!("feed {f}: ")) && w.contains("proxy"))
        };
        assert!(proxied("guarded"), "{report:?}");
        assert!(!proxied("private"), "{report:?}");
    }

    #[test]
    fn the_hosts_clients_use_are_the_ones_checked() {
        let config = Config {
            base_url: Some("https://nuget.example.com/".into()),
            allowed_hosts: vec![
                "NUGET".into(),
                "nuget.example.com:443".into(),
                "10.0.0.5".into(),
                "[::1]:5000".into(),
                "*".into(),
            ],
            ..Config::default()
        };
        assert_eq!(
            certificate_hosts(&config),
            vec!["10.0.0.5", "::1", "nuget", "nuget.example.com"]
        );
    }

    #[tokio::test]
    async fn versions_of_a_feed_no_longer_configured_are_warned_about() {
        use crate::database::{PackageDatabase, SqliteDatabase};
        let dir = tempfile::tempdir().unwrap();
        let config = Config {
            data_dir: dir.path().to_path_buf(),
            feeds: vec![FeedConfig {
                name: "live".into(),
                ..FeedConfig::default()
            }],
            ..Config::default()
        };
        let mut report = Report::default();
        check_stored_feeds(&config, &mut report).await;
        assert!(report.warnings.is_empty());
        assert!(report.notes[0].contains("no database"), "{report:?}");

        let db = SqliteDatabase::connect(&config.database_path())
            .await
            .unwrap();
        let p = crate::database::sqlite::test_support::sample("Left.Behind", "1.0.0");
        db.add_to_feed("old", &p).await.unwrap();
        db.add_to_feed("live", &p).await.unwrap();
        let mut report = Report::default();
        check_stored_feeds(&config, &mut report).await;
        assert_eq!(report.warnings.len(), 1, "{report:?}");
        assert!(
            report.warnings[0].starts_with("feed old is not configured"),
            "{report:?}"
        );
        assert!(report.notes.is_empty(), "{report:?}");
    }
}
