use std::ffi::OsStr;

#[path = "drag_session/opt_in.rs"]
mod opt_in;

use opt_in::{NAME, VARIABLE, is_asked_for};

fn asks(args: &[&str], opt_in: Option<&str>) -> bool {
    let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
    is_asked_for(&args, opt_in.map(OsStr::new))
}

#[test]
fn a_run_of_all_ignored_tests_does_not_start_a_drag() {
    for opt_in in [None, Some(""), Some("0"), Some("true")] {
        for args in [&["--ignored"][..], &["--ignored", NAME]] {
            assert!(!asks(args, opt_in), "{args:?} {opt_in:?}");
        }
    }
}

#[test]
fn a_drag_starts_only_when_the_variable_and_the_arguments_ask_for_it() {
    assert_eq!(VARIABLE, "GLINTSHOT_REAL_DRAG");
    for args in [&["--ignored"][..], &["--ignored", "drag_session"]] {
        assert!(asks(args, Some("1")), "{args:?}");
    }
    for args in [
        &[][..],
        &[NAME],
        &["--ignored", "--list"],
        &["--ignored", "s1_capture"],
    ] {
        assert!(!asks(args, Some("1")), "{args:?}");
    }
}
