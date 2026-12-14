use std::collections::{BTreeMap, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{Scope, ScopedJoinHandle};

use super::controller::{
    CaptureController, CaptureMode, CaptureOutput, ControllerConfig, ControllerEvent, Effect,
    FailedEffect, FinishAction, Gates, OverlayMode, Phase, ReadState, ToastKey,
};
use super::direct::{DirectCapture, DirectError, DirectSink};
use super::frame_cache::{FrameCache, FrameMeta};
use super::last_area::{LastAreaSource, resolve_last_area};
use super::layout_cell::LayoutCell;
use super::window_list::{RawWindow, window_targets};
use super::{CaptureError, CaptureId, Capturer, Frame, check_capture_budget, check_monitor_budget};
use crate::clock::Clock;
use crate::geometry::{MonitorId, MonitorLayout, PhysRect, PhysSize, TopologyDiff, topology_diff};
use crate::shortcut::HotkeyReport;
use crate::shots::ShotSource;
use crate::spans::{SPAN_CAPTURE, SPAN_HOTKEY, SPAN_OVERLAY_SHOW, SPAN_WINDOW_LIST};
use crate::system::{
    AppIdentity, AppInfoProvider, PermissionProbe, PermissionState, SessionState, SystemEvents,
};
use crate::toasts::{ToastPresenter, ToastRegistry};
use crate::ui_port::{ScheduledEvent, Scheduler, UiError, UiPort};

pub const MAX_FOLLOW_UPS: usize = 16;

pub type LayoutEnricher = Arc<dyn Fn(&mut MonitorLayout) + Send + Sync>;

#[derive(Clone)]
pub struct DriverDeps {
    pub capturer: Arc<dyn Capturer>,
    pub permission: Arc<dyn PermissionProbe>,
    pub system: Arc<dyn SystemEvents>,
    pub app_info: Arc<dyn AppInfoProvider>,
    pub clock: Arc<dyn Clock>,
    pub ui: Arc<dyn UiPort>,
    pub scheduler: Arc<dyn Scheduler>,
    pub frames: Arc<FrameCache>,
    pub hotkeys: Arc<dyn HotkeyService>,
    pub toasts: Arc<ToastRegistry>,
    pub direct: Arc<dyn DirectSink>,
    pub last_area: Arc<dyn LastAreaSource>,
    pub enrich_layout: LayoutEnricher,
    pub on_idle: Arc<dyn Fn() + Send + Sync>,
}

pub trait HotkeyService: Send + Sync {
    fn reregister(&self) -> HotkeyReport;
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DriverError {
    #[error("capture controller lock is poisoned")]
    Poisoned,
    #[error("more than 16 follow-up events in one dispatch")]
    EffectLoopLimit,
    #[error(transparent)]
    Capture(#[from] CaptureError),
}

#[derive(Default)]
struct FollowUps {
    pending: VecDeque<ControllerEvent>,
    accepted: usize,
    overflowed: bool,
}

impl FollowUps {
    fn push(&mut self, ev: ControllerEvent) {
        if self.accepted == MAX_FOLLOW_UPS {
            self.overflowed = true;
            return;
        }
        self.accepted += 1;
        self.pending.push_back(ev);
    }

    fn pop(&mut self) -> Option<ControllerEvent> {
        self.pending.pop_front()
    }
}

#[derive(Debug)]
pub struct HotkeyPress {
    span: tracing::Span,
    pressed_ms: u64,
}

pub struct CaptureDriver {
    controller: Mutex<CaptureController>,
    deps: DriverDeps,
    presenter: ToastPresenter,
    previous_app: Mutex<Option<AppIdentity>>,
    layout: LayoutCell,
    measured: Mutex<Option<(CaptureId, HotkeyPress)>>,
    capture_in_flight: AtomicBool,
    close_in_flight: AtomicBool,
    deliveries: AtomicUsize,
    install_guards: AtomicUsize,
    idle_due: AtomicBool,
}

struct Step<'a> {
    effects: Vec<Effect>,
    _closing: Option<FlagGuard<'a>>,
    _delivering: Option<CountGuard<'a>>,
}

impl Step<'_> {
    const IGNORED: Self = Self {
        effects: Vec::new(),
        _closing: None,
        _delivering: None,
    };
}

fn recovered<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl CaptureDriver {
    pub fn new(deps: DriverDeps, cfg: ControllerConfig, layout: LayoutCell) -> Self {
        let presenter = ToastPresenter::new(
            Arc::clone(&deps.ui),
            Arc::clone(&deps.toasts),
            layout.clone(),
        );
        Self {
            controller: Mutex::new(CaptureController::new(cfg)),
            deps,
            presenter,
            previous_app: Mutex::new(None),
            layout,
            measured: Mutex::new(None),
            capture_in_flight: AtomicBool::new(false),
            close_in_flight: AtomicBool::new(false),
            deliveries: AtomicUsize::new(0),
            install_guards: AtomicUsize::new(0),
            idle_due: AtomicBool::new(false),
        }
    }

    pub fn remember_previous_app(&self, app: Option<AppIdentity>) {
        let own_pid = self.deps.app_info.own_pid();
        if app.as_ref().is_some_and(|app| app.pid == own_pid) {
            return;
        }
        *recovered(&self.previous_app) = app;
    }

    pub fn previous_app(&self) -> Option<AppIdentity> {
        recovered(&self.previous_app).clone()
    }

    pub fn hotkey_pressed(&self) -> HotkeyPress {
        HotkeyPress {
            span: tracing::info_span!(SPAN_HOTKEY, capture = tracing::field::Empty),
            pressed_ms: self.deps.clock.monotonic_ms(),
        }
    }

    pub fn dispatch_hotkey(
        &self,
        press: HotkeyPress,
        mode: CaptureMode,
    ) -> Result<(), DriverError> {
        let span = press.span.clone();
        span.in_scope(|| self.run_events(ControllerEvent::Trigger { mode }, Some(press)))
            .map(|_accepted| ())
    }

    pub fn dispatch(&self, ev: ControllerEvent) -> Result<(), DriverError> {
        self.run_events(ev, None).map(|_accepted| ())
    }

    fn run_events(
        &self,
        ev: ControllerEvent,
        press: Option<HotkeyPress>,
    ) -> Result<bool, DriverError> {
        let mut queue = FollowUps::default();
        let accepted = self.run_event(ev, press, &mut queue)?;
        while let Some(ev) = queue.pop() {
            self.run_event(ev, None, &mut queue)?;
        }
        self.forget_unpainted_press();
        if queue.overflowed {
            tracing::error!(code = "effect_loop_limit");
            return Err(DriverError::EffectLoopLimit);
        }
        Ok(accepted)
    }

    fn run_event(
        &self,
        ev: ControllerEvent,
        press: Option<HotkeyPress>,
        queue: &mut FollowUps,
    ) -> Result<bool, DriverError> {
        let mut step = self.step(ev)?;
        let effects = std::mem::take(&mut step.effects);
        let accepted = !effects.is_empty();
        if let Some(press) = press {
            self.measure_accepted(press, &effects);
        }
        let (timers, rest): (Vec<Effect>, Vec<Effect>) =
            effects.into_iter().partition(arms_timeout);
        for effect in timers.into_iter().chain(rest) {
            self.run(effect, queue);
        }
        drop(step);
        self.announce_idle();
        Ok(accepted)
    }

    fn announce_idle(&self) {
        let due = {
            let controller = recovered(&self.controller);
            !self.busy(&controller) && self.idle_due.swap(false, Ordering::SeqCst)
        };
        if due {
            (self.deps.on_idle)();
        }
    }

    fn busy(&self, controller: &CaptureController) -> bool {
        controller.phase().capture().is_some()
            || self.close_in_flight.load(Ordering::SeqCst)
            || self.deliveries.load(Ordering::SeqCst) > 0
    }

    fn measure_accepted(&self, press: HotkeyPress, effects: &[Effect]) {
        let accepted = effects.iter().find_map(|effect| match effect {
            Effect::ArmStageTimeout { capture, .. } => Some(*capture),
            _ => None,
        });
        if let Some(capture) = accepted {
            press.span.record("capture", capture.0);
            *recovered(&self.measured) = Some((capture, press));
        }
    }

    fn log_first_paint(&self, capture: CaptureId) {
        let painted = recovered(&self.measured).take_if(|(measured, _)| *measured == capture);
        if let Some((_, press)) = painted {
            let now_ms = self.deps.clock.monotonic_ms();
            let elapsed_ms = now_ms.saturating_sub(press.pressed_ms);
            press
                .span
                .in_scope(|| tracing::info!(hotkey_to_painted_ms = elapsed_ms, "overlay_painted"));
        }
    }

    fn forget_unpainted_press(&self) {
        recovered(&self.measured).take_if(|(measured, _)| {
            recovered(&self.controller).phase().capture() != Some(*measured)
        });
    }

    pub fn refresh_monitors(&self) -> Result<TopologyDiff, DriverError> {
        let (diff, layout) = self.reload_layout().inspect_err(
            |error| tracing::warn!(code = "refresh_monitors_failed", error = %error),
        )?;
        if !diff.is_empty() {
            self.dispatch(ControllerEvent::TopologyChanged {
                diff: diff.clone(),
                layout,
            })?;
        }
        Ok(diff)
    }

    pub fn layout(&self) -> MonitorLayout {
        self.layout.get()
    }

    pub fn active_capture(&self) -> Option<CaptureId> {
        match recovered(&self.controller).phase() {
            Phase::Presenting { capture, .. }
            | Phase::Active { capture }
            | Phase::Reading { capture } => Some(*capture),
            Phase::Idle | Phase::HidingCard { .. } | Phase::Capturing { .. } => None,
        }
    }

    pub fn is_capturing(&self) -> bool {
        recovered(&self.controller).phase().capture().is_some()
    }

    pub fn finish(&self, capture: CaptureId, action: FinishAction) -> Result<bool, DriverError> {
        self.run_events(ControllerEvent::Finish { capture, action }, None)
    }

    pub fn begin_reading(
        self: &Arc<Self>,
        capture: CaptureId,
        limit_ms: u64,
    ) -> Result<Option<ReadGuard>, DriverError> {
        let accepted = self.run_events(ControllerEvent::ReadText { capture, limit_ms }, None)?;
        Ok(accepted.then(|| ReadGuard {
            driver: Arc::clone(self),
            capture,
        }))
    }

    pub fn read_state(&self, capture: CaptureId) -> ReadState {
        recovered(&self.controller).read_state(capture)
    }

    pub fn selectable_capture(&self) -> Option<CaptureId> {
        match recovered(&self.controller).phase() {
            Phase::Presenting { capture, .. } | Phase::Active { capture } => Some(*capture),
            Phase::Idle
            | Phase::HidingCard { .. }
            | Phase::Capturing { .. }
            | Phase::Reading { .. } => None,
        }
    }

    pub fn is_busy(&self) -> bool {
        self.busy(&recovered(&self.controller))
    }

    pub fn close_for_install(self: &Arc<Self>) -> Option<InstallGuard> {
        let controller = recovered(&self.controller);
        if self.busy(&controller) {
            return None;
        }
        self.install_guards.fetch_add(1, Ordering::SeqCst);
        Some(InstallGuard {
            driver: Arc::clone(self),
        })
    }

    fn step(&self, ev: ControllerEvent) -> Result<Step<'_>, DriverError> {
        let is_trigger = matches!(ev, ControllerEvent::Trigger { .. });
        let gates = if is_trigger {
            self.gates()
        } else {
            UNREAD_GATES
        };
        let now_ms = self.deps.clock.monotonic_ms();
        let mut controller = self.controller.lock().map_err(|_| DriverError::Poisoned)?;
        let closed = self.close_in_flight.load(Ordering::SeqCst)
            || self.install_guards.load(Ordering::SeqCst) > 0;
        if is_trigger && closed {
            return Ok(Step::IGNORED);
        }
        let effects = controller.handle(now_ms, &gates, ev);
        if controller.phase().capture().is_some() {
            self.idle_due.store(true, Ordering::SeqCst);
        }
        let closing = effects.iter().any(closes_overlays).then(|| {
            self.close_in_flight.store(true, Ordering::SeqCst);
            FlagGuard(&self.close_in_flight)
        });
        let delivering = effects
            .iter()
            .any(|effect| matches!(effect, Effect::DeliverDirect { .. }))
            .then(|| CountGuard::new(&self.deliveries));
        Ok(Step {
            effects,
            _closing: closing,
            _delivering: delivering,
        })
    }

    fn gates(&self) -> Gates {
        Gates {
            permission: self.deps.permission.screen_recording(),
            session: self.deps.system.session_state(),
            quick_card_visible: self.deps.ui.quick_card_visible(),
        }
    }

    fn run(&self, effect: Effect, queue: &mut FollowUps) {
        let ui = &self.deps.ui;
        match effect {
            Effect::OpenOnboarding => log_failure("open_onboarding", ui.open_onboarding()),
            Effect::HideQuickCard { capture } => match ui.hide_quick_card() {
                Ok(()) => queue.push(ControllerEvent::QuickCardHidden { capture }),
                Err(error) => {
                    tracing::error!(code = "hide_card_failed", error = %error);
                    queue.push(ControllerEvent::EffectFailed {
                        capture,
                        effect: FailedEffect::HideQuickCard,
                    });
                }
            },
            Effect::CaptureAll { capture, mode } => queue.push(self.capture(capture, mode)),
            Effect::DeliverDirect {
                capture,
                monitor,
                rect,
                source,
            } => self.deliver_direct(capture, monitor, rect, source),
            Effect::PresentOverlays {
                capture,
                mode,
                intent,
                frames,
                windows,
            } => {
                let layout = self.layout();
                let span = tracing::info_span!(SPAN_OVERLAY_SHOW, monitors = frames.len());
                let presented = span.in_scope(|| {
                    ui.present_overlays(capture, mode, intent, &frames, &windows, &layout)
                });
                if let Err(error) = presented {
                    tracing::error!(code = "present_overlays_failed", error = %error);
                    queue.push(ControllerEvent::EffectFailed {
                        capture,
                        effect: FailedEffect::PresentOverlays,
                    });
                }
            }
            Effect::RevealOverlay {
                capture,
                monitor,
                focus,
            } => match ui.reveal_overlay(monitor, focus) {
                Ok(()) => self.log_first_paint(capture),
                Err(error) => {
                    tracing::error!(code = "reveal_overlay_failed", error = %error);
                    queue.push(ControllerEvent::EffectFailed {
                        capture,
                        effect: FailedEffect::RevealOverlay,
                    });
                }
            },
            Effect::ArmPaintTimeout { capture, after_ms } => self
                .deps
                .scheduler
                .schedule(after_ms, ScheduledEvent::PaintTimeout { capture }),
            Effect::ArmStageTimeout { capture, after_ms } => self
                .deps
                .scheduler
                .schedule(after_ms, ScheduledEvent::StageTimeout { capture }),
            Effect::ArmReadTimeout { capture, after_ms } => self
                .deps
                .scheduler
                .schedule(after_ms, ScheduledEvent::ReadTimeout { capture }),
            Effect::ShowReading { capture } => {
                log_failure("overlays_reading", ui.overlays_reading(capture));
            }
            Effect::CloseOverlays { capture, reason } => {
                log_failure("close_overlays", ui.close_overlays(capture, &reason));
            }
            Effect::FreeFrames { capture } => {
                self.deps.frames.remove(capture);
            }
            Effect::ReactivatePreviousApp => {
                if let Some(app) = self.previous_app() {
                    log_failure(
                        "reactivate_previous_app",
                        self.deps.app_info.reactivate(&app),
                    );
                }
            }
            Effect::Toast(key) => self.show_toast(key),
            Effect::RebuildOverlays { diff, layout } => {
                log_failure("rebuild_overlays", ui.rebuild_overlays(&layout, &diff));
            }
            Effect::ReRegisterShortcuts => {
                let report = self.deps.hotkeys.reregister();
                if report.any_failed() {
                    tracing::error!(
                        code = "effect_failed",
                        effect = "reregister_shortcuts",
                        failed = report.failed.len()
                    );
                }
            }
            Effect::RefreshMonitors => match self.reload_layout() {
                Ok((diff, layout)) => {
                    if !diff.is_empty() {
                        queue.push(ControllerEvent::TopologyChanged { diff, layout });
                    }
                }
                Err(error) => {
                    tracing::warn!(code = "refresh_monitors_failed", error = %error);
                }
            },
            Effect::RefreshTray => log_failure("refresh_tray", ui.refresh_tray()),
        }
    }

    fn load_missing_layout(&self) -> Result<(), CaptureError> {
        if self.layout().is_empty() {
            self.reload_layout()?;
        }
        Ok(())
    }

    fn reload_layout(&self) -> Result<(TopologyDiff, MonitorLayout), CaptureError> {
        let mut new = self.deps.capturer.monitors()?;
        (self.deps.enrich_layout)(&mut new);
        let previous = self.layout.replace(new.clone());
        Ok((topology_diff(&previous, &new), new))
    }

    fn capture(&self, capture: CaptureId, mode: CaptureMode) -> ControllerEvent {
        let loaded = self.load_missing_layout();
        let layout = self.layout();
        let cursor = self.deps.ui.cursor_monitor(&layout);
        let result = loaded.and_then(|()| self.capture_output(capture, mode, &layout, cursor));
        ControllerEvent::Captured {
            capture,
            result,
            layout,
            cursor,
        }
    }

    fn capture_output(
        &self,
        capture: CaptureId,
        mode: CaptureMode,
        layout: &MonitorLayout,
        cursor: Option<MonitorId>,
    ) -> Result<CaptureOutput, CaptureError> {
        if self.capture_in_flight.swap(true, Ordering::SeqCst) {
            return Err(CaptureError::Backend {
                operation: "capture",
                detail: "busy".to_owned(),
            });
        }
        let _in_flight = FlagGuard(&self.capture_in_flight);
        match mode {
            CaptureMode::Area | CaptureMode::Text => {
                self.capture_overlays(capture, OverlayMode::Area, layout, cursor)
            }
            CaptureMode::Window => {
                self.capture_overlays(capture, OverlayMode::Window, layout, cursor)
            }
            CaptureMode::Full => {
                let monitor = cursor
                    .and_then(|id| layout.get(id))
                    .or_else(|| layout.monitors().iter().find(|m| m.is_primary))
                    .or_else(|| layout.monitors().first())
                    .ok_or(CaptureError::NoMonitors)?;
                let rect = PhysRect {
                    x: 0,
                    y: 0,
                    width: monitor.physical.width,
                    height: monitor.physical.height,
                };
                self.capture_direct(capture, layout, (monitor.id, rect), ShotSource::Full)
            }
            CaptureMode::Recapture => {
                let last = self.deps.last_area.last_area();
                match last.and_then(|last| resolve_last_area(layout, &last)) {
                    Some(target) => {
                        self.capture_direct(capture, layout, target, ShotSource::Recapture)
                    }
                    None => self.capture_overlays(capture, OverlayMode::Area, layout, cursor),
                }
            }
        }
    }

    fn capture_overlays(
        &self,
        capture: CaptureId,
        mode: OverlayMode,
        layout: &MonitorLayout,
        cursor: Option<MonitorId>,
    ) -> Result<CaptureOutput, CaptureError> {
        check_capture_budget(layout)?;
        let capturer = &self.deps.capturer;
        let ui = &self.deps.ui;
        let (frames, raw) = std::thread::scope(|scope| {
            let span = tracing::info_span!(SPAN_WINDOW_LIST);
            let listing = spawn_traced(scope, "window-list", move || {
                span.in_scope(|| capturer.windows(layout))
            });
            let preparing = cursor.and_then(|id| layout.get(id)).map(|monitor| {
                spawn_traced(scope, "cursor-overlay", move || {
                    ui.prepare_cursor_overlay(monitor)
                })
            });
            let frames = self.capture_frames(capture, || capturer.capture_all(layout));
            if let Some(preparing) = preparing {
                await_overlay(preparing);
            }
            (frames, joined_windows(listing))
        });
        let frames = frames?;
        let own_pid = self.deps.app_info.own_pid().cast_unsigned();
        let windows = window_targets(&raw, layout, capturer.desktop_space(), own_pid);
        Ok(CaptureOutput::Overlay {
            mode,
            frames,
            windows,
        })
    }

    fn capture_direct(
        &self,
        capture: CaptureId,
        layout: &MonitorLayout,
        (monitor, rect): (MonitorId, PhysRect),
        source: ShotSource,
    ) -> Result<CaptureOutput, CaptureError> {
        let info = layout
            .get(monitor)
            .ok_or(CaptureError::MonitorGone { monitor: monitor.0 })?;
        check_monitor_budget(info)?;
        self.capture_frames(capture, || {
            let frame = self.deps.capturer.capture_monitor(layout, monitor)?;
            Ok(vec![frame])
        })?;
        Ok(CaptureOutput::Direct {
            monitor,
            rect,
            source,
        })
    }

    fn deliver_direct(
        &self,
        capture: CaptureId,
        monitor: MonitorId,
        rect: PhysRect,
        source: ShotSource,
    ) {
        let delivered = self
            .take_direct(capture, monitor, rect, source)
            .and_then(|direct| self.deps.direct.deliver(direct));
        if let Err(error) = delivered {
            tracing::error!(code = "direct_delivery_failed", error = %error);
            if error == DirectError::FrameMissing {
                self.show_toast(ToastKey::CaptureFailed);
            }
        }
    }

    fn take_direct(
        &self,
        capture: CaptureId,
        monitor: MonitorId,
        rect: PhysRect,
        source: ShotSource,
    ) -> Result<DirectCapture, DirectError> {
        let layout = self.layout();
        let info = layout.get(monitor).ok_or(DirectError::FrameMissing)?;
        let frame = self.deps.frames.take(capture, monitor).map_err(|error| {
            tracing::error!(code = "direct_frame_missing", error = %error);
            DirectError::FrameMissing
        })?;
        Ok(DirectCapture {
            capture,
            monitor: info.clone(),
            rect,
            source,
            source_app: self.previous_app(),
            frame_size: PhysSize {
                width: frame.meta.width,
                height: frame.meta.height,
            },
            rgba: frame.bytes,
        })
    }

    fn capture_frames(
        &self,
        capture: CaptureId,
        shoot: impl FnOnce() -> Result<Vec<Frame>, CaptureError>,
    ) -> Result<Vec<FrameMeta>, CaptureError> {
        let span = tracing::info_span!(SPAN_CAPTURE);
        let _entered = span.enter();
        let frames = match catch_unwind(AssertUnwindSafe(shoot)) {
            Ok(captured) => captured?,
            Err(_payload) => {
                tracing::error!(code = "capture_panicked");
                return Err(CaptureError::Backend {
                    operation: "capture",
                    detail: "panic".to_owned(),
                });
            }
        };
        let cache = &self.deps.frames;
        cache
            .insert(capture, frames)
            .and_then(|_evicted| cache.metas(capture))
            .map_err(|error| CaptureError::Backend {
                operation: "frame_cache",
                detail: error.to_string(),
            })
    }

    pub fn show_toast(&self, key: ToastKey) {
        let monitor = self.presenter.cursor_monitor();
        self.presenter.show(key, BTreeMap::new(), None, monitor);
    }
}

pub struct ReadGuard {
    driver: Arc<CaptureDriver>,
    capture: CaptureId,
}

impl ReadGuard {
    pub fn capture(&self) -> CaptureId {
        self.capture
    }

    pub fn finish(&self) -> Result<bool, DriverError> {
        self.driver.finish(self.capture, FinishAction::Ocr)
    }
}

impl Drop for ReadGuard {
    fn drop(&mut self) {
        let capture = self.capture;
        let closed = self
            .driver
            .dispatch(ControllerEvent::ReadFailed { capture });
        log_failure("close_abandoned_read", closed);
    }
}

pub struct InstallGuard {
    driver: Arc<CaptureDriver>,
}

impl Drop for InstallGuard {
    fn drop(&mut self) {
        self.driver.install_guards.fetch_sub(1, Ordering::SeqCst);
    }
}

const UNREAD_GATES: Gates = Gates {
    permission: PermissionState::Granted,
    session: SessionState::Active,
    quick_card_visible: false,
};

struct FlagGuard<'a>(&'a AtomicBool);

impl Drop for FlagGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

struct CountGuard<'a>(&'a AtomicUsize);

impl<'a> CountGuard<'a> {
    fn new(count: &'a AtomicUsize) -> Self {
        count.fetch_add(1, Ordering::SeqCst);
        Self(count)
    }
}

impl Drop for CountGuard<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

fn spawn_traced<'scope, T: Send + 'scope>(
    scope: &'scope Scope<'scope, '_>,
    name: &'static str,
    job: impl FnOnce() -> T + Send + 'scope,
) -> std::io::Result<ScopedJoinHandle<'scope, T>> {
    let subscriber = tracing::dispatcher::get_default(Clone::clone);
    std::thread::Builder::new()
        .name(name.to_owned())
        .spawn_scoped(scope, move || {
            tracing::dispatcher::with_default(&subscriber, job)
        })
}

fn await_overlay(preparing: std::io::Result<ScopedJoinHandle<'_, Result<(), UiError>>>) {
    match preparing.map(ScopedJoinHandle::join) {
        Ok(Ok(Ok(()))) => {}
        Ok(Ok(Err(error))) => tracing::warn!(code = "prepare_overlay_failed", error = %error),
        Ok(Err(_payload)) => tracing::warn!(code = "prepare_overlay_failed", panicked = true),
        Err(error) => tracing::warn!(code = "prepare_overlay_failed", error = %error),
    }
}

type WindowListing<'scope> = ScopedJoinHandle<'scope, Result<Vec<RawWindow>, CaptureError>>;

fn joined_windows(listing: std::io::Result<WindowListing<'_>>) -> Vec<RawWindow> {
    match listing.map(ScopedJoinHandle::join) {
        Ok(Ok(Ok(windows))) => return windows,
        Ok(Ok(Err(error))) => tracing::warn!(code = "window_list_failed", error = %error),
        Ok(Err(_payload)) => tracing::error!(code = "window_list_failed", panicked = true),
        Err(error) => tracing::error!(code = "window_list_failed", error = %error),
    }
    Vec::new()
}

fn closes_overlays(effect: &Effect) -> bool {
    matches!(
        effect,
        Effect::CloseOverlays { .. } | Effect::ReactivatePreviousApp
    )
}

fn arms_timeout(effect: &Effect) -> bool {
    matches!(
        effect,
        Effect::ArmPaintTimeout { .. }
            | Effect::ArmStageTimeout { .. }
            | Effect::ArmReadTimeout { .. }
    )
}

fn log_failure<E: std::fmt::Display>(effect: &'static str, result: Result<(), E>) {
    if let Err(error) = result {
        tracing::error!(code = "effect_failed", effect, error = %error);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capture::mock::{DriverMocks, layout_of, monitor};
    use crate::ui_port::mock::UiMethod;

    const TRIGGER: ControllerEvent = ControllerEvent::Trigger {
        mode: CaptureMode::Area,
    };

    fn driver() -> Arc<CaptureDriver> {
        let layout = layout_of(vec![monitor(1, 0.0, 4.0, 3.0, 2.0)]);
        let mocks = DriverMocks::new(layout.clone(), 77);
        Arc::new(CaptureDriver::new(
            mocks.deps(Arc::new(|_| {})),
            ControllerConfig::default(),
            LayoutCell::new(layout),
        ))
    }

    #[test]
    fn refreshed_monitors_reach_the_shared_layout() {
        let before = layout_of(vec![monitor(1, 0.0, 4.0, 3.0, 2.0)]);
        let after = layout_of(vec![monitor(2, 0.0, 5.0, 3.0, 1.0)]);
        let mocks = DriverMocks::new(before.clone(), 77);
        let cell = LayoutCell::new(before);
        let driver = CaptureDriver::new(
            mocks.deps(Arc::new(|_| {})),
            ControllerConfig::default(),
            cell.clone(),
        );
        mocks.capturer.set_layout(Ok(after.clone()));
        assert!(!driver.refresh_monitors().unwrap().is_empty());
        assert_eq!(cell.get(), after);
        assert_eq!(driver.layout(), after);
    }

    #[test]
    fn a_direct_capture_without_its_frame_shows_a_toast() {
        let layout = layout_of(vec![monitor(1, 0.0, 4.0, 3.0, 2.0)]);
        let mocks = DriverMocks::new(layout.clone(), 77);
        let driver = CaptureDriver::new(
            mocks.deps(Arc::new(|_| {})),
            ControllerConfig::default(),
            LayoutCell::new(layout),
        );
        let rect = PhysRect {
            x: 0,
            y: 0,
            width: 2,
            height: 2,
        };
        for monitor in [1, 9] {
            driver.deliver_direct(CaptureId(1), MonitorId(monitor), rect, ShotSource::Full);
        }
        assert_eq!(mocks.ui.count(UiMethod::Toast), 2);
        assert_eq!(mocks.direct.delivered(), []);
    }

    #[test]
    fn follow_ups_are_bounded_at_16() {
        let mut queue = FollowUps::default();
        for _ in 0..MAX_FOLLOW_UPS {
            queue.push(ControllerEvent::DidWake);
        }
        assert!(!queue.overflowed);
        queue.push(TRIGGER);
        assert!(queue.overflowed);
        let drained = std::iter::from_fn(|| queue.pop()).count();
        assert_eq!(drained, MAX_FOLLOW_UPS);
        queue.push(ControllerEvent::DidWake);
        assert_eq!(queue.pop(), None);
    }

    #[test]
    fn poisoned_controller_lock_is_a_typed_error() {
        let driver = driver();
        let poisoner = Arc::clone(&driver);
        let joined = std::thread::spawn(move || {
            let _guard = poisoner.controller.lock().unwrap();
            panic!("poison the controller");
        })
        .join();
        assert!(joined.is_err());
        assert_eq!(driver.dispatch(TRIGGER), Err(DriverError::Poisoned));
        assert_eq!(driver.active_capture(), None);
    }
}
