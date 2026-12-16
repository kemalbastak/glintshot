use glintshot_core::errors::PlatformError;

pub const ASYNC: u32 = 0x0000_0001;
pub const NO_DEFAULT: u32 = 0x0000_0002;
pub const ALIAS: u32 = 0x0001_0000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SoundRequest {
    pub alias: &'static str,
    pub flags: u32,
}

pub fn shutter_request() -> SoundRequest {
    SoundRequest {
        alias: "SystemAsterisk",
        flags: ALIAS | ASYNC | NO_DEFAULT,
    }
}

pub fn copy_request() -> SoundRequest {
    SoundRequest {
        alias: "SystemDefault",
        ..shutter_request()
    }
}

pub fn played(operation: &'static str, accepted: bool) -> Result<(), PlatformError> {
    if accepted {
        Ok(())
    } else {
        Err(PlatformError::Unavailable { operation })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_sounds_are_system_sounds_that_neither_wait_nor_beep_instead() {
        for (request, alias) in [
            (shutter_request(), "SystemAsterisk"),
            (copy_request(), "SystemDefault"),
        ] {
            let flags = 0x1 | 0x2 | 0x1_0000;
            assert_eq!(request, SoundRequest { alias, flags });
        }
    }

    #[test]
    fn a_refused_sound_is_an_error() {
        assert_eq!(played("play_copy", true), Ok(()));
        assert_eq!(
            played("play_copy", false),
            Err(PlatformError::Unavailable {
                operation: "play_copy"
            })
        );
    }
}
