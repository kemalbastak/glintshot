use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use glintshot_core::app_state::AppStateStore;
use glintshot_core::capture::driver::CaptureDriver;
use glintshot_core::clock::Clock;
use glintshot_core::settings::{SettingsStore, Updates};
use glintshot_core::ui_port::{ScheduledEvent, Scheduler};
use glintshot_core::updater::{
    CheckFailure, CheckResult, DownloadResult, InstallEnd, ManualReason, Now, Placement,
    RequestRefused, UpdaterEffect, UpdaterEvent, UpdaterMachine, UpdaterState, placement,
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
use crate::updater_cache::UpdateCache;
use crate::updater_transport::{PluginTransport, TransferLimits, UpdateTransport};
use crate::window_manager::SETTINGS_LABEL;

const CONFIG_KEY: &str = "updater";
const HTTPS: &str = "https";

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
    pub scheduler: Arc<dyn Scheduler>,
    pub clock: Arc<dyn Clock>,
    pub state: Arc<AppStateStore>,
    pub settings: Arc<SettingsStore>,
    pub show: ViewSink,
}

enum Step {
    Run(UpdaterEffect),
    Show(UpdaterView),
}

struct Core {
    machine: UpdaterMachine,
    state: UpdaterState,
    switches: Updates,
    last_check: Option<u64>,
    last_shown: UpdaterView,
    steps: VecDeque<Step>,
    is_draining: bool,
}

impl Core {
    fn view(&self) -> UpdaterView {
        UpdaterView::new(&self.state, self.switches, self.last_check)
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
            state,
            switches,
            last_check,
            steps: VecDeque::new(),
            is_draining: false,
        };
        Arc::new_cyclic(|me| Self {
            deps,
            core: Mutex::new(core),
            transfer: Mutex::new(None),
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

    pub fn request(&self, ev: UpdaterEvent) -> Result<(), RequestRefused> {
        self.handle(&mut self.lock(), ev)?;
        self.drain();
        Ok(())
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
        let effects = core.machine.handle(now, busy, ev)?;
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
            }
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
            UpdaterEffect::Install { .. } => {
                self.tell(UpdaterEvent::InstallEnded(InstallEnd::Cancelled));
            }
            UpdaterEffect::DeleteArchive => {
                if let Some(transport) = &self.deps.transport {
                    transport.discard();
                }
            }
            UpdaterEffect::Publish(_) => {}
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

    fn abort(&self, transfer: u64) {
        let running = self
            .transfer_slot()
            .take_if(|(running, _)| *running == transfer);
        if let Some((_, task)) = running {
            task.abort();
        }
    }
}

async fn judged(placement: PlacementProbe) -> Placement {
    let judged = spawn_blocking(move || placement())
        .await
        .unwrap_or(Placement::ManualOnly(ManualReason::Unknown));
    if let Placement::ManualOnly(reason) = judged {
        tracing::info!(code = "updater_manual_only", reason = ?reason);
    }
    judged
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
    let transport = registered(app).map(|config| {
        let limits = TransferLimits::default();
        Arc::new(PluginTransport::new(app.clone(), config, cache, limits))
            as Arc<dyn UpdateTransport>
    });
    if transport.is_none() {
        tracing::info!(code = "updater_unconfigured");
    }
    let app = app.clone();
    let service = UpdaterService::new(UpdaterDeps {
        transport,
        placement: Arc::new(|| placement(&placement_facts(), current_platform())),
        driver: Arc::clone(&state.driver),
        scheduler,
        clock: Arc::clone(&state.platform.clock),
        state: Arc::clone(&state.app_state),
        settings: Arc::clone(&state.settings),
        show: Arc::new(move |view| {
            if let Err(error) = emit_to(&app, SETTINGS_LABEL, EventName::UpdaterChanged, view) {
                tracing::warn!(code = "updater_view_lost", error = %error);
            }
        }),
    });
    state.updater.fill(Arc::clone(&service));
    service.start();
}
