use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

use block2::RcBlock;
use glintshot_core::errors::PlatformError;
use glintshot_core::system::{SessionState, SystemEvent, SystemEventSink, SystemEvents};
use objc2_app_kit::{NSWorkspace, NSWorkspaceDidWakeNotification};
use objc2_core_foundation::{CFBoolean, CFString, CFType};
use objc2_core_graphics::{
    CGDisplayChangeSummaryFlags, CGDisplayRegisterReconfigurationCallback, CGError,
    CGSessionCopyCurrentDictionary,
};
use objc2_foundation::{
    NSDistributedNotificationCenter, NSNotification, NSNotificationCenter, NSString,
};

use super::{
    SESSION_NOTIFICATIONS, SinkList, session_code, session_event_for, session_from,
    session_from_code,
};

const ON_CONSOLE_KEY: &str = "kCGSSessionOnConsoleKey";
const SCREEN_LOCKED_KEY: &str = "CGSSessionScreenIsLocked";

struct Shared {
    sinks: SinkList,
    notified: AtomicU8,
}

impl Shared {
    fn notify_session(&self, state: SessionState) {
        self.notified.store(session_code(state), Ordering::Release);
        self.sinks.broadcast(SystemEvent::Session(state));
    }
}

pub struct MacSystemEvents {
    shared: Arc<Shared>,
    registered: AtomicBool,
}

impl MacSystemEvents {
    pub fn new() -> Self {
        Self {
            shared: Arc::new(Shared {
                sinks: SinkList::default(),
                notified: AtomicU8::new(session_code(SessionState::Active)),
            }),
            registered: AtomicBool::new(false),
        }
    }
}

impl Default for MacSystemEvents {
    fn default() -> Self {
        Self::new()
    }
}

unsafe extern "C-unwind" fn display_reconfigured(
    _display: u32,
    flags: CGDisplayChangeSummaryFlags,
    user_info: *mut c_void,
) {
    if flags.contains(CGDisplayChangeSummaryFlags::BeginConfigurationFlag) || user_info.is_null() {
        return;
    }
    let shared = unsafe { &*user_info.cast_const().cast::<Shared>() };
    shared.sinks.broadcast(SystemEvent::DisplaysChanged);
}

fn observe(center: &NSNotificationCenter, name: &NSString, handler: impl Fn() + 'static) {
    let block = RcBlock::new(move |_note: NonNull<NSNotification>| handler());
    let token = unsafe {
        center.addObserverForName_object_queue_usingBlock(Some(name), None, None, &block)
    };
    std::mem::forget(token);
}

fn register(shared: &Arc<Shared>) -> Result<(), PlatformError> {
    let user_info = Arc::into_raw(Arc::clone(shared));
    let status = unsafe {
        CGDisplayRegisterReconfigurationCallback(
            Some(display_reconfigured),
            user_info.cast_mut().cast(),
        )
    };
    if status != CGError::Success {
        drop(unsafe { Arc::from_raw(user_info) });
        return Err(PlatformError::Os {
            operation: "display_reconfiguration_callback",
            code: i64::from(status.0),
        });
    }

    let wake = Arc::clone(shared);
    observe(
        &NSWorkspace::sharedWorkspace().notificationCenter(),
        unsafe { NSWorkspaceDidWakeNotification },
        move || wake.sinks.broadcast(SystemEvent::DidWake),
    );

    let distributed = NSDistributedNotificationCenter::defaultCenter();
    for name in SESSION_NOTIFICATIONS {
        let Some(state) = session_event_for(name) else {
            continue;
        };
        let session = Arc::clone(shared);
        observe(&distributed, &NSString::from_str(name), move || {
            session.notify_session(state);
        });
    }
    Ok(())
}

fn session_flags() -> (Option<bool>, Option<bool>) {
    let Some(dictionary) = CGSessionCopyCurrentDictionary() else {
        return (None, None);
    };
    let dictionary = unsafe { dictionary.cast_unchecked::<CFString, CFType>() };
    let flag = |key: &'static str| {
        dictionary
            .get(&CFString::from_static_str(key))
            .and_then(|value| value.downcast_ref::<CFBoolean>().map(CFBoolean::as_bool))
    };
    (flag(ON_CONSOLE_KEY), flag(SCREEN_LOCKED_KEY))
}

impl SystemEvents for MacSystemEvents {
    fn session_state(&self) -> SessionState {
        let (on_console, screen_locked) = session_flags();
        session_from(
            on_console,
            screen_locked,
            session_from_code(self.shared.notified.load(Ordering::Acquire)),
        )
    }

    fn subscribe(&self, sink: SystemEventSink) -> Result<(), PlatformError> {
        self.shared.sinks.add(sink)?;
        if self.registered.swap(true, Ordering::AcqRel) {
            return Ok(());
        }
        register(&self.shared).inspect_err(|_| self.registered.store(false, Ordering::Release))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_state_is_active_in_a_logged_in_test_session() {
        let (on_console, _) = session_flags();
        let state = MacSystemEvents::new().session_state();
        if on_console == Some(true) {
            assert_ne!(state, SessionState::Inactive);
        }
    }
}
