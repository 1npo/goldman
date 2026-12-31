// The Rust side, through Tauri's IPC: the only way this page reaches anything. The
// device token and the network stay in Rust; see src/ui/bridge.rs.

const tauri = window.__TAURI__;

/**
 * Calls a Tauri command; rejects with the bridge's error ({kind, message, status, code}).
 * `args` may be a Uint8Array, sent as raw bytes, with `options.headers` beside it.
 */
export function invoke(command, args = {}, options) {
  return tauri.core.invoke(command, args, options).catch((error) => {
    throw typeof error === "object" && error ? error : { kind: "unreachable", message: String(error) };
  });
}

/** Listens for an event from the Rust side; returns a function that stops listening. */
export function listen(event, handler) {
  return tauri.event.listen(event, (e) => handler(e.payload));
}

const noticeHandlers = new Set();

/**
 * Hears the notes each answer carries (a different version, a server warning), or
 * null when an answer carries none: every answer repeats them while they hold.
 */
export function onNotice(handler) {
  noticeHandlers.add(handler);
}

/** The JSON of an answer from the server, its note passed on. */
export function heard(answer) {
  for (const handler of noticeHandlers) handler(answer.notice ?? null);
  return answer.data;
}

/** One API call: `api("GET", "/budgets?kind=month")`. Resolves with the JSON. */
export async function api(method, path, body = null) {
  return heard(await invoke("call", { method, path, body }));
}

// The page's own failures go to the app's log (stderr), where a bug report can find them.
window.addEventListener("error", (e) => {
  tauri.core.invoke("log", { level: "error", message: `${e.message} (${e.filename}:${e.lineno})` });
});
window.addEventListener("unhandledrejection", (e) => {
  const reason = e.reason?.message ?? JSON.stringify(e.reason);
  tauri.core.invoke("log", { level: "error", message: `unhandled: ${reason}` });
});
// What the CSP refused, which the page otherwise never hears about.
document.addEventListener("securitypolicyviolation", (e) => {
  tauri.core.invoke("log", { level: "warn", message: `CSP refused ${e.blockedURI || "inline code"} (${e.effectiveDirective})` });
});
