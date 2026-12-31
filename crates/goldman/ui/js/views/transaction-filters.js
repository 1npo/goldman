// The Transactions view's filter panel: a popover under the Filter button. It is not
// modal: the table stays in view and follows each change at once. It closes on Escape,
// on Done, and on a click outside it.

import { $, $$, html, raw, render } from "../dom.js";
import { icon } from "../icons.js";
import { addDays, isDay, today } from "../format.js";

/** The quick date ranges: [label, first day, last day]. */
function presets() {
  const now = today();
  const monthStart = `${now.slice(0, 7)}-01`;
  const lastMonthEnd = addDays(monthStart, -1);
  return [
    ["This month", monthStart, now],
    ["Last month", `${lastMonthEnd.slice(0, 7)}-01`, lastMonthEnd],
    ["Last 30 days", addDays(now, -29), now],
    ["This year", `${now.slice(0, 4)}-01-01`, now],
  ];
}

const LINKS = [["", "Any"], ["true", "Linked"], ["false", "Not linked"]];

export class FilterPanel {
  /**
   * panel, button: their elements; filters() gives the filters now, set(changes)
   * changes some, clear() all; lists() gives {categories, txnCategories, accounts};
   * restore() takes the focus when what had it before is gone.
   */
  constructor({ panel, button, filters, set, clear, lists, restore }) {
    Object.assign(this, { panel, button, filters, set, clear, lists, restore });
    this.listening = null;
    this.before = null;
    this.drawn = null;
    button.addEventListener("click", () => (this.isOpen ? this.close() : this.open()));
  }

  get isOpen() {
    return !this.panel.hidden;
  }

  /** Opens the panel (it may be open) with the focus on `field`, a control's id. */
  open(field = "filter-category") {
    if (!this.isOpen) {
      this.before = document.activeElement;
      this.panel.hidden = false;
      this.button.setAttribute("aria-expanded", "true");
      this.drawn = null;
      this.sync();
      this.listening = new AbortController();
      const { signal } = this.listening;
      document.addEventListener("pointerdown", (e) => {
        if (!this.panel.contains(e.target) && !this.button.contains(e.target)) this.close(false);
      }, { signal, capture: true });
      document.addEventListener("keydown", (e) => {
        if (e.key !== "Escape" || $("dialog[open]")) return;
        e.preventDefault();
        e.stopPropagation();
        this.close();
      }, { signal, capture: true });
    }
    $(`#${field}`, this.panel)?.focus();
  }

  /** Closes the panel; `refocus` puts the focus back where it was before. */
  close(refocus = true) {
    if (!this.isOpen) return;
    this.listening.abort();
    this.panel.hidden = true;
    this.button.setAttribute("aria-expanded", "false");
    if (!refocus) return;
    if (this.before?.isConnected && this.before !== document.body) this.before.focus({ preventScroll: true });
    else this.restore();
  }

  /** Shows the filters as they are now, leaving alone a field being typed in. */
  sync() {
    if (!this.isOpen) return;
    const lists = this.lists();
    const names = JSON.stringify(lists);
    if (names !== this.drawn) {
      const focused = this.panel.contains(document.activeElement) ? document.activeElement.id : null;
      this.draw(lists);
      this.drawn = names;
      if (focused) $(`#${focused}`, this.panel)?.focus();
    }
    const f = this.filters();
    const put = (id, value) => {
      const field = $(`#${id}`, this.panel);
      if (field.tagName === "SELECT" || field !== document.activeElement) field.value = value ?? "";
    };
    put("filter-category", f.category_id);
    put("filter-txn-category", f.txn_category_id);
    put("filter-account", f.account_id);
    put("filter-since", f.since);
    put("filter-until", f.until);
    $("#filter-review", this.panel).checked = f.review_only;
    for (const b of $$("[data-linked]", this.panel)) {
      b.setAttribute("aria-checked", String(b.dataset.linked === String(f.linked ?? "")));
    }
    for (const b of $$("[data-since]", this.panel)) {
      b.setAttribute("aria-pressed", String(b.dataset.since === f.since && b.dataset.until === f.until));
    }
  }

  draw({ categories, txnCategories, accounts }) {
    const byName = (a, b) => a.name.localeCompare(b.name);
    const options = (list, key = "id", text = (x) => x.name) => [...list].sort(byName)
      .map((x) => html`<option value="${x[key]}">${text(x)}</option>`);
    const groups = [...categories].sort(byName)
      .map((c) => [c.name, txnCategories.filter((t) => t.budget_category_id === c.id)])
      .filter(([, list]) => list.length);
    render(this.panel, html`
      <div class="field"><label for="filter-category">Budget category</label>
        <select class="select" id="filter-category"><option value="">Any</option>${options(categories)}</select></div>
      <div class="field"><label for="filter-txn-category">Transaction category</label>
        <select class="select" id="filter-txn-category"><option value="">Any</option>
          ${groups.map(([name, list]) => html`<optgroup label="${name}">${options(list)}</optgroup>`)}</select></div>
      <div class="field"><label for="filter-account">Account</label>
        <select class="select" id="filter-account"><option value="">Any</option>
          ${options(accounts, "account_id", (a) => (a.mask ? `${a.name} ···${a.mask}` : a.name))}</select></div>
      <div class="field-row">
        <div class="field"><label for="filter-since">From</label>
          <input class="input mono" id="filter-since" placeholder="YYYY-MM-DD" autocomplete="off" spellcheck="false"></div>
        <div class="field"><label for="filter-until">Until</label>
          <input class="input mono" id="filter-until" placeholder="YYYY-MM-DD" autocomplete="off" spellcheck="false"></div>
      </div>
      <div class="form-error" id="filter-error" role="alert" hidden></div>
      <div class="presets">${presets().map(([label, since, until]) => html`<button type="button" class="btn" data-variant="outline"
        data-size="xs" data-since="${since}" data-until="${until}">${label}</button>`)}</div>
      <div class="filter-line"><span id="filter-linked">Link</span>
        <div class="segmented" role="radiogroup" aria-labelledby="filter-linked">${LINKS.map(([value, label]) => html`<button
          type="button" role="radio" data-linked="${value}">${label}</button>`)}</div></div>
      <label class="filter-line"><span>Only those that need a category</span>
        <input type="checkbox" class="input" id="filter-review"></label>
      <footer>
        <button type="button" class="btn" data-variant="ghost" data-size="sm" data-clear-all>${raw(icon("x"))} Clear all</button>
        <button type="button" class="btn" data-size="sm" data-done>Done</button>
      </footer>`);

    const on = (selector, event, run) => {
      for (const e of $$(selector, this.panel)) e.addEventListener(event, () => run(e));
    };
    const idOrNull = (text) => (text === "" ? null : Number(text));
    on("#filter-category", "change", (e) => this.set({ category_id: idOrNull(e.value) }));
    on("#filter-txn-category", "change", (e) => this.set({ txn_category_id: idOrNull(e.value) }));
    on("#filter-account", "change", (e) => this.set({ account_id: e.value || null }));
    on("#filter-review", "change", (e) => this.set({ review_only: e.checked }));
    on("[data-linked]", "click", (e) => this.set({ linked: e.dataset.linked === "" ? null : e.dataset.linked === "true" }));
    on("[data-since]", "click", (e) => {
      this.fail(null);
      this.set({ since: e.dataset.since, until: e.dataset.until });
    });
    on("#filter-since, #filter-until", "change", () => this.dates());
    on("[data-done]", "click", () => this.close());
    on("[data-clear-all]", "click", () => {
      this.fail(null);
      this.clear();
    });
  }

  /** Says what is wrong with the filters, and marks the days (`ids`) it is about. */
  fail(message, ids = []) {
    for (const input of $$("#filter-since, #filter-until", this.panel)) {
      const wrong = ids.includes(input.id);
      if (wrong) {
        input.setAttribute("aria-invalid", "true");
        input.setAttribute("aria-describedby", "filter-error");
      } else {
        input.removeAttribute("aria-invalid");
        input.removeAttribute("aria-describedby");
      }
    }
    const error = $("#filter-error", this.panel);
    error.textContent = message ?? "";
    error.hidden = !message;
  }

  /** Applies the typed days, once they make sense. */
  dates() {
    const [since, until] = ["since", "until"].map((id) => $(`#filter-${id}`, this.panel).value.trim());
    for (const [name, text] of [["From", since], ["Until", until]]) {
      if (text && !isDay(text)) {
        this.fail(`${name}: give a day as YYYY-MM-DD, such as ${today()}.`, [`filter-${name.toLowerCase()}`]);
        return;
      }
    }
    if (since && until && since > until) {
      this.fail("The first day comes after the last.", ["filter-since", "filter-until"]);
      return;
    }
    this.fail(null);
    this.set({ since: since || null, until: until || null });
  }
}
