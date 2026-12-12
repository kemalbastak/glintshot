use std::fmt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde_json::{Value, json};

use crate::clock::Clock;
use crate::fs_port::{FileStamp, FsPort};
use crate::recents::MAX_RECENTS;
use crate::settings::{
    HexColor, LoadReport, Obj, RawFile, Reader, SettingsError, SettingsWarning, StrokeWidth,
    WarningReason, backup_corrupt, color, named, named_enum, number, read_raw,
};
use crate::shots::ShotId;

pub const STATE_VERSION: u32 = 1;
const MAX_STATE_BYTES: u64 = 64 << 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolId {
    Rect,
    Ellipse,
    Line,
    Arrow,
    Pen,
    Highlighter,
    Mosaic,
    Text,
    Step,
}

named_enum!(ToolId {
    Rect => "rect",
    Ellipse => "ellipse",
    Line => "line",
    Arrow => "arrow",
    Pen => "pen",
    Highlighter => "highlighter",
    Mosaic => "mosaic",
    Text => "text",
    Step => "step",
});

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolState {
    pub tool: Option<ToolId>,
    pub color: HexColor,
    pub stroke: StrokeWidth,
}

#[derive(Clone, PartialEq, Eq)]
pub struct SavedFile {
    pub path: PathBuf,
    pub stamp: FileStamp,
}

impl fmt::Debug for SavedFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SavedFile")
            .field("stamp", &self.stamp)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecentEntry {
    pub id: ShotId,
    pub created_unix_ms: u64,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppStateFile {
    pub version: u32,
    pub save_counter: u64,
    pub next_shot_id: u64,
    pub last_tool: Option<ToolState>,
    pub recents: Vec<RecentEntry>,
}

impl Default for AppStateFile {
    fn default() -> Self {
        Self {
            version: STATE_VERSION,
            save_counter: 0,
            next_shot_id: 1,
            last_tool: None,
            recents: Vec::new(),
        }
    }
}

fn recent_entry(item: &Value) -> Option<RecentEntry> {
    let field = |key: &str| item.get(key).and_then(Value::as_u64);
    Some(RecentEntry {
        id: ShotId(field("id")?),
        created_unix_ms: field("createdUnixMs")?,
        width: u32::try_from(field("width")?).ok()?,
        height: u32::try_from(field("height")?).ok()?,
    })
}

fn read_recents(r: &mut Reader, root: &mut Obj) -> Vec<RecentEntry> {
    let items = match root.map.remove("recents") {
        None => return Vec::new(),
        Some(Value::Array(items)) => items,
        Some(_) => {
            r.warn_at("recents".to_owned(), WarningReason::WrongType);
            return Vec::new();
        }
    };
    let total = items.len();
    let mut recents = Vec::with_capacity(MAX_RECENTS);
    for (index, item) in items.iter().take(MAX_RECENTS).enumerate() {
        match recent_entry(item) {
            Some(entry) => recents.push(entry),
            None => r.warn_at(format!("recents[{index}]"), WarningReason::DroppedEntry),
        }
    }
    if total > MAX_RECENTS {
        r.warn_at("recents".to_owned(), WarningReason::DroppedEntry);
    }
    recents
}

fn read_last_tool(r: &mut Reader, root: &mut Obj) -> Option<ToolState> {
    let map = match root.map.remove("lastTool") {
        None | Some(Value::Null) => return None,
        Some(Value::Object(map)) => map,
        Some(_) => {
            r.warn_at("lastTool".to_owned(), WarningReason::WrongType);
            return None;
        }
    };
    let mut obj = Obj {
        path: "lastTool",
        map,
    };
    let tool = r.field(&mut obj, "tool", None, |v| match v {
        Value::Null => Ok(None),
        other => named(ToolId::from_name)(other).map(Some),
    });
    let color = r.field(&mut obj, "color", HexColor::default(), color);
    let stroke = r.field(
        &mut obj,
        "stroke",
        StrokeWidth::Medium,
        named(StrokeWidth::from_name),
    );
    Some(ToolState {
        tool,
        color,
        stroke,
    })
}

fn decode_state(raw: &str) -> Result<(AppStateFile, Vec<SettingsWarning>), SettingsError> {
    let Value::Object(map) = serde_json::from_str(raw).map_err(|_| SettingsError::Corrupt)? else {
        return Err(SettingsError::Corrupt);
    };
    let d = AppStateFile::default();
    let mut r = Reader::default();
    let mut root = Obj::root(map);
    let version = r.field(&mut root, "version", d.version, number(0, u32::MAX));
    let save_counter = r.field(
        &mut root,
        "saveCounter",
        d.save_counter,
        number(0, u64::MAX),
    );
    let next_shot_id = r.field(&mut root, "nextShotId", d.next_shot_id, number(1, u64::MAX));
    let last_tool = read_last_tool(&mut r, &mut root);
    let recents = read_recents(&mut r, &mut root);
    let file = AppStateFile {
        version,
        save_counter,
        next_shot_id,
        last_tool,
        recents,
    };
    Ok((file, r.warnings))
}

fn encode_state(s: &AppStateFile) -> Result<Vec<u8>, SettingsError> {
    let last_tool = s.last_tool.as_ref().map_or(Value::Null, |t| {
        json!({
            "tool": t.tool.map(ToolId::as_str),
            "color": t.color.as_str(),
            "stroke": t.stroke.as_str(),
        })
    });
    let recents: Vec<Value> = s
        .recents
        .iter()
        .map(|e| {
            json!({
                "id": e.id.0,
                "createdUnixMs": e.created_unix_ms,
                "width": e.width,
                "height": e.height,
            })
        })
        .collect();
    let value = json!({
        "version": s.version,
        "saveCounter": s.save_counter,
        "nextShotId": s.next_shot_id,
        "lastTool": last_tool,
        "recents": recents,
    });
    let mut bytes = serde_json::to_vec_pretty(&value).map_err(|_| SettingsError::Invalid {
        field: "state",
        reason: "not serializable",
    })?;
    bytes.push(b'\n');
    Ok(bytes)
}

pub struct AppStateStore {
    path: PathBuf,
    fs: Arc<dyn FsPort>,
    state: Mutex<AppStateFile>,
}

impl AppStateStore {
    pub fn load(
        path: PathBuf,
        fs: Arc<dyn FsPort>,
        clock: Arc<dyn Clock>,
    ) -> Result<(Self, LoadReport), SettingsError> {
        if let Some(dir) = path.parent() {
            fs.ensure_dir(dir, true)?;
        }
        let fresh = |report: LoadReport| -> Result<(AppStateFile, LoadReport), SettingsError> {
            let file = AppStateFile::default();
            fs.write_atomic(&path, &encode_state(&file)?)?;
            Ok((file, report))
        };
        let recover = || {
            backup_corrupt(fs.as_ref(), &path, clock.as_ref())?;
            tracing::warn!("state_corrupt_reset");
            fresh(LoadReport {
                recovered_corrupt: true,
                ..LoadReport::default()
            })
        };
        let (file, report) = match read_raw(fs.as_ref(), &path, MAX_STATE_BYTES)? {
            RawFile::Missing => fresh(LoadReport {
                created_default: true,
                ..LoadReport::default()
            })?,
            RawFile::Unreadable => recover()?,
            RawFile::Text(text) => match decode_state(&text) {
                Ok((file, warnings)) => (
                    file,
                    LoadReport {
                        warnings,
                        ..LoadReport::default()
                    },
                ),
                Err(SettingsError::Corrupt) => recover()?,
                Err(error) => return Err(error),
            },
        };
        let store = Self {
            path,
            fs,
            state: Mutex::new(file),
        };
        Ok((store, report))
    }

    pub fn snapshot(&self) -> AppStateFile {
        self.lock().clone()
    }

    pub fn update<R>(&self, f: impl FnOnce(&mut AppStateFile) -> R) -> Result<R, SettingsError> {
        let mut state = self.lock();
        let mut next = state.clone();
        let out = f(&mut next);
        self.fs.write_atomic(&self.path, &encode_state(&next)?)?;
        *state = next;
        Ok(out)
    }

    fn lock(&self) -> MutexGuard<'_, AppStateFile> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::clock::{LocalDateTime, MockClock};
    use crate::fs_port::FsError;
    use crate::fs_port::mock::{FsOp, MockFs};
    use crate::settings::{SettingsWarning, WarningReason};

    const NOW_MS: u64 = 1_800_000_000_000;

    fn path() -> PathBuf {
        PathBuf::from("/data/state.json")
    }

    fn clock() -> Arc<MockClock> {
        let local = LocalDateTime {
            year: 2027,
            month: 1,
            day: 15,
            hour: 8,
            minute: 0,
            second: 0,
        };
        Arc::new(MockClock::new(0, NOW_MS, local))
    }

    fn open(fs: &Arc<MockFs>) -> (AppStateStore, LoadReport) {
        AppStateStore::load(path(), fs.clone(), clock()).unwrap()
    }

    fn with_file(raw: &str) -> Arc<MockFs> {
        let fs = Arc::new(MockFs::new());
        fs.add_dir(Path::new("/data"));
        fs.add_file(&path(), raw.as_bytes());
        fs
    }

    fn entry(id: u64) -> RecentEntry {
        RecentEntry {
            id: ShotId(id),
            created_unix_ms: NOW_MS + id,
            width: 640,
            height: 480,
        }
    }

    #[test]
    fn missing_state_writes_defaults() {
        let fs = Arc::new(MockFs::new());
        let (store, report) = open(&fs);
        assert!(report.created_default);
        assert_eq!(store.snapshot(), AppStateFile::default());
        assert!(fs.file(&path()).is_some());
        assert_eq!(fs.is_private(Path::new("/data")), Some(true));
    }

    #[test]
    fn update_round_trips_every_field() {
        let fs = Arc::new(MockFs::new());
        let (store, _) = open(&fs);
        let returned = store
            .update(|s| {
                s.save_counter = 41;
                s.next_shot_id = 9;
                s.last_tool = Some(ToolState {
                    tool: Some(ToolId::Highlighter),
                    color: HexColor::parse("#00ff00").unwrap(),
                    stroke: StrokeWidth::Thick,
                });
                s.recents = vec![entry(8), entry(7)];
                "done"
            })
            .unwrap();
        assert_eq!(returned, "done");
        let expected = store.snapshot();
        assert_eq!(expected.save_counter, 41);

        let (reloaded, report) = open(&fs);
        assert_eq!(report, LoadReport::default());
        assert_eq!(reloaded.snapshot(), expected);
    }

    #[test]
    fn every_tool_id_round_trips() {
        for tool in [
            ToolId::Rect,
            ToolId::Ellipse,
            ToolId::Line,
            ToolId::Arrow,
            ToolId::Pen,
            ToolId::Highlighter,
            ToolId::Mosaic,
            ToolId::Text,
            ToolId::Step,
        ] {
            assert_eq!(ToolId::from_name(tool.as_str()), Some(tool));
        }
    }

    #[test]
    fn corrupt_state_is_backed_up_and_reset() {
        let fs = with_file("{\"version\":1,");
        let (store, report) = open(&fs);
        assert!(report.recovered_corrupt);
        assert_eq!(store.snapshot(), AppStateFile::default());
        assert_eq!(
            fs.file(Path::new("/data/state.json.corrupt-1800000000000")),
            Some(b"{\"version\":1,".to_vec())
        );
        assert!(open(&fs).1 == LoadReport::default());
    }

    #[test]
    fn lenient_fields_fall_back_with_warnings() {
        let fs = with_file(
            r##"{"version":1,"saveCounter":"x","nextShotId":0,
                "lastTool":{"tool":"laser","color":"#abcdef","stroke":"thin"},
                "recents":[
                    {"id":5,"createdUnixMs":50,"width":10,"height":20},
                    {"id":"bad"},
                    {"id":4,"createdUnixMs":40,"width":10,"height":20},
                    {"id":3,"createdUnixMs":30,"width":10,"height":20},
                    {"id":2,"createdUnixMs":20,"width":10,"height":20}
                ]}"##,
        );
        let (store, report) = open(&fs);
        let s = store.snapshot();
        assert_eq!(s.save_counter, 0);
        assert_eq!(s.next_shot_id, 1);
        assert_eq!(
            s.last_tool,
            Some(ToolState {
                tool: None,
                color: HexColor::parse("#ABCDEF").unwrap(),
                stroke: StrokeWidth::Thin,
            })
        );
        let ids: Vec<u64> = s.recents.iter().map(|e| e.id.0).collect();
        assert_eq!(ids, [5, 4]);
        let warn = |path: &str, reason| SettingsWarning {
            path: path.to_owned(),
            reason,
        };
        assert_eq!(
            report.warnings,
            [
                warn("saveCounter", WarningReason::WrongType),
                warn("nextShotId", WarningReason::OutOfRange),
                warn("lastTool.tool", WarningReason::UnknownVariant),
                warn("recents[1]", WarningReason::DroppedEntry),
                warn("recents", WarningReason::DroppedEntry),
            ]
        );
    }

    #[test]
    fn null_last_tool_and_missing_fields_use_defaults() {
        let fs = with_file(r#"{"version":1,"lastTool":null}"#);
        let (store, report) = open(&fs);
        assert_eq!(store.snapshot(), AppStateFile::default());
        assert!(report.warnings.is_empty());
    }

    #[test]
    fn update_write_failure_keeps_memory() {
        let fs = Arc::new(MockFs::new());
        let (store, _) = open(&fs);
        fs.fail(FsOp::WriteAtomic, &path(), FsError::NoSpace);
        assert_eq!(
            store.update(|s| s.save_counter = 5),
            Err(SettingsError::Io(FsError::NoSpace))
        );
        assert_eq!(store.snapshot(), AppStateFile::default());
    }
}
