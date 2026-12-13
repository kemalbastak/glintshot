use std::collections::VecDeque;
use std::future::Future;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use glintshot_core::app_state::AppStateStore;
use glintshot_core::capture::driver::{CaptureDriver, InstallGuard};
use glintshot_core::clock::Clock;
use glintshot_core::editor::EditorRegistry;
use glintshot_core::settings::{SettingsStore, Updates};
use glintshot_core::ui_port::{ScheduledEvent, Scheduler, UiPort};
use glintshot_core::updater::{
    AfterInstall, CheckFailure, CheckResult, DownloadResult, InstallEnd, ManualReason, Now,
    Placement, RequestRefused, UpdaterEffect, UpdaterEvent, UpdaterMachine, UpdaterState,
    placement,
};
use glintshot_platform::app_placement::placement_facts;
use glintshot_platform::current_platform;
use minisign_verify::PublicKey;
use serde_json::Value;
use tauri::async_runtime::{JoinHandle, spawn, spawn_blocking};
use tauri::{AppHandle, Config, Runtime, Url};
use tokio::sync::oneshot;

use crate::app_state::AppState;
use crate::dto::UpdaterView;
use crate::events::{EventName, emit_to};
use crate::scheduler::run_blocking;
use crate::setup::save_before_installer;
use crate::updater_cache::UpdateCache;
use crate::updater_transport::{ExitWork, PluginTransport, TransferLimits, UpdateTransport};
use crate::window_manager::SETTINGS_LABEL;

const CONFIG_KEY: &str = "updater";
const HTTPS: &str = "https";
pub const INSTALL_ON_QUIT_VERIFIED: bool = false;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
pub type PlacementProbe = Arc<dyn Fn() -> Placement + Send + Sync>;
pub type ViewSink = Arc<dyn Fn(&UpdaterView) + Send + Sync>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdaterConfig {
    pub endpoint: Url,
    pub https_only: bool,
}

#[cfg(feature = "test-harness")]
fn allows_http(updater: &Value) -> bool {
    updater["dangerousInsecureTransportProtocol"] == true
}

#[cfg(not(feature = "test-harness"))]
fn allows_http(_updater: &Value) -> bool {
    false
}

pub(crate) fn decoded_text(encoded: &str) -> Option<String> {
    let bytes = STANDARD.decode(encoded).ok()?;
    String::from_utf8(bytes).ok()
}

fn is_public_key(encoded: &str) -> bool {
    let Some(text) = decoded_text(encoded) else {
        return false;
    };
    let lines: Vec<&str> = text.lines().collect();
    matches!(lines[..], [_, key] if PublicKey::from_base64(key).is_ok())
}

fn endpoints(updater: &Value) -> Option<Vec<Url>> {
    updater["endpoints"]
        .as_array()?
        .iter()
        .map(|endpoint| Url::parse(endpoint.as_str()?).ok())
        .collect()
}

pub fn updater_config(config: &Config) -> Option<UpdaterConfig> {
    let updater = config.plugins.0.get(CONFIG_KEY)?;
    if !is_public_key(updater["pubkey"].as_str()?) || updater["requireSignedVersion"] != true {
        return None;
    }
    let https_only = !allows_http(updater);
    let endpoints = endpoints(updater)?;
    let are_allowed = endpoints
        .iter()
        .all(|url| url.scheme() == HTTPS || (!https_only && url.scheme() == "http"));
    let endpoint = endpoints.into_iter().next().filter(|_| are_allowed)?;
    Some(UpdaterConfig {
        endpoint,
        https_only,
    })
}

pub struct UpdaterDeps {
    pub transport: Option<Arc<dyn UpdateTransport>>,
    pub placement: PlacementProbe,
    pub driver: Arc<CaptureDriver>,
    pub editors: Arc<EditorRegistry>,
    pub exit_work: Arc<ExitWork>,
    pub may_install_on_quit: bool,
    pub scheduler: Arc<dyn Scheduler>,
    pub clock: Arc<dyn Clock>,
    pub state: Arc<AppStateStore>,
    pub settings: Arc<SettingsStore>,
    pub show: ViewSink,
    pub ui: Arc<dyn UiPort>,
}

enum Step {
    Run(UpdaterEffect),
    Show(UpdaterView),
    RefreshTray,
}

struct Core {
    machine: UpdaterMachine,
    state: UpdaterState,
    switches: Updates,
    last_check: Option<u64>,
    last_shown: UpdaterView,
    is_in_tray: bool,
    may_install_on_quit: bool,
    is_installing: bool,
    to_install: Option<AfterInstall>,
    steps: VecDeque<Step>,
    is_draining: bool,
}

impl Core {
    fn view(&self) -> UpdaterView {
        let mut view = UpdaterView::new(&self.state, self.switches, self.last_check);
        view.installs_on_quit &= self.may_install_on_quit;
        view
    }

    fn show_if_changed(&mut self) {
        let view = self.view();
        if view != self.last_shown {
            self.last_shown = view.clone();
            self.steps.push_back(Step::Show(view));
        }
    }

    fn queue(&mut self, effects: Vec<UpdaterEffect>, busy: bool) {
        for effect in effects {
            match effect {
                UpdaterEffect::Publish(state) => {
                    self.state = state;
                    self.show_if_changed();
                }
                UpdaterEffect::Install { then } => {
                    self.is_installing = true;
                    self.to_install = Some(then);
                }
                effect => {
                    if let UpdaterEffect::StoreLastCheck { unix_ms } = effect {
                        self.last_check = Some(unix_ms);
                    }
                    self.steps.push_back(Step::Run(effect));
                }
            }
        }
        if !busy {
            self.show_if_changed();
            if self.view().is_ready() != self.is_in_tray {
                self.steps.push_back(Step::RefreshTray);
            }
        }
    }
}

struct Draining<'a>(&'a UpdaterService);

impl Draining<'_> {
    fn next_step(&self) -> Option<Step> {
        let mut core = self.0.lock();
        let step = core.steps.pop_front();
        core.is_draining = step.is_some();
        step
    }
}

impl Drop for Draining<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            self.0.lock().is_draining = false;
        }
    }
}

pub struct UpdaterService {
    deps: UpdaterDeps,
    core: Mutex<Core>,
    transfer: Mutex<Option<(u64, JoinHandle<()>)>>,
    closed_until_exit: Mutex<Option<InstallGuard>>,
    me: Weak<Self>,
}

impl UpdaterService {
    pub fn new(deps: UpdaterDeps) -> Arc<Self> {
        let is_configured = deps.transport.is_some();
        let last_check = deps.state.snapshot().last_update_check;
        let switches = deps.settings.get().updates;
        let state = if is_configured {
            UpdaterState::Idle
        } else {
            UpdaterState::Unconfigured
        };
        let core = Core {
            machine: UpdaterMachine::new(is_configured, last_check, switches),
            last_shown: UpdaterView::new(&state, switches, last_check),
            is_in_tray: false,
            state,
            switches,
            last_check,
            may_install_on_quit: deps.may_install_on_quit,
            is_installing: false,
            to_install: None,
            steps: VecDeque::new(),
            is_draining: false,
        };
        Arc::new_cyclic(|me| Self {
            deps,
            core: Mutex::new(core),
            transfer: Mutex::new(None),
            closed_until_exit: Mutex::new(None),
            me: Weak::clone(me),
        })
    }

    fn lock(&self) -> MutexGuard<'_, Core> {
        self.core.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn start(&self) {
        self.tell(UpdaterEvent::Started);
    }

    pub fn view(&self) -> UpdaterView {
        self.lock().view()
    }

    pub fn is_installing(&self) -> bool {
        self.lock().is_installing
    }

    pub fn request(&self, ev: UpdaterEvent) -> Result<(), RequestRefused> {
        self.enter(self.lock(), ev).map(drop)
    }

    pub fn begin_restart(&self) -> Result<InstallRun, RequestRefused> {
        self.enter(self.lock(), UpdaterEvent::InstallRequested)?
            .ok_or(RequestRefused::NotNow)
    }

    pub fn install_on_quit(&self, capture_cancelled: bool) -> QuitStep {
        let core = self.lock();
        if core.is_installing {
            return QuitStep::AlreadyInstalling;
        }
        if !core.may_install_on_quit {
            return QuitStep::Exit;
        }
        let confirmed = UpdaterEvent::QuitConfirmed { capture_cancelled };
        let run = self.enter(core, confirmed).unwrap_or_else(|refused| {
            tracing::debug!(code = "updater_event_refused", reason = %refused);
            None
        });
        match run.map(InstallRun::install) {
            Some(InstallOutcome::UnsavedChanges) => QuitStep::AskAgain,
            Some(InstallOutcome::Installed | InstallOutcome::Ended(_)) | None => QuitStep::Exit,
        }
    }

    fn enter(
        &self,
        mut core: MutexGuard<'_, Core>,
        ev: UpdaterEvent,
    ) -> Result<Option<InstallRun>, RequestRefused> {
        self.handle(&mut core, ev)?;
        let then = core.to_install.take();
        drop(core);
        let run = then.and_then(|then| Some(InstallRun::new(self.me.upgrade()?, then)));
        self.drain();
        Ok(run)
    }

    pub fn tell(&self, ev: UpdaterEvent) {
        if let Err(refused) = self.request(ev) {
            tracing::debug!(code = "updater_event_refused", reason = %refused);
        }
    }

    pub fn follow_switches(&self) {
        let outcome = {
            let mut core = self.lock();
            core.switches = self.deps.settings.get().updates;
            let Updates {
                auto_check,
                auto_download,
            } = core.switches;
            self.handle(
                &mut core,
                UpdaterEvent::SettingsChanged {
                    auto_check,
                    auto_download,
                },
            )
        };
        if let Err(refused) = outcome {
            tracing::debug!(code = "updater_event_refused", reason = %refused);
        }
        self.drain();
    }

    fn handle(&self, core: &mut Core, ev: UpdaterEvent) -> Result<(), RequestRefused> {
        let busy = self.deps.driver.is_busy();
        let now = Now {
            monotonic_ms: self.deps.clock.monotonic_ms(),
            unix_ms: self.deps.clock.unix_ms(),
        };
        let goes_on = matches!(
            ev,
            UpdaterEvent::InstallEnded(end) if end != InstallEnd::FailedAfterExitWork
        );
        let effects = core.machine.handle(now, busy, ev)?;
        core.is_installing &= !goes_on;
        core.queue(effects, busy);
        Ok(())
    }

    fn drain(&self) {
        if std::mem::replace(&mut self.lock().is_draining, true) {
            return;
        }
        let draining = Draining(self);
        while let Some(step) = draining.next_step() {
            match step {
                Step::Run(effect) => self.run(effect),
                Step::Show(view) => (self.deps.show)(&view),
                Step::RefreshTray => self.refresh_tray(),
            }
        }
    }

    fn refresh_tray(&self) {
        if self.deps.driver.is_busy() {
            return;
        }
        {
            let mut core = self.lock();
            let is_ready = core.view().is_ready();
            if std::mem::replace(&mut core.is_in_tray, is_ready) == is_ready {
                return;
            }
        }
        if let Err(error) = self.deps.ui.refresh_tray() {
            tracing::warn!(code = "tray_rebuild_failed", error = %error);
        }
    }

    fn run(&self, effect: UpdaterEffect) {
        match effect {
            UpdaterEffect::ArmTimer {
                generation,
                after_ms,
            } => self
                .deps
                .scheduler
                .schedule(after_ms, ScheduledEvent::Updater { generation }),
            UpdaterEffect::StoreLastCheck { unix_ms } => {
                let stored = self
                    .deps
                    .state
                    .update(|state| state.last_update_check = Some(unix_ms));
                if let Err(error) = stored {
                    tracing::warn!(code = "updater_state_store_failed", error = %error);
                }
            }
            UpdaterEffect::Check { transfer } => self.check(transfer),
            UpdaterEffect::Download { transfer, version } => self.download(transfer, version),
            UpdaterEffect::AbortTransfer { transfer } => self.abort(transfer),
            UpdaterEffect::DeleteArchive => {
                if let Some(transport) = &self.deps.transport {
                    transport.discard();
                }
            }
            UpdaterEffect::Install { .. } | UpdaterEffect::Publish(_) => {}
        }
    }

    fn check(&self, transfer: u64) {
        let Some(transport) = self.deps.transport.clone() else {
            return;
        };
        let placement = Arc::clone(&self.deps.placement);
        let work = async move {
            match transport.check().await {
                Ok(None) => CheckResult::UpToDate,
                Ok(Some(offer)) => CheckResult::Newer {
                    offer,
                    placement: judged(placement).await,
                },
                Err(reason) => CheckResult::Failed(reason),
            }
        };
        self.start_transfer(transfer, work, move |result| UpdaterEvent::Checked {
            transfer,
            result: result.unwrap_or(CheckResult::Failed(CheckFailure::Server)),
        });
    }

    fn download(&self, transfer: u64, version: String) {
        let Some(transport) = self.deps.transport.clone() else {
            return;
        };
        let service = Weak::clone(&self.me);
        let progress = Arc::new(move |received, total| {
            if let Some(service) = service.upgrade() {
                service.tell(UpdaterEvent::Progress {
                    transfer,
                    received,
                    total,
                });
            }
        });
        let work = async move { transport.download(&version, progress).await };
        self.start_transfer(transfer, work, move |result| UpdaterEvent::Downloaded {
            transfer,
            result: result.unwrap_or(DownloadResult::Failed),
        });
    }

    fn start_transfer<T: Send + 'static>(
        &self,
        transfer: u64,
        work: impl Future<Output = T> + Send + 'static,
        ended: impl FnOnce(Option<T>) -> UpdaterEvent + Send + 'static,
    ) {
        let (result, received) = oneshot::channel();
        let task = spawn(async move {
            if result.send(work.await).is_err() {
                tracing::warn!(code = "updater_result_lost", transfer);
            }
        });
        *self.transfer_slot() = Some((transfer, task));
        let service = Weak::clone(&self.me);
        spawn(async move {
            let event = ended(received.await.ok());
            run_blocking("updater_transfer_ended", move || {
                if let Some(service) = service.upgrade() {
                    service.tell(event);
                }
            });
        });
    }

    fn transfer_slot(&self) -> MutexGuard<'_, Option<(u64, JoinHandle<()>)>> {
        self.transfer.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn closed_until_exit(&self) -> MutexGuard<'_, Option<InstallGuard>> {
        self.closed_until_exit
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn abort(&self, transfer: u64) {
        let running = self
            .transfer_slot()
            .take_if(|(running, _)| *running == transfer);
        if let Some((_, task)) = running {
            task.abort();
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallOutcome {
    Installed,
    UnsavedChanges,
    Ended(InstallEnd),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuitStep {
    Exit,
    AskAgain,
    AlreadyInstalling,
}

pub struct InstallRun {
    service: Arc<UpdaterService>,
    then: AfterInstall,
    captures: Option<InstallGuard>,
    has_ended: bool,
}

impl InstallRun {
    fn new(service: Arc<UpdaterService>, then: AfterInstall) -> Self {
        Self {
            service,
            then,
            captures: None,
            has_ended: false,
        }
    }

    pub fn give_up(mut self, end: InstallEnd) {
        self.end(end);
    }

    pub fn install(mut self) -> InstallOutcome {
        catch_unwind(AssertUnwindSafe(|| self.follow_steps())).unwrap_or_else(|_| {
            tracing::error!(code = "updater_install_panicked");
            let end = self.failure();
            if !self.has_ended {
                self.end(end);
            }
            InstallOutcome::Ended(end)
        })
    }

    fn follow_steps(&mut self) -> InstallOutcome {
        let service = Arc::clone(&self.service);
        let deps = &service.deps;
        self.captures = deps.driver.close_for_install();
        if self.captures.is_none() {
            tracing::info!(code = "updater_install_busy");
            return self.end(InstallEnd::Busy);
        }
        if reported((deps.placement)()) != Placement::Writable {
            return self.end(InstallEnd::NotWritable);
        }
        if deps.editors.has_unconfirmed_changes() {
            tracing::info!(code = "updater_install_busy");
            self.end(InstallEnd::Busy);
            return InstallOutcome::UnsavedChanges;
        }
        let Some(transport) = &deps.transport else {
            return self.end(InstallEnd::Failed);
        };
        tracing::info!(code = "updater_install_started");
        if let Err(failure) = transport.install(self.then) {
            tracing::warn!(code = "updater_install_failed", kind = ?failure);
            return self.end(self.failure());
        }
        self.has_ended = true;
        *service.closed_until_exit() = self.captures.take();
        tracing::info!(code = "updater_installed");
        InstallOutcome::Installed
    }

    fn failure(&self) -> InstallEnd {
        if self.service.deps.exit_work.has_run() {
            InstallEnd::FailedAfterExitWork
        } else {
            InstallEnd::Failed
        }
    }

    fn end(&mut self, end: InstallEnd) -> InstallOutcome {
        self.has_ended = true;
        self.captures = None;
        self.service.tell(UpdaterEvent::InstallEnded(end));
        InstallOutcome::Ended(end)
    }
}

impl Drop for InstallRun {
    fn drop(&mut self) {
        if !self.has_ended {
            tracing::error!(code = "updater_install_panicked");
            self.end(self.failure());
        }
    }
}

fn reported(placement: Placement) -> Placement {
    if let Placement::ManualOnly(reason) = placement {
        tracing::info!(code = "updater_manual_only", reason = ?reason);
    }
    placement
}

async fn judged(placement: PlacementProbe) -> Placement {
    reported(
        spawn_blocking(move || placement())
            .await
            .unwrap_or(Placement::ManualOnly(ManualReason::Unknown)),
    )
}

#[derive(Default)]
pub struct UpdaterSlot(OnceLock<Arc<UpdaterService>>);

impl UpdaterSlot {
    pub fn fill(&self, service: Arc<UpdaterService>) {
        if self.0.set(service).is_err() {
            tracing::warn!(code = "updater_started_twice");
        }
    }

    pub fn request(&self, ev: UpdaterEvent) -> Result<(), RequestRefused> {
        self.0
            .get()
            .ok_or(RequestRefused::Unconfigured)?
            .request(ev)
    }

    pub fn begin_restart(&self) -> Result<InstallRun, RequestRefused> {
        self.0
            .get()
            .ok_or(RequestRefused::Unconfigured)?
            .begin_restart()
    }

    pub fn is_installing(&self) -> bool {
        self.0.get().is_some_and(|service| service.is_installing())
    }

    pub fn install_on_quit(&self, capture_cancelled: bool) -> QuitStep {
        self.0.get().map_or(QuitStep::Exit, |service| {
            service.install_on_quit(capture_cancelled)
        })
    }

    pub fn tell(&self, ev: UpdaterEvent) {
        if let Some(service) = self.0.get() {
            service.tell(ev);
        }
    }

    pub fn tell_later(&self, ev: UpdaterEvent) {
        if let Some(service) = self.0.get().cloned() {
            run_blocking("updater_event", move || service.tell(ev));
        }
    }

    pub fn follow_switches(&self) {
        if let Some(service) = self.0.get() {
            service.follow_switches();
        }
    }

    pub fn view(&self) -> UpdaterView {
        self.0
            .get()
            .map_or_else(UpdaterView::unconfigured, |service| service.view())
    }
}

fn registered<R: Runtime>(app: &AppHandle<R>) -> Option<UpdaterConfig> {
    let config = updater_config(app.config())?;
    if app
        .plugin(tauri_plugin_updater::Builder::new().build())
        .is_err()
    {
        tracing::warn!(code = "updater_registration_failed");
        return None;
    }
    Some(config)
}

pub fn start_updater<R: Runtime>(
    app: &AppHandle<R>,
    state: &AppState,
    scheduler: Arc<dyn Scheduler>,
) {
    let cache = UpdateCache::new(Arc::clone(&state.platform.fs), state.paths.updates.clone());
    cache.sweep();
    let exit_work = ExitWork::new({
        let app = app.clone();
        move || save_before_installer(&app)
    });
    let transport = registered(app).map(|config| {
        let limits = TransferLimits::default();
        Arc::new(PluginTransport::new(
            app.clone(),
            config,
            cache,
            limits,
            Arc::clone(&exit_work),
        )) as Arc<dyn UpdateTransport>
    });
    if transport.is_none() {
        tracing::info!(code = "updater_unconfigured");
    }
    let app = app.clone();
    let service = UpdaterService::new(UpdaterDeps {
        transport,
        placement: Arc::new(|| placement(&placement_facts(), current_platform())),
        driver: Arc::clone(&state.driver),
        editors: Arc::clone(&state.editors),
        exit_work,
        may_install_on_quit: INSTALL_ON_QUIT_VERIFIED,
        scheduler,
        clock: Arc::clone(&state.platform.clock),
        state: Arc::clone(&state.app_state),
        settings: Arc::clone(&state.settings),
        ui: Arc::clone(&state.ui),
        show: Arc::new(move |view| {
            if let Err(error) = emit_to(&app, SETTINGS_LABEL, EventName::UpdaterChanged, view) {
                tracing::warn!(code = "updater_view_lost", error = %error);
            }
        }),
    });
    state.updater.fill(Arc::clone(&service));
    service.start();
}
