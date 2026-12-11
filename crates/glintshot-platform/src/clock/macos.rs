use glintshot_core::clock::LocalDateTime;
use glintshot_core::errors::PlatformError;
use objc2_foundation::{NSCalendar, NSCalendarIdentifierGregorian, NSCalendarUnit, NSDate};

use super::local_from_parts;

pub(crate) fn local_now() -> Result<LocalDateTime, PlatformError> {
    let calendar = NSCalendar::calendarWithIdentifier(unsafe { NSCalendarIdentifierGregorian })
        .ok_or(PlatformError::Unavailable {
            operation: "local_now",
        })?;
    let units = NSCalendarUnit::Year
        | NSCalendarUnit::Month
        | NSCalendarUnit::Day
        | NSCalendarUnit::Hour
        | NSCalendarUnit::Minute
        | NSCalendarUnit::Second;
    let parts = calendar.components_fromDate(units, &NSDate::now());
    local_from_parts([
        parts.year(),
        parts.month(),
        parts.day(),
        parts.hour(),
        parts.minute(),
        parts.second(),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_now_reads_a_plausible_calendar_date() {
        let now = local_now().unwrap();
        assert!(now.year >= 2026, "{now:?}");
        assert!((1..=12).contains(&now.month));
    }
}
