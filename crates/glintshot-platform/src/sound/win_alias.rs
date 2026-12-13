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

pub fn played(accepted: bool) -> Result<(), PlatformError> {
    if accepted {
        Ok(())
    } else {
        Err(PlatformError::Unavailable {
            operation: "play_shutter",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shutter_is_a_system_sound_that_neither_waits_nor_beeps_instead() {
        assert_eq!(
            shutter_request(),
            SoundRequest {
                alias: "SystemAsterisk",
                flags: 0x1 | 0x2 | 0x1_0000,
            }
        );
    }

    #[test]
    fn a_refused_sound_is_an_error() {
        assert_eq!(played(true), Ok(()));
        assert_eq!(
            played(false),
            Err(PlatformError::Unavailable {
                operation: "play_shutter"
            })
        );
    }
}
