use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde::Deserialize;

use crate::app_state::SavedFile;
use crate::capture::export::{ExportError, MAX_EXPORT_DIM, MAX_FINISH_META_BYTES};
use crate::geometry::PhysSize;
use crate::image_ops::check_pixel_budget;
use crate::shots::{EditorId, Shot, ShotId};

pub const MAX_EDITORS: usize = 4;

#[derive(Clone, PartialEq)]
pub struct EditorEntry {
    pub id: EditorId,
    pub shot: ShotId,
    pub size: PhysSize,
    pub scale: f64,
    pub title: String,
    pub saved: Option<SavedFile>,
    pub dirty: bool,
    pub revision: u64,
    pub opened_seq: u64,
}

impl fmt::Debug for EditorEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EditorEntry")
            .field("id", &self.id)
            .field("shot", &self.shot)
            .field("size", &self.size)
            .field("scale", &self.scale)
            .field("title_len", &self.title.len())
            .field("has_saved", &self.saved.is_some())
            .field("dirty", &self.dirty)
            .field("revision", &self.revision)
            .field("opened_seq", &self.opened_seq)
            .finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenDecision {
    Open(EditorId),
    FocusSame(EditorId),
    FocusOther(EditorId),
    Refuse,
}

#[derive(Debug, PartialEq)]
pub enum CloseDecision {
    Close,
    Prompt(PromptGuard),
    Busy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseChoice {
    Save,
    Discard,
    Cancel,
}

#[derive(Debug, PartialEq)]
pub enum QuitDecision {
    Exit,
    Prompt { dirty: usize, guard: PromptGuard },
    Busy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PromptOwner {
    Editor(EditorId),
    Quit,
}

pub struct PromptGuard {
    registry: Arc<EditorRegistry>,
    owner: PromptOwner,
}

impl fmt::Debug for PromptGuard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PromptGuard")
            .field("owner", &self.owner)
            .finish()
    }
}

impl PartialEq for PromptGuard {
    fn eq(&self, other: &Self) -> bool {
        self.owner == other.owner && Arc::ptr_eq(&self.registry, &other.registry)
    }
}

impl Drop for PromptGuard {
    fn drop(&mut self) {
        let mut state = self.registry.lock();
        match self.owner {
            PromptOwner::Quit => state.quit_prompt_counted = None,
            PromptOwner::Editor(id) => {
                if let Some(slot) = state.slot(id) {
                    slot.prompt_open = false;
                }
            }
        }
    }
}

#[derive(Debug)]
struct Slot {
    entry: EditorEntry,
    prompt_open: bool,
    saved_revision: Option<u64>,
}

#[derive(Debug, Default)]
struct RegistryState {
    slots: Vec<Slot>,
    last_id: u32,
    last_seq: u64,
    quit_prompt_counted: Option<Vec<EditorId>>,
}

impl RegistryState {
    fn slot(&mut self, id: EditorId) -> Option<&mut Slot> {
        self.slots.iter_mut().find(|slot| slot.entry.id == id)
    }
}

#[derive(Debug, Default)]
pub struct EditorRegistry {
    state: Mutex<RegistryState>,
}

impl EditorRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> MutexGuard<'_, RegistryState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn open(&self, shot: &Shot, title: String, saved: Option<SavedFile>) -> OpenDecision {
        let mut state = self.lock();
        if let Some(same) = state.slots.iter().find(|slot| slot.entry.shot == shot.id) {
            return OpenDecision::FocusSame(same.entry.id);
        }
        if state.slots.len() >= MAX_EDITORS {
            return state
                .slots
                .iter()
                .filter(|slot| !slot.entry.dirty)
                .min_by_key(|slot| slot.entry.opened_seq)
                .map_or(OpenDecision::Refuse, |slot| {
                    OpenDecision::FocusOther(slot.entry.id)
                });
        }
        state.last_id = state.last_id.saturating_add(1);
        state.last_seq = state.last_seq.saturating_add(1);
        let id = EditorId(state.last_id);
        let entry = EditorEntry {
            id,
            shot: shot.id,
            size: PhysSize {
                width: shot.width,
                height: shot.height,
            },
            scale: shot.scale,
            title,
            saved,
            dirty: false,
            revision: 0,
            opened_seq: state.last_seq,
        };
        state.slots.push(Slot {
            entry,
            prompt_open: false,
            saved_revision: None,
        });
        OpenDecision::Open(id)
    }

    pub fn get(&self, id: EditorId) -> Option<EditorEntry> {
        self.lock().slot(id).map(|slot| slot.entry.clone())
    }

    pub fn any_dirty(&self) -> bool {
        self.lock().slots.iter().any(|slot| slot.entry.dirty)
    }

    pub fn has_unconfirmed_changes(&self) -> bool {
        let state = self.lock();
        let counted = state.quit_prompt_counted.as_deref().unwrap_or_default();
        state
            .slots
            .iter()
            .any(|slot| slot.entry.dirty && !counted.contains(&slot.entry.id))
    }

    pub fn page_opened(&self, id: EditorId) -> Option<EditorEntry> {
        let mut state = self.lock();
        let slot = state.slot(id)?;
        slot.entry.revision = 0;
        slot.entry.dirty = false;
        Some(slot.entry.clone())
    }

    pub fn set_dirty(&self, id: EditorId, revision: u64, dirty: bool) -> bool {
        let mut state = self.lock();
        let Some(slot) = state.slot(id) else {
            return false;
        };
        if revision < slot.entry.revision {
            return false;
        }
        slot.entry.revision = revision;
        slot.entry.dirty = dirty;
        true
    }

    pub fn mark_saved(&self, id: EditorId, revision: u64, file: SavedFile) -> bool {
        let mut state = self.lock();
        let Some(slot) = state.slot(id) else {
            return false;
        };
        if slot.saved_revision.is_none_or(|saved| saved <= revision) {
            slot.saved_revision = Some(revision);
            if let Some(name) = file.path.file_name() {
                slot.entry.title = name.to_string_lossy().into_owned();
            }
            slot.entry.saved = Some(file);
        }
        let is_current = revision == slot.entry.revision;
        if is_current {
            slot.entry.dirty = false;
        }
        is_current
    }

    pub fn request_close(self: &Arc<Self>, id: EditorId) -> CloseDecision {
        let mut state = self.lock();
        let Some(slot) = state.slot(id) else {
            return CloseDecision::Close;
        };
        if slot.prompt_open {
            return CloseDecision::Busy;
        }
        if !slot.entry.dirty {
            return CloseDecision::Close;
        }
        slot.prompt_open = true;
        CloseDecision::Prompt(PromptGuard {
            registry: Arc::clone(self),
            owner: PromptOwner::Editor(id),
        })
    }

    pub fn remove(&self, id: EditorId) -> Option<EditorEntry> {
        let mut state = self.lock();
        let index = state.slots.iter().position(|slot| slot.entry.id == id)?;
        Some(state.slots.remove(index).entry)
    }

    pub fn request_quit(self: &Arc<Self>) -> QuitDecision {
        let mut state = self.lock();
        if state.quit_prompt_counted.is_some() {
            return QuitDecision::Busy;
        }
        let counted: Vec<EditorId> = state
            .slots
            .iter()
            .filter(|slot| slot.entry.dirty)
            .map(|slot| slot.entry.id)
            .collect();
        if counted.is_empty() {
            return QuitDecision::Exit;
        }
        let dirty = counted.len();
        state.quit_prompt_counted = Some(counted);
        QuitDecision::Prompt {
            dirty,
            guard: PromptGuard {
                registry: Arc::clone(self),
                owner: PromptOwner::Quit,
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EditorExportAction {
    Copy,
    Save,
    SaveAs,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct EditorExportMeta {
    pub width: u32,
    pub height: u32,
    pub scale: f64,
    pub revision: u64,
    pub action: EditorExportAction,
    pub then_close: bool,
}

pub fn parse_editor_export(header: &str, body_len: usize) -> Result<EditorExportMeta, ExportError> {
    if header.len() > MAX_FINISH_META_BYTES {
        return Err(ExportError::InvalidMeta);
    }
    let meta: EditorExportMeta =
        serde_json::from_str(header).map_err(|_| ExportError::InvalidMeta)?;
    let in_range = |side: u32| (1..=MAX_EXPORT_DIM).contains(&side);
    if !in_range(meta.width) || !in_range(meta.height) {
        return Err(ExportError::DimensionsOutOfRange {
            width: meta.width,
            height: meta.height,
        });
    }
    let expected = meta.width as usize * meta.height as usize * 4;
    if body_len != expected {
        return Err(ExportError::LengthMismatch {
            expected,
            actual: body_len,
        });
    }
    Ok(meta)
}

pub fn validate_editor_export(
    meta: &EditorExportMeta,
    entry: &EditorEntry,
) -> Result<(), ExportError> {
    if meta.width > entry.size.width || meta.height > entry.size.height {
        return Err(ExportError::LargerThanSource);
    }
    if (meta.scale - entry.scale).abs() > f64::EPSILON {
        return Err(ExportError::ScaleMismatch);
    }
    check_pixel_budget(u64::from(meta.width) * u64::from(meta.height))
        .map_err(|_| ExportError::OverPixelBudget)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::{Arc, Barrier};

    use super::*;
    use crate::fs_port::FileStamp;
    use crate::shots::{ShotInit, ShotSource};

    fn shot(id: u64) -> Shot {
        Shot::new(ShotInit {
            id: ShotId(id),
            width: 40,
            height: 30,
            monitor: None,
            created_unix_ms: 0,
            source_app: None,
            source: ShotSource::Area,
            scale: 2.0,
            place: None,
            rgba: vec![0; 4_800],
            png: Vec::new(),
        })
    }

    fn file(name: &str) -> SavedFile {
        SavedFile {
            path: PathBuf::from("/pictures").join(name),
            stamp: FileStamp {
                len: 1,
                modified_unix_ms: 2,
            },
        }
    }

    fn registry() -> Arc<EditorRegistry> {
        Arc::new(EditorRegistry::new())
    }

    fn opened(registry: &EditorRegistry, shot_id: u64) -> EditorId {
        match registry.open(&shot(shot_id), format!("shot {shot_id}"), None) {
            OpenDecision::Open(id) => id,
            other => panic!("expected a new editor, got {other:?}"),
        }
    }

    fn dirty_editor(registry: &EditorRegistry, shot_id: u64) -> EditorId {
        let id = opened(registry, shot_id);
        assert!(registry.set_dirty(id, 1, true));
        id
    }

    fn entry(registry: &EditorRegistry, id: EditorId) -> EditorEntry {
        registry.get(id).unwrap()
    }

    #[test]
    fn a_new_editor_is_clean_and_takes_its_data_from_the_shot() {
        let registry = registry();
        let decision = registry.open(&shot(7), "first.png".to_owned(), Some(file("first.png")));
        assert_eq!(decision, OpenDecision::Open(EditorId(1)));
        let entry = entry(&registry, EditorId(1));
        assert_eq!(entry.id, EditorId(1));
        assert_eq!(entry.shot, ShotId(7));
        assert_eq!(
            entry.size,
            PhysSize {
                width: 40,
                height: 30
            }
        );
        assert!((entry.scale - 2.0).abs() < f64::EPSILON);
        assert_eq!(entry.title, "first.png");
        assert_eq!(entry.saved, Some(file("first.png")));
        assert!(!entry.dirty);
        assert_eq!(entry.revision, 0);
        assert!(!registry.any_dirty());
        assert_eq!(opened(&registry, 8), EditorId(2));
        assert!(entry.opened_seq < registry.get(EditorId(2)).unwrap().opened_seq);
        assert_eq!(registry.get(EditorId(3)), None);
    }

    #[test]
    fn a_second_edit_of_the_same_shot_focuses_its_editor() {
        let registry = registry();
        let id = opened(&registry, 7);
        assert_eq!(
            registry.open(&shot(7), "again".to_owned(), None),
            OpenDecision::FocusSame(id)
        );
        assert_eq!(entry(&registry, id).title, "shot 7");
    }

    #[test]
    fn the_fifth_editor_focuses_the_oldest_clean_one_or_is_refused() {
        let registry = registry();
        let ids: Vec<EditorId> = (1..=4).map(|shot| opened(&registry, shot)).collect();
        assert_eq!(ids.len(), MAX_EDITORS);
        let fifth = || registry.open(&shot(5), "fifth".to_owned(), None);
        assert_eq!(fifth(), OpenDecision::FocusOther(ids[0]));
        assert!(registry.set_dirty(ids[0], 1, true));
        assert_eq!(fifth(), OpenDecision::FocusOther(ids[1]));
        for id in &ids[1..] {
            assert!(registry.set_dirty(*id, 1, true));
        }
        assert_eq!(fifth(), OpenDecision::Refuse);
        assert_eq!(
            registry.open(&shot(2), "same".to_owned(), None),
            OpenDecision::FocusSame(ids[1])
        );
        assert!(registry.remove(ids[2]).is_some());
        assert_eq!(fifth(), OpenDecision::Open(EditorId(5)));
    }

    #[test]
    fn set_dirty_ignores_a_revision_below_the_stored_one() {
        let registry = registry();
        let id = opened(&registry, 1);
        assert!(registry.set_dirty(id, 5, true));
        assert!(!registry.set_dirty(id, 4, false));
        let stored = entry(&registry, id);
        assert!(stored.dirty);
        assert_eq!(stored.revision, 5);
        assert!(registry.any_dirty());
        assert!(registry.set_dirty(id, 5, false));
        assert!(!registry.any_dirty());
        assert!(!registry.set_dirty(EditorId(99), 9, true));
    }

    #[test]
    fn concurrent_reports_end_with_the_highest_revision() {
        let registry = registry();
        let id = opened(&registry, 1);
        let barrier = Arc::new(Barrier::new(8));
        let reporters: Vec<_> = (1..=8u64)
            .map(|revision| {
                let registry = Arc::clone(&registry);
                let barrier = Arc::clone(&barrier);
                std::thread::spawn(move || {
                    barrier.wait();
                    registry.set_dirty(id, revision, revision % 2 == 0)
                })
            })
            .collect();
        for reporter in reporters {
            reporter.join().unwrap();
        }
        let stored = entry(&registry, id);
        assert_eq!(stored.revision, 8);
        assert!(stored.dirty);
    }

    #[test]
    fn a_new_page_starts_at_revision_0_and_clean() {
        let registry = registry();
        let id = opened(&registry, 1);
        assert!(registry.set_dirty(id, 6, true));
        let fresh = registry.page_opened(id).unwrap();
        assert_eq!((fresh.revision, fresh.dirty), (0, false));
        assert_eq!(entry(&registry, id), fresh);
        assert!(registry.set_dirty(id, 1, true));
        assert_eq!(registry.page_opened(EditorId(99)), None);
    }

    #[test]
    fn mark_saved_with_older_revision_stays_dirty() {
        let registry = registry();
        let id = opened(&registry, 1);
        assert!(registry.set_dirty(id, 3, true));
        assert!(!registry.mark_saved(id, 2, file("old.png")));
        let stored = entry(&registry, id);
        assert!(stored.dirty);
        assert_eq!(stored.saved, Some(file("old.png")));
        assert_eq!(stored.title, "old.png");
        assert!(registry.mark_saved(id, 3, file("new.png")));
        let stored = entry(&registry, id);
        assert!(!stored.dirty);
        assert_eq!(stored.saved, Some(file("new.png")));
        assert_eq!(stored.title, "new.png");
        assert!(!registry.mark_saved(EditorId(99), 3, file("x.png")));
    }

    #[test]
    fn an_older_save_that_ends_late_keeps_the_newer_file() {
        let registry = registry();
        let id = opened(&registry, 1);
        assert!(registry.set_dirty(id, 3, true));
        assert!(registry.mark_saved(id, 3, file("new.png")));
        assert!(!registry.mark_saved(id, 2, file("old.png")));
        let stored = entry(&registry, id);
        assert_eq!(stored.saved, Some(file("new.png")));
        assert_eq!(stored.title, "new.png");
        assert!(!stored.dirty);
    }

    #[test]
    fn an_edit_after_a_save_is_dirty_again() {
        let registry = registry();
        let id = opened(&registry, 1);
        assert!(registry.set_dirty(id, 1, true));
        assert!(registry.mark_saved(id, 1, file("a.png")));
        assert!(registry.set_dirty(id, 2, true));
        assert!(registry.any_dirty());
        assert!(registry.set_dirty(id, 3, false));
        assert!(!registry.any_dirty());
    }

    #[test]
    fn close_is_free_for_a_clean_editor_and_prompts_once_for_a_dirty_one() {
        let registry = registry();
        let clean = opened(&registry, 1);
        assert_eq!(registry.request_close(clean), CloseDecision::Close);
        assert_eq!(registry.request_close(EditorId(99)), CloseDecision::Close);
        let dirty = dirty_editor(&registry, 2);
        let first = registry.request_close(dirty);
        assert!(matches!(first, CloseDecision::Prompt(_)), "{first:?}");
        assert_eq!(registry.request_close(dirty), CloseDecision::Busy);
        assert_eq!(registry.request_close(clean), CloseDecision::Close);
        drop(first);
        let again = registry.request_close(dirty);
        assert!(matches!(again, CloseDecision::Prompt(_)), "{again:?}");
    }

    #[test]
    fn an_editor_that_was_saved_behind_its_prompt_stays_busy_until_the_prompt_ends() {
        let registry = registry();
        let id = dirty_editor(&registry, 1);
        let prompt = registry.request_close(id);
        assert!(registry.mark_saved(id, 1, file("a.png")));
        assert_eq!(registry.request_close(id), CloseDecision::Busy);
        drop(prompt);
        assert_eq!(registry.request_close(id), CloseDecision::Close);
    }

    #[test]
    fn panicking_prompt_releases_busy() {
        let registry = registry();
        let id = dirty_editor(&registry, 1);
        let CloseDecision::Prompt(close_guard) = registry.request_close(id) else {
            panic!("expected a close prompt");
        };
        let QuitDecision::Prompt {
            guard: quit_guard, ..
        } = registry.request_quit()
        else {
            panic!("expected a quit prompt");
        };
        let job = std::thread::spawn(move || {
            let _held = (close_guard, quit_guard);
            panic!("dialog failed");
        });
        assert!(job.join().is_err());
        assert!(entry(&registry, id).dirty);
        assert!(matches!(
            registry.request_close(id),
            CloseDecision::Prompt(_)
        ));
        assert!(matches!(
            registry.request_quit(),
            QuitDecision::Prompt { dirty: 1, .. }
        ));
    }

    #[test]
    fn quit_works_while_close_prompt_is_open() {
        let registry = registry();
        let id = dirty_editor(&registry, 1);
        let close_prompt = registry.request_close(id);
        assert!(matches!(close_prompt, CloseDecision::Prompt(_)));
        let quit_prompt = registry.request_quit();
        assert!(
            matches!(quit_prompt, QuitDecision::Prompt { dirty: 1, .. }),
            "{quit_prompt:?}"
        );
        assert_eq!(registry.request_quit(), QuitDecision::Busy);
        assert_eq!(registry.request_close(id), CloseDecision::Busy);
        drop(quit_prompt);
        assert!(matches!(
            registry.request_quit(),
            QuitDecision::Prompt { dirty: 1, .. }
        ));
    }

    #[test]
    fn quit_prompts_once_with_the_number_of_dirty_editors() {
        let registry = registry();
        assert_eq!(registry.request_quit(), QuitDecision::Exit);
        dirty_editor(&registry, 1);
        dirty_editor(&registry, 2);
        opened(&registry, 3);
        let prompt = registry.request_quit();
        assert!(
            matches!(prompt, QuitDecision::Prompt { dirty: 2, .. }),
            "{prompt:?}"
        );
        assert_eq!(registry.request_quit(), QuitDecision::Busy);
    }

    #[test]
    fn only_changes_that_the_open_quit_prompt_did_not_count_are_unconfirmed() {
        let registry = registry();
        assert!(!registry.has_unconfirmed_changes());
        let counted = dirty_editor(&registry, 1);
        let late = opened(&registry, 2);
        assert!(registry.has_unconfirmed_changes());
        let prompt = registry.request_quit();
        assert!(registry.set_dirty(counted, 9, true));
        assert!(!registry.has_unconfirmed_changes());
        assert!(registry.set_dirty(late, 1, true));
        assert!(registry.has_unconfirmed_changes());
        assert!(registry.set_dirty(late, 2, false));
        assert!(!registry.has_unconfirmed_changes());
        drop(prompt);
        assert!(registry.has_unconfirmed_changes());
    }

    #[test]
    fn a_removed_editor_is_gone_and_its_prompt_guard_ends_quietly() {
        let registry = registry();
        let id = dirty_editor(&registry, 1);
        let prompt = registry.request_close(id);
        let removed = registry.remove(id).unwrap();
        assert_eq!(removed.id, id);
        assert_eq!(registry.get(id), None);
        assert_eq!(registry.remove(id), None);
        assert!(!registry.any_dirty());
        drop(prompt);
        assert_eq!(registry.request_quit(), QuitDecision::Exit);
        assert_eq!(opened(&registry, 1), EditorId(2));
    }

    #[test]
    fn debug_output_hides_the_title_and_the_saved_path() {
        let registry = registry();
        let sentinel = "SENTINEL-7f3a";
        registry.open(&shot(1), sentinel.to_owned(), Some(file(sentinel)));
        let entry = entry(&registry, EditorId(1));
        let printed = format!("{entry:?} {entry:#?}");
        assert!(!printed.contains(sentinel), "{printed}");
        assert!(printed.contains("revision"), "{printed}");
    }

    fn header(width: u32, height: u32) -> String {
        format!(
            r#"{{"width":{width},"height":{height},"scale":2,"revision":3,"action":"saveAs","thenClose":true}}"#
        )
    }

    #[test]
    fn parse_editor_export_reads_the_header() {
        let meta = parse_editor_export(&header(2, 1), 8).unwrap();
        assert_eq!(
            meta,
            EditorExportMeta {
                width: 2,
                height: 1,
                scale: 2.0,
                revision: 3,
                action: EditorExportAction::SaveAs,
                then_close: true,
            }
        );
        for (name, action) in [
            ("copy", EditorExportAction::Copy),
            ("save", EditorExportAction::Save),
        ] {
            let header = header(2, 1).replace("saveAs", name);
            assert_eq!(parse_editor_export(&header, 8).unwrap().action, action);
        }
    }

    #[test]
    fn parse_editor_export_refuses_bad_headers_and_bodies() {
        let valid = header(2, 1);
        let padded = format!("{}{}", valid, " ".repeat(1_025 - valid.len()));
        assert_eq!(padded.len(), 1_025);
        let cases = [
            (padded, 8, ExportError::InvalidMeta),
            (String::new(), 8, ExportError::InvalidMeta),
            (
                valid.replace("\"thenClose\"", "\"extra\":1,\"thenClose\""),
                8,
                ExportError::InvalidMeta,
            ),
            (valid.replace("saveAs", "pin"), 8, ExportError::InvalidMeta),
            (
                valid.replace("\"revision\":3", "\"revision\":-1"),
                8,
                ExportError::InvalidMeta,
            ),
            (
                valid.replace("\"revision\":3", "\"revision\":1.5"),
                8,
                ExportError::InvalidMeta,
            ),
            (
                valid.replace(",\"thenClose\":true", ""),
                8,
                ExportError::InvalidMeta,
            ),
            (
                header(0, 1),
                0,
                ExportError::DimensionsOutOfRange {
                    width: 0,
                    height: 1,
                },
            ),
            (
                header(2, 16_385),
                2 * 16_385 * 4,
                ExportError::DimensionsOutOfRange {
                    width: 2,
                    height: 16_385,
                },
            ),
            (
                valid.clone(),
                7,
                ExportError::LengthMismatch {
                    expected: 8,
                    actual: 7,
                },
            ),
            (
                valid.clone(),
                9,
                ExportError::LengthMismatch {
                    expected: 8,
                    actual: 9,
                },
            ),
        ];
        for (header, body_len, expected) in cases {
            assert_eq!(
                parse_editor_export(&header, body_len),
                Err(expected),
                "{header}"
            );
        }
        let widest = header(16_384, 1);
        assert!(parse_editor_export(&widest, 16_384 * 4).is_ok());
    }

    fn export(width: u32, height: u32, scale: f64) -> EditorExportMeta {
        EditorExportMeta {
            width,
            height,
            scale,
            revision: 1,
            action: EditorExportAction::Copy,
            then_close: false,
        }
    }

    #[test]
    fn validate_editor_export_table() {
        let registry = registry();
        let entry = entry(&registry, opened(&registry, 1));
        let cases = [
            (export(40, 30, 2.0), Ok(())),
            (export(1, 1, 2.0), Ok(())),
            (export(41, 30, 2.0), Err(ExportError::LargerThanSource)),
            (export(40, 31, 2.0), Err(ExportError::LargerThanSource)),
            (export(40, 30, 1.0), Err(ExportError::ScaleMismatch)),
            (export(40, 30, 2.5), Err(ExportError::ScaleMismatch)),
            (export(40, 30, -2.0), Err(ExportError::ScaleMismatch)),
            (export(41, 30, 1.0), Err(ExportError::LargerThanSource)),
        ];
        for (meta, expected) in cases {
            assert_eq!(validate_editor_export(&meta, &entry), expected, "{meta:?}");
        }
        let huge = EditorEntry {
            size: PhysSize {
                width: 16_384,
                height: 16_384,
            },
            ..entry
        };
        assert_eq!(
            validate_editor_export(&export(16_384, 16_384, 2.0), &huge),
            Err(ExportError::OverPixelBudget)
        );
        assert_eq!(
            validate_editor_export(&export(16_384, 12_207, 2.0), &huge),
            Ok(())
        );
    }
}
