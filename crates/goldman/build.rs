//! With the `ui` feature, Tauri's build step: it reads `tauri.conf.json` and
//! `capabilities/`, and on Windows embeds the icon and the manifest the `WebView2` runtime needs.
//!
//! Every command the app registers is listed here, so that none is allowed by default:
//! each window's capability grants its own (`allow-<command>`).

use std::path::Path;
use std::process::Command;

#[cfg(feature = "ui")]
const COMMANDS: &[&str] = &[
    "state",
    "details",
    "follow_log",
    "browse",
    "probe",
    "connect",
    "disconnect",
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
    "open_repository",
    "link_start",
    "link_succeeded",
    "link_choose",
    "link_exited",
];

/// What `git` prints for `args`, or nothing when it can't say.
fn git(args: &[&str]) -> Option<String> {
    let output = Command::new("git").args(args).output().ok()?;
    let text = String::from_utf8(output.stdout).ok()?.trim().to_owned();
    (output.status.success() && !text.is_empty()).then_some(text)
}

/// `GOLDMAN_BUILD`, for About: the commit this is built from, or `unknown` without one, as
/// from a source archive or crates.io.
fn build_commit() {
    // Only this repository's own: a package unpacked inside another one is not of its commit.
    let commit = Path::new("../../.git")
        .exists()
        .then(|| git(&["rev-parse", "--short", "HEAD"]))
        .flatten();
    if commit.is_some() {
        // A new commit or another branch changes one of these.
        let branch = git(&["symbolic-ref", "-q", "HEAD"]);
        for name in ["HEAD", "packed-refs"].into_iter().chain(branch.as_deref()) {
            if let Some(path) = git(&["rev-parse", "--git-path", name])
                && Path::new(&path).exists()
            {
                println!("cargo::rerun-if-changed={path}");
            }
        }
    }
    println!(
        "cargo::rustc-env=GOLDMAN_BUILD={}",
        commit.as_deref().unwrap_or("unknown")
    );
}

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    build_commit();

    #[cfg(feature = "ui")]
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .app_manifest(tauri_build::AppManifest::new().commands(COMMANDS)),
    )
    .expect("Tauri's build step failed");
}
