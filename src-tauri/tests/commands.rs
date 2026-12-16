#![cfg(all(feature = "test-harness", unix))]
#![allow(clippy::unwrap_used, clippy::panic)]

#[path = "commands/clipboard.rs"]
mod clipboard;
#[path = "commands/shelf.rs"]
mod shelf;

use std::collections::BTreeMap;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Barrier, Mutex, OnceLock, mpsc};
use std::time::{Duration, Instant};

use glintshot_app::app_state::{AppState, StateParts, assemble_state};
use glintshot_app::card_page::{CardPage, CardPageEvent, CardPageHold};
use glintshot_app::commands::COMMANDS;
use glintshot_app::commands::overlay::{FinishRequest, build_finished_shot, finish_capture};
use glintshot_app::dialogs::{Dialogs, StartupFailed};
use glintshot_app::editor_windows::{self, EditorOpened, SavedEvents};
use glintshot_app::error::{CommandError, ErrorCode};
use glintshot_app::hotkeys::shortcut_pressed;
use glintshot_app::links::{LinkId, REPOSITORY, link_url};
use glintshot_app::paths::AppPaths;
use glintshot_app::pin_windows;
use glintshot_app::protocol::serve;
use glintshot_app::quit::{QuitShell, may_terminate, may_terminate_with, quit_now};
use glintshot_app::reopen::{ReopenAction, planned, reopen};
use glintshot_app::tray;
use glintshot_app::window_manager::{
    RescalePin, StillWanted, WindowManager, WindowShell, on_settings_window_event,
};
use glintshot_app::{TestDeps, build_app};
use glintshot_core::app_state::LastArea;
use glintshot_core::capture::CaptureId;
use glintshot_core::capture::controller::FinishAction;
use glintshot_core::capture::controller::{CaptureMode, ControllerEvent, ToastKey};
use glintshot_core::capture::export::parse_finish_meta;
use glintshot_core::capture::mock::{MockCapturer, layout_of, monitor};
use glintshot_core::clipboard::mock::{MockClipboard, MockClipboardEvents, MockPasteInjector};
use glintshot_core::clipboard::{ClipboardError, ClipboardFormat};
use glintshot_core::clock::{LocalDateTime, MockClock};
use glintshot_core::drag_out::mock::MockDragSource;
use glintshot_core::drag_out::{DragEnd, DragError};
use glintshot_core::editor::{CloseChoice, CloseDecision, QuitDecision};
use glintshot_core::errors::PlatformError;
use glintshot_core::fs_port::{FileStamp, FsError, FsPort};
use glintshot_core::geometry::{
    DesktopRect, DesktopSpace, LogicalRect, LogicalSize, MonitorId, MonitorLayout, PhysRect,
    PhysSize,
};
use glintshot_core::history::mock::{MockHistorySink, MockPictureReader};
use glintshot_core::i18n::Locale;
use glintshot_core::image_ops::{ImageFormat, decode_png, encode};
use glintshot_core::image_probe::MAX_IMAGE_FILE_BYTES;
use glintshot_core::ocr::mock::{MockOcr, OcrScript};
use glintshot_core::ocr::{OcrLine, OcrOutput};
use glintshot_core::pin::{PinEntry, PinId, PinMenuItem};
use glintshot_core::post_capture::mock::MockSavedSink;
use glintshot_core::post_capture::{EditorSaved, SavedSink};
use glintshot_core::redact::Redacted;
use glintshot_core::settings::Platform;
use glintshot_core::shortcut::ShortcutId;
use glintshot_core::shortcut::mock::{MockRegistrar, RegistrarCall};
use glintshot_core::shots::{EditorId, Shot, ShotHolder, ShotId, ShotInit, ShotSource};
use glintshot_core::system::mock::{
    CallHook, MockAppInfo, MockAutostart, MockOpener, MockPermissions, MockShutter, MockSound,
    MockSystemEvents,
};
use glintshot_core::system::{Autostart, AutostartError, PermissionState};
use glintshot_core::tray_model::{MenuEntry, MenuItemId, SettingsTab};
use glintshot_core::ui_port::mock::{MockScheduler, MockUi, UiCall, UiMethod};
use glintshot_core::ui_port::{ScheduledEvent, ToastAction, ToastId, UiError, UiPort};
use glintshot_platform::fs::StdFs;
use glintshot_platform::{MainThreadRunner, PlatformServices, QueuedRunner};
use serde_json::{Value, json};
use tauri::http::{HeaderMap, HeaderName, HeaderValue, Method, Request, StatusCode};
use tauri::ipc::{CallbackFn, InvokeBody, InvokeResponse, InvokeResponseBody};
use tauri::menu::MenuId;
use tauri::test::{
    INVOKE_KEY, MockRuntime, get_ipc_response, mock_app, mock_builder, mock_context, noop_assets,
};
use tauri::webview::InvokeRequest;
use tauri::{
    App, Listener, Manager, PhysicalPosition, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
    WindowEvent,
};
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id};
use tracing_subscriber::layer::{Context, Layer, SubscriberExt};

const LOCAL: LocalDateTime = LocalDateTime {
    year: 2026,
    month: 12,
    day: 11,
    hour: 9,
    minute: 30,
    second: 0,
};
const LABELS: [&str; 16] = [
    "overlay-1",
    "overlay-2",
    "quick-card",
    "settings",
    "onboarding",
    "rogue",
    "editor-1",
    "editor-2",
    "editor-9",
    "pin-1",
    "pin-2",
    "pin-01",
    "shelf",
    "shelf-2",
    "shelf-1",
    "Shelf",
];

#[derive(Default)]
struct MockDialogs {
    calls: Mutex<Vec<String>>,
    choice: Mutex<Option<CloseChoice>>,
    quit: AtomicBool,
    target: Mutex<Option<PathBuf>>,
    panics: AtomicBool,
    while_open: Hook,
}

impl MockDialogs {
    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }

    fn choose(&self, choice: CloseChoice) {
        *self.choice.lock().unwrap() = Some(choice);
    }

    fn set_target(&self, target: Option<PathBuf>) {
        *self.target.lock().unwrap() = target;
    }

    fn while_open(&self, event: impl FnOnce() + Send + 'static) {
        *self.while_open.lock().unwrap() = Some(Box::new(event));
    }

    fn opened(&self, call: String) {
        self.calls.lock().unwrap().push(call);
        run_once(&self.while_open);
        assert!(!self.panics.load(Ordering::SeqCst), "dialog failed");
    }
}

impl Dialogs for MockDialogs {
    fn unsaved(&self, owner: &str, title: &str) -> CloseChoice {
        self.opened(format!("unsaved:{owner}:{title}"));
        self.choice.lock().unwrap().unwrap_or(CloseChoice::Cancel)
    }

    fn quit_unsaved(&self, count: usize) -> bool {
        self.opened(format!("quit:{count}"));
        self.quit.load(Ordering::SeqCst)
    }

    fn save_as(&self, owner: &str, file_name: &str) -> Option<PathBuf> {
        self.opened(format!("save_as:{owner}:{file_name}"));
        self.target.lock().unwrap().clone()
    }
}

#[derive(Default)]
struct MockQuitShell {
    calls: Mutex<Vec<&'static str>>,
}

impl MockQuitShell {
    fn calls(&self) -> Vec<&'static str> {
        self.calls.lock().unwrap().clone()
    }
}

impl QuitShell for MockQuitShell {
    fn activate(&self) {
        self.calls.lock().unwrap().push("activate");
    }

    fn exit(&self) {
        self.calls.lock().unwrap().push("exit");
    }

    fn restart(&self) {
        self.calls.lock().unwrap().push("restart");
    }
}

type Hook = Mutex<Option<Box<dyn FnOnce() + Send>>>;

#[derive(Default)]
struct MockShell {
    calls: Mutex<Vec<String>>,
    folder: Mutex<Option<PathBuf>>,
    image: Mutex<Option<PathBuf>>,
    chosen_app: Mutex<Option<PathBuf>>,
    frame: Mutex<Option<DesktopRect>>,
    before_dialog: Hook,
    while_picking: Hook,
    before_zoom: Hook,
    card_page: Arc<Mutex<CardPage>>,
}

impl MockShell {
    fn record(&self, call: String) {
        self.calls.lock().unwrap().push(call);
    }

    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }

    fn set_folder(&self, folder: Option<PathBuf>) {
        *self.folder.lock().unwrap() = folder;
    }

    fn set_image(&self, image: Option<PathBuf>) {
        *self.image.lock().unwrap() = image;
    }

    fn set_chosen_app(&self, app: Option<&str>) {
        *self.chosen_app.lock().unwrap() = app.map(PathBuf::from);
    }

    fn move_window_to(&self, x: f64) {
        *self.frame.lock().unwrap() = Some(DesktopRect {
            x,
            y: 10.0,
            width: 50.0,
            height: 50.0,
        });
    }

    fn while_picking(&self, event: impl FnOnce() + Send + 'static) {
        *self.while_picking.lock().unwrap() = Some(Box::new(event));
    }

    fn before_dialog(&self, event: impl FnOnce() + Send + 'static) {
        *self.before_dialog.lock().unwrap() = Some(Box::new(event));
    }

    fn run_picking_event(&self) {
        run_once(&self.while_picking);
    }
}

fn run_once(hook: &Hook) {
    let event = hook.lock().unwrap().take();
    if let Some(event) = event {
        event();
    }
}

impl WindowShell for MockShell {
    fn overlay_ready(&self, monitor: MonitorId) {
        self.record(format!("overlay_ready:{}", monitor.0));
    }

    fn quick_card_ready(&self) -> Result<(), UiError> {
        self.record("quick_card_ready".to_owned());
        Ok(())
    }

    fn quick_card_emptied(&self) {
        self.record("quick_card_emptied".to_owned());
    }

    fn hold_quick_card(&self) -> CardPageHold {
        CardPageHold::new(&self.card_page)
    }

    fn resize_quick_card(&self, size: LogicalSize) -> Result<(), UiError> {
        self.record(format!("resize:{}x{}", size.width, size.height));
        Ok(())
    }

    fn ensure_overlays(&self, layout: &MonitorLayout) -> Result<(), UiError> {
        self.record(format!("ensure_overlays:{}", layout.monitors().len()));
        Ok(())
    }

    fn close_onboarding(&self) -> Result<(), UiError> {
        self.record("close_onboarding".to_owned());
        Ok(())
    }

    fn retitle(&self) -> Result<(), UiError> {
        self.record("retitle".to_owned());
        Ok(())
    }

    fn rebuild_app_menu(&self) -> Result<(), UiError> {
        self.record("rebuild_app_menu".to_owned());
        Ok(())
    }

    fn pick_folder(&self) -> Result<Option<PathBuf>, UiError> {
        self.record("pick_folder".to_owned());
        self.run_picking_event();
        Ok(self.folder.lock().unwrap().clone())
    }

    fn pick_image(&self, owner: &str, wanted: StillWanted) -> Result<Option<PathBuf>, UiError> {
        run_once(&self.before_dialog);
        if !wanted() {
            return Ok(None);
        }
        self.record(format!("pick_image:{owner}"));
        self.run_picking_event();
        Ok(self.image.lock().unwrap().clone())
    }

    fn pick_app(&self, owner: &str) -> Result<Option<PathBuf>, UiError> {
        self.record(format!("pick_app:{owner}"));
        self.run_picking_event();
        Ok(self.chosen_app.lock().unwrap().clone())
    }

    fn window_frame(&self, label: &str, _space: DesktopSpace) -> Result<DesktopRect, UiError> {
        let label = label.to_owned();
        let frame = *self.frame.lock().unwrap();
        frame.ok_or(UiError::WindowMissing { label })
    }

    fn drag_pin(&self, id: PinId) -> Result<(), UiError> {
        self.record(format!("drag_pin:{}", id.0));
        Ok(())
    }

    fn zoom_pin(&self, id: PinId, rescale: RescalePin) -> Result<Option<PinEntry>, UiError> {
        run_once(&self.before_zoom);
        self.record(format!("zoom_pin:{}", id.0));
        Ok(rescale())
    }

    fn show_pin_menu(&self, id: PinId, items: &[PinMenuItem]) -> Result<(), UiError> {
        let labels: Vec<&str> = items.iter().map(|item| item.label.as_str()).collect();
        self.record(format!("pin_menu:{}:{}", id.0, labels.join("|")));
        Ok(())
    }
}

#[derive(Default)]
struct HookedFs {
    while_reading: Hook,
    while_removing: Hook,
    keeps_files: AtomicBool,
    disk_full: AtomicBool,
    denied: Mutex<Option<PathBuf>>,
    stamped: Mutex<Vec<PathBuf>>,
}

impl HookedFs {
    fn while_reading(&self, event: impl FnOnce() + Send + 'static) {
        *self.while_reading.lock().unwrap() = Some(Box::new(event));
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
        StdFs.write_new(path, bytes, private)
    }

    fn write_atomic(&self, path: &Path, bytes: &[u8]) -> Result<(), FsError> {
        if self.disk_full.load(Ordering::SeqCst) {
            return Err(FsError::NoSpace);
        }
        StdFs.write_atomic(path, bytes)
    }

    fn read(&self, path: &Path, max_len: u64) -> Result<Vec<u8>, FsError> {
        run_once(&self.while_reading);
        StdFs.read(path, max_len)
    }

    fn rename(&self, from: &Path, to: &Path) -> Result<(), FsError> {
        StdFs.rename(from, to)
    }

    fn remove_file(&self, path: &Path) -> Result<(), FsError> {
        run_once(&self.while_removing);
        if self.keeps_files.load(Ordering::SeqCst) {
            return Err(FsError::PermissionDenied);
        }
        StdFs.remove_file(path)
    }

    fn exists(&self, path: &Path) -> Result<bool, FsError> {
        StdFs.exists(path)
    }

    fn stamp(&self, path: &Path) -> Result<FileStamp, FsError> {
        self.stamped.lock().unwrap().push(path.to_owned());
        if self.denied.lock().unwrap().as_deref() == Some(path) {
            return Err(FsError::PermissionDenied);
        }
        StdFs.stamp(path)
    }

    fn replace(&self, path: &Path, bytes: &[u8]) -> Result<(), FsError> {
        StdFs.replace(path, bytes)
    }

    fn list_files(&self, dir: &Path, max: usize) -> Result<Vec<PathBuf>, FsError> {
        StdFs.list_files(dir, max)
    }
}

const FOUND_TEXT: &str = "SENTINEL-TEXT-7f3a";

fn read_text(text: &str) -> OcrOutput {
    OcrOutput {
        lines: vec![OcrLine {
            text: Redacted::new(text.to_owned()),
            bounds: PhysRect {
                x: 0,
                y: 0,
                width: 6,
                height: 3,
            },
            words: Vec::new(),
        }],
    }
}

struct Harness {
    app: App<MockRuntime>,
    fs: Arc<HookedFs>,
    clock: Arc<MockClock>,
    windows: BTreeMap<&'static str, WebviewWindow<MockRuntime>>,
    ui: Arc<MockUi>,
    shell: Arc<MockShell>,
    dialogs: Arc<MockDialogs>,
    saved: Arc<MockSavedSink>,
    drag: Arc<MockDragSource>,
    permissions: Arc<MockPermissions>,
    autostart: Arc<MockAutostart>,
    registrar: Arc<MockRegistrar>,
    clipboard: Arc<MockClipboard>,
    clipboard_events: Arc<MockClipboardEvents>,
    paste: Arc<MockPasteInjector>,
    history: Arc<MockHistorySink>,
    pictures: Arc<MockPictureReader>,
    app_info: Arc<MockAppInfo>,
    ocr: Arc<MockOcr>,
    opener: Arc<MockOpener>,
    sound: Arc<MockSound>,
    shutter: Arc<MockShutter>,
    scheduler: Arc<MockScheduler>,
    dir: tempfile::TempDir,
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

fn harness(permission: PermissionState) -> Harness {
    harness_in(permission, mock_context(noop_assets()))
}

fn harness_in(permission: PermissionState, context: tauri::Context<MockRuntime>) -> Harness {
    harness_seeded(permission, context, |_| {})
}

fn harness_seeded(
    permission: PermissionState,
    context: tauri::Context<MockRuntime>,
    seed: impl FnOnce(&AppPaths),
) -> Harness {
    harness_with_windows(&LABELS, permission, context, seed)
}

fn harness_with_windows(
    labels: &[&'static str],
    permission: PermissionState,
    context: tauri::Context<MockRuntime>,
    seed: impl FnOnce(&AppPaths),
) -> Harness {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::in_dirs(&dir.path().join("data"), &dir.path().join("pictures"));
    seed(&paths);
    let layout = layout_of(vec![
        monitor(1, 0.0, 200.0, 100.0, 2.0),
        monitor(2, 200.0, 300.0, 200.0, 1.0),
    ]);
    let fs = Arc::new(HookedFs::default());
    let clock = Arc::new(MockClock::new(0, 1_800_000_000_000, LOCAL));
    let ui = Arc::new(MockUi::new());
    let permissions = Arc::new(MockPermissions::new(permission));
    let autostart = Arc::new(MockAutostart::default());
    let clipboard = Arc::new(MockClipboard::default());
    let clipboard_events = Arc::new(MockClipboardEvents::new(Some(1_000)));
    let paste = Arc::new(MockPasteInjector::new(true));
    let history = Arc::new(MockHistorySink::default());
    let pictures = Arc::new(MockPictureReader::default());
    let app_info = Arc::new(MockAppInfo::new(1));
    let ocr = Arc::new(MockOcr::new(Vec::new(), Ok(read_text(FOUND_TEXT))));
    let opener = Arc::new(MockOpener::default());
    let sound = Arc::new(MockSound::default());
    let shutter = Arc::new(MockShutter::default());
    let scheduler = Arc::new(MockScheduler::new());
    let saved = Arc::new(MockSavedSink::default());
    let drag = Arc::new(MockDragSource::default());
    let registrar = Arc::new(MockRegistrar::new());
    let state = assemble_state(StateParts {
        services: PlatformServices {
            capturer: Arc::new(MockCapturer::new(layout)),
            clipboard: clipboard.clone(),
            clipboard_events: clipboard_events.clone(),
            paste: paste.clone(),
            permissions: permissions.clone(),
            app_info: app_info.clone(),
            system_events: Arc::new(MockSystemEvents::default()),
            sound: sound.clone(),
            shutter: shutter.clone(),
            clock: clock.clone(),
            fs: fs.clone(),
            ocr: ocr.clone(),
            opener: opener.clone(),
        },
        runner: inline_runner(),
        ui: ui.clone(),
        saved: saved.clone(),
        history: history.clone(),
        picture_reader: pictures.clone(),
        drag: drag.clone(),
        scheduler: scheduler.clone(),
        registrar: registrar.clone(),
        autostart: autostart.clone(),
        enrich_layout: Arc::new(|_| {}),
        paths,
        platform: Platform::MacOs,
        system_locale: Some("en-US".to_owned()),
    })
    .unwrap();
    state.shortcuts.register();
    registrar.clear_calls();
    let shell = Arc::new(MockShell::default());
    let dialogs = Arc::new(MockDialogs::default());
    let app = build_app(mock_builder(), Some(TestDeps { state }))
        .manage(shell.clone() as Arc<dyn WindowShell>)
        .manage(dialogs.clone() as Arc<dyn Dialogs>)
        .build(context)
        .unwrap();
    let windows = labels
        .iter()
        .map(|&label| {
            let window = WebviewWindowBuilder::new(&app, label, WebviewUrl::default())
                .build()
                .unwrap();
            (label, window)
        })
        .collect();
    Harness {
        app,
        fs,
        clock,
        windows,
        ui,
        shell,
        dialogs,
        saved,
        drag,
        permissions,
        autostart,
        registrar,
        clipboard,
        clipboard_events,
        paste,
        history,
        pictures,
        app_info,
        ocr,
        opener,
        sound,
        shutter,
        scheduler,
        dir,
    }
}

fn send(
    window: &WebviewWindow<MockRuntime>,
    cmd: &str,
    body: InvokeBody,
    headers: HeaderMap,
) -> Result<InvokeResponseBody, Value> {
    get_ipc_response(window, invoke_request(cmd, body, headers))
}

fn invoke_request(cmd: &str, body: InvokeBody, headers: HeaderMap) -> InvokeRequest {
    InvokeRequest {
        cmd: cmd.into(),
        callback: CallbackFn(0),
        error: CallbackFn(1),
        url: "tauri://localhost".parse().unwrap(),
        body,
        headers,
        invoke_key: INVOKE_KEY.to_string(),
    }
}

fn pick_image(window: &WebviewWindow<MockRuntime>, args: Value) -> Result<Vec<u8>, Value> {
    let body = InvokeBody::Json(args);
    send(window, "insert_image_pick", body, HeaderMap::new()).map(|body| match body {
        InvokeResponseBody::Raw(bytes) => bytes,
        InvokeResponseBody::Json(json) => panic!("expected raw bytes, got {json}"),
    })
}

impl Harness {
    fn state(&self) -> tauri::State<'_, AppState> {
        self.app.state::<AppState>()
    }

    fn request(
        &self,
        label: &str,
        cmd: &str,
        body: InvokeBody,
        headers: HeaderMap,
    ) -> Result<Value, Value> {
        send(&self.windows[label], cmd, body, headers)
            .map(|body| body.deserialize::<Value>().unwrap())
    }

    fn pick_image(&self, args: Value) -> Result<Vec<u8>, Value> {
        pick_image(&self.windows["overlay-1"], args)
    }

    fn image_file(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.dir.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }

    fn invoke(&self, label: &str, cmd: &str, args: Value) -> Result<Value, Value> {
        self.request(label, cmd, InvokeBody::Json(args), HeaderMap::new())
    }

    fn finish(
        &self,
        label: &str,
        meta: Option<Value>,
        body: Vec<u8>,
        export_ms: Option<&str>,
    ) -> Result<Value, Value> {
        let mut headers = HeaderMap::new();
        if let Some(meta) = meta {
            headers.insert(
                HeaderName::from_static("x-glintshot-meta"),
                HeaderValue::from_str(&meta.to_string()).unwrap(),
            );
        }
        if let Some(ms) = export_ms {
            headers.insert(
                HeaderName::from_static("x-glintshot-export-ms"),
                HeaderValue::from_str(ms).unwrap(),
            );
        }
        self.request(label, "overlay_finish", InvokeBody::Raw(body), headers)
    }

    fn events(&self, name: &str) -> Arc<Mutex<Vec<Value>>> {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&seen);
        self.app.listen_any(name, move |event| {
            let payload = serde_json::from_str(event.payload()).unwrap();
            sink.lock().unwrap().push(payload);
        });
        seen
    }

    fn window_events(&self, label: &str, name: &str) -> Arc<Mutex<Vec<Value>>> {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&seen);
        self.windows[label].listen(name, move |event| {
            let payload = serde_json::from_str(event.payload()).unwrap();
            sink.lock().unwrap().push(payload);
        });
        seen
    }

    fn open_editor_without_page(&self, shot: u64) -> EditorId {
        let shot = self.state().shots.get(self.insert_shot(shot)).unwrap();
        match editor_windows::open_from(self.app.handle(), shot).unwrap() {
            EditorOpened::Created(id) => id,
            EditorOpened::FocusedSame(id) => panic!("editor {} existed", id.0),
        }
    }

    fn open_editor(&self, shot: u64) -> EditorId {
        let id = self.open_editor_without_page(shot);
        let state = self.state();
        state
            .editor_pages
            .open(id, state.platform.clock.monotonic_ms());
        id
    }

    fn dirty_editor(&self, shot: u64) -> EditorId {
        let id = self.open_editor(shot);
        assert!(self.state().editors.set_dirty(id, 1, true));
        id
    }

    fn export(&self, label: &str, meta: Option<Value>, body: Vec<u8>) -> Result<Value, Value> {
        let mut headers = HeaderMap::new();
        if let Some(meta) = meta {
            headers.insert(
                HeaderName::from_static("x-glintshot-meta"),
                HeaderValue::from_str(&meta.to_string()).unwrap(),
            );
        }
        self.request(label, "editor_export", InvokeBody::Raw(body), headers)
    }

    fn files_outside_app_data(&self) -> BTreeMap<PathBuf, Vec<u8>> {
        let data = self.dir.path().join("data");
        let mut files = self.files();
        files.retain(|path, _| !path.starts_with(&data));
        files
    }

    fn pictures(&self) -> PathBuf {
        let folder = self.state().settings.get().general.save.folder;
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::canonicalize(folder).unwrap()
    }

    fn start_capture(&self) -> u64 {
        self.state()
            .driver
            .dispatch(ControllerEvent::Trigger {
                mode: CaptureMode::Area,
            })
            .unwrap();
        self.state().driver.active_capture().unwrap().0
    }

    fn insert_shot(&self, id: u64) -> ShotId {
        let shot = Shot::new(ShotInit {
            id: ShotId(id),
            width: 2,
            height: 1,
            monitor: Some(MonitorId(1)),
            created_unix_ms: 1_000,
            source_app: None,
            source: ShotSource::Area,
            scale: 1.0,
            place: None,
            rgba: vec![7; 8],
            png: vec![9; 3],
        });
        self.state().shots.insert(shot, ShotHolder::Card);
        ShotId(id)
    }

    fn files(&self) -> BTreeMap<PathBuf, Vec<u8>> {
        fn walk(dir: &Path, out: &mut BTreeMap<PathBuf, Vec<u8>>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let entry = entry.unwrap();
                let path = entry.path();
                let kind = entry.file_type().unwrap();
                if kind.is_dir() {
                    walk(&path, out);
                } else if kind.is_file() {
                    out.insert(path.clone(), std::fs::read(&path).unwrap());
                } else {
                    out.insert(path.clone(), Vec::new());
                }
            }
        }
        let mut out = BTreeMap::new();
        walk(self.dir.path(), &mut out);
        out
    }
}

fn code(result: Result<Value, Value>) -> String {
    match result {
        Ok(value) => panic!("expected an error, got {value}"),
        Err(error) => {
            assert!(error["messageKey"].is_string(), "untyped error {error}");
            error["code"].as_str().unwrap().to_owned()
        }
    }
}

fn meta(capture: u64, monitor: u32, width: u32, height: u32) -> Value {
    json!({
        "capture": capture,
        "monitor": monitor,
        "width": width,
        "height": height,
        "action": "copy",
        "rect": {"x": 0, "y": 0, "width": width, "height": height},
        "source": "area",
    })
}

fn changed(mut value: Value, pointer: &str, key: &str, to: Value) -> Value {
    value.pointer_mut(pointer).unwrap()[key] = to;
    value
}

#[test]
fn test_apps_build_repeatedly_in_one_process() {
    for _ in 0..3 {
        let h = harness(PermissionState::Granted);
        assert!(h.app.try_state::<AppState>().is_some());
    }
}

#[test]
fn capability_acl_scopes_commands_per_window_label() {
    let h = harness_in(
        PermissionState::Granted,
        tauri::generate_context!(test = true),
    );
    let shared = ["app_info", "report_frontend_error"];
    let editor: &[&str] = &[
        "editor_open",
        "editor_painted",
        "editor_dirty",
        "editor_export",
        "editor_close",
        "insert_image_pick",
        "remember_tool_state",
    ];
    let pin: &[&str] = &[
        "pin_open",
        "pin_drag_start",
        "pin_zoom",
        "pin_menu",
        "pin_action",
    ];
    let allowed: [(&str, &[&str]); 11] = [
        ("shelf", &shelf::SHELF_COMMANDS),
        ("pin-1", pin),
        ("pin-2", pin),
        ("editor-1", editor),
        ("editor-2", editor),
        ("editor-9", editor),
        (
            "overlay-1",
            &[
                "overlay_ready",
                "overlay_painted",
                "overlay_cancel",
                "overlay_claim_selection",
                "overlay_finish",
                "insert_image_pick",
                "remember_tool_state",
            ],
        ),
        (
            "overlay-2",
            &[
                "overlay_ready",
                "overlay_painted",
                "overlay_cancel",
                "overlay_claim_selection",
                "overlay_finish",
                "insert_image_pick",
                "remember_tool_state",
            ],
        ),
        (
            "quick-card",
            &[
                "quick_card_ready",
                "quick_card_action",
                "quick_card_hover",
                "quick_card_layout",
                "quick_card_hide",
                "quick_card_drag",
                "toast_action",
                "toast_dismiss",
            ],
        ),
        (
            "settings",
            &[
                "settings_get",
                "settings_update",
                "pick_save_folder",
                "permission_status",
                "open_screen_recording_settings",
                "shortcut_recording",
                "updater_state",
                "updater_check",
                "updater_download",
                "updater_install",
                "open_link",
                "clipboard_overview",
                "clipboard_clear",
                "running_apps",
                "pick_excluded_app",
                "open_pasteboard_settings",
            ],
        ),
        (
            "onboarding",
            &[
                "permission_status",
                "request_screen_recording",
                "open_screen_recording_settings",
                "onboarding_close",
                "onboarding_restart",
            ],
        ),
    ];
    for (label, own) in allowed {
        for cmd in COMMANDS {
            let permitted = own.contains(&cmd) || shared.contains(&cmd);
            if permitted && cmd == "onboarding_restart" {
                continue;
            }
            let result = h.invoke(label, cmd, json!({}));
            let denied = matches!(&result, Err(Value::String(_)));
            assert_eq!(denied, !permitted, "{label} {cmd} {result:?}");
        }
    }
    for label in ["rogue", "shelf-1", "Shelf"] {
        for cmd in COMMANDS {
            assert!(
                matches!(h.invoke(label, cmd, json!({})), Err(Value::String(_))),
                "{label} {cmd}"
            );
        }
    }
    for plugin_cmd in [
        "plugin:dialog|open",
        "plugin:autostart|enable",
        "plugin:global-shortcut|register",
        "plugin:window|close",
        "plugin:updater|check",
        "plugin:opener|open_url",
        "plugin:shell|open",
        "plugin:fs|read_file",
        "plugin:clipboard-manager|read_text",
    ] {
        for label in ["settings", "shelf"] {
            assert!(
                matches!(
                    h.invoke(label, plugin_cmd, json!({})),
                    Err(Value::String(_))
                ),
                "{label} {plugin_cmd}"
            );
        }
    }
}

#[test]
fn every_design_command_is_registered() {
    let h = harness(PermissionState::Granted);
    assert_eq!(COMMANDS.len(), 71);
    for cmd in COMMANDS {
        let error = h.invoke("rogue", cmd, json!({})).unwrap_err();
        assert_eq!(error["code"], json!("invalid-input"), "{cmd}: {error}");
    }
    let unknown = h.invoke("settings", "fs_read", json!({})).unwrap_err();
    assert!(unknown.is_string());
}

#[test]
fn invalid_inputs_table_per_command() {
    let h = harness(PermissionState::Granted);
    let capture = h.start_capture();
    let shot = h.insert_shot(5).0;
    let (toast, _) = h.state().toasts.open(
        ToastKey::SaveFailed,
        BTreeMap::new(),
        Some(ToastAction::ChooseFolder { shot: ShotId(shot) }),
    );
    let before = h.files();
    let cases: Vec<(&str, &str, Value, &str)> = vec![
        (
            "overlay-1",
            "overlay_ready",
            json!({"monitorId": 2}),
            "invalid-input",
        ),
        (
            "overlay-1",
            "overlay_ready",
            json!({"monitorId": -1}),
            "invalid-input",
        ),
        (
            "overlay-1",
            "overlay_ready",
            json!({"monitorId": "1"}),
            "invalid-input",
        ),
        ("overlay-1", "overlay_ready", json!({}), "invalid-input"),
        (
            "quick-card",
            "overlay_ready",
            json!({"monitorId": 1}),
            "invalid-input",
        ),
        (
            "overlay-1",
            "overlay_painted",
            json!({"captureId": -1, "monitorId": 1}),
            "invalid-input",
        ),
        (
            "overlay-1",
            "overlay_painted",
            json!({"captureId": capture, "monitorId": 2}),
            "invalid-input",
        ),
        (
            "overlay-1",
            "overlay_painted",
            json!({"captureId": capture + 99, "monitorId": 1}),
            "capture-inactive",
        ),
        (
            "settings",
            "overlay_painted",
            json!({"captureId": capture, "monitorId": 1}),
            "invalid-input",
        ),
        (
            "overlay-1",
            "overlay_cancel",
            json!({"captureId": -1}),
            "invalid-input",
        ),
        (
            "overlay-1",
            "overlay_cancel",
            json!({"captureId": 1.5}),
            "invalid-input",
        ),
        (
            "quick-card",
            "overlay_cancel",
            json!({"captureId": capture}),
            "invalid-input",
        ),
        (
            "overlay-1",
            "overlay_claim_selection",
            json!({"captureId": capture, "monitorId": 2}),
            "invalid-input",
        ),
        (
            "overlay-1",
            "overlay_claim_selection",
            json!({"captureId": capture + 1, "monitorId": 1}),
            "capture-inactive",
        ),
        (
            "onboarding",
            "overlay_claim_selection",
            json!({"captureId": capture, "monitorId": 1}),
            "invalid-input",
        ),
        (
            "overlay-1",
            "overlay_finish",
            json!({"meta": meta(capture, 1, 1, 1)}),
            "invalid-input",
        ),
        (
            "quick-card",
            "insert_image_pick",
            json!({}),
            "invalid-input",
        ),
        ("settings", "insert_image_pick", json!({}), "invalid-input"),
        ("editor-1", "updater_install", json!({}), "invalid-input"),
        ("settings", "open_link", json!({}), "invalid-input"),
        (
            "settings",
            "open_link",
            json!({"id": "https://github.com/owner/repo"}),
            "invalid-input",
        ),
        (
            "settings",
            "open_link",
            json!({"id": "home"}),
            "invalid-input",
        ),
        (
            "onboarding",
            "open_link",
            json!({"id": "source"}),
            "invalid-input",
        ),
        (
            "settings",
            "updater_install",
            json!({}),
            "updater-unconfigured",
        ),
        (
            "overlay-1",
            "insert_image_pick",
            json!({"path": "/etc/passwd"}),
            "dialog-cancelled",
        ),
        (
            "overlay-1",
            "remember_tool_state",
            json!({"toolState": {"tool": "laser", "color": "#112233", "stroke": 2}}),
            "invalid-input",
        ),
        (
            "overlay-1",
            "remember_tool_state",
            json!({"toolState": {"tool": null, "color": "red", "stroke": 2}}),
            "invalid-input",
        ),
        (
            "overlay-1",
            "remember_tool_state",
            json!({"toolState": {"tool": null, "color": "#112233", "stroke": 0}}),
            "invalid-input",
        ),
        (
            "overlay-1",
            "remember_tool_state",
            json!({"toolState": {"tool": null, "color": "#112233", "stroke": 61}}),
            "invalid-input",
        ),
        (
            "overlay-1",
            "remember_tool_state",
            json!({"toolState": {"tool": null, "color": "#112233", "stroke": 4.5}}),
            "invalid-input",
        ),
        (
            "overlay-1",
            "remember_tool_state",
            json!({"toolState": {"tool": null, "color": "#112233", "stroke": "thin"}}),
            "invalid-input",
        ),
        (
            "overlay-1",
            "remember_tool_state",
            json!({"toolState": {"tool": null, "color": "#112233", "stroke": 2, "path": "../../etc/passwd"}}),
            "invalid-input",
        ),
        (
            "settings",
            "remember_tool_state",
            json!({"toolState": {"tool": null, "color": "#112233", "stroke": 2}}),
            "invalid-input",
        ),
        (
            "quick-card",
            "quick_card_action",
            json!({"shotId": -1, "action": "copy"}),
            "invalid-input",
        ),
        (
            "quick-card",
            "quick_card_action",
            json!({"shotId": 99, "action": "copy"}),
            "not-found",
        ),
        (
            "quick-card",
            "quick_card_action",
            json!({"shotId": shot, "action": "delete"}),
            "invalid-input",
        ),
        (
            "overlay-1",
            "quick_card_action",
            json!({"shotId": shot, "action": "copy"}),
            "invalid-input",
        ),
        (
            "quick-card",
            "quick_card_drag",
            json!({"shotId": -1, "x": 1.0, "y": 1.0}),
            "invalid-input",
        ),
        (
            "quick-card",
            "quick_card_drag",
            json!({"shotId": shot, "x": 1.0}),
            "invalid-input",
        ),
        (
            "quick-card",
            "quick_card_drag",
            json!({"shotId": shot, "x": -0.5, "y": 1.0}),
            "invalid-input",
        ),
        (
            "quick-card",
            "quick_card_drag",
            json!({"shotId": shot, "x": 1.0, "y": 800.5}),
            "invalid-input",
        ),
        (
            "quick-card",
            "quick_card_drag",
            json!({"shotId": 99, "x": 1.0, "y": 1.0}),
            "not-found",
        ),
        (
            "overlay-1",
            "quick_card_drag",
            json!({"shotId": shot, "x": 1.0, "y": 1.0}),
            "invalid-input",
        ),
        (
            "quick-card",
            "quick_card_hover",
            json!({"shotId": 99, "hovering": true}),
            "not-found",
        ),
        (
            "quick-card",
            "quick_card_hover",
            json!({"shotId": shot, "hovering": "yes"}),
            "invalid-input",
        ),
        (
            "settings",
            "quick_card_hover",
            json!({"shotId": shot, "hovering": true}),
            "invalid-input",
        ),
        (
            "quick-card",
            "quick_card_layout",
            json!({"width": 0, "height": 0}),
            "invalid-input",
        ),
        (
            "quick-card",
            "quick_card_layout",
            json!({"width": 100_000, "height": 100_000}),
            "invalid-input",
        ),
        (
            "quick-card",
            "quick_card_layout",
            json!({"width": -1, "height": 200}),
            "invalid-input",
        ),
        (
            "quick-card",
            "quick_card_layout",
            json!({"width": null, "height": 200}),
            "invalid-input",
        ),
        (
            "quick-card",
            "quick_card_layout",
            json!({"width": 380, "height": 801}),
            "invalid-input",
        ),
        (
            "settings",
            "quick_card_layout",
            json!({"width": 380, "height": 200}),
            "invalid-input",
        ),
        (
            "quick-card",
            "toast_action",
            json!({"toastId": -1, "action": "chooseFolder"}),
            "invalid-input",
        ),
        (
            "quick-card",
            "toast_action",
            json!({"toastId": toast.id.0, "action": "deleteAll"}),
            "invalid-input",
        ),
        (
            "quick-card",
            "toast_action",
            json!({"toastId": toast.id.0 + 50, "action": "chooseFolder"}),
            "not-found",
        ),
        (
            "settings",
            "toast_action",
            json!({"toastId": toast.id.0, "action": "chooseFolder"}),
            "invalid-input",
        ),
        (
            "settings",
            "toast_action",
            json!({"toastId": toast.id.0, "action": "openAccessibility"}),
            "invalid-input",
        ),
        (
            "quick-card",
            "toast_dismiss",
            json!({"toastId": -1}),
            "invalid-input",
        ),
        (
            "overlay-1",
            "toast_dismiss",
            json!({"toastId": toast.id.0}),
            "invalid-input",
        ),
        ("overlay-1", "settings_get", json!({}), "invalid-input"),
        (
            "settings",
            "settings_update",
            json!({"patch": {"op": "setFormat", "value": "gif"}}),
            "invalid-input",
        ),
        (
            "settings",
            "settings_update",
            json!({"patch": {"op": "rm", "value": "/"}}),
            "invalid-input",
        ),
        (
            "settings",
            "settings_update",
            json!({"patch": {"op": "setPlaySound", "value": true, "x": 1}}),
            "invalid-input",
        ),
        (
            "settings",
            "settings_update",
            json!({"patch": {"op": "setShutterEffect", "value": true, "x": 1}}),
            "invalid-input",
        ),
        (
            "settings",
            "settings_update",
            json!({"patch": {"op": "setFilenamePattern", "value": ""}}),
            "settings-invalid",
        ),
        (
            "settings",
            "settings_update",
            json!({"patch": {"op": "setFilenamePattern", "value": "///"}}),
            "settings-invalid",
        ),
        (
            "settings",
            "settings_update",
            json!({"patch": {"op": "setFilenamePattern", "value": "a".repeat(201)}}),
            "settings-invalid",
        ),
        (
            "onboarding",
            "settings_update",
            json!({"patch": {"op": "setPlaySound", "value": true}}),
            "invalid-input",
        ),
        (
            "settings",
            "settings_update",
            json!({"patch": {"op": "setShortcut", "value": {"id": "captureMoon", "accelerator": "Cmd+Shift+X", "acceptReserved": false}}}),
            "invalid-input",
        ),
        (
            "settings",
            "settings_update",
            json!({"patch": {"op": "setShortcut", "value": {"id": "captureArea", "acceptReserved": false}}}),
            "invalid-input",
        ),
        (
            "settings",
            "settings_update",
            json!({"patch": {"op": "setShortcut", "value": {"id": "captureArea", "accelerator": null, "acceptReserved": false, "x": 1}}}),
            "invalid-input",
        ),
        (
            "settings",
            "settings_update",
            json!({"patch": {"op": "setShortcut", "value": {"id": "captureArea", "accelerator": "Cmd+Hyper", "acceptReserved": false}}}),
            "settings-invalid",
        ),
        (
            "settings",
            "settings_update",
            json!({"patch": {"op": "setToolKey", "value": {"tool": "highlighter", "key": "Q"}}}),
            "invalid-input",
        ),
        (
            "settings",
            "settings_update",
            json!({"patch": {"op": "restoreShortcuts", "value": {}}}),
            "invalid-input",
        ),
        (
            "settings",
            "settings_update",
            json!({"patch": {"op": "setDefaultColor", "value": "#12345"}}),
            "settings-invalid",
        ),
        (
            "settings",
            "settings_update",
            json!({"patch": {"op": "setStrokeWidth", "value": 0}}),
            "invalid-input",
        ),
        (
            "settings",
            "settings_update",
            json!({"patch": {"op": "setStrokeWidth", "value": 61}}),
            "invalid-input",
        ),
        (
            "settings",
            "settings_update",
            json!({"patch": {"op": "setStrokeWidth", "value": 4.5}}),
            "invalid-input",
        ),
        (
            "settings",
            "settings_update",
            json!({"patch": {"op": "setStrokeWidth", "value": "thin"}}),
            "invalid-input",
        ),
        (
            "settings",
            "settings_update",
            json!({"patch": {"op": "setFontSize", "value": 15}}),
            "settings-invalid",
        ),
        (
            "settings",
            "settings_update",
            json!({"patch": {"op": "setFontSize", "value": 300}}),
            "invalid-input",
        ),
        (
            "settings",
            "settings_update",
            json!({"patch": {"op": "setArrowStyle", "value": "wavy"}}),
            "invalid-input",
        ),
        (
            "settings",
            "settings_update",
            json!({"patch": {"op": "setMosaicMode", "value": "smear"}}),
            "invalid-input",
        ),
        (
            "settings",
            "settings_update",
            json!({"patch": {"op": "setMosaicIntensity", "value": 11}}),
            "settings-invalid",
        ),
        (
            "settings",
            "settings_update",
            json!({"patch": {"op": "setMosaicIntensity", "value": 2.5}}),
            "invalid-input",
        ),
        (
            "settings",
            "settings_update",
            json!({"patch": {"op": "setAutoCheck", "value": "false"}}),
            "invalid-input",
        ),
        (
            "settings",
            "settings_update",
            json!({"patch": {"op": "setAutoDownload", "value": 0}}),
            "invalid-input",
        ),
        ("settings", "shortcut_recording", json!({}), "invalid-input"),
        (
            "settings",
            "shortcut_recording",
            json!({"active": 1}),
            "invalid-input",
        ),
        (
            "editor-1",
            "shortcut_recording",
            json!({"active": true}),
            "invalid-input",
        ),
        ("quick-card", "pick_save_folder", json!({}), "invalid-input"),
        (
            "quick-card",
            "permission_status",
            json!({}),
            "invalid-input",
        ),
        (
            "settings",
            "request_screen_recording",
            json!({}),
            "invalid-input",
        ),
        (
            "overlay-1",
            "open_screen_recording_settings",
            json!({}),
            "invalid-input",
        ),
        ("settings", "onboarding_close", json!({}), "invalid-input"),
        ("settings", "onboarding_restart", json!({}), "invalid-input"),
        ("rogue", "app_info", json!({}), "invalid-input"),
        (
            "settings",
            "report_frontend_error",
            json!({"code": "Bad Code", "where": "settings"}),
            "invalid-input",
        ),
        (
            "settings",
            "report_frontend_error",
            json!({"code": "a".repeat(65), "where": "settings"}),
            "invalid-input",
        ),
        (
            "settings",
            "report_frontend_error",
            json!({"code": "internal", "where": "tray"}),
            "invalid-input",
        ),
        (
            "rogue",
            "report_frontend_error",
            json!({"code": "internal", "where": "settings"}),
            "invalid-input",
        ),
    ];
    for (label, cmd, args, expected) in cases {
        assert_eq!(
            code(h.invoke(label, cmd, args.clone())),
            expected,
            "{label} {cmd} {args}"
        );
    }
    assert_eq!(h.opener.opened(), [""; 0]);

    let rgba = |w: usize, h: usize| vec![0u8; w * h * 4];
    let finish_cases: Vec<(&str, Option<Value>, Vec<u8>, &str)> = vec![
        ("overlay-1", None, rgba(1, 1), "invalid-input"),
        (
            "overlay-1",
            Some(meta(capture, 1, 0, 0)),
            Vec::new(),
            "invalid-input",
        ),
        (
            "overlay-1",
            Some(meta(capture, 1, 100_000, 100_000)),
            rgba(1, 1),
            "too-large",
        ),
        (
            "overlay-1",
            Some(meta(capture, 1, 401, 10)),
            rgba(401, 10),
            "too-large",
        ),
        (
            "overlay-1",
            Some(meta(capture, 1, 2, 2)),
            rgba(2, 1),
            "invalid-input",
        ),
        (
            "overlay-1",
            Some(meta(capture, 2, 2, 2)),
            rgba(2, 2),
            "invalid-input",
        ),
        (
            "overlay-1",
            Some(meta(capture + 7, 1, 2, 2)),
            rgba(2, 2),
            "capture-inactive",
        ),
        (
            "overlay-1",
            Some(changed(meta(capture, 1, 1, 1), "", "capture", json!(-1))),
            rgba(1, 1),
            "invalid-input",
        ),
        (
            "overlay-1",
            Some(changed(
                meta(capture, 1, 1, 1),
                "",
                "path",
                json!("../../etc/passwd"),
            )),
            rgba(1, 1),
            "invalid-input",
        ),
        (
            "overlay-1",
            Some(changed(meta(capture, 1, 2, 2), "/rect", "x", json!(399))),
            rgba(2, 2),
            "invalid-input",
        ),
        (
            "overlay-1",
            Some(changed(meta(capture, 1, 2, 2), "/rect", "width", json!(9))),
            rgba(2, 2),
            "invalid-input",
        ),
        (
            "overlay-1",
            Some(changed(
                meta(capture, 1, 2, 2),
                "/rect",
                "title",
                json!("Inbox"),
            )),
            rgba(2, 2),
            "invalid-input",
        ),
        (
            "overlay-1",
            Some(changed(meta(capture, 1, 2, 2), "", "source", json!("full"))),
            rgba(2, 2),
            "invalid-input",
        ),
        (
            "quick-card",
            Some(meta(capture, 1, 2, 2)),
            rgba(2, 2),
            "invalid-input",
        ),
    ];
    for (label, meta, body, expected) in finish_cases {
        assert_eq!(
            code(h.finish(label, meta.clone(), body, None)),
            expected,
            "{label} {meta:?}"
        );
    }
    let valid_meta = HeaderMap::from_iter([(
        HeaderName::from_static("x-glintshot-meta"),
        HeaderValue::from_str(&meta(capture, 1, 1, 1).to_string()).unwrap(),
    )]);
    let json_pixels = InvokeBody::Json(json!([0, 0, 0, 0]));
    assert_eq!(
        code(h.request("overlay-1", "overlay_finish", json_pixels, valid_meta)),
        "invalid-input"
    );

    assert_eq!(
        h.state().driver.active_capture().map(|c| c.0),
        Some(capture)
    );
    assert_eq!(h.files(), before);
    assert!(h.clipboard.writes().is_empty());
    assert_eq!(h.ui.count(UiMethod::ShowQuickCard), 0);
}

const IMAGE_SIZE: (u32, u32) = (3, 2);

fn encoded_image(format: ImageFormat) -> Vec<u8> {
    let (width, height) = IMAGE_SIZE;
    let rgba = vec![200; (width * height * 4) as usize];
    encode(&rgba, width, height, format).unwrap()
}

fn jpeg_one_pixel_over_the_limit() -> Vec<u8> {
    let mut jpeg = encoded_image(ImageFormat::Jpg);
    let frame = jpeg
        .windows(2)
        .position(|marker| marker == [0xff, 0xc0])
        .unwrap();
    jpeg[frame + 5..frame + 7].copy_from_slice(&3_561_u16.to_be_bytes());
    jpeg[frame + 7..frame + 9].copy_from_slice(&14_041_u16.to_be_bytes());
    jpeg
}

#[test]
fn insert_image_pick_returns_the_bytes_of_the_chosen_file() {
    let h = harness(PermissionState::Granted);
    h.start_capture();
    for (name, format) in [
        ("a.png", ImageFormat::Png),
        ("b.jpg", ImageFormat::Jpg),
        ("c.webp", ImageFormat::Webp),
    ] {
        let bytes = encoded_image(format);
        h.shell.set_image(Some(h.image_file(name, &bytes)));
        assert_eq!(h.pick_image(json!({})), Ok(bytes.clone()));
        assert_eq!(h.pick_image(json!({"path": "/etc/passwd"})), Ok(bytes));
    }
    assert_eq!(h.shell.calls(), ["pick_image:overlay-1"; 6]);
}

#[test]
fn insert_image_pick_refuses_files_that_are_no_accepted_image() {
    let h = harness(PermissionState::Granted);
    h.start_capture();
    let png = encoded_image(ImageFormat::Png);
    let too_long = h.image_file("long.png", &png);
    std::fs::File::options()
        .write(true)
        .open(&too_long)
        .unwrap()
        .set_len(MAX_IMAGE_FILE_BYTES + 1)
        .unwrap();
    let cases = [
        h.image_file("cut.png", &png[..20]),
        h.image_file("big.jpg", &jpeg_one_pixel_over_the_limit()),
        h.image_file("still.gif", b"GIF89a\x01\0\x01\0\0\0\0;"),
        h.image_file("empty.png", b""),
        too_long,
        h.dir.path().join("missing.png"),
        h.dir.path().to_path_buf(),
    ];
    for path in cases {
        h.shell.set_image(Some(path.clone()));
        let refused = h.pick_image(json!({})).unwrap_err();
        assert_eq!(
            refused,
            json!({"code": "image-invalid", "messageKey": "error.image-invalid", "params": {}}),
            "{path:?}"
        );
    }
    h.shell.set_image(None);
    assert_eq!(
        h.pick_image(json!({})).unwrap_err()["code"],
        json!("dialog-cancelled")
    );
}

#[test]
fn insert_image_pick_needs_an_active_capture() {
    let h = harness(PermissionState::Granted);
    let png = encoded_image(ImageFormat::Png);
    h.shell.set_image(Some(h.image_file("a.png", &png)));
    let inactive = |h: &Harness| h.pick_image(json!({})).unwrap_err()["code"].clone();
    assert_eq!(inactive(&h), json!("capture-inactive"));
    assert!(h.shell.calls().is_empty());

    let capture = CaptureId(h.start_capture());
    let driver = Arc::clone(&h.state().driver);
    h.shell.while_picking(move || {
        driver
            .dispatch(ControllerEvent::Cancel { capture })
            .unwrap();
    });
    assert_eq!(inactive(&h), json!("capture-inactive"));
    assert_eq!(h.shell.calls(), ["pick_image:overlay-1"]);
    let open = &h.state().flags.image_dialog_open;
    assert!(!open.load(Ordering::SeqCst));
}

#[test]
fn insert_image_pick_opens_no_dialog_when_the_capture_ends_just_before() {
    let h = harness(PermissionState::Granted);
    let capture = CaptureId(h.start_capture());
    let driver = Arc::clone(&h.state().driver);
    h.shell.before_dialog(move || {
        driver
            .dispatch(ControllerEvent::Cancel { capture })
            .unwrap();
    });
    let refused = h.pick_image(json!({})).unwrap_err();
    assert_eq!(refused["code"], json!("capture-inactive"));
    assert!(h.shell.calls().is_empty());
    let open = &h.state().flags.image_dialog_open;
    assert!(!open.load(Ordering::SeqCst));
}

#[test]
fn insert_image_pick_gives_a_later_capture_neither_the_dialog_nor_its_answer() {
    let h = harness(PermissionState::Granted);
    let png = encoded_image(ImageFormat::Png);
    h.shell.set_image(Some(h.image_file("a.png", &png)));
    let replaced = |capture: u64| {
        let driver = Arc::clone(&h.state().driver);
        let clock = Arc::clone(&h.clock);
        move || {
            let capture = CaptureId(capture);
            let mode = CaptureMode::Area;
            driver
                .dispatch(ControllerEvent::Cancel { capture })
                .unwrap();
            clock.advance(1_000);
            driver.dispatch(ControllerEvent::Trigger { mode }).unwrap();
            assert!(driver.active_capture().is_some_and(|now| now != capture));
        }
    };

    h.shell.before_dialog(replaced(h.start_capture()));
    let refused = h.pick_image(json!({})).unwrap_err();
    assert_eq!(refused["code"], json!("capture-inactive"));
    assert!(h.shell.calls().is_empty());

    let second = h.state().driver.active_capture().unwrap();
    h.shell.while_picking(replaced(second.0));
    let refused = h.pick_image(json!({})).unwrap_err();
    assert_eq!(refused["code"], json!("capture-inactive"));
    assert_eq!(h.shell.calls(), ["pick_image:overlay-1"]);
    assert_eq!(h.pick_image(json!({})), Ok(png));
}

#[test]
fn insert_image_pick_opens_one_dialog_at_a_time() {
    let h = harness(PermissionState::Granted);
    h.start_capture();
    let png = encoded_image(ImageFormat::Png);
    h.shell.set_image(Some(h.image_file("a.png", &png)));
    let other = h.windows["overlay-2"].clone();
    let second = Arc::new(Mutex::new(None));
    let seen = Arc::clone(&second);
    h.shell.while_picking(move || {
        *seen.lock().unwrap() = Some(pick_image(&other, json!({})));
    });
    assert_eq!(h.pick_image(json!({})), Ok(png.clone()));
    let refused = second.lock().unwrap().take().unwrap().unwrap_err();
    assert_eq!(refused["code"], json!("invalid-input"));
    assert_eq!(h.shell.calls(), ["pick_image:overlay-1"]);

    h.shell.set_image(None);
    h.pick_image(json!({})).unwrap_err();
    h.shell.set_image(Some(h.dir.path().join("a.png")));
    assert_eq!(h.pick_image(json!({})), Ok(png));
}

#[test]
fn insert_image_pick_can_open_again_while_a_chosen_file_is_still_read() {
    let h = harness(PermissionState::Granted);
    h.start_capture();
    let png = encoded_image(ImageFormat::Png);
    h.shell.set_image(Some(h.image_file("a.png", &png)));
    let other = h.windows["overlay-2"].clone();
    let second = Arc::new(Mutex::new(None));
    let seen = Arc::clone(&second);
    h.fs.while_reading(move || {
        *seen.lock().unwrap() = Some(pick_image(&other, json!({})));
    });
    assert_eq!(h.pick_image(json!({})), Ok(png.clone()));
    assert_eq!(second.lock().unwrap().take(), Some(Ok(png)));
}

#[test]
fn insert_image_pick_refuses_a_pipe_and_can_open_again() {
    let h = harness(PermissionState::Granted);
    h.start_capture();
    let pipe = h.dir.path().join("pipe.png");
    let made = std::process::Command::new("mkfifo").arg(&pipe).status();
    assert!(made.unwrap().success());
    h.shell.set_image(Some(pipe.clone()));
    let window = h.windows["overlay-1"].clone();
    let (done, answer) = std::sync::mpsc::channel();
    std::thread::spawn(move || done.send(pick_image(&window, json!({}))));
    let answer = answer.recv_timeout(std::time::Duration::from_secs(5));
    if answer.is_err() {
        drop(std::fs::File::options().write(true).open(&pipe).unwrap());
    }
    assert_eq!(answer.unwrap().unwrap_err()["code"], json!("image-invalid"));

    let png = encoded_image(ImageFormat::Png);
    h.shell.set_image(Some(h.image_file("a.png", &png)));
    assert_eq!(h.pick_image(json!({})), Ok(png));
}

#[test]
fn pick_save_folder_rejects_unwritable_traversal_and_symlink_escape() {
    let h = harness(PermissionState::Granted);
    let link = h.dir.path().join("escape");
    std::os::unix::fs::symlink("/etc", &link).unwrap();
    let before = h.files();
    let folder_before = h.state().settings.get().general.save.folder;
    let cases: Vec<(Option<PathBuf>, &str)> = vec![
        (None, "dialog-cancelled"),
        (
            Some(h.dir.path().join("../../etc/passwd")),
            "save-folder-invalid",
        ),
        (Some(PathBuf::from("/etc")), "save-folder-invalid"),
        (Some(link), "save-folder-invalid"),
        (Some(h.dir.path().join("missing")), "save-folder-invalid"),
    ];
    for (folder, expected) in cases {
        h.shell.set_folder(folder.clone());
        assert_eq!(
            code(h.invoke("settings", "pick_save_folder", json!({}))),
            expected,
            "{folder:?}"
        );
    }
    assert_eq!(h.state().settings.get().general.save.folder, folder_before);
    assert_eq!(h.files(), before);
}

#[test]
fn pick_save_folder_persists_the_canonical_folder() {
    let h = harness(PermissionState::Granted);
    let chosen = h.dir.path().join("shots");
    std::fs::create_dir_all(&chosen).unwrap();
    h.shell.set_folder(Some(chosen.join("..").join("shots")));
    let view = h.invoke("settings", "pick_save_folder", json!({})).unwrap();
    assert_eq!(view["saveFolderName"], json!("shots"));
    assert_eq!(
        h.state().settings.get().general.save.folder,
        std::fs::canonicalize(&chosen).unwrap()
    );
}

#[test]
fn settings_get_abbreviates_a_save_folder_in_the_home_directory() {
    let h = harness(PermissionState::Granted);
    let home = h.app.path().home_dir().unwrap();
    h.state()
        .settings
        .set_save_folder(home.join("Work").join("Shots"))
        .unwrap();
    let view = h.invoke("settings", "settings_get", json!({})).unwrap();
    assert_eq!(view["saveFolderParent"], json!("~/Work/"));
    assert_eq!(view["saveFolderName"], json!("Shots"));
}

#[test]
fn overlay_commands_drive_the_capture() {
    let h = harness(PermissionState::Granted);
    assert_eq!(
        h.invoke("overlay-2", "overlay_ready", json!({"monitorId": 2})),
        Ok(Value::Null)
    );
    assert_eq!(h.shell.calls(), ["overlay_ready:2"]);

    let capture = h.start_capture();
    assert_eq!(
        h.invoke(
            "overlay-1",
            "overlay_painted",
            json!({"captureId": capture, "monitorId": 1})
        ),
        Ok(Value::Null)
    );
    let claims = h.events("overlay:selection-claimed");
    assert_eq!(
        h.invoke(
            "overlay-1",
            "overlay_claim_selection",
            json!({"captureId": capture, "monitorId": 1})
        ),
        Ok(Value::Null)
    );
    assert_eq!(
        *claims.lock().unwrap(),
        [json!({"captureId": capture, "monitorId": 1})]
    );
    assert_eq!(
        h.invoke(
            "overlay-1",
            "overlay_cancel",
            json!({"captureId": capture + 5})
        ),
        Ok(Value::Null)
    );
    assert_eq!(
        h.state().driver.active_capture().map(|c| c.0),
        Some(capture)
    );
    assert_eq!(
        h.invoke("overlay-2", "overlay_cancel", json!({"captureId": capture})),
        Ok(Value::Null)
    );
    assert_eq!(h.state().driver.active_capture(), None);
    assert_eq!(h.state().frames.len(), 0);
}

#[test]
fn overlay_finish_runs_post_capture_once_and_accepts_export_ms() {
    let h = harness(PermissionState::Granted);
    let capture = h.start_capture();
    let outcome = h
        .finish(
            "overlay-1",
            Some(meta(capture, 1, 4, 2)),
            vec![200; 4 * 2 * 4],
            Some("125"),
        )
        .unwrap();
    let shot = outcome["shotId"].as_u64().unwrap();
    assert_eq!(outcome, json!({"kind": "shot", "shotId": shot}));
    assert_eq!(h.state().driver.active_capture(), None);
    assert_eq!(h.clipboard.writes().len(), 1);
    assert!(
        h.state()
            .recents
            .list()
            .iter()
            .any(|r| r.id == ShotId(shot))
    );
    assert_eq!(
        code(h.finish(
            "overlay-1",
            Some(meta(capture, 1, 4, 2)),
            vec![200; 32],
            Some("125")
        )),
        "capture-inactive"
    );
}

#[derive(Clone, Default)]
struct Warnings(Arc<Mutex<Vec<BTreeMap<&'static str, String>>>>);

struct EventFields<'a>(&'a mut BTreeMap<&'static str, String>);

impl Visit for EventFields<'_> {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        self.0.insert(field.name(), format!("{value:?}"));
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        self.0.insert(field.name(), value.to_owned());
    }
}

impl<S: tracing::Subscriber> Layer<S> for Warnings {
    fn on_event(&self, event: &tracing::Event<'_>, _ctx: Context<'_, S>) {
        if *event.metadata().level() == tracing::Level::WARN {
            let mut fields = BTreeMap::new();
            event.record(&mut EventFields(&mut fields));
            self.0.lock().unwrap().push(fields);
        }
    }
}

const ACTIONS: [&str; 5] = ["done", "copy", "save", "pin", "ocr"];

fn area_meta(capture: u64, action: &str) -> Value {
    changed(meta(capture, 1, 4, 2), "", "action", json!(action))
}

fn assert_nothing_written(h: &Harness, before: &BTreeMap<PathBuf, Vec<u8>>, ctx: &str) {
    assert_eq!(h.clipboard.writes().len(), 0, "{ctx}");
    assert_nothing_kept(h, before, ctx);
}

fn assert_nothing_kept(h: &Harness, before: &BTreeMap<PathBuf, Vec<u8>>, ctx: &str) {
    let state = h.state();
    assert_eq!(state.shots.len(), 0, "{ctx}");
    assert_eq!(h.files(), *before, "{ctx}");
    assert_eq!(h.ui.count(UiMethod::ShowQuickCard), 0, "{ctx}");
    assert_eq!(h.ui.count(UiMethod::OpenPin), 0, "{ctx}");
    assert!(state.recents.list().is_empty(), "{ctx}");
    assert_eq!(state.app_state.snapshot().last_area, None, "{ctx}");
}

#[test]
fn a_finish_the_capture_does_not_accept_writes_nothing() {
    for reading in [true, false] {
        let h = harness(PermissionState::Granted);
        let capture = h.start_capture();
        let driver = Arc::clone(&h.state().driver);
        let guard = driver.begin_reading(CaptureId(capture), 10_000).unwrap();
        if !reading {
            drop(guard);
            assert_eq!(driver.active_capture(), None);
        }
        let before = h.files();
        for action in ACTIONS {
            let ctx = format!("{action} reading={reading}");
            let finish = area_meta(capture, action);
            let answer = h.finish("overlay-1", Some(finish.clone()), vec![200; 32], None);
            assert_eq!(code(answer), "capture-inactive", "{ctx}");

            let request = FinishRequest {
                meta: parse_finish_meta(&finish.to_string()).unwrap(),
                rgba: vec![200; 32],
                area: Some(area_on_the_first_monitor(FINISHED_RECT)),
                export_ms: None,
            };
            let warnings = Warnings::default();
            let refused = tracing::subscriber::with_default(
                tracing_subscriber::registry().with(warnings.clone()),
                || finish_capture(&driver, &h.state().post, &h.state().reader, request),
            );
            assert_eq!(
                refused.unwrap_err(),
                CommandError::new(ErrorCode::CaptureInactive),
                "{ctx}"
            );
            let logged = BTreeMap::from([
                ("code", "finish_refused".to_owned()),
                ("action", action.to_owned()),
            ]);
            assert_eq!(*warnings.0.lock().unwrap(), [logged], "{ctx}");
            assert_nothing_written(&h, &before, &ctx);
        }
        assert_eq!(driver.active_capture().is_some(), reading);
    }
}

fn text_meta(capture: u64) -> Value {
    changed(meta(capture, 1, 8, 4), "", "action", json!("ocr"))
}

fn text_headers(capture: u64) -> HeaderMap {
    HeaderMap::from_iter([(
        HeaderName::from_static("x-glintshot-meta"),
        HeaderValue::from_str(&text_meta(capture).to_string()).unwrap(),
    )])
}

#[test]
fn text_goes_to_the_clipboard_and_nowhere_else() {
    let h = harness(PermissionState::Granted);
    let before = h.files();
    let capture = h.start_capture();
    let answer = h.finish("overlay-1", Some(text_meta(capture)), vec![200; 128], None);
    let chars = FOUND_TEXT.len();
    assert_eq!(
        answer,
        Ok(json!({"kind": "text", "status": "copied", "chars": chars}))
    );
    let writes = h.clipboard.writes();
    assert_eq!(writes.len(), 1);
    let text = FOUND_TEXT.as_bytes().to_vec();
    assert_eq!(writes[0].entries, [(ClipboardFormat::PlainText, text)]);
    assert_nothing_kept(&h, &before, "ocr");
    assert_eq!(h.state().frames.len(), 0);
    assert_eq!(h.state().driver.active_capture(), None);
    assert!(!format!("{:?}", h.ui.calls()).contains(FOUND_TEXT));
}

#[test]
fn a_selection_too_small_to_read_has_no_text() {
    let h = harness(PermissionState::Granted);
    let before = h.files();
    let capture = h.start_capture();
    let finish = area_meta(capture, "ocr");
    assert_eq!(
        h.finish("overlay-1", Some(finish), vec![200; 32], None),
        Ok(json!({"kind": "text", "status": "no-text", "chars": 0}))
    );
    assert_nothing_written(&h, &before, "ocr");
    assert_eq!(h.ocr.requests().len(), 0);
}

#[test]
fn the_engine_reads_exactly_the_pixels_that_done_encodes() {
    let h = harness(PermissionState::Granted);
    let exported: Vec<u8> = (0..8 * 4)
        .flat_map(|i: u8| [i.wrapping_mul(37), i.wrapping_mul(91), i, 255])
        .collect();
    let capture = h.start_capture();
    h.finish(
        "overlay-1",
        Some(text_meta(capture)),
        exported.clone(),
        None,
    )
    .unwrap();
    let read = h.ocr.requests().remove(0);
    assert_eq!((read.stride, read.tile.width, read.tile.height), (32, 8, 4));

    h.clock.advance(301);
    let done = changed(text_meta(h.start_capture()), "", "action", json!("done"));
    h.finish("overlay-1", Some(done), exported, None).unwrap();
    let writes = h.clipboard.writes();
    let (format, png) = &writes[1].entries[0];
    assert_eq!(*format, ClipboardFormat::Png);
    assert_eq!(decode_png(png).unwrap(), (read.pixels.to_vec(), 8, 4));
}

#[test]
fn esc_ends_a_read_whose_engine_still_works() {
    let h = harness(PermissionState::Granted);
    h.ocr.push_script(OcrScript::Block);
    let capture = h.start_capture();
    let before = h.files();
    let answer = std::thread::scope(|scope| {
        let window = h.windows["overlay-1"].clone();
        let headers = text_headers(capture);
        let finish = scope.spawn(move || {
            send(
                &window,
                "overlay_finish",
                InvokeBody::Raw(vec![200; 128]),
                headers,
            )
            .map(|body| body.deserialize::<Value>().unwrap())
        });
        let asked = || finish.is_finished() || !h.ocr.requests().is_empty();
        while !asked() {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(
            h.invoke("overlay-2", "overlay_cancel", json!({"captureId": capture})),
            Ok(Value::Null)
        );
        finish.join().unwrap()
    });
    assert_eq!(
        answer,
        Ok(json!({"kind": "text", "status": "cancelled", "chars": 0}))
    );
    assert_eq!(h.ui.count(UiMethod::Toast), 0);
    assert_nothing_written(&h, &before, "esc");
    h.ocr.release();
}

#[test]
fn the_thread_of_the_window_only_hands_a_read_over() {
    const COMMAND_BUDGET: Duration = Duration::from_millis(16);
    const ENGINE_WORKS: Duration = Duration::from_millis(100);
    let h = harness(PermissionState::Granted);
    let fastest = (0..3)
        .map(|_| {
            h.ocr.push_script(OcrScript::Block);
            let headers = text_headers(h.start_capture());
            let request =
                invoke_request("overlay_finish", InvokeBody::Raw(vec![200; 128]), headers);
            let window = h.windows["overlay-1"].clone();
            let (answered, answer) = mpsc::channel();
            std::thread::scope(|scope| {
                scope.spawn(|| {
                    std::thread::sleep(ENGINE_WORKS);
                    h.ocr.release();
                });
                let called = Instant::now();
                window.on_message(
                    request,
                    Box::new(move |_, _, response, _, _| answered.send(response).unwrap()),
                );
                let held = called.elapsed();
                let response = answer.recv_timeout(Duration::from_secs(10)).unwrap();
                assert!(matches!(response, InvokeResponse::Ok(_)));
                h.clock.advance(301);
                held
            })
        })
        .min()
        .unwrap();
    assert!(fastest <= COMMAND_BUDGET, "held for {fastest:?}");
    assert_eq!(h.clipboard.writes().len(), 3);
}

#[test]
fn two_finishes_at_the_same_moment_give_one_output() {
    let h = harness(PermissionState::Granted);
    for round in 1..=50 {
        let capture = h.start_capture();
        let start = Arc::new(Barrier::new(2));
        let workers = [(); 2].map(|()| {
            let (driver, post) = (Arc::clone(&h.state().driver), Arc::clone(&h.state().post));
            let reader = Arc::clone(&h.state().reader);
            let start = Arc::clone(&start);
            let finish = area_meta(capture, "copy").to_string();
            std::thread::spawn(move || {
                let request = FinishRequest {
                    meta: parse_finish_meta(&finish).unwrap(),
                    rgba: vec![200; 32],
                    area: None,
                    export_ms: None,
                };
                start.wait();
                finish_capture(&driver, &post, &reader, request).is_ok()
            })
        });
        let accepted = workers.map(|worker| worker.join().unwrap());
        assert_eq!(accepted.iter().filter(|ok| **ok).count(), 1, "{round}");
        assert_eq!(h.clipboard.writes().len(), round);
        h.clock.advance(301);
    }
}

#[test]
fn a_selection_cannot_be_claimed_while_text_is_read() {
    let h = harness(PermissionState::Granted);
    let capture = h.start_capture();
    let claims = h.events("overlay:selection-claimed");
    let guard = h
        .state()
        .driver
        .begin_reading(CaptureId(capture), 10_000)
        .unwrap();
    let claim = json!({"captureId": capture, "monitorId": 1});
    assert_eq!(
        code(h.invoke("overlay-1", "overlay_claim_selection", claim)),
        "capture-inactive"
    );
    assert_eq!(*claims.lock().unwrap(), [] as [Value; 0]);
    assert_eq!(
        h.invoke("overlay-1", "overlay_cancel", json!({"captureId": capture})),
        Ok(Value::Null)
    );
    assert_eq!(h.state().driver.active_capture(), None);
    drop(guard);
}

fn finish_area(h: &Harness, source: &str) -> Option<LastArea> {
    let capture = h.start_capture();
    let app = h.app.handle().clone();
    let during_run = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&during_run);
    h.ui.set_hook(
        UiMethod::RefreshTray,
        Arc::new(move || {
            let state = app.state::<AppState>();
            seen.lock()
                .unwrap()
                .push(state.app_state.snapshot().last_area);
        }),
    );
    let before = h.state().app_state.snapshot().last_area;
    let mut finish = meta(capture, 1, 4, 2);
    finish["rect"] = json!({"x": 30, "y": 20, "width": 8, "height": 4});
    finish["source"] = json!(source);
    let outcome = h.finish("overlay-1", Some(finish), vec![200; 32], None);
    assert!(outcome.is_ok(), "{outcome:?}");
    assert_eq!(*during_run.lock().unwrap(), [before]);
    h.state().app_state.snapshot().last_area
}

fn area_on_the_first_monitor(rect: PhysRect) -> LastArea {
    LastArea {
        monitor_id: MonitorId(1),
        monitor_name: "Mock 1".to_owned(),
        monitor_size: PhysSize {
            width: 400,
            height: 200,
        },
        rect,
        scale: 2.0,
    }
}

const FINISHED_RECT: PhysRect = PhysRect {
    x: 30,
    y: 20,
    width: 8,
    height: 4,
};

#[test]
fn area_finish_stores_last_area() {
    let h = harness(PermissionState::Granted);
    let stored = area_on_the_first_monitor(FINISHED_RECT);
    assert_eq!(finish_area(&h, "area"), Some(stored));
    let state = h.files().remove(&h.dir.path().join("data/state.json"));
    let state: Value = serde_json::from_slice(&state.unwrap()).unwrap();
    assert_eq!(
        state["lastArea"]["rect"],
        json!({"x": 30, "y": 20, "width": 8, "height": 4})
    );
}

#[test]
fn window_finish_keeps_last_area() {
    let h = harness(PermissionState::Granted);
    assert_eq!(finish_area(&h, "window"), None);
    let h = harness(PermissionState::Granted);
    let earlier = area_on_the_first_monitor(PhysRect {
        x: 1,
        ..FINISHED_RECT
    });
    h.state()
        .app_state
        .update(|s| s.last_area = Some(earlier.clone()))
        .unwrap();
    assert_eq!(finish_area(&h, "window"), Some(earlier));
}

#[test]
fn an_accepted_finish_flashes_where_the_shot_was_before_it_is_built_and_copied() {
    let h = harness(PermissionState::Granted);
    h.patch(json!({"op": "setPlaySound", "value": true}))
        .unwrap();
    let capture = h.start_capture();
    let log = Arc::new(Mutex::new(Vec::new()));
    let hook = || -> CallHook {
        let (log, app) = (Arc::clone(&log), h.app.handle().clone());
        Arc::new(move |call| {
            let state = app.state::<AppState>();
            let closed = state.driver.active_capture().is_none();
            log.lock().unwrap().push((call, closed, state.shots.len()));
        })
    };
    h.shutter.set_hook(hook());
    h.sound.set_hook(hook());
    h.clipboard.set_hook(hook());

    let mut finish = area_meta(capture, "done");
    finish["rect"] = json!({"x": 30, "y": 20, "width": 8, "height": 4});
    for accepted in [true, false] {
        let answer = h.finish("overlay-1", Some(finish.clone()), vec![200; 32], None);
        assert_eq!(answer.is_ok(), accepted, "{answer:?}");
        assert_eq!(
            *log.lock().unwrap(),
            [
                ("flash", true, 0),
                ("play_shutter", true, 0),
                ("clipboard_write", true, 1)
            ]
        );
    }
    let covered = LogicalRect {
        x: 15.0,
        y: 10.0,
        width: 4.0,
        height: 2.0,
    };
    assert_eq!(h.shutter.flashes(), [(covered, MonitorId(1))]);
    let place = h.state().shots.get(ShotId(1)).unwrap().place;
    assert_eq!(place, Some(covered));
}

#[test]
fn a_copied_capture_flashes_and_sounds_once() {
    let h = harness(PermissionState::Granted);
    h.patch(json!({"op": "setPlaySound", "value": true}))
        .unwrap();
    let capture = h.start_capture();
    let mut finish = area_meta(capture, "copy");
    finish["rect"] = json!({"x": 30, "y": 20, "width": 8, "height": 4});
    h.finish("overlay-1", Some(finish), vec![200; 32], None)
        .unwrap();
    assert_eq!(h.sound.plays(), 1);
    assert_eq!(h.shutter.flashes().len(), 1);
}

#[test]
fn a_finish_on_a_monitor_that_is_gone_only_sounds() {
    let h = harness(PermissionState::Granted);
    h.patch(json!({"op": "setPlaySound", "value": true}))
        .unwrap();
    let capture = h.start_capture();
    let request = FinishRequest {
        meta: parse_finish_meta(
            &changed(meta(capture, 9, 4, 2), "", "action", json!("done")).to_string(),
        )
        .unwrap(),
        rgba: vec![200; 32],
        area: None,
        export_ms: None,
    };
    let state = h.state();
    let finished = finish_capture(&state.driver, &state.post, &state.reader, request);
    assert!(finished.is_ok());
    assert_eq!(h.sound.plays(), 1);
    assert_eq!(h.shutter.flashes(), []);
}

#[test]
fn finish_with_failing_build_shows_toast() {
    let h = harness(PermissionState::Granted);
    let finish = parse_finish_meta(&meta(1, 1, 4, 2).to_string()).unwrap();
    let failed = build_finished_shot(&h.state().post, &finish, vec![200; 7], None);
    assert_eq!(failed.err().map(|e| e.code), Some(ErrorCode::CaptureFailed));
    let toasts: Vec<_> =
        h.ui.calls()
            .into_iter()
            .filter_map(|call| match call {
                UiCall::Toast { spec, monitor } => Some((spec.key, monitor)),
                _ => None,
            })
            .collect();
    assert_eq!(toasts, [(ToastKey::CaptureFailed, None)]);
    assert_eq!(h.state().shots.len(), 0);
}

#[derive(Clone, Default)]
struct ExportTimes(Arc<Mutex<Vec<u64>>>);

impl Visit for ExportTimes {
    fn record_u64(&mut self, field: &Field, value: u64) {
        if field.name() == "export_ms" {
            self.0.lock().unwrap().push(value);
        }
    }

    fn record_debug(&mut self, _: &Field, _: &dyn std::fmt::Debug) {}
}

impl<S: tracing::Subscriber> Layer<S> for ExportTimes {
    fn on_new_span(&self, attrs: &Attributes<'_>, _: &Id, _: Context<'_, S>) {
        attrs.record(&mut self.clone());
    }
}

#[derive(Clone, Default)]
struct EditorOpenTimes(Arc<Mutex<Vec<u64>>>);

impl Visit for EditorOpenTimes {
    fn record_u64(&mut self, field: &Field, value: u64) {
        if field.name() == "editor_open_ms" {
            self.0.lock().unwrap().push(value);
        }
    }

    fn record_debug(&mut self, _: &Field, _: &dyn std::fmt::Debug) {}
}

impl<S: tracing::Subscriber> Layer<S> for EditorOpenTimes {
    fn on_new_span(&self, attrs: &Attributes<'_>, _: &Id, _: Context<'_, S>) {
        attrs.record(&mut self.clone());
    }
}

struct Traces {
    times: ExportTimes,
    opens: EditorOpenTimes,
    log: clipboard::Log,
}

fn traces() -> &'static Traces {
    static TRACES: OnceLock<Traces> = OnceLock::new();
    TRACES.get_or_init(|| {
        let traces = Traces {
            times: ExportTimes::default(),
            opens: EditorOpenTimes::default(),
            log: clipboard::Log::default(),
        };
        let log = traces.log.clone();
        let lines = tracing_subscriber::fmt::layer()
            .with_ansi(false)
            .with_writer(move || log.clone());
        tracing::subscriber::set_global_default(
            tracing_subscriber::registry()
                .with(traces.times.clone())
                .with(traces.opens.clone())
                .with(lines),
        )
        .unwrap();
        traces
    })
}

fn editor_spans_are_recorded(times: &ExportTimes, opens: &EditorOpenTimes) {
    let h = harness(PermissionState::Granted);
    let id = h.open_editor(5);
    assert_eq!(h.state().editor_pages.get(id).unwrap().created_ms, 0);
    h.clock.advance(4_242);
    let painted = |opens: &EditorOpenTimes| {
        let seen = opens.0.lock().unwrap();
        seen.iter().filter(|ms| **ms == 4_242).count()
    };
    assert_eq!(
        code(h.invoke("editor-2", "editor_painted", json!({}))),
        "not-found"
    );
    assert_eq!(painted(opens), 0);
    assert_eq!(
        h.invoke("editor-1", "editor_painted", json!({})),
        Ok(Value::Null)
    );
    assert_eq!(painted(opens), 1);
    let mut headers = HeaderMap::new();
    headers.insert(
        HeaderName::from_static("x-glintshot-meta"),
        HeaderValue::from_str(&export_meta("copy", 0).to_string()).unwrap(),
    );
    headers.insert(
        HeaderName::from_static("x-glintshot-export-ms"),
        HeaderValue::from_static("777"),
    );
    assert_eq!(
        h.request(
            "editor-1",
            "editor_export",
            InvokeBody::Raw(vec![3; 8]),
            headers
        ),
        Ok(json!({"kind": "copied"}))
    );
    let seen = times.0.lock().unwrap().clone();
    assert_eq!(seen.iter().filter(|ms| **ms == 777).count(), 1);
}

#[test]
fn overlay_finish_records_only_an_in_range_export_time() {
    let Traces { times, opens, .. } = traces();
    editor_spans_are_recorded(times, opens);
    for export_ms in ["4321", "60001"] {
        let h = harness(PermissionState::Granted);
        let capture = h.start_capture();
        let outcome = h.finish(
            "overlay-1",
            Some(meta(capture, 1, 1, 1)),
            vec![1; 4],
            Some(export_ms),
        );
        assert!(outcome.unwrap()["shotId"].is_u64());
    }
    let h = harness(PermissionState::Granted);
    let text = text_meta(h.start_capture());
    h.finish("overlay-1", Some(text), vec![1; 128], Some("8765"))
        .unwrap();
    let seen = times.0.lock().unwrap().clone();
    assert_eq!(seen.iter().filter(|ms| **ms == 4321).count(), 1);
    assert_eq!(seen.iter().filter(|ms| **ms == 8765).count(), 1);
    assert!(!seen.contains(&60_001));
}

#[test]
fn scheme_handler_reads_method_query_and_origin_from_the_request() {
    let h = harness(PermissionState::Granted);
    h.insert_shot(5);
    let request = |method: Method, uri: &str| {
        Request::builder()
            .method(method)
            .uri(uri)
            .header("origin", "tauri://localhost")
            .body(Vec::new())
            .unwrap()
    };
    let app = h.app.handle();
    let served = serve(
        app,
        "editor-1",
        &request(Method::GET, "glintshot://localhost/shot/5"),
    );
    assert_eq!(served.status(), StatusCode::OK);
    assert_eq!(served.body(), &[9; 3]);
    assert_eq!(
        served.headers()["access-control-allow-origin"],
        "tauri://localhost"
    );
    for (method, uri, expected) in [
        (
            Method::GET,
            "glintshot://localhost/shot/5?x=1",
            StatusCode::NOT_FOUND,
        ),
        (
            Method::GET,
            "glintshot://localhost/shot/5?",
            StatusCode::NOT_FOUND,
        ),
        (
            Method::POST,
            "glintshot://localhost/shot/5",
            StatusCode::METHOD_NOT_ALLOWED,
        ),
    ] {
        assert_eq!(
            serve(app, "editor-1", &request(method, uri)).status(),
            expected,
            "{uri}"
        );
    }

    let unmanaged = mock_app();
    let response = serve(
        unmanaged.handle(),
        "editor-1",
        &request(Method::GET, "glintshot://localhost/shot/5"),
    );
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(response.headers()["cache-control"], "no-store");
    assert_eq!(response.headers()["x-content-type-options"], "nosniff");
}

#[test]
fn remember_tool_state_is_skipped_when_not_remembered() {
    let h = harness_seeded(
        PermissionState::Granted,
        mock_context(noop_assets()),
        |paths| {
            std::fs::create_dir_all(&paths.data).unwrap();
            let settings = json!({"version": 1, "editor": {"rememberLastTool": false}});
            std::fs::write(&paths.settings, settings.to_string()).unwrap();
        },
    );
    let before = h.files();
    let args = json!({"toolState": {"tool": "arrow", "color": "#112233", "stroke": 60}});
    assert_eq!(
        h.invoke("overlay-1", "remember_tool_state", args),
        Ok(Value::Null)
    );
    assert_eq!(h.state().app_state.snapshot().last_tool, None);
    assert_eq!(h.files(), before);
}

#[test]
fn remember_tool_state_writes_only_changes() {
    let h = harness(PermissionState::Granted);
    let state_file = h.dir.path().join("data/state.json");
    let args = json!({"toolState": {"tool": "arrow", "color": "#112233", "stroke": 60}});
    assert_eq!(
        h.invoke("overlay-1", "remember_tool_state", args.clone()),
        Ok(Value::Null)
    );
    let last = h.state().app_state.snapshot().last_tool.unwrap();
    assert_eq!(last.color.as_str(), "#112233");
    let written = std::fs::metadata(&state_file).unwrap().ino();
    assert_eq!(
        h.invoke("overlay-1", "remember_tool_state", args),
        Ok(Value::Null)
    );
    assert_eq!(std::fs::metadata(&state_file).unwrap().ino(), written);
}

#[test]
fn only_the_quick_card_page_announces_itself_ready() {
    let h = harness(PermissionState::Granted);
    for label in ["overlay-1", "settings", "onboarding", "rogue"] {
        let error = h.invoke(label, "quick_card_ready", json!({})).unwrap_err();
        assert_eq!(error["code"], json!("invalid-input"), "{label}: {error}");
    }
    assert!(h.shell.calls().is_empty());
    assert_eq!(
        h.invoke("quick-card", "quick_card_ready", json!({})),
        Ok(Value::Null)
    );
    assert_eq!(h.shell.calls(), ["quick_card_ready"]);
}

#[test]
fn only_the_quick_card_page_hides_its_window() {
    let h = harness(PermissionState::Granted);
    h.ui.set_quick_card_visible(true);
    for label in ["overlay-1", "settings", "onboarding", "rogue"] {
        let error = h.invoke(label, "quick_card_hide", json!({})).unwrap_err();
        assert_eq!(error["code"], json!("invalid-input"), "{label}: {error}");
    }
    assert!(h.ui.quick_card_visible());
    assert!(h.shell.calls().is_empty());
    assert_eq!(
        h.invoke("quick-card", "quick_card_hide", json!({})),
        Ok(Value::Null)
    );
    assert!(!h.ui.quick_card_visible());
    assert_eq!(h.shell.calls(), ["quick_card_emptied"]);
}

#[test]
fn quick_card_commands_validate_then_delegate() {
    let h = harness(PermissionState::Granted);
    let shot = h.insert_shot(5).0;
    assert_eq!(
        h.invoke(
            "quick-card",
            "quick_card_layout",
            json!({"width": 380.0, "height": 236.5})
        ),
        Ok(Value::Null)
    );
    assert_eq!(h.shell.calls(), ["resize:380x236.5"]);
    assert_eq!(
        h.invoke(
            "quick-card",
            "quick_card_hover",
            json!({"shotId": shot, "hovering": true})
        ),
        Ok(Value::Null)
    );
    let copied = h
        .invoke(
            "quick-card",
            "quick_card_action",
            json!({"shotId": shot, "action": "copy"}),
        )
        .unwrap();
    assert_eq!(
        copied,
        json!({"shotId": shot, "width": 2, "height": 1, "status": {"kind": "copied"}})
    );
    assert_eq!(
        h.invoke(
            "quick-card",
            "quick_card_action",
            json!({"shotId": shot, "action": "close"})
        ),
        Ok(Value::Null)
    );
}

impl Harness {
    fn drag_card(&self, shot: ShotId) -> Result<Value, Value> {
        let at = json!({"shotId": shot.0, "x": 100.0, "y": 50.5});
        self.invoke("quick-card", "quick_card_drag", at)
    }

    fn drag_files(&self) -> Vec<PathBuf> {
        let folder = self.state().paths.drag.clone();
        let mut files: Vec<PathBuf> = self.files().into_keys().collect();
        files.retain(|path| path.starts_with(&folder));
        files
    }
}

#[test]
fn a_card_drag_gives_the_exported_file_under_the_pointer_to_the_system() {
    let h = harness(PermissionState::Granted);
    let shot = h.insert_shot(5);
    assert_eq!(h.drag_card(shot), Ok(Value::Null));
    let [begun] = h.drag.begun().try_into().unwrap();
    assert_eq!(std::fs::read(&begun.file).unwrap(), [9; 3]);
    let (origin, size) = (begun.preview.origin, begun.preview.size);
    let centre = (origin.x + size.width / 2.0, origin.y + size.height / 2.0);
    assert_eq!(centre, (100.0, 50.5));
    assert_eq!(h.drag_files(), [begun.file]);
    assert!(h.drag.end(0, DragEnd::Cancelled));
    assert_eq!(h.drag_files(), [] as [PathBuf; 0]);
}

#[test]
fn a_card_drag_that_does_not_start_is_one_error_without_a_toast_or_a_file() {
    let h = harness(PermissionState::Granted);
    let shot = h.insert_shot(5);
    for error in [DragError::NotPressed, DragError::WindowMissing] {
        h.drag.set_fail(Some(error));
        let refused = h.drag_card(shot).unwrap_err();
        assert_eq!(refused["code"], json!("drag-failed"));
        assert_eq!(refused["messageKey"], json!("error.drag-failed"));
        assert_eq!(h.drag_files(), [] as [PathBuf; 0]);
    }
    h.drag.set_fail(None);
    assert_eq!(h.drag_card(shot), Ok(Value::Null));
    assert_eq!(code(h.drag_card(shot)), "drag-failed");
    assert_eq!(h.drag.begun().len(), 1);
    assert_eq!(h.ui.count(UiMethod::Toast), 0);
}

#[test]
fn a_closed_card_cannot_be_dragged() {
    let h = harness(PermissionState::Granted);
    let shot = h.insert_shot(5);
    let post = Arc::clone(&h.state().post);
    let image = h.state().shots.get(shot).unwrap();
    assert!(post.run(&image, FinishAction::Done, None).card_shown);
    assert_eq!(h.drag_card(shot), Ok(Value::Null));
    assert_eq!(h.card_action(shot, "close"), Ok(Value::Null));
    assert_eq!(h.drag_files().len(), 1);
    assert!(h.drag.end(0, DragEnd::Dropped));
    assert_eq!(code(h.drag_card(shot)), "not-found");
    assert_eq!(h.drag.begun().len(), 1);
}

#[test]
fn quick_card_copy_failure_returns_err_and_toasts_once() {
    let h = harness(PermissionState::Granted);
    let shot = h.insert_shot(5).0;
    h.clipboard.set_fail(Some(ClipboardError::Unavailable));
    assert_eq!(
        code(h.invoke(
            "quick-card",
            "quick_card_action",
            json!({"shotId": shot, "action": "copy"})
        )),
        "clipboard-failed"
    );
    let toasts: Vec<ToastKey> =
        h.ui.calls()
            .into_iter()
            .filter_map(|call| match call {
                UiCall::Toast { spec, .. } => Some(spec.key),
                _ => None,
            })
            .collect();
    assert_eq!(toasts, [ToastKey::ClipboardFailed]);
}

#[test]
fn toast_action_unknown_or_cleared_not_found() {
    let h = harness(PermissionState::Granted);
    let plain = h
        .state()
        .toasts
        .open(ToastKey::SettingsReset, BTreeMap::new(), None)
        .0;
    let orphan = h
        .state()
        .toasts
        .open(
            ToastKey::SaveFailed,
            BTreeMap::new(),
            Some(ToastAction::ChooseFolder { shot: ShotId(77) }),
        )
        .0;
    let shot = h.insert_shot(5);
    let cleared = h
        .state()
        .toasts
        .open(
            ToastKey::SaveFailed,
            BTreeMap::new(),
            Some(ToastAction::ChooseFolder { shot }),
        )
        .0;
    h.state().toasts.clear_action_for_shot(shot);
    for id in [plain.id.0, orphan.id.0, cleared.id.0, 999] {
        assert_eq!(
            code(h.invoke(
                "quick-card",
                "toast_action",
                json!({"toastId": id, "action": "chooseFolder"})
            )),
            "not-found",
            "{id}"
        );
    }
    assert!(h.shell.calls().is_empty());
    assert_eq!(
        h.invoke("quick-card", "toast_dismiss", json!({"toastId": 999})),
        Ok(Value::Null)
    );
}

#[test]
fn toast_action_saves_into_the_chosen_folder_and_persists_it() {
    let h = harness(PermissionState::Granted);
    let shot = h.insert_shot(5);
    h.state().shots.hold(shot, ShotHolder::Toast);
    let toast = h
        .state()
        .toasts
        .open(
            ToastKey::SaveFailed,
            BTreeMap::new(),
            Some(ToastAction::ChooseFolder { shot }),
        )
        .0;
    let args = json!({"toastId": toast.id.0, "action": "chooseFolder"});

    h.shell.set_folder(None);
    assert_eq!(
        h.invoke("quick-card", "toast_action", args.clone()),
        Ok(json!({"kind": "cancelled"}))
    );
    assert_eq!(
        h.state().toasts.action(toast.id),
        Some(ToastAction::ChooseFolder { shot })
    );

    h.shell.set_folder(Some(PathBuf::from("/etc")));
    assert_eq!(
        code(h.invoke("quick-card", "toast_action", args.clone())),
        "save-folder-invalid"
    );

    let chosen = h.dir.path().join("chosen");
    std::fs::create_dir_all(&chosen).unwrap();
    h.shell.set_folder(Some(chosen.clone()));
    let saved = h.invoke("quick-card", "toast_action", args).unwrap();
    assert_eq!(saved["kind"], json!("saved"));
    let name = saved["fileName"].as_str().unwrap();
    let canonical = std::fs::canonicalize(&chosen).unwrap();
    assert!(canonical.join(name).is_file());
    assert_eq!(h.state().settings.get().general.save.folder, canonical);
    assert_eq!(h.state().toasts.action(toast.id), None);
    assert!(h.ui.calls().contains(&UiCall::CloseToast { id: toast.id }));
    assert_eq!(h.ui.count(UiMethod::Toast), 0);
}

#[test]
fn a_toast_closed_behind_the_folder_dialog_keeps_the_shot_until_the_dialog_closes() {
    let h = harness(PermissionState::Granted);
    let chosen = h.dir.path().join("chosen");
    std::fs::create_dir_all(&chosen).unwrap();
    let cases = [
        (Some(chosen), Ok("saved")),
        (None, Ok("cancelled")),
        (Some(PathBuf::from("/etc")), Err("save-folder-invalid")),
    ];
    for (folder, expected) in cases {
        let shot = h.insert_shot(5);
        let action = Some(ToastAction::ChooseFolder { shot });
        let toast = h
            .state()
            .toasts
            .open(ToastKey::SaveFailed, BTreeMap::new(), action)
            .0;
        h.state().shots.release(shot, ShotHolder::Card);
        h.shell.set_folder(folder);
        let post = Arc::clone(&h.state().post);
        h.shell.while_picking(move || post.close_toast(toast.id));

        let args = json!({"toastId": toast.id.0, "action": "chooseFolder"});
        let outcome = h.invoke("quick-card", "toast_action", args);
        match expected {
            Ok(kind) => assert_eq!(outcome.unwrap()["kind"], json!(kind)),
            Err(error) => assert_eq!(code(outcome), error),
        }
        assert!(h.state().shots.is_empty(), "{expected:?}");
    }
}

#[test]
fn an_unsuccessful_folder_dialog_gives_its_toast_new_time_for_a_retry() {
    let h = harness(PermissionState::Granted);
    let chosen = h.dir.path().join("chosen");
    std::fs::create_dir_all(&chosen).unwrap();
    for folder in [None, Some(PathBuf::from("/etc"))] {
        let shot = h.insert_shot(5);
        let action = Some(ToastAction::ChooseFolder { shot });
        let toast = h
            .state()
            .toasts
            .open(ToastKey::SaveFailed, BTreeMap::new(), action)
            .0;
        assert!(h.state().post.start_toast_timer(toast.id));
        h.state().shots.release(shot, ShotHolder::Card);
        let args = json!({"toastId": toast.id.0, "action": "chooseFolder"});

        h.shell.set_folder(folder.clone());
        let failed = h.invoke("quick-card", "toast_action", args.clone());
        assert_ne!(failed.unwrap_or_default()["kind"], json!("saved"));
        let expiry = Some(ScheduledEvent::ToastExpire { id: toast.id });
        assert_eq!(h.scheduler.fire_next(), expiry, "{folder:?}");
        h.state().post.toast_expired(toast.id);
        assert_eq!(h.state().toasts.action(toast.id), action, "{folder:?}");
        assert_eq!(h.scheduler.fire_next(), expiry, "{folder:?}");

        h.shell.set_folder(Some(chosen.clone()));
        let saved = h.invoke("quick-card", "toast_action", args).unwrap();
        assert_eq!(saved["kind"], json!("saved"), "{folder:?}");
    }
}

#[test]
fn a_shot_evicted_behind_the_folder_dialog_is_reported_as_gone() {
    let h = harness(PermissionState::Granted);
    for folder in [None, Some(PathBuf::from("/etc"))] {
        let shot = h.insert_shot(5);
        let action = Some(ToastAction::ChooseFolder { shot });
        let toast = h
            .state()
            .toasts
            .open(ToastKey::SaveFailed, BTreeMap::new(), action)
            .0;
        h.shell.set_folder(folder.clone());
        let toasts = Arc::clone(&h.state().toasts);
        h.shell.while_picking(move || {
            toasts.clear_action_for_shot(shot);
        });

        let args = json!({"toastId": toast.id.0, "action": "chooseFolder"});
        let outcome = h.invoke("quick-card", "toast_action", args);
        assert_eq!(code(outcome), "not-found", "{folder:?}");
    }
}

#[test]
fn the_card_page_is_held_while_a_folder_action_runs() {
    let h = harness(PermissionState::Granted);
    let shot = h.insert_shot(5);
    let action = Some(ToastAction::ChooseFolder { shot });
    let toast = h
        .state()
        .toasts
        .open(ToastKey::SaveFailed, BTreeMap::new(), action)
        .0;
    let page = Arc::clone(&h.shell.card_page);
    page.lock().unwrap().open();
    page.lock()
        .unwrap()
        .post(CardPageEvent::ShowToast(toast.clone()));
    page.lock()
        .unwrap()
        .post(CardPageEvent::HideToast(toast.id));
    let during = Arc::new(Mutex::new(None));
    let (seen, held) = (Arc::clone(&during), Arc::clone(&page));
    h.shell.while_picking(move || {
        *seen.lock().unwrap() = Some(held.lock().unwrap().emptied());
    });

    let args = json!({"toastId": toast.id.0, "action": "chooseFolder"});
    let outcome = h.invoke("quick-card", "toast_action", args).unwrap();

    assert_eq!(outcome["kind"], json!("cancelled"));
    assert_eq!(*during.lock().unwrap(), Some(None));
    assert!(page.lock().unwrap().emptied().is_some());
}

fn press_paste_toast(h: &Harness) -> ToastId {
    h.state()
        .presenter
        .show(
            ToastKey::CopiedPressPaste,
            BTreeMap::from([("key", "⌘V".to_owned())]),
            Some(ToastAction::OpenAccessibility),
            None,
        )
        .unwrap()
}

#[test]
fn the_accessibility_action_opens_its_pane_once_and_closes_the_toast() {
    let h = harness(PermissionState::Granted);
    let id = press_paste_toast(&h);
    let args = json!({"toastId": id.0, "action": "openAccessibility"});
    assert_eq!(
        h.invoke("quick-card", "toast_action", args),
        Ok(json!({"kind": "opened"}))
    );
    assert_eq!(h.permissions.accessibility_settings_opened(), 1);
    assert_eq!(h.state().toasts.close(id), None);
    assert_eq!(h.ui.calls().last(), Some(&UiCall::CloseToast { id }));
}

#[test]
fn a_toast_runs_only_its_own_action() {
    let h = harness(PermissionState::Granted);
    let shot = h.insert_shot(5);
    let save_failed = h
        .state()
        .presenter
        .show(
            ToastKey::SaveFailed,
            BTreeMap::new(),
            Some(ToastAction::ChooseFolder { shot }),
            None,
        )
        .unwrap();
    let press_paste = press_paste_toast(&h);
    for (id, action) in [
        (999, "openAccessibility"),
        (save_failed.0, "openAccessibility"),
        (press_paste.0, "chooseFolder"),
    ] {
        let args = json!({"toastId": id, "action": action});
        let refused = h.invoke("quick-card", "toast_action", args);
        assert_eq!(code(refused), "not-found", "{id} {action}");
    }
    assert_eq!(h.permissions.accessibility_settings_opened(), 0);
    assert!(h.shell.calls().is_empty());
    assert_eq!(h.ui.count(UiMethod::CloseToast), 0);
}

#[test]
fn a_toast_whose_pane_does_not_open_stays_for_a_retry() {
    let h = harness(PermissionState::Granted);
    let id = press_paste_toast(&h);
    h.permissions.set_accessibility_pane(Err(PlatformError::Os {
        operation: "open_accessibility_settings",
        code: 1,
    }));
    let args = json!({"toastId": id.0, "action": "openAccessibility"});
    assert_eq!(
        code(h.invoke("quick-card", "toast_action", args)),
        "internal"
    );
    assert_eq!(
        h.state().toasts.action(id),
        Some(ToastAction::OpenAccessibility)
    );
    assert_eq!(h.ui.count(UiMethod::CloseToast), 0);
}

#[test]
fn autostart_failure_reverts() {
    let h = harness(PermissionState::Granted);
    assert!(h.state().settings.get().general.launch_at_login);
    h.autostart.set_fail(true);
    let error = h
        .invoke(
            "settings",
            "settings_update",
            json!({"patch": {"op": "setLaunchAtLogin", "value": false}}),
        )
        .unwrap_err();
    assert_eq!(
        error,
        json!({"code": "autostart-failed", "messageKey": "settings.general.launchError", "params": {}})
    );
    assert!(h.state().settings.get().general.launch_at_login);
    assert_eq!(
        *h.state().flags.launch_error.lock().unwrap(),
        Some(AutostartError::Failed {
            operation: "set_enabled"
        })
    );
    let view = h.invoke("settings", "settings_get", json!({})).unwrap();
    assert_eq!(view["launchError"]["code"], json!("autostart-failed"));

    h.autostart.set_fail(false);
    let view = h
        .invoke(
            "settings",
            "settings_update",
            json!({"patch": {"op": "setLaunchAtLogin", "value": false}}),
        )
        .unwrap();
    assert_eq!(view["settings"]["general"]["launchAtLogin"], json!(false));
    assert_eq!(view["launchError"], Value::Null);
    assert!(!h.state().settings.get().general.launch_at_login);
    assert_eq!(h.autostart.is_enabled(), Ok(false));
}

impl Harness {
    fn patch(&self, patch: Value) -> Result<Value, Value> {
        self.invoke("settings", "settings_update", json!({ "patch": patch }))
    }

    fn set_shortcut(
        &self,
        id: &str,
        accelerator: Option<&str>,
        accept: bool,
    ) -> Result<Value, Value> {
        let value = json!({"id": id, "accelerator": accelerator, "acceptReserved": accept});
        self.patch(json!({"op": "setShortcut", "value": value}))
    }

    fn stored_settings(&self) -> Value {
        let text = std::fs::read_to_string(self.dir.path().join("data/settings.json")).unwrap();
        serde_json::from_str(&text).unwrap()
    }

    fn tray_accelerator(&self, id: MenuItemId) -> Option<String> {
        tray::menu_model(&self.state(), "0.1.0".to_owned())
            .into_iter()
            .find_map(|entry| match entry {
                MenuEntry::Item {
                    id: row,
                    accelerator,
                    ..
                } if row == id => Some(accelerator),
                _ => None,
            })
            .unwrap()
    }
}

#[test]
fn failed_persist_leaves_autostart_untouched() {
    let h = harness(PermissionState::Granted);
    h.autostart.set_enabled(true).unwrap();
    let changes = h.events("settings:changed");
    h.fs.disk_full.store(true, Ordering::SeqCst);
    let error = h.patch(json!({"op": "setLaunchAtLogin", "value": false}));
    assert_eq!(code(error), "internal");
    assert_eq!(h.autostart.is_enabled(), Ok(true));
    assert!(h.state().settings.get().general.launch_at_login);
    assert_eq!(*h.state().flags.launch_error.lock().unwrap(), None);
    assert!(changes.lock().unwrap().is_empty());
}

#[test]
fn failed_autostart_restores_setting() {
    let h = harness(PermissionState::Granted);
    for on in [true, false] {
        h.patch(json!({"op": "setLaunchAtLogin", "value": on}))
            .unwrap();
        h.autostart.set_fail(true);
        let error = h.patch(json!({"op": "setLaunchAtLogin", "value": !on}));
        assert_eq!(code(error), "autostart-failed");
        assert_eq!(h.state().settings.get().general.launch_at_login, on);
        assert_eq!(
            h.stored_settings()["general"]["launchAtLogin"],
            json!(on),
            "the old value is on disk again"
        );
        h.autostart.set_fail(false);
        assert_eq!(h.autostart.is_enabled(), Ok(on));
    }
}

#[test]
fn a_recorded_shortcut_reaches_the_system_the_file_the_tray_and_the_windows() {
    let h = harness(PermissionState::Granted);
    let changes = h.events("settings:changed");
    let view = h
        .set_shortcut("captureArea", Some("shift+cmd+x"), false)
        .unwrap();
    assert_eq!(
        h.registrar.calls(),
        [
            RegistrarCall::Unregister(ShortcutId::CaptureArea, "super+shift+KeyD".to_owned()),
            RegistrarCall::Register(ShortcutId::CaptureArea, "super+shift+KeyX".to_owned()),
        ]
    );
    let stored = json!({"mac": "Cmd+Shift+X", "win": "Ctrl+Shift+D"});
    assert_eq!(view["settings"]["shortcuts"]["captureArea"], stored);
    assert_eq!(h.stored_settings()["shortcuts"]["captureArea"], stored);
    assert_eq!(*changes.lock().unwrap(), [view]);
    assert_eq!(h.ui.count(UiMethod::RefreshTray), 1);
    assert_eq!(
        h.tray_accelerator(MenuItemId::CaptureArea).as_deref(),
        Some("CmdOrCtrl+Shift+X")
    );

    let view = h.set_shortcut("captureArea", None, false).unwrap();
    assert_eq!(
        view["settings"]["shortcuts"]["captureArea"]["mac"],
        Value::Null
    );
    assert_eq!(
        h.registrar.calls()[2..],
        [RegistrarCall::Unregister(
            ShortcutId::CaptureArea,
            "super+shift+KeyX".to_owned()
        )]
    );
    assert_eq!(h.tray_accelerator(MenuItemId::CaptureArea), None);
    assert_eq!(h.ui.count(UiMethod::RefreshTray), 2);
}

#[test]
fn a_refused_shortcut_or_tool_key_names_its_reason_and_keeps_the_old_one() {
    let h = harness(PermissionState::Granted);
    let before = h.state().settings.get();
    let changes = h.events("settings:changed");
    let shortcut = |accelerator| h.set_shortcut("captureArea", Some(accelerator), false);
    let tool =
        |key: &str| h.patch(json!({"op": "setToolKey", "value": {"tool": "rect", "key": key}}));
    h.registrar.set_failing_combos(&["super+shift+KeyX"]);
    let table = [
        (
            shortcut("Shift+D"),
            json!({"code": "shortcut-needs-modifier", "messageKey": "shortcuts.error.needsModifier", "params": {}}),
        ),
        (
            shortcut("F5"),
            json!({"code": "shortcut-needs-modifier", "messageKey": "shortcuts.error.needsModifier", "params": {}}),
        ),
        (
            shortcut("Alt+Shift+3"),
            json!({"code": "shortcut-duplicate", "messageKey": "shortcuts.error.duplicate", "params": {"id": "captureFull"}}),
        ),
        (
            shortcut("Cmd+Shift+4"),
            json!({"code": "shortcut-reserved", "messageKey": "shortcuts.warning.reserved", "params": {}}),
        ),
        (
            shortcut("Cmd+Shift+X"),
            json!({"code": "shortcut-in-use", "messageKey": "shortcuts.error.inUse", "params": {}}),
        ),
        (
            tool("Cmd+R"),
            json!({"code": "tool-key-invalid", "messageKey": "shortcuts.error.toolKey", "params": {}}),
        ),
        (
            tool("h"),
            json!({"code": "tool-key-duplicate", "messageKey": "shortcuts.error.toolDuplicate", "params": {"tool": "highlight"}}),
        ),
    ];
    for (result, error) in table {
        assert_eq!(result, Err(error));
    }
    assert_eq!(h.state().settings.get(), before);
    assert!(changes.lock().unwrap().is_empty());
    assert!(!h.state().flags.hotkey_failed.any());

    h.set_shortcut("captureArea", Some("Cmd+Shift+4"), true)
        .unwrap();
    assert_eq!(
        h.tray_accelerator(MenuItemId::CaptureArea).as_deref(),
        Some("CmdOrCtrl+Shift+4")
    );
}

#[test]
fn a_shortcut_that_cannot_be_put_back_shows_the_tray_warning() {
    let h = harness(PermissionState::Granted);
    h.registrar
        .set_failing_combos(&["super+shift+KeyX", "super+shift+KeyD"]);
    let result = h.set_shortcut("captureArea", Some("Cmd+Shift+X"), false);
    assert_eq!(code(result), "shortcut-in-use");
    assert_eq!(h.ui.count(UiMethod::RefreshTray), 1);
    let warned = tray::menu_model(&h.state(), "0.1.0".to_owned())
        .iter()
        .any(|entry| {
            matches!(
                entry,
                MenuEntry::Item {
                    id: MenuItemId::WarnShortcuts,
                    ..
                }
            )
        });
    assert!(warned);
}

#[test]
fn reset_and_undo_register_the_shortcuts_again() {
    let h = harness(PermissionState::Granted);
    h.set_shortcut("captureArea", Some("Cmd+Shift+X"), false)
        .unwrap();
    let changed = h
        .patch(json!({"op": "setToolKey", "value": {"tool": "rect", "key": "q"}}))
        .unwrap();
    let previous = changed["settings"]["shortcuts"].clone();
    assert_eq!(previous["tools"]["rect"], json!("Q"));
    h.registrar.clear_calls();

    let view = h.patch(json!({"op": "resetShortcuts"})).unwrap();
    assert_eq!(
        h.state().settings.get().shortcuts,
        glintshot_core::settings::Shortcuts::defaults()
    );
    assert_eq!(view["settings"]["shortcuts"]["tools"]["rect"], json!("R"));
    assert_eq!(h.registrar.calls().len(), 4);
    assert_eq!(h.registrar.registered().len(), 3);

    let view = h
        .patch(json!({"op": "restoreShortcuts", "value": previous}))
        .unwrap();
    assert_eq!(view["settings"]["shortcuts"], previous);
    assert_eq!(h.registrar.registered().len(), 3);
    assert_eq!(h.ui.count(UiMethod::RefreshTray), 3);
}

#[test]
fn undo_after_a_reset_brings_back_duplicates_of_an_edited_file() {
    let h = harness_seeded(
        PermissionState::Granted,
        mock_context(noop_assets()),
        |paths| {
            std::fs::create_dir_all(&paths.data).unwrap();
            let same = json!({"mac": "Cmd+Shift+D", "win": null});
            let shortcuts = json!({
                "captureArea": same,
                "captureFull": same,
                "tools": {"rect": "A"},
            });
            let settings = json!({"version": 2, "shortcuts": shortcuts});
            std::fs::write(&paths.settings, settings.to_string()).unwrap();
        },
    );
    let failed = || {
        let flags = &h.state().flags.hotkey_failed;
        [ShortcutId::CaptureArea, ShortcutId::CaptureFull].map(|id| flags.contains(id))
    };
    let view = h.invoke("settings", "settings_get", json!({})).unwrap();
    let previous = view["settings"]["shortcuts"].clone();
    let registered = h.registrar.registered();
    assert_eq!(previous["tools"]["rect"], previous["tools"]["arrow"]);
    assert_eq!((registered.len(), failed()), (2, [false, true]));

    h.patch(json!({"op": "resetShortcuts"})).unwrap();
    assert_eq!(h.registrar.registered().len(), 3);
    assert_eq!(failed(), [false, false]);

    let view = h
        .patch(json!({"op": "restoreShortcuts", "value": previous}))
        .unwrap();
    assert_eq!(view["settings"]["shortcuts"], previous);
    assert_eq!(h.stored_settings()["shortcuts"], previous);
    assert_eq!(h.registrar.registered(), registered);
    assert_eq!(failed(), [false, true]);
}

#[test]
fn settings_change_reaches_two_windows() {
    let h = harness(PermissionState::Granted);
    let seen = ["settings", "editor-1"].map(|label| h.window_events(label, "settings:changed"));
    let view = h
        .patch(json!({"op": "setCloseAfterSave", "value": false}))
        .unwrap();
    assert_eq!(view["settings"]["editor"]["closeAfterSave"], json!(false));
    for events in seen {
        assert_eq!(*events.lock().unwrap(), std::slice::from_ref(&view));
    }
}

#[test]
fn changed_tool_defaults_reach_every_overlay_and_editor_only() {
    let h = harness(PermissionState::Granted);
    let drawing = ["overlay-1", "overlay-2", "editor-1", "editor-2"];
    let seen = drawing.map(|label| h.window_events(label, "tools:changed"));
    let other = ["settings", "quick-card", "onboarding", "pin-1", "rogue"]
        .map(|label| h.window_events(label, "tools:changed"));
    h.patch(json!({"op": "setToolKey", "value": {"tool": "rect", "key": "q"}}))
        .unwrap();
    h.patch(json!({"op": "setFontSize", "value": 32})).unwrap();
    h.patch(json!({"op": "setPlaySound", "value": true}))
        .unwrap();
    h.patch(json!({"op": "setFontSize", "value": 32})).unwrap();
    h.patch(json!({"op": "resetShortcuts"})).unwrap();
    for events in seen {
        let events = events.lock().unwrap();
        let read: Vec<(Value, Value)> = events
            .iter()
            .map(|event| {
                (
                    event["toolKeys"]["rect"].clone(),
                    event["fontSizePt"].clone(),
                )
            })
            .collect();
        assert_eq!(
            read,
            [
                (json!("Q"), json!(18)),
                (json!("Q"), json!(32)),
                (json!("R"), json!(32)),
            ]
        );
    }
    for events in other {
        assert!(events.lock().unwrap().is_empty());
    }
}

#[test]
fn a_shortcut_pressed_while_recording_goes_to_the_settings_page() {
    let h = harness(PermissionState::Granted);
    let pressed = h.window_events("settings", "shortcut:pressed");
    let elsewhere = h.window_events("overlay-1", "shortcut:pressed");
    let record = |active: bool| {
        assert_eq!(
            h.invoke("settings", "shortcut_recording", json!({"active": active})),
            Ok(Value::Null)
        );
    };
    let recording = || h.state().flags.shortcut_recording.is_active();
    record(true);
    for id in [ShortcutId::CaptureArea, ShortcutId::ClipboardHistory] {
        shortcut_pressed(h.app.handle(), id);
    }
    assert_eq!(
        *pressed.lock().unwrap(),
        [
            json!({"id": "captureArea"}),
            json!({"id": "clipboardHistory"})
        ]
    );
    assert!(elsewhere.lock().unwrap().is_empty());
    assert_eq!(h.ui.count(UiMethod::PresentOverlays), 0);
    assert_eq!(h.ui.count(UiMethod::ShowShelf), 0);

    record(false);
    assert!(!recording());
    record(true);
    h.invoke("settings", "settings_get", json!({})).unwrap();
    assert!(!recording(), "a loaded page is not recording");

    shortcut_pressed(h.app.handle(), ShortcutId::CaptureArea);
    let deadline = Instant::now() + Duration::from_secs(10);
    while h.ui.count(UiMethod::PresentOverlays) == 0 && Instant::now() < deadline {
        std::thread::yield_now();
    }
    assert_eq!(h.ui.count(UiMethod::PresentOverlays), 1);
    assert_eq!(pressed.lock().unwrap().len(), 2);
}

#[test]
fn an_open_settings_window_is_told_which_tab_to_show() {
    let h = harness(PermissionState::Granted);
    let shown = h.window_events("settings", "settings:show-tab");
    let elsewhere = h.window_events("onboarding", "settings:show-tab");
    let manager = WindowManager::new(h.app.handle().clone());
    for tab in [
        SettingsTab::Shortcuts,
        SettingsTab::Editor,
        SettingsTab::Clipboard,
        SettingsTab::About,
        SettingsTab::General,
    ] {
        assert_eq!(manager.open_settings(tab), Ok(()));
    }
    assert_eq!(
        *shown.lock().unwrap(),
        ["shortcuts", "editor", "clipboard", "about", "general"].map(|tab| json!({ "tab": tab }))
    );
    assert!(elsewhere.lock().unwrap().is_empty());
}

#[test]
fn the_app_info_names_the_version_of_the_manifests_and_nothing_that_is_undecided() {
    let h = harness_in(
        PermissionState::Granted,
        tauri::generate_context!(test = true),
    );
    let info = h.invoke("settings", "app_info", json!({})).unwrap();
    assert_eq!(info["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(info["links"], REPOSITORY.is_some());
    let license = option_env!("CARGO_PKG_LICENSE").filter(|id| !id.is_empty());
    assert_eq!(info["license"], json!(license));
}

#[test]
fn a_link_opens_its_page_if_the_app_has_a_repository() {
    let h = harness(PermissionState::Granted);
    let answer = h.invoke("settings", "open_link", json!({"id": "issues"}));
    match link_url(REPOSITORY, LinkId::Issues) {
        Some(page) => {
            assert_eq!(answer, Ok(Value::Null));
            assert_eq!(h.opener.opened(), [page]);
        }
        None => {
            assert_eq!(answer.unwrap_err()["code"], "not-found");
            assert_eq!(h.opener.opened(), [""; 0]);
        }
    }
}

#[test]
fn the_shortcuts_work_again_once_the_settings_window_is_left() {
    let h = harness(PermissionState::Granted);
    let recording = &h.state().flags.shortcut_recording;
    for (event, left) in [
        (WindowEvent::Focused(true), false),
        (WindowEvent::Focused(false), true),
        (WindowEvent::Destroyed, true),
    ] {
        recording.page_loaded();
        assert!(recording.start());
        on_settings_window_event(h.app.handle(), &event);
        assert_eq!(recording.is_active(), !left, "{event:?}");
    }
}

#[test]
fn a_recording_that_starts_after_the_settings_window_was_left_mutes_nothing() {
    for left in [WindowEvent::Focused(false), WindowEvent::Destroyed] {
        let h = harness(PermissionState::Granted);
        let pressed = h.window_events("settings", "shortcut:pressed");
        let record = || h.invoke("settings", "shortcut_recording", json!({"active": true}));
        h.invoke("settings", "settings_get", json!({})).unwrap();
        on_settings_window_event(h.app.handle(), &WindowEvent::Focused(true));
        assert_eq!(record(), Ok(Value::Null), "{left:?}");
        shortcut_pressed(h.app.handle(), ShortcutId::CaptureArea);
        assert_eq!(pressed.lock().unwrap().len(), 1, "{left:?}");

        on_settings_window_event(h.app.handle(), &left);
        assert_eq!(code(record()), "invalid-input", "{left:?}");
        shortcut_pressed(h.app.handle(), ShortcutId::CaptureArea);
        let deadline = Instant::now() + Duration::from_secs(10);
        while h.ui.count(UiMethod::PresentOverlays) == 0 && Instant::now() < deadline {
            std::thread::yield_now();
        }
        assert_eq!(h.ui.count(UiMethod::PresentOverlays), 1, "{left:?}");
        assert_eq!(pressed.lock().unwrap().len(), 1, "{left:?}");

        match left {
            WindowEvent::Destroyed => {
                h.invoke("settings", "settings_get", json!({})).unwrap();
            }
            _ => on_settings_window_event(h.app.handle(), &WindowEvent::Focused(true)),
        }
        assert_eq!(record(), Ok(Value::Null), "{left:?}");
        shortcut_pressed(h.app.handle(), ShortcutId::CaptureArea);
        assert_eq!(pressed.lock().unwrap().len(), 2, "{left:?}");
    }
}

#[test]
fn close_after_save_decides_whether_a_saved_editor_closes() {
    let h = harness(PermissionState::Granted);
    h.pictures();
    let id = h.dirty_editor(5);
    for (revision, close_after_save, then_close, close) in [
        (1, false, false, false),
        (2, false, true, true),
        (3, true, false, true),
        (4, true, true, true),
    ] {
        h.patch(json!({"op": "setCloseAfterSave", "value": close_after_save}))
            .unwrap();
        assert!(h.state().editors.set_dirty(id, revision, true));
        let mut meta = export_meta("save", revision);
        meta["thenClose"] = json!(then_close);
        let saved = h.export("editor-1", Some(meta), vec![3; 8]).unwrap();
        assert_eq!(
            saved["close"],
            json!(close),
            "closeAfterSave {close_after_save}, thenClose {then_close}"
        );
    }
}

#[test]
fn set_language_swaps_translator_retitles_and_rebuilds_tray() {
    let h = harness(PermissionState::Granted);
    let changes = h.events("settings:changed");
    let view = h
        .invoke(
            "settings",
            "settings_update",
            json!({"patch": {"op": "setLanguage", "value": "tr"}}),
        )
        .unwrap();
    assert_eq!(view["resolvedLocale"], json!("tr"));
    assert_eq!(view["settings"]["general"]["language"], json!("tr"));
    assert_eq!(h.state().translator.read().unwrap().locale(), Locale::Tr);
    assert_eq!(*changes.lock().unwrap(), [view]);
    assert_eq!(h.shell.calls(), ["retitle", "rebuild_app_menu"]);
    assert_eq!(h.ui.count(UiMethod::RefreshTray), 1);
    let info = h.invoke("overlay-1", "app_info", json!({})).unwrap();
    assert_eq!(info["locale"], json!("tr"));
    assert_eq!(info["windowLabel"], json!("overlay-1"));
    assert_eq!(info["platform"], json!("macos"));

    h.invoke(
        "settings",
        "settings_update",
        json!({"patch": {"op": "setPlaySound", "value": true}}),
    )
    .unwrap();
    assert_eq!(h.shell.calls(), ["retitle", "rebuild_app_menu"]);
    assert!(h.state().settings.get().general.after_capture.play_sound);
}

#[test]
fn first_grant_closes_onboarding_creates_overlays_and_rebuilds_tray() {
    let h = harness(PermissionState::NotGranted);
    let status = h
        .invoke("onboarding", "permission_status", json!({}))
        .unwrap();
    assert_eq!(
        status,
        json!({"screenRecording": "notGranted", "requestedThisSession": false})
    );
    let requested = h
        .invoke("onboarding", "request_screen_recording", json!({}))
        .unwrap();
    assert_eq!(requested["requestedThisSession"], json!(true));
    assert_eq!(h.permissions.requests(), 1);
    assert!(h.shell.calls().is_empty());

    let changes = h.events("permission:changed");
    h.permissions.set_screen_recording(PermissionState::Granted);
    let granted = h
        .invoke("settings", "permission_status", json!({}))
        .unwrap();
    assert_eq!(
        granted,
        json!({"screenRecording": "granted", "requestedThisSession": true})
    );
    assert_eq!(h.shell.calls(), ["close_onboarding", "ensure_overlays:2"]);
    let rebuilds = h.ui.count(UiMethod::RefreshTray);
    h.invoke("onboarding", "permission_status", json!({}))
        .unwrap();
    assert_eq!(h.shell.calls().len(), 2);
    assert_eq!(*changes.lock().unwrap(), [granted]);
    assert_eq!(h.ui.count(UiMethod::RefreshTray), rebuilds);
    assert!(rebuilds >= 2);

    assert_eq!(
        h.invoke("onboarding", "open_screen_recording_settings", json!({})),
        Ok(Value::Null)
    );
    assert_eq!(h.permissions.settings_opened(), 1);
    assert_eq!(
        h.invoke("onboarding", "onboarding_close", json!({})),
        Ok(Value::Null)
    );
    assert_eq!(
        h.shell.calls().last().map(String::as_str),
        Some("close_onboarding")
    );
}

#[test]
fn report_frontend_error_accepts_valid_codes() {
    let h = harness(PermissionState::Granted);
    assert_eq!(
        h.invoke(
            "quick-card",
            "report_frontend_error",
            json!({"code": "error.internal", "where": "quick-card"})
        ),
        Ok(Value::Null)
    );
    let flags = &h.state().flags;
    assert!(!flags.hotkey_failed.any());
}

fn export_meta(action: &str, revision: u64) -> Value {
    json!({
        "width": 2,
        "height": 1,
        "scale": 1.0,
        "revision": revision,
        "action": action,
        "thenClose": false,
    })
}

#[test]
fn editor_commands_answer_not_found_without_a_page_and_create_none() {
    let h = harness(PermissionState::Granted);
    let id = h.open_editor_without_page(5);
    assert!(h.state().editors.set_dirty(id, 3, true));
    let before = h.files();
    assert_eq!(
        code(h.invoke("editor-1", "editor_open", json!({}))),
        "not-found"
    );
    assert_eq!(
        code(h.invoke("editor-1", "editor_painted", json!({}))),
        "not-found"
    );
    for action in ["copy", "save"] {
        assert_eq!(
            code(h.export("editor-1", Some(export_meta(action, 3)), vec![3; 8])),
            "not-found"
        );
    }
    assert!(h.state().editor_pages.get(id).is_none());
    let entry = h.state().editors.get(id).unwrap();
    assert_eq!((entry.revision, entry.dirty), (3, true));
    assert!(
        h.state()
            .shots
            .is_held_by(ShotId(5), ShotHolder::EditorLoading)
    );
    assert_eq!(h.files(), before);
    assert!(h.clipboard.writes().is_empty());
}

#[test]
fn editor_commands_reject_other_windows_unknown_editors_and_bad_input() {
    let h = harness(PermissionState::Granted);
    let id = h.open_editor(5);
    assert_eq!(id, EditorId(1));
    let report = json!({"revision": 1, "dirty": true});
    let before = h.files();
    let cases: Vec<(&str, &str, Value, &str)> = vec![
        ("quick-card", "editor_open", json!({}), "invalid-input"),
        ("overlay-1", "editor_painted", json!({}), "invalid-input"),
        ("settings", "editor_dirty", report.clone(), "invalid-input"),
        ("onboarding", "editor_close", json!({}), "invalid-input"),
        ("rogue", "editor_export", json!({}), "invalid-input"),
        ("editor-2", "editor_open", json!({}), "not-found"),
        ("editor-2", "editor_painted", json!({}), "not-found"),
        ("editor-2", "editor_dirty", report, "not-found"),
        ("editor-2", "editor_close", json!({}), "not-found"),
        (
            "editor-1",
            "editor_dirty",
            json!({"revision": -1, "dirty": true}),
            "invalid-input",
        ),
        (
            "editor-1",
            "editor_dirty",
            json!({"revision": 1.5, "dirty": true}),
            "invalid-input",
        ),
        (
            "editor-1",
            "editor_dirty",
            json!({"revision": "1", "dirty": true}),
            "invalid-input",
        ),
        (
            "editor-1",
            "editor_dirty",
            json!({"revision": 1, "dirty": "yes"}),
            "invalid-input",
        ),
        (
            "editor-1",
            "editor_dirty",
            json!({"revision": 1}),
            "invalid-input",
        ),
        ("editor-1", "editor_dirty", json!({}), "invalid-input"),
        ("editor-1", "editor_export", json!({}), "invalid-input"),
        ("editor-1", "quick_card_ready", json!({}), "invalid-input"),
        ("editor-1", "settings_get", json!({}), "invalid-input"),
    ];
    for (label, cmd, args, expected) in cases {
        assert_eq!(
            code(h.invoke(label, cmd, args.clone())),
            expected,
            "{label} {cmd} {args}"
        );
    }
    let copy = export_meta("copy", 0);
    let raw: Vec<(&str, Option<Value>, usize, &str)> = vec![
        ("editor-1", None, 8, "invalid-input"),
        ("editor-1", Some(copy.clone()), 7, "invalid-input"),
        ("editor-1", Some(copy.clone()), 12, "invalid-input"),
        (
            "editor-1",
            Some(changed(copy.clone(), "", "width", json!(3))),
            12,
            "invalid-input",
        ),
        (
            "editor-1",
            Some(changed(copy.clone(), "", "height", json!(2))),
            16,
            "invalid-input",
        ),
        (
            "editor-1",
            Some(changed(copy.clone(), "", "scale", json!(2.0))),
            8,
            "invalid-input",
        ),
        (
            "editor-1",
            Some(changed(copy.clone(), "", "width", json!(0))),
            0,
            "invalid-input",
        ),
        (
            "editor-1",
            Some(changed(copy.clone(), "", "action", json!("pin"))),
            8,
            "invalid-input",
        ),
        (
            "editor-1",
            Some(changed(copy.clone(), "", "revision", json!(-1))),
            8,
            "invalid-input",
        ),
        (
            "editor-1",
            Some(changed(copy.clone(), "", "path", json!("/etc/passwd"))),
            8,
            "invalid-input",
        ),
        ("editor-2", Some(copy.clone()), 8, "not-found"),
        ("overlay-1", Some(copy.clone()), 8, "invalid-input"),
        ("quick-card", Some(copy), 8, "invalid-input"),
    ];
    for (label, meta, len, expected) in raw {
        assert_eq!(
            code(h.export(label, meta.clone(), vec![1; len])),
            expected,
            "{label} {meta:?} {len}"
        );
    }
    let entry = h.state().editors.get(id).unwrap();
    assert_eq!((entry.revision, entry.dirty), (0, false));
    assert!(h.dialogs.calls().is_empty());
    assert!(h.clipboard.writes().is_empty());
    assert_eq!(h.ui.count(UiMethod::CloseEditor), 0);
    assert_eq!(h.state().shots.len(), 1);
    assert_eq!(h.files(), before);
}

#[test]
fn edit_from_the_card_opens_an_editor_that_its_page_loads_and_paints() {
    let h = harness(PermissionState::Granted);
    let shot = h.insert_shot(5);
    assert_eq!(
        h.invoke(
            "quick-card",
            "quick_card_action",
            json!({"shotId": shot.0, "action": "edit"})
        ),
        Ok(Value::Null)
    );
    let id = EditorId(1);
    assert!(h.ui.calls().contains(&UiCall::OpenEditor { id, shot }));
    h.state().editor_pages.open(id, 0);
    let shots = &h.state().shots;
    assert!(shots.is_held_by(shot, ShotHolder::Editor));
    assert!(shots.is_held_by(shot, ShotHolder::EditorLoading));

    let title = h.state().editors.get(id).unwrap().title;
    assert!(title.ends_with(".png"), "{title}");
    let view = h.invoke("editor-1", "editor_open", json!({})).unwrap();
    assert_eq!(view["editorId"], json!(1));
    assert_eq!(view["shotId"], json!(5));
    assert_eq!((&view["width"], &view["height"]), (&json!(2), &json!(1)));
    assert_eq!(view["scale"], json!(1.0));
    assert_eq!(view["title"], json!(title));
    assert_eq!(view["platform"], json!("macos"));
    assert_eq!(view["tools"]["toolKeys"]["crop"], json!("C"));
    assert_eq!(view.as_object().unwrap().len(), 8);

    assert_eq!(
        h.invoke("editor-1", "editor_painted", json!({})),
        Ok(Value::Null)
    );
    assert!(shots.is_held_by(shot, ShotHolder::Editor));
    assert!(!shots.is_held_by(shot, ShotHolder::EditorLoading));

    let again = shots.get(shot).unwrap();
    assert_eq!(
        editor_windows::open_from(h.app.handle(), again),
        Ok(EditorOpened::FocusedSame(id))
    );
    assert!(h.ui.calls().contains(&UiCall::FocusEditor { id }));
    assert_eq!(h.ui.count(UiMethod::OpenEditor), 1);
}

#[test]
fn failed_editor_window_keeps_card() {
    let h = harness(PermissionState::Granted);
    let shot = h.insert_shot(5);
    h.ui.set_fail(UiMethod::OpenEditor, true);
    assert_eq!(
        code(h.invoke(
            "quick-card",
            "quick_card_action",
            json!({"shotId": shot.0, "action": "edit"})
        )),
        "internal"
    );
    let shots = &h.state().shots;
    assert!(shots.is_held_by(shot, ShotHolder::Card));
    assert!(!shots.is_held_by(shot, ShotHolder::Editor));
    assert!(!shots.is_held_by(shot, ShotHolder::EditorLoading));
    assert_eq!(h.state().editors.get(EditorId(1)), None);
}

#[test]
fn fifth_editor_is_refused_with_limit_reached_and_keeps_the_card() {
    let h = harness(PermissionState::Granted);
    for shot in 1..=4 {
        h.dirty_editor(shot);
    }
    let fifth = h.insert_shot(5);
    assert_eq!(
        code(h.invoke(
            "quick-card",
            "quick_card_action",
            json!({"shotId": fifth.0, "action": "edit"})
        )),
        "limit-reached"
    );
    assert!(h.state().shots.is_held_by(fifth, ShotHolder::Card));
    assert!(!h.state().shots.is_held_by(fifth, ShotHolder::Editor));
    assert_eq!(h.ui.count(UiMethod::OpenEditor), 4);
    let toasts: Vec<UiCall> =
        h.ui.calls()
            .into_iter()
            .filter(|call| call.method() == UiMethod::Toast)
            .collect();
    assert_eq!(toasts.len(), 1, "{toasts:?}");
}

fn click_recent(h: &Harness, id: u64, answered_by: &[UiMethod]) -> Option<UiCall> {
    let (width, height) = IMAGE_SIZE;
    let shot = Shot::new(ShotInit {
        id: ShotId(id),
        width,
        height,
        monitor: None,
        created_unix_ms: 1_000,
        source_app: None,
        source: ShotSource::Area,
        scale: 2.0,
        place: None,
        rgba: vec![200; (width * height * 4) as usize],
        png: encoded_image(ImageFormat::Png),
    });
    h.state().recents.add(&shot, None).unwrap();
    let before = h.ui.calls().len();
    tray::on_menu(h.app.handle(), MenuId::new(format!("recent-{id}")));
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        let answer =
            h.ui.calls()
                .into_iter()
                .skip(before)
                .find(|call| answered_by.contains(&call.method()));
        if answer.is_some() {
            return answer;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    None
}

#[test]
fn a_recent_row_opens_the_image_in_an_editor_and_not_the_card() {
    let h = harness(PermissionState::Granted);
    let answers = [UiMethod::OpenEditor, UiMethod::ShowQuickCard];
    let shot = ShotId(5);
    let id = EditorId(1);
    assert_eq!(
        click_recent(&h, shot.0, &answers),
        Some(UiCall::OpenEditor { id, shot })
    );
    assert_eq!(h.ui.count(UiMethod::ShowQuickCard), 0);
    let opened = h.state().shots.get(shot).unwrap();
    assert_eq!((opened.width, opened.height), IMAGE_SIZE);
    assert_eq!(opened.source, ShotSource::Recent);
    assert!(h.state().shots.is_held_by(shot, ShotHolder::Editor));
    assert!(!h.state().shots.is_held_by(shot, ShotHolder::Card));
}

#[test]
fn a_recent_row_without_a_free_editor_shows_the_limit_and_keeps_no_pixels() {
    let h = harness(PermissionState::Granted);
    for shot in 1..=4 {
        h.dirty_editor(shot);
    }
    let answers = [UiMethod::Toast, UiMethod::ShowQuickCard];
    let answer = click_recent(&h, 5, &answers);
    assert!(matches!(answer, Some(UiCall::Toast { .. })), "{answer:?}");
    assert_eq!(h.ui.count(UiMethod::OpenEditor), 4);
    assert!(h.state().shots.get(ShotId(5)).is_none());
}

#[test]
fn editor_open_resets_revision() {
    let h = harness(PermissionState::Granted);
    let id = h.open_editor(5);
    let page = h.state().editor_pages.get(id).unwrap();
    assert!(!page.opened.load(Ordering::SeqCst));
    h.invoke("editor-1", "editor_open", json!({})).unwrap();
    assert!(page.opened.load(Ordering::SeqCst));
    let report = |revision: u64, dirty: bool| {
        h.invoke(
            "editor-1",
            "editor_dirty",
            json!({"revision": revision, "dirty": dirty}),
        )
    };
    let stored = || {
        let entry = h.state().editors.get(id).unwrap();
        (entry.revision, entry.dirty)
    };
    assert_eq!(report(3, true), Ok(Value::Null));
    assert_eq!(stored(), (3, true));
    assert_eq!(report(2, false), Ok(Value::Null));
    assert_eq!(stored(), (3, true));

    h.invoke("editor-1", "editor_open", json!({})).unwrap();
    assert_eq!(stored(), (0, false));
    assert_eq!(report(1, true), Ok(Value::Null));
    assert_eq!(stored(), (1, true));

    editor_windows::on_destroyed(h.app.handle(), id);
    assert!(h.state().editor_pages.get(id).is_none());
}

#[test]
fn a_clean_editor_closes_without_a_prompt() {
    let h = harness(PermissionState::Granted);
    let id = h.open_editor(5);
    assert!(!editor_windows::keeps_open(h.app.handle(), id));
    assert_eq!(
        h.invoke("editor-1", "editor_close", json!({})),
        Ok(Value::Null)
    );
    assert_eq!(h.ui.calls().last(), Some(&UiCall::CloseEditor { id }));
    assert_eq!(h.ui.count(UiMethod::CloseEditor), 1);
    assert!(h.dialogs.calls().is_empty());
}

#[test]
fn close_frees_shot() {
    let h = harness(PermissionState::Granted);
    let id = h.open_editor(5);
    let shot = ShotId(5);
    h.state().shots.release(shot, ShotHolder::Card);
    assert!(h.state().shots.get(shot).is_some());
    editor_windows::on_destroyed(h.app.handle(), id);
    assert_eq!(h.state().editors.get(id), None);
    assert!(h.state().shots.get(shot).is_none());
    editor_windows::on_destroyed(h.app.handle(), id);
    assert!(may_terminate(h.app.handle()));
}

#[test]
fn saving_from_the_close_prompt_asks_only_that_page_to_save_and_close() {
    let h = harness(PermissionState::Granted);
    let id = h.dirty_editor(5);
    h.open_editor(6);
    let title = h.state().editors.get(id).unwrap().title;
    let asked = h.window_events("editor-1", "editor:save-requested");
    let other = h.window_events("editor-2", "editor:save-requested");
    h.dialogs.choose(CloseChoice::Save);
    assert_eq!(
        h.invoke("editor-1", "editor_close", json!({})),
        Ok(Value::Null)
    );
    assert_eq!(h.dialogs.calls(), [format!("unsaved:editor-1:{title}")]);
    assert_eq!(*asked.lock().unwrap(), [json!({"thenClose": true})]);
    assert!(other.lock().unwrap().is_empty());
    assert_eq!(h.ui.count(UiMethod::CloseEditor), 0);
    assert!(h.state().editors.get(id).unwrap().dirty);
    assert!(matches!(
        h.state().editors.request_close(id),
        CloseDecision::Prompt(_)
    ));
}

#[test]
fn discard_closes_without_second_prompt() {
    let h = harness(PermissionState::Granted);
    let id = h.dirty_editor(5);
    let asked = h.events("editor:save-requested");
    h.dialogs.choose(CloseChoice::Discard);
    assert_eq!(
        h.invoke("editor-1", "editor_close", json!({})),
        Ok(Value::Null)
    );
    assert_eq!(h.ui.count(UiMethod::CloseEditor), 1);
    assert_eq!(h.dialogs.calls().len(), 1);
    editor_windows::on_destroyed(h.app.handle(), id);
    assert!(!editor_windows::keeps_open(h.app.handle(), id));
    assert_eq!(h.dialogs.calls().len(), 1);
    assert_eq!(h.ui.count(UiMethod::CloseEditor), 1);
    assert!(asked.lock().unwrap().is_empty());
}

fn busy_probe(
    h: &Harness,
    id: EditorId,
) -> (Arc<Mutex<Vec<bool>>>, impl Fn() + Send + Sync + use<>) {
    let editors = Arc::clone(&h.state().editors);
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&seen);
    let probe = move || {
        let busy = matches!(editors.request_close(id), CloseDecision::Busy);
        sink.lock().unwrap().push(busy);
    };
    (seen, probe)
}

#[test]
fn a_close_request_while_discard_is_carried_out_is_busy() {
    let h = harness(PermissionState::Granted);
    let id = h.dirty_editor(5);
    let (seen, probe) = busy_probe(&h, id);
    h.ui.set_hook(UiMethod::CloseEditor, Arc::new(probe));
    h.dialogs.choose(CloseChoice::Discard);
    assert_eq!(
        h.invoke("editor-1", "editor_close", json!({})),
        Ok(Value::Null)
    );
    assert_eq!(*seen.lock().unwrap(), [true]);
    assert_eq!(h.dialogs.calls().len(), 1);
    assert_eq!(h.ui.count(UiMethod::CloseEditor), 1);
}

#[test]
fn a_close_request_while_save_is_requested_is_busy_and_free_afterwards() {
    let h = harness(PermissionState::Granted);
    let id = h.dirty_editor(5);
    let (seen, probe) = busy_probe(&h, id);
    h.windows["editor-1"].listen("editor:save-requested", move |_| probe());
    h.dialogs.choose(CloseChoice::Save);
    assert_eq!(
        h.invoke("editor-1", "editor_close", json!({})),
        Ok(Value::Null)
    );
    assert_eq!(*seen.lock().unwrap(), [true]);
    assert_eq!(h.dialogs.calls().len(), 1);
    assert_eq!(h.ui.count(UiMethod::CloseEditor), 0);
    assert!(h.state().editors.set_dirty(id, 2, false));
    assert_eq!(
        h.invoke("editor-1", "editor_close", json!({})),
        Ok(Value::Null)
    );
    assert_eq!(h.ui.count(UiMethod::CloseEditor), 1);
    assert_eq!(h.dialogs.calls().len(), 1);
}

#[test]
fn a_failed_or_panicking_discard_leaves_an_editor_that_can_be_closed() {
    let h = harness(PermissionState::Granted);
    let id = h.dirty_editor(5);
    h.dialogs.choose(CloseChoice::Discard);
    h.ui.set_fail(UiMethod::CloseEditor, true);
    assert_eq!(
        h.invoke("editor-1", "editor_close", json!({})),
        Ok(Value::Null)
    );
    assert!(matches!(
        h.state().editors.request_close(id),
        CloseDecision::Prompt(_)
    ));

    h.ui.set_fail(UiMethod::CloseEditor, false);
    h.ui.set_hook(UiMethod::CloseEditor, Arc::new(|| panic!("close failed")));
    assert_eq!(
        code(h.invoke("editor-1", "editor_close", json!({}))),
        "internal"
    );
    assert!(matches!(
        h.state().editors.request_close(id),
        CloseDecision::Prompt(_)
    ));
    assert!(matches!(
        h.state().editors.request_quit(),
        QuitDecision::Prompt { dirty: 1, .. }
    ));

    h.ui.set_hook(UiMethod::CloseEditor, Arc::new(|| {}));
    assert_eq!(
        h.invoke("editor-1", "editor_close", json!({})),
        Ok(Value::Null)
    );
    assert_eq!(h.ui.count(UiMethod::CloseEditor), 3);
    assert_eq!(h.dialogs.calls().len(), 3);
}

#[test]
fn cancelling_the_close_prompt_keeps_the_dirty_editor() {
    let h = harness(PermissionState::Granted);
    let id = h.dirty_editor(5);
    let asked = h.events("editor:save-requested");
    h.dialogs.choose(CloseChoice::Cancel);
    assert_eq!(
        h.invoke("editor-1", "editor_close", json!({})),
        Ok(Value::Null)
    );
    assert_eq!(h.dialogs.calls().len(), 1);
    assert_eq!(h.ui.count(UiMethod::CloseEditor), 0);
    assert!(asked.lock().unwrap().is_empty());
    assert!(h.state().editors.get(id).unwrap().dirty);
    assert_eq!(
        h.invoke("editor-1", "editor_close", json!({})),
        Ok(Value::Null)
    );
    assert_eq!(h.dialogs.calls().len(), 2);
}

#[test]
fn an_open_close_prompt_answers_busy_and_does_not_block_quit() {
    let h = harness(PermissionState::Granted);
    let id = h.dirty_editor(5);
    let editors = Arc::clone(&h.state().editors);
    let window = h.windows["editor-1"].clone();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&seen);
    h.dialogs.while_open(move || {
        let busy = matches!(editors.request_close(id), CloseDecision::Busy);
        let second = send(
            &window,
            "editor_close",
            InvokeBody::Json(json!({})),
            HeaderMap::new(),
        )
        .is_ok();
        let quit = matches!(
            editors.request_quit(),
            QuitDecision::Prompt { dirty: 1, .. }
        );
        *sink.lock().unwrap() = vec![busy, second, quit];
    });
    assert_eq!(
        h.invoke("editor-1", "editor_close", json!({})),
        Ok(Value::Null)
    );
    assert_eq!(*seen.lock().unwrap(), [true, true, true]);
    assert_eq!(h.dialogs.calls().len(), 1);
    assert_eq!(h.ui.count(UiMethod::CloseEditor), 0);
}

#[test]
fn panicking_prompt_releases_busy() {
    let h = harness(PermissionState::Granted);
    let id = h.dirty_editor(5);
    h.dialogs.panics.store(true, Ordering::SeqCst);
    assert_eq!(
        code(h.invoke("editor-1", "editor_close", json!({}))),
        "internal"
    );
    assert!(matches!(
        h.state().editors.request_close(id),
        CloseDecision::Prompt(_)
    ));

    let state = h.state();
    let shell = MockQuitShell::default();
    let quit = std::thread::scope(|scope| {
        scope
            .spawn(|| quit_now(Some(&state), Some(h.dialogs.as_ref()), &shell))
            .join()
    });
    assert!(quit.is_err());
    assert_eq!(shell.calls(), ["activate"]);
    assert!(matches!(
        state.editors.request_quit(),
        QuitDecision::Prompt { dirty: 1, .. }
    ));
    assert_eq!(h.dialogs.calls().len(), 2);
}

#[test]
fn quit_without_state_exits() {
    let shell = MockQuitShell::default();
    quit_now(None, None, &shell);
    assert_eq!(shell.calls(), ["exit"]);

    let h = harness(PermissionState::Granted);
    h.open_editor(5);
    let shell = MockQuitShell::default();
    quit_now(Some(&h.state()), Some(h.dialogs.as_ref()), &shell);
    assert_eq!(shell.calls(), ["exit"]);
    assert!(h.dialogs.calls().is_empty());
}

#[test]
fn quit_prompts_once_with_count() {
    let h = harness(PermissionState::Granted);
    h.dirty_editor(5);
    h.dirty_editor(6);
    h.open_editor(7);
    h.dialogs.quit.store(true, Ordering::SeqCst);
    let state = h.state();
    let editors = Arc::clone(&state.editors);
    let busy = Arc::new(AtomicBool::new(false));
    let seen = Arc::clone(&busy);
    h.dialogs.while_open(move || {
        let second = matches!(editors.request_quit(), QuitDecision::Busy);
        seen.store(second, Ordering::SeqCst);
    });
    let shell = MockQuitShell::default();
    quit_now(Some(&state), Some(h.dialogs.as_ref()), &shell);
    assert_eq!(h.dialogs.calls(), ["quit:2"]);
    assert_eq!(shell.calls(), ["activate", "exit"]);
    assert!(busy.load(Ordering::SeqCst));
    assert_eq!(h.ui.count(UiMethod::CloseEditor), 0);
}

#[test]
fn a_second_quit_behind_an_open_quit_prompt_does_nothing() {
    let h = harness(PermissionState::Granted);
    h.dirty_editor(5);
    let app = h.app.handle().clone();
    let repeated = Arc::new(MockQuitShell::default());
    let second = Arc::clone(&repeated);
    h.dialogs.while_open(move || {
        quit_now(Some(&app.state::<AppState>()), None, second.as_ref());
    });
    let shell = MockQuitShell::default();
    quit_now(Some(&h.state()), Some(h.dialogs.as_ref()), &shell);
    assert!(repeated.calls().is_empty());
    assert_eq!(h.dialogs.calls(), ["quit:1"]);
    assert_eq!(shell.calls(), ["activate"]);

    h.dialogs.quit.store(true, Ordering::SeqCst);
    let later = MockQuitShell::default();
    quit_now(Some(&h.state()), Some(h.dialogs.as_ref()), &later);
    assert_eq!(later.calls(), ["activate", "exit"]);
}

#[test]
fn the_close_button_of_a_dirty_editor_keeps_the_window_and_prompts_once() {
    let h = harness(PermissionState::Granted);
    let id = h.dirty_editor(5);
    let title = h.state().editors.get(id).unwrap().title;
    let app = h.app.handle().clone();
    let (prompted, prompt) = std::sync::mpsc::channel();
    h.dialogs.while_open(move || {
        prompted.send(editor_windows::keeps_open(&app, id)).unwrap();
    });
    assert!(editor_windows::keeps_open(h.app.handle(), id));
    assert_eq!(
        prompt.recv_timeout(std::time::Duration::from_secs(10)),
        Ok(true)
    );
    assert_eq!(h.dialogs.calls(), [format!("unsaved:editor-1:{title}")]);
    assert_eq!(h.ui.count(UiMethod::CloseEditor), 0);
    assert!(h.state().editors.get(id).unwrap().dirty);
}

#[test]
fn an_editor_destroyed_behind_its_close_prompt_ends_the_prompt_quietly() {
    let h = harness(PermissionState::Granted);
    let id = h.dirty_editor(5);
    let other = h.dirty_editor(6);
    let app = h.app.handle().clone();
    h.dialogs
        .while_open(move || editor_windows::on_destroyed(&app, id));
    h.dialogs.choose(CloseChoice::Discard);
    assert_eq!(
        h.invoke("editor-1", "editor_close", json!({})),
        Ok(Value::Null)
    );
    let editors = &h.state().editors;
    assert_eq!(editors.get(id), None);
    assert!(h.state().shots.is_held_by(ShotId(6), ShotHolder::Editor));
    assert!(matches!(
        editors.request_close(other),
        CloseDecision::Prompt(_)
    ));
    assert!(matches!(
        editors.request_quit(),
        QuitDecision::Prompt { dirty: 1, .. }
    ));
    assert_eq!(h.dialogs.calls().len(), 1);
}

#[test]
fn a_panicking_save_as_dialog_frees_the_export_of_its_editor() {
    let h = harness(PermissionState::Granted);
    let id = h.dirty_editor(5);
    h.dialogs.panics.store(true, Ordering::SeqCst);
    assert_eq!(
        code(h.export("editor-1", Some(export_meta("saveAs", 1)), vec![3; 8])),
        "internal"
    );
    h.dialogs.panics.store(false, Ordering::SeqCst);
    assert_eq!(
        h.export("editor-1", Some(export_meta("copy", 1)), vec![3; 8]),
        Ok(json!({"kind": "copied"}))
    );
    assert!(h.state().editors.get(id).unwrap().dirty);
    assert_eq!(h.state().shots.len(), 1);
}

#[test]
fn cancel_calls_no_exit() {
    let h = harness(PermissionState::Granted);
    let id = h.dirty_editor(5);
    let state = h.state();
    let shell = MockQuitShell::default();
    quit_now(Some(&state), Some(h.dialogs.as_ref()), &shell);
    assert_eq!(h.dialogs.calls(), ["quit:1"]);
    assert_eq!(shell.calls(), ["activate"]);
    assert!(state.editors.get(id).unwrap().dirty);

    quit_now(Some(&state), Some(h.dialogs.as_ref()), &shell);
    assert_eq!(h.dialogs.calls(), ["quit:1", "quit:1"]);
    assert_eq!(shell.calls(), ["activate", "activate"]);

    quit_now(Some(&state), None, &shell);
    assert_eq!(shell.calls(), ["activate", "activate", "activate"]);
}

#[test]
fn quit_cancels_active_capture_first() {
    let h = harness(PermissionState::Granted);
    h.dirty_editor(5);
    let capture = h.start_capture();
    h.invoke(
        "overlay-1",
        "overlay_painted",
        json!({"captureId": capture, "monitorId": 1}),
    )
    .unwrap();
    let state = h.state();
    let driver = Arc::clone(&state.driver);
    let active = Arc::new(Mutex::new(None));
    let seen = Arc::clone(&active);
    h.dialogs.while_open(move || {
        *seen.lock().unwrap() = Some(driver.active_capture());
    });
    let shell = MockQuitShell::default();
    quit_now(Some(&state), Some(h.dialogs.as_ref()), &shell);
    assert_eq!(*active.lock().unwrap(), Some(None));
    assert_eq!(shell.calls(), ["activate"]);
    assert_eq!(h.dialogs.calls(), ["quit:1"]);
}

fn harness_showing(labels: &[&'static str]) -> Harness {
    let context = mock_context(noop_assets());
    harness_with_windows(labels, PermissionState::Granted, context, |_| {})
}

#[test]
fn reopening_the_app_opens_settings_also_while_a_pin_or_card_is_visible() {
    for has_visible_windows in [false, true] {
        let h = harness_showing(&["overlay-1", "quick-card", "pin-1"]);
        reopen(h.app.handle(), has_visible_windows);
        assert!(h.app.get_webview_window("settings").is_some());
    }
}

#[test]
fn reopening_the_app_with_an_open_editor_opens_no_settings_window() {
    let h = harness_showing(&["quick-card", "editor-1"]);
    let app = h.app.handle();
    assert_eq!(planned(app, true), ReopenAction::Nothing);
    assert_eq!(planned(app, false), ReopenAction::RestoreWindows);
    for has_visible_windows in [false, true] {
        reopen(app, has_visible_windows);
        assert!(h.app.get_webview_window("settings").is_none());
    }
}

#[test]
fn reopening_the_app_during_a_capture_does_nothing() {
    let h = harness_showing(&["overlay-1", "overlay-2"]);
    let app = h.app.handle();
    let capture = CaptureId(h.start_capture());
    assert_eq!(planned(app, true), ReopenAction::Nothing);
    reopen(app, true);
    assert!(h.app.get_webview_window("settings").is_none());
    h.state()
        .driver
        .dispatch(ControllerEvent::Cancel { capture })
        .unwrap();
    assert_eq!(planned(app, true), ReopenAction::OpenSettings);
}

#[test]
fn reopening_an_app_that_did_not_start_does_nothing() {
    let without_state = mock_app();
    reopen(without_state.handle(), false);
    assert!(without_state.webview_windows().is_empty());

    let h = harness_showing(&[]);
    assert_eq!(planned(h.app.handle(), false), ReopenAction::OpenSettings);
    h.app.manage(StartupFailed);
    reopen(h.app.handle(), false);
    assert!(h.app.webview_windows().is_empty());
}

#[test]
fn may_terminate_only_without_a_dirty_editor() {
    assert!(may_terminate_with(None));
    assert!(may_terminate(mock_app().handle()));
    let h = harness(PermissionState::Granted);
    let state = h.state();
    assert!(may_terminate_with(Some(&state)));
    let id = h.open_editor(5);
    assert!(may_terminate_with(Some(&state)));
    assert!(state.editors.set_dirty(id, 1, true));
    assert!(!may_terminate_with(Some(&state)));
    assert!(!may_terminate(h.app.handle()));
    assert!(state.editors.set_dirty(id, 2, false));
    assert!(may_terminate(h.app.handle()));
    h.dirty_editor(6);
    assert!(!may_terminate(h.app.handle()));
    editor_windows::on_destroyed(h.app.handle(), EditorId(2));
    assert!(may_terminate(h.app.handle()));
}

#[test]
fn editor_export_copies_without_touching_the_dirty_state() {
    let h = harness(PermissionState::Granted);
    let id = h.dirty_editor(5);
    let before = h.files_outside_app_data();
    assert_eq!(
        h.export("editor-1", Some(export_meta("copy", 1)), vec![3; 8]),
        Ok(json!({"kind": "copied"}))
    );
    assert_eq!(h.clipboard.writes().len(), 1);
    let entry = h.state().editors.get(id).unwrap();
    assert_eq!((entry.revision, entry.dirty), (1, true));
    assert!(entry.saved.is_none());
    assert_eq!(h.state().shots.len(), 1);
    assert_eq!(h.files_outside_app_data(), before);
    assert!(h.state().recents.list().is_empty());

    h.clipboard.set_fail(Some(ClipboardError::Unavailable));
    assert_eq!(
        code(h.export("editor-1", Some(export_meta("copy", 1)), vec![3; 8])),
        "clipboard-failed"
    );
    assert_eq!(h.ui.count(UiMethod::CloseEditor), 0);
}

#[test]
fn editor_export_saves_to_the_folder_and_then_back_to_the_same_file() {
    let h = harness(PermissionState::Granted);
    let id = h.dirty_editor(5);
    let folder = h.pictures();
    let configured = h.state().settings.get().general.save.folder;
    let saved = h
        .export("editor-1", Some(export_meta("save", 1)), vec![3; 8])
        .unwrap();
    let name = saved["fileName"].as_str().unwrap().to_owned();
    assert_eq!(
        saved,
        json!({"kind": "saved", "fileName": name, "clean": true, "close": true})
    );
    assert!(h.state().settings.get().editor.close_after_save);
    let file = folder.join(&name);
    let first = std::fs::read(&file).unwrap();
    let entry = h.state().editors.get(id).unwrap();
    assert!(!entry.dirty);
    assert_eq!(entry.title, name);
    assert_eq!(entry.saved.unwrap().path, file);
    assert_eq!(h.state().shots.len(), 1);
    assert!(h.saved.calls().is_empty());

    assert!(h.state().editors.set_dirty(id, 3, true));
    let mut stale = export_meta("save", 2);
    stale["thenClose"] = json!(true);
    let again = h.export("editor-1", Some(stale), vec![4; 8]).unwrap();
    assert_eq!(
        again,
        json!({"kind": "saved", "fileName": name, "clean": false, "close": true})
    );
    assert_ne!(std::fs::read(&file).unwrap(), first);
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
    assert!(h.state().editors.get(id).unwrap().dirty);
    assert_eq!(h.state().settings.get().general.save.folder, configured);
    assert_eq!(h.ui.count(UiMethod::CloseEditor), 0);
    assert!(h.dialogs.calls().is_empty());
}

#[test]
fn editor_export_save_as_writes_the_chosen_file_and_keeps_the_save_folder() {
    let h = harness(PermissionState::Granted);
    let id = h.dirty_editor(5);
    let title = h.state().editors.get(id).unwrap().title;
    let configured = h.state().settings.get().general.save.folder;
    let chosen = h.dir.path().join("chosen");
    std::fs::create_dir_all(&chosen).unwrap();
    let before = h.files();

    h.dialogs.set_target(None);
    assert_eq!(
        code(h.export("editor-1", Some(export_meta("saveAs", 1)), vec![3; 8])),
        "dialog-cancelled"
    );
    assert_eq!(h.files(), before);
    assert_eq!(h.dialogs.calls(), [format!("save_as:editor-1:{title}")]);

    h.dialogs.set_target(Some(chosen.join("out.jpg")));
    assert_eq!(
        h.export("editor-1", Some(export_meta("saveAs", 1)), vec![3; 8]),
        Ok(json!({"kind": "saved", "fileName": "out.jpg", "clean": true, "close": true}))
    );
    let file = std::fs::canonicalize(&chosen).unwrap().join("out.jpg");
    assert!(file.is_file());
    let entry = h.state().editors.get(id).unwrap();
    assert_eq!(entry.title, "out.jpg");
    assert_eq!(entry.saved.unwrap().path, file);
    assert_eq!(h.state().settings.get().general.save.folder, configured);

    assert!(h.state().editors.set_dirty(id, 2, true));
    assert_eq!(
        h.export("editor-1", Some(export_meta("save", 2)), vec![5; 8]),
        Ok(json!({"kind": "saved", "fileName": "out.jpg", "clean": true, "close": true}))
    );
    assert_eq!(std::fs::read_dir(&chosen).unwrap().count(), 1);
    assert_eq!(
        h.dialogs.calls(),
        [
            format!("save_as:editor-1:{title}"),
            format!("save_as:editor-1:{title}")
        ]
    );
}

#[test]
fn save_as_rejects_a_bad_extension_a_parent_step_and_a_missing_folder() {
    let h = harness(PermissionState::Granted);
    let id = h.dirty_editor(5);
    let chosen = h.dir.path().join("chosen");
    std::fs::create_dir_all(&chosen).unwrap();
    let before = h.files();
    for target in [
        chosen.join("out.gif"),
        chosen.join("out"),
        chosen.join("../out.png"),
        h.dir.path().join("missing/out.png"),
        PathBuf::from("/"),
        PathBuf::from("out.png"),
    ] {
        h.dialogs.set_target(Some(target.clone()));
        assert_eq!(
            code(h.export("editor-1", Some(export_meta("saveAs", 1)), vec![3; 8])),
            "save-target-invalid",
            "{}",
            target.display()
        );
    }
    assert_eq!(h.files(), before);
    assert_eq!(h.ui.count(UiMethod::Toast), 0);
    assert_eq!(h.state().shots.len(), 1);
    let entry = h.state().editors.get(id).unwrap();
    assert!(entry.dirty);
    assert!(entry.saved.is_none());
}

#[test]
fn save_failure_keeps_editor_open() {
    let h = harness(PermissionState::Granted);
    let id = h.dirty_editor(5);
    let folder = h.pictures();
    std::fs::remove_dir_all(&folder).unwrap();
    std::fs::write(&folder, b"not a folder").unwrap();
    let before = h.files_outside_app_data();
    assert_eq!(
        code(h.export("editor-1", Some(export_meta("save", 1)), vec![3; 8])),
        "save-failed"
    );
    assert_eq!(h.files_outside_app_data(), before);
    assert_eq!(h.ui.count(UiMethod::CloseEditor), 0);
    assert_eq!(h.ui.count(UiMethod::Toast), 1);
    let entry = h.state().editors.get(id).unwrap();
    assert!(entry.dirty);
    assert!(entry.saved.is_none());
    assert_eq!(
        h.export("editor-1", Some(export_meta("copy", 1)), vec![3; 8]),
        Ok(json!({"kind": "copied"}))
    );
}

#[test]
fn one_export_runs_per_editor_and_a_closed_editor_gets_no_file() {
    let h = harness(PermissionState::Granted);
    let id = h.dirty_editor(5);
    h.open_editor(6);
    let chosen = h.dir.path().join("chosen");
    std::fs::create_dir_all(&chosen).unwrap();
    h.dialogs.set_target(Some(chosen.join("out.png")));
    let export = |window: &WebviewWindow<MockRuntime>| {
        let mut headers = HeaderMap::new();
        headers.insert(
            HeaderName::from_static("x-glintshot-meta"),
            HeaderValue::from_str(&export_meta("copy", 1).to_string()).unwrap(),
        );
        send(
            window,
            "editor_export",
            InvokeBody::Raw(vec![3; 8]),
            headers,
        )
        .map(|body| body.deserialize::<Value>().unwrap())
    };
    let same = h.windows["editor-1"].clone();
    let other = h.windows["editor-2"].clone();
    let app = h.app.handle().clone();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&seen);
    h.dialogs.while_open(move || {
        let second = export(&same);
        let elsewhere = export(&other);
        editor_windows::on_destroyed(&app, id);
        *sink.lock().unwrap() = vec![second, elsewhere];
    });
    let before = h.files_outside_app_data();
    assert_eq!(
        code(h.export("editor-1", Some(export_meta("saveAs", 1)), vec![3; 8])),
        "not-found"
    );
    let seen = seen.lock().unwrap().clone();
    assert_eq!(seen[0].clone().unwrap_err()["code"], json!("invalid-input"));
    assert_eq!(seen[1], Ok(json!({"kind": "copied"})));
    assert_eq!(h.files_outside_app_data(), before);
    assert_eq!(h.clipboard.writes().len(), 1);
}

#[test]
fn a_save_finished_later_from_a_toast_reaches_only_its_editor() {
    let h = harness(PermissionState::Granted);
    let mine = h.window_events("editor-1", "editor:saved");
    let other = h.window_events("editor-2", "editor:saved");
    let sink = SavedEvents::new(h.app.handle().clone());
    sink.shot_saved(&EditorSaved {
        editor: EditorId(1),
        revision: 4,
        file_name: "a.png".to_owned(),
        clean: true,
        close: false,
    });
    assert_eq!(
        *mine.lock().unwrap(),
        [json!({"revision": 4, "fileName": "a.png", "clean": true, "close": false})]
    );
    assert!(other.lock().unwrap().is_empty());
}

#[test]
fn a_language_change_reaches_an_editor_window() {
    let h = harness(PermissionState::Granted);
    h.open_editor(5);
    let changes = h.window_events("editor-1", "settings:changed");
    let view = h
        .invoke(
            "settings",
            "settings_update",
            json!({"patch": {"op": "setLanguage", "value": "tr"}}),
        )
        .unwrap();
    assert_eq!(*changes.lock().unwrap(), [view]);
    let info = h.invoke("editor-1", "app_info", json!({})).unwrap();
    assert_eq!(info["locale"], json!("tr"));
    assert_eq!(info["windowLabel"], json!("editor-1"));
    assert_eq!(
        h.invoke(
            "editor-1",
            "report_frontend_error",
            json!({"code": "error.internal", "where": "editor"})
        ),
        Ok(Value::Null)
    );
}

impl Harness {
    fn card_action(&self, shot: ShotId, action: &str) -> Result<Value, Value> {
        self.invoke(
            "quick-card",
            "quick_card_action",
            json!({"shotId": shot.0, "action": action}),
        )
    }

    fn pin(&self, shot: u64) -> PinId {
        let (width, height) = IMAGE_SIZE;
        let image = Shot::new(ShotInit {
            id: ShotId(shot),
            width,
            height,
            monitor: Some(MonitorId(1)),
            created_unix_ms: 1_000,
            source_app: None,
            source: ShotSource::Area,
            scale: 1.0,
            place: None,
            rgba: vec![200; (width * height * 4) as usize],
            png: encoded_image(ImageFormat::Png),
        });
        let shot = self.state().shots.insert(image, ShotHolder::Card).0.id;
        let before = self.state().pins.len();
        assert_eq!(self.card_action(shot, "pin"), Ok(Value::Null));
        assert_eq!(self.state().pins.len(), before + 1);
        self.state().shots.release(shot, ShotHolder::Card);
        match self.ui.calls().last() {
            Some(UiCall::OpenPin { entry }) if entry.shot == shot => entry.id,
            other => panic!("expected the pin of {shot:?}, got {other:?}"),
        }
    }

    fn pin_action(&self, action: &str) -> Result<Value, Value> {
        self.invoke("pin-1", "pin_action", json!({"action": action}))
    }

    fn holds(&self, shot: u64) -> [bool; 4] {
        [
            ShotHolder::Pin,
            ShotHolder::Card,
            ShotHolder::Editor,
            ShotHolder::Pipeline,
        ]
        .map(|holder| self.state().shots.is_held_by(ShotId(shot), holder))
    }

    fn toasts(&self) -> Vec<ToastKey> {
        self.ui
            .calls()
            .into_iter()
            .filter_map(|call| match call {
                UiCall::Toast { spec, .. } => Some(spec.key),
                _ => None,
            })
            .collect()
    }

    fn wait_for(&self, method: UiMethod) -> bool {
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            if self.ui.count(method) > 0 {
                return true;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        false
    }
}

#[test]
fn pin_commands_reject_other_windows_unknown_pins_and_bad_input() {
    let h = harness(PermissionState::Granted);
    let id = h.pin(5);
    let entry = h.state().pins.get(id);
    let before = h.files();
    let zoom = json!({"scale": 2.0, "anchorX": 0.5, "anchorY": 0.5});
    let edit = json!({"action": "edit"});
    let mut cases: Vec<(&str, &str, Value, &str)> = vec![
        ("pin-2", "pin_open", json!({}), "not-found"),
        ("pin-2", "pin_drag_start", json!({}), "not-found"),
        ("pin-2", "pin_zoom", zoom.clone(), "not-found"),
        ("pin-2", "pin_menu", json!({}), "not-found"),
        ("pin-2", "pin_action", edit.clone(), "not-found"),
        (
            "pin-2",
            "pin_action",
            json!({"action": "close"}),
            "not-found",
        ),
        ("pin-1", "pin_action", json!({}), "invalid-input"),
        (
            "pin-1",
            "pin_action",
            json!({"action": "delete"}),
            "invalid-input",
        ),
        ("pin-1", "pin_action", json!({"action": 1}), "invalid-input"),
        ("pin-1", "editor_open", json!({}), "invalid-input"),
        ("pin-1", "quick_card_ready", json!({}), "invalid-input"),
        ("pin-1", "settings_get", json!({}), "invalid-input"),
    ];
    for label in [
        "overlay-1",
        "quick-card",
        "settings",
        "onboarding",
        "editor-1",
        "rogue",
        "pin-01",
    ] {
        cases.push((label, "pin_open", json!({}), "invalid-input"));
        cases.push((label, "pin_drag_start", json!({}), "invalid-input"));
        cases.push((label, "pin_zoom", zoom.clone(), "invalid-input"));
        cases.push((label, "pin_menu", json!({}), "invalid-input"));
        cases.push((label, "pin_action", edit.clone(), "invalid-input"));
    }
    for (key, value) in [
        ("scale", json!(0)),
        ("scale", json!(-1)),
        ("scale", json!("2")),
        ("scale", Value::Null),
        ("anchorX", json!(-0.01)),
        ("anchorX", json!(1.01)),
        ("anchorX", Value::Null),
        ("anchorY", json!(-0.01)),
        ("anchorY", json!(1.01)),
        ("anchorY", json!([])),
    ] {
        let args = changed(zoom.clone(), "", key, value);
        cases.push(("pin-1", "pin_zoom", args, "invalid-input"));
    }
    for (label, cmd, args, expected) in cases {
        assert_eq!(
            code(h.invoke(label, cmd, args.clone())),
            expected,
            "{label} {cmd} {args}"
        );
    }
    assert_eq!(h.state().pins.get(id), entry);
    assert!(h.shell.calls().is_empty());
    assert_eq!(h.ui.count(UiMethod::OpenEditor), 0);
    assert_eq!(h.ui.count(UiMethod::ClosePin), 0);
    assert!(h.clipboard.writes().is_empty());
    assert_eq!(h.files(), before);
}

#[test]
fn pin_from_the_card_opens_a_pin_that_its_page_loads() {
    let h = harness(PermissionState::Granted);
    let id = h.pin(5);
    let entry = h.state().pins.get(id).unwrap();
    assert_eq!(
        (entry.shot, entry.base),
        (
            ShotId(5),
            LogicalSize {
                width: 3.0,
                height: 2.0
            }
        )
    );
    assert!(h.ui.calls().contains(&UiCall::OpenPin { entry }));
    assert_eq!(h.holds(5), [true, false, false, false]);
    assert!(h.clipboard.writes().is_empty());

    let expected = json!({
        "shotId": 5,
        "logicalWidth": 3.0,
        "logicalHeight": 2.0,
        "scale": 1.0,
        "minScale": 1.0,
        "maxScale": 8.0,
        "title": "Pinned screenshot",
    });
    assert_eq!(h.invoke("pin-1", "pin_open", json!({})), Ok(expected));

    h.state().shots.release(ShotId(5), ShotHolder::Pin);
    assert_eq!(code(h.invoke("pin-1", "pin_open", json!({}))), "not-found");
}

#[test]
fn a_failed_pin_window_keeps_the_card_and_the_thirteenth_pin_is_refused() {
    let h = harness(PermissionState::Granted);
    let shot = h.insert_shot(5);
    h.ui.set_fail(UiMethod::OpenPin, true);
    assert_eq!(code(h.card_action(shot, "pin")), "internal");
    assert_eq!(h.holds(5), [false, true, false, false]);
    h.ui.set_fail(UiMethod::OpenPin, false);
    for other in 10..22 {
        let shot = h.insert_shot(other);
        assert_eq!(h.card_action(shot, "pin"), Ok(Value::Null));
    }
    let refused = h.insert_shot(6);
    assert_eq!(code(h.card_action(refused, "pin")), "limit-reached");
    assert_eq!(h.toasts(), [ToastKey::TooManyPins]);
    assert_eq!(h.holds(6), [false, true, false, false]);
    assert_eq!(h.state().pins.len(), 12);
}

#[test]
fn the_overlay_pins_the_exported_selection_and_copies_and_saves_nothing() {
    let h = harness(PermissionState::Granted);
    let capture = h.start_capture();
    let folder = h.pictures();
    let mut finish = changed(meta(capture, 1, 8, 4), "", "action", json!("pin"));
    finish["rect"] = json!({"x": 30, "y": 20, "width": 8, "height": 4});
    let outcome = h
        .finish("overlay-1", Some(finish), vec![200; 8 * 4 * 4], None)
        .unwrap();
    let shot = outcome["shotId"].as_u64().unwrap();
    assert_eq!(h.state().driver.active_capture(), None);
    assert_eq!(h.ui.count(UiMethod::CloseOverlays), 1);
    let entry = h.state().pins.get(PinId(1)).unwrap();
    assert_eq!(entry.shot, ShotId(shot));
    assert_eq!(
        entry.frame,
        LogicalRect {
            x: 15.0,
            y: 10.0,
            width: 4.0,
            height: 2.0
        }
    );
    assert!(h.clipboard.writes().is_empty());
    assert_eq!(std::fs::read_dir(folder).unwrap().count(), 0);
    assert_eq!(h.ui.count(UiMethod::ShowQuickCard), 0);
    let recents = h.state().recents.list();
    assert_eq!(recents.len(), 1);
    assert_eq!(recents[0].id, ShotId(shot));
    assert_eq!(h.holds(shot), [true, false, false, false]);
}

#[test]
fn pin_zoom_scales_the_pin_around_the_pointer_and_answers_the_scale_in_use() {
    let h = harness(PermissionState::Granted);
    let id = h.pin(5);
    let frame = h.state().pins.get(id).unwrap().frame;
    let zoom = |scale: f64, x: f64, y: f64| {
        h.invoke(
            "pin-1",
            "pin_zoom",
            json!({"scale": scale, "anchorX": x, "anchorY": y}),
        )
    };
    assert_eq!(zoom(3.0, 1.0, 0.0), Ok(json!({"scale": 3.0})));
    let entry = h.state().pins.get(id).unwrap();
    assert_eq!(
        entry.frame,
        LogicalRect {
            x: frame.x - 6.0,
            y: frame.y,
            width: 9.0,
            height: 6.0
        }
    );
    assert_eq!(h.shell.calls(), ["zoom_pin:1"]);
    assert_eq!(zoom(100.0, 0.0, 1.0), Ok(json!({"scale": 8.0})));
    assert_eq!(zoom(0.01, 0.0, 1.0), Ok(json!({"scale": 1.0})));
    assert_eq!(zoom(2.5, 0.0, 1.0), Ok(json!({"scale": 2.5})));
    let reopened = h.invoke("pin-1", "pin_open", json!({})).unwrap();
    assert_eq!(
        [&reopened["scale"], &reopened["minScale"]],
        [&json!(2.5), &json!(1.0)]
    );

    let app = h.app.handle().clone();
    *h.shell.before_zoom.lock().unwrap() = Some(Box::new(move || {
        pin_windows::on_destroyed(&app, PinId(1));
    }));
    assert_eq!(code(zoom(2.0, 0.5, 0.5)), "not-found");
}

#[test]
fn pin_drag_and_menu_reach_the_window_of_the_caller_in_the_current_language() {
    let h = harness(PermissionState::Granted);
    h.pin(5);
    h.pin(6);
    let run = |label: &str, cmd: &str| h.invoke(label, cmd, json!({}));
    assert_eq!(run("pin-2", "pin_drag_start"), Ok(Value::Null));
    assert_eq!(run("pin-1", "pin_menu"), Ok(Value::Null));
    h.invoke(
        "settings",
        "settings_update",
        json!({"patch": {"op": "setLanguage", "value": "tr"}}),
    )
    .unwrap();
    assert_eq!(run("pin-2", "pin_menu"), Ok(Value::Null));
    let calls: Vec<String> = h
        .shell
        .calls()
        .into_iter()
        .filter(|call| call.contains("pin"))
        .collect();
    assert_eq!(
        calls,
        [
            "drag_pin:2",
            "pin_menu:1:Copy|Save|Edit|Close",
            "pin_menu:2:Kopyala|Kaydet|Düzenle|Kapat",
        ]
    );
}

#[test]
fn pin_actions_copy_save_edit_and_close_the_pinned_image() {
    let h = harness(PermissionState::Granted);
    let id = h.pin(5);
    assert_eq!(h.pin_action("copy"), Ok(Value::Null));
    assert_eq!(h.clipboard.writes().len(), 1);

    let folder = h.pictures();
    let settings = h.state().settings.get();
    assert_eq!(h.pin_action("save"), Ok(Value::Null));
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
    assert_eq!(h.state().settings.get(), settings);
    assert_eq!(h.clipboard.writes().len(), 1);

    assert_eq!(h.pin_action("edit"), Ok(Value::Null));
    assert_eq!(h.holds(5), [true, false, true, false]);
    assert_eq!(h.pin_action("edit"), Ok(Value::Null));
    assert_eq!(h.ui.count(UiMethod::OpenEditor), 1);
    assert_eq!(h.ui.count(UiMethod::FocusEditor), 1);
    assert_eq!(h.ui.count(UiMethod::ClosePin), 0);

    assert_eq!(h.pin_action("close"), Ok(Value::Null));
    assert_eq!(h.ui.calls().last(), Some(&UiCall::ClosePin { id }));
    assert!(h.toasts().is_empty());
}

#[test]
fn a_busy_clipboard_has_its_own_code_in_the_editor_and_in_a_pin() {
    let h = harness(PermissionState::Granted);
    h.pin(5);
    h.dirty_editor(6);
    h.clipboard.set_fail(Some(ClipboardError::Busy));
    let copy = Some(export_meta("copy", 1));
    for refused in [h.export("editor-1", copy, vec![3; 8]), h.pin_action("copy")] {
        let refused = refused.unwrap_err();
        assert_eq!(refused["code"], json!("clipboard-busy"));
        assert_eq!(refused["messageKey"], json!("error.clipboard-busy"));
    }
    assert_eq!(h.toasts(), [ToastKey::ClipboardFailed; 2]);
}

#[test]
fn a_failed_pin_action_answers_its_code_and_shows_one_toast() {
    let h = harness(PermissionState::Granted);
    h.pin(5);
    h.clipboard.set_fail(Some(ClipboardError::Unavailable));
    assert_eq!(code(h.pin_action("copy")), "clipboard-failed");
    assert_eq!(h.toasts(), [ToastKey::ClipboardFailed]);

    let folder = h.pictures();
    std::fs::remove_dir_all(&folder).unwrap();
    std::fs::write(&folder, b"not a folder").unwrap();
    assert_eq!(code(h.pin_action("save")), "save-failed");
    assert_eq!(h.toasts()[1..], [ToastKey::SaveFailed]);

    h.ui.set_fail(UiMethod::OpenEditor, true);
    assert_eq!(code(h.pin_action("edit")), "internal");
    assert_eq!(h.toasts()[2..], [ToastKey::ActionFailed]);
    h.ui.set_fail(UiMethod::OpenEditor, false);

    h.ui.set_fail(UiMethod::ClosePin, true);
    assert_eq!(code(h.pin_action("close")), "internal");
    assert_eq!(h.toasts()[3..], [ToastKey::ActionFailed]);

    for shot in 1..=4 {
        h.dirty_editor(shot);
    }
    assert_eq!(code(h.pin_action("edit")), "limit-reached");
    assert_eq!(h.toasts()[4..], [ToastKey::TooManyEditors]);
    assert_eq!(h.holds(5), [true, false, false, false]);
}

#[test]
fn the_pin_menu_acts_on_its_pin_and_the_tray_ignores_it() {
    let h = harness(PermissionState::Granted);
    h.pin(5);
    h.pin(6);
    let pick = |id: &str| pin_windows::on_menu(h.app.handle(), &MenuId::new(id));
    let before = h.ui.calls();
    for id in ["pin-1-close", "pin-1-edit", "pin-2-copy"] {
        tray::on_menu(h.app.handle(), MenuId::new(id));
    }
    for id in ["settings", "recent-5", "pin-1", "pin-01-close"] {
        pick(id);
    }
    pick("pin-2-edit");
    assert!(h.wait_for(UiMethod::OpenEditor));
    pick("pin-1-close");
    assert!(h.wait_for(UiMethod::ClosePin));
    assert_eq!(
        h.ui.calls()[before.len()..],
        [
            UiCall::OpenEditor {
                id: EditorId(1),
                shot: ShotId(6)
            },
            UiCall::ClosePin { id: PinId(1) },
        ]
    );
    assert!(h.clipboard.writes().is_empty());
}

#[test]
fn a_pin_window_reports_where_it_is_and_frees_its_image_when_it_is_gone() {
    let h = harness(PermissionState::Granted);
    let id = h.pin(5);
    let placed = h.state().pins.get(id).unwrap().frame;
    assert!(placed.x > 1.0 && placed.y > 1.0, "{placed:?}");
    let event = |event: WindowEvent| pin_windows::on_window_event(h.app.handle(), id, &event);
    event(WindowEvent::Focused(true));
    assert_eq!(h.state().pins.get(id).unwrap().frame, placed);
    event(WindowEvent::Moved(PhysicalPosition::new(700, 800)));
    let moved = h.state().pins.get(id).unwrap().frame;
    assert_eq!(
        moved,
        LogicalRect {
            x: 0.0,
            y: 0.0,
            ..placed
        }
    );
    assert!(h.state().shots.get(ShotId(5)).is_some());
    event(WindowEvent::Destroyed);
    assert!(h.state().pins.is_empty());
    assert!(h.state().shots.get(ShotId(5)).is_none());
    event(WindowEvent::Destroyed);
}

#[test]
fn closing_a_pin_that_lost_its_window_frees_its_image() {
    let h = harness(PermissionState::Granted);
    let manager = WindowManager::new(h.app.handle().clone());
    h.pin(5);
    h.pin(6);
    let lost = h.pin(7);
    assert_eq!(manager.close_pin(lost), Ok(()));
    assert_eq!(h.state().pins.get(lost), None);
    assert!(h.state().shots.get(ShotId(7)).is_none());
    assert_eq!(h.state().pins.len(), 2);
}

#[test]
fn ten_editors_and_ten_pins_opened_and_closed_leave_nothing_behind() {
    let h = harness(PermissionState::Granted);
    let state = h.state();
    for cycle in 1..=10 {
        let image = 100 + cycle;
        let editor = h.open_editor(image);
        assert!(!state.shots.release(ShotId(image), ShotHolder::Card));
        assert_eq!(h.holds(image), [false, false, true, false]);
        assert_eq!(state.shots.len(), 1);
        editor_windows::on_destroyed(h.app.handle(), editor);
        assert!(state.editors.get(editor).is_none(), "editor {}", editor.0);
        assert!(state.editor_pages.get(editor).is_none());
        assert_eq!(h.holds(image), [false; 4]);
        assert!(state.shots.is_empty(), "cycle {cycle}");

        let image = 200 + cycle;
        let pin = h.pin(image);
        assert_eq!(h.holds(image), [true, false, false, false]);
        assert_eq!((state.pins.len(), state.shots.len()), (1, 1));
        pin_windows::on_window_event(h.app.handle(), pin, &WindowEvent::Destroyed);
        assert_eq!(h.holds(image), [false; 4]);
        assert!(state.pins.is_empty() && state.shots.is_empty(), "{cycle}");
    }
    assert_eq!(h.ui.count(UiMethod::OpenEditor), 10);
    assert_eq!(h.ui.count(UiMethod::OpenPin), 10);
}

#[test]
fn a_language_change_reaches_a_pin_window() {
    let h = harness(PermissionState::Granted);
    h.pin(5);
    let changes = h.window_events("pin-1", "settings:changed");
    let view = h
        .invoke(
            "settings",
            "settings_update",
            json!({"patch": {"op": "setLanguage", "value": "tr"}}),
        )
        .unwrap();
    assert_eq!(*changes.lock().unwrap(), [view]);
    let info = h.invoke("pin-1", "app_info", json!({})).unwrap();
    assert_eq!(info["locale"], json!("tr"));
    let pin = h.invoke("pin-1", "pin_open", json!({})).unwrap();
    assert_eq!(pin["title"], json!("Sabitlenmiş ekran görüntüsü"));
    assert_eq!(
        h.invoke(
            "pin-1",
            "report_frontend_error",
            json!({"code": "error.internal", "where": "pin"})
        ),
        Ok(Value::Null)
    );
}

#[test]
fn an_editor_page_picks_an_image_and_remembers_its_tool() {
    let h = harness(PermissionState::Granted);
    let id = h.open_editor(5);
    let window = h.windows["editor-1"].clone();
    let png = encoded_image(ImageFormat::Png);
    h.shell.set_image(Some(h.image_file("a.png", &png)));
    assert_eq!(pick_image(&window, json!({})), Ok(png.clone()));
    assert_eq!(h.shell.calls(), ["pick_image:editor-1"]);
    assert_eq!(
        pick_image(&h.windows["editor-2"], json!({})).unwrap_err()["code"],
        json!("not-found")
    );
    assert_eq!(
        pick_image(&h.windows["settings"], json!({})).unwrap_err()["code"],
        json!("invalid-input")
    );

    let args = json!({"toolState": {"tool": "crop", "color": "#112233", "stroke": 60}});
    assert_eq!(
        h.invoke("editor-1", "remember_tool_state", args.clone()),
        Ok(Value::Null)
    );
    let last = h.state().app_state.snapshot().last_tool.unwrap();
    assert_eq!(last.color.as_str(), "#112233");
    assert_eq!(
        code(h.invoke("settings", "remember_tool_state", args)),
        "invalid-input"
    );

    let app = h.app.handle().clone();
    h.shell
        .while_picking(move || editor_windows::on_destroyed(&app, id));
    assert_eq!(
        pick_image(&window, json!({})).unwrap_err()["code"],
        json!("not-found")
    );
    assert_eq!(h.shell.calls().len(), 2);
    h.start_capture();
    assert_eq!(h.pick_image(json!({})), Ok(png));
}

#[test]
fn the_pixels_route_serves_the_rgba_of_a_shot_until_it_is_gone() {
    let h = harness(PermissionState::Granted);
    let id = h.open_editor(5);
    let request = |uri: &str| {
        Request::builder()
            .method(Method::GET)
            .uri(uri)
            .header("origin", "tauri://localhost")
            .body(Vec::new())
            .unwrap()
    };
    let app = h.app.handle();
    let served = serve(
        app,
        "editor-1",
        &request("glintshot://localhost/shot/5/pixels"),
    );
    assert_eq!(served.status(), StatusCode::OK);
    assert_eq!(served.body(), &[7; 8]);
    assert_eq!(served.headers()["content-type"], "application/octet-stream");
    assert_eq!(served.headers()["x-glintshot-width"], "2");
    assert_eq!(served.headers()["x-glintshot-height"], "1");
    assert_eq!(served.headers()["cache-control"], "no-store");
    assert_eq!(
        served.headers()["access-control-allow-origin"],
        "tauri://localhost"
    );
    let foreign = Request::builder()
        .method(Method::GET)
        .uri("glintshot://localhost/shot/5/pixels")
        .header("origin", "https://example.com")
        .body(Vec::new())
        .unwrap();
    assert!(
        !serve(app, "editor-1", &foreign)
            .headers()
            .contains_key("access-control-allow-origin")
    );
    for uri in [
        "glintshot://localhost/shot/6/pixels",
        "glintshot://localhost/shot/5/pixels/",
        "glintshot://localhost/shot/5/pixels?x=1",
        "glintshot://localhost/shot/05x/pixels",
        "glintshot://localhost/shot//pixels",
    ] {
        assert_eq!(
            serve(app, "editor-1", &request(uri)).status(),
            StatusCode::NOT_FOUND,
            "{uri}"
        );
    }
    h.state().shots.release(ShotId(5), ShotHolder::Card);
    editor_windows::on_destroyed(app, id);
    assert_eq!(
        serve(
            app,
            "editor-1",
            &request("glintshot://localhost/shot/5/pixels")
        )
        .status(),
        StatusCode::NOT_FOUND
    );
}
