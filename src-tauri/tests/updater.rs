#![cfg(all(feature = "test-harness", unix))]
#![allow(clippy::unwrap_used, clippy::panic)]

#[path = "updater/install.rs"]
mod install;
#[path = "updater/loopback.rs"]
mod loopback;
#[path = "updater/rig.rs"]
mod rig;

use std::fs;
use std::net::TcpListener;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::Path;
use std::process::Command;
use std::sync::mpsc;
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use glintshot_app::setup::subscribe_system_events;
use glintshot_app::updater::{BoxFuture, InstallOutcome, UpdaterConfig, updater_config};
use glintshot_app::updater_transport::{
    InstallFailure, PluginTransport, ProgressSink, TransferLimits, UpdateTransport,
};
use glintshot_core::system::SystemEvent;
use glintshot_core::ui_port::ScheduledEvent;
use glintshot_core::ui_port::mock::{UiCall, UiMethod};
use glintshot_core::updater::{
    AfterInstall, CheckFailure, DownloadResult, InstallEnd, Offer, UpdaterEvent,
};
use serde_json::{Value, json};
use tauri::async_runtime::{block_on, spawn};
use tauri::test::MockRuntime;
use tauri_plugin_updater::UpdaterExt;

use loopback::{Loopback, Reply};
use rig::{ENDPOINT, Keys, PATIENCE, Rig, Site, archive_path, until};

const ARCHIVE: &[u8] = b"a new Glintshot";
const MINUTE: u64 = 60_000;
const HOUR: u64 = 60 * MINUTE;
const SHORT: Duration = Duration::from_millis(250);
const LEGACY_ARCHIVE: &str = "871f8709037cfd5e1ed023c9174786c5cd9cb344cc9ad841470bd76a710703007b507c66bd4d150bdb1f9f509dfc6b30ce32bf35b92bc3730394be262cbd7d53";

fn no_progress() -> ProgressSink {
    Arc::new(|_, _| {})
}

fn check(transport: &PluginTransport<MockRuntime>) -> Result<Option<Offer>, CheckFailure> {
    block_on(transport.check())
}

fn fetch(transport: &PluginTransport<MockRuntime>, version: &str) -> DownloadResult {
    check(transport).unwrap().unwrap();
    block_on(transport.download(version, no_progress()))
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

fn code(refused: Result<Value, Value>) -> String {
    refused.unwrap_err()["code"].as_str().unwrap().to_owned()
}

fn encoded(text: &str) -> Value {
    json!(STANDARD.encode(text))
}

#[test]
fn a_build_without_a_usable_configuration_has_no_updater() {
    let site = Site::new();
    let key = site.keys.public_text();
    let (comment, key) = key.split_once('\n').unwrap();
    let key = key.trim_end();
    let endpoint = site.server.url(ENDPOINT);
    let cases: [(&str, &str, Value); 14] = [
        ("empty key", "pubkey", json!("")),
        ("no base64", "pubkey", json!("not a key")),
        ("key line only", "pubkey", encoded(key)),
        ("bad key", "pubkey", encoded(&format!("{comment}\nRWQbad"))),
        (
            "three lines",
            "pubkey",
            encoded(&format!("{comment}\n{key}\n{key}")),
        ),
        ("key of another type", "pubkey", json!(7)),
        ("no endpoint", "endpoints", json!([])),
        ("endpoints missing", "endpoints", Value::Null),
        ("broken endpoint", "endpoints", json!(["nowhere"])),
        (
            "second endpoint of another scheme",
            "endpoints",
            json!([endpoint, "ftp://localhost/a"]),
        ),
        ("http", "dangerousInsecureTransportProtocol", json!(false)),
        ("unsigned version", "requireSignedVersion", json!(false)),
        (
            "signed version not asked for",
            "requireSignedVersion",
            Value::Null,
        ),
        ("a section the plugin refuses", "windows", json!("none")),
    ];
    let broken = cases.map(|(case, field, value)| {
        let mut config = site.config();
        config[field] = value;
        (case, Some(config))
    });
    for (case, config) in broken.into_iter().chain([("no section", None)]) {
        let rig = Rig::new(config);
        rig.start();
        assert_eq!(rig.view()["state"], "unconfigured", "{case}");
        assert!(rig.scheduler.scheduled().is_empty(), "{case}");
        assert!(!rig.app.handle().remove_plugin("updater"), "{case}");
        for cmd in ["updater_check", "updater_download", "updater_install"] {
            let refused = rig.invoke(cmd, json!({}));
            assert_eq!(code(refused), "updater-unconfigured", "{case} {cmd}");
        }
    }
    assert_eq!(site.server.connections(), 0);
}

#[test]
fn a_usable_configuration_starts_the_updater_with_one_timer_and_no_request() {
    let site = Site::new();
    let mut https = site.config();
    https["endpoints"] = json!(["https://localhost/owner/repo/latest.json"]);
    https
        .as_object_mut()
        .unwrap()
        .remove("dangerousInsecureTransportProtocol");
    for (config, https_only) in [(site.config(), false), (https, true)] {
        let rig = Rig::new(Some(config));
        assert_eq!(rig.view()["state"], "unconfigured");
        assert!(rig.scheduler.scheduled().is_empty());
        let config = updater_config(rig.app.config()).unwrap();
        assert_eq!(config.https_only, https_only);
        rig.start();
        assert_eq!(rig.view()["state"], "idle");
        let delays: Vec<u64> = rig
            .scheduler
            .scheduled()
            .iter()
            .map(|(ms, _)| *ms)
            .collect();
        assert_eq!(delays, [MINUTE]);
        assert!(rig.app.handle().remove_plugin("updater"));
    }
    assert_eq!(site.server.connections(), 0);
}

#[test]
fn only_a_bare_request_for_the_file_and_one_for_the_archive_are_sent() {
    let site = Site::new();
    site.offer("9.9.9", ARCHIVE);
    let rig = Rig::new(Some(site.config()));
    let transport = rig.transport(TransferLimits::default());
    assert_eq!(fetch(&transport, "9.9.9"), DownloadResult::Stored);
    let seen: Vec<(String, Vec<String>)> = site
        .server
        .requests()
        .into_iter()
        .map(|request| {
            let names = request.headers.into_iter().map(|(name, _)| name);
            (request.line, names.collect())
        })
        .collect();
    let names = ["accept", "host", "user-agent"].map(str::to_owned).to_vec();
    assert_eq!(
        seen,
        [ENDPOINT, &archive_path("9.9.9")]
            .map(|path| (format!("GET {path} HTTP/1.1"), names.clone()))
    );
    let agents = site.server.requests().into_iter().flat_map(|r| r.headers);
    for (name, value) in agents {
        assert!(name != "user-agent" || value == "tauri-plugin-updater/2.14.1");
    }
}

#[test]
fn a_redirect_is_followed_without_telling_where_it_came_from() {
    let site = Site::new();
    site.offer("9.9.9", ARCHIVE);
    let asset = "/assets/1";
    site.server.answer(
        &archive_path("9.9.9"),
        Reply::redirect(&site.server.url(asset)),
    );
    site.server.answer(asset, Reply::ok(ARCHIVE));
    let rig = Rig::new(Some(site.config()));
    let transport = rig.transport(TransferLimits::default());
    assert_eq!(fetch(&transport, "9.9.9"), DownloadResult::Stored);
    let last = site.server.requests().pop().unwrap();
    assert_eq!(last.line, format!("GET {asset} HTTP/1.1"));
    assert!(last.headers.iter().all(|(name, _)| name != "referer"));
}

#[test]
fn a_client_for_https_refuses_an_http_address() {
    let site = Site::new();
    site.offer("9.9.9", ARCHIVE);
    let rig = Rig::new(Some(site.config()));
    let config = UpdaterConfig {
        endpoint: site.server.url(ENDPOINT).parse().unwrap(),
        https_only: true,
    };
    let transport = rig.transport_for(config, TransferLimits::default());
    assert!(check(&transport).is_err());
    assert_eq!(site.server.connections(), 0);
}

#[test]
fn a_good_archive_is_stored_for_its_owner_only() {
    let site = Site::new();
    let archive = vec![7; 300_000];
    site.offer("9.9.9", &archive);
    let rig = Rig::new(Some(site.config()));
    let transport = rig.transport(TransferLimits::default());
    let offer = check(&transport).unwrap().unwrap();
    assert_eq!(offer.version, "9.9.9");
    assert_eq!(offer.notes.as_deref(), Some("Faster captures"));
    let steps = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&steps);
    let progress: ProgressSink = Arc::new(move |received, total| {
        sink.lock().unwrap().push((received, total));
    });
    assert_eq!(
        block_on(transport.download("9.9.9", progress)),
        DownloadResult::Stored
    );
    let steps = steps.lock().unwrap();
    assert!(steps.windows(2).all(|pair| pair[0].0 < pair[1].0));
    assert_eq!(steps.last(), Some(&(300_000, Some(300_000))));
    assert_eq!(
        (mode(&rig.archives()[0]), mode(&rig.updates())),
        (0o600, 0o700)
    );
    assert_eq!(
        transport.pending_archive(),
        Some(("9.9.9".to_owned(), archive))
    );
    transport.discard();
    assert!(rig.archives().is_empty());
    assert_eq!(transport.pending_archive(), None);
}

#[test]
fn an_archive_without_the_right_signature_never_reaches_the_disk() {
    let site = Site::new();
    let version = "9.9.9";
    let mut changed = ARCHIVE.to_vec();
    changed[3] ^= 1;
    let digest: Vec<u8> = (0..LEGACY_ARCHIVE.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&LEGACY_ARCHIVE[at..at + 2], 16).unwrap())
        .collect();
    let unhashed = {
        let hashed = site.keys.sign_version(b"legacy archive", version);
        let text = String::from_utf8(STANDARD.decode(hashed).unwrap()).unwrap();
        let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
        let mut signature = STANDARD.decode(&lines[1]).unwrap();
        signature[1] = b'd';
        lines[1] = STANDARD.encode(signature);
        STANDARD.encode(lines.join("\n"))
    };
    let good = site.keys.sign_version(ARCHIVE, version);
    let cases: [(&str, &[u8], String); 6] = [
        ("one byte changed", &changed, good),
        (
            "foreign key",
            ARCHIVE,
            Keys::new().sign_version(ARCHIVE, version),
        ),
        (
            "no version in the signature",
            ARCHIVE,
            site.keys.sign(ARCHIVE, "timestamp:1\tfile:app"),
        ),
        (
            "signed for another version",
            ARCHIVE,
            site.keys.sign_version(ARCHIVE, "9.9.8"),
        ),
        ("not prehashed", &digest, unhashed),
        ("no signature at all", ARCHIVE, "nonsense".to_owned()),
    ];
    let rig = Rig::new(Some(site.config()));
    let transport = rig.transport(TransferLimits::default());
    for (case, archive, signature) in cases {
        site.offer_signed(version, signature);
        site.server
            .answer(&archive_path(version), Reply::ok(archive));
        assert_eq!(
            fetch(&transport, version),
            DownloadResult::BadSignature,
            "{case}"
        );
        assert!(rig.archives().is_empty(), "{case}");
        assert_eq!(transport.pending_archive(), None, "{case}");
    }
}

#[test]
fn a_version_that_is_not_newer_or_not_for_this_system_is_no_update() {
    let site = Site::new();
    let rig = Rig::new(Some(site.config()));
    let transport = rig.transport(TransferLimits::default());
    for version in ["0.1.0", "0.0.9"] {
        site.offer(version, ARCHIVE);
        assert_eq!(check(&transport), Ok(None), "{version}");
    }
    let url = site.server.url(&archive_path("9.9.9"));
    let signature = site.keys.sign_version(ARCHIVE, "9.9.9");
    let entry = json!({"url": url, "signature": signature});
    site.announce_for("plan9-mips", "9.9.9", entry);
    assert_eq!(check(&transport), Ok(None));
}

#[test]
fn the_file_of_the_release_script_leads_to_an_installable_archive() {
    let site = Site::new();
    let folder = tempfile::tempdir().unwrap();
    let path = |name: &str| folder.path().join(name);
    let signature = site.keys.sign_version(ARCHIVE, "9.9.9");
    for name in ["Glintshot.app.tar.gz", "Glintshot_9.9.9_x64-setup.exe"] {
        let artifact = path("artifacts").join(name);
        fs::create_dir_all(artifact.parent().unwrap()).unwrap();
        fs::write(&artifact, ARCHIVE).unwrap();
        fs::write(artifact.with_added_extension("sig"), &signature).unwrap();
    }
    fs::write(path("notes.md"), "Faster captures\n").unwrap();
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../scripts/make-latest-json.mjs");
    let output = Command::new("node")
        .arg(script)
        .arg("--artifacts")
        .arg(path("artifacts"))
        .arg("--notes")
        .arg(path("notes.md"))
        .arg("--out")
        .arg(path("latest.json"))
        .args(["--version", "9.9.9", "--pub-date", "2026-12-14T10:00:00Z"])
        .args([
            "--base-url",
            "https://github.com/owner/repo/releases/download/v9.9.9",
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let latest = fs::read_to_string(path("latest.json"))
        .unwrap()
        .replace("https://github.com/", &site.server.url("/"));
    site.server.answer(ENDPOINT, Reply::ok(latest));
    site.server
        .answer(&archive_path("9.9.9"), Reply::ok(ARCHIVE));
    let rig = Rig::new(Some(site.config()));
    let transport = rig.transport(TransferLimits::default());
    let notes = check(&transport).unwrap().unwrap().notes;
    assert_eq!(notes.as_deref(), Some("Faster captures"));
    assert_eq!(fetch(&transport, "9.9.9"), DownloadResult::Stored);
}

#[test]
fn an_offer_outside_its_limits_is_refused() {
    let site = Site::new();
    let rig = Rig::new(Some(site.config()));
    let transport = rig.transport(TransferLimits::default());
    let signature = site.keys.sign_version(ARCHIVE, "9.9.9");
    let own = site.server.url(&archive_path("9.9.9"));
    let other_server = Loopback::start();
    let urls = [
        other_server.url(&archive_path("9.9.9")),
        own.replace("http://", "https://"),
        own.replace("127.0.0.1", "localhost"),
        own.replace("http://", "http://user@"),
        own.replace("http://", "http://user:secret@"),
        own.replace("/owner/", "/stranger/"),
        own.replace("/repo/", "/fork/"),
        own.replace("/releases/download/", "/releases/"),
        own.replace("/v9.9.9/", "/../../../fork/releases/download/v9.9.9/"),
    ];
    for url in urls {
        site.announce("9.9.9", json!({"url": url, "signature": signature}));
        assert_eq!(check(&transport), Err(CheckFailure::Invalid), "{url}");
    }
    for signature in [json!(""), Value::Null] {
        site.announce("9.9.9", json!({"url": own, "signature": signature}));
        assert_eq!(check(&transport), Err(CheckFailure::Invalid), "{signature}");
    }
    let long = format!("9.9.9-{}", "a".repeat(26));
    for (version, expected) in [
        (long.clone(), Ok(Some(long.clone()))),
        (format!("{long}a"), Err(CheckFailure::Invalid)),
    ] {
        let entry = json!({"url": own, "signature": signature});
        site.announce(&version, entry);
        let found = check(&transport).map(|offer| offer.map(|offer| offer.version));
        assert_eq!(found, expected, "{version}");
    }
    assert_eq!(other_server.connections(), 0);
}

#[test]
fn long_notes_are_cut() {
    let site = Site::new();
    let target = tauri_plugin_updater::target().unwrap();
    let url = site.server.url(&archive_path("9.9.9"));
    let latest = json!({
        "version": "9.9.9",
        "notes": "ş".repeat(5_000),
        "platforms": {target: {"url": url, "signature": "x"}},
    });
    site.server.answer(ENDPOINT, Reply::ok(latest.to_string()));
    let rig = Rig::new(Some(site.config()));
    let transport = rig.transport(TransferLimits::default());
    let offer = check(&transport).unwrap().unwrap();
    assert_eq!(offer.notes.unwrap(), "ş".repeat(2_000));
}

#[test]
fn an_archive_over_the_limit_is_given_up() {
    let site = Site::new();
    let path = archive_path("9.9.9");
    let allowed = vec![7; 200_000];
    let too_large = vec![7; 200_001];
    let cases = [
        (&allowed, Reply::ok(&*allowed), DownloadResult::Stored),
        (&too_large, Reply::ok(&*too_large), DownloadResult::Failed),
        (
            &too_large,
            Reply::ok_without_length(&*too_large),
            DownloadResult::Failed,
        ),
        (
            &too_large,
            Reply::stalled(200_001, b"first bytes"),
            DownloadResult::Failed,
        ),
    ];
    for (archive, reply, expected) in cases {
        let rig = Rig::new(Some(site.config()));
        let limits = TransferLimits {
            archive_bytes: 200_000,
            ..TransferLimits::default()
        };
        let transport = rig.transport(limits);
        site.offer("9.9.9", archive);
        site.server.answer(&path, reply);
        let started = Instant::now();
        assert_eq!(fetch(&transport, "9.9.9"), expected);
        assert!(started.elapsed() < PATIENCE);
        let stored = usize::from(expected == DownloadResult::Stored);
        assert_eq!(rig.archives().len(), stored);
    }
    assert_eq!(TransferLimits::default().archive_bytes, 100 * 1024 * 1024);
}

fn refusing_address() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    format!("http://{}", listener.local_addr().unwrap())
}

#[test]
fn every_failed_check_has_its_kind() {
    let site = Site::new();
    let rig = Rig::new(Some(site.config()));
    let limits = TransferLimits {
        check: SHORT,
        ..TransferLimits::default()
    };
    let transport = rig.transport(limits);
    let bad_version = json!({"version": "9.9", "platforms": {}}).to_string();
    let cases = [
        ("404", Reply::status("404 Not Found"), CheckFailure::Server),
        ("500", Reply::status("500 Oops"), CheckFailure::Server),
        (
            "cut",
            Reply::broken_off(500, "{\"a\""),
            CheckFailure::Server,
        ),
        ("broken", Reply::ok("{oops"), CheckFailure::Invalid),
        ("version", Reply::ok(bad_version), CheckFailure::Invalid),
        ("silence", Reply::silent(), CheckFailure::Offline),
    ];
    for (case, reply, expected) in cases {
        site.server.answer(ENDPOINT, reply);
        assert_eq!(check(&transport), Err(expected), "{case}");
    }
    let mut config = site.config();
    config["endpoints"] = json!([refusing_address() + ENDPOINT]);
    let rig = Rig::new(Some(config));
    let transport = rig.transport(TransferLimits::default());
    assert_eq!(check(&transport), Err(CheckFailure::Offline));
}

#[test]
fn a_download_that_breaks_stalls_or_drips_ends_without_a_file() {
    let site = Site::new();
    site.offer("9.9.9", ARCHIVE);
    let path = archive_path("9.9.9");
    let patient = TransferLimits::default();
    let no_stall = TransferLimits {
        stall: SHORT,
        ..patient
    };
    let bounded = TransferLimits {
        download: SHORT,
        ..patient
    };
    let drip = Reply::dripping(vec![7; 2_000], Duration::from_millis(20));
    let cases = [
        ("500", patient, Reply::status("500 Oops")),
        ("cut", patient, Reply::broken_off(15, &ARCHIVE[..7])),
        ("stall", no_stall, Reply::stalled(15, &ARCHIVE[..7])),
        ("drip", bounded, drip),
    ];
    for (case, limits, reply) in cases {
        let rig = Rig::new(Some(site.config()));
        let transport = rig.transport(limits);
        site.server.answer(&path, reply);
        let started = Instant::now();
        assert_eq!(fetch(&transport, "9.9.9"), DownloadResult::Failed, "{case}");
        assert!(started.elapsed() < PATIENCE, "{case}");
        assert!(rig.archives().is_empty(), "{case}");
    }
}

#[test]
fn the_plugin_sets_no_limit_for_a_download_and_we_do() {
    let site = Site::new();
    site.offer("9.9.9", ARCHIVE);
    let rig = Rig::new(Some(site.config()));
    rig.transport(TransferLimits::default());
    let updater = rig.app.updater_builder().timeout(SHORT).build().unwrap();
    let update = block_on(updater.check()).unwrap().unwrap();
    assert_eq!(update.timeout, None);
    assert_eq!(
        TransferLimits::default(),
        TransferLimits {
            check: Duration::from_secs(15),
            connect: Duration::from_secs(10),
            stall: Duration::from_secs(60),
            download: Duration::from_secs(30 * 60),
            archive_bytes: 100 << 20,
        }
    );
}

#[test]
fn a_waiting_archive_stays_installable_until_a_newer_one_is_stored() {
    let site = Site::new();
    site.offer("9.9.8", b"the first update");
    let rig = Rig::new(Some(site.config()));
    let transport = rig.transport(TransferLimits::default());
    assert_eq!(fetch(&transport, "9.9.8"), DownloadResult::Stored);
    let first = Some(("9.9.8".to_owned(), b"the first update".to_vec()));

    site.server.answer(ENDPOINT, Reply::status("500 Oops"));
    assert_eq!(check(&transport), Err(CheckFailure::Server));
    assert_eq!(transport.pending_archive(), first);

    site.offer("9.9.9", ARCHIVE);
    site.server
        .answer(&archive_path("9.9.9"), Reply::ok("something else"));
    assert_eq!(fetch(&transport, "9.9.9"), DownloadResult::BadSignature);
    assert_eq!(transport.pending_archive(), first);

    site.offer("9.9.9", ARCHIVE);
    assert_eq!(fetch(&transport, "9.9.9"), DownloadResult::Stored);
    assert_eq!(
        transport.pending_archive(),
        Some(("9.9.9".to_owned(), ARCHIVE.to_vec()))
    );
    assert_eq!(rig.archives().len(), 1);
}

#[test]
fn a_changed_archive_on_the_disk_is_not_installable() {
    let site = Site::new();
    site.offer("9.9.9", ARCHIVE);
    let rig = Rig::new(Some(site.config()));
    let transport = rig.transport(TransferLimits::default());
    assert_eq!(fetch(&transport, "9.9.9"), DownloadResult::Stored);
    fs::write(&rig.archives()[0], b"something else").unwrap();
    assert_eq!(transport.pending_archive(), None);
}

#[test]
fn an_archive_is_verified_again_before_it_replaces_the_app() {
    type Harm = fn(&Path);
    let cases: [(&str, Harm, InstallFailure); 4] = [
        (
            "changed",
            |archive| fs::write(archive, b"something else").unwrap(),
            InstallFailure::Signature,
        ),
        (
            "missing",
            |archive| fs::remove_file(archive).unwrap(),
            InstallFailure::ArchiveMissing,
        ),
        (
            "over 100 MB",
            |archive| {
                let file = fs::OpenOptions::new().write(true).open(archive).unwrap();
                file.set_len((100 << 20) + 1).unwrap();
            },
            InstallFailure::ArchiveMissing,
        ),
        ("verified, but no app", |_| {}, InstallFailure::Replace),
    ];
    let program = std::env::current_exe().unwrap();
    let folder = fs::metadata(program.parent().unwrap()).unwrap().ino();
    for (case, harm, expected) in cases {
        let site = Site::new();
        site.offer("9.9.9", ARCHIVE);
        let rig = Rig::new(Some(site.config()));
        let transport = rig.transport(TransferLimits::default());
        assert_eq!(fetch(&transport, "9.9.9"), DownloadResult::Stored);
        harm(&rig.archives()[0]);
        for then in [AfterInstall::Exit, AfterInstall::Restart] {
            let failure = transport.install(then).unwrap_err();
            let gone = InstallFailure::ArchiveMissing;
            let expected = if then == AfterInstall::Exit {
                expected
            } else {
                gone
            };
            assert_eq!(failure, expected, "{case}");
            assert!(rig.archives().is_empty(), "{case}");
        }
        let after = fs::metadata(program.parent().unwrap()).unwrap().ino();
        assert_eq!(after, folder, "{case}");
    }
}

#[test]
fn an_archive_that_was_given_up_while_it_was_written_is_removed() {
    let site = Site::new();
    site.offer("9.9.9", ARCHIVE);
    let rig = Rig::new(Some(site.config()));
    let transport = Arc::new(rig.transport(TransferLimits::default()));
    check(&transport).unwrap().unwrap();
    let (writing, is_writing) = mpsc::channel();
    let (go_on, may_go_on) = mpsc::channel::<()>();
    rig.fs.before_archive(move || {
        writing.send(()).unwrap();
        may_go_on.recv().unwrap();
    });
    let receiver = Arc::clone(&transport);
    let download = spawn(async move { receiver.download("9.9.9", no_progress()).await });
    is_writing.recv_timeout(PATIENCE).unwrap();
    download.abort();
    assert!(block_on(download).is_err());
    go_on.send(()).unwrap();
    until("the archive is written", || rig.updates().exists());
    until("the archive is removed", || rig.archives().is_empty());
    std::thread::sleep(Duration::from_millis(50));
    assert!(rig.archives().is_empty());
    assert_eq!(transport.pending_archive(), None);
}

#[test]
fn an_archive_that_arrives_during_an_install_is_not_kept() {
    let site = Site::new();
    site.offer("9.9.8", ARCHIVE);
    let rig = Rig::new(Some(site.config()));
    let transport = Arc::new(rig.transport(TransferLimits::default()));
    assert_eq!(fetch(&transport, "9.9.8"), DownloadResult::Stored);
    site.offer("9.9.9", ARCHIVE);
    let installer = Arc::clone(&transport);
    rig.fs.before_archive(move || {
        let failure = installer.install(AfterInstall::Exit);
        assert_eq!(failure, Err(InstallFailure::Replace));
    });
    assert_eq!(fetch(&transport, "9.9.9"), DownloadResult::Failed);
    assert_eq!(transport.pending_archive(), None);
    assert!(rig.archives().is_empty());
}

#[test]
fn an_archive_that_cannot_be_stored_is_a_failed_download() {
    let site = Site::new();
    site.offer("9.9.9", ARCHIVE);
    let rig = Rig::new(Some(site.config()));
    let transport = rig.transport(TransferLimits::default());
    let foreign = tempfile::tempdir().unwrap();
    symlink(foreign.path(), rig.updates()).unwrap();
    assert_eq!(fetch(&transport, "9.9.9"), DownloadResult::Failed);
    assert_eq!(fs::read_dir(foreign.path()).unwrap().count(), 0);
}

#[test]
fn an_update_is_found_fetched_and_shown_without_a_question() {
    let site = Site::new();
    let archive = vec![7; 3_000_000];
    site.offer("9.9.9", &archive);
    let rig = Rig::new(Some(site.config()));
    let transport = rig.start_writable();
    let before = rig.ui.calls().len();
    rig.pass(MINUTE - 1);
    assert_eq!(site.server.connections(), 0);
    rig.start();
    rig.pass(1);
    rig.state()
        .updater
        .tell(UpdaterEvent::TimerFired { generation: 1 });
    let ready = rig.until_state("ready");
    assert_eq!(ready["version"], "9.9.9");
    assert_eq!(ready["installsOnQuit"], true);
    assert_eq!(ready["lastCheck"], json!(1_800_000_060_000_u64));
    assert_eq!((site.checks(), site.downloads("9.9.9")), (1, 1));
    assert_eq!(transport.pending_archive().unwrap().1.len(), archive.len());
    let stored = rig.state().app_state.snapshot().last_update_check;
    assert_eq!(stored, Some(1_800_000_060_000));

    until("the last view is shown", || {
        rig.shown().last() == Some(&ready)
    });
    let shown = rig.shown();
    assert!(shown.windows(2).all(|pair| pair[0] != pair[1]));
    assert!(rig.has_update_row());
    let percents: Vec<u64> = shown
        .iter()
        .filter_map(|view| view["percent"].as_u64())
        .collect();
    assert!(percents.len() > 1 && percents.is_sorted_by(|a, b| a < b));
    until("the tray is refreshed", || rig.ui.calls().len() > before);
    assert_eq!(rig.ui.calls()[before..], [UiCall::RefreshTray]);
}

#[test]
fn an_app_that_cannot_replace_itself_only_learns_the_version() {
    let site = Site::new();
    site.offer("9.9.9", ARCHIVE);
    let rig = Rig::new(Some(site.config()));
    rig.start();
    rig.pass(MINUTE);
    let view = rig.until_state("manual-only");
    assert_eq!(view["version"], "9.9.9");
    assert_eq!(site.server.connections(), 1);
    assert_eq!(rig.ui.calls(), []);
}

#[test]
fn nothing_is_asked_for_while_automatic_checks_are_off() {
    let site = Site::new();
    site.offer("9.9.9", ARCHIVE);
    let rig = Rig::new(Some(site.config()));
    rig.start_writable();
    rig.switch("setAutoCheck", false);
    for _ in 0..72 {
        rig.pass(HOUR);
    }
    assert_eq!(site.server.connections(), 0);
    rig.invoke("updater_check", json!({})).unwrap();
    let view = rig.until_state("ready");
    assert_eq!(view["installsOnQuit"], false);
    assert_eq!(site.checks(), 1);
}

#[test]
fn each_switch_ends_a_running_automatic_download_at_once() {
    for switch in ["setAutoCheck", "setAutoDownload"] {
        let site = Site::new();
        site.offer("9.9.9", ARCHIVE);
        let path = archive_path("9.9.9");
        site.server.answer(&path, Reply::stalled(15, &ARCHIVE[..7]));
        let rig = Rig::new(Some(site.config()));
        rig.start_writable();
        rig.pass(MINUTE);
        until("the archive is asked for", || site.downloads("9.9.9") == 1);
        rig.until_state("downloading");
        let switched_off = Instant::now();
        rig.switch(switch, false);
        let closed = site.server.closed_at(&path, PATIENCE);
        let took = closed.saturating_duration_since(switched_off);
        assert!(took <= Duration::from_secs(1), "{switch} {took:?}");
        let view = rig.until_state("available");
        assert_eq!(view["version"], "9.9.9");
        assert!(rig.archives().is_empty());

        site.offer("9.9.9", ARCHIVE);
        rig.invoke("updater_download", json!({})).unwrap();
        rig.until_state("ready");
    }
}

#[test]
fn turning_checks_off_ends_a_running_automatic_check() {
    let site = Site::new();
    site.server.answer(ENDPOINT, Reply::silent());
    let rig = Rig::new(Some(site.config()));
    rig.start_writable();
    rig.pass(MINUTE);
    until("the file is asked for", || site.checks() == 1);
    let switched_off = Instant::now();
    rig.switch("setAutoCheck", false);
    let closed = site.server.closed_at(ENDPOINT, PATIENCE);
    assert!(closed.saturating_duration_since(switched_off) <= Duration::from_secs(1));
    assert_eq!(rig.until_state("idle")["lastCheck"], Value::Null);
}

#[test]
fn a_download_of_the_button_goes_on_when_the_switches_go_off() {
    let site = Site::new();
    site.offer("9.9.9", ARCHIVE);
    let drip = Reply::dripping(ARCHIVE, Duration::from_millis(40));
    site.server.answer(&archive_path("9.9.9"), drip);
    let rig = Rig::new(Some(site.config()));
    rig.switch("setAutoDownload", false);
    rig.start_writable();
    rig.pass(MINUTE);
    rig.until_state("available");
    assert_eq!(site.downloads("9.9.9"), 0);
    let view = rig.invoke("updater_download", json!({})).unwrap();
    assert_eq!(view["state"], "downloading");
    rig.switch("setAutoCheck", false);
    assert_eq!(rig.view()["state"], "downloading");
    rig.until_state("ready");
    assert_eq!(site.downloads("9.9.9"), 1);
}

#[test]
fn a_version_with_a_bad_signature_is_fetched_once() {
    let site = Site::new();
    site.offer("9.9.9", ARCHIVE);
    site.server
        .answer(&archive_path("9.9.9"), Reply::ok("something else"));
    let rig = Rig::new(Some(site.config()));
    rig.start_writable();
    rig.pass(MINUTE);
    let view = rig.until_state("signature-invalid");
    assert_eq!(view["problemVersion"], "9.9.9");
    rig.invoke("updater_check", json!({})).unwrap();
    until("the second check", || site.checks() == 2);
    rig.until_state("signature-invalid");
    assert_eq!(site.downloads("9.9.9"), 1);
    assert!(rig.archives().is_empty());
    assert_eq!(rig.ui.calls(), []);
}

#[test]
fn a_failed_check_is_repeated_after_one_and_six_hours_without_a_message() {
    let site = Site::new();
    let rig = Rig::new(Some(site.config()));
    rig.start_writable();
    rig.pass(MINUTE);
    for (checks, wait) in [(1, HOUR), (2, 6 * HOUR), (3, 24 * HOUR)] {
        let view = rig.until_state("check-failed");
        assert_eq!(view["problem"], "server");
        until("the next timer", || rig.scheduler.scheduled().len() == 1);
        assert_eq!(rig.scheduler.scheduled()[0].0, wait);
        assert_eq!(site.checks(), checks);
        rig.pass(wait);
        until("the next check", || site.checks() == checks + 1);
        until("its end", || !rig.scheduler.scheduled().is_empty());
    }
    assert_eq!(rig.ui.calls(), []);
}

#[test]
fn the_last_check_is_respected_after_a_restart() {
    let site = Site::new();
    let rig = Rig::new(Some(site.config()));
    rig.state()
        .app_state
        .update(|state| state.last_update_check = Some(1_800_000_000_000 - HOUR))
        .unwrap();
    rig.start_writable();
    assert_eq!(rig.view()["lastCheck"], json!(1_800_000_000_000_u64 - HOUR));
    assert_eq!(rig.scheduler.scheduled()[0].0, 23 * HOUR);
}

#[test]
fn a_last_check_that_cannot_be_stored_still_counts() {
    let site = Site::new();
    let rig = Rig::new(Some(site.config()));
    rig.start_writable();
    let data = rig.dir.path().join("data");
    fs::set_permissions(&data, fs::Permissions::from_mode(0o500)).unwrap();
    rig.pass(MINUTE);
    let view = rig.until_state("check-failed");
    fs::set_permissions(&data, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(view["lastCheck"], json!(1_800_000_060_000_u64));
    let stored = fs::read_to_string(rig.state().paths.state.clone()).unwrap();
    assert!(!stored.contains("1800000060000"));
}

#[test]
fn a_capture_holds_everything_back_until_it_is_over() {
    let site = Site::new();
    site.offer("9.9.9", ARCHIVE);
    let rig = Rig::new(Some(site.config()));
    rig.start_writable();
    rig.start_capture();
    rig.clock.advance(MINUTE);
    let timers: Vec<(u64, ScheduledEvent)> = rig.scheduler.scheduled();
    assert!(
        timers
            .iter()
            .any(|(_, event)| matches!(event, ScheduledEvent::Updater { .. }))
    );
    rig.state()
        .updater
        .tell(UpdaterEvent::TimerFired { generation: 1 });
    let refused = rig.invoke("updater_check", json!({}));
    assert_eq!(code(refused), "updater-busy");
    assert_eq!(site.server.connections(), 0);
    rig.cancel_capture();
    rig.until_state("ready");
}

#[test]
fn a_running_download_shows_nothing_during_a_capture() {
    let site = Site::new();
    site.offer("9.9.9", ARCHIVE);
    let drip = Reply::dripping(ARCHIVE, Duration::from_millis(40));
    site.server.answer(&archive_path("9.9.9"), drip);
    let rig = Rig::new(Some(site.config()));
    let transport = rig.start_writable();
    rig.pass(MINUTE);
    rig.until_state("downloading");
    rig.start_capture();
    let (shown, calls) = (rig.shown().len(), rig.ui.calls().len());
    until("the archive is stored", || {
        transport.pending_archive().is_some()
    });
    std::thread::sleep(Duration::from_millis(50));
    let already_on_its_way = 1;
    assert!(rig.shown().len() <= shown + already_on_its_way);
    assert_eq!(rig.ui.calls().len(), calls);
    assert_eq!(rig.view()["state"], "downloading");
    let refreshes = rig.ui.count(UiMethod::RefreshTray);
    rig.cancel_capture();
    until("the update is shown", || {
        rig.shown()
            .last()
            .is_some_and(|view| view["state"] == "ready")
    });
    until("the tray is refreshed", || {
        rig.ui.count(UiMethod::RefreshTray) > refreshes
    });
}

#[test]
fn a_check_that_ends_during_a_capture_is_shown_after_it() {
    let site = Site::new();
    let drip = Reply::dripping("{oops", Duration::from_millis(60));
    site.server.answer(ENDPOINT, drip);
    let rig = Rig::new(Some(site.config()));
    rig.start_writable();
    rig.pass(MINUTE);
    let is_last = |state: &str| {
        rig.shown()
            .last()
            .is_some_and(|view| view["state"] == state)
    };
    until("the check is shown", || is_last("checking"));
    rig.start_capture();
    let shown = rig.shown().len();
    until("the check has ended", || {
        let state = rig.state().app_state.snapshot();
        state.last_update_check.is_some()
    });
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(rig.shown().len(), shown);
    rig.cancel_capture();
    until("the failure is shown", || is_last("check-failed"));
}

#[test]
fn waking_up_makes_up_for_a_missed_check() {
    let site = Site::new();
    let rig = Rig::new(Some(site.config()));
    rig.start_writable();
    subscribe_system_events(rig.app.handle(), &rig.state());
    rig.clock.advance(25 * HOUR);
    rig.system_events.emit(SystemEvent::DidWake);
    until("the check after waking up", || site.checks() == 1);
}

#[test]
fn a_start_empties_the_cache_and_follows_no_link() {
    let site = Site::new();
    for config in [Some(site.config()), None] {
        let rig = Rig::new(config);
        fs::create_dir(rig.updates()).unwrap();
        fs::write(rig.updates().join("1.bin"), b"left over").unwrap();
        rig.start();
        assert!(rig.archives().is_empty());
    }
    let foreign = tempfile::tempdir().unwrap();
    fs::write(foreign.path().join("1.bin"), b"foreign").unwrap();
    let rig = Rig::new(None);
    symlink(foreign.path(), rig.updates()).unwrap();
    rig.start();
    assert_eq!(fs::read(foreign.path().join("1.bin")).unwrap(), b"foreign");
}

#[derive(Clone, Copy)]
enum Script {
    Nothing,
    Panic,
}

struct ScriptedTransport(Mutex<Vec<Script>>);

impl UpdateTransport for ScriptedTransport {
    fn check(&self) -> BoxFuture<'_, Result<Option<Offer>, CheckFailure>> {
        let next = self.0.lock().unwrap().pop();
        Box::pin(async move {
            match next {
                Some(Script::Panic) => panic!("planted"),
                _ => Ok(None),
            }
        })
    }

    fn download(&self, _version: &str, _progress: ProgressSink) -> BoxFuture<'_, DownloadResult> {
        Box::pin(async { DownloadResult::Failed })
    }

    fn install(&self, _then: AfterInstall) -> Result<(), InstallFailure> {
        Ok(())
    }

    fn discard(&self) {}
}

#[test]
fn an_effect_may_ask_the_updater_itself() {
    let site = Site::new();
    let rig = Rig::new(Some(site.config()));
    let transport = Arc::new(ScriptedTransport(Mutex::new(Vec::new())));
    let mut deps = rig.deps(transport);
    let slot = Arc::downgrade(&rig.state().updater);
    let answers = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&answers);
    deps.show = Arc::new(move |view| {
        let slot = Weak::upgrade(&slot).unwrap();
        let same = slot.view() == *view;
        let asked = slot.request(UpdaterEvent::DownloadRequested);
        sink.lock().unwrap().push((same, asked.is_err()));
    });
    rig.start_with(deps);
    let state = Arc::clone(&rig.state().updater);
    let (done, is_done) = mpsc::channel();
    std::thread::spawn(move || {
        state.request(UpdaterEvent::CheckRequested).unwrap();
        done.send(()).unwrap();
    });
    is_done.recv_timeout(PATIENCE).unwrap();
    until("both views", || answers.lock().unwrap().len() >= 2);
    assert!(answers.lock().unwrap().iter().all(|(_, refused)| *refused));
    assert!(answers.lock().unwrap()[0].0);
}

#[test]
fn a_check_that_panics_is_a_failed_check() {
    let site = Site::new();
    let rig = Rig::new(Some(site.config()));
    let script = vec![Script::Nothing, Script::Panic];
    let transport = Arc::new(ScriptedTransport(Mutex::new(script)));
    rig.start_with(rig.deps(transport));
    rig.invoke("updater_check", json!({})).unwrap();
    assert_eq!(rig.until_state("check-failed")["problem"], "server");
    rig.invoke("updater_check", json!({})).unwrap();
    rig.until_state("idle");
}

#[test]
fn a_download_is_refused_while_no_update_is_offered() {
    let site = Site::new();
    let rig = Rig::new(Some(site.config()));
    rig.start_writable();
    let refused = rig.invoke("updater_download", json!({}));
    assert_eq!(code(refused), "invalid-input");
}

static FOREIGN_LOG: Mutex<Vec<String>> = Mutex::new(Vec::new());

struct CollectingLogger;

impl log::Log for CollectingLogger {
    fn enabled(&self, _: &log::Metadata<'_>) -> bool {
        true
    }

    fn log(&self, record: &log::Record<'_>) {
        FOREIGN_LOG.lock().unwrap().push(record.args().to_string());
    }

    fn flush(&self) {}
}

#[test]
fn neither_our_log_nor_our_errors_name_an_address_a_path_or_the_notes() {
    let logs = tempfile::tempdir().unwrap();
    let guard = glintshot_app::logging::init(logs.path()).unwrap();
    log::set_logger(&CollectingLogger).unwrap();
    log::set_max_level(log::LevelFilter::Trace);
    log::warn!("planted http://planted.example/secret");
    tracing::error!(target: "reqwest::connect", "planted http://planted.example/secret");
    Rig::new(None).start();
    let site = Site::new();
    let rig = Rig::new(Some(site.config()));
    rig.start_writable();
    let mut views = Vec::new();
    for (reply, state) in [
        (Reply::status("500 Oops"), "check-failed"),
        (Reply::ok("{\"sentinel-notes\""), "check-failed"),
    ] {
        site.server.answer(ENDPOINT, reply);
        rig.invoke("updater_check", json!({})).unwrap();
        views.push(rig.until_state(state).to_string());
    }
    site.offer("9.9.9", ARCHIVE);
    let archive = archive_path("9.9.9");
    site.server.answer(&archive, Reply::status("500 Oops"));
    rig.invoke("updater_check", json!({})).unwrap();
    until("the failed download", || {
        rig.view()["problem"] == "download"
    });
    views.push(rig.view().to_string());
    site.server.answer(&archive, Reply::ok("something else"));
    rig.invoke("updater_check", json!({})).unwrap();
    views.push(rig.until_state("signature-invalid").to_string());
    site.offer("9.9.10", ARCHIVE);
    rig.invoke("updater_check", json!({})).unwrap();
    rig.until_state("ready");
    let run = rig.state().updater.begin_restart().unwrap();
    assert_eq!(run.install(), InstallOutcome::Ended(InstallEnd::Failed));
    views.push(rig.until_state("install-failed").to_string());
    drop(guard);

    let foreign = FOREIGN_LOG.lock().unwrap().join("\n");
    assert!(foreign.contains("planted.example") && foreign.contains("latest.json"));
    let ours: String = fs::read_dir(logs.path())
        .unwrap()
        .map(|entry| fs::read_to_string(entry.unwrap().path()).unwrap())
        .collect();
    for expected in [
        "updater_unconfigured",
        "updater_check_failed",
        "updater_signature_invalid",
        "9.9.9",
        "updater_install_started",
        "updater_replace_failed",
        "updater_install_failed",
    ] {
        assert!(ours.contains(expected), "{expected} missing in {ours}");
    }
    let data = rig.dir.path().to_string_lossy().into_owned();
    for secret in [
        "planted",
        "http://",
        "latest.json",
        "Glintshot.app.tar.gz",
        "Faster captures",
        "sentinel-notes",
        ".bin",
        data.as_str(),
    ] {
        assert!(!ours.contains(secret), "{secret} in {ours}");
        assert!(!views.concat().contains(secret), "{secret} in {views:?}");
    }
}
