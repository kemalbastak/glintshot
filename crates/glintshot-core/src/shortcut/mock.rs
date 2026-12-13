use std::sync::{Mutex, MutexGuard, PoisonError};

use super::{
    Accelerator, HotkeyError, ShortcutId, ShortcutRegistrar, UnavailableReason, plugin_string,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegistrarCall {
    Register(ShortcutId, String),
    Unregister(ShortcutId, String),
    UnregisterAll,
}

#[derive(Debug, Default)]
struct RegistrarState {
    registered: Vec<(ShortcutId, Accelerator)>,
    calls: Vec<RegistrarCall>,
    fail: Option<UnavailableReason>,
    failing_ids: Vec<ShortcutId>,
    failing_combos: Vec<String>,
    failing_unregister: bool,
}

impl RegistrarState {
    fn holds(&self, accel: &Accelerator) -> bool {
        self.registered.iter().any(|(_, held)| held == accel)
    }
}

#[derive(Debug, Default)]
pub struct MockRegistrar {
    state: Mutex<RegistrarState>,
}

fn unavailable(accel: &Accelerator, reason: UnavailableReason) -> HotkeyError {
    HotkeyError::Unavailable {
        shortcut: plugin_string(accel),
        reason,
    }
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

    pub fn set_failing_combos(&self, combos: &[&str]) {
        self.lock().failing_combos = combos.iter().map(|combo| (*combo).to_owned()).collect();
    }

    pub fn set_failing_unregister(&self, failing: bool) {
        self.lock().failing_unregister = failing;
    }

    pub fn registered(&self) -> Vec<(ShortcutId, Accelerator)> {
        self.lock().registered.clone()
    }

    pub fn calls(&self) -> Vec<RegistrarCall> {
        self.lock().calls.clone()
    }

    pub fn clear_calls(&self) {
        self.lock().calls.clear();
    }

    pub fn unregister_calls(&self) -> usize {
        self.lock()
            .calls
            .iter()
            .filter(|call| **call == RegistrarCall::UnregisterAll)
            .count()
    }

    fn lock(&self) -> MutexGuard<'_, RegistrarState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl ShortcutRegistrar for MockRegistrar {
    fn register(&self, id: ShortcutId, accel: &Accelerator) -> Result<(), HotkeyError> {
        let mut state = self.lock();
        let combo = plugin_string(accel);
        state.calls.push(RegistrarCall::Register(id, combo.clone()));
        let scripted = state.failing_ids.contains(&id) || state.failing_combos.contains(&combo);
        let scripted = scripted.then_some(UnavailableReason::RegistrationFailed);
        if let Some(reason) = state.fail.or(scripted) {
            return Err(unavailable(accel, reason));
        }
        if state.holds(accel) {
            return Err(unavailable(accel, UnavailableReason::RegistrationFailed));
        }
        state.registered.push((id, *accel));
        Ok(())
    }

    fn unregister(&self, id: ShortcutId, accel: &Accelerator) -> Result<(), HotkeyError> {
        let mut state = self.lock();
        state
            .calls
            .push(RegistrarCall::Unregister(id, plugin_string(accel)));
        if state.failing_unregister || !state.holds(accel) {
            return Err(unavailable(accel, UnavailableReason::RegistrationFailed));
        }
        state.registered.retain(|(_, held)| held != accel);
        Ok(())
    }

    fn unregister_all(&self) -> Result<(), HotkeyError> {
        let mut state = self.lock();
        state.calls.push(RegistrarCall::UnregisterAll);
        state.registered.clear();
        Ok(())
    }
}
