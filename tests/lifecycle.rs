//! End-to-end tests of a version's life across feeds: who may claim an id,
//! what an overwrite keeps, and what retention may delete.

mod common;

use std::io::{Cursor, Write};
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;

use common::binary::{
    config_toml, feed_tables, server_command, server_exits, start_server, text, yanuget_command,
};
use yanuget::config::{Config, FeedConfig, OverwriteMode, RetentionConfig};
use yanuget::database::SqliteDatabase;
use yanuget::storage::FilesystemStorage;
use yanuget::web::{self, AppState, FeedMeta};
use zip::write::SimpleFileOptions;

const API_KEY: &str = "test-key";
const ADMIN_KEY: &str = "admin-key";

struct TestServer {
    base: String,
    client: reqwest::Client,
    shutdown: tokio::sync::oneshot::Sender<()>,
    serving: tokio::task::JoinHandle<()>,
    db: Arc<SqliteDatabase>,
    _dir: tempfile::TempDir,
}

impl TestServer {
    fn url(&self, path: &str) -> String {
        format!("{}{}", self.base, path)
    }

    /// Shut the server down and wait until it has, as an operator stops the
    /// service before an offline command: the database is closed too, so
    /// no pooled connection checkpoints into a file the test replaces next.
    async fn stop(self) {
        let Self {
            client,
            shutdown,
            serving,
            db,
            ..
        } = self;
        drop(client);
        let _ = shutdown.send(());
        serving.await.unwrap();
        db.close().await;
    }
}

async fn spawn_feeds(customize: impl FnOnce(&mut Config)) -> TestServer {
    let dir = tempfile::tempdir().unwrap();
    let mut config = Config {
        data_dir: dir.path().to_path_buf(),
        host: Ipv4Addr::LOCALHOST.into(),
        port: 0,
        tls_enabled: false,
        api_key: Some(API_KEY.into()),
        admin_api_key: Some(ADMIN_KEY.into()),
        ..Config::default()
    };
    customize(&mut config);

    let storage = Arc::new(FilesystemStorage::new(config.storage_path()).await.unwrap());
    let db = Arc::new(
        SqliteDatabase::connect(&config.database_path())
            .await
            .unwrap(),
    );
    let config = Arc::new(config);
    let feeds = config.resolved_feeds().unwrap();
    let meta = Arc::new(
        feeds
            .iter()
            .map(FeedMeta::from_resolved)
            .collect::<Vec<_>>(),
    );
    let space = Arc::new(yanuget::space::SpaceGuard::for_store(&config, db.clone()));
    let mut states = Vec::new();
    for f in &feeds {
        states.push(
            AppState::for_feed(
                storage.clone(),
                db.clone(),
                config.clone(),
                f,
                meta.clone(),
                space.clone(),
            )
            .await
            .unwrap(),
        );
    }
    let app = web::build_app(states);
    let listener = tokio::net::TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))
        .await
        .unwrap();
    let addr = listener.local_addr().unwrap();
    let (shutdown, stopped) = tokio::sync::oneshot::channel::<()>();
    let serving = tokio::spawn(async move {
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .with_graceful_shutdown(async move {
            let _ = stopped.await;
        })
        .await
        .unwrap();
    });
    TestServer {
        base: format!("http://{addr}"),
        client: common::client_builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap(),
        shutdown,
        serving,
        db,
        _dir: dir,
    }
}

fn feed(name: &str) -> FeedConfig {
    FeedConfig {
        name: name.into(),
        ..Default::default()
    }
}

fn build_nupkg(id: &str, version: &str, filler: &[u8]) -> Vec<u8> {
    let nuspec = format!(
        r#"<?xml version="1.0"?>
<package xmlns="http://schemas.microsoft.com/packaging/2013/05/nuspec.xsd">
  <metadata>
    <id>{id}</id>
    <version>{version}</version>
    <authors>Test Author</authors>
    <description>A lifecycle test package.</description>
  </metadata>
</package>"#
    );
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut zip = zip::ZipWriter::new(&mut cursor);
        let opts = SimpleFileOptions::default();
        zip.start_file(format!("{id}.nuspec"), opts).unwrap();
        zip.write_all(nuspec.as_bytes()).unwrap();
        zip.start_file("lib/net8.0/Lib.dll", opts).unwrap();
        zip.write_all(filler).unwrap();
        zip.finish().unwrap();
    }
    cursor.into_inner()
}

async fn push(server: &TestServer, prefix: &str, nupkg: Vec<u8>) -> reqwest::StatusCode {
    server
        .client
        .put(server.url(&format!("{prefix}/api/v2/package")))
        .header("X-NuGet-ApiKey", API_KEY)
        .body(nupkg)
        .send()
        .await
        .unwrap()
        .status()
}

async fn admin(server: &TestServer, path: &str) -> reqwest::StatusCode {
    let csrf = yanuget::auth::AdminAuth::new(Some(ADMIN_KEY.into()))
        .csrf_token()
        .unwrap();
    server
        .client
        .post(server.url(path))
        .basic_auth("admin", Some(ADMIN_KEY))
        .header("content-type", "application/x-www-form-urlencoded")
        .body(format!("_csrf={csrf}"))
        .send()
        .await
        .unwrap()
        .status()
}

/// The versions a NuGet client is offered from a feed's flat container.
async fn offered(server: &TestServer, prefix: &str, lower_id: &str) -> Vec<String> {
    let resp = server
        .client
        .get(server.url(&format!("{prefix}/v3/package/{lower_id}/index.json")))
        .send()
        .await
        .unwrap();
    if !resp.status().is_success() {
        return Vec::new();
    }
    let body: serde_json::Value = resp.json().await.unwrap();
    body["versions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect()
}

#[tokio::test]
async fn a_reserved_prefix_belongs_to_its_feed_alone() {
    let server = spawn_feeds(|c| {
        let mut internal = feed("internal");
        internal.reserved_id_prefixes = vec!["Contoso.".into()];
        c.feeds = vec![internal, feed("public")];
    })
    .await;
    let package = build_nupkg("Contoso.Utils", "1.0.0", b"ours");

    // Another feed cannot claim the name first...
    assert_eq!(
        push(&server, "/public", package.clone()).await,
        reqwest::StatusCode::FORBIDDEN
    );
    assert_eq!(
        push(&server, "/public", build_nupkg("contoso", "1.0.0", b"x")).await,
        reqwest::StatusCode::FORBIDDEN
    );
    // ...so the owner's push is not refused as a conflict.
    assert_eq!(
        push(&server, "/internal", package.clone()).await,
        reqwest::StatusCode::CREATED
    );
    assert_eq!(
        push(&server, "/public", package).await,
        reqwest::StatusCode::FORBIDDEN
    );
    // Other ids are unaffected.
    assert_eq!(
        push(
            &server,
            "/public",
            build_nupkg("ContosoFan.Utils", "1.0.0", b"x")
        )
        .await,
        reqwest::StatusCode::CREATED
    );
}

#[tokio::test]
async fn different_bytes_under_a_version_another_feed_holds_conflict() {
    let server = spawn_feeds(|c| c.feeds = vec![feed("one"), feed("two")]).await;
    assert_eq!(
        push(
            &server,
            "/one",
            build_nupkg("Shared.Pkg", "1.0.0", b"first")
        )
        .await,
        reqwest::StatusCode::CREATED
    );
    assert_eq!(
        push(
            &server,
            "/two",
            build_nupkg("Shared.Pkg", "1.0.0", b"second")
        )
        .await,
        reqwest::StatusCode::CONFLICT
    );
}

#[tokio::test]
async fn an_overwrite_does_not_undo_a_disable() {
    let server = spawn_feeds(|c| {
        let mut dev = feed("dev");
        dev.allow_overwrite = Some(OverwriteMode::Enabled);
        c.feeds = vec![dev];
    })
    .await;
    for v in ["1.0.0", "2.0.0"] {
        assert_eq!(
            push(&server, "/dev", build_nupkg("Broken.Pkg", v, b"first")).await,
            reqwest::StatusCode::CREATED
        );
    }
    assert_eq!(
        admin(&server, "/dev/admin/packages/broken.pkg/2.0.0/disable").await,
        reqwest::StatusCode::SEE_OTHER
    );
    assert_eq!(offered(&server, "/dev", "broken.pkg").await, ["1.0.0"]);

    // A rebuild pushed over the disabled version stays disabled.
    assert_eq!(
        push(
            &server,
            "/dev",
            build_nupkg("Broken.Pkg", "2.0.0", b"rebuilt")
        )
        .await,
        reqwest::StatusCode::CREATED
    );
    assert_eq!(offered(&server, "/dev", "broken.pkg").await, ["1.0.0"]);
}

#[tokio::test]
async fn pending_builds_do_not_prune_the_approved_version() {
    let server = spawn_feeds(|c| {
        let mut gated = feed("gated");
        gated.requires_approval = true;
        gated.retention = Some(RetentionConfig {
            enabled: true,
            prune_on_push: true,
            keep_latest_stable: Some(1),
            ..Default::default()
        });
        c.feeds = vec![gated];
    })
    .await;
    assert_eq!(
        push(&server, "/gated", build_nupkg("Ring.Pkg", "1.0.0", b"v1")).await,
        reqwest::StatusCode::CREATED
    );
    assert_eq!(
        admin(&server, "/gated/admin/packages/ring.pkg/1.0.0/approve").await,
        reqwest::StatusCode::SEE_OTHER
    );
    // Builds awaiting approval, each pushed with pruning on.
    for v in ["2.0.0", "3.0.0"] {
        assert_eq!(
            push(&server, "/gated", build_nupkg("Ring.Pkg", v, v.as_bytes())).await,
            reqwest::StatusCode::CREATED
        );
    }
    assert_eq!(offered(&server, "/gated", "ring.pkg").await, ["1.0.0"]);

    // Approving one makes it the newest servable version, and the next
    // push with pruning on may take the old one.
    assert_eq!(
        admin(&server, "/gated/admin/packages/ring.pkg/3.0.0/approve").await,
        reqwest::StatusCode::SEE_OTHER
    );
    assert_eq!(
        push(&server, "/gated", build_nupkg("Ring.Pkg", "4.0.0", b"v4")).await,
        reqwest::StatusCode::CREATED
    );
    assert_eq!(offered(&server, "/gated", "ring.pkg").await, ["3.0.0"]);
}

/// Run the real binary against a configuration with the feeds `feeds`, the
/// data directory `data` and the port `port`.
async fn yanuget(
    data: &std::path::Path,
    feeds: &[&str],
    port: u16,
    args: &[&str],
) -> std::process::Output {
    yanuget_with(data, &feed_tables(feeds), port, args).await
}

/// [`yanuget`] with the `[[feeds]]` tables written out.
async fn yanuget_with(
    data: &std::path::Path,
    feeds: &str,
    port: u16,
    args: &[&str],
) -> std::process::Output {
    let config = data.join("cli.toml");
    std::fs::write(&config, config_toml(data, port, feeds)).unwrap();
    yanuget_command()
        .arg("--config")
        .arg(&config)
        .args(args)
        .output()
        .await
        .unwrap()
}

/// A port where the CLI's probe for a running server gets no answer: bound
/// for the rest of the test, so no server another test starts can take it
/// meanwhile, and every connection is closed unread.
async fn silent_port() -> u16 {
    let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((conn, _)) = listener.accept().await {
            drop(conn);
        }
    });
    port
}

#[tokio::test]
async fn a_renamed_feed_gets_its_versions_back() {
    let data = tempfile::tempdir().unwrap();
    let path = data.path().to_path_buf();
    let before = spawn_feeds(|c| {
        c.data_dir = path.clone();
        c.feeds = vec![feed("old")];
    })
    .await;
    assert_eq!(
        push(&before, "/old", build_nupkg("Renamed.Pkg", "1.0.0", b"x")).await,
        reqwest::StatusCode::CREATED
    );
    let port: u16 = before.base.rsplit(':').next().unwrap().parse().unwrap();

    // Renamed in the configuration: the check says what was left behind.
    let free = silent_port().await;
    let check = yanuget(&path, &["new"], free, &["config", "check"]).await;
    assert!(check.status.success(), "{}", text(&check));
    // "ok", with the count of what it warned about (`P2-2`).
    let warned = text(&check)
        .lines()
        .filter(|l| l.starts_with("warning: "))
        .count();
    assert!(warned > 1, "{}", text(&check));
    assert!(
        text(&check).contains(&format!("configuration ok, with {warned} warnings")),
        "{}",
        text(&check)
    );
    assert!(
        text(&check).contains("warning: feed old is not configured"),
        "{}",
        text(&check)
    );

    // Not while a server answers on the configured port.
    let refused = yanuget(&path, &["new"], port, &["feeds", "rename", "old", "new"]).await;
    assert!(!refused.status.success());
    assert!(
        text(&refused).contains("a server answers"),
        "{}",
        text(&refused)
    );
    // Nor onto a name the configuration lacks, or away from one it has.
    let unknown = yanuget(&path, &["new"], free, &["feeds", "rename", "old", "newer"]).await;
    assert!(!unknown.status.success());
    let live = yanuget(&path, &["new"], free, &["feeds", "rename", "new", "old"]).await;
    assert!(!live.status.success());

    // A dry run only reads, so it may look while the server runs.
    let args = ["feeds", "rename", "old", "new", "--dry-run"];
    let dry = yanuget(&path, &["new"], free, &args).await;
    assert!(dry.status.success(), "{}", text(&dry));
    assert!(
        text(&dry).contains("Would move 1 version(s)"),
        "{}",
        text(&dry)
    );

    // Nor while a server holds the data lock, wherever it answers: in
    // another container on the same volume, say.
    before.stop().await;
    {
        let db = path.join("yanuget.db");
        let _held = yanuget::data_lock::DataLock::try_acquire(&db.to_string_lossy())
            .unwrap()
            .expect("the lock is free once the server stopped");
        let locked = yanuget(&path, &["new"], free, &["feeds", "rename", "old", "new"]).await;
        assert!(!locked.status.success());
        assert!(text(&locked).contains("is locked"), "{}", text(&locked));
    }
    let moved = yanuget(&path, &["new"], free, &["feeds", "rename", "old", "new"]).await;
    assert!(moved.status.success(), "{}", text(&moved));

    let after = spawn_feeds(|c| {
        c.data_dir = path.clone();
        c.feeds = vec![feed("new")];
    })
    .await;
    assert_eq!(offered(&after, "/new", "renamed.pkg").await, ["1.0.0"]);
    let check = yanuget(&path, &["new"], free, &["config", "check"]).await;
    assert!(
        !text(&check).contains("is not configured"),
        "{}",
        text(&check)
    );
}

#[tokio::test]
async fn removing_a_gone_feed_frees_what_only_it_held() {
    use yanuget::database::PackageDatabase;
    use yanuget::storage::PackageStorage;

    let data = tempfile::tempdir().unwrap();
    let path = data.path().to_path_buf();
    let server = spawn_feeds(|c| {
        c.data_dir = path.clone();
        c.feeds = vec![feed("gone"), feed("kept")];
    })
    .await;
    for prefix in ["/gone", "/kept"] {
        let status = push(&server, prefix, build_nupkg("Shared.Pkg", "1.0.0", b"s")).await;
        assert_eq!(status, reqwest::StatusCode::CREATED);
    }
    assert_eq!(
        push(&server, "/gone", build_nupkg("Only.Pkg", "1.0.0", b"o")).await,
        reqwest::StatusCode::CREATED
    );

    let free = silent_port().await;
    let unconfirmed = yanuget(&path, &["kept"], free, &["feeds", "remove", "gone"]).await;
    assert!(!unconfirmed.status.success());
    assert!(
        text(&unconfirmed).contains("--yes"),
        "{}",
        text(&unconfirmed)
    );
    let args = ["feeds", "remove", "gone", "--dry-run"];
    let dry = yanuget(&path, &["kept"], free, &args).await;
    assert!(
        text(&dry).contains("Would remove 2 version(s) from \"gone\", 1 of them"),
        "{}",
        text(&dry)
    );
    server.stop().await;
    let args = ["feeds", "remove", "gone", "--yes"];
    let removed = yanuget(&path, &["kept"], free, &args).await;
    assert!(removed.status.success(), "{}", text(&removed));

    let db = SqliteDatabase::connect(&path.join("yanuget.db").to_string_lossy())
        .await
        .unwrap();
    let v = yanuget::version::NuGetVersion::parse("1.0.0").unwrap();
    assert!(!db.package_data_exists("only.pkg", &v).await.unwrap());
    assert!(db.exists("kept", "shared.pkg", &v).await.unwrap());
    let stored = db.stored_feeds().await.unwrap();
    assert!(stored.iter().all(|f| f.name == "kept"), "{stored:?}");
    let storage = FilesystemStorage::new(path.join("packages")).await.unwrap();
    assert!(!storage.package_exists("only.pkg", "1.0.0").await);
    assert!(storage.package_exists("shared.pkg", "1.0.0").await);
}

/// `DEP-11`: a dry run opens the database read-only. Opened the way the
/// server does, it would migrate a database an older server still uses.
#[tokio::test]
async fn a_dry_run_does_not_migrate_the_database() {
    use sqlx::ConnectOptions;

    let data = tempfile::tempdir().unwrap();
    let path = data.path().to_path_buf();
    let server = spawn_feeds(|c| {
        c.data_dir = path.clone();
        c.min_free_disk_bytes = 0;
        c.feeds = vec![feed("gone")];
    })
    .await;
    assert_eq!(
        push(&server, "/gone", build_nupkg("Dry.Pkg", "1.0.0", b"d")).await,
        reqwest::StatusCode::CREATED
    );
    server.stop().await;
    // As a database of the release before the last schema step looks.
    let mut conn = sqlx::sqlite::SqliteConnectOptions::new()
        .filename(path.join("yanuget.db"))
        .connect()
        .await
        .unwrap();
    let version = "PRAGMA user_version";
    let older = sqlx::query_scalar::<_, i64>(version)
        .fetch_one(&mut conn)
        .await
        .unwrap()
        - 1;
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "PRAGMA user_version = {older}"
    )))
    .execute(&mut conn)
    .await
    .unwrap();

    let free = silent_port().await;
    for args in [
        &["feeds", "rename", "gone", "kept", "--dry-run"][..],
        &["feeds", "remove", "gone", "--dry-run"][..],
    ] {
        let dry = yanuget(&path, &["kept"], free, args).await;
        assert!(dry.status.success(), "{args:?}: {}", text(&dry));
        assert!(text(&dry).contains("1 version(s)"), "{}", text(&dry));
    }
    assert_eq!(
        sqlx::query_scalar::<_, i64>(version)
            .fetch_one(&mut conn)
            .await
            .unwrap(),
        older,
        "the dry runs left the schema as it was"
    );
}

/// `SEC-38`: a rename into a feed that requires approval does not carry the
/// approvals of an ungated feed across unasked.
#[tokio::test]
async fn a_rename_into_a_gated_feed_confirms_the_approvals_it_carries() {
    let data = tempfile::tempdir().unwrap();
    let path = data.path().to_path_buf();
    let server = spawn_feeds(|c| {
        c.data_dir = path.clone();
        c.min_free_disk_bytes = 0;
        c.feeds = vec![feed("staging")];
    })
    .await;
    assert_eq!(
        push(&server, "/staging", build_nupkg("Gate.Pkg", "1.0.0", b"g")).await,
        reqwest::StatusCode::CREATED
    );
    server.stop().await;
    let gated = "[[feeds]]\nname = 'prod'\nrequires_approval = true\n";
    let free = silent_port().await;
    let rename = |extra: &'static [&'static str]| {
        let mut args = vec!["feeds", "rename", "staging", "prod"];
        args.extend_from_slice(extra);
        let path = path.clone();
        async move { yanuget_with(&path, gated, free, &args).await }
    };

    let dry = rename(&["--dry-run"]).await;
    assert!(dry.status.success(), "{}", text(&dry));
    assert!(
        text(&dry).contains("1 approved, 0 pending"),
        "{}",
        text(&dry)
    );
    assert!(text(&dry).contains("--keep-approval"), "{}", text(&dry));
    let refused = rename(&[]).await;
    assert!(!refused.status.success());
    assert!(
        text(&refused).contains("requires approval"),
        "{}",
        text(&refused)
    );
    let held = rename(&["--hold-for-approval"]).await;
    assert!(held.status.success(), "{}", text(&held));

    let after = spawn_feeds(|c| {
        c.data_dir = path.clone();
        let mut prod = feed("prod");
        prod.requires_approval = true;
        c.feeds = vec![prod];
    })
    .await;
    assert!(
        offered(&after, "/prod", "gate.pkg").await.is_empty(),
        "pending until approved again"
    );
}

// ---------------------------------------------------------------------------
// The data lock, between a real server and the offline commands
// ---------------------------------------------------------------------------

/// The real binary serving `data`, on a port the system picked: killed when
/// dropped.
/// `COR-43`: a running server holds the data lock for as long as it runs, so
/// the offline commands refuse wherever it answers, and no second server
/// starts on the same data. The in-process harness above never takes the
/// lock; only the real binary shows that `run_server` does, and keeps it.
#[tokio::test]
async fn a_running_server_holds_the_data_lock() {
    let data = tempfile::tempdir().unwrap();
    let path = data.path().to_path_buf();
    // What a crashed run left in the staging directory, for the startup
    // sweep: once, whatever the number of feeds.
    let staging = path.join("packages").join(".uploads");
    std::fs::create_dir_all(&staging).unwrap();
    std::fs::write(staging.join("crashed.tmp"), b"left over").unwrap();
    std::fs::write(staging.join("0a1b2c.part"), b"a resumable upload").unwrap();

    let mut server = start_server(&path, &["old", "other"]).await;
    let client = common::client();
    let ready = client
        .get(format!("http://127.0.0.1:{}/health/ready", server.port))
        .send()
        .await
        .unwrap();
    assert!(ready.status().is_success());
    assert!(!staging.join("crashed.tmp").exists());
    assert!(staging.join("0a1b2c.part").exists());

    // Held, by a process that is up and answering: not taken and let go.
    let db = path.join("yanuget.db").to_string_lossy().into_owned();
    let busy = yanuget::data_lock::DataLock::try_acquire(&db);
    assert!(busy.is_err(), "the running server does not hold the lock");

    // The offline commands look at a port nothing answers on, as if the
    // server ran in another container on the same volume: only the lock can
    // tell them.
    let free = silent_port().await;
    let rename = yanuget(
        &path,
        &["new", "other"],
        free,
        &["feeds", "rename", "old", "new"],
    )
    .await;
    assert!(!rename.status.success());
    assert!(text(&rename).contains("is locked"), "{}", text(&rename));
    let backup = tempfile::tempdir().unwrap();
    let mut config = Config {
        data_dir: path.clone(),
        ..Config::default()
    };
    config.feeds = vec![feed("old"), feed("other")];
    yanuget::backup::backup(
        &config,
        backup.path(),
        indicatif::ProgressDrawTarget::hidden(),
    )
    .await
    .unwrap();
    let source = backup.path().to_string_lossy().into_owned();
    let restore = yanuget(
        &path,
        &["old", "other"],
        free,
        &["restore", &source, "--force", "--yes"],
    )
    .await;
    assert!(!restore.status.success());
    assert!(text(&restore).contains("is locked"), "{}", text(&restore));

    // Nor does a second server start on the same data, on a port of its own.
    let second = server_exits(server_command(&path, &["old", "other"])).await;
    assert!(!second.status.success());
    assert!(
        text(&second).contains("is another server running on it?"),
        "{}",
        text(&second)
    );
    // The first one is none the worse for it.
    let ready = client
        .get(format!("http://127.0.0.1:{}/health/ready", server.port))
        .send()
        .await
        .unwrap();
    assert!(ready.status().is_success());

    // Released with the process, however it ends.
    server.child.kill().await.unwrap();
    let free_again = yanuget::data_lock::DataLock::try_acquire(&db).unwrap();
    assert!(free_again.is_some());
}

/// `restore` writes the database and the store behind a server's back, so
/// it stops at a held lock even when nothing answers on the configured port.
#[tokio::test]
async fn restore_stops_while_the_data_lock_is_held() {
    let data = tempfile::tempdir().unwrap();
    let path = data.path().to_path_buf();
    let server = spawn_feeds(|c| {
        c.data_dir = path.clone();
        c.feeds = vec![feed("kept")];
    })
    .await;
    assert_eq!(
        push(&server, "/kept", build_nupkg("Backed.Up", "1.0.0", b"b")).await,
        reqwest::StatusCode::CREATED
    );
    let backup = tempfile::tempdir().unwrap();
    let mut config = Config {
        data_dir: path.clone(),
        ..Config::default()
    };
    config.feeds = vec![feed("kept")];
    yanuget::backup::backup(
        &config,
        backup.path(),
        indicatif::ProgressDrawTarget::hidden(),
    )
    .await
    .unwrap();
    // Pushed after the backup: a restore would take it away again.
    assert_eq!(
        push(&server, "/kept", build_nupkg("Backed.Up", "2.0.0", b"b")).await,
        reqwest::StatusCode::CREATED
    );
    server.stop().await;

    let free = silent_port().await;
    let source = backup.path().to_string_lossy().into_owned();
    let args = ["restore", source.as_str(), "--force"];
    let db = path.join("yanuget.db").to_string_lossy().into_owned();
    {
        let _held = yanuget::data_lock::DataLock::try_acquire(&db)
            .unwrap()
            .expect("the lock is free once the server stopped");
        let refused = yanuget(&path, &["kept"], free, &args).await;
        assert!(!refused.status.success());
        assert!(text(&refused).contains("is locked"), "{}", text(&refused));
        assert!(
            text(&refused).contains("stop it before restoring"),
            "{}",
            text(&refused)
        );
    }
    // Refused, it changed nothing.
    let untouched = spawn_feeds(|c| {
        c.data_dir = path.clone();
        c.feeds = vec![feed("kept")];
    })
    .await;
    assert_eq!(
        offered(&untouched, "/kept", "backed.up").await,
        ["1.0.0", "2.0.0"]
    );
    untouched.stop().await;

    // With the lock free, it names what the backup does not have, and
    // without a terminal to ask on it goes no further than that.
    let asked = yanuget(&path, &["kept"], free, &args).await;
    assert!(!asked.status.success(), "{}", text(&asked));
    let said = text(&asked);
    assert!(
        said.contains(
            "The data directory holds 2 package versions; 1 is not in the backup and will be lost:"
        ),
        "{said}"
    );
    assert!(said.contains("  Backed.Up 2.0.0 (kept)\n"), "{said}");
    assert!(said.contains("The backup is from "), "{said}");
    assert!(said.contains("--yes"), "{said}");
    assert!(!said.contains("1.0.0 (kept)"), "{said}");
    let still = spawn_feeds(|c| {
        c.data_dir = path.clone();
        c.feeds = vec![feed("kept")];
    })
    .await;
    assert_eq!(
        offered(&still, "/kept", "backed.up").await,
        ["1.0.0", "2.0.0"]
    );
    still.stop().await;

    // With --yes, the same command goes through.
    let confirmed = ["restore", source.as_str(), "--force", "--yes"];
    let restored = yanuget(&path, &["kept"], free, &confirmed).await;
    assert!(restored.status.success(), "{}", text(&restored));
    let after = spawn_feeds(|c| {
        c.data_dir = path.clone();
        c.feeds = vec![feed("kept")];
    })
    .await;
    assert_eq!(offered(&after, "/kept", "backed.up").await, ["1.0.0"]);
}

/// `T2-1`: a damaged or empty database is what a backup is restored over.
/// `restore --force` says it cannot list what it holds, and replaces it.
#[tokio::test]
async fn restore_replaces_a_database_it_cannot_read() {
    let data = tempfile::tempdir().unwrap();
    let path = data.path().to_path_buf();
    let server = spawn_feeds(|c| {
        c.data_dir = path.clone();
        c.feeds = vec![feed("kept")];
    })
    .await;
    assert_eq!(
        push(&server, "/kept", build_nupkg("Backed.Up", "1.0.0", b"b")).await,
        reqwest::StatusCode::CREATED
    );
    let backup = tempfile::tempdir().unwrap();
    let mut config = Config {
        data_dir: path.clone(),
        ..Config::default()
    };
    config.feeds = vec![feed("kept")];
    yanuget::backup::backup(
        &config,
        backup.path(),
        indicatif::ProgressDrawTarget::hidden(),
    )
    .await
    .unwrap();
    server.stop().await;

    let free = silent_port().await;
    let source = backup.path().to_string_lossy().into_owned();
    let db = path.join("yanuget.db");
    let garbage: Vec<u8> = (0..4096u32).map(|i| (i * 7919 % 251) as u8).collect();
    for (what, bytes) in [("garbage", garbage), ("empty", Vec::new())] {
        std::fs::write(&db, &bytes).unwrap();
        for sidecar in ["yanuget.db-wal", "yanuget.db-shm"] {
            let _ = std::fs::remove_file(path.join(sidecar));
        }
        // Asked first, like any restore over data.
        let asked = yanuget(&path, &["kept"], free, &["restore", &source, "--force"]).await;
        assert!(!asked.status.success(), "{what}: {}", text(&asked));
        let said = text(&asked);
        // `T3-5`: the cause once, without SQLite's chain around it.
        let cause = match what {
            "garbage" => "(file is not a database);",
            _ => "(no such table: feed_packages);",
        };
        assert!(
            said.contains(&format!("The live database could not be read {cause}")),
            "{what}: {said}"
        );
        assert!(said.contains("--yes"), "{what}: {said}");
        assert_eq!(std::fs::read(&db).unwrap(), bytes, "{what}: untouched");

        let restored = yanuget(
            &path,
            &["kept"],
            free,
            &["restore", &source, "--force", "--yes"],
        )
        .await;
        assert!(restored.status.success(), "{what}: {}", text(&restored));
        assert!(
            text(&restored).contains("(1 package version, "),
            "{what}: {}",
            text(&restored)
        );
        let after = spawn_feeds(|c| {
            c.data_dir = path.clone();
            c.feeds = vec![feed("kept")];
        })
        .await;
        assert_eq!(
            offered(&after, "/kept", "backed.up").await,
            ["1.0.0"],
            "{what}"
        );
        after.stop().await;
    }
}

/// The other direction: while an offline command holds the lock, a server
/// does not start on the data it is changing.
#[tokio::test]
async fn a_server_does_not_start_while_the_data_lock_is_held() {
    let data = tempfile::tempdir().unwrap();
    let path = data.path().to_path_buf();
    let db = path.join("yanuget.db").to_string_lossy().into_owned();
    {
        let _held = yanuget::data_lock::DataLock::try_acquire(&db)
            .unwrap()
            .expect("nothing else uses a new directory");
        let refused = server_exits(server_command(&path, &[])).await;
        assert!(!refused.status.success());
        let said = text(&refused);
        assert!(said.contains("is locked"), "{said}");
        assert!(said.contains("is another server running on it?"), "{said}");
        // It stopped before it touched anything.
        assert!(!path.join("yanuget.db").exists());
    }
    // The lock was all that kept it.
    let server = start_server(&path, &[]).await;
    assert!(path.join("yanuget.db").exists());
    drop(server);
}
