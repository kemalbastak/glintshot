use serde::Deserialize;

use super::CaptureId;
use super::controller::FinishAction;
use crate::app_state::LastArea;
use crate::geometry::{MonitorId, MonitorInfo, PhysRect, lies_within, logical_side};

pub const MAX_EXPORT_DIM: u32 = 16_384;
pub const MAX_FINISH_META_BYTES: usize = 1_024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FinishSource {
    Area,
    Window,
}

#[derive(Deserialize)]
#[serde(remote = "PhysRect", deny_unknown_fields)]
struct StrictRect {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FinishMeta {
    pub capture: CaptureId,
    pub monitor: MonitorId,
    pub width: u32,
    pub height: u32,
    pub action: FinishAction,
    #[serde(with = "StrictRect")]
    pub rect: PhysRect,
    pub source: FinishSource,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ExportError {
    #[error("finish metadata is invalid")]
    InvalidMeta,
    #[error("capture is not active")]
    CaptureNotActive,
    #[error("monitor is not part of the capture")]
    UnknownMonitor,
    #[error("export is {width}x{height}, outside 1..=16384")]
    DimensionsOutOfRange { width: u32, height: u32 },
    #[error("export body has {actual} bytes, expected {expected}")]
    LengthMismatch { expected: usize, actual: usize },
    #[error("export is larger than its monitor")]
    LargerThanMonitor,
    #[error("selection is not inside its monitor")]
    RectOutsideMonitor,
    #[error("export size does not match its selection")]
    RectSizeMismatch,
    #[error("export is larger than its source image")]
    LargerThanSource,
    #[error("export scale differs from its source image")]
    ScaleMismatch,
    #[error("export has more pixels than the budget allows")]
    OverPixelBudget,
}

pub fn confirmed_area(meta: &FinishMeta, monitor: &MonitorInfo) -> Option<LastArea> {
    match meta.source {
        FinishSource::Area => Some(LastArea {
            monitor_id: monitor.id,
            monitor_name: monitor.name.clone(),
            monitor_size: monitor.physical,
            rect: meta.rect,
            scale: monitor.scale.get(),
        }),
        FinishSource::Window => None,
    }
}

pub fn parse_finish_meta(header: &str) -> Result<FinishMeta, ExportError> {
    if header.len() > MAX_FINISH_META_BYTES {
        return Err(ExportError::InvalidMeta);
    }
    serde_json::from_str(header).map_err(|_| ExportError::InvalidMeta)
}

pub fn validate_export(
    meta: &FinishMeta,
    active: Option<CaptureId>,
    monitor: Option<&MonitorInfo>,
    body_len: usize,
) -> Result<(), ExportError> {
    if active != Some(meta.capture) {
        return Err(ExportError::CaptureNotActive);
    }
    let monitor = monitor
        .filter(|m| m.id == meta.monitor)
        .ok_or(ExportError::UnknownMonitor)?;
    let in_range = |v: u32| (1..=MAX_EXPORT_DIM).contains(&v);
    if !in_range(meta.width) || !in_range(meta.height) {
        return Err(ExportError::DimensionsOutOfRange {
            width: meta.width,
            height: meta.height,
        });
    }
    if meta.width > monitor.physical.width || meta.height > monitor.physical.height {
        return Err(ExportError::LargerThanMonitor);
    }
    let rect = meta.rect;
    if !lies_within(rect, monitor.physical) {
        return Err(ExportError::RectOutsideMonitor);
    }
    let logical = |side: u32| logical_side(side, monitor.scale);
    let exported = (meta.width, meta.height);
    if exported != (rect.width, rect.height)
        && exported != (logical(rect.width), logical(rect.height))
    {
        return Err(ExportError::RectSizeMismatch);
    }
    let expected = meta.width as usize * meta.height as usize * 4;
    if body_len != expected {
        return Err(ExportError::LengthMismatch {
            expected,
            actual: body_len,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::capture::mock::monitor;

    fn rect(x: i32, y: i32, width: u32, height: u32) -> PhysRect {
        PhysRect {
            x,
            y,
            width,
            height,
        }
    }

    fn meta(width: u32, height: u32) -> FinishMeta {
        FinishMeta {
            capture: CaptureId(4),
            monitor: MonitorId(1),
            width,
            height,
            action: FinishAction::Done,
            rect: rect(0, 0, width, height),
            source: FinishSource::Area,
        }
    }

    fn header(changes: &[(&str, Value)]) -> String {
        let mut header = json!({
            "capture": 4,
            "monitor": 1,
            "width": 1120,
            "height": 680,
            "action": "copy",
            "rect": {"x": 400, "y": 210, "width": 1120, "height": 680},
            "source": "window",
        });
        for (key, value) in changes {
            header[*key] = value.clone();
        }
        header.to_string()
    }

    #[test]
    fn parse_finish_meta_reads_strict_json() {
        assert_eq!(
            parse_finish_meta(&header(&[])),
            Ok(FinishMeta {
                action: FinishAction::Copy,
                rect: rect(400, 210, 1120, 680),
                source: FinishSource::Window,
                ..meta(1120, 680)
            })
        );
        for (action, expected) in [
            ("done", FinishAction::Done),
            ("save", FinishAction::Save),
            ("pin", FinishAction::Pin),
            ("ocr", FinishAction::Ocr),
        ] {
            let parsed = parse_finish_meta(&header(&[("action", json!(action))]));
            assert_eq!(parsed.map(|m| m.action), Ok(expected));
        }
        let parsed = parse_finish_meta(&header(&[("source", json!("area"))]));
        assert_eq!(parsed.map(|m| m.source), Ok(FinishSource::Area));
    }

    #[test]
    fn parse_finish_meta_rejects_invalid_input_table() {
        let oversized = format!("{}{}", header(&[]), " ".repeat(MAX_FINISH_META_BYTES));
        for case in [String::new(), "not json".to_owned(), oversized] {
            assert_eq!(
                parse_finish_meta(&case),
                Err(ExportError::InvalidMeta),
                "{}",
                &case[..case.len().min(80)]
            );
        }
        let rect_with = |key: &str, value: Value| {
            let mut rect = json!({"x": 400, "y": 210, "width": 1120, "height": 680});
            rect[key] = value;
            rect
        };
        for change in [
            ("capture", json!(-1)),
            ("capture", json!("4")),
            ("monitor", json!(1.5)),
            ("width", json!(4_294_967_296_u64)),
            ("action", json!("delete")),
            ("action", Value::Null),
            ("path", json!("../../etc/passwd")),
            ("source", json!("full")),
            ("source", Value::Null),
            ("rect", Value::Null),
            ("rect", json!({"x": 0, "y": 0, "width": 1})),
            ("rect", rect_with("x", json!(0.5))),
            ("rect", rect_with("x", json!(2_147_483_648_u64))),
            ("rect", rect_with("width", json!(-1))),
            ("rect", rect_with("title", json!("Inbox"))),
        ] {
            assert_eq!(
                parse_finish_meta(&header(std::slice::from_ref(&change))),
                Err(ExportError::InvalidMeta),
                "{change:?}"
            );
        }
        for key in ["action", "rect", "source"] {
            let mut incomplete: Value = serde_json::from_str(&header(&[])).unwrap();
            incomplete.as_object_mut().unwrap().remove(key);
            assert_eq!(
                parse_finish_meta(&incomplete.to_string()),
                Err(ExportError::InvalidMeta),
                "{key}"
            );
        }
    }

    #[test]
    fn validate_export_rect_table() {
        let retina = monitor(1, 0.0, 1728.0, 1117.0, 2.0);
        let fractional = monitor(1, 0.0, 1707.0, 960.0, 1.5);
        let standard = monitor(1, 0.0, 1920.0, 1080.0, 1.0);
        let outside = Err(ExportError::RectOutsideMonitor);
        let mismatch = Err(ExportError::RectSizeMismatch);
        let cases = [
            (&retina, rect(400, 210, 1120, 680), (1120, 680), Ok(())),
            (&retina, rect(400, 210, 1120, 680), (560, 340), Ok(())),
            (&retina, rect(400, 210, 1121, 681), (561, 341), Ok(())),
            (&retina, rect(0, 0, 3456, 2234), (3456, 2234), Ok(())),
            (&retina, rect(3455, 2233, 1, 1), (1, 1), Ok(())),
            (&fractional, rect(0, 0, 100, 101), (67, 67), Ok(())),
            (&standard, rect(1820, 980, 100, 100), (100, 100), Ok(())),
            (&retina, rect(-1, 0, 10, 10), (10, 10), outside),
            (&retina, rect(0, -1, 10, 10), (10, 10), outside),
            (&retina, rect(3447, 0, 10, 10), (10, 10), outside),
            (&retina, rect(0, 2225, 10, 10), (10, 10), outside),
            (&retina, rect(i32::MAX, 0, 10, 10), (10, 10), outside),
            (&retina, rect(0, 0, u32::MAX, 10), (10, 10), outside),
            (&retina, rect(5, 5, 0, 0), (1, 1), outside),
            (&retina, rect(5, 5, 0, 10), (1, 5), outside),
            (&retina, rect(400, 210, 1120, 680), (1121, 680), mismatch),
            (&retina, rect(400, 210, 1120, 680), (1120, 340), mismatch),
            (&retina, rect(400, 210, 1120, 680), (559, 340), mismatch),
            (&retina, rect(400, 210, 1120, 680), (680, 1120), mismatch),
            (&fractional, rect(0, 0, 100, 101), (66, 67), mismatch),
            (&standard, rect(0, 0, 100, 100), (50, 50), mismatch),
        ];
        for (info, rect, (width, height), expected) in cases {
            let meta = FinishMeta {
                rect,
                ..meta(width, height)
            };
            let body_len = width as usize * height as usize * 4;
            assert_eq!(
                validate_export(&meta, Some(CaptureId(4)), Some(info), body_len),
                expected,
                "{rect:?} as {width}x{height} at {}",
                info.scale.get()
            );
        }
    }

    #[test]
    fn only_an_area_finish_gives_a_last_area() {
        let info = monitor(1, 0.0, 1728.0, 1117.0, 2.0);
        let finish = FinishMeta {
            rect: rect(400, 210, 1120, 680),
            ..meta(560, 340)
        };
        assert_eq!(
            confirmed_area(&finish, &info),
            Some(LastArea {
                monitor_id: MonitorId(1),
                monitor_name: "Mock 1".to_owned(),
                monitor_size: info.physical,
                rect: finish.rect,
                scale: 2.0,
            })
        );
        let picked = FinishMeta {
            source: FinishSource::Window,
            ..finish
        };
        assert_eq!(confirmed_area(&picked, &info), None);
    }

    #[test]
    fn validate_export_accepts_exact_rgba_body() {
        let info = monitor(1, 0.0, 1728.0, 1117.0, 2.0);
        assert_eq!(
            validate_export(
                &meta(1120, 680),
                Some(CaptureId(4)),
                Some(&info),
                1120 * 680 * 4
            ),
            Ok(())
        );
        assert_eq!(
            validate_export(
                &meta(3456, 2234),
                Some(CaptureId(4)),
                Some(&info),
                3456 * 2234 * 4
            ),
            Ok(())
        );
    }

    #[test]
    fn validate_export_rejects_invalid_input_table() {
        let info = monitor(1, 0.0, 1728.0, 1117.0, 2.0);
        let huge = monitor(1, 0.0, 100_000.0, 100_000.0, 1.0);
        let active = Some(CaptureId(4));
        let other = monitor(2, 0.0, 1728.0, 1117.0, 2.0);
        let cases = [
            (
                meta(10, 10),
                active,
                Some(&other),
                400,
                ExportError::UnknownMonitor,
            ),
            (
                meta(10, 10),
                None,
                Some(&info),
                400,
                ExportError::CaptureNotActive,
            ),
            (
                meta(10, 10),
                Some(CaptureId(5)),
                Some(&info),
                400,
                ExportError::CaptureNotActive,
            ),
            (meta(10, 10), active, None, 400, ExportError::UnknownMonitor),
            (
                meta(0, 0),
                active,
                Some(&info),
                0,
                ExportError::DimensionsOutOfRange {
                    width: 0,
                    height: 0,
                },
            ),
            (
                meta(10, 0),
                active,
                Some(&info),
                0,
                ExportError::DimensionsOutOfRange {
                    width: 10,
                    height: 0,
                },
            ),
            (
                meta(100_000, 100_000),
                active,
                Some(&huge),
                0,
                ExportError::DimensionsOutOfRange {
                    width: 100_000,
                    height: 100_000,
                },
            ),
            (
                meta(16_385, 1),
                active,
                Some(&huge),
                16_385 * 4,
                ExportError::DimensionsOutOfRange {
                    width: 16_385,
                    height: 1,
                },
            ),
            (
                meta(10, 10),
                active,
                Some(&info),
                399,
                ExportError::LengthMismatch {
                    expected: 400,
                    actual: 399,
                },
            ),
            (
                meta(10, 10),
                active,
                Some(&info),
                401,
                ExportError::LengthMismatch {
                    expected: 400,
                    actual: 401,
                },
            ),
            (
                meta(3457, 10),
                active,
                Some(&info),
                3457 * 10 * 4,
                ExportError::LargerThanMonitor,
            ),
            (
                meta(10, 2235),
                active,
                Some(&info),
                10 * 2235 * 4,
                ExportError::LargerThanMonitor,
            ),
        ];
        for (meta, active, monitor, body_len, expected) in cases {
            assert_eq!(
                validate_export(&meta, active, monitor, body_len),
                Err(expected),
                "{meta:?}"
            );
        }
    }

    #[test]
    fn validate_export_accepts_the_dimension_limit() {
        let huge = monitor(1, 0.0, 16_384.0, 16_384.0, 1.0);
        assert_eq!(
            validate_export(
                &meta(MAX_EXPORT_DIM, MAX_EXPORT_DIM),
                Some(CaptureId(4)),
                Some(&huge),
                16_384 * 16_384 * 4
            ),
            Ok(())
        );
    }
}
