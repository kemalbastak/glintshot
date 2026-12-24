//! A binary of its own: the tests of `history_store` write to the disk side by side, and their load
//! alone took a wait here from 8 ms to 50 ms.
#![cfg(unix)]

mod common;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Barrier, Mutex, PoisonError};
use std::time::{Duration, Instant};

use glintshot_core::clock::{EPOCH, MockClock};
use glintshot_core::history::ItemId;
use glintshot_core::store::{HistoryPaths, HistoryStore};
use rusqlite::{Connection, Transaction, params};

use common::test_fs::TestFs;

const NOW: u64 = 1_800_000_000_000;
const MB: usize = 1_048_576;
// A share of the work, not a fixed time: a busy CI runner is ten times slower than a laptop.
const LONGEST_PIN_SHARE: u32 = 4;

static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

struct Bed {
    _root: tempfile::TempDir,
    db: Connection,
    store: HistoryStore,
}

#[cfg(test)]
impl Bed {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("history");
        let paths = HistoryPaths {
            db: dir.join("history.db"),
            images: dir.join("images"),
            thumbs: dir.join("thumbs"),
            dir,
        };
        let clock = Arc::new(MockClock::new(0, NOW, EPOCH));
        let store = HistoryStore::new(paths.clone(), Arc::new(TestFs::default()), clock);
        store.counts().unwrap();
        let db = Connection::open(&paths.db).unwrap();
        Self {
            _root: root,
            db,
            store,
        }
    }

    fn fill(&mut self, rows: u64, add: impl Fn(&Transaction<'_>, u64)) {
        let tx = self.db.transaction().unwrap();
        for n in 0..rows {
            add(&tx, n);
        }
        tx.commit().unwrap();
    }

    fn pin_waits(&self, work: impl FnOnce(&HistoryStore)) -> (Vec<Duration>, Duration) {
        add_text(&self.db, "pinned meanwhile", NOW);
        let id = ItemId(self.db.last_insert_rowid());
        let start = Barrier::new(2);
        let finished = AtomicBool::new(false);
        let (mut waits, took) = std::thread::scope(|scope| {
            let store = &self.store;
            let pins = scope.spawn(|| {
                let mut waits = Vec::new();
                start.wait();
                while !finished.load(Ordering::Acquire) {
                    let asked = Instant::now();
                    store.set_pinned(id, waits.len() % 2 == 0).unwrap();
                    waits.push(asked.elapsed());
                    std::thread::sleep(Duration::from_millis(1));
                }
                waits
            });
            start.wait();
            let began = Instant::now();
            work(store);
            let took = began.elapsed();
            finished.store(true, Ordering::Release);
            (pins.join().unwrap(), took)
        });
        waits.sort();
        (waits, took)
    }
}

#[cfg(test)]
fn add_text(db: &Connection, text: &str, used_at: u64) {
    db.prepare_cached(
        "INSERT INTO items (kind, created_at, last_used_at, content_hash, byte_size, is_pinned,
            preview, text)
         VALUES ('text', ?1, ?1, ?2, ?3, 0, 'text', ?4)",
    )
    .unwrap()
    .execute(params![
        used_at as i64,
        format!("{used_at}"),
        text.len() as i64,
        text
    ])
    .unwrap();
}

#[cfg(test)]
fn assert_pins_stay_short(least: usize, mut run: impl FnMut() -> (Vec<Duration>, Duration)) {
    let mut tried = Vec::new();
    for _ in 0..3 {
        let (waits, took) = run();
        assert!(waits.len() >= least, "{waits:?}");
        if waits[waits.len() - 1] <= took / LONGEST_PIN_SHARE {
            return;
        }
        tried.push((took, waits));
    }
    panic!("{tried:?}");
}

#[test]
fn scrub_releases_lock() {
    let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    assert_pins_stay_short(10, || {
        let mut bed = Bed::new();
        bed.fill(5_000, |tx, n| {
            add_text(tx, &n.to_string(), n);
            let id = tx.last_insert_rowid();
            let words: Vec<String> = (0..320)
                .map(|w| format!("w{:x}", (n * 320 + w).wrapping_mul(2_654_435_761) % 90_000))
                .collect();
            tx.prepare_cached("INSERT INTO items_fts (rowid, search_text) VALUES (?1, ?2)")
                .unwrap()
                .execute(params![id, words.join(" ")])
                .unwrap();
            if n % 2 == 0 {
                tx.execute("DELETE FROM items WHERE id = ?1", [id]).unwrap();
            }
        });
        bed.pin_waits(|store| assert_eq!(store.scrub(), Ok(true)))
    });
}

#[test]
fn clean_of_long_texts_releases_lock() {
    let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    let long = "x".repeat(MB);
    assert_pins_stay_short(5, || {
        let mut bed = Bed::new();
        bed.fill(80, |tx, n| add_text(tx, &long, n));
        bed.pin_waits(|store| assert_eq!(store.clean(Some(1)), Ok(80)))
    });
}
