use std::cmp::Reverse;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::app_state::{AppStateStore, RecentEntry, SavedFile};
use crate::fs_port::{FsError, FsPort};
use crate::image_ops::png_size;
use crate::settings::{LoadReport, SettingsError};
use crate::shots::{Shot, ShotId, UNSCALED};

const MAX_LISTED_FILES: usize = 256;
pub const MAX_RECENTS: usize = 3;
pub const MAX_RECENT_PNG_BYTES: u64 = 64 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum RecentsError {
    #[error("recents io failed: {0}")]
    Io(#[from] FsError),
    #[error("recent capture {id} is unknown")]
    Unknown { id: u64 },
    #[error("recents state failed: {0}")]
    State(#[from] SettingsError),
}

pub struct RecentsStore {
    dir: PathBuf,
    fs: Arc<dyn FsPort>,
    state: Arc<AppStateStore>,
    rebuild_pending: AtomicBool,
}

impl RecentsStore {
    pub fn new(
        dir: PathBuf,
        fs: Arc<dyn FsPort>,
        state: Arc<AppStateStore>,
    ) -> Result<Self, RecentsError> {
        fs.ensure_dir(&dir, true)?;
        Ok(Self {
            dir,
            fs,
            state,
            rebuild_pending: AtomicBool::new(false),
        })
    }

    fn file_path(&self, id: ShotId) -> PathBuf {
        self.dir.join(recent_file_name(id))
    }

    fn remove_quietly_missing(&self, id: ShotId) -> Result<(), FsError> {
        match self.fs.remove_file(&self.file_path(id)) {
            Ok(()) | Err(FsError::NotFound) => Ok(()),
            Err(error) => Err(error),
        }
    }

    pub fn set_saved(&self, id: ShotId, file: SavedFile) -> Result<(), RecentsError> {
        if !self.list().iter().any(|e| e.id == id) {
            return Ok(());
        }
        self.state.update(|s| {
            if let Some(entry) = s.recents.iter_mut().find(|e| e.id == id) {
                entry.saved = Some(file);
            }
        })?;
        Ok(())
    }

    pub fn add(
        &self,
        shot: &Shot,
        saved: Option<SavedFile>,
    ) -> Result<Option<ShotId>, RecentsError> {
        self.state.ensure_persistent()?;
        if self.rebuild_pending.load(Ordering::SeqCst) {
            self.rebuild()?;
        }
        if !self.list().iter().any(|e| e.id == shot.id) {
            self.remove_quietly_missing(shot.id)?;
        }
        self.fs
            .write_new(&self.file_path(shot.id), shot.png(), true)?;
        let entry = RecentEntry {
            id: shot.id,
            created_unix_ms: shot.created_unix_ms,
            width: shot.width,
            height: shot.height,
            scale: shot.scale,
            saved,
        };
        let evicted = self.state.update(|s| {
            s.recents.retain(|e| e.id != shot.id);
            s.recents.insert(0, entry);
            s.recents.split_off(s.recents.len().min(MAX_RECENTS))
        });
        let evicted = match evicted {
            Ok(evicted) => evicted,
            Err(error) => {
                if let Err(cleanup) = self.remove_quietly_missing(shot.id) {
                    tracing::warn!(error = %cleanup, "recents_orphan_remove_failed");
                }
                return Err(error.into());
            }
        };
        for old in &evicted {
            self.remove_quietly_missing(old.id)?;
        }
        Ok(evicted.first().map(|e| e.id))
    }

    pub fn list(&self) -> Vec<RecentEntry> {
        self.state.snapshot().recents
    }

    pub fn read_png(&self, id: ShotId) -> Result<Vec<u8>, RecentsError> {
        if !self.list().iter().any(|e| e.id == id) {
            return Err(RecentsError::Unknown { id: id.0 });
        }
        Ok(self.fs.read(&self.file_path(id), MAX_RECENT_PNG_BYTES)?)
    }

    pub fn reconcile(&self, report: &LoadReport) -> Result<(), RecentsError> {
        if report.persist_failed {
            return Ok(());
        }
        let was_reset = index_was_reset(report) || self.list().is_empty();
        if !was_reset {
            let present = self.entries_with_a_file()?;
            if !present.is_empty() {
                self.store_index(present, 0)?;
                return self.remove_orphans();
            }
        }
        self.rebuild_pending.store(true, Ordering::SeqCst);
        self.rebuild()
    }

    fn entries_with_a_file(&self) -> Result<Vec<RecentEntry>, FsError> {
        let mut present = self.list();
        present.truncate(MAX_RECENTS);
        let mut checked = Ok(());
        present.retain(|entry| {
            checked.is_ok()
                && self
                    .fs
                    .exists(&self.file_path(entry.id))
                    .unwrap_or_else(|error| {
                        checked = Err(error);
                        false
                    })
        });
        checked.map(|()| present)
    }

    fn store_index(&self, recents: Vec<RecentEntry>, highest_id: u64) -> Result<(), RecentsError> {
        let current = self.state.snapshot();
        if current.recents == recents && current.next_shot_id > highest_id {
            return Ok(());
        }
        self.state.update(|s| {
            s.recents = recents;
            s.next_shot_id = s.next_shot_id.max(highest_id.saturating_add(1));
        })?;
        Ok(())
    }

    fn remove_orphans(&self) -> Result<(), RecentsError> {
        let indexed: Vec<PathBuf> = self.list().iter().map(|e| self.file_path(e.id)).collect();
        for file in self.fs.list_files(&self.dir, MAX_LISTED_FILES)? {
            if file.extension().is_some_and(|ext| ext == "png") && !indexed.contains(&file) {
                self.fs.remove_file(&file)?;
            }
        }
        Ok(())
    }

    fn rebuild(&self) -> Result<(), RecentsError> {
        let mut recents = self.entries_with_a_file()?;
        let files = self.fs.list_files(&self.dir, MAX_LISTED_FILES)?;
        let mut ids: Vec<u64> = files.iter().filter_map(|file| capture_id(file)).collect();
        ids.sort_unstable_by_key(|id| Reverse(*id));
        for id in ids.iter().copied().map(ShotId) {
            if recents.len() >= MAX_RECENTS {
                break;
            }
            if recents.iter().all(|e| e.id != id) {
                recents.extend(self.entry_from_file(id)?);
            }
        }
        recents.sort_by_key(|e| Reverse(e.id.0));
        tracing::info!(code = "recents_rebuilt", count = recents.len());
        self.store_index(recents, ids.first().copied().unwrap_or(0))?;
        self.rebuild_pending.store(false, Ordering::SeqCst);
        Ok(())
    }

    fn entry_from_file(&self, id: ShotId) -> Result<Option<RecentEntry>, FsError> {
        let path = self.file_path(id);
        let png = match self.fs.read(&path, MAX_RECENT_PNG_BYTES) {
            Ok(png) => png,
            Err(FsError::TooLarge | FsError::NotFound) => return Ok(None),
            Err(error) => return Err(error),
        };
        let Ok((width, height)) = png_size(&png) else {
            tracing::warn!(code = "recents_rebuild_skipped", id = id.0);
            return Ok(None);
        };
        Ok(Some(RecentEntry {
            id,
            created_unix_ms: self.fs.stamp(&path)?.modified_unix_ms,
            width,
            height,
            scale: UNSCALED,
            saved: None,
        }))
    }
}

fn index_was_reset(report: &LoadReport) -> bool {
    report.recovered_corrupt
        || report.created_default
        || report
            .warnings
            .iter()
            .any(|warning| warning.path.starts_with("recents"))
}

fn capture_id(file: &Path) -> Option<u64> {
    let name = file.file_name()?.to_str()?;
    let id: u64 = name.strip_suffix(".png")?.parse().ok()?;
    (name == recent_file_name(ShotId(id))).then_some(id)
}

fn recent_file_name(id: ShotId) -> String {
    format!("{}.png", id.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::{LocalDateTime, MockClock};
    use crate::fs_port::FileStamp;
    use crate::fs_port::mock::{FsOp, MockFs};
    use crate::geometry::MonitorId;
    use crate::image_ops::{ImageFormat, encode};
    use crate::shots::{ShotInit, ShotSource};

    const NOW_MS: u64 = 1_800_000_000_000;
    const DIR: &str = "/data/recents";

    fn clock() -> Arc<MockClock> {
        let local = LocalDateTime {
            year: 2027,
            month: 1,
            day: 15,
            hour: 8,
            minute: 0,
            second: 0,
        };
        Arc::new(MockClock::new(0, NOW_MS, local))
    }

    fn load(fs: &Arc<MockFs>) -> (RecentsStore, LoadReport) {
        let (state, report) = AppStateStore::load(state_path(), fs.clone(), clock()).unwrap();
        let recents = RecentsStore::new(PathBuf::from(DIR), fs.clone(), Arc::new(state)).unwrap();
        (recents, report)
    }

    fn open(fs: &Arc<MockFs>) -> RecentsStore {
        load(fs).0
    }

    fn start(fs: &Arc<MockFs>) -> (RecentsStore, Result<(), RecentsError>) {
        let (store, report) = load(fs);
        let reconciled = store.reconcile(&report);
        (store, reconciled)
    }

    fn state_path() -> PathBuf {
        PathBuf::from("/data/state.json")
    }

    fn file_ids(fs: &MockFs) -> Vec<String> {
        fs.files_in(Path::new(DIR))
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect()
    }

    fn store_captures(fs: &MockFs, ids: impl IntoIterator<Item = u64>) {
        let png = encode(&[7; 24], 3, 2, ImageFormat::Png).unwrap();
        for id in ids {
            fs.add_file(&png_path(id), &png);
            fs.set_modified(&png_path(id), NOW_MS + id);
        }
    }

    fn rebuilt(id: u64) -> RecentEntry {
        RecentEntry {
            id: ShotId(id),
            created_unix_ms: NOW_MS + id,
            width: 3,
            height: 2,
            scale: 1.0,
            saved: None,
        }
    }

    fn saved(path: &str) -> SavedFile {
        SavedFile {
            path: PathBuf::from(path),
            stamp: FileStamp {
                len: 5,
                modified_unix_ms: 77,
            },
        }
    }

    fn shot(id: u64) -> Shot {
        Shot::new(ShotInit {
            id: ShotId(id),
            width: 4,
            height: 2,
            monitor: Some(MonitorId(1)),
            created_unix_ms: NOW_MS + id,
            source_app: None,
            source: ShotSource::Area,
            scale: 2.0,
            place: None,
            rgba: vec![0; 32],
            png: vec![id as u8; 5],
        })
    }

    fn png_path(id: u64) -> PathBuf {
        PathBuf::from(format!("/data/recents/{id}.png"))
    }

    fn ids(store: &RecentsStore) -> Vec<u64> {
        store.list().iter().map(|e| e.id.0).collect()
    }

    #[test]
    fn four_inserts_keep_three_delete_oldest() {
        let fs = Arc::new(MockFs::new());
        let store = open(&fs);
        for id in 1..=3 {
            assert_eq!(store.add(&shot(id), None), Ok(None));
        }
        assert_eq!(store.add(&shot(4), None), Ok(Some(ShotId(1))));

        assert_eq!(ids(&store), [4, 3, 2]);
        assert_eq!(fs.file(&png_path(1)), None);
        for id in 2..=4 {
            assert_eq!(fs.file(&png_path(id)), Some(vec![id as u8; 5]));
        }
        assert_eq!(fs.files_in(Path::new("/data/recents")).len(), MAX_RECENTS);
    }

    #[test]
    fn reload_returns_same_ids() {
        let fs = Arc::new(MockFs::new());
        let store = open(&fs);
        for id in 1..=4 {
            store.add(&shot(id), None).unwrap();
        }
        let before = store.list();
        drop(store);

        let reopened = open(&fs);
        assert_eq!(reopened.list(), before);
        assert_eq!(ids(&reopened), [4, 3, 2]);
    }

    #[test]
    fn newest_first() {
        let fs = Arc::new(MockFs::new());
        let store = open(&fs);
        for id in 1..=3 {
            store.add(&shot(id), None).unwrap();
        }
        let list = store.list();
        assert_eq!(ids(&store), [3, 2, 1]);
        assert!(
            list.windows(2)
                .all(|w| w[0].created_unix_ms > w[1].created_unix_ms)
        );
        assert_eq!(
            list[0],
            RecentEntry {
                id: ShotId(3),
                created_unix_ms: NOW_MS + 3,
                width: 4,
                height: 2,
                scale: 2.0,
                saved: None,
            }
        );
    }

    #[test]
    fn files_mode_0600() {
        let fs = Arc::new(MockFs::new());
        let store = open(&fs);
        store.add(&shot(1), None).unwrap();
        assert_eq!(fs.is_private(&png_path(1)), Some(true));
        assert_eq!(fs.is_private(Path::new("/data/recents")), Some(true));
        assert!(
            fs.calls()
                .iter()
                .all(|(op, p)| *op != FsOp::WriteNew || p == &png_path(1))
        );
    }

    #[test]
    fn read_png_only_for_indexed_ids() {
        let fs = Arc::new(MockFs::new());
        let store = open(&fs);
        store.add(&shot(1), None).unwrap();
        fs.add_file(&png_path(7), b"stray");
        assert_eq!(store.read_png(ShotId(1)), Ok(vec![1; 5]));
        assert_eq!(
            store.read_png(ShotId(7)),
            Err(RecentsError::Unknown { id: 7 })
        );
    }

    #[test]
    fn reconcile_drops_entries_whose_file_is_missing() {
        let fs = Arc::new(MockFs::new());
        let store = open(&fs);
        store.add(&shot(1), None).unwrap();
        store.add(&shot(2), None).unwrap();
        fs.remove_file(&png_path(1)).unwrap();
        let stats_before = fs.count(FsOp::Exists);

        store.reconcile(&LoadReport::default()).unwrap();

        assert_eq!(ids(&store), [2]);
        assert!(fs.count(FsOp::Exists) - stats_before <= MAX_RECENTS);
        assert_eq!(ids(&open(&fs)), [2]);
    }

    #[test]
    fn state_failure_removes_new_file() {
        let fs = Arc::new(MockFs::new());
        let store = open(&fs);
        fs.fail(
            FsOp::WriteAtomic,
            Path::new("/data/state.json"),
            FsError::NoSpace,
        );
        assert_eq!(
            store.add(&shot(1), None),
            Err(RecentsError::State(SettingsError::Io(FsError::NoSpace)))
        );
        assert_eq!(fs.file(&png_path(1)), None);
        assert!(store.list().is_empty());
    }

    #[test]
    fn re_adding_indexed_id_with_missing_file_keeps_one_entry() {
        let fs = Arc::new(MockFs::new());
        let store = open(&fs);
        store.add(&shot(1), None).unwrap();
        fs.remove_file(&png_path(1)).unwrap();
        assert_eq!(store.add(&shot(1), None), Ok(None));
        assert_eq!(ids(&store), [1]);
    }

    #[test]
    fn orphan_file_left_by_state_reset_is_replaced() {
        let fs = Arc::new(MockFs::new());
        fs.add_file(&png_path(1), b"stale");
        let store = open(&fs);
        assert_eq!(store.add(&shot(1), None), Ok(None));
        assert_eq!(ids(&store), [1]);
        assert_ne!(fs.file(&png_path(1)).as_deref(), Some(&b"stale"[..]));
    }

    #[test]
    fn memory_only_mode_touches_no_recent_file() {
        let fs = Arc::new(MockFs::new());
        fs.add_file(&png_path(1), b"stored before the failure");
        fs.fail(
            FsOp::WriteAtomic,
            Path::new("/data/state.json"),
            FsError::NoSpace,
        );
        let store = open(&fs);
        assert_eq!(
            store.add(&shot(1), None),
            Err(RecentsError::State(SettingsError::Io(FsError::NoSpace)))
        );
        assert_eq!(
            fs.file(&png_path(1)).as_deref(),
            Some(&b"stored before the failure"[..])
        );
        assert_eq!(fs.count(FsOp::RemoveFile), 0);
        assert_eq!(fs.count(FsOp::WriteNew), 0);
    }

    #[test]
    fn reconcile_in_memory_only_mode_does_nothing() {
        let fs = Arc::new(MockFs::new());
        store_captures(&fs, [1, 2]);
        fs.fail(FsOp::WriteAtomic, &state_path(), FsError::NoSpace);
        let (store, reconciled) = start(&fs);
        assert_eq!(reconciled, Ok(()));
        assert!(store.list().is_empty());
        assert_eq!(fs.count(FsOp::ListFiles), 0);
        assert_eq!(fs.count(FsOp::WriteAtomic), 1);
    }

    #[test]
    fn add_and_set_saved_store_the_saved_file() {
        let fs = Arc::new(MockFs::new());
        let store = open(&fs);
        store.add(&shot(1), Some(saved("/s/1.png"))).unwrap();
        store.add(&shot(2), None).unwrap();
        assert_eq!(store.list()[1].saved, Some(saved("/s/1.png")));

        store.set_saved(ShotId(2), saved("/s/2.png")).unwrap();
        let before = fs.count(FsOp::WriteAtomic);
        assert_eq!(store.set_saved(ShotId(9), saved("/s/9.png")), Ok(()));
        assert_eq!(fs.count(FsOp::WriteAtomic), before);

        let files: Vec<_> = open(&fs).list().into_iter().map(|e| e.saved).collect();
        assert_eq!(files, [Some(saved("/s/2.png")), Some(saved("/s/1.png"))]);
    }

    #[test]
    fn reconcile_removes_orphans() {
        let fs = Arc::new(MockFs::new());
        open(&fs).add(&shot(5), None).unwrap();
        store_captures(&fs, [3, 9]);
        fs.add_file(&Path::new(DIR).join("notes.txt"), b"x");
        let (store, reconciled) = start(&fs);
        assert_eq!(reconciled, Ok(()));
        assert_eq!(ids(&store), [5]);
        assert_eq!(file_ids(&fs), ["5.png", "notes.txt"]);
        assert_eq!(fs.count(FsOp::ListFiles), 1);
    }

    #[test]
    fn reset_state_keeps_recent_images() {
        let dropped_entry = r#"{"version":2,"nextShotId":8,"recents":[
            {"id":"7","createdUnixMs":1,"width":3,"height":2},
            {"id":6,"createdUnixMs":1800000000006,"width":3,"height":2,"scale":2.0,"saved":null}]}"#;
        for (state, kept) in [
            (Some("{"), rebuilt(6)),
            (None, rebuilt(6)),
            (
                Some(dropped_entry),
                RecentEntry {
                    scale: 2.0,
                    ..rebuilt(6)
                },
            ),
        ] {
            let fs = Arc::new(MockFs::new());
            if let Some(state) = state {
                fs.add_file(&state_path(), state.as_bytes());
            }
            store_captures(&fs, [4, 5, 6, 7, 10]);
            let (store, reconciled) = start(&fs);
            assert_eq!(reconciled, Ok(()), "{state:?}");
            assert_eq!(store.list(), [rebuilt(10), rebuilt(7), kept], "{state:?}");
            assert_eq!(store.state.snapshot().next_shot_id, 11, "{state:?}");
            assert_eq!(
                file_ids(&fs),
                ["10.png", "4.png", "5.png", "6.png", "7.png"]
            );
            assert_eq!(ids(&open(&fs)), [10, 7, 6], "{state:?}");
        }
    }

    #[test]
    fn rebuild_skips_files_that_are_not_captures() {
        let fs = Arc::new(MockFs::new());
        store_captures(&fs, [1, 3]);
        fs.add_file(&png_path(9), b"not a png");
        let png = fs.file(&png_path(1)).unwrap();
        for name in ["007.png", "x.png", "8.jpg"] {
            fs.add_file(&Path::new(DIR).join(name), &png);
        }
        let (store, reconciled) = start(&fs);
        assert_eq!(reconciled, Ok(()));
        assert_eq!(store.list(), [rebuilt(3), rebuilt(1)]);
        assert_eq!(store.state.snapshot().next_shot_id, 10);
        assert_eq!(fs.files_in(Path::new(DIR)).len(), 6);
    }

    #[test]
    fn an_empty_index_without_files_is_not_written() {
        let fs = Arc::new(MockFs::new());
        let (_, reconciled) = start(&fs);
        assert_eq!(reconciled, Ok(()));
        assert_eq!(fs.count(FsOp::WriteAtomic), 1);
    }

    #[test]
    fn failed_rebuild_keeps_images_on_next_start() {
        for (op, path, error) in [
            (
                FsOp::ListFiles,
                PathBuf::from(DIR),
                FsError::PermissionDenied,
            ),
            (FsOp::Read, png_path(2), FsError::PermissionDenied),
            (FsOp::Stamp, png_path(2), FsError::PermissionDenied),
        ] {
            let fs = Arc::new(MockFs::new());
            store_captures(&fs, [1, 2]);
            fs.fail(op, &path, error);
            let (store, reconciled) = start(&fs);
            assert_eq!(reconciled, Err(RecentsError::Io(error)), "{op:?}");
            assert!(store.list().is_empty());

            let capture = shot(1);
            assert_eq!(
                store.add(&capture, None),
                Err(RecentsError::Io(error)),
                "{op:?}"
            );
            assert_eq!(file_ids(&fs), ["1.png", "2.png"], "{op:?}");

            fs.clear_faults();
            let (next, reconciled) = start(&fs);
            assert_eq!(reconciled, Ok(()), "{op:?}");
            assert_eq!(next.list(), [rebuilt(2), rebuilt(1)], "{op:?}");
        }
    }

    #[test]
    fn add_retries_a_failed_rebuild() {
        let fs = Arc::new(MockFs::new());
        store_captures(&fs, [1, 2]);
        fs.fail(FsOp::ListFiles, Path::new(DIR), FsError::PermissionDenied);
        let (store, _) = start(&fs);
        fs.clear_faults();
        store.add(&shot(3), None).unwrap();
        assert_eq!(ids(&store), [3, 2, 1]);
        store.add(&shot(4), None).unwrap();
        assert_eq!(fs.count(FsOp::ListFiles), 2);
    }

    #[test]
    fn an_unknown_file_state_removes_no_orphan() {
        let fs = Arc::new(MockFs::new());
        open(&fs).add(&shot(5), None).unwrap();
        store_captures(&fs, [3]);
        fs.fail(FsOp::Exists, &png_path(5), FsError::PermissionDenied);
        let (store, reconciled) = start(&fs);
        assert_eq!(reconciled, Err(RecentsError::Io(FsError::PermissionDenied)));
        assert_eq!(ids(&store), [5]);
        assert_eq!(file_ids(&fs), ["3.png", "5.png"]);
    }

    #[test]
    fn an_index_whose_files_are_all_gone_is_rebuilt() {
        let fs = Arc::new(MockFs::new());
        open(&fs).add(&shot(5), None).unwrap();
        fs.remove_file(&png_path(5)).unwrap();
        store_captures(&fs, [3]);
        let (store, reconciled) = start(&fs);
        assert_eq!(reconciled, Ok(()));
        assert_eq!(store.list(), [rebuilt(3)]);
    }

    #[test]
    fn duplicate_add_is_rejected() {
        let fs = Arc::new(MockFs::new());
        let store = open(&fs);
        store.add(&shot(1), None).unwrap();
        assert_eq!(
            store.add(&shot(1), None),
            Err(RecentsError::Io(FsError::AlreadyExists))
        );
        assert_eq!(ids(&store), [1]);
    }
}
