use rusqlite::{Connection, params};

use crate::history::limits::{MAX_SECTIONS, SECTION_NAME_MAX_CHARS};
use crate::history::{ItemId, fold};

use super::HistoryStore;
use super::model::{HistoryError, SectionError, SectionId, UserSection};
use super::query::{self, Sql, to_db};

type Checked<T> = Result<T, SectionError>;

impl HistoryStore {
    pub fn sections(&self) -> Result<Vec<UserSection>, HistoryError> {
        self.read(all)
    }

    pub fn create_section(&self, name: &str) -> Result<UserSection, SectionError> {
        let name = valid_name(name)?;
        let now = self.clock.unix_ms();
        self.write(|tx| create(tx, name, now))?
    }

    pub fn rename_section(&self, id: SectionId, name: &str) -> Result<(), SectionError> {
        let name = valid_name(name)?;
        self.write(|tx| rename(tx, id, name))?
    }

    pub fn delete_section(&self, id: SectionId) -> Result<(), SectionError> {
        found(self.write(|tx| delete(tx, id))?)
    }

    pub fn move_section(&self, id: SectionId, to: usize) -> Result<(), SectionError> {
        found(self.write(|tx| move_to(tx, id, to))?)
    }

    pub fn set_item_section(
        &self,
        item: ItemId,
        section: Option<SectionId>,
    ) -> Result<(), SectionError> {
        found(self.write(|tx| put(tx, item, section))?)
    }
}

fn found(changed: bool) -> Checked<()> {
    changed.then_some(()).ok_or(SectionError::NotFound)
}

fn valid_name(typed: &str) -> Checked<&str> {
    let name = typed.trim();
    let length = name.chars().count();
    let is_valid =
        (1..=SECTION_NAME_MAX_CHARS).contains(&length) && !name.contains(char::is_control);
    is_valid.then_some(name).ok_or(SectionError::NameInvalid)
}

fn is_taken<'a>(name: &str, mut others: impl Iterator<Item = &'a UserSection>) -> bool {
    let folded = fold(name);
    others.any(|other| fold(&other.name) == folded)
}

pub(super) fn all(db: &Connection) -> Sql<Vec<UserSection>> {
    db.prepare_cached("SELECT id, name FROM sections ORDER BY sort_order, id")?
        .query_map([], |row| {
            Ok(UserSection {
                id: SectionId(row.get(0)?),
                name: query::lossy(row, 1)?.unwrap_or_default(),
            })
        })?
        .collect()
}

fn create(tx: &Connection, name: &str, now: u64) -> Sql<Checked<UserSection>> {
    let sections = all(tx)?;
    if is_taken(name, sections.iter()) {
        return Ok(Err(SectionError::NameTaken));
    }
    if sections.len() >= MAX_SECTIONS {
        return Ok(Err(SectionError::TooMany));
    }
    tx.prepare_cached(
        "INSERT INTO sections (name, sort_order, created_at)
         VALUES (?1, (SELECT coalesce(max(sort_order) + 1, 0) FROM sections), ?2)",
    )?
    .execute(params![name, to_db(now)])?;
    Ok(Ok(UserSection {
        id: SectionId(tx.last_insert_rowid()),
        name: name.to_owned(),
    }))
}

fn rename(tx: &Connection, id: SectionId, name: &str) -> Sql<Checked<()>> {
    let sections = all(tx)?;
    if !sections.iter().any(|section| section.id == id) {
        return Ok(Err(SectionError::NotFound));
    }
    if is_taken(name, sections.iter().filter(|other| other.id != id)) {
        return Ok(Err(SectionError::NameTaken));
    }
    tx.prepare_cached("UPDATE sections SET name = ?2 WHERE id = ?1")?
        .execute(params![id.0, name])?;
    Ok(Ok(()))
}

fn delete(tx: &Connection, id: SectionId) -> Sql<bool> {
    let changed = tx
        .prepare_cached("DELETE FROM sections WHERE id = ?1")?
        .execute([id.0])?;
    Ok(changed > 0)
}

fn move_to(tx: &Connection, id: SectionId, to: usize) -> Sql<bool> {
    let mut order: Vec<i64> = all(tx)?.iter().map(|section| section.id.0).collect();
    let Some(from) = order.iter().position(|other| *other == id.0) else {
        return Ok(false);
    };
    order.remove(from);
    order.insert(to.min(order.len()), id.0);
    tx.prepare_cached(
        "UPDATE sections SET sort_order = place.key
         FROM json_each(?1) AS place WHERE place.value = sections.id",
    )?
    .execute([query::json_list(order)])?;
    Ok(true)
}

fn put(tx: &Connection, item: ItemId, section: Option<SectionId>) -> Sql<bool> {
    let changed = tx
        .prepare_cached(
            "UPDATE items SET section_id = ?2
             WHERE id = ?1 AND (?2 IS NULL OR EXISTS (SELECT 1 FROM sections WHERE id = ?2))",
        )?
        .execute(params![item.0, section.map(|section| section.0)])?;
    Ok(changed > 0)
}
