use std::cmp::Reverse;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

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
    highest_found_id: AtomicU64,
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
            highest_found_id: AtomicU64::new(0),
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
        let was_found_at_start = shot.id.0 <= self.highest_found_id.load(Ordering::SeqCst);
        if !was_found_at_start && !self.list().iter().any(|e| e.id == shot.id) {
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
        self.rebuild_pending.store(true, Ordering::SeqCst);
        let files = self.rebuild()?;
        if !was_reset {
            self.remove_superseded(&files);
        }
        Ok(())
    }

    fn entries_with_a_file(&self) -> Vec<RecentEntry> {
        let mut present = self.list();
        present.truncate(MAX_RECENTS);
        present.retain(|entry| {
            self.fs
                .exists(&self.file_path(entry.id))
                .unwrap_or_else(|error| {
                    log_skipped(entry.id, &error);
                    true
                })
        });
        present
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

    fn remove_superseded(&self, files: &[PathBuf]) {
        let recents = self.list();
        if recents.len() < MAX_RECENTS {
            return;
        }
        for file in files {
            let superseded = match capture_id(file) {
                Some(id) => {
                    recents.iter().all(|e| e.id != id) && recency_slot(&recents, id) >= MAX_RECENTS
                }
                None => file.extension().is_some_and(|ext| ext == "png"),
            };
            if superseded && let Err(error) = self.fs.remove_file(file) {
                tracing::warn!(code = "recents_orphan_remove_failed", error = %error);
            }
        }
    }

    fn rebuild(&self) -> Result<Vec<PathBuf>, RecentsError> {
        let files = self.fs.list_files(&self.dir, MAX_LISTED_FILES)?;
        let mut ids: Vec<ShotId> = files.iter().filter_map(|file| capture_id(file)).collect();
        ids.sort_unstable_by_key(|id| Reverse(id.0));
        let highest_id = ids.first().map_or(0, |id| id.0);
        self.highest_found_id.store(highest_id, Ordering::SeqCst);

        let mut recents = self.entries_with_a_file();
        for id in ids {
            let slot = recency_slot(&recents, id);
            if slot < MAX_RECENTS
                && recents.iter().all(|e| e.id != id)
                && let Some(entry) = self.entry_from_file(id)
            {
                recents.insert(slot, entry);
                recents.truncate(MAX_RECENTS);
            }
        }
        self.store_index(recents, highest_id)?;
        self.rebuild_pending.store(false, Ordering::SeqCst);
        Ok(files)
    }

    fn entry_from_file(&self, id: ShotId) -> Option<RecentEntry> {
        let path = self.file_path(id);
        let readable = self
            .fs
            .read(&path, MAX_RECENT_PNG_BYTES)
            .and_then(|png| Ok((png, self.fs.stamp(&path)?)));
        let (png, stamp) = match readable {
            Ok(readable) => readable,
            Err(error) => {
                log_skipped(id, &error);
                return None;
            }
        };
        match png_size(&png) {
            Ok((width, height)) => Some(RecentEntry {
                id,
                created_unix_ms: stamp.modified_unix_ms,
                width,
                height,
                scale: UNSCALED,
                saved: None,
            }),
            Err(error) => {
                log_skipped(id, &error);
                None
            }
        }
    }
}

fn log_skipped(id: ShotId, error: &dyn std::fmt::Display) {
    tracing::warn!(code = "recents_image_skipped", id = id.0, error = %error);
}

fn recency_slot(recents: &[RecentEntry], id: ShotId) -> usize {
    recents
        .iter()
        .rposition(|entry| entry.id.0 > id.0)
        .map_or(0, |newer| newer + 1)
}

fn index_was_reset(report: &LoadReport) -> bool {
    report.recovered_corrupt
        || report.created_default
        || report
            .warnings
            .iter()
            .any(|warning| warning.path.starts_with("recents"))
}

fn capture_id(file: &Path) -> Option<ShotId> {
    let name = file.file_name()?.to_str()?;
    let id = ShotId(name.strip_suffix(".png")?.parse().ok()?);
    (name == recent_file_name(id)).then_some(id)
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

    fn add_captures(fs: &Arc<MockFs>, ids: impl IntoIterator<Item = u64>) {
        let store = open(fs);
        for id in ids {
            store.add(&shot(id), None).unwrap();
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
        let root = if cfg!(windows) { "C:" } else { "" };
        SavedFile {
            path: PathBuf::from(format!("{root}{path}")),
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
        add_captures(&fs, [5, 6, 7]);
        store_captures(&fs, [3, 4]);
        for name in ["notes.txt", "x.png"] {
            fs.add_file(&Path::new(DIR).join(name), b"x");
        }
        let (store, reconciled) = start(&fs);
        assert_eq!(reconciled, Ok(()));
        assert_eq!(ids(&store), [7, 6, 5]);
        assert_eq!(file_ids(&fs), ["5.png", "6.png", "7.png", "notes.txt"]);
        assert_eq!(fs.count(FsOp::ListFiles), 1);
        assert_eq!(fs.count(FsOp::Read), 2);
    }

    #[test]
    fn nothing_is_removed_while_the_index_has_room() {
        let fs = Arc::new(MockFs::new());
        add_captures(&fs, [5, 6]);
        fs.add_file(&Path::new(DIR).join("x.png"), b"x");
        let (store, reconciled) = start(&fs);
        assert_eq!(reconciled, Ok(()));
        assert_eq!(ids(&store), [6, 5]);
        assert_eq!(file_ids(&fs), ["5.png", "6.png", "x.png"]);
    }

    #[test]
    fn an_orphan_that_cannot_be_removed_does_not_stop_the_others() {
        let fs = Arc::new(MockFs::new());
        add_captures(&fs, [5, 6, 7]);
        store_captures(&fs, [2, 3, 4]);
        fs.fail(FsOp::RemoveFile, &png_path(3), FsError::PermissionDenied);
        let (_, reconciled) = start(&fs);
        assert_eq!(reconciled, Ok(()));
        assert_eq!(file_ids(&fs), ["3.png", "5.png", "6.png", "7.png"]);
    }

    #[test]
    fn an_image_the_index_does_not_know_is_adopted_again() {
        let fs = Arc::new(MockFs::new());
        add_captures(&fs, [5]);
        store_captures(&fs, [3, 9]);
        let (store, reconciled) = start(&fs);
        assert_eq!(reconciled, Ok(()));
        assert_eq!(ids(&store), [9, 5, 3]);
        assert_eq!(store.state.snapshot().next_shot_id, 10);
        assert_eq!(file_ids(&fs), ["3.png", "5.png", "9.png"]);

        store_captures(&fs, [12]);
        let (full, reconciled) = start(&fs);
        assert_eq!(reconciled, Ok(()));
        assert_eq!(ids(&full), [12, 9, 5]);
        assert_eq!(file_ids(&fs), ["12.png", "5.png", "9.png"]);
    }

    #[test]
    fn a_lost_entry_survives_a_failed_rebuild_a_later_write_and_a_restart() {
        let fs = Arc::new(MockFs::new());
        let partly_broken = r#"{"version":2,"nextShotId":31,"recents":[
            {"id":"30","createdUnixMs":1,"width":3,"height":2},
            {"id":29,"createdUnixMs":1800000000029,"width":3,"height":2},
            {"id":28,"createdUnixMs":1800000000028,"width":3,"height":2}]}"#;
        fs.add_file(&state_path(), partly_broken.as_bytes());
        store_captures(&fs, [28, 29, 30]);
        fs.fail(FsOp::ListFiles, Path::new(DIR), FsError::PermissionDenied);
        let (store, reconciled) = start(&fs);
        assert!(reconciled.is_err());
        assert_eq!(ids(&store), [29, 28]);
        store.state.update(|s| s.save_counter = 9).unwrap();

        fs.clear_faults();
        let (restarted, report) = load(&fs);
        assert_eq!(report, LoadReport::default());
        assert_eq!(restarted.reconcile(&report), Ok(()));
        assert_eq!(restarted.list(), [rebuilt(30), rebuilt(29), rebuilt(28)]);
        assert_eq!(file_ids(&fs), ["28.png", "29.png", "30.png"]);
    }

    #[test]
    fn an_unreadable_image_does_not_block_new_captures() {
        for op in [FsOp::Read, FsOp::Stamp] {
            let fs = Arc::new(MockFs::new());
            fs.add_file(&state_path(), b"{");
            store_captures(&fs, [28, 29, 30]);
            fs.fail(op, &png_path(30), FsError::PermissionDenied);
            let ((store, reconciled), trace) =
                crate::spans::trace_capture::capture_trace(|| start(&fs));
            assert_eq!(reconciled, Ok(()), "{op:?}");
            assert!(trace.contains("recents_image_skipped"), "{trace}");
            assert!(!trace.contains(".png"), "{trace}");
            assert_eq!(ids(&store), [29, 28], "{op:?}");
            assert_eq!(store.state.snapshot().next_shot_id, 31, "{op:?}");

            assert_eq!(store.add(&shot(31), None), Ok(None), "{op:?}");
            assert_eq!(ids(&store), [31, 29, 28], "{op:?}");
            let kept = ["28.png", "29.png", "30.png", "31.png"];
            assert_eq!(file_ids(&fs), kept, "{op:?}");
            assert_eq!(start(&fs).1, Ok(()), "{op:?}");
            assert_eq!(file_ids(&fs), kept, "{op:?}");

            fs.clear_faults();
            let (readable, _) = start(&fs);
            assert_eq!(ids(&readable), [31, 30, 29], "{op:?}");
        }
    }

    #[test]
    fn an_unreadable_image_is_removed_after_three_newer_captures() {
        let fs = Arc::new(MockFs::new());
        store_captures(&fs, [30]);
        fs.fail(FsOp::Read, &png_path(30), FsError::PermissionDenied);
        let (store, _) = start(&fs);
        for id in 31..=33 {
            store.add(&shot(id), None).unwrap();
        }
        assert_eq!(file_ids(&fs).len(), 4);
        assert_eq!(start(&fs).1, Ok(()));
        assert_eq!(file_ids(&fs), ["31.png", "32.png", "33.png"]);
    }

    #[test]
    fn a_new_capture_never_replaces_an_image_found_at_start() {
        let fs = Arc::new(MockFs::new());
        store_captures(&fs, [1, 2]);
        let stored = fs.file(&png_path(1));
        fs.fail(FsOp::ListFiles, Path::new(DIR), FsError::PermissionDenied);
        let (store, _) = start(&fs);
        fs.clear_faults();
        fs.fail(FsOp::Read, &png_path(1), FsError::PermissionDenied);
        assert_eq!(
            store.add(&shot(1), None),
            Err(RecentsError::Io(FsError::AlreadyExists))
        );
        assert_eq!(fs.file(&png_path(1)), stored);
        assert_eq!(store.add(&shot(3), None), Ok(None));
        assert_eq!(ids(&store), [3, 2]);
    }

    #[test]
    fn a_newer_capture_with_a_low_id_keeps_its_place() {
        let fs = Arc::new(MockFs::new());
        store_captures(&fs, [28, 29, 30]);
        fs.fail(FsOp::ListFiles, Path::new(DIR), FsError::PermissionDenied);
        let (store, _) = start(&fs);
        fs.clear_faults();
        assert_eq!(store.add(&shot(1), None), Ok(Some(ShotId(28))));
        store_captures(&fs, [28]);
        let (restarted, reconciled) = start(&fs);
        assert_eq!(reconciled, Ok(()));
        assert_eq!(ids(&restarted), [1, 30, 29]);
        assert_eq!(file_ids(&fs), ["1.png", "29.png", "30.png"]);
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
        let error = FsError::PermissionDenied;
        for (op, path, expected) in [
            (FsOp::ListFiles, PathBuf::from(DIR), RecentsError::Io(error)),
            (
                FsOp::WriteAtomic,
                state_path(),
                RecentsError::State(SettingsError::Io(error)),
            ),
        ] {
            let fs = Arc::new(MockFs::new());
            store_captures(&fs, [1, 2]);
            let (store, report) = load(&fs);
            fs.fail(op, &path, error);
            assert_eq!(store.reconcile(&report), Err(expected), "{op:?}");
            assert!(store.list().is_empty());

            let capture = shot(1);
            assert_eq!(store.add(&capture, None), Err(expected), "{op:?}");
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
    fn an_entry_whose_file_cannot_be_checked_is_kept() {
        let fs = Arc::new(MockFs::new());
        add_captures(&fs, [5]);
        store_captures(&fs, [3]);
        fs.fail(FsOp::Exists, &png_path(5), FsError::PermissionDenied);
        let (store, reconciled) = start(&fs);
        assert_eq!(reconciled, Ok(()));
        assert_eq!(ids(&store), [5, 3]);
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
