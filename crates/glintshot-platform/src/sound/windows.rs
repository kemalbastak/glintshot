use glintshot_core::errors::PlatformError;
use glintshot_core::system::SoundPlayer;

#[derive(Debug, Default, Clone, Copy)]
pub struct UnsupportedSound;

impl SoundPlayer for UnsupportedSound {
    fn play_shutter(&self) -> Result<(), PlatformError> {
        Err(PlatformError::Unsupported {
            operation: "play_shutter",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn play_shutter_is_unsupported() {
        assert_eq!(
            UnsupportedSound.play_shutter(),
            Err(PlatformError::Unsupported {
                operation: "play_shutter"
            })
        );
    }
}
