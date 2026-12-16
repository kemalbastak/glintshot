#![allow(dead_code)]

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use glintshot_core::capture::controller::ToastKey;
use glintshot_core::capture::layout_cell::LayoutCell;
use glintshot_core::capture::mock::{layout_of, monitor};
use glintshot_core::clipboard::mock::MockPasteInjector;
use glintshot_core::clipboard::{ClipboardError, ClipboardFormat, PasteError, PasteMode};
use glintshot_core::errors::PlatformError;
use glintshot_core::history::{
    CopyOnlyCause, ItemId, PasteFailed, PasteOutcome, ShelfDeps, ShelfService,
};
use glintshot_core::settings::Platform;
use glintshot_core::shots::ShotStore;
use glintshot_core::store::HistoryError;
use glintshot_core::system::mock::{CallHook, MockAppInfo, MockPermissions};
use glintshot_core::system::{AppIdentity, PermissionState};
use glintshot_core::toasts::{ToastPresenter, ToastRegistry};
use glintshot_core::ui_port::mock::{MockScheduler, UiCall, UiMethod};
use glintshot_core::ui_port::{ToastAction, ToastSpec};

use crate::history_bed::Bed;

pub const OWN: i32 = 1;
pub const TARGET: i32 = 412;

type Front = Result<Option<AppIdentity>, PlatformError>;
type Hook = Box<dyn FnOnce() + Send>;
type Hooks = Arc<Mutex<BTreeMap<&'static str, Hook>>>;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn process(pid: i32) -> AppIdentity {
    AppIdentity {
        pid,
        name: "SENTINEL-7f3a app".to_owned(),
        app_id: Some("com.example.SENTINEL-7f3a".to_owned()),
    }
}

pub struct Flow {
    pub bed: Bed,
    pub shelf: Arc<ShelfService>,
    pub front: Arc<MockAppInfo>,
    pub injector: Arc<MockPasteInjector>,
    pub permissions: Arc<MockPermissions>,
    pub capturing: Arc<AtomicBool>,
    journal: Arc<Mutex<Vec<String>>>,
    after_reactivation: Arc<Mutex<Front>>,
    hooks: Hooks,
}

#[cfg(test)]
impl Flow {
    pub fn new() -> Self {
        Self::on(Platform::MacOs)
    }

    pub fn on(platform: Platform) -> Self {
        let bed = Bed::watching();
        let journal: Arc<Mutex<Vec<String>>> = Arc::default();
        let hooks = Hooks::default();
        let front = Arc::new(MockAppInfo::new(OWN));
        let after_reactivation = Arc::new(Mutex::new(Ok(Some(process(TARGET)))));
        let called: CallHook = {
            let (journal, hooks) = (Arc::clone(&journal), Arc::clone(&hooks));
            let (front, next) = (Arc::downgrade(&front), Arc::clone(&after_reactivation));
            Arc::new(move |call| {
                lock(&journal).push(call.to_owned());
                if call == "reactivate" {
                    front.upgrade().unwrap().set_frontmost(lock(&next).clone());
                }
                let hook = lock(&hooks).remove(call);
                if let Some(hook) = hook {
                    hook();
                }
            })
        };
        let injector = Arc::new(MockPasteInjector::new(true));
        let permissions = Arc::new(MockPermissions::new(PermissionState::NotGranted));
        permissions.set_accessibility(Ok(PermissionState::Granted));
        bed.mock.set_hook(Arc::clone(&called));
        front.set_hook(Arc::clone(&called));
        injector.set_hook(Arc::clone(&called));
        permissions.set_hook(Arc::clone(&called));
        let hidden = Arc::clone(&called);
        bed.ui
            .set_hook(UiMethod::HideShelf, Arc::new(move || hidden("hide_shelf")));
        let layout = LayoutCell::new(layout_of(vec![monitor(1, 0.0, 1440.0, 900.0, 2.0)]));
        let capturing = Arc::new(AtomicBool::new(false));
        let shelf = ShelfService::new(ShelfDeps {
            store: bed.store.clone(),
            settings: bed.settings.clone(),
            ui: bed.ui.clone(),
            app_info: front.clone(),
            scheduler: Arc::new(MockScheduler::new()),
            layout: layout.clone(),
            is_capturing: {
                let capturing = Arc::clone(&capturing);
                Arc::new(move || capturing.load(Ordering::SeqCst))
            },
            clipboard: bed.tracked.clone(),
            paste: injector.clone(),
            permissions: permissions.clone(),
            toasts: Arc::new(ToastPresenter::new(
                bed.ui.clone(),
                Arc::new(ToastRegistry::new(Arc::new(ShotStore::new()))),
                layout,
            )),
            sleep: {
                let journal = Arc::clone(&journal);
                Arc::new(move |ms| {
                    lock(&journal).push(format!("sleep {ms}"));
                    called("slept");
                })
            },
            platform,
        });
        Self {
            bed,
            shelf,
            front,
            injector,
            permissions,
            capturing,
            journal,
            after_reactivation,
            hooks,
        }
    }

    pub fn open_over(&self, pid: i32) {
        self.front.set_frontmost(Ok(Some(process(pid))));
        self.shelf.toggle();
        let open = self.shelf.current().unwrap();
        self.shelf.painted(open.generation);
        self.front.set_frontmost(Ok(Some(process(OWN))));
        lock(&self.journal).clear();
    }

    pub fn record(&self, entries: Vec<(ClipboardFormat, Vec<u8>)>) -> ItemId {
        self.bed.clock.advance(1_000);
        self.bed.record(entries);
        self.bed.rows()[0].id
    }

    pub fn paste(&self, id: ItemId) -> Result<PasteOutcome, PasteFailed> {
        self.shelf.paste(id, PasteMode::Normal)
    }

    pub fn open_and_paste(&self, id: ItemId) -> Result<PasteOutcome, PasteFailed> {
        self.open_over(TARGET);
        self.paste(id)
    }

    pub fn comes_to_the_front(&self, front: Front) {
        *lock(&self.after_reactivation) = front;
    }

    pub fn once_at(&self, call: &'static str, act: impl FnOnce() + Send + 'static) {
        lock(&self.hooks).insert(call, Box::new(act));
    }

    pub fn once_after_key(&self, act: impl FnOnce() + Send + 'static) {
        let hooks = Arc::clone(&self.hooks);
        self.once_at("paste", move || {
            lock(&hooks).insert("slept", Box::new(act));
        });
    }

    pub fn journal(&self) -> Vec<String> {
        let seen = lock(&self.journal).clone();
        seen.into_iter().filter(|call| call != "slept").collect()
    }

    pub fn plain_text(&self) -> Option<Vec<u8>> {
        let writes = self.bed.mock.writes();
        let (format, bytes) = writes.last()?.entries.first()?.clone();
        (format == ClipboardFormat::PlainText).then_some(bytes)
    }

    pub fn toasts(&self) -> Vec<ToastSpec> {
        let calls = self.bed.ui.calls().into_iter();
        calls
            .filter_map(|call| match call {
                UiCall::Toast { spec, .. } => Some(spec),
                _ => None,
            })
            .collect()
    }

    pub fn told(&self) -> Vec<(ToastKey, Option<String>, Option<ToastAction>)> {
        self.toasts()
            .into_iter()
            .map(|spec| (spec.key, spec.params.get("key").cloned(), spec.action))
            .collect()
    }
}

pub struct Twin {
    pub name: &'static str,
    pub arrange: fn(&Flow, ItemId),
    pub expected: Result<PasteOutcome, PasteFailed>,
}

const NO_TABLE: i32 = 1;

#[cfg(test)]
pub fn error_twins() -> [Twin; 8] {
    let copied = |cause| Ok(PasteOutcome::CopiedOnly(cause));
    [
        Twin {
            name: "accessibility",
            arrange: |flow, _| {
                let denied = Ok(PermissionState::NotGranted);
                flow.permissions.set_accessibility(denied);
            },
            expected: copied(CopyOnlyCause::Accessibility),
        },
        Twin {
            name: "secure input",
            arrange: |flow, _| flow.injector.set_fail(Some(PasteError::SecureInput)),
            expected: copied(CopyOnlyCause::SecureInput),
        },
        Twin {
            name: "target gone",
            arrange: |flow, _| flow.injector.set_fail(Some(PasteError::TargetGone)),
            expected: copied(CopyOnlyCause::TargetGone),
        },
        Twin {
            name: "elevated",
            arrange: |flow, _| flow.injector.set_fail(Some(PasteError::TargetElevated)),
            expected: copied(CopyOnlyCause::Elevated),
        },
        Twin {
            name: "injector platform error",
            arrange: |flow, _| {
                let error = PlatformError::Unavailable { operation: "paste" };
                flow.injector.set_fail(Some(PasteError::Platform(error)));
            },
            expected: copied(CopyOnlyCause::Failed),
        },
        Twin {
            name: "clipboard busy",
            arrange: |flow, _| flow.bed.mock.set_fail(Some(ClipboardError::Busy)),
            expected: Err(PasteFailed::Clipboard(ClipboardError::Busy)),
        },
        Twin {
            name: "item missing",
            arrange: |flow, id| flow.bed.store.delete(id).unwrap(),
            expected: Err(PasteFailed::NotFound),
        },
        Twin {
            name: "store error",
            arrange: |flow, _| flow.bed.db().execute_batch("DROP TABLE items").unwrap(),
            expected: Err(PasteFailed::History(HistoryError::Db { code: NO_TABLE })),
        },
    ]
}
