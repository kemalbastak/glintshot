use std::cell::Cell;
use std::rc::Rc;

use glintshot_core::drag_out::{DragEnd, DragError};
use glintshot_core::errors::PlatformError;

use super::sessions::EndSink;
use crate::main_thread::LoopJob;

pub const NO_EFFECT: u32 = 0;
pub const LEFT_BUTTON: i32 = 1;
pub const RIGHT_BUTTON: i32 = 2;

pub fn primary_button(is_swapped: bool) -> i32 {
    if is_swapped {
        RIGHT_BUTTON
    } else {
        LEFT_BUTTON
    }
}

pub fn is_down(key_state: i16) -> bool {
    key_state < 0
}

pub trait ModalDrag: 'static {
    fn is_pressed(&self) -> bool;
    fn run(self) -> Result<u32, PlatformError>;
}

struct PostedEnd {
    sink: EndSink,
    end: DragEnd,
    has_begun: Rc<Cell<bool>>,
}

impl PostedEnd {
    fn finish(mut self, end: DragEnd) {
        self.end = end;
    }
}

impl Drop for PostedEnd {
    fn drop(&mut self) {
        if self.has_begun.get() {
            self.sink.end(self.end);
        }
    }
}

fn run(drag: impl ModalDrag) -> DragEnd {
    if !drag.is_pressed() {
        return DragEnd::Cancelled;
    }
    match drag.run() {
        Ok(NO_EFFECT) => DragEnd::Cancelled,
        Ok(_) => DragEnd::Dropped,
        Err(error) => {
            tracing::warn!(code = "drag_run_failed", error = %error);
            DragEnd::Cancelled
        }
    }
}

pub fn post_drag(
    post: impl FnOnce(LoopJob) -> Result<(), PlatformError>,
    drag: impl ModalDrag,
    sink: EndSink,
) -> Result<(), DragError> {
    let has_begun = Rc::new(Cell::new(false));
    let posted = PostedEnd {
        sink,
        end: DragEnd::Cancelled,
        has_begun: Rc::clone(&has_begun),
    };
    post(Box::new(move || posted.finish(run(drag)))).map_err(DragError::Platform)?;
    has_begun.set(true);
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::path::Path;
    use std::sync::{Arc, Mutex};

    use glintshot_core::drag_out::DragPreview;
    use glintshot_core::geometry::{LogicalPoint, LogicalSize};

    use super::super::sessions::{NativeDrag, Sessions};
    use super::*;
    use crate::main_loop::run_contained;
    use crate::trace_capture::capture_trace;

    const COPIED: u32 = 1;

    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Step {
        Ran,
        Released,
        Ended(DragEnd),
    }
    use Step::*;

    #[derive(Clone)]
    struct FakeDrag {
        is_pressed: Rc<Cell<bool>>,
        outcome: Option<Result<u32, PlatformError>>,
        steps: Arc<Mutex<Vec<Step>>>,
    }

    impl ModalDrag for FakeDrag {
        fn is_pressed(&self) -> bool {
            self.is_pressed.get()
        }

        fn run(self) -> Result<u32, PlatformError> {
            self.steps.lock().unwrap().push(Ran);
            let outcome = self.outcome.expect("run failed");
            self.steps.lock().unwrap().push(Released);
            outcome
        }
    }

    struct Native {
        drag: FakeDrag,
        queue: RefCell<Vec<LoopJob>>,
        post_error: Option<PlatformError>,
    }

    impl NativeDrag for Native {
        fn button_ups(&self) -> u32 {
            0
        }

        fn is_pressed(&self) -> bool {
            true
        }

        fn begin(&self, _: &Path, _: &DragPreview, sink: EndSink) -> Result<(), DragError> {
            let post = |job| {
                if let Some(error) = self.post_error {
                    drop(job);
                    return Err(error);
                }
                self.queue.borrow_mut().push(job);
                Ok(())
            };
            post_drag(post, self.drag.clone(), sink)
        }
    }

    struct Rig {
        sessions: Arc<Sessions>,
        native: Native,
    }

    impl Rig {
        fn new(outcome: Option<Result<u32, PlatformError>>) -> Self {
            Self {
                sessions: Arc::default(),
                native: Native {
                    drag: FakeDrag {
                        is_pressed: Rc::new(Cell::new(true)),
                        outcome,
                        steps: Arc::default(),
                    },
                    queue: RefCell::default(),
                    post_error: None,
                },
            }
        }

        fn begin(&self) -> Result<(), DragError> {
            let preview = DragPreview {
                png: Vec::new(),
                size: LogicalSize {
                    width: 2.0,
                    height: 1.0,
                },
                origin: LogicalPoint { x: 0.0, y: 0.0 },
            };
            let steps = Arc::clone(&self.native.drag.steps);
            let on_end = Box::new(move |end| steps.lock().unwrap().push(Ended(end)));
            self.sessions
                .begin(&self.native, Path::new("a.png"), &preview, on_end)
        }

        fn posted(&self) -> LoopJob {
            let mut queue = self.native.queue.borrow_mut();
            assert_eq!(queue.len(), 1);
            queue.remove(0)
        }

        fn steps(&self) -> Vec<Step> {
            self.native.drag.steps.lock().unwrap().clone()
        }
    }

    #[test]
    fn the_primary_button_follows_the_swapped_mouse() {
        assert_eq!(primary_button(false), LEFT_BUTTON);
        assert_eq!(primary_button(true), RIGHT_BUTTON);
    }

    #[test]
    fn only_the_sign_of_the_key_state_says_that_a_button_is_down() {
        for (state, expected) in [(i16::MIN, true), (-0x7FFF, true), (1, false), (0, false)] {
            assert_eq!(is_down(state), expected, "{state}");
        }
    }

    #[test]
    fn begin_returns_before_the_modal_drag_runs_and_its_end_follows_once() {
        let rig = Rig::new(Some(Ok(COPIED)));
        assert_eq!(rig.begin(), Ok(()));
        assert_eq!(rig.steps(), []);
        assert!(rig.sessions.is_active(0));

        run_contained(rig.posted());
        assert_eq!(rig.steps(), [Ran, Released, Ended(DragEnd::Dropped)]);
        assert!(!rig.sessions.is_active(0));
    }

    #[test]
    fn a_drag_without_an_effect_is_cancelled() {
        let rig = Rig::new(Some(Ok(NO_EFFECT)));
        rig.begin().unwrap();
        run_contained(rig.posted());
        assert_eq!(rig.steps(), [Ran, Released, Ended(DragEnd::Cancelled)]);
    }

    #[test]
    fn a_drag_that_the_system_refuses_is_cancelled_and_logged() {
        let rig = Rig::new(Some(Err(PlatformError::Os {
            operation: "do_drag_drop",
            code: 5,
        })));
        rig.begin().unwrap();
        let ((), trace) = capture_trace(|| run_contained(rig.posted()));
        assert!(trace.contains("drag_run_failed"), "{trace}");
        assert_eq!(rig.steps(), [Ran, Released, Ended(DragEnd::Cancelled)]);
    }

    #[test]
    fn a_button_that_went_up_before_the_drag_runs_cancels_it() {
        let rig = Rig::new(Some(Ok(COPIED)));
        rig.begin().unwrap();
        rig.native.drag.is_pressed.set(false);
        run_contained(rig.posted());
        assert_eq!(rig.steps(), [Ended(DragEnd::Cancelled)]);
        assert!(!rig.sessions.is_active(0));
    }

    #[test]
    fn a_drag_that_cannot_be_posted_fails_without_an_end() {
        let mut rig = Rig::new(Some(Ok(COPIED)));
        let error = PlatformError::Unavailable {
            operation: "set_timer",
        };
        rig.native.post_error = Some(error);
        assert_eq!(rig.begin(), Err(DragError::Platform(error)));
        assert_eq!(rig.steps(), []);
        assert!(!rig.sessions.is_active(0));
    }

    #[test]
    fn a_drag_that_panics_or_is_never_run_is_cancelled_once() {
        let rig = Rig::new(None);
        rig.begin().unwrap();
        run_contained(rig.posted());
        assert_eq!(rig.steps(), [Ran, Ended(DragEnd::Cancelled)]);

        let rig = Rig::new(Some(Ok(COPIED)));
        rig.begin().unwrap();
        drop(rig.posted());
        assert_eq!(rig.steps(), [Ended(DragEnd::Cancelled)]);
        assert!(!rig.sessions.is_active(0));
    }
}
