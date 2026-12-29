//! Opening a web page in the system's browser.

use std::io;
use std::process::{Command, Stdio};

/// Opens `url` in the default browser, without waiting for it. Give it only addresses
/// this program made or got from the server, never one a page chose.
pub fn open(url: &str) -> io::Result<()> {
    // Not `cmd /C start`, which flashes a console window from the desktop app and reads
    // `&` in an address as the start of another command.
    let mut command = if cfg!(windows) {
        let mut c = Command::new("rundll32");
        c.arg("url.dll,FileProtocolHandler");
        c
    } else {
        Command::new("xdg-open")
    };
    let mut child = command
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    // Collected when it ends, or it stays a zombie as long as this process runs.
    std::thread::spawn(move || child.wait());
    Ok(())
}
