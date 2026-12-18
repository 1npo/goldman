// Freezes Object.prototype before any other script runs, so no script can pollute it.
// Tauri's own `freezePrototype` would do this in every window, but Plaid's script in
// the Link window (link.html) fails with it, so tauri.conf.json leaves it off and the
// main window (index.html) loads this first instead.
Object.freeze(Object.prototype);
