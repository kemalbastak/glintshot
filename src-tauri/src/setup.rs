use std::collections::BTreeMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use anyhow::Context;
use glintshot_core::capture::controller::{ControllerEvent, ToastKey};
use glintshot_core::capture::driver::LayoutEnricher;
use glintshot_core::drag_out::DragSource;
use glintshot_core::geometry::{LogicalRect, MonitorLayout, apply_work_areas};
use glintshot_core::system::{Autostart, PermissionState, SystemEvent};
use glintshot_core::ui_port::{Scheduler, UiPort};
use glintshot_core::updater::UpdaterEvent;
use glintshot_platform::{MainThreadRunner, current_platform};
use tauri::{App, AppHandle, Manager, Runtime};
use tokio::sync::mpsc;
use tracing_appender::non_blocking::WorkerGuard;

use crate::app_state::{AppFlags, AppState, StateParts, assemble_state};
use crate::autostart::PluginAutostart;
use crate::card_page::CardPageLease;
use crate::dialogs::{Dialogs, NativeDialogs};
use crate::drag_source::CardDragSource;
use crate::editor_windows::SavedEvents;
use crate::history::{self, HistoryEvents};
use crate::hotkeys::{self, PluginRegistrar};
use crate::main_thread::TauriMainThread;
use crate::scheduler::{TauriScheduler, run_blocking};
use crate::updater::start_updater;
use crate::window_manager::{WindowManager, WindowShell};
use crate::{i18n, logging, managed_state, paths, platform, tray};

pub const DISPLAY_DEBOUNCE: Duration = Duration::from_millis(300);
const SYSTEM_EVENT_QUEUE: usize = 16;

pub struct LogGuard(Mutex<Option<WorkerGuard>>);

impl LogGuard {
    pub fn new(guard: WorkerGuard) -> Self {
        Self(Mutex::new(Some(guard)))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemAction {
    RefreshMonitors,
    DidWake,
}

pub fn setup<R: Runtime>(app: &mut App<R>, started: Instant) -> anyhow::Result<()> {
    let handle = app.handle().clone();
    let runner: Arc<dyn MainThreadRunner> = Arc::new(TauriMainThread::new(handle.clone()));
    let services =
        glintshot_platform::services(Arc::clone(&runner)).context("platform services")?;
    let paths = paths::resolve(&handle, services.fs.as_ref()).context("app paths")?;
    let guard = logging::init(&paths.logs).context("logging")?;
    app.manage(LogGuard::new(guard));
    logging::install_panic_hook();
    platform::set_accessory(app);

    let windows = Arc::new(WindowManager::new(handle.clone()));
    app.manage(Arc::clone(&windows));
    app.manage(Arc::clone(&windows) as Arc<dyn WindowShell>);
    let scheduler: Arc<dyn Scheduler> = Arc::new(TauriScheduler::new(handle.clone()));
    let state = assemble_state(StateParts {
        services,
        runner,
        ui: Arc::clone(&windows) as Arc<dyn UiPort>,
        saved: Arc::new(SavedEvents::new(handle.clone())),
        history: Arc::new(HistoryEvents::new(handle.clone())),
        picture_reader: history::picture_reader(),
        drag: card_drag_source(&handle, &windows),
        scheduler: Arc::clone(&scheduler),
        registrar: Arc::new(PluginRegistrar::new(handle.clone())),
        autostart: Arc::new(PluginAutostart::new(handle.clone())),
        enrich_layout: work_area_enricher(handle.clone()),
        paths,
        platform: current_platform(),
        system_locale: i18n::system_locale(),
    })
    .context("app state")?;
    app.manage(state);
    if let Err(error) = windows.rebuild_app_menu() {
        tracing::warn!(code = "app_menu_failed", error = %error);
    }
    app.manage(Arc::new(NativeDialogs::new(handle.clone())) as Arc<dyn Dialogs>);
    if let Err(error) = platform::install_should_terminate(&handle) {
        tracing::warn!(code = "should_terminate_unavailable", error = %error);
    }

    tray::create(&handle).context("tray")?;
    tracing::info_span!("startup", tray_ready_ms = elapsed_ms(started))
        .in_scope(|| tracing::info!("tray_ready"));

    hotkeys::register_startup(&handle);
    let Some(state) = managed_state(&handle) else {
        anyhow::bail!("app state missing after manage");
    };
    if let Err(error) = windows.ensure_quick_card() {
        tracing::warn!(code = "quick_card_create_failed", error = %error);
    }
    if let Err(error) = windows.ensure_shelf() {
        tracing::warn!(code = "shelf_create_failed", error = %error);
    }
    if state.platform.permissions.screen_recording() == PermissionState::Granted
        && let Err(error) = windows.ensure_overlays(&state.driver.layout())
    {
        tracing::warn!(code = "overlay_create_failed", error = %error);
    }
    subscribe_system_events(&handle, &state);
    if cfg!(not(debug_assertions)) {
        reconcile_autostart(
            state.autostart.as_ref(),
            state.settings.get().general.launch_at_login,
            &state.flags,
        );
    }
    start_updater(&handle, &state, scheduler);
    show_settings_reset(&state);
    history::start(&state);
    Ok(())
}

fn card_drag_source<R: Runtime>(
    app: &AppHandle<R>,
    windows: &Arc<WindowManager<R>>,
) -> Arc<dyn DragSource> {
    let windows = Arc::clone(windows);
    let hold_page = Box::new(move || {
        let shell = Arc::clone(&windows);
        CardPageLease::new(windows.hold_quick_card(), move || {
            shell.quick_card_emptied()
        })
    });
    Arc::new(CardDragSource::new(platform::drag_source(app), hold_page))
}

fn elapsed_ms(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)
}

pub fn logical_rect(x: f64, y: f64, width: f64, height: f64, scale: f64) -> LogicalRect {
    LogicalRect {
        x: x / scale,
        y: y / scale,
        width: width / scale,
        height: height / scale,
    }
}

fn work_area_enricher<R: Runtime>(app: AppHandle<R>) -> LayoutEnricher {
    Arc::new(move |layout: &mut MonitorLayout| {
        let monitors = match app.available_monitors() {
            Ok(monitors) => monitors,
            Err(error) => {
                tracing::warn!(code = "available_monitors_failed", error = %error);
                return;
            }
        };
        let areas: Vec<(LogicalRect, LogicalRect)> = monitors
            .iter()
            .map(|m| {
                let scale = m.scale_factor();
                let (position, size, work) = (m.position(), m.size(), m.work_area());
                (
                    logical_rect(
                        f64::from(position.x),
                        f64::from(position.y),
                        f64::from(size.width),
                        f64::from(size.height),
                        scale,
                    ),
                    logical_rect(
                        f64::from(work.position.x),
                        f64::from(work.position.y),
                        f64::from(work.size.width),
                        f64::from(work.size.height),
                        scale,
                    ),
                )
            })
            .collect();
        let matched = apply_work_areas(layout, &areas);
        tracing::debug!(matched, "work_areas_applied");
    })
}

pub async fn pump_system_events(
    mut rx: mpsc::Receiver<SystemEvent>,
    debounce: Duration,
    on_action: impl Fn(SystemAction),
) {
    let mut deadline: Option<tokio::time::Instant> = None;
    loop {
        let next = match deadline {
            Some(at) => match tokio::time::timeout_at(at, rx.recv()).await {
                Ok(next) => next,
                Err(_) => {
                    deadline = None;
                    on_action(SystemAction::RefreshMonitors);
                    continue;
                }
            },
            None => rx.recv().await,
        };
        match next {
            Some(SystemEvent::DisplaysChanged) => {
                deadline = Some(tokio::time::Instant::now() + debounce);
            }
            Some(SystemEvent::DidWake) => on_action(SystemAction::DidWake),
            Some(SystemEvent::Session(_)) => {}
            None => {
                if deadline.is_some() {
                    on_action(SystemAction::RefreshMonitors);
                }
                return;
            }
        }
    }
}

pub fn subscribe_system_events<R: Runtime>(app: &AppHandle<R>, state: &AppState) {
    let (tx, rx) = mpsc::channel(SYSTEM_EVENT_QUEUE);
    let sink = Arc::new(move |event: SystemEvent| {
        if let Err(error) = tx.try_send(event) {
            tracing::warn!(code = "system_event_dropped", error = %error);
        }
    });
    if let Err(error) = state.platform.system_events.subscribe(sink) {
        tracing::warn!(code = "system_events_subscribe_failed", error = %error);
        return;
    }
    let driver = Arc::clone(&state.driver);
    let updater = Arc::clone(&state.updater);
    let shelf = Arc::clone(&state.shelf);
    tauri::async_runtime::spawn(pump_system_events(rx, DISPLAY_DEBOUNCE, move |action| {
        let driver = Arc::clone(&driver);
        let updater = Arc::clone(&updater);
        let shelf = Arc::clone(&shelf);
        match action {
            SystemAction::RefreshMonitors => run_blocking("refresh_monitors", move || {
                if let Err(error) = driver.refresh_monitors() {
                    tracing::warn!(code = "refresh_monitors_failed", error = %error);
                }
                shelf.follow_layout();
            }),
            SystemAction::DidWake => run_blocking("did_wake", move || {
                if let Err(error) = driver.dispatch(ControllerEvent::DidWake) {
                    tracing::warn!(code = "did_wake_dispatch_failed", error = %error);
                }
                shelf.follow_layout();
                updater.tell(UpdaterEvent::Woke);
            }),
        }
    }));
    tracing::debug!(app = app.package_info().name, "system_events_subscribed");
}

pub fn reconcile_autostart(autostart: &dyn Autostart, wanted: bool, flags: &AppFlags) {
    let outcome = autostart.is_enabled().and_then(|enabled| {
        if enabled == wanted {
            Ok(())
        } else {
            autostart.set_enabled(wanted)
        }
    });
    let mut launch_error = flags
        .launch_error
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    *launch_error = outcome.err();
    if let Some(error) = *launch_error {
        tracing::warn!(code = "autostart_reconcile_failed", error = %error);
    }
}

pub fn show_settings_reset(state: &AppState) {
    if !state
        .flags
        .settings_reset_pending
        .swap(false, Ordering::SeqCst)
    {
        return;
    }
    let monitor = state.presenter.cursor_monitor();
    state
        .presenter
        .show(ToastKey::SettingsReset, BTreeMap::new(), None, monitor);
}

pub fn on_exit<R: Runtime>(app: &AppHandle<R>) {
    if let Some(state) = app.try_state::<AppState>() {
        state.frames.clear();
        history::stop(&state);
    }
    save_before_installer(app);
}

pub fn save_before_installer<R: Runtime>(app: &AppHandle<R>) {
    if let Some(state) = app.try_state::<AppState>() {
        state.drag.sweep();
    }
    if let Some(guard) = app.try_state::<LogGuard>() {
        drop(
            guard
                .0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take(),
        );
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use glintshot_core::system::AutostartError;
    use glintshot_core::system::mock::MockAutostart;

    use super::*;

    #[test]
    fn display_changes_are_debounced_and_wake_passes_through() {
        let actions = Arc::new(Mutex::new(Vec::new()));
        let recorded = Arc::clone(&actions);
        tauri::async_runtime::block_on(async move {
            let (tx, rx) = mpsc::channel(8);
            for event in [
                SystemEvent::DisplaysChanged,
                SystemEvent::DisplaysChanged,
                SystemEvent::DidWake,
                SystemEvent::DisplaysChanged,
            ] {
                tx.send(event).await.unwrap();
            }
            let pump = tauri::async_runtime::spawn(pump_system_events(
                rx,
                Duration::from_millis(20),
                move |action| recorded.lock().unwrap().push(action),
            ));
            tokio::time::sleep(Duration::from_millis(80)).await;
            drop(tx);
            pump.await.unwrap();
        });
        assert_eq!(
            *actions.lock().unwrap(),
            [SystemAction::DidWake, SystemAction::RefreshMonitors]
        );
    }

    #[test]
    fn reconcile_autostart_applies_the_setting_and_records_failures() {
        let autostart = MockAutostart::default();
        let flags = AppFlags::default();
        reconcile_autostart(&autostart, true, &flags);
        assert_eq!(autostart.is_enabled(), Ok(true));
        assert_eq!(*flags.launch_error.lock().unwrap(), None);

        autostart.set_fail(true);
        reconcile_autostart(&autostart, false, &flags);
        assert_eq!(
            *flags.launch_error.lock().unwrap(),
            Some(AutostartError::Failed {
                operation: "is_enabled"
            })
        );
    }

    #[test]
    fn physical_monitor_rects_scale_to_logical() {
        assert_eq!(
            logical_rect(0.0, 74.0, 3456.0, 2160.0, 2.0),
            LogicalRect {
                x: 0.0,
                y: 37.0,
                width: 1728.0,
                height: 1080.0
            }
        );
    }
}
