//! The `admin`, `config` and `feeds` sub-commands: thin argument handling
//! over [`yanuget::admin_client`], [`yanuget::config_check`] and the
//! database's feed maintenance.

use std::path::PathBuf;

use anyhow::{bail, Context};
use clap::{Args, Subcommand};

use yanuget::admin_client::{Action, AdminClient, CertPolicy};
use yanuget::config::{Config, DEFAULT_FEED};
use yanuget::database::{PackageDatabase, SqliteDatabase};
use yanuget::storage::FilesystemStorage;

/// Arguments for `yanuget admin`.
#[derive(Debug, Args)]
pub struct AdminArgs {
    /// Server to talk to, e.g. https://nuget.example.com (the address
    /// clients use, without the feed). Without it, the server on this
    /// machine, at the port and scheme of the configuration.
    #[arg(long, global = true, env = "YANUGET_ADMIN_URL")]
    url: Option<String>,
    /// Feed to act on. Without it, the only feed (or the single implicit
    /// one); a configuration with several feeds needs it.
    #[arg(long, global = true)]
    feed: Option<String>,
    /// Read the admin key from this file. Otherwise it comes from
    /// YANUGET_ADMIN_KEY, and failing that from the feed's admin key in the
    /// configuration. There is deliberately no flag for the key itself: a
    /// value on the command line is visible in `ps`.
    #[arg(long, global = true)]
    admin_key_file: Option<PathBuf>,
    /// PEM file of extra CA certificates to trust for --url (an internal CA).
    #[arg(long, global = true)]
    ca_cert: Option<PathBuf>,
    #[command(subcommand)]
    action: AdminAction,
}

/// What `yanuget admin` does.
#[derive(Debug, Subcommand)]
enum AdminAction {
    /// Copy a version into the feed's `promotes_to` feed.
    Promote(VersionArgs),
    /// Release a version that is pending in this feed.
    Approve(VersionArgs),
    /// Make a disabled version downloadable again.
    Enable(VersionArgs),
    /// Hide a version from clients without deleting it.
    Disable(VersionArgs),
    /// Keep a version from retention.
    Pin(VersionArgs),
    /// Let retention consider a version again.
    Unpin(VersionArgs),
    /// List an unlisted version again: a client's `nuget delete` only
    /// unlists, and this undoes it.
    Relist(VersionArgs),
    /// Remove a version from this feed for good.
    Delete(DeleteArgs),
}

#[derive(Debug, Args)]
struct VersionArgs {
    /// Package id.
    id: String,
    /// Version.
    version: String,
}

#[derive(Debug, Args)]
struct DeleteArgs {
    #[command(flatten)]
    target: VersionArgs,
    /// Confirm the delete; it cannot be undone.
    #[arg(long)]
    yes: bool,
}

pub async fn run_admin(config_path: Option<&str>, args: AdminArgs) -> anyhow::Result<()> {
    let (action, target) = match &args.action {
        AdminAction::Promote(t) => (Action::Promote, t),
        AdminAction::Approve(t) => (Action::Approve, t),
        AdminAction::Enable(t) => (Action::Enable, t),
        AdminAction::Disable(t) => (Action::Disable, t),
        AdminAction::Pin(t) => (Action::Pin, t),
        AdminAction::Unpin(t) => (Action::Unpin, t),
        AdminAction::Relist(t) => (Action::Relist, t),
        AdminAction::Delete(d) => {
            if !d.yes {
                bail!(
                    "deleting {} {} cannot be undone; add --yes to delete it",
                    d.target.id,
                    d.target.version
                );
            }
            (Action::Delete, &d.target)
        }
    };

    let key_given = admin_key_override(&args)?;
    // The configuration gives the local server's address, the feed's prefix
    // and its admin key. A remote --url needs it only when one is named.
    let config = if args.url.is_none() || config_path.is_some() {
        Some(Config::load(config_path).context("cannot load the configuration")?)
    } else {
        None
    };

    let (prefix, config_key, feed_name) = match &config {
        Some(config) => feed_from_config(config, args.feed.as_deref())?,
        None => (
            args.feed
                .as_deref()
                .map_or(String::new(), |f| format!("/{f}")),
            None,
            args.feed.clone(),
        ),
    };
    // Where the key came from, for the message should the server refuse it:
    // the file, and whether the key is the feed's own or the global one a
    // feed without its own uses (`P3-9`).
    let config_origin = || {
        let place = config_path.unwrap_or("the environment");
        let own = config.as_ref().is_some_and(|c| {
            c.feeds.iter().any(|f| {
                Some(f.name.to_ascii_lowercase())
                    == feed_name.as_ref().map(|n| n.to_ascii_lowercase())
                    && f.admin_api_key.is_some()
            })
        });
        let global_env = ["YANUGET_ADMIN_API_KEY", "YANUGET_ADMIN_API_KEY_FILE"]
            .into_iter()
            .find(|v| std::env::var_os(v).is_some());
        let used_by = feed_name.as_ref().map_or(String::new(), |name| {
            format!(" (global, used by feed {name})")
        });
        match (&feed_name, own, global_env) {
            (Some(name), true, _) => format!("admin_api_key of [[feeds]] {name} in {place}"),
            (_, _, Some(var)) => format!("{var}{used_by}"),
            _ => format!("admin_api_key in {place}{used_by}"),
        }
    };
    let (key, origin) = key_given
        .or_else(|| config_key.map(|k| (k, config_origin())))
        .context(
            "no admin key: set YANUGET_ADMIN_KEY, pass --admin-key-file, or configure the \
             feed's admin_api_key",
        )?;

    let (base, certs) = match (&args.url, &config) {
        (Some(url), _) => {
            let certs = match &args.ca_cert {
                Some(path) => CertPolicy::ExtraCa(
                    std::fs::read(path).with_context(|| format!("--ca-cert {}", path.display()))?,
                ),
                None => CertPolicy::System,
            };
            (url.trim_end_matches('/').to_string(), certs)
        }
        (None, Some(config)) => this_machine(config),
        (None, None) => unreachable!("loaded above when no --url is given"),
    };

    let mut client = AdminClient::new(&format!("{base}{prefix}"), &key, certs)?.key_from(&origin);
    if let Some(name) = &feed_name {
        client = client.naming_feed(name);
    }
    let line = client.run(action, &target.id, &target.version).await?;
    println!("{line}");
    Ok(())
}

/// The server on this machine. A server with `allowed_hosts` (or a base URL)
/// refuses a request for `127.0.0.1`, so it is asked for by the name it
/// serves, resolved to its own address.
fn this_machine(config: &Config) -> (String, CertPolicy) {
    let addr = crate::local_addr(config);
    let name = config
        .base_url
        .as_deref()
        .and_then(yanuget::tls::host_of)
        .into_iter()
        .chain(config.host_allowlist().unwrap_or_default())
        .find(|h| h.parse::<std::net::IpAddr>().is_err() && !h.starts_with("*."));
    match name {
        Some(name) => (
            format!("{}://{name}:{}", config.scheme(), addr.port()),
            CertPolicy::ThisMachine {
                pin: Some((name, addr)),
            },
        ),
        None => (
            crate::local_base_url(config),
            CertPolicy::ThisMachine { pin: None },
        ),
    }
}

/// The key from --admin-key-file or YANUGET_ADMIN_KEY, if either is given,
/// with where it came from.
fn admin_key_override(args: &AdminArgs) -> anyhow::Result<Option<(String, String)>> {
    let from_env = std::env::var("YANUGET_ADMIN_KEY").ok();
    match (&args.admin_key_file, from_env) {
        (Some(_), Some(_)) => {
            bail!("--admin-key-file and YANUGET_ADMIN_KEY are both given; use one")
        }
        (Some(path), None) => {
            let raw = std::fs::read_to_string(path)
                .with_context(|| format!("--admin-key-file {}", path.display()))?;
            Ok(Some((
                raw.trim_end_matches(['\r', '\n']).to_string(),
                format!("--admin-key-file {}", path.display()),
            )))
        }
        (None, env) => Ok(env.map(|k| (k, "YANUGET_ADMIN_KEY".to_string()))),
    }
}

/// The feed's URL prefix on the server, its admin key, and its name when
/// there is more than the single implicit feed, as the configuration
/// defines them.
fn feed_from_config(
    config: &Config,
    feed: Option<&str>,
) -> anyhow::Result<(String, Option<String>, Option<String>)> {
    let feeds = config.resolved_feeds()?;
    let chosen = match feed {
        Some(name) => feeds
            .iter()
            .find(|f| f.name.eq_ignore_ascii_case(name))
            .with_context(|| {
                format!(
                    "no feed {name:?} in the configuration (feeds: {})",
                    names(&feeds)
                )
            })?,
        None if feeds.len() == 1 => &feeds[0],
        None => bail!(
            "the configuration has several feeds; pick one with --feed ({})",
            names(&feeds)
        ),
    };
    let name = (feeds.len() > 1 || chosen.name != DEFAULT_FEED).then(|| chosen.name.clone());
    Ok((chosen.prefix.clone(), chosen.admin_api_key.clone(), name))
}

fn names(feeds: &[yanuget::config::ResolvedFeed]) -> String {
    let names: Vec<&str> = feeds.iter().map(|f| f.name.as_str()).collect();
    if names == [DEFAULT_FEED] {
        DEFAULT_FEED.to_string()
    } else {
        names.join(", ")
    }
}

/// Arguments for `yanuget config`.
#[derive(Debug, Args)]
pub struct ConfigArgs {
    #[command(subcommand)]
    command: ConfigCommand,
}

#[derive(Debug, Subcommand)]
enum ConfigCommand {
    /// Load the configuration as the server would (the file, the environment
    /// and key files) and check what it points at: the TLS certificate and
    /// key belong together and name the configured host, mirror CA bundles
    /// parse, promotion targets exist; and, when the database can be read,
    /// that it holds no versions for feeds the configuration lacks. Exits 1
    /// on any error.
    Check,
}

pub async fn run_config(config_path: Option<&str>, args: ConfigArgs) -> anyhow::Result<()> {
    match args.command {
        ConfigCommand::Check => {
            let mut report = yanuget::config_check::check(config_path);
            if let Ok(config) = Config::load(config_path) {
                yanuget::config_check::check_stored_feeds(&config, &mut report).await;
            }
            for e in &report.errors {
                // Not "error: configuration error: ...".
                let e = e.strip_prefix("configuration error: ").unwrap_or(e);
                println!("error: {e}");
            }
            for w in &report.warnings {
                println!("warning: {w}");
            }
            for n in &report.notes {
                println!("note: {n}");
            }
            // A configuration that does not load stops the check at its
            // first error; "has 1 error" read as "fix this one and it is
            // ok" (`P3-2`).
            if report.stopped {
                bail!(
                    "the check stops at the first error in the configuration; fix it and run \
                     the check again until it ends with \"configuration ok\""
                );
            }
            if !report.is_ok() {
                bail!(
                    "the configuration has {} error{}",
                    report.errors.len(),
                    if report.errors.len() == 1 { "" } else { "s" }
                );
            }
            // "ok" over a screenful of warnings read as "nothing to look at".
            let warned = match report.warnings.len() {
                0 => String::new(),
                1 => ", with 1 warning".to_string(),
                n => format!(", with {n} warnings"),
            };
            println!(
                "configuration ok{warned}{}",
                config_path.map_or(String::new(), |p| format!(": {p}"))
            );
            Ok(())
        }
    }
}

/// Arguments for `yanuget feeds`.
#[derive(Debug, Args)]
pub struct FeedsArgs {
    #[command(subcommand)]
    command: FeedsCommand,
}

#[derive(Debug, Subcommand)]
enum FeedsCommand {
    /// Give the versions, deletions and unfinished uploads recorded under a
    /// feed's old name to its new one, after renaming it in the
    /// configuration.
    Rename {
        /// The name the feed had; no configured feed may have it.
        from: String,
        /// The name it has now, as configured.
        to: String,
        /// Only say what would move.
        #[arg(long)]
        dry_run: bool,
        /// Have every version moved approved again in the new feed: it
        /// arrives pending.
        #[arg(long, conflicts_with = "keep_approval")]
        hold_for_approval: bool,
        /// Keep the versions approved under the old name approved under the
        /// new one, which `requires_approval` otherwise asks to confirm.
        #[arg(long)]
        keep_approval: bool,
    },
    /// Drop what the database holds for a feed that is no longer configured,
    /// and the packages, attached files and symbols only it held.
    Remove {
        /// The feed's name; no configured feed may have it.
        name: String,
        /// Only say what would be removed.
        #[arg(long)]
        dry_run: bool,
        /// Confirm the removal; it cannot be undone.
        #[arg(long)]
        yes: bool,
    },
}

pub async fn run_feeds(config_path: Option<&str>, args: FeedsArgs) -> anyhow::Result<()> {
    crate::init_tracing_quiet();
    let config = Config::load(config_path).context("cannot load the configuration")?;
    let feeds = config.resolved_feeds()?;
    let configured = |name: &str| feeds.iter().any(|f| f.name == name);
    let (name, dry_run) = match &args.command {
        FeedsCommand::Rename {
            from, to, dry_run, ..
        } => {
            if configured(from) {
                bail!("{from:?} is a configured feed; rename it in the configuration first");
            }
            if !configured(to) {
                bail!("{to:?} is not a configured feed (feeds: {})", names(&feeds));
            }
            (from.clone(), *dry_run)
        }
        FeedsCommand::Remove { name, dry_run, yes } => {
            if configured(name) {
                bail!("{name:?} is a configured feed; take it out of the configuration first");
            }
            if !dry_run && !yes {
                bail!(
                    "removing cannot be undone; add --yes to remove it, or --dry-run to see \
                     what it would remove"
                );
            }
            (name.clone(), *dry_run)
        }
    };
    let path = config.database_path();
    if !std::path::Path::new(&path).exists() {
        bail!("no database at {path}");
    }
    // A dry run only reads, so it may look at a database a server is using.
    // Otherwise the data lock is held to the end, so no server starts while
    // this changes what it would serve.
    let _data_lock = if dry_run {
        None
    } else {
        crate::refuse_while_serving(&config, "changing what it stores").await?
    };
    // Read-only for a dry run, as `config check` opens it: opening it the
    // way the server does would migrate it to this binary's schema, under a
    // server of the release before that cannot open it again.
    let db = if dry_run {
        SqliteDatabase::open_read_only(&path).await?
    } else {
        SqliteDatabase::connect(&path).await?
    };
    let Some(stored) = db
        .stored_feeds()
        .await?
        .into_iter()
        .find(|f| f.name == name)
    else {
        bail!("the database holds nothing for a feed {name:?}");
    };

    match args.command {
        FeedsCommand::Rename {
            from,
            to,
            hold_for_approval,
            keep_approval,
            ..
        } => {
            let shared = db.shared_versions(&from, &to).await?;
            if shared > 0 {
                bail!(
                    "{shared} version(s) are in both {from:?} and {to:?}; delete them from \
                     {to:?} first, or remove {from:?} instead"
                );
            }
            // A rename keeps each version's state: the target's approval
            // gate, license policy and reserved prefixes judge what enters a
            // feed, and these versions entered it under its old name. But a
            // slip of the hand (`staging` for `old-production`) would make
            // what an ungated feed approved on arrival visible in a gated
            // one, so there the approvals that come along are confirmed.
            let gated = feeds.iter().any(|f| f.name == to && f.requires_approval);
            let approved = if hold_for_approval {
                0
            } else {
                stored.versions - stored.pending
            };
            if dry_run {
                println!(
                    "Would move {} version(s) and {} deletion(s) from {from:?} to {to:?}: \
                     {approved} approved, {} pending, {} of them disabled.",
                    stored.versions,
                    stored.tombstones,
                    stored.versions - approved,
                    stored.disabled
                );
                if gated && approved > 0 && !keep_approval {
                    println!(
                        "{to:?} requires approval: the real run needs --keep-approval to keep \
                         them approved, or --hold-for-approval to have them approved again."
                    );
                }
            } else {
                if gated && approved > 0 && !keep_approval {
                    bail!(
                        "{approved} version(s) are approved under {from:?}, and {to:?} requires \
                         approval: pass --keep-approval to keep them approved (the feed was \
                         only renamed), or --hold-for-approval to have them approved again"
                    );
                }
                let moved = db.rename_feed(&from, &to, hold_for_approval).await?;
                println!(
                    "Moved {moved} version(s) and {} deletion(s) from {from:?} to {to:?}.",
                    stored.tombstones
                );
            }
        }
        FeedsCommand::Remove { name, .. } => {
            if dry_run {
                println!(
                    "Would remove {} version(s) from {name:?}, {} of them with their packages \
                     (no other feed holds them), and {} deletion(s).",
                    stored.versions, stored.exclusive, stored.tombstones
                );
            } else {
                let storage = FilesystemStorage::new(config.storage_path()).await?;
                let removed = yanuget::feed_data::remove(&storage, &db, &name).await?;
                println!(
                    "Removed {} version(s) from {name:?}, {} of them with their packages, and \
                     {} deletion(s).",
                    removed.versions, removed.purged, removed.tombstones
                );
            }
        }
    }
    Ok(())
}
