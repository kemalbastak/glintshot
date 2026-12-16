use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use glintshot_app::app_state::{AppState, StateParts, assemble_state};
use glintshot_app::paths::AppPaths;
use glintshot_app::scheduler::deliver;
use glintshot_app::tray::menu_model;
use glintshot_app::updater::{
    UpdaterConfig, UpdaterDeps, UpdaterService, start_updater, updater_config,
};
use glintshot_app::updater_cache::UpdateCache;
use glintshot_app::updater_transport::{
    ExitWork, PluginTransport, TransferLimits, UpdateTransport,
};
use glintshot_app::{TestDeps, build_app};
use glintshot_core::capture::controller::{CaptureMode, ControllerEvent};
use glintshot_core::capture::mock::{MockCapturer, layout_of, monitor};
use glintshot_core::clipboard::mock::{MockClipboard, MockClipboardEvents, MockPasteInjector};
use glintshot_core::clock::{LocalDateTime, MockClock};
use glintshot_core::drag_out::mock::MockDragSource;
use glintshot_core::fs_port::{FileStamp, FsError, FsPort};
use glintshot_core::history::mock::{MockHistorySink, MockPictureReader};
use glintshot_core::ocr::OcrOutput;
use glintshot_core::ocr::mock::MockOcr;
use glintshot_core::post_capture::mock::MockSavedSink;
use glintshot_core::settings::Platform;
use glintshot_core::shortcut::mock::MockRegistrar;
use glintshot_core::system::PermissionState;
use glintshot_core::system::mock::{
    MockAppInfo, MockAutostart, MockOpener, MockPermissions, MockShutter, MockSound,
    MockSystemEvents,
};
use glintshot_core::tray_model::{MenuEntry, MenuItemId};
use glintshot_core::ui_port::mock::{MockScheduler, MockUi};
use glintshot_core::updater::Placement;
use glintshot_platform::fs::StdFs;
use glintshot_platform::{MainThreadRunner, PlatformServices, QueuedRunner};
use minisign::{KeyAlgorithm, KeyPair};
use serde_json::{Value, json};
use tauri::http::HeaderMap;
use tauri::ipc::{CallbackFn, InvokeBody};
use tauri::test::{
    INVOKE_KEY, MockRuntime, get_ipc_response, mock_builder, mock_context, noop_assets,
};
use tauri::webview::InvokeRequest;
use tauri::{App, Listener, Manager, State, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

use super::loopback::{Loopback, Reply};

pub const ENDPOINT: &str = "/owner/repo/releases/latest/download/latest.json";
pub const PATIENCE: Duration = Duration::from_secs(10);
const LOCAL: LocalDateTime = LocalDateTime {
    year: 2026,
    month: 12,
    day: 11,
    hour: 9,
    minute: 30,
    second: 0,
};

pub struct Keys(KeyPair);

impl Keys {
    pub fn new() -> Self {
        Self(KeyPair::generate_unencrypted_keypair(KeyAlgorithm::Ed25519).unwrap())
    }

    pub fn public_text(&self) -> String {
        self.0.pk.to_box().unwrap().into_string()
    }

    pub fn public(&self) -> String {
        STANDARD.encode(self.public_text())
    }

    pub fn sign(&self, archive: &[u8], comment: &str) -> String {
        let Self(pair) = self;
        let signature = minisign::sign(Some(&pair.pk), &pair.sk, archive, Some(comment), None);
        STANDARD.encode(signature.unwrap().into_string())
    }

    pub fn sign_version(&self, archive: &[u8], version: &str) -> String {
        self.sign(
            archive,
            &format!("timestamp:1\tfile:app\tversion:{version}"),
        )
    }
}

pub fn archive_path(version: &str) -> String {
    format!("/owner/repo/releases/download/v{version}/Glintshot.app.tar.gz")
}

pub struct Site {
    pub server: Loopback,
    pub keys: Keys,
}

impl Site {
    pub fn new() -> Self {
        Self {
            server: Loopback::start(),
            keys: Keys::new(),
        }
    }

    pub fn config(&self) -> Value {
        json!({
            "pubkey": self.keys.public(),
            "endpoints": [self.server.url(ENDPOINT)],
            "requireSignedVersion": true,
            "dangerousInsecureTransportProtocol": true,
        })
    }

    pub fn announce(&self, version: &str, entry: Value) {
        let target = tauri_plugin_updater::target().unwrap();
        self.announce_for(&target, version, entry);
    }

    pub fn announce_for(&self, target: &str, version: &str, entry: Value) {
        let latest = json!({
            "version": version,
            "notes": "Faster captures",
            "platforms": {target: entry},
        });
        self.server.answer(ENDPOINT, Reply::ok(latest.to_string()));
    }

    pub fn offer(&self, version: &str, archive: &[u8]) {
        self.offer_signed(version, self.keys.sign_version(archive, version));
        self.server
            .answer(&archive_path(version), Reply::ok(archive));
    }

    pub fn offer_signed(&self, version: &str, signature: String) {
        let url = self.server.url(&archive_path(version));
        self.announce(version, json!({"url": url, "signature": signature}));
    }

    pub fn checks(&self) -> usize {
        self.server.count(ENDPOINT)
    }

    pub fn downloads(&self, version: &str) -> usize {
        self.server.count(&archive_path(version))
    }
}

type Hook = Mutex<Option<Box<dyn FnOnce() + Send>>>;

#[derive(Default)]
pub struct HookedFs {
    before_archive: Hook,
}

impl HookedFs {
    pub fn before_archive(&self, hook: impl FnOnce() + Send + 'static) {
        *self.before_archive.lock().unwrap() = Some(Box::new(hook));
    }
}

impl FsPort for HookedFs {
    fn ensure_dir(&self, path: &Path, private: bool) -> Result<(), FsError> {
        StdFs.ensure_dir(path, private)
    }

    fn require_unlinked_dir(&self, path: &Path) -> Result<(), FsError> {
        StdFs.require_unlinked_dir(path)
    }

    fn canonical_dir(&self, path: &Path) -> Result<PathBuf, FsError> {
        StdFs.canonical_dir(path)
    }

    fn is_writable_dir(&self, path: &Path) -> Result<bool, FsError> {
        StdFs.is_writable_dir(path)
    }

    fn write_new(&self, path: &Path, bytes: &[u8], private: bool) -> Result<(), FsError> {
        let hook = self.before_archive.lock().unwrap().take();
        if let Some(hook) = hook {
            hook();
        }
        StdFs.write_new(path, bytes, private)
    }

    fn write_atomic(&self, path: &Path, bytes: &[u8]) -> Result<(), FsError> {
        StdFs.write_atomic(path, bytes)
    }

    fn read(&self, path: &Path, max_len: u64) -> Result<Vec<u8>, FsError> {
        StdFs.read(path, max_len)
    }

    fn rename(&self, from: &Path, to: &Path) -> Result<(), FsError> {
        StdFs.rename(from, to)
    }

    fn remove_file(&self, path: &Path) -> Result<(), FsError> {
        StdFs.remove_file(path)
    }

    fn exists(&self, path: &Path) -> Result<bool, FsError> {
        StdFs.exists(path)
    }

    fn stamp(&self, path: &Path) -> Result<FileStamp, FsError> {
        StdFs.stamp(path)
    }

    fn replace(&self, path: &Path, bytes: &[u8]) -> Result<(), FsError> {
        StdFs.replace(path, bytes)
    }

    fn list_files(&self, dir: &Path, max: usize) -> Result<Vec<PathBuf>, FsError> {
        StdFs.list_files(dir, max)
    }
}

fn inline_runner() -> Arc<dyn MainThreadRunner> {
    Arc::new(QueuedRunner::new(
        Arc::new(|job| {
            job();
            Ok(())
        }),
        Arc::new(|| true),
    ))
}

pub fn until(what: &str, mut holds: impl FnMut() -> bool) {
    let deadline = Instant::now() + PATIENCE;
    while !holds() {
        assert!(Instant::now() < deadline, "never happened: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

pub struct Rig {
    pub app: App<MockRuntime>,
    pub fs: Arc<HookedFs>,
    pub clock: Arc<MockClock>,
    pub scheduler: Arc<MockScheduler>,
    pub ui: Arc<MockUi>,
    pub system_events: Arc<MockSystemEvents>,
    settings: WebviewWindow<MockRuntime>,
    shown: Arc<Mutex<Vec<Value>>>,
    pub dir: tempfile::TempDir,
}

impl Rig {
    pub fn new(updater: Option<Value>) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let fs = Arc::new(HookedFs::default());
        let clock = Arc::new(MockClock::new(0, 1_800_000_000_000, LOCAL));
        let scheduler = Arc::new(MockScheduler::new());
        let ui = Arc::new(MockUi::new());
        let system_events = Arc::new(MockSystemEvents::default());
        let layout = layout_of(vec![monitor(1, 0.0, 200.0, 100.0, 2.0)]);
        let state = assemble_state(StateParts {
            services: PlatformServices {
                capturer: Arc::new(MockCapturer::new(layout)),
                clipboard: Arc::new(MockClipboard::default()),
                clipboard_events: Arc::new(MockClipboardEvents::new(Some(1_000))),
                paste: Arc::new(MockPasteInjector::new(true)),
                permissions: Arc::new(MockPermissions::new(PermissionState::Granted)),
                app_info: Arc::new(MockAppInfo::new(1)),
                system_events: system_events.clone(),
                sound: Arc::new(MockSound::default()),
                shutter: Arc::new(MockShutter::default()),
                clock: clock.clone(),
                fs: fs.clone(),
                ocr: Arc::new(MockOcr::new(Vec::new(), Ok(OcrOutput::default()))),
                opener: Arc::new(MockOpener::default()),
            },
            runner: inline_runner(),
            ui: ui.clone(),
            saved: Arc::new(MockSavedSink::default()),
            history: Arc::new(MockHistorySink::default()),
            picture_reader: Arc::new(MockPictureReader::default()),
            drag: Arc::new(MockDragSource::default()),
            scheduler: scheduler.clone(),
            registrar: Arc::new(MockRegistrar::new()),
            autostart: Arc::new(MockAutostart::default()),
            enrich_layout: Arc::new(|_| {}),
            paths: AppPaths::in_dirs(&dir.path().join("data"), &dir.path().join("pictures")),
            platform: Platform::MacOs,
            system_locale: None,
        })
        .unwrap();
        let mut context = mock_context(noop_assets());
        if let Some(updater) = updater {
            let plugins = &mut context.config_mut().plugins.0;
            plugins.insert("updater".to_owned(), updater);
        }
        let app = build_app(mock_builder(), Some(TestDeps { state }))
            .build(context)
            .unwrap();
        let settings = WebviewWindowBuilder::new(&app, "settings", WebviewUrl::default())
            .build()
            .unwrap();
        let shown = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&shown);
        settings.listen("updater:changed", move |event| {
            let view = serde_json::from_str(event.payload()).unwrap();
            sink.lock().unwrap().push(view);
        });
        Self {
            app,
            fs,
            clock,
            scheduler,
            ui,
            system_events,
            settings,
            shown,
            dir,
        }
    }

    pub fn state(&self) -> State<'_, AppState> {
        self.app.state::<AppState>()
    }

    pub fn start(&self) {
        start_updater(self.app.handle(), &self.state(), self.scheduler.clone());
    }

    pub fn transport(&self, limits: TransferLimits) -> PluginTransport<MockRuntime> {
        let config = updater_config(self.app.config()).unwrap_or_else(|| UpdaterConfig {
            endpoint: "https://localhost/owner/repo/latest.json".parse().unwrap(),
            https_only: true,
        });
        self.transport_for(config, limits)
    }

    pub fn transport_for(
        &self,
        config: UpdaterConfig,
        limits: TransferLimits,
    ) -> PluginTransport<MockRuntime> {
        let plugin = tauri_plugin_updater::Builder::new().build();
        self.app.handle().plugin(plugin).unwrap();
        let cache = UpdateCache::new(self.fs.clone(), self.updates());
        let exit_work = ExitWork::new(|| {});
        PluginTransport::new(self.app.handle().clone(), config, cache, limits, exit_work)
    }

    pub fn deps(&self, transport: Arc<dyn UpdateTransport>) -> UpdaterDeps {
        let state = self.state();
        let window = self.settings.clone();
        UpdaterDeps {
            transport: Some(transport),
            placement: Arc::new(|| Placement::Writable),
            driver: Arc::clone(&state.driver),
            editors: Arc::clone(&state.editors),
            exit_work: ExitWork::new(|| {}),
            may_install_on_quit: true,
            scheduler: self.scheduler.clone(),
            clock: self.clock.clone(),
            state: Arc::clone(&state.app_state),
            settings: Arc::clone(&state.settings),
            ui: self.ui.clone(),
            show: Arc::new(move |view| {
                tauri::Emitter::emit_to(&window, "settings", "updater:changed", view).unwrap();
            }),
        }
    }

    pub fn start_writable(&self) -> Arc<PluginTransport<MockRuntime>> {
        let transport = Arc::new(self.transport(TransferLimits::default()));
        self.start_with(self.deps(transport.clone()));
        transport
    }

    pub fn start_with(&self, deps: UpdaterDeps) {
        let service = UpdaterService::new(deps);
        self.state().updater.fill(Arc::clone(&service));
        service.start();
    }

    pub fn invoke(&self, cmd: &str, args: Value) -> Result<Value, Value> {
        let request = InvokeRequest {
            cmd: cmd.into(),
            callback: CallbackFn(0),
            error: CallbackFn(1),
            url: "tauri://localhost".parse().unwrap(),
            body: InvokeBody::Json(args),
            headers: HeaderMap::new(),
            invoke_key: INVOKE_KEY.to_string(),
        };
        get_ipc_response(&self.settings, request).map(|body| body.deserialize().unwrap())
    }

    pub fn view(&self) -> Value {
        self.invoke("updater_state", json!({})).unwrap()
    }

    pub fn switch(&self, op: &str, on: bool) {
        self.invoke("settings_update", json!({"patch": {"op": op, "value": on}}))
            .unwrap();
    }

    pub fn has_update_row(&self) -> bool {
        menu_model(&self.state(), "0.2.0".to_owned())
            .iter()
            .any(|entry| {
                matches!(
                    entry,
                    MenuEntry::Item {
                        id: MenuItemId::UpdateReady,
                        ..
                    }
                )
            })
    }

    pub fn until_state(&self, name: &str) -> Value {
        let mut view = Value::Null;
        until(name, || {
            view = self.view();
            view["state"] == name && view["activity"].is_null()
        });
        view
    }

    pub fn shown(&self) -> Vec<Value> {
        self.shown.lock().unwrap().clone()
    }

    pub fn fire_timers(&self) {
        for _ in 0..self.scheduler.scheduled().len() {
            if let Some(event) = self.scheduler.fire_next() {
                deliver(&self.state(), event);
            }
        }
    }

    pub fn pass(&self, ms: u64) {
        self.clock.advance(ms);
        self.fire_timers();
    }

    pub fn start_capture(&self) {
        let mode = CaptureMode::Area;
        self.state()
            .driver
            .dispatch(ControllerEvent::Trigger { mode })
            .unwrap();
        assert!(self.state().driver.is_busy());
    }

    pub fn cancel_capture(&self) {
        let driver = Arc::clone(&self.state().driver);
        let capture = driver.active_capture().unwrap();
        driver
            .dispatch(ControllerEvent::Cancel { capture })
            .unwrap();
        until("the capture is over", || !driver.is_busy());
    }

    pub fn updates(&self) -> PathBuf {
        self.dir.path().join("data/updates")
    }

    pub fn archives(&self) -> Vec<PathBuf> {
        match std::fs::read_dir(self.updates()) {
            Ok(entries) => entries.map(|entry| entry.unwrap().path()).collect(),
            Err(_) => Vec::new(),
        }
    }
}
