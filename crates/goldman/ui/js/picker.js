// A searchable list in its own dialog (#picker), with the command palette's look and keys.
// `choose` picks one thing from it (a category, an account, a rule, a charge); `checklist`
// stays open while things in it are checked, unchecked, and reordered (the columns).
// Basecoat's command component handles the arrow keys, Home, End, and Enter; every word
// typed must match.

import { $, $$, escape } from "./dom.js";
import { icon } from "./icons.js";
import { fromTheTop, keyHints, MOVING, pageKeys } from "./list-card.js";

/** Closes the card that is open, if one is. */
let open = null;
/** Whether Page Up and Page Down are wired to the card, which is done once. */
let paged = false;

/**
 * Shows `items` ([{value, label, detail?, group?, keywords?}]) and resolves with the
 * value picked, or null when the dialog is closed without a pick. `current` marks the
 * item that is chosen now.
 */
export function choose({ title, placeholder, items, current = undefined }) {
  return card({ title, placeholder, items: () => items, current, keys: [[["Enter"], "choose"]] });
}

/**
 * Shows `items()` ([{value, label, checked?, locked?, separate?}]) until the dialog is
 * closed. Picking one calls `toggle(value)`, and Shift with the up or down arrow calls
 * `move(value, past, by)` to put it above (`by` -1) or below (1) the item `past`; after
 * either, the card shows `items()` again, at the same place. `checked` shows a check
 * mark, or the room for one; `locked` marks a check that can't be taken off; `separate`
 * rules an item off from those above it.
 */
export function checklist({ title, placeholder, items, toggle, move }) {
  return card({
    title, placeholder, items, toggle, move,
    keys: [[["Enter"], "show, hide"], [["Shift+↑", "Shift+↓"], "reorder"]],
  });
}

function card({ title, placeholder = "Type to filter…", items, current, keys, toggle, move }) {
  const dialog = $("#picker");
  const input = $("#picker-input");
  const list = $("#picker-list");
  const staysOpen = Boolean(toggle);
  if (!paged) pageKeys(input, list);
  paged = true;
  open?.(null);
  input.value = "";
  input.placeholder = placeholder;
  input.setAttribute("aria-label", title);
  $("#picker-title").textContent = title;
  keyHints($("#picker-hints"), [...MOVING, ...keys, [["ESC"], "close"]]);

  let shown = [];
  const fill = () => {
    const words = input.value.toLowerCase().split(/\s+/).filter(Boolean);
    shown = items().filter((item) => {
      const text = `${item.label} ${item.detail ?? ""} ${item.group ?? ""} ${item.keywords ?? ""}`.toLowerCase();
      return words.every((w) => text.includes(w));
    });
    const groups = [];
    shown.forEach((item, i) => {
      const name = item.group ?? "";
      if (!groups.length || groups.at(-1).name !== name) groups.push({ name, entries: [] });
      groups.at(-1).entries.push({ item, i });
    });
    const attributes = (item) => [
      item.value === current && 'aria-selected="true"',
      staysOpen && "data-keep-command-open",
      staysOpen && item.checked !== undefined && `aria-checked="${item.checked}"`,
      item.separate && "data-separate",
    ].filter(Boolean).join(" ");
    const check = (item) => (staysOpen
      ? `<span class="picker-check"${item.locked ? " data-locked" : ""}>${item.checked ? icon("check") : ""}</span>` : "");
    const option = ({ item, i }) => `
      <div role="option" data-index="${i}" ${attributes(item)}>
        ${check(item)}<span class="picker-label">${escape(item.label)}</span>
        ${item.detail ? `<span class="picker-detail">${escape(item.detail)}</span>` : ""}
      </div>`;
    list.innerHTML = groups.map((g, n) => (g.name
      ? `<div role="group" aria-labelledby="picker-group-${n}">
          <span role="heading" id="picker-group-${n}">${escape(g.name)}</span>
          ${g.entries.map(option).join("")}</div>`
      : g.entries.map(option).join(""))).join("");
    list.classList.toggle("checklist", staysOpen);
    dialog.querySelector(".command").refresh?.();
    if (!words.length && !staysOpen) showCurrent();
  };

  // Basecoat moves its active option to whatever the pointer passes over, so that is how
  // to move it.
  const activate = (option) => option?.dispatchEvent(new MouseEvent("mousemove", { bubbles: true }));
  const itemOf = (option) => shown[Number(option?.dataset.index)];

  // Starts on the current choice, when it is shown.
  const showCurrent = () => {
    const chosen = list.querySelector('[aria-selected="true"]');
    if (!chosen) return;
    activate(chosen);
    chosen.scrollIntoView({ block: "nearest" });
  };

  /** Shows the items as they are now, the list and the active item where they were. */
  const redraw = (value) => {
    const at = list.scrollTop;
    fill();
    list.scrollTop = at;
    const option = $$("[role=option]", list).find((o) => itemOf(o).value === value);
    activate(option);
    option?.scrollIntoView({ block: "nearest" });
  };

  return new Promise((resolve) => {
    const finish = (value) => {
      if (open !== finish) return;
      open = null;
      input.removeEventListener("input", fill);
      list.removeEventListener("click", clicked);
      list.removeEventListener("mousedown", held);
      dialog.removeEventListener("keydown", reorder, true);
      dialog.removeEventListener("close", closed);
      dialog.removeEventListener("click", backdrop);
      if (dialog.open) dialog.close();
      resolve(value);
    };
    const clicked = (event) => {
      const o = event.target.closest("[role=option]");
      if (!o) return;
      const { value } = itemOf(o);
      if (!staysOpen) {
        finish(value);
        return;
      }
      toggle(value);
      redraw(value);
    };
    // A press on a card that stays open leaves the keys in the field.
    const held = (event) => {
      if (staysOpen) event.preventDefault();
    };
    // Before Basecoat, which moves its active option on an arrow, Shift or not.
    const reorder = (event) => {
      const by = { ArrowUp: -1, ArrowDown: 1 }[event.key];
      if (!move || !by || !event.shiftKey || event.ctrlKey || event.altKey || event.metaKey) return;
      event.preventDefault();
      event.stopPropagation();
      const active = itemOf($("[role=option].active", list));
      const past = active && shown[shown.indexOf(active) + by];
      if (!past) return;
      move(active.value, past.value, by);
      redraw(active.value);
    };
    // The close event comes later: one from the pick before this is not about this one,
    // which is open by then.
    const closed = () => {
      if (!dialog.open) finish(null);
    };
    const backdrop = (event) => {
      if (event.target === dialog) finish(null);
    };
    open = finish;
    input.addEventListener("input", fill);
    list.addEventListener("click", clicked);
    list.addEventListener("mousedown", held);
    dialog.addEventListener("keydown", reorder, true);
    dialog.addEventListener("close", closed);
    dialog.addEventListener("click", backdrop);
    fromTheTop(list);
    fill();
    dialog.showModal();
    input.focus();
    // A closed dialog has no layout to scroll: a current choice far down a long list
    // is brought into view once it is open.
    if (!staysOpen) showCurrent();
  });
}
