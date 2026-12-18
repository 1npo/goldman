//! The console window of a Windows start from Explorer.
//!
//! `goldman.exe` is a console program, because it is the CLI too, so Windows gives it
//! a console window when it starts without one: double-clicked in Explorer, or from a
//! shortcut. The app has no use for that window. When goldman is the only process
//! attached to its console, the console is its own and it lets go of it, which closes
//! the window. Started from a terminal, the console is shared and stays.

use windows_sys::Win32::System::Console::{FreeConsole, GetConsoleProcessList};

/// Closes the console window if this process is the only one using it.
// The only unsafe code in goldman: two Win32 calls with no Rust wrapper.
#[allow(unsafe_code)]
pub(super) fn close_own_console() {
    let mut processes = [0u32; 2];
    // SAFETY: the buffer holds `processes.len()` u32s, which is the count passed in;
    // the call writes at most that many and returns how many processes share the console.
    let sharing = unsafe { GetConsoleProcessList(processes.as_mut_ptr(), 2) };
    if sharing == 1 {
        // SAFETY: no arguments. Afterwards the standard handles are invalid; Rust's
        // standard library discards what is written to them, so log lines go nowhere,
        // as they would with no one to read the window anyway.
        unsafe { FreeConsole() };
    }
}
