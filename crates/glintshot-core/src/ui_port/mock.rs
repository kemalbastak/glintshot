use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use super::{
    ScheduledEvent, Scheduler, ShelfFrame, ShelfOpen, ToastId, ToastSpec, UiError, UiPort,
};
use crate::capture::CaptureId;
use crate::capture::controller::{CaptureIntent, CloseReason, OverlayMode};
use crate::capture::frame_cache::FrameMeta;
use crate::capture::window_list::WindowTarget;
use crate::editor::EditorEntry;
use crate::geometry::{MonitorId, MonitorInfo, MonitorLayout, TopologyDiff};
use crate::pin::{PinEntry, PinId};
use crate::quick_card::QuickCardView;
use crate::shots::{EditorId, Shot, ShotId};
use crate::spans::timed_main_thread;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiMethod {
    HideQuickCard,
    PrepareCursorOverlay,
    PresentOverlays,
    RevealOverlay,
    OverlaysReading,
    CloseOverlays,
    RebuildOverlays,
    OpenOnboarding,
    ShowQuickCard,
    HideQuickCardView,
    Toast,
    CloseToast,
    RefreshTray,
    OpenEditor,
    FocusEditor,
    CloseEditor,
    OpenPin,
    ClosePin,
    ShowShelf,
    RevealShelf,
    FrameShelf,
    HideShelf,
}

impl UiMethod {
    fn operation(self) -> &'static str {
        match self {
            Self::HideQuickCard => "hide_quick_card",
            Self::PrepareCursorOverlay => "prepare_cursor_overlay",
            Self::PresentOverlays => "present_overlays",
            Self::RevealOverlay => "reveal_overlay",
            Self::OverlaysReading => "overlays_reading",
            Self::CloseOverlays => "close_overlays",
            Self::RebuildOverlays => "rebuild_overlays",
            Self::OpenOnboarding => "open_onboarding",
            Self::ShowQuickCard => "show_quick_card",
            Self::HideQuickCardView => "hide_quick_card_view",
            Self::Toast => "toast",
            Self::CloseToast => "close_toast",
            Self::RefreshTray => "refresh_tray",
            Self::OpenEditor => "open_editor",
            Self::FocusEditor => "focus_editor",
            Self::CloseEditor => "close_editor",
            Self::OpenPin => "open_pin",
            Self::ClosePin => "close_pin",
            Self::ShowShelf => "show_shelf",
            Self::RevealShelf => "reveal_shelf",
            Self::FrameShelf => "frame_shelf",
            Self::HideShelf => "hide_shelf",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum UiCall {
    HideQuickCard,
    PrepareCursorOverlay {
        monitor: MonitorId,
    },
    PresentOverlays {
        capture: CaptureId,
        mode: OverlayMode,
        intent: CaptureIntent,
        frames: Vec<FrameMeta>,
        windows: Vec<WindowTarget>,
        layout: MonitorLayout,
    },
    RevealOverlay {
        monitor: MonitorId,
        focus: bool,
    },
    OverlaysReading {
        capture: CaptureId,
    },
    CloseOverlays {
        capture: CaptureId,
        reason: CloseReason,
    },
    RebuildOverlays {
        layout: MonitorLayout,
        diff: TopologyDiff,
    },
    OpenOnboarding,
    ShowQuickCard {
        view: QuickCardView,
        monitor: MonitorId,
    },
    HideQuickCardView,
    Toast {
        spec: ToastSpec,
        monitor: Option<MonitorId>,
    },
    CloseToast {
        id: ToastId,
    },
    RefreshTray,
    OpenEditor {
        id: EditorId,
        shot: ShotId,
    },
    FocusEditor {
        id: EditorId,
    },
    CloseEditor {
        id: EditorId,
    },
    OpenPin {
        entry: PinEntry,
    },
    ClosePin {
        id: PinId,
    },
    ShowShelf {
        open: ShelfOpen,
        monitor: MonitorId,
    },
    RevealShelf,
    FrameShelf {
        frame: ShelfFrame,
        monitor: MonitorId,
    },
    HideShelf {
        generation: u64,
        animate: bool,
    },
}

impl UiCall {
    pub fn method(&self) -> UiMethod {
        match self {
            Self::HideQuickCard => UiMethod::HideQuickCard,
            Self::PrepareCursorOverlay { .. } => UiMethod::PrepareCursorOverlay,
            Self::PresentOverlays { .. } => UiMethod::PresentOverlays,
            Self::RevealOverlay { .. } => UiMethod::RevealOverlay,
            Self::OverlaysReading { .. } => UiMethod::OverlaysReading,
            Self::CloseOverlays { .. } => UiMethod::CloseOverlays,
            Self::RebuildOverlays { .. } => UiMethod::RebuildOverlays,
            Self::OpenOnboarding => UiMethod::OpenOnboarding,
            Self::ShowQuickCard { .. } => UiMethod::ShowQuickCard,
            Self::HideQuickCardView => UiMethod::HideQuickCardView,
            Self::Toast { .. } => UiMethod::Toast,
            Self::CloseToast { .. } => UiMethod::CloseToast,
            Self::RefreshTray => UiMethod::RefreshTray,
            Self::OpenEditor { .. } => UiMethod::OpenEditor,
            Self::FocusEditor { .. } => UiMethod::FocusEditor,
            Self::CloseEditor { .. } => UiMethod::CloseEditor,
            Self::OpenPin { .. } => UiMethod::OpenPin,
            Self::ClosePin { .. } => UiMethod::ClosePin,
            Self::ShowShelf { .. } => UiMethod::ShowShelf,
            Self::RevealShelf => UiMethod::RevealShelf,
            Self::FrameShelf { .. } => UiMethod::FrameShelf,
            Self::HideShelf { .. } => UiMethod::HideShelf,
        }
    }
}

pub type UiHook = Arc<dyn Fn() + Send + Sync>;

#[derive(Default)]
struct UiState {
    calls: Vec<UiCall>,
    quick_card_visible: bool,
    cursor: Option<MonitorId>,
    failing: Vec<UiMethod>,
    hooks: Vec<(UiMethod, UiHook)>,
}

#[derive(Default)]
pub struct MockUi {
    state: Mutex<UiState>,
}

impl MockUi {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_quick_card_visible(&self, visible: bool) {
        lock(&self.state).quick_card_visible = visible;
    }

    pub fn set_cursor_monitor(&self, monitor: Option<MonitorId>) {
        lock(&self.state).cursor = monitor;
    }

    pub fn set_fail(&self, method: UiMethod, fail: bool) {
        let mut state = lock(&self.state);
        state.failing.retain(|m| *m != method);
        if fail {
            state.failing.push(method);
        }
    }

    pub fn set_hook(&self, method: UiMethod, hook: UiHook) {
        let mut state = lock(&self.state);
        state.hooks.retain(|(m, _)| *m != method);
        state.hooks.push((method, hook));
    }

    pub fn calls(&self) -> Vec<UiCall> {
        lock(&self.state).calls.clone()
    }

    pub fn methods(&self) -> Vec<UiMethod> {
        lock(&self.state).calls.iter().map(UiCall::method).collect()
    }

    pub fn count(&self, method: UiMethod) -> usize {
        lock(&self.state)
            .calls
            .iter()
            .filter(|c| c.method() == method)
            .count()
    }

    fn record(&self, call: UiCall) -> Result<(), UiError> {
        let method = call.method();
        let (hook, fail) = {
            let mut state = lock(&self.state);
            state.calls.push(call);
            let hook = state
                .hooks
                .iter()
                .find(|(m, _)| *m == method)
                .map(|(_, hook)| Arc::clone(hook));
            (hook, state.failing.contains(&method))
        };
        if let Some(hook) = hook {
            hook();
        }
        if fail {
            return Err(UiError::Tauri {
                operation: method.operation(),
            });
        }
        Ok(())
    }

    fn record_card(&self, call: UiCall, visible: bool) -> Result<(), UiError> {
        self.record(call)?;
        lock(&self.state).quick_card_visible = visible;
        Ok(())
    }
}

impl UiPort for MockUi {
    fn quick_card_visible(&self) -> bool {
        lock(&self.state).quick_card_visible
    }

    fn hide_quick_card(&self) -> Result<(), UiError> {
        timed_main_thread("hide_quick_card", || {
            self.record_card(UiCall::HideQuickCard, false)
        })
    }

    fn prepare_cursor_overlay(&self, monitor: &MonitorInfo) -> Result<(), UiError> {
        self.record(UiCall::PrepareCursorOverlay {
            monitor: monitor.id,
        })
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
        self.record(UiCall::PresentOverlays {
            capture,
            mode,
            intent,
            frames: frames.to_vec(),
            windows: windows.to_vec(),
            layout: layout.clone(),
        })
    }

    fn reveal_overlay(&self, monitor: MonitorId, focus: bool) -> Result<(), UiError> {
        self.record(UiCall::RevealOverlay { monitor, focus })
    }

    fn overlays_reading(&self, capture: CaptureId) -> Result<(), UiError> {
        self.record(UiCall::OverlaysReading { capture })
    }

    fn close_overlays(&self, capture: CaptureId, reason: &CloseReason) -> Result<(), UiError> {
        self.record(UiCall::CloseOverlays {
            capture,
            reason: *reason,
        })
    }

    fn rebuild_overlays(&self, layout: &MonitorLayout, diff: &TopologyDiff) -> Result<(), UiError> {
        self.record(UiCall::RebuildOverlays {
            layout: layout.clone(),
            diff: diff.clone(),
        })
    }

    fn cursor_monitor(&self, _layout: &MonitorLayout) -> Option<MonitorId> {
        lock(&self.state).cursor
    }

    fn open_onboarding(&self) -> Result<(), UiError> {
        self.record(UiCall::OpenOnboarding)
    }

    fn show_quick_card(&self, view: &QuickCardView, monitor: &MonitorInfo) -> Result<(), UiError> {
        timed_main_thread("show_quick_card", || {
            self.record_card(
                UiCall::ShowQuickCard {
                    view: view.clone(),
                    monitor: monitor.id,
                },
                true,
            )
        })
    }

    fn hide_quick_card_view(&self) -> Result<(), UiError> {
        self.record_card(UiCall::HideQuickCardView, false)
    }

    fn toast(&self, spec: &ToastSpec, monitor: Option<&MonitorInfo>) -> Result<(), UiError> {
        self.record(UiCall::Toast {
            spec: spec.clone(),
            monitor: monitor.map(|m| m.id),
        })
    }

    fn close_toast(&self, id: ToastId) -> Result<(), UiError> {
        self.record(UiCall::CloseToast { id })
    }

    fn refresh_tray(&self) -> Result<(), UiError> {
        self.record(UiCall::RefreshTray)
    }

    fn open_editor(&self, entry: &EditorEntry, shot: &Shot) -> Result<(), UiError> {
        self.record(UiCall::OpenEditor {
            id: entry.id,
            shot: shot.id,
        })
    }

    fn focus_editor(&self, id: EditorId) -> Result<(), UiError> {
        self.record(UiCall::FocusEditor { id })
    }

    fn close_editor(&self, id: EditorId) -> Result<(), UiError> {
        self.record(UiCall::CloseEditor { id })
    }

    fn open_pin(&self, entry: &PinEntry) -> Result<(), UiError> {
        self.record(UiCall::OpenPin {
            entry: entry.clone(),
        })
    }

    fn close_pin(&self, id: PinId) -> Result<(), UiError> {
        self.record(UiCall::ClosePin { id })
    }

    fn show_shelf(&self, open: &ShelfOpen, monitor: &MonitorInfo) -> Result<(), UiError> {
        self.record(UiCall::ShowShelf {
            open: open.clone(),
            monitor: monitor.id,
        })
    }

    fn reveal_shelf(&self) -> Result<(), UiError> {
        self.record(UiCall::RevealShelf)
    }

    fn frame_shelf(&self, frame: &ShelfFrame, monitor: &MonitorInfo) -> Result<(), UiError> {
        self.record(UiCall::FrameShelf {
            frame: *frame,
            monitor: monitor.id,
        })
    }

    fn hide_shelf(&self, generation: u64, animate: bool) -> Result<(), UiError> {
        self.record(UiCall::HideShelf {
            generation,
            animate,
        })
    }
}

#[derive(Debug, Default)]
pub struct MockScheduler {
    queue: Mutex<VecDeque<(u64, ScheduledEvent)>>,
}

impl MockScheduler {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn scheduled(&self) -> Vec<(u64, ScheduledEvent)> {
        lock(&self.queue).iter().copied().collect()
    }

    pub fn fire_next(&self) -> Option<ScheduledEvent> {
        lock(&self.queue).pop_front().map(|(_, ev)| ev)
    }
}

impl Scheduler for MockScheduler {
    fn schedule(&self, after_ms: u64, ev: ScheduledEvent) {
        lock(&self.queue).push_back((after_ms, ev));
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;
    use crate::capture::controller::ToastKey;
    use crate::capture::mock::{layout_of, monitor};
    use crate::geometry::{shelf_frame, shelf_range};
    use crate::quick_card::CardStatus;
    use crate::settings::ShelfPosition;
    use crate::shots::ShotId;
    use crate::spans::trace_capture::capture_trace;
    use crate::ui_port::ToastId;

    fn view() -> QuickCardView {
        QuickCardView {
            shot_id: ShotId(5),
            width: 8,
            height: 6,
            status: CardStatus::Copied,
        }
    }

    #[test]
    fn calls_are_logged_in_order() {
        let ui = MockUi::new();
        let port: &dyn UiPort = &ui;
        let layout = layout_of(vec![monitor(1, 0.0, 4.0, 3.0, 2.0)]);
        port.open_onboarding().unwrap();
        port.reveal_overlay(MonitorId(1), true).unwrap();
        port.close_overlays(CaptureId(3), &CloseReason::Cancelled)
            .unwrap();
        port.rebuild_overlays(&layout, &TopologyDiff::default())
            .unwrap();
        port.refresh_tray().unwrap();
        assert_eq!(
            ui.calls(),
            [
                UiCall::OpenOnboarding,
                UiCall::RevealOverlay {
                    monitor: MonitorId(1),
                    focus: true
                },
                UiCall::CloseOverlays {
                    capture: CaptureId(3),
                    reason: CloseReason::Cancelled
                },
                UiCall::RebuildOverlays {
                    layout,
                    diff: TopologyDiff::default()
                },
                UiCall::RefreshTray,
            ]
        );
        assert_eq!(ui.count(UiMethod::RefreshTray), 1);
    }

    #[test]
    fn fail_switch_is_per_method_and_still_logs() {
        let ui = MockUi::new();
        ui.set_fail(UiMethod::Toast, true);
        let spec = ToastSpec {
            id: ToastId(1),
            key: ToastKey::CaptureFailed,
            params: Default::default(),
            action: None,
        };
        assert_eq!(
            ui.toast(&spec, None),
            Err(UiError::Tauri { operation: "toast" })
        );
        assert_eq!(ui.open_onboarding(), Ok(()));
        ui.set_fail(UiMethod::Toast, false);
        assert_eq!(ui.toast(&spec, None), Ok(()));
        assert_eq!(
            ui.methods(),
            [UiMethod::Toast, UiMethod::OpenOnboarding, UiMethod::Toast]
        );
    }

    #[test]
    fn quick_card_switch_follows_show_and_hide() {
        let ui = MockUi::new();
        let info = monitor(1, 0.0, 4.0, 3.0, 2.0);
        assert!(!ui.quick_card_visible());
        ui.show_quick_card(&view(), &info).unwrap();
        assert!(ui.quick_card_visible());
        ui.set_fail(UiMethod::HideQuickCard, true);
        assert!(ui.hide_quick_card().is_err());
        assert!(ui.quick_card_visible());
        ui.set_fail(UiMethod::HideQuickCard, false);
        ui.hide_quick_card().unwrap();
        assert!(!ui.quick_card_visible());
        ui.set_quick_card_visible(true);
        ui.hide_quick_card_view().unwrap();
        assert!(!ui.quick_card_visible());
    }

    #[test]
    fn each_shelf_call_is_logged_once_and_can_fail() {
        let ui = MockUi::new();
        let port: &dyn UiPort = &ui;
        let info = monitor(2, 0.0, 1440.0, 900.0, 2.0);
        let frame = ShelfFrame {
            position: ShelfPosition::Left,
            size: 380.0,
            range: shelf_range(ShelfPosition::Left, &info),
            rect: shelf_frame(ShelfPosition::Left, 380.0, &info),
        };
        let open = ShelfOpen {
            generation: 7,
            frame,
            saving: true,
            saving_any: true,
            saving_images: false,
            mask_sensitive: true,
            page: None,
        };
        let call_all = || {
            [
                port.show_shelf(&open, &info),
                port.reveal_shelf(),
                port.frame_shelf(&frame, &info),
                port.hide_shelf(7, true),
            ]
        };
        assert_eq!(call_all(), [const { Ok(()) }; 4]);
        assert_eq!(
            ui.calls(),
            [
                UiCall::ShowShelf {
                    open: open.clone(),
                    monitor: MonitorId(2)
                },
                UiCall::RevealShelf,
                UiCall::FrameShelf {
                    frame,
                    monitor: MonitorId(2)
                },
                UiCall::HideShelf {
                    generation: 7,
                    animate: true
                },
            ]
        );
        for method in ui.methods() {
            ui.set_fail(method, true);
        }
        let failed = |operation| Err(UiError::Tauri { operation });
        assert_eq!(
            call_all(),
            ["show_shelf", "reveal_shelf", "frame_shelf", "hide_shelf"].map(failed)
        );
    }

    #[test]
    fn card_show_and_hide_record_main_thread() {
        let ui = MockUi::new();
        let info = monitor(1, 0.0, 4.0, 3.0, 2.0);
        let (_, trace) = capture_trace(|| {
            ui.show_quick_card(&view(), &info).unwrap();
            ui.hide_quick_card().unwrap();
        });
        assert!(
            trace.contains("main_thread{op=\"show_quick_card\""),
            "{trace}"
        );
        assert!(
            trace.contains("main_thread{op=\"hide_quick_card\""),
            "{trace}"
        );
    }

    #[test]
    fn hook_runs_inside_the_hooked_call_only() {
        let ui = MockUi::new();
        let runs = Arc::new(AtomicU32::new(0));
        let counter = Arc::clone(&runs);
        ui.set_hook(
            UiMethod::RefreshTray,
            Arc::new(move || {
                counter.fetch_add(1, Ordering::SeqCst);
            }),
        );
        ui.open_onboarding().unwrap();
        assert_eq!(runs.load(Ordering::SeqCst), 0);
        ui.refresh_tray().unwrap();
        assert_eq!(runs.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn scheduler_records_and_fires_in_order() {
        let scheduler = MockScheduler::new();
        let port: &dyn Scheduler = &scheduler;
        let stage = ScheduledEvent::StageTimeout {
            capture: CaptureId(1),
        };
        let paint = ScheduledEvent::PaintTimeout {
            capture: CaptureId(1),
        };
        port.schedule(5_000, stage);
        port.schedule(2_000, paint);
        assert_eq!(scheduler.scheduled(), [(5_000, stage), (2_000, paint)]);
        assert_eq!(scheduler.fire_next(), Some(stage));
        assert_eq!(scheduler.fire_next(), Some(paint));
        assert_eq!(scheduler.fire_next(), None);
    }
}
