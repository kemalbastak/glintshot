use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::channel;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use glintshot_core::capture::CaptureId;
use glintshot_core::capture::controller::{CaptureIntent, CloseReason, OverlayMode};
use glintshot_core::capture::frame_cache::FrameMeta;
use glintshot_core::capture::window_list::WindowTarget;
use glintshot_core::editor::EditorEntry;
use glintshot_core::errors::PlatformError;
use glintshot_core::geometry::{
    DesktopRect, DesktopSpace, LogicalRect, LogicalSize, MonitorId, MonitorInfo, MonitorLayout,
    TopologyDiff, monitor_at_desktop, overlay_window_frame, place_quick_card,
};
use glintshot_core::pin::{PinEntry, PinId, PinMenuItem};
use glintshot_core::quick_card::{CARD_MARGIN, CARD_SIZE, QuickCardView};
use glintshot_core::settings::{Platform, Settings};
use glintshot_core::shots::{EditorId, Shot, ShotId};
use glintshot_core::tray_model::SettingsTab;
use glintshot_core::ui_port::{ShelfFrame, ShelfOpen, ToastId, ToastSpec, UiError, UiPort};
use glintshot_platform::{MainThreadRunner, current_platform, on_main};
use tauri::window::Color;
use tauri::{
    AppHandle, Manager, Runtime, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent,
};
use tauri_plugin_dialog::{DialogExt, FilePath};

use crate::card_page::{CardPage, CardPageEvent, CardPageHold, EmptyPage};
use crate::dto::{
    CaptureBeginEvent, CaptureEndEvent, CaptureReadingEvent, FrameMetaView, MonitorView,
    QuickCardHideEvent, ShowTabEvent, ToastHideEvent, ToastView, ToolDefaultsView,
    capture_intent_name, close_reason_name, overlay_mode_name, platform_name, windows_on,
};
use crate::editor_windows::{
    EDITOR_PREFIX, editor_label, editor_window_size, on_close_requested, on_destroyed,
};
use crate::events::{EventName, emit_to};
use crate::main_thread::TauriMainThread;
use crate::navigation::{editor_guard, pin_guard};
use crate::overlay_renewal::{OverlayRenewal, RENEWAL_DELAY, RenewalTicket};
use crate::pin_windows::{
    NativePins, PIN_TITLE_KEY, PinSurface, pin_id, pin_label, pin_window_config,
};
use crate::scheduler::run_blocking;
use crate::shelf_window::ShelfWindow;
use crate::{app_menu, managed_state, pin_windows, platform, tray};

pub const QUICK_CARD_LABEL: &str = "quick-card";
pub const SETTINGS_LABEL: &str = "settings";
pub const ONBOARDING_LABEL: &str = "onboarding";
const OVERLAY_PREFIX: &str = "overlay-";
const DOCK_WINDOWS: [&str; 2] = [SETTINGS_LABEL, ONBOARDING_LABEL];
pub(crate) const WINDOW_TITLE: &str = "Glintshot";
pub(crate) const IMAGE_FILTER: &str = "PNG, JPEG, WebP";
pub(crate) const IMAGE_EXTENSIONS: [&str; 4] = ["png", "jpg", "jpeg", "webp"];
type FileFilter = (&'static str, &'static [&'static str]);
const EDITOR_URL: &str = "windows/editor/index.html";
const PIN_URL: &str = "windows/pin/index.html";
const SURFACE_CANVAS: Color = Color(0x14, 0x15, 0x19, 0xff);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverlayShowStrategy {
    AlphaFade,
    ShowAfterPaint,
}

pub const OVERLAY_SHOW_STRATEGY: OverlayShowStrategy = OverlayShowStrategy::AlphaFade;
pub const OVERLAY_READY_TIMEOUT: Duration = Duration::from_secs(1);
const WINDOW_DESTROY_TIMEOUT: Duration = Duration::from_secs(2);

pub trait WindowShell: Send + Sync {
    fn overlay_ready(&self, monitor: MonitorId);
    fn quick_card_ready(&self) -> Result<(), UiError>;
    fn quick_card_emptied(&self);
    fn hold_quick_card(&self) -> CardPageHold;
    fn resize_quick_card(&self, size: LogicalSize) -> Result<(), UiError>;
    fn ensure_overlays(&self, layout: &MonitorLayout) -> Result<(), UiError>;
    fn close_onboarding(&self) -> Result<(), UiError>;
    fn retitle(&self) -> Result<(), UiError>;
    fn rebuild_app_menu(&self) -> Result<(), UiError>;
    fn pick_folder(&self) -> Result<Option<PathBuf>, UiError>;
    fn pick_image(&self, owner: &str, wanted: StillWanted) -> Result<Option<PathBuf>, UiError>;
    fn pick_app(&self, owner: &str) -> Result<Option<PathBuf>, UiError>;
    fn window_frame(&self, label: &str, space: DesktopSpace) -> Result<DesktopRect, UiError>;
    fn drag_pin(&self, id: PinId) -> Result<(), UiError>;
    fn zoom_pin(&self, id: PinId, rescale: RescalePin) -> Result<Option<PinEntry>, UiError>;
    fn show_pin_menu(&self, id: PinId, items: &[PinMenuItem]) -> Result<(), UiError>;
}

pub type StillWanted = Box<dyn FnOnce() -> bool + Send>;
pub type RescalePin = Box<dyn FnOnce() -> Option<PinEntry> + Send>;

#[derive(Debug, Default)]
pub struct OverlayReadiness {
    ready: Mutex<BTreeSet<MonitorId>>,
    changed: Condvar,
}

impl OverlayReadiness {
    fn ready(&self) -> MutexGuard<'_, BTreeSet<MonitorId>> {
        self.ready.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn mark(&self, monitor: MonitorId) {
        self.ready().insert(monitor);
        self.changed.notify_all();
    }

    pub fn reset(&self, monitor: MonitorId) {
        self.ready().remove(&monitor);
    }

    pub fn wait(&self, monitor: MonitorId, timeout: Duration) -> bool {
        let guard = self.ready();
        let (guard, _) = self
            .changed
            .wait_timeout_while(guard, timeout, |ready| !ready.contains(&monitor))
            .unwrap_or_else(PoisonError::into_inner);
        guard.contains(&monitor)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CardWindowConfig {
    pub focusable: bool,
    pub focused: bool,
    pub accept_first_mouse: bool,
    pub visible: bool,
    pub always_on_top: bool,
    pub content_protected: bool,
    pub decorations: bool,
    pub skip_taskbar: bool,
}

pub fn card_window_config() -> CardWindowConfig {
    CardWindowConfig {
        focusable: false,
        focused: false,
        accept_first_mouse: true,
        visible: false,
        always_on_top: true,
        content_protected: true,
        decorations: false,
        skip_taskbar: true,
    }
}

pub fn overlay_label(id: MonitorId) -> String {
    format!("{OVERLAY_PREFIX}{}", id.0)
}

pub fn monitor_under_cursor(
    layout: &MonitorLayout,
    x: f64,
    y: f64,
    platform: Platform,
) -> Option<MonitorId> {
    match platform {
        Platform::MacOs => {
            let primary = layout.monitors().iter().find(|m| m.is_primary)?;
            let scale = primary.scale.get();
            monitor_at_desktop(layout, x / scale, y / scale, DesktopSpace::Points)
        }
        Platform::Windows => monitor_at_desktop(layout, x, y, DesktopSpace::Pixels),
    }
}

struct DockWindow {
    label: &'static str,
    url: &'static str,
    title_key: &'static str,
    size: LogicalSize,
    min_size: Option<LogicalSize>,
}

const TITLE_BAR_HEIGHT: f64 = 32.0;

impl DockWindow {
    fn fitted(&self, work_area: Option<LogicalRect>) -> (LogicalSize, Option<LogicalSize>) {
        let fit = |size: LogicalSize| match work_area {
            Some(area) => fit_centred(size, area),
            None => size,
        };
        (fit(self.size), self.min_size.map(fit))
    }
}

fn fit_centred(content: LogicalSize, work_area: LogicalRect) -> LogicalSize {
    LogicalSize {
        width: content.width.min(work_area.width),
        height: content
            .height
            .min(work_area.height - 2.0 * TITLE_BAR_HEIGHT),
    }
}

const SETTINGS_WINDOW: DockWindow = DockWindow {
    label: SETTINGS_LABEL,
    url: "windows/settings/index.html",
    title_key: "window.settings",
    size: LogicalSize {
        width: 880.0,
        height: 740.0,
    },
    min_size: Some(LogicalSize {
        width: 720.0,
        height: 560.0,
    }),
};

const ONBOARDING_WINDOW: DockWindow = DockWindow {
    label: ONBOARDING_LABEL,
    url: "windows/onboarding/index.html",
    title_key: "window.onboarding",
    size: LogicalSize {
        width: 520.0,
        height: 560.0,
    },
    min_size: None,
};

#[derive(Debug, Default)]
struct CardPlacement {
    shot: Option<ShotId>,
    monitor: Option<MonitorInfo>,
    requested: Option<MonitorInfo>,
}

impl CardPlacement {
    fn move_to(&mut self, monitor: MonitorInfo) {
        self.requested = Some(monitor.clone());
        self.monitor = Some(monitor);
    }

    fn request(&mut self, monitor: Option<MonitorInfo>) {
        if monitor.is_some() || self.monitor.is_none() {
            self.requested = monitor;
        }
    }

    fn present(&mut self, primary: Option<MonitorInfo>) -> Option<MonitorInfo> {
        let shown = self.monitor.take();
        self.monitor = shown.or_else(|| self.requested.clone()).or(primary);
        self.monitor.clone()
    }

    fn hidden(&mut self) {
        self.monitor = None;
    }
}

pub struct WindowManager<R: Runtime> {
    app: AppHandle<R>,
    runner: TauriMainThread,
    card: Mutex<CardPlacement>,
    card_page: Arc<Mutex<CardPage>>,
    readiness: OverlayReadiness,
    renewal: OverlayRenewal,
    dismiss: DismissWindow<R>,
    pins: Arc<dyn PinSurface<R>>,
    pub(crate) shelf: ShelfWindow<R>,
}

type DismissWindow<R> = Arc<dyn Fn(&WebviewWindow<R>) -> Result<(), UiError> + Send + Sync>;

pub(crate) fn tauri_failed(operation: &'static str) -> impl FnOnce(tauri::Error) -> UiError {
    move |error| {
        tracing::warn!(code = "window_failed", operation, error = %error);
        UiError::Tauri { operation }
    }
}

pub(crate) fn main_failed(operation: &'static str) -> impl FnOnce(PlatformError) -> UiError {
    move |error| {
        tracing::warn!(code = "main_thread_failed", operation, error = %error);
        UiError::Tauri { operation }
    }
}

pub(crate) fn missing(label: String) -> UiError {
    UiError::WindowMissing { label }
}

fn app_filter(platform: Platform) -> FileFilter {
    match platform {
        Platform::MacOs => ("*.app", &["app"]),
        Platform::Windows => ("*.exe", &["exe"]),
    }
}

pub(crate) fn chosen_path(
    operation: &'static str,
    chosen: Option<FilePath>,
) -> Result<Option<PathBuf>, UiError> {
    chosen
        .map(FilePath::into_path)
        .transpose()
        .map_err(|error| {
            tracing::warn!(code = "file_dialog_failed", operation, error = %error);
            UiError::Tauri { operation }
        })
}

type Answer<T> = Box<dyn FnOnce(T) + Send>;

pub(crate) fn ask_on_main<T: Send + 'static>(
    runner: &dyn MainThreadRunner,
    operation: &'static str,
    wanted: StillWanted,
    ask: impl FnOnce(Answer<T>) -> Result<(), UiError> + Send + 'static,
) -> Result<Option<T>, UiError> {
    let (answered, answer) = channel();
    let asked = on_main(runner, operation, move || {
        if !wanted() {
            return Ok(false);
        }
        ask(Box::new(move |value| {
            if answered.send(value).is_err() {
                tracing::warn!(code = "dialog_answered_late", operation);
            }
        }))?;
        Ok(true)
    })
    .map_err(main_failed(operation))??;
    if !asked {
        return Ok(None);
    }
    answer.recv().map(Some).map_err(|error| {
        tracing::warn!(code = "dialog_unanswered", operation, error = %error);
        UiError::Tauri { operation }
    })
}

fn destroy_and_wait<R: Runtime>(window: &WebviewWindow<R>) -> Result<(), UiError> {
    let (destroyed, gone) = channel();
    window.on_window_event(move |event| {
        if let WindowEvent::Destroyed = event
            && destroyed.send(()).is_err()
        {
            tracing::warn!(code = "window_destroyed_late");
        }
    });
    window.destroy().map_err(tauri_failed("destroy_window"))?;
    gone.recv_timeout(WINDOW_DESTROY_TIMEOUT).map_err(|error| {
        tracing::warn!(code = "destroy_window_timeout", label = window.label(), error = %error);
        UiError::Tauri {
            operation: "destroy_window",
        }
    })
}

pub(crate) fn primary_monitor(layout: &MonitorLayout) -> Option<&MonitorInfo> {
    let monitors = layout.monitors();
    monitors
        .iter()
        .find(|m| m.is_primary)
        .or_else(|| monitors.first())
}

impl<R: Runtime> WindowManager<R> {
    pub fn new(app: AppHandle<R>) -> Self {
        let runner = TauriMainThread::new(app.clone());
        Self {
            shelf: ShelfWindow::new(app.clone()),
            app,
            runner,
            card: Mutex::new(CardPlacement::default()),
            card_page: Arc::default(),
            readiness: OverlayReadiness::default(),
            renewal: OverlayRenewal::default(),
            dismiss: Arc::new(platform::dismiss_overlay),
            pins: Arc::new(NativePins),
        }
    }

    fn pin_window(&self, id: PinId) -> Result<WebviewWindow<R>, UiError> {
        let label = pin_label(id);
        self.window(&label).ok_or_else(|| missing(label))
    }

    fn close_pin_window(&self, window: WebviewWindow<R>) -> Result<(), UiError> {
        let pins = Arc::clone(&self.pins);
        self.on_main("close_pin", move || {
            if let Err(error) = pins.end_sheet(&window) {
                tracing::warn!(code = "pin_end_sheet_failed", error = %error);
            }
            window.destroy().map_err(tauri_failed("destroy_pin"))
        })
    }

    fn card(&self) -> MutexGuard<'_, CardPlacement> {
        self.card.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn card_page(&self) -> MutexGuard<'_, CardPage> {
        self.card_page
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn post_to_card_page(&self, event: CardPageEvent) -> Result<(), UiError> {
        let mut page = self.card_page();
        match page.post(event) {
            Some(deliverable) => self.emit_to_card_page(&deliverable),
            None => Ok(()),
        }
    }

    fn emit_to_card_page(&self, event: &CardPageEvent) -> Result<(), UiError> {
        let app = &self.app;
        match event {
            CardPageEvent::ShowCard(view) => {
                emit_to(app, QUICK_CARD_LABEL, EventName::QuickCardShow, view)
            }
            CardPageEvent::HideCard(shot) => emit_to(
                app,
                QUICK_CARD_LABEL,
                EventName::QuickCardHide,
                &QuickCardHideEvent { shot_id: shot.0 },
            ),
            CardPageEvent::ShowToast(spec) => emit_to(
                app,
                QUICK_CARD_LABEL,
                EventName::ToastShow,
                &ToastView::from(spec),
            ),
            CardPageEvent::HideToast(id) => emit_to(
                app,
                QUICK_CARD_LABEL,
                EventName::ToastHide,
                &ToastHideEvent { id: id.0 },
            ),
        }
    }

    fn on_main<T: Send + 'static>(
        &self,
        op: &'static str,
        f: impl FnOnce() -> Result<T, UiError> + Send + 'static,
    ) -> Result<T, UiError> {
        on_main(&self.runner, op, f).map_err(main_failed(op))?
    }

    fn window(&self, label: &str) -> Option<WebviewWindow<R>> {
        self.app.get_webview_window(label)
    }

    fn translate(&self, key: &str) -> String {
        managed_state(&self.app).map_or_else(
            || key.to_owned(),
            |state| {
                state
                    .translator
                    .read()
                    .unwrap_or_else(PoisonError::into_inner)
                    .t(key)
            },
        )
    }

    fn tool_defaults(&self) -> ToolDefaultsView {
        match managed_state(&self.app) {
            Some(state) => state.tool_defaults(),
            None => {
                ToolDefaultsView::new(&Settings::defaults(current_platform(), Path::new("")), None)
            }
        }
    }

    fn create_overlay(&self, monitor: &MonitorInfo) -> Result<WebviewWindow<R>, UiError> {
        self.readiness.reset(monitor.id);
        let rect = overlay_window_frame(monitor);
        let window = WebviewWindowBuilder::new(
            &self.app,
            overlay_label(monitor.id),
            WebviewUrl::App("windows/overlay/index.html".into()),
        )
        .title(WINDOW_TITLE)
        .position(rect.x, rect.y)
        .inner_size(rect.width, rect.height)
        .decorations(false)
        .transparent(true)
        .resizable(false)
        .maximizable(false)
        .shadow(false)
        .visible(false)
        .focused(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .visible_on_all_workspaces(true)
        .content_protected(true)
        .build()
        .map_err(tauri_failed("create_overlay"))?;
        let target = window.clone();
        self.on_main("overlay_policy", move || {
            platform::apply_overlay_policy(&target)
        })?;
        Ok(window)
    }

    fn overlay(&self, monitor: &MonitorInfo) -> Result<WebviewWindow<R>, UiError> {
        match self.window(&overlay_label(monitor.id)) {
            Some(window) => Ok(window),
            None => self.create_overlay(monitor),
        }
    }

    fn overlays(&self) -> Vec<WebviewWindow<R>> {
        self.app
            .webview_windows()
            .into_iter()
            .filter(|(label, _)| label.starts_with(OVERLAY_PREFIX))
            .map(|(_, window)| window)
            .collect()
    }

    fn put_away(&self, op: &'static str, overlays: Vec<WebviewWindow<R>>) -> Result<(), UiError> {
        let dismiss = Arc::clone(&self.dismiss);
        self.on_main(op, move || {
            for window in &overlays {
                dismiss(window)?;
                platform::hide_window(window, "hide_overlay")?;
            }
            Ok(())
        })
    }

    pub fn ensure_overlays(&self, layout: &MonitorLayout) -> Result<(), UiError> {
        let _windows = self.renewal.hold_windows();
        for monitor in layout.monitors() {
            self.overlay(monitor)?;
        }
        Ok(())
    }

    fn schedule_renewal(&self, op: &'static str, renew: impl FnOnce(&Self) + Send + 'static) {
        let app = self.app.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(RENEWAL_DELAY).await;
            run_blocking(op, move || {
                if let Some(manager) = app.try_state::<Arc<WindowManager<R>>>() {
                    renew(&manager);
                }
            });
        });
    }

    fn schedule_overlay_renewal(&self) {
        if let Some(ticket) = self.renewal.ticket() {
            self.schedule_renewal("renew_overlays", move |manager| {
                manager.renew_overlays(ticket);
            });
        }
    }

    fn renew_quick_card(&self, empty: EmptyPage) {
        let _windows = self.renewal.hold_windows();
        if self.overlays().is_empty() || !self.card_page().begin_renewal(empty) {
            return;
        }
        let renewed = self.replace_quick_card();
        self.card_page().end_renewal();
        if let Err(error) = renewed {
            tracing::warn!(code = "renew_quick_card_failed", error = %error);
        }
    }

    fn replace_quick_card(&self) -> Result<(), UiError> {
        if let Some(window) = self.window(QUICK_CARD_LABEL)
            && let Err(error) = destroy_and_wait(&window)
        {
            if self.window(QUICK_CARD_LABEL).is_some() {
                self.open_card_page()?;
            }
            return Err(error);
        }
        self.create_quick_card().map(|_| ())
    }

    fn renew_overlays(&self, ticket: RenewalTicket) {
        let Some(state) = managed_state(&self.app) else {
            return;
        };
        self.renewal.redeem(ticket, || {
            for monitor in state.driver.layout().monitors() {
                if let Err(error) = self.renew_overlay(monitor) {
                    tracing::warn!(
                        code = "renew_overlay_failed",
                        monitor = monitor.id.0,
                        error = %error
                    );
                }
            }
        });
    }

    fn renew_overlay(&self, monitor: &MonitorInfo) -> Result<(), UiError> {
        self.ensure_quick_card()?;
        if let Some(window) = self.window(&overlay_label(monitor.id)) {
            self.put_away("renew_overlay", vec![window.clone()])?;
            destroy_and_wait(&window)?;
        }
        self.create_overlay(monitor).map(|_| ())
    }

    fn quick_card(&self) -> Result<WebviewWindow<R>, UiError> {
        match self.window(QUICK_CARD_LABEL) {
            Some(window) => Ok(window),
            None => self.create_quick_card(),
        }
    }

    fn create_quick_card(&self) -> Result<WebviewWindow<R>, UiError> {
        let config = card_window_config();
        self.card_page().restart();
        let window = WebviewWindowBuilder::new(
            &self.app,
            QUICK_CARD_LABEL,
            WebviewUrl::App("windows/quick-card/index.html".into()),
        )
        .title(WINDOW_TITLE)
        .inner_size(CARD_SIZE.width, CARD_SIZE.height)
        .resizable(false)
        .transparent(true)
        .shadow(false)
        .focusable(config.focusable)
        .focused(config.focused)
        .accept_first_mouse(config.accept_first_mouse)
        .visible(config.visible)
        .always_on_top(config.always_on_top)
        .content_protected(config.content_protected)
        .decorations(config.decorations)
        .skip_taskbar(config.skip_taskbar)
        .build()
        .map_err(tauri_failed("create_quick_card"))?;
        let target = window.clone();
        self.on_main("card_policy", move || platform::apply_card_policy(&target))?;
        Ok(window)
    }

    fn pick_file(
        &self,
        operation: &'static str,
        owner: &str,
        wanted: StillWanted,
        (name, extensions): FileFilter,
    ) -> Result<Option<PathBuf>, UiError> {
        let app = self.app.clone();
        let label = owner.to_owned();
        let chosen = ask_on_main(&self.runner, operation, wanted, move |answer| {
            let parent = app
                .get_webview_window(&label)
                .ok_or_else(|| missing(label))?;
            app.dialog()
                .file()
                .set_parent(&parent)
                .add_filter(name, extensions)
                .pick_file(answer);
            Ok(())
        })?;
        chosen_path(operation, chosen.flatten())
    }

    pub fn ensure_shelf(&self) -> Result<(), UiError> {
        self.shelf.ensure()
    }

    pub fn shelf_visible(&self) -> bool {
        self.shelf.is_visible()
    }

    pub fn ensure_quick_card(&self) -> Result<(), UiError> {
        self.quick_card().map(|_| ())
    }

    fn open_dock_window(&self, spec: &DockWindow, url: &str) -> Result<(), UiError> {
        let window = match self.window(spec.label) {
            Some(window) => window,
            None => {
                let (size, min_size) = spec.fitted(self.primary_work_area());
                let mut builder =
                    WebviewWindowBuilder::new(&self.app, spec.label, WebviewUrl::App(url.into()))
                        .title(self.translate(spec.title_key))
                        .inner_size(size.width, size.height)
                        .center()
                        .content_protected(true)
                        .visible(false);
                if let Some(min) = min_size {
                    builder = builder.min_inner_size(min.width, min.height);
                }
                let window = builder.build().map_err(tauri_failed("create_window"))?;
                let app = self.app.clone();
                let label = spec.label;
                window.on_window_event(move |event| {
                    if label == SETTINGS_LABEL {
                        on_settings_window_event(&app, event);
                    }
                    if let WindowEvent::Destroyed = event {
                        sync_dock(&app, label);
                    }
                });
                window
            }
        };
        platform::set_dock_visible(&self.app, true);
        window.show().map_err(tauri_failed("show_window"))?;
        platform::keep_out_of_captures(&window);
        window.set_focus().map_err(tauri_failed("focus_window"))
    }

    pub fn open_settings(&self, tab: SettingsTab) -> Result<(), UiError> {
        if self.window(SETTINGS_LABEL).is_some() {
            let event = ShowTabEvent { tab: tab.as_str() };
            if let Err(error) = emit_to(
                &self.app,
                SETTINGS_LABEL,
                EventName::SettingsShowTab,
                &event,
            ) {
                tracing::warn!(code = "settings_show_tab_failed", error = %error);
            }
        }
        self.open_dock_window(&SETTINGS_WINDOW, &settings_url(tab))
    }

    pub fn close_onboarding(&self) -> Result<(), UiError> {
        match self.window(ONBOARDING_LABEL) {
            Some(window) => window.close().map_err(tauri_failed("close_onboarding")),
            None => Ok(()),
        }
    }

    fn primary_monitor(&self) -> Option<MonitorInfo> {
        let state = managed_state(&self.app)?;
        primary_monitor(&state.driver.layout()).cloned()
    }

    fn primary_work_area(&self) -> Option<LogicalRect> {
        self.primary_monitor().as_ref().map(usable_area)
    }

    fn frame_card(
        &self,
        monitor: MonitorInfo,
        size: LogicalSize,
        order_front: bool,
    ) -> Result<(), UiError> {
        let window = self.quick_card()?;
        let rect = place_quick_card(usable_area(&monitor), size, CARD_MARGIN);
        self.on_main("frame_quick_card", move || {
            platform::set_frame_exact(&window, rect, &monitor)?;
            if order_front {
                platform::order_front_regardless(&window)?;
            }
            Ok(())
        })
    }

    fn open_card_page(&self) -> Result<(), UiError> {
        let mut page = self.card_page();
        page.open()
            .iter()
            .map(|event| self.emit_to_card_page(event))
            .fold(Ok(()), Result::and)
    }

    pub fn resize_quick_card(&self, size: LogicalSize) -> Result<(), UiError> {
        self.card_page().laid_out();
        let primary = self.primary_monitor();
        let monitor = self
            .card()
            .present(primary)
            .ok_or_else(|| missing(QUICK_CARD_LABEL.to_owned()))?;
        self.frame_card(monitor, size, true)
    }

    fn hide_card_window(&self, op: &'static str, window: WebviewWindow<R>) -> Result<(), UiError> {
        self.card().hidden();
        self.on_main(op, move || {
            platform::hide_window(&window, "hide_quick_card")
        })
    }
}

fn usable_area(monitor: &MonitorInfo) -> LogicalRect {
    monitor.work_area.unwrap_or(monitor.logical)
}

fn is_dock_window(label: &str) -> bool {
    DOCK_WINDOWS.contains(&label) || label.starts_with(EDITOR_PREFIX)
}

pub fn needs_dock<'a>(open: impl IntoIterator<Item = &'a str>, closing: &str) -> bool {
    open.into_iter()
        .filter(|label| *label != closing)
        .any(is_dock_window)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DockWindows {
    Closed,
    Minimized,
    Shown,
}

impl DockWindows {
    fn from_minimized(minimized: &[bool]) -> Self {
        if minimized.is_empty() {
            Self::Closed
        } else if minimized.iter().all(|is_minimized| *is_minimized) {
            Self::Minimized
        } else {
            Self::Shown
        }
    }
}

fn open_dock_windows<R: Runtime>(app: &AppHandle<R>) -> Vec<WebviewWindow<R>> {
    let mut windows = app.webview_windows();
    windows.retain(|label, _| is_dock_window(label));
    windows.into_values().collect()
}

pub(crate) fn dock_windows<R: Runtime>(app: &AppHandle<R>) -> DockWindows {
    let is_minimized = |window: &WebviewWindow<R>| {
        window.is_minimized().unwrap_or_else(|error| {
            tracing::warn!(code = "window_minimized_failed", error = %error);
            false
        })
    };
    let minimized: Vec<bool> = open_dock_windows(app).iter().map(is_minimized).collect();
    DockWindows::from_minimized(&minimized)
}

pub(crate) fn restore_dock_windows<R: Runtime>(app: &AppHandle<R>) {
    for window in open_dock_windows(app) {
        if let Err(error) = window.unminimize().and_then(|()| window.set_focus()) {
            tracing::warn!(code = "restore_window_failed", error = %error);
        }
    }
}

pub(crate) fn sync_dock<R: Runtime>(app: &AppHandle<R>, closing: &str) {
    let windows = app.webview_windows();
    let visible = needs_dock(windows.keys().map(String::as_str), closing);
    platform::set_dock_visible(app, visible);
}

fn settings_url(tab: SettingsTab) -> String {
    match tab {
        SettingsTab::General => SETTINGS_WINDOW.url.to_owned(),
        SettingsTab::Shortcuts
        | SettingsTab::Editor
        | SettingsTab::Clipboard
        | SettingsTab::About => format!("{}#{}", SETTINGS_WINDOW.url, tab.as_str()),
    }
}

pub fn on_settings_window_event<R: Runtime>(app: &AppHandle<R>, event: &WindowEvent) {
    let Some(state) = managed_state(app) else {
        return;
    };
    let recording = &state.flags.shortcut_recording;
    match event {
        WindowEvent::Focused(false) | WindowEvent::Destroyed => recording.window_left(),
        WindowEvent::Focused(true) => recording.window_focused(),
        _ => {}
    }
}

pub fn open_settings_from<R: Runtime>(app: &AppHandle<R>, tab: SettingsTab) {
    let opened = match app.try_state::<Arc<WindowManager<R>>>() {
        Some(manager) => manager.open_settings(tab),
        None => WindowManager::new(app.clone()).open_settings(tab),
    };
    if let Err(error) = opened {
        tracing::warn!(code = "open_settings_failed", error = %error);
    }
}

impl<R: Runtime> UiPort for WindowManager<R> {
    fn quick_card_visible(&self) -> bool {
        self.window(QUICK_CARD_LABEL).is_some_and(|window| {
            window.is_visible().unwrap_or_else(|error| {
                tracing::warn!(code = "card_visibility_failed", error = %error);
                false
            })
        })
    }

    fn hide_quick_card(&self) -> Result<(), UiError> {
        match self.window(QUICK_CARD_LABEL) {
            Some(window) => self.hide_card_window("hide_quick_card", window),
            None => Ok(()),
        }
    }

    fn present_overlays(
        &self,
        capture: CaptureId,
        mode: OverlayMode,
        intent: CaptureIntent,
        frames: &[FrameMeta],
        windows: &[WindowTarget],
        layout: &MonitorLayout,
    ) -> Result<(), UiError> {
        let cursor = self.cursor_monitor(layout);
        let tools = self.tool_defaults();
        let platform_label = platform_name(current_platform());
        let _windows = self.renewal.begin_capture();
        for meta in frames {
            let monitor = layout
                .get(meta.monitor)
                .ok_or_else(|| missing(overlay_label(meta.monitor)))?;
            let window = self.overlay(monitor)?;
            if !self.readiness.wait(monitor.id, OVERLAY_READY_TIMEOUT) {
                tracing::warn!(code = "overlay_ready_timeout", monitor = monitor.id.0);
            }
            let rect = overlay_window_frame(monitor);
            let target = window.clone();
            let on = monitor.clone();
            self.on_main("present_overlay", move || {
                platform::set_frame_exact(&target, rect, &on)?;
                match OVERLAY_SHOW_STRATEGY {
                    OverlayShowStrategy::AlphaFade => {
                        platform::set_alpha(&target, 0.0)?;
                        platform::order_front_regardless(&target)
                    }
                    OverlayShowStrategy::ShowAfterPaint => Ok(()),
                }
            })?;
            let event = CaptureBeginEvent {
                capture_id: capture.0,
                monitor: MonitorView::from(monitor),
                frame: FrameMetaView::from(meta),
                tools: tools.clone(),
                platform: platform_label,
                cursor_here: cursor == Some(monitor.id),
                mode: overlay_mode_name(mode),
                intent: capture_intent_name(intent),
                windows: windows_on(monitor.id, windows),
            };
            emit_to(&self.app, window.label(), EventName::CaptureBegin, &event)?;
        }
        Ok(())
    }

    fn reveal_overlay(&self, monitor: MonitorId, focus: bool) -> Result<(), UiError> {
        let label = overlay_label(monitor);
        let window = self.window(&label).ok_or_else(|| missing(label))?;
        self.on_main("reveal_overlay", move || {
            if OVERLAY_SHOW_STRATEGY == OverlayShowStrategy::ShowAfterPaint {
                platform::order_front_regardless(&window)?;
            }
            platform::set_alpha(&window, 1.0)?;
            if focus {
                platform::focus_window(&window, "focus_overlay")?;
            }
            Ok(())
        })
    }

    fn overlays_reading(&self, capture: CaptureId) -> Result<(), UiError> {
        let reading = CaptureReadingEvent {
            capture_id: capture.0,
        };
        for overlay in self.overlays() {
            emit_to(
                &self.app,
                overlay.label(),
                EventName::CaptureReading,
                &reading,
            )?;
        }
        Ok(())
    }

    fn close_overlays(&self, capture: CaptureId, reason: &CloseReason) -> Result<(), UiError> {
        self.schedule_overlay_renewal();
        let overlays = self.overlays();
        let labels: Vec<String> = overlays.iter().map(|w| w.label().to_owned()).collect();
        self.put_away("close_overlays", overlays)?;
        let end = CaptureEndEvent {
            capture_id: capture.0,
            reason: close_reason_name(reason),
        };
        for label in &labels {
            emit_to(&self.app, label, EventName::CaptureEnd, &end)?;
        }
        Ok(())
    }

    fn rebuild_overlays(&self, layout: &MonitorLayout, diff: &TopologyDiff) -> Result<(), UiError> {
        let _windows = self.renewal.hold_windows();
        for id in &diff.removed {
            if let Some(window) = self.window(&overlay_label(*id)) {
                self.put_away("remove_overlay", vec![window.clone()])?;
                window.destroy().map_err(tauri_failed("destroy_overlay"))?;
            }
        }
        for id in diff.changed.iter().chain(&diff.added) {
            let Some(monitor) = layout.get(*id) else {
                continue;
            };
            let window = self.overlay(monitor)?;
            let rect = overlay_window_frame(monitor);
            let on = monitor.clone();
            self.on_main("reframe_overlay", move || {
                platform::set_frame_exact(&window, rect, &on)
            })?;
        }
        Ok(())
    }

    fn cursor_monitor(&self, layout: &MonitorLayout) -> Option<MonitorId> {
        let cursor = match self.app.cursor_position() {
            Ok(cursor) => cursor,
            Err(error) => {
                tracing::warn!(code = "cursor_position_failed", error = %error);
                return None;
            }
        };
        monitor_under_cursor(layout, cursor.x, cursor.y, current_platform())
    }

    fn open_onboarding(&self) -> Result<(), UiError> {
        self.open_dock_window(&ONBOARDING_WINDOW, ONBOARDING_WINDOW.url)
    }

    fn show_quick_card(&self, view: &QuickCardView, monitor: &MonitorInfo) -> Result<(), UiError> {
        {
            let mut placement = self.card();
            placement.move_to(monitor.clone());
            placement.shot = Some(view.shot_id);
        }
        if self.card_page().expect_content() {
            self.frame_card(monitor.clone(), CARD_SIZE, false)?;
        }
        self.post_to_card_page(CardPageEvent::ShowCard(view.clone()))
    }

    fn hide_quick_card_view(&self) -> Result<(), UiError> {
        let shot = self.card().shot.take();
        if let Some(shot) = shot {
            self.post_to_card_page(CardPageEvent::HideCard(shot))?;
        }
        match self.window(QUICK_CARD_LABEL) {
            Some(window) => self.hide_card_window("hide_quick_card_view", window),
            None => Ok(()),
        }
    }

    fn toast(&self, spec: &ToastSpec, monitor: Option<&MonitorInfo>) -> Result<(), UiError> {
        if self.card_page().expect_content() {
            self.ensure_quick_card()?;
        }
        self.card().request(monitor.cloned());
        self.post_to_card_page(CardPageEvent::ShowToast(spec.clone()))
    }

    fn close_toast(&self, id: ToastId) -> Result<(), UiError> {
        self.post_to_card_page(CardPageEvent::HideToast(id))
    }

    fn refresh_tray(&self) -> Result<(), UiError> {
        tray::rebuild(&self.app)
    }

    fn open_editor(&self, entry: &EditorEntry, shot: &Shot) -> Result<(), UiError> {
        let id = entry.id;
        let page_opened = managed_state(&self.app)
            .map(|state| {
                let now = state.platform.clock.monotonic_ms();
                Arc::clone(&state.editor_pages.open(id, now).opened)
            })
            .unwrap_or_default();
        let (size, min_size) = editor_window_size(shot.logical_size(), self.primary_work_area());
        let window = WebviewWindowBuilder::new(
            &self.app,
            editor_label(id),
            WebviewUrl::App(EDITOR_URL.into()),
        )
        .title(&entry.title)
        .inner_size(size.width, size.height)
        .min_inner_size(min_size.width, min_size.height)
        .center()
        .content_protected(true)
        .background_color(SURFACE_CANVAS)
        .disable_drag_drop_handler()
        .browser_accelerator_keys(false)
        .on_navigation(editor_guard(page_opened))
        .build()
        .inspect_err(|_| {
            if let Some(state) = managed_state(&self.app) {
                state.editor_pages.remove(id);
            }
        })
        .map_err(tauri_failed("create_editor"))?;
        let app = self.app.clone();
        window.on_window_event(move |event| match event {
            WindowEvent::CloseRequested { api, .. } => on_close_requested(&app, id, api),
            WindowEvent::Destroyed => on_destroyed(&app, id),
            _ => {}
        });
        platform::set_dock_visible(&self.app, true);
        if let Err(error) = window.set_focus() {
            tracing::warn!(code = "focus_editor_failed", editor = id.0, error = %error);
        }
        Ok(())
    }

    fn focus_editor(&self, id: EditorId) -> Result<(), UiError> {
        let label = editor_label(id);
        let window = self.window(&label).ok_or_else(|| missing(label))?;
        window.unminimize().map_err(tauri_failed("show_editor"))?;
        window.set_focus().map_err(tauri_failed("focus_editor"))
    }

    fn close_editor(&self, id: EditorId) -> Result<(), UiError> {
        let Some(window) = self.window(&editor_label(id)) else {
            on_destroyed(&self.app, id);
            return Ok(());
        };
        self.on_main("close_editor", move || {
            platform::end_sheet(&window)?;
            window.destroy().map_err(tauri_failed("destroy_editor"))
        })
    }

    fn open_pin(&self, entry: &PinEntry) -> Result<(), UiError> {
        let PinEntry { id, frame, .. } = *entry;
        let monitor = entry.monitor.clone();
        let config = pin_window_config();
        let window =
            WebviewWindowBuilder::new(&self.app, pin_label(id), WebviewUrl::App(PIN_URL.into()))
                .title(self.translate(PIN_TITLE_KEY))
                .position(frame.x, frame.y)
                .inner_size(frame.width, frame.height)
                .decorations(config.decorations)
                .transparent(config.transparent)
                .shadow(config.shadow)
                .resizable(config.resizable)
                .maximizable(config.maximizable)
                .skip_taskbar(config.skip_taskbar)
                .always_on_top(config.always_on_top)
                .content_protected(config.content_protected)
                .focused(config.focused)
                .visible(config.visible)
                .on_navigation(pin_guard)
                .build()
                .map_err(tauri_failed("create_pin"))?;
        let app = self.app.clone();
        window.on_window_event(move |event| pin_windows::on_window_event(&app, id, event));
        let pins = Arc::clone(&self.pins);
        let target = window.clone();
        self.on_main("present_pin", move || {
            pins.present(&target, frame, &monitor)
        })
        .inspect_err(|_| {
            if let Err(error) = self.close_pin_window(window) {
                tracing::warn!(code = "pin_window_left", pin = id.0, error = %error);
            }
        })
    }

    fn close_pin(&self, id: PinId) -> Result<(), UiError> {
        match self.window(&pin_label(id)) {
            Some(window) => self.close_pin_window(window),
            None => {
                pin_windows::on_destroyed(&self.app, id);
                Ok(())
            }
        }
    }

    fn show_shelf(&self, open: &ShelfOpen, monitor: &MonitorInfo) -> Result<(), UiError> {
        self.shelf.show(open, monitor)
    }

    fn reveal_shelf(&self) -> Result<(), UiError> {
        self.shelf.reveal()
    }

    fn frame_shelf(&self, frame: &ShelfFrame, monitor: &MonitorInfo) -> Result<(), UiError> {
        self.shelf.frame(frame, monitor)
    }

    fn hide_shelf(&self, generation: u64, animate: bool) -> Result<(), UiError> {
        self.shelf.hide(generation, animate)
    }
}

impl<R: Runtime> WindowShell for WindowManager<R> {
    fn overlay_ready(&self, monitor: MonitorId) {
        self.readiness.mark(monitor);
    }

    fn quick_card_ready(&self) -> Result<(), UiError> {
        self.open_card_page()
    }

    fn quick_card_emptied(&self) {
        let emptied = self.card_page().emptied();
        if let Some(empty) = emptied {
            self.schedule_renewal("renew_quick_card", move |manager| {
                manager.renew_quick_card(empty);
            });
        }
    }

    fn hold_quick_card(&self) -> CardPageHold {
        CardPageHold::new(&self.card_page)
    }

    fn resize_quick_card(&self, size: LogicalSize) -> Result<(), UiError> {
        WindowManager::resize_quick_card(self, size)
    }

    fn ensure_overlays(&self, layout: &MonitorLayout) -> Result<(), UiError> {
        WindowManager::ensure_overlays(self, layout)
    }

    fn close_onboarding(&self) -> Result<(), UiError> {
        WindowManager::close_onboarding(self)
    }

    fn retitle(&self) -> Result<(), UiError> {
        for spec in [&SETTINGS_WINDOW, &ONBOARDING_WINDOW] {
            if let Some(window) = self.window(spec.label) {
                window
                    .set_title(&self.translate(spec.title_key))
                    .map_err(tauri_failed("set_title"))?;
            }
        }
        let title = self.translate(PIN_TITLE_KEY);
        for (label, window) in self.app.webview_windows() {
            if pin_id(&label).is_some() {
                window
                    .set_title(&title)
                    .map_err(tauri_failed("set_title"))?;
            }
        }
        Ok(())
    }

    fn rebuild_app_menu(&self) -> Result<(), UiError> {
        if !app_menu::is_used_on(current_platform()) {
            return Ok(());
        }
        let Some(state) = managed_state(&self.app) else {
            return Ok(());
        };
        let translator = state
            .translator
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        app_menu::build(&self.app, &translator)
            .and_then(|menu| self.app.set_menu(menu))
            .map(|_| ())
            .map_err(tauri_failed("app_menu"))
    }

    fn pick_folder(&self) -> Result<Option<PathBuf>, UiError> {
        let _hold = self.hold_quick_card();
        platform::activate_app(&self.app)?;
        chosen_path(
            "pick_folder",
            self.app.dialog().file().blocking_pick_folder(),
        )
    }

    fn pick_image(&self, owner: &str, wanted: StillWanted) -> Result<Option<PathBuf>, UiError> {
        let filter = (IMAGE_FILTER, &IMAGE_EXTENSIONS[..]);
        self.pick_file("pick_image", owner, wanted, filter)
    }

    fn pick_app(&self, owner: &str) -> Result<Option<PathBuf>, UiError> {
        let filter = app_filter(current_platform());
        self.pick_file("pick_app", owner, Box::new(|| true), filter)
    }

    fn window_frame(&self, label: &str, space: DesktopSpace) -> Result<DesktopRect, UiError> {
        let window = self
            .window(label)
            .ok_or_else(|| missing(label.to_owned()))?;
        pin_windows::window_frame(&window, space).map_err(tauri_failed("window_frame"))
    }

    fn drag_pin(&self, id: PinId) -> Result<(), UiError> {
        self.pin_window(id)?
            .start_dragging()
            .map_err(tauri_failed("drag_pin"))
    }

    fn zoom_pin(&self, id: PinId, rescale: RescalePin) -> Result<Option<PinEntry>, UiError> {
        let window = self.pin_window(id)?;
        let pins = Arc::clone(&self.pins);
        self.on_main("zoom_pin", move || {
            let Some(entry) = rescale() else {
                return Ok(None);
            };
            pins.set_frame(&window, entry.frame, &entry.monitor)?;
            Ok(Some(entry))
        })
    }

    fn show_pin_menu(&self, id: PinId, items: &[PinMenuItem]) -> Result<(), UiError> {
        let window = self.pin_window(id)?;
        let menu = pin_windows::native_menu(&self.app, items).map_err(tauri_failed("pin_menu"))?;
        platform::popup_menu(&window, menu)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};

    use glintshot_core::capture::mock::{layout_of, monitor};
    use glintshot_platform::QueuedRunner;
    use glintshot_platform::main_thread::MainJob;
    #[cfg(feature = "test-harness")]
    use tauri::Listener;

    use super::*;

    #[test]
    fn a_new_settings_window_opens_on_the_wanted_tab() {
        for (tab, url) in [
            (SettingsTab::General, "windows/settings/index.html"),
            (
                SettingsTab::Shortcuts,
                "windows/settings/index.html#shortcuts",
            ),
            (SettingsTab::Editor, "windows/settings/index.html#editor"),
            (
                SettingsTab::Clipboard,
                "windows/settings/index.html#clipboard",
            ),
            (SettingsTab::About, "windows/settings/index.html#about"),
        ] {
            assert_eq!(settings_url(tab), url);
        }
    }

    #[test]
    fn overlay_labels_carry_the_monitor_id() {
        assert_eq!(overlay_label(MonitorId(3)), "overlay-3");
        assert_eq!(overlay_label(MonitorId(0)), "overlay-0");
    }

    #[test]
    fn overlay_ready_wakes_a_waiting_present() {
        let readiness = Arc::new(OverlayReadiness::default());
        let marker = Arc::clone(&readiness);
        let started = std::time::Instant::now();
        let handle = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            marker.mark(MonitorId(2));
        });
        assert!(readiness.wait(MonitorId(2), OVERLAY_READY_TIMEOUT));
        assert!(started.elapsed() < OVERLAY_READY_TIMEOUT);
        handle.join().unwrap();
        assert!(readiness.wait(MonitorId(2), Duration::ZERO));
    }

    #[test]
    fn overlay_ready_wait_times_out_and_reset_clears() {
        let readiness = OverlayReadiness::default();
        readiness.mark(MonitorId(1));
        readiness.reset(MonitorId(1));
        let started = std::time::Instant::now();
        assert!(!readiness.wait(MonitorId(1), Duration::from_millis(30)));
        assert!(started.elapsed() >= Duration::from_millis(30));
        assert_eq!(OVERLAY_READY_TIMEOUT, Duration::from_secs(1));
    }

    #[test]
    fn overlay_show_strategy_defaults_to_alpha_fade() {
        assert_eq!(OVERLAY_SHOW_STRATEGY, OverlayShowStrategy::AlphaFade);
    }

    #[test]
    fn the_cursor_is_found_on_every_display_of_a_mixed_layout() {
        let mut above = monitor(4, -1512.0, 1512.0, 982.0, 2.0);
        above.logical.y = -982.0;
        let retina_primary = layout_of(vec![
            monitor(1, 0.0, 1728.0, 1117.0, 2.0),
            monitor(2, 1728.0, 1920.0, 1080.0, 1.0),
            monitor(3, -1920.0, 1920.0, 1080.0, 1.0),
            above,
        ]);
        let plain_primary = layout_of(vec![
            monitor(1, 1920.0, 1728.0, 1117.0, 2.0),
            monitor(2, 0.0, 1920.0, 1080.0, 1.0),
        ]);
        let no_primary = layout_of(vec![monitor(1, 100.0, 1920.0, 1080.0, 1.0)]);
        let macos_cursor = |scale: f64, x: f64, y: f64| (x * scale, y * scale);
        let cases = [
            (&retina_primary, macos_cursor(2.0, 200.0, 100.0), Some(1)),
            (&retina_primary, macos_cursor(2.0, 1000.0, 300.0), Some(1)),
            (&retina_primary, macos_cursor(2.0, 1800.0, 10.0), Some(2)),
            (&retina_primary, macos_cursor(2.0, 3600.0, 1000.0), Some(2)),
            (&retina_primary, macos_cursor(2.0, -10.0, 500.0), Some(3)),
            (&retina_primary, macos_cursor(2.0, -10.0, -10.0), Some(4)),
            (&retina_primary, macos_cursor(2.0, 5000.0, 10.0), None),
            (&plain_primary, macos_cursor(1.0, 1919.0, 10.0), Some(2)),
            (&plain_primary, macos_cursor(1.0, 1930.0, 10.0), Some(1)),
            (&plain_primary, macos_cursor(1.0, 3600.0, 1100.0), Some(1)),
            (&no_primary, macos_cursor(1.0, 200.0, 100.0), None),
        ];
        for (layout, (x, y), expected) in cases {
            assert_eq!(
                monitor_under_cursor(layout, x, y, Platform::MacOs),
                expected.map(MonitorId),
                "{x},{y}"
            );
        }
    }

    #[test]
    fn a_windows_cursor_is_looked_up_in_pixels() {
        let layout = layout_of(vec![
            monitor(1, 0.0, 1920.0, 1080.0, 2.0),
            monitor(2, 3840.0, 1920.0, 1080.0, 1.0),
        ]);
        for (x, y, expected) in [
            (3839.0, 2159.0, Some(1)),
            (3840.0, 10.0, Some(2)),
            (3840.0, 1080.0, None),
        ] {
            assert_eq!(
                monitor_under_cursor(&layout, x, y, Platform::Windows),
                expected.map(MonitorId),
                "{x},{y}"
            );
        }
    }

    fn size(width: f64, height: f64) -> LogicalSize {
        LogicalSize { width, height }
    }

    fn work_area(width: f64, height: f64) -> Option<LogicalRect> {
        Some(LogicalRect {
            x: 0.0,
            y: 37.0,
            width,
            height,
        })
    }

    #[test]
    fn dock_windows_open_at_the_design_size_when_it_fits() {
        let design = size(880.0, 740.0);
        let smallest = size(720.0, 560.0);
        let onboarding = size(520.0, 560.0);
        for area in [None, work_area(1728.0, 1010.0)] {
            assert_eq!(SETTINGS_WINDOW.fitted(area), (design, Some(smallest)));
            assert_eq!(ONBOARDING_WINDOW.fitted(area), (onboarding, None));
        }
    }

    #[test]
    fn dock_windows_stay_inside_a_small_work_area() {
        const MACOS_TITLE_BAR: f64 = 32.0;
        for height in [693.0, 533.0] {
            for spec in [&SETTINGS_WINDOW, &ONBOARDING_WINDOW] {
                let (opened, smallest) = spec.fitted(work_area(1024.0, height));
                let centred_top = (height - opened.height) / 2.0;
                let bottom = centred_top + MACOS_TITLE_BAR + opened.height;
                assert!(bottom <= height, "{} {opened:?}", spec.label);
                assert!(smallest.is_none_or(|min| min.height <= opened.height));
                assert_eq!(opened.width, spec.size.width);
            }
        }
    }

    fn two_screens() -> (Option<MonitorInfo>, Option<MonitorInfo>) {
        (
            Some(monitor(1, 0.0, 1440.0, 900.0, 2.0)),
            Some(monitor(2, 1440.0, 1920.0, 1080.0, 1.0)),
        )
    }

    #[test]
    fn a_hidden_card_window_chooses_its_monitor_again() {
        let (first, second) = two_screens();
        let mut placement = CardPlacement::default();
        placement.move_to(first.clone().unwrap());
        placement.hidden();
        placement.request(second.clone());
        assert_eq!(placement.present(first.clone()), second);
        placement.hidden();
        placement.request(None);
        assert_eq!(placement.present(first.clone()), first);
    }

    #[test]
    fn a_visible_card_window_stays_on_its_monitor_until_it_is_hidden() {
        let (first, second) = two_screens();
        let mut placement = CardPlacement::default();
        placement.request(first.clone());
        assert_eq!(placement.present(None), first);
        placement.request(second.clone());
        placement.request(None);
        assert_eq!(placement.present(None), first);
        placement.hidden();
        assert_eq!(placement.present(None), second);
    }

    #[test]
    fn a_card_that_arrives_during_a_hide_keeps_its_monitor() {
        let (first, second) = two_screens();
        let mut placement = CardPlacement::default();
        placement.move_to(second.clone().unwrap());
        placement.hidden();
        assert_eq!(placement.present(first), second);
    }

    #[cfg(feature = "test-harness")]
    #[test]
    fn a_toast_after_any_hide_of_the_card_window_chooses_the_monitor() {
        use std::collections::BTreeMap;

        use glintshot_core::capture::controller::ToastKey;

        let app = tauri::test::mock_app();
        WebviewWindowBuilder::new(&app, QUICK_CARD_LABEL, WebviewUrl::default())
            .build()
            .unwrap();
        let manager = WindowManager::new(app.handle().clone());
        let (first, _) = two_screens();

        manager.card().move_to(first.clone().unwrap());
        manager.hide_quick_card().unwrap();
        assert_eq!(manager.card().monitor, None);

        manager.card().move_to(first.clone().unwrap());
        manager.hide_quick_card_view().unwrap();
        assert_eq!(manager.card().monitor, None);

        let next = monitor(2, 1728.0, 800.0, 600.0, 1.0);
        let toast = ToastSpec {
            id: ToastId(1),
            key: ToastKey::CaptureFailed,
            params: BTreeMap::new(),
            action: None,
        };
        manager.toast(&toast, Some(&next)).unwrap();
        assert_eq!(manager.card().present(first), Some(next));
    }

    #[cfg(feature = "test-harness")]
    #[test]
    fn cards_and_toasts_wait_without_a_window_while_the_card_page_is_renewed() {
        use std::collections::BTreeMap;

        use glintshot_core::capture::controller::ToastKey;
        use glintshot_core::quick_card::CardStatus;

        let app = tauri::test::mock_app();
        let manager = WindowManager::new(app.handle().clone());
        let screen = monitor(2, 1728.0, 800.0, 600.0, 1.0);
        let card = |shot| QuickCardView {
            shot_id: ShotId(shot),
            width: 2,
            height: 1,
            status: CardStatus::Copied,
        };
        let toast = |id| ToastSpec {
            id: ToastId(id),
            key: ToastKey::CaptureFailed,
            params: BTreeMap::new(),
            action: None,
        };
        let empty = {
            let mut page = manager.card_page();
            page.open();
            page.post(CardPageEvent::ShowCard(card(1)));
            page.post(CardPageEvent::HideCard(ShotId(1)));
            page.emptied().unwrap()
        };
        assert!(manager.card_page().begin_renewal(empty));

        manager.show_quick_card(&card(2), &screen).unwrap();
        manager.hide_quick_card_view().unwrap();
        manager.show_quick_card(&card(3), &screen).unwrap();
        manager.toast(&toast(1), None).unwrap();
        manager.toast(&toast(2), None).unwrap();
        manager.close_toast(ToastId(1)).unwrap();

        assert!(manager.window(QUICK_CARD_LABEL).is_none());
        assert_eq!(
            manager.card_page().open(),
            [
                CardPageEvent::ShowCard(card(3)),
                CardPageEvent::ShowToast(toast(2)),
            ]
        );
        assert_eq!(manager.card().present(None), Some(screen));
    }

    #[cfg(feature = "test-harness")]
    #[test]
    fn a_folder_action_holds_the_card_page() {
        let app = tauri::test::mock_app();
        let manager = WindowManager::new(app.handle().clone());
        let used = || {
            let mut page = manager.card_page();
            page.open();
            page.post(CardPageEvent::ShowToast(ToastSpec {
                id: ToastId(1),
                key: glintshot_core::capture::controller::ToastKey::SaveFailed,
                params: std::collections::BTreeMap::new(),
                action: None,
            }));
            page.post(CardPageEvent::HideToast(ToastId(1)));
            page.emptied()
        };
        let hold = manager.hold_quick_card();
        assert_eq!(used(), None);
        drop(hold);
        assert!(used().is_some());
    }

    fn runner_after(event: impl Fn() + Send + Sync + 'static) -> QueuedRunner {
        QueuedRunner::new(
            Arc::new(move |job| {
                event();
                job();
                Ok(())
            }),
            Arc::new(|| false),
        )
    }

    #[test]
    fn a_dialog_that_is_unwanted_once_the_main_thread_is_free_stays_closed() {
        let active = Arc::new(AtomicBool::new(true));
        let (ends, still) = (Arc::clone(&active), Arc::clone(&active));
        let runner = runner_after(move || ends.store(false, Ordering::SeqCst));
        let opened = Arc::new(AtomicBool::new(false));
        let opens = Arc::clone(&opened);
        let wanted = Box::new(move || still.load(Ordering::SeqCst));
        let answer = ask_on_main(&runner, "pick_image", wanted, move |answer: Answer<u8>| {
            opens.store(true, Ordering::SeqCst);
            answer(1);
            Ok(())
        });
        assert_eq!(answer, Ok(None));
        assert!(!opened.load(Ordering::SeqCst));
    }

    #[test]
    fn a_dialog_the_main_thread_did_not_open_in_time_never_opens() {
        let parked: Arc<Mutex<Vec<MainJob>>> = Arc::default();
        let queue = Arc::clone(&parked);
        let runner = QueuedRunner::with_timeout(
            Arc::new(move |job| {
                queue.lock().unwrap().push(job);
                Ok(())
            }),
            Arc::new(|| false),
            Duration::from_millis(20),
        );
        let opened = Arc::new(AtomicBool::new(false));
        let opens = Arc::clone(&opened);
        let answer = ask_on_main(
            &runner,
            "pick_image",
            Box::new(|| true),
            move |answer: Answer<u8>| {
                opens.store(true, Ordering::SeqCst);
                answer(1);
                Ok(())
            },
        );
        assert_eq!(
            answer,
            Err(UiError::Tauri {
                operation: "pick_image"
            })
        );
        let late: Vec<MainJob> = parked.lock().unwrap().drain(..).collect();
        assert_eq!(late.len(), 1);
        for job in late {
            job();
        }
        assert!(!opened.load(Ordering::SeqCst));
    }

    #[test]
    fn a_wanted_dialog_answers_once_and_a_lost_one_is_an_error() {
        let runner = runner_after(|| ());
        let late = ask_on_main(
            &runner,
            "pick_image",
            Box::new(|| true),
            |answer: Answer<u8>| {
                std::thread::spawn(move || answer(7));
                Ok(())
            },
        );
        assert_eq!(late, Ok(Some(7)));
        let lost = ask_on_main(
            &runner,
            "pick_image",
            Box::new(|| true),
            |answer: Answer<u8>| {
                drop(answer);
                Ok(())
            },
        );
        assert_eq!(
            lost,
            Err(UiError::Tauri {
                operation: "pick_image"
            })
        );
    }

    #[cfg(feature = "test-harness")]
    type Dismissed = Arc<Mutex<Vec<String>>>;

    #[cfg(feature = "test-harness")]
    fn manager_with_overlays(
        app: &tauri::App<tauri::test::MockRuntime>,
    ) -> (WindowManager<tauri::test::MockRuntime>, Dismissed) {
        for label in ["overlay-1", "overlay-2", QUICK_CARD_LABEL] {
            WebviewWindowBuilder::new(app, label, WebviewUrl::default())
                .build()
                .unwrap();
        }
        let dismissed = Dismissed::default();
        let seen = Arc::clone(&dismissed);
        let mut manager = WindowManager::new(app.handle().clone());
        manager.dismiss = Arc::new(move |window| {
            seen.lock().unwrap().push(window.label().to_owned());
            Ok(())
        });
        (manager, dismissed)
    }

    #[cfg(feature = "test-harness")]
    #[test]
    fn closing_the_overlays_ends_the_sheet_of_each_of_them() {
        let app = tauri::test::mock_app();
        let (manager, dismissed) = manager_with_overlays(&app);
        manager
            .close_overlays(CaptureId(1), &CloseReason::Cancelled)
            .unwrap();
        let mut dismissed = dismissed.lock().unwrap().clone();
        dismissed.sort();
        assert_eq!(dismissed, ["overlay-1", "overlay-2"]);
    }

    #[cfg(feature = "test-harness")]
    #[test]
    fn every_overlay_and_no_other_window_hears_that_text_is_read() {
        let app = tauri::test::mock_app();
        let (manager, _) = manager_with_overlays(&app);
        let heard = Arc::new(Mutex::new(Vec::new()));
        for label in ["overlay-1", "overlay-2", QUICK_CARD_LABEL] {
            let sink = Arc::clone(&heard);
            app.get_webview_window(label)
                .unwrap()
                .listen("capture:reading", move |event| {
                    let payload = event.payload().to_owned();
                    sink.lock().unwrap().push((label, payload));
                });
        }
        manager.overlays_reading(CaptureId(4)).unwrap();
        let mut heard = heard.lock().unwrap().clone();
        heard.sort_unstable();
        let payload = r#"{"captureId":4}"#.to_owned();
        assert_eq!(
            heard,
            [("overlay-1", payload.clone()), ("overlay-2", payload)]
        );
    }

    #[cfg(feature = "test-harness")]
    #[test]
    fn the_overlay_of_a_removed_display_ends_its_sheet() {
        let app = tauri::test::mock_app();
        let (manager, dismissed) = manager_with_overlays(&app);
        let diff = TopologyDiff {
            removed: vec![MonitorId(2)],
            ..TopologyDiff::default()
        };
        let left = layout_of(vec![monitor(1, 0.0, 800.0, 600.0, 1.0)]);
        manager.rebuild_overlays(&left, &diff).unwrap();
        assert_eq!(*dismissed.lock().unwrap(), ["overlay-2"]);
    }

    #[cfg(feature = "test-harness")]
    #[test]
    fn a_renewed_overlay_ends_its_sheet() {
        let app = tauri::test::mock_app();
        let (manager, dismissed) = manager_with_overlays(&app);
        let renewed = manager.renew_overlay(&monitor(1, 0.0, 800.0, 600.0, 1.0));
        assert_eq!(
            renewed,
            Err(UiError::Tauri {
                operation: "destroy_window"
            })
        );
        assert_eq!(*dismissed.lock().unwrap(), ["overlay-1"]);
    }

    #[cfg(feature = "test-harness")]
    #[test]
    fn no_image_dialog_opens_for_a_capture_that_has_ended() {
        let app = tauri::test::mock_app();
        let (manager, _) = manager_with_overlays(&app);
        assert_eq!(
            manager.pick_image("overlay-1", Box::new(|| false)),
            Ok(None)
        );
    }

    #[cfg(feature = "test-harness")]
    #[derive(Default)]
    struct RecordingPins {
        calls: Mutex<Vec<String>>,
        fails: AtomicBool,
    }

    #[cfg(feature = "test-harness")]
    impl RecordingPins {
        fn record(&self, call: &str, label: &str, frame: Option<(LogicalRect, &MonitorInfo)>) {
            let frame = frame.map_or_else(String::new, |(r, m)| {
                format!(" {},{} {}x{} on {}", r.x, r.y, r.width, r.height, m.id.0)
            });
            self.calls
                .lock()
                .unwrap()
                .push(format!("{call} {label}{frame}"));
        }

        fn answer(&self) -> Result<(), UiError> {
            if self.fails.load(Ordering::SeqCst) {
                Err(UiError::Tauri { operation: "pin" })
            } else {
                Ok(())
            }
        }
    }

    #[cfg(feature = "test-harness")]
    impl PinSurface<tauri::test::MockRuntime> for RecordingPins {
        fn present(
            &self,
            window: &WebviewWindow<tauri::test::MockRuntime>,
            frame: LogicalRect,
            monitor: &MonitorInfo,
        ) -> Result<(), UiError> {
            self.record("present", window.label(), Some((frame, monitor)));
            self.answer()
        }

        fn set_frame(
            &self,
            window: &WebviewWindow<tauri::test::MockRuntime>,
            frame: LogicalRect,
            monitor: &MonitorInfo,
        ) -> Result<(), UiError> {
            self.record("frame", window.label(), Some((frame, monitor)));
            self.answer()
        }

        fn end_sheet(
            &self,
            window: &WebviewWindow<tauri::test::MockRuntime>,
        ) -> Result<(), UiError> {
            self.record("end_sheet", window.label(), None);
            self.answer()
        }
    }

    #[cfg(feature = "test-harness")]
    fn pin_entry(id: u32) -> PinEntry {
        PinEntry {
            id: PinId(id),
            shot: ShotId(5),
            base: size(40.0, 20.0),
            frame: LogicalRect {
                x: 10.0,
                y: 20.0,
                width: 40.0,
                height: 20.0,
            },
            monitor: monitor(2, 0.0, 800.0, 600.0, 1.0),
            scale: 1.0,
        }
    }

    #[cfg(feature = "test-harness")]
    fn manager_with_pins(
        app: &tauri::App<tauri::test::MockRuntime>,
    ) -> (WindowManager<tauri::test::MockRuntime>, Arc<RecordingPins>) {
        let pins = Arc::new(RecordingPins::default());
        let mut manager = WindowManager::new(app.handle().clone());
        manager.pins = Arc::clone(&pins) as Arc<dyn PinSurface<tauri::test::MockRuntime>>;
        (manager, pins)
    }

    #[cfg(feature = "test-harness")]
    #[test]
    fn a_pin_window_is_presented_at_its_frame_and_follows_a_zoom() {
        let app = tauri::test::mock_app();
        let (manager, pins) = manager_with_pins(&app);
        manager.open_pin(&pin_entry(3)).unwrap();
        assert!(manager.window("pin-3").is_some());
        let mut zoomed = pin_entry(3);
        zoomed.frame.width = 80.0;
        zoomed.monitor.id = MonitorId(5);
        let rescaled = zoomed.clone();
        let answer = manager.zoom_pin(PinId(3), Box::new(move || Some(rescaled)));
        assert_eq!(answer, Ok(Some(zoomed)));
        assert_eq!(manager.zoom_pin(PinId(3), Box::new(|| None)), Ok(None));
        assert_eq!(
            *pins.calls.lock().unwrap(),
            [
                "present pin-3 10,20 40x20 on 2",
                "frame pin-3 10,20 80x20 on 5"
            ]
        );
    }

    #[cfg(feature = "test-harness")]
    #[test]
    fn a_zoom_without_a_window_leaves_the_pin_as_it_is() {
        let app = tauri::test::mock_app();
        let (manager, pins) = manager_with_pins(&app);
        let rescaled = Arc::new(AtomicBool::new(false));
        let seen = Arc::clone(&rescaled);
        let answer = manager.zoom_pin(
            PinId(3),
            Box::new(move || {
                seen.store(true, Ordering::SeqCst);
                Some(pin_entry(3))
            }),
        );
        let gone = || UiError::WindowMissing {
            label: "pin-3".to_owned(),
        };
        assert_eq!(answer, Err(gone()));
        assert_eq!(manager.drag_pin(PinId(3)), Err(gone()));
        assert_eq!(manager.show_pin_menu(PinId(3), &[]), Err(gone()));
        assert!(!rescaled.load(Ordering::SeqCst));
        assert_eq!(manager.close_pin(PinId(3)), Ok(()));
        assert!(pins.calls.lock().unwrap().is_empty());
    }

    #[cfg(feature = "test-harness")]
    #[test]
    fn a_pin_window_that_cannot_be_presented_is_destroyed_again() {
        let app = tauri::test::mock_app();
        let (manager, pins) = manager_with_pins(&app);
        pins.fails.store(true, Ordering::SeqCst);
        assert_eq!(
            manager.open_pin(&pin_entry(3)),
            Err(UiError::Tauri { operation: "pin" })
        );
        assert_eq!(
            *pins.calls.lock().unwrap(),
            ["present pin-3 10,20 40x20 on 2", "end_sheet pin-3"]
        );
        assert!(ends_with_its_last_window(app));
    }

    #[cfg(feature = "test-harness")]
    fn ends_with_its_last_window(app: tauri::App<tauri::test::MockRuntime>) -> bool {
        let last = WebviewWindowBuilder::new(&app, "last", WebviewUrl::default())
            .build()
            .unwrap();
        let handle = app.handle().clone();
        let (ready, running) = channel();
        let (ended, end) = channel();
        let worker = std::thread::spawn(move || {
            running.recv().unwrap();
            last.destroy().unwrap();
            let alone = end.recv_timeout(Duration::from_secs(5)).is_ok();
            if !alone {
                for window in handle.webview_windows().into_values() {
                    window.destroy().unwrap();
                }
            }
            alone
        });
        app.run_return(move |_, event| {
            if let tauri::RunEvent::Ready = event {
                ready.send(()).unwrap();
            }
        });
        ended.send(()).unwrap_or_default();
        worker.join().unwrap()
    }

    #[cfg(feature = "test-harness")]
    #[test]
    fn closing_a_pin_closes_only_its_window() {
        let app = tauri::test::mock_app();
        let (manager, pins) = manager_with_pins(&app);
        manager.open_pin(&pin_entry(1)).unwrap();
        manager.open_pin(&pin_entry(2)).unwrap();
        assert_eq!(manager.close_pin(PinId(2)), Ok(()));
        assert_eq!(pins.calls.lock().unwrap()[2..], ["end_sheet pin-2"]);
        assert_eq!(manager.close_pin(PinId(1)), Ok(()));
        assert_eq!(pins.calls.lock().unwrap()[3..], ["end_sheet pin-1"]);
        assert!(ends_with_its_last_window(app));
    }

    #[test]
    fn the_dock_icon_shows_while_an_editor_settings_or_onboarding_is_open() {
        let background = ["quick-card", "overlay-1", "pin-1"];
        assert!(!needs_dock(background, ""));
        for label in ["settings", "onboarding", "editor-1", "editor-12"] {
            let open = [background[0], background[1], background[2], label];
            assert!(needs_dock(open, ""), "{label}");
            assert!(needs_dock(open, "quick-card"), "{label}");
            assert!(!needs_dock(open, label), "{label}");
        }
        assert!(needs_dock(["editor-1", "editor-2"], "editor-1"));
        assert!(needs_dock(["editor-1", "settings"], "editor-1"));
        assert!(!needs_dock(["editor-1", "quick-card"], "editor-1"));
    }

    #[test]
    fn dock_windows_count_as_minimized_only_when_all_of_them_are() {
        for (minimized, windows) in [
            (&[][..], DockWindows::Closed),
            (&[true], DockWindows::Minimized),
            (&[true, true], DockWindows::Minimized),
            (&[true, false], DockWindows::Shown),
            (&[false], DockWindows::Shown),
        ] {
            assert_eq!(
                DockWindows::from_minimized(minimized),
                windows,
                "{minimized:?}"
            );
        }
    }

    #[test]
    fn the_editor_window_background_is_the_canvas_token() {
        let tokens = include_str!("../../src/styles/tokens.css");
        let hex = tokens
            .split("--surface-canvas:")
            .nth(1)
            .and_then(|rest| rest.split(';').next())
            .map(|value| value.trim().trim_start_matches('#').to_owned())
            .unwrap();
        let channel = |at: usize| u8::from_str_radix(&hex[at..at + 2], 16).unwrap();
        assert_eq!(
            SURFACE_CANVAS,
            Color(channel(0), channel(2), channel(4), 0xff)
        );
    }

    #[test]
    fn primary_work_area_backs_the_card_placement() {
        let mut primary = monitor(1, 0.0, 1728.0, 1117.0, 2.0);
        primary.is_primary = true;
        let work = LogicalRect {
            x: 0.0,
            y: 37.0,
            width: 1728.0,
            height: 1080.0,
        };
        primary.work_area = Some(work);
        let layout = layout_of(vec![monitor(2, 1728.0, 800.0, 600.0, 1.0), primary]);
        assert_eq!(primary_monitor(&layout).map(usable_area), Some(work));
    }
}
