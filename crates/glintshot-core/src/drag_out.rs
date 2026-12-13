use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::app_state::AppStateStore;
use crate::clock::{Clock, local_or_epoch};
use crate::errors::PlatformError;
use crate::filename::{FilenameContext, NameMatcher};
use crate::fs_port::{FsError, FsPort};
use crate::geometry::{LogicalPoint, LogicalSize};
use crate::image_ops::ImageFormat;
use crate::save::{MAX_COLLISION_SUFFIX, SaveError, pattern_stem, write_unique};
use crate::settings::SettingsStore;
use crate::shots::{Shot, ShotHolder, ShotId, ShotStore};
use crate::ui_port::{ScheduledEvent, Scheduler};

#[cfg(any(test, feature = "mock"))]
pub mod mock;

pub const DRAG_CLEANUP_MS: u64 = 30_000;
const FILE_FORMAT: ImageFormat = ImageFormat::Png;
const MAX_SWEPT_FILES: usize = 10_000;
const PREVIEW_MAX: LogicalSize = LogicalSize {
    width: 180.0,
    height: 120.0,
};
const PREVIEW_MIN_SIDE: f64 = 1.0;

#[derive(Clone, PartialEq)]
pub struct DragPreview {
    pub png: Vec<u8>,
    pub size: LogicalSize,
    pub origin: LogicalPoint,
}

impl fmt::Debug for DragPreview {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DragPreview")
            .field("png_len", &self.png.len())
            .field("size", &self.size)
            .field("origin", &self.origin)
            .finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DragEnd {
    Dropped,
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum DragError {
    #[error("the mouse button is not pressed")]
    NotPressed,
    #[error("the window of the drag is missing")]
    WindowMissing,
    #[error("another drag is active")]
    Busy,
    #[error("starting the drag failed: {0}")]
    Platform(PlatformError),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum DragOutError {
    #[error("the capture has no card")]
    NotFound,
    #[error("the drag file failed: {0}")]
    File(SaveError),
    #[error("the drag folder failed: {0}")]
    Folder(FsError),
    #[error("the drag failed: {0}")]
    Drag(DragError),
}

pub trait DragSource: Send + Sync {
    fn is_active(&self) -> bool;
    fn begin(
        &self,
        file: &Path,
        preview: &DragPreview,
        on_end: Box<dyn FnOnce(DragEnd) + Send>,
    ) -> Result<(), DragError>;
}

pub trait CardTimer: Send + Sync {
    fn drag_started(&self, shot: ShotId);
    fn drag_ended(&self, shot: ShotId);
}

pub struct DragOutDeps {
    pub fs: Arc<dyn FsPort>,
    pub dir: PathBuf,
    pub clock: Arc<dyn Clock>,
    pub scheduler: Arc<dyn Scheduler>,
    pub source: Arc<dyn DragSource>,
    pub shots: Arc<ShotStore>,
    pub settings: Arc<SettingsStore>,
    pub state: Arc<AppStateStore>,
}

struct ShotHold {
    shots: Arc<ShotStore>,
    shot: ShotId,
}

impl ShotHold {
    fn claim(shots: &Arc<ShotStore>, shot: ShotId) -> Option<Self> {
        shots.claim(shot, ShotHolder::Pipeline).then(|| Self {
            shots: Arc::clone(shots),
            shot,
        })
    }
}

impl Drop for ShotHold {
    fn drop(&mut self) {
        self.shots.release(self.shot, ShotHolder::Pipeline);
    }
}

struct StartSlot<'a>(&'a AtomicBool);

impl<'a> StartSlot<'a> {
    fn claim(is_starting: &'a AtomicBool) -> Option<Self> {
        (!is_starting.swap(true, Ordering::AcqRel)).then(|| Self(is_starting))
    }
}

impl Drop for StartSlot<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

struct Session {
    token: u64,
    shot: ShotId,
    file: PathBuf,
    card: Arc<dyn CardTimer>,
    is_card_gone: bool,
    _hold: Option<ShotHold>,
}

#[derive(Default)]
struct DragFiles {
    last_token: u64,
    active: Option<Session>,
    dropped: BTreeMap<u64, PathBuf>,
    written: BTreeSet<PathBuf>,
}

pub struct DragOut {
    deps: DragOutDeps,
    is_starting: AtomicBool,
    files: Mutex<DragFiles>,
}

impl DragOut {
    pub fn new(deps: DragOutDeps) -> Self {
        Self {
            deps,
            is_starting: AtomicBool::new(false),
            files: Mutex::default(),
        }
    }

    pub fn start(
        self: &Arc<Self>,
        shot: ShotId,
        at: LogicalPoint,
        card: Arc<dyn CardTimer>,
    ) -> Result<(), DragOutError> {
        let busy = DragOutError::Drag(DragError::Busy);
        let _starting = StartSlot::claim(&self.is_starting).ok_or(busy)?;
        let stored = self.shot_on_card(shot).ok_or(DragOutError::NotFound)?;
        if self.deps.source.is_active() {
            return Err(busy);
        }
        self.settle_lost_session();
        let hold = ShotHold::claim(&self.deps.shots, shot);
        let preview = preview(&stored, at)?;
        let file = self.write(&stored)?;
        let token = self.open_session(shot, file.clone(), Arc::clone(&card), hold);
        card.drag_started(shot);
        let drag = Arc::downgrade(self);
        let on_end = move |end| {
            if let Some(drag) = drag.upgrade() {
                drag.ended(token, end);
            }
        };
        self.deps
            .source
            .begin(&file, &preview, Box::new(on_end))
            .inspect_err(|error| {
                tracing::warn!(code = "drag_begin_failed", token, error = %error);
                self.ended(token, DragEnd::Cancelled);
            })
            .map_err(DragOutError::Drag)
    }

    fn shot_on_card(&self, shot: ShotId) -> Option<Arc<Shot>> {
        let shots = &self.deps.shots;
        shots
            .get(shot)
            .filter(|_| shots.is_held_by(shot, ShotHolder::Card))
    }

    fn open_session(
        &self,
        shot: ShotId,
        file: PathBuf,
        card: Arc<dyn CardTimer>,
        hold: Option<ShotHold>,
    ) -> u64 {
        let mut files = self.lock();
        files.last_token += 1;
        let token = files.last_token;
        files.written.insert(file.clone());
        files.active = Some(Session {
            token,
            shot,
            file,
            card,
            is_card_gone: false,
            _hold: hold,
        });
        tracing::debug!(token, shot = shot.0, "drag_opened");
        token
    }

    fn settle_lost_session(&self) {
        let lost = self.lock().active.take();
        if let Some(lost) = lost {
            tracing::warn!(code = "drag_end_lost", token = lost.token);
            self.settle(lost, DragEnd::Dropped);
        }
    }

    fn ended(&self, token: u64, end: DragEnd) {
        let session = self.lock().active.take_if(|open| open.token == token);
        if let Some(session) = session {
            self.settle(session, end);
        }
    }

    fn settle(&self, session: Session, end: DragEnd) {
        let token = session.token;
        tracing::debug!(token, end = ?end, "drag_ended");
        match end {
            DragEnd::Dropped => {
                self.lock().dropped.insert(token, session.file);
                self.deps
                    .scheduler
                    .schedule(DRAG_CLEANUP_MS, ScheduledEvent::DragCleanup { token });
            }
            DragEnd::Cancelled => self.remove(&session.file),
        }
        if !session.is_card_gone {
            session.card.drag_ended(session.shot);
        }
    }

    fn remove(&self, file: &Path) {
        match self.deps.fs.remove_file(file) {
            Ok(()) | Err(FsError::NotFound) => {
                self.lock().written.remove(file);
            }
            Err(error) => tracing::warn!(code = "drag_cleanup_failed", error = %error),
        }
    }

    fn lock(&self) -> MutexGuard<'_, DragFiles> {
        self.files.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn ensure_folder(&self) -> Result<(), FsError> {
        let DragOutDeps { fs, dir, .. } = &self.deps;
        match fs.require_unlinked_dir(dir) {
            Ok(()) | Err(FsError::NotFound) => fs.ensure_dir(dir, true),
            Err(error) => Err(error),
        }
    }

    fn write(&self, shot: &Shot) -> Result<PathBuf, DragOutError> {
        let deps = &self.deps;
        self.ensure_folder().map_err(DragOutError::Folder)?;
        let ctx = FilenameContext {
            now: local_or_epoch(deps.clock.as_ref()),
            counter: deps.state.snapshot().save_counter.saturating_add(1),
            app: shot.source_app.as_ref().map(|app| app.name.as_str()),
        };
        let pattern = deps.settings.get().general.save.filename_pattern;
        let ext = FILE_FORMAT.extension();
        let stem = pattern_stem(&pattern, &ctx, ext);
        write_unique(deps.fs.as_ref(), &deps.dir, &stem, ext, shot.png(), true)
            .map(|(_, path)| path)
            .map_err(DragOutError::File)
    }

    pub fn card_dismissed(&self, shot: ShotId) {
        if let Some(open) = self.lock().active.as_mut().filter(|open| open.shot == shot) {
            open.is_card_gone = true;
        }
    }

    pub fn cleanup_due(&self, token: u64) {
        let file = self.lock().dropped.remove(&token);
        if let Some(file) = file {
            self.remove(&file);
        }
    }

    pub fn sweep(&self) {
        let (forgotten, written) = {
            let mut files = self.lock();
            files.dropped.clear();
            (files.active.take(), files.written.clone())
        };
        drop(forgotten);
        let DragOutDeps { fs, dir, .. } = &self.deps;
        let listed = fs
            .require_unlinked_dir(dir)
            .and_then(|()| fs.list_files(dir, MAX_SWEPT_FILES));
        let files = match listed {
            Ok(files) => files,
            Err(FsError::NotFound) => return,
            Err(error) => {
                tracing::warn!(code = "drag_sweep_failed", error = %error);
                return;
            }
        };
        let names = self.file_names();
        files
            .iter()
            .filter(|file| written.contains(*file) || has_name_of(file, &names))
            .for_each(|file| self.remove(file));
    }

    fn file_names(&self) -> NameMatcher {
        let pattern = self.deps.settings.get().general.save.filename_pattern;
        NameMatcher::new(&pattern, MAX_COLLISION_SUFFIX, FILE_FORMAT.extension())
    }
}

fn has_name_of(file: &Path, names: &NameMatcher) -> bool {
    file.file_name()
        .and_then(OsStr::to_str)
        .is_some_and(|name| names.matches(name))
}

fn preview(shot: &Shot, at: LogicalPoint) -> Result<DragPreview, DragOutError> {
    let png = shot
        .card_thumbnail()
        .map_err(|error| DragOutError::File(SaveError::Encode(error)))?
        .to_vec();
    let full = shot.logical_size();
    let scale = (PREVIEW_MAX.width / full.width)
        .min(PREVIEW_MAX.height / full.height)
        .min(1.0);
    let size = LogicalSize {
        width: (full.width * scale).max(PREVIEW_MIN_SIDE),
        height: (full.height * scale).max(PREVIEW_MIN_SIDE),
    };
    Ok(DragPreview {
        png,
        size,
        origin: LogicalPoint {
            x: at.x - size.width / 2.0,
            y: at.y - size.height / 2.0,
        },
    })
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::mock::CardTimerCall::{Ended, Started};
    use super::mock::{MockCardTimer, MockDragSource};
    use super::*;
    use crate::capture::mock::{DriverMocks, layout_of, monitor};
    use crate::fs_port::mock::FsOp;
    use crate::image_ops::{PngSpeed, decode_png, encode_png};
    use crate::post_capture::mock::{DRAG_DIR, PostCaptureMocks};
    use crate::settings::SettingsPatch;
    use crate::shots::{ShotInit, ShotSource};
    use crate::system::AppIdentity;

    const AT: LogicalPoint = LogicalPoint { x: 100.0, y: 60.0 };
    const A: ShotId = ShotId(1);
    const B: ShotId = ShotId(2);
    const UNAVAILABLE: PlatformError = PlatformError::Unavailable { operation: "test" };

    struct Rig {
        driver: DriverMocks,
        post: PostCaptureMocks,
        card: Arc<MockCardTimer>,
    }

    fn pixels(id: u64) -> Vec<u8> {
        (0..32).map(|i| (i * 7 + id) as u8).collect()
    }

    fn init(id: u64) -> ShotInit {
        let rgba = pixels(id);
        ShotInit {
            id: ShotId(id),
            width: 4,
            height: 2,
            monitor: None,
            created_unix_ms: 0,
            source_app: Some(AppIdentity {
                pid: 4,
                name: "Find/er".to_owned(),
                bundle_id: None,
            }),
            source: ShotSource::Area,
            scale: 2.0,
            place: None,
            png: encode_png(&rgba, 4, 2, PngSpeed::Fast).unwrap(),
            rgba,
        }
    }

    impl Rig {
        fn new() -> Self {
            let layout = layout_of(vec![monitor(1, 0.0, 800.0, 600.0, 2.0)]);
            let driver = DriverMocks::new(layout.clone(), 77);
            let post = PostCaptureMocks::new(&driver, layout);
            Self {
                driver,
                post,
                card: Arc::default(),
            }
        }

        fn with_card() -> Self {
            let rig = Self::new();
            rig.show(init(1));
            rig
        }

        fn show(&self, init: ShotInit) {
            self.driver.shots.insert(Shot::new(init), ShotHolder::Card);
        }

        fn source(&self) -> &MockDragSource {
            &self.post.drag_source
        }

        fn start(&self, shot: ShotId) -> Result<(), DragOutError> {
            self.post.drag.start(shot, AT, self.card.clone())
        }

        fn files(&self) -> Vec<PathBuf> {
            self.post.fs.files_in(Path::new(DRAG_DIR))
        }

        fn cleanups(&self) -> Vec<(u64, u64)> {
            self.driver
                .scheduler
                .scheduled()
                .into_iter()
                .filter_map(|(after, ev)| match ev {
                    ScheduledEvent::DragCleanup { token } => Some((after, token)),
                    _ => None,
                })
                .collect()
        }

        fn clean_up(&self, index: usize) {
            let (_, token) = self.cleanups()[index];
            self.post.drag.cleanup_due(token);
        }

        fn drag_holds(&self, shot: ShotId) -> bool {
            self.driver.shots.is_held_by(shot, ShotHolder::Pipeline)
        }
    }

    fn path(name: &str) -> PathBuf {
        Path::new(DRAG_DIR).join(name)
    }

    #[test]
    fn a_drag_writes_the_exported_image_to_a_private_file() {
        let rig = Rig::with_card();
        assert_eq!(rig.files(), [] as [PathBuf; 0]);
        assert!(!rig.post.fs.is_dir(Path::new(DRAG_DIR)));

        assert_eq!(rig.start(A), Ok(()));

        let [file] = rig.files().try_into().unwrap();
        assert_eq!(file, path("Glintshot 2026-12-11 12.00.00.png"));
        assert_eq!(rig.post.fs.is_private(&file), Some(true));
        assert_eq!(rig.post.fs.is_private(Path::new(DRAG_DIR)), Some(true));
        let written = rig.post.fs.file(&file).unwrap();
        assert_eq!(decode_png(&written), Ok((pixels(1), 4, 2)));
        assert_eq!(written, rig.driver.shots.get(A).unwrap().png());
        assert_eq!(rig.source().begun()[0].file, file);
    }

    #[test]
    fn the_file_name_is_the_sanitised_save_name_and_always_png() {
        let rig = Rig::with_card();
        for patch in [
            SettingsPatch::SetFilenamePattern("../{app} {n}: a/b".to_owned()),
            SettingsPatch::SetFormat(crate::image_ops::ImageFormat::Jpg),
        ] {
            rig.post.settings.apply(patch).unwrap();
        }
        rig.start(A).unwrap();
        assert_eq!(rig.files(), [path("..Finder 1 ab.png")]);
        assert_eq!(rig.post.state.snapshot().save_counter, 0);
    }

    #[test]
    fn the_preview_is_the_thumbnail_centred_on_the_grabbed_point() {
        let rig = Rig::with_card();
        rig.start(A).unwrap();
        let small = rig.source().begun()[0].preview.clone();
        let thumb = rig.driver.shots.get(A).unwrap();
        assert_eq!(small.png, thumb.card_thumbnail().unwrap());
        assert_eq!((small.size.width, small.size.height), (2.0, 1.0));
        assert_eq!((small.origin.x, small.origin.y), (99.0, 59.5));

        for ((width, height), size) in [
            ((1440, 400), (180.0, 50.0)),
            ((100, 1200), (10.0, 120.0)),
            ((1, 3000), (1.0, 120.0)),
            ((3000, 1), (180.0, 1.0)),
        ] {
            let rig = Rig::new();
            let rgba = vec![9; width as usize * height as usize * 4];
            rig.show(ShotInit {
                width,
                height,
                png: encode_png(&rgba, width, height, PngSpeed::Fast).unwrap(),
                rgba,
                ..init(1)
            });
            rig.start(A).unwrap();
            let preview = rig.source().begun()[0].preview.clone();
            assert_eq!((preview.size.width, preview.size.height), size);
            assert_eq!(preview.origin.x, AT.x - size.0 / 2.0);
            assert_eq!(preview.origin.y, AT.y - size.1 / 2.0);
        }
    }

    #[test]
    fn the_timer_is_paused_before_the_session_begins() {
        let rig = Rig::with_card();
        let seen = Arc::clone(&rig.card);
        let calls_at_begin = Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = Arc::clone(&calls_at_begin);
        rig.source()
            .on_next_begin(move || *sink.lock().unwrap() = seen.calls());
        rig.start(A).unwrap();
        assert_eq!(*calls_at_begin.lock().unwrap(), [Started(A)]);
        assert_eq!(rig.card.calls(), [Started(A)]);
    }

    #[test]
    fn a_drop_resumes_the_timer_and_removes_the_file_after_thirty_seconds() {
        let rig = Rig::with_card();
        rig.start(A).unwrap();
        assert!(rig.drag_holds(A));
        assert!(rig.source().end(0, DragEnd::Dropped));
        assert_eq!(rig.card.calls(), [Started(A), Ended(A)]);
        assert!(!rig.drag_holds(A));
        assert_eq!(rig.files().len(), 1);
        let [(after, token)] = rig.cleanups().try_into().unwrap();
        assert_eq!(after, DRAG_CLEANUP_MS);
        assert_eq!(DRAG_CLEANUP_MS, 30_000);

        rig.post.drag.cleanup_due(token + 1);
        assert_eq!(rig.files().len(), 1);
        rig.post.drag.cleanup_due(token);
        assert_eq!(rig.files(), [] as [PathBuf; 0]);
        rig.post.drag.cleanup_due(token);
        assert_eq!(rig.post.fs.count(FsOp::RemoveFile), 1);
    }

    #[test]
    fn a_cancelled_drag_removes_the_file_at_once() {
        let rig = Rig::with_card();
        rig.start(A).unwrap();
        assert!(rig.source().end(0, DragEnd::Cancelled));
        assert_eq!(rig.files(), [] as [PathBuf; 0]);
        assert_eq!(rig.cleanups(), []);
        assert_eq!(rig.card.calls(), [Started(A), Ended(A)]);
        assert!(!rig.drag_holds(A));
        assert!(rig.driver.shots.is_held_by(A, ShotHolder::Card));
    }

    #[test]
    fn a_session_that_ends_while_it_begins_is_settled_once() {
        for (end, left) in [(DragEnd::Dropped, 1), (DragEnd::Cancelled, 0)] {
            let rig = Rig::with_card();
            rig.source().end_next_at_once(end);
            assert_eq!(rig.start(A), Ok(()));
            assert_eq!(rig.files().len(), left);
            assert_eq!(rig.cleanups().len(), left);
            assert_eq!(rig.card.calls(), [Started(A), Ended(A)]);
            assert!(!rig.drag_holds(A));
        }
    }

    #[test]
    fn a_failed_begin_removes_the_file_and_resumes_the_timer() {
        for error in [
            DragError::NotPressed,
            DragError::WindowMissing,
            DragError::Platform(UNAVAILABLE),
        ] {
            let rig = Rig::with_card();
            rig.source().set_fail(Some(error));
            assert_eq!(rig.start(A), Err(DragOutError::Drag(error)));
            assert_eq!(rig.post.fs.count(FsOp::WriteNew), 1);
            assert_eq!(rig.files(), [] as [PathBuf; 0]);
            assert_eq!(rig.cleanups(), []);
            assert_eq!(rig.card.calls(), [Started(A), Ended(A)]);
            assert!(!rig.drag_holds(A));

            rig.source().set_fail(None);
            assert_eq!(rig.start(A), Ok(()));
        }
    }

    #[test]
    fn a_shot_without_a_card_is_not_found_and_leaves_no_file() {
        let rig = Rig::with_card();
        rig.driver.shots.hold(A, ShotHolder::Pin);
        rig.driver.shots.release(A, ShotHolder::Card);
        for shot in [A, ShotId(99)] {
            assert_eq!(rig.start(shot), Err(DragOutError::NotFound));
        }
        assert_eq!(rig.post.fs.count(FsOp::WriteNew), 0);
        assert_eq!(rig.source().begun(), []);
        assert_eq!(rig.card.calls(), []);
    }

    #[test]
    fn a_second_drag_is_refused_while_the_first_one_is_active() {
        let rig = Rig::with_card();
        rig.start(A).unwrap();
        assert_eq!(rig.start(A), Err(DragOutError::Drag(DragError::Busy)));
        assert_eq!(rig.files().len(), 1);
        assert_eq!(rig.post.fs.count(FsOp::WriteNew), 1);
        assert_eq!(rig.source().begun().len(), 1);
        assert_eq!(rig.card.calls(), [Started(A)]);
        assert!(rig.drag_holds(A));
        assert!(rig.source().end(0, DragEnd::Cancelled));
        assert_eq!(rig.start(A), Ok(()));
    }

    #[test]
    fn a_drag_that_is_still_starting_refuses_another_one() {
        let rig = Rig::with_card();
        let refused = Arc::new(std::sync::Mutex::new(None));
        let (drag, card, sink) = (
            Arc::clone(&rig.post.drag),
            Arc::clone(&rig.card),
            Arc::clone(&refused),
        );
        rig.source().on_next_begin(move || {
            *sink.lock().unwrap() = Some(drag.start(A, AT, card));
        });
        assert_eq!(rig.start(A), Ok(()));
        assert_eq!(
            *refused.lock().unwrap(),
            Some(Err(DragOutError::Drag(DragError::Busy)))
        );
        assert_eq!(rig.files().len(), 1);
        assert_eq!(rig.card.calls(), [Started(A)]);
    }

    #[test]
    fn a_source_that_panics_does_not_block_the_next_drag() {
        let rig = Rig::with_card();
        rig.source().on_next_begin(|| panic!("source failed"));
        let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| rig.start(A)));
        assert!(unwound.is_err());
        assert_eq!(rig.start(A), Ok(()));
    }

    #[test]
    fn second_drag_within_cleanup_window() {
        let rig = Rig::with_card();
        rig.start(A).unwrap();
        rig.source().end(0, DragEnd::Dropped);
        rig.start(A).unwrap();
        let [first, second] = [
            path("Glintshot 2026-12-11 12.00.00.png"),
            path("Glintshot 2026-12-11 12.00.00 (2).png"),
        ];
        assert_eq!(rig.files().len(), 2);
        assert_eq!(rig.source().begun()[1].file, second);

        rig.clean_up(0);
        assert_eq!(rig.post.fs.file(&first), None);
        assert!(rig.post.fs.file(&second).is_some());
        rig.source().end(1, DragEnd::Dropped);
        rig.clean_up(1);
        assert_eq!(rig.files(), [] as [PathBuf; 0]);
    }

    #[test]
    fn dismiss_during_drag_keeps_file() {
        for (end, left) in [(DragEnd::Dropped, 1), (DragEnd::Cancelled, 0)] {
            let rig = Rig::with_card();
            rig.start(A).unwrap();
            rig.driver.shots.release(A, ShotHolder::Card);
            rig.post.drag.card_dismissed(A);
            assert_eq!(rig.files().len(), 1);
            assert!(rig.driver.shots.get(A).is_some());

            rig.source().end(0, end);
            assert_eq!(rig.files().len(), left);
            assert_eq!(rig.cleanups().len(), left);
            assert_eq!(rig.card.calls(), [Started(A)]);
            assert!(rig.driver.shots.is_empty());
        }
    }

    #[test]
    fn a_dismissed_card_does_not_mark_the_drag_of_another_shot() {
        let rig = Rig::with_card();
        rig.start(A).unwrap();
        rig.post.drag.card_dismissed(B);
        rig.source().end(0, DragEnd::Cancelled);
        assert_eq!(rig.card.calls(), [Started(A), Ended(A)]);
    }

    #[test]
    fn a_card_dismissed_after_the_drop_keeps_the_file_for_thirty_seconds() {
        let rig = Rig::with_card();
        rig.start(A).unwrap();
        rig.source().end(0, DragEnd::Dropped);
        rig.driver.shots.release(A, ShotHolder::Card);
        rig.post.drag.card_dismissed(A);
        assert_eq!(rig.files().len(), 1);
        rig.clean_up(0);
        assert_eq!(rig.files(), [] as [PathBuf; 0]);
    }

    #[test]
    fn lost_end_callback_does_not_block() {
        let rig = Rig::with_card();
        rig.show(init(2));
        rig.start(A).unwrap();
        rig.source().release_button();

        assert_eq!(rig.start(B), Ok(()));
        assert_eq!(rig.card.calls(), [Started(A), Ended(A), Started(B)]);
        assert!(!rig.drag_holds(A));
        assert!(rig.drag_holds(B));
        assert_eq!(rig.files().len(), 2);
        assert_eq!(rig.cleanups().len(), 1);
        assert_eq!(rig.cleanups()[0].0, DRAG_CLEANUP_MS);

        assert!(rig.source().end(0, DragEnd::Cancelled));
        assert_eq!(rig.card.calls(), [Started(A), Ended(A), Started(B)]);
        assert_eq!(rig.files().len(), 2);
        assert!(rig.drag_holds(B));

        rig.clean_up(0);
        assert_eq!(rig.files(), [rig.source().begun()[1].file.clone()]);
        rig.source().end(1, DragEnd::Cancelled);
        assert_eq!(rig.files(), [] as [PathBuf; 0]);
    }

    #[test]
    fn a_drag_keeps_its_shot_from_being_evicted() {
        let rig = Rig::with_card();
        rig.start(A).unwrap();
        for id in 2..5 {
            rig.show(init(id));
        }
        assert!(rig.driver.shots.get(A).is_some());
        rig.source().end(0, DragEnd::Cancelled);
        rig.show(init(5));
        assert!(rig.driver.shots.get(A).is_none());
    }

    #[test]
    fn a_drag_leaves_the_hold_of_a_running_pipeline_alone() {
        let rig = Rig::with_card();
        rig.driver.shots.hold(A, ShotHolder::Pipeline);
        rig.start(A).unwrap();
        rig.source().end(0, DragEnd::Cancelled);
        assert!(rig.drag_holds(A));
    }

    #[test]
    fn a_folder_or_file_that_cannot_be_written_starts_nothing() {
        let rig = Rig::with_card();
        let dir = Path::new(DRAG_DIR);
        rig.post
            .fs
            .fail(FsOp::EnsureDir, dir, FsError::PermissionDenied);
        assert_eq!(
            rig.start(A),
            Err(DragOutError::Folder(FsError::PermissionDenied))
        );
        rig.post.fs.clear_faults();
        rig.post.fs.add_dir(dir);
        rig.post.fs.set_writable(dir, false);
        assert_eq!(
            rig.start(A),
            Err(DragOutError::File(SaveError::Write(
                FsError::PermissionDenied
            )))
        );
        assert_eq!(rig.card.calls(), []);
        assert_eq!(rig.source().begun(), []);
        assert!(!rig.drag_holds(A));
        rig.post.fs.set_writable(dir, true);
        assert_eq!(rig.start(A), Ok(()));
    }

    #[test]
    fn a_shot_without_a_thumbnail_starts_nothing() {
        let rig = Rig::new();
        rig.show(ShotInit {
            rgba: vec![1; 5],
            ..init(1)
        });
        assert!(matches!(
            rig.start(A),
            Err(DragOutError::File(SaveError::Encode(_)))
        ));
        assert_eq!(rig.post.fs.count(FsOp::WriteNew), 0);
        assert_eq!(rig.card.calls(), []);
    }

    #[test]
    fn a_file_that_cannot_be_removed_is_logged_without_its_path_and_swept_later() {
        let rig = Rig::with_card();
        rig.start(A).unwrap();
        let [file] = rig.files().try_into().unwrap();
        rig.post
            .fs
            .fail(FsOp::RemoveFile, &file, FsError::PermissionDenied);
        let ((), trace) = crate::spans::trace_capture::capture_trace(|| {
            rig.source().end(0, DragEnd::Cancelled);
        });
        assert!(trace.contains("drag_cleanup_failed"), "{trace}");
        assert!(!trace.contains("Glintshot 2026"), "{trace}");
        assert!(!trace.contains(DRAG_DIR), "{trace}");
        assert_eq!(rig.card.calls(), [Started(A), Ended(A)]);
        rig.post.fs.clear_faults();
        rig.post.drag.sweep();
        assert_eq!(rig.files(), [] as [PathBuf; 0]);
    }

    #[test]
    fn a_file_that_is_already_gone_is_no_failure() {
        let rig = Rig::with_card();
        rig.start(A).unwrap();
        rig.post.fs.remove_file(&rig.files()[0]).unwrap();
        let ((), trace) = crate::spans::trace_capture::capture_trace(|| {
            rig.source().end(0, DragEnd::Cancelled);
        });
        assert!(!trace.contains("drag_cleanup_failed"), "{trace}");
    }

    #[test]
    fn sweep_removes_every_file_of_the_app_and_forgets_the_active_drag() {
        let rig = Rig::with_card();
        rig.start(A).unwrap();
        rig.source().end(0, DragEnd::Dropped);
        rig.start(A).unwrap();
        let foreign = path("holiday.png");
        for file in [&path("Glintshot 2026-12-10 12.00.00.png"), &foreign] {
            rig.post.fs.add_file(file, b"x");
        }
        rig.post.fs.add_file(Path::new("/data/state.bak"), b"x");

        rig.post.drag.sweep();
        assert_eq!(rig.files(), [foreign]);
        assert!(rig.post.fs.file(Path::new("/data/state.bak")).is_some());
        assert!(!rig.drag_holds(A));

        let removed = rig.post.fs.count(FsOp::RemoveFile);
        rig.source().end(1, DragEnd::Dropped);
        rig.clean_up(0);
        assert_eq!(rig.cleanups().len(), 1);
        assert_eq!(rig.post.fs.count(FsOp::RemoveFile), removed);
    }

    #[test]
    fn sweep_knows_the_files_of_this_run_after_the_pattern_has_changed() {
        let rig = Rig::with_card();
        rig.start(A).unwrap();
        let [dropped] = rig.files().try_into().unwrap();
        rig.source().end(0, DragEnd::Dropped);
        rig.start(A).unwrap();
        let pattern = SettingsPatch::SetFilenamePattern("Shot {n}".to_owned());
        rig.post.settings.apply(pattern).unwrap();
        rig.post
            .fs
            .fail(FsOp::RemoveFile, &dropped, FsError::PermissionDenied);
        rig.post.drag.sweep();
        assert_eq!(rig.files(), [dropped]);

        rig.post.fs.clear_faults();
        let earlier = "Glintshot 2026-12-10 12.00.00.png";
        for name in [earlier, "Shot 7.png"] {
            rig.post.fs.add_file(&path(name), b"x");
        }
        rig.post.drag.sweep();
        assert_eq!(rig.files(), [path(earlier)]);
    }

    #[test]
    fn a_refused_folder_is_logged_without_its_path_and_never_used() {
        let rig = Rig::with_card();
        rig.start(A).unwrap();
        rig.source().end(0, DragEnd::Dropped);
        let files = rig.files();
        let ops = [FsOp::EnsureDir, FsOp::ListFiles, FsOp::RemoveFile];
        let counts = || ops.map(|op| rig.post.fs.count(op));
        let before = counts();
        rig.post.fs.fail(
            FsOp::RequireUnlinkedDir,
            Path::new(DRAG_DIR),
            FsError::NotADirectory,
        );
        assert_eq!(
            rig.start(A),
            Err(DragOutError::Folder(FsError::NotADirectory))
        );
        let ((), trace) = crate::spans::trace_capture::capture_trace(|| rig.post.drag.sweep());
        assert!(trace.contains("drag_sweep_failed"), "{trace}");
        assert!(!trace.contains(DRAG_DIR), "{trace}");
        assert_eq!(rig.files(), files);
        assert_eq!(counts(), before);
    }

    #[test]
    fn sweep_is_silent_without_a_folder_and_logs_one_that_cannot_be_read() {
        let rig = Rig::new();
        let sweep = || crate::spans::trace_capture::capture_trace(|| rig.post.drag.sweep()).1;
        assert!(!sweep().contains("drag_sweep_failed"));
        rig.post.fs.add_dir(Path::new(DRAG_DIR));
        rig.post.fs.fail(
            FsOp::ListFiles,
            Path::new(DRAG_DIR),
            FsError::PermissionDenied,
        );
        assert!(sweep().contains("drag_sweep_failed"));
    }

    #[test]
    fn a_preview_hides_its_bytes() {
        let preview = DragPreview {
            png: vec![211; 3],
            size: LogicalSize {
                width: 2.0,
                height: 1.0,
            },
            origin: AT,
        };
        let text = format!("{preview:?}");
        assert!(text.contains("png_len: 3"), "{text}");
        assert!(!text.contains("211"), "{text}");
    }
}
