use super::{Accelerator, KeyCode, Modifiers};
use crate::settings::Platform;

const CMD: Modifiers = Modifiers {
    cmd: true,
    ctrl: false,
    alt: false,
    shift: false,
};
const CMD_SHIFT: Modifiers = Modifiers { shift: true, ..CMD };
const CTRL: Modifiers = Modifiers {
    cmd: false,
    ctrl: true,
    alt: false,
    shift: false,
};
const ALT: Modifiers = Modifiers {
    cmd: false,
    ctrl: false,
    alt: true,
    shift: false,
};
const CTRL_ALT: Modifiers = Modifiers { alt: true, ..CTRL };

const MACOS: [(Modifiers, KeyCode); 6] = [
    (CMD_SHIFT, KeyCode::Digit(3)),
    (CMD_SHIFT, KeyCode::Digit(4)),
    (CMD_SHIFT, KeyCode::Digit(5)),
    (CMD_SHIFT, KeyCode::Digit(6)),
    (CMD, KeyCode::Space),
    (CMD, KeyCode::Tab),
];

const WINDOWS: [(Modifiers, KeyCode); 4] = [
    (CTRL_ALT, KeyCode::Delete),
    (ALT, KeyCode::Tab),
    (ALT, KeyCode::Function(4)),
    (CTRL, KeyCode::Escape),
];

pub fn is_reserved(a: &Accelerator, p: Platform) -> bool {
    let combo = (a.modifiers, a.key);
    match p {
        Platform::MacOs => MACOS.contains(&combo),
        Platform::Windows => {
            a.modifiers.cmd || a.key == KeyCode::PrintScreen || WINDOWS.contains(&combo)
        }
    }
}
