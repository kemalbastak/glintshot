use crate::sensitive::{LineCheck, check_lines, holds_private_key};
use crate::store::PictureText;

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
