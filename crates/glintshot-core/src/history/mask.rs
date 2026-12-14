use std::fmt;

use crate::sensitive::SensitiveKind;

#[derive(Clone, PartialEq, Eq)]
pub struct Shown {
    pub masked: bool,
    pub tail: Option<String>,
    pub preview: Option<String>,
    pub title: Option<String>,
}

impl fmt::Debug for Shown {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Shown")
            .field("masked", &self.masked)
            .field("tail_len", &self.tail.as_ref().map(String::len))
            .field("preview_len", &self.preview.as_ref().map(String::len))
            .field("title_len", &self.title.as_ref().map(String::len))
            .finish()
    }
}

pub fn shown(
    sensitive: Option<SensitiveKind>,
    tail: Option<String>,
    preview: Option<String>,
    title: Option<String>,
    mask_sensitive: bool,
) -> Shown {
    if sensitive.is_some() && mask_sensitive {
        Shown {
            masked: true,
            tail,
            preview: None,
            title: None,
        }
    } else {
        Shown {
            masked: false,
            tail: None,
            preview,
            title,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CARD: Option<SensitiveKind> = Some(SensitiveKind::Card);

    fn shown_row(sensitive: Option<SensitiveKind>, mask_sensitive: bool) -> Shown {
        let text = |value: &str| Some(value.to_owned());
        shown(
            sensitive,
            text("1111"),
            text("full text"),
            text("a title"),
            mask_sensitive,
        )
    }

    #[test]
    fn shown_masks() {
        let masked = shown_row(CARD, true);
        assert!(masked.masked);
        assert_eq!(masked.tail.as_deref(), Some("1111"));
        assert_eq!((masked.preview, masked.title), (None, None));

        for (sensitive, mask_sensitive) in [(CARD, false), (None, true)] {
            let plain = shown_row(sensitive, mask_sensitive);
            assert!(!plain.masked, "{sensitive:?}");
            assert_eq!(plain.tail, None, "{sensitive:?}");
            assert_eq!(plain.preview.as_deref(), Some("full text"));
            assert_eq!(plain.title.as_deref(), Some("a title"));
        }
    }

    #[test]
    fn shown_debug_has_lengths_only() {
        assert_eq!(
            format!("{:?}", shown_row(CARD, false)),
            "Shown { masked: false, tail_len: None, preview_len: Some(9), title_len: Some(7) }"
        );
    }
}
