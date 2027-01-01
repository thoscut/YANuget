//! YANuget server binary.

use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use clap::{Args, Parser, Subcommand};
use tracing_subscriber::{fmt, prelude::*, EnvFilter};

mod cli;

use yanuget::config::{Config, MirrorAuthConfig, MirrorConfig, OverwriteMode};
use yanuget::database::SqliteDatabase;
use yanuget::migrate::MigrateOptions;
use yanuget::retention::RetentionPolicy;
use yanuget::storage::FilesystemStorage;
use yanuget::web::{self, AppState, FeedMeta};

/// Command-line options.
#[derive(Debug, Parser)]
#[command(
    name = "yanuget",
    version = yanuget::VERSION,
    about = "A fast, streaming NuGet v3 server",
    long_about = "A fast, streaming NuGet v3 server.\n\n\
                  Run without a command to start the server; the commands below \
                  maintain it. `yanuget config check` tests a configuration first.",
    after_help = concat!(
        "First start: YANUGET_API_KEY=<long random key> yanuget\n\
         then open the gallery URL it prints, which shows the commands that add the feed \
         and push a package. Without a push key, anyone who can reach the port may push \
         and delete.\n\n\
         Documentation: /docs/ on the running server, or \
         https://github.com/thoscut/yanuget/tree/v",
        env!("CARGO_PKG_VERSION"),
        "/docs"
    )
)]
struct Cli {
    /// Path to a TOML configuration file. Environment variables (`YANUGET_*`)
    /// override its values.
    #[arg(short, long, global = true, env = "YANUGET_CONFIG")]
    config: Option<String>,

    #[command(subcommand)]
    command: Option<Command>,
}

/// Sub-commands. With none given, `yanuget` runs the server.
#[derive(Debug, Subcommand)]
enum Command {
    /// Migrate every package from a source NuGet server into a local feed,
    /// with live progress, ETA and transfer rate.
    Migrate(Box<MigrateArgs>),
    /// Probe the readiness endpoint of the server running on this machine
    /// (the configured port and scheme) and exit 0 when it is ready, 1 when
    /// it is not. Meant for container health checks.
    Healthcheck,
    /// Back up the database, the package store and the self-signed TLS pair
    /// into a directory while the server keeps running. Re-running into the
    /// same directory copies only what changed.
    Backup(BackupArgs),
    /// Restore a backup taken by `yanuget backup` into the configured data
    /// directory. The server must be stopped.
    Restore(RestoreArgs),
    /// Act on a version through a running server's admin area: promote,
    /// approve, enable, disable, pin, unpin, relist or delete.
    Admin(Box<cli::AdminArgs>),
    /// Work with the configuration without starting the server.
    Config(cli::ConfigArgs),
    /// Deal with what the database still holds for a feed that was renamed
    /// or taken out of the configuration. The server must be stopped, except
    /// for a --dry-run.
    Feeds(cli::FeedsArgs),
}

/// Arguments for `yanuget backup`.
#[derive(Debug, Args)]
struct BackupArgs {
    /// Directory to write the backup to; created if needed.
    dest: std::path::PathBuf,
}

/// Arguments for `yanuget restore`.
#[derive(Debug, Args)]
struct RestoreArgs {
    /// Directory holding a backup written by `yanuget backup`.
    src: std::path::PathBuf,
    /// Replace an existing database and package store. Files the backup does
    /// not have are removed from the store. It first lists the versions the
    /// backup does not have, which are lost, and asks before going on.
    #[arg(long)]
    force: bool,
    /// With --force: go on without asking (for scripts).
    #[arg(long, requires = "force")]
    yes: bool,
}

/// Arguments for `yanuget migrate`.
#[derive(Args)]
struct MigrateArgs {
    /// Source NuGet V3 service-index URL (e.g. https://host/v3/index.json).
    #[arg(long)]
    source: String,
    /// Target local feed to import into.
    #[arg(long, default_value = "default")]
    feed: String,
    /// HTTP Basic username for the source feed.
    #[arg(long, env = "YANUGET_SOURCE_USERNAME")]
    source_username: Option<String>,
    // The secrets below also come from the environment or a file. A value on
    // the command line is readable by every local user in `ps` and
    // `/proc/*/cmdline`, and stays in shell history; `--source-token "$TOKEN"`
    // does not help, since the shell expands it into the argument list.
    /// HTTP Basic password for the source feed. Prefer the environment
    /// variable or --source-password-file: a value given here is visible in
    /// `ps`.
    #[arg(long, env = "YANUGET_SOURCE_PASSWORD", hide_env_values = true)]
    source_password: Option<String>,
    /// Read the HTTP Basic password from this file.
    #[arg(long)]
    source_password_file: Option<std::path::PathBuf>,
    /// Bearer token for the source feed. Prefer the environment variable or
    /// --source-token-file: a value given here is visible in `ps`.
    #[arg(long, env = "YANUGET_SOURCE_TOKEN", hide_env_values = true)]
    source_token: Option<String>,
    /// Read the Bearer token from this file.
    #[arg(long)]
    source_token_file: Option<std::path::PathBuf>,
    /// Extra source request header as "Name: Value"; may be repeated. In the
    /// environment variable, separate several with newlines.
    #[arg(
        long,
        env = "YANUGET_SOURCE_HEADERS",
        hide_env_values = true,
        value_delimiter = '\n'
    )]
    source_header: Vec<String>,
    /// Timeout, in seconds, for connecting to the source and for any silence
    /// while it answers. Listing requests must also finish within it; package
    /// downloads may take as long as they need while data keeps arriving.
    #[arg(long, default_value_t = 60)]
    timeout_secs: u64,
    /// Number of packages downloaded and indexed concurrently.
    #[arg(long, default_value_t = 4)]
    concurrency: usize,
    /// Skip pre-release versions (otherwise all versions are migrated).
    #[arg(long)]
    skip_prerelease: bool,
    /// Overwrite versions that already exist in the target feed.
    #[arg(long)]
    overwrite: bool,
    /// Only discover and report what would be migrated; download nothing.
    #[arg(long)]
    dry_run: bool,
    /// Skip any source package larger than this many bytes (default: no limit).
    #[arg(long)]
    max_package_size_bytes: Option<u64>,
    /// PEM file of extra CA certificates to trust for the source, on top of
    /// the system store (e.g. an internal CA).
    #[arg(long)]
    source_ca_cert: Option<std::path::PathBuf>,
}

impl std::fmt::Debug for MigrateArgs {
    /// The source credentials are shown only as present, custom headers by
    /// name, and the source URL without userinfo or query.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let redacted = |v: &Option<String>| v.as_ref().map(|_| "<redacted>");
        let header_names: Vec<&str> = self
            .source_header
            .iter()
            .map(|h| {
                h.split_once(':')
                    .map_or("<malformed>", |(name, _)| name.trim())
            })
            .collect();
        f.debug_struct("MigrateArgs")
            .field("source", &yanuget::mirror::redact_url(&self.source))
            .field("feed", &self.feed)
            .field("source_username", &self.source_username)
            .field("source_password", &redacted(&self.source_password))
            .field("source_password_file", &self.source_password_file)
            .field("source_token", &redacted(&self.source_token))
            .field("source_token_file", &self.source_token_file)
            .field("source_header", &header_names)
            .field("timeout_secs", &self.timeout_secs)
            .field("concurrency", &self.concurrency)
            .field("skip_prerelease", &self.skip_prerelease)
            .field("overwrite", &self.overwrite)
            .field("dry_run", &self.dry_run)
            .field("max_package_size_bytes", &self.max_package_size_bytes)
            .field("source_ca_cert", &self.source_ca_cert)
            .finish()
    }
}

#[tokio::main]
async fn main() -> std::process::ExitCode {
    match run(Cli::parse()).await {
        Ok(()) => std::process::ExitCode::SUCCESS,
        // A "no" at a prompt is said as it is, without the "Error:" that
        // would blame the careful answer.
        Err(e) if e.is::<Cancelled>() => {
            eprintln!("{e}");
            std::process::ExitCode::FAILURE
        }
        // As `main` returning the error prints it.
        Err(e) => {
            eprintln!("Error: {e:?}");
            std::process::ExitCode::FAILURE
        }
    }
}

async fn run(cli: Cli) -> anyhow::Result<()> {
    match cli.command {
        Some(Command::Migrate(args)) => run_migrate(cli.config.as_deref(), *args).await,
        Some(Command::Healthcheck) => run_healthcheck(cli.config.as_deref()).await,
        Some(Command::Backup(args)) => run_backup(cli.config.as_deref(), args).await,
        Some(Command::Restore(args)) => run_restore(cli.config.as_deref(), args).await,
        Some(Command::Admin(args)) => cli::run_admin(cli.config.as_deref(), *args).await,
        Some(Command::Config(args)) => cli::run_config(cli.config.as_deref(), args).await,
        Some(Command::Feeds(args)) => cli::run_feeds(cli.config.as_deref(), args).await,
        None => {
            init_tracing();
            run_server(cli.config.as_deref()).await
        }
    }
}

/// Run the HTTP(S) server — the default behaviour when no sub-command is given.
async fn run_server(config_path: Option<&str>) -> anyhow::Result<()> {
    let config = Config::load(config_path)?;
    tokio::fs::create_dir_all(&config.data_dir).await?;
    tokio::fs::create_dir_all(config.storage_path()).await?;
    // Held until the server exits, so `restore` and `feeds rename/remove`
    // see it from wherever they run (see `yanuget::data_lock`).
    let _data_lock = yanuget::data_lock::DataLock::try_acquire(&config.database_path())
        .map_err(|e| anyhow::anyhow!("{e}; is another server running on it?"))?;

    for name in config.unknown_env() {
        tracing::warn!(variable = %name, "environment variable {name} is not a setting and is ignored");
    }
    let feeds = config.resolved_feeds()?;
    // The same lines `yanuget config check` prints, open feeds included.
    for warning in yanuget::config_check::startup_warnings(&config, &feeds) {
        tracing::warn!("{warning}");
    }
    if config.max_package_size_bytes.is_none() {
        tracing::info!("package size limit: unlimited (uploads stream to disk)");
    }
    tracing::info!(
        feeds = feeds.len(),
        names = ?feeds.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(),
        "configured feeds"
    );

    let storage = Arc::new(FilesystemStorage::new(config.storage_path()).await?);
    let db = Arc::new(SqliteDatabase::connect(&config.database_path()).await?);
    yanuget::feed_data::warn_unconfigured(db.as_ref(), &feeds).await;
    let config = Arc::new(config);

    let feeds_meta = Arc::new(
        feeds
            .iter()
            .map(FeedMeta::from_resolved)
            .collect::<Vec<_>>(),
    );

    // A single shutdown signal fanned out to every background task and both
    // serve paths, so retention sweeps stop cleanly instead of being abandoned.
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    tokio::spawn(async move {
        shutdown_signal().await;
        let _ = shutdown_tx.send(true);
    });

    // Every background task, joined on shutdown so none is cut off mid-write.
    let mut background: Vec<tokio::task::JoinHandle<()>> = Vec::new();
    let mut states = Vec::with_capacity(feeds.len());
    // One admission for everything written to the staging directory: every
    // feed's uploads, its mirror's downloads and the inbox's imports see
    // what the others promised.
    let space = Arc::new(yanuget::space::SpaceGuard::for_store(&config, db.clone()));
    // Once, before any feed serves: every feed stages into this directory.
    web::sweep_stale_uploads(space.dir()).await;
    for feed in &feeds {
        let state = AppState::for_feed(
            storage.clone(),
            db.clone(),
            config.clone(),
            feed,
            feeds_meta.clone(),
            space.clone(),
        )
        .await?;
        // Shared with the admin page, so a sweep and a manual cleanup never
        // run at once and the page can say when the last one ran.
        let cleanup = state.feed.cleanup.clone();
        let probed = state.feed.clone();
        states.push(state);

        // Ask the mirror's upstream whether it answers, at startup and then
        // every `probe_interval_secs`, so an outage is in the log (and in
        // `/health/status`) before a restore runs into it.
        if probed.mirror.is_some() && feed.mirror.probe_interval_secs > 0 {
            let period = Duration::from_secs(feed.mirror.probe_interval_secs);
            let mut shutdown = shutdown_rx.clone();
            background.push(tokio::spawn(async move {
                let Some(client) = &probed.mirror else {
                    return;
                };
                let mut tick = tokio::time::interval(period);
                tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
                loop {
                    tokio::select! {
                        _ = tick.tick() => {}
                        _ = shutdown.changed() => break,
                    }
                    let was_failing = client.upstream_status().consecutive_failures > 0;
                    let probe = tokio::select! {
                        probe = client.probe() => probe,
                        _ = shutdown.changed() => break,
                    };
                    // The first failure is logged where it is recorded; this
                    // repeats it while the outage lasts.
                    if let Err(e) = probe {
                        if was_failing {
                            let status = client.upstream_status();
                            tracing::warn!(
                                feed = %probed.name,
                                upstream = %yanuget::mirror::redact_url(client.upstream()),
                                error = %e,
                                failures = status.consecutive_failures,
                                since = %status.failing_since.map(yanuget::time::rfc3339).unwrap_or_default(),
                                "mirror upstream still unreachable"
                            );
                        }
                    }
                }
            }));
        }

        // Push-time pruning does not wait for anything: previewing the rules
        // with `interval_hours = 0` still deletes on every push, which the
        // log used to say nothing about.
        // `config check` notes the same, in the same words.
        if let Some(note) = yanuget::config_check::prune_on_push_note(feed) {
            tracing::info!(feed = %feed.name, "{note}");
        }

        // Background retention sweep per feed, when enabled.
        if feed.retention.enabled
            && feed.retention.interval_hours > 0
            && feed.retention.has_limits()
        {
            let storage = storage.clone();
            let db = db.clone();
            let policy = RetentionPolicy::from(&feed.retention);
            let interval = feed.retention.interval_hours;
            let feed_name = feed.name.clone();
            let mut shutdown = shutdown_rx.clone();
            // The first sweep waits a while rather than running at startup:
            // whoever just turned retention on gets time to look at
            // /admin/retention, or to stop the server, before anything goes.
            // (`interval_hours` is at least one hour, so this is never longer
            // than the interval.)
            let first_in = RETENTION_FIRST_SWEEP_DELAY;
            tracing::info!(
                feed = %feed_name,
                interval_hours = interval,
                "retention sweep enabled; the first runs in {} minutes, and \
                 {}/admin/retention shows what it would delete",
                first_in.as_secs() / 60,
                feed.prefix
            );
            // The admin page says when, not only how often.
            let after = |d: Duration| {
                jiff::SignedDuration::try_from(d)
                    .ok()
                    .and_then(|d| jiff::Timestamp::now().checked_add(d).ok())
            };
            cleanup.set_next(after(first_in));
            background.push(tokio::spawn(async move {
                // `interval_hours` comes from configuration as a `u64`; the
                // multiplication into seconds would overflow (a panic in debug,
                // a wrap to a tiny period in release — a sweep every few
                // seconds). Saturating keeps an absurd value meaning "never".
                let period = Duration::from_secs(interval.saturating_mul(3600));
                let mut tick =
                    tokio::time::interval_at(tokio::time::Instant::now() + first_in, period);
                tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
                loop {
                    tokio::select! {
                        _ = tick.tick() => {}
                        _ = shutdown.changed() => break,
                    }
                    cleanup.set_next(after(period));
                    // Not raced against shutdown: dropping a sweep mid-way
                    // abandons it at whatever await it reached, between a
                    // version's files and its rows. It checks for shutdown
                    // between versions instead, and main waits for it.
                    let stopping = shutdown.clone();
                    let stop = move || *stopping.borrow();
                    if let Err(e) = cleanup
                        .sweep(storage.as_ref(), db.as_ref(), &feed_name, &policy, &stop)
                        .await
                    {
                        tracing::error!(feed = %feed_name, error = %e, "retention sweep failed");
                    }
                    if *shutdown.borrow() {
                        break;
                    }
                }
                // Only reached on shutdown. If this task ever ends any other
                // way it panicked, and a dropped `JoinHandle` would swallow
                // that silently — retention would stop for the life of the
                // process while `/settings` kept advertising "every N h".
                tracing::debug!(feed = %feed_name, "retention sweep stopped");
            }));
        }
    }

    background.extend(spawn_file_tasks(
        &config,
        &storage,
        &db,
        &space,
        &feeds,
        &shutdown_rx,
    ));

    // Versions a failed purge left without any feed: finished off at startup
    // and daily, since nothing else ever revisits them.
    {
        let storage = storage.clone();
        let db = db.clone();
        let mut shutdown = shutdown_rx.clone();
        background.push(tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(24 * 3600));
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tokio::select! {
                    _ = tick.tick() => {}
                    _ = shutdown.changed() => break,
                }
                // Like the retention sweep: a pass that started finishes.
                yanuget::retention::sweep_orphans(storage.as_ref(), db.as_ref()).await;
                yanuget::retention::sweep_unreferenced_blobs(storage.as_ref(), db.as_ref()).await;
                if *shutdown.borrow() {
                    break;
                }
            }
        }));
    }

    let app = web::build_app(states);

    // Both paths shut down the same way: stop accepting, give in-flight
    // requests the grace period, then close what is left. The plain-HTTP path
    // used to wait for its last connection indefinitely.
    let handle = axum_server::Handle::new();
    // One deadline for everything shutdown waits on, set when the signal
    // arrives: requests and background work drain at the same time, so the
    // whole stop takes the grace period, not one period after another.
    let deadline = Arc::new(std::sync::OnceLock::<tokio::time::Instant>::new());
    {
        let (handle, deadline) = (handle.clone(), deadline.clone());
        let shutdown_rx = shutdown_rx.clone();
        tokio::spawn(async move {
            wait_for_shutdown(shutdown_rx).await;
            let _ = deadline.set(tokio::time::Instant::now() + yanuget::server::SHUTDOWN_GRACE);
            handle.graceful_shutdown(Some(yanuget::server::SHUTDOWN_GRACE));
        });
    }
    let limits = yanuget::server::ServeLimits::from_config(&config);
    let mut server = tokio::spawn({
        let (config, handle) = (config.clone(), handle.clone());
        async move { yanuget::server::serve(app, &config, handle, limits).await }
    });

    // Printed once the socket is bound — after any certificate or
    // configuration warning — so the summary is what is left on screen, not
    // scrolled off it, and shows the port actually bound.
    tokio::select! {
        bound = handle.listening() => {
            if let Some(addr) = bound {
                let scheme = config.scheme();
                tracing::info!("YANuget listening on {scheme}://{addr}");
                print!("{}", banner(scheme, addr, &config, &feeds));
            }
        }
        // Failed before binding (a bad certificate, a port in use).
        result = &mut server => return Ok(result??),
    }
    server.await??;

    // The server has stopped; let background work that was mid-way finish,
    // by the deadline the requests had. It has been winding down since the
    // signal, alongside them. So has the work requests left detached: an
    // overwrite or a move a restart cut off would leave half its steps done.
    let deadline = deadline
        .get()
        .copied()
        .unwrap_or_else(|| tokio::time::Instant::now() + yanuget::server::SHUTDOWN_GRACE);
    let detached = yanuget::server::detached_tasks();
    detached.close();
    let all = futures::future::join(futures::future::join_all(background), detached.wait());
    if tokio::time::timeout_at(deadline, all).await.is_err() {
        tracing::warn!("background tasks still running at shutdown; abandoning them");
    }
    Ok(())
}

/// How long after startup the first scheduled retention sweep runs.
const RETENTION_FIRST_SWEEP_DELAY: Duration = Duration::from_secs(15 * 60);

/// The block printed on startup: where the server is, what it is serving, and
/// the one thing that is most likely to be wrong.
///
/// The URLs are the point. The first thing anyone does with a fresh package
/// server is paste its service index into a client, and hunting for the path is
/// a poor first minute. So every feed gets its own line, under its prefix:
/// with `[[feeds]]` there is no service index at the root at all. `base_url`,
/// when set, is what clients are told everywhere else, so it is used here
/// too. Without it a wildcard bind is shown as `localhost`, because
/// `https://0.0.0.0:5000` is not a URL anything will accept.
fn banner(
    scheme: &str,
    addr: std::net::SocketAddr,
    config: &Config,
    feeds: &[yanuget::config::ResolvedFeed],
) -> String {
    use std::fmt::Write as _;
    use std::io::IsTerminal;

    let (bold, dim, warn, off) = if colour(std::io::stdout().is_terminal()) {
        ("\x1b[1m", "\x1b[2m", "\x1b[33m", "\x1b[0m")
    } else {
        ("", "", "", "")
    };

    let base = match config.base_url.as_deref() {
        Some(base) => base.trim_end_matches('/').to_string(),
        None => {
            let host = match addr.ip() {
                ip if ip.is_unspecified() => "localhost".to_string(),
                std::net::IpAddr::V6(ip) => format!("[{ip}]"),
                ip => ip.to_string(),
            };
            format!("{scheme}://{host}:{}", addr.port())
        }
    };

    let mut out = format!(
        "\n  {bold}YANuget{off} {dim}{version}{off}\n\n",
        version = yanuget::VERSION,
    );
    let mut row = |label: &str, value: &str| {
        let _ = writeln!(out, "    {dim}{label:<15}{off}{value}");
    };
    row("Gallery", &format!("{base}/"));
    for (i, feed) in feeds.iter().enumerate() {
        let label = if i == 0 { "Service index" } else { "" };
        row(label, &format!("{base}{}/v3/index.json", feed.prefix));
    }
    // Where relist, approve and the retention preview are; only a feed with
    // an admin key has the area.
    let admin = feeds.iter().filter(|f| f.admin_api_key.is_some());
    for (i, feed) in admin.enumerate() {
        let label = if i == 0 { "Admin" } else { "" };
        row(label, &format!("{base}{}/admin", feed.prefix));
    }
    // The documentation is part of each feed's gallery, and not there at
    // all without the web UI. With `[[feeds]]`, `/docs/` at the root leads
    // to the first feed anyone may read, so the banner names that one
    // address (`T3-6`); only when every feed is read-gated is there none.
    if let (true, Some(first)) = (config.enable_web_ui, feeds.first()) {
        let at_root = feeds
            .iter()
            .any(|f| f.prefix.is_empty() || f.read_api_key.is_none());
        let prefix = if at_root { "" } else { first.prefix.as_str() };
        row("Documentation", &format!("{base}{prefix}/docs/"));
    }
    let names: Vec<&str> = feeds.iter().map(|f| f.name.as_str()).collect();
    row("Feeds", &names.join(", "));
    row("Data", &config.data_dir.display().to_string());

    let open: Vec<&str> = feeds
        .iter()
        .filter(|f| f.api_keys.is_empty())
        .map(|f| f.name.as_str())
        .collect();
    if !open.is_empty() {
        // A single implicit feed needs no name; with several, which ones are
        // open is the whole point.
        let which = if feeds.len() > 1 {
            format!(" for {}", open.join(", "))
        } else {
            String::new()
        };
        let _ = write!(
            out,
            "\n  {warn}!{off}  No push key configured{which} \u{2014} {open}.\n     \
             Set {bold}YANUGET_API_KEY{off} to require one.\n",
            open = yanuget::config_check::OPEN_FEED,
        );
    }
    out.push('\n');
    out
}

/// Ask the local server whether it is ready, for a container `HEALTHCHECK`.
///
/// The image used to run `curl` against `YANUGET_PORT`, which reported a
/// server whose port was set in the TOML file as unhealthy, and kept `curl` in
/// the runtime image for nothing else. Loading the same configuration the
/// server loads means the probe follows the port and scheme wherever they were
/// set. The certificate is deliberately not verified: the probe is checking
/// this process on loopback, and the default certificate is self-signed.
///
/// An `Err` makes `main` exit with status 1, which is what Docker reads as
/// unhealthy.
async fn run_healthcheck(config_path: Option<&str>) -> anyhow::Result<()> {
    let config = Config::load(config_path)?;
    let url = healthcheck_url(&config);
    let client = reqwest::Client::builder()
        .danger_accept_invalid_certs(true)
        // Inside Docker's 5 s health-check timeout, so a hung server is
        // reported by this process rather than by Docker killing it.
        .timeout(Duration::from_secs(4))
        // A proxy from the environment has no business carrying a loopback
        // probe.
        .no_proxy()
        .build()?;
    let status = client
        .get(&url)
        .send()
        .await
        .with_context(|| format!("no answer from {url}"))?
        .status();
    if !status.is_success() {
        anyhow::bail!("{url}: {status}");
    }
    Ok(())
}

/// Back up the server's data into `args.dest` while it runs.
async fn run_backup(config_path: Option<&str>, args: BackupArgs) -> anyhow::Result<()> {
    init_tracing_quiet();
    let config = Config::load(config_path)?;
    let s = yanuget::backup::backup(&config, &args.dest, indicatif::ProgressDrawTarget::stderr())
        .await?;
    let m = &s.manifest;
    println!(
        "Backed up {}, {} file{} ({}) from {} to {}: {} copied ({}), {} removed.",
        package_versions(m.packages),
        m.files,
        if m.files == 1 { "" } else { "s" },
        indicatif::HumanBytes(m.bytes),
        yanuget::backup::target(&config),
        args.dest.display(),
        s.copied,
        indicatif::HumanBytes(s.copied_bytes),
        s.removed,
    );
    if !m.missing.is_empty() {
        eprintln!(
            "warning: {} file(s) the database references are missing from the live store too, or differ from what it recorded:",
            m.missing.len()
        );
        for path in m.missing.iter().take(20) {
            eprintln!("  {path}");
        }
    }
    if config.tls_pair().is_some() {
        eprintln!("note: the configured TLS certificate and key are not included; back them up separately.");
    }
    Ok(())
}

/// Restore a backup into the configured data directory, refusing while a
/// server answers on the configured port.
async fn run_restore(config_path: Option<&str>, args: RestoreArgs) -> anyhow::Result<()> {
    init_tracing_quiet();
    let config = Config::load(config_path)?;
    let _data_lock = refuse_while_serving(&config, "restoring").await?;
    if args.force {
        if let Some(plan) = yanuget::backup::plan_restore(&config, &args.src).await? {
            eprint!("{}", describe_restore_plan(&plan, yanuget::time::now()));
            confirm_restore(args.yes)?;
        }
    }
    let s = yanuget::backup::restore(
        &config,
        &args.src,
        args.force,
        indicatif::ProgressDrawTarget::stderr(),
    )
    .await?;
    println!(
        "Restored the backup of {} ({}, {} file{}) into {}: {} copied, {} removed.",
        s.manifest.created.strftime("%Y-%m-%d %H:%M:%S UTC"),
        package_versions(s.manifest.packages),
        s.manifest.files,
        if s.manifest.files == 1 { "" } else { "s" },
        yanuget::backup::target(&config),
        s.copied,
        s.removed,
    );
    Ok(())
}

/// "1 package version", "4 package versions": as `backup`, the restore
/// prompt and the line after a restore count them.
fn package_versions(n: u64) -> String {
    format!("{n} package version{}", if n == 1 { "" } else { "s" })
}

/// What `restore --force` is about to replace, by name: "2 removed" after
/// the fact said nothing about which versions were gone. It leads with how
/// old the backup is, the one fact that shows the wrong directory was picked,
/// and counts versions the way `backup` and the line after a restore do.
fn describe_restore_plan(plan: &yanuget::backup::RestorePlan, now: jiff::Timestamp) -> String {
    use std::fmt::Write as _;
    /// Enough to see what is at stake; the count says how many more.
    const SHOWN: usize = 20;
    /// A backup older than this is pointed out.
    const OLD: i64 = 7 * 24 * 3600;
    let versions = package_versions;
    let mut out = format!(
        "The target already holds data ({}).\n",
        plan.existing.join(", ")
    );
    let backup = &plan.backup;
    let age = now.as_second() - backup.created.as_second();
    let _ = writeln!(
        out,
        "The backup is from {} ({} ago) and holds {}.",
        backup.created.strftime("%Y-%m-%d %H:%M UTC"),
        describe_age(age),
        versions(backup.packages),
    );
    if age > OLD {
        let _ = writeln!(
            out,
            "That is more than a week old; check that it is the backup you mean."
        );
    }
    let _ = writeln!(
        out,
        "Everything done since then is undone: pushes, approvals, pins, disabled and \
         promoted versions, attached files."
    );
    if let Some(reason) = &plan.unreadable {
        let _ = writeln!(
            out,
            "The live database could not be read ({reason}); its versions cannot be \
             listed, and everything in it is replaced, which is what a restore is for."
        );
        return out;
    }
    // A version in two feeds is one version, as `backup` counts it, and two
    // entries; what is lost is counted in entries, since that is what the
    // list names.
    let (held, unit) = if plan.live_entries == plan.live_versions {
        (versions(plan.live_versions), None)
    } else {
        let entries = plan.live_entries;
        (
            format!(
                "{} ({entries} feed entr{})",
                versions(plan.live_versions),
                if entries == 1 { "y" } else { "ies" }
            ),
            Some(()),
        )
    };
    match plan.lost.len() {
        0 => {
            let _ = writeln!(
                out,
                "The data directory holds {held}; all of them are in the backup, and \
                 changes to them since the backup are lost."
            );
        }
        lost => {
            let what = match (unit, lost) {
                (None, 1) => "1 is".to_string(),
                (None, n) => format!("{n} are"),
                (Some(()), 1) => "1 feed entry is".to_string(),
                (Some(()), n) => format!("{n} feed entries are"),
            };
            let _ = writeln!(
                out,
                "The data directory holds {held}; {what} not in the backup and will be \
                 lost:"
            );
            for version in plan.lost.iter().take(SHOWN) {
                let _ = writeln!(out, "  {version}");
            }
            if lost > SHOWN {
                let _ = writeln!(out, "  ... and {} more", lost - SHOWN);
            }
        }
    }
    out
}

/// How long ago something was, in the two largest units that matter: "3 h
/// 12 min", "5 days 2 h". A time ahead of this clock counts as now.
fn describe_age(seconds: i64) -> String {
    let s = seconds.max(0);
    let (days, hours, minutes) = (s / 86_400, s % 86_400 / 3600, s % 3600 / 60);
    let plural = |n: i64| if n == 1 { "" } else { "s" };
    if days > 0 {
        format!("{days} day{} {hours} h", plural(days))
    } else if hours > 0 {
        format!("{hours} h {minutes} min")
    } else if minutes > 0 {
        format!("{minutes} min")
    } else {
        "less than a minute".to_string()
    }
}

/// The operator said no at the prompt: not a failure to report as an error,
/// though the exit status is still 1, so a script sees that nothing happened.
#[derive(Debug)]
struct Cancelled;

impl std::fmt::Display for Cancelled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Cancelled; nothing was changed.")
    }
}

impl std::error::Error for Cancelled {}

/// Go on with a restore over existing data only when told to: `--yes`, or a
/// "y" typed at the prompt. Without a terminal to ask on, it stops.
fn confirm_restore(yes: bool) -> anyhow::Result<()> {
    use std::io::{BufRead as _, IsTerminal as _, Write as _};
    if yes {
        return Ok(());
    }
    if !std::io::stdin().is_terminal() {
        anyhow::bail!("nothing was changed; run it again with --yes to replace the data");
    }
    eprint!("Replace it with the backup? [y/N] ");
    std::io::stderr().flush()?;
    let mut answer = String::new();
    std::io::stdin().lock().read_line(&mut answer)?;
    if matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
        Ok(())
    } else {
        Err(Cancelled.into())
    }
}

/// Refuse to go on while a server uses the data: what follows writes to the
/// database and store behind its back, outside the locks it takes
/// in-process. The [data lock](yanuget::data_lock) is taken and returned, to
/// be held while the command works, so no server starts meanwhile; a server
/// that answers on the configured port is refused as well, in case it is one
/// that does not take the lock (an older release).
async fn refuse_while_serving(
    config: &Config,
    doing: &str,
) -> anyhow::Result<Option<yanuget::data_lock::DataLock>> {
    let lock = yanuget::data_lock::DataLock::try_acquire(&config.database_path())
        .map_err(|e| anyhow::anyhow!("{e}; stop it before {doing}"))?;
    let url = healthcheck_url(config);
    let probe = reqwest::Client::builder()
        .danger_accept_invalid_certs(true)
        .timeout(Duration::from_secs(4))
        .no_proxy()
        .build()?;
    // Any answer at all means a server holds the database open.
    if probe.get(&url).send().await.is_ok() {
        anyhow::bail!("a server answers at {url}; stop it before {doing}");
    }
    Ok(lock)
}

/// The readiness URL of the server this configuration describes, on this
/// machine. A wildcard bind is reached through loopback of the same family;
/// a server bound to one address is only reachable there.
fn healthcheck_url(config: &Config) -> String {
    format!("{}/health/ready", local_base_url(config))
}

/// Where the server this configuration describes is reached from this
/// machine: `scheme://address:port`, without a trailing slash.
fn local_base_url(config: &Config) -> String {
    format!("{}://{}", config.scheme(), local_addr(config))
}

/// The address the server this configuration describes is reached at from
/// this machine: loopback of the same family for a wildcard bind.
fn local_addr(config: &Config) -> std::net::SocketAddr {
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
    let ip = match config.host {
        IpAddr::V4(ip) if ip.is_unspecified() => IpAddr::V4(Ipv4Addr::LOCALHOST),
        IpAddr::V6(ip) if ip.is_unspecified() => IpAddr::V6(Ipv6Addr::LOCALHOST),
        ip => ip,
    };
    SocketAddr::new(ip, config.port)
}

/// Whether output to a stream colours its text: only when a person is
/// reading it in a terminal, and `NO_COLOR` (<https://no-color.org>) is not
/// set. Escape codes in a file, `journalctl` or a log collector are clutter
/// that also breaks searching the lines.
fn colour(is_terminal: bool) -> bool {
    is_terminal && std::env::var_os("NO_COLOR").is_none_or(|v| v.is_empty())
}

fn init_tracing() {
    use std::io::IsTerminal;

    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("info,yanuget=info,tower_http=info"));
    tracing_subscriber::registry()
        .with(fmt::layer().with_ansi(colour(std::io::stdout().is_terminal())))
        .with(filter)
        .init();
}

/// Quieter logging for the migrate command so warnings don't fight the progress
/// bars. `RUST_LOG` still overrides this when set.
fn init_tracing_quiet() {
    use std::io::IsTerminal;

    let filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("warn,yanuget=warn"));
    let _ = tracing_subscriber::registry()
        .with(
            fmt::layer()
                .with_writer(std::io::stderr)
                .with_ansi(colour(std::io::stderr().is_terminal())),
        )
        .with(filter)
        .try_init();
}

/// Drive a bulk package migration from a source NuGet server into a local feed.
async fn run_migrate(config_path: Option<&str>, args: MigrateArgs) -> anyhow::Result<()> {
    init_tracing_quiet();

    let config = Config::load(config_path)?;
    tokio::fs::create_dir_all(&config.data_dir).await?;
    tokio::fs::create_dir_all(config.storage_path()).await?;

    let feeds = config.resolved_feeds()?;
    let feed = feeds.iter().find(|f| f.name == args.feed).ok_or_else(|| {
        anyhow::anyhow!(
            "feed '{}' is not configured (known feeds: {})",
            args.feed,
            feeds
                .iter()
                .map(|f| f.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )
    })?;

    let storage = FilesystemStorage::new(config.storage_path()).await?;
    let db = Arc::new(SqliteDatabase::connect(&config.database_path()).await?);

    // Temp files must share the package store's filesystem so indexing can move
    // each download into place with an atomic rename. Each run gets its own
    // directory, so cleaning up after one cannot delete the downloads of
    // another running at the same time.
    let temp_dir = config
        .storage_path()
        .join(".migrate")
        .join(uuid::Uuid::new_v4().to_string());
    tokio::fs::create_dir_all(&temp_dir).await?;

    let source = build_source_config(&args)?;
    let opts = MigrateOptions {
        concurrency: args.concurrency,
        include_prerelease: !args.skip_prerelease,
        // Only `--overwrite` replaces what the target has. Following the
        // feed's own policy re-downloaded everything on every re-run of a
        // feed that allows overwrites, and pushed each version through the
        // overwrite path.
        overwrite: if args.overwrite {
            OverwriteMode::Enabled
        } else {
            OverwriteMode::Disabled
        },
        dry_run: args.dry_run,
        quiet: false,
    };
    // One admission for every download of the run, held to the server's
    // reserve. A server may be running beside it: what that one's writes in
    // progress were promised is in its memory and out of reach, but what its
    // resumable uploads hold is in the database, and counts here too.
    let space = Arc::new(
        yanuget::space::SpaceGuard::new(&temp_dir, config.min_free_disk_bytes)
            .with_resumable(db.clone()),
    );

    let summary = yanuget::migrate::run_with_space(
        &storage,
        db.as_ref(),
        feed,
        source,
        opts,
        indicatif::ProgressDrawTarget::stderr(),
        space,
    )
    .await;

    // Best-effort cleanup of this run's scratch directory, however it ended.
    let _ = tokio::fs::remove_dir_all(&temp_dir).await;
    let summary = summary?;

    // Any failure is a non-zero exit, even when everything else got through —
    // a version, a package whose versions could not be listed, or a catalog
    // page. Scripts gate on it ("stop the old server once the copy is done"),
    // and a partial copy that exits 0 reads as a finished one. A re-run is
    // cheap: it skips what is already there and retries only what failed.
    if !summary.is_complete() {
        anyhow::bail!(
            "migration incomplete: {} failure(s) (listed above); re-run to retry them, \
             versions already migrated are skipped",
            summary.failures.len()
        );
    }
    Ok(())
}

/// Translate the CLI's source flags into a [`MirrorConfig`] the existing mirror
/// client knows how to authenticate against.
fn build_source_config(args: &MigrateArgs) -> anyhow::Result<MirrorConfig> {
    let mut headers = std::collections::BTreeMap::new();
    for raw in args.source_header.iter().filter(|h| !h.trim().is_empty()) {
        let (name, value) = raw
            .split_once(':')
            // The value is not echoed: it is likely a key.
            .ok_or_else(|| {
                anyhow::anyhow!("a --source-header has no ':'; write it as \"Name: Value\"")
            })?;
        headers.insert(name.trim().to_string(), value.trim().to_string());
    }
    let password = secret(
        "--source-password",
        &args.source_password,
        &args.source_password_file,
    )?;
    let token = secret(
        "--source-token",
        &args.source_token,
        &args.source_token_file,
    )?;
    let auth = MirrorAuthConfig {
        username: args.source_username.clone(),
        password,
        token,
        headers,
    };
    auth.validate()
        .map_err(|_| anyhow::anyhow!("give the source either a username and password (HTTP Basic) or a token (Bearer), not both; and no password without a username"))?;
    Ok(MirrorConfig {
        enabled: true,
        upstream: args.source.clone(),
        timeout_secs: args.timeout_secs,
        // A migration downloads without a whole-transfer deadline, and does
        // not use the read-through mirror's refresh bookkeeping.
        download_timeout_secs: 0,
        refresh_secs: 0,
        auth,
        // A migration is an operator running a command against a source they
        // chose, so a source on the private network is expected and allowed —
        // unlike the read-through mirror, which anonymous requests can trigger.
        allow_private_upstream: true,
        max_package_size_bytes: args.max_package_size_bytes,
        // A migration is meant to copy everything.
        max_versions_per_package: None,
        // The shell's `HTTP(S)_PROXY` applies, as it would to `curl`.
        proxy: None,
        ca_cert_path: args.source_ca_cert.clone(),
        // A migration is one run, not a server watching its upstream.
        probe_interval_secs: 0,
    })
}

/// A secret given directly (on the command line or in the environment) or
/// read from a file, but not both. A file's trailing newline is not part of
/// the secret.
fn secret(
    flag: &str,
    value: &Option<String>,
    file: &Option<std::path::PathBuf>,
) -> anyhow::Result<Option<String>> {
    match (value, file) {
        (Some(_), Some(_)) => {
            anyhow::bail!(
                "{flag} and {flag}-file both given (or {flag} set in the environment); use one"
            )
        }
        (Some(value), None) => Ok(Some(value.clone())),
        (None, Some(path)) => {
            let raw = std::fs::read_to_string(path)
                .map_err(|e| anyhow::anyhow!("{flag}-file {}: {e}", path.display()))?;
            Ok(Some(raw.trim_end_matches(['\r', '\n']).to_string()))
        }
        (None, None) => Ok(None),
    }
}

/// Resolve once the shutdown signal has been broadcast on `rx`.
/// The attached-files housekeeping: dropping resumable uploads that expired,
/// and — when an inbox is configured — importing what arrived over SSH.
fn spawn_file_tasks(
    config: &Arc<Config>,
    storage: &Arc<FilesystemStorage>,
    db: &Arc<SqliteDatabase>,
    space: &Arc<yanuget::space::SpaceGuard>,
    feeds: &[yanuget::config::ResolvedFeed],
    shutdown: &tokio::sync::watch::Receiver<bool>,
) -> Vec<tokio::task::JoinHandle<()>> {
    let mut tasks = Vec::new();
    if !config.files.enabled {
        return tasks;
    }
    let staging = space.dir().to_path_buf();

    // Expired uploads: once at startup, then every quarter hour.
    {
        let db = db.clone();
        let staging = staging.clone();
        let mut shutdown = shutdown.clone();
        tasks.push(tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(15 * 60));
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tokio::select! {
                    _ = tick.tick() => { web::sweep_expired_uploads(db.as_ref(), &staging).await; }
                    _ = shutdown.changed() => break,
                }
            }
        }));
    }

    let Some(inbox) = config.files.inbox_dir.clone() else {
        return tasks;
    };
    if let Err(e) = std::fs::create_dir_all(&inbox)
        .map_err(yanuget::Error::from)
        .and_then(|_| yanuget::inbox::check_location(&inbox, &config.storage_path()))
    {
        tracing::error!(inbox = %inbox.display(), error = %e, "file inbox disabled");
        return tasks;
    }
    let names: Vec<String> = feeds.iter().map(|f| f.name.clone()).collect();
    // The inbox holds no credentials: an approval in a feed that reviews what
    // it serves keeps the version's files as they are, as a push key must,
    // and a pending-only feed keeps those of a version approved anywhere.
    let reviewing: Vec<String> = feeds
        .iter()
        .filter(|f| {
            f.requires_approval || f.allow_overwrite == yanuget::config::OverwriteMode::PendingOnly
        })
        .map(|f| f.name.clone())
        .collect();
    let pending_only: Vec<String> = feeds
        .iter()
        .filter(|f| f.allow_overwrite == yanuget::config::OverwriteMode::PendingOnly)
        .map(|f| f.name.clone())
        .collect();
    let feed_extensions: std::collections::HashMap<String, Vec<String>> = feeds
        .iter()
        .map(|f| (f.name.clone(), f.allowed_extensions.clone()))
        .collect();
    for name in &names {
        let _ = std::fs::create_dir_all(inbox.join(name));
    }
    tracing::info!(inbox = %inbox.display(), every_secs = config.files.inbox_scan_secs, "file inbox enabled");
    let (config, storage, db, space) = (config.clone(), storage.clone(), db.clone(), space.clone());
    let mut shutdown = shutdown.clone();
    tasks.push(tokio::spawn(async move {
        let period = Duration::from_secs(config.files.inbox_scan_secs.max(5));
        let mut tick = tokio::time::interval(period);
        // A scan runs to the end, and an import in it copies and hashes the
        // whole file. The default `Burst` would follow a long one with every
        // tick it missed, back to back.
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                _ = tick.tick() => {}
                _ = shutdown.changed() => break,
            }
            // Like the retention sweep, a scan runs to completion rather than
            // being dropped half way through an import.
            let scan = yanuget::inbox::Inbox {
                dir: &inbox,
                storage: storage.as_ref(),
                db: db.as_ref(),
                files: &config.files,
                feed_extensions: &feed_extensions,
                max_file_size: config.max_file_size_bytes(),
                feeds: &names,
                pending_only: &pending_only,
                reviewing: &reviewing,
                space: &space,
            };
            let report = scan.scan().await;
            if report.imported + report.failed > 0 {
                tracing::info!(
                    imported = report.imported,
                    failed = report.failed,
                    "file inbox scanned"
                );
            }
            if *shutdown.borrow() {
                break;
            }
        }
    }));
    tasks
}

async fn wait_for_shutdown(mut rx: tokio::sync::watch::Receiver<bool>) {
    if *rx.borrow_and_update() {
        return;
    }
    let _ = rx.changed().await;
}

/// Wait for Ctrl-C (or SIGTERM on Unix) for graceful shutdown.
///
/// A handler that cannot be installed is logged and then simply never fires,
/// rather than panicking this task. Panicking here loses the whole shutdown
/// path: `shutdown_tx` is never sent, the server ignores SIGTERM for the rest
/// of its life, and the orchestrator falls through to SIGKILL — which is
/// exactly the case that leaves a half-written upload behind.
async fn shutdown_signal() {
    let ctrl_c = async {
        match tokio::signal::ctrl_c().await {
            Ok(()) => {}
            Err(e) => {
                tracing::error!(error = %e, "cannot listen for Ctrl-C; shutdown must come from SIGTERM");
                std::future::pending::<()>().await
            }
        }
    };

    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut sig) => {
                sig.recv().await;
            }
            Err(e) => {
                tracing::error!(error = %e, "cannot listen for SIGTERM; shutdown must come from Ctrl-C");
                std::future::pending::<()>().await
            }
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
    tracing::info!("shutting down");
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
    use std::path::Path;

    /// Resolve `feeds` (none: the implicit root feed) the way the server
    /// does, with `key` as the global push key.
    fn render_with(
        addr: SocketAddr,
        feeds: &[&str],
        key: Option<&str>,
        customize: impl FnOnce(&mut Config),
    ) -> String {
        let mut config = Config {
            data_dir: Path::new("/var/lib/yanuget").to_path_buf(),
            api_key: key.map(str::to_string),
            feeds: feeds
                .iter()
                .map(|name| yanuget::config::FeedConfig {
                    name: name.to_string(),
                    ..Default::default()
                })
                .collect(),
            ..Config::default()
        };
        customize(&mut config);
        let resolved = config.resolved_feeds().unwrap();
        banner("https", addr, &config, &resolved)
    }

    /// `L1-12`: `--help` says how a first start goes and where the
    /// documentation is.
    #[test]
    fn help_shows_the_first_start_and_the_docs() {
        use clap::CommandFactory;
        let help = Cli::command().render_long_help().to_string();
        assert!(help.contains("First start: YANUGET_API_KEY="), "{help}");
        assert!(help.contains("/docs/ on the running server"), "{help}");
        assert!(
            help.contains(concat!("tree/v", env!("CARGO_PKG_VERSION"), "/docs")),
            "{help}"
        );
    }

    fn render(addr: SocketAddr, feeds: &[&str], unauthenticated: bool) -> String {
        let key = (!unauthenticated).then_some("a-key-long-enough-for-anything-0123");
        render_with(addr, feeds, key, |_| {})
    }

    #[test]
    fn migrate_arguments_debug_without_their_secrets() {
        let cli = Cli::try_parse_from([
            "yanuget",
            "migrate",
            "--source",
            "https://ci:url-secret@old.example/v3/index.json?key=query-secret",
            "--source-username",
            "ci",
            "--source-password",
            "password-secret",
            "--source-header",
            "X-Feed-Key: header-secret",
        ])
        .unwrap();
        let shown = format!("{cli:?}");
        for secret in [
            "url-secret",
            "query-secret",
            "password-secret",
            "header-secret",
        ] {
            assert!(!shown.contains(secret), "{secret} in {shown}");
        }
        assert!(shown.contains("old.example"), "{shown}");
        assert!(shown.contains("X-Feed-Key"), "{shown}");
    }

    fn migrate_args(extra: &[&str]) -> MigrateArgs {
        let mut argv = vec![
            "yanuget",
            "migrate",
            "--source",
            "https://old.example/v3/index.json",
        ];
        argv.extend_from_slice(extra);
        match Cli::try_parse_from(argv).unwrap().command {
            Some(Command::Migrate(args)) => *args,
            _ => panic!("not a migrate command"),
        }
    }

    #[test]
    fn migrate_secrets_can_come_from_files() {
        let dir = tempfile::tempdir().unwrap();
        let token = dir.path().join("token");
        std::fs::write(&token, "tok-from-file\n").unwrap();
        let args = migrate_args(&["--source-token-file", token.to_str().unwrap()]);
        let source = build_source_config(&args).unwrap();
        assert_eq!(source.auth.token.as_deref(), Some("tok-from-file"));

        let password = dir.path().join("password");
        std::fs::write(&password, "pw\r\n").unwrap();
        let args = migrate_args(&[
            "--source-username",
            "ci",
            "--source-password-file",
            password.to_str().unwrap(),
        ]);
        assert_eq!(
            build_source_config(&args).unwrap().auth.password.as_deref(),
            Some("pw")
        );
    }

    #[test]
    fn conflicting_migrate_credentials_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("secret");
        std::fs::write(&file, "x").unwrap();
        let file = file.to_str().unwrap();
        for extra in [
            // A value and a file for the same secret.
            &["--source-token", "a", "--source-token-file", file][..],
            // Basic and Bearer both want `Authorization`.
            &["--source-username", "ci", "--source-token", "t"][..],
            // A header that is not "Name: Value".
            &["--source-header", "X-Feed-Key"][..],
        ] {
            assert!(
                build_source_config(&migrate_args(extra)).is_err(),
                "{extra:?} should be refused"
            );
        }
        let missing = migrate_args(&["--source-token-file", "/nonexistent/yanuget/token"]);
        assert!(build_source_config(&missing).is_err());
    }

    #[test]
    fn banner_shows_the_urls_a_client_needs() {
        let out = render(SocketAddr::from(([127, 0, 0, 1], 5000)), &[], false);
        assert!(
            out.contains("https://127.0.0.1:5000/v3/index.json"),
            "{out}"
        );
        assert!(out.contains("https://127.0.0.1:5000/docs/"), "{out}");
        assert!(out.contains(yanuget::VERSION), "{out}");
        assert!(out.contains("/var/lib/yanuget"), "{out}");
    }

    #[test]
    fn a_wildcard_bind_is_shown_as_a_url_that_works() {
        // `https://0.0.0.0:5000` is not something a client will accept, and
        // pasting it is the obvious thing to do with a printed URL.
        let v4 = render(
            SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 5000),
            &[],
            false,
        );
        assert!(v4.contains("https://localhost:5000/"), "{v4}");
        assert!(!v4.contains("0.0.0.0"), "{v4}");

        let v6 = render(
            SocketAddr::new(IpAddr::V6(Ipv6Addr::UNSPECIFIED), 5000),
            &[],
            false,
        );
        assert!(v6.contains("https://localhost:5000/"), "{v6}");
    }

    #[test]
    fn a_literal_ipv6_address_is_bracketed() {
        let addr = SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), 5000);
        let out = render(addr, &[], false);
        assert!(out.contains("https://[::1]:5000/v3/index.json"), "{out}");
    }

    #[test]
    fn every_feed_is_listed() {
        let out = render(
            SocketAddr::from(([127, 0, 0, 1], 5000)),
            &["dev", "stable"],
            false,
        );
        assert!(out.contains("dev, stable"), "{out}");
    }

    #[test]
    fn each_feed_gets_its_own_service_index_and_none_is_at_the_root() {
        // With `[[feeds]]` the root answers 404 for /v3/index.json; the
        // banner used to print exactly that URL.
        let out = render(
            SocketAddr::from(([127, 0, 0, 1], 5000)),
            &["dev", "stable"],
            false,
        );
        assert!(
            out.contains("https://127.0.0.1:5000/dev/v3/index.json"),
            "{out}"
        );
        assert!(
            out.contains("https://127.0.0.1:5000/stable/v3/index.json"),
            "{out}"
        );
        assert!(!out.contains(":5000/v3/index.json"), "{out}");
        // `T3-6`: the documentation is a feed's page too, and the root's
        // `/docs/` picks the feed, so that is the one address named.
        assert!(out.contains("https://127.0.0.1:5000/docs/"), "{out}");
        assert!(!out.contains("/dev/docs/"), "{out}");
        // With every feed read-gated the root has no `/docs/`.
        let gated = render_with(
            SocketAddr::from(([127, 0, 0, 1], 5000)),
            &["dev", "stable"],
            Some("a-key-long-enough-for-anything-0123"),
            |c| {
                for f in &mut c.feeds {
                    f.read_api_key = Some("a-read-key-long-enough-0123456789".into());
                }
            },
        );
        assert!(
            gated.contains("https://127.0.0.1:5000/dev/docs/"),
            "{gated}"
        );
    }

    #[test]
    fn the_banner_uses_base_url_when_set() {
        let out = render_with(
            SocketAddr::from(([0, 0, 0, 0], 5000)),
            &["internal"],
            Some("a-key-long-enough-for-anything-0123"),
            |c| c.base_url = Some("https://nuget.example.com/".into()),
        );
        assert!(
            out.contains("https://nuget.example.com/internal/v3/index.json"),
            "{out}"
        );
        assert!(!out.contains("localhost"), "{out}");
    }

    #[test]
    fn the_unauthenticated_warning_names_the_open_feeds() {
        let addr = SocketAddr::from(([127, 0, 0, 1], 5000));
        let out = render_with(addr, &["dev", "stable"], None, |c| {
            c.feeds[1].api_key = Some("a-key-long-enough-for-anything-0123".into());
        });
        assert!(
            out.contains(
                "No push key configured for dev \u{2014} push and delete are open to anyone who \
                 can reach the server.\n"
            ),
            "{out}"
        );
        // A single implicit feed has nothing to name.
        let single = render(addr, &[], true);
        assert!(
            single.contains("No push key configured \u{2014}"),
            "{single}"
        );
    }

    /// `D2-14`: the admin area is in the banner, for each feed that has one.
    #[test]
    fn the_banner_names_the_admin_area_where_there_is_one() {
        let addr = SocketAddr::from(([127, 0, 0, 1], 5000));
        let out = render_with(addr, &["dev", "stable"], None, |c| {
            c.feeds[1].admin_api_key = Some("an-admin-key-long-enough-0123456789".into());
        });
        assert!(
            out.contains("Admin          https://127.0.0.1:5000/stable/admin\n"),
            "{out}"
        );
        assert!(!out.contains("/dev/admin"), "{out}");
        let single = render_with(addr, &[], None, |c| {
            c.admin_api_key = Some("an-admin-key-long-enough-0123456789".into());
        });
        assert!(
            single.contains("https://127.0.0.1:5000/admin\n"),
            "{single}"
        );
        assert!(!render(addr, &[], false).contains("/admin"));
    }

    #[test]
    fn the_documentation_link_is_left_out_without_the_web_ui() {
        let out = render_with(SocketAddr::from(([127, 0, 0, 1], 5000)), &[], None, |c| {
            c.enable_web_ui = false
        });
        assert!(!out.contains("/docs/"), "{out}");
    }

    #[test]
    fn an_unauthenticated_feed_is_called_out() {
        let addr = SocketAddr::from(([127, 0, 0, 1], 5000));
        assert!(render(addr, &[], true).contains("No push key configured"));
        assert!(!render(addr, &[], false).contains("No push key configured"));
    }

    #[test]
    fn the_banner_carries_no_escape_codes_when_not_a_terminal() {
        // Tests capture stdout, so this exercises the non-terminal path — which
        // is also the one that ends up in `docker logs` and journald.
        let out = render(SocketAddr::from(([127, 0, 0, 1], 5000)), &[], true);
        assert!(!out.contains('\x1b'), "{out}");
    }

    #[test]
    fn the_reported_version_is_the_crate_version_plus_at_most_a_commit() {
        let rest = yanuget::VERSION
            .strip_prefix(env!("CARGO_PKG_VERSION"))
            .expect("starts with the crate version");
        if let Some(commit) = rest.strip_prefix('+') {
            assert!(
                commit.len() >= 7 && commit.chars().all(|c| c.is_ascii_hexdigit()),
                "{}",
                yanuget::VERSION
            );
        } else {
            assert_eq!(rest, "", "{}", yanuget::VERSION);
        }
        let cli = Cli::command().render_version();
        assert_eq!(cli.trim(), format!("yanuget {}", yanuget::VERSION));
    }

    #[test]
    fn the_healthcheck_follows_the_configured_port_and_scheme() {
        let config = Config {
            port: 8443,
            ..Config::default()
        };
        assert_eq!(
            healthcheck_url(&config),
            "https://127.0.0.1:8443/health/ready"
        );
        let config = Config {
            tls_enabled: false,
            ..config
        };
        assert_eq!(
            healthcheck_url(&config),
            "http://127.0.0.1:8443/health/ready"
        );
    }

    #[test]
    fn the_healthcheck_probes_loopback_for_a_wildcard_bind_and_the_address_otherwise() {
        let v6 = Config {
            host: IpAddr::V6(Ipv6Addr::UNSPECIFIED),
            ..Config::default()
        };
        assert_eq!(healthcheck_url(&v6), "https://[::1]:5000/health/ready");
        let bound = Config {
            host: IpAddr::V4(Ipv4Addr::new(10, 1, 2, 3)),
            ..Config::default()
        };
        assert_eq!(
            healthcheck_url(&bound),
            "https://10.1.2.3:5000/health/ready"
        );
    }

    fn plan(
        created: &str,
        backed_up: u64,
        live: (u64, u64),
        lost: &[&str],
        unreadable: Option<&str>,
    ) -> yanuget::backup::RestorePlan {
        yanuget::backup::RestorePlan {
            existing: vec!["/d/yanuget.db".into()],
            backup: yanuget::backup::Manifest {
                format: 1,
                yanuget_version: "0.11.0".into(),
                created: created.parse().unwrap(),
                packages: backed_up,
                files: 0,
                bytes: 0,
                missing: Vec::new(),
                tls: false,
            },
            live_versions: live.0,
            live_entries: live.1,
            lost: lost
                .iter()
                .map(|v| yanuget::backup::LostVersion {
                    feed: "dev".into(),
                    id: "Foo".into(),
                    version: v.to_string(),
                    kept_in: Vec::new(),
                })
                .collect(),
            unreadable: unreadable.map(str::to_string),
        }
    }

    /// `P2-3`: the prompt says how old the backup is and that what was done
    /// since is undone, also when no version is missing from it.
    #[test]
    fn the_restore_prompt_says_when_the_backup_is_from() {
        let now: jiff::Timestamp = "2026-12-29T15:53:30Z".parse().unwrap();
        let said = describe_restore_plan(&plan("2026-12-29T12:41:00Z", 4, (4, 4), &[], None), now);
        assert!(
            said.contains(
                "The backup is from 2026-12-29 12:41 UTC (3 h 12 min ago) and holds 4 package versions."
            ),
            "{said}"
        );
        assert!(
            said.contains("approvals, pins, disabled and promoted versions"),
            "{said}"
        );
        assert!(
            said.contains("The data directory holds 4 package versions; all of them are in the backup, and changes to them since the backup are lost."),
            "{said}"
        );
        assert!(!said.contains("goes back to its state"), "{said}");
        assert!(!said.contains("more than a week"), "{said}");

        let old = describe_restore_plan(&plan("2026-12-01T12:00:00Z", 4, (4, 4), &[], None), now);
        assert!(old.contains("(28 days 3 h ago)"), "{old}");
        assert!(old.contains("more than a week old"), "{old}");
    }

    /// `P2-4`: versions are counted as `backup` counts them; feed entries,
    /// which the lost list names, are counted apart.
    #[test]
    fn the_restore_prompt_counts_versions_as_backup_does() {
        let now: jiff::Timestamp = "2026-12-29T13:00:00Z".parse().unwrap();
        let said = describe_restore_plan(
            &plan("2026-12-29T12:41:00Z", 4, (5, 7), &["3.0.0"], None),
            now,
        );
        assert!(
            said.contains(
                "The data directory holds 5 package versions (7 feed entries); 1 feed entry is not in the backup and will be lost:\n  Foo 3.0.0 (dev)\n"
            ),
            "{said}"
        );
        let same = describe_restore_plan(
            &plan("2026-12-29T12:41:00Z", 1, (2, 2), &["3.0.0"], None),
            now,
        );
        assert!(
            same.contains(
                "The data directory holds 2 package versions; 1 is not in the backup and will be lost:"
            ),
            "{same}"
        );
    }

    /// `T2-1`: a live database that cannot be read is said so, not listed.
    #[test]
    fn the_restore_prompt_names_an_unreadable_database() {
        let now: jiff::Timestamp = "2026-12-29T13:00:00Z".parse().unwrap();
        let said = describe_restore_plan(
            &plan(
                "2026-12-29T12:41:00Z",
                4,
                (0, 0),
                &[],
                Some("file is not a database"),
            ),
            now,
        );
        assert!(
            said.contains("The live database could not be read (file is not a database); its versions cannot be listed, and everything in it is replaced, which is what a restore is for."),
            "{said}"
        );
        assert!(!said.contains("directory holds"), "{said}");
    }

    #[test]
    fn ages_are_said_in_two_units() {
        assert_eq!(describe_age(-5), "less than a minute");
        assert_eq!(describe_age(59), "less than a minute");
        assert_eq!(describe_age(60), "1 min");
        assert_eq!(describe_age(3600 + 120), "1 h 2 min");
        assert_eq!(describe_age(86_400 + 7200), "1 day 2 h");
    }
}
