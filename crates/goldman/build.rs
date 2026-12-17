//! With the `ui` feature, Tauri's build step: it reads `tauri.conf.json` and
//! `capabilities/`, and on Windows embeds the icon and the manifest the `WebView2` runtime needs.

fn main() {
    #[cfg(feature = "ui")]
    tauri_build::build();
}
