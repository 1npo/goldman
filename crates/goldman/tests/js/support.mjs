// What the UI's modules expect of the machine and the webview, pinned, so a test reads the
// same everywhere. A test file imports this before any module of the UI.

// Not UTC, so that a civil day formatted in local time shows up as the day before.
process.env.TZ = "America/New_York";

// The UI formats in the webview's locale (`undefined`); here that is en-US.
for (const name of ["DateTimeFormat", "NumberFormat"]) {
  const Real = Intl[name];
  Intl[name] = class extends Real {
    constructor(locales, options) {
      super(locales ?? "en-US", options);
    }
  };
}
// eslint-disable-next-line no-extend-native
Number.prototype.toLocaleString = function toLocaleString(locales, options) {
  return new Intl.NumberFormat(locales, options).format(Number(this));
};

// What tauri.js and theme.js reach for as they load. No test calls the server.
const listener = () => {};
globalThis.window = {
  addEventListener: listener,
  matchMedia: () => ({ matches: false, addEventListener: listener }),
};
globalThis.document = { addEventListener: listener };
globalThis.matchMedia = globalThis.window.matchMedia;

/** The UI's scripts. */
export const UI = new URL("../../ui/js/", import.meta.url);
