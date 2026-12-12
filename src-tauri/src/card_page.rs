use std::collections::VecDeque;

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

#[derive(Debug, Default)]
pub struct CardPage {
    ready: bool,
    card: Option<QuickCardView>,
    toasts: VecDeque<ToastSpec>,
}

impl CardPage {
    pub fn post(&mut self, event: CardPageEvent) -> Option<CardPageEvent> {
        if self.ready {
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
        let card = self.card.take().map(CardPageEvent::ShowCard);
        let toasts = self.toasts.drain(..).map(CardPageEvent::ShowToast);
        card.into_iter().chain(toasts).collect()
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
}
