use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::Arc;

use glintshot_core::drag_out::{DragEnd, DragError, DragPreview, DragSource};
use glintshot_core::errors::PlatformError;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{
    AllocAnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
};
use objc2_app_kit::{
    NSDragOperation, NSDraggingContext, NSDraggingItem, NSDraggingSession, NSDraggingSource,
    NSEvent, NSEventModifierFlags, NSEventType, NSImage, NSWindow,
};
use objc2_core_graphics::{CGEventSource, CGEventSourceStateID, CGEventType};
use objc2_foundation::{
    NSArray, NSData, NSObject, NSObjectProtocol, NSPoint, NSProcessInfo, NSRect, NSSize, NSURL,
};

use super::sessions::{EndSink, NativeDrag, OnEnd, Sessions};
use crate::main_thread::{MainThreadRunner, on_main};
use crate::window_native::NsWindowHandle;

const LEFT_BUTTON: usize = 1;

pub type DragWindow = Arc<dyn Fn() -> Option<NsWindowHandle> + Send + Sync>;

pub struct AppKitDragSource {
    runner: Arc<dyn MainThreadRunner>,
    window: DragWindow,
    sessions: Arc<Sessions>,
}

impl AppKitDragSource {
    pub fn new(runner: Arc<dyn MainThreadRunner>, window: DragWindow) -> Self {
        Self {
            runner,
            window,
            sessions: Arc::default(),
        }
    }
}

impl DragSource for AppKitDragSource {
    fn is_active(&self) -> bool {
        self.sessions.is_active(left_button_ups())
    }

    fn begin(&self, file: &Path, preview: &DragPreview, on_end: OnEnd) -> Result<(), DragError> {
        let (sessions, window) = (Arc::clone(&self.sessions), Arc::clone(&self.window));
        let (file, preview) = (file.to_owned(), preview.clone());
        on_main(self.runner.as_ref(), "begin_drag", move || {
            sessions.begin(&AppKitDrag { window }, &file, &preview, on_end)
        })
        .map_err(DragError::Platform)?
    }
}

struct AppKitDrag {
    window: DragWindow,
}

impl NativeDrag for AppKitDrag {
    fn button_ups(&self) -> u32 {
        left_button_ups()
    }

    fn is_pressed(&self) -> bool {
        NSEvent::pressedMouseButtons() & LEFT_BUTTON != 0
    }

    fn begin(&self, file: &Path, preview: &DragPreview, sink: EndSink) -> Result<(), DragError> {
        let window = (self.window)()
            .and_then(|handle| handle.window())
            .ok_or(DragError::WindowMissing)?;
        start_session(&window, file, preview, move |end| sink.end(end)).map(drop)
    }
}

pub fn left_button_ups() -> u32 {
    CGEventSource::counter_for_event_type(
        CGEventSourceStateID::CombinedSessionState,
        CGEventType::LeftMouseUp,
    )
}

pub fn start_session(
    window: &NSWindow,
    file: &Path,
    preview: &DragPreview,
    on_end: impl Fn(DragEnd) + 'static,
) -> Result<Retained<NSDraggingSession>, DragError> {
    let view = window.contentView().ok_or(DragError::WindowMissing)?;
    let frame = drag_frame(preview, view.bounds().size.height, view.isFlipped());
    let item = dragging_item(file, preview, frame)?;
    let event = drag_event(
        window.mouseLocationOutsideOfEventStream(),
        window.windowNumber(),
    )?;
    let source = DragOrigin::new(window.mtm(), on_end);
    begin_from(&source, |source| {
        view.beginDraggingSessionWithItems_event_source(
            &NSArray::from_retained_slice(&[item]),
            &event,
            ProtocolObject::from_ref(source),
        )
    })
}

fn begin_from<S>(
    source: &DragOrigin,
    begin: impl FnOnce(&DragOrigin) -> S,
) -> Result<S, DragError> {
    let begin = AssertUnwindSafe(|| begin(source));
    match catch_unwind(|| objc2::exception::catch(begin)) {
        Ok(Ok(session)) => Ok(session),
        Ok(Err(_)) | Err(_) => {
            source.retire();
            Err(unavailable("drag_session"))
        }
    }
}

fn unavailable(operation: &'static str) -> DragError {
    DragError::Platform(PlatformError::Unavailable { operation })
}

fn drag_frame(preview: &DragPreview, view_height: f64, is_flipped: bool) -> NSRect {
    let (origin, size) = (preview.origin, preview.size);
    let y = if is_flipped {
        origin.y
    } else {
        view_height - origin.y - size.height
    };
    NSRect::new(
        NSPoint::new(origin.x, y),
        NSSize::new(size.width, size.height),
    )
}

fn dragging_item(
    file: &Path,
    preview: &DragPreview,
    frame: NSRect,
) -> Result<Retained<NSDraggingItem>, DragError> {
    let url = NSURL::from_file_path(file).ok_or_else(|| unavailable("drag_file_url"))?;
    let image = NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(&preview.png))
        .ok_or_else(|| unavailable("drag_image"))?;
    image.setSize(frame.size);
    let item = NSDraggingItem::initWithPasteboardWriter(
        NSDraggingItem::alloc(),
        ProtocolObject::from_ref(&*url),
    );
    unsafe { item.setDraggingFrame_contents(frame, Some(&image)) };
    Ok(item)
}

fn drag_event(location: NSPoint, window: isize) -> Result<Retained<NSEvent>, DragError> {
    NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
        NSEventType::LeftMouseDragged,
        location,
        NSEventModifierFlags::empty(),
        NSProcessInfo::processInfo().systemUptime(),
        window,
        None,
        0,
        1,
        1.0,
    )
    .ok_or_else(|| unavailable("drag_event"))
}

fn allowed_operation(context: NSDraggingContext) -> NSDragOperation {
    if context == NSDraggingContext::OutsideApplication {
        NSDragOperation::Copy
    } else {
        NSDragOperation::None
    }
}

fn drag_end(operation: NSDragOperation) -> DragEnd {
    if operation == NSDragOperation::None {
        DragEnd::Cancelled
    } else {
        DragEnd::Dropped
    }
}

thread_local! {
    static ORIGINS: RefCell<Vec<Retained<DragOrigin>>> = const { RefCell::new(Vec::new()) };
}

struct OriginIvars {
    on_end: Box<dyn Fn(DragEnd)>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = OriginIvars]
    struct DragOrigin;

    unsafe impl NSObjectProtocol for DragOrigin {}

    unsafe impl NSDraggingSource for DragOrigin {
        #[unsafe(method(draggingSession:sourceOperationMaskForDraggingContext:))]
        fn operations(
            &self,
            _session: &NSDraggingSession,
            context: NSDraggingContext,
        ) -> NSDragOperation {
            allowed_operation(context)
        }

        #[unsafe(method(draggingSession:endedAtPoint:operation:))]
        fn ended(&self, _session: &NSDraggingSession, _point: NSPoint, operation: NSDragOperation) {
            self.finish(operation);
        }
    }
);

impl DragOrigin {
    fn new(mtm: MainThreadMarker, on_end: impl Fn(DragEnd) + 'static) -> Retained<Self> {
        let origin = Self::alloc(mtm).set_ivars(OriginIvars {
            on_end: Box::new(on_end),
        });
        let origin: Retained<Self> = unsafe { msg_send![super(origin), init] };
        ORIGINS.with_borrow_mut(|origins| origins.push(origin.clone()));
        origin
    }

    fn finish(&self, operation: NSDragOperation) {
        let end = drag_end(operation);
        if catch_unwind(AssertUnwindSafe(|| (self.ivars().on_end)(end))).is_err() {
            tracing::error!(code = "drag_end_failed");
        }
        self.retire();
    }

    fn retire(&self) {
        let retired = ORIGINS.with_borrow_mut(|origins| {
            let at = origins
                .iter()
                .position(|origin| std::ptr::eq(&**origin, self));
            at.map(|at| origins.swap_remove(at))
        });
        if let Some(origin) = retired {
            let released_later = Retained::autorelease_ptr(origin);
            debug_assert!(std::ptr::eq(released_later, self));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use glintshot_core::geometry::{LogicalPoint, LogicalSize};
    use glintshot_core::image_ops::{PngSpeed, encode_png};
    use objc2::exception::Exception;

    use super::*;
    use crate::main_thread::QueuedRunner;
    use crate::trace_capture::capture_trace;

    const FILE: &str = "/data/drag/Glintshot (2) é.png";
    const FRAME: NSRect = NSRect::new(NSPoint::new(10.0, 20.0), NSSize::new(30.0, 15.0));

    fn preview() -> DragPreview {
        DragPreview {
            png: encode_png(&[200; 32], 4, 2, PngSpeed::Fast).unwrap(),
            size: LogicalSize {
                width: 30.0,
                height: 15.0,
            },
            origin: LogicalPoint { x: 10.0, y: 20.0 },
        }
    }

    fn origins() -> usize {
        ORIGINS.with_borrow(Vec::len)
    }

    fn test_origin(on_end: impl Fn(DragEnd) + 'static) -> Retained<DragOrigin> {
        DragOrigin::new(unsafe { MainThreadMarker::new_unchecked() }, on_end)
    }

    fn inline_source(windows_asked: &Arc<AtomicUsize>) -> AppKitDragSource {
        let runner = QueuedRunner::new(Arc::new(|_| Ok(())), Arc::new(|| true));
        let asked = Arc::clone(windows_asked);
        AppKitDragSource::new(
            Arc::new(runner),
            Arc::new(move || {
                asked.fetch_add(1, Ordering::SeqCst);
                None
            }),
        )
    }

    #[test]
    fn the_preview_frame_follows_the_direction_of_the_view() {
        assert_eq!(drag_frame(&preview(), 100.0, true), FRAME);
        let from_below = NSRect::new(NSPoint::new(10.0, 65.0), NSSize::new(30.0, 15.0));
        assert_eq!(drag_frame(&preview(), 100.0, false), from_below);
    }

    #[test]
    fn the_item_carries_the_file_url_under_the_preview_image() {
        let item = dragging_item(Path::new(FILE), &preview(), FRAME).unwrap();
        let url = item.item().downcast::<NSURL>().unwrap();
        assert!(url.isFileURL());
        assert_eq!(url.to_file_path().unwrap(), Path::new(FILE));
        assert_eq!(item.draggingFrame(), FRAME);
        let components = item.imageComponents().unwrap();
        assert_eq!(components.len(), 1);
        let image = components.objectAtIndex(0).contents().unwrap();
        let image = image.downcast::<NSImage>().unwrap();
        assert_eq!(image.size(), FRAME.size);
    }

    #[test]
    fn a_preview_that_is_no_image_is_refused() {
        let broken = DragPreview {
            png: b"broken".to_vec(),
            ..preview()
        };
        assert_eq!(
            dragging_item(Path::new(FILE), &broken, FRAME).err(),
            Some(unavailable("drag_image"))
        );
    }

    #[test]
    fn the_event_is_a_left_drag_at_the_pointer_in_the_window() {
        let before = NSProcessInfo::processInfo().systemUptime();
        let event = drag_event(NSPoint::new(12.0, 34.0), 77).unwrap();
        assert_eq!(event.r#type(), NSEventType::LeftMouseDragged);
        assert_eq!(event.locationInWindow(), NSPoint::new(12.0, 34.0));
        assert_eq!(event.windowNumber(), 77);
        assert!((before..before + 60.0).contains(&event.timestamp()));
    }

    #[test]
    fn a_drop_is_a_copy_and_only_outside_the_app() {
        assert_eq!(
            allowed_operation(NSDraggingContext::OutsideApplication),
            NSDragOperation::Copy
        );
        assert_eq!(
            allowed_operation(NSDraggingContext::WithinApplication),
            NSDragOperation::None
        );
    }

    #[test]
    fn the_end_of_the_session_is_reported_and_its_origin_is_let_go() {
        for (operation, expected) in [
            (NSDragOperation::Copy, DragEnd::Dropped),
            (NSDragOperation::Generic, DragEnd::Dropped),
            (NSDragOperation::None, DragEnd::Cancelled),
        ] {
            let seen = Rc::new(Cell::new(None));
            let report = Rc::clone(&seen);
            let other = test_origin(|_| {});
            let origin = test_origin(move |end| report.set(Some(end)));
            assert_eq!(origins(), 2);
            origin.finish(operation);
            assert_eq!(seen.get(), Some(expected));
            assert_eq!(origins(), 1);
            other.retire();
            assert_eq!(origins(), 0);
        }
    }

    fn exception() -> Retained<Exception> {
        unsafe { Retained::cast_unchecked(NSObject::new()) }
    }

    #[test]
    fn a_session_that_appkit_refuses_is_a_failed_start_and_its_origin_is_let_go() {
        let refusals: [(&str, fn()); 2] = [
            ("nil", || panic!("unexpected NULL")),
            ("exception", || objc2::exception::throw(exception())),
        ];
        for (name, refuse) in refusals {
            let seen = Rc::new(Cell::new(None));
            let report = Rc::clone(&seen);
            let other = test_origin(|_| {});
            let origin = test_origin(move |end| report.set(Some(end)));
            let begun = begin_from(&origin, |_| refuse());
            assert_eq!(begun, Err(unavailable("drag_session")), "{name}");
            assert_eq!(origins(), 1, "{name}");
            assert_eq!(seen.get(), None, "{name}");
            other.retire();
        }
        let origin = test_origin(|_| {});
        assert_eq!(begin_from(&origin, |_| 7), Ok(7));
        assert_eq!(origins(), 1);
        origin.retire();
    }

    #[test]
    fn an_end_that_panics_does_not_unwind_into_appkit() {
        let origin = test_origin(|_| panic!("end failed"));
        let ((), trace) = capture_trace(|| origin.finish(NSDragOperation::Copy));
        assert!(trace.contains("drag_end_failed"), "{trace}");
        assert_eq!(origins(), 0);
    }

    #[test]
    fn the_window_is_looked_up_only_while_the_button_is_pressed() {
        let asked = Arc::default();
        let source = inline_source(&asked);
        let by_button = || {
            if NSEvent::pressedMouseButtons() & 1 == 1 {
                (Err(DragError::WindowMissing), 1)
            } else {
                (Err(DragError::NotPressed), 0)
            }
        };
        let before = by_button();
        let begun = source.begin(Path::new(FILE), &preview(), Box::new(|_| {}));
        let outcome = (begun, asked.load(Ordering::SeqCst));
        assert!([before, by_button()].contains(&outcome), "{outcome:?}");
        assert!(!source.is_active());
    }

    #[test]
    fn a_main_thread_that_does_not_answer_is_a_platform_error() {
        let error = PlatformError::Unavailable {
            operation: "main_run_loop",
        };
        let runner = QueuedRunner::new(Arc::new(move |_| Err(error)), Arc::new(|| false));
        let source = AppKitDragSource::new(Arc::new(runner), Arc::new(|| None));
        let ends = Arc::new(AtomicUsize::new(0));
        let ended = Arc::clone(&ends);
        let on_end = Box::new(move |_| {
            ended.fetch_add(1, Ordering::SeqCst);
        });
        let begun = source.begin(Path::new(FILE), &preview(), on_end);
        assert_eq!(begun, Err(DragError::Platform(error)));
        assert_eq!(ends.load(Ordering::SeqCst), 0);
        assert_eq!(Arc::strong_count(&ends), 1);
    }
}
