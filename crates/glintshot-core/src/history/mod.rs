mod classify;
mod content;
mod filter;
mod fold;
mod indexer;
pub mod limits;
mod managers;
mod markers;
mod mask;
mod own_writes;
mod paste;
mod pictures;
mod queue;
mod recorder;
mod service;
mod shelf;
mod watch;

#[cfg(any(test, feature = "mock"))]
pub mod mock;

pub use classify::{Classified, allowed, classify};
pub use content::{
    Body, ClipImage, ClipText, Primary, Snapshot, content_hash, decode_files, encode_files,
};
pub use filter::{FilterInput, Skip, Sources, filter};
pub use fold::{fold, match_query};
pub use indexer::{PictureDeps, PictureIndexer};
pub use limits::plan_image_room;
pub use mask::{Shown, shown};
pub use own_writes::TrackedClipboard;
pub use paste::{CopyOnlyCause, PasteFailed, PasteOutcome};
pub use pictures::{PictureFailed, PictureLanguages, PictureReader, keep_safe_lines};
pub use queue::{PasteQueue, QueueFull};
pub use service::{HistoryDeps, HistoryService, HistorySink, HistoryState, ShotHistory, Wake};
pub use shelf::{ShelfClose, ShelfDeps, ShelfError, ShelfService};
pub use watch::{CAP_MS, QUIET_MS, Settle, SettleStep, SourceTrail};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ItemId(pub i64);
