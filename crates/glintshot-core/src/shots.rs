use std::collections::VecDeque;
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use crate::geometry::MonitorId;
use crate::system::AppIdentity;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ShotId(pub u64);

pub struct Shot {
    pub id: ShotId,
    pub width: u32,
    pub height: u32,
    pub monitor: MonitorId,
    pub created_unix_ms: u64,
    pub source_app: Option<AppIdentity>,
    rgba: Vec<u8>,
    png: Vec<u8>,
    thumb: OnceLock<Vec<u8>>,
}

impl Shot {
    pub fn new(
        id: ShotId,
        width: u32,
        height: u32,
        monitor: MonitorId,
        created_unix_ms: u64,
        rgba: Vec<u8>,
        png: Vec<u8>,
    ) -> Self {
        Self {
            id,
            width,
            height,
            monitor,
            created_unix_ms,
            source_app: None,
            rgba,
            png,
            thumb: OnceLock::new(),
        }
    }

    pub fn thumbnail_png<E>(&self, make: impl FnOnce() -> Result<Vec<u8>, E>) -> Result<&[u8], E> {
        if let Some(thumb) = self.thumb.get() {
            return Ok(thumb);
        }
        let made = make()?;
        Ok(self.thumb.get_or_init(|| made))
    }

    pub fn rgba(&self) -> &[u8] {
        &self.rgba
    }

    pub fn png(&self) -> &[u8] {
        &self.png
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
            .field("rgba_len", &self.rgba.len())
            .field("png_len", &self.png.len())
            .finish()
    }
}

pub const MAX_SHOTS: usize = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShotHolder {
    Pipeline,
    Card,
    Toast,
}

impl ShotHolder {
    fn bit(self) -> u8 {
        match self {
            Self::Pipeline => 1,
            Self::Card => 2,
            Self::Toast => 4,
        }
    }
}

#[derive(Debug, Default)]
pub struct ShotStore {
    entries: Mutex<VecDeque<(Arc<Shot>, u8)>>,
}

impl ShotStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&self, shot: Shot, holder: ShotHolder) -> (Arc<Shot>, Option<ShotId>) {
        let shot = Arc::new(shot);
        let mut entries = self.lock();
        let earlier_holds = entries
            .iter()
            .position(|(s, _)| s.id == shot.id)
            .and_then(|index| entries.remove(index))
            .map_or(0, |(_, holds)| holds);
        let mut evicted = None;
        if entries.len() >= MAX_SHOTS {
            let victim = entries
                .iter()
                .position(|(_, holds)| holds & ShotHolder::Toast.bit() == 0)
                .unwrap_or(0);
            evicted = entries.remove(victim).map(|(s, _)| s.id);
        }
        entries.push_back((Arc::clone(&shot), earlier_holds | holder.bit()));
        (shot, evicted)
    }

    pub fn get(&self, id: ShotId) -> Option<Arc<Shot>> {
        self.lock()
            .iter()
            .find(|(s, _)| s.id == id)
            .map(|(s, _)| Arc::clone(s))
    }

    pub fn hold(&self, id: ShotId, holder: ShotHolder) -> bool {
        match self.lock().iter_mut().find(|(s, _)| s.id == id) {
            Some((_, holds)) => {
                *holds |= holder.bit();
                true
            }
            None => false,
        }
    }

    pub fn release(&self, id: ShotId, holder: ShotHolder) -> bool {
        let mut entries = self.lock();
        let Some(index) = entries.iter().position(|(s, _)| s.id == id) else {
            return false;
        };
        let Some((_, holds)) = entries.get_mut(index) else {
            return false;
        };
        *holds &= !holder.bit();
        if *holds != 0 {
            return false;
        }
        entries.remove(index).is_some()
    }

    pub fn len(&self) -> usize {
        self.lock().len()
    }

    pub fn is_empty(&self) -> bool {
        self.lock().is_empty()
    }

    fn lock(&self) -> MutexGuard<'_, VecDeque<(Arc<Shot>, u8)>> {
        self.entries.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    fn shot(id: u64) -> Shot {
        Shot::new(
            ShotId(id),
            2,
            1,
            MonitorId(1),
            1_000 + id,
            vec![7; 8],
            vec![9; 3],
        )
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
