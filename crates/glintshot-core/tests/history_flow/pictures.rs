use std::fs;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Barrier, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use glintshot_core::clipboard::ClipboardFormat;
use glintshot_core::fs_port::FsError;
use glintshot_core::history::mock::{MockPictureReader, PictureAnswer};
use glintshot_core::history::{
    ItemId, PictureDeps, PictureFailed, PictureIndexer, PictureLanguages,
};
use glintshot_core::i18n::Locale;
use glintshot_core::image_ops::{PngSpeed, encode_png};
use glintshot_core::store::{ItemQuery, Section};

use crate::common::capture_trace;
use crate::common::test_fs::TestFs;
use crate::history_bed::{Bed, Setup};

const WAIT: Duration = Duration::from_secs(10);
const CARD: &str = "4111 1111 1111 1111";

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn until(what: &str, done: impl Fn() -> bool) {
    let started = Instant::now();
    while !done() {
        assert!(started.elapsed() < WAIT, "never happened: {what}");
        thread::sleep(Duration::from_millis(1));
    }
}

fn word(png: &[u8]) -> String {
    let sum = png.iter().fold(0_u32, |sum, byte| {
        sum.wrapping_mul(31).wrapping_add(u32::from(*byte))
    });
    format!("lantern{sum}")
}

fn languages() -> PictureLanguages {
    PictureLanguages {
        app: Locale::Tr,
        system: vec!["tr-TR".to_owned(), "en-GB".to_owned()],
    }
}

#[derive(Default)]
struct Passes {
    entered: usize,
    allowed: usize,
    left: usize,
}

#[derive(Default)]
struct Hold {
    passes: Mutex<Passes>,
    changed: Condvar,
}

impl Hold {
    fn open() -> Arc<Self> {
        let hold = Arc::new(Self::default());
        hold.release();
        hold
    }

    fn shut(&self) {
        let mut passes = lock(&self.passes);
        passes.allowed = passes.entered;
    }

    fn release(&self) {
        lock(&self.passes).allowed = usize::MAX;
        self.changed.notify_all();
    }

    fn enter(&self) -> usize {
        let mut passes = lock(&self.passes);
        passes.entered += 1;
        self.changed.notify_all();
        passes.entered
    }

    fn is_held(&self, entry: usize) -> bool {
        lock(&self.passes).allowed < entry
    }

    fn leave(&self) {
        lock(&self.passes).left += 1;
        self.changed.notify_all();
    }

    fn pass(&self) {
        let entry = self.enter();
        let passes = lock(&self.passes);
        let (passes, wait) = self
            .changed
            .wait_timeout_while(passes, WAIT, |passes| passes.allowed < entry)
            .unwrap_or_else(PoisonError::into_inner);
        drop(passes);
        assert!(!wait.timed_out(), "a held call was never released");
        self.leave();
    }

    fn entered(&self) -> usize {
        lock(&self.passes).entered
    }

    fn left(&self) -> usize {
        lock(&self.passes).left
    }
}

fn like_a_child(
    hold: &Arc<Hold>,
) -> impl Fn(&[u8], &dyn Fn() -> bool) -> PictureAnswer + Send + Sync + 'static {
    let hold = Arc::clone(hold);
    move |png, go_on| {
        let entry = hold.enter();
        let mut answer = Ok(Some(word(png)));
        while hold.is_held(entry) {
            if !go_on() {
                answer = Err(PictureFailed::Stopped);
                break;
            }
            thread::sleep(Duration::from_millis(1));
        }
        hold.leave();
        answer
    }
}

#[derive(Clone)]
struct Captures {
    capturing: Arc<AtomicBool>,
    checks: Arc<AtomicUsize>,
    hold: Arc<Hold>,
}

impl Captures {
    fn probe(&self) -> Arc<dyn Fn() -> bool + Send + Sync> {
        let Self {
            capturing,
            checks,
            hold,
        } = self.clone();
        Arc::new(move || {
            checks.fetch_add(1, Ordering::SeqCst);
            hold.pass();
            capturing.load(Ordering::SeqCst)
        })
    }
}

struct Pictures {
    bed: Bed,
    reader: Arc<MockPictureReader>,
    captures: Captures,
    added: Mutex<Vec<(ItemId, Vec<u8>)>>,
    indexer: Arc<PictureIndexer>,
}

#[cfg(test)]
impl Pictures {
    fn new() -> Self {
        Self::on(Bed::watching())
    }

    fn in_real_time() -> Self {
        let bed = Bed::with(Setup {
            real_time: true,
            ..Setup::default()
        });
        bed.watch();
        Self::on(bed)
    }

    fn on(bed: Bed) -> Self {
        let reader = Arc::new(MockPictureReader::answering(|png, _| Ok(Some(word(png)))));
        let captures = Captures {
            capturing: Arc::default(),
            checks: Arc::default(),
            hold: Hold::open(),
        };
        Self {
            indexer: PictureIndexer::start(deps(&bed, &reader, &captures)),
            bed,
            reader,
            captures,
            added: Mutex::default(),
        }
    }

    fn restarted(&self, reader: &Arc<MockPictureReader>) -> Arc<PictureIndexer> {
        PictureIndexer::start(deps(&self.bed, reader, &self.captures))
    }

    fn add(&self, shade: u8) -> ItemId {
        let pixels = [shade, 40, 90, 255].repeat(16);
        let png = encode_png(&pixels, 4, 4, PngSpeed::Fast).unwrap();
        self.bed.clock.advance(1_000);
        self.bed.record(vec![(ClipboardFormat::Png, png)]);
        let id = self.bed.rows()[0].id;
        let stored = self.bed.store.content(id).unwrap().png.unwrap();
        lock(&self.added).push((id, stored));
        id
    }

    fn word_of(&self, id: ItemId) -> String {
        let added = lock(&self.added);
        let (_, png) = added.iter().find(|(added, _)| *added == id).unwrap();
        word(png)
    }

    fn read_ids(&self) -> Vec<ItemId> {
        Self::ids_of(&lock(&self.added), &self.reader)
    }

    fn ids_of(added: &[(ItemId, Vec<u8>)], reader: &MockPictureReader) -> Vec<ItemId> {
        let id_of = |read: &Vec<u8>| added.iter().find(|(_, png)| png == read).unwrap().0;
        reader.reads().iter().map(id_of).collect()
    }

    fn told(&self) -> Vec<ItemId> {
        self.bed.sink.texts_read()
    }

    fn status(&self, id: ItemId) -> String {
        let sql = "SELECT ocr_status FROM items WHERE id = ?1";
        let db = self.bed.db();
        db.query_row(sql, [id.0], |row| row.get(0)).unwrap()
    }

    fn found(&self, typed: &str) -> Vec<ItemId> {
        let query = ItemQuery {
            section: Section::All,
            text: typed.to_owned(),
            after: None,
            limit: 50,
        };
        let rows = self.bed.store.page(&query).unwrap().rows;
        rows.iter().map(|row| row.id).collect()
    }

    fn indexed(&self, id: ItemId) -> i64 {
        let sql = "SELECT count(*) FROM items_fts WHERE rowid = ?1";
        let db = self.bed.db();
        db.query_row(sql, [id.0], |row| row.get(0)).unwrap()
    }

    fn until_told(&self, ids: &[ItemId]) {
        until("the pictures were told as read", || self.told() == ids);
    }

    fn until_checked(&self, rounds: usize) {
        until("a round of the indexer", || self.checks() >= rounds);
    }

    fn checks(&self) -> usize {
        self.captures.checks.load(Ordering::SeqCst)
    }

    fn set_capturing(&self, on: bool) {
        self.captures.capturing.store(on, Ordering::SeqCst);
    }

    fn set_reading(&self, on: bool) {
        self.bed
            .set_clipboard(|clipboard| clipboard.ocr_images = on);
    }
}

fn deps(bed: &Bed, reader: &Arc<MockPictureReader>, captures: &Captures) -> PictureDeps {
    PictureDeps {
        store: bed.store.clone(),
        settings: bed.settings.clone(),
        reader: reader.clone(),
        sink: bed.sink.clone(),
        clock: bed.clock.clone(),
        is_capturing: captures.probe(),
        languages: Arc::new(languages),
    }
}

#[test]
fn pending_pictures_are_read_newest_first_and_a_new_one_comes_next() {
    let pictures = Pictures::new();
    let [a, b, c] = [1, 2, 3].map(|shade| pictures.add(shade));
    let hold = Arc::new(Hold::default());
    let held = Arc::clone(&hold);
    pictures.reader.answer(move |png, _| {
        held.pass();
        Ok(Some(word(png)))
    });

    pictures.indexer.wake();
    until("the first read", || hold.entered() == 1);
    let d = pictures.add(4);
    hold.release();

    pictures.until_told(&[c, d, b, a]);
    assert_eq!(pictures.read_ids(), [c, d, b, a]);
    assert_eq!(pictures.reader.languages()[0], languages());
    for id in [a, b, c, d] {
        assert_eq!(pictures.status(id), "done");
        assert_eq!(pictures.found(&pictures.word_of(id)), [id]);
    }
}

#[test]
fn a_capture_stops_the_read_and_the_same_picture_is_read_after_it() {
    let pictures = Pictures::new();
    let id = pictures.add(1);
    let hold = Arc::new(Hold::default());
    pictures.reader.answer(like_a_child(&hold));

    pictures.indexer.wake();
    until("the read", || hold.entered() == 1);
    pictures.set_capturing(true);
    until("the read was stopped", || hold.left() == 1);
    let checked = pictures.checks();
    pictures.indexer.wake();
    pictures.until_checked(checked + 1);
    assert_eq!(pictures.status(id), "pending");
    assert_eq!((pictures.told(), pictures.read_ids()), (vec![], vec![id]));

    pictures.set_capturing(false);
    hold.release();
    pictures.indexer.wake();
    pictures.until_told(&[id]);
    assert_eq!(pictures.read_ids(), [id, id]);
    assert_eq!(pictures.status(id), "done");
}

#[test]
fn a_picture_asked_for_is_still_the_first_one_after_a_capture() {
    for is_asked_during_the_capture in [false, true] {
        let pictures = Pictures::new();
        let [asked, newer] = [1, 2].map(|shade| pictures.add(shade));
        let hold = Arc::new(Hold::default());
        pictures.reader.answer(like_a_child(&hold));

        if is_asked_during_the_capture {
            pictures.set_capturing(true);
            pictures.indexer.read_first(asked);
            pictures.until_checked(1);
            pictures.indexer.wake();
            pictures.until_checked(2);
        } else {
            pictures.indexer.read_first(asked);
            until("the read", || hold.entered() == 1);
            pictures.set_capturing(true);
            until("the read was stopped", || hold.left() == 1);
        }

        pictures.set_capturing(false);
        hold.release();
        pictures.indexer.wake();
        pictures.until_told(&[asked, newer]);
    }
}

#[test]
fn switched_off_no_picture_is_read_and_the_text_read_before_is_still_found() {
    let pictures = Pictures::new();
    let old = pictures.add(1);
    pictures.indexer.wake();
    pictures.until_told(&[old]);
    let hold = Arc::new(Hold::default());
    pictures.reader.answer(like_a_child(&hold));
    let id = pictures.add(2);

    pictures.indexer.wake();
    until("the read", || hold.entered() == 1);
    pictures.set_reading(false);
    until("the read was stopped", || hold.left() == 1);
    let checked = pictures.checks();
    pictures.indexer.wake();
    pictures.until_checked(checked + 1);
    assert_eq!(pictures.status(id), "pending");
    assert_eq!(pictures.read_ids(), [old, id]);
    assert_eq!(pictures.found(&pictures.word_of(old)), [old]);

    hold.release();
    pictures.set_reading(true);
    pictures.indexer.wake();
    pictures.until_told(&[old, id]);
    assert_eq!(pictures.read_ids(), [old, id, id]);
}

#[test]
fn the_text_of_a_picture_forgotten_during_its_read_is_dropped() {
    type Forget = fn(&Pictures, ItemId, ItemId);
    let deleted: Forget = |pictures, id, _| {
        pictures.bed.store.delete(id).unwrap();
        pictures.indexer.forget(Some(id));
    };
    let cleared: Forget = |pictures, _, _| {
        pictures.bed.store.clear(false).unwrap();
        pictures.indexer.forget(None);
    };
    let only_forgotten: Forget = |pictures, id, _| pictures.indexer.forget(Some(id));
    let other_forgotten: Forget = |pictures, _, other| pictures.indexer.forget(Some(other));
    for (case, forget, went_on, reads, told) in [
        ("deleted", deleted, false, "id other", "other"),
        ("cleared", cleared, false, "id", ""),
        (
            "forgotten",
            only_forgotten,
            false,
            "id id other",
            "id other",
        ),
        ("another one", other_forgotten, true, "id other", "id other"),
    ] {
        let pictures = Pictures::new();
        let [other, id] = [1, 2].map(|shade| pictures.add(shade));
        let ids = |names: &str| -> Vec<ItemId> {
            let id_of = |name| if name == "id" { id } else { other };
            names.split_whitespace().map(id_of).collect()
        };
        let hold = Arc::new(Hold::default());
        let goes_on = Arc::new(Mutex::new(Vec::new()));
        let (held, seen) = (Arc::clone(&hold), Arc::clone(&goes_on));
        pictures.reader.answer(move |png, go_on| {
            held.pass();
            lock(&seen).push(go_on());
            Ok(Some(word(png)))
        });

        pictures.indexer.wake();
        until("the read", || hold.entered() == 1);
        forget(&pictures, id, other);
        hold.release();
        until("the read ended", || !lock(&goes_on).is_empty());
        pictures.until_told(&ids(told));
        pictures.indexer.stop();

        assert_eq!(lock(&goes_on)[0], went_on, "{case}");
        assert_eq!(pictures.read_ids(), ids(reads), "{case}");
        assert_eq!(pictures.told(), ids(told), "{case}");
        if !told.contains("id") {
            assert_eq!(pictures.indexed(id), 0, "{case}");
            assert_eq!(pictures.found(&pictures.word_of(id)), [], "{case}");
        }
    }
}

#[test]
fn the_text_of_a_picture_does_not_reach_a_new_one_after_the_history_started_over() {
    let pictures = Pictures::new();
    let before = pictures.add(1);
    let old_word = pictures.word_of(before);
    let hold = Arc::new(Hold::default());
    let held = Arc::clone(&hold);
    pictures.reader.answer(move |png, _| {
        held.pass();
        Ok(Some(word(png)))
    });
    pictures.indexer.wake();
    until("the read", || hold.entered() == 1);

    let garbage = b"not a database ".repeat(1_000);
    for name in ["history.db", "history.db-wal", "history.db-shm"] {
        fs::write(pictures.bed.paths.dir.join(name), &garbage).unwrap();
    }
    lock(&pictures.added).clear();
    let after = pictures.add(2);
    assert_eq!(after, before, "the new history counts from one");
    hold.release();
    pictures.until_told(&[after]);
    pictures.indexer.stop();

    assert_eq!(pictures.found(&old_word), []);
    assert_eq!(pictures.found(&pictures.word_of(after)), [after]);
}

#[test]
fn a_picture_that_cannot_be_read_fails_once_and_the_next_one_is_read() {
    for kind in [PictureFailed::Failed, PictureFailed::TimedOut] {
        let pictures = Pictures::new();
        let [a, b] = [1, 2].map(|shade| pictures.add(shade));
        let first = AtomicBool::new(true);
        pictures.reader.answer(move |png, _| {
            if first.swap(false, Ordering::SeqCst) {
                return Err(kind);
            }
            Ok(Some(word(png)))
        });

        pictures.indexer.wake();
        pictures.until_told(&[b, a]);
        assert_eq!(pictures.status(b), "failed", "{kind:?}");
        assert_eq!(pictures.status(a), "done", "{kind:?}");

        pictures.indexer.stop();
        let reader = Arc::new(MockPictureReader::default());
        let after_a_restart = pictures.restarted(&reader);
        let checked = pictures.checks();
        after_a_restart.wake();
        pictures.until_checked(checked + 1);
        after_a_restart.stop();
        assert_eq!(reader.reads().len(), 0, "{kind:?}");
    }
}

#[test]
fn without_an_engine_no_picture_is_read_again_in_this_run() {
    for kind in [PictureFailed::NoEngine, PictureFailed::Start] {
        let (pictures, trace) = capture_trace(|| {
            let pictures = Pictures::new();
            pictures.add(1);
            pictures.add(2);
            pictures.reader.answer(move |_, _| Err(kind));
            assert!(pictures.indexer.can_read());
            pictures.indexer.wake();
            until("the engine was missed", || !pictures.indexer.can_read());
            pictures.indexer.wake();
            pictures.indexer.read_first(pictures.bed.rows()[1].id);
            pictures.indexer.stop();
            pictures
        });
        assert_eq!(pictures.reader.reads().len(), 1, "{kind:?}");
        assert_eq!(pictures.told(), [], "{kind:?}");
        for row in pictures.bed.rows() {
            assert_eq!(pictures.status(row.id), "pending", "{kind:?}");
        }
        let warnings = trace.text.matches("WARN").count();
        assert_eq!(warnings, 1, "{kind:?} {}", trace.text);
    }
}

#[test]
fn the_text_of_a_picture_with_a_card_number_is_not_kept() {
    let pictures = Pictures::new();
    let id = pictures.add(1);
    pictures
        .reader
        .answer(|_, _| Ok(Some(format!("harbour {CARD}"))));

    pictures.indexer.wake();
    pictures.until_told(&[id]);
    pictures.indexer.stop();
    pictures.bed.service.stop();

    assert_eq!(pictures.status(id), "skipped");
    assert_eq!(pictures.found("harbour"), []);
    assert_eq!(pictures.found("4111"), []);
    let mut files = 0;
    for entry in fs::read_dir(&pictures.bed.paths.dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if name.starts_with("history.db") {
            let bytes = fs::read(&path).unwrap();
            let holds = |part: &str| bytes.windows(part.len()).any(|at| at == part.as_bytes());
            assert!(!holds(CARD) && !holds("harbour"), "{name}");
            files += 1;
        }
    }
    assert!(files > 0);
}

#[test]
fn a_text_that_cannot_be_stored_leaves_the_picture_unread_until_the_next_wake() {
    let pictures = Pictures::new();
    let id = pictures.add(1);
    let hold = Arc::new(Hold::default());
    let (held, first) = (Arc::clone(&hold), AtomicBool::new(true));
    pictures.reader.answer(move |png, _| {
        if !first.swap(false, Ordering::SeqCst) {
            held.pass();
        }
        Ok(Some(word(png)))
    });
    let refuse = "CREATE TRIGGER refuse BEFORE UPDATE ON items
                  BEGIN SELECT RAISE(ABORT, 'refused'); END;";
    pictures.bed.db().execute_batch(refuse).unwrap();

    pictures.indexer.wake();
    until("the read", || pictures.reader.reads().len() == 1);
    thread::sleep(Duration::from_millis(50));
    assert_eq!(pictures.reader.reads().len(), 1);
    pictures.indexer.wake();
    until("the second read", || hold.entered() == 1);
    assert_eq!(pictures.status(id), "pending");
    assert_eq!(pictures.told(), []);

    pictures
        .bed
        .db()
        .execute_batch("DROP TRIGGER refuse")
        .unwrap();
    hold.release();
    pictures.until_told(&[id]);
    assert_eq!(pictures.status(id), "done");
}

#[test]
fn a_store_that_does_not_answer_ends_the_round_and_the_next_wake_goes_on() {
    let (locked, refused) = (
        Arc::new(AtomicBool::new(true)),
        Arc::new(AtomicUsize::new(0)),
    );
    let (is_locked, refusals) = (Arc::clone(&locked), Arc::clone(&refused));
    let fs = TestFs::gated(move |op, path| {
        let image = path.components().any(|part| part.as_os_str() == "images");
        if op == "read" && image && is_locked.load(Ordering::SeqCst) {
            refusals.fetch_add(1, Ordering::SeqCst);
            return Err(FsError::PermissionDenied);
        }
        Ok(())
    });
    let bed = Bed::with(Setup {
        fs,
        ..Setup::default()
    });
    bed.watch();
    let pictures = Pictures::on(bed);
    let pixels = [1, 40, 90, 255].repeat(16);
    let png = encode_png(&pixels, 4, 4, PngSpeed::Fast).unwrap();
    pictures.bed.record(vec![(ClipboardFormat::Png, png)]);
    let id = pictures.bed.rows()[0].id;

    pictures.indexer.wake();
    until("the picture was refused", || {
        refused.load(Ordering::SeqCst) > 0
    });
    locked.store(false, Ordering::SeqCst);
    until("the picture was read at a later wake", || {
        pictures.indexer.wake();
        pictures.told() == [id]
    });
}

#[test]
fn a_reader_that_panics_does_not_end_the_indexer() {
    let pictures = Pictures::new();
    let id = pictures.add(1);
    let first = AtomicBool::new(true);
    pictures.reader.answer(move |png, _| {
        assert!(!first.swap(false, Ordering::SeqCst), "reader broke");
        Ok(Some(word(png)))
    });

    until("the picture was read at a later wake", || {
        pictures.indexer.wake();
        pictures.told() == [id]
    });
    assert_eq!(pictures.read_ids(), [id, id]);
}

#[test]
fn an_idle_indexer_does_not_run_and_many_wakes_make_one_round() {
    let pictures = Pictures::new();
    pictures.indexer.wake();
    pictures.until_checked(1);
    thread::sleep(Duration::from_secs(1));
    assert_eq!(pictures.checks(), 1);

    pictures.captures.hold.shut();
    pictures.indexer.wake();
    pictures.until_checked(2);
    for _ in 0..1_000 {
        pictures.indexer.wake();
    }
    pictures.captures.hold.release();
    pictures.until_checked(3);
    thread::sleep(Duration::from_millis(100));
    assert_eq!(pictures.checks(), 3);
}

#[test]
fn the_indexer_rests_as_long_as_each_read_took() {
    let pictures = Pictures::in_real_time();
    let ids: Vec<ItemId> = (1..=10).map(|shade| pictures.add(shade)).collect();
    let spans = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&spans);
    pictures.reader.answer(move |_, _| {
        let started = Instant::now();
        thread::sleep(Duration::from_millis(15));
        lock(&seen).push((started, Instant::now()));
        Ok(None)
    });

    pictures.indexer.wake();
    until("all pictures were read", || {
        pictures.told().len() == ids.len()
    });
    let spans = lock(&spans).clone();
    for (at, pair) in spans.windows(2).enumerate() {
        let ((started, ended), (next, _)) = (pair[0], pair[1]);
        assert!(next - ended >= ended - started, "read {at}");
    }
}

#[test]
fn a_picture_asked_for_is_read_first_and_without_a_rest() {
    const LONG: Duration = Duration::from_millis(300);
    let pictures = Pictures::in_real_time();
    let [a, b, c] = [1, 2, 3].map(|shade| pictures.add(shade));
    let spans = Arc::new(Mutex::new(Vec::new()));
    let (seen, first) = (Arc::clone(&spans), AtomicBool::new(true));
    pictures.reader.answer(move |_, _| {
        let started = Instant::now();
        if first.swap(false, Ordering::SeqCst) {
            thread::sleep(LONG);
        }
        lock(&seen).push((started, Instant::now()));
        Ok(None)
    });

    pictures.indexer.read_first(a);
    until("the first read", || pictures.reader.reads().len() == 1);
    pictures.indexer.read_first(b);
    pictures.until_told(&[a, b, c]);

    let spans = lock(&spans).clone();
    assert!(spans[1].0 - spans[0].1 < LONG / 2, "{spans:?}");
}

#[test]
fn stop_ends_a_read_and_the_thread_within_half_a_second() {
    let pictures = Pictures::new();
    let id = pictures.add(1);
    let hold = Arc::new(Hold::default());
    let (held, child) = (Arc::clone(&hold), like_a_child(&hold));
    pictures.reader.answer(move |png, go_on| {
        let answer = child(png, go_on);
        thread::sleep(Duration::from_millis(30));
        held.leave();
        answer
    });
    pictures.indexer.wake();
    until("the read", || hold.entered() == 1);

    let started = Instant::now();
    pictures.indexer.stop();
    assert!(started.elapsed() < Duration::from_millis(500));
    assert_eq!(hold.left(), 2);
    assert_eq!(pictures.status(id), "pending");

    pictures.indexer.stop();
    pictures.indexer.wake();
    pictures.indexer.read_first(id);
    let Pictures {
        bed,
        reader,
        indexer,
        ..
    } = pictures;
    drop(indexer);
    assert_eq!(Arc::strong_count(&reader), 1);
    assert_eq!((reader.reads().len(), bed.sink.texts_read()), (1, vec![]));
}

#[test]
fn wake_forget_delete_and_stop_at_once_leave_no_text_of_a_deleted_picture() {
    let ((), trace) = capture_trace(|| {
        for round in 0..200 {
            let pictures = Pictures::new();
            let [kept, deleted] = [1, 2].map(|shade| pictures.add(shade));
            let (indexer, store) = (&pictures.indexer, &pictures.bed.store);
            let together = Barrier::new(4);
            thread::scope(|scope| {
                scope.spawn(|| {
                    together.wait();
                    for _ in 0..20 {
                        indexer.wake();
                    }
                    indexer.read_first(kept);
                });
                scope.spawn(|| {
                    together.wait();
                    store.delete(deleted).unwrap();
                    indexer.forget(Some(deleted));
                });
                scope.spawn(|| {
                    together.wait();
                    indexer.forget(None);
                    indexer.wake();
                });
                scope.spawn(|| {
                    together.wait();
                    if round % 2 == 0 {
                        thread::sleep(Duration::from_millis(1));
                    }
                    indexer.stop();
                });
            });
            pictures.indexer.stop();

            assert_eq!(pictures.indexed(deleted), 0, "round {round}");
            assert!(["pending", "done"].contains(&pictures.status(kept).as_str()));
            let Pictures {
                reader, indexer, ..
            } = pictures;
            drop(indexer);
            assert_eq!(Arc::strong_count(&reader), 1, "round {round}");
        }
    });
    assert!(!trace.text.contains("ERROR"), "{}", trace.text);
}
