use super::schema::is_language_tag;
use super::{LanguagePref, Settings, SettingsError};
use crate::filename::validate_pattern;
use crate::image_ops::ImageFormat;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingsPatch {
    SetCopyToClipboard(bool),
    SetShowQuickCard(bool),
    SetPlaySound(bool),
    SetFormat(ImageFormat),
    SetFilenamePattern(String),
    SetLanguage(LanguagePref),
    SetLaunchAtLogin(bool),
}

impl SettingsPatch {
    pub(super) fn apply_to(self, s: &mut Settings) -> Result<(), SettingsError> {
        let general = &mut s.general;
        match self {
            Self::SetCopyToClipboard(on) => general.after_capture.copy_to_clipboard = on,
            Self::SetShowQuickCard(on) => general.after_capture.show_quick_card = on,
            Self::SetPlaySound(on) => general.after_capture.play_sound = on,
            Self::SetFormat(format) => general.save.format = format,
            Self::SetFilenamePattern(pattern) => {
                validate_pattern(&pattern).map_err(|_| SettingsError::Invalid {
                    field: "general.save.filenamePattern",
                    reason: "invalid pattern",
                })?;
                general.save.filename_pattern = pattern;
            }
            Self::SetLanguage(language) => {
                if let LanguagePref::Tag(tag) = &language
                    && !is_language_tag(tag)
                {
                    return Err(SettingsError::Invalid {
                        field: "general.language",
                        reason: "invalid language tag",
                    });
                }
                general.language = language;
            }
            Self::SetLaunchAtLogin(on) => general.launch_at_login = on,
        }
        Ok(())
    }
}
