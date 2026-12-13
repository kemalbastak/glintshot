use std::ffi::OsStr;

pub const NAME: &str = "drag_session_starts";
pub const VARIABLE: &str = "GLINTSHOT_REAL_DRAG";

pub fn is_asked_for(args: &[String], opt_in: Option<&OsStr>) -> bool {
    let mut filters = args.iter().filter(|arg| !arg.starts_with('-')).peekable();
    let has = |flag| args.iter().any(|arg| arg == flag);
    opt_in.is_some_and(|value| value == "1")
        && has("--ignored")
        && !has("--list")
        && (filters.peek().is_none() || filters.any(|filter| NAME.contains(filter.as_str())))
}
