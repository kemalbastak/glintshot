#![allow(clippy::unwrap_used)]

use std::fs;
use std::io::Write;
use std::process::{Command, Stdio};

use glintshot_core::image_ops::{PngSpeed, encode_png};
use tempfile::TempDir;

#[test]
fn the_text_child_answers_and_leaves_no_file() {
    let home = TempDir::new().unwrap();
    let folder = home.path();
    let header = br#"{"app":"en","system":[]}"#;
    let png = encode_png(&[7; 2 * 9 * 4], 2, 9, PngSpeed::Fast).unwrap();
    let length = (header.len() as u32).to_le_bytes();
    for (input, answer) in [(&png[..], 1), (b"no picture", 3)] {
        let mut child = Command::new(env!("CARGO_BIN_EXE_glintshot-app"))
            .arg("--read-text")
            .env("HOME", folder)
            .env("CFFIXED_USER_HOME", folder)
            .env("APPDATA", folder)
            .env("LOCALAPPDATA", folder)
            .env("TMPDIR", folder)
            .env("TEMP", folder)
            .env("TMP", folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let request = [&length, &header[..], input].concat();
        child.stdin.take().unwrap().write_all(&request).unwrap();
        let output = child.wait_with_output().unwrap();
        assert_eq!(output.stdout, [answer]);
        assert!(output.status.success() && output.stderr.is_empty());
        assert_eq!(fs::read_dir(folder).unwrap().count(), 0);
    }
}
