use super::Now;

const START_DELAY_MS: u64 = 60 * 1_000;
const HOUR_MS: u64 = 60 * 60 * 1_000;
const DAILY_MS: u64 = 24 * HOUR_MS;
const FIRST_RETRY_MS: u64 = HOUR_MS;
const SECOND_RETRY_MS: u64 = 6 * HOUR_MS;
const AUTOMATIC_GAP_MS: u64 = HOUR_MS;

pub(super) struct Schedule {
    started_ms: Option<u64>,
    last_automatic_ms: Option<u64>,
    last_end_unix_ms: Option<u64>,
    failures: u32,
}

impl Schedule {
    pub(super) fn new(last_check: Option<u64>) -> Self {
        Self {
            started_ms: None,
            last_automatic_ms: None,
            last_end_unix_ms: last_check,
            failures: 0,
        }
    }

    pub(super) fn has_started(&self) -> bool {
        self.started_ms.is_some()
    }

    pub(super) fn start(&mut self, now: Now) {
        self.started_ms = Some(now.monotonic_ms);
    }

    pub(super) fn automatic_check_started(&mut self, now: Now) {
        self.last_automatic_ms = Some(now.monotonic_ms);
    }

    pub(super) fn check_ended(&mut self, now: Now) {
        self.last_end_unix_ms = Some(now.unix_ms);
    }

    pub(super) fn failed(&mut self, now: Now) {
        self.last_end_unix_ms = Some(now.unix_ms);
        self.failures = self.failures.saturating_add(1);
    }

    pub(super) fn end_failure_row(&mut self) {
        self.failures = 0;
    }

    fn pause_ms(&self) -> u64 {
        match self.failures {
            1 => FIRST_RETRY_MS,
            2 => SECOND_RETRY_MS,
            _ => DAILY_MS,
        }
    }

    fn wait_by_wall_clock_ms(&self, now: Now) -> u64 {
        self.last_end_unix_ms
            .and_then(|end| now.unix_ms.checked_sub(end))
            .map_or(0, |elapsed| self.pause_ms().saturating_sub(elapsed))
    }

    pub(super) fn next_due_ms(&self, now: Now) -> u64 {
        let by_wall_clock = now
            .monotonic_ms
            .saturating_add(self.wait_by_wall_clock_ms(now));
        let after_start = self
            .started_ms
            .map_or(0, |started| started.saturating_add(START_DELAY_MS));
        let after_automatic = self
            .last_automatic_ms
            .map_or(0, |last| last.saturating_add(AUTOMATIC_GAP_MS));
        by_wall_clock.max(after_start).max(after_automatic)
    }

    pub(super) fn is_due(&self, now: Now) -> bool {
        self.next_due_ms(now) <= now.monotonic_ms
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::{Clock, EPOCH, MockClock};

    const SECOND: u64 = 1_000;
    const MINUTE: u64 = 60 * SECOND;
    const HOUR: u64 = 60 * MINUTE;
    const DAY: u64 = 24 * HOUR;
    const WALL: u64 = 1_800_000_000_000;

    fn clock_at(monotonic_ms: u64, unix_ms: u64) -> MockClock {
        MockClock::new(monotonic_ms, unix_ms, EPOCH)
    }

    fn read(clock: &MockClock) -> Now {
        Now {
            monotonic_ms: clock.monotonic_ms(),
            unix_ms: clock.unix_ms(),
        }
    }

    fn started(clock: &MockClock, last_check: Option<u64>) -> Schedule {
        let mut schedule = Schedule::new(last_check);
        schedule.start(read(clock));
        schedule
    }

    fn assert_due_after(schedule: &Schedule, clock: &MockClock, wait_ms: u64, name: &str) {
        clock.advance(wait_ms - 1);
        assert!(
            !schedule.is_due(read(clock)),
            "{name}: due before {wait_ms}"
        );
        assert_eq!(
            schedule.next_due_ms(read(clock)),
            clock.monotonic_ms() + 1,
            "{name}"
        );
        clock.advance(1);
        assert!(schedule.is_due(read(clock)), "{name}: not due at {wait_ms}");
    }

    #[test]
    fn the_first_check_is_due_60_s_after_the_start_at_the_earliest() {
        for (name, last_check) in [
            ("never checked", None),
            ("checked long ago", Some(WALL - 30 * DAY)),
            ("last check in the future", Some(WALL + 30 * DAY)),
        ] {
            let clock = clock_at(5 * MINUTE, WALL);
            let schedule = started(&clock, last_check);
            assert_due_after(&schedule, &clock, 60 * SECOND, name);
        }
    }

    #[test]
    fn a_restart_keeps_the_24_h_of_the_stored_check() {
        let clock = clock_at(0, WALL);
        let schedule = started(&clock, Some(WALL - HOUR));
        assert_due_after(&schedule, &clock, 23 * HOUR, "restart");
    }

    #[test]
    fn a_finished_check_is_followed_by_the_next_one_24_h_later() {
        let clock = clock_at(0, WALL);
        let mut schedule = started(&clock, None);
        clock.advance(MINUTE);
        schedule.automatic_check_started(read(&clock));
        clock.advance(10 * SECOND);
        schedule.check_ended(read(&clock));
        assert_due_after(&schedule, &clock, DAY, "daily");
    }

    #[test]
    fn failures_in_a_row_wait_1_h_6_h_and_then_24_h() {
        let clock = clock_at(0, WALL);
        let mut schedule = started(&clock, None);
        for (name, wait) in [
            ("first", HOUR),
            ("second", 6 * HOUR),
            ("third", DAY),
            ("fourth", DAY),
        ] {
            schedule.failed(read(&clock));
            assert_due_after(&schedule, &clock, wait, name);
        }
        schedule.end_failure_row();
        schedule.failed(read(&clock));
        assert_due_after(&schedule, &clock, HOUR, "first of a new row");
    }

    #[test]
    fn a_wall_clock_that_jumps_makes_the_check_due() {
        for (name, unix_ms) in [
            ("forward by days", WALL + 9 * DAY),
            ("back behind the last check", WALL - 9 * DAY),
        ] {
            let clock = clock_at(0, WALL);
            let mut schedule = started(&clock, None);
            schedule.check_ended(read(&clock));
            let jumped = clock_at(2 * HOUR, unix_ms);
            assert!(schedule.is_due(read(&jumped)), "{name}");

            schedule.check_ended(read(&jumped));
            assert_due_after(&schedule, &jumped, DAY, name);
        }
    }

    #[test]
    fn no_jump_brings_a_second_automatic_check_within_60_minutes() {
        for unix_ms in [WALL + 9 * DAY, WALL - 9 * DAY] {
            let clock = clock_at(HOUR, WALL);
            let mut schedule = started(&clock, None);
            schedule.automatic_check_started(read(&clock));
            schedule.check_ended(read(&clock));
            let jumped = clock_at(HOUR + 10 * MINUTE, unix_ms);
            assert_due_after(&schedule, &jumped, 50 * MINUTE, "jump");
        }
    }
}
