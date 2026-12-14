use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

pub const RENEWAL_DELAY: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RenewalTicket(u64);

#[derive(Debug, Default)]
pub struct WindowRenewal {
    uses: AtomicU64,
    renewed_after: AtomicU64,
    windows: Mutex<()>,
}

impl WindowRenewal {
    pub fn hold_windows(&self) -> MutexGuard<'_, ()> {
        self.windows.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn begin_use(&self) -> MutexGuard<'_, ()> {
        self.uses.fetch_add(1, Ordering::SeqCst);
        self.hold_windows()
    }

    pub fn ticket(&self) -> Option<RenewalTicket> {
        let uses = self.uses.load(Ordering::SeqCst);
        (uses != self.renewed_after.load(Ordering::SeqCst)).then_some(RenewalTicket(uses))
    }

    pub fn redeem(&self, ticket: RenewalTicket, renew: impl FnOnce()) -> bool {
        let _held = self.hold_windows();
        if self.ticket() != Some(ticket) {
            return false;
        }
        renew();
        self.renewed_after.store(ticket.0, Ordering::SeqCst);
        true
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::mpsc::channel;
    use std::time::Instant;

    use super::*;

    fn used(renewal: &WindowRenewal) -> RenewalTicket {
        drop(renewal.begin_use());
        renewal.ticket().unwrap()
    }

    #[test]
    fn windows_are_renewed_once_after_a_use() {
        let renewal = WindowRenewal::default();
        assert_eq!(renewal.ticket(), None);
        let ticket = used(&renewal);
        assert_eq!(renewal.ticket(), Some(ticket));
        let mut renewed = 0;
        assert!(renewal.redeem(ticket, || renewed += 1));
        assert!(!renewal.redeem(ticket, || renewed += 1));
        assert_eq!(renewed, 1);
        assert_eq!(renewal.ticket(), None);
    }

    #[test]
    fn a_use_during_the_delay_keeps_the_windows() {
        let renewal = WindowRenewal::default();
        let first = used(&renewal);
        let second = used(&renewal);
        let mut renewed = Vec::new();
        assert!(!renewal.redeem(first, || renewed.push("first")));
        assert!(renewal.redeem(second, || renewed.push("second")));
        assert_eq!(renewed, ["second"]);
    }

    #[test]
    fn a_use_waits_for_a_running_renewal_and_is_renewed_later() {
        let renewal = Arc::new(WindowRenewal::default());
        let ticket = used(&renewal);
        let order = Arc::new(Mutex::new(Vec::new()));
        let (running, started) = channel();
        let worker = {
            let (renewal, order) = (Arc::clone(&renewal), Arc::clone(&order));
            std::thread::spawn(move || {
                renewal.redeem(ticket, || {
                    running.send(()).unwrap();
                    std::thread::sleep(Duration::from_millis(50));
                    order.lock().unwrap().push("renewed");
                })
            })
        };
        started.recv().unwrap();
        let turn = renewal.begin_use();
        order.lock().unwrap().push("presented");
        drop(turn);
        assert!(worker.join().unwrap());
        assert_eq!(*order.lock().unwrap(), ["renewed", "presented"]);
        let next = renewal.ticket().unwrap();
        assert_ne!(next, ticket);
        assert!(renewal.redeem(next, || ()));
    }

    #[test]
    fn a_renewal_waits_until_the_windows_are_free() {
        let renewal = Arc::new(WindowRenewal::default());
        let ticket = used(&renewal);
        let held = renewal.hold_windows();
        let (done, renewed) = channel();
        let worker = {
            let renewal = Arc::clone(&renewal);
            std::thread::spawn(move || renewal.redeem(ticket, || done.send(()).unwrap()))
        };
        assert!(renewed.recv_timeout(Duration::from_millis(50)).is_err());
        drop(held);
        renewed.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(worker.join().unwrap());
    }

    #[test]
    fn a_use_that_starts_while_a_renewal_waits_keeps_the_windows() {
        let renewal = Arc::new(WindowRenewal::default());
        let ticket = used(&renewal);
        let held = renewal.hold_windows();
        let waiting = {
            let renewal = Arc::clone(&renewal);
            std::thread::spawn(move || renewal.redeem(ticket, || ()))
        };
        std::thread::sleep(Duration::from_millis(50));
        let next_use = {
            let renewal = Arc::clone(&renewal);
            std::thread::spawn(move || drop(renewal.begin_use()))
        };
        let deadline = Instant::now() + Duration::from_secs(2);
        while renewal.ticket() == Some(ticket) && Instant::now() < deadline {
            std::thread::yield_now();
        }
        assert_ne!(renewal.ticket(), Some(ticket));
        drop(held);
        assert!(!waiting.join().unwrap());
        next_use.join().unwrap();
    }
}
