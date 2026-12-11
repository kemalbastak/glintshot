use super::{LogicalRect, LogicalSize, MonitorInfo};

pub fn overlay_window_frame(m: &MonitorInfo) -> LogicalRect {
    m.logical
}

pub fn place_quick_card(area: LogicalRect, card: LogicalSize, margin: f64) -> LogicalRect {
    let margin = margin.max(0.0);
    let width = card.width.max(0.0).min(area.width);
    let height = card.height.max(0.0).min(area.height);
    LogicalRect {
        x: (area.x + area.width - width - margin).max(area.x),
        y: (area.y + area.height - height - margin).max(area.y),
        width,
        height,
    }
}
