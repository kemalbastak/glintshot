use std::collections::BTreeSet;

use super::schedule::Schedule;
use super::version::is_higher;
use super::{
    AfterInstall, CheckFailure, CheckResult, DownloadResult, InstallEnd, Now, Offer, Origin,
    Placement, ReadyActivity, ReadyProblem, RequestRefused, UpdaterEffect, UpdaterEvent,
    UpdaterState,
};
use crate::settings::Updates;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Waiting {
    Check,
    Download(Offer),
}

struct Turn {
    now: Now,
    busy: bool,
    effects: Vec<UpdaterEffect>,
    launch: Option<UpdaterEffect>,
}

pub struct UpdaterMachine {
    state: UpdaterState,
    published: UpdaterState,
    switches: Updates,
    schedule: Schedule,
    generation: u64,
    armed_for_ms: Option<u64>,
    last_transfer: u64,
    transfer: Option<u64>,
    waiting: Option<Waiting>,
    offered_before_check: Option<UpdaterState>,
    bad_signatures: BTreeSet<String>,
    failed_installs: BTreeSet<String>,
}

fn percent_of(received: u64, total: Option<u64>) -> Option<u8> {
    let total = total.filter(|total| *total > 0)?;
    u8::try_from((received.saturating_mul(100) / total).min(100)).ok()
}

fn ready(version: String, problem: Option<ReadyProblem>) -> UpdaterState {
    UpdaterState::Ready {
        version,
        activity: None,
        problem,
    }
}

impl UpdaterMachine {
    pub fn new(configured: bool, last_check: Option<u64>, settings: Updates) -> Self {
        let state = if configured {
            UpdaterState::Idle
        } else {
            UpdaterState::Unconfigured
        };
        Self {
            published: state.clone(),
            state,
            switches: settings,
            schedule: Schedule::new(last_check),
            generation: 0,
            armed_for_ms: None,
            last_transfer: 0,
            transfer: None,
            waiting: None,
            offered_before_check: None,
            bad_signatures: BTreeSet::new(),
            failed_installs: BTreeSet::new(),
        }
    }

    pub fn handle(
        &mut self,
        now: Now,
        busy: bool,
        ev: UpdaterEvent,
    ) -> Result<Vec<UpdaterEffect>, RequestRefused> {
        if ev == UpdaterEvent::Started || !self.schedule.has_started() {
            self.schedule.start(now);
        }
        let mut turn = Turn {
            now,
            busy,
            effects: Vec::new(),
            launch: None,
        };
        match ev {
            UpdaterEvent::Started => {}
            UpdaterEvent::TimerFired { generation } => {
                if generation == self.generation && self.armed_for_ms.take().is_some() {
                    self.check_if_due(&mut turn);
                }
            }
            UpdaterEvent::Woke => self.check_if_due(&mut turn),
            UpdaterEvent::CaptureIdle => self.resume_waiting(&mut turn),
            UpdaterEvent::SettingsChanged {
                auto_check,
                auto_download,
            } => self.change_switches(
                Updates {
                    auto_check,
                    auto_download,
                },
                &mut turn,
            ),
            UpdaterEvent::CheckRequested => self.request_check(&mut turn)?,
            UpdaterEvent::DownloadRequested => self.request_download(&mut turn)?,
            UpdaterEvent::InstallRequested => self.request_install(&mut turn)?,
            UpdaterEvent::QuitConfirmed { capture_cancelled } => {
                self.quit(capture_cancelled, &mut turn);
            }
            UpdaterEvent::Checked { transfer, result } => {
                if self.transfer == Some(transfer) {
                    self.finish_check(result, &mut turn);
                }
            }
            UpdaterEvent::Progress {
                transfer,
                received,
                total,
            } => {
                if self.transfer == Some(transfer) {
                    self.store_progress(percent_of(received, total));
                }
            }
            UpdaterEvent::Downloaded { transfer, result } => {
                if self.transfer == Some(transfer) {
                    self.finish_download(result, &mut turn);
                }
            }
            UpdaterEvent::InstallEnded(end) => self.finish_install(end, &mut turn),
        }
        Ok(self.conclude(turn))
    }

    fn conclude(&mut self, turn: Turn) -> Vec<UpdaterEffect> {
        let mut effects = turn.effects;
        effects.extend(self.derive_timer(turn.now));
        if !turn.busy && self.published != self.state {
            self.published = self.state.clone();
            effects.push(UpdaterEffect::Publish(self.state.clone()));
        }
        effects.extend(turn.launch);
        effects
    }

    fn derive_timer(&mut self, now: Now) -> Option<UpdaterEffect> {
        let wanted = self.switches.auto_check
            && self.rests_between_checks()
            && self.waiting != Some(Waiting::Check);
        if !wanted {
            if self.armed_for_ms.take().is_some() {
                self.generation += 1;
            }
            return None;
        }
        let due_ms = self.schedule.next_due_ms(now);
        let armed_ms = self.armed_for_ms.map(|at| at.max(now.monotonic_ms));
        if armed_ms == Some(due_ms) {
            return None;
        }
        self.generation += 1;
        self.armed_for_ms = Some(due_ms);
        Some(UpdaterEffect::ArmTimer {
            generation: self.generation,
            after_ms: due_ms - now.monotonic_ms,
        })
    }

    fn rests_between_checks(&self) -> bool {
        match self.state {
            UpdaterState::Idle
            | UpdaterState::CheckFailed { .. }
            | UpdaterState::SignatureInvalid { .. }
            | UpdaterState::InstallFailed { .. }
            | UpdaterState::Available { .. }
            | UpdaterState::ManualOnly { .. } => true,
            UpdaterState::Unconfigured
            | UpdaterState::Checking { .. }
            | UpdaterState::Downloading { .. }
            | UpdaterState::Ready { .. }
            | UpdaterState::Installing { .. } => false,
        }
    }

    fn check_if_due(&mut self, turn: &mut Turn) {
        if !self.switches.auto_check
            || !self.rests_between_checks()
            || !self.schedule.is_due(turn.now)
        {
            return;
        }
        if turn.busy {
            self.waiting = Some(Waiting::Check);
        } else {
            self.start_check(Origin::Automatic, turn);
        }
    }

    fn resume_waiting(&mut self, turn: &mut Turn) {
        if turn.busy {
            return;
        }
        match self.waiting.take() {
            Some(Waiting::Check) => self.start_check(Origin::Automatic, turn),
            Some(Waiting::Download(offer)) => self.start_download(offer, Origin::Automatic, turn),
            None => {}
        }
    }

    fn next_transfer(&mut self) -> u64 {
        self.waiting = None;
        self.last_transfer += 1;
        self.transfer = Some(self.last_transfer);
        self.last_transfer
    }

    fn abort_transfer(&mut self, turn: &mut Turn) {
        if let Some(transfer) = self.transfer.take() {
            turn.effects.push(UpdaterEffect::AbortTransfer { transfer });
        }
    }

    fn start_check(&mut self, origin: Origin, turn: &mut Turn) {
        match &mut self.state {
            UpdaterState::Ready {
                activity, problem, ..
            } => {
                *activity = Some(ReadyActivity::Checking);
                *problem = None;
            }
            UpdaterState::Available { .. } | UpdaterState::ManualOnly { .. } => {
                let offered = std::mem::replace(&mut self.state, UpdaterState::Checking { origin });
                self.offered_before_check = Some(offered);
            }
            UpdaterState::Idle
            | UpdaterState::CheckFailed { .. }
            | UpdaterState::SignatureInvalid { .. }
            | UpdaterState::InstallFailed { .. } => {
                self.state = UpdaterState::Checking { origin };
                self.offered_before_check = None;
            }
            UpdaterState::Unconfigured
            | UpdaterState::Checking { .. }
            | UpdaterState::Downloading { .. }
            | UpdaterState::Installing { .. } => return,
        }
        if origin == Origin::Automatic {
            self.schedule.automatic_check_started(turn.now);
        }
        turn.launch = Some(UpdaterEffect::Check {
            transfer: self.next_transfer(),
        });
    }

    fn start_download(&mut self, offer: Offer, origin: Origin, turn: &mut Turn) {
        let version = offer.version.clone();
        match &mut self.state {
            UpdaterState::Ready { activity, .. } => {
                *activity = Some(ReadyActivity::Downloading {
                    offer,
                    percent: None,
                });
            }
            UpdaterState::Checking { .. } | UpdaterState::Available { .. } => {
                self.state = UpdaterState::Downloading {
                    offer,
                    origin,
                    percent: None,
                };
            }
            UpdaterState::Unconfigured
            | UpdaterState::Idle
            | UpdaterState::CheckFailed { .. }
            | UpdaterState::SignatureInvalid { .. }
            | UpdaterState::InstallFailed { .. }
            | UpdaterState::Downloading { .. }
            | UpdaterState::Installing { .. }
            | UpdaterState::ManualOnly { .. } => return,
        }
        turn.launch = Some(UpdaterEffect::Download {
            transfer: self.next_transfer(),
            version,
        });
    }

    fn start_install(&mut self, version: String, then: AfterInstall, turn: &mut Turn) {
        self.abort_transfer(turn);
        self.waiting = None;
        self.state = UpdaterState::Installing { version, then };
        turn.launch = Some(UpdaterEffect::Install { then });
    }

    fn change_switches(&mut self, to: Updates, turn: &mut Turn) {
        let from = std::mem::replace(&mut self.switches, to);
        if from.auto_check && !to.auto_check {
            self.take_back_check();
        }
        if (from.auto_check && !to.auto_check) || (from.auto_download && !to.auto_download) {
            self.take_back_transfer(turn);
        }
        let check_turned_on = to.auto_check && !from.auto_check;
        if check_turned_on || (to.auto_download && !from.auto_download) {
            self.follow_turned_on_switch(check_turned_on, turn);
        }
    }

    fn take_back_check(&mut self) {
        if self.waiting == Some(Waiting::Check) {
            self.waiting = None;
        }
    }

    fn take_back_transfer(&mut self, turn: &mut Turn) {
        match &self.state {
            UpdaterState::Checking {
                origin: Origin::Automatic,
            } => {
                if !self.switches.auto_check {
                    self.abort_transfer(turn);
                    self.state = UpdaterState::Idle;
                }
            }
            UpdaterState::Downloading {
                offer,
                origin: Origin::Automatic,
                ..
            } => {
                self.state = UpdaterState::Available {
                    offer: offer.clone(),
                };
                self.abort_transfer(turn);
                self.schedule.end_failure_row();
            }
            UpdaterState::Available { .. } => {
                if matches!(self.waiting, Some(Waiting::Download(_))) {
                    self.waiting = None;
                    self.schedule.end_failure_row();
                }
            }
            UpdaterState::Unconfigured
            | UpdaterState::Idle
            | UpdaterState::CheckFailed { .. }
            | UpdaterState::SignatureInvalid { .. }
            | UpdaterState::InstallFailed { .. }
            | UpdaterState::Checking {
                origin: Origin::Button,
            }
            | UpdaterState::Downloading {
                origin: Origin::Button,
                ..
            }
            | UpdaterState::Ready { .. }
            | UpdaterState::Installing { .. }
            | UpdaterState::ManualOnly { .. } => {}
        }
    }

    fn follow_turned_on_switch(&mut self, check_turned_on: bool, turn: &mut Turn) {
        match &self.state {
            UpdaterState::Available { offer }
                if self.switches.auto_check && self.may_download_unasked(&offer.version) =>
            {
                let offer = offer.clone();
                self.download_or_wait(offer, turn);
            }
            UpdaterState::Available { .. }
            | UpdaterState::Idle
            | UpdaterState::CheckFailed { .. }
            | UpdaterState::SignatureInvalid { .. }
            | UpdaterState::InstallFailed { .. }
            | UpdaterState::ManualOnly { .. } => {
                if check_turned_on {
                    self.check_if_due(turn);
                }
            }
            UpdaterState::Unconfigured
            | UpdaterState::Checking { .. }
            | UpdaterState::Downloading { .. }
            | UpdaterState::Ready { .. }
            | UpdaterState::Installing { .. } => {}
        }
    }

    fn may_download_unasked(&self, version: &str) -> bool {
        self.switches.auto_download && !self.failed_installs.contains(version)
    }

    fn download_or_wait(&mut self, offer: Offer, turn: &mut Turn) {
        if !turn.busy {
            self.start_download(offer, Origin::Automatic, turn);
        } else if self.waiting.is_none() {
            self.waiting = Some(Waiting::Download(offer));
        }
    }

    fn refuse_while_busy(&self, turn: &Turn) -> Result<(), RequestRefused> {
        if self.state == UpdaterState::Unconfigured {
            Err(RequestRefused::Unconfigured)
        } else if turn.busy {
            Err(RequestRefused::Busy)
        } else {
            Ok(())
        }
    }

    fn request_check(&mut self, turn: &mut Turn) -> Result<(), RequestRefused> {
        self.refuse_while_busy(turn)?;
        match &mut self.state {
            UpdaterState::Unconfigured => Err(RequestRefused::Unconfigured),
            UpdaterState::Installing { .. } => Err(RequestRefused::Busy),
            UpdaterState::Checking { origin } => {
                *origin = Origin::Button;
                Ok(())
            }
            UpdaterState::Downloading { .. }
            | UpdaterState::Ready {
                activity: Some(_), ..
            } => Ok(()),
            UpdaterState::Idle
            | UpdaterState::CheckFailed { .. }
            | UpdaterState::SignatureInvalid { .. }
            | UpdaterState::InstallFailed { .. }
            | UpdaterState::Available { .. }
            | UpdaterState::Ready { activity: None, .. }
            | UpdaterState::ManualOnly { .. } => {
                self.start_check(Origin::Button, turn);
                Ok(())
            }
        }
    }

    fn request_download(&mut self, turn: &mut Turn) -> Result<(), RequestRefused> {
        self.refuse_while_busy(turn)?;
        match &mut self.state {
            UpdaterState::Unconfigured => Err(RequestRefused::Unconfigured),
            UpdaterState::Installing { .. } => Err(RequestRefused::Busy),
            UpdaterState::Available { offer } => {
                let offer = offer.clone();
                self.start_download(offer, Origin::Button, turn);
                Ok(())
            }
            UpdaterState::Downloading { origin, .. } => {
                *origin = Origin::Button;
                Ok(())
            }
            UpdaterState::Idle
            | UpdaterState::CheckFailed { .. }
            | UpdaterState::SignatureInvalid { .. }
            | UpdaterState::InstallFailed { .. }
            | UpdaterState::Checking { .. }
            | UpdaterState::Ready { .. }
            | UpdaterState::ManualOnly { .. } => Err(RequestRefused::NotNow),
        }
    }

    fn request_install(&mut self, turn: &mut Turn) -> Result<(), RequestRefused> {
        self.refuse_while_busy(turn)?;
        match &self.state {
            UpdaterState::Unconfigured => Err(RequestRefused::Unconfigured),
            UpdaterState::Installing { .. } => Err(RequestRefused::Busy),
            UpdaterState::Ready { version, .. } => {
                let version = version.clone();
                self.start_install(version, AfterInstall::Restart, turn);
                Ok(())
            }
            UpdaterState::Idle
            | UpdaterState::CheckFailed { .. }
            | UpdaterState::SignatureInvalid { .. }
            | UpdaterState::InstallFailed { .. }
            | UpdaterState::Checking { .. }
            | UpdaterState::Available { .. }
            | UpdaterState::Downloading { .. }
            | UpdaterState::ManualOnly { .. } => Err(RequestRefused::NotNow),
        }
    }

    fn quit(&mut self, capture_cancelled: bool, turn: &mut Turn) {
        let installs = self.switches.auto_check
            && self.switches.auto_download
            && !turn.busy
            && !capture_cancelled;
        match &mut self.state {
            UpdaterState::Checking { .. } | UpdaterState::Downloading { .. } => {
                self.abort_transfer(turn);
            }
            UpdaterState::Ready {
                version, activity, ..
            } => {
                *activity = None;
                let version = version.clone();
                self.abort_transfer(turn);
                if installs {
                    self.start_install(version, AfterInstall::Exit, turn);
                }
            }
            UpdaterState::Unconfigured
            | UpdaterState::Idle
            | UpdaterState::CheckFailed { .. }
            | UpdaterState::SignatureInvalid { .. }
            | UpdaterState::InstallFailed { .. }
            | UpdaterState::Available { .. }
            | UpdaterState::Installing { .. }
            | UpdaterState::ManualOnly { .. } => {}
        }
    }

    fn finish_check(&mut self, result: CheckResult, turn: &mut Turn) {
        match &self.state {
            UpdaterState::Checking { origin } => {
                let origin = *origin;
                self.record_check(&result, turn);
                self.follow_check(origin, result, turn);
            }
            UpdaterState::Ready {
                version,
                activity: Some(ReadyActivity::Checking),
                ..
            } => {
                let waiting_version = version.clone();
                self.record_check(&result, turn);
                self.follow_check_beside_update(waiting_version, result, turn);
            }
            UpdaterState::Unconfigured
            | UpdaterState::Idle
            | UpdaterState::CheckFailed { .. }
            | UpdaterState::SignatureInvalid { .. }
            | UpdaterState::InstallFailed { .. }
            | UpdaterState::Available { .. }
            | UpdaterState::Downloading { .. }
            | UpdaterState::Ready {
                activity: None | Some(ReadyActivity::Downloading { .. }),
                ..
            }
            | UpdaterState::Installing { .. }
            | UpdaterState::ManualOnly { .. } => {}
        }
    }

    fn record_check(&mut self, result: &CheckResult, turn: &mut Turn) {
        self.transfer = None;
        turn.effects.push(UpdaterEffect::StoreLastCheck {
            unix_ms: turn.now.unix_ms,
        });
        match result {
            CheckResult::UpToDate | CheckResult::Newer { .. } => {
                self.schedule.check_ended(turn.now);
            }
            CheckResult::Failed(_) => self.schedule.failed(turn.now),
        }
    }

    fn follow_check(&mut self, origin: Origin, result: CheckResult, turn: &mut Turn) {
        let offered_before = self.offered_before_check.take();
        match result {
            CheckResult::Failed(reason) => {
                self.state = offered_before
                    .filter(|_| origin == Origin::Automatic)
                    .unwrap_or(UpdaterState::CheckFailed { reason });
            }
            CheckResult::UpToDate => {
                self.schedule.end_failure_row();
                self.state = UpdaterState::Idle;
            }
            CheckResult::Newer { offer, .. } if self.bad_signatures.contains(&offer.version) => {
                self.schedule.end_failure_row();
                self.state = UpdaterState::SignatureInvalid {
                    version: offer.version,
                };
            }
            CheckResult::Newer {
                offer,
                placement: Placement::ManualOnly(_),
            } => {
                self.schedule.end_failure_row();
                self.state = UpdaterState::ManualOnly {
                    version: offer.version,
                };
            }
            CheckResult::Newer {
                offer,
                placement: Placement::Writable,
            } => {
                self.state = UpdaterState::Available {
                    offer: offer.clone(),
                };
                if self.may_download_unasked(&offer.version) {
                    self.download_or_wait(offer, turn);
                } else {
                    self.schedule.end_failure_row();
                }
            }
        }
    }

    fn follow_check_beside_update(
        &mut self,
        version: String,
        result: CheckResult,
        turn: &mut Turn,
    ) {
        match result {
            CheckResult::Failed(reason) => {
                self.state = ready(version, Some(ReadyProblem::Check(reason)));
            }
            CheckResult::Newer {
                offer,
                placement: Placement::Writable,
            } if self.bad_signatures.contains(&offer.version) => {
                self.schedule.end_failure_row();
                self.state = ready(
                    version,
                    Some(ReadyProblem::BadSignature {
                        version: offer.version,
                    }),
                );
            }
            CheckResult::Newer {
                offer,
                placement: Placement::Writable,
            } if is_higher(&offer.version, &version) => {
                self.state = ready(version, None);
                self.download_or_wait(offer, turn);
            }
            CheckResult::UpToDate | CheckResult::Newer { .. } => {
                self.schedule.end_failure_row();
                self.state = ready(version, None);
            }
        }
    }

    fn store_progress(&mut self, received: Option<u8>) {
        match &mut self.state {
            UpdaterState::Downloading { percent, .. }
            | UpdaterState::Ready {
                activity: Some(ReadyActivity::Downloading { percent, .. }),
                ..
            } => *percent = received,
            UpdaterState::Unconfigured
            | UpdaterState::Idle
            | UpdaterState::CheckFailed { .. }
            | UpdaterState::SignatureInvalid { .. }
            | UpdaterState::InstallFailed { .. }
            | UpdaterState::Checking { .. }
            | UpdaterState::Available { .. }
            | UpdaterState::Ready {
                activity: None | Some(ReadyActivity::Checking),
                ..
            }
            | UpdaterState::Installing { .. }
            | UpdaterState::ManualOnly { .. } => {}
        }
    }

    fn finish_download(&mut self, result: DownloadResult, turn: &mut Turn) {
        let (offer, version_that_waits) = match &self.state {
            UpdaterState::Downloading { offer, .. } => (offer.clone(), None),
            UpdaterState::Ready {
                version,
                activity: Some(ReadyActivity::Downloading { offer, .. }),
                ..
            } => (offer.clone(), Some(version.clone())),
            UpdaterState::Unconfigured
            | UpdaterState::Idle
            | UpdaterState::CheckFailed { .. }
            | UpdaterState::SignatureInvalid { .. }
            | UpdaterState::InstallFailed { .. }
            | UpdaterState::Checking { .. }
            | UpdaterState::Available { .. }
            | UpdaterState::Ready {
                activity: None | Some(ReadyActivity::Checking),
                ..
            }
            | UpdaterState::Installing { .. }
            | UpdaterState::ManualOnly { .. } => return,
        };
        self.transfer = None;
        self.state = match result {
            DownloadResult::Stored => {
                self.schedule.end_failure_row();
                ready(offer.version, None)
            }
            DownloadResult::BadSignature => {
                self.schedule.end_failure_row();
                self.bad_signatures.insert(offer.version.clone());
                let version = offer.version;
                match version_that_waits {
                    Some(old) => ready(old, Some(ReadyProblem::BadSignature { version })),
                    None => UpdaterState::SignatureInvalid { version },
                }
            }
            DownloadResult::Failed => {
                self.schedule.failed(turn.now);
                let reason = CheckFailure::Download;
                match version_that_waits {
                    Some(old) => ready(old, Some(ReadyProblem::Check(reason))),
                    None => UpdaterState::CheckFailed { reason },
                }
            }
        };
    }

    fn finish_install(&mut self, end: InstallEnd, turn: &mut Turn) {
        let version = match &self.state {
            UpdaterState::Installing { version, .. } => version.clone(),
            UpdaterState::Unconfigured
            | UpdaterState::Idle
            | UpdaterState::CheckFailed { .. }
            | UpdaterState::SignatureInvalid { .. }
            | UpdaterState::InstallFailed { .. }
            | UpdaterState::Checking { .. }
            | UpdaterState::Available { .. }
            | UpdaterState::Downloading { .. }
            | UpdaterState::Ready { .. }
            | UpdaterState::ManualOnly { .. } => return,
        };
        match end {
            InstallEnd::Cancelled | InstallEnd::Busy => self.state = ready(version, None),
            InstallEnd::NotWritable => {
                turn.effects.push(UpdaterEffect::DeleteArchive);
                self.state = UpdaterState::ManualOnly { version };
            }
            InstallEnd::Failed => {
                turn.effects.push(UpdaterEffect::DeleteArchive);
                self.schedule.failed(turn.now);
                self.failed_installs.insert(version.clone());
                self.state = UpdaterState::InstallFailed { version };
            }
            InstallEnd::FailedAfterExitWork => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::{Clock, EPOCH, MockClock};
    use crate::updater::ManualReason;
    use proptest::prelude::*;

    const SECOND: u64 = 1_000;
    const MINUTE: u64 = 60 * SECOND;
    const HOUR: u64 = 60 * MINUTE;
    const DAY: u64 = 24 * HOUR;
    const WALL: u64 = 1_800_000_000_000;
    const FIRST: &str = "1.1.0";
    const SECOND_VERSION: &str = "1.2.0";

    const BOTH_ON: Updates = switches(true, true);
    const ONLY_CHECK: Updates = switches(true, false);
    const ONLY_DOWNLOAD: Updates = switches(false, true);
    const BOTH_OFF: Updates = switches(false, false);

    const fn switches(auto_check: bool, auto_download: bool) -> Updates {
        Updates {
            auto_check,
            auto_download,
        }
    }

    fn offer(version: &str) -> Offer {
        Offer {
            version: version.to_owned(),
            notes: Some(format!("Notes of {version}")),
        }
    }

    fn newer(version: &str) -> CheckResult {
        CheckResult::Newer {
            offer: offer(version),
            placement: Placement::Writable,
        }
    }

    fn newer_by_hand(version: &str) -> CheckResult {
        CheckResult::Newer {
            offer: offer(version),
            placement: Placement::ManualOnly(ManualReason::NotWritable),
        }
    }

    fn changed(to: Updates) -> UpdaterEvent {
        UpdaterEvent::SettingsChanged {
            auto_check: to.auto_check,
            auto_download: to.auto_download,
        }
    }

    const QUIT: UpdaterEvent = UpdaterEvent::QuitConfirmed {
        capture_cancelled: false,
    };

    struct Rig {
        machine: UpdaterMachine,
        clock: MockClock,
        busy: bool,
        timer: Option<(u64, u64)>,
        transfer: u64,
        seen: Vec<UpdaterEffect>,
    }

    impl Rig {
        fn new(last_check: Option<u64>, settings: Updates) -> Self {
            Self {
                machine: UpdaterMachine::new(true, last_check, settings),
                clock: MockClock::new(0, WALL, EPOCH),
                busy: false,
                timer: None,
                transfer: 0,
                seen: Vec::new(),
            }
        }

        fn started(last_check: Option<u64>, settings: Updates) -> Self {
            let mut rig = Self::new(last_check, settings);
            rig.run(UpdaterEvent::Started);
            rig
        }

        fn now(&self) -> Now {
            Now {
                monotonic_ms: self.clock.monotonic_ms(),
                unix_ms: self.clock.unix_ms(),
            }
        }

        fn jump_wall_clock(&mut self, unix_ms: u64) {
            self.clock = MockClock::new(self.clock.monotonic_ms(), unix_ms, EPOCH);
        }

        fn send(&mut self, ev: UpdaterEvent) -> Result<Vec<UpdaterEffect>, RequestRefused> {
            let effects = self.machine.handle(self.now(), self.busy, ev)?;
            for effect in &effects {
                match effect {
                    UpdaterEffect::ArmTimer {
                        generation,
                        after_ms,
                    } => {
                        self.timer = Some((*generation, self.clock.monotonic_ms() + after_ms));
                    }
                    UpdaterEffect::Check { transfer }
                    | UpdaterEffect::Download { transfer, .. } => {
                        self.transfer = *transfer;
                    }
                    UpdaterEffect::StoreLastCheck { .. }
                    | UpdaterEffect::AbortTransfer { .. }
                    | UpdaterEffect::Install { .. }
                    | UpdaterEffect::DeleteArchive
                    | UpdaterEffect::Publish(_) => {}
                }
            }
            self.seen.extend(effects.iter().cloned());
            Ok(effects)
        }

        fn run(&mut self, ev: UpdaterEvent) -> Vec<UpdaterEffect> {
            self.send(ev).unwrap()
        }

        fn checked(&mut self, result: CheckResult) -> Vec<UpdaterEffect> {
            self.run(UpdaterEvent::Checked {
                transfer: self.transfer,
                result,
            })
        }

        fn downloaded(&mut self, result: DownloadResult) -> Vec<UpdaterEffect> {
            self.run(UpdaterEvent::Downloaded {
                transfer: self.transfer,
                result,
            })
        }

        fn fire_timer(&mut self) -> Vec<UpdaterEffect> {
            let (generation, _) = self.timer.unwrap();
            self.run(UpdaterEvent::TimerFired { generation })
        }

        fn wait_for_timer(&mut self) -> u64 {
            let (_, at) = self.timer.unwrap();
            let wait = at - self.clock.monotonic_ms();
            self.clock.advance(wait);
            wait
        }

        fn pass(&mut self, total_ms: u64, mut answer: impl FnMut(&mut Self)) {
            let end = self.clock.monotonic_ms() + total_ms;
            while let Some((generation, at)) = self.timer.take_if(|(_, at)| *at <= end) {
                self.clock
                    .advance(at.saturating_sub(self.clock.monotonic_ms()));
                let launches = self.launches();
                self.run(UpdaterEvent::TimerFired { generation });
                if self.launches() > launches {
                    answer(self);
                }
            }
            self.clock.advance(end - self.clock.monotonic_ms());
        }

        fn count(&self, wanted: impl Fn(&UpdaterEffect) -> bool) -> usize {
            self.seen.iter().filter(|effect| wanted(effect)).count()
        }

        fn checks(&self) -> usize {
            self.count(|effect| matches!(effect, UpdaterEffect::Check { .. }))
        }

        fn downloads(&self) -> usize {
            self.count(|effect| matches!(effect, UpdaterEffect::Download { .. }))
        }

        fn installs(&self) -> usize {
            self.count(|effect| matches!(effect, UpdaterEffect::Install { .. }))
        }

        fn launches(&self) -> usize {
            self.checks() + self.downloads() + self.installs()
        }
    }

    fn effect_name(effect: &UpdaterEffect) -> String {
        match effect {
            UpdaterEffect::ArmTimer { .. } => "arm".to_owned(),
            UpdaterEffect::StoreLastCheck { .. } => "store".to_owned(),
            UpdaterEffect::Check { .. } => "check".to_owned(),
            UpdaterEffect::Download { version, .. } => format!("download {version}"),
            UpdaterEffect::AbortTransfer { .. } => "abort".to_owned(),
            UpdaterEffect::Install { then } => format!("install {then:?}"),
            UpdaterEffect::DeleteArchive => "delete".to_owned(),
            UpdaterEffect::Publish(_) => "publish".to_owned(),
        }
    }

    fn state_name(state: &UpdaterState) -> String {
        match state {
            UpdaterState::Unconfigured => "Unconfigured".to_owned(),
            UpdaterState::Idle => "Idle".to_owned(),
            UpdaterState::CheckFailed { reason } => format!("CheckFailed {reason:?}"),
            UpdaterState::SignatureInvalid { version } => format!("SignatureInvalid {version}"),
            UpdaterState::InstallFailed { version } => format!("InstallFailed {version}"),
            UpdaterState::Checking { origin } => format!("Checking {origin:?}"),
            UpdaterState::Available { offer } => format!("Available {}", offer.version),
            UpdaterState::Downloading {
                offer,
                origin,
                percent,
            } => format!("Downloading {} {origin:?} {percent:?}", offer.version),
            UpdaterState::Ready {
                version,
                activity,
                problem,
            } => {
                let activity = match activity {
                    None => String::new(),
                    Some(ReadyActivity::Checking) => " checking".to_owned(),
                    Some(ReadyActivity::Downloading { offer, percent }) => {
                        format!(" downloading {} {percent:?}", offer.version)
                    }
                };
                let problem = match problem {
                    None => String::new(),
                    Some(ReadyProblem::Check(reason)) => format!(" problem {reason:?}"),
                    Some(ReadyProblem::BadSignature { version }) => {
                        format!(" problem BadSignature {version}")
                    }
                };
                format!("Ready {version}{activity}{problem}")
            }
            UpdaterState::Installing { version, then } => format!("Installing {version} {then:?}"),
            UpdaterState::ManualOnly { version } => format!("ManualOnly {version}"),
        }
    }

    fn outcome(rig: &mut Rig, ev: UpdaterEvent) -> String {
        match rig.send(ev) {
            Err(refused) => format!("refused {refused:?}"),
            Ok(effects) => {
                for effect in &effects {
                    if let UpdaterEffect::Publish(state) = effect {
                        assert_eq!(state, &rig.machine.state);
                    }
                }
                let names: Vec<String> = effects.iter().map(effect_name).collect();
                format!("{} > {}", names.join(" "), state_name(&rig.machine.state))
            }
        }
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Cell {
        Unconfigured,
        Idle,
        CheckFailed,
        SignatureInvalid,
        InstallFailed,
        CheckingAutomatic,
        CheckingButton,
        Available,
        DownloadingAutomatic,
        DownloadingButton,
        Ready,
        ReadyChecking,
        ReadyDownloading,
        InstallingRestart,
        InstallingExit,
        ManualOnly,
    }

    use Cell::*;

    const CELLS: [Cell; 16] = [
        Unconfigured,
        Idle,
        CheckFailed,
        SignatureInvalid,
        InstallFailed,
        CheckingAutomatic,
        CheckingButton,
        Available,
        DownloadingAutomatic,
        DownloadingButton,
        Ready,
        ReadyChecking,
        ReadyDownloading,
        InstallingRestart,
        InstallingExit,
        ManualOnly,
    ];
    const AT_REST: [Cell; 4] = [Idle, CheckFailed, SignatureInvalid, InstallFailed];
    const CHECKING: [Cell; 2] = [CheckingAutomatic, CheckingButton];
    const DOWNLOADING: [Cell; 2] = [DownloadingAutomatic, DownloadingButton];
    const INSTALLING: [Cell; 2] = [InstallingRestart, InstallingExit];

    fn reach(cell: Cell, settings: Updates) -> Rig {
        let off_download = switches(settings.auto_check, false);
        let mut rig = Rig::started(Some(WALL), off_download);
        match cell {
            Unconfigured => {
                rig.machine = UpdaterMachine::new(false, None, settings);
                rig.run(UpdaterEvent::Started);
            }
            Idle => {}
            CheckFailed => {
                rig.run(UpdaterEvent::CheckRequested);
                rig.checked(CheckResult::Failed(CheckFailure::Offline));
            }
            SignatureInvalid => {
                rig = reach(DownloadingButton, settings);
                rig.downloaded(DownloadResult::BadSignature);
            }
            InstallFailed => {
                rig = reach(InstallingRestart, settings);
                rig.run(UpdaterEvent::InstallEnded(InstallEnd::Failed));
            }
            CheckingAutomatic => {
                assert!(settings.auto_check);
                rig.wait_for_timer();
                rig.fire_timer();
            }
            CheckingButton => {
                rig.run(UpdaterEvent::CheckRequested);
            }
            Available => {
                rig.run(UpdaterEvent::CheckRequested);
                rig.checked(newer(FIRST));
                if settings == BOTH_ON {
                    rig = reach(InstallFailed, settings);
                    rig.run(UpdaterEvent::CheckRequested);
                    rig.checked(newer(FIRST));
                }
            }
            DownloadingAutomatic => {
                assert!(settings.auto_download);
                rig.run(UpdaterEvent::CheckRequested);
                rig.run(changed(settings));
                rig.checked(newer(FIRST));
            }
            DownloadingButton => {
                rig.run(UpdaterEvent::CheckRequested);
                rig.checked(newer(FIRST));
                rig.run(UpdaterEvent::DownloadRequested);
            }
            Ready => {
                rig = reach(DownloadingButton, settings);
                rig.downloaded(DownloadResult::Stored);
            }
            ReadyChecking => {
                rig = reach(Ready, settings);
                rig.run(UpdaterEvent::CheckRequested);
            }
            ReadyDownloading => {
                rig = reach(ReadyChecking, settings);
                rig.checked(newer(SECOND_VERSION));
            }
            InstallingRestart => {
                rig = reach(Ready, settings);
                rig.run(UpdaterEvent::InstallRequested);
            }
            InstallingExit => {
                rig = reach(Ready, settings);
                rig.run(changed(BOTH_ON));
                rig.run(QUIT);
                rig.run(changed(settings));
            }
            ManualOnly => {
                rig.run(UpdaterEvent::CheckRequested);
                rig.checked(newer_by_hand(FIRST));
            }
        }
        rig.run(changed(settings));
        rig
    }

    fn expected_name(cell: Cell) -> &'static str {
        match cell {
            Unconfigured => "Unconfigured",
            Idle => "Idle",
            CheckFailed => "CheckFailed Offline",
            SignatureInvalid => "SignatureInvalid 1.1.0",
            InstallFailed => "InstallFailed 1.1.0",
            CheckingAutomatic => "Checking Automatic",
            CheckingButton => "Checking Button",
            Available => "Available 1.1.0",
            DownloadingAutomatic => "Downloading 1.1.0 Automatic None",
            DownloadingButton => "Downloading 1.1.0 Button None",
            Ready => "Ready 1.1.0",
            ReadyChecking => "Ready 1.1.0 checking",
            ReadyDownloading => "Ready 1.1.0 downloading 1.2.0 None",
            InstallingRestart => "Installing 1.1.0 Restart",
            InstallingExit => "Installing 1.1.0 Exit",
            ManualOnly => "ManualOnly 1.1.0",
        }
    }

    fn reachable(cell: Cell, settings: Updates) -> bool {
        match cell {
            CheckingAutomatic => settings.auto_check,
            DownloadingAutomatic => settings.auto_download,
            Unconfigured | Idle | CheckFailed | SignatureInvalid | InstallFailed
            | CheckingButton | Available | DownloadingButton | Ready | ReadyChecking
            | ReadyDownloading | InstallingRestart | InstallingExit | ManualOnly => true,
        }
    }

    struct Row {
        name: &'static str,
        settings: Updates,
        busy: bool,
        wait_ms: u64,
        event: fn(&Rig) -> UpdaterEvent,
        expected: Vec<(Vec<Cell>, &'static str)>,
    }

    fn row(
        name: &'static str,
        settings: Updates,
        event: fn(&Rig) -> UpdaterEvent,
        expected: Vec<(Vec<Cell>, &'static str)>,
    ) -> Row {
        Row {
            name,
            settings,
            busy: false,
            wait_ms: MINUTE,
            event,
            expected,
        }
    }

    fn busy(row: Row) -> Row {
        Row { busy: true, ..row }
    }

    fn due(row: Row) -> Row {
        Row {
            wait_ms: DAY,
            ..row
        }
    }

    fn current_timer(rig: &Rig) -> UpdaterEvent {
        UpdaterEvent::TimerFired {
            generation: rig.machine.generation,
        }
    }

    fn check_result(rig: &Rig, result: CheckResult) -> UpdaterEvent {
        UpdaterEvent::Checked {
            transfer: rig.transfer,
            result,
        }
    }

    fn download_result(rig: &Rig, result: DownloadResult) -> UpdaterEvent {
        UpdaterEvent::Downloaded {
            transfer: rig.transfer,
            result,
        }
    }

    fn resting() -> Vec<Cell> {
        let mut cells = AT_REST.to_vec();
        cells.extend([Available, ManualOnly]);
        cells
    }

    fn schedule_rows() -> Vec<Row> {
        let starts = "publish check > Checking Automatic";
        vec![
            row("Started", BOTH_ON, |_| UpdaterEvent::Started, vec![]),
            due(row(
                "TimerFired, due",
                BOTH_ON,
                current_timer,
                vec![(resting(), starts)],
            )),
            busy(due(row(
                "TimerFired, due and busy",
                BOTH_ON,
                current_timer,
                vec![],
            ))),
            due(row(
                "TimerFired, old number",
                BOTH_ON,
                |rig| UpdaterEvent::TimerFired {
                    generation: rig.machine.generation.wrapping_sub(1),
                },
                vec![],
            )),
            due(row(
                "TimerFired, autoCheck off",
                ONLY_DOWNLOAD,
                current_timer,
                vec![],
            )),
            due(row(
                "Woke, due",
                BOTH_ON,
                |_| UpdaterEvent::Woke,
                vec![(resting(), starts)],
            )),
            row("Woke, not due", BOTH_ON, |_| UpdaterEvent::Woke, vec![]),
            busy(due(row(
                "Woke, due and busy",
                BOTH_ON,
                |_| UpdaterEvent::Woke,
                vec![],
            ))),
            due(row(
                "Woke, autoCheck off",
                ONLY_DOWNLOAD,
                |_| UpdaterEvent::Woke,
                vec![],
            )),
            row(
                "CaptureIdle, nothing waits",
                BOTH_ON,
                |_| UpdaterEvent::CaptureIdle,
                vec![],
            ),
        ]
    }

    fn switch_rows() -> Vec<Row> {
        vec![
            row(
                "autoCheck turned off",
                BOTH_ON,
                |_| changed(ONLY_DOWNLOAD),
                vec![
                    (vec![CheckingAutomatic], "abort publish > Idle"),
                    (
                        vec![DownloadingAutomatic],
                        "abort publish > Available 1.1.0",
                    ),
                ],
            ),
            row(
                "autoDownload turned off",
                BOTH_ON,
                |_| changed(ONLY_CHECK),
                vec![(
                    vec![DownloadingAutomatic],
                    "abort arm publish > Available 1.1.0",
                )],
            ),
            row(
                "autoCheck turned on, not due",
                ONLY_DOWNLOAD,
                |_| changed(BOTH_ON),
                vec![
                    (vec![Idle], "arm > Idle"),
                    (vec![CheckFailed], "arm > CheckFailed Offline"),
                    (vec![SignatureInvalid], "arm > SignatureInvalid 1.1.0"),
                    (vec![InstallFailed], "arm > InstallFailed 1.1.0"),
                    (vec![ManualOnly], "arm > ManualOnly 1.1.0"),
                    (
                        vec![Available],
                        "publish download 1.1.0 > Downloading 1.1.0 Automatic None",
                    ),
                ],
            ),
            due(row(
                "autoCheck turned on, due",
                BOTH_OFF,
                |_| changed(ONLY_CHECK),
                vec![(resting(), "publish check > Checking Automatic")],
            )),
            busy(due(row(
                "autoCheck turned on, due and busy",
                ONLY_DOWNLOAD,
                |_| changed(BOTH_ON),
                vec![(vec![Available], "arm > Available 1.1.0")],
            ))),
            row(
                "autoDownload turned on",
                ONLY_CHECK,
                |_| changed(BOTH_ON),
                vec![(
                    vec![Available],
                    "publish download 1.1.0 > Downloading 1.1.0 Automatic None",
                )],
            ),
            due(row(
                "autoDownload turned on, autoCheck off",
                BOTH_OFF,
                |_| changed(ONLY_DOWNLOAD),
                vec![],
            )),
        ]
    }

    fn button_rows() -> Vec<Row> {
        let refused_not_now = "refused NotNow";
        let refused_busy = "refused Busy";
        let unconfigured = (vec![Unconfigured], "refused Unconfigured");
        let configured: Vec<Cell> = CELLS.into_iter().filter(|c| *c != Unconfigured).collect();
        vec![
            row(
                "CheckRequested",
                BOTH_ON,
                |_| UpdaterEvent::CheckRequested,
                vec![
                    unconfigured.clone(),
                    (resting(), "publish check > Checking Button"),
                    (vec![CheckingAutomatic], "publish > Checking Button"),
                    (vec![Ready], "publish check > Ready 1.1.0 checking"),
                    (INSTALLING.to_vec(), refused_busy),
                ],
            ),
            row(
                "DownloadRequested",
                BOTH_ON,
                |_| UpdaterEvent::DownloadRequested,
                vec![
                    unconfigured.clone(),
                    (AT_REST.to_vec(), refused_not_now),
                    (CHECKING.to_vec(), refused_not_now),
                    (
                        vec![Available],
                        "publish download 1.1.0 > Downloading 1.1.0 Button None",
                    ),
                    (
                        vec![DownloadingAutomatic],
                        "publish > Downloading 1.1.0 Button None",
                    ),
                    (
                        vec![Ready, ReadyChecking, ReadyDownloading, ManualOnly],
                        refused_not_now,
                    ),
                    (INSTALLING.to_vec(), refused_busy),
                ],
            ),
            row(
                "InstallRequested",
                BOTH_OFF,
                |_| UpdaterEvent::InstallRequested,
                vec![
                    unconfigured.clone(),
                    (AT_REST.to_vec(), refused_not_now),
                    (CHECKING.to_vec(), refused_not_now),
                    (vec![Available, ManualOnly], refused_not_now),
                    (DOWNLOADING.to_vec(), refused_not_now),
                    (
                        vec![Ready],
                        "publish install Restart > Installing 1.1.0 Restart",
                    ),
                    (
                        vec![ReadyChecking, ReadyDownloading],
                        "abort publish install Restart > Installing 1.1.0 Restart",
                    ),
                    (INSTALLING.to_vec(), refused_busy),
                ],
            ),
            busy(row(
                "CheckRequested, busy",
                BOTH_ON,
                |_| UpdaterEvent::CheckRequested,
                vec![unconfigured.clone(), (configured.clone(), refused_busy)],
            )),
            busy(row(
                "DownloadRequested, busy",
                BOTH_ON,
                |_| UpdaterEvent::DownloadRequested,
                vec![unconfigured.clone(), (configured.clone(), refused_busy)],
            )),
            busy(row(
                "InstallRequested, busy",
                BOTH_ON,
                |_| UpdaterEvent::InstallRequested,
                vec![unconfigured, (configured, refused_busy)],
            )),
        ]
    }

    fn quit_rows() -> Vec<Row> {
        let no_install = || {
            vec![
                (vec![CheckingButton], "abort > Checking Button"),
                (
                    vec![DownloadingButton],
                    "abort > Downloading 1.1.0 Button None",
                ),
                (
                    vec![ReadyChecking, ReadyDownloading],
                    "abort publish > Ready 1.1.0",
                ),
            ]
        };
        let automatic = (
            vec![DownloadingAutomatic],
            "abort > Downloading 1.1.0 Automatic None",
        );
        let checking = (vec![CheckingAutomatic], "abort > Checking Automatic");
        let mut installs = vec![
            (vec![Ready], "publish install Exit > Installing 1.1.0 Exit"),
            (
                vec![ReadyChecking, ReadyDownloading],
                "abort publish install Exit > Installing 1.1.0 Exit",
            ),
            checking.clone(),
            automatic.clone(),
        ];
        installs.extend(no_install().into_iter().take(2));
        let mut cancelled = no_install();
        cancelled.extend([checking.clone(), automatic.clone()]);
        let while_busy = vec![
            (vec![CheckingButton], "abort > Checking Button"),
            (
                vec![DownloadingButton],
                "abort > Downloading 1.1.0 Button None",
            ),
            (vec![ReadyChecking, ReadyDownloading], "abort > Ready 1.1.0"),
            checking.clone(),
            automatic.clone(),
        ];
        let mut only_check = no_install();
        only_check.push(checking);
        let mut only_download = no_install();
        only_download.push(automatic);
        vec![
            row("QuitConfirmed", BOTH_ON, |_| QUIT, installs),
            row(
                "QuitConfirmed, capture cancelled",
                BOTH_ON,
                |_| UpdaterEvent::QuitConfirmed {
                    capture_cancelled: true,
                },
                cancelled,
            ),
            busy(row("QuitConfirmed, busy", BOTH_ON, |_| QUIT, while_busy)),
            row(
                "QuitConfirmed, autoDownload off",
                ONLY_CHECK,
                |_| QUIT,
                only_check,
            ),
            row(
                "QuitConfirmed, autoCheck off",
                ONLY_DOWNLOAD,
                |_| QUIT,
                only_download,
            ),
            row("QuitConfirmed, both off", BOTH_OFF, |_| QUIT, no_install()),
        ]
    }

    fn check_rows() -> Vec<Row> {
        vec![
            row(
                "Checked: up to date",
                BOTH_ON,
                |rig| check_result(rig, CheckResult::UpToDate),
                vec![
                    (CHECKING.to_vec(), "store arm publish > Idle"),
                    (vec![ReadyChecking], "store publish > Ready 1.1.0"),
                ],
            ),
            row(
                "Checked: newer, autoDownload on",
                BOTH_ON,
                |rig| check_result(rig, newer(SECOND_VERSION)),
                vec![
                    (
                        CHECKING.to_vec(),
                        "store publish download 1.2.0 > Downloading 1.2.0 Automatic None",
                    ),
                    (
                        vec![ReadyChecking],
                        "store publish download 1.2.0 > Ready 1.1.0 downloading 1.2.0 None",
                    ),
                ],
            ),
            row(
                "Checked: newer, autoDownload off",
                ONLY_CHECK,
                |rig| check_result(rig, newer(SECOND_VERSION)),
                vec![
                    (CHECKING.to_vec(), "store arm publish > Available 1.2.0"),
                    (
                        vec![ReadyChecking],
                        "store publish download 1.2.0 > Ready 1.1.0 downloading 1.2.0 None",
                    ),
                ],
            ),
            busy(row(
                "Checked: newer, busy",
                BOTH_ON,
                |rig| check_result(rig, newer(SECOND_VERSION)),
                vec![
                    (CHECKING.to_vec(), "store arm > Available 1.2.0"),
                    (vec![ReadyChecking], "store > Ready 1.1.0"),
                ],
            )),
            row(
                "Checked: the version that waits",
                BOTH_OFF,
                |rig| check_result(rig, newer(FIRST)),
                vec![
                    (vec![CheckingButton], "store publish > Available 1.1.0"),
                    (vec![ReadyChecking], "store publish > Ready 1.1.0"),
                ],
            ),
            row(
                "Checked: newer, app cannot be replaced",
                BOTH_ON,
                |rig| check_result(rig, newer_by_hand(SECOND_VERSION)),
                vec![
                    (CHECKING.to_vec(), "store arm publish > ManualOnly 1.2.0"),
                    (vec![ReadyChecking], "store publish > Ready 1.1.0"),
                ],
            ),
            row(
                "Checked: failed",
                BOTH_ON,
                |rig| check_result(rig, CheckResult::Failed(CheckFailure::Server)),
                vec![
                    (CHECKING.to_vec(), "store arm publish > CheckFailed Server"),
                    (
                        vec![ReadyChecking],
                        "store publish > Ready 1.1.0 problem Server",
                    ),
                ],
            ),
            row(
                "Checked: old number",
                BOTH_ON,
                |rig| UpdaterEvent::Checked {
                    transfer: rig.transfer.wrapping_sub(1),
                    result: newer(SECOND_VERSION),
                },
                vec![],
            ),
        ]
    }

    fn download_rows() -> Vec<Row> {
        vec![
            row(
                "Progress",
                BOTH_ON,
                |rig| UpdaterEvent::Progress {
                    transfer: rig.transfer,
                    received: 1,
                    total: Some(3),
                },
                vec![
                    (
                        vec![DownloadingAutomatic],
                        "publish > Downloading 1.1.0 Automatic Some(33)",
                    ),
                    (
                        vec![DownloadingButton],
                        "publish > Downloading 1.1.0 Button Some(33)",
                    ),
                    (
                        vec![ReadyDownloading],
                        "publish > Ready 1.1.0 downloading 1.2.0 Some(33)",
                    ),
                ],
            ),
            row(
                "Progress, old number",
                BOTH_ON,
                |rig| UpdaterEvent::Progress {
                    transfer: rig.transfer.wrapping_sub(1),
                    received: 1,
                    total: Some(3),
                },
                vec![],
            ),
            row(
                "Downloaded: stored",
                BOTH_ON,
                |rig| download_result(rig, DownloadResult::Stored),
                vec![
                    (DOWNLOADING.to_vec(), "publish > Ready 1.1.0"),
                    (vec![ReadyDownloading], "publish > Ready 1.2.0"),
                ],
            ),
            row(
                "Downloaded: bad signature",
                BOTH_ON,
                |rig| download_result(rig, DownloadResult::BadSignature),
                vec![
                    (DOWNLOADING.to_vec(), "arm publish > SignatureInvalid 1.1.0"),
                    (
                        vec![ReadyDownloading],
                        "publish > Ready 1.1.0 problem BadSignature 1.2.0",
                    ),
                ],
            ),
            row(
                "Downloaded: failed",
                BOTH_ON,
                |rig| download_result(rig, DownloadResult::Failed),
                vec![
                    (DOWNLOADING.to_vec(), "arm publish > CheckFailed Download"),
                    (
                        vec![ReadyDownloading],
                        "publish > Ready 1.1.0 problem Download",
                    ),
                ],
            ),
            row(
                "Downloaded: old number",
                BOTH_ON,
                |rig| UpdaterEvent::Downloaded {
                    transfer: rig.transfer.wrapping_sub(1),
                    result: DownloadResult::Stored,
                },
                vec![],
            ),
        ]
    }

    fn install_rows() -> Vec<Row> {
        vec![
            row(
                "InstallEnded: cancelled",
                BOTH_ON,
                |_| UpdaterEvent::InstallEnded(InstallEnd::Cancelled),
                vec![(INSTALLING.to_vec(), "publish > Ready 1.1.0")],
            ),
            row(
                "InstallEnded: busy",
                BOTH_ON,
                |_| UpdaterEvent::InstallEnded(InstallEnd::Busy),
                vec![(INSTALLING.to_vec(), "publish > Ready 1.1.0")],
            ),
            row(
                "InstallEnded: not writable",
                BOTH_ON,
                |_| UpdaterEvent::InstallEnded(InstallEnd::NotWritable),
                vec![(INSTALLING.to_vec(), "delete arm publish > ManualOnly 1.1.0")],
            ),
            row(
                "InstallEnded: failed",
                BOTH_ON,
                |_| UpdaterEvent::InstallEnded(InstallEnd::Failed),
                vec![(
                    INSTALLING.to_vec(),
                    "delete arm publish > InstallFailed 1.1.0",
                )],
            ),
            row(
                "InstallEnded: failed after the exit work",
                BOTH_ON,
                |_| UpdaterEvent::InstallEnded(InstallEnd::FailedAfterExitWork),
                vec![],
            ),
        ]
    }

    fn walk(rows: Vec<Row>) {
        let mut wrong = Vec::new();
        for row in rows {
            for cell in CELLS.into_iter().filter(|c| reachable(*c, row.settings)) {
                let mut rig = reach(cell, row.settings);
                assert_eq!(
                    state_name(&rig.machine.state),
                    expected_name(cell),
                    "setup of {cell:?}"
                );
                rig.clock.advance(row.wait_ms);
                rig.busy = row.busy;
                let ev = (row.event)(&rig);
                let found = outcome(&mut rig, ev);
                let unchanged = format!(" > {}", expected_name(cell));
                let expected = row
                    .expected
                    .iter()
                    .find(|(cells, _)| cells.contains(&cell))
                    .map_or(unchanged.as_str(), |(_, text)| *text);
                if found != expected {
                    wrong.push(format!(
                        "{} x {cell:?}: \"{found}\" instead of \"{expected}\"",
                        row.name
                    ));
                }
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn every_cell_of_the_schedule_events() {
        walk(schedule_rows());
    }

    #[test]
    fn every_cell_of_the_switches() {
        walk(switch_rows());
    }

    #[test]
    fn every_cell_of_the_buttons() {
        walk(button_rows());
    }

    #[test]
    fn every_cell_of_the_quit() {
        walk(quit_rows());
    }

    #[test]
    fn every_cell_of_a_finished_check() {
        walk(check_rows());
    }

    #[test]
    fn every_cell_of_a_download() {
        walk(download_rows());
    }

    #[test]
    fn every_cell_of_an_ended_install() {
        walk(install_rows());
    }

    #[test]
    fn a_timer_that_fires_too_early_is_armed_again_for_the_rest() {
        let mut rig = Rig::started(Some(WALL), BOTH_ON);
        rig.clock.advance(DAY - HOUR);
        let (old, _) = rig.timer.unwrap();
        rig.fire_timer();
        let (new, at) = rig.timer.unwrap();
        assert_ne!(new, old);
        assert_eq!(at, DAY);
        assert_eq!(rig.checks(), 0);
        assert!(
            rig.run(UpdaterEvent::TimerFired { generation: old })
                .is_empty()
        );
    }

    #[test]
    fn first_check_after_60_s_and_the_next_one_24_h_later() {
        let mut rig = Rig::started(None, BOTH_ON);
        assert_eq!(rig.wait_for_timer(), 60 * SECOND);
        assert!(
            rig.fire_timer()
                .iter()
                .any(|effect| matches!(effect, UpdaterEffect::Check { .. }))
        );
        rig.clock.advance(5 * SECOND);
        let ended = rig.clock.unix_ms();
        let effects = rig.checked(CheckResult::UpToDate);
        assert!(effects.contains(&UpdaterEffect::StoreLastCheck { unix_ms: ended }));
        assert_eq!(rig.wait_for_timer(), DAY);
    }

    #[test]
    fn a_failed_check_is_stored_and_an_aborted_one_is_not() {
        let mut failed = reach(CheckingAutomatic, BOTH_ON);
        let unix_ms = failed.clock.unix_ms();
        assert!(
            failed
                .checked(CheckResult::Failed(CheckFailure::Offline))
                .contains(&UpdaterEffect::StoreLastCheck { unix_ms })
        );

        let mut aborted = reach(CheckingAutomatic, BOTH_ON);
        let transfer = aborted.transfer;
        let effects = aborted.run(changed(ONLY_DOWNLOAD));
        assert!(effects.contains(&UpdaterEffect::AbortTransfer { transfer }));
        assert!(aborted.checked(newer(FIRST)).is_empty());
        assert!(
            !aborted
                .seen
                .iter()
                .any(|effect| matches!(effect, UpdaterEffect::StoreLastCheck { .. }))
        );
    }

    #[test]
    fn with_auto_check_off_72_h_pass_without_a_request() {
        for settings in [ONLY_DOWNLOAD, BOTH_OFF] {
            let mut rig = Rig::started(None, settings);
            for hour in 0..72 {
                rig.clock.advance(HOUR);
                rig.run(UpdaterEvent::Woke);
                rig.run(UpdaterEvent::TimerFired { generation: hour });
                rig.run(changed(switches(false, hour % 2 == 0)));
                rig.run(UpdaterEvent::CaptureIdle);
            }
            assert_eq!(rig.seen, [], "{settings:?}");
        }
    }

    #[test]
    fn a_jump_of_the_wall_clock_brings_one_check_and_no_second_within_60_minutes() {
        for unix_ms in [WALL + 9 * DAY, WALL - 9 * DAY] {
            let mut rig = Rig::started(Some(WALL), BOTH_ON);
            rig.clock.advance(2 * HOUR);
            rig.jump_wall_clock(unix_ms);
            rig.run(UpdaterEvent::Woke);
            assert_eq!(rig.checks(), 1);
            rig.checked(CheckResult::UpToDate);

            rig.clock.advance(10 * MINUTE);
            rig.jump_wall_clock(unix_ms + 30 * DAY);
            rig.run(UpdaterEvent::Woke);
            assert_eq!(rig.checks(), 1);
            assert_eq!(rig.wait_for_timer(), 50 * MINUTE);
            rig.fire_timer();
            assert_eq!(rig.checks(), 2);
        }
    }

    #[test]
    fn a_due_check_waits_without_a_timer_until_the_capture_ends() {
        let mut rig = Rig::started(None, BOTH_ON);
        rig.busy = true;
        rig.wait_for_timer();
        assert_eq!(rig.fire_timer(), []);
        for _ in 0..48 {
            rig.clock.advance(HOUR);
            assert_eq!(rig.run(UpdaterEvent::Woke), []);
            assert_eq!(rig.run(UpdaterEvent::CaptureIdle), []);
        }
        rig.busy = false;
        assert_eq!(
            outcome(&mut rig, UpdaterEvent::CaptureIdle),
            "publish check > Checking Automatic"
        );
    }

    #[test]
    fn a_waiting_check_is_dropped_when_auto_check_is_turned_off() {
        for cell in resting() {
            let mut rig = reach(cell, BOTH_ON);
            rig.clock.advance(DAY);
            rig.busy = true;
            rig.run(UpdaterEvent::Woke);
            rig.run(changed(ONLY_DOWNLOAD));
            rig.busy = false;
            let checks = rig.checks();
            assert_eq!(rig.run(UpdaterEvent::CaptureIdle), [], "{cell:?}");
            assert_eq!(rig.checks(), checks, "{cell:?}");
        }
    }

    #[test]
    fn a_state_reached_during_a_capture_is_published_when_it_ends() {
        let mut rig = reach(CheckingAutomatic, BOTH_ON);
        rig.busy = true;
        rig.checked(CheckResult::Failed(CheckFailure::Offline));
        assert_eq!(
            rig.machine.published,
            UpdaterState::Checking {
                origin: Origin::Automatic
            }
        );
        rig.busy = false;
        assert_eq!(
            rig.run(UpdaterEvent::CaptureIdle),
            [UpdaterEffect::Publish(UpdaterState::CheckFailed {
                reason: CheckFailure::Offline
            })]
        );
    }

    #[test]
    fn a_version_found_during_a_capture_is_downloaded_when_it_ends() {
        for (cell, expected) in [
            (
                CheckingAutomatic,
                "publish download 1.2.0 > Downloading 1.2.0 Automatic None",
            ),
            (
                ReadyChecking,
                "publish download 1.2.0 > Ready 1.1.0 downloading 1.2.0 None",
            ),
        ] {
            let mut rig = reach(cell, BOTH_ON);
            rig.busy = true;
            rig.checked(newer(SECOND_VERSION));
            rig.busy = false;
            assert_eq!(
                outcome(&mut rig, UpdaterEvent::CaptureIdle),
                expected,
                "{cell:?}"
            );
        }
    }

    #[test]
    fn either_switch_drops_a_download_that_waits_unless_an_update_is_ready() {
        for after in [ONLY_CHECK, ONLY_DOWNLOAD] {
            for (cell, downloads) in [(CheckingAutomatic, 0), (ReadyChecking, 1)] {
                let mut rig = reach(cell, BOTH_ON);
                let before = rig.downloads();
                rig.busy = true;
                rig.checked(newer(SECOND_VERSION));
                rig.run(changed(after));
                rig.busy = false;
                rig.run(UpdaterEvent::CaptureIdle);
                assert_eq!(rig.downloads() - before, downloads, "{cell:?} {after:?}");
            }
        }
    }

    #[test]
    fn installing_drops_a_download_that_waits() {
        let mut rig = reach(ReadyChecking, BOTH_ON);
        rig.busy = true;
        rig.checked(newer(SECOND_VERSION));
        rig.busy = false;
        rig.run(UpdaterEvent::InstallRequested);
        rig.run(UpdaterEvent::InstallEnded(InstallEnd::Cancelled));
        assert_eq!(rig.run(UpdaterEvent::CaptureIdle), []);
    }

    #[test]
    fn switches_turned_on_during_a_capture_download_when_it_ends() {
        let mut rig = reach(Available, ONLY_CHECK);
        rig.busy = true;
        assert_eq!(rig.run(changed(BOTH_ON)), []);
        rig.busy = false;
        assert_eq!(
            outcome(&mut rig, UpdaterEvent::CaptureIdle),
            "publish download 1.1.0 > Downloading 1.1.0 Automatic None"
        );
    }

    #[test]
    fn a_download_that_always_fails_is_tried_after_1_h_6_h_and_then_every_24_h() {
        let mut rig = Rig::started(None, BOTH_ON);
        let mut waits = Vec::new();
        for _ in 0..5 {
            waits.push(rig.wait_for_timer());
            rig.fire_timer();
            rig.checked(newer(FIRST));
            rig.downloaded(DownloadResult::Failed);
        }
        assert_eq!(waits, [MINUTE, HOUR, 6 * HOUR, DAY, DAY]);
        assert_eq!(rig.downloads(), 5);
    }

    #[test]
    fn the_retry_counts_from_the_failure_and_not_from_the_check_before_it() {
        let mut rig = reach(DownloadingAutomatic, BOTH_ON);
        rig.clock.advance(25 * MINUTE);
        rig.downloaded(DownloadResult::Failed);
        assert_eq!(rig.wait_for_timer(), HOUR);

        let mut installing = reach(Ready, BOTH_ON);
        installing.clock.advance(3 * DAY);
        installing.run(UpdaterEvent::InstallRequested);
        installing.run(UpdaterEvent::InstallEnded(InstallEnd::Failed));
        assert_eq!(installing.wait_for_timer(), HOUR);
    }

    #[test]
    fn a_good_end_of_a_check_ends_the_row_of_failures() {
        type End = fn(&mut Rig);
        let ends: [(&str, Updates, End); 6] = [
            ("nothing newer", BOTH_ON, |rig| {
                rig.checked(CheckResult::UpToDate);
            }),
            ("rests as Available", ONLY_CHECK, |rig| {
                rig.checked(newer(FIRST));
            }),
            ("rests as ManualOnly", BOTH_ON, |rig| {
                rig.checked(newer_by_hand(FIRST));
            }),
            ("bad signature", BOTH_ON, |rig| {
                rig.checked(newer(FIRST));
                rig.downloaded(DownloadResult::BadSignature);
            }),
            ("download taken back", BOTH_ON, |rig| {
                rig.checked(newer(FIRST));
                rig.run(changed(ONLY_CHECK));
            }),
            ("waiting download taken back", BOTH_ON, |rig| {
                rig.busy = true;
                rig.checked(newer(FIRST));
                rig.run(changed(ONLY_CHECK));
                rig.busy = false;
            }),
        ];
        for (name, settings, end) in ends {
            let mut rig = reach(CheckFailed, settings);
            rig.wait_for_timer();
            rig.fire_timer();
            end(&mut rig);
            assert_eq!(rig.wait_for_timer(), DAY, "{name}");
        }
    }

    #[test]
    fn a_stored_download_ends_the_row_of_failures() {
        let mut rig = reach(CheckFailed, BOTH_ON);
        rig.wait_for_timer();
        rig.fire_timer();
        rig.checked(newer(FIRST));
        rig.downloaded(DownloadResult::Stored);
        rig.run(UpdaterEvent::InstallRequested);
        rig.run(UpdaterEvent::InstallEnded(InstallEnd::Failed));
        assert_eq!(rig.wait_for_timer(), HOUR);
    }

    #[test]
    fn a_failed_automatic_check_returns_to_the_offer_and_keeps_the_row_of_failures() {
        for cell in [Available, ManualOnly] {
            let mut rig = reach(cell, ONLY_CHECK);
            let offered = rig.machine.state.clone();
            for expected_wait in [DAY, HOUR, 6 * HOUR, DAY] {
                assert_eq!(rig.wait_for_timer(), expected_wait, "{cell:?}");
                rig.fire_timer();
                let effects = rig.checked(CheckResult::Failed(CheckFailure::Offline));
                assert_eq!(rig.machine.state, offered);
                assert!(effects.contains(&UpdaterEffect::Publish(offered.clone())));
            }
        }
    }

    #[test]
    fn a_failed_check_that_the_user_asked_for_is_shown() {
        for cell in [Available, ManualOnly] {
            let mut from_button = reach(cell, ONLY_CHECK);
            from_button.run(UpdaterEvent::CheckRequested);
            let mut taken_over = reach(cell, ONLY_CHECK);
            taken_over.wait_for_timer();
            taken_over.fire_timer();
            taken_over.run(UpdaterEvent::CheckRequested);
            for rig in [&mut from_button, &mut taken_over] {
                rig.checked(CheckResult::Failed(CheckFailure::Offline));
                assert_eq!(
                    state_name(&rig.machine.state),
                    "CheckFailed Offline",
                    "{cell:?}"
                );
            }
        }
    }

    #[test]
    fn a_version_whose_install_failed_is_downloaded_again_only_by_the_button() {
        let mut rig = reach(InstallFailed, BOTH_ON);
        let downloads = rig.downloads();
        rig.wait_for_timer();
        rig.fire_timer();
        rig.checked(newer(FIRST));
        assert_eq!(state_name(&rig.machine.state), "Available 1.1.0");
        rig.run(changed(BOTH_OFF));
        rig.run(changed(BOTH_ON));
        rig.run(UpdaterEvent::CheckRequested);
        rig.checked(newer(FIRST));
        assert_eq!(rig.downloads(), downloads);
        assert_eq!(
            outcome(&mut rig, UpdaterEvent::DownloadRequested),
            "publish download 1.1.0 > Downloading 1.1.0 Button None"
        );

        let mut higher = reach(InstallFailed, BOTH_ON);
        higher.run(UpdaterEvent::CheckRequested);
        higher.checked(newer(SECOND_VERSION));
        assert_eq!(
            state_name(&higher.machine.state),
            "Downloading 1.2.0 Automatic None"
        );
    }

    #[test]
    fn a_version_with_a_bad_signature_is_downloaded_once() {
        let mut rig = reach(SignatureInvalid, BOTH_ON);
        let downloads = rig.downloads();
        for result in [newer(FIRST), newer_by_hand(FIRST)] {
            rig.run(UpdaterEvent::CheckRequested);
            rig.checked(result);
            assert_eq!(state_name(&rig.machine.state), "SignatureInvalid 1.1.0");
        }
        assert_eq!(rig.downloads(), downloads);

        let mut ready = reach(ReadyDownloading, BOTH_ON);
        ready.downloaded(DownloadResult::BadSignature);
        let downloads = ready.downloads();
        ready.run(UpdaterEvent::CheckRequested);
        assert_eq!(state_name(&ready.machine.state), "Ready 1.1.0 checking");
        ready.checked(newer(SECOND_VERSION));
        assert_eq!(
            state_name(&ready.machine.state),
            "Ready 1.1.0 problem BadSignature 1.2.0"
        );
        assert_eq!(ready.downloads(), downloads);
    }

    #[test]
    fn quit_installs_only_with_both_switches_on_after_a_change_in_any_state() {
        for cell in CELLS.into_iter().filter(|c| *c != Unconfigured) {
            for after in [BOTH_ON, ONLY_CHECK, ONLY_DOWNLOAD, BOTH_OFF] {
                let mut rig = reach(cell, BOTH_ON);
                rig.run(changed(after));
                back_to_ready(&mut rig);
                let installs = rig.installs();
                rig.run(QUIT);
                assert_eq!(
                    rig.installs() - installs,
                    usize::from(after == BOTH_ON),
                    "{cell:?} {after:?}"
                );
            }
        }
    }

    fn back_to_ready(rig: &mut Rig) {
        for _ in 0..4 {
            match rig.machine.state.clone() {
                UpdaterState::Ready { activity: None, .. } => return,
                UpdaterState::Idle
                | UpdaterState::CheckFailed { .. }
                | UpdaterState::SignatureInvalid { .. }
                | UpdaterState::InstallFailed { .. }
                | UpdaterState::ManualOnly { .. } => {
                    rig.run(UpdaterEvent::CheckRequested);
                }
                UpdaterState::Checking { .. } => {
                    rig.checked(newer("1.3.0"));
                }
                UpdaterState::Available { .. } => {
                    rig.run(UpdaterEvent::DownloadRequested);
                }
                UpdaterState::Downloading { .. }
                | UpdaterState::Ready {
                    activity: Some(ReadyActivity::Downloading { .. }),
                    ..
                } => {
                    rig.downloaded(DownloadResult::Stored);
                }
                UpdaterState::Ready {
                    activity: Some(ReadyActivity::Checking),
                    ..
                } => {
                    rig.checked(CheckResult::UpToDate);
                }
                UpdaterState::Installing { .. } => {
                    rig.run(UpdaterEvent::InstallEnded(InstallEnd::Cancelled));
                }
                UpdaterState::Unconfigured => panic!("cannot become ready"),
            }
        }
        assert!(matches!(
            rig.machine.state,
            UpdaterState::Ready { activity: None, .. }
        ));
    }

    #[test]
    fn the_archive_that_waits_installs_until_the_newer_one_is_stored() {
        let mut during = reach(ReadyDownloading, BOTH_ON);
        during.run(UpdaterEvent::InstallRequested);
        assert_eq!(
            state_name(&during.machine.state),
            "Installing 1.1.0 Restart"
        );

        let mut after = reach(ReadyDownloading, BOTH_ON);
        after.downloaded(DownloadResult::Stored);
        after.run(UpdaterEvent::InstallRequested);
        assert_eq!(state_name(&after.machine.state), "Installing 1.2.0 Restart");
        assert!(!after.seen.contains(&UpdaterEffect::DeleteArchive));
    }

    #[test]
    fn available_for_72_h_is_checked_three_times() {
        let mut rig = reach(Available, ONLY_CHECK);
        let checks = rig.checks();
        rig.pass(72 * HOUR, |rig| {
            rig.checked(newer(FIRST));
        });
        assert_eq!(rig.checks() - checks, 3);
        assert_eq!(rig.downloads(), 0);
    }

    #[test]
    fn a_waiting_update_is_not_checked_for_until_a_button_asks() {
        let mut rig = reach(Ready, BOTH_ON);
        let checks = rig.checks();
        for _ in 0..72 {
            rig.clock.advance(HOUR);
            assert_eq!(rig.run(UpdaterEvent::Woke), []);
            let generation = rig.machine.generation;
            assert_eq!(rig.run(UpdaterEvent::TimerFired { generation }), []);
        }
        assert_eq!(rig.checks(), checks);
    }

    #[test]
    fn progress_is_published_once_per_percent() {
        let mut rig = reach(DownloadingAutomatic, BOTH_ON);
        let published: Vec<usize> = [
            (0, None),
            (10, Some(1_000)),
            (19, Some(1_000)),
            (20, Some(1_000)),
            (2_000, Some(1_000)),
            (1_000, Some(1_000)),
            (u64::MAX, Some(u64::MAX)),
            (5, Some(0)),
        ]
        .into_iter()
        .map(|(received, total)| {
            rig.run(UpdaterEvent::Progress {
                transfer: rig.transfer,
                received,
                total,
            })
            .len()
        })
        .collect();
        assert_eq!(published, [0, 1, 0, 1, 1, 0, 1, 1]);
    }

    #[derive(Debug, Clone)]
    enum Step {
        Event(UpdaterEvent),
        Timer { stale: bool },
        Checked { stale: bool, result: CheckResult },
        Progress { received: u64 },
        Downloaded { stale: bool, result: DownloadResult },
        Wait(u64),
        JumpWallClock(u64),
        Capture(bool),
    }

    fn version() -> impl Strategy<Value = &'static str> {
        prop::sample::select(vec![FIRST, SECOND_VERSION, "1.3.0"])
    }

    fn step() -> impl Strategy<Value = Step> {
        let check = prop_oneof![
            Just(CheckResult::UpToDate),
            version().prop_map(newer),
            version().prop_map(newer),
            version().prop_map(newer_by_hand),
            Just(CheckResult::Failed(CheckFailure::Offline)),
        ];
        let download = prop::sample::select(vec![
            DownloadResult::Stored,
            DownloadResult::Stored,
            DownloadResult::BadSignature,
            DownloadResult::Failed,
        ]);
        let install = prop::sample::select(vec![
            InstallEnd::Cancelled,
            InstallEnd::Busy,
            InstallEnd::NotWritable,
            InstallEnd::Failed,
        ]);
        prop_oneof![
            2 => any::<(bool, bool)>().prop_map(|(c, d)| Step::Event(changed(switches(c, d)))),
            1 => prop::sample::select(vec![
                UpdaterEvent::Woke,
                UpdaterEvent::CaptureIdle,
            ]).prop_map(Step::Event),
            3 => prop::sample::select(vec![
                UpdaterEvent::CheckRequested,
                UpdaterEvent::DownloadRequested,
                UpdaterEvent::InstallRequested,
            ]).prop_map(Step::Event),
            1 => any::<bool>().prop_map(|capture_cancelled| {
                Step::Event(UpdaterEvent::QuitConfirmed { capture_cancelled })
            }),
            2 => install.prop_map(|end| Step::Event(UpdaterEvent::InstallEnded(end))),
            3 => prop::bool::weighted(0.2).prop_map(|stale| Step::Timer { stale }),
            4 => (prop::bool::weighted(0.1), check)
                .prop_map(|(stale, result)| Step::Checked { stale, result }),
            1 => (0..2_000u64).prop_map(|received| Step::Progress { received }),
            4 => (prop::bool::weighted(0.1), download)
                .prop_map(|(stale, result)| Step::Downloaded { stale, result }),
            3 => prop::sample::select(vec![MINUTE, HOUR, DAY]).prop_map(Step::Wait),
            1 => (WALL - 9 * DAY..WALL + 9 * DAY).prop_map(Step::JumpWallClock),
            2 => any::<bool>().prop_map(Step::Capture),
        ]
    }

    fn at_rest(state: &UpdaterState) -> bool {
        match state {
            UpdaterState::Idle
            | UpdaterState::CheckFailed { .. }
            | UpdaterState::SignatureInvalid { .. }
            | UpdaterState::InstallFailed { .. }
            | UpdaterState::Available { .. }
            | UpdaterState::ManualOnly { .. } => true,
            UpdaterState::Unconfigured
            | UpdaterState::Checking { .. }
            | UpdaterState::Downloading { .. }
            | UpdaterState::Ready { .. }
            | UpdaterState::Installing { .. } => false,
        }
    }

    #[derive(Default)]
    struct Witness {
        asked: bool,
        automatic_check_ms: Option<u64>,
        bad: Vec<String>,
        install_failed: Vec<String>,
    }

    impl Witness {
        fn observe(
            &mut self,
            rig: &Rig,
            ev: &UpdaterEvent,
            before: &UpdaterState,
            effects: &[UpdaterEffect],
        ) -> Result<(), TestCaseError> {
            let switches = rig.machine.switches;
            let from_button = matches!(
                ev,
                UpdaterEvent::CheckRequested | UpdaterEvent::DownloadRequested
            );
            let on_our_own = matches!(
                ev,
                UpdaterEvent::TimerFired { .. }
                    | UpdaterEvent::Woke
                    | UpdaterEvent::SettingsChanged { .. }
            );
            self.asked |= from_button;
            for effect in effects {
                let allowed_while_busy = match effect {
                    UpdaterEffect::Check { .. }
                    | UpdaterEffect::Download { .. }
                    | UpdaterEffect::Install { .. }
                    | UpdaterEffect::Publish(_) => false,
                    UpdaterEffect::ArmTimer { .. }
                    | UpdaterEffect::StoreLastCheck { .. }
                    | UpdaterEffect::AbortTransfer { .. }
                    | UpdaterEffect::DeleteArchive => true,
                };
                prop_assert!(!rig.busy || allowed_while_busy, "{effect:?} while busy");
                match effect {
                    UpdaterEffect::Check { .. } => {
                        prop_assert!(switches.auto_check || from_button);
                        if !from_button {
                            let now = rig.clock.monotonic_ms();
                            if let Some(last) = self.automatic_check_ms.replace(now) {
                                prop_assert!(now - last >= HOUR);
                            }
                        }
                        self.asked = from_button;
                    }
                    UpdaterEffect::Download { version, .. } => {
                        prop_assert!(switches.auto_check || (self.asked && !on_our_own));
                        prop_assert!(!self.bad.contains(version));
                        let asked_for = *ev == UpdaterEvent::DownloadRequested
                            || matches!(before, UpdaterState::Ready { .. });
                        prop_assert!(asked_for || !self.install_failed.contains(version));
                    }
                    UpdaterEffect::Install { then } => {
                        prop_assert!(
                            *then == AfterInstall::Restart
                                || (switches.auto_check && switches.auto_download)
                        );
                    }
                    UpdaterEffect::ArmTimer { .. }
                    | UpdaterEffect::StoreLastCheck { .. }
                    | UpdaterEffect::AbortTransfer { .. }
                    | UpdaterEffect::DeleteArchive
                    | UpdaterEffect::Publish(_) => {}
                }
            }
            match &rig.machine.state {
                UpdaterState::SignatureInvalid { version }
                | UpdaterState::Ready {
                    problem: Some(ReadyProblem::BadSignature { version }),
                    ..
                } => self.bad.push(version.clone()),
                UpdaterState::InstallFailed { version } => {
                    self.install_failed.push(version.clone());
                }
                _ => {}
            }
            Ok(())
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(1_000))]

        #[test]
        fn the_rules_hold_after_any_sequence_of_events(
            settings in any::<(bool, bool)>(),
            steps in prop::collection::vec(step(), 1..150),
        ) {
            let mut rig = Rig::started(None, switches(settings.0, settings.1));
            let mut witness = Witness::default();
            for step in steps {
                let number = |stale: bool, current: u64| current.wrapping_sub(u64::from(stale));
                let ev = match step {
                    Step::Event(ev) => ev,
                    Step::Timer { stale } => UpdaterEvent::TimerFired {
                        generation: number(stale, rig.machine.generation),
                    },
                    Step::Checked { stale, result } => UpdaterEvent::Checked {
                        transfer: number(stale, rig.transfer),
                        result,
                    },
                    Step::Progress { received } => UpdaterEvent::Progress {
                        transfer: rig.transfer,
                        received,
                        total: Some(1_000),
                    },
                    Step::Downloaded { stale, result } => UpdaterEvent::Downloaded {
                        transfer: number(stale, rig.transfer),
                        result,
                    },
                    Step::Wait(ms) => {
                        rig.clock.advance(ms);
                        continue;
                    }
                    Step::JumpWallClock(unix_ms) => {
                        rig.jump_wall_clock(unix_ms);
                        continue;
                    }
                    Step::Capture(busy) => {
                        rig.busy = busy;
                        continue;
                    }
                };
                let before = rig.machine.state.clone();
                let Ok(effects) = rig.send(ev.clone()) else {
                    prop_assert_eq!(&rig.machine.state, &before);
                    continue;
                };
                witness.observe(&rig, &ev, &before, &effects)?;
                prop_assert_eq!(
                    rig.machine.armed_for_ms.is_some(),
                    rig.machine.switches.auto_check
                        && at_rest(&rig.machine.state)
                        && rig.machine.waiting != Some(Waiting::Check)
                );
                prop_assert!(rig.busy || rig.machine.published == rig.machine.state);
            }
        }
    }
}
