// A searchable list to pick one thing from (a category, an account, a rule, a charge,
// a column): the command palette's look, in its own dialog (#picker). Basecoat's
// command component handles the arrow keys and Enter; every word typed must match.

import { $, escape } from "./dom.js";

let open = null;

/**
 * Shows `items` ([{value, label, detail?, group?, keywords?}]) and resolves with the
 * value picked, or null when the dialog is closed without a pick. `current` marks the
 * item that is chosen now.
 */
export function choose({ title, placeholder = "Type to filter…", items, current = undefined }) {
  const dialog = $("#picker");
  const input = $("#picker-input");
  const list = $("#picker-list");
  open?.(null);
  input.value = "";
  input.placeholder = placeholder;
  input.setAttribute("aria-label", title);
  $("#picker-title").textContent = title;

  const fill = () => {
    const words = input.value.toLowerCase().split(/\s+/).filter(Boolean);
    const shown = items
      .map((item, i) => ({ item, i }))
      .filter(({ item }) => {
        const text = `${item.label} ${item.detail ?? ""} ${item.group ?? ""} ${item.keywords ?? ""}`.toLowerCase();
        return words.every((w) => text.includes(w));
      });
    const groups = [];
    for (const entry of shown) {
      const name = entry.item.group ?? "";
      if (!groups.length || groups.at(-1).name !== name) groups.push({ name, entries: [] });
      groups.at(-1).entries.push(entry);
    }
    const option = ({ item, i }) => `
      <div role="option" data-index="${i}"${item.value === current ? ' aria-selected="true"' : ""}>
        <span class="picker-label">${escape(item.label)}</span>
        ${item.detail ? `<span class="picker-detail">${escape(item.detail)}</span>` : ""}
      </div>`;
    list.innerHTML = groups.map((g, n) => (g.name
      ? `<div role="group" aria-labelledby="picker-group-${n}">
          <span role="heading" id="picker-group-${n}">${escape(g.name)}</span>
          ${g.entries.map(option).join("")}</div>`
      : g.entries.map(option).join(""))).join("");
    dialog.querySelector(".command").refresh?.();
    if (!words.length) showCurrent();
  };

  // Starts on the current choice, when it is shown. Basecoat moves its active option
  // to whatever the pointer passes over, so that is how to move it.
  const showCurrent = () => {
    const chosen = list.querySelector('[aria-selected="true"]');
    if (!chosen) return;
    chosen.dispatchEvent(new MouseEvent("mousemove", { bubbles: true }));
    chosen.scrollIntoView({ block: "nearest" });
  };

  return new Promise((resolve) => {
    const finish = (value) => {
      if (open !== finish) return;
      open = null;
      input.removeEventListener("input", fill);
      list.removeEventListener("click", clicked);
      dialog.removeEventListener("close", closed);
      dialog.removeEventListener("click", backdrop);
      if (dialog.open) dialog.close();
      resolve(value);
    };
    const clicked = (event) => {
      const o = event.target.closest("[role=option]");
      if (o) finish(items[Number(o.dataset.index)].value);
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
    dialog.addEventListener("close", closed);
    dialog.addEventListener("click", backdrop);
    fill();
    dialog.showModal();
    input.focus();
    // A closed dialog has no layout to scroll: a current choice far down a long list
    // is brought into view once it is open.
    showCurrent();
  });
}
