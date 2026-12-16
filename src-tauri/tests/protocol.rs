use std::path::Path;
use std::sync::Arc;

use glintshot_app::protocol::{
    ProtocolCtx, Route, RouteError, allowed_origins, handle, parse_route,
};
use glintshot_core::app_state::AppStateStore;
use glintshot_core::capture::frame_cache::{FrameCache, FrameEncoding};
use glintshot_core::capture::{CaptureId, ColorProfile, Frame};
use glintshot_core::clock::{LocalDateTime, MockClock};
use glintshot_core::fs_port::mock::MockFs;
use glintshot_core::geometry::MonitorId;
use glintshot_core::history::ItemId;
use glintshot_core::image_ops::{PngSpeed, encode_png};
use glintshot_core::recents::RecentsStore;
use glintshot_core::shots::{Shot, ShotHolder, ShotId, ShotInit, ShotSource, ShotStore};
use glintshot_core::store::{HistoryPaths, HistoryStore};
use tauri::http::{Method, Response, StatusCode};

const LOCAL: LocalDateTime = LocalDateTime {
    year: 2026,
    month: 12,
    day: 11,
    hour: 9,
    minute: 30,
    second: 0,
};
const APP_ORIGIN: &str = "tauri://localhost";

struct Fixture {
    fs: Arc<MockFs>,
    ctx: ProtocolCtx,
}

fn rgba(width: u32, height: u32) -> Vec<u8> {
    (0..width * height * 4).map(|i| (i % 251) as u8).collect()
}

#[allow(clippy::unwrap_used)]
fn shot(id: u64, width: u32, height: u32) -> Shot {
    let pixels = rgba(width, height);
    let png = encode_png(&pixels, width, height, PngSpeed::Fast).unwrap();
    Shot::new(ShotInit {
        id: ShotId(id),
        width,
        height,
        monitor: Some(MonitorId(1)),
        created_unix_ms: 1_000,
        source_app: None,
        source: ShotSource::Area,
        scale: 1.0,
        place: None,
        rgba: pixels,
        png,
    })
}

#[allow(clippy::unwrap_used)]
fn fixture(encoding: FrameEncoding) -> Fixture {
    let fs = Arc::new(MockFs::new());
    let clock = Arc::new(MockClock::new(0, 1_800_000_000_000, LOCAL));
    let (state, _) = AppStateStore::load(
        Path::new("/data/state.json").to_path_buf(),
        fs.clone(),
        clock.clone(),
    )
    .unwrap();
    let recents = Arc::new(
        RecentsStore::new(
            Path::new("/data/recents").to_path_buf(),
            fs.clone(),
            Arc::new(state),
        )
        .unwrap(),
    );
    recents.add(&shot(9, 4, 2), None).unwrap();
    let frames = Arc::new(FrameCache::new(encoding));
    let frame = Frame::new(MonitorId(1), 3, 2, ColorProfile::Srgb, rgba(3, 2)).unwrap();
    frames.insert(CaptureId(4), vec![frame]).unwrap();
    let shots = Arc::new(ShotStore::new());
    shots.insert(shot(7, 1600, 400), ShotHolder::Card);
    Fixture {
        fs: fs.clone(),
        ctx: ProtocolCtx {
            frames,
            shots,
            recents,
            history: Arc::new(HistoryStore::new(history_paths(), fs, clock)),
            allowed_origins: allowed_origins(),
        },
    }
}

fn history_paths() -> HistoryPaths {
    let dir = Path::new("/data/history");
    HistoryPaths {
        dir: dir.to_path_buf(),
        db: dir.join("history.db"),
        images: dir.join("images"),
        thumbs: dir.join("thumbs"),
    }
}

fn get(ctx: &ProtocolCtx, path: &str, origin: Option<&str>) -> Response<Vec<u8>> {
    handle(&Method::GET, path, "editor-1", origin, ctx)
}

#[allow(clippy::unwrap_used)]
fn header<'a>(response: &'a Response<Vec<u8>>, name: &str) -> Option<&'a str> {
    response
        .headers()
        .get(name)
        .map(|value| value.to_str().unwrap())
}

#[allow(clippy::unwrap_used)]
fn png_size(png: &[u8]) -> (u32, u32) {
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
    let be = |at: usize| u32::from_be_bytes(png[at..at + 4].try_into().unwrap());
    (be(16), be(20))
}

fn assert_common_headers(response: &Response<Vec<u8>>) {
    assert_eq!(header(response, "cache-control"), Some("no-store"));
    assert_eq!(header(response, "x-content-type-options"), Some("nosniff"));
}

#[test]
fn parse_route_accepts_the_known_routes() {
    assert_eq!(
        parse_route(&Method::GET, "/frame/4/1"),
        Ok(Route::Frame {
            capture: CaptureId(4),
            monitor: MonitorId(1)
        })
    );
    assert_eq!(
        parse_route(&Method::GET, "/shot/9999999999999999999"),
        Ok(Route::Shot {
            id: ShotId(9_999_999_999_999_999_999)
        })
    );
    assert_eq!(
        parse_route(&Method::GET, "/shot/7/thumb"),
        Ok(Route::ShotThumb { id: ShotId(7) })
    );
    assert_eq!(
        parse_route(&Method::GET, "/clip/9223372036854775807/thumb"),
        Ok(Route::ClipThumb {
            id: ItemId(i64::MAX)
        })
    );
    assert_eq!(
        parse_route(&Method::GET, "/clip/21/image"),
        Ok(Route::ClipImage { id: ItemId(21) })
    );
    assert_eq!(
        parse_route(&Method::OPTIONS, "/frame/4/1"),
        Err(RouteError::Preflight)
    );
    for method in [Method::POST, Method::PUT, Method::DELETE, Method::HEAD] {
        assert_eq!(
            parse_route(&method, "/frame/4/1"),
            Err(RouteError::MethodNotAllowed)
        );
    }
}

#[test]
fn valid_frame_headers() {
    let f = fixture(FrameEncoding::Rgba8);
    let response = get(&f.ctx, "/frame/4/1", Some(APP_ORIGIN));
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.body(), &rgba(3, 2));
    assert_eq!(
        header(&response, "content-type"),
        Some("application/octet-stream")
    );
    assert_eq!(header(&response, "x-glintshot-width"), Some("3"));
    assert_eq!(header(&response, "x-glintshot-height"), Some("2"));
    assert_eq!(header(&response, "x-glintshot-encoding"), Some("rgba8"));
    assert_eq!(
        header(&response, "access-control-allow-origin"),
        Some(APP_ORIGIN)
    );
    assert_eq!(
        header(&response, "access-control-expose-headers"),
        Some("X-Glintshot-Width, X-Glintshot-Height, X-Glintshot-Encoding")
    );
    assert_common_headers(&response);

    let again = get(&f.ctx, "/frame/4/1", Some(APP_ORIGIN));
    assert_eq!(again.status(), StatusCode::GONE);
    assert!(again.body().is_empty());
    assert_common_headers(&again);
}

#[test]
fn png_frame_encoding_sets_image_png() {
    let f = fixture(FrameEncoding::Png);
    let response = get(&f.ctx, "/frame/4/1", None);
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(header(&response, "content-type"), Some("image/png"));
    assert_eq!(header(&response, "x-glintshot-encoding"), Some("png"));
    assert!(response.body().starts_with(b"\x89PNG"));
}

#[test]
fn shot_routes_serve_store_then_recents_png() {
    let f = fixture(FrameEncoding::Rgba8);
    let stored = get(&f.ctx, "/shot/7", Some(APP_ORIGIN));
    assert_eq!(stored.status(), StatusCode::OK);
    assert_eq!(header(&stored, "content-type"), Some("image/png"));
    assert_eq!(stored.body(), f.ctx.shots.get(ShotId(7)).unwrap().png());
    assert_common_headers(&stored);

    let recent = get(&f.ctx, "/shot/9", None);
    assert_eq!(recent.status(), StatusCode::OK);
    assert!(recent.body().starts_with(b"\x89PNG"));

    let thumb = get(&f.ctx, "/shot/7/thumb", None);
    assert_eq!(thumb.status(), StatusCode::OK);
    assert_eq!(header(&thumb, "content-type"), Some("image/png"));
    assert_eq!(png_size(thumb.body()), (760, 190));
    let memo = get(&f.ctx, "/shot/7/thumb", None);
    assert_eq!(memo.body(), thumb.body());
}

#[test]
fn unknown_404() {
    let f = fixture(FrameEncoding::Rgba8);
    for path in [
        "/frame/5/1",
        "/frame/4/2",
        "/shot/8",
        "/shot/9/thumb",
        "/thumb/7",
        "/",
        "",
    ] {
        let response = get(&f.ctx, path, Some(APP_ORIGIN));
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
        assert!(response.body().is_empty());
        assert_common_headers(&response);
    }
}

#[test]
fn traversal_variants_404_zero_fs_calls() {
    let f = fixture(FrameEncoding::Rgba8);
    let before = f.fs.calls().len();
    for path in [
        "/frame/../1",
        "/frame/%2e%2e/1",
        "/frame/%2E%2E/%2E%2E",
        "/shot/..%2f..%2fetc%2fpasswd",
        "/shot/../../etc/passwd",
        "/shot/9/../9",
        "/shot/9/",
        "/shot//9",
        "//shot/9",
        "/shot/9?x=1",
        "/shot/9#frag",
        "/shot/9.png",
        "/shot/-1",
        "/shot/+9",
        "/shot/ 9",
        "/shot/abc",
        "/shot/99999999999999999999",
        "/shot/18446744073709551616",
        "/frame/4/4294967296",
        "/frame/4/1/2",
        "/frame/4",
        "/shot/9/thumb/x",
        "/shot/9/THUMB",
        "/SHOT/9",
        "shot/9",
        "/shot/\u{0661}",
        "/clip/7",
        "/clip/7/",
        "/clip/7/thumb/x",
        "/clip/7/thumb?x=1",
        "/clip/7/image/x",
        "/clip/7/image?x=1",
        "/clip/../image",
        "/clip/-1/image",
        "/clip/7/IMAGE",
        "/clip/../thumb",
        "/clip/%2e%2e/thumb",
        "/clip/-1/thumb",
        "/clip/9223372036854775808/thumb",
        "/clip/99999999999999999999/thumb",
    ] {
        let response = handle(&Method::GET, path, "shelf", None, &f.ctx);
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
        assert!(response.body().is_empty(), "{path}");
    }
    assert_eq!(f.fs.calls().len(), before);
    assert_eq!(f.ctx.frames.metas(CaptureId(4)).unwrap().len(), 1);
    assert_eq!(get(&f.ctx, "/frame/4/1", None).status(), StatusCode::OK);
}

#[test]
fn every_route_answers_the_page_origin_of_windows() {
    let f = fixture(FrameEncoding::Rgba8);
    let page = "http://tauri.localhost";
    for (path, content_type) in [
        ("/frame/4/1", "application/octet-stream"),
        ("/shot/7", "image/png"),
        ("/shot/7/thumb", "image/png"),
        ("/shot/7/pixels", "application/octet-stream"),
    ] {
        let response = get(&f.ctx, path, Some(page));
        assert_eq!(response.status(), StatusCode::OK, "{path}");
        assert_eq!(header(&response, "content-type"), Some(content_type));
        assert_eq!(
            header(&response, "access-control-allow-origin"),
            Some(page),
            "{path}"
        );
        assert_eq!(header(&response, "vary"), Some("Origin"), "{path}");
        assert_common_headers(&response);
    }
    for path in [
        "/shot/../pixels",
        "/shot/%2e%2e/pixels",
        "/shot/7/../7/pixels",
        "/shot/7/%2e%2e/pixels",
        "/shot/7/pixels/..",
        "/shot/7/pixels/%2E%2E",
        "/frame/4/%2e%2e",
        "/shot\\7",
        "/shot/7%5cpixels",
    ] {
        let response = get(&f.ctx, path, Some(page));
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
        assert!(response.body().is_empty(), "{path}");
    }
}

#[test]
fn cors_echo_allowed_only() {
    let f = fixture(FrameEncoding::Rgba8);
    for origin in allowed_origins() {
        let response = get(&f.ctx, "/shot/7", Some(origin.as_str()));
        assert_eq!(
            header(&response, "access-control-allow-origin"),
            Some(origin.as_str())
        );
        assert_eq!(header(&response, "vary"), Some("Origin"));
    }
    assert!(allowed_origins().contains(&"tauri://localhost".to_owned()));
    assert!(allowed_origins().contains(&"http://tauri.localhost".to_owned()));
    for origin in [
        Some("https://evil.example"),
        Some("tauri://localhost.evil"),
        Some("null"),
        Some("http://glintshot.localhost"),
        None,
    ] {
        let response = get(&f.ctx, "/shot/7", origin);
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            header(&response, "access-control-allow-origin"),
            None,
            "{origin:?}"
        );
    }

    let preflight = handle(
        &Method::OPTIONS,
        "/frame/4/1",
        "editor-1",
        Some(APP_ORIGIN),
        &f.ctx,
    );
    assert_eq!(preflight.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        header(&preflight, "access-control-allow-origin"),
        Some(APP_ORIGIN)
    );
    assert_eq!(
        header(&preflight, "access-control-allow-methods"),
        Some("GET, OPTIONS")
    );
    assert_common_headers(&preflight);

    let post = handle(
        &Method::POST,
        "/frame/4/1",
        "editor-1",
        Some(APP_ORIGIN),
        &f.ctx,
    );
    assert_eq!(post.status(), StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(header(&post, "allow"), Some("GET, OPTIONS"));
    assert_common_headers(&post);
    assert_eq!(get(&f.ctx, "/frame/4/1", None).status(), StatusCode::OK);
}
