use std::time::Duration;

use glintshot_core::capture::controller::ControllerEvent;
use glintshot_core::shots::ShotId;
use glintshot_core::ui_port::{ScheduledEvent, Scheduler, ToastId};
use glintshot_core::updater::UpdaterEvent;
use tauri::{AppHandle, Runtime};

use crate::app_state::AppState;
use crate::{history, managed_state};

#[derive(Debug, Clone, PartialEq)]
pub enum ScheduledTarget {
    Driver(ControllerEvent),
    CardTick { shot: ShotId, generation: u64 },
    ToastExpire(ToastId),
    DragCleanup(u64),
    Updater { generation: u64 },
    HistoryCleanup,
    ShelfReveal { generation: u64 },
    ShelfHide { generation: u64 },
}

pub fn route(ev: ScheduledEvent) -> ScheduledTarget {
    match ev {
        ScheduledEvent::PaintTimeout { capture } => {
            ScheduledTarget::Driver(ControllerEvent::PaintTimeout { capture })
        }
        ScheduledEvent::StageTimeout { capture } => {
            ScheduledTarget::Driver(ControllerEvent::StageTimeout { capture })
        }
        ScheduledEvent::ReadTimeout { capture } => {
            ScheduledTarget::Driver(ControllerEvent::ReadTimeout { capture })
        }
        ScheduledEvent::CardTick { shot, generation } => {
            ScheduledTarget::CardTick { shot, generation }
        }
        ScheduledEvent::ToastExpire { id } => ScheduledTarget::ToastExpire(id),
        ScheduledEvent::DragCleanup { token } => ScheduledTarget::DragCleanup(token),
        ScheduledEvent::Updater { generation } => ScheduledTarget::Updater { generation },
        ScheduledEvent::HistoryCleanup => ScheduledTarget::HistoryCleanup,
        ScheduledEvent::ShelfReveal { generation } => ScheduledTarget::ShelfReveal { generation },
        ScheduledEvent::ShelfHide { generation } => ScheduledTarget::ShelfHide { generation },
    }
}

pub fn deliver(state: &AppState, ev: ScheduledEvent) {
    match route(ev) {
        ScheduledTarget::Driver(event) => {
            if let Err(error) = state.driver.dispatch(event) {
                tracing::warn!(code = "scheduled_dispatch_failed", error = %error);
            }
        }
        ScheduledTarget::CardTick { shot, generation } => {
            let now = state.platform.clock.monotonic_ms();
            if state.post.card_tick(shot, generation, now) {
                tracing::debug!(shot = shot.0, "card_dismissed");
            }
        }
        ScheduledTarget::ToastExpire(id) => state.post.toast_expired(id),
        ScheduledTarget::DragCleanup(token) => state.drag.cleanup_due(token),
        ScheduledTarget::Updater { generation } => {
            state.updater.tell(UpdaterEvent::TimerFired { generation });
        }
        ScheduledTarget::HistoryCleanup => history::cleanup_due(state),
        ScheduledTarget::ShelfReveal { generation } => state.shelf.painted(generation),
        ScheduledTarget::ShelfHide { generation } => state.shelf.hidden(generation),
    }
}

pub fn run_blocking(op: &'static str, job: impl FnOnce() + Send + 'static) {
    tauri::async_runtime::spawn(async move {
        if let Err(error) = tauri::async_runtime::spawn_blocking(job).await {
            tracing::error!(code = "blocking_job_failed", op, error = %error);
        }
    });
}

pub struct TauriScheduler<R: Runtime> {
    app: AppHandle<R>,
}

impl<R: Runtime> TauriScheduler<R> {
    pub fn new(app: AppHandle<R>) -> Self {
        Self { app }
    }
}

impl<R: Runtime> Scheduler for TauriScheduler<R> {
    fn schedule(&self, after_ms: u64, ev: ScheduledEvent) {
        let app = self.app.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(Duration::from_millis(after_ms)).await;
            run_blocking("scheduled_event", move || {
                if let Some(state) = managed_state(&app) {
                    deliver(&state, ev);
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use glintshot_core::capture::CaptureId;

    use super::*;

    #[test]
    fn tokio_time_enabled_on_tauri_runtime() {
        let started = std::time::Instant::now();
        tauri::async_runtime::block_on(async {
            tokio::time::sleep(Duration::from_millis(1)).await;
        });
        assert!(started.elapsed() >= Duration::from_millis(1));
    }

    #[test]
    fn scheduled_events_map_to_controller_events() {
        let capture = CaptureId(4);
        assert_eq!(
            route(ScheduledEvent::PaintTimeout { capture }),
            ScheduledTarget::Driver(ControllerEvent::PaintTimeout { capture })
        );
        assert_eq!(
            route(ScheduledEvent::StageTimeout { capture }),
            ScheduledTarget::Driver(ControllerEvent::StageTimeout { capture })
        );
        assert_eq!(
            route(ScheduledEvent::ReadTimeout { capture }),
            ScheduledTarget::Driver(ControllerEvent::ReadTimeout { capture })
        );
        assert_eq!(
            route(ScheduledEvent::CardTick {
                shot: ShotId(2),
                generation: 3
            }),
            ScheduledTarget::CardTick {
                shot: ShotId(2),
                generation: 3
            }
        );
        assert_eq!(
            route(ScheduledEvent::ToastExpire { id: ToastId(5) }),
            ScheduledTarget::ToastExpire(ToastId(5))
        );
        assert_eq!(
            route(ScheduledEvent::DragCleanup { token: 6 }),
            ScheduledTarget::DragCleanup(6)
        );
        assert_eq!(
            route(ScheduledEvent::Updater { generation: 7 }),
            ScheduledTarget::Updater { generation: 7 }
        );
        assert_eq!(
            route(ScheduledEvent::HistoryCleanup),
            ScheduledTarget::HistoryCleanup
        );
        assert_eq!(
            route(ScheduledEvent::ShelfReveal { generation: 8 }),
            ScheduledTarget::ShelfReveal { generation: 8 }
        );
        assert_eq!(
            route(ScheduledEvent::ShelfHide { generation: 9 }),
            ScheduledTarget::ShelfHide { generation: 9 }
        );
    }
}
