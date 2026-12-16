#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::env;
use std::process::ExitCode;

use glintshot_platform::ocr::{SystemOcr, is_child_call, run_child};

fn main() -> ExitCode {
    if is_child_call(env::args_os().skip(1)) {
        return run_child(&SystemOcr);
    }
    match glintshot_app::run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!(code = "run_failed", error = %error);
            ExitCode::FAILURE
        }
    }
}
