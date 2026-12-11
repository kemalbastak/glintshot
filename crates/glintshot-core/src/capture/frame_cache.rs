use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard, PoisonError};

use super::{CaptureId, Frame};
use crate::geometry::MonitorId;
use crate::image_ops::{PngSpeed, encode_png};

pub const MAX_CACHED_CAPTURES: usize = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameEncoding {
    Rgba8,
    Png,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameMeta {
    pub capture: CaptureId,
    pub monitor: MonitorId,
    pub width: u32,
    pub height: u32,
    pub encoding: FrameEncoding,
}

#[derive(Clone, PartialEq, Eq)]
pub struct TakenFrame {
    pub meta: FrameMeta,
    pub bytes: Vec<u8>,
}

impl std::fmt::Debug for TakenFrame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TakenFrame")
            .field("meta", &self.meta)
            .field("bytes_len", &self.bytes.len())
            .finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum FrameCacheError {
    #[error("capture is not cached")]
    UnknownCapture,
    #[error("capture has no frame for the monitor")]
    UnknownMonitor,
    #[error("frame bytes were already taken")]
    AlreadyTaken,
    #[error("frame cache lock is poisoned")]
    Poisoned,
    #[error("frame encoding failed")]
    Encode,
}

struct CachedFrame {
    meta: FrameMeta,
    bytes: Option<Vec<u8>>,
}

struct CachedCapture {
    id: CaptureId,
    frames: Vec<CachedFrame>,
}

pub struct FrameCache {
    encoding: FrameEncoding,
    captures: Mutex<VecDeque<CachedCapture>>,
}

impl std::fmt::Debug for FrameCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FrameCache")
            .field("encoding", &self.encoding)
            .field("len", &self.len())
            .finish()
    }
}

impl FrameCache {
    pub fn new(encoding: FrameEncoding) -> Self {
        Self {
            encoding,
            captures: Mutex::new(VecDeque::new()),
        }
    }

    pub fn insert(
        &self,
        id: CaptureId,
        frames: Vec<Frame>,
    ) -> Result<Option<CaptureId>, FrameCacheError> {
        let frames = frames
            .into_iter()
            .map(|frame| self.cached(id, frame))
            .collect::<Result<Vec<_>, _>>()?;
        let mut captures = self.locked()?;
        captures.retain(|c| c.id != id);
        let evicted = if captures.len() >= MAX_CACHED_CAPTURES {
            captures.pop_front().map(|c| c.id)
        } else {
            None
        };
        captures.push_back(CachedCapture { id, frames });
        Ok(evicted)
    }

    pub fn metas(&self, id: CaptureId) -> Result<Vec<FrameMeta>, FrameCacheError> {
        let captures = self.locked()?;
        let capture = captures
            .iter()
            .find(|c| c.id == id)
            .ok_or(FrameCacheError::UnknownCapture)?;
        Ok(capture.frames.iter().map(|f| f.meta).collect())
    }

    pub fn take(&self, id: CaptureId, monitor: MonitorId) -> Result<TakenFrame, FrameCacheError> {
        let mut captures = self.locked()?;
        let frame = captures
            .iter_mut()
            .find(|c| c.id == id)
            .ok_or(FrameCacheError::UnknownCapture)?
            .frames
            .iter_mut()
            .find(|f| f.meta.monitor == monitor)
            .ok_or(FrameCacheError::UnknownMonitor)?;
        let bytes = frame.bytes.take().ok_or(FrameCacheError::AlreadyTaken)?;
        Ok(TakenFrame {
            meta: frame.meta,
            bytes,
        })
    }

    pub fn remove(&self, id: CaptureId) -> bool {
        let mut captures = self.recovered();
        let before = captures.len();
        captures.retain(|c| c.id != id);
        captures.len() != before
    }

    pub fn clear(&self) {
        self.recovered().clear();
    }

    fn cached(&self, capture: CaptureId, frame: Frame) -> Result<CachedFrame, FrameCacheError> {
        let meta = FrameMeta {
            capture,
            monitor: frame.monitor,
            width: frame.width,
            height: frame.height,
            encoding: self.encoding,
        };
        let bytes = match self.encoding {
            FrameEncoding::Rgba8 => frame.into_pixels(),
            FrameEncoding::Png => {
                encode_png(frame.pixels(), frame.width, frame.height, PngSpeed::Fast)
                    .map_err(|_| FrameCacheError::Encode)?
            }
        };
        Ok(CachedFrame {
            meta,
            bytes: Some(bytes),
        })
    }

    fn locked(&self) -> Result<MutexGuard<'_, VecDeque<CachedCapture>>, FrameCacheError> {
        self.captures.lock().map_err(|_| FrameCacheError::Poisoned)
    }

    pub fn len(&self) -> usize {
        self.recovered().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn recovered(&self) -> MutexGuard<'_, VecDeque<CachedCapture>> {
        self.captures.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::capture::ColorProfile;

    fn frame(monitor: u32, width: u32, height: u32, value: u8) -> Frame {
        let len = width as usize * height as usize * 4;
        Frame::new(
            MonitorId(monitor),
            width,
            height,
            ColorProfile::Srgb,
            vec![value; len],
        )
        .unwrap()
    }

    fn two_monitors(value: u8) -> Vec<Frame> {
        vec![frame(1, 2, 1, value), frame(2, 1, 3, value)]
    }

    #[test]
    fn third_capture_evicts_first() {
        let cache = FrameCache::new(FrameEncoding::Rgba8);
        assert_eq!(cache.insert(CaptureId(1), two_monitors(1)), Ok(None));
        assert_eq!(cache.insert(CaptureId(2), two_monitors(2)), Ok(None));
        assert_eq!(cache.len(), 2);
        assert_eq!(
            cache.insert(CaptureId(3), two_monitors(3)),
            Ok(Some(CaptureId(1)))
        );
        assert_eq!(cache.len(), MAX_CACHED_CAPTURES);
        assert_eq!(
            cache.metas(CaptureId(1)),
            Err(FrameCacheError::UnknownCapture)
        );
        assert_eq!(
            cache.metas(CaptureId(3)),
            Ok(vec![
                FrameMeta {
                    capture: CaptureId(3),
                    monitor: MonitorId(1),
                    width: 2,
                    height: 1,
                    encoding: FrameEncoding::Rgba8
                },
                FrameMeta {
                    capture: CaptureId(3),
                    monitor: MonitorId(2),
                    width: 1,
                    height: 3,
                    encoding: FrameEncoding::Rgba8
                },
            ])
        );
    }

    #[test]
    fn reinserting_a_capture_replaces_it_without_eviction() {
        let cache = FrameCache::new(FrameEncoding::Rgba8);
        cache.insert(CaptureId(1), two_monitors(1)).unwrap();
        cache.insert(CaptureId(2), two_monitors(2)).unwrap();
        assert_eq!(cache.insert(CaptureId(1), two_monitors(9)), Ok(None));
        assert_eq!(cache.len(), 2);
        let taken = cache.take(CaptureId(1), MonitorId(1)).unwrap();
        assert_eq!(taken.bytes, vec![9; 8]);
    }

    #[test]
    fn take_moves_once_then_410() {
        let cache = FrameCache::new(FrameEncoding::Rgba8);
        cache.insert(CaptureId(7), two_monitors(5)).unwrap();
        let taken = cache.take(CaptureId(7), MonitorId(2)).unwrap();
        assert_eq!(taken.meta.monitor, MonitorId(2));
        assert_eq!((taken.meta.width, taken.meta.height), (1, 3));
        assert_eq!(taken.bytes, vec![5; 12]);
        assert!(!format!("{taken:?}").contains("5, 5"));
        assert_eq!(
            cache.take(CaptureId(7), MonitorId(2)),
            Err(FrameCacheError::AlreadyTaken)
        );
        assert_eq!(
            cache.take(CaptureId(7), MonitorId(3)),
            Err(FrameCacheError::UnknownMonitor)
        );
        assert_eq!(
            cache.take(CaptureId(8), MonitorId(2)),
            Err(FrameCacheError::UnknownCapture)
        );
        assert_eq!(cache.metas(CaptureId(7)).unwrap().len(), 2);
        assert_eq!(
            cache.take(CaptureId(7), MonitorId(1)).unwrap().bytes,
            vec![5; 8]
        );
    }

    #[test]
    fn remove_frees_all() {
        let cache = FrameCache::new(FrameEncoding::Rgba8);
        cache.insert(CaptureId(1), two_monitors(1)).unwrap();
        cache.insert(CaptureId(2), two_monitors(2)).unwrap();
        assert!(cache.remove(CaptureId(1)));
        assert!(!cache.remove(CaptureId(1)));
        assert_eq!(cache.len(), 1);
        assert_eq!(
            cache.take(CaptureId(1), MonitorId(1)),
            Err(FrameCacheError::UnknownCapture)
        );
        cache.insert(CaptureId(3), two_monitors(3)).unwrap();
        cache.clear();
        assert_eq!(cache.len(), 0);
        assert!(cache.is_empty());
    }

    #[test]
    fn png_encoding_stores_decodable_png() {
        let cache = FrameCache::new(FrameEncoding::Png);
        cache
            .insert(CaptureId(1), vec![frame(1, 2, 2, 200)])
            .unwrap();
        let taken = cache.take(CaptureId(1), MonitorId(1)).unwrap();
        assert_eq!(taken.meta.encoding, FrameEncoding::Png);
        let decoded = image::load_from_memory(&taken.bytes).unwrap().to_rgba8();
        assert_eq!((decoded.width(), decoded.height()), (2, 2));
        assert_eq!(decoded.into_raw(), vec![200; 16]);
    }

    #[test]
    fn poisoned_lock_is_typed_and_still_clears() {
        let cache = Arc::new(FrameCache::new(FrameEncoding::Rgba8));
        cache.insert(CaptureId(1), two_monitors(1)).unwrap();
        let poisoner = Arc::clone(&cache);
        let joined = std::thread::spawn(move || {
            let _guard = poisoner.captures.lock().unwrap();
            panic!("poison the frame cache");
        })
        .join();
        assert!(joined.is_err());
        assert_eq!(
            cache.insert(CaptureId(2), two_monitors(2)),
            Err(FrameCacheError::Poisoned)
        );
        assert_eq!(cache.metas(CaptureId(1)), Err(FrameCacheError::Poisoned));
        assert_eq!(
            cache.take(CaptureId(1), MonitorId(1)),
            Err(FrameCacheError::Poisoned)
        );
        assert_eq!(cache.len(), 1);
        assert!(cache.remove(CaptureId(1)));
        cache.clear();
        assert_eq!(cache.len(), 0);
    }
}
