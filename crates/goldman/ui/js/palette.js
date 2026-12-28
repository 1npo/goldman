// The command palette (Ctrl+K): every command the app offers, searchable by title,
// with its keys. The commands of the page on screen come first, in a group of their own;
// the ones that work everywhere follow. Basecoat's command component handles the arrow
// keys and Enter; the filtering is ours, so that every word typed must match.

import { $, $$, html, raw, render, escape } from "./dom.js";
import { keysMarkup } from "./keys.js";
import { glideTo, stopGlide } from "./glide.js";

export class Palette {
  /**
   * commands(): [{id, title, scope, keys: [...]}] runnable now; page(): the title of the page
   * on screen; run(id) runs one; toggleKeys(): the keys that open and close the palette.
   */
  constructor({ commands, page, run, toggleKeys }) {
    this.commands = commands;
    this.page = page;
    this.run = run;
    this.toggleKeys = toggleKeys;
    this.dialog = $("#palette");
    this.input = $("#palette-input");
    this.list = $("#palette-list");
    this.input.addEventListener("input", () => this.fill());
    this.input.addEventListener("keydown", (event) => {
      const by = { PageUp: -1, PageDown: 1 }[event.key];
      if (!by || event.ctrlKey || event.altKey || event.shiftKey || event.metaKey) return;
      event.preventDefault();
      this.turnPage(by);
    });
    this.list.addEventListener("click", (event) => {
      const option = event.target.closest("[role=option]");
      if (!option) return;
      this.dialog.close();
      this.run(option.dataset.command);
    });
    // A click on the backdrop closes it.
    this.dialog.addEventListener("click", (event) => {
      if (event.target === this.dialog) this.dialog.close();
    });
  }

  toggle() {
    if (this.dialog.open) {
      this.dialog.close();
      return;
    }
    this.input.value = "";
    stopGlide(this.list);
    this.fill();
    this.hints();
    this.dialog.showModal();
    this.list.scrollTop = 0;
    this.input.focus();
  }

  /** Moves the selection a list's height down (`by` 1) or up (-1), stopping at the ends. */
  turnPage(by) {
    const options = $$("[role=option]", this.list);
    if (!options.length) return;
    const at = Math.max(options.findIndex((o) => o.classList.contains("active")), 0);
    // One row of the last page stays in view.
    const rows = Math.max(Math.floor(this.list.clientHeight / options[0].offsetHeight) - 1, 1);
    const to = Math.min(Math.max(at + by * rows, 0), options.length - 1);
    // The selection is Basecoat's, which takes it from the pointer: tell it the pointer is there.
    options[to].dispatchEvent(new MouseEvent("mousemove", { bubbles: true }));
    // Just into view, or to the very top: the first group's heading too.
    const list = this.list.getBoundingClientRect();
    const row = options[to].getBoundingClientRect();
    const above = row.top - list.top;
    const below = row.bottom - list.bottom;
    const move = above < 0 ? above : Math.max(below, 0);
    glideTo(this.list, to === 0 ? 0 : this.list.scrollTop + move);
  }

  /** The keys that work in the palette itself. */
  hints() {
    const toggle = this.toggleKeys();
    const hint = (keys, what) => html`<span>${keys.map((k) => html`<kbd class="kbd">${k}</kbd>`)} ${what}</span>`;
    render($("#palette-hints"), html`
      ${hint(["↑", "↓"], "move")}
      ${hint(["PageUp", "PageDown"], "page")}
      ${hint(["Home", "End"], "first, last")}
      ${hint(["Enter"], "run")}
      ${hint(["ESC", ...(toggle ? [toggle] : [])], "close")}`);
  }

  fill() {
    const words = this.input.value.toLowerCase().split(/\s+/).filter(Boolean);
    const matches = this.commands().filter((c) => {
      const text = `${c.title} ${c.id}`.toLowerCase();
      return words.every((w) => text.includes(w));
    });
    const page = this.page();
    let n = 0;
    const group = (key, heading, commands, title) => (commands.length ? html`
      <div role="group" aria-labelledby="palette-${key}" data-group="${key}">
        <div role="heading" id="palette-${key}">${heading}</div>
        ${commands.map((c) => html`<div role="option" id="palette-${n++}" data-command="${c.id}">
          <span>${title(c)}</span>
          ${c.keys.length ? html`<span data-shortcut>${raw(keysMarkup(c.keys[0], escape))}</span>` : ""}
        </div>`)}
      </div>` : "");
    // Under the page's name, its commands don't repeat it ("Budgets: next month").
    const short = (c) => {
      const text = c.title.startsWith(`${page}: `) ? c.title.slice(page.length + 2) : c.title;
      return `${text[0].toUpperCase()}${text.slice(1)}`;
    };
    render(this.list, html`${group("page", `On this page: ${page}`, matches.filter((c) => c.scope !== "global"), short)}${
      group("global", "Everywhere", matches.filter((c) => c.scope === "global"), (c) => c.title)}`);
    this.dialog.querySelector(".command").refresh?.();
  }
}
