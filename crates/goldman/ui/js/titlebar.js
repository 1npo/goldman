// The window's buttons. The main window has no title bar of the system's: the sidebar's
// header and the page's title are what drag it (`data-tauri-drag-region` in index.html),
// and minimize, maximize, and close sit in its top right corner. A module of its own, so
// the window can still be closed if the rest of the page fails to start.
//
// The buttons look like the system's own: Windows' on Windows, and on Linux arrows with
// round highlights (app.css, by `data-platform`).

import { icon } from "./icons.js";

const win = window.__TAURI__.window.getCurrentWindow();
const [minimize, maximize, close] = ["minimize", "maximize", "close"]
  .map((name) => document.getElementById(`window-${name}`));

const windows = navigator.userAgent.includes("Windows");
document.body.dataset.platform = windows ? "windows" : "linux";
const glyphs = windows
  ? { minimize: "minus", maximize: "square", restore: "copy" }
  : { minimize: "chevron-down", maximize: "chevron-up", restore: "diamond" };

minimize.innerHTML = icon(glyphs.minimize);
close.innerHTML = icon("x");
minimize.addEventListener("click", () => win.minimize());
maximize.addEventListener("click", () => win.toggleMaximize());
close.addEventListener("click", () => win.close());
// A click does not take the keyboard focus from the view.
for (const button of [minimize, maximize, close]) button.addEventListener("mousedown", (e) => e.preventDefault());

/** The middle button says what it will do: maximize, or restore. */
async function showMaximized() {
  const maximized = await win.isMaximized();
  const label = maximized ? "Restore" : "Maximize";
  if (maximize.firstChild && maximize.getAttribute("aria-label") === label) return;
  maximize.setAttribute("aria-label", label);
  maximize.innerHTML = icon(maximized ? glyphs.restore : glyphs.maximize);
}

// Maximizing also comes from dragging and double-clicking, so it is read after any resize.
window.addEventListener("resize", showMaximized);
showMaximized();
