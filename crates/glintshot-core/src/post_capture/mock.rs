use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use super::{AfterCapture, EditorSaved, PostCaptureDeps, PostCaptureService, SavedSink};
use crate::app_state::AppStateStore;
use crate::capture::Capturer;
use crate::capture::layout_cell::LayoutCell;
use crate::capture::mock::DriverMocks;
use crate::clipboard::mock::MockClipboard;
use crate::drag_out::mock::MockDragSource;
use crate::drag_out::{DragOut, DragOutDeps};
use crate::editor::EditorRegistry;
use crate::fs_port::mock::MockFs;
use crate::geometry::MonitorLayout;
use crate::history::mock::MockShotHistory;
use crate::pin::PinRegistry;
use crate::recents::RecentsStore;
use crate::settings::{Platform, SettingsPatch, SettingsStore};
use crate::system::mock::MockSound;

pub const PICTURES_DIR: &str = "/Users/me/Pictures";
pub const DEFAULT_FOLDER: &str = "/Users/me/Pictures/Glintshot";
pub const RECENTS_DIR: &str = "/data/recents";
pub const DRAG_DIR: &str = "/data/drag";

#[derive(Debug, Default)]
pub struct MockSavedSink {
    calls: Mutex<Vec<EditorSaved>>,
}

impl MockSavedSink {
    pub fn calls(&self) -> Vec<EditorSaved> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl SavedSink for MockSavedSink {
    fn shot_saved(&self, saved: &EditorSaved) {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(saved.clone());
    }
}

pub struct PostCaptureMocks {
    pub editors: Arc<EditorRegistry>,
    pub pins: Arc<PinRegistry>,
    pub drag: Arc<DragOut>,
    pub drag_source: Arc<MockDragSource>,
    pub saved: Arc<MockSavedSink>,
    pub fs: Arc<MockFs>,
    pub clipboard: Arc<MockClipboard>,
    pub sound: Arc<MockSound>,
    pub state: Arc<AppStateStore>,
    pub recents: Arc<RecentsStore>,
    pub settings: Arc<SettingsStore>,
    pub history: Arc<MockShotHistory>,
    deps: PostCaptureDeps,
}

impl PostCaptureMocks {
    #[allow(clippy::panic)]
    pub fn new(driver: &DriverMocks, layout: MonitorLayout) -> Self {
        let fs = Arc::new(MockFs::new());
        let Ok((settings, _)) = SettingsStore::load(
            PathBuf::from("/data/settings.json"),
            fs.clone(),
            driver.clock.clone(),
            Platform::MacOs,
            Path::new(PICTURES_DIR),
        ) else {
            panic!("mock settings failed to load")
        };
        let Ok((state, _)) = AppStateStore::load(
            PathBuf::from("/data/state.json"),
            fs.clone(),
            driver.clock.clone(),
        ) else {
            panic!("mock app state failed to load")
        };
        let state = Arc::new(state);
        let Ok(recents) = RecentsStore::new(PathBuf::from(RECENTS_DIR), fs.clone(), state.clone())
        else {
            panic!("mock recents failed to open")
        };
        let settings = Arc::new(settings);
        let recents = Arc::new(recents);
        let clipboard = Arc::new(MockClipboard::default());
        let sound = Arc::new(MockSound::default());
        let editors = Arc::new(EditorRegistry::new());
        let pins = Arc::new(PinRegistry::new(
            Arc::clone(&driver.shots),
            driver.capturer.desktop_space(),
        ));
        let saved = Arc::new(MockSavedSink::default());
        let drag_source = Arc::new(MockDragSource::default());
        let drag = Arc::new(DragOut::new(DragOutDeps {
            fs: fs.clone(),
            dir: PathBuf::from(DRAG_DIR),
            clock: driver.clock.clone(),
            scheduler: driver.scheduler.clone(),
            source: drag_source.clone(),
            shots: Arc::clone(&driver.shots),
            settings: Arc::clone(&settings),
            state: Arc::clone(&state),
        }));
        let history = Arc::new(MockShotHistory::default());
        let deps = PostCaptureDeps {
            editors: Arc::clone(&editors),
            pins: Arc::clone(&pins),
            drag: Arc::clone(&drag),
            saved: saved.clone(),
            clipboard: clipboard.clone(),
            sound: sound.clone(),
            shutter: driver.shutter.clone(),
            ui: driver.ui.clone(),
            fs: fs.clone(),
            clock: driver.clock.clone(),
            scheduler: driver.scheduler.clone(),
            app_info: driver.app_info.clone(),
            toasts: Arc::clone(&driver.toasts),
            shots: Arc::clone(&driver.shots),
            recents: Arc::clone(&recents),
            state: Arc::clone(&state),
            settings: Arc::clone(&settings),
            history: history.clone(),
            layout: LayoutCell::new(layout),
            default_folder: PathBuf::from(DEFAULT_FOLDER),
        };
        Self {
            editors,
            pins,
            drag,
            drag_source,
            saved,
            fs,
            clipboard,
            sound,
            state,
            recents,
            settings,
            history,
            deps,
        }
    }

    pub fn deps(&self) -> PostCaptureDeps {
        self.deps.clone()
    }

    pub fn service(&self) -> PostCaptureService {
        PostCaptureService::new(self.deps())
    }

    #[allow(clippy::panic)]
    pub fn set_after(&self, after: AfterCapture) {
        for patch in [
            SettingsPatch::SetCopyToClipboard(after.copy_to_clipboard),
            SettingsPatch::SetShowQuickCard(after.show_quick_card),
            SettingsPatch::SetPlaySound(after.play_sound),
            SettingsPatch::SetShutterEffect(after.shutter_effect),
        ] {
            if let Err(error) = self.settings.apply(patch) {
                panic!("mock settings patch failed: {error}");
            }
        }
    }
}
