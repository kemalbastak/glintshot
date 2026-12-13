use std::fs;
use std::io::{self, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use glintshot_app::app_state::AppState;
use glintshot_app::dialogs::Dialogs;
use glintshot_app::dto::{UpdaterActivity, UpdaterStateName};
use glintshot_app::quit::{QuitShell, may_terminate_with, quit_now, restart_now};
use glintshot_app::setup::{LogGuard, on_exit, save_before_installer};
use glintshot_app::updater::{BoxFuture, QuitStep, UpdaterDeps};
use glintshot_app::updater_transport::{ExitWork, InstallFailure, ProgressSink, UpdateTransport};
use glintshot_core::capture::controller::{CaptureMode, ControllerEvent};
use glintshot_core::editor::{CloseChoice, OpenDecision, QuitDecision};
use glintshot_core::settings::SettingsPatch;
use glintshot_core::shots::{EditorId, Shot, ShotId, ShotInit, ShotSource};
use glintshot_core::ui_port::mock::UiMethod;
use glintshot_core::updater::{
    AfterInstall, CheckFailure, DownloadResult, ManualReason, Offer, Placement, RequestRefused,
};
use serde_json::{Value, json};
use tauri::Manager;

use super::MINUTE;
use super::rig::{Rig, until};

type Hook = Mutex<Option<Box<dyn FnOnce() + Send>>>;

fn run_once(hook: &Hook) {
    let hook = hook.lock().unwrap().take();
    if let Some(hook) = hook {
        hook();
    }
}

fn set(hook: &Hook, work: impl FnOnce() + Send + 'static) {
    *hook.lock().unwrap() = Some(Box::new(work));
}

struct Installer {
    installs: Mutex<Vec<AfterInstall>>,
    discards: AtomicUsize,
    result: Mutex<Result<(), InstallFailure>>,
    during: Hook,
}

impl UpdateTransport for Installer {
    fn check(&self) -> BoxFuture<'_, Result<Option<Offer>, CheckFailure>> {
        let version = "9.9.9".to_owned();
        Box::pin(async {
            Ok(Some(Offer {
                version,
                notes: None,
            }))
        })
    }

    fn download(&self, _version: &str, _progress: ProgressSink) -> BoxFuture<'_, DownloadResult> {
        Box::pin(async { DownloadResult::Stored })
    }

    fn install(&self, then: AfterInstall) -> Result<(), InstallFailure> {
        self.installs.lock().unwrap().push(then);
        run_once(&self.during);
        *self.result.lock().unwrap()
    }

    fn discard(&self) {
        self.discards.fetch_add(1, Ordering::SeqCst);
    }
}

#[derive(Default)]
struct Prompt {
    counts: Mutex<Vec<usize>>,
    confirms: AtomicBool,
    while_open: Hook,
}

impl Dialogs for Prompt {
    fn unsaved(&self, _owner: &str, _title: &str) -> CloseChoice {
        CloseChoice::Cancel
    }

    fn quit_unsaved(&self, count: usize) -> bool {
        self.counts.lock().unwrap().push(count);
        run_once(&self.while_open);
        self.confirms.load(Ordering::SeqCst)
    }

    fn save_as(&self, _owner: &str, _file_name: &str) -> Option<PathBuf> {
        None
    }
}

#[derive(Default)]
struct Shell {
    calls: Mutex<Vec<&'static str>>,
    at_the_end: Hook,
}

impl QuitShell for Shell {
    fn activate(&self) {
        self.calls.lock().unwrap().push("activate");
    }

    fn exit(&self) {
        self.calls.lock().unwrap().push("exit");
        run_once(&self.at_the_end);
    }

    fn restart(&self) {
        self.calls.lock().unwrap().push("restart");
        run_once(&self.at_the_end);
    }
}

struct Flow {
    rig: Rig,
    installer: Arc<Installer>,
    prompt: Prompt,
    shell: Shell,
    placement: Arc<Mutex<Placement>>,
    judging: Arc<Hook>,
    exit_work: Arc<ExitWork>,
}

fn editor(state: &AppState, shot: u64) -> EditorId {
    let shot = Shot::new(ShotInit {
        id: ShotId(shot),
        width: 2,
        height: 1,
        monitor: None,
        created_unix_ms: 1_000,
        source_app: None,
        source: ShotSource::Area,
        scale: 1.0,
        place: None,
        rgba: vec![7; 8],
        png: vec![9; 3],
    });
    match state.editors.open(&shot, "a title".to_owned(), None) {
        OpenDecision::Open(id) => id,
        other => panic!("{other:?}"),
    }
}

impl Flow {
    fn new() -> Self {
        Self::with(|_| {})
    }

    fn with(change: impl FnOnce(&mut UpdaterDeps)) -> Self {
        let rig = Rig::new(None);
        let installer = Arc::new(Installer {
            installs: Mutex::default(),
            discards: AtomicUsize::new(0),
            result: Mutex::new(Ok(())),
            during: Hook::default(),
        });
        let placement = Arc::new(Mutex::new(Placement::Writable));
        let judging = Arc::new(Hook::default());
        let exit_work = ExitWork::new(|| {});
        let mut deps = rig.deps(installer.clone());
        deps.exit_work = Arc::clone(&exit_work);
        deps.placement = Arc::new({
            let (placement, judging) = (Arc::clone(&placement), Arc::clone(&judging));
            move || {
                run_once(&judging);
                *placement.lock().unwrap()
            }
        });
        change(&mut deps);
        rig.start_with(deps);
        let flow = Self {
            rig,
            installer,
            prompt: Prompt::default(),
            shell: Shell::default(),
            placement,
            judging,
            exit_work,
        };
        flow.make_ready();
        flow
    }

    fn make_ready(&self) {
        self.rig.invoke("updater_check", json!({})).unwrap();
        self.rig.until_state("ready");
    }

    fn dirty_editor(&self) -> EditorId {
        let id = editor(&self.rig.state(), 1);
        assert!(self.rig.state().editors.set_dirty(id, 1, true));
        id
    }

    fn becomes_dirty(&self) -> impl FnOnce() + Send + 'static {
        let id = editor(&self.rig.state(), 2);
        let editors = Arc::clone(&self.rig.state().editors);
        move || assert!(editors.set_dirty(id, 1, true))
    }

    fn starts_capture(&self) -> impl FnOnce() + Send + 'static {
        let driver = Arc::clone(&self.rig.state().driver);
        let clock = Arc::clone(&self.rig.clock);
        move || {
            clock.advance(MINUTE);
            let mode = CaptureMode::Area;
            driver.dispatch(ControllerEvent::Trigger { mode }).unwrap();
            assert!(driver.is_busy());
        }
    }

    fn confirm(&self) {
        self.prompt.confirms.store(true, Ordering::SeqCst);
    }

    fn fail(&self, failure: InstallFailure) {
        *self.installer.result.lock().unwrap() = Err(failure);
    }

    fn restart(&self) {
        let state = self.rig.state();
        let run = state.updater.begin_restart().unwrap();
        restart_now(run, &state, Some(&self.prompt), &self.shell);
    }

    fn quit(&self) {
        quit_now(Some(&self.rig.state()), Some(&self.prompt), &self.shell);
    }

    fn calls(&self) -> Vec<&'static str> {
        self.shell.calls.lock().unwrap().clone()
    }

    fn prompts(&self) -> Vec<usize> {
        self.prompt.counts.lock().unwrap().clone()
    }

    fn installs(&self) -> Vec<AfterInstall> {
        self.installer.installs.lock().unwrap().clone()
    }

    fn discards(&self) -> usize {
        self.installer.discards.load(Ordering::SeqCst)
    }

    fn assert_app_goes_on(&self, case: &str, state: &str) {
        let updater = &self.rig.state().updater;
        assert!(!updater.is_installing(), "{case}");
        if self.rig.state().driver.is_busy() {
            self.rig.cancel_capture();
        }
        self.rig.clock.advance(MINUTE);
        self.rig.start_capture();
        self.rig.cancel_capture();
        let view = self.rig.until_state(state);
        let names_update = view["version"] == "9.9.9";
        assert!(names_update, "{case} {view}");
        self.confirm();
        *self.installer.result.lock().unwrap() = Ok(());
        self.quit();
        assert_eq!(self.calls().last(), Some(&"exit"), "{case}");
    }
}

type Arrange = fn(&Flow);

#[test]
fn each_way_back_from_a_restart_leaves_a_working_app() {
    let cases: [(&str, Arrange, &str, usize, usize); 10] = [
        (
            "cancelled",
            |flow| assert!(flow.dirty_editor().0 > 0),
            "ready",
            0,
            0,
        ),
        (
            "a capture during the prompt",
            |flow| {
                flow.dirty_editor();
                flow.confirm();
                set(&flow.prompt.while_open, flow.starts_capture());
            },
            "ready",
            0,
            0,
        ),
        (
            "unsaved changes after no prompt",
            |flow| set(&flow.judging, flow.becomes_dirty()),
            "ready",
            0,
            0,
        ),
        (
            "unsaved changes after a prompt about another editor",
            |flow| {
                flow.dirty_editor();
                flow.confirm();
                set(&flow.judging, flow.becomes_dirty());
            },
            "ready",
            0,
            0,
        ),
        (
            "no longer writable",
            |flow| {
                let reason = ManualReason::NotWritable;
                *flow.placement.lock().unwrap() = Placement::ManualOnly(reason);
            },
            "manual-only",
            0,
            1,
        ),
        (
            "not replaced",
            |flow| flow.fail(InstallFailure::Replace),
            "install-failed",
            1,
            1,
        ),
        (
            "archive gone",
            |flow| flow.fail(InstallFailure::ArchiveMissing),
            "install-failed",
            1,
            1,
        ),
        (
            "changed archive",
            |flow| flow.fail(InstallFailure::Signature),
            "install-failed",
            1,
            1,
        ),
        (
            "panic while the folder is checked",
            |flow| set(&flow.judging, || panic!("planted")),
            "install-failed",
            0,
            1,
        ),
        (
            "panic while the app is replaced",
            |flow| set(&flow.installer.during, || panic!("planted")),
            "install-failed",
            1,
            1,
        ),
    ];
    for (case, arrange, state, installs, discards) in cases {
        let flow = Flow::new();
        arrange(&flow);
        flow.restart();
        assert_eq!(flow.installs().len(), installs, "{case}");
        assert_eq!(flow.discards(), discards, "{case}");
        assert!(!flow.calls().contains(&"restart"), "{case}");
        assert!(!flow.calls().contains(&"exit"), "{case}");
        flow.assert_app_goes_on(case, state);
    }
}

#[test]
fn the_tray_row_goes_with_the_update_and_stays_through_an_install() {
    let flow = Flow::new();
    let refreshes = || flow.rig.ui.count(UiMethod::RefreshTray);
    until("the row appears", || refreshes() == 1);
    assert!(flow.rig.has_update_row());

    let (app, ui) = (flow.rig.app.handle().clone(), flow.rig.ui.clone());
    let seen = Arc::new(Mutex::new(None));
    let sink = Arc::clone(&seen);
    set(&flow.installer.during, move || {
        let view = app.state::<AppState>().updater.view();
        *sink.lock().unwrap() = Some((view.activity, ui.count(UiMethod::RefreshTray)));
    });
    flow.fail(InstallFailure::Replace);
    flow.restart();
    let installing = Some(UpdaterActivity::Installing);
    assert_eq!(*seen.lock().unwrap(), Some((installing, 1)));
    flow.rig.until_state("install-failed");
    until("the row disappears", || refreshes() == 2);
    assert!(!flow.rig.has_update_row());
}

#[test]
fn a_capture_that_starts_first_delays_the_tray_row() {
    let flow = Flow::with(|deps| {
        let (show, driver) = (Arc::clone(&deps.show), Arc::clone(&deps.driver));
        deps.show = Arc::new(move |view| {
            show(view);
            if view.state == UpdaterStateName::Ready {
                let mode = CaptureMode::Area;
                driver.dispatch(ControllerEvent::Trigger { mode }).unwrap();
            }
        });
    });
    until("the capture runs", || flow.rig.state().driver.is_busy());
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(flow.rig.ui.count(UiMethod::RefreshTray), 0);
    flow.rig.cancel_capture();
    until("the row appears", || {
        flow.rig.ui.count(UiMethod::RefreshTray) == 1
    });
}

#[test]
fn the_install_command_starts_a_restart_or_says_why_not() {
    let code = |flow: &Flow| flow.rig.invoke("updater_install", json!({})).unwrap_err();
    let flow = Flow::new();
    flow.fail(InstallFailure::Replace);
    assert_eq!(
        flow.rig.invoke("updater_install", json!({})),
        Ok(Value::Null)
    );
    flow.rig.until_state("install-failed");
    assert_eq!(flow.installs(), [AfterInstall::Restart]);
    assert_eq!(code(&flow)["code"], "invalid-input");

    let flow = Flow::new();
    flow.rig.start_capture();
    assert_eq!(code(&flow)["code"], "updater-busy");
    flow.rig.cancel_capture();
    let run = flow.rig.state().updater.begin_restart().unwrap();
    assert_eq!(code(&flow)["code"], "updater-busy");
    drop(run);

    let unconfigured = Rig::new(None).invoke("updater_install", json!({}));
    assert_eq!(unconfigured.unwrap_err()["code"], "updater-unconfigured");
    assert_eq!(flow.installs(), []);
}

#[test]
fn a_prompt_that_panics_before_a_restart_leaves_a_working_app() {
    let flow = Flow::new();
    flow.dirty_editor();
    set(&flow.prompt.while_open, || panic!("planted"));
    assert!(catch_unwind(AssertUnwindSafe(|| flow.restart())).is_err());
    assert_eq!(flow.installs(), []);
    flow.assert_app_goes_on("panic in the prompt", "install-failed");
}

#[test]
fn a_restart_behind_an_open_quit_prompt_is_given_up() {
    let flow = Flow::new();
    flow.dirty_editor();
    let open = flow.rig.state().editors.request_quit();
    flow.restart();
    assert_eq!((flow.prompts(), flow.installs()), (vec![], vec![]));
    drop(open);
    flow.assert_app_goes_on("prompt open", "ready");
}

#[test]
fn a_restart_installs_once_and_holds_everything_until_the_app_has_ended() {
    for is_dirty in [false, true] {
        let flow = Flow::new();
        if is_dirty {
            flow.dirty_editor();
            flow.confirm();
        }
        let app = flow.rig.app.handle().clone();
        let checked = Arc::new(AtomicUsize::new(0));
        let hold = {
            let checked = Arc::clone(&checked);
            move || {
                let state = app.state::<AppState>();
                let mode = CaptureMode::Area;
                let trigger = ControllerEvent::Trigger { mode };
                state.driver.dispatch(trigger).unwrap();
                assert!(!state.driver.is_busy());
                assert!(state.updater.is_installing());
                assert!(!may_terminate_with(Some(&state)));
                let late = editor(&state, 7);
                assert!(state.editors.set_dirty(late, 1, true));
                let second = Shell::default();
                quit_now(Some(&state), Some(&Prompt::default()), &second);
                assert_eq!(*second.calls.lock().unwrap(), [""; 0]);
                let step = state.updater.install_on_quit(false);
                assert_eq!(step, QuitStep::AlreadyInstalling);
                state.editors.remove(late).unwrap();
                let again = state.updater.begin_restart().err();
                assert_eq!(again, Some(RequestRefused::Busy));
                if is_dirty {
                    assert_eq!(state.editors.request_quit(), QuitDecision::Busy);
                }
                checked.fetch_add(1, Ordering::SeqCst);
            }
        };
        set(&flow.installer.during, hold.clone());
        set(&flow.shell.at_the_end, hold.clone());
        flow.restart();
        assert_eq!(checked.load(Ordering::SeqCst), 2);
        assert_eq!(flow.installs(), [AfterInstall::Restart]);
        assert_eq!(flow.calls().last(), Some(&"restart"));
        assert_eq!(flow.discards(), 0);
        let state = flow.rig.state();
        assert!(!may_terminate_with(Some(&state)));
        let mode = CaptureMode::Area;
        let trigger = ControllerEvent::Trigger { mode };
        state.driver.dispatch(trigger).unwrap();
        assert!(!state.driver.is_busy());
    }
}

#[test]
fn a_clean_quit_installs_once_if_that_is_allowed() {
    for (may_install, installs) in [(true, vec![AfterInstall::Exit]), (false, vec![])] {
        let flow = Flow::with(|deps| deps.may_install_on_quit = may_install);
        assert_eq!(flow.rig.view()["installsOnQuit"], json!(may_install));
        flow.quit();
        assert_eq!(flow.installs(), installs);
        assert_eq!(flow.calls(), ["exit"]);
        assert_eq!(flow.prompts(), [0; 0]);
    }
}

#[test]
fn a_quit_with_unsaved_changes_installs_only_after_quit_anyway() {
    let flow = Flow::new();
    flow.dirty_editor();
    flow.quit();
    assert_eq!((flow.calls(), flow.installs()), (vec!["activate"], vec![]));
    assert_eq!(flow.rig.view()["state"], "ready");
    flow.confirm();
    let editors = Arc::clone(&flow.rig.state().editors);
    set(&flow.shell.at_the_end, move || {
        assert_eq!(editors.request_quit(), QuitDecision::Busy);
    });
    flow.quit();
    assert_eq!(flow.installs(), [AfterInstall::Exit]);
    assert_eq!(flow.calls(), ["activate", "activate", "exit"]);
    assert_eq!(flow.prompts(), [1, 1]);
}

#[test]
fn a_quit_asks_again_about_changes_made_after_the_question() {
    for confirmed_before in [false, true] {
        let flow = Flow::new();
        if confirmed_before {
            flow.dirty_editor();
            flow.confirm();
        }
        set(&flow.judging, flow.becomes_dirty());
        flow.quit();
        if confirmed_before {
            assert_eq!(flow.prompts(), [1, 2]);
            assert_eq!(flow.installs(), [AfterInstall::Exit]);
            assert_eq!(flow.calls().last(), Some(&"exit"));
        } else {
            assert_eq!(flow.prompts(), [1]);
            assert_eq!((flow.calls(), flow.installs()), (vec!["activate"], vec![]));
            flow.assert_app_goes_on("cancelled the second question", "ready");
        }
    }
}

#[test]
fn a_quit_that_meets_a_capture_installs_nothing() {
    let during_prompt = Flow::new();
    during_prompt.dirty_editor();
    during_prompt.confirm();
    let capture = during_prompt.starts_capture();
    set(&during_prompt.prompt.while_open, capture);

    let cancelled = Flow::new();
    cancelled.rig.start_capture();

    for flow in [during_prompt, cancelled] {
        flow.quit();
        assert_eq!(flow.installs(), []);
        assert_eq!(flow.calls().last(), Some(&"exit"));
    }
}

#[test]
fn a_switch_turned_off_before_the_quit_installs_nothing() {
    for switch in [
        SettingsPatch::SetAutoCheck(false),
        SettingsPatch::SetAutoDownload(false),
    ] {
        let case = format!("{switch:?}");
        let flow = Flow::new();
        flow.dirty_editor();
        let settings = Arc::clone(&flow.rig.state().settings);
        let updater = Arc::clone(&flow.rig.state().updater);
        set(&flow.prompt.while_open, move || {
            settings.apply(switch).unwrap();
            updater.follow_switches();
        });
        flow.quit();
        assert_eq!(flow.calls(), ["activate"]);
        flow.confirm();
        flow.quit();
        assert_eq!(flow.installs(), [], "{case}");
        assert_eq!(flow.calls().last(), Some(&"exit"), "{case}");
    }
}

#[test]
fn a_quit_ends_the_app_whatever_happens_to_the_install() {
    let cases: [(&str, Arrange); 4] = [
        ("not replaced", |flow| flow.fail(InstallFailure::Replace)),
        ("no longer writable", |flow| {
            let reason = ManualReason::ReadOnlyVolume;
            *flow.placement.lock().unwrap() = Placement::ManualOnly(reason);
        }),
        ("panic while the folder is checked", |flow| {
            set(&flow.judging, || panic!("planted"));
        }),
        ("panic while the app is replaced", |flow| {
            set(&flow.installer.during, || panic!("planted"));
        }),
    ];
    for (case, arrange) in cases {
        let flow = Flow::new();
        arrange(&flow);
        flow.quit();
        assert_eq!(flow.calls(), ["exit"], "{case}");
        assert_eq!(flow.discards(), 1, "{case}");
        assert!(!flow.rig.state().updater.is_installing(), "{case}");
    }
}

#[test]
fn an_app_whose_exit_work_is_done_ends_also_without_an_installer() {
    type Way = fn(&Flow);
    let ways: [(Way, &str); 2] = [(Flow::restart, "restart"), (Flow::quit, "quit")];
    for (go, way) in ways {
        for panics in [false, true] {
            let flow = Flow::new();
            flow.fail(InstallFailure::InstallerNotStarted);
            let exit_work = Arc::clone(&flow.exit_work);
            set(&flow.installer.during, move || {
                exit_work.run();
                assert!(!panics, "planted");
            });
            go(&flow);
            assert_eq!(flow.calls(), ["exit"], "{way} {panics}");
            assert_eq!(flow.rig.view()["activity"], "installing", "{way}");
            assert_eq!(flow.discards(), 0, "{way} {panics}");
        }
    }
}

#[derive(Clone, Default)]
struct Written(Arc<Mutex<Vec<u8>>>);

impl Write for Written {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn the_exit_work_clears_the_drag_folder_and_closes_the_log_and_leaves_the_rest() {
    let rig = Rig::new(None);
    let drag = rig.state().paths.drag.clone();
    fs::create_dir_all(&drag).unwrap();
    fs::write(drag.join("left over.png"), b"x").unwrap();
    rig.start_capture();
    let frames = rig.state().frames.len();
    assert!(frames > 0);
    let written = Written::default();
    let (mut log, guard) = tracing_appender::non_blocking(written.clone());
    rig.app.manage(LogGuard::new(guard));
    log.write_all(b"before").unwrap();
    let calls = rig.ui.calls().len();

    save_before_installer(rig.app.handle());
    assert_eq!(fs::read_dir(&drag).unwrap().count(), 0);
    assert_eq!(*written.0.lock().unwrap(), b"before");
    log.write_all(b"after").unwrap();
    std::thread::sleep(std::time::Duration::from_millis(50));
    assert_eq!(*written.0.lock().unwrap(), b"before");
    assert_eq!(rig.state().frames.len(), frames);
    assert!(rig.state().driver.is_busy());
    assert_eq!(rig.ui.calls().len(), calls);
    assert!(rig.app.get_webview_window("settings").is_some());
}

#[test]
fn an_end_of_the_app_from_outside_installs_nothing() {
    let flow = Flow::new();
    assert!(may_terminate_with(Some(&flow.rig.state())));
    on_exit(flow.rig.app.handle());
    assert_eq!(flow.installs(), []);
    assert_eq!(flow.rig.view()["state"], "ready");
}
