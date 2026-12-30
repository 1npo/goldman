// The Transactions view's Actions menu, under its button. The first item has the focus:
// the arrows, Home, and End move, Enter or a click runs, and Escape, Tab, or a click
// outside closes it. It only closes: the checked rows stay as they are.

import { $, $$, escape, html, raw, render } from "../dom.js";
import { icon } from "../icons.js";
import { keysMarkup } from "../keys.js";

export class ActionsMenu {
  /**
   * menu, button: their elements; items() gives what it holds now, [{label, icon, key?,
   * separate?, run()}]; restore() takes the focus when what had it before is gone.
   */
  constructor({ menu, button, items, restore }) {
    Object.assign(this, { menu, button, items, restore });
    this.listening = null;
    this.before = null;
    this.list = [];
    button.addEventListener("click", () => (this.isOpen ? this.close() : this.open()));
    menu.addEventListener("click", (e) => {
      const item = this.list[e.target.closest("[data-item]")?.dataset.item];
      if (!item) return;
      this.close(); // first, so that a dialog the item opens gives the focus back to the page
      item.run();
    });
  }

  get isOpen() {
    return !this.menu.hidden;
  }

  open() {
    if (this.isOpen) return;
    this.before = document.activeElement;
    this.menu.hidden = false;
    this.button.setAttribute("aria-expanded", "true");
    this.sync();
    this.listening = new AbortController();
    const { signal } = this.listening;
    document.addEventListener("pointerdown", (e) => {
      if (!this.menu.contains(e.target) && !this.button.contains(e.target)) this.close(false);
    }, { signal, capture: true });
    document.addEventListener("keydown", (e) => this.keydown(e), { signal, capture: true });
    this.focusItem(0);
  }

  /** Draws the items as they are now, if it is open; the focus stays at its place. */
  sync() {
    if (!this.isOpen) return;
    const at = this.buttons().indexOf(document.activeElement);
    this.list = this.items();
    render(this.menu, html`${this.list.map((item, i) => html`${item.separate ? html`<hr role="separator">` : ""}
      <button type="button" role="menuitem" tabindex="-1" data-item="${i}">${raw(icon(item.icon))}<span>${item.label}</span>${
        item.key ? raw(keysMarkup(item.key, escape)) : ""}</button>`)}`);
    if (at >= 0) this.focusItem(Math.min(at, this.list.length - 1));
  }

  buttons() {
    return $$("[data-item]", this.menu);
  }

  focusItem(i) {
    $(`[data-item="${i}"]`, this.menu)?.focus({ preventScroll: true });
  }

  keydown(event) {
    // A shortcut ran a command: the menu is done. Its dialog may be open already.
    if (event.defaultPrevented) {
      this.close(false);
      return;
    }
    if ($("dialog[open]")) return;
    if (event.key === "Tab") {
      this.close(); // and the Tab goes on from there
      return;
    }
    const buttons = this.buttons();
    const at = buttons.indexOf(document.activeElement);
    const last = buttons.length - 1;
    const to = {
      ArrowDown: at < last ? at + 1 : 0,
      ArrowUp: at > 0 ? at - 1 : last,
      Home: 0,
      End: last,
    }[event.key];
    if (event.key !== "Escape" && to === undefined) return;
    event.preventDefault();
    event.stopPropagation();
    if (to === undefined) this.close();
    else this.focusItem(to);
  }

  /** Closes the menu; `refocus` puts the focus back where it was before. */
  close(refocus = true) {
    if (!this.isOpen) return;
    this.listening.abort();
    this.menu.hidden = true;
    this.button.setAttribute("aria-expanded", "false");
    if (!refocus) return;
    if (this.before?.isConnected && this.before !== document.body) this.before.focus({ preventScroll: true });
    else this.restore();
  }
}
