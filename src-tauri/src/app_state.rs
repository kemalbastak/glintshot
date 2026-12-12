use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, RwLock};

use glintshot_core::app_state::AppStateStore;
use glintshot_core::capture::controller::ControllerConfig;
use glintshot_core::capture::direct::DirectSink;
use glintshot_core::capture::driver::{CaptureDriver, DriverDeps, LayoutEnricher};
use glintshot_core::capture::frame_cache::{FrameCache, FrameEncoding};
use glintshot_core::capture::last_area::LastAreaSource;
use glintshot_core::capture::layout_cell::LayoutCell;
use glintshot_core::drag_out::{DragOut, DragOutDeps, DragSource};
use glintshot_core::editor::EditorRegistry;
use glintshot_core::geometry::MonitorLayout;
use glintshot_core::i18n::{self as core_i18n, I18nError, Translator};
use glintshot_core::pin::PinRegistry;
use glintshot_core::post_capture::{PostCaptureDeps, PostCaptureService, SavedSink};
use glintshot_core::recents::{RecentsError, RecentsStore};
use glintshot_core::settings::{LoadReport, Platform, Settings, SettingsError, SettingsStore};
use glintshot_core::shortcut::ShortcutRegistrar;
use glintshot_core::shots::ShotStore;
use glintshot_core::system::{Autostart, AutostartError};
use glintshot_core::toasts::ToastRegistry;
use glintshot_core::ui_port::{Scheduler, UiPort};
use glintshot_platform::{MainThreadRunner, PlatformServices};

use crate::editor_windows::EditorPages;
use crate::hotkeys::HotkeyServiceImpl;
use crate::i18n;
use crate::paths::AppPaths;

pub struct AppState {
    pub settings: Arc<SettingsStore>,
    pub app_state: Arc<AppStateStore>,
    pub driver: Arc<CaptureDriver>,
    pub post: Arc<PostCaptureService>,
    pub frames: Arc<FrameCache>,
    pub shots: Arc<ShotStore>,
    pub recents: Arc<RecentsStore>,
    pub toasts: Arc<ToastRegistry>,
    pub editors: Arc<EditorRegistry>,
    pub editor_pages: Arc<EditorPages>,
    pub pins: Arc<PinRegistry>,
    pub drag: Arc<DragOut>,
    pub platform: PlatformServices,
    pub ui: Arc<dyn UiPort>,
    pub autostart: Arc<dyn Autostart>,
    pub translator: RwLock<Translator>,
    pub flags: Arc<AppFlags>,
    pub paths: AppPaths,
}

#[derive(Debug, Default)]
pub struct AppFlags {
    pub hotkey_failed: AtomicBool,
    pub settings_reset_pending: AtomicBool,
    pub image_dialog_open: AtomicBool,
    pub launch_error: Mutex<Option<AutostartError>>,
}

pub struct StateParts {
    pub services: PlatformServices,
    pub runner: Arc<dyn MainThreadRunner>,
    pub ui: Arc<dyn UiPort>,
    pub saved: Arc<dyn SavedSink>,
    pub drag: Arc<dyn DragSource>,
    pub scheduler: Arc<dyn Scheduler>,
    pub registrar: Arc<dyn ShortcutRegistrar>,
    pub autostart: Arc<dyn Autostart>,
    pub enrich_layout: LayoutEnricher,
    pub paths: AppPaths,
    pub platform: Platform,
    pub system_locale: Option<String>,
}

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum SetupError {
    #[error("loading settings failed: {0}")]
    Settings(SettingsError),
    #[error("loading app state failed: {0}")]
    State(SettingsError),
    #[error("opening recents failed: {0}")]
    Recents(RecentsError),
    #[error("loading translations failed: {0}")]
    I18n(I18nError),
}

fn log_load_report(file: &'static str, report: &LoadReport) {
    for warning in &report.warnings {
        tracing::warn!(
            code = "load_warning",
            file,
            path = %warning.path,
            reason = ?warning.reason
        );
    }
    if let Some(from) = report.migrated_from {
        tracing::info!(code = "load_migrated", file, from);
    }
}

pub fn assemble_state(parts: StateParts) -> Result<AppState, SetupError> {
    let StateParts {
        services,
        runner: _,
        ui,
        saved,
        drag,
        scheduler,
        registrar,
        autostart,
        enrich_layout,
        paths,
        platform,
        system_locale,
    } = parts;
    let fs = Arc::clone(&services.fs);
    let clock = Arc::clone(&services.clock);

    let (settings, report) = SettingsStore::load(
        paths.settings.clone(),
        Arc::clone(&fs),
        Arc::clone(&clock),
        platform,
        &paths.pictures,
    )
    .map_err(SetupError::Settings)?;
    log_load_report("settings", &report);
    let settings = Arc::new(settings);
    let flags = Arc::new(AppFlags::default());
    flags.settings_reset_pending.store(
        report.recovered_corrupt || report.persist_failed,
        std::sync::atomic::Ordering::SeqCst,
    );

    let (app_state, report) =
        AppStateStore::load(paths.state.clone(), Arc::clone(&fs), Arc::clone(&clock))
            .map_err(SetupError::State)?;
    log_load_report("state", &report);
    let app_state = Arc::new(app_state);
    let recents = Arc::new(
        RecentsStore::new(
            paths.recents.clone(),
            Arc::clone(&fs),
            Arc::clone(&app_state),
        )
        .map_err(SetupError::Recents)?,
    );
    if let Err(error) = recents.reconcile(&report) {
        tracing::warn!(code = "recents_reconcile_failed", error = %error);
    }

    let locale = core_i18n::resolve(&settings.get().general.language, system_locale.as_deref());
    let translator = i18n::translator(locale).map_err(SetupError::I18n)?;

    let mut layout = services.capturer.monitors().unwrap_or_else(|error| {
        tracing::warn!(code = "startup_monitors_failed", error = %error);
        MonitorLayout::empty()
    });
    enrich_layout(&mut layout);
    let frames = Arc::new(FrameCache::new(FrameEncoding::Rgba8));
    let shots = Arc::new(ShotStore::new());
    let toasts = Arc::new(ToastRegistry::new(Arc::clone(&shots)));
    let hotkeys = Arc::new(HotkeyServiceImpl::new(
        registrar,
        Arc::clone(&settings),
        platform,
        Arc::clone(&flags),
        Arc::clone(&ui),
    ));
    let layout = LayoutCell::new(layout);
    let editors = Arc::new(EditorRegistry::new());
    let pins = Arc::new(PinRegistry::new(Arc::clone(&shots)));
    let drag = Arc::new(DragOut::new(DragOutDeps {
        fs: Arc::clone(&fs),
        dir: paths.drag.clone(),
        clock: Arc::clone(&clock),
        scheduler: Arc::clone(&scheduler),
        source: drag,
        shots: Arc::clone(&shots),
        settings: Arc::clone(&settings),
        state: Arc::clone(&app_state),
    }));
    drag.sweep();
    let post = Arc::new(PostCaptureService::new(PostCaptureDeps {
        editors: Arc::clone(&editors),
        pins: Arc::clone(&pins),
        drag: Arc::clone(&drag),
        saved,
        clipboard: Arc::clone(&services.clipboard),
        sound: Arc::clone(&services.sound),
        ui: Arc::clone(&ui),
        fs,
        clock: Arc::clone(&clock),
        scheduler: Arc::clone(&scheduler),
        app_info: Arc::clone(&services.app_info),
        toasts: Arc::clone(&toasts),
        shots: Arc::clone(&shots),
        recents: Arc::clone(&recents),
        state: Arc::clone(&app_state),
        settings: Arc::clone(&settings),
        layout: layout.clone(),
        default_folder: Settings::defaults(platform, &paths.pictures)
            .general
            .save
            .folder,
    }));
    let driver = Arc::new(CaptureDriver::new(
        DriverDeps {
            capturer: Arc::clone(&services.capturer),
            permission: Arc::clone(&services.permissions),
            system: Arc::clone(&services.system_events),
            app_info: Arc::clone(&services.app_info),
            clock,
            ui: Arc::clone(&ui),
            scheduler,
            frames: Arc::clone(&frames),
            hotkeys,
            toasts: Arc::clone(&toasts),
            direct: Arc::clone(&post) as Arc<dyn DirectSink>,
            last_area: Arc::clone(&app_state) as Arc<dyn LastAreaSource>,
            enrich_layout,
        },
        ControllerConfig::default(),
        layout,
    ));

    Ok(AppState {
        settings,
        app_state,
        driver,
        post,
        frames,
        shots,
        recents,
        toasts,
        editors,
        editor_pages: Arc::new(EditorPages::default()),
        pins,
        drag,
        platform: services,
        ui,
        autostart,
        translator: RwLock::new(translator),
        flags,
        paths,
    })
}
