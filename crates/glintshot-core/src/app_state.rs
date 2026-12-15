use std::fmt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::clock::Clock;
use crate::fs_port::{FileStamp, FsError, FsPort};
use crate::geometry::{MonitorId, PhysRect, PhysSize, ScaleFactor, lies_within};
use crate::recents::MAX_RECENTS;
use crate::settings::{
    DefaultsCause, HexColor, LoadReport, Obj, RawFile, Reader, SettingsError, StrokePt,
    WarningReason, color, migrate_with, named, named_enum, number, read_raw, stroke,
    write_defaults,
};
use crate::shots::{ShotId, UNSCALED};

mod migrate;

pub use migrate::STATE_MIGRATIONS;

pub const STATE_VERSION: u32 = 4;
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
    Select,
    Image,
    Crop,
}

impl ToolId {
    pub fn as_last_tool(self) -> Option<Self> {
        (!matches!(self, Self::Image | Self::Crop)).then_some(self)
    }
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
    Select => "select",
    Image => "image",
    Crop => "crop",
});

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolState {
    pub tool: Option<ToolId>,
    pub color: HexColor,
    pub stroke: StrokePt,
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

#[derive(Debug, Clone, PartialEq)]
pub struct RecentEntry {
    pub id: ShotId,
    pub created_unix_ms: u64,
    pub width: u32,
    pub height: u32,
    pub scale: f64,
    pub saved: Option<SavedFile>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LastArea {
    pub monitor_id: MonitorId,
    pub monitor_name: String,
    pub monitor_size: PhysSize,
    pub rect: PhysRect,
    pub scale: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AppStateFile {
    pub version: u32,
    pub save_counter: u64,
    pub next_shot_id: u64,
    pub last_tool: Option<ToolState>,
    pub last_area: Option<LastArea>,
    pub recents: Vec<RecentEntry>,
    pub last_update_check: Option<u64>,
}

impl Default for AppStateFile {
    fn default() -> Self {
        Self {
            version: STATE_VERSION,
            save_counter: 0,
            next_shot_id: 1,
            last_tool: None,
            last_area: None,
            recents: Vec::new(),
            last_update_check: None,
        }
    }
}

impl LastArea {
    fn is_valid(&self) -> bool {
        lies_within(self.rect, self.monitor_size) && ScaleFactor::new(self.scale).is_ok()
    }
}

fn last_area(v: Value) -> Result<Option<LastArea>, WarningReason> {
    let area: Option<LastArea> = serde_json::from_value(v).map_err(|_| WarningReason::WrongType)?;
    match area {
        Some(area) if !area.is_valid() => Err(WarningReason::OutOfRange),
        area => Ok(area),
    }
}

fn last_update_check(v: Value) -> Result<Option<u64>, WarningReason> {
    if v.is_null() {
        return Ok(None);
    }
    number(0, u64::MAX)(v).map(Some)
}

fn image_scale(v: &Value) -> Result<f64, WarningReason> {
    let scale = v.as_f64().ok_or(WarningReason::WrongType)?;
    ScaleFactor::new(scale)
        .map(ScaleFactor::get)
        .map_err(|_| WarningReason::OutOfRange)
}

fn saved_file(v: &Value) -> Result<Option<SavedFile>, WarningReason> {
    if v.is_null() {
        return Ok(None);
    }
    let number = |key: &str| {
        v.get(key)
            .and_then(Value::as_u64)
            .ok_or(WarningReason::WrongType)
    };
    let path = v
        .get("path")
        .and_then(Value::as_str)
        .map(PathBuf::from)
        .ok_or(WarningReason::WrongType)?;
    if !path.is_absolute() {
        return Err(WarningReason::OutOfRange);
    }
    Ok(Some(SavedFile {
        path,
        stamp: FileStamp {
            len: number("len")?,
            modified_unix_ms: number("modifiedUnixMs")?,
        },
    }))
}

fn saved_value(file: &SavedFile) -> Option<Value> {
    Some(json!({
        "path": file.path.to_str()?,
        "len": file.stamp.len,
        "modifiedUnixMs": file.stamp.modified_unix_ms,
    }))
}

fn recent_entry(r: &mut Reader, index: usize, item: &Value) -> Option<RecentEntry> {
    let field = |key: &str| item.get(key).and_then(Value::as_u64);
    let mut entry = RecentEntry {
        id: ShotId(field("id")?),
        created_unix_ms: field("createdUnixMs")?,
        width: u32::try_from(field("width")?).ok()?,
        height: u32::try_from(field("height")?).ok()?,
        scale: UNSCALED,
        saved: None,
    };
    match item.get("scale").map_or(Ok(UNSCALED), image_scale) {
        Ok(scale) => entry.scale = scale,
        Err(reason) => r.warn_at(format!("recents[{index}].scale"), reason),
    }
    match item.get("saved").map_or(Ok(None), saved_file) {
        Ok(saved) => entry.saved = saved,
        Err(reason) => r.warn_at(format!("recents[{index}].saved"), reason),
    }
    Some(entry)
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
        match recent_entry(r, index, item) {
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
        other => named(ToolId::from_name)(other).map(ToolId::as_last_tool),
    });
    let color = r.field(&mut obj, "color", HexColor::default(), color);
    let stroke = r.field(&mut obj, "stroke", StrokePt::DEFAULT, stroke);
    Some(ToolState {
        tool,
        color,
        stroke,
    })
}

fn decode_state(raw: &str) -> Result<(AppStateFile, LoadReport), SettingsError> {
    let value: Value = serde_json::from_str(raw).map_err(|_| SettingsError::Corrupt)?;
    let (value, migrated_from) = migrate_with(value, &STATE_MIGRATIONS)?;
    let Value::Object(map) = value else {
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
    let last_area = r.field(&mut root, "lastArea", None, last_area);
    let recents = read_recents(&mut r, &mut root);
    let last_update_check = r.field(&mut root, "lastUpdateCheck", None, last_update_check);
    let file = AppStateFile {
        version,
        save_counter,
        next_shot_id,
        last_tool,
        last_area,
        recents,
        last_update_check,
    };
    let report = LoadReport {
        warnings: r.warnings,
        migrated_from,
        ..LoadReport::default()
    };
    Ok((file, report))
}

fn encode_state(s: &AppStateFile) -> Result<Vec<u8>, SettingsError> {
    let last_tool = s.last_tool.as_ref().map_or(Value::Null, |t| {
        json!({
            "tool": t.tool.map(ToolId::as_str),
            "color": t.color.as_str(),
            "stroke": t.stroke.get(),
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
                "scale": e.scale,
                "saved": e.saved.as_ref().and_then(saved_value),
            })
        })
        .collect();
    let value = json!({
        "version": s.version,
        "saveCounter": s.save_counter,
        "nextShotId": s.next_shot_id,
        "lastTool": last_tool,
        "lastArea": s.last_area,
        "recents": recents,
        "lastUpdateCheck": s.last_update_check,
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
    persist_error: Option<FsError>,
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
        let defaults_for = |cause: DefaultsCause| {
            let file = AppStateFile::default();
            let bytes = encode_state(&file)?;
            let (report, persist_error) =
                write_defaults(fs.as_ref(), &path, clock.as_ref(), cause, &bytes);
            Ok::<_, SettingsError>((file, report, persist_error))
        };
        let recover = || {
            tracing::warn!("state_corrupt_reset");
            defaults_for(DefaultsCause::Unusable)
        };
        let raw = read_raw(fs.as_ref(), &path, MAX_STATE_BYTES);
        let (file, report, persist_error) = match raw {
            RawFile::Missing => defaults_for(DefaultsCause::Missing)?,
            RawFile::Unreadable => recover()?,
            RawFile::Text(text) => match decode_state(&text) {
                Ok((file, report)) => (file, report, None),
                Err(SettingsError::Corrupt) => recover()?,
                Err(error) => return Err(error),
            },
        };
        let store = Self {
            path,
            fs,
            state: Mutex::new(file),
            persist_error,
        };
        Ok((store, report))
    }

    pub fn ensure_persistent(&self) -> Result<(), SettingsError> {
        self.persist_error.map_or(Ok(()), |error| Err(error.into()))
    }

    pub fn snapshot(&self) -> AppStateFile {
        self.lock().clone()
    }

    pub fn update<R>(&self, f: impl FnOnce(&mut AppStateFile) -> R) -> Result<R, SettingsError> {
        self.ensure_persistent()?;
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
    const V1: &str = include_str!("../tests/fixtures/state/v1.json");
    const V1_UNKNOWN_KEYS: &str = include_str!("../tests/fixtures/state/v1_unknown_keys.json");
    const USERS: &str = if cfg!(windows) { "C:/Users" } else { "/Users" };
    const V2_WITHOUT_NEW_KEYS: &str =
        include_str!("../tests/fixtures/state/v2_without_new_keys.json");
    const TRUNCATED: &str = include_str!("../tests/fixtures/state/truncated.json");
    const LAST_AREA_INVALID: &str = include_str!("../tests/fixtures/state/last_area_invalid.json");

    fn v2() -> String {
        include_str!("../tests/fixtures/state/v2.json").replace("/Users", USERS)
    }

    fn v3() -> String {
        include_str!("../tests/fixtures/state/v3.json").replace("/Users", USERS)
    }

    fn v4() -> String {
        include_str!("../tests/fixtures/state/v4.json").replace("/Users", USERS)
    }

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
            scale: 2.0,
            saved: Some(saved(&format!("{USERS}/test/{id}.png"))),
        }
    }

    fn saved(path: &str) -> SavedFile {
        SavedFile {
            path: PathBuf::from(path),
            stamp: FileStamp {
                len: 48_211,
                modified_unix_ms: 1_765_500_001_000,
            },
        }
    }

    fn built_in_area() -> LastArea {
        LastArea {
            monitor_id: MonitorId(1),
            monitor_name: "Built-in Retina Display".to_owned(),
            monitor_size: PhysSize {
                width: 3456,
                height: 2234,
            },
            rect: PhysRect {
                x: 400,
                y: 210,
                width: 1120,
                height: 680,
            },
            scale: 2.0,
        }
    }

    fn fixture_state() -> AppStateFile {
        let recent = |id, created_unix_ms, width, height| RecentEntry {
            id: ShotId(id),
            created_unix_ms,
            width,
            height,
            scale: 1.0,
            saved: None,
        };
        AppStateFile {
            version: 4,
            save_counter: 14,
            next_shot_id: 31,
            last_tool: Some(ToolState {
                tool: Some(ToolId::Arrow),
                color: HexColor::parse("#F2B544").unwrap(),
                stroke: StrokePt::DEFAULT,
            }),
            last_area: None,
            recents: vec![
                recent(30, 1_765_500_000_000, 1120, 680),
                recent(28, 1_765_400_000_000, 640, 480),
            ],
            last_update_check: None,
        }
    }

    fn full_state() -> AppStateFile {
        let mut state = fixture_state();
        state.last_area = Some(built_in_area());
        state.recents[0].scale = 2.0;
        state.recents[0].saved = Some(saved(&format!(
            "{USERS}/test/Pictures/Glintshot/Glintshot 14.png"
        )));
        state
    }

    fn json_on_disk(fs: &MockFs) -> Value {
        serde_json::from_slice(&fs.file(&path()).unwrap()).unwrap()
    }

    #[test]
    fn older_files_migrate_without_data_loss() {
        for (raw, from, expected) in [
            (V1, 1, fixture_state()),
            (V1_UNKNOWN_KEYS, 1, fixture_state()),
            (V2_WITHOUT_NEW_KEYS, 2, fixture_state()),
            (v2().as_str(), 2, full_state()),
            (
                v3().as_str(),
                3,
                AppStateFile {
                    last_update_check: Some(1_765_500_002_000),
                    ..full_state()
                },
            ),
        ] {
            let fs = with_file(raw);
            let (store, report) = open(&fs);
            assert_eq!(store.snapshot(), expected, "{raw}");
            assert_eq!(
                report,
                LoadReport {
                    migrated_from: Some(from),
                    ..LoadReport::default()
                }
            );
            assert_eq!(fs.count(FsOp::WriteAtomic), 0);

            store.update(|s| s.save_counter += 1).unwrap();
            assert_eq!(json_on_disk(&fs)["version"], json!(4));
            assert_eq!(
                json_on_disk(&fs)["lastUpdateCheck"],
                json!(expected.last_update_check)
            );
            assert_eq!(open(&fs).1, LoadReport::default());
        }
    }

    #[test]
    fn a_file_without_version_migrates_from_0() {
        let (store, report) = open(&with_file(r#"{"saveCounter":7}"#));
        assert_eq!(report.migrated_from, Some(0));
        assert_eq!(store.snapshot().version, 4);
        assert_eq!(store.snapshot().save_counter, 7);
    }

    #[test]
    fn a_newer_file_keeps_its_version() {
        let fs = with_file(r#"{"version":5,"saveCounter":7}"#);
        let (store, report) = open(&fs);
        assert_eq!(report, LoadReport::default());
        store.update(|s| s.save_counter += 1).unwrap();
        assert_eq!(json_on_disk(&fs)["version"], json!(5));
    }

    #[test]
    fn version_4_file_round_trips_every_key() {
        let fs = with_file(&v4());
        let (store, report) = open(&fs);
        assert_eq!(report, LoadReport::default());
        assert_eq!(
            store.snapshot(),
            AppStateFile {
                last_update_check: Some(1_765_500_002_000),
                ..full_state()
            }
        );

        store.update(|_| ()).unwrap();
        assert_eq!(
            json_on_disk(&fs),
            serde_json::from_str::<Value>(&v4()).unwrap()
        );
    }

    #[test]
    fn an_unusable_last_update_check_reads_as_never_and_keeps_the_rest() {
        use WarningReason::{OutOfRange, WrongType};
        for (stored, warned) in [
            (None, None),
            (Some(Value::Null), None),
            (Some(json!("2026-12-13")), Some(WrongType)),
            (Some(json!(-1)), Some(OutOfRange)),
            (Some(json!(1.5)), Some(OutOfRange)),
        ] {
            let mut file: Value = serde_json::from_str(&v4()).unwrap();
            let root = file.as_object_mut().unwrap();
            root.remove("lastUpdateCheck");
            root.extend(
                stored
                    .clone()
                    .map(|value| ("lastUpdateCheck".to_owned(), value)),
            );
            let (store, report) = open(&with_file(&file.to_string()));
            assert_eq!(store.snapshot(), full_state(), "{stored:?}");
            let warnings = warned.map(|reason| SettingsWarning {
                path: "lastUpdateCheck".to_owned(),
                reason,
            });
            assert_eq!(
                report,
                LoadReport {
                    warnings: warnings.into_iter().collect(),
                    ..LoadReport::default()
                },
                "{stored:?}"
            );
        }
    }

    #[test]
    fn an_invalid_last_area_is_dropped_with_a_warning() {
        let (store, report) = open(&with_file(LAST_AREA_INVALID));
        assert_eq!(store.snapshot(), fixture_state());
        assert_eq!(
            report.warnings,
            [SettingsWarning {
                path: "lastArea".to_owned(),
                reason: WarningReason::OutOfRange,
            }]
        );
    }

    #[test]
    fn last_area_validation_table() {
        let edited = |pointer: &str, value: Value| {
            let mut file: Value = serde_json::from_str(&v2()).unwrap();
            *file.pointer_mut(pointer).unwrap() = value;
            let (store, report) = open(&with_file(&file.to_string()));
            assert_eq!(store.snapshot().recents.len(), 2, "{pointer}");
            let reasons: Vec<WarningReason> = report.warnings.iter().map(|w| w.reason).collect();
            (store.snapshot().last_area.is_some(), reasons)
        };
        for (pointer, value) in [
            ("/lastArea/rect/width", json!(0)),
            ("/lastArea/rect/height", json!(0)),
            ("/lastArea/rect/x", json!(-1)),
            ("/lastArea/rect/y", json!(1555)),
            ("/lastArea/monitorSize/width", json!(0)),
            ("/lastArea/scale", json!(0.0)),
            ("/lastArea/scale", json!(1e300)),
        ] {
            assert_eq!(
                edited(pointer, value.clone()),
                (false, vec![WarningReason::OutOfRange]),
                "{pointer} {value}"
            );
        }
        for (pointer, value) in [
            ("/lastArea", json!("here")),
            ("/lastArea/rect/x", json!(1.5)),
            ("/lastArea/scale", json!("2")),
        ] {
            assert_eq!(
                edited(pointer, value.clone()),
                (false, vec![WarningReason::WrongType]),
                "{pointer} {value}"
            );
        }
        assert_eq!(edited("/lastArea", Value::Null), (false, vec![]));
        assert_eq!(edited("/lastArea/rect/y", json!(1554)), (true, vec![]));
    }

    #[test]
    fn an_invalid_scale_or_saved_file_keeps_the_recent_capture() {
        use WarningReason::{OutOfRange, WrongType};
        let intact = open(&with_file(&v2())).0.snapshot().recents[0].clone();
        let unscaled = RecentEntry {
            scale: UNSCALED,
            ..intact.clone()
        };
        let unsaved = RecentEntry {
            saved: None,
            ..intact
        };
        for (pointer, value, warned, reason, expected) in [
            ("/recents/0/scale", json!(0), "scale", OutOfRange, &unscaled),
            (
                "/recents/0/scale",
                json!("2"),
                "scale",
                WrongType,
                &unscaled,
            ),
            (
                "/recents/0/saved/path",
                json!("a.png"),
                "saved",
                OutOfRange,
                &unsaved,
            ),
            (
                "/recents/0/saved/len",
                json!(-1),
                "saved",
                WrongType,
                &unsaved,
            ),
            ("/recents/0/saved", json!(7), "saved", WrongType, &unsaved),
        ] {
            let mut file: Value = serde_json::from_str(&v2()).unwrap();
            *file.pointer_mut(pointer).unwrap() = value;
            let (store, report) = open(&with_file(&file.to_string()));
            assert_eq!(&store.snapshot().recents[0], expected, "{pointer}");
            let warning = SettingsWarning {
                path: format!("recents[0].{warned}"),
                reason,
            };
            assert_eq!(report.warnings, [warning], "{pointer}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_saved_path_that_is_not_utf8_is_stored_as_none() {
        use std::os::unix::ffi::OsStrExt;
        let fs = Arc::new(MockFs::new());
        let (store, _) = open(&fs);
        let mut recent = entry(4);
        recent.saved = Some(SavedFile {
            path: PathBuf::from(std::ffi::OsStr::from_bytes(b"/s/\xff.png")),
            ..saved("/unused")
        });
        store.update(|s| s.recents = vec![recent]).unwrap();
        let (reloaded, report) = open(&fs);
        assert_eq!(report, LoadReport::default());
        assert_eq!(reloaded.snapshot().recents[0].id, ShotId(4));
        assert_eq!(reloaded.snapshot().recents[0].saved, None);
    }

    #[test]
    fn debug_output_hides_the_saved_path() {
        let text = format!("{:?}", entry(4));
        assert!(text.contains("48211") && !text.contains("/Users"), "{text}");
    }

    #[test]
    fn unreadable_state_falls_back_to_defaults() {
        let fs = with_file(V1);
        fs.fail(FsOp::Read, &path(), FsError::PermissionDenied);
        let (store, report) = open(&fs);
        assert_eq!(store.snapshot(), AppStateFile::default());
        assert_eq!(
            report,
            LoadReport {
                recovered_corrupt: true,
                ..LoadReport::default()
            }
        );
        assert_eq!(
            fs.file(Path::new("/data/state.json.corrupt-1800000000000")),
            Some(V1.as_bytes().to_vec())
        );
        assert_eq!(json_on_disk(&fs)["version"], json!(4));
        store.update(|s| s.save_counter = 5).unwrap();
        assert_eq!(store.snapshot().save_counter, 5);
    }

    #[test]
    fn a_failed_backup_leaves_the_file_alone_and_keeps_the_state_in_memory() {
        let fs = with_file(V1);
        fs.fail(FsOp::Read, &path(), FsError::PermissionDenied);
        fs.fail(FsOp::Rename, &path(), FsError::PermissionDenied);
        let (store, report) = open(&fs);
        assert!(report.recovered_corrupt && report.persist_failed);
        assert_eq!(store.snapshot(), AppStateFile::default());
        assert_eq!(
            store.update(|s| s.save_counter = 5),
            Err(SettingsError::Io(FsError::PermissionDenied))
        );
        assert_eq!(store.snapshot(), AppStateFile::default());
        assert_eq!(fs.count(FsOp::WriteAtomic), 0);
        assert_eq!(fs.file(&path()), Some(V1.as_bytes().to_vec()));
    }

    #[test]
    fn a_failed_first_write_keeps_the_state_in_memory() {
        for (raw, recovered) in [(Some("{"), true), (None, false)] {
            let fs = raw.map_or_else(|| Arc::new(MockFs::new()), with_file);
            fs.fail(FsOp::WriteAtomic, &path(), FsError::NoSpace);
            let (store, report) = open(&fs);
            assert!(report.persist_failed, "{raw:?}");
            assert_eq!(report.recovered_corrupt, recovered, "{raw:?}");
            assert_eq!(report.created_default, !recovered, "{raw:?}");
            assert_eq!(
                store.ensure_persistent(),
                Err(SettingsError::Io(FsError::NoSpace))
            );
            assert_eq!(
                store.update(|s| s.save_counter = 5),
                Err(SettingsError::Io(FsError::NoSpace))
            );
            assert_eq!(fs.count(FsOp::WriteAtomic), 1, "{raw:?}");
        }
        let (store, _) = open(&Arc::new(MockFs::new()));
        assert_eq!(store.ensure_persistent(), Ok(()));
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
                    stroke: StrokePt::new(60).unwrap(),
                });
                s.last_area = Some(built_in_area());
                s.recents = vec![entry(8), entry(7)];
                s.last_update_check = Some(NOW_MS);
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

    fn with_last_tool(tool: &str) -> Arc<MockFs> {
        with_file(
            &json!({
                "version": 2,
                "lastTool": {"tool": tool, "color": "#F2B544", "stroke": "thin"},
            })
            .to_string(),
        )
    }

    fn last_tool_name(store: &AppStateStore) -> Option<&'static str> {
        store.snapshot().last_tool.unwrap().tool.map(ToolId::as_str)
    }

    #[test]
    fn the_remembered_stroke_is_read_as_points() {
        use WarningReason::{OutOfRange, WrongType};
        for (version, stored, points, warned) in [
            (3, Some(json!("thin")), 2, None),
            (3, Some(json!("medium")), 4, None),
            (3, Some(json!("thick")), 7, None),
            (3, Some(json!("huge")), 4, Some(WrongType)),
            (3, Some(json!(["thin"])), 4, Some(WrongType)),
            (3, Some(json!(99)), 4, Some(OutOfRange)),
            (3, None, 4, None),
            (4, Some(json!(1)), 1, None),
            (4, Some(json!(60)), 60, None),
            (4, Some(json!(61)), 4, Some(OutOfRange)),
            (4, Some(json!("thick")), 4, Some(WrongType)),
        ] {
            let mut tool = json!({"tool": "pen", "color": "#F2B544"});
            if let Some(stroke) = stored.clone() {
                tool["stroke"] = stroke;
            }
            let file = json!({"version": version, "lastTool": tool});
            let fs = with_file(&file.to_string());
            let (store, report) = open(&fs);
            let warnings: Vec<SettingsWarning> = warned
                .map(|reason| SettingsWarning {
                    path: "lastTool.stroke".to_owned(),
                    reason,
                })
                .into_iter()
                .collect();
            assert_eq!(report.warnings, warnings, "{version} {stored:?}");
            store.update(|_| ()).unwrap();
            assert_eq!(
                json_on_disk(&fs)["lastTool"],
                json!({"tool": "pen", "color": "#F2B544", "stroke": points}),
                "{version} {stored:?}"
            );
        }
    }

    #[test]
    fn select_loads_as_the_last_tool_and_round_trips() {
        let fs = with_last_tool("select");
        let (store, report) = open(&fs);
        assert!(report.warnings.is_empty());
        assert_eq!(last_tool_name(&store), Some("select"));

        store.update(|s| s.save_counter += 1).unwrap();
        assert_eq!(json_on_disk(&fs)["lastTool"]["tool"], json!("select"));
        assert_eq!(last_tool_name(&open(&fs).0), Some("select"));
    }

    #[test]
    fn a_stored_image_or_crop_tool_loads_as_no_tool() {
        for tool in ["image", "crop"] {
            let (store, report) = open(&with_last_tool(tool));
            assert!(report.warnings.is_empty(), "{tool}");
            assert_eq!(last_tool_name(&store), None, "{tool}");
        }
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
            ToolId::Select,
            ToolId::Image,
            ToolId::Crop,
        ] {
            assert_eq!(ToolId::from_name(tool.as_str()), Some(tool));
        }
    }

    #[test]
    fn corrupt_state_is_backed_up_and_reset() {
        for raw in ["{\"version\":1,", TRUNCATED] {
            let fs = with_file(raw);
            let (store, report) = open(&fs);
            assert!(report.recovered_corrupt);
            assert_eq!(store.snapshot(), AppStateFile::default());
            assert_eq!(
                fs.file(Path::new("/data/state.json.corrupt-1800000000000")),
                Some(raw.as_bytes().to_vec())
            );
            assert_eq!(open(&fs).1, LoadReport::default());
        }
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
                stroke: StrokePt::new(2).unwrap(),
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
