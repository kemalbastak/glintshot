#![cfg_attr(
    target_os = "macos",
    allow(
        clippy::expect_used,
        clippy::print_stderr,
        clippy::print_stdout,
        clippy::unwrap_used
    )
)]

#[cfg(target_os = "macos")]
mod session {
    use std::path::Path;

    use glintshot_core::drag_out::DragPreview;
    use glintshot_core::geometry::{LogicalPoint, LogicalSize};
    use glintshot_core::image_ops::{PngSpeed, encode_png};
    use glintshot_platform::drag::{left_button_ups, start_session};
    use objc2::rc::Retained;
    use objc2::{MainThreadMarker, MainThreadOnly};
    use objc2_app_kit::{NSApplication, NSBackingStoreType, NSWindow, NSWindowStyleMask};
    use objc2_foundation::{NSPoint, NSRect, NSSize};

    pub const NAME: &str = "drag_session_starts";

    pub fn is_asked_for(args: &[String]) -> bool {
        let mut filters = args.iter().filter(|arg| !arg.starts_with('-')).peekable();
        let has = |flag| args.iter().any(|arg| arg == flag);
        has("--ignored")
            && !has("--list")
            && (filters.peek().is_none() || filters.any(|filter| NAME.contains(filter.as_str())))
    }

    fn hidden_window(mtm: MainThreadMarker) -> Retained<NSWindow> {
        let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(300.0, 200.0));
        unsafe {
            let window = NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                frame,
                NSWindowStyleMask::Borderless,
                NSBackingStoreType::Buffered,
                false,
            );
            window.setReleasedWhenClosed(false);
            window
        }
    }

    pub fn drag_session_starts(file: &Path) {
        let mtm = MainThreadMarker::new().expect("main thread");
        NSApplication::sharedApplication(mtm);
        let preview = DragPreview {
            png: encode_png(&[200; 32], 4, 2, PngSpeed::Fast).unwrap(),
            size: LogicalSize {
                width: 30.0,
                height: 15.0,
            },
            origin: LogicalPoint { x: 10.0, y: 20.0 },
        };
        let button_ups = left_button_ups();
        let session = start_session(&hidden_window(mtm), file, &preview, |end| {
            eprintln!("S9 end={end:?}");
        })
        .expect("drag session");
        eprintln!(
            "S9 session={} button_ups={button_ups}",
            session.draggingSequenceNumber()
        );
    }
}

#[cfg(target_os = "macos")]
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if !session::is_asked_for(&args) {
        println!("test {} ... ignored, starts a real drag", session::NAME);
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("drag.png");
    std::fs::write(&file, b"x").unwrap();
    session::drag_session_starts(&file);
    println!("test {} ... ok", session::NAME);
}

#[cfg(not(target_os = "macos"))]
fn main() {}
