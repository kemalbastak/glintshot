use std::fmt;

use serde::{Deserialize, Serialize};

use crate::i18n::Locale;
use crate::redact::Redacted;
use crate::sensitive::{LineCheck, check_lines, holds_private_key};
use crate::store::PictureText;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PictureFailed {
    #[error("the read of the picture was stopped")]
    Stopped,
    #[error("no OCR engine is available")]
    NoEngine,
    #[error("the picture reader did not start")]
    Start,
    #[error("the picture could not be read")]
    Failed,
    #[error("the read of the picture took too long")]
    TimedOut,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PictureLanguages {
    pub app: Locale,
    pub system: Vec<String>,
}

impl PictureLanguages {
    pub fn to_json(&self) -> Result<Vec<u8>, PictureFailed> {
        serde_json::to_vec(self).map_err(|_| PictureFailed::Failed)
    }

    pub fn from_json(json: &[u8]) -> Result<Self, PictureFailed> {
        serde_json::from_slice(json).map_err(|_| PictureFailed::Failed)
    }
}

impl fmt::Debug for PictureLanguages {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PictureLanguages")
            .field("app", &self.app)
            .field("system", &self.system.len())
            .finish()
    }
}

pub trait PictureReader: Send + Sync {
    fn read(
        &self,
        png: &[u8],
        languages: &PictureLanguages,
        go_on: &dyn Fn() -> bool,
    ) -> Result<Option<Redacted<String>>, PictureFailed>;
}

pub fn keep_safe_lines(text: &str) -> PictureText {
    if text.trim().is_empty() {
        return PictureText::Empty;
    }
    if holds_private_key(text) {
        return PictureText::Hidden;
    }
    let lines: Vec<&str> = text.split('\n').collect();
    match check_lines(&lines) {
        LineCheck::Clean => PictureText::Text(text.to_owned()),
        LineCheck::Drop(dropped) => kept_text(&lines, &dropped),
        LineCheck::Spans => PictureText::Hidden,
    }
}

fn kept_text(lines: &[&str], dropped: &[usize]) -> PictureText {
    let kept: Vec<&str> = lines
        .iter()
        .enumerate()
        .filter(|(at, _)| dropped.binary_search(at).is_err())
        .map(|(_, line)| *line)
        .collect();
    if kept.iter().all(|line| line.trim().is_empty()) {
        PictureText::Hidden
    } else {
        PictureText::Text(kept.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn languages_have_one_json_form() {
        let languages = PictureLanguages {
            app: Locale::Tr,
            system: vec!["en-GB".to_owned(), "tr-TR".to_owned()],
        };
        let json = br#"{"app":"tr","system":["en-GB","tr-TR"]}"#;
        assert_eq!(languages.to_json().as_deref(), Ok(json.as_slice()));
        assert_eq!(PictureLanguages::from_json(json), Ok(languages));
        for refused in [
            &b""[..],
            br#"{"app":"xx","system":[]}"#,
            br#"{"app":"en"}"#,
            br#"{"app":"en","system":[]} more"#,
        ] {
            let read = PictureLanguages::from_json(refused);
            assert_eq!(read, Err(PictureFailed::Failed), "{refused:?}");
        }
    }

    const CARD: &str = "4111 1111 1111 1111";

    #[test]
    fn keeps_the_text_without_its_secret_lines() {
        let private_key = ["-----BEG", "IN PRIVATE KEY----- and more words"].concat();
        let kept = |text: &str| PictureText::Text(text.to_owned());
        for (text, read) in [
            (String::new(), PictureText::Empty),
            (" \n\r\n\t\n".to_owned(), PictureText::Empty),
            (
                " Merhaba dünya\n\n  12:30 toplantı \n".to_owned(),
                kept(" Merhaba dünya\n\n  12:30 toplantı \n"),
            ),
            (
                format!("first line\npay with {CARD} now\n third line\nlast line"),
                kept("first line\n third line\nlast line"),
            ),
            (
                format!("pay with {CARD} now\n \nor {CARD} then"),
                PictureText::Hidden,
            ),
            (
                "some words\n4111\n1111\n1111\n1111".to_owned(),
                PictureText::Hidden,
            ),
            (
                format!("some words\n{private_key}\nlast words"),
                PictureText::Hidden,
            ),
        ] {
            assert!(keep_safe_lines(&text) == read, "{text:?}");
        }
    }
}
