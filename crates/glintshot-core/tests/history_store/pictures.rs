use glintshot_core::history::limits::{ITEM_PREVIEW_MAX_CHARS, PICTURE_TEXT_MAX_BYTES};

use super::*;

#[cfg(test)]
impl Bed {
    fn read_as(&self, id: ItemId, text: &str) {
        let text = PictureText::Text(text.to_owned());
        assert_eq!(
            self.store.set_picture_text(id, self.store.resets(), &text),
            Ok(true)
        );
    }

    fn status(&self, id: ItemId) -> String {
        let sql = "SELECT ocr_status FROM items WHERE id = ?1";
        self.db().query_row(sql, [id.0], |row| row.get(0)).unwrap()
    }

    fn unread(&self, first: Option<ItemId>) -> Option<ItemId> {
        let (id, png) = self.store.next_unread(first).unwrap()?;
        assert_eq!(self.store.content(id).unwrap().png, Some(png));
        Some(id)
    }

    fn preview(&self, id: ItemId) -> ItemPreview {
        self.store.item_preview(id).unwrap()
    }

    fn add_unread(&self, name: &str, used_at: u64) -> ItemId {
        let id = self.add_row(name, used_at, false, Some(5));
        let sql = "UPDATE items SET ocr_status = 'pending' WHERE id = ?1";
        assert_eq!(self.db().execute(sql, [id.0]), Ok(1));
        id
    }
}

#[test]
fn unread_pictures_come_newest_first() {
    let bed = bed();
    let [a, b, c] = [1, 2, 3].map(|shade| bed.insert(picture(shade, 8, 8)));
    bed.insert(text("newest, not a picture"));
    assert_eq!(bed.unread(None), Some(c));
    assert_eq!(bed.unread(Some(a)), Some(a));
    bed.read_as(a, "read");
    assert_eq!(bed.unread(Some(a)), Some(c));
    bed.store.delete(c).unwrap();
    assert_eq!(bed.unread(Some(c)), Some(b));
    bed.read_as(b, "read");
    assert_eq!(bed.unread(None), None);
}

#[test]
fn unread_pictures_without_a_file_fail_50_at_a_time() {
    let bed = opened_bed();
    let readable = bed.add_unread("readable", NOW);
    let lost: Vec<ItemId> = (1..=60)
        .map(|n| {
            let id = bed.add_unread(&format!("lost{n}"), NOW + n);
            fs::remove_file(bed.paths.images.join(format!("lost{n}.png"))).unwrap();
            id
        })
        .collect();
    let failed = || {
        lost.iter()
            .filter(|id| bed.status(**id) == "failed")
            .count()
    };

    assert_eq!(bed.unread(None), None);
    assert_eq!(failed(), 50);
    assert_eq!(bed.status(lost[9]), "pending");
    assert_eq!(bed.unread(None), Some(readable));
    assert_eq!(failed(), 60);
}

#[test]
fn an_unread_picture_that_cannot_be_opened_now_stays_unread_and_blocks_no_other() {
    let bed = bed_on(TestFs::gated(|op, path| {
        if op == "read" && path.ends_with("images/locked.png") {
            return Err(FsError::PermissionDenied);
        }
        Ok(())
    }));
    bed.store.counts().unwrap();
    let older = bed.add_unread("older", NOW);
    let locked = bed.add_unread("locked", NOW + 1);
    assert_eq!(bed.unread(None), Some(older));
    bed.read_as(older, "read");
    let refused = Err(HistoryError::Fs(FsError::PermissionDenied));
    assert_eq!(bed.store.next_unread(None), refused);
    assert_eq!(bed.status(locked), "pending");
}

#[test]
fn picture_text_is_found_next_to_the_words_of_the_row() {
    let bed = bed();
    let mut shot = picture(1, 8, 8);
    shot.source = app("Safari");
    let id = bed.insert(shot);
    bed.db()
        .execute("UPDATE items SET text = 'caption' WHERE id = ?1", [id.0])
        .unwrap();

    bed.read_as(id, "lantern");
    bed.read_as(id, "İstanbul");
    for typed in ["istanbul", "ISTANBUL", "caption", "safari"] {
        assert_eq!(bed.ids(Section::All, typed), [id], "{typed}");
    }
    assert_eq!(bed.page(Section::All, "lantern").total, 0);
    assert_eq!(bed.indexed_rows(), 1);
}

#[test]
fn picture_text_states() {
    let lantern = || Some("lantern".to_owned());
    for (read, status, state, kept) in [
        (
            PictureText::Text("lantern".to_owned()),
            "done",
            OcrState::Done(lantern()),
            lantern(),
        ),
        (PictureText::Empty, "done", OcrState::Done(None), None),
        (PictureText::Hidden, "skipped", OcrState::Skipped, None),
        (PictureText::Failed, "failed", OcrState::Failed, None),
    ] {
        let bed = bed();
        let mut shot = picture(1, 8, 8);
        shot.source = app("Safari");
        let id = bed.insert(shot);
        assert_eq!(bed.preview(id).ocr, OcrState::Pending);
        bed.read_as(id, "lantern");
        assert_eq!(
            bed.store.set_picture_text(id, bed.store.resets(), &read),
            Ok(true)
        );
        assert_eq!(bed.status(id), status);
        assert_eq!(bed.preview(id).ocr, state, "{status}");
        assert_eq!(bed.store.picture_text(id), Ok(kept.clone()), "{status}");
        let hits = bed.page(Section::All, "lantern").total;
        assert_eq!(hits, u64::from(kept.is_some()), "{status}");
        assert_eq!(bed.ids(Section::All, "safari"), [id], "{status}");

        bed.store.delete(id).unwrap();
        assert_eq!(
            bed.store.set_picture_text(id, bed.store.resets(), &read),
            Ok(false),
            "{status}"
        );
        assert_eq!(bed.indexed_rows(), 0, "{status}");
    }
}

#[test]
fn the_text_of_a_sensitive_picture_is_not_stored() {
    let bed = bed();
    let id = bed.insert(picture(1, 8, 8));
    bed.db()
        .execute_batch("UPDATE items SET is_sensitive = 1; DELETE FROM items_fts;")
        .unwrap();
    bed.read_as(id, "lantern");
    assert_eq!(bed.status(id), "skipped");
    assert_eq!(bed.store.picture_text(id), Ok(None));
    assert_eq!(bed.indexed_rows(), 0);
}

#[test]
fn long_picture_text_is_cut_at_a_character() {
    let bed = bed();
    let id = bed.insert(picture(1, 8, 8));
    let whole = "ş".repeat(PICTURE_TEXT_MAX_BYTES / 2);
    bed.read_as(id, &whole);
    assert_eq!(bed.store.picture_text(id), Ok(Some(whole)));
    bed.read_as(id, &format!("x{}", "ş".repeat(150_000)));
    let cut = bed.store.picture_text(id).unwrap().unwrap();
    assert_eq!(cut.len(), PICTURE_TEXT_MAX_BYTES - 1);
    assert!(cut.ends_with('ş'));
}

#[test]
fn preview_of_a_text() {
    let bed = bed();
    let whole = "ş".repeat(ITEM_PREVIEW_MAX_CHARS);
    for (stored, is_cut) in [(whole.clone(), false), (format!("{whole}x"), true)] {
        let id = bed.insert(text(&stored));
        let created_at = bed.clock.unix_ms();
        bed.clock.advance(5);
        bed.store.touch(id).unwrap();
        let expected = ItemPreview {
            row: bed.page(Section::All, "").rows.remove(0),
            created_at,
            text: Some(whole.clone()),
            text_cut: is_cut,
            ocr: OcrState::None,
            scale: None,
        };
        assert!(bed.preview(id) == expected, "cut {is_cut}");
    }

    let id = bed.insert(text("note"));
    let damaged = params![b"/bad\xff".as_slice(), id.0];
    bed.db()
        .execute(
            "UPDATE items SET text = CAST(?1 AS TEXT) WHERE id = ?2",
            damaged,
        )
        .unwrap();
    assert_eq!(bed.preview(id).text.as_deref(), Some("/bad\u{fffd}"));
}

#[test]
fn preview_of_a_picture() {
    let bed = bed();
    let mut shot = picture(1, 12, 8);
    shot.scale = Some(2.0);
    let id = bed.insert(shot);
    let preview = bed.preview(id);
    assert_eq!((preview.row.width, preview.row.height), (Some(12), Some(8)));
    assert_eq!((preview.text, preview.scale), (None, Some(2.0)));

    let whole = "ş".repeat(ITEM_PREVIEW_MAX_CHARS);
    let longer = format!("{whole}x");
    bed.read_as(id, &longer);
    assert!(bed.preview(id).ocr == OcrState::Done(Some(whole)));
    assert!(bed.store.picture_text(id) == Ok(Some(longer)));
}

#[test]
fn the_image_of_an_item() {
    let bed = bed();
    let id = bed.insert(picture(1, 12, 8));
    let png = bed.store.content(id).unwrap().png.unwrap();
    assert!(bed.store.image(id) == Ok(png));
    let note = bed.insert(text("no image"));
    assert_eq!(bed.store.image(note), Err(HistoryError::NotFound));
    fs::remove_file(bed.paths.images.join(&names(&bed.paths.images)[0])).unwrap();
    assert_eq!(bed.store.image(id), Err(HistoryError::NotFound));
}

#[test]
fn an_unknown_item_is_not_found() {
    let bed = bed();
    let unknown = ItemId(7);
    assert_eq!(bed.store.item_preview(unknown), Err(HistoryError::NotFound));
    assert_eq!(bed.store.picture_text(unknown), Err(HistoryError::NotFound));
    assert_eq!(bed.store.image(unknown), Err(HistoryError::NotFound));
}

#[test]
fn only_a_real_scale_is_stored_and_a_second_copy_keeps_it() {
    let bed = bed();
    for (shade, given, stored) in [
        (1, Some(2.0), Some(2.0)),
        (2, None, None),
        (3, Some(f64::NAN), None),
        (4, Some(f64::INFINITY), None),
        (5, Some(0.0), None),
        (6, Some(-1.5), None),
    ] {
        let mut shot = picture(shade, 8, 8);
        shot.scale = given;
        let id = bed.insert(shot);
        assert_eq!(bed.preview(id).scale, stored, "{given:?}");
        let again = bed.store.record(picture(shade, 8, 8));
        assert_eq!(again, Ok(Recorded::Bumped(id)));
        assert_eq!(bed.preview(id).scale, stored, "{given:?} again");
    }
}
