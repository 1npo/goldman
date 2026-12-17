//! `goldman ui`, and bare `goldman`, which opens the app where there is a display.

use super::Machine;

#[test]
fn ui_opens_the_app_with_the_config_given() {
    let machine = Machine::new();
    let run = machine.run(&["--config", "/elsewhere/config.toml", "ui"]);
    assert_eq!((run.code, run.stderr.as_str()), (0, ""));
    assert_eq!(
        *machine.host.uis.lock().unwrap(),
        [Some(std::path::PathBuf::from("/elsewhere/config.toml"))]
    );
}

#[test]
fn bare_goldman_opens_the_app_on_a_display() {
    let mut machine = Machine::new();
    machine.env.set("WAYLAND_DISPLAY", "wayland-1");
    let run = machine.run(&[]);
    assert_eq!((run.code, run.stdout.as_str()), (0, ""));
    assert_eq!(*machine.host.uis.lock().unwrap(), [None]);
}

// Windows always has a display.
#[cfg(not(windows))]
#[test]
fn bare_goldman_prints_help_without_a_display() {
    let mut machine = Machine::new();
    machine.env.set("DISPLAY", "");
    let run = machine.run(&[]);
    assert_eq!(run.code, 0);
    assert!(run.stdout.contains("Usage: goldman"), "{}", run.stdout);
    assert!(machine.host.uis.lock().unwrap().is_empty());
}
