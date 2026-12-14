mod code;
mod color;
mod link;

use std::fmt;

use crate::clipboard::ClipboardKind;
use crate::settings::ClipboardTypes;
use crate::system::AppIdentity;

use super::content::{Body, ClipText, Snapshot, storable_files};
use super::limits::ALTERNATE_MAX_BYTES;

#[derive(Clone, PartialEq, Eq)]
pub struct Classified {
    pub kind: ClipboardKind,
    pub body: Body,
    pub html: Option<Vec<u8>>,
    pub rtf: Option<Vec<u8>>,
    pub title: Option<String>,
}

impl fmt::Debug for Classified {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Classified")
            .field("kind", &self.kind)
            .field("body", &self.body)
            .field("html_len", &self.html.as_ref().map(Vec::len))
            .field("rtf_len", &self.rtf.as_ref().map(Vec::len))
            .field("title_len", &self.title.as_ref().map(String::len))
            .finish()
    }
}

pub fn classify(snapshot: Snapshot, source: Option<&AppIdentity>) -> Option<Classified> {
    let Snapshot {
        text,
        html,
        rtf,
        image,
        files,
    } = snapshot;
    if !files.is_empty() {
        let files = storable_files(&files);
        return (!files.is_empty())
            .then(|| without_alternates(ClipboardKind::File, Body::Files(files)));
    }
    let text = text
        .filter(|text| !text.text.trim().is_empty())
        .map(|text| ClipText::limited(text.text, text.full_len));
    match (text, image) {
        (text, Some(image)) if image_wins(text.as_ref().map(|text| text.text.as_str())) => {
            Some(without_alternates(ClipboardKind::Image, Body::Image(image)))
        }
        (Some(text), _) => Some(classify_text(
            text,
            storable_alternate(html),
            storable_alternate(rtf),
            source,
        )),
        (None, _) => None,
    }
}

pub(super) fn image_wins(text: Option<&str>) -> bool {
    text.is_none_or(|text| text.trim().is_empty() || link::is_link(text))
}

fn without_alternates(kind: ClipboardKind, body: Body) -> Classified {
    Classified {
        kind,
        body,
        html: None,
        rtf: None,
        title: None,
    }
}

fn storable_alternate(bytes: Option<Vec<u8>>) -> Option<Vec<u8>> {
    bytes.filter(|bytes| (1..=ALTERNATE_MAX_BYTES).contains(&bytes.len()))
}

fn classify_text(
    text: ClipText,
    html: Option<Vec<u8>>,
    rtf: Option<Vec<u8>>,
    source: Option<&AppIdentity>,
) -> Classified {
    let app_id = source.and_then(|app| app.app_id.as_deref());
    let kind = if color::is_color(&text.text) {
        ClipboardKind::Color
    } else if link::is_link(&text.text) {
        ClipboardKind::Link
    } else if code::is_code(&text.text, app_id) {
        ClipboardKind::Code
    } else if html.is_some() || rtf.is_some() {
        ClipboardKind::RichText
    } else {
        ClipboardKind::Text
    };
    let title = html
        .as_deref()
        .filter(|_| kind == ClipboardKind::Link)
        .and_then(link::title);
    Classified {
        kind,
        body: Body::Text(text),
        html,
        rtf,
        title,
    }
}

pub fn allowed(kind: ClipboardKind, types: &ClipboardTypes) -> bool {
    match kind {
        ClipboardKind::Text | ClipboardKind::RichText | ClipboardKind::Code => types.text,
        ClipboardKind::Image | ClipboardKind::Screenshot => types.image,
        ClipboardKind::Link => types.link,
        ClipboardKind::File => types.file,
        ClipboardKind::Color => types.color,
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::history::content::{ClipImage, ClipText};
    use crate::history::limits::{ALTERNATE_MAX_BYTES, TITLE_MAX_CHARS};

    const TERMINAL: &str = "com.apple.Terminal";
    const ROOT: &str = if cfg!(windows) { "C:/" } else { "/" };

    fn text(text: &str) -> Snapshot {
        Snapshot {
            text: Some(ClipText {
                text: text.to_owned(),
                full_len: text.len(),
            }),
            ..Snapshot::default()
        }
    }

    fn with_html(plain: &str, html: &str) -> Snapshot {
        Snapshot {
            html: Some(html.as_bytes().to_vec()),
            ..text(plain)
        }
    }

    fn image() -> Option<ClipImage> {
        Some(ClipImage {
            rgba: vec![9; 4],
            width: 1,
            height: 1,
            png: None,
        })
    }

    fn kind_of(snapshot: Snapshot) -> Option<ClipboardKind> {
        classify(snapshot, None).map(|item| item.kind)
    }

    fn kind_from(plain: &str, app_id: &str) -> Option<ClipboardKind> {
        let source = AppIdentity {
            pid: 1,
            name: "App".to_owned(),
            app_id: Some(app_id.to_owned()),
        };
        classify(text(plain), Some(&source)).map(|item| item.kind)
    }

    #[test]
    fn links() {
        for link in [
            "https://example.com/a?b=c#d",
            "  HTTP://user:pw@localhost:8080\n",
            "ftp://[::1]/file",
            "mailto:a@example.com?subject=Hi",
            "https://türkiye.example",
        ] {
            assert_eq!(kind_of(text(link)), Some(ClipboardKind::Link), "{link}");
        }
        for other in [
            "foo bar",
            "https://",
            "https:///path",
            "https://user@",
            "https://example.com:port",
            "https://[]/",
            "https://a.example b",
            "https://a.example\nhttps://b.example",
            "example.com",
            "mailto:nobody",
            "mailto:@example.com",
            "file:///etc/hosts",
            "javascript:alert(1)",
        ] {
            assert_eq!(kind_of(text(other)), Some(ClipboardKind::Text), "{other}");
        }
    }

    #[test]
    fn colors() {
        for color in [
            "#fff",
            "#FFF8",
            " #A1b2C3 ",
            "#A1b2C3d4",
            "rgb(1, 2, 3)",
            "RGBA(1, 2, 3, .5)",
            "rgb(10% 20% 30% / 50%)",
            "hsl(120deg 50% 50%)",
            "hsla(120, 50%, 50%, 0.3)",
        ] {
            assert_eq!(kind_of(text(color)), Some(ClipboardKind::Color), "{color}");
        }
        for other in [
            "#GGG",
            "#ff",
            "#fffff",
            "#fffffffff",
            "fff",
            "#fff #000",
            "rgb(1, 2)",
            "rgb(1, 2, 3, 4, 5)",
            "rgb(1, 2, inf)",
            "rgb(1, 2, 3",
            "rgb(a, b, c)",
            "rgb(1 2 3 / 4 / 5)",
            "hsv(1, 2, 3)",
        ] {
            assert_eq!(kind_of(text(other)), Some(ClipboardKind::Text), "{other}");
        }
    }

    #[test]
    fn code() {
        for code in [
            "fn main() {\n    run();\n}",
            "def area(r):\n    return r * r",
            "let a = 1;\nlet b = 2;",
            "{\n  \"a\": 1\n}",
            "SELECT id FROM items\nWHERE id = 1;",
        ] {
            assert_eq!(kind_of(text(code)), Some(ClipboardKind::Code), "{code}");
        }
        for other in [
            "a;",
            "fn main() { run(); }",
            "We came;\nwe saw;",
            "Shopping\n  milk\n  bread",
            "let me know\n  tomorrow",
            "Hello,\nsee you at 10.",
        ] {
            assert_eq!(kind_of(text(other)), Some(ClipboardKind::Text), "{other}");
        }
    }

    #[test]
    fn one_code_signal_is_enough_from_a_terminal_or_ide() {
        for (app_id, expected) in [
            (TERMINAL, ClipboardKind::Code),
            ("com.jetbrains.rustrover", ClipboardKind::Code),
            (r"C:\Tools\code.exe", ClipboardKind::Code),
            ("com.apple.finder", ClipboardKind::Text),
            ("com.jetbrainsfake", ClipboardKind::Text),
        ] {
            assert_eq!(kind_from("a;", app_id), Some(expected), "{app_id}");
        }
        assert_eq!(kind_from("plain", TERMINAL), Some(ClipboardKind::Text));
    }

    #[test]
    fn primary_choice() {
        let files = vec![PathBuf::from(format!("{ROOT}a.txt"))];
        let everything = Snapshot {
            image: image(),
            files: files.clone(),
            ..text("a.txt")
        };
        let item = classify(everything, None).unwrap();
        assert_eq!(item.kind, ClipboardKind::File);
        assert_eq!(item.body, Body::Files(files));

        for (plain, expected) in [
            (Some("a table"), ClipboardKind::Text),
            (Some("#fff"), ClipboardKind::Color),
            (Some(" https://example.com/a.png "), ClipboardKind::Image),
            (Some(" \n"), ClipboardKind::Image),
            (None, ClipboardKind::Image),
        ] {
            let snapshot = Snapshot {
                image: image(),
                ..plain.map(text).unwrap_or_default()
            };
            assert_eq!(kind_of(snapshot), Some(expected), "{plain:?}");
        }

        for blank in [
            text(""),
            text(" \r\n\t"),
            Snapshot::default(),
            with_html("", "<b>a</b>"),
        ] {
            assert_eq!(kind_of(blank.clone()), None, "{blank:?}");
        }
    }

    #[test]
    fn files() {
        let path = |name: &str| PathBuf::from(format!("{ROOT}{name}"));
        let three = vec![path("a.txt"), path("b.png"), path("c")];
        let copied = |snapshot: Snapshot| Snapshot {
            files: three.clone(),
            ..snapshot
        };
        for snapshot in [
            copied(Snapshot::default()),
            copied(text("https://example.com")),
            copied(Snapshot {
                image: image(),
                ..Snapshot::default()
            }),
        ] {
            let item = classify(snapshot.clone(), None).unwrap();
            assert_eq!(item.kind, ClipboardKind::File, "{snapshot:?}");
            assert_eq!(item.body, Body::Files(three.clone()), "{snapshot:?}");
        }
        for path_text in ["/Users/me/a.txt", r"C:\Users\me\a.txt"] {
            assert_eq!(
                kind_of(text(path_text)),
                Some(ClipboardKind::Text),
                "{path_text}"
            );
        }
    }

    #[test]
    fn only_storable_paths_are_kept() {
        let good = PathBuf::from(format!("{ROOT}a"));
        let bad = PathBuf::from(format!("{ROOT}b\nc"));
        let files = |files: Vec<PathBuf>| Snapshot {
            files,
            ..text("names")
        };
        let item = classify(files(vec![bad.clone(), good.clone()]), None).unwrap();
        assert_eq!(item.body, Body::Files(vec![good]));
        assert_eq!(classify(files(vec![bad]), None), None);
    }

    #[test]
    fn alternates_kept() {
        let html = vec![b'h'; ALTERNATE_MAX_BYTES];
        let rtf = b"{\\rtf1 a}".to_vec();
        let item = classify(
            Snapshot {
                html: Some(html.clone()),
                rtf: Some(rtf.clone()),
                ..text("a")
            },
            None,
        )
        .unwrap();
        assert_eq!(item.kind, ClipboardKind::RichText);
        assert_eq!((item.html, item.rtf), (Some(html), Some(rtf.clone())));

        let rtf_only = Snapshot {
            rtf: Some(rtf.clone()),
            ..text("a")
        };
        assert_eq!(kind_of(rtf_only), Some(ClipboardKind::RichText));

        let too_big = classify(
            Snapshot {
                html: Some(vec![b'h'; ALTERNATE_MAX_BYTES + 1]),
                ..text("a")
            },
            None,
        )
        .unwrap();
        assert_eq!(too_big.kind, ClipboardKind::Text);
        assert_eq!(too_big.html, None);
        assert_eq!(kind_of(with_html("a", "")), Some(ClipboardKind::Text));

        let code = classify(with_html("let a = 1;\nlet b = 2;", "<pre>"), None).unwrap();
        assert_eq!(code.kind, ClipboardKind::Code);
        assert_eq!(code.html.as_deref(), Some(&b"<pre>"[..]));
    }

    #[test]
    fn link_title() {
        let long = "ü".repeat(TITLE_MAX_CHARS + 1);
        for (html, expected) in [
            (
                "<abbr>x</abbr><A title=\"a>b\" href='u'>\n Tom &amp; <b>Jerry</b>&#33; </A><a>2</a>",
                Some("Tom & Jerry!"),
            ),
            (
                "<a href='u'>&lt;b&gt; &bogus; & co</a>",
                Some("<b> &bogus; & co"),
            ),
            (
                &format!("<a>{long}</a>"),
                Some(&long[..TITLE_MAX_CHARS * 2]),
            ),
            ("<a href='u'><img src='i'></a>", None),
            ("<a href='u", None),
            ("<p>no link</p>", None),
        ] {
            let item = classify(with_html("https://example.com", html), None).unwrap();
            assert_eq!(item.kind, ClipboardKind::Link);
            assert_eq!(item.title.as_deref(), expected, "{html}");
        }
        let rich = classify(with_html("read this", "<a href='u'>this</a>"), None).unwrap();
        assert_eq!((rich.kind, rich.title), (ClipboardKind::RichText, None));
    }

    #[test]
    fn types_gate() {
        use ClipboardKind::{Code, Color, File, Image, Link, RichText, Screenshot, Text};

        const ALL: [ClipboardKind; 8] =
            [Text, RichText, Link, Image, File, Color, Code, Screenshot];
        const ON: ClipboardTypes = ClipboardTypes {
            text: true,
            image: true,
            link: true,
            file: true,
            color: true,
        };
        for (types, blocked) in [
            (ON, &[][..]),
            (
                ClipboardTypes { text: false, ..ON },
                &[Text, RichText, Code],
            ),
            (ClipboardTypes { image: false, ..ON }, &[Image, Screenshot]),
            (ClipboardTypes { link: false, ..ON }, &[Link]),
            (ClipboardTypes { file: false, ..ON }, &[File]),
            (ClipboardTypes { color: false, ..ON }, &[Color]),
        ] {
            for kind in ALL {
                assert_eq!(
                    allowed(kind, &types),
                    !blocked.contains(&kind),
                    "{kind:?} with {types:?}"
                );
            }
        }
    }
}
