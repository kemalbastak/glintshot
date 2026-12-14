#[cfg(unix)]
#[allow(dead_code)]
#[path = "../tests/common/test_fs.rs"]
mod test_fs;

#[cfg(unix)]
mod search {
    use std::error::Error;
    use std::io::{Write, stdout};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{Duration, Instant};

    use criterion::Criterion;
    use glintshot_core::clock::{Clock, EPOCH, LocalDateTime};
    use glintshot_core::errors::PlatformError;
    use glintshot_core::history::{ClipText, Snapshot, classify};
    use glintshot_core::store::{
        HistoryPaths, HistoryStore, ItemQuery, NewItem, Recorded, Section,
    };

    use super::test_fs::TestFs;

    const ROWS: usize = 10_000;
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

    fn fill(store: &HistoryStore, dice: &mut Dice) -> Result<(), Box<dyn Error>> {
        for row in 0..ROWS {
            let mut words: Vec<String> = (0..WORDS_PER_ROW).map(|_| dice.word()).collect();
            words.push(format!("no{row}"));
            let text = words.join(" ");
            let item = classify(
                Snapshot {
                    text: Some(ClipText {
                        full_len: text.len(),
                        text,
                    }),
                    ..Snapshot::default()
                },
                None,
            )
            .ok_or("a text is an item")?;
            let recorded = store.record(NewItem {
                item,
                source: None,
                sensitive: None,
            })?;
            let Recorded::Inserted(id) = recorded else {
                return Err("every row is new".into());
            };
            store.set_pinned(id, true)?;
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
        let dir = root.path().join("history");
        let paths = HistoryPaths {
            db: dir.join("history.db"),
            images: dir.join("images"),
            thumbs: dir.join("thumbs"),
            dir,
        };
        let clock = Arc::new(Ticks(AtomicU64::new(1)));
        let store = HistoryStore::new(paths, Arc::new(TestFs::default()), clock);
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
        search::run()?;
    }
    Ok(())
}

#[cfg(not(unix))]
fn main() {}
