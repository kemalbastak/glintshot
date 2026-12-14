use crate::clipboard::{ChangeToken, ClipSample};
use crate::system::AppIdentity;

use super::filter::Sources;

pub const QUIET_MS: u64 = 50;
pub const CAP_MS: u64 = 250;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettleStep {
    Idle,
    Wait { ms: u64 },
    Settled(ChangeToken),
}

#[derive(Debug, Clone, Copy)]
struct Pending {
    token: ChangeToken,
    first_ms: u64,
    last_ms: u64,
}

#[derive(Debug, Clone)]
pub struct Settle {
    settled: ChangeToken,
    pending: Option<Pending>,
}

impl Settle {
    pub fn new(baseline: ChangeToken) -> Self {
        Self {
            settled: baseline,
            pending: None,
        }
    }

    pub fn observe(&mut self, token: ChangeToken, now_ms: u64) -> SettleStep {
        let pending = match &mut self.pending {
            Some(pending) => pending,
            None if token == self.settled => return SettleStep::Idle,
            None => {
                self.pending = Some(Pending {
                    token,
                    first_ms: now_ms,
                    last_ms: now_ms,
                });
                return SettleStep::Wait { ms: QUIET_MS };
            }
        };
        if token != pending.token {
            pending.token = token;
            pending.last_ms = now_ms;
        }
        let due_ms = pending
            .last_ms
            .saturating_add(QUIET_MS)
            .min(pending.first_ms.saturating_add(CAP_MS));
        if now_ms < due_ms {
            return SettleStep::Wait {
                ms: due_ms - now_ms,
            };
        }
        self.settled = pending.token;
        self.pending = None;
        SettleStep::Settled(self.settled)
    }
}

#[derive(Debug, Clone)]
struct Tick {
    token: ChangeToken,
    apps: Vec<AppIdentity>,
    at_ms: u64,
}

#[derive(Debug, Clone)]
struct Change {
    token: ChangeToken,
    before: Vec<AppIdentity>,
    detected: Vec<AppIdentity>,
    complete: bool,
}

#[derive(Debug, Clone)]
pub struct SourceTrail {
    max_gap_ms: Option<u64>,
    baseline: Option<ChangeToken>,
    last: Option<Tick>,
    change: Option<Change>,
}

impl SourceTrail {
    pub fn new(max_gap_ms: Option<u64>) -> Self {
        Self {
            max_gap_ms,
            baseline: None,
            last: None,
            change: None,
        }
    }

    pub fn observe(&mut self, sample: &ClipSample, now_ms: u64) -> bool {
        let tick = Tick {
            token: sample.token,
            apps: sample.apps.clone(),
            at_ms: now_ms,
        };
        let Some(last) = self.last.replace(tick) else {
            self.baseline = Some(sample.token);
            return false;
        };
        if last.token == sample.token {
            return false;
        }
        let (before, complete) = match self.max_gap_ms {
            Some(max_gap_ms) => (last.apps, now_ms.saturating_sub(last.at_ms) <= max_gap_ms),
            None => (Vec::new(), true),
        };
        self.change = Some(Change {
            token: sample.token,
            before,
            detected: sample.apps.clone(),
            complete,
        });
        true
    }

    pub fn settled(&self, sample: &ClipSample) -> Option<Sources> {
        let change = self
            .change
            .as_ref()
            .filter(|change| change.token == sample.token)?;
        let is_source_seen = !change.detected.is_empty() && !sample.apps.is_empty();
        let apps = [&change.before, &change.detected, &sample.apps]
            .into_iter()
            .flatten()
            .cloned()
            .collect();
        Some(Sources {
            apps,
            complete: change.complete && is_source_seen,
        })
    }

    pub fn baseline(&self) -> Option<ChangeToken> {
        self.baseline
    }

    pub fn token(&self) -> Option<ChangeToken> {
        self.last.as_ref().map(|tick| tick.token)
    }

    pub fn source(&self) -> Option<&AppIdentity> {
        self.change
            .as_ref()
            .and_then(|change| change.detected.first())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: ChangeToken = ChangeToken(10);

    fn token(step: i64) -> ChangeToken {
        ChangeToken(BASE.0 + step)
    }

    fn app(id: &str) -> AppIdentity {
        AppIdentity {
            pid: 1,
            name: id.to_owned(),
            app_id: Some(id.to_owned()),
        }
    }

    fn sample(step: i64, apps: &[&str]) -> ClipSample {
        ClipSample {
            token: token(step),
            apps: apps.iter().map(|id| app(id)).collect(),
        }
    }

    fn ids(sources: &Sources) -> Vec<&str> {
        sources
            .apps
            .iter()
            .filter_map(|app| app.app_id.as_deref())
            .collect()
    }

    #[test]
    fn settle_order() {
        let mut settle = Settle::new(BASE);
        let steps = [
            (0, 100, SettleStep::Idle),
            (1, 100, SettleStep::Wait { ms: 50 }),
            (1, 120, SettleStep::Wait { ms: 30 }),
            (1, 149, SettleStep::Wait { ms: 1 }),
            (1, 150, SettleStep::Settled(token(1))),
            (1, 151, SettleStep::Idle),
            (2, 400, SettleStep::Wait { ms: 50 }),
            (2, 460, SettleStep::Settled(token(2))),
        ];
        for (step, now, expected) in steps {
            assert_eq!(settle.observe(token(step), now), expected, "at {now}");
        }
    }

    #[test]
    fn settle_last_wins() {
        let mut settle = Settle::new(BASE);
        for (step, now) in [(1, 0), (2, 10), (3, 20), (4, 30)] {
            assert_eq!(
                settle.observe(token(step), now),
                SettleStep::Wait { ms: 50 },
                "at {now}"
            );
        }
        assert_eq!(settle.observe(token(5), 40), SettleStep::Wait { ms: 50 });
        assert_eq!(settle.observe(token(5), 89), SettleStep::Wait { ms: 1 });
        assert_eq!(settle.observe(token(5), 90), SettleStep::Settled(token(5)));
        assert_eq!(settle.observe(token(5), 91), SettleStep::Idle);
    }

    #[test]
    fn settle_cap() {
        let mut settle = Settle::new(BASE);
        for step in 1..=13 {
            let now = (step as u64 - 1) * 20;
            let wait = match now {
                220 => 30,
                240 => 10,
                _ => 50,
            };
            assert_eq!(
                settle.observe(token(step), now),
                SettleStep::Wait { ms: wait },
                "at {now}"
            );
        }
        assert_eq!(
            settle.observe(token(13), 250),
            SettleStep::Settled(token(13))
        );

        let mut slow = Settle::new(BASE);
        assert_eq!(slow.observe(token(1), 0), SettleStep::Wait { ms: 50 });
        assert_eq!(slow.observe(token(2), 49), SettleStep::Wait { ms: 50 });
        assert_eq!(slow.observe(token(3), 98), SettleStep::Wait { ms: 50 });
        assert_eq!(slow.observe(token(4), 147), SettleStep::Wait { ms: 50 });
        assert_eq!(slow.observe(token(5), 196), SettleStep::Wait { ms: 50 });
        assert_eq!(slow.observe(token(6), 245), SettleStep::Wait { ms: 5 });
        assert_eq!(slow.observe(token(6), 249), SettleStep::Wait { ms: 1 });
        assert_eq!(slow.observe(token(6), 250), SettleStep::Settled(token(6)));
    }

    #[test]
    fn two_observes_at_the_same_ms() {
        let mut settle = Settle::new(BASE);
        assert_eq!(settle.observe(token(1), 7), SettleStep::Wait { ms: 50 });
        assert_eq!(settle.observe(token(2), 7), SettleStep::Wait { ms: 50 });
        assert_eq!(settle.observe(token(2), 7), SettleStep::Wait { ms: 50 });
        assert_eq!(settle.observe(token(2), 3), SettleStep::Wait { ms: 54 });
        assert_eq!(settle.observe(token(2), 57), SettleStep::Settled(token(2)));
    }

    #[test]
    fn trail_three_positions() {
        let mut trail = SourceTrail::new(Some(1_000));
        assert!(!trail.observe(&sample(0, &["first"]), 0));
        assert_eq!(trail.baseline(), Some(BASE));
        assert!(!trail.observe(&sample(0, &["before"]), 250));
        assert_eq!(trail.settled(&sample(0, &["x"])), None);
        assert!(trail.observe(&sample(1, &["detecting"]), 500));
        assert!(!trail.observe(&sample(1, &["later"]), 750));
        assert_eq!(trail.token(), Some(token(1)));

        let sources = trail.settled(&sample(1, &["after"])).unwrap();
        assert_eq!(ids(&sources), ["before", "detecting", "after"]);
        assert!(sources.complete);
        assert_eq!(
            trail.source().and_then(|app| app.app_id.as_deref()),
            Some("detecting")
        );
        assert_eq!(trail.baseline(), Some(BASE));
    }

    #[test]
    fn trail_changed_again() {
        let mut trail = SourceTrail::new(Some(1_000));
        trail.observe(&sample(0, &["a"]), 0);
        trail.observe(&sample(1, &["b"]), 250);
        let again = sample(2, &["c"]);
        assert_eq!(trail.settled(&again), None);
        assert!(trail.observe(&again, 300));
        let sources = trail.settled(&sample(2, &["d"])).unwrap();
        assert_eq!(ids(&sources), ["b", "c", "d"]);
    }

    #[test]
    fn trail_incomplete() {
        for (max_gap, gap, complete) in [
            (Some(1_000), 1_000, true),
            (Some(1_000), 1_001, false),
            (None, 60_000, true),
        ] {
            let mut trail = SourceTrail::new(max_gap);
            trail.observe(&sample(0, &["a"]), 5);
            trail.observe(&sample(1, &["b"]), 5 + gap);
            let sources = trail.settled(&sample(1, &["c"])).unwrap();
            assert_eq!(sources.complete, complete, "{max_gap:?} {gap}");
        }
    }

    #[test]
    fn trail_without_an_app_at_the_copy_is_incomplete() {
        for (before, detecting, after, complete) in [
            (&["a"][..], &[][..], &["c"][..], false),
            (&["a"], &["b"], &[], false),
            (&[], &["b"], &["c"], true),
        ] {
            let mut trail = SourceTrail::new(Some(1_000));
            trail.observe(&sample(0, before), 0);
            trail.observe(&sample(1, detecting), 250);
            let sources = trail.settled(&sample(1, after)).unwrap();
            assert_eq!(
                sources.complete, complete,
                "{before:?} {detecting:?} {after:?}"
            );
        }
    }

    #[test]
    fn trail_without_ticks_leaves_the_earlier_event_out() {
        let mut trail = SourceTrail::new(None);
        trail.observe(&sample(0, &["stale"]), 0);
        trail.observe(&sample(1, &["front", "owner"]), 90_000);
        let sources = trail.settled(&sample(1, &["after"])).unwrap();
        assert_eq!(ids(&sources), ["front", "owner", "after"]);
    }
}
