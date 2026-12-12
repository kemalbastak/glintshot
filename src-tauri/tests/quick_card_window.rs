#![cfg(feature = "test-harness")]
#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use glintshot_app::window_manager::{QUICK_CARD_LABEL, WindowManager, WindowShell};
use glintshot_core::capture::controller::ToastKey;
use glintshot_core::ui_port::{ToastId, ToastSpec, UiPort};
use serde_json::{Value, json};
use tauri::test::mock_app;
use tauri::{Listener, WebviewUrl, WebviewWindowBuilder};

#[test]
fn a_toast_sent_before_the_page_listens_arrives_once_it_is_ready() {
    let app = mock_app();
    let window = WebviewWindowBuilder::new(&app, QUICK_CARD_LABEL, WebviewUrl::default())
        .build()
        .unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&seen);
    window.listen("toast:show", move |event| {
        let toast: Value = serde_json::from_str(event.payload()).unwrap();
        sink.lock().unwrap().push(toast["key"].clone());
    });
    let manager = WindowManager::new(app.handle().clone());
    let reset = ToastSpec {
        id: ToastId(1),
        key: ToastKey::SettingsReset,
        params: BTreeMap::new(),
        action: None,
    };

    manager.toast(&reset, None).unwrap();
    assert!(seen.lock().unwrap().is_empty());

    WindowShell::quick_card_ready(&manager).unwrap();
    WindowShell::quick_card_ready(&manager).unwrap();
    assert_eq!(*seen.lock().unwrap(), [json!("toast.settingsReset")]);
}
