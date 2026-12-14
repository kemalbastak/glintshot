#![cfg(unix)]

mod common;

use std::fs;
use std::path::Path;

use glintshot_core::clock::LocalDateTime;
use glintshot_core::filename::FilenameContext;
use glintshot_core::image_ops::ImageFormat;
use glintshot_core::save::{SaveRequest, SaveTarget, save_to};

use common::test_fs::TestFs;

const PIXELS: [u8; 16] = [200; 16];

fn request<'a>(
    configured: &'a Path,
    default_folder: &'a Path,
    pattern: &'a str,
) -> SaveRequest<'a> {
    SaveRequest {
        rgba: &PIXELS,
        width: 2,
        height: 2,
        format: ImageFormat::Png,
        configured,
        default_folder,
        pattern,
        ctx: FilenameContext {
            now: LocalDateTime {
                year: 2026,
                month: 12,
                day: 10,
                hour: 9,
                minute: 0,
                second: 0,
            },
            counter: 1,
            app: Some("../../evil"),
        },
    }
}

#[cfg(test)]
fn entries(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn traversal_and_symlink_rejected() {
    let tmp = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(tmp.path()).unwrap();
    let shots = root.join("shots");
    let outside = root.join("outside");
    let fallback = root.join("fallback");
    fs::create_dir(&shots).unwrap();
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("victim.png"), b"victim").unwrap();
    std::os::unix::fs::symlink(outside.join("victim.png"), shots.join("x.png")).unwrap();
    std::os::unix::fs::symlink(&shots, root.join("link")).unwrap();

    let save = |folder: &Path, pattern: &str| {
        let request = request(folder, &fallback, pattern);
        save_to(&TestFs::default(), &request, &SaveTarget::Configured).unwrap()
    };
    let traversal = save(&tmp.path().join("shots/../shots"), "../outside/x");
    assert_eq!(traversal.path().parent(), Some(shots.as_path()));
    assert_eq!(traversal.file_name, "..outsidex.png");

    let app = save(&shots, "{app}");
    assert_eq!(app.path().parent(), Some(shots.as_path()));
    assert_eq!(app.file_name, "....evil.png");

    let symlinked = save(&root.join("link"), "x");
    assert_eq!(symlinked.path(), shots.join("x (2).png"));
    assert!(!symlinked.used_fallback);

    assert_eq!(fs::read(outside.join("victim.png")).unwrap(), b"victim");
    assert_eq!(entries(&outside), ["victim.png"]);
    assert_eq!(
        entries(&shots),
        ["....evil.png", "..outsidex.png", "x (2).png", "x.png"]
    );
    assert!(!fallback.exists());
}
