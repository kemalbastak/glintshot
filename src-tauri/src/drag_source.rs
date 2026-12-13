use std::path::Path;
use std::sync::Arc;

use glintshot_core::drag_out::{DragEnd, DragError, DragPreview, DragSource};

use crate::card_page::CardPageLease;
use crate::scheduler::run_blocking;

pub type HoldCardPage = Box<dyn Fn() -> CardPageLease + Send + Sync>;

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
    use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
    use std::thread::{self, ThreadId};
    use std::time::{Duration, Instant};

    use glintshot_core::capture::controller::ToastKey;
    use glintshot_core::drag_out::mock::MockDragSource;
    use glintshot_core::geometry::{LogicalPoint, LogicalSize};
    use glintshot_core::quick_card::{CardStatus, QuickCardView};
    use glintshot_core::shots::ShotId;
    use glintshot_core::ui_port::{ToastId, ToastSpec};

    use super::*;
    use crate::card_page::{CardPage, CardPageEvent, CardPageHold};

    const LIMIT: Duration = Duration::from_secs(10);

    type Ends = Receiver<(DragEnd, ThreadId, bool)>;

    #[derive(Debug, PartialEq)]
    enum Asked {
        WhileLocked,
        Kept,
        Renewed,
    }

    struct Rig {
        inner: Arc<MockDragSource>,
        page: Arc<Mutex<CardPage>>,
        source: CardDragSource,
        asked: Receiver<Asked>,
    }

    fn toast(id: u64) -> CardPageEvent {
        CardPageEvent::ShowToast(ToastSpec {
            id: ToastId(id),
            key: ToastKey::SaveFailed,
            params: BTreeMap::new(),
            action: None,
        })
    }

    fn card(shot: u64) -> CardPageEvent {
        CardPageEvent::ShowCard(QuickCardView {
            shot_id: ShotId(shot),
            width: 2,
            height: 1,
            status: CardStatus::Copied,
        })
    }

    fn emptied_page() -> CardPage {
        let mut page = CardPage::default();
        page.open();
        page.post(toast(1));
        page.post(CardPageEvent::HideToast(ToastId(1)));
        page
    }

    fn ask(page: &Mutex<CardPage>) -> Asked {
        match page.try_lock().map(|mut page| page.emptied()) {
            Err(_) => Asked::WhileLocked,
            Ok(None) => Asked::Kept,
            Ok(Some(_)) => Asked::Renewed,
        }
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

    fn is_held(page: &Mutex<CardPage>) -> bool {
        page.lock().unwrap().emptied().is_none()
    }

    impl Rig {
        fn new() -> Self {
            let inner = Arc::new(MockDragSource::default());
            let page = Arc::new(Mutex::new(emptied_page()));
            let held = Arc::clone(&page);
            let (asks, asked) = channel();
            let hold = Box::new(move || {
                let (asks, page) = (asks.clone(), Arc::clone(&held));
                CardPageLease::new(CardPageHold::new(&held), move || {
                    asks.send(ask(&page)).unwrap_or_default();
                })
            });
            Self {
                source: CardDragSource::new(Arc::clone(&inner) as Arc<dyn DragSource>, hold),
                inner,
                page,
                asked,
            }
        }

        fn post(&self, events: impl IntoIterator<Item = CardPageEvent>) {
            for event in events {
                assert!(self.page.lock().unwrap().post(event).is_some());
            }
        }

        fn only_ask(self) -> Asked {
            let asked = self.asked.recv_timeout(LIMIT).unwrap();
            drop(self.source);
            drop(self.inner);
            let more = self.asked.recv_timeout(LIMIT);
            assert_eq!(more, Err(RecvTimeoutError::Disconnected));
            asked
        }

        fn begin(&self) -> (Result<(), DragError>, Ends) {
            let (ends, seen) = channel();
            let page = Arc::clone(&self.page);
            let on_end = Box::new(move |end| {
                ends.send((end, thread::current().id(), is_held(&page)))
                    .unwrap();
            });
            let begun = self.source.begin(Path::new("a.png"), &preview(), on_end);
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
    fn the_page_of_a_card_that_went_during_a_drag_is_renewed_once_after_it() {
        for end in [DragEnd::Dropped, DragEnd::Cancelled] {
            let rig = Rig::new();
            rig.post([card(1)]);
            let (begun, ends) = rig.begin();
            assert_eq!(begun, Ok(()));
            rig.post([CardPageEvent::HideCard(ShotId(1))]);
            assert_eq!(ask(&rig.page), Asked::Kept);
            assert!(rig.asked.try_recv().is_err());

            rig.inner.end(0, end);
            assert_eq!(ends.recv_timeout(LIMIT).unwrap().0, end);
            assert_eq!(rig.only_ask(), Asked::Renewed);
        }
    }

    #[test]
    fn a_page_that_shows_a_card_or_a_toast_after_a_drag_is_kept() {
        let gone = || CardPageEvent::HideCard(ShotId(1));
        for during in [vec![], vec![gone(), card(2)], vec![toast(2), gone()]] {
            let rig = Rig::new();
            rig.post([card(1)]);
            let (begun, ends) = rig.begin();
            assert_eq!(begun, Ok(()));
            rig.post(during);
            rig.inner.end(0, DragEnd::Dropped);
            assert!(ends.recv_timeout(LIMIT).is_ok());
            assert_eq!(rig.only_ask(), Asked::Kept);
        }
    }

    #[test]
    fn an_end_that_panics_still_gets_the_page_renewed() {
        let rig = Rig::new();
        let preview = preview();
        let on_end = Box::new(|_| panic!("end failed"));
        let begun = rig.source.begin(Path::new("a.png"), &preview, on_end);
        assert_eq!(begun, Ok(()));
        rig.inner.end(0, DragEnd::Dropped);
        assert_eq!(rig.only_ask(), Asked::Renewed);
    }

    #[test]
    fn a_card_that_goes_while_a_drag_fails_to_begin_gets_its_page_renewed() {
        let rig = Rig::new();
        rig.post([card(1)]);
        rig.inner.set_fail(Some(DragError::NotPressed));
        let page = Arc::clone(&rig.page);
        rig.inner.on_next_begin(move || {
            let gone = CardPageEvent::HideCard(ShotId(1));
            assert!(page.lock().unwrap().post(gone).is_some());
        });
        assert_eq!(rig.begin().0, Err(DragError::NotPressed));
        assert_eq!(rig.only_ask(), Asked::Renewed);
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
