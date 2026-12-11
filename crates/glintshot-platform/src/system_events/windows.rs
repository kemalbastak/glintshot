use glintshot_core::errors::PlatformError;
use glintshot_core::system::{SessionState, SystemEventSink, SystemEvents};

#[derive(Debug, Default, Clone, Copy)]
pub struct UnsupportedSystemEvents;

impl SystemEvents for UnsupportedSystemEvents {
    fn session_state(&self) -> SessionState {
        SessionState::Active
    }

    fn subscribe(&self, _sink: SystemEventSink) -> Result<(), PlatformError> {
        Err(PlatformError::Unsupported {
            operation: "system_events_subscribe",
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    #[test]
    fn session_is_active_and_subscribe_is_unsupported() {
        assert_eq!(
            UnsupportedSystemEvents.session_state(),
            SessionState::Active
        );
        assert_eq!(
            UnsupportedSystemEvents.subscribe(Arc::new(|_| {})),
            Err(PlatformError::Unsupported {
                operation: "system_events_subscribe"
            })
        );
    }
}
