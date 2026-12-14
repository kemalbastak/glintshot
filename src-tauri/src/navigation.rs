use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use tauri::Url;

use crate::protocol::allowed_origins;
use crate::shelf_window::SHELF_URL;

fn same_origin(url: &Url, origin: &Url) -> bool {
    url.scheme() == origin.scheme()
        && url.host_str() == origin.host_str()
        && url.port_or_known_default() == origin.port_or_known_default()
}

pub fn is_app_origin(url: &Url) -> bool {
    allowed_origins()
        .iter()
        .filter_map(|origin| Url::parse(origin).ok())
        .any(|origin| same_origin(url, &origin))
}

pub fn allows(url: &Url, page_opened: bool) -> bool {
    !page_opened && is_app_origin(url)
}

fn reported(allowed: bool) -> bool {
    if !allowed {
        tracing::warn!(code = "navigation_refused");
    }
    allowed
}

pub fn editor_guard(page_opened: Arc<AtomicBool>) -> impl Fn(&Url) -> bool + Send + 'static {
    move |url| reported(allows(url, page_opened.load(Ordering::SeqCst)))
}

pub fn pin_guard(url: &Url) -> bool {
    reported(is_app_origin(url))
}

pub fn shelf_guard(url: &Url) -> bool {
    let is_shelf_page = url.path().strip_prefix('/') == Some(SHELF_URL);
    reported(is_shelf_page && is_app_origin(url))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(text: &str) -> Url {
        Url::parse(text).unwrap()
    }

    fn page(origin: &str) -> Url {
        url(&format!("{origin}/windows/editor/index.html"))
    }

    #[test]
    fn app_page_is_allowed() {
        let origins = allowed_origins();
        assert!(origins.len() >= 2);
        for origin in origins {
            assert!(is_app_origin(&page(&origin)), "{origin}");
            assert!(is_app_origin(&url(&origin)), "{origin}");
            assert!(pin_guard(&page(&origin)), "{origin}");
        }
    }

    #[test]
    fn navigation_to_file_is_refused() {
        for other in [
            "file:///Users/me/Desktop/dropped.png",
            "file://localhost/Users/me/dropped.png",
            "https://example.com/",
            "http://example.com/windows/editor/index.html",
            "tauri://evil/windows/editor/index.html",
            "tauri://localhost.evil.example/",
            "https://tauri.localhost/",
            "http://tauri.localhost:8080/",
            "http://localhost:1421/",
            "glintshot://localhost/shot/1",
            "data:text/html,x",
            "about:blank",
            "javascript:void(0)",
        ] {
            assert!(!is_app_origin(&url(other)), "{other}");
            assert!(!allows(&url(other), false), "{other}");
            assert!(!pin_guard(&url(other)), "{other}");
        }
    }

    #[test]
    fn the_shelf_window_loads_its_own_page_only() {
        for origin in allowed_origins() {
            let on_origin = |path: &str| url(&format!("{origin}{path}"));
            assert!(shelf_guard(&on_origin("/windows/shelf/index.html")));
            for path in [
                "/",
                "/windows/settings/index.html",
                "/windows/shelf/other.html",
                "/windows/shelf/index.html/x",
            ] {
                assert!(!shelf_guard(&on_origin(path)), "{origin}{path}");
            }
        }
        for other in [
            "https://example.com/windows/shelf/index.html",
            "file:///windows/shelf/index.html",
            "data:text/html,x",
            "about:blank",
        ] {
            assert!(!shelf_guard(&url(other)), "{other}");
        }
    }

    #[test]
    fn first_load_is_allowed() {
        let opened = Arc::new(AtomicBool::new(false));
        let guard = editor_guard(Arc::clone(&opened));
        assert!(guard(&page("tauri://localhost")));
        assert!(guard(&page("http://tauri.localhost")));
        assert!(!guard(&url("file:///etc/hosts")));
    }

    #[test]
    fn reload_after_editor_open_is_refused() {
        let opened = Arc::new(AtomicBool::new(false));
        let guard = editor_guard(Arc::clone(&opened));
        let own = page("tauri://localhost");
        assert!(guard(&own));
        opened.store(true, Ordering::SeqCst);
        assert!(!guard(&own));
        assert!(!guard(&url(
            "tauri://localhost/windows/settings/index.html"
        )));
        assert!(!allows(&own, true));
    }
}
