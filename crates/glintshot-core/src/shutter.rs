use crate::capture::controller::FinishAction;
use crate::settings::AfterCapture;

pub const FLASH_MS: u64 = 180;
pub const FLASH_ALPHA: f64 = 0.7;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShutterPlan {
    pub flash: bool,
    pub sound: bool,
}

pub fn shutter_plan(action: FinishAction, after: &AfterCapture, reduced: bool) -> ShutterPlan {
    let picture = action != FinishAction::Ocr;
    ShutterPlan {
        flash: picture && after.shutter_effect && !reduced,
        sound: picture && after.play_sound,
    }
}

pub fn flash_alpha(elapsed_ms: u64) -> f64 {
    let left = FLASH_MS.saturating_sub(elapsed_ms) as f64 / FLASH_MS as f64;
    FLASH_ALPHA * left * left
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_picture_flashes_and_sounds_and_reduced_motion_mutes_only_the_flash() {
        for action in [
            FinishAction::Done,
            FinishAction::Copy,
            FinishAction::Save,
            FinishAction::Pin,
            FinishAction::Ocr,
        ] {
            for bits in 0..8_u8 {
                let (effect, sound, reduced) = (bits & 1 != 0, bits & 2 != 0, bits & 4 != 0);
                let after = AfterCapture {
                    copy_to_clipboard: false,
                    show_quick_card: false,
                    play_sound: sound,
                    shutter_effect: effect,
                };
                let picture = action != FinishAction::Ocr;
                assert_eq!(
                    shutter_plan(action, &after, reduced),
                    ShutterPlan {
                        flash: picture && effect && !reduced,
                        sound: picture && sound,
                    },
                    "{action:?} effect={effect} sound={sound} reduced={reduced}"
                );
            }
        }
    }

    #[test]
    fn the_flash_starts_at_seven_tenths_and_falls_until_it_is_gone() {
        assert!((flash_alpha(0) - 0.7).abs() < 1e-12);
        assert!((flash_alpha(90) - 0.175).abs() < 1e-12);
        for ms in 0..180 {
            assert!(flash_alpha(ms) > flash_alpha(ms + 1), "{ms}");
        }
        for ms in [180, 181, u64::MAX] {
            assert_eq!(flash_alpha(ms), 0.0, "{ms}");
        }
    }
}
