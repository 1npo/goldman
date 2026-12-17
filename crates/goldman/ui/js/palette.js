// The command palette (Ctrl+K): every command the app offers, searchable by title,
// with its keys. Basecoat's command component handles the arrow keys and Enter; the
// filtering is ours, so that every word typed must match.

import { $, escape } from "./dom.js";
import { keysMarkup } from "./keys.js";

export class Palette {
  /** commands(): [{id, title, keys: [...]}] runnable now; run(id) runs one. */
  constructor({ commands, run }) {
    this.commands = commands;
    this.run = run;
    this.dialog = $("#palette");
    this.input = $("#palette-input");
    this.list = $("#palette-list");
    this.input.addEventListener("input", () => this.fill());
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
    this.fill();
    this.dialog.showModal();
    this.input.focus();
  }

  fill() {
    const words = this.input.value.toLowerCase().split(/\s+/).filter(Boolean);
    const matches = this.commands().filter((c) => {
      const text = `${c.title} ${c.id}`.toLowerCase();
      return words.every((w) => text.includes(w));
    });
    this.list.innerHTML = matches.map((c, i) => `
      <div role="option" id="palette-${i}" data-command="${escape(c.id)}">
        <span>${escape(c.title)}</span>
        ${c.keys.length ? `<span data-shortcut>${keysMarkup(c.keys[0], escape)}</span>` : ""}
      </div>`).join("");
    this.dialog.querySelector(".command").refresh?.();
  }
}
