#[cfg(unix)]
#[allow(dead_code)]
#[path = "../tests/common/test_fs.rs"]
mod test_fs;

#[cfg(unix)]
mod search {
    use std::error::Error;
    use std::fs;
    use std::io::{Write, stdout};
    use std::path::Path;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{Duration, Instant};

    use criterion::Criterion;
    use glintshot_core::clock::{Clock, EPOCH, LocalDateTime};
    use glintshot_core::errors::PlatformError;
    use glintshot_core::history::{ClipImage, ClipText, ItemId, Snapshot, classify};
    use glintshot_core::store::{
        HistoryPaths, HistoryStore, ItemQuery, NewItem, PictureText, Recorded, Section,
    };
    use rusqlite::{Connection, params};

    use super::test_fs::TestFs;

    const ROWS: usize = 10_000;
    const PICTURE_EVERY: usize = 5;
    const PICTURE_TEXT_BYTES: usize = 2_048;
    const VERSION_1: &str = include_str!("../src/store/migrations/001_init.sql");
    const VERSION_1_ROWS: usize = 5_000;
    const MIGRATION_LIMIT: Duration = Duration::from_secs(1);
    const QUERIES: usize = 200;
    const WORDS_PER_ROW: usize = 40;
    const P95_LIMIT: Duration = Duration::from_millis(30);
    const WORDS: [&str; 40] = [
        "İstanbul",
        "ısparta",
        "IĞDIR",
        "Şişli",
        "çağrı",
        "güncelleme",
        "ödeme",
        "toplantı",
        "müşteri",
        "sipariş",
        "fatura",
        "değişiklik",
        "görüşme",
        "ürün",
        "kargo",
        "iade",
        "yarın",
        "bugün",
        "öğleden",
        "sonra",
        "İNCELEME",
        "kılavuz",
        "ığlamak",
        "çözüm",
        "release",
        "branch",
        "screenshot",
        "meeting",
        "invoice",
        "Ağustos",
        "database",
        "pending",
        "review",
        "history",
        "clipboard",
        "https",
        "localhost",
        "function",
        "return",
        "Ünlü",
    ];
    const ENDINGS: [&str; 8] = ["", "ler", "ları", "ında", "iyor", "ing", "s", "nın"];

    struct Ticks(AtomicU64);

    impl Clock for Ticks {
        fn monotonic_ms(&self) -> u64 {
            self.unix_ms()
        }

        fn unix_ms(&self) -> u64 {
            self.0.fetch_add(1, Ordering::Relaxed)
        }

        fn local_now(&self) -> Result<LocalDateTime, PlatformError> {
            Ok(EPOCH)
        }
    }

    struct Dice(u64);

    impl Dice {
        fn below(&mut self, end: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 % end as u64) as usize
        }

        fn word(&mut self) -> String {
            let word = WORDS[self.below(WORDS.len())];
            format!("{word}{}", ENDINGS[self.below(ENDINGS.len())])
        }
    }

    fn words(dice: &mut Dice, row: usize) -> String {
        let mut words: Vec<String> = (0..WORDS_PER_ROW).map(|_| dice.word()).collect();
        words.push(format!("no{row}"));
        words.join(" ")
    }

    fn add(store: &HistoryStore, snapshot: Snapshot) -> Result<ItemId, Box<dyn Error>> {
        let recorded = store.record(NewItem {
            item: classify(snapshot, None).ok_or("every row is an item")?,
            source: None,
            sensitive: None,
            scale: None,
        })?;
        let Recorded::Inserted(id) = recorded else {
            return Err("every row is new".into());
        };
        store.set_pinned(id, true)?;
        Ok(id)
    }

    fn add_picture(
        store: &HistoryStore,
        dice: &mut Dice,
        row: usize,
    ) -> Result<(), Box<dyn Error>> {
        let [.., high, low] = row.to_be_bytes();
        let image = ClipImage {
            rgba: [high, low, 0, 255].repeat(64),
            width: 8,
            height: 8,
            png: None,
        };
        let id = add(
            store,
            Snapshot {
                image: Some(image),
                ..Snapshot::default()
            },
        )?;
        let mut text = String::new();
        while text.len() < PICTURE_TEXT_BYTES {
            text += &dice.word();
            text.push(' ');
        }
        if !store.set_picture_text(id, store.resets(), &PictureText::Text(text))? {
            return Err("every picture has a row".into());
        }
        Ok(())
    }

    fn fill(store: &HistoryStore, dice: &mut Dice) -> Result<(), Box<dyn Error>> {
        for row in 0..ROWS {
            if row % PICTURE_EVERY == 0 {
                add_picture(store, dice, row)?;
                continue;
            }
            let text = words(dice, row);
            let text = ClipText {
                full_len: text.len(),
                text,
            };
            add(
                store,
                Snapshot {
                    text: Some(text),
                    ..Snapshot::default()
                },
            )?;
        }
        Ok(())
    }

    fn paths_in(root: &Path) -> HistoryPaths {
        let dir = root.join("history");
        HistoryPaths {
            db: dir.join("history.db"),
            images: dir.join("images"),
            thumbs: dir.join("thumbs"),
            dir,
        }
    }

    fn opened(paths: &HistoryPaths) -> HistoryStore {
        let clock = Arc::new(Ticks(AtomicU64::new(1)));
        HistoryStore::new(paths.clone(), Arc::new(TestFs::default()), clock)
    }

    fn version_1_file(paths: &HistoryPaths, dice: &mut Dice) -> Result<(), Box<dyn Error>> {
        fs::create_dir_all(&paths.images)?;
        fs::create_dir_all(&paths.thumbs)?;
        let mut db = Connection::open(&paths.db)?;
        db.execute_batch(VERSION_1)?;
        let tx = db.transaction()?;
        for row in 0..VERSION_1_ROWS {
            let is_picture = row % PICTURE_EVERY == 0;
            let file = is_picture.then(|| format!("{row}.png"));
            for dir in [&paths.images, &paths.thumbs] {
                if let Some(file) = &file {
                    fs::write(dir.join(file), b"picture")?;
                }
            }
            let text = (!is_picture).then(|| words(dice, row));
            tx.execute(
                "INSERT INTO items (kind, created_at, last_used_at, content_hash, image_path,
                    thumb_path, preview, text)
                 VALUES (iif(?2 IS NULL, 'text', 'image'), ?1, ?1, ?1, ?2, ?2, ?3, ?3)",
                params![row as i64, file, text],
            )?;
            tx.execute(
                "INSERT INTO items_fts (rowid, search_text) VALUES (?1, ?2)",
                params![tx.last_insert_rowid(), text],
            )?;
        }
        tx.pragma_update(None, "user_version", 1)?;
        Ok(tx.commit()?)
    }

    pub fn migrate() -> Result<(), Box<dyn Error>> {
        let root = tempfile::tempdir()?;
        let paths = paths_in(root.path());
        version_1_file(&paths, &mut Dice(0x9E37_79B9_7F4A_7C15))?;
        let open = || -> Result<Duration, Box<dyn Error>> {
            let store = opened(&paths);
            let started = Instant::now();
            let total = store.counts()?.total;
            let time = started.elapsed();
            if total != VERSION_1_ROWS as u64 {
                return Err(format!("{total} rows instead of {VERSION_1_ROWS}").into());
            }
            Ok(time)
        };
        let (first, second) = (open()?, open()?);
        writeln!(
            stdout(),
            "history_migration rows={VERSION_1_ROWS} first_open={first:?} second_open={second:?}"
        )?;
        if first > MIGRATION_LIMIT {
            return Err(format!("first open {first:?} is over {MIGRATION_LIMIT:?}").into());
        }
        Ok(())
    }

    fn typed(dice: &mut Dice) -> ItemQuery {
        let word = dice.word();
        let letters = 2 + dice.below(5);
        let mut text: String = word.chars().take(letters).collect();
        if dice.below(3) == 0 {
            text = format!("{} {text}", dice.word());
        }
        ItemQuery {
            section: Section::All,
            text,
            after: None,
            limit: 100,
        }
    }

    pub fn run() -> Result<(), Box<dyn Error>> {
        let root = tempfile::tempdir()?;
        let store = opened(&paths_in(root.path()));
        let mut dice = Dice(0x9E37_79B9_7F4A_7C15);
        fill(&store, &mut dice)?;
        let total = store.counts()?.total;
        if total != ROWS as u64 {
            return Err(format!("{total} rows instead of {ROWS}").into());
        }

        let queries: Vec<ItemQuery> = (0..QUERIES).map(|_| typed(&mut dice)).collect();
        let mut found = 0;
        let mut times = Vec::with_capacity(QUERIES);
        for query in &queries {
            let started = Instant::now();
            let page = store.page(query)?;
            times.push(started.elapsed());
            found += page.total;
        }
        times.sort();
        let (p50, p95, max) = (
            times[QUERIES / 2 - 1],
            times[QUERIES * 95 / 100 - 1],
            times[QUERIES - 1],
        );
        writeln!(
            stdout(),
            "history_search rows={ROWS} queries={QUERIES} mean_hits={} p50={p50:?} p95={p95:?} \
             max={max:?}",
            found / QUERIES as u64,
        )?;
        if p95 > P95_LIMIT {
            return Err(format!("p95 {p95:?} is over {P95_LIMIT:?}").into());
        }

        let mut criterion = Criterion::default().configure_from_args();
        let mut next = queries.iter().cycle();
        criterion.bench_function("history_search_10k", |b| {
            b.iter(|| next.next().map(|query| store.page(query)));
        });
        criterion.final_summary();
        Ok(())
    }
}

#[cfg(unix)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    if std::env::args().any(|arg| arg == "--bench") {
        search::migrate()?;
        search::run()?;
    }
    Ok(())
}

#[cfg(not(unix))]
fn main() {}
