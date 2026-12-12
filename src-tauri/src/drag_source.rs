use std::path::Path;
use std::sync::Arc;

use glintshot_core::drag_out::{DragEnd, DragError, DragPreview, DragSource};

use crate::card_page::CardPageHold;
use crate::scheduler::run_blocking;

pub type HoldCardPage = Box<dyn Fn() -> CardPageHold + Send + Sync>;

pub struct CardDragSource {
    inner: Arc<dyn DragSource>,
    hold_page: HoldCardPage,
}

impl CardDragSource {
    pub fn new(inner: Arc<dyn DragSource>, hold_page: HoldCardPage) -> Self {
        Self { inner, hold_page }
    }
}

impl DragSource for CardDragSource {
    fn is_active(&self) -> bool {
        self.inner.is_active()
    }

    fn begin(
        &self,
        file: &Path,
        preview: &DragPreview,
        on_end: Box<dyn FnOnce(DragEnd) + Send>,
    ) -> Result<(), DragError> {
        let page = (self.hold_page)();
        let handle_end = Box::new(move |end| {
            run_blocking("drag_end", move || {
                on_end(end);
                drop(page);
            });
        });
        self.inner.begin(file, preview, handle_end)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Mutex;
    use std::sync::mpsc::{Receiver, channel};
    use std::thread::{self, ThreadId};
    use std::time::{Duration, Instant};

    use glintshot_core::capture::controller::ToastKey;
    use glintshot_core::drag_out::mock::MockDragSource;
    use glintshot_core::geometry::{LogicalPoint, LogicalSize};
    use glintshot_core::ui_port::{ToastId, ToastSpec};

    use super::*;
    use crate::card_page::{CardPage, CardPageEvent};

    const LIMIT: Duration = Duration::from_secs(10);

    type Ends = Receiver<(DragEnd, ThreadId, bool)>;

    struct Rig {
        inner: Arc<MockDragSource>,
        page: Arc<Mutex<CardPage>>,
        source: CardDragSource,
    }

    fn emptied_page() -> CardPage {
        let mut page = CardPage::default();
        page.open();
        page.post(CardPageEvent::ShowToast(ToastSpec {
            id: ToastId(1),
            key: ToastKey::SaveFailed,
            params: BTreeMap::new(),
            action: None,
        }));
        page.post(CardPageEvent::HideToast(ToastId(1)));
        page
    }

    fn is_held(page: &Mutex<CardPage>) -> bool {
        page.lock().unwrap().emptied().is_none()
    }

    impl Rig {
        fn new() -> Self {
            let inner = Arc::new(MockDragSource::default());
            let page = Arc::new(Mutex::new(emptied_page()));
            let held = Arc::clone(&page);
            let hold = Box::new(move || CardPageHold::new(&held));
            Self {
                source: CardDragSource::new(Arc::clone(&inner) as Arc<dyn DragSource>, hold),
                inner,
                page,
            }
        }

        fn begin(&self) -> (Result<(), DragError>, Ends) {
            let preview = DragPreview {
                png: Vec::new(),
                size: LogicalSize {
                    width: 2.0,
                    height: 1.0,
                },
                origin: LogicalPoint { x: 0.0, y: 0.0 },
            };
            let (ends, seen) = channel();
            let page = Arc::clone(&self.page);
            let on_end = Box::new(move |end| {
                ends.send((end, thread::current().id(), is_held(&page)))
                    .unwrap();
            });
            let begun = self.source.begin(Path::new("a.png"), &preview, on_end);
            (begun, seen)
        }
    }

    #[test]
    fn the_card_page_is_held_until_the_end_is_handled_away_from_the_callback() {
        let rig = Rig::new();
        assert!(!is_held(&rig.page));
        assert!(!rig.source.is_active());
        let (begun, ends) = rig.begin();
        assert_eq!(begun, Ok(()));
        assert!(rig.source.is_active());
        assert!(is_held(&rig.page));

        rig.inner.end(0, DragEnd::Dropped);
        let (end, handled_on, was_held) = ends.recv_timeout(LIMIT).unwrap();
        assert_eq!(end, DragEnd::Dropped);
        assert_ne!(handled_on, thread::current().id());
        assert!(was_held);
        let started = Instant::now();
        while is_held(&rig.page) {
            assert!(started.elapsed() < LIMIT, "the card page stays held");
            thread::yield_now();
        }
        assert!(!rig.source.is_active());
    }

    #[test]
    fn a_drag_that_does_not_begin_gives_the_card_page_back() {
        let rig = Rig::new();
        rig.inner.set_fail(Some(DragError::NotPressed));
        let page = Arc::clone(&rig.page);
        let held = Arc::new(Mutex::new(false));
        let seen = Arc::clone(&held);
        rig.inner
            .on_next_begin(move || *seen.lock().unwrap() = is_held(&page));
        let (begun, ends) = rig.begin();
        assert_eq!(begun, Err(DragError::NotPressed));
        assert!(*held.lock().unwrap());
        assert!(ends.recv_timeout(LIMIT).is_err());
        assert!(!is_held(&rig.page));
    }
}
