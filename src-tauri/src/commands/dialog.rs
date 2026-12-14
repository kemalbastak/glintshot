use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::CommandResult;
use crate::app_state::AppFlags;
use crate::error::CommandError;

type DialogFlag = fn(&AppFlags) -> &AtomicBool;

pub(super) struct OpenDialog {
    flags: Arc<AppFlags>,
    flag: DialogFlag,
}

impl OpenDialog {
    pub(super) fn claim(flags: &Arc<AppFlags>, flag: DialogFlag) -> CommandResult<Self> {
        if flag(flags).swap(true, Ordering::SeqCst) {
            return Err(CommandError::invalid_input());
        }
        Ok(Self {
            flags: Arc::clone(flags),
            flag,
        })
    }
}

impl Drop for OpenDialog {
    fn drop(&mut self) {
        (self.flag)(&self.flags).store(false, Ordering::SeqCst);
    }
}
