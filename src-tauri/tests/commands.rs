#![cfg(all(feature = "test-harness", unix))]
#![allow(clippy::unwrap_used, clippy::panic)]

use std::collections::BTreeMap;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use glintshot_app::app_state::{AppState, StateParts, assemble_state};
use glintshot_app::card_page::{CardPage, CardPageEvent, CardPageHold};
use glintshot_app::commands::COMMANDS;
use glintshot_app::commands::overlay::build_finished_shot;
use glintshot_app::error::ErrorCode;
use glintshot_app::paths::AppPaths;
use glintshot_app::protocol::serve;
use glintshot_app::window_manager::{StillWanted, WindowShell};
use glintshot_app::{TestDeps, build_app};
use glintshot_core::app_state::LastArea;
use glintshot_core::capture::CaptureId;
use glintshot_core::capture::controller::{CaptureMode, ControllerEvent, ToastKey};
use glintshot_core::capture::export::parse_finish_meta;
use glintshot_core::capture::mock::{MockCapturer, layout_of, monitor};
use glintshot_core::clipboard::ClipboardError;
use glintshot_core::clipboard::mock::MockClipboard;
use glintshot_core::clock::{LocalDateTime, MockClock};
use glintshot_core::fs_port::{FileStamp, FsError, FsPort};
use glintshot_core::geometry::{LogicalSize, MonitorId, MonitorLayout, PhysRect, PhysSize};
use glintshot_core::i18n::Locale;
use glintshot_core::image_ops::{ImageFormat, encode};
use glintshot_core::image_probe::MAX_IMAGE_FILE_BYTES;
use glintshot_core::settings::Platform;
use glintshot_core::shortcut::mock::MockRegistrar;
use glintshot_core::shots::{Shot, ShotHolder, ShotId, ShotInit, ShotSource};
use glintshot_core::system::mock::{
    MockAppInfo, MockAutostart, MockPermissions, MockSound, MockSystemEvents,
};
use glintshot_core::system::{Autostart, AutostartError, PermissionState};
use glintshot_core::ui_port::mock::{MockScheduler, MockUi, UiCall, UiMethod};
use glintshot_core::ui_port::{ScheduledEvent, ToastAction, UiError, UiPort};
use glintshot_platform::fs::StdFs;
use glintshot_platform::{MainThreadRunner, PlatformServices, QueuedRunner};
use serde_json::{Value, json};
use tauri::http::{HeaderMap, HeaderName, HeaderValue, Method, Request, StatusCode};
use tauri::ipc::{CallbackFn, InvokeBody, InvokeResponseBody};
use tauri::test::{
    INVOKE_KEY, MockRuntime, get_ipc_response, mock_app, mock_builder, mock_context, noop_assets,
};
use tauri::webview::InvokeRequest;
use tauri::{App, Listener, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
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
const LABELS: [&str; 6] = [
    "overlay-1",
    "overlay-2",
    "quick-card",
    "settings",
    "onboarding",
    "rogue",
];

type Hook = Mutex<Option<Box<dyn FnOnce() + Send>>>;

#[derive(Default)]
struct MockShell {
    calls: Mutex<Vec<String>>,
    folder: Mutex<Option<PathBuf>>,
    image: Mutex<Option<PathBuf>>,
    before_dialog: Hook,
    while_picking: Hook,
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
}

#[derive(Default)]
struct HookedFs {
    while_reading: Hook,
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

struct Harness {
    app: App<MockRuntime>,
    fs: Arc<HookedFs>,
    clock: Arc<MockClock>,
    windows: BTreeMap<&'static str, WebviewWindow<MockRuntime>>,
    ui: Arc<MockUi>,
    shell: Arc<MockShell>,
    permissions: Arc<MockPermissions>,
    autostart: Arc<MockAutostart>,
    clipboard: Arc<MockClipboard>,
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
    let scheduler = Arc::new(MockScheduler::new());
    let state = assemble_state(StateParts {
        services: PlatformServices {
            capturer: Arc::new(MockCapturer::new(layout)),
            clipboard: clipboard.clone(),
            permissions: permissions.clone(),
            app_info: Arc::new(MockAppInfo::new(1)),
            system_events: Arc::new(MockSystemEvents::default()),
            sound: Arc::new(MockSound::default()),
            clock: clock.clone(),
            fs: fs.clone(),
        },
        runner: inline_runner(),
        ui: ui.clone(),
        scheduler: scheduler.clone(),
        registrar: Arc::new(MockRegistrar::new()),
        autostart: autostart.clone(),
        enrich_layout: Arc::new(|_| {}),
        paths,
        platform: Platform::MacOs,
        system_locale: Some("en-US".to_owned()),
    })
    .unwrap();
    let shell = Arc::new(MockShell::default());
    let app = build_app(mock_builder(), Some(TestDeps { state }))
        .manage(shell.clone() as Arc<dyn WindowShell>)
        .build(context)
        .unwrap();
    let windows = LABELS
        .into_iter()
        .map(|label| {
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
        permissions,
        autostart,
        clipboard,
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
    get_ipc_response(
        window,
        InvokeRequest {
            cmd: cmd.into(),
            callback: CallbackFn(0),
            error: CallbackFn(1),
            url: "tauri://localhost".parse().unwrap(),
            body,
            headers,
            invoke_key: INVOKE_KEY.to_string(),
        },
    )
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
    let allowed: [(&str, &[&str]); 5] = [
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
    for cmd in COMMANDS {
        assert!(
            matches!(h.invoke("rogue", cmd, json!({})), Err(Value::String(_))),
            "rogue {cmd}"
        );
    }
    for plugin_cmd in [
        "plugin:dialog|open",
        "plugin:autostart|enable",
        "plugin:global-shortcut|register",
        "plugin:window|close",
    ] {
        assert!(
            matches!(
                h.invoke("settings", plugin_cmd, json!({})),
                Err(Value::String(_))
            ),
            "{plugin_cmd}"
        );
    }
}

#[test]
fn every_design_command_is_registered() {
    let h = harness(PermissionState::Granted);
    assert_eq!(COMMANDS.len(), 24);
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
        (
            "overlay-1",
            "insert_image_pick",
            json!({"path": "/etc/passwd"}),
            "dialog-cancelled",
        ),
        (
            "overlay-1",
            "remember_tool_state",
            json!({"toolState": {"tool": "laser", "color": "#112233", "stroke": "thin"}}),
            "invalid-input",
        ),
        (
            "overlay-1",
            "remember_tool_state",
            json!({"toolState": {"tool": null, "color": "red", "stroke": "thin"}}),
            "invalid-input",
        ),
        (
            "overlay-1",
            "remember_tool_state",
            json!({"toolState": {"tool": null, "color": "#112233", "stroke": "huge"}}),
            "invalid-input",
        ),
        (
            "overlay-1",
            "remember_tool_state",
            json!({"toolState": {"tool": null, "color": "#112233", "stroke": "thin", "path": "../../etc/passwd"}}),
            "invalid-input",
        ),
        (
            "settings",
            "remember_tool_state",
            json!({"toolState": {"tool": null, "color": "#112233", "stroke": "thin"}}),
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
    assert_eq!(outcome, json!({"shotId": shot}));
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

#[test]
fn overlay_finish_records_only_an_in_range_export_time() {
    let times = ExportTimes::default();
    tracing::subscriber::set_global_default(tracing_subscriber::registry().with(times.clone()))
        .unwrap();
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
    let seen = times.0.lock().unwrap().clone();
    assert_eq!(seen.iter().filter(|ms| **ms == 4321).count(), 1);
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
    let served = serve(app, &request(Method::GET, "glintshot://localhost/shot/5"));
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
            serve(app, &request(method, uri)).status(),
            expected,
            "{uri}"
        );
    }

    let unmanaged = mock_app();
    let response = serve(
        unmanaged.handle(),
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
    let args = json!({"toolState": {"tool": "arrow", "color": "#112233", "stroke": "thick"}});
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
    let args = json!({"toolState": {"tool": "arrow", "color": "#112233", "stroke": "thick"}});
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
    assert_eq!(h.shell.calls(), ["retitle"]);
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
    assert_eq!(h.shell.calls(), ["retitle"]);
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
    assert!(!flags.hotkey_failed.load(Ordering::SeqCst));
}
