use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};

use glintshot_core::quick_card::QuickCardView;
use glintshot_core::shots::ShotId;
use glintshot_core::toasts::MAX_TOASTS;
use glintshot_core::ui_port::{ToastId, ToastSpec};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CardPageEvent {
    ShowCard(QuickCardView),
    HideCard(ShotId),
    ShowToast(ToastSpec),
    HideToast(ToastId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EmptyPage(u64);

#[derive(Debug, Default)]
pub struct CardPage {
    ready: bool,
    card: Option<QuickCardView>,
    toasts: VecDeque<ToastSpec>,
    activity: u64,
    used: bool,
    shown_card: Option<ShotId>,
    shown_toasts: Vec<ToastId>,
    holds: usize,
    renewing: bool,
}

impl CardPage {
    pub fn post(&mut self, event: CardPageEvent) -> Option<CardPageEvent> {
        self.activity += 1;
        if self.ready {
            self.track(&event);
            return Some(event);
        }
        match event {
            CardPageEvent::ShowCard(view) => self.card = Some(view),
            CardPageEvent::HideCard(shot) => {
                self.card.take_if(|view| view.shot_id == shot);
            }
            CardPageEvent::ShowToast(toast) => {
                if self.toasts.len() == MAX_TOASTS {
                    self.toasts.pop_front();
                }
                self.toasts.push_back(toast);
            }
            CardPageEvent::HideToast(id) => self.toasts.retain(|toast| toast.id != id),
        }
        None
    }

    pub fn open(&mut self) -> Vec<CardPageEvent> {
        self.ready = true;
        self.activity += 1;
        let card = self.card.take().map(CardPageEvent::ShowCard);
        let toasts = self.toasts.drain(..).map(CardPageEvent::ShowToast);
        let waiting: Vec<CardPageEvent> = card.into_iter().chain(toasts).collect();
        for event in &waiting {
            self.track(event);
        }
        waiting
    }

    pub fn restart(&mut self) {
        self.ready = false;
        self.used = false;
        self.shown_card = None;
        self.shown_toasts.clear();
    }

    pub fn expect_content(&mut self) -> bool {
        self.activity += 1;
        !self.renewing
    }

    pub fn laid_out(&mut self) {
        self.activity += 1;
    }

    pub fn emptied(&mut self) -> Option<EmptyPage> {
        self.activity += 1;
        self.is_renewable().then_some(EmptyPage(self.activity))
    }

    pub fn begin_renewal(&mut self, empty: EmptyPage) -> bool {
        if empty != EmptyPage(self.activity) || !self.is_renewable() {
            return false;
        }
        self.ready = false;
        self.renewing = true;
        true
    }

    pub fn end_renewal(&mut self) {
        self.renewing = false;
    }

    fn is_renewable(&self) -> bool {
        self.ready
            && self.used
            && self.holds == 0
            && self.shown_card.is_none()
            && self.shown_toasts.is_empty()
    }

    fn track(&mut self, event: &CardPageEvent) {
        match event {
            CardPageEvent::ShowCard(view) => {
                self.used = true;
                self.shown_card = Some(view.shot_id);
            }
            CardPageEvent::HideCard(shot) => {
                self.shown_card.take_if(|shown| shown == shot);
            }
            CardPageEvent::ShowToast(toast) => {
                self.used = true;
                self.shown_toasts.push(toast.id);
            }
            CardPageEvent::HideToast(id) => self.shown_toasts.retain(|shown| shown != id),
        }
    }
}

#[derive(Debug, Default)]
pub struct CardPageHold(Arc<Mutex<CardPage>>);

impl CardPageHold {
    pub fn new(page: &Arc<Mutex<CardPage>>) -> Self {
        let mut held = page.lock().unwrap_or_else(PoisonError::into_inner);
        held.holds += 1;
        held.activity += 1;
        Self(Arc::clone(page))
    }
}

impl Drop for CardPageHold {
    fn drop(&mut self) {
        let mut held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        held.holds = held.holds.saturating_sub(1);
        held.activity += 1;
    }
}

pub struct CardPageLease {
    hold: Option<CardPageHold>,
    ask_renewal: Box<dyn Fn() + Send>,
}

impl CardPageLease {
    pub fn new(hold: CardPageHold, ask_renewal: impl Fn() + Send + 'static) -> Self {
        Self {
            hold: Some(hold),
            ask_renewal: Box::new(ask_renewal),
        }
    }
}

impl Drop for CardPageLease {
    fn drop(&mut self) {
        drop(self.hold.take());
        (self.ask_renewal)();
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use glintshot_core::capture::controller::ToastKey;
    use glintshot_core::quick_card::CardStatus;

    use super::CardPageEvent::{HideCard, HideToast, ShowCard, ShowToast};
    use super::*;

    fn card(shot: u64) -> CardPageEvent {
        ShowCard(QuickCardView {
            shot_id: ShotId(shot),
            width: 2,
            height: 1,
            status: CardStatus::Copied,
        })
    }

    fn toast(id: u64) -> CardPageEvent {
        ShowToast(ToastSpec {
            id: ToastId(id),
            key: ToastKey::SettingsReset,
            params: BTreeMap::new(),
            action: None,
        })
    }

    fn opened_after(events: impl IntoIterator<Item = CardPageEvent>) -> Vec<CardPageEvent> {
        let mut page = CardPage::default();
        for event in events {
            assert_eq!(page.post(event), None);
        }
        page.open()
    }

    fn used_page(events: impl IntoIterator<Item = CardPageEvent>) -> CardPage {
        let mut page = CardPage::default();
        page.open();
        for event in events {
            assert!(page.post(event).is_some());
        }
        page
    }

    fn emptied_page() -> (CardPage, EmptyPage) {
        let mut page = used_page([card(1), HideCard(ShotId(1))]);
        let empty = page.emptied().unwrap();
        (page, empty)
    }

    #[test]
    fn events_wait_for_the_page_and_are_delivered_once() {
        let mut page = CardPage::default();
        assert_eq!(page.post(toast(1)), None);
        assert_eq!(page.open(), [toast(1)]);
        assert_eq!(page.open(), []);
        assert_eq!(page.post(toast(2)), Some(toast(2)));
        assert_eq!(page.open(), []);
    }

    #[test]
    fn what_was_hidden_or_replaced_while_waiting_is_not_delivered() {
        assert_eq!(
            opened_after([toast(1), toast(2), HideToast(ToastId(1))]),
            [toast(2)]
        );
        assert_eq!(opened_after([card(1), HideCard(ShotId(1))]), []);
        assert_eq!(opened_after([card(1), card(2)]), [card(2)]);
        assert_eq!(
            opened_after([card(1), card(2), HideCard(ShotId(1))]),
            [card(2)]
        );
    }

    #[test]
    fn at_most_the_newest_three_toasts_wait() {
        assert_eq!(
            opened_after((1..=5).map(toast)),
            [toast(3), toast(4), toast(5)]
        );
    }

    #[test]
    fn only_a_used_page_without_a_card_or_toast_can_be_renewed() {
        for events in [
            vec![],
            vec![card(1)],
            vec![card(1), card(2), HideCard(ShotId(1))],
            vec![toast(1), toast(2), HideToast(ToastId(1))],
            vec![card(1), toast(1), HideCard(ShotId(1))],
        ] {
            assert_eq!(used_page(events.clone()).emptied(), None, "{events:?}");
        }
        for events in [
            vec![card(1), HideCard(ShotId(1))],
            vec![toast(1), HideToast(ToastId(1))],
        ] {
            assert!(used_page(events.clone()).emptied().is_some(), "{events:?}");
        }
        let mut delivered_on_open = CardPage::default();
        delivered_on_open.post(card(1));
        delivered_on_open.open();
        assert_eq!(delivered_on_open.emptied(), None);
        delivered_on_open.post(HideCard(ShotId(1)));
        assert!(delivered_on_open.emptied().is_some());
    }

    #[test]
    fn anything_that_happens_after_the_page_emptied_keeps_it() {
        let uses: [fn(&mut CardPage); 4] = [
            |page| assert!(page.post(card(2)).is_some()),
            |page| assert!(page.expect_content()),
            CardPage::laid_out,
            |page| assert!(page.emptied().is_some()),
        ];
        for (index, activity) in uses.into_iter().enumerate() {
            let (mut page, empty) = emptied_page();
            activity(&mut page);
            assert!(!page.begin_renewal(empty), "use {index}");
            assert!(page.post(toast(9)).is_some(), "use {index}");
        }
        let (mut page, empty) = emptied_page();
        assert!(page.begin_renewal(empty));
        assert!(!page.begin_renewal(empty));
    }

    #[test]
    fn a_folder_action_keeps_the_page_until_it_has_ended() {
        let (page, before) = emptied_page();
        let page = Arc::new(Mutex::new(page));
        let hold = CardPageHold::new(&page);
        assert!(!page.lock().unwrap().begin_renewal(before));
        assert_eq!(page.lock().unwrap().emptied(), None);
        drop(hold);
        assert!(!page.lock().unwrap().begin_renewal(before));
        let after = page.lock().unwrap().emptied().unwrap();
        assert!(page.lock().unwrap().begin_renewal(after));
    }

    #[test]
    fn only_the_last_lease_gets_the_page_renewed() {
        let page = Arc::new(Mutex::new(emptied_page().0));
        let (asks, asked) = std::sync::mpsc::channel();
        let lease = || {
            let (held, asks) = (Arc::clone(&page), asks.clone());
            CardPageLease::new(CardPageHold::new(&page), move || {
                let emptied = held.try_lock().map(|mut page| page.emptied());
                asks.send(emptied.unwrap()).unwrap();
            })
        };
        let (lost, next) = (lease(), lease());
        drop(lost);
        assert_eq!(asked.try_iter().collect::<Vec<_>>(), [None]);
        drop(next);
        let [empty] = asked.try_iter().collect::<Vec<_>>().try_into().unwrap();
        assert!(page.lock().unwrap().begin_renewal(empty.unwrap()));
    }

    #[test]
    fn a_renewed_page_gets_what_arrived_meanwhile_once_and_only_when_it_is_ready() {
        let (mut page, empty) = emptied_page();
        assert!(page.begin_renewal(empty));
        assert_eq!(page.post(card(2)), None);
        assert!(!page.expect_content());
        page.restart();
        assert_eq!(page.post(toast(1)), None);
        assert_eq!(page.post(toast(2)), None);
        assert_eq!(page.post(HideToast(ToastId(1))), None);
        assert!(!page.expect_content());
        page.end_renewal();
        assert!(page.expect_content());
        assert_eq!(page.open(), [card(2), toast(2)]);
        assert_eq!(page.open(), []);
        assert_eq!(page.emptied(), None);
    }

    #[test]
    fn a_restarted_page_is_not_ready_and_keeps_the_waiting_events() {
        let mut page = used_page([card(1), toast(1)]);
        page.restart();
        assert_eq!(page.post(card(2)), None);
        assert_eq!(page.post(toast(2)), None);
        page.restart();
        assert_eq!(page.open(), [card(2), toast(2)]);
        page.restart();
        assert_eq!(page.post(toast(3)), None);
        assert_eq!(page.open(), [toast(3)]);
        page.post(HideToast(ToastId(3)));
        assert!(page.emptied().is_some());
    }
}
