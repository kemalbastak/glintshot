use std::collections::BTreeMap;

use glintshot_core::app_state::{ToolId, ToolState};
use glintshot_core::capture::controller::CloseReason;
use glintshot_core::capture::frame_cache::{FrameEncoding, FrameMeta};
use glintshot_core::geometry::{LogicalRect, MonitorInfo};
use glintshot_core::settings::{Platform, Settings};
use glintshot_core::ui_port::{ToastAction, ToastSpec};
use serde::Serialize;

pub use glintshot_core::quick_card::{CardStatus, QuickCardView};

const TOOL_IDS: [ToolId; 9] = [
    ToolId::Rect,
    ToolId::Ellipse,
    ToolId::Line,
    ToolId::Arrow,
    ToolId::Pen,
    ToolId::Highlighter,
    ToolId::Mosaic,
    ToolId::Text,
    ToolId::Step,
];

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MonitorView {
    pub id: u32,
    pub logical: LogicalRect,
    pub physical_width: u32,
    pub physical_height: u32,
    pub scale: f64,
}

impl From<&MonitorInfo> for MonitorView {
    fn from(m: &MonitorInfo) -> Self {
        Self {
            id: m.id.0,
            logical: m.logical,
            physical_width: m.physical.width,
            physical_height: m.physical.height,
            scale: m.scale.get(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FrameMetaView {
    pub width: u32,
    pub height: u32,
    pub encoding: &'static str,
}

impl From<&FrameMeta> for FrameMetaView {
    fn from(m: &FrameMeta) -> Self {
        Self {
            width: m.width,
            height: m.height,
            encoding: match m.encoding {
                FrameEncoding::Rgba8 => "rgba8",
                FrameEncoding::Png => "png",
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolDefaultsView {
    pub tool: Option<&'static str>,
    pub color: String,
    pub stroke: &'static str,
    pub font_size_pt: u8,
    pub mosaic_intensity: u8,
    pub tool_keys: BTreeMap<&'static str, String>,
    pub remember_last_tool: bool,
    pub save_retina_2x: bool,
}

impl ToolDefaultsView {
    pub fn new(settings: &Settings, last_tool: Option<&ToolState>) -> Self {
        let editor = &settings.editor;
        let keys = &settings.shortcuts.tools;
        let remembered = last_tool.filter(|_| editor.remember_last_tool);
        let tool_keys = TOOL_IDS
            .iter()
            .map(|id| {
                let key = match id {
                    ToolId::Rect => keys.rect,
                    ToolId::Ellipse => keys.ellipse,
                    ToolId::Line => keys.line,
                    ToolId::Arrow => keys.arrow,
                    ToolId::Pen => keys.pen,
                    ToolId::Highlighter => keys.highlight,
                    ToolId::Mosaic => keys.mosaic,
                    ToolId::Text => keys.text,
                    ToolId::Step => keys.step,
                };
                (id.as_str(), key.to_string())
            })
            .collect();
        Self {
            tool: remembered.and_then(|s| s.tool).map(ToolId::as_str),
            color: remembered
                .map_or(&editor.default_color, |s| &s.color)
                .as_str()
                .to_owned(),
            stroke: remembered
                .map_or(editor.stroke_width, |s| s.stroke)
                .as_str(),
            font_size_pt: editor.font_size_pt,
            mosaic_intensity: editor.mosaic_intensity,
            tool_keys,
            remember_last_tool: editor.remember_last_tool,
            save_retina_2x: editor.save_retina_2x,
        }
    }
}

pub fn platform_name(platform: Platform) -> &'static str {
    match platform {
        Platform::MacOs => "macos",
        Platform::Windows => "windows",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureBeginEvent {
    pub capture_id: u64,
    pub monitor: MonitorView,
    pub frame: FrameMetaView,
    pub tools: ToolDefaultsView,
    pub platform: &'static str,
    pub cursor_here: bool,
}

pub fn close_reason_name(reason: &CloseReason) -> &'static str {
    match reason {
        CloseReason::Finished(_) => "finished",
        CloseReason::Cancelled => "cancelled",
        CloseReason::DisplayChanged => "displayChanged",
        CloseReason::Failed => "failed",
        CloseReason::PaintTimeout => "paintTimeout",
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureEndEvent {
    pub capture_id: u64,
    pub reason: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuickCardHideEvent {
    pub shot_id: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToastActionView {
    pub id: &'static str,
    pub label_key: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ToastView {
    pub id: u64,
    pub key: &'static str,
    pub params: BTreeMap<&'static str, String>,
    pub action: Option<ToastActionView>,
}

impl From<&ToastSpec> for ToastView {
    fn from(spec: &ToastSpec) -> Self {
        Self {
            id: spec.id.0,
            key: spec.key.i18n_key(),
            params: spec.params.clone(),
            action: spec.action.map(|action| match action {
                ToastAction::ChooseFolder { .. } => ToastActionView {
                    id: "chooseFolder",
                    label_key: "toast.action.chooseFolder",
                },
            }),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ToastHideEvent {
    pub id: u64,
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use glintshot_core::capture::controller::ToastKey;
    use glintshot_core::settings::HexColor;
    use glintshot_core::settings::StrokeWidth;
    use glintshot_core::shots::ShotId;
    use glintshot_core::ui_port::ToastId;
    use serde_json::json;

    use super::*;

    #[test]
    fn quick_card_view_serialises_to_the_ts_wire_shape() {
        let saved = QuickCardView {
            shot_id: ShotId(7),
            width: 1120,
            height: 680,
            status: CardStatus::Saved {
                file_name: "a.png".to_owned(),
            },
        };
        assert_eq!(
            serde_json::to_value(&saved).unwrap(),
            json!({"shotId": 7, "width": 1120, "height": 680, "status": {"kind": "saved", "fileName": "a.png"}})
        );
        let plain = QuickCardView {
            status: CardStatus::Plain,
            ..saved
        };
        assert_eq!(
            serde_json::to_value(&plain).unwrap()["status"],
            json!({"kind": "plain"})
        );
    }

    #[test]
    fn toast_view_carries_i18n_key_and_action() {
        let spec = ToastSpec {
            id: ToastId(9),
            key: ToastKey::SaveFailed,
            params: BTreeMap::from([("folder", "Glintshot".to_owned())]),
            action: Some(ToastAction::ChooseFolder { shot: ShotId(1) }),
        };
        assert_eq!(
            serde_json::to_value(ToastView::from(&spec)).unwrap(),
            json!({
                "id": 9,
                "key": "toast.saveFailed",
                "params": {"folder": "Glintshot"},
                "action": {"id": "chooseFolder", "labelKey": "toast.action.chooseFolder"}
            })
        );
        assert_eq!(
            serde_json::to_value(ToastHideEvent { id: 9 }).unwrap(),
            json!({"id": 9})
        );
    }

    #[test]
    fn tool_defaults_use_last_tool_only_when_remembered() {
        let mut settings = Settings::defaults(Platform::MacOs, Path::new("/p"));
        let last = ToolState {
            tool: Some(ToolId::Arrow),
            color: HexColor::parse("#112233").unwrap(),
            stroke: StrokeWidth::Thick,
        };
        settings.editor.remember_last_tool = true;
        let remembered =
            serde_json::to_value(ToolDefaultsView::new(&settings, Some(&last))).unwrap();
        assert_eq!(remembered["tool"], json!("arrow"));
        assert_eq!(remembered["color"], json!("#112233"));
        assert_eq!(remembered["stroke"], json!("thick"));
        assert_eq!(remembered["toolKeys"].as_object().unwrap().len(), 9);
        assert!(remembered["toolKeys"]["highlighter"].is_string());

        settings.editor.remember_last_tool = false;
        let fresh = serde_json::to_value(ToolDefaultsView::new(&settings, Some(&last))).unwrap();
        assert_eq!(fresh["tool"], json!(null));
        assert_eq!(
            fresh["color"],
            json!(settings.editor.default_color.as_str())
        );
    }

    #[test]
    fn capture_end_reason_names_match_ts() {
        let names: Vec<&str> = [
            CloseReason::Cancelled,
            CloseReason::DisplayChanged,
            CloseReason::Failed,
            CloseReason::PaintTimeout,
        ]
        .iter()
        .map(close_reason_name)
        .collect();
        assert_eq!(
            names,
            ["cancelled", "displayChanged", "failed", "paintTimeout"]
        );
        assert_eq!(
            serde_json::to_value(CaptureEndEvent {
                capture_id: 4,
                reason: "finished"
            })
            .unwrap(),
            json!({"captureId": 4, "reason": "finished"})
        );
    }
}
