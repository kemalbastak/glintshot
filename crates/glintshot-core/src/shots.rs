use std::borrow::Cow;
use std::collections::VecDeque;
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use crate::app_state::SavedFile;
use crate::geometry::{LogicalRect, LogicalSize, MonitorId, PhysSize};
use crate::history::ItemId;
use crate::image_ops::{ImageOpsError, decode_png, thumbnail};
use crate::system::AppIdentity;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ShotId(pub u64);

pub const UNSCALED: f64 = 1.0;
pub const THUMB_MAX: PhysSize = PhysSize {
    width: 760,
    height: 340,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct EditorId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShotSource {
    Area,
    Window,
    Full,
    Recapture,
    EditorExport {
        editor: EditorId,
        revision: u64,
        then_close: bool,
    },
    Recent,
    History(ItemId),
}

pub struct ShotInit {
    pub id: ShotId,
    pub width: u32,
    pub height: u32,
    pub monitor: Option<MonitorId>,
    pub created_unix_ms: u64,
    pub source_app: Option<AppIdentity>,
    pub source: ShotSource,
    pub scale: f64,
    pub place: Option<LogicalRect>,
    pub rgba: Vec<u8>,
    pub png: Vec<u8>,
}

pub struct Shot {
    pub id: ShotId,
    pub width: u32,
    pub height: u32,
    pub monitor: Option<MonitorId>,
    pub created_unix_ms: u64,
    pub source_app: Option<AppIdentity>,
    pub source: ShotSource,
    pub scale: f64,
    pub place: Option<LogicalRect>,
    rgba: Option<Vec<u8>>,
    png: Arc<Vec<u8>>,
    thumb: Arc<OnceLock<Vec<u8>>>,
}

impl Shot {
    pub fn new(init: ShotInit) -> Self {
        Self {
            id: init.id,
            width: init.width,
            height: init.height,
            monitor: init.monitor,
            created_unix_ms: init.created_unix_ms,
            source_app: init.source_app,
            source: init.source,
            scale: init.scale,
            place: init.place,
            rgba: Some(init.rgba),
            png: Arc::new(init.png),
            thumb: Arc::new(OnceLock::new()),
        }
    }

    pub fn thumbnail_png<E>(&self, make: impl FnOnce() -> Result<Vec<u8>, E>) -> Result<&[u8], E> {
        if let Some(thumb) = self.thumb.get() {
            return Ok(thumb);
        }
        let made = make()?;
        Ok(self.thumb.get_or_init(|| made))
    }

    pub fn card_thumbnail(&self) -> Result<&[u8], ImageOpsError> {
        self.thumbnail_png(|| {
            let rgba = self.pixels()?;
            thumbnail(&rgba, self.width, self.height, THUMB_MAX).map(|(bytes, _)| bytes)
        })
    }

    pub fn pixels(&self) -> Result<Cow<'_, [u8]>, ImageOpsError> {
        match &self.rgba {
            Some(rgba) => Ok(Cow::Borrowed(rgba)),
            None => decode_png(self.png.as_slice()).map(|(rgba, _, _)| Cow::Owned(rgba)),
        }
    }

    pub fn logical_size(&self) -> LogicalSize {
        LogicalSize {
            width: f64::from(self.width) / self.scale,
            height: f64::from(self.height) / self.scale,
        }
    }

    pub fn png(&self) -> &[u8] {
        &self.png
    }

    fn without_rgba(&self) -> Self {
        Self {
            id: self.id,
            width: self.width,
            height: self.height,
            monitor: self.monitor,
            created_unix_ms: self.created_unix_ms,
            source_app: self.source_app.clone(),
            source: self.source,
            scale: self.scale,
            place: self.place,
            rgba: None,
            png: Arc::clone(&self.png),
            thumb: Arc::clone(&self.thumb),
        }
    }
}

impl fmt::Debug for Shot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Shot")
            .field("id", &self.id)
            .field("width", &self.width)
            .field("height", &self.height)
            .field("monitor", &self.monitor)
            .field("created_unix_ms", &self.created_unix_ms)
            .field("source_app", &self.source_app)
            .field("source", &self.source)
            .field("scale", &self.scale)
            .field("place", &self.place)
            .field("rgba_len", &self.rgba.as_ref().map_or(0, Vec::len))
            .field("png_len", &self.png.len())
            .finish()
    }
}

pub const MAX_SHOTS: usize = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShotHolder {
    Pipeline = 1,
    Card = 2,
    Toast = 4,
    Editor = 8,
    Pin = 16,
    EditorLoading = 32,
}

impl ShotHolder {
    const WINDOWS: u8 = Self::Editor as u8 | Self::Pin as u8;

    fn bit(self) -> u8 {
        self as u8
    }
}

#[derive(Debug)]
struct Entry {
    shot: Arc<Shot>,
    holds: u8,
    saved: Option<SavedFile>,
}

impl Entry {
    fn is_held_by(&self, holder: ShotHolder) -> bool {
        self.holds & holder.bit() != 0
    }

    fn counts_toward_cap(&self) -> bool {
        self.holds & ShotHolder::WINDOWS == 0
    }

    fn compact(&mut self) -> bool {
        let only_windows = self.holds & !ShotHolder::WINDOWS == 0;
        let compacts = only_windows && self.shot.rgba.is_some();
        if compacts {
            self.shot = Arc::new(self.shot.without_rgba());
        }
        compacts
    }
}

fn evict_at_cap(entries: &mut VecDeque<Entry>) -> Option<ShotId> {
    let counted = entries.iter().filter(|e| e.counts_toward_cap()).count();
    if counted < MAX_SHOTS {
        return None;
    }
    let is_idle = |e: &Entry| e.counts_toward_cap() && !e.is_held_by(ShotHolder::Pipeline);
    let victim = entries
        .iter()
        .position(|e| is_idle(e) && !e.is_held_by(ShotHolder::Toast))
        .or_else(|| entries.iter().position(is_idle))?;
    entries.remove(victim).map(|entry| entry.shot.id)
}

#[derive(Debug, Default)]
pub struct ShotStore {
    entries: Mutex<VecDeque<Entry>>,
}

impl ShotStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&self, shot: Shot, holder: ShotHolder) -> (Arc<Shot>, Option<ShotId>) {
        let shot = Arc::new(shot);
        let mut entries = self.lock();
        let (earlier_holds, saved) = entries
            .iter()
            .position(|entry| entry.shot.id == shot.id)
            .and_then(|index| entries.remove(index))
            .map_or((0, None), |entry| (entry.holds, entry.saved));
        let entry = Entry {
            shot: Arc::clone(&shot),
            holds: earlier_holds | holder.bit(),
            saved,
        };
        let is_editor_export = matches!(shot.source, ShotSource::EditorExport { .. });
        let evicted = if entry.counts_toward_cap() && !is_editor_export {
            evict_at_cap(&mut entries)
        } else {
            None
        };
        entries.push_back(entry);
        (shot, evicted)
    }

    pub fn get(&self, id: ShotId) -> Option<Arc<Shot>> {
        self.lock()
            .iter()
            .find(|entry| entry.shot.id == id)
            .map(|entry| Arc::clone(&entry.shot))
    }

    pub fn from_item(&self, id: ItemId) -> Option<Arc<Shot>> {
        self.lock()
            .iter()
            .find(|entry| entry.shot.source == ShotSource::History(id))
            .map(|entry| Arc::clone(&entry.shot))
    }

    pub fn saved(&self, id: ShotId) -> Option<SavedFile> {
        self.lock()
            .iter()
            .find(|entry| entry.shot.id == id)
            .and_then(|entry| entry.saved.clone())
    }

    pub fn set_saved(&self, id: ShotId, file: SavedFile) {
        if let Some(entry) = self.lock().iter_mut().find(|entry| entry.shot.id == id) {
            entry.saved = Some(file);
        }
    }

    pub fn hold(&self, id: ShotId, holder: ShotHolder) -> bool {
        match self.lock().iter_mut().find(|entry| entry.shot.id == id) {
            Some(entry) => {
                entry.holds |= holder.bit();
                true
            }
            None => false,
        }
    }

    pub fn claim(&self, id: ShotId, holder: ShotHolder) -> bool {
        match self.lock().iter_mut().find(|entry| entry.shot.id == id) {
            Some(entry) if !entry.is_held_by(holder) => {
                entry.holds |= holder.bit();
                true
            }
            _ => false,
        }
    }

    pub fn is_held_by(&self, id: ShotId, holder: ShotHolder) -> bool {
        self.lock()
            .iter()
            .any(|entry| entry.shot.id == id && entry.is_held_by(holder))
    }

    pub fn release(&self, id: ShotId, holder: ShotHolder) -> bool {
        let mut entries = self.lock();
        let Some(index) = entries.iter().position(|entry| entry.shot.id == id) else {
            return false;
        };
        let Some(entry) = entries.get_mut(index) else {
            return false;
        };
        entry.holds &= !holder.bit();
        if entry.holds != 0 {
            entry.compact();
            return false;
        }
        entries.remove(index).is_some()
    }

    pub fn compact(&self, id: ShotId) -> bool {
        self.lock()
            .iter_mut()
            .find(|entry| entry.shot.id == id)
            .is_some_and(Entry::compact)
    }

    pub fn len(&self) -> usize {
        self.lock().len()
    }

    pub fn is_empty(&self) -> bool {
        self.lock().is_empty()
    }

    fn lock(&self) -> MutexGuard<'_, VecDeque<Entry>> {
        self.entries.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;

    use super::*;
    use crate::fs_port::FileStamp;
    use crate::image_ops::{PngSpeed, encode_png};

    const PIXELS: [u8; 8] = [7, 8, 9, 255, 1, 2, 3, 128];

    fn init(id: u64) -> ShotInit {
        ShotInit {
            id: ShotId(id),
            width: 2,
            height: 1,
            monitor: Some(MonitorId(1)),
            created_unix_ms: 1_000 + id,
            source_app: None,
            source: ShotSource::Area,
            scale: 1.0,
            place: None,
            rgba: PIXELS.to_vec(),
            png: encode_png(&PIXELS, 2, 1, PngSpeed::Fast).unwrap(),
        }
    }

    fn shot(id: u64) -> Shot {
        Shot::new(init(id))
    }

    fn editor_export(id: u64) -> Shot {
        Shot::new(ShotInit {
            source: ShotSource::EditorExport {
                editor: EditorId(1),
                revision: 4,
                then_close: false,
            },
            ..init(id)
        })
    }

    fn store_with(entries: &[(u64, &[ShotHolder])]) -> ShotStore {
        let store = ShotStore::new();
        for (id, holders) in entries {
            store.insert(editor_export(*id), holders[0]);
            for holder in &holders[1..] {
                assert!(store.hold(ShotId(*id), *holder));
            }
        }
        store
    }

    fn rgba_len(store: &ShotStore, id: u64) -> usize {
        store
            .get(ShotId(id))
            .and_then(|shot| shot.rgba.as_ref().map(Vec::len))
            .unwrap_or_default()
    }

    fn saved_file(name: &str) -> SavedFile {
        SavedFile {
            path: PathBuf::from(name),
            stamp: FileStamp {
                len: 3,
                modified_unix_ms: 5,
            },
        }
    }

    #[test]
    fn logical_size_divides_by_the_image_scale() {
        let retina = Shot::new(ShotInit {
            scale: 2.0,
            ..init(1)
        });
        assert_eq!(
            retina.logical_size(),
            LogicalSize {
                width: 1.0,
                height: 0.5
            }
        );
    }

    #[test]
    fn a_hold_can_be_claimed_only_while_nobody_has_it() {
        let store = store_with(&[(1, &[ShotHolder::Pin])]);
        assert!(store.claim(ShotId(1), ShotHolder::Pipeline));
        assert!(store.is_held_by(ShotId(1), ShotHolder::Pipeline));
        assert!(!store.claim(ShotId(1), ShotHolder::Pipeline));
        assert!(store.is_held_by(ShotId(1), ShotHolder::Pipeline));
        store.release(ShotId(1), ShotHolder::Pipeline);
        assert!(store.claim(ShotId(1), ShotHolder::Pipeline));
        assert!(!store.claim(ShotId(2), ShotHolder::Pipeline));
        assert!(store.is_held_by(ShotId(1), ShotHolder::Pin));
    }

    #[test]
    fn holder_bits_are_distinct() {
        let holders = [
            ShotHolder::Pipeline,
            ShotHolder::Card,
            ShotHolder::Toast,
            ShotHolder::Editor,
            ShotHolder::Pin,
            ShotHolder::EditorLoading,
        ];
        assert_eq!(holders.map(ShotHolder::bit), [1, 2, 4, 8, 16, 32]);
    }

    #[test]
    fn eviction_table() {
        use ShotHolder::*;
        type Case = (
            &'static [(u64, &'static [ShotHolder])],
            Option<u64>,
            &'static str,
        );
        let cases: [Case; 10] = [
            (&[(1, &[Card])], None, "below the cap"),
            (&[(1, &[Toast]), (2, &[Card])], Some(2), "toast is spared"),
            (&[(1, &[Pipeline]), (2, &[Card])], Some(2), "running export"),
            (
                &[(1, &[Pipeline]), (2, &[Toast])],
                Some(2),
                "oldest without pipeline",
            ),
            (&[(1, &[Toast]), (2, &[Toast])], Some(1), "oldest toast"),
            (
                &[(1, &[Pipeline]), (2, &[Pipeline, Toast])],
                None,
                "only running exports",
            ),
            (&[(1, &[Editor]), (2, &[Card])], None, "editor not counted"),
            (&[(1, &[Pin]), (2, &[Card])], None, "pin not counted"),
            (
                &[(1, &[Editor, Card]), (2, &[Pin]), (3, &[Card])],
                None,
                "an editor shot with a card is not counted",
            ),
            (
                &[(1, &[Pin]), (2, &[Editor]), (3, &[Card]), (4, &[Card])],
                Some(3),
                "held shots are skipped",
            ),
        ];
        for (entries, expected, case) in cases {
            let store = store_with(entries);
            let (_, evicted) = store.insert(shot(9), Pipeline);
            assert_eq!(evicted, expected.map(ShotId), "{case}");
            let kept = entries.len() + 1 - usize::from(expected.is_some());
            assert_eq!(store.len(), kept, "{case}");
        }
    }

    #[test]
    fn editor_export_does_not_evict_the_card() {
        let store = ShotStore::new();
        store.insert(shot(1), ShotHolder::Card);
        store.insert(shot(2), ShotHolder::Pipeline);
        let (_, evicted) = store.insert(editor_export(3), ShotHolder::Pipeline);
        assert_eq!(evicted, None);
        assert_eq!(store.len(), 3);
        assert!(store.get(ShotId(1)).is_some());
    }

    #[test]
    fn reopening_a_shot_held_by_an_editor_evicts_nothing() {
        let store = store_with(&[
            (1, &[ShotHolder::Card]),
            (2, &[ShotHolder::Toast]),
            (3, &[ShotHolder::Editor]),
        ]);
        let (_, evicted) = store.insert(shot(3), ShotHolder::Card);
        assert_eq!(evicted, None);
        assert_eq!(store.len(), 3);
    }

    #[test]
    fn release_compacts_a_shot_held_only_by_editor_or_pin() {
        for holder in [ShotHolder::Editor, ShotHolder::Pin] {
            let store = ShotStore::new();
            store.insert(shot(1), ShotHolder::Pipeline);
            store.hold(ShotId(1), ShotHolder::Card);
            store.hold(ShotId(1), holder);
            assert!(!store.release(ShotId(1), ShotHolder::Pipeline));
            assert_eq!(rgba_len(&store, 1), 8, "the card still needs the pixels");
            assert!(!store.release(ShotId(1), ShotHolder::Card));
            assert_eq!(rgba_len(&store, 1), 0, "{holder:?}");
        }
    }

    #[test]
    fn compact_reports_whether_it_dropped_pixels() {
        let store = ShotStore::new();
        store.insert(shot(1), ShotHolder::Pin);
        assert!(store.compact(ShotId(1)));
        assert!(!store.compact(ShotId(1)));
        store.insert(shot(2), ShotHolder::Card);
        assert!(!store.compact(ShotId(2)));
        assert!(!store.compact(ShotId(9)));
    }

    #[test]
    fn loading_editor_is_not_compacted() {
        let store = ShotStore::new();
        store.insert(shot(1), ShotHolder::Pipeline);
        store.hold(ShotId(1), ShotHolder::Editor);
        store.hold(ShotId(1), ShotHolder::EditorLoading);
        assert!(!store.release(ShotId(1), ShotHolder::Pipeline));
        assert_eq!(rgba_len(&store, 1), 8);
        assert!(!store.compact(ShotId(1)));

        assert!(!store.release(ShotId(1), ShotHolder::EditorLoading));
        assert_eq!(rgba_len(&store, 1), 0);
        assert!(store.release(ShotId(1), ShotHolder::Editor));
        assert!(store.is_empty());
    }

    #[test]
    fn pixels_after_compaction_are_identical() {
        let store = ShotStore::new();
        let (full, _) = store.insert(
            Shot::new(ShotInit {
                source_app: Some(AppIdentity {
                    pid: 4,
                    name: "Finder".to_owned(),
                    app_id: None,
                }),
                scale: 2.0,
                ..init(1)
            }),
            ShotHolder::Pin,
        );
        full.thumbnail_png(|| Ok::<_, ()>(vec![5])).unwrap();
        assert!(store.compact(ShotId(1)));
        let compacted = store.get(ShotId(1)).unwrap();
        assert!(compacted.rgba.is_none());
        assert_eq!(compacted.pixels().unwrap(), &PIXELS[..]);
        assert_eq!(full.pixels().unwrap(), &PIXELS[..]);
        assert_eq!(compacted.png(), full.png());
        assert_eq!(compacted.source_app, full.source_app);
        assert_eq!(compacted.logical_size(), full.logical_size());
        assert_eq!(compacted.thumbnail_png(|| Err(())), Ok(&[5u8][..]));
    }

    #[test]
    fn pixels_of_a_compacted_shot_with_a_broken_png_fail() {
        let store = ShotStore::new();
        let broken = Shot::new(ShotInit {
            png: vec![9; 3],
            ..init(1)
        });
        store.insert(broken, ShotHolder::Pin);
        store.compact(ShotId(1));
        assert_eq!(
            store.get(ShotId(1)).unwrap().pixels(),
            Err(ImageOpsError::Encode { format: "png" })
        );
    }

    #[test]
    fn saved_file_is_kept_until_the_shot_is_freed() {
        let store = ShotStore::new();
        store.insert(shot(1), ShotHolder::Pipeline);
        assert_eq!(store.saved(ShotId(1)), None);
        store.set_saved(ShotId(1), saved_file("/s/a.png"));
        store.set_saved(ShotId(1), saved_file("/s/b.png"));
        store.set_saved(ShotId(9), saved_file("/s/c.png"));
        assert_eq!(store.saved(ShotId(1)), Some(saved_file("/s/b.png")));
        store.insert(shot(1), ShotHolder::Card);
        assert_eq!(store.saved(ShotId(1)), Some(saved_file("/s/b.png")));
        assert_eq!(store.saved(ShotId(9)), None);

        store.release(ShotId(1), ShotHolder::Pipeline);
        store.release(ShotId(1), ShotHolder::Card);
        assert_eq!(store.saved(ShotId(1)), None);
    }

    #[test]
    fn thumbnail_png_is_computed_once_per_shot() {
        let first = shot(1);
        let mut calls = 0;
        let mut make = || {
            calls += 1;
            Ok::<_, ()>(vec![1, 2, 3])
        };
        assert_eq!(first.thumbnail_png(&mut make), Ok(&[1u8, 2, 3][..]));
        assert_eq!(first.thumbnail_png(&mut make), Ok(&[1u8, 2, 3][..]));
        assert_eq!(calls, 1);
        let failing = shot(2);
        assert_eq!(failing.thumbnail_png(|| Err::<Vec<u8>, _>("x")), Err("x"));
        assert_eq!(
            failing.thumbnail_png(|| Ok::<_, &str>(vec![4])),
            Ok(&[4u8][..])
        );
    }

    #[test]
    fn under_cap_inserts_without_eviction() {
        let store = ShotStore::new();
        let (first, evicted) = store.insert(shot(1), ShotHolder::Pipeline);
        assert_eq!(first.id, ShotId(1));
        assert_eq!(evicted, None);
        assert_eq!(store.insert(shot(2), ShotHolder::Pipeline).1, None);
        assert_eq!(store.len(), 2);
        assert!(!store.is_empty());
        assert_eq!(store.get(ShotId(1)).map(|s| s.id), Some(ShotId(1)));
    }

    #[test]
    fn toast_held_shot_counts_toward_cap_unheld_evicted_first() {
        let store = ShotStore::new();
        store.insert(shot(1), ShotHolder::Toast);
        store.insert(shot(2), ShotHolder::Card);
        assert_eq!(store.len(), MAX_SHOTS);

        let (_, evicted) = store.insert(shot(3), ShotHolder::Pipeline);

        assert_eq!(evicted, Some(ShotId(2)));
        assert_eq!(store.len(), MAX_SHOTS);
        assert!(store.get(ShotId(1)).is_some());
        assert!(store.get(ShotId(2)).is_none());
        assert!(store.get(ShotId(3)).is_some());
    }

    #[test]
    fn all_toast_held_evicts_oldest_and_clears_action() {
        let store = ShotStore::new();
        store.insert(shot(1), ShotHolder::Toast);
        store.insert(shot(2), ShotHolder::Pipeline);
        assert!(store.hold(ShotId(2), ShotHolder::Toast));

        let (_, evicted) = store.insert(shot(3), ShotHolder::Pipeline);

        assert_eq!(evicted, Some(ShotId(1)));
        assert!(store.get(ShotId(1)).is_none());
        assert!(!store.release(ShotId(1), ShotHolder::Toast));
        assert_eq!(store.len(), MAX_SHOTS);
    }

    #[test]
    fn last_hold_frees_pixels() {
        let store = ShotStore::new();
        let (arc, _) = store.insert(shot(1), ShotHolder::Pipeline);
        let weak = Arc::downgrade(&arc);
        drop(arc);

        assert!(store.hold(ShotId(1), ShotHolder::Card));
        assert!(!store.release(ShotId(1), ShotHolder::Pipeline));
        assert!(weak.upgrade().is_some());
        assert!(!store.release(ShotId(1), ShotHolder::Pipeline));

        assert!(store.release(ShotId(1), ShotHolder::Card));
        assert!(weak.upgrade().is_none());
        assert!(store.get(ShotId(1)).is_none());
        assert!(store.is_empty());
    }

    #[test]
    fn unknown_ids_are_rejected() {
        let store = ShotStore::new();
        assert!(!store.hold(ShotId(9), ShotHolder::Card));
        assert!(!store.release(ShotId(9), ShotHolder::Card));
    }

    #[test]
    fn reinserting_an_id_replaces_it() {
        let store = ShotStore::new();
        store.insert(shot(1), ShotHolder::Pipeline);
        store.insert(shot(2), ShotHolder::Pipeline);
        let (_, evicted) = store.insert(shot(2), ShotHolder::Card);
        assert_eq!(evicted, None);
        assert_eq!(store.len(), 2);
        assert!(!store.release(ShotId(2), ShotHolder::Pipeline));
        assert!(store.release(ShotId(2), ShotHolder::Card));
    }

    #[test]
    fn reinserting_an_id_keeps_its_earlier_holds() {
        let store = ShotStore::new();
        store.insert(shot(1), ShotHolder::Toast);
        store.insert(shot(1), ShotHolder::Card);
        assert!(!store.release(ShotId(1), ShotHolder::Card));
        assert!(store.get(ShotId(1)).is_some());
        assert!(store.release(ShotId(1), ShotHolder::Toast));
    }

    #[test]
    fn debug_hides_pixels() {
        let text = format!("{:?}", shot(1));
        assert!(text.contains("rgba_len: 8"));
        assert!(!text.contains("[7"));
    }
}
