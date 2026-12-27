//! The desktop app (`goldman ui`, feature `ui`): a Tauri v2 window over the API.
//!
//! The frontend is plain HTML, CSS, and JavaScript in `crates/goldman/ui/`, embedded
//! in the binary, with Basecoat and Chart.js vendored beside it. It never touches the
//! network: it calls the Tauri commands in [`app`], which go through [`bridge::Bridge`]
//! (the pinned API client and the client's files), and hears the server's events,
//! which [`app`] forwards from the event stream.
//!
//! - [`bridge`]: what the webview can ask for, testable without a window.
//! - [`link`]: Plaid Link's session, for the Link window.
//! - [`keys`]: the commands the UI offers, their default keys, `keybindings.toml`.
//! - [`session`]: how long the app has been connected.
//! - [`app`]: the Tauri side: commands, the window, the event stream.
//! - `console` (Windows): closes the console window Explorer opens for the app.

mod app;
pub mod bridge;
#[cfg(windows)]
mod console;
pub mod keys;
pub mod link;
pub mod session;

pub use app::run;
