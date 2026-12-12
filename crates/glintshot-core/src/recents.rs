use std::path::PathBuf;
use std::sync::Arc;

use crate::app_state::{AppStateStore, RecentEntry};
use crate::fs_port::{FsError, FsPort};
use crate::settings::SettingsError;
use crate::shots::{Shot, ShotId};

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
}

impl RecentsStore {
    pub fn new(
        dir: PathBuf,
        fs: Arc<dyn FsPort>,
        state: Arc<AppStateStore>,
    ) -> Result<Self, RecentsError> {
        fs.ensure_dir(&dir, true)?;
        Ok(Self { dir, fs, state })
    }

    fn file_path(&self, id: ShotId) -> PathBuf {
        self.dir.join(format!("{}.png", id.0))
    }

    fn remove_quietly_missing(&self, id: ShotId) -> Result<(), FsError> {
        match self.fs.remove_file(&self.file_path(id)) {
            Ok(()) | Err(FsError::NotFound) => Ok(()),
            Err(error) => Err(error),
        }
    }

    pub fn add(&self, shot: &Shot) -> Result<Option<ShotId>, RecentsError> {
        self.state.ensure_persistent()?;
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
            saved: None,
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

    pub fn reconcile(&self) -> Result<(), RecentsError> {
        let mut missing = Vec::new();
        for entry in self.list().iter().take(MAX_RECENTS) {
            if !self.fs.exists(&self.file_path(entry.id))? {
                missing.push(entry.id);
            }
        }
        if !missing.is_empty() {
            self.state
                .update(|s| s.recents.retain(|e| !missing.contains(&e.id)))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::clock::{LocalDateTime, MockClock};
    use crate::fs_port::mock::{FsOp, MockFs};
    use crate::geometry::MonitorId;
    use crate::shots::{ShotInit, ShotSource};

    const NOW_MS: u64 = 1_800_000_000_000;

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

    fn open(fs: &Arc<MockFs>) -> RecentsStore {
        let (state, _) =
            AppStateStore::load(PathBuf::from("/data/state.json"), fs.clone(), clock()).unwrap();
        RecentsStore::new(PathBuf::from("/data/recents"), fs.clone(), Arc::new(state)).unwrap()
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
            assert_eq!(store.add(&shot(id)), Ok(None));
        }
        assert_eq!(store.add(&shot(4)), Ok(Some(ShotId(1))));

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
            store.add(&shot(id)).unwrap();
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
            store.add(&shot(id)).unwrap();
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
        store.add(&shot(1)).unwrap();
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
        store.add(&shot(1)).unwrap();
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
        store.add(&shot(1)).unwrap();
        store.add(&shot(2)).unwrap();
        fs.remove_file(&png_path(1)).unwrap();
        let stats_before = fs.count(FsOp::Exists);

        store.reconcile().unwrap();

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
            store.add(&shot(1)),
            Err(RecentsError::State(SettingsError::Io(FsError::NoSpace)))
        );
        assert_eq!(fs.file(&png_path(1)), None);
        assert!(store.list().is_empty());
    }

    #[test]
    fn re_adding_indexed_id_with_missing_file_keeps_one_entry() {
        let fs = Arc::new(MockFs::new());
        let store = open(&fs);
        store.add(&shot(1)).unwrap();
        fs.remove_file(&png_path(1)).unwrap();
        assert_eq!(store.add(&shot(1)), Ok(None));
        assert_eq!(ids(&store), [1]);
    }

    #[test]
    fn orphan_file_left_by_state_reset_is_replaced() {
        let fs = Arc::new(MockFs::new());
        fs.add_file(&png_path(1), b"stale");
        let store = open(&fs);
        assert_eq!(store.add(&shot(1)), Ok(None));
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
            store.add(&shot(1)),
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
    fn duplicate_add_is_rejected() {
        let fs = Arc::new(MockFs::new());
        let store = open(&fs);
        store.add(&shot(1)).unwrap();
        assert_eq!(
            store.add(&shot(1)),
            Err(RecentsError::Io(FsError::AlreadyExists))
        );
        assert_eq!(ids(&store), [1]);
    }
}
