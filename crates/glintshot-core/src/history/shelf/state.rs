use std::collections::VecDeque;
use std::sync::mpsc::Sender;
use std::time::Instant;

use super::ShelfClose;
use crate::geometry::{
    MonitorId, MonitorInfo, MonitorLayout, preview_rect, shelf_frame, shelf_range,
};
use crate::settings::{ClipboardSettings, SHELF_HEIGHT, SHELF_WIDTH, SettingsPatch, ShelfPosition};
use crate::store::{ItemPage, UserSection};
use crate::system::AppIdentity;
use crate::ui_port::{ScheduledEvent, ShelfFrame, ShelfOpen, UiError};

pub(super) const REVEAL_AFTER_MS: u64 = 250;
pub(super) const HIDE_AFTER_MS: u64 = 150;

pub(super) type Told = Sender<Result<(), UiError>>;

pub(super) enum Effect {
    Arm {
        after_ms: u64,
        event: ScheduledEvent,
    },
    Show {
        open: ShelfOpen,
        monitor: MonitorInfo,
    },
    Reveal {
        generation: u64,
        rows: usize,
        asked: Instant,
    },
    Frame {
        generation: u64,
        from: ShelfFrame,
        to: ShelfFrame,
        was_preview: bool,
        monitor: MonitorInfo,
        told: Option<Told>,
    },
    Reactivate(AppIdentity),
    Hide {
        generation: u64,
        animate: bool,
        told: Option<Told>,
    },
}

pub(super) struct Session {
    pub open: ShelfOpen,
    pub monitor: MonitorInfo,
    pub target: Option<AppIdentity>,
    pub asked: Instant,
    pub is_dragged: bool,
    pub is_preview: bool,
    pub is_focus_away: bool,
}

#[derive(Default)]
enum Phase {
    #[default]
    Closed,
    Preparing {
        generation: u64,
        target: Option<AppIdentity>,
        is_old_window_left: bool,
    },
    Opening(Session),
    Open(Session),
    Closing {
        generation: u64,
        target: Option<AppIdentity>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Toggled {
    Ignored,
    Opens(u64),
    Closes(u64),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Left {
    Ignored,
    Closes(u64),
    AfterDrag(ShelfFrame),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Followed {
    Kept,
    MonitorGone(u64),
}

pub(super) struct Resized {
    pub frame: ShelfFrame,
    pub is_stored: bool,
    pub is_focus_away: bool,
}

#[derive(Default)]
pub(super) struct Machine {
    phase: Phase,
    last_generation: u64,
    effects: VecDeque<Effect>,
    is_running: bool,
}

pub(super) fn tell(told: Option<Told>, outcome: Result<(), UiError>) {
    if told.is_some_and(|told| told.send(outcome).is_err()) {
        tracing::debug!(code = "shelf_caller_gone");
    }
}

pub(super) fn dock_size(clipboard: &ClipboardSettings) -> u32 {
    match clipboard.shelf_position {
        ShelfPosition::Bottom | ShelfPosition::Top => clipboard.horizontal_height,
        ShelfPosition::Left | ShelfPosition::Right => clipboard.vertical_width,
    }
}

fn stored_size(frame: &ShelfFrame) -> u32 {
    let limits = match frame.position {
        ShelfPosition::Bottom | ShelfPosition::Top => SHELF_HEIGHT,
        ShelfPosition::Left | ShelfPosition::Right => SHELF_WIDTH,
    };
    (frame.size.round() as u32).clamp(*limits.start(), *limits.end())
}

pub(super) fn size_patch(
    frame: &ShelfFrame,
    clipboard: &ClipboardSettings,
) -> Option<SettingsPatch> {
    let size = stored_size(frame);
    match frame.position {
        ShelfPosition::Bottom | ShelfPosition::Top => {
            (clipboard.horizontal_height != size).then_some(SettingsPatch::SetShelfHeight(size))
        }
        ShelfPosition::Left | ShelfPosition::Right => {
            (clipboard.vertical_width != size).then_some(SettingsPatch::SetShelfWidth(size))
        }
    }
}

pub(super) fn fit(position: ShelfPosition, size: f64, monitor: &MonitorInfo) -> ShelfFrame {
    let range = shelf_range(position, monitor);
    ShelfFrame {
        position,
        size: size.max(range.min).min(range.max),
        range,
        rect: shelf_frame(position, size, monitor),
    }
}

fn fitted(session: &Session, position: ShelfPosition, size: f64) -> ShelfFrame {
    let frame = fit(position, size, &session.monitor);
    if !session.is_preview {
        return frame;
    }
    ShelfFrame {
        rect: preview_rect(position, size, &session.monitor),
        ..frame
    }
}

pub(super) fn monitor_for(
    layout: &MonitorLayout,
    cursor: Option<MonitorId>,
) -> Option<&MonitorInfo> {
    let monitors = layout.monitors();
    cursor
        .and_then(|id| layout.get(id))
        .or_else(|| monitors.iter().find(|monitor| monitor.is_primary))
        .or_else(|| monitors.first())
}

pub(super) fn opened(
    generation: u64,
    frame: ShelfFrame,
    clipboard: &ClipboardSettings,
    page: Option<ItemPage>,
    sections: Vec<UserSection>,
) -> ShelfOpen {
    let types = clipboard.types;
    let is_any_on = types.text || types.image || types.link || types.file || types.color;
    ShelfOpen {
        generation,
        frame,
        saving: clipboard.enabled,
        saving_any: clipboard.enabled && is_any_on,
        saving_images: clipboard.enabled && types.image,
        mask_sensitive: clipboard.mask_sensitive,
        page,
        sections,
    }
}

impl Machine {
    pub fn take_turn(&mut self) -> bool {
        let is_mine = !self.is_running && !self.effects.is_empty();
        self.is_running |= is_mine;
        is_mine
    }

    pub fn next_effect(&mut self) -> Option<Effect> {
        let next = self.effects.pop_front();
        self.is_running = next.is_some();
        next
    }

    pub fn give_up(&mut self) {
        self.effects.clear();
        self.is_running = false;
    }

    pub fn session(&self) -> Option<&Session> {
        match &self.phase {
            Phase::Opening(session) | Phase::Open(session) => Some(session),
            Phase::Closed | Phase::Preparing { .. } | Phase::Closing { .. } => None,
        }
    }

    fn session_mut(&mut self) -> Option<&mut Session> {
        match &mut self.phase {
            Phase::Opening(session) | Phase::Open(session) => Some(session),
            Phase::Closed | Phase::Preparing { .. } | Phase::Closing { .. } => None,
        }
    }

    fn session_of(&mut self, generation: u64) -> Option<&mut Session> {
        self.session_mut()
            .filter(|session| session.open.generation == generation)
    }

    pub fn toggle(&mut self, is_capturing: bool) -> Toggled {
        let (target, is_old_window_left) = match &mut self.phase {
            Phase::Closed | Phase::Closing { .. } if is_capturing => return Toggled::Ignored,
            Phase::Closed => (None, false),
            Phase::Closing { target, .. } => (target.take(), true),
            Phase::Preparing { .. } | Phase::Opening(_) | Phase::Open(_) => {
                return match self.close(ShelfClose::Toggle, None) {
                    Left::Closes(generation) => Toggled::Closes(generation),
                    Left::Ignored | Left::AfterDrag(_) => Toggled::Ignored,
                };
            }
        };
        self.last_generation += 1;
        let generation = self.last_generation;
        self.phase = Phase::Preparing {
            generation,
            target,
            is_old_window_left,
        };
        Toggled::Opens(generation)
    }

    pub fn show(&mut self, mut session: Session) {
        let generation = session.open.generation;
        let Phase::Preparing {
            generation: expected,
            target,
            ..
        } = &mut self.phase
        else {
            return;
        };
        if *expected != generation {
            return;
        }
        session.target = session.target.take().or(target.take());
        self.effects.extend([
            Effect::Arm {
                after_ms: REVEAL_AFTER_MS,
                event: ScheduledEvent::ShelfReveal { generation },
            },
            Effect::Show {
                open: session.open.clone(),
                monitor: session.monitor.clone(),
            },
        ]);
        self.phase = Phase::Opening(session);
    }

    pub fn painted(&mut self, generation: u64) {
        self.phase = match std::mem::take(&mut self.phase) {
            Phase::Opening(session) if session.open.generation == generation => {
                self.effects.push_back(Effect::Reveal {
                    generation,
                    rows: session.open.page.as_ref().map_or(0, |page| page.rows.len()),
                    asked: session.asked,
                });
                Phase::Open(session)
            }
            other => other,
        };
    }

    pub fn abandon(&mut self, generation: u64) {
        if let Phase::Preparing {
            generation: current,
            is_old_window_left,
            ..
        } = self.phase
            && current == generation
        {
            self.phase = Phase::Closed;
            if is_old_window_left {
                self.hide(generation, false, None);
            }
        }
    }

    fn hide(&mut self, generation: u64, animate: bool, told: Option<Told>) {
        self.effects.push_back(Effect::Hide {
            generation,
            animate,
            told,
        });
    }

    fn leave(&mut self, session: Session, why: ShelfClose, told: Option<Told>) {
        let generation = session.open.generation;
        if is_at_once(why) {
            self.hide(generation, false, told);
            return;
        }
        self.effects.push_back(Effect::Arm {
            after_ms: HIDE_AFTER_MS,
            event: ScheduledEvent::ShelfHide { generation },
        });
        let target = session.target.filter(|_| why != ShelfClose::Blur);
        if let Some(app) = target.clone() {
            self.effects.push_back(Effect::Reactivate(app));
        }
        self.hide(generation, true, told);
        self.phase = Phase::Closing { generation, target };
    }

    pub fn close(&mut self, why: ShelfClose, told: Option<Told>) -> Left {
        let is_blur = why == ShelfClose::Blur;
        match std::mem::take(&mut self.phase) {
            Phase::Closed => Left::Ignored,
            Phase::Open(mut session) if is_blur && session.is_dragged => {
                session.is_focus_away = true;
                let frame = session.open.frame;
                self.phase = Phase::Open(session);
                Left::AfterDrag(frame)
            }
            unfocused @ (Phase::Preparing { .. } | Phase::Opening(_) | Phase::Closing { .. })
                if is_blur =>
            {
                self.phase = unfocused;
                Left::Ignored
            }
            Phase::Opening(session) | Phase::Open(session) => {
                let generation = session.open.generation;
                self.leave(session, why, told);
                Left::Closes(generation)
            }
            Phase::Preparing {
                generation,
                is_old_window_left,
                ..
            } => {
                if is_old_window_left {
                    self.hide(generation, false, told);
                } else {
                    tell(told, Ok(()));
                }
                Left::Closes(generation)
            }
            Phase::Closing { generation, .. } if is_at_once(why) => {
                self.hide(generation, false, told);
                Left::Closes(generation)
            }
            closing @ Phase::Closing { .. } => {
                self.phase = closing;
                Left::Ignored
            }
        }
    }

    pub fn hidden(&mut self, hidden: u64) {
        if let Phase::Closing { generation, .. } = self.phase
            && generation == hidden
        {
            self.phase = Phase::Closed;
            self.hide(generation, false, None);
        }
    }

    pub fn fail(&mut self, generation: u64) {
        if self.session_of(generation).is_some() {
            self.phase = Phase::Closed;
            self.hide(generation, false, None);
        }
    }

    pub fn focused(&mut self) {
        if let Some(session) = self.session_mut() {
            session.is_focus_away = false;
        }
    }

    pub fn generation(&self) -> Option<u64> {
        match &self.phase {
            Phase::Closed => None,
            Phase::Opening(session) | Phase::Open(session) => Some(session.open.generation),
            Phase::Preparing { generation, .. } | Phase::Closing { generation, .. } => {
                Some(*generation)
            }
        }
    }

    pub fn take_target(&mut self) -> Option<AppIdentity> {
        match &mut self.phase {
            Phase::Closed => None,
            Phase::Opening(session) | Phase::Open(session) => session.target.take(),
            Phase::Preparing { target, .. } | Phase::Closing { target, .. } => target.take(),
        }
    }

    pub fn resize(&mut self, size: f64, commit: bool, told: Told) -> Option<Resized> {
        let session = self.session_mut()?;
        let is_focus_away = commit && std::mem::take(&mut session.is_focus_away);
        let is_preview = session.is_preview;
        let was_dragged = session.is_dragged;
        let is_followed = !is_preview || was_dragged;
        session.is_dragged = !commit && is_followed;
        let ShelfFrame {
            position,
            size: kept,
            ..
        } = session.open.frame;
        let frame = fitted(session, position, if is_preview { kept } else { size });
        self.move_to(frame, is_preview, Some(told))?;
        Some(Resized {
            frame,
            is_stored: commit && is_followed,
            is_focus_away,
        })
    }

    pub fn set_preview(&mut self, open: bool, told: Option<Told>) -> Option<ShelfFrame> {
        let session = self.session_mut()?;
        let was_preview = std::mem::replace(&mut session.is_preview, open);
        let ShelfFrame { position, size, .. } = session.open.frame;
        let frame = fitted(session, position, size);
        self.move_to(frame, was_preview, told)?;
        Some(frame)
    }

    pub fn place(
        &mut self,
        clipboard: &ClipboardSettings,
        told: Option<Told>,
    ) -> Option<ShelfFrame> {
        let position = clipboard.shelf_position;
        let session = self.session()?;
        if session.is_preview && session.open.frame.position != position {
            self.set_preview(false, None)?;
        }
        let session = self.session()?;
        let is_preview = session.is_preview;
        let frame = fitted(session, position, f64::from(dock_size(clipboard)));
        self.move_to(frame, is_preview, told)?;
        Some(frame)
    }

    fn move_to(&mut self, to: ShelfFrame, was_preview: bool, told: Option<Told>) -> Option<()> {
        let session = self.session_mut()?;
        let from = std::mem::replace(&mut session.open.frame, to);
        if from == to {
            tell(told, Ok(()));
            return Some(());
        }
        let effect = Effect::Frame {
            generation: session.open.generation,
            from,
            to,
            was_preview,
            monitor: session.monitor.clone(),
            told,
        };
        self.effects.push_back(effect);
        Some(())
    }

    pub fn undo_frame(
        &mut self,
        generation: u64,
        left_at: ShelfFrame,
        refused: ShelfFrame,
        is_left_with_preview: bool,
    ) {
        let next = self.effects.iter_mut().find_map(|effect| match effect {
            Effect::Frame {
                generation: of,
                from,
                was_preview,
                ..
            } if *of == generation => Some((from, was_preview)),
            _ => None,
        });
        if let Some((from, was_preview)) = next {
            (*from, *was_preview) = (left_at, is_left_with_preview);
            return;
        }
        if let Some(session) = self.session_of(generation)
            && session.open.frame == refused
        {
            session.open.frame = left_at;
            session.is_preview = is_left_with_preview;
        }
    }

    pub fn follow(&mut self, clipboard: &ClipboardSettings, layout: &MonitorLayout) -> Followed {
        let Some(session) = self.session_mut() else {
            return Followed::Kept;
        };
        let ShelfOpen {
            generation, frame, ..
        } = session.open;
        let Some(monitor) = layout.get(session.monitor.id) else {
            self.phase = Phase::Closed;
            self.hide(generation, false, None);
            return Followed::MonitorGone(generation);
        };
        let page = session.open.page.take();
        let sections = std::mem::take(&mut session.open.sections);
        session.open = opened(generation, frame, clipboard, page, sections);
        let is_in_place = session.monitor == *monitor
            && frame.position == clipboard.shelf_position
            && stored_size(&frame) == dock_size(clipboard);
        if !is_in_place {
            session.monitor = monitor.clone();
            self.place(clipboard, None);
        }
        Followed::Kept
    }
}

pub(super) fn is_at_once(why: ShelfClose) -> bool {
    matches!(
        why,
        ShelfClose::Capture | ShelfClose::Paste | ShelfClose::Settings | ShelfClose::Editor
    )
}
