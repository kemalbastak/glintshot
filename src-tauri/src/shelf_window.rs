use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use glintshot_core::geometry::{LogicalRect, MonitorInfo};
use glintshot_core::history::ShelfClose;
use glintshot_core::ui_port::{ShelfFrame, ShelfOpen, UiError};
use glintshot_platform::on_main;
use serde::Serialize;
use tauri::{
    AppHandle, Manager, Runtime, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent,
};

use crate::dto::{ShelfFrameView, ShelfHideEvent, ShelfShowEvent};
use crate::events::{EventName, emit_to};
use crate::main_thread::TauriMainThread;
use crate::navigation::shelf_guard;
use crate::scheduler::run_blocking;
use crate::window_manager::{WINDOW_TITLE, destroy_and_wait, main_failed, missing, tauri_failed};
use crate::window_renewal::{RenewalTicket, WindowRenewal};
use crate::{managed_state, platform};

pub const SHELF_LABEL: &str = "shelf";
pub const SHELF_URL: &str = "windows/shelf/index.html";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShelfWindowConfig {
    pub decorations: bool,
    pub transparent: bool,
    pub shadow: bool,
    pub resizable: bool,
    pub maximizable: bool,
    pub skip_taskbar: bool,
    pub always_on_top: bool,
    pub content_protected: bool,
    pub focusable: bool,
    pub focused: bool,
    pub visible: bool,
}

pub fn shelf_window_config() -> ShelfWindowConfig {
    ShelfWindowConfig {
        decorations: false,
        transparent: true,
        shadow: true,
        resizable: false,
        maximizable: false,
        skip_taskbar: true,
        always_on_top: true,
        content_protected: true,
        focusable: true,
        focused: false,
        visible: false,
    }
}

pub trait ShelfSurface<R: Runtime>: Send + Sync {
    fn apply_policy(&self, window: &WebviewWindow<R>) -> Result<(), UiError>;
    fn set_frame(
        &self,
        window: &WebviewWindow<R>,
        frame: LogicalRect,
        monitor: &MonitorInfo,
    ) -> Result<(), UiError>;
    fn set_alpha(&self, window: &WebviewWindow<R>, alpha: f64) -> Result<(), UiError>;
    fn order_front(&self, window: &WebviewWindow<R>) -> Result<(), UiError>;
    fn focus(&self, window: &WebviewWindow<R>) -> Result<(), UiError>;
    fn hide(&self, window: &WebviewWindow<R>) -> Result<(), UiError>;
    fn destroy(&self, window: &WebviewWindow<R>) -> Result<(), UiError>;
}

struct NativeShelf;

impl<R: Runtime> ShelfSurface<R> for NativeShelf {
    fn apply_policy(&self, window: &WebviewWindow<R>) -> Result<(), UiError> {
        platform::apply_shelf_policy(window)
    }

    fn set_frame(
        &self,
        window: &WebviewWindow<R>,
        frame: LogicalRect,
        monitor: &MonitorInfo,
    ) -> Result<(), UiError> {
        platform::set_frame_exact(window, frame, monitor)
    }

    fn set_alpha(&self, window: &WebviewWindow<R>, alpha: f64) -> Result<(), UiError> {
        platform::set_alpha(window, alpha)
    }

    fn order_front(&self, window: &WebviewWindow<R>) -> Result<(), UiError> {
        platform::order_front_regardless(window)
    }

    fn focus(&self, window: &WebviewWindow<R>) -> Result<(), UiError> {
        platform::focus_window(window, "focus_shelf")
    }

    fn hide(&self, window: &WebviewWindow<R>) -> Result<(), UiError> {
        platform::hide_window(window, "hide_shelf")
    }

    fn destroy(&self, window: &WebviewWindow<R>) -> Result<(), UiError> {
        destroy_and_wait(window)
    }
}

pub struct ShelfWindow<R: Runtime> {
    app: AppHandle<R>,
    runner: TauriMainThread,
    surface: Arc<dyn ShelfSurface<R>>,
    visible: Arc<AtomicBool>,
    has_policy: AtomicBool,
    renewal: WindowRenewal,
}

impl<R: Runtime> ShelfWindow<R> {
    pub fn new(app: AppHandle<R>) -> Self {
        Self::with_surface(app, Arc::new(NativeShelf))
    }

    fn with_surface(app: AppHandle<R>, surface: Arc<dyn ShelfSurface<R>>) -> Self {
        Self {
            runner: TauriMainThread::new(app.clone()),
            app,
            surface,
            visible: Arc::default(),
            has_policy: AtomicBool::default(),
            renewal: WindowRenewal::default(),
        }
    }

    pub fn is_visible(&self) -> bool {
        self.visible.load(Ordering::SeqCst)
    }

    fn window(&self) -> Option<WebviewWindow<R>> {
        self.app.get_webview_window(SHELF_LABEL)
    }

    fn on_window(
        &self,
        operation: &'static str,
        act: impl FnOnce(&dyn ShelfSurface<R>, &WebviewWindow<R>, &AtomicBool) -> Result<(), UiError>
        + Send
        + 'static,
    ) -> Result<(), UiError> {
        let window = self
            .window()
            .ok_or_else(|| missing(SHELF_LABEL.to_owned()))?;
        let (surface, visible) = (Arc::clone(&self.surface), Arc::clone(&self.visible));
        on_main(&self.runner, operation, move || {
            act(surface.as_ref(), &window, &visible)
        })
        .map_err(main_failed(operation))?
    }

    pub fn ensure(&self) -> Result<(), UiError> {
        if self.window().is_none() {
            self.create()?;
        }
        if self.has_policy.load(Ordering::SeqCst) {
            return Ok(());
        }
        self.on_window("shelf_policy", |surface, window, _| {
            surface.apply_policy(window)
        })?;
        self.has_policy.store(true, Ordering::SeqCst);
        Ok(())
    }

    fn create(&self) -> Result<(), UiError> {
        self.has_policy.store(false, Ordering::SeqCst);
        let config = shelf_window_config();
        let window =
            WebviewWindowBuilder::new(&self.app, SHELF_LABEL, WebviewUrl::App(SHELF_URL.into()))
                .title(WINDOW_TITLE)
                .decorations(config.decorations)
                .transparent(config.transparent)
                .shadow(config.shadow)
                .resizable(config.resizable)
                .maximizable(config.maximizable)
                .skip_taskbar(config.skip_taskbar)
                .always_on_top(config.always_on_top)
                .content_protected(config.content_protected)
                .focusable(config.focusable)
                .focused(config.focused)
                .visible(config.visible)
                .on_navigation(shelf_guard)
                .build()
                .map_err(tauri_failed("create_shelf"))?;
        let app = self.app.clone();
        window.on_window_event(move |event| on_window_event(&app, event));
        Ok(())
    }

    pub fn ticket(&self) -> Option<RenewalTicket> {
        self.renewal.ticket()
    }

    pub fn renew(&self, ticket: RenewalTicket) {
        self.renewal.redeem(ticket, || {
            if let Err(error) = self.replace() {
                tracing::warn!(code = "renew_shelf_failed", error = %error);
            }
        });
    }

    fn replace(&self) -> Result<(), UiError> {
        if let Some(window) = self.window() {
            self.surface.destroy(&window)?;
            self.has_policy.store(false, Ordering::SeqCst);
        }
        self.ensure()
    }

    pub fn show(&self, open: &ShelfOpen, monitor: &MonitorInfo) -> Result<(), UiError> {
        let ShelfOpen {
            generation, frame, ..
        } = *open;
        let monitor = monitor.clone();
        let _window = self.renewal.begin_use();
        self.ensure()?;
        self.on_window("show_shelf", move |surface, window, visible| {
            surface.set_alpha(window, 0.0)?;
            surface.set_frame(window, frame.rect, &monitor)?;
            visible.store(true, Ordering::SeqCst);
            surface.order_front(window)
        })
        .and_then(|()| self.tell(EventName::ShelfShow, &ShelfShowEvent { generation }))
        .inspect(|()| {
            let position = frame.position.as_str();
            tracing::debug!(code = "shelf_shown", generation, position);
        })
        .inspect_err(|_| {
            if let Err(error) = self.put_away() {
                tracing::warn!(code = "shelf_window_left", generation, error = %error);
            }
        })
    }

    pub fn reveal(&self) -> Result<(), UiError> {
        self.on_window("reveal_shelf", |surface, window, visible| {
            if !visible.load(Ordering::SeqCst) {
                return Ok(());
            }
            surface.set_alpha(window, 1.0)?;
            surface.focus(window)
        })
    }

    pub fn frame(&self, frame: &ShelfFrame, monitor: &MonitorInfo) -> Result<(), UiError> {
        let (rect, monitor) = (frame.rect, monitor.clone());
        self.on_window("frame_shelf", move |surface, window, _| {
            surface.set_frame(window, rect, &monitor)
        })?;
        self.tell(EventName::ShelfMoved, &ShelfFrameView::from(frame))
    }

    pub fn hide(&self, generation: u64, animate: bool) -> Result<(), UiError> {
        if self.window().is_none() {
            return Ok(());
        }
        let hidden = if animate { Ok(()) } else { self.put_away() };
        let event = ShelfHideEvent {
            generation,
            animate,
        };
        let told = self.tell(EventName::ShelfHide, &event);
        tracing::debug!(code = "shelf_hide", generation, animate);
        hidden.and(told)
    }

    fn put_away(&self) -> Result<(), UiError> {
        self.on_window("hide_shelf", |surface, window, visible| {
            surface.hide(window)?;
            visible.store(false, Ordering::SeqCst);
            Ok(())
        })
    }

    fn tell<T: Serialize>(&self, name: EventName, payload: &T) -> Result<(), UiError> {
        emit_to(&self.app, SHELF_LABEL, name, payload)
    }
}

pub fn on_window_event<R: Runtime>(app: &AppHandle<R>, event: &WindowEvent) {
    let WindowEvent::Focused(is_focused) = event else {
        return;
    };
    let Some(state) = managed_state(app) else {
        return;
    };
    if *is_focused {
        state.shelf.focused();
        return;
    }
    let shelf = Arc::clone(&state.shelf);
    run_blocking("shelf_blur", move || shelf.close(ShelfClose::Blur));
}

#[cfg(test)]
#[cfg(feature = "test-harness")]
mod tests {
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    use glintshot_core::capture::mock::monitor;
    use glintshot_core::clipboard::ClipboardKind;
    use glintshot_core::geometry::{shelf_frame, shelf_range};
    use glintshot_core::history::{HistorySink, HistoryState, ItemId};
    use glintshot_core::settings::ShelfPosition;
    use glintshot_core::store::{Counts, ItemPage, ItemRow};
    use glintshot_core::ui_port::UiPort;
    use serde_json::{Value, json};
    use tauri::test::{MockRuntime, mock_app};
    use tauri::{Listener, Manager};

    use super::*;
    use crate::history::HistoryEvents;
    use crate::window_manager::{QUICK_CARD_LABEL, WindowManager};
    use crate::window_renewal::RENEWAL_DELAY;

    #[derive(Default)]
    struct RecordingShelf {
        calls: Mutex<Vec<String>>,
        failing: Mutex<Option<&'static str>>,
    }

    impl RecordingShelf {
        fn record(&self, name: &'static str, call: String) -> Result<(), UiError> {
            self.calls.lock().unwrap().push(call);
            if *self.failing.lock().unwrap() == Some(name) {
                return Err(UiError::Tauri { operation: name });
            }
            Ok(())
        }

        fn take(&self) -> Vec<String> {
            std::mem::take(&mut *self.calls.lock().unwrap())
        }
    }

    impl ShelfSurface<MockRuntime> for RecordingShelf {
        fn apply_policy(&self, _window: &WebviewWindow<MockRuntime>) -> Result<(), UiError> {
            self.record("policy", "policy".to_owned())
        }

        fn set_frame(
            &self,
            _window: &WebviewWindow<MockRuntime>,
            r: LogicalRect,
            monitor: &MonitorInfo,
        ) -> Result<(), UiError> {
            let call = format!(
                "frame {},{} {}x{} on {}",
                r.x, r.y, r.width, r.height, monitor.id.0
            );
            self.record("frame", call)
        }

        fn set_alpha(
            &self,
            _window: &WebviewWindow<MockRuntime>,
            alpha: f64,
        ) -> Result<(), UiError> {
            self.record("alpha", format!("alpha {alpha}"))
        }

        fn order_front(&self, _window: &WebviewWindow<MockRuntime>) -> Result<(), UiError> {
            self.record("front", "front".to_owned())
        }

        fn focus(&self, _window: &WebviewWindow<MockRuntime>) -> Result<(), UiError> {
            self.record("focus", "focus".to_owned())
        }

        fn hide(&self, _window: &WebviewWindow<MockRuntime>) -> Result<(), UiError> {
            self.record("hide", "hide".to_owned())
        }

        fn destroy(&self, _window: &WebviewWindow<MockRuntime>) -> Result<(), UiError> {
            self.record("destroy", "destroy".to_owned())
        }
    }

    type Heard = Arc<Mutex<Vec<(&'static str, Value)>>>;

    struct Bed {
        app: tauri::App<MockRuntime>,
        shelf: ShelfWindow<MockRuntime>,
        surface: Arc<RecordingShelf>,
        heard: Heard,
    }

    impl Bed {
        fn new() -> Self {
            let app = mock_app();
            let surface = Arc::new(RecordingShelf::default());
            let shelf = ShelfWindow::with_surface(
                app.handle().clone(),
                Arc::clone(&surface) as Arc<dyn ShelfSurface<MockRuntime>>,
            );
            Self {
                app,
                shelf,
                surface,
                heard: Heard::default(),
            }
        }

        fn with_window() -> Self {
            let bed = Self::new();
            bed.shelf.ensure().unwrap();
            let window = bed.app.get_webview_window(SHELF_LABEL).unwrap();
            for name in ["shelf:show", "shelf:hide", "shelf:moved"] {
                let heard = Arc::clone(&bed.heard);
                window.listen(name, move |event| {
                    let payload = serde_json::from_str(event.payload()).unwrap();
                    heard.lock().unwrap().push((name, payload));
                });
            }
            bed.surface.take();
            bed
        }

        fn heard(&self) -> Vec<(&'static str, Value)> {
            std::mem::take(&mut *self.heard.lock().unwrap())
        }
    }

    fn screen() -> MonitorInfo {
        monitor(2, 0.0, 1440.0, 900.0, 2.0)
    }

    fn frame(size: f64) -> ShelfFrame {
        let position = ShelfPosition::Bottom;
        ShelfFrame {
            position,
            size,
            range: shelf_range(position, &screen()),
            rect: shelf_frame(position, size, &screen()),
        }
    }

    fn open(generation: u64) -> ShelfOpen {
        ShelfOpen {
            generation,
            frame: frame(300.0),
            saving: true,
            saving_any: true,
            saving_images: true,
            mask_sensitive: true,
            page: None,
        }
    }

    #[test]
    fn without_a_window_nothing_can_be_revealed_or_moved_and_nothing_is_left_to_hide() {
        let bed = Bed::new();
        let gone = || {
            Err(UiError::WindowMissing {
                label: "shelf".to_owned(),
            })
        };
        assert_eq!(bed.shelf.reveal(), gone());
        assert_eq!(bed.shelf.frame(&frame(300.0), &screen()), gone());
        assert_eq!(bed.shelf.hide(1, true), Ok(()));
        assert_eq!(bed.shelf.hide(1, false), Ok(()));
        assert!(!bed.shelf.is_visible());
        assert_eq!(bed.surface.take(), [] as [String; 0]);
    }

    #[test]
    fn the_window_is_created_once_hidden_and_with_its_policy() {
        let bed = Bed::new();
        bed.shelf.ensure().unwrap();
        bed.shelf.ensure().unwrap();
        assert!(bed.app.get_webview_window("shelf").is_some());
        assert_eq!(bed.surface.take(), ["policy"]);
        assert!(!bed.shelf.is_visible());
    }

    #[test]
    fn a_window_that_could_not_be_prepared_is_prepared_by_the_next_show() {
        let bed = Bed::new();
        *bed.surface.failing.lock().unwrap() = Some("policy");
        assert_eq!(
            bed.shelf.ensure(),
            Err(UiError::Tauri {
                operation: "policy"
            })
        );

        *bed.surface.failing.lock().unwrap() = None;
        bed.surface.take();
        bed.shelf.show(&open(1), &screen()).unwrap();
        assert_eq!(bed.surface.take()[..2], ["policy", "alpha 0"]);
        assert!(bed.shelf.is_visible());
    }

    #[test]
    fn a_missing_window_is_created_by_the_next_show() {
        let bed = Bed::new();
        bed.shelf.show(&open(1), &screen()).unwrap();
        assert!(bed.app.get_webview_window(SHELF_LABEL).is_some());
        assert_eq!(bed.surface.take()[..2], ["policy", "alpha 0"]);
    }

    #[test]
    fn the_shelf_is_shown_transparent_and_gets_the_focus_when_it_is_revealed() {
        let bed = Bed::with_window();
        bed.shelf.show(&open(3), &screen()).unwrap();
        assert_eq!(
            bed.surface.take(),
            ["alpha 0", "frame 24,576 1392x300 on 2", "front"]
        );
        let heard = bed.heard();
        assert_eq!(heard.len(), 1);
        assert_eq!(heard[0].0, "shelf:show");
        assert_eq!(heard[0].1["generation"], json!(3));
        assert!(bed.shelf.is_visible());

        bed.shelf.reveal().unwrap();
        assert_eq!(bed.surface.take(), ["alpha 1", "focus"]);
    }

    fn copied(words: &str) -> ItemPage {
        let row = ItemRow {
            id: ItemId(21),
            kind: ClipboardKind::Text,
            sensitive: None,
            tail: None,
            preview: Some(words.to_owned()),
            title: Some(words.to_owned()),
            app: None,
            used_at: 1,
            pinned: false,
            truncated: false,
            reduced: false,
            width: None,
            height: None,
            chars: None,
            bytes: 1,
            file_count: None,
            plain: true,
        };
        ItemPage {
            rows: vec![row],
            total: 1,
            next: None,
        }
    }

    #[test]
    fn a_listener_of_every_event_hears_that_the_shelf_opens_but_never_its_content() {
        let bed = Bed::with_window();
        let heard = Heard::default();
        for name in EventName::ALL.map(EventName::as_str) {
            let heard = Arc::clone(&heard);
            bed.app.listen_any(name, move |event| {
                let payload = serde_json::from_str(event.payload()).unwrap();
                heard.lock().unwrap().push((name, payload));
            });
        }
        let open = ShelfOpen {
            page: Some(copied("SENTINEL-7f3a")),
            ..open(3)
        };
        bed.shelf.show(&open, &screen()).unwrap();
        bed.shelf.frame(&open.frame, &screen()).unwrap();
        bed.shelf.hide(3, true).unwrap();

        let moved = json!({"position": "bottom", "size": 300.0, "min": 220.0, "max": 540.0});
        assert_eq!(
            *heard.lock().unwrap(),
            [
                ("shelf:show", json!({"generation": 3})),
                ("shelf:moved", moved),
                ("shelf:hide", json!({"generation": 3, "animate": true})),
            ]
        );
    }

    #[test]
    fn a_resized_shelf_is_told_its_new_size_and_limits() {
        let bed = Bed::with_window();
        bed.shelf.frame(&frame(420.0), &screen()).unwrap();
        assert_eq!(bed.surface.take(), ["frame 24,456 1392x420 on 2"]);
        let moved = json!({"position": "bottom", "size": 420.0, "min": 220.0, "max": 540.0});
        assert_eq!(bed.heard(), [("shelf:moved", moved)]);
    }

    #[test]
    fn an_animated_hide_leaves_the_window_to_the_page_and_a_plain_one_hides_it_now() {
        let bed = Bed::with_window();
        bed.shelf.show(&open(3), &screen()).unwrap();
        bed.surface.take();
        bed.heard();

        bed.shelf.hide(3, true).unwrap();
        assert_eq!(bed.surface.take(), [] as [String; 0]);
        let told = |animate| ("shelf:hide", json!({"generation": 3, "animate": animate}));
        assert_eq!(bed.heard(), [told(true)]);
        assert!(bed.shelf.is_visible());

        bed.shelf.hide(3, false).unwrap();
        assert_eq!(bed.surface.take(), ["hide"]);
        assert_eq!(bed.heard(), [told(false)]);
        assert!(!bed.shelf.is_visible());
    }

    #[test]
    fn a_shelf_that_was_used_gets_a_new_window_once() {
        let bed = Bed::with_window();
        assert_eq!(bed.shelf.ticket(), None);
        bed.shelf.show(&open(3), &screen()).unwrap();
        bed.shelf.hide(3, false).unwrap();
        let ticket = bed.shelf.ticket().unwrap();
        bed.surface.take();

        bed.shelf.renew(ticket);
        assert_eq!(bed.surface.take(), ["destroy", "policy"]);
        bed.shelf.renew(ticket);
        assert_eq!(bed.surface.take(), [] as [String; 0]);
        assert_eq!(bed.shelf.ticket(), None);

        bed.shelf.show(&open(4), &screen()).unwrap();
        assert!(bed.shelf.is_visible());
    }

    #[test]
    fn a_shelf_opened_again_keeps_its_window_until_it_is_hidden() {
        let bed = Bed::with_window();
        bed.shelf.show(&open(3), &screen()).unwrap();
        bed.shelf.hide(3, false).unwrap();
        let early = bed.shelf.ticket().unwrap();
        bed.shelf.show(&open(4), &screen()).unwrap();
        bed.surface.take();

        bed.shelf.renew(early);
        assert_eq!(bed.surface.take(), [] as [String; 0]);
        assert!(bed.shelf.is_visible());
    }

    #[test]
    fn hiding_the_shelf_renews_its_window_after_a_while() {
        let bed = Bed::with_window();
        WebviewWindowBuilder::new(&bed.app, QUICK_CARD_LABEL, WebviewUrl::default())
            .build()
            .unwrap();
        let mut manager = WindowManager::new(bed.app.handle().clone());
        manager.shelf = bed.shelf;
        let manager = Arc::new(manager);
        bed.app.manage(Arc::clone(&manager));
        manager.show_shelf(&open(3), &screen()).unwrap();
        manager.hide_shelf(3, true).unwrap();
        manager.hide_shelf(3, false).unwrap();
        bed.surface.take();

        let mut calls = Vec::new();
        let deadline = Instant::now() + RENEWAL_DELAY * 3;
        while calls.len() < 2 && Instant::now() < deadline {
            calls.extend(bed.surface.take());
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(calls, ["destroy", "policy"]);
    }

    #[test]
    fn a_late_reveal_never_brings_a_hidden_shelf_back() {
        let bed = Bed::with_window();
        bed.shelf.show(&open(3), &screen()).unwrap();
        bed.shelf.hide(3, false).unwrap();
        bed.surface.take();
        bed.shelf.reveal().unwrap();
        assert_eq!(bed.surface.take(), [] as [String; 0]);
    }

    #[test]
    fn a_history_change_is_told_to_the_shelf_only_while_it_is_visible() {
        let bed = Bed::with_window();
        let mut manager = WindowManager::new(bed.app.handle().clone());
        manager.shelf = bed.shelf;
        let manager = Arc::new(manager);
        bed.app.manage(Arc::clone(&manager));
        let totals = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&totals);
        let window = bed.app.get_webview_window(SHELF_LABEL).unwrap();
        window.listen("history:changed", move |event| {
            let state: Value = serde_json::from_str(event.payload()).unwrap();
            sink.lock().unwrap().push(state["total"].clone());
        });
        let events = HistoryEvents::new(bed.app.handle().clone());
        let change = |total| {
            events.changed(&HistoryState {
                counts: Counts {
                    total,
                    pinned: 0,
                    old_copy: false,
                },
                read_denied: false,
            });
        };
        let quiet = || std::thread::sleep(Duration::from_millis(150));

        change(1);
        quiet();
        assert_eq!(*totals.lock().unwrap(), [] as [Value; 0]);
        manager.show_shelf(&open(3), &screen()).unwrap();
        change(2);
        let deadline = Instant::now() + Duration::from_secs(5);
        while totals.lock().unwrap().is_empty() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(*totals.lock().unwrap(), [json!(2)]);
        manager.hide_shelf(3, false).unwrap();
        change(3);
        quiet();
        assert_eq!(*totals.lock().unwrap(), [json!(2)]);
    }

    #[test]
    fn a_shelf_that_cannot_be_shown_is_hidden_again() {
        let bed = Bed::with_window();
        *bed.surface.failing.lock().unwrap() = Some("front");
        assert_eq!(
            bed.shelf.show(&open(3), &screen()),
            Err(UiError::Tauri { operation: "front" })
        );
        assert_eq!(bed.surface.take().last().map(String::as_str), Some("hide"));
        assert_eq!(bed.heard(), []);
        assert!(!bed.shelf.is_visible());
    }
}
