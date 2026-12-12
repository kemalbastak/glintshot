use serde::{Serialize, Serializer};

use crate::geometry::LogicalSize;
use crate::shots::ShotId;

pub const AUTO_DISMISS_MS: u64 = 6_000;
pub const CARD_SIZE: LogicalSize = LogicalSize {
    width: 380.0,
    height: 290.0,
};
pub const CARD_MARGIN: f64 = 20.0;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum CardStatus {
    Copied,
    Saved { file_name: String },
    Plain,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuickCardView {
    #[serde(serialize_with = "shot_id_number")]
    pub shot_id: ShotId,
    pub width: u32,
    pub height: u32,
    pub status: CardStatus,
}

fn shot_id_number<S: Serializer>(id: &ShotId, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_u64(id.0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PauseReason {
    Hover = 1,
    Drag = 2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DismissTimer {
    deadline: Option<u64>,
    remaining: u64,
    generation: u64,
    paused_by: u8,
}

impl DismissTimer {
    pub fn start(now_ms: u64) -> Self {
        Self {
            deadline: Some(now_ms.saturating_add(AUTO_DISMISS_MS)),
            remaining: AUTO_DISMISS_MS,
            generation: 0,
            paused_by: 0,
        }
    }

    pub fn pause(&mut self, now_ms: u64, reason: PauseReason) {
        self.paused_by |= reason as u8;
        if let Some(deadline) = self.deadline.take() {
            self.remaining = deadline.saturating_sub(now_ms);
            self.generation += 1;
        }
    }

    pub fn resume(&mut self, now_ms: u64, reason: PauseReason) -> Option<u64> {
        self.paused_by &= !(reason as u8);
        if self.paused_by != 0 {
            return None;
        }
        Some(match self.deadline {
            Some(deadline) => deadline.saturating_sub(now_ms),
            None => {
                self.deadline = Some(now_ms.saturating_add(self.remaining));
                self.generation += 1;
                self.remaining
            }
        })
    }

    pub fn is_due(&self, now_ms: u64) -> bool {
        self.deadline.is_some_and(|deadline| now_ms >= deadline)
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::{LogicalRect, place_quick_card};

    #[test]
    fn dismiss_timer_is_due_after_six_seconds() {
        let timer = DismissTimer::start(1_000);
        assert_eq!(timer.generation(), 0);
        assert!(!timer.is_due(1_000));
        assert!(!timer.is_due(6_999));
        assert!(timer.is_due(7_000));
        assert!(timer.is_due(9_000));
    }

    #[test]
    fn dismiss_timer_pause_keeps_remaining_until_resume() {
        for reason in [PauseReason::Hover, PauseReason::Drag] {
            let mut timer = DismissTimer::start(1_000);
            timer.pause(3_000, reason);
            assert_eq!(timer.generation(), 1);
            assert!(!timer.is_due(1_000_000));
            assert_eq!(timer.resume(10_000, reason), Some(4_000));
            assert_eq!(timer.generation(), 2);
            assert!(!timer.is_due(13_999));
            assert!(timer.is_due(14_000));
        }
    }

    #[test]
    fn dismiss_timer_repeated_pause_and_resume_are_idempotent() {
        let mut timer = DismissTimer::start(0);
        timer.pause(1_000, PauseReason::Hover);
        timer.pause(4_000, PauseReason::Hover);
        assert_eq!(timer.generation(), 1);
        assert_eq!(timer.resume(5_000, PauseReason::Hover), Some(5_000));
        assert_eq!(timer.resume(7_000, PauseReason::Hover), Some(3_000));
        assert_eq!(timer.generation(), 2);
        assert!(timer.is_due(10_000));
    }

    #[test]
    fn dismiss_timer_paused_past_the_deadline_is_due_on_resume() {
        let mut timer = DismissTimer::start(0);
        timer.pause(9_000, PauseReason::Hover);
        assert!(!timer.is_due(9_000));
        assert_eq!(timer.resume(9_500, PauseReason::Hover), Some(0));
        assert!(timer.is_due(9_500));
    }

    #[test]
    fn dismiss_timer_runs_only_when_no_reason_is_left() {
        use PauseReason::{Drag, Hover};
        for (first, last) in [(Hover, Drag), (Drag, Hover)] {
            let mut timer = DismissTimer::start(0);
            timer.pause(1_000, Hover);
            timer.pause(2_000, Drag);
            assert_eq!(timer.resume(3_000, first), None);
            assert_eq!(timer.resume(4_000, first), None);
            assert!(!timer.is_due(1_000_000));
            assert_eq!(timer.resume(5_000, last), Some(5_000));
            assert!(!timer.is_due(9_999));
            assert!(timer.is_due(10_000));
        }
    }

    #[test]
    fn card_constants_place_inside_a_work_area() {
        let area = LogicalRect {
            x: 0.0,
            y: 25.0,
            width: 1_728.0,
            height: 1_092.0,
        };
        let placed = place_quick_card(area, CARD_SIZE, CARD_MARGIN);
        assert_eq!(
            placed,
            LogicalRect {
                x: 1_328.0,
                y: 807.0,
                width: 380.0,
                height: 290.0
            }
        );
        assert_eq!(AUTO_DISMISS_MS, 6_000);
    }

    #[test]
    fn quick_card_view_serializes_camel_case() {
        let view = QuickCardView {
            shot_id: ShotId(12),
            width: 1_120,
            height: 680,
            status: CardStatus::Saved {
                file_name: "Shot.png".to_owned(),
            },
        };
        assert_eq!(
            serde_json::to_value(&view).unwrap(),
            serde_json::json!({
                "shotId": 12,
                "width": 1120,
                "height": 680,
                "status": { "kind": "saved", "fileName": "Shot.png" }
            })
        );
        assert_eq!(
            serde_json::to_value(CardStatus::Copied).unwrap(),
            serde_json::json!({ "kind": "copied" })
        );
        assert_eq!(
            serde_json::to_value(CardStatus::Plain).unwrap(),
            serde_json::json!({ "kind": "plain" })
        );
    }
}
