use std::sync::{Mutex, MutexGuard, PoisonError};

use super::{
    Accelerator, HotkeyError, ShortcutId, ShortcutRegistrar, UnavailableReason, plugin_string,
};

#[derive(Debug, Default)]
struct RegistrarState {
    registered: Vec<(ShortcutId, Accelerator)>,
    fail: Option<UnavailableReason>,
    failing_ids: Vec<ShortcutId>,
    unregister_calls: u32,
}

#[derive(Debug, Default)]
pub struct MockRegistrar {
    state: Mutex<RegistrarState>,
}

impl MockRegistrar {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn failing(reason: UnavailableReason) -> Self {
        let reg = Self::new();
        reg.set_fail(Some(reason));
        reg
    }

    pub fn failing_only(ids: &[ShortcutId]) -> Self {
        let reg = Self::new();
        reg.lock().failing_ids = ids.to_vec();
        reg
    }

    pub fn set_fail(&self, reason: Option<UnavailableReason>) {
        self.lock().fail = reason;
    }

    pub fn registered(&self) -> Vec<(ShortcutId, Accelerator)> {
        self.lock().registered.clone()
    }

    pub fn unregister_calls(&self) -> u32 {
        self.lock().unregister_calls
    }

    fn lock(&self) -> MutexGuard<'_, RegistrarState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl ShortcutRegistrar for MockRegistrar {
    fn register(&self, id: ShortcutId, accel: &Accelerator) -> Result<(), HotkeyError> {
        let mut state = self.lock();
        let scripted = state
            .failing_ids
            .contains(&id)
            .then_some(UnavailableReason::RegistrationFailed);
        if let Some(reason) = state.fail.or(scripted) {
            return Err(HotkeyError::Unavailable {
                shortcut: plugin_string(accel),
                reason,
            });
        }
        state.registered.push((id, *accel));
        Ok(())
    }

    fn unregister_all(&self) -> Result<(), HotkeyError> {
        let mut state = self.lock();
        state.registered.clear();
        state.unregister_calls += 1;
        Ok(())
    }
}
