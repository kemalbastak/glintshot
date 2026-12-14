use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use glintshot_core::clipboard::ChangeToken;
use glintshot_core::system::AppIdentity;

const FRESH_AFTER_CHANGE: Duration = Duration::from_millis(1_000);
const READ_AGAIN_AFTER: Duration = Duration::from_millis(5_000);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Activation {
    #[default]
    Read,
    Announced(Option<i32>),
}

impl Activation {
    fn after_read_of(self, pid: Option<i32>) -> Self {
        match self {
            Self::Announced(Some(announced)) if pid != Some(announced) => self,
            _ => Self::Read,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct SampleMoment {
    pub token: ChangeToken,
    pub now: Instant,
    pub is_tick: bool,
}

#[derive(Default)]
struct LastRead {
    app: Option<AppIdentity>,
    read_at: Option<Instant>,
    token: Option<ChangeToken>,
    changed_at: Option<Instant>,
}

impl LastRead {
    fn is_outdated(&self, moment: SampleMoment, activation: Activation) -> bool {
        let age = |at: Option<Instant>| {
            at.map_or(Duration::MAX, |at| moment.now.saturating_duration_since(at))
        };
        !moment.is_tick
            || self.app.is_none()
            || activation != Activation::Read
            || self.token != Some(moment.token)
            || age(self.changed_at) <= FRESH_AFTER_CHANGE
            || age(self.read_at) >= READ_AGAIN_AFTER
    }
}

#[derive(Default)]
pub(super) struct FrontApp {
    last: Mutex<LastRead>,
    activation: Mutex<Activation>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl FrontApp {
    pub fn announce(&self, pid: Option<i32>) {
        *lock(&self.activation) = Activation::Announced(pid);
    }

    #[cfg(all(test, target_os = "macos"))]
    pub fn activation(&self) -> Activation {
        *lock(&self.activation)
    }

    pub fn at(
        &self,
        moment: SampleMoment,
        read: impl FnOnce(Option<AppIdentity>) -> Option<AppIdentity>,
    ) -> Option<AppIdentity> {
        let mut last = lock(&self.last);
        if last.is_outdated(moment, *lock(&self.activation)) {
            last.app = read(last.app.take());
            last.read_at = Some(moment.now);
            let pid = last.app.as_ref().map(|app| app.pid);
            let mut activation = lock(&self.activation);
            *activation = activation.after_read_of(pid);
        }
        if last.token != Some(moment.token) {
            last.token = Some(moment.token);
            last.changed_at = Some(moment.now);
        }
        last.app.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEEN: ChangeToken = ChangeToken(7);

    fn app(pid: i32) -> AppIdentity {
        AppIdentity {
            pid,
            name: format!("app {pid}"),
            app_id: None,
        }
    }

    #[test]
    fn the_app_is_read_again_unless_a_tick_finds_nothing_new() {
        let idle = (4_999, 1_001, SEEN, true, Activation::Read);
        let cases = [
            ("nothing new", idle, false),
            (
                "read 5 s ago",
                (5_000, idle.1, idle.2, idle.3, idle.4),
                true,
            ),
            (
                "copy 1 s ago",
                (idle.0, 1_000, idle.2, idle.3, idle.4),
                true,
            ),
            (
                "new copy",
                (idle.0, idle.1, ChangeToken(8), idle.3, idle.4),
                true,
            ),
            ("not a tick", (idle.0, idle.1, idle.2, false, idle.4), true),
            (
                "another app announced",
                (
                    idle.0,
                    idle.1,
                    idle.2,
                    idle.3,
                    Activation::Announced(Some(2)),
                ),
                true,
            ),
            (
                "unnamed app announced",
                (idle.0, idle.1, idle.2, idle.3, Activation::Announced(None)),
                true,
            ),
        ];
        let start = Instant::now();
        let now = start + Duration::from_secs(60);
        let ago = |ms| Some(now - Duration::from_millis(ms));
        for (name, (read_ms, changed_ms, token, is_tick, activation), expected) in cases {
            let mut last = LastRead {
                app: Some(app(1)),
                read_at: ago(read_ms),
                token: Some(SEEN),
                changed_at: ago(changed_ms),
            };
            let moment = SampleMoment {
                token,
                now,
                is_tick,
            };
            assert_eq!(last.is_outdated(moment, activation), expected, "{name}");
            last.app = None;
            assert!(last.is_outdated(moment, activation), "{name}, no app");
        }
    }

    #[test]
    fn a_tick_reuses_the_app_until_the_announced_one_is_in_front() {
        let front = FrontApp::default();
        let start = Instant::now();
        let ask = |ms: u64, token: i64, in_front: i32| {
            let mut was_read = false;
            let moment = SampleMoment {
                token: ChangeToken(token),
                now: start + Duration::from_millis(ms),
                is_tick: true,
            };
            let found = front.at(moment, |_| {
                was_read = true;
                (in_front > 0).then(|| app(in_front))
            });
            (found.map(|app| app.pid), was_read)
        };

        assert_eq!(ask(0, 1, 1), (Some(1), true));
        assert_eq!(ask(1_000, 1, 1), (Some(1), true));
        assert_eq!(ask(1_250, 1, 2), (Some(1), false));

        front.announce(Some(2));
        assert_eq!(ask(1_500, 1, 1), (Some(1), true));
        assert_eq!(ask(1_750, 1, 0), (None, true));
        assert_eq!(ask(2_000, 1, 2), (Some(2), true));
        assert_eq!(ask(2_250, 1, 3), (Some(2), false));

        front.announce(None);
        assert_eq!(ask(2_500, 1, 2), (Some(2), true));
        assert_eq!(ask(2_750, 1, 3), (Some(2), false));

        assert_eq!(ask(3_000, 2, 3), (Some(3), true));
        assert_eq!(ask(4_000, 2, 4), (Some(4), true));
        assert_eq!(ask(4_250, 2, 5), (Some(4), false));
        assert_eq!(ask(8_999, 2, 5), (Some(4), false));
        assert_eq!(ask(9_000, 2, 5), (Some(5), true));
    }
}
