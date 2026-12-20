// Small persistent preferences (the sidebar's state; later column order and widths):
// a thin wrapper over localStorage, which the webview keeps per app. Keys are
// namespaced goldman.ui.*. Nothing here touches the Rust side, and a webview that
// refuses storage just forgets: every read has a default.

const PREFIX = "goldman.ui.";

/** The value saved under `key`, or `fallback` when there is none or it is unreadable. */
export function getPref(key, fallback) {
  try {
    const text = localStorage.getItem(PREFIX + key);
    return text === null ? fallback : JSON.parse(text);
  } catch {
    return fallback;
  }
}

/** Saves `value` (anything JSON holds) under `key`. */
export function setPref(key, value) {
  try {
    localStorage.setItem(PREFIX + key, JSON.stringify(value));
  } catch {
    // Not saved; the preference lasts until the app closes.
  }
}
