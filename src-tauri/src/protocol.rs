use std::sync::Arc;

use glintshot_core::capture::CaptureId;
use glintshot_core::capture::frame_cache::{FrameCache, FrameCacheError, FrameEncoding};
use glintshot_core::geometry::MonitorId;
use glintshot_core::history::ItemId;
use glintshot_core::recents::{RecentsError, RecentsStore};
use glintshot_core::shots::{ShotId, ShotStore};
use glintshot_core::store::{HistoryError, HistoryStore};
use tauri::http::header::{
    ACCESS_CONTROL_ALLOW_METHODS, ACCESS_CONTROL_ALLOW_ORIGIN, ACCESS_CONTROL_EXPOSE_HEADERS,
    ALLOW, CACHE_CONTROL, CONTENT_TYPE, HeaderName, HeaderValue, VARY, X_CONTENT_TYPE_OPTIONS,
};
use tauri::http::{Method, Request, Response, StatusCode};
use tauri::{Builder, Manager, Runtime, UriSchemeResponder};

use crate::app_state::AppState;
use crate::shelf_window::is_shelf;

pub const SCHEME: &str = "glintshot";
const EXPOSED_HEADERS: &str = "X-Glintshot-Width, X-Glintshot-Height, X-Glintshot-Encoding";
const ALLOWED_METHODS: &str = "GET, OPTIONS";
const MAX_ID_DIGITS: usize = 19;
const WIDTH: HeaderName = HeaderName::from_static("x-glintshot-width");
const HEIGHT: HeaderName = HeaderName::from_static("x-glintshot-height");
const ENCODING: HeaderName = HeaderName::from_static("x-glintshot-encoding");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    Frame {
        capture: CaptureId,
        monitor: MonitorId,
    },
    Shot {
        id: ShotId,
    },
    ShotThumb {
        id: ShotId,
    },
    ShotPixels {
        id: ShotId,
    },
    ClipThumb {
        id: ItemId,
    },
    ClipImage {
        id: ItemId,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RouteError {
    NotFound,
    MethodNotAllowed,
    Preflight,
}

pub struct ProtocolCtx {
    pub frames: Arc<FrameCache>,
    pub shots: Arc<ShotStore>,
    pub recents: Arc<RecentsStore>,
    pub history: Arc<HistoryStore>,
    pub allowed_origins: Vec<String>,
}

impl ProtocolCtx {
    pub fn from_state(state: &AppState) -> Self {
        Self {
            frames: Arc::clone(&state.frames),
            shots: Arc::clone(&state.shots),
            recents: Arc::clone(&state.recents),
            history: Arc::clone(&state.store),
            allowed_origins: allowed_origins(),
        }
    }
}

pub fn allowed_origins() -> Vec<String> {
    let mut origins = vec![
        "tauri://localhost".to_owned(),
        "http://tauri.localhost".to_owned(),
    ];
    if cfg!(debug_assertions) {
        origins.push("http://localhost:1420".to_owned());
    }
    origins
}

fn id_segment(segment: &str) -> Option<u64> {
    let digits = !segment.is_empty()
        && segment.len() <= MAX_ID_DIGITS
        && segment.bytes().all(|b| b.is_ascii_digit());
    if digits { segment.parse().ok() } else { None }
}

fn item_id(segment: &str) -> Option<ItemId> {
    let id = i64::try_from(id_segment(segment)?).ok()?;
    Some(ItemId(id))
}

pub fn parse_route(method: &Method, path: &str) -> Result<Route, RouteError> {
    if method == Method::OPTIONS {
        return Err(RouteError::Preflight);
    }
    if method != Method::GET {
        return Err(RouteError::MethodNotAllowed);
    }
    let segments: Vec<&str> = path
        .strip_prefix('/')
        .ok_or(RouteError::NotFound)?
        .split('/')
        .collect();
    let route = match segments.as_slice() {
        ["frame", capture, monitor] => Route::Frame {
            capture: CaptureId(id_segment(capture).ok_or(RouteError::NotFound)?),
            monitor: MonitorId(
                id_segment(monitor)
                    .and_then(|id| u32::try_from(id).ok())
                    .ok_or(RouteError::NotFound)?,
            ),
        },
        ["shot", id] => Route::Shot {
            id: ShotId(id_segment(id).ok_or(RouteError::NotFound)?),
        },
        ["shot", id, "thumb"] => Route::ShotThumb {
            id: ShotId(id_segment(id).ok_or(RouteError::NotFound)?),
        },
        ["shot", id, "pixels"] => Route::ShotPixels {
            id: ShotId(id_segment(id).ok_or(RouteError::NotFound)?),
        },
        ["clip", id, "thumb"] => Route::ClipThumb {
            id: item_id(id).ok_or(RouteError::NotFound)?,
        },
        ["clip", id, "image"] => Route::ClipImage {
            id: item_id(id).ok_or(RouteError::NotFound)?,
        },
        _ => return Err(RouteError::NotFound),
    };
    Ok(route)
}

fn with_headers(
    status: StatusCode,
    body: Vec<u8>,
    origin: Option<&str>,
    ctx: &ProtocolCtx,
) -> Response<Vec<u8>> {
    let mut response = Response::new(body);
    *response.status_mut() = status;
    let headers = response.headers_mut();
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    headers.insert(
        ACCESS_CONTROL_EXPOSE_HEADERS,
        HeaderValue::from_static(EXPOSED_HEADERS),
    );
    headers.insert(VARY, HeaderValue::from_static("Origin"));
    if let Some(origin) = origin.filter(|o| ctx.allowed_origins.iter().any(|a| a == o))
        && let Ok(value) = HeaderValue::from_str(origin)
    {
        headers.insert(ACCESS_CONTROL_ALLOW_ORIGIN, value);
    }
    response
}

fn empty(status: StatusCode, origin: Option<&str>, ctx: &ProtocolCtx) -> Response<Vec<u8>> {
    with_headers(status, Vec::new(), origin, ctx)
}

fn png(body: Vec<u8>, origin: Option<&str>, ctx: &ProtocolCtx) -> Response<Vec<u8>> {
    let mut response = with_headers(StatusCode::OK, body, origin, ctx);
    response
        .headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static("image/png"));
    response
}

fn frame(
    capture: CaptureId,
    monitor: MonitorId,
    origin: Option<&str>,
    ctx: &ProtocolCtx,
) -> Response<Vec<u8>> {
    let taken = match ctx.frames.take(capture, monitor) {
        Ok(taken) => taken,
        Err(FrameCacheError::UnknownCapture | FrameCacheError::UnknownMonitor) => {
            return empty(StatusCode::NOT_FOUND, origin, ctx);
        }
        Err(FrameCacheError::AlreadyTaken) => return empty(StatusCode::GONE, origin, ctx),
        Err(error @ (FrameCacheError::Poisoned | FrameCacheError::Encode)) => {
            tracing::warn!(code = "frame_take_failed", error = %error);
            return empty(StatusCode::INTERNAL_SERVER_ERROR, origin, ctx);
        }
    };
    let (content_type, encoding) = match taken.meta.encoding {
        FrameEncoding::Rgba8 => ("application/octet-stream", "rgba8"),
        FrameEncoding::Png => ("image/png", "png"),
    };
    let mut response = with_headers(StatusCode::OK, taken.bytes, origin, ctx);
    let headers = response.headers_mut();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static(content_type));
    headers.insert(WIDTH, HeaderValue::from(taken.meta.width));
    headers.insert(HEIGHT, HeaderValue::from(taken.meta.height));
    headers.insert(ENCODING, HeaderValue::from_static(encoding));
    response
}

fn shot(id: ShotId, origin: Option<&str>, ctx: &ProtocolCtx) -> Response<Vec<u8>> {
    if let Some(shot) = ctx.shots.get(id) {
        return png(shot.png().to_vec(), origin, ctx);
    }
    match ctx.recents.read_png(id) {
        Ok(bytes) => png(bytes, origin, ctx),
        Err(RecentsError::Unknown { .. }) => empty(StatusCode::NOT_FOUND, origin, ctx),
        Err(error) => {
            tracing::warn!(code = "recent_read_failed", error = %error);
            empty(StatusCode::NOT_FOUND, origin, ctx)
        }
    }
}

fn shot_thumb(id: ShotId, origin: Option<&str>, ctx: &ProtocolCtx) -> Response<Vec<u8>> {
    let Some(shot) = ctx.shots.get(id) else {
        return empty(StatusCode::NOT_FOUND, origin, ctx);
    };
    match shot.card_thumbnail() {
        Ok(bytes) => png(bytes.to_vec(), origin, ctx),
        Err(error) => {
            tracing::warn!(code = "thumbnail_failed", error = %error);
            empty(StatusCode::INTERNAL_SERVER_ERROR, origin, ctx)
        }
    }
}

fn shot_pixels(id: ShotId, origin: Option<&str>, ctx: &ProtocolCtx) -> Response<Vec<u8>> {
    let Some(shot) = ctx.shots.get(id) else {
        return empty(StatusCode::NOT_FOUND, origin, ctx);
    };
    let rgba = match shot.pixels() {
        Ok(rgba) => rgba,
        Err(error) => {
            tracing::warn!(code = "shot_pixels_failed", error = %error);
            return empty(StatusCode::INTERNAL_SERVER_ERROR, origin, ctx);
        }
    };
    let mut response = with_headers(StatusCode::OK, rgba.to_vec(), origin, ctx);
    let headers = response.headers_mut();
    headers.insert(
        CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );
    headers.insert(WIDTH, HeaderValue::from(shot.width));
    headers.insert(HEIGHT, HeaderValue::from(shot.height));
    response
}

fn clip(
    stored: Result<Vec<u8>, HistoryError>,
    failed: &'static str,
    origin: Option<&str>,
    ctx: &ProtocolCtx,
) -> Response<Vec<u8>> {
    match stored {
        Ok(bytes) => png(bytes, origin, ctx),
        Err(HistoryError::NotFound) => empty(StatusCode::NOT_FOUND, origin, ctx),
        Err(error) => {
            tracing::warn!(code = failed, error = %error);
            empty(StatusCode::INTERNAL_SERVER_ERROR, origin, ctx)
        }
    }
}

pub fn respond(
    route: Route,
    label: &str,
    origin: Option<&str>,
    ctx: &ProtocolCtx,
) -> Response<Vec<u8>> {
    match route {
        Route::ClipThumb { id } if is_shelf(label) => {
            clip(ctx.history.thumb(id), "clip_thumbnail_failed", origin, ctx)
        }
        Route::ClipImage { id } if is_shelf(label) => {
            clip(ctx.history.image(id), "clip_image_failed", origin, ctx)
        }
        Route::ClipThumb { .. } | Route::ClipImage { .. } => {
            empty(StatusCode::NOT_FOUND, origin, ctx)
        }
        Route::ShotPixels { id } => shot_pixels(id, origin, ctx),
        Route::Frame { capture, monitor } => frame(capture, monitor, origin, ctx),
        Route::Shot { id } => shot(id, origin, ctx),
        Route::ShotThumb { id } => shot_thumb(id, origin, ctx),
    }
}

pub fn respond_error(
    error: RouteError,
    origin: Option<&str>,
    ctx: &ProtocolCtx,
) -> Response<Vec<u8>> {
    match error {
        RouteError::NotFound => empty(StatusCode::NOT_FOUND, origin, ctx),
        RouteError::MethodNotAllowed => {
            let mut response = empty(StatusCode::METHOD_NOT_ALLOWED, origin, ctx);
            response
                .headers_mut()
                .insert(ALLOW, HeaderValue::from_static(ALLOWED_METHODS));
            response
        }
        RouteError::Preflight => {
            let mut response = empty(StatusCode::NO_CONTENT, origin, ctx);
            response.headers_mut().insert(
                ACCESS_CONTROL_ALLOW_METHODS,
                HeaderValue::from_static(ALLOWED_METHODS),
            );
            response
        }
    }
}

pub fn handle(
    method: &Method,
    path: &str,
    label: &str,
    origin: Option<&str>,
    ctx: &ProtocolCtx,
) -> Response<Vec<u8>> {
    match parse_route(method, path) {
        Ok(route) => respond(route, label, origin, ctx),
        Err(error) => respond_error(error, origin, ctx),
    }
}

fn unavailable() -> Response<Vec<u8>> {
    let mut response = Response::new(Vec::new());
    *response.status_mut() = StatusCode::SERVICE_UNAVAILABLE;
    let headers = response.headers_mut();
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    response
}

pub fn serve<R: Runtime>(
    app: &tauri::AppHandle<R>,
    label: &str,
    request: &Request<Vec<u8>>,
) -> Response<Vec<u8>> {
    let Some(state) = app.try_state::<AppState>() else {
        tracing::warn!(code = "protocol_state_missing");
        return unavailable();
    };
    let uri = request.uri();
    let path = uri.path_and_query().map_or("", |p| p.as_str());
    let origin = request
        .headers()
        .get(tauri::http::header::ORIGIN)
        .and_then(|value| value.to_str().ok());
    handle(
        request.method(),
        path,
        label,
        origin,
        &ProtocolCtx::from_state(&state),
    )
}

pub fn register<R: Runtime>(b: Builder<R>) -> Builder<R> {
    b.register_asynchronous_uri_scheme_protocol(
        SCHEME,
        |ctx, request, responder: UriSchemeResponder| {
            let app = ctx.app_handle().clone();
            let label = ctx.webview_label().to_owned();
            tauri::async_runtime::spawn_blocking(move || {
                responder.respond(serve(&app, &label, &request));
            });
        },
    )
}
