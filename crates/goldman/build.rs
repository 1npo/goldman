//! Records the commit, and copies in the license and the changelog that About shows.
//!
//! With the `ui` feature, Tauri's build step: it reads `tauri.conf.json` and
//! `capabilities/`, and on Windows embeds the icon and the manifest the `WebView2` runtime needs.
//!
//! Every command the app registers is listed here, so that none is allowed by default:
//! each window's capability grants its own (`allow-<command>`).

use std::fs;
use std::path::{Path, PathBuf};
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
    "documents",
    "link_start",
    "link_succeeded",
    "link_choose",
    "link_exited",
    "amazon_read",
    "amazon_read_dropped",
    "amazon_import",
    "amazon_discard",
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

/// `LICENSE` and `CHANGELOG.md`, for About, copied to `OUT_DIR`. In the package they are
/// files; in the repository they are links to the root's, which a checkout that makes no
/// symbolic links (Windows, by default) holds as a file naming its target.
fn documents() {
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"));
    for name in ["LICENSE", "CHANGELOG.md"] {
        let root = format!("../../{name}");
        let unmade = fs::read_to_string(name).is_ok_and(|text| text.trim() == root);
        let source = if unmade { root.as_str() } else { name };
        println!("cargo::rerun-if-changed={name}");
        println!("cargo::rerun-if-changed={source}");
        fs::copy(source, out.join(name))
            .unwrap_or_else(|e| panic!("cannot copy {source}, which About shows: {e}"));
    }
}

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    build_commit();
    documents();

    #[cfg(feature = "ui")]
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .app_manifest(tauri_build::AppManifest::new().commands(COMMANDS)),
    )
    .expect("Tauri's build step failed");
}
