use serde::Deserialize;

use super::CaptureId;
use super::controller::FinishAction;
use crate::geometry::{MonitorId, MonitorInfo};

pub const MAX_EXPORT_DIM: u32 = 16_384;
pub const MAX_FINISH_META_BYTES: usize = 1_024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FinishMeta {
    pub capture: CaptureId,
    pub monitor: MonitorId,
    pub width: u32,
    pub height: u32,
    pub action: FinishAction,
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
    use super::*;
    use crate::capture::mock::monitor;

    fn meta(width: u32, height: u32) -> FinishMeta {
        FinishMeta {
            capture: CaptureId(4),
            monitor: MonitorId(1),
            width,
            height,
            action: FinishAction::Done,
        }
    }

    #[test]
    fn parse_finish_meta_reads_strict_json() {
        let header = r#"{"capture":4,"monitor":1,"width":1120,"height":680,"action":"copy"}"#;
        assert_eq!(
            parse_finish_meta(header),
            Ok(FinishMeta {
                action: FinishAction::Copy,
                ..meta(1120, 680)
            })
        );
        for (action, expected) in [("done", FinishAction::Done), ("save", FinishAction::Save)] {
            let header =
                format!(r#"{{"capture":4,"monitor":1,"width":1,"height":1,"action":"{action}"}}"#);
            assert_eq!(parse_finish_meta(&header).map(|m| m.action), Ok(expected));
        }
    }

    #[test]
    fn parse_finish_meta_rejects_invalid_input_table() {
        let oversized = format!(
            r#"{{"capture":4,"monitor":1,"width":1,"height":1,"action":"done"{}}}"#,
            " ".repeat(MAX_FINISH_META_BYTES)
        );
        let cases = [
            "",
            "not json",
            r#"{"capture":-1,"monitor":1,"width":1,"height":1,"action":"done"}"#,
            r#"{"capture":4,"monitor":1.5,"width":1,"height":1,"action":"done"}"#,
            r#"{"capture":"4","monitor":1,"width":1,"height":1,"action":"done"}"#,
            r#"{"capture":4,"monitor":1,"width":1,"height":1,"action":"delete"}"#,
            r#"{"capture":4,"monitor":1,"width":1,"height":1}"#,
            r#"{"capture":4,"monitor":1,"width":1,"height":1,"action":"done","path":"../../etc/passwd"}"#,
            r#"{"capture":4,"monitor":1,"width":4294967296,"height":1,"action":"done"}"#,
            oversized.as_str(),
        ];
        for case in cases {
            assert_eq!(
                parse_finish_meta(case),
                Err(ExportError::InvalidMeta),
                "{}",
                &case[..case.len().min(80)]
            );
        }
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
