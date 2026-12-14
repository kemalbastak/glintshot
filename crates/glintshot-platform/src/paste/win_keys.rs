use glintshot_core::clipboard::PasteError;
use glintshot_core::errors::PlatformError;

const CONTROL: u16 = 0x11;
const V: u16 = 0x56;
const LEFT_SHIFT: u16 = 0xa0;
const RIGHT_SHIFT: u16 = 0xa1;
const LEFT_CONTROL: u16 = 0xa2;
const RIGHT_CONTROL: u16 = 0xa3;
const LEFT_ALT: u16 = 0xa4;
const RIGHT_ALT: u16 = 0xa5;
const LEFT_WIN: u16 = 0x5b;
const RIGHT_WIN: u16 = 0x5c;

pub const MODIFIERS: [u16; 8] = [
    LEFT_SHIFT,
    RIGHT_SHIFT,
    LEFT_CONTROL,
    RIGHT_CONTROL,
    LEFT_ALT,
    RIGHT_ALT,
    LEFT_WIN,
    RIGHT_WIN,
];

const NO_SUCH_PROCESS: i64 = 0x8007_0057_u32.cast_signed() as i64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyStroke {
    pub key: u16,
    pub down: bool,
    pub extended: bool,
}

fn stroke(key: u16, down: bool) -> KeyStroke {
    KeyStroke {
        key,
        down,
        extended: matches!(key, RIGHT_CONTROL | RIGHT_ALT | LEFT_WIN | RIGHT_WIN),
    }
}

pub fn paste_keys(held: &[u16]) -> Vec<KeyStroke> {
    let released = held.iter().map(|key| stroke(*key, false));
    released
        .chain([
            stroke(CONTROL, true),
            stroke(V, true),
            stroke(V, false),
            stroke(CONTROL, false),
        ])
        .collect()
}

pub fn check_integrity(own: u32, target: Result<u32, PlatformError>) -> Result<(), PasteError> {
    match target {
        Ok(level) if level <= own => Ok(()),
        Err(PlatformError::Os {
            code: NO_SUCH_PROCESS,
            ..
        }) => Err(PasteError::TargetGone),
        _ => Err(PasteError::TargetElevated),
    }
}

pub fn check_front(front: Option<u32>, target: u32) -> Result<(), PasteError> {
    (front == Some(target))
        .then_some(())
        .ok_or(PasteError::TargetGone)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(key: u16, down: bool) -> KeyStroke {
        KeyStroke {
            key,
            down,
            extended: false,
        }
    }

    #[test]
    fn held_modifiers_are_released_before_control_and_v() {
        let paste = [
            plain(0x11, true),
            plain(0x56, true),
            plain(0x56, false),
            plain(0x11, false),
        ];
        assert_eq!(paste_keys(&[]), paste);

        let right_alt = KeyStroke {
            extended: true,
            ..plain(0xa5, false)
        };
        for (held, released) in [
            ([0xa0, 0xa4], [plain(0xa0, false), plain(0xa4, false)]),
            ([0xa1, 0xa5], [plain(0xa1, false), right_alt]),
        ] {
            assert_eq!(paste_keys(&held), [&released[..], &paste].concat());
        }
    }

    #[test]
    fn a_target_that_is_not_in_front_is_refused() {
        for (front, expected) in [
            (Some(412), Ok(())),
            (Some(413), Err(PasteError::TargetGone)),
            (None, Err(PasteError::TargetGone)),
        ] {
            assert_eq!(check_front(front, 412), expected, "{front:?}");
        }
    }

    #[test]
    fn a_target_with_higher_or_unknown_rights_is_refused() {
        const MEDIUM: u32 = 0x2000;
        let os = |code| PlatformError::Os {
            operation: "open_process",
            code,
        };
        let access_denied = os(-2_147_024_891);
        let invalid_parameter = os(-2_147_024_809);
        for (target, expected) in [
            (Ok(MEDIUM), Ok(())),
            (Ok(MEDIUM - 1), Ok(())),
            (Ok(MEDIUM + 1), Err(PasteError::TargetElevated)),
            (Err(access_denied), Err(PasteError::TargetElevated)),
            (Err(invalid_parameter), Err(PasteError::TargetGone)),
        ] {
            assert_eq!(check_integrity(MEDIUM, target), expected, "{target:?}");
        }
    }
}
