use serde::{Deserialize, Serialize};

use super::frame_cache::FrameMeta;
use super::window_list::WindowTarget;
use super::{CaptureError, CaptureId};
use crate::geometry::{MonitorId, MonitorLayout, PhysRect, TopologyDiff};
use crate::shots::ShotSource;
use crate::system::{PermissionState, SessionState};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CaptureMode {
    Area,
    Window,
    Full,
    Recapture,
    Text,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureIntent {
    Capture,
    Text,
}

impl CaptureMode {
    fn intent(self) -> CaptureIntent {
        match self {
            Self::Text => CaptureIntent::Text,
            Self::Area | Self::Window | Self::Full | Self::Recapture => CaptureIntent::Capture,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverlayMode {
    Area,
    Window,
}

#[derive(Debug, Clone, PartialEq)]
pub enum CaptureOutput {
    Overlay {
        mode: OverlayMode,
        frames: Vec<FrameMeta>,
        windows: Vec<WindowTarget>,
    },
    Direct {
        monitor: MonitorId,
        rect: PhysRect,
        source: ShotSource,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gates {
    pub permission: PermissionState,
    pub session: SessionState,
    pub quick_card_visible: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ControllerConfig {
    pub debounce_ms: u64,
    pub paint_timeout_ms: u64,
    pub stage_timeout_ms: u64,
}

impl Default for ControllerConfig {
    fn default() -> Self {
        Self {
            debounce_ms: 300,
            paint_timeout_ms: 2_000,
            stage_timeout_ms: 5_000,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Phase {
    Idle,
    HidingCard {
        capture: CaptureId,
        mode: CaptureMode,
    },
    Capturing {
        capture: CaptureId,
        mode: CaptureMode,
    },
    Presenting {
        capture: CaptureId,
        pending: Vec<MonitorId>,
    },
    Active {
        capture: CaptureId,
    },
    Reading {
        capture: CaptureId,
    },
}

impl Phase {
    pub fn capture(&self) -> Option<CaptureId> {
        match self {
            Self::Idle => None,
            Self::HidingCard { capture, .. }
            | Self::Capturing { capture, .. }
            | Self::Presenting { capture, .. }
            | Self::Active { capture }
            | Self::Reading { capture } => Some(*capture),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FinishAction {
    Done,
    Copy,
    Save,
    Pin,
    Ocr,
}

impl FinishAction {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Done => "done",
            Self::Copy => "copy",
            Self::Save => "save",
            Self::Pin => "pin",
            Self::Ocr => "ocr",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseReason {
    Finished(FinishAction),
    Cancelled,
    DisplayChanged,
    Failed,
    PaintTimeout,
    ReadTimeout,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadState {
    Reading,
    TimedOut,
    Ended,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailedEffect {
    HideQuickCard,
    PresentOverlays,
    RevealOverlay,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ControllerEvent {
    Trigger {
        mode: CaptureMode,
    },
    QuickCardHidden {
        capture: CaptureId,
    },
    Captured {
        capture: CaptureId,
        result: Result<CaptureOutput, CaptureError>,
        layout: MonitorLayout,
        cursor: Option<MonitorId>,
    },
    OverlayPainted {
        capture: CaptureId,
        monitor: MonitorId,
    },
    PaintTimeout {
        capture: CaptureId,
    },
    StageTimeout {
        capture: CaptureId,
    },
    EffectFailed {
        capture: CaptureId,
        effect: FailedEffect,
    },
    Finish {
        capture: CaptureId,
        action: FinishAction,
    },
    ReadText {
        capture: CaptureId,
        limit_ms: u64,
    },
    ReadTimeout {
        capture: CaptureId,
    },
    ReadFailed {
        capture: CaptureId,
    },
    Cancel {
        capture: CaptureId,
    },
    TopologyChanged {
        diff: TopologyDiff,
        layout: MonitorLayout,
    },
    DidWake,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ToastKey {
    CaptureFailed,
    DisplayChanged,
    TooLarge,
    ClipboardFailed,
    SaveFailed,
    SaveFolderFallback,
    SettingsReset,
    ImageInvalid,
    TooManyEditors,
    TooManyPins,
    TextCopied,
    NoTextFound,
    OcrTooLarge,
    OcrTimeout,
    OcrNoEngine,
    OcrBusy,
    OcrFailed,
    ActionFailed,
    CopiedPressPaste,
    PasteTruncated,
    HistoryLowDisk,
    HistoryImagesFull,
    HistoryReset,
    HistoryNewer,
}

impl ToastKey {
    pub fn i18n_key(self) -> &'static str {
        match self {
            Self::CaptureFailed => "toast.captureFailed",
            Self::DisplayChanged => "toast.displayChanged",
            Self::TooLarge => "toast.tooLarge",
            Self::ClipboardFailed => "toast.clipboardFailed",
            Self::SaveFailed => "toast.saveFailed",
            Self::SaveFolderFallback => "toast.saveFolderFallback",
            Self::SettingsReset => "toast.settingsReset",
            Self::ImageInvalid => "toast.imageInvalid",
            Self::TooManyEditors => "toast.tooManyEditors",
            Self::TooManyPins => "toast.tooManyPins",
            Self::TextCopied => "toast.textCopied",
            Self::NoTextFound => "toast.noTextFound",
            Self::OcrTooLarge => "toast.ocrTooLarge",
            Self::OcrTimeout => "toast.ocrTimeout",
            Self::OcrNoEngine => "toast.ocrNoEngine",
            Self::OcrBusy => "toast.ocrBusy",
            Self::OcrFailed => "toast.ocrFailed",
            Self::ActionFailed => "error.generic",
            Self::CopiedPressPaste => "toast.copiedPressPaste",
            Self::PasteTruncated => "toast.pasteTruncated",
            Self::HistoryLowDisk => "toast.historyLowDisk",
            Self::HistoryImagesFull => "toast.historyImagesFull",
            Self::HistoryReset => "toast.historyReset",
            Self::HistoryNewer => "toast.historyNewer",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    OpenOnboarding,
    HideQuickCard {
        capture: CaptureId,
    },
    CaptureAll {
        capture: CaptureId,
        mode: CaptureMode,
    },
    PresentOverlays {
        capture: CaptureId,
        mode: OverlayMode,
        intent: CaptureIntent,
        frames: Vec<FrameMeta>,
        windows: Vec<WindowTarget>,
    },
    DeliverDirect {
        capture: CaptureId,
        monitor: MonitorId,
        rect: PhysRect,
        source: ShotSource,
    },
    RevealOverlay {
        capture: CaptureId,
        monitor: MonitorId,
        focus: bool,
    },
    ArmPaintTimeout {
        capture: CaptureId,
        after_ms: u64,
    },
    ArmStageTimeout {
        capture: CaptureId,
        after_ms: u64,
    },
    ArmReadTimeout {
        capture: CaptureId,
        after_ms: u64,
    },
    ShowReading {
        capture: CaptureId,
    },
    CloseOverlays {
        capture: CaptureId,
        reason: CloseReason,
    },
    FreeFrames {
        capture: CaptureId,
    },
    ReactivatePreviousApp,
    Toast(ToastKey),
    RebuildOverlays {
        diff: TopologyDiff,
        layout: MonitorLayout,
    },
    ReRegisterShortcuts,
    RefreshMonitors,
    RefreshTray,
}

#[derive(Debug)]
pub struct CaptureController {
    cfg: ControllerConfig,
    phase: Phase,
    last_trigger_ms: Option<u64>,
    next_capture_id: u64,
    focus_monitor: Option<MonitorId>,
    timed_out_read: Option<CaptureId>,
}

impl CaptureController {
    pub fn new(cfg: ControllerConfig) -> Self {
        Self {
            cfg,
            phase: Phase::Idle,
            last_trigger_ms: None,
            next_capture_id: 1,
            focus_monitor: None,
            timed_out_read: None,
        }
    }

    pub fn phase(&self) -> &Phase {
        &self.phase
    }

    pub fn read_state(&self, capture: CaptureId) -> ReadState {
        if self.is_reading(capture) {
            ReadState::Reading
        } else if self.timed_out_read == Some(capture) {
            ReadState::TimedOut
        } else {
            ReadState::Ended
        }
    }

    pub fn handle(&mut self, now_ms: u64, gates: &Gates, ev: ControllerEvent) -> Vec<Effect> {
        match ev {
            ControllerEvent::Trigger { mode } => self.on_trigger(now_ms, gates, mode),
            ControllerEvent::QuickCardHidden { capture }
            | ControllerEvent::EffectFailed {
                capture,
                effect: FailedEffect::HideQuickCard,
            } => self.on_card_out_of_the_way(capture),
            ControllerEvent::Captured {
                capture,
                result,
                cursor,
                ..
            } => self.on_captured(capture, result, cursor),
            ControllerEvent::OverlayPainted { capture, monitor } => {
                self.on_painted(capture, monitor)
            }
            ControllerEvent::PaintTimeout { capture } => {
                if !self.waits_for_focused_paint(capture) {
                    return Vec::new();
                }
                let mut effects = self.close(capture, CloseReason::PaintTimeout);
                effects.push(Effect::Toast(ToastKey::CaptureFailed));
                effects
            }
            ControllerEvent::StageTimeout { capture } => {
                if !self.before_overlays(capture) {
                    return Vec::new();
                }
                self.phase = Phase::Idle;
                vec![
                    Effect::FreeFrames { capture },
                    Effect::Toast(ToastKey::CaptureFailed),
                ]
            }
            ControllerEvent::EffectFailed { capture, effect } => {
                if !self.overlays_open(capture) {
                    return Vec::new();
                }
                self.phase = Phase::Idle;
                let mut effects = vec![
                    Effect::CloseOverlays {
                        capture,
                        reason: CloseReason::Failed,
                    },
                    Effect::FreeFrames { capture },
                ];
                if effect == FailedEffect::RevealOverlay {
                    effects.push(Effect::ReactivatePreviousApp);
                }
                effects.push(Effect::Toast(ToastKey::CaptureFailed));
                effects
            }
            ControllerEvent::Finish { capture, action } => {
                let accepted = match action {
                    FinishAction::Ocr => self.is_reading(capture),
                    FinishAction::Done
                    | FinishAction::Copy
                    | FinishAction::Save
                    | FinishAction::Pin => self.overlays_open(capture),
                };
                if !accepted {
                    return Vec::new();
                }
                self.close(capture, CloseReason::Finished(action))
            }
            ControllerEvent::ReadText { capture, limit_ms } => self.on_read_text(capture, limit_ms),
            ControllerEvent::ReadTimeout { capture } => {
                let effects =
                    self.abandon_read(capture, CloseReason::ReadTimeout, ToastKey::OcrTimeout);
                if !effects.is_empty() {
                    self.timed_out_read = Some(capture);
                }
                effects
            }
            ControllerEvent::ReadFailed { capture } => {
                self.abandon_read(capture, CloseReason::Failed, ToastKey::OcrFailed)
            }
            ControllerEvent::Cancel { capture } => {
                if !self.overlays_open(capture) && !self.is_reading(capture) {
                    return Vec::new();
                }
                self.close(capture, CloseReason::Cancelled)
            }
            ControllerEvent::TopologyChanged { diff, layout } => {
                if diff.is_empty() {
                    return Vec::new();
                }
                let mut effects = match self.phase.capture() {
                    Some(capture) => {
                        let mut effects = self.close(capture, CloseReason::DisplayChanged);
                        effects.push(Effect::Toast(ToastKey::DisplayChanged));
                        effects
                    }
                    None => Vec::new(),
                };
                effects.push(Effect::RebuildOverlays { diff, layout });
                effects
            }
            ControllerEvent::DidWake => {
                vec![Effect::ReRegisterShortcuts, Effect::RefreshMonitors]
            }
        }
    }

    fn on_trigger(&mut self, now_ms: u64, gates: &Gates, mode: CaptureMode) -> Vec<Effect> {
        if self.phase != Phase::Idle || gates.session != SessionState::Active {
            return Vec::new();
        }
        let debounced = self
            .last_trigger_ms
            .is_some_and(|last| now_ms.saturating_sub(last) < self.cfg.debounce_ms);
        if debounced {
            return Vec::new();
        }
        self.last_trigger_ms = Some(now_ms);
        if gates.permission == PermissionState::NotGranted {
            return vec![Effect::OpenOnboarding];
        }
        let capture = CaptureId(self.next_capture_id);
        self.next_capture_id = self.next_capture_id.saturating_add(1);
        let watchdog = Effect::ArmStageTimeout {
            capture,
            after_ms: self.cfg.stage_timeout_ms,
        };
        if gates.quick_card_visible {
            self.phase = Phase::HidingCard { capture, mode };
            vec![Effect::HideQuickCard { capture }, watchdog]
        } else {
            self.phase = Phase::Capturing { capture, mode };
            vec![Effect::CaptureAll { capture, mode }, watchdog]
        }
    }

    fn on_card_out_of_the_way(&mut self, capture: CaptureId) -> Vec<Effect> {
        let mode = match self.phase {
            Phase::HidingCard { capture: c, mode } if c == capture => mode,
            _ => return Vec::new(),
        };
        self.phase = Phase::Capturing { capture, mode };
        vec![Effect::CaptureAll { capture, mode }]
    }

    fn on_captured(
        &mut self,
        capture: CaptureId,
        result: Result<CaptureOutput, CaptureError>,
        cursor: Option<MonitorId>,
    ) -> Vec<Effect> {
        let intent = match self.phase {
            Phase::Capturing { capture: c, mode } if c == capture => mode.intent(),
            _ => {
                let stale = self.phase.capture() != Some(capture);
                return if stale && result.is_ok() {
                    vec![Effect::FreeFrames { capture }]
                } else {
                    Vec::new()
                };
            }
        };
        self.phase = Phase::Idle;
        let (mode, frames, windows) = match result {
            Ok(CaptureOutput::Overlay {
                mode,
                frames,
                windows,
            }) => (mode, frames, windows),
            Ok(CaptureOutput::Direct {
                monitor,
                rect,
                source,
            }) => {
                return vec![
                    Effect::DeliverDirect {
                        capture,
                        monitor,
                        rect,
                        source,
                    },
                    Effect::FreeFrames { capture },
                ];
            }
            Err(CaptureError::PermissionDenied) => return vec![Effect::OpenOnboarding],
            Err(CaptureError::TooLarge { .. }) => return vec![Effect::Toast(ToastKey::TooLarge)],
            Err(_) => return vec![Effect::Toast(ToastKey::CaptureFailed)],
        };
        let Some(first) = frames.first() else {
            return vec![
                Effect::FreeFrames { capture },
                Effect::Toast(ToastKey::CaptureFailed),
            ];
        };
        let pending: Vec<MonitorId> = frames.iter().map(|f| f.monitor).collect();
        self.focus_monitor = cursor
            .filter(|c| pending.contains(c))
            .or(Some(first.monitor));
        self.phase = Phase::Presenting { capture, pending };
        vec![
            Effect::PresentOverlays {
                capture,
                mode,
                intent,
                frames,
                windows,
            },
            Effect::ArmPaintTimeout {
                capture,
                after_ms: self.cfg.paint_timeout_ms,
            },
        ]
    }

    fn on_painted(&mut self, capture: CaptureId, monitor: MonitorId) -> Vec<Effect> {
        let Phase::Presenting {
            capture: current,
            pending,
        } = &mut self.phase
        else {
            return Vec::new();
        };
        if *current != capture {
            return Vec::new();
        }
        let Some(index) = pending.iter().position(|m| *m == monitor) else {
            return Vec::new();
        };
        pending.remove(index);
        if pending.is_empty() {
            self.phase = Phase::Active { capture };
        }
        vec![Effect::RevealOverlay {
            capture,
            monitor,
            focus: self.focus_monitor == Some(monitor),
        }]
    }

    fn on_read_text(&mut self, capture: CaptureId, limit_ms: u64) -> Vec<Effect> {
        if !self.overlays_open(capture) {
            return Vec::new();
        }
        let every_page_painted = matches!(self.phase, Phase::Active { .. });
        self.phase = Phase::Reading { capture };
        let mut effects = vec![
            Effect::ArmReadTimeout {
                capture,
                after_ms: limit_ms,
            },
            Effect::ShowReading { capture },
        ];
        if every_page_painted {
            effects.push(Effect::FreeFrames { capture });
        }
        effects
    }

    fn abandon_read(
        &mut self,
        capture: CaptureId,
        reason: CloseReason,
        toast: ToastKey,
    ) -> Vec<Effect> {
        if !self.is_reading(capture) {
            return Vec::new();
        }
        let mut effects = self.close(capture, reason);
        effects.push(Effect::Toast(toast));
        effects
    }

    fn is_reading(&self, capture: CaptureId) -> bool {
        self.phase == Phase::Reading { capture }
    }

    fn before_overlays(&self, capture: CaptureId) -> bool {
        matches!(
            self.phase,
            Phase::HidingCard { capture: c, .. } | Phase::Capturing { capture: c, .. } if c == capture
        )
    }

    fn waits_for_focused_paint(&self, capture: CaptureId) -> bool {
        matches!(
            &self.phase,
            Phase::Presenting { capture: c, pending }
                if *c == capture && self.focus_monitor.is_none_or(|focus| pending.contains(&focus))
        )
    }

    fn overlays_open(&self, capture: CaptureId) -> bool {
        matches!(
            &self.phase,
            Phase::Presenting { capture: c, .. } | Phase::Active { capture: c } if *c == capture
        )
    }

    fn close(&mut self, capture: CaptureId, reason: CloseReason) -> Vec<Effect> {
        self.phase = Phase::Idle;
        vec![
            Effect::CloseOverlays { capture, reason },
            Effect::FreeFrames { capture },
            Effect::ReactivatePreviousApp,
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capture::frame_cache::FrameEncoding;
    use crate::capture::mock::{layout_of, monitor};
    use crate::clock::{Clock, LocalDateTime, MockClock};

    const NOON: LocalDateTime = LocalDateTime {
        year: 2026,
        month: 12,
        day: 11,
        hour: 12,
        minute: 0,
        second: 0,
    };

    const OPEN: Gates = Gates {
        permission: PermissionState::Granted,
        session: SessionState::Active,
        quick_card_visible: false,
    };

    const CARD_VISIBLE: Gates = Gates {
        quick_card_visible: true,
        ..OPEN
    };

    const DENIED: Gates = Gates {
        permission: PermissionState::NotGranted,
        ..OPEN
    };

    struct Rig {
        controller: CaptureController,
        clock: MockClock,
        gates: Gates,
    }

    impl Rig {
        fn new() -> Self {
            Self::with(OPEN)
        }

        fn with(gates: Gates) -> Self {
            Self {
                controller: CaptureController::new(ControllerConfig::default()),
                clock: MockClock::new(10_000, 1_800_000_000_000, NOON),
                gates,
            }
        }

        fn send(&mut self, ev: ControllerEvent) -> Vec<Effect> {
            self.controller
                .handle(self.clock.monotonic_ms(), &self.gates, ev)
        }

        fn phase(&self) -> Phase {
            self.controller.phase().clone()
        }

        fn in_hiding_card() -> Self {
            let mut rig = Self::with(CARD_VISIBLE);
            rig.send(TRIGGER);
            assert_eq!(
                rig.phase(),
                Phase::HidingCard {
                    capture: ID,
                    mode: CaptureMode::Area
                }
            );
            rig
        }

        fn in_capturing() -> Self {
            let mut rig = Self::new();
            rig.send(TRIGGER);
            assert_eq!(
                rig.phase(),
                Phase::Capturing {
                    capture: ID,
                    mode: CaptureMode::Area
                }
            );
            rig
        }

        fn in_presenting() -> Self {
            let mut rig = Self::in_capturing();
            rig.send(captured(ID, Ok(metas(ID, &[1, 2])), Some(MonitorId(2))));
            assert_eq!(
                rig.phase(),
                Phase::Presenting {
                    capture: ID,
                    pending: vec![MonitorId(1), MonitorId(2)]
                }
            );
            rig
        }

        fn in_active() -> Self {
            let mut rig = Self::in_presenting();
            rig.send(painted(ID, 1));
            rig.send(painted(ID, 2));
            assert_eq!(rig.phase(), Phase::Active { capture: ID });
            rig
        }

        fn in_reading() -> Self {
            let mut rig = Self::in_active();
            rig.send(READ);
            assert_eq!(rig.phase(), Phase::Reading { capture: ID });
            rig
        }

        fn non_idle() -> Vec<(&'static str, Self)> {
            vec![
                ("hiding_card", Self::in_hiding_card()),
                ("capturing", Self::in_capturing()),
                ("presenting", Self::in_presenting()),
                ("active", Self::in_active()),
                ("reading", Self::in_reading()),
            ]
        }
    }

    const ID: CaptureId = CaptureId(1);
    const TRIGGER: ControllerEvent = ControllerEvent::Trigger {
        mode: CaptureMode::Area,
    };
    const LIMIT_MS: u64 = 13_000;
    const READ: ControllerEvent = ControllerEvent::ReadText {
        capture: ID,
        limit_ms: LIMIT_MS,
    };
    const MODES: [CaptureMode; 5] = [
        CaptureMode::Area,
        CaptureMode::Window,
        CaptureMode::Full,
        CaptureMode::Recapture,
        CaptureMode::Text,
    ];

    fn layout() -> MonitorLayout {
        layout_of(vec![
            monitor(1, 0.0, 4.0, 3.0, 2.0),
            monitor(2, 4.0, 5.0, 3.0, 1.0),
        ])
    }

    fn metas(capture: CaptureId, monitors: &[u32]) -> Vec<FrameMeta> {
        monitors
            .iter()
            .map(|id| FrameMeta {
                capture,
                monitor: MonitorId(*id),
                width: 8,
                height: 6,
                encoding: FrameEncoding::Rgba8,
            })
            .collect()
    }

    fn captured(
        capture: CaptureId,
        result: Result<Vec<FrameMeta>, CaptureError>,
        cursor: Option<MonitorId>,
    ) -> ControllerEvent {
        captured_output(
            capture,
            result.map(|frames| CaptureOutput::Overlay {
                mode: OverlayMode::Area,
                frames,
                windows: Vec::new(),
            }),
            cursor,
        )
    }

    fn captured_output(
        capture: CaptureId,
        result: Result<CaptureOutput, CaptureError>,
        cursor: Option<MonitorId>,
    ) -> ControllerEvent {
        ControllerEvent::Captured {
            capture,
            result,
            layout: layout(),
            cursor,
        }
    }

    const CROP: PhysRect = PhysRect {
        x: 1,
        y: 2,
        width: 3,
        height: 4,
    };

    fn direct() -> CaptureOutput {
        CaptureOutput::Direct {
            monitor: MonitorId(2),
            rect: CROP,
            source: ShotSource::Full,
        }
    }

    fn painted(capture: CaptureId, monitor: u32) -> ControllerEvent {
        ControllerEvent::OverlayPainted {
            capture,
            monitor: MonitorId(monitor),
        }
    }

    fn backend_error() -> CaptureError {
        CaptureError::Backend {
            operation: "capture_all",
            detail: "boom".to_owned(),
        }
    }

    fn added_monitor() -> TopologyDiff {
        TopologyDiff {
            added: vec![MonitorId(3)],
            ..TopologyDiff::default()
        }
    }

    fn capture_count(effects: &[Effect]) -> usize {
        effects
            .iter()
            .filter(|e| matches!(e, Effect::CaptureAll { .. }))
            .count()
    }

    fn fail_capture(rig: &mut Rig, capture: CaptureId) {
        let effects = rig.send(captured(capture, Err(backend_error()), None));
        assert_eq!(effects, [Effect::Toast(ToastKey::CaptureFailed)]);
    }

    #[test]
    fn trigger_starts_capture_with_stage_watchdog() {
        let mut rig = Rig::new();
        assert_eq!(
            rig.send(TRIGGER),
            [
                Effect::CaptureAll {
                    capture: ID,
                    mode: CaptureMode::Area
                },
                Effect::ArmStageTimeout {
                    capture: ID,
                    after_ms: 5_000
                }
            ]
        );
        assert_eq!(
            rig.phase(),
            Phase::Capturing {
                capture: ID,
                mode: CaptureMode::Area
            }
        );
    }

    fn start(rig: &mut Rig, mode: CaptureMode) -> Vec<Effect> {
        rig.send(ControllerEvent::Trigger { mode })
    }

    #[test]
    fn every_mode_passes_the_same_gates() {
        for mode in MODES {
            let watchdog = Effect::ArmStageTimeout {
                capture: ID,
                after_ms: 5_000,
            };
            let capturing = Effect::CaptureAll { capture: ID, mode };

            let mut open = Rig::new();
            assert_eq!(
                start(&mut open, mode),
                [capturing.clone(), watchdog.clone()]
            );
            assert_eq!(open.phase(), Phase::Capturing { capture: ID, mode });
            fail_capture(&mut open, ID);
            open.clock.advance(299);
            assert_eq!(start(&mut open, mode), [], "{mode:?} debounce");
            open.clock.advance(1);
            assert_eq!(capture_count(&start(&mut open, mode)), 1, "{mode:?}");

            let mut card = Rig::with(CARD_VISIBLE);
            assert_eq!(
                start(&mut card, mode),
                [Effect::HideQuickCard { capture: ID }, watchdog]
            );
            assert_eq!(card.phase(), Phase::HidingCard { capture: ID, mode });
            assert_eq!(
                card.send(ControllerEvent::QuickCardHidden { capture: ID }),
                [capturing]
            );
            assert_eq!(card.phase(), Phase::Capturing { capture: ID, mode });

            let mut denied = Rig::with(DENIED);
            assert_eq!(start(&mut denied, mode), [Effect::OpenOnboarding]);

            let mut locked = Rig::with(Gates {
                session: SessionState::Locked,
                ..OPEN
            });
            assert_eq!(start(&mut locked, mode), [], "{mode:?} locked");

            for (name, mut rig) in Rig::non_idle() {
                rig.clock.advance(1_000);
                assert_eq!(start(&mut rig, mode), [], "{mode:?} {name}");
            }
        }
    }

    #[test]
    fn the_debounce_is_shared_by_all_modes() {
        let mut rig = Rig::new();
        start(&mut rig, CaptureMode::Full);
        rig.send(captured_output(ID, Ok(direct()), None));
        rig.clock.advance(299);
        assert_eq!(start(&mut rig, CaptureMode::Window), []);
        rig.clock.advance(1);
        assert_eq!(capture_count(&start(&mut rig, CaptureMode::Window)), 1);
    }

    #[test]
    fn overlays_get_the_mode_and_the_windows_of_the_capture() {
        for mode in [OverlayMode::Area, OverlayMode::Window] {
            let windows = vec![WindowTarget {
                id: 7,
                monitor: MonitorId(1),
                rect: CROP,
            }];
            let mut rig = Rig::in_capturing();
            let effects = rig.send(captured_output(
                ID,
                Ok(CaptureOutput::Overlay {
                    mode,
                    frames: metas(ID, &[1]),
                    windows: windows.clone(),
                }),
                None,
            ));
            assert_eq!(
                effects[0],
                Effect::PresentOverlays {
                    capture: ID,
                    mode,
                    intent: CaptureIntent::Capture,
                    frames: metas(ID, &[1]),
                    windows
                }
            );
        }
    }

    #[test]
    fn only_a_text_capture_presents_overlays_for_text() {
        for (gates, mode, expected) in [
            (OPEN, CaptureMode::Text, CaptureIntent::Text),
            (CARD_VISIBLE, CaptureMode::Text, CaptureIntent::Text),
            (OPEN, CaptureMode::Recapture, CaptureIntent::Capture),
        ] {
            let mut rig = Rig::with(gates);
            start(&mut rig, mode);
            rig.send(ControllerEvent::QuickCardHidden { capture: ID });
            let effects = rig.send(captured(ID, Ok(metas(ID, &[1])), None));
            assert!(
                matches!(
                    effects[0],
                    Effect::PresentOverlays { intent, .. } if intent == expected
                ),
                "{mode:?} {effects:?}"
            );
        }
    }

    #[test]
    fn a_direct_capture_is_delivered_once_and_leaves_the_focus_alone() {
        let mut rig = Rig::in_capturing();
        assert_eq!(
            rig.send(captured_output(ID, Ok(direct()), Some(MonitorId(2)))),
            [
                Effect::DeliverDirect {
                    capture: ID,
                    monitor: MonitorId(2),
                    rect: CROP,
                    source: ShotSource::Full
                },
                Effect::FreeFrames { capture: ID }
            ]
        );
        assert_eq!(rig.phase(), Phase::Idle);
        let again = rig.send(captured_output(ID, Ok(direct()), None));
        assert_eq!(again, [Effect::FreeFrames { capture: ID }]);
        assert_eq!(rig.send(ControllerEvent::StageTimeout { capture: ID }), []);
    }

    #[test]
    fn a_direct_capture_after_the_stage_timeout_is_dropped() {
        let mut rig = Rig::in_capturing();
        rig.send(ControllerEvent::StageTimeout { capture: ID });
        assert_eq!(
            rig.send(captured_output(ID, Ok(direct()), None)),
            [Effect::FreeFrames { capture: ID }]
        );
    }

    #[test]
    fn debounce_299_vs_301() {
        for (gap, expected) in [(299, 1), (300, 2), (301, 2)] {
            let mut rig = Rig::new();
            let mut captures = capture_count(&rig.send(TRIGGER));
            fail_capture(&mut rig, ID);
            rig.clock.advance(gap);
            captures += capture_count(&rig.send(TRIGGER));
            assert_eq!(captures, expected, "gap {gap}");
        }
    }

    #[test]
    fn debounce_counts_from_the_last_accepted_trigger() {
        let mut rig = Rig::new();
        rig.send(TRIGGER);
        fail_capture(&mut rig, ID);
        rig.clock.advance(200);
        assert_eq!(rig.send(TRIGGER), []);
        rig.clock.advance(200);
        assert_eq!(capture_count(&rig.send(TRIGGER)), 1);
    }

    #[test]
    fn trigger_while_overlay_open_ignored() {
        for (name, mut rig) in Rig::non_idle() {
            let before = rig.phase();
            rig.clock.advance(1_000);
            assert_eq!(rig.send(TRIGGER), [], "{name}");
            assert_eq!(rig.phase(), before, "{name}");
        }
    }

    #[test]
    fn trigger_while_locked_ignored() {
        for session in [
            SessionState::Locked,
            SessionState::ScreenSaver,
            SessionState::Inactive,
        ] {
            let mut rig = Rig::with(Gates { session, ..OPEN });
            assert_eq!(rig.send(TRIGGER), [], "{session:?}");
            assert_eq!(rig.phase(), Phase::Idle);
            rig.gates = OPEN;
            assert_eq!(capture_count(&rig.send(TRIGGER)), 1);
        }
    }

    #[test]
    fn denied_opens_onboarding_zero_captures() {
        let mut rig = Rig::with(DENIED);
        assert_eq!(rig.send(TRIGGER), [Effect::OpenOnboarding]);
        assert_eq!(rig.phase(), Phase::Idle);
        rig.clock.advance(299);
        assert_eq!(rig.send(TRIGGER), []);
    }

    #[test]
    fn granted_to_denied_reopens_onboarding() {
        let mut rig = Rig::new();
        assert_eq!(capture_count(&rig.send(TRIGGER)), 1);
        fail_capture(&mut rig, ID);
        rig.gates = DENIED;
        rig.clock.advance(1_000);
        assert_eq!(rig.send(TRIGGER), [Effect::OpenOnboarding]);
        assert_eq!(rig.phase(), Phase::Idle);
    }

    #[test]
    fn permission_denied_during_capture_opens_onboarding() {
        let mut rig = Rig::in_capturing();
        assert_eq!(
            rig.send(captured(ID, Err(CaptureError::PermissionDenied), None)),
            [Effect::OpenOnboarding]
        );
        assert_eq!(rig.phase(), Phase::Idle);
    }

    #[test]
    fn card_hidden_before_capture() {
        let mut rig = Rig::with(CARD_VISIBLE);
        assert_eq!(
            rig.send(TRIGGER),
            [
                Effect::HideQuickCard { capture: ID },
                Effect::ArmStageTimeout {
                    capture: ID,
                    after_ms: 5_000
                }
            ]
        );
        assert_eq!(
            rig.phase(),
            Phase::HidingCard {
                capture: ID,
                mode: CaptureMode::Area
            }
        );
        assert_eq!(
            rig.send(ControllerEvent::QuickCardHidden {
                capture: CaptureId(2)
            }),
            []
        );
        assert_eq!(
            rig.send(ControllerEvent::QuickCardHidden { capture: ID }),
            [Effect::CaptureAll {
                capture: ID,
                mode: CaptureMode::Area
            }]
        );
        assert_eq!(
            rig.phase(),
            Phase::Capturing {
                capture: ID,
                mode: CaptureMode::Area
            }
        );
    }

    #[test]
    fn hide_card_error_still_captures() {
        let mut rig = Rig::in_hiding_card();
        assert_eq!(
            rig.send(ControllerEvent::EffectFailed {
                capture: ID,
                effect: FailedEffect::HideQuickCard
            }),
            [Effect::CaptureAll {
                capture: ID,
                mode: CaptureMode::Area
            }]
        );
        assert_eq!(
            rig.phase(),
            Phase::Capturing {
                capture: ID,
                mode: CaptureMode::Area
            }
        );
    }

    #[test]
    fn capture_error_toast_no_overlay() {
        let mut rig = Rig::in_capturing();
        assert_eq!(
            rig.send(captured(ID, Err(backend_error()), Some(MonitorId(1)))),
            [Effect::Toast(ToastKey::CaptureFailed)]
        );
        assert_eq!(rig.phase(), Phase::Idle);
    }

    #[test]
    fn black_frame_presents() {
        let mut rig = Rig::in_capturing();
        let frames = metas(ID, &[1, 2]);
        assert_eq!(
            rig.send(captured(ID, Ok(frames.clone()), Some(MonitorId(1)))),
            [
                Effect::PresentOverlays {
                    capture: ID,
                    mode: OverlayMode::Area,
                    intent: CaptureIntent::Capture,
                    frames,
                    windows: Vec::new()
                },
                Effect::ArmPaintTimeout {
                    capture: ID,
                    after_ms: 2_000
                }
            ]
        );
        assert_eq!(
            rig.phase(),
            Phase::Presenting {
                capture: ID,
                pending: vec![MonitorId(1), MonitorId(2)]
            }
        );
    }

    #[test]
    fn capture_without_frames_fails() {
        let mut rig = Rig::in_capturing();
        assert_eq!(
            rig.send(captured(ID, Ok(Vec::new()), None)),
            [
                Effect::FreeFrames { capture: ID },
                Effect::Toast(ToastKey::CaptureFailed)
            ]
        );
        assert_eq!(rig.phase(), Phase::Idle);
    }

    fn too_large() -> CaptureError {
        CaptureError::TooLarge {
            total_pixels: 200_000_001,
            limit: 200_000_000,
        }
    }

    #[test]
    fn too_large_refused() {
        let mut rig = Rig::in_capturing();
        assert_eq!(
            rig.send(captured(ID, Err(too_large()), None)),
            [Effect::Toast(ToastKey::TooLarge)]
        );
    }

    #[test]
    fn too_large_returns_idle() {
        let mut rig = Rig::in_capturing();
        rig.send(captured(ID, Err(too_large()), None));
        assert_eq!(rig.phase(), Phase::Idle);
        rig.clock.advance(301);
        assert_eq!(
            rig.send(TRIGGER)[0],
            Effect::CaptureAll {
                capture: CaptureId(2),
                mode: CaptureMode::Area
            }
        );
    }

    #[test]
    fn overlay_painted_reveals_and_focuses_cursor_monitor() {
        let mut rig = Rig::in_presenting();
        assert_eq!(
            rig.send(painted(ID, 2)),
            [Effect::RevealOverlay {
                capture: ID,
                monitor: MonitorId(2),
                focus: true
            }]
        );
        assert_eq!(
            rig.phase(),
            Phase::Presenting {
                capture: ID,
                pending: vec![MonitorId(1)]
            }
        );
        assert_eq!(rig.send(painted(ID, 2)), []);
        assert_eq!(rig.send(painted(ID, 9)), []);
        assert_eq!(rig.send(painted(CaptureId(7), 1)), []);
        assert_eq!(
            rig.send(painted(ID, 1)),
            [Effect::RevealOverlay {
                capture: ID,
                monitor: MonitorId(1),
                focus: false
            }]
        );
        assert_eq!(rig.phase(), Phase::Active { capture: ID });
        assert_eq!(rig.send(painted(ID, 1)), []);
    }

    #[test]
    fn unknown_cursor_monitor_focuses_the_first_frame() {
        for cursor in [None, Some(MonitorId(9))] {
            let mut rig = Rig::in_capturing();
            rig.send(captured(ID, Ok(metas(ID, &[1, 2])), cursor));
            let focused: Vec<bool> = [2, 1]
                .into_iter()
                .flat_map(|m| rig.send(painted(ID, m)))
                .map(|e| matches!(e, Effect::RevealOverlay { focus: true, .. }))
                .collect();
            assert_eq!(focused, [false, true], "{cursor:?}");
        }
    }

    #[test]
    fn paint_timeout_cancels() {
        let mut rig = Rig::in_presenting();
        assert_eq!(
            rig.send(ControllerEvent::PaintTimeout {
                capture: CaptureId(2)
            }),
            []
        );
        assert_eq!(
            rig.send(ControllerEvent::PaintTimeout { capture: ID }),
            [
                Effect::CloseOverlays {
                    capture: ID,
                    reason: CloseReason::PaintTimeout
                },
                Effect::FreeFrames { capture: ID },
                Effect::ReactivatePreviousApp,
                Effect::Toast(ToastKey::CaptureFailed)
            ]
        );
        assert_eq!(rig.phase(), Phase::Idle);
    }

    #[test]
    fn a_slow_other_display_does_not_close_a_capture_painted_at_the_cursor() {
        let mut rig = Rig::in_presenting();
        rig.send(painted(ID, 2));
        assert_eq!(rig.send(ControllerEvent::PaintTimeout { capture: ID }), []);
        assert_eq!(
            rig.send(painted(ID, 1)),
            [Effect::RevealOverlay {
                capture: ID,
                monitor: MonitorId(1),
                focus: false
            }]
        );
        assert_eq!(rig.phase(), Phase::Active { capture: ID });
    }

    #[test]
    fn paint_timeout_closes_a_capture_painted_only_away_from_the_cursor() {
        let mut rig = Rig::in_presenting();
        rig.send(painted(ID, 1));
        let effects = rig.send(ControllerEvent::PaintTimeout { capture: ID });
        assert!(effects.contains(&Effect::CloseOverlays {
            capture: ID,
            reason: CloseReason::PaintTimeout
        }));
        assert_eq!(rig.phase(), Phase::Idle);
    }

    #[test]
    fn present_error_frees_and_idles() {
        for mut rig in [Rig::in_presenting(), Rig::in_active()] {
            assert_eq!(
                rig.send(ControllerEvent::EffectFailed {
                    capture: ID,
                    effect: FailedEffect::PresentOverlays
                }),
                [
                    Effect::CloseOverlays {
                        capture: ID,
                        reason: CloseReason::Failed
                    },
                    Effect::FreeFrames { capture: ID },
                    Effect::Toast(ToastKey::CaptureFailed)
                ]
            );
            assert_eq!(rig.phase(), Phase::Idle);
        }
    }

    #[test]
    fn reveal_error_frees_and_idles() {
        for mut rig in [Rig::in_presenting(), Rig::in_active()] {
            assert_eq!(
                rig.send(ControllerEvent::EffectFailed {
                    capture: ID,
                    effect: FailedEffect::RevealOverlay
                }),
                [
                    Effect::CloseOverlays {
                        capture: ID,
                        reason: CloseReason::Failed
                    },
                    Effect::FreeFrames { capture: ID },
                    Effect::ReactivatePreviousApp,
                    Effect::Toast(ToastKey::CaptureFailed)
                ]
            );
            assert_eq!(rig.phase(), Phase::Idle);
        }
    }

    #[test]
    fn stage_timeout_returns_idle() {
        for mut rig in [Rig::in_hiding_card(), Rig::in_capturing()] {
            assert_eq!(
                rig.send(ControllerEvent::StageTimeout {
                    capture: CaptureId(2)
                }),
                []
            );
            assert_eq!(
                rig.send(ControllerEvent::StageTimeout { capture: ID }),
                [
                    Effect::FreeFrames { capture: ID },
                    Effect::Toast(ToastKey::CaptureFailed)
                ]
            );
            assert_eq!(rig.phase(), Phase::Idle);
        }
    }

    #[test]
    fn late_captured_after_timeout_frees() {
        let mut rig = Rig::in_capturing();
        rig.send(ControllerEvent::StageTimeout { capture: ID });
        assert_eq!(
            rig.send(captured(ID, Ok(metas(ID, &[1])), None)),
            [Effect::FreeFrames { capture: ID }]
        );
        assert_eq!(rig.phase(), Phase::Idle);
        assert_eq!(rig.send(captured(ID, Err(backend_error()), None)), []);

        rig.clock.advance(301);
        rig.send(TRIGGER);
        let second = CaptureId(2);
        assert_eq!(
            rig.send(captured(ID, Ok(metas(ID, &[1])), None)),
            [Effect::FreeFrames { capture: ID }]
        );
        assert_eq!(
            rig.phase(),
            Phase::Capturing {
                capture: second,
                mode: CaptureMode::Area
            }
        );
    }

    #[test]
    fn duplicate_captured_for_the_open_capture_keeps_its_frames() {
        for mut rig in [Rig::in_presenting(), Rig::in_active()] {
            let before = rig.phase();
            assert_eq!(rig.send(captured(ID, Ok(metas(ID, &[1])), None)), []);
            assert_eq!(rig.phase(), before);
        }
    }

    #[test]
    fn finish_closes_frees_and_reactivates() {
        for action in [
            FinishAction::Done,
            FinishAction::Copy,
            FinishAction::Save,
            FinishAction::Pin,
        ] {
            for mut rig in [Rig::in_presenting(), Rig::in_active()] {
                assert_eq!(
                    rig.send(ControllerEvent::Finish {
                        capture: CaptureId(2),
                        action
                    }),
                    []
                );
                assert_eq!(
                    rig.send(ControllerEvent::Finish {
                        capture: ID,
                        action
                    }),
                    [
                        Effect::CloseOverlays {
                            capture: ID,
                            reason: CloseReason::Finished(action)
                        },
                        Effect::FreeFrames { capture: ID },
                        Effect::ReactivatePreviousApp
                    ]
                );
                assert_eq!(rig.phase(), Phase::Idle);
            }
        }
    }

    #[test]
    fn cancel_closes_frees_and_reactivates() {
        for mut rig in [Rig::in_presenting(), Rig::in_active(), Rig::in_reading()] {
            assert_eq!(
                rig.send(ControllerEvent::Cancel { capture: ID }),
                [
                    Effect::CloseOverlays {
                        capture: ID,
                        reason: CloseReason::Cancelled
                    },
                    Effect::FreeFrames { capture: ID },
                    Effect::ReactivatePreviousApp
                ]
            );
            assert_eq!(rig.phase(), Phase::Idle);
        }
    }

    #[test]
    fn finish_and_cancel_need_an_open_overlay() {
        for mut rig in [Rig::new(), Rig::in_hiding_card(), Rig::in_capturing()] {
            let before = rig.phase();
            assert_eq!(rig.send(ControllerEvent::Cancel { capture: ID }), []);
            assert_eq!(
                rig.send(ControllerEvent::Finish {
                    capture: ID,
                    action: FinishAction::Done
                }),
                []
            );
            assert_eq!(rig.phase(), before);
        }
    }

    fn closed(reason: CloseReason) -> Vec<Effect> {
        vec![
            Effect::CloseOverlays {
                capture: ID,
                reason,
            },
            Effect::FreeFrames { capture: ID },
            Effect::ReactivatePreviousApp,
        ]
    }

    #[test]
    fn reading_arms_its_limit_first_and_frees_the_frames_only_when_every_page_has_painted() {
        let arm = Effect::ArmReadTimeout {
            capture: ID,
            after_ms: LIMIT_MS,
        };
        let show = Effect::ShowReading { capture: ID };
        let mut partly_painted = Rig::in_presenting();
        partly_painted.send(painted(ID, 1));
        for (mut rig, expected) in [
            (
                Rig::in_active(),
                vec![
                    arm.clone(),
                    show.clone(),
                    Effect::FreeFrames { capture: ID },
                ],
            ),
            (partly_painted, vec![arm, show]),
        ] {
            assert_eq!(rig.send(READ), expected);
            assert_eq!(rig.phase(), Phase::Reading { capture: ID });
        }
    }

    #[test]
    fn text_is_read_only_from_an_open_overlay_and_once() {
        for mut rig in [
            Rig::new(),
            Rig::in_hiding_card(),
            Rig::in_capturing(),
            Rig::in_reading(),
        ] {
            let before = rig.phase();
            assert_eq!(rig.send(READ), [], "{before:?}");
            assert_eq!(rig.phase(), before);
        }
    }

    #[test]
    fn only_the_reader_finishes_a_read_and_it_finishes_nothing_else() {
        let finish = |action| ControllerEvent::Finish {
            capture: ID,
            action,
        };
        let mut reading = Rig::in_reading();
        for action in [
            FinishAction::Done,
            FinishAction::Copy,
            FinishAction::Save,
            FinishAction::Pin,
        ] {
            assert_eq!(reading.send(finish(action)), [], "{action:?}");
            assert_eq!(reading.phase(), Phase::Reading { capture: ID });
        }
        assert_eq!(
            reading.send(finish(FinishAction::Ocr)),
            closed(CloseReason::Finished(FinishAction::Ocr))
        );
        assert_eq!(reading.phase(), Phase::Idle);
        for mut rig in [Rig::in_presenting(), Rig::in_active()] {
            let before = rig.phase();
            assert_eq!(rig.send(finish(FinishAction::Ocr)), []);
            assert_eq!(rig.phase(), before);
        }
    }

    #[test]
    fn a_read_that_ends_without_text_closes_with_its_own_toast() {
        for (event, reason, toast) in [
            (
                ControllerEvent::ReadTimeout { capture: ID },
                CloseReason::ReadTimeout,
                ToastKey::OcrTimeout,
            ),
            (
                ControllerEvent::ReadFailed { capture: ID },
                CloseReason::Failed,
                ToastKey::OcrFailed,
            ),
        ] {
            let mut expected = closed(reason);
            expected.push(Effect::Toast(toast));
            assert_eq!(Rig::in_reading().send(event.clone()), expected);
            assert_eq!(Rig::in_active().send(event), []);
        }
    }

    #[test]
    fn late_paints_and_their_failures_do_not_disturb_a_read() {
        let mut rig = Rig::in_presenting();
        rig.send(painted(ID, 1));
        rig.send(READ);
        for event in [
            painted(ID, 2),
            ControllerEvent::PaintTimeout { capture: ID },
            ControllerEvent::EffectFailed {
                capture: ID,
                effect: FailedEffect::RevealOverlay,
            },
        ] {
            assert_eq!(rig.send(event.clone()), [], "{event:?}");
            assert_eq!(rig.phase(), Phase::Reading { capture: ID });
        }
    }

    #[test]
    fn read_state_tells_a_timeout_from_every_other_end() {
        let mut rig = Rig::in_active();
        assert_eq!(rig.controller.read_state(ID), ReadState::Ended);
        rig.send(READ);
        assert_eq!(rig.controller.read_state(ID), ReadState::Reading);
        assert_eq!(rig.controller.read_state(CaptureId(2)), ReadState::Ended);
        rig.send(ControllerEvent::ReadTimeout { capture: ID });
        assert_eq!(rig.controller.read_state(ID), ReadState::TimedOut);
        assert_eq!(rig.controller.read_state(CaptureId(2)), ReadState::Ended);

        let mut cancelled = Rig::in_reading();
        cancelled.send(ControllerEvent::Cancel { capture: ID });
        assert_eq!(cancelled.controller.read_state(ID), ReadState::Ended);
    }

    #[test]
    fn display_change_while_open_cancels_and_frees() {
        for (name, mut rig) in Rig::non_idle() {
            let effects = rig.send(ControllerEvent::TopologyChanged {
                diff: added_monitor(),
                layout: layout(),
            });
            assert_eq!(
                effects,
                [
                    Effect::CloseOverlays {
                        capture: ID,
                        reason: CloseReason::DisplayChanged
                    },
                    Effect::FreeFrames { capture: ID },
                    Effect::ReactivatePreviousApp,
                    Effect::Toast(ToastKey::DisplayChanged),
                    Effect::RebuildOverlays {
                        diff: added_monitor(),
                        layout: layout()
                    }
                ],
                "{name}"
            );
            assert_eq!(rig.phase(), Phase::Idle, "{name}");
        }
    }

    #[test]
    fn display_change_idle_rebuilds() {
        let mut rig = Rig::new();
        assert_eq!(
            rig.send(ControllerEvent::TopologyChanged {
                diff: added_monitor(),
                layout: layout()
            }),
            [Effect::RebuildOverlays {
                diff: added_monitor(),
                layout: layout()
            }]
        );
        assert_eq!(rig.phase(), Phase::Idle);
    }

    #[test]
    fn empty_topology_diff_changes_nothing() {
        for (name, mut rig) in Rig::non_idle() {
            let before = rig.phase();
            assert_eq!(
                rig.send(ControllerEvent::TopologyChanged {
                    diff: TopologyDiff::default(),
                    layout: layout()
                }),
                [],
                "{name}"
            );
            assert_eq!(rig.phase(), before, "{name}");
        }
    }

    #[test]
    fn topology_changed_carries_layout() {
        let new_layout = layout_of(vec![
            monitor(1, 0.0, 4.0, 3.0, 2.0),
            monitor(3, 4.0, 7.0, 3.0, 1.0),
        ]);
        let diff = TopologyDiff {
            added: vec![MonitorId(3)],
            removed: vec![MonitorId(2)],
            changed: Vec::new(),
        };
        for mut rig in [Rig::new(), Rig::in_active()] {
            let effects = rig.send(ControllerEvent::TopologyChanged {
                diff: diff.clone(),
                layout: new_layout.clone(),
            });
            assert_eq!(
                effects.last(),
                Some(&Effect::RebuildOverlays {
                    diff: diff.clone(),
                    layout: new_layout.clone()
                })
            );
        }
    }

    #[test]
    fn wake_reregisters_once() {
        let mut idle = vec![("idle", Rig::new())];
        idle.extend(Rig::non_idle());
        for (name, mut rig) in idle {
            let before = rig.phase();
            assert_eq!(
                rig.send(ControllerEvent::DidWake),
                [Effect::ReRegisterShortcuts, Effect::RefreshMonitors],
                "{name}"
            );
            assert_eq!(rig.phase(), before, "{name}");
        }
    }

    #[test]
    fn stale_events_have_zero_effects() {
        let stale = CaptureId(99);
        let events = [
            ControllerEvent::QuickCardHidden { capture: stale },
            captured(stale, Err(backend_error()), None),
            painted(stale, 1),
            ControllerEvent::PaintTimeout { capture: stale },
            ControllerEvent::StageTimeout { capture: stale },
            ControllerEvent::EffectFailed {
                capture: stale,
                effect: FailedEffect::RevealOverlay,
            },
            ControllerEvent::Finish {
                capture: stale,
                action: FinishAction::Done,
            },
            ControllerEvent::ReadText {
                capture: stale,
                limit_ms: LIMIT_MS,
            },
            ControllerEvent::ReadTimeout { capture: stale },
            ControllerEvent::ReadFailed { capture: stale },
            ControllerEvent::Cancel { capture: stale },
        ];
        let mut rigs = vec![("idle", Rig::new())];
        rigs.extend(Rig::non_idle());
        for (name, mut rig) in rigs {
            let before = rig.phase();
            for ev in events.clone() {
                assert_eq!(rig.send(ev.clone()), [], "{name} {ev:?}");
            }
            assert_eq!(rig.phase(), before, "{name}");
        }
    }

    #[test]
    fn timeouts_for_a_phase_already_left_have_zero_effects() {
        let mut rig = Rig::in_presenting();
        assert_eq!(rig.send(ControllerEvent::StageTimeout { capture: ID }), []);
        assert_eq!(
            rig.send(ControllerEvent::QuickCardHidden { capture: ID }),
            []
        );
        let mut rig = Rig::in_active();
        assert_eq!(rig.send(ControllerEvent::PaintTimeout { capture: ID }), []);
        assert_eq!(rig.send(ControllerEvent::StageTimeout { capture: ID }), []);
        assert_eq!(rig.phase(), Phase::Active { capture: ID });
        let mut rig = Rig::in_capturing();
        assert_eq!(rig.send(ControllerEvent::PaintTimeout { capture: ID }), []);
        assert_eq!(
            rig.send(ControllerEvent::EffectFailed {
                capture: ID,
                effect: FailedEffect::PresentOverlays
            }),
            []
        );
        assert_eq!(
            rig.phase(),
            Phase::Capturing {
                capture: ID,
                mode: CaptureMode::Area
            }
        );
    }

    #[test]
    fn every_phase_has_bounded_exit() {
        let stage = Effect::ArmStageTimeout {
            capture: ID,
            after_ms: 5_000,
        };
        let paint = Effect::ArmPaintTimeout {
            capture: ID,
            after_ms: 2_000,
        };
        let cancel = ControllerEvent::Cancel { capture: ID };
        let display = ControllerEvent::TopologyChanged {
            diff: added_monitor(),
            layout: layout(),
        };
        let table: Vec<(&str, Option<Effect>, Vec<ControllerEvent>)> = vec![
            (
                "hiding_card",
                Some(stage.clone()),
                vec![ControllerEvent::StageTimeout { capture: ID }],
            ),
            (
                "capturing",
                Some(stage),
                vec![ControllerEvent::StageTimeout { capture: ID }],
            ),
            (
                "presenting",
                Some(paint),
                vec![ControllerEvent::PaintTimeout { capture: ID }],
            ),
            (
                "active",
                None,
                vec![
                    cancel,
                    ControllerEvent::Finish {
                        capture: ID,
                        action: FinishAction::Done,
                    },
                    display.clone(),
                ],
            ),
            (
                "reading",
                Some(Effect::ArmReadTimeout {
                    capture: ID,
                    after_ms: LIMIT_MS,
                }),
                vec![
                    ControllerEvent::ReadTimeout { capture: ID },
                    ControllerEvent::ReadFailed { capture: ID },
                    ControllerEvent::Finish {
                        capture: ID,
                        action: FinishAction::Ocr,
                    },
                    ControllerEvent::Cancel { capture: ID },
                    display,
                ],
            ),
        ];
        assert_eq!(table.len(), Rig::non_idle().len());
        for (name, armed, exits) in table {
            for exit in exits {
                let mut rig = Rig::with(if name == "hiding_card" {
                    CARD_VISIBLE
                } else {
                    OPEN
                });
                let mut seen = rig.send(TRIGGER);
                if ["presenting", "active", "reading"].contains(&name) {
                    seen.extend(rig.send(captured(ID, Ok(metas(ID, &[1])), None)));
                }
                if ["active", "reading"].contains(&name) {
                    seen.extend(rig.send(painted(ID, 1)));
                }
                if name == "reading" {
                    seen.extend(rig.send(READ));
                }
                assert_ne!(rig.phase(), Phase::Idle, "{name}");
                if let Some(armed) = &armed {
                    assert!(seen.contains(armed), "{name} never armed {armed:?}");
                }
                let effects = rig.send(exit.clone());
                assert_eq!(rig.phase(), Phase::Idle, "{name} {exit:?}");
                assert!(
                    effects.contains(&Effect::FreeFrames { capture: ID }),
                    "{name} {exit:?}"
                );
                rig.clock.advance(301);
                rig.gates = OPEN;
                assert_eq!(capture_count(&rig.send(TRIGGER)), 1, "{name} {exit:?}");
            }
        }
    }

    #[test]
    fn toast_keys_map_to_i18n_keys() {
        assert_eq!(ToastKey::CaptureFailed.i18n_key(), "toast.captureFailed");
        assert_eq!(ToastKey::DisplayChanged.i18n_key(), "toast.displayChanged");
        assert_eq!(ToastKey::TooLarge.i18n_key(), "toast.tooLarge");
        assert_eq!(ToastKey::ImageInvalid.i18n_key(), "toast.imageInvalid");
        assert_eq!(ToastKey::TooManyEditors.i18n_key(), "toast.tooManyEditors");
        assert_eq!(ToastKey::TooManyPins.i18n_key(), "toast.tooManyPins");
        assert_eq!(ToastKey::TextCopied.i18n_key(), "toast.textCopied");
        assert_eq!(ToastKey::NoTextFound.i18n_key(), "toast.noTextFound");
        assert_eq!(ToastKey::OcrTooLarge.i18n_key(), "toast.ocrTooLarge");
        assert_eq!(ToastKey::OcrNoEngine.i18n_key(), "toast.ocrNoEngine");
        assert_eq!(ToastKey::OcrBusy.i18n_key(), "toast.ocrBusy");
        assert_eq!(ToastKey::OcrTimeout.i18n_key(), "toast.ocrTimeout");
        assert_eq!(ToastKey::OcrFailed.i18n_key(), "toast.ocrFailed");
        assert_eq!(ToastKey::ActionFailed.i18n_key(), "error.generic");
    }
}
