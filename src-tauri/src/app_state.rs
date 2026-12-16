use std::collections::BTreeSet;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};
use std::thread;
use std::time::Duration;

use glintshot_core::app_state::AppStateStore;
use glintshot_core::capture::controller::ControllerConfig;
use glintshot_core::capture::direct::DirectSink;
use glintshot_core::capture::driver::{CaptureDriver, DriverDeps, LayoutEnricher};
use glintshot_core::capture::frame_cache::{FrameCache, FrameEncoding};
use glintshot_core::capture::last_area::LastAreaSource;
use glintshot_core::capture::layout_cell::LayoutCell;
use glintshot_core::clipboard::ClipboardBackend;
use glintshot_core::drag_out::{DragOut, DragOutDeps, DragSource};
use glintshot_core::editor::EditorRegistry;
use glintshot_core::geometry::MonitorLayout;
use glintshot_core::history::{
    HistoryDeps, HistoryService, HistorySink, PictureDeps, PictureIndexer, PictureLanguages,
    PictureReader, ShelfDeps, ShelfService, ShotHistory, TrackedClipboard,
};
use glintshot_core::i18n::{self as core_i18n, I18nError, Translator};
use glintshot_core::ocr::{TextReader, TextReaderDeps};
use glintshot_core::pin::PinRegistry;
use glintshot_core::post_capture::{PostCaptureDeps, PostCaptureService, SavedSink};
use glintshot_core::recents::{RecentsError, RecentsStore};
use glintshot_core::settings::{LoadReport, Platform, Settings, SettingsError, SettingsStore};
use glintshot_core::shortcut::{ShortcutId, ShortcutRegistrar};
use glintshot_core::shots::ShotStore;
use glintshot_core::store::HistoryStore;
use glintshot_core::system::{Autostart, AutostartError};
use glintshot_core::toasts::{ToastPresenter, ToastRegistry};
use glintshot_core::ui_port::{Scheduler, UiPort};
use glintshot_core::updater::UpdaterEvent;
use glintshot_platform::{MainThreadRunner, PlatformServices};

use crate::dto::ToolDefaultsView;
use crate::editor_windows::EditorPages;
use crate::history::{PictureSlot, ShelfSlot, WakingSink};
use crate::hotkeys::{HotkeyServiceImpl, LiveShortcuts, ShortcutLock};
use crate::i18n;
use crate::paths::AppPaths;
use crate::updater::UpdaterSlot;

pub struct AppState {
    pub settings: Arc<SettingsStore>,
    pub app_state: Arc<AppStateStore>,
    pub driver: Arc<CaptureDriver>,
    pub post: Arc<PostCaptureService>,
    pub reader: Arc<TextReader>,
    pub frames: Arc<FrameCache>,
    pub shots: Arc<ShotStore>,
    pub recents: Arc<RecentsStore>,
    pub toasts: Arc<ToastRegistry>,
    pub presenter: Arc<ToastPresenter>,
    pub editors: Arc<EditorRegistry>,
    pub editor_pages: Arc<EditorPages>,
    pub pins: Arc<PinRegistry>,
    pub drag: Arc<DragOut>,
    pub history: Arc<HistoryService>,
    pub pictures: Arc<PictureIndexer>,
    pub picture_slot: Arc<PictureSlot>,
    pub store: Arc<HistoryStore>,
    pub shelf: Arc<ShelfService>,
    pub platform: PlatformServices,
    pub ui: Arc<dyn UiPort>,
    pub scheduler: Arc<dyn Scheduler>,
    pub autostart: Arc<dyn Autostart>,
    pub shortcuts: Arc<LiveShortcuts>,
    pub translator: RwLock<Translator>,
    pub flags: Arc<AppFlags>,
    pub paths: AppPaths,
    pub updater: Arc<UpdaterSlot>,
}

impl AppState {
    pub fn tool_defaults(&self) -> ToolDefaultsView {
        let last = self.app_state.snapshot().last_tool;
        ToolDefaultsView::new(&self.settings.get(), last.as_ref())
    }
}

#[derive(Debug, Default)]
pub struct FailedShortcuts(Mutex<BTreeSet<&'static str>>);

impl FailedShortcuts {
    fn ids(&self) -> MutexGuard<'_, BTreeSet<&'static str>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn replace(&self, ids: &[ShortcutId]) {
        *self.ids() = ids.iter().map(|id| id.as_str()).collect();
    }

    pub fn add(&self, ids: &[ShortcutId]) {
        self.ids().extend(ids.iter().map(|id| id.as_str()));
    }

    pub fn remove(&self, id: ShortcutId) {
        self.ids().remove(id.as_str());
    }

    pub fn contains(&self, id: ShortcutId) -> bool {
        self.ids().contains(id.as_str())
    }

    pub fn any(&self) -> bool {
        !self.ids().is_empty()
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
enum RecordingPhase {
    #[default]
    Ready,
    Recording,
    Away,
}

#[derive(Debug, Default)]
pub struct ShortcutRecording(Mutex<RecordingPhase>);

impl ShortcutRecording {
    fn phase(&self) -> MutexGuard<'_, RecordingPhase> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn is_active(&self) -> bool {
        *self.phase() == RecordingPhase::Recording
    }

    pub fn start(&self) -> bool {
        let mut phase = self.phase();
        if *phase == RecordingPhase::Away {
            return false;
        }
        *phase = RecordingPhase::Recording;
        true
    }

    pub fn stop(&self) {
        let mut phase = self.phase();
        if *phase == RecordingPhase::Recording {
            *phase = RecordingPhase::Ready;
        }
    }

    pub fn window_left(&self) {
        *self.phase() = RecordingPhase::Away;
    }

    pub fn window_focused(&self) {
        let mut phase = self.phase();
        if *phase == RecordingPhase::Away {
            *phase = RecordingPhase::Ready;
        }
    }

    pub fn page_loaded(&self) {
        *self.phase() = RecordingPhase::Ready;
    }
}

#[derive(Debug, Default)]
pub struct AppFlags {
    pub hotkey_failed: FailedShortcuts,
    pub shortcut_recording: ShortcutRecording,
    pub settings_reset_pending: AtomicBool,
    pub image_dialog_open: AtomicBool,
    pub app_dialog_open: AtomicBool,
    pub launch_error: Mutex<Option<AutostartError>>,
}

pub struct StateParts {
    pub services: PlatformServices,
    pub runner: Arc<dyn MainThreadRunner>,
    pub ui: Arc<dyn UiPort>,
    pub saved: Arc<dyn SavedSink>,
    pub history: Arc<dyn HistorySink>,
    pub picture_reader: Arc<dyn PictureReader>,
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
        mut services,
        runner: _,
        ui,
        saved,
        history: history_sink,
        picture_reader,
        drag,
        scheduler,
        registrar,
        autostart,
        enrich_layout,
        paths,
        platform,
        system_locale,
    } = parts;
    let clipboard = Arc::new(TrackedClipboard::new(services.clipboard));
    services.clipboard = Arc::clone(&clipboard) as Arc<dyn ClipboardBackend>;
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
    let shortcuts = Arc::new(LiveShortcuts {
        registrar,
        lock: ShortcutLock::default(),
        settings: Arc::clone(&settings),
        platform,
        flags: Arc::clone(&flags),
    });
    let hotkeys = Arc::new(HotkeyServiceImpl::new(
        Arc::clone(&shortcuts),
        Arc::clone(&ui),
    ));
    let layout = LayoutCell::new(layout);
    let presenter = Arc::new(ToastPresenter::new(
        Arc::clone(&ui),
        Arc::clone(&toasts),
        layout.clone(),
    ));
    let editors = Arc::new(EditorRegistry::new());
    let pins = Arc::new(PinRegistry::new(
        Arc::clone(&shots),
        services.capturer.desktop_space(),
    ));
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
    let store = Arc::new(HistoryStore::new(
        paths.history_files(),
        Arc::clone(&fs),
        Arc::clone(&clock),
    ));
    let picture_slot = Arc::new(PictureSlot::default());
    let shelf_slot = Arc::new(ShelfSlot::default());
    let history = HistoryService::new(HistoryDeps {
        clipboard: Arc::clone(&clipboard),
        events: Arc::clone(&services.clipboard_events),
        store: Arc::clone(&store),
        settings: Arc::clone(&settings),
        toasts: Arc::clone(&presenter),
        sink: Arc::new(WakingSink {
            sink: Arc::clone(&history_sink),
            pictures: Arc::clone(&picture_slot),
            shelf: Arc::clone(&shelf_slot),
        }),
        sound: Arc::clone(&services.sound),
        clock: Arc::clone(&clock),
    });
    let post = Arc::new(PostCaptureService::new(PostCaptureDeps {
        editors: Arc::clone(&editors),
        pins: Arc::clone(&pins),
        drag: Arc::clone(&drag),
        saved,
        clipboard: Arc::clone(&services.clipboard),
        sound: Arc::clone(&services.sound),
        shutter: Arc::clone(&services.shutter),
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
        history: Arc::clone(&history) as Arc<dyn ShotHistory>,
        layout: layout.clone(),
        default_folder: Settings::defaults(platform, &paths.pictures)
            .general
            .save
            .folder,
    }));
    let updater = Arc::new(UpdaterSlot::default());
    let driver = Arc::new(CaptureDriver::new(
        DriverDeps {
            capturer: Arc::clone(&services.capturer),
            permission: Arc::clone(&services.permissions),
            system: Arc::clone(&services.system_events),
            app_info: Arc::clone(&services.app_info),
            clock: Arc::clone(&clock),
            ui: Arc::clone(&ui),
            scheduler: Arc::clone(&scheduler),
            frames: Arc::clone(&frames),
            hotkeys,
            shutter: Arc::clone(&services.shutter),
            toasts: Arc::clone(&toasts),
            direct: Arc::clone(&post) as Arc<dyn DirectSink>,
            last_area: Arc::clone(&app_state) as Arc<dyn LastAreaSource>,
            enrich_layout,
            on_idle: {
                let (updater, pictures) = (Arc::clone(&updater), Arc::clone(&picture_slot));
                Arc::new(move || {
                    updater.tell_later(UpdaterEvent::CaptureIdle);
                    pictures.wake();
                })
            },
        },
        ControllerConfig::default(),
        layout.clone(),
    ));
    let is_capturing: Arc<dyn Fn() -> bool + Send + Sync> = {
        let driver = Arc::clone(&driver);
        Arc::new(move || driver.is_busy())
    };
    let pictures = PictureIndexer::start(PictureDeps {
        store: Arc::clone(&store),
        settings: Arc::clone(&settings),
        reader: picture_reader,
        sink: history_sink,
        clock: Arc::clone(&clock),
        is_capturing: Arc::clone(&is_capturing),
        languages: {
            let settings = Arc::clone(&settings);
            Arc::new(move || PictureLanguages {
                app: core_i18n::resolve(&settings.get().general.language, system_locale.as_deref()),
                system: i18n::system_languages(),
            })
        },
    });
    let shelf = ShelfService::new(ShelfDeps {
        store: Arc::clone(&store),
        settings: Arc::clone(&settings),
        ui: Arc::clone(&ui),
        app_info: Arc::clone(&services.app_info),
        scheduler: Arc::clone(&scheduler),
        layout,
        is_capturing,
        clipboard,
        paste: Arc::clone(&services.paste),
        permissions: Arc::clone(&services.permissions),
        toasts: Arc::clone(&presenter),
        sleep: Arc::new(|ms| thread::sleep(Duration::from_millis(ms))),
        platform,
    });
    shelf_slot.fill(&shelf);
    let reader = Arc::new(TextReader::new(TextReaderDeps {
        engine: Arc::clone(&services.ocr),
        driver: Arc::clone(&driver),
        clipboard: Arc::clone(&services.clipboard),
        sound: Arc::clone(&services.sound),
        settings: Arc::clone(&settings),
        clock,
    }));

    Ok(AppState {
        settings,
        app_state,
        driver,
        post,
        reader,
        frames,
        shots,
        recents,
        toasts,
        presenter,
        editors,
        editor_pages: Arc::new(EditorPages::default()),
        pins,
        drag,
        history,
        pictures,
        picture_slot,
        store,
        shelf,
        platform: services,
        ui,
        scheduler,
        autostart,
        shortcuts,
        translator: RwLock::new(translator),
        flags,
        paths,
        updater,
    })
}
