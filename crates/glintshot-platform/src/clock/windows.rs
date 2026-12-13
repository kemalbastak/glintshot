use glintshot_core::clock::LocalDateTime;
use glintshot_core::errors::PlatformError;
use windows::Win32::System::SystemInformation::GetLocalTime;

use super::local_from_parts;

pub(crate) fn local_now() -> Result<LocalDateTime, PlatformError> {
    let now = unsafe { GetLocalTime() };
    let parts = [
        now.wYear,
        now.wMonth,
        now.wDay,
        now.wHour,
        now.wMinute,
        now.wSecond,
    ];
    local_from_parts(parts.map(|part| part as isize))
}
