//! With the `ui` feature, Tauri's build step: it reads `tauri.conf.json` and
//! `capabilities/`, and on Windows embeds the icon and the manifest the `WebView2` runtime needs.
//!
//! Every command the app registers is listed here, so that none is allowed by default:
//! each window's capability grants its own (`allow-<command>`).

#[cfg(feature = "ui")]
const COMMANDS: &[&str] = &[
    "state",
    "details",
    "follow_log",
    "browse",
    "probe",
    "connect",
    "call",
    "set_theme",
    "set_auto_hours",
    "keybindings",
    "bind",
    "reset_keys",
    "connection",
    "ready",
    "quit",
    "log",
    "open_link",
    "link_start",
    "link_succeeded",
    "link_choose",
    "link_exited",
];

fn main() {
    #[cfg(feature = "ui")]
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .app_manifest(tauri_build::AppManifest::new().commands(COMMANDS)),
    )
    .expect("Tauri's build step failed");
}
