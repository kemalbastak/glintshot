use glintshot_core::errors::PlatformError;
use glintshot_core::system::SoundPlayer;
use windows::Win32::Media::Audio::{PlaySoundW, SND_ALIAS, SND_ASYNC, SND_FLAGS, SND_NODEFAULT};
use windows::core::HSTRING;

use super::win_alias::{
    ALIAS, ASYNC, NO_DEFAULT, SoundRequest, copy_request, played, shutter_request,
};

const _: () = assert!(ALIAS == SND_ALIAS.0);
const _: () = assert!(ASYNC == SND_ASYNC.0);
const _: () = assert!(NO_DEFAULT == SND_NODEFAULT.0);

#[derive(Debug, Default, Clone, Copy)]
pub struct AliasSoundPlayer;

fn play(operation: &'static str, request: SoundRequest) -> Result<(), PlatformError> {
    let alias = HSTRING::from(request.alias);
    let accepted = unsafe { PlaySoundW(&alias, None, SND_FLAGS(request.flags)) };
    played(operation, accepted.as_bool())
}

impl SoundPlayer for AliasSoundPlayer {
    fn play_shutter(&self) -> Result<(), PlatformError> {
        play("play_shutter", shutter_request())
    }

    fn play_copy(&self) -> Result<(), PlatformError> {
        play("play_copy", copy_request())
    }
}
