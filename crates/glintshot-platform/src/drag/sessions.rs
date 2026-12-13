use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use glintshot_core::drag_out::{DragEnd, DragError, DragPreview};

pub type OnEnd = Box<dyn FnOnce(DragEnd) + Send>;

pub trait NativeDrag {
    fn button_ups(&self) -> u32;
    fn is_pressed(&self) -> bool;
    fn begin(&self, file: &Path, preview: &DragPreview, sink: EndSink) -> Result<(), DragError>;
}

struct OpenDrag {
    id: u64,
    button_ups: u32,
    on_end: OnEnd,
}

#[derive(Default)]
struct Table {
    last_id: u64,
    open: Option<OpenDrag>,
}

#[derive(Default)]
pub struct Sessions {
    table: Mutex<Table>,
}

#[derive(Clone)]
pub struct EndSink {
    sessions: Arc<Sessions>,
    id: u64,
}

impl EndSink {
    pub fn end(&self, end: DragEnd) {
        let Some(on_end) = self.sessions.take(self.id) else {
            return;
        };
        if catch_unwind(AssertUnwindSafe(|| on_end(end))).is_err() {
            tracing::error!(code = "drag_end_failed");
        }
    }
}

struct Start<'a> {
    sessions: &'a Sessions,
    id: u64,
    has_begun: bool,
}

impl Drop for Start<'_> {
    fn drop(&mut self) {
        if !self.has_begun {
            drop(self.sessions.take(self.id));
        }
    }
}

impl Sessions {
    pub fn is_active(&self, button_ups: u32) -> bool {
        let table = self.lock();
        table
            .open
            .as_ref()
            .is_some_and(|open| open.button_ups == button_ups)
    }

    pub fn begin(
        self: &Arc<Self>,
        native: &dyn NativeDrag,
        file: &Path,
        preview: &DragPreview,
        on_end: OnEnd,
    ) -> Result<(), DragError> {
        let button_ups = native.button_ups();
        if !native.is_pressed() {
            return Err(DragError::NotPressed);
        }
        let id = self.open(button_ups, on_end);
        let sink = EndSink {
            sessions: Arc::clone(self),
            id,
        };
        let mut start = Start {
            sessions: self,
            id,
            has_begun: false,
        };
        native.begin(file, preview, sink)?;
        start.has_begun = true;
        Ok(())
    }

    fn open(&self, button_ups: u32, on_end: OnEnd) -> u64 {
        let (id, replaced) = {
            let mut table = self.lock();
            table.last_id += 1;
            let id = table.last_id;
            let open = OpenDrag {
                id,
                button_ups,
                on_end,
            };
            (id, table.open.replace(open))
        };
        drop(replaced);
        id
    }

    fn take(&self, id: u64) -> Option<OnEnd> {
        let ended = self.lock().open.take_if(|open| open.id == id);
        ended.map(|open| open.on_end)
    }

    fn lock(&self) -> MutexGuard<'_, Table> {
        self.table.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use glintshot_core::errors::PlatformError;
    use glintshot_core::geometry::{LogicalPoint, LogicalSize};

    use super::super::mock::MockNativeDrag;
    use super::*;
    use crate::trace_capture::capture_trace;

    const FILE: &str = "/data/drag/a.png";

    #[derive(Default)]
    struct Rig {
        sessions: Arc<Sessions>,
        ends: Arc<Mutex<Vec<(u32, DragEnd)>>>,
    }

    fn preview() -> DragPreview {
        DragPreview {
            png: Vec::new(),
            size: LogicalSize {
                width: 2.0,
                height: 1.0,
            },
            origin: LogicalPoint { x: 0.0, y: 0.0 },
        }
    }

    impl Rig {
        fn begin(&self, native: &MockNativeDrag, name: u32) -> Result<(), DragError> {
            let ends = Arc::clone(&self.ends);
            let on_end = Box::new(move |end| ends.lock().unwrap().push((name, end)));
            self.sessions
                .begin(native, Path::new(FILE), &preview(), on_end)
        }

        fn ends(&self) -> Vec<(u32, DragEnd)> {
            self.ends
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone()
        }
    }

    #[test]
    fn a_session_is_active_until_the_button_is_released_or_it_ends() {
        let rig = Rig::default();
        let native = MockNativeDrag::pressed(7);
        assert!(!rig.sessions.is_active(7));
        assert_eq!(rig.begin(&native, 1), Ok(()));
        let [(file, sink)] = native.begun().try_into().ok().unwrap();
        assert_eq!(file, Path::new(FILE));
        assert!(rig.sessions.is_active(7));
        assert!(!rig.sessions.is_active(8));
        assert_eq!(rig.ends(), []);

        sink.end(DragEnd::Cancelled);
        assert!(!rig.sessions.is_active(7));
        assert_eq!(rig.ends(), [(1, DragEnd::Cancelled)]);
        sink.end(DragEnd::Dropped);
        assert_eq!(rig.ends().len(), 1);
    }

    #[test]
    fn a_button_that_is_up_begins_nothing() {
        let rig = Rig::default();
        let native = MockNativeDrag::default();
        assert_eq!(rig.begin(&native, 1), Err(DragError::NotPressed));
        assert_eq!(native.begun().len(), 0);
        assert!(!rig.sessions.is_active(0));
        assert_eq!(rig.ends(), []);
    }

    #[test]
    fn a_session_that_does_not_begin_is_forgotten_without_an_end() {
        let rig = Rig::default();
        let error = DragError::Platform(PlatformError::Unavailable { operation: "test" });
        let native = MockNativeDrag::failing(7, error);
        assert_eq!(rig.begin(&native, 1), Err(error));
        assert!(!rig.sessions.is_active(7));
        native.begun()[0].1.end(DragEnd::Dropped);
        assert_eq!(rig.ends(), []);
        assert_eq!(Arc::strong_count(&rig.ends), 1);
    }

    #[test]
    fn a_begin_that_panics_leaves_no_session_and_the_next_one_works() {
        let rig = Rig::default();
        let native = MockNativeDrag::panicking(7);
        let unwound = catch_unwind(AssertUnwindSafe(|| rig.begin(&native, 1)));
        assert!(unwound.is_err());
        assert!(!rig.sessions.is_active(7));
        assert_eq!(Arc::strong_count(&rig.ends), 1);
        native.begun()[0].1.end(DragEnd::Dropped);
        assert_eq!(rig.ends(), []);

        let next = MockNativeDrag::pressed(7);
        assert_eq!(rig.begin(&next, 2), Ok(()));
        assert!(rig.sessions.is_active(7));
        next.begun()[0].1.end(DragEnd::Dropped);
        assert_eq!(rig.ends(), [(2, DragEnd::Dropped)]);
    }

    #[test]
    fn a_begin_that_fails_leaves_the_session_that_replaced_it_alone() {
        struct Nested(Arc<Sessions>);
        impl NativeDrag for Nested {
            fn button_ups(&self) -> u32 {
                1
            }
            fn is_pressed(&self) -> bool {
                true
            }
            fn begin(&self, file: &Path, _: &DragPreview, _: EndSink) -> Result<(), DragError> {
                let inner = MockNativeDrag::pressed(2);
                self.0.begin(&inner, file, &preview(), Box::new(|_| {}))?;
                Err(DragError::WindowMissing)
            }
        }
        let rig = Rig::default();
        let nested = Nested(Arc::clone(&rig.sessions));
        let begun = rig
            .sessions
            .begin(&nested, Path::new(FILE), &preview(), Box::new(|_| {}));
        assert_eq!(begun, Err(DragError::WindowMissing));
        assert!(rig.sessions.is_active(2));
    }

    #[test]
    fn a_late_end_of_a_replaced_session_does_nothing() {
        let rig = Rig::default();
        let (first, second) = (MockNativeDrag::pressed(1), MockNativeDrag::pressed(2));
        rig.begin(&first, 1).unwrap();
        rig.begin(&second, 2).unwrap();
        first.begun()[0].1.end(DragEnd::Dropped);
        assert_eq!(rig.ends(), []);
        assert!(rig.sessions.is_active(2));
        second.begun()[0].1.end(DragEnd::Dropped);
        assert_eq!(rig.ends(), [(2, DragEnd::Dropped)]);
    }

    #[test]
    fn an_end_that_panics_is_contained_and_logged() {
        let rig = Rig::default();
        let native = MockNativeDrag::pressed(1);
        rig.sessions
            .begin(
                &native,
                Path::new(FILE),
                &preview(),
                Box::new(|_| panic!("end failed")),
            )
            .unwrap();
        let ((), trace) = capture_trace(|| native.begun()[0].1.end(DragEnd::Dropped));
        assert!(trace.contains("drag_end_failed"), "{trace}");
        assert!(!rig.sessions.is_active(1));
        rig.begin(&MockNativeDrag::pressed(1), 2).unwrap();
        assert!(rig.sessions.is_active(1));
    }

    #[test]
    fn an_end_may_begin_the_next_session() {
        let rig = Rig::default();
        let native = MockNativeDrag::pressed(1);
        let sessions = Arc::clone(&rig.sessions);
        rig.sessions
            .begin(
                &native,
                Path::new(FILE),
                &preview(),
                Box::new(move |_| {
                    let next = MockNativeDrag::pressed(5);
                    sessions
                        .begin(&next, Path::new(FILE), &preview(), Box::new(|_| {}))
                        .unwrap();
                }),
            )
            .unwrap();
        native.begun()[0].1.end(DragEnd::Dropped);
        assert!(rig.sessions.is_active(5));
    }
}
