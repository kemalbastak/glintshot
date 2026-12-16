use std::sync::Barrier;

use super::*;

const OLD: u64 = NOW - 100 * DAY_MS;

#[cfg(test)]
impl Bed {
    fn section(&self, name: &str) -> SectionId {
        self.store.create_section(name).unwrap().id
    }

    fn put(&self, item: ItemId, section: SectionId) {
        assert_eq!(self.store.set_item_section(item, Some(section)), Ok(()));
    }

    fn section_names(&self) -> Vec<String> {
        let sections = self.store.sections().unwrap();
        sections.into_iter().map(|section| section.name).collect()
    }

    fn section_of(&self, item: ItemId) -> Option<SectionId> {
        let rows = self.page(Section::All, "").rows;
        rows.iter().find(|row| row.id == item).unwrap().section
    }
}

#[test]
fn a_section_name_is_trimmed_and_checked() {
    let bed = bed();
    let longest = "ğ".repeat(40);
    for (typed, stored) in [
        ("  Work ", "Work"),
        ("x", "x"),
        (&longest, &longest),
        ("İş", "İş"),
        (
            "a'b\"; DROP TABLE items; -- %_",
            "a'b\"; DROP TABLE items; -- %_",
        ),
    ] {
        let created = bed.store.create_section(typed).unwrap();
        assert_eq!(created.name, stored);
        assert_eq!(bed.store.sections().unwrap().last(), Some(&created));
    }
    let before = bed.section_names();
    assert_eq!(before.len(), 5);

    let too_long = "ğ".repeat(41);
    let invalid = SectionError::NameInvalid;
    let taken = SectionError::NameTaken;
    for (typed, error) in [
        ("", invalid),
        (" \t\n ", invalid),
        (&too_long, invalid),
        ("a\nb", invalid),
        ("a\tb", invalid),
        ("a\u{7}b", invalid),
        ("work", taken),
        (" WORK ", taken),
        ("iş", taken),
    ] {
        assert_eq!(bed.store.create_section(typed), Err(error), "{typed:?}");
        let x = bed.store.sections().unwrap()[1].id;
        let renamed = bed.store.rename_section(x, typed);
        assert_eq!(renamed, Err(error), "{typed:?}");
    }
    assert_eq!(bed.section_names(), before);
}

#[test]
fn there_are_at_most_20_sections() {
    let bed = bed();
    for n in 0..MAX_SECTIONS {
        bed.section(&n.to_string());
    }
    let refused = bed.store.create_section("one more");
    assert_eq!(refused, Err(SectionError::TooMany));
    assert_eq!(bed.section_names().len(), 20);
}

#[test]
fn two_stores_that_add_one_name_make_one_section() {
    let bed = opened_bed();
    let other = HistoryStore::new(
        bed.paths.clone(),
        Arc::new(TestFs::default()),
        bed.clock.clone(),
    );
    other.counts().unwrap();
    for round in 0..MAX_SECTIONS {
        let name = format!("name {round}");
        let start = Barrier::new(2);
        let results = std::thread::scope(|scope| {
            [&bed.store, &other]
                .map(|store| {
                    scope.spawn(|| {
                        start.wait();
                        store.create_section(&name).map(drop)
                    })
                })
                .map(|thread| thread.join().unwrap())
        });
        assert!(results.contains(&Ok(())), "{results:?}");
        let taken = Err(SectionError::NameTaken);
        assert!(results.contains(&taken), "{results:?}");
        assert_eq!(bed.section_names().len(), round + 1);
    }
}

#[test]
fn a_section_can_be_renamed_to_its_own_name_in_another_case() {
    let bed = bed();
    let work = bed.section("work");
    bed.section("Home");
    assert_eq!(bed.store.rename_section(work, " WORK "), Ok(()));
    assert_eq!(bed.section_names(), ["WORK", "Home"]);
    for name in ["new", "home"] {
        let unknown = bed.store.rename_section(SectionId(99), name);
        assert_eq!(unknown, Err(SectionError::NotFound), "{name}");
    }
    assert_eq!(bed.section_names(), ["WORK", "Home"]);
}

#[test]
fn a_moved_section_leaves_a_dense_order() {
    let bed = bed();
    let gone = bed.section("gone");
    let [a, b, c, d] = ["a", "b", "c", "d"].map(|name| bed.section(name));
    assert_eq!(bed.store.delete_section(gone), Ok(()));
    for (moved, to, names) in [
        (a, 2, ["b", "c", "a", "d"]),
        (d, 0, ["d", "b", "c", "a"]),
        (b, 99, ["d", "c", "a", "b"]),
        (c, 1, ["d", "c", "a", "b"]),
        (b, 3, ["d", "c", "a", "b"]),
    ] {
        assert_eq!(bed.store.move_section(moved, to), Ok(()));
        assert_eq!(bed.section_names(), names, "{moved:?} to {to}");
        let places: Vec<i64> = bed
            .db()
            .prepare("SELECT sort_order FROM sections ORDER BY sort_order")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(places, [0, 1, 2, 3]);
    }
    let unknown = bed.store.move_section(gone, 0);
    assert_eq!(unknown, Err(SectionError::NotFound));
    bed.section("last");
    assert_eq!(bed.section_names(), ["d", "c", "a", "b", "last"]);
}

#[test]
fn an_item_is_in_one_section_or_in_none() {
    let bed = bed();
    let [work, home] = ["Work", "Home"].map(|name| bed.section(name));
    let [note, other] = ["note", "other"].map(|t| bed.insert(text(t)));
    assert_eq!(bed.section_of(note), None);
    for section in [Some(work), Some(home), None, Some(work)] {
        assert_eq!(bed.store.set_item_section(note, section), Ok(()));
        assert_eq!(bed.section_of(note), section);
        assert_eq!(bed.store.item_preview(note).unwrap().row.section, section);
    }
    for (item, section) in [
        (note, Some(SectionId(99))),
        (ItemId(99), Some(work)),
        (ItemId(99), None),
    ] {
        let refused = bed.store.set_item_section(item, section);
        assert_eq!(refused, Err(SectionError::NotFound), "{item:?} {section:?}");
    }
    assert_eq!(bed.section_of(note), Some(work));
    assert_eq!(bed.section_of(other), None);
}

#[test]
fn a_user_section_lists_only_its_rows() {
    let bed = bed();
    let [work, home, empty] = ["Work", "Home", "Empty"].map(|name| bed.section(name));
    let ids = ["red one", "blue two", "red three", "red four", "red five"]
        .map(|words| bed.insert(text(words)));
    for id in [ids[0], ids[1], ids[3]] {
        bed.put(id, work);
    }
    bed.put(ids[2], home);

    let asked = |after| query(Section::User(work), "", after, 2);
    let first = bed.store.page(&asked(None)).unwrap();
    let second = bed.store.page(&asked(first.next)).unwrap();
    let shown = |page: &ItemPage| page.rows.iter().map(|row| row.id).collect::<Vec<_>>();
    assert_eq!((shown(&first), first.total), (vec![ids[3], ids[1]], 3));
    assert_eq!((shown(&second), second.total), (vec![ids[0]], 3));
    assert_eq!(second.next, None);

    let found = bed.page(Section::User(work), "red");
    assert_eq!((shown(&found), found.total), (vec![ids[3], ids[0]], 2));
    for section in [empty, SectionId(99)] {
        let page = bed.page(Section::User(section), "");
        assert_eq!((page.rows.len(), page.total), (0, 0), "{section:?}");
    }
}

#[test]
fn a_deleted_section_leaves_its_items_to_normal_retention() {
    let bed = opened_bed();
    let work = bed.section("Work");
    let ids = ["a", "b", "c"].map(|name| bed.add_row(name, OLD, false, None));
    for id in ids {
        bed.put(id, work);
    }
    assert_eq!(bed.store.clean(Some(30)), Ok(0));
    assert_eq!(bed.store.delete_section(work), Ok(()));
    assert_eq!(bed.section_names(), [""; 0]);
    for id in ids {
        assert_eq!(bed.section_of(id), None);
    }
    assert_eq!(bed.store.clean(Some(30)), Ok(3));
    let again = bed.store.delete_section(work);
    assert_eq!(again, Err(SectionError::NotFound));
}

#[test]
fn an_item_in_a_section_is_not_removed_for_age() {
    let bed = opened_bed();
    let work = bed.section("Work");
    let in_section = bed.add_row("in section", OLD, false, Some(10));
    let pinned = bed.add_row("pinned", OLD, true, Some(10));
    bed.add_row("plain", OLD, false, Some(10));
    bed.put(in_section, work);
    assert_eq!(bed.store.clean(Some(30)), Ok(1));
    assert_eq!(bed.ids(Section::All, ""), [pinned, in_section]);
    assert_eq!(bed.files(), (2, 2));
}

#[test]
fn an_item_in_a_section_is_not_removed_for_the_item_cap() {
    let bed = opened_bed();
    let work = bed.section("Work");
    let in_section = bed.add_row("in section", 0, false, None);
    let oldest = bed.add_row("oldest", 0, false, None);
    bed.put(in_section, work);
    fill(&bed, false);
    let new = bed.insert(text("one more"));
    assert_eq!(bed.store.counts().unwrap().total, 5_000);
    assert_eq!(bed.ids(Section::All, "")[0], new);
    assert!(bed.store.content(in_section).is_ok());
    assert_eq!(bed.store.content(oldest), Err(HistoryError::NotFound));
}

#[test]
fn a_picture_in_a_section_is_not_removed_for_room() {
    let bed = opened_bed();
    let work = bed.section("Work");
    let in_section = bed.add_row("in section", 1, false, Some(100 * MB));
    let oldest = bed.add_row("oldest", 2, false, Some(60 * MB));
    let next = bed.add_row("next", 3, false, Some(1_740 * MB));
    bed.put(in_section, work);
    let new = bed.insert(with_png(picture(1, 8, 8), 200 * MB));
    assert_eq!(bed.ids(Section::All, ""), [new, next, in_section]);
    assert_eq!(bed.store.content(oldest), Err(HistoryError::NotFound));
    assert_eq!(bed.files(), (3, 3));
}

#[test]
fn a_clear_keeps_sections_and_their_items_only_if_asked() {
    let bed = bed();
    let [work, _empty] = ["Work", "Empty"].map(|name| bed.section(name));
    let in_section = bed.insert(picture(1, 8, 8));
    let pinned = bed.insert(text("pinned"));
    let both = bed.insert(text("both"));
    bed.insert(picture(2, 8, 8));
    for id in [in_section, both] {
        bed.put(id, work);
    }
    for id in [pinned, both] {
        bed.store.set_pinned(id, true).unwrap();
    }
    let counts = |total, pinned, kept| {
        Ok(Counts {
            total,
            pinned,
            kept,
            old_copy: false,
        })
    };
    assert_eq!(bed.store.counts(), counts(4, 2, 3));

    assert_eq!(bed.store.clear(true), Ok(()));
    assert_eq!(bed.ids(Section::All, ""), [both, pinned, in_section]);
    assert_eq!(bed.ids(Section::User(work), ""), [both, in_section]);
    assert_eq!(bed.files(), (1, 1));
    assert_eq!(bed.store.counts(), counts(3, 2, 3));

    assert_eq!(bed.store.clear(false), Ok(()));
    assert_eq!(bed.store.counts(), counts(0, 0, 0));
    assert_eq!(bed.files(), (0, 0));
    assert_eq!(bed.section_names(), ["Work", "Empty"]);
}

#[test]
fn a_bad_byte_in_a_section_name_is_shown_replaced() {
    let bed = opened_bed();
    let damaged = params![b"bad\xff".as_slice()];
    let sql = "INSERT INTO sections (name, created_at) VALUES (CAST(?1 AS TEXT), 0)";
    bed.db().execute(sql, damaged).unwrap();
    bed.section("good");
    assert_eq!(bed.section_names(), ["bad\u{fffd}", "good"]);
}

#[test]
fn a_section_prints_no_name() {
    let bed = bed();
    let (printed, trace) = capture_trace(|| {
        let created = bed.store.create_section(SENTINEL).unwrap();
        let taken = bed.store.create_section(SENTINEL).unwrap_err();
        bed.db().execute_batch("DROP TABLE sections").unwrap();
        let failed = bed.store.create_section(SENTINEL).unwrap_err();
        assert!(matches!(failed, SectionError::History(_)), "{failed:?}");
        format!("{created:?} {taken:?} {taken} {failed:?} {failed}")
    });
    assert!(!printed.contains(SENTINEL), "{printed}");
    assert!(!trace.text.contains(SENTINEL), "{}", trace.text);
}
