// Keys: turns key presses into strokes written as src/ui/keys.rs writes them
// ("Ctrl+K", "G", "?", "Shift+ArrowUp"), and runs the command bound to a stroke or a
// chord of two ("G B").

const NAMED = {
  Enter: "Enter", Escape: "Escape", Tab: "Tab", " ": "Space", Backspace: "Backspace",
  Delete: "Delete", Insert: "Insert", Home: "Home", End: "End", PageUp: "PageUp",
  PageDown: "PageDown", ArrowUp: "ArrowUp", ArrowDown: "ArrowDown",
  ArrowLeft: "ArrowLeft", ArrowRight: "ArrowRight",
};

const MODIFIER_KEYS = new Set(["Control", "Alt", "Shift", "Meta", "AltGraph", "CapsLock", "Dead"]);

/** The stroke for a key press, or null for a press of a modifier alone. */
export function strokeOf(event) {
  if (MODIFIER_KEYS.has(event.key)) return null;
  let key;
  let shift = event.shiftKey;
  if (event.key.length === 1 && event.key !== " ") {
    if (/^[a-z]$/i.test(event.key)) {
      key = event.key.toUpperCase();
    } else if (event.ctrlKey || event.altKey || event.metaKey) {
      // With Ctrl or Alt some layouts give a different character; the physical
      // digit or letter is what the user means.
      key = /^Digit\d$/.test(event.code) ? event.code.slice(5)
        : /^Key[A-Z]$/.test(event.code) ? event.code.slice(3) : event.key;
      if (!/^[A-Z]$/.test(key)) shift = false;
    } else {
      key = event.key;
      shift = false; // part of the character: "?" not "Shift+/"
    }
  } else if (NAMED[event.key]) {
    key = NAMED[event.key];
  } else if (/^F([1-9]|1[0-2])$/.test(event.key)) {
    key = event.key;
  } else {
    return null;
  }
  const mods = [];
  if (event.ctrlKey) mods.push("Ctrl");
  if (event.altKey) mods.push("Alt");
  if (shift) mods.push("Shift");
  if (event.metaKey) mods.push("Meta");
  return [...mods, key].join("+");
}

/** A stroke as it is shown: the page keys take their short names, to save room. */
const shown = (stroke) => stroke.replace(/Page(Up|Down)$/, "Pg$1");

/** Text for showing keys: the stroke text, each stroke in a <kbd>. */
export function keysMarkup(keys, escape) {
  return keys.split(" ").map((stroke) => `<kbd class="kbd">${escape(shown(stroke))}</kbd>`).join(" ");
}

/** How long the second stroke of a chord may wait. */
const CHORD_WAIT = 1500;

/**
 * Listens for keys and runs commands.
 *
 * bindings: [{id, keys: [...], scope}] (from the bridge); run(id) runs a command;
 * scope() names the current view; enabled(id) says whether a command can run now.
 */
export class KeyEngine {
  constructor({ run, scope, enabled, onPending }) {
    this.run = run;
    this.scope = scope;
    this.enabled = enabled;
    this.onPending = onPending ?? (() => {});
    this.bindings = [];
    this.pending = null;
    this.paused = false;
    document.addEventListener("keydown", (e) => this.keydown(e), true);
  }

  setBindings(bindings) {
    this.bindings = bindings;
    this.clearPending();
  }

  clearPending() {
    clearTimeout(this.pending?.timer);
    this.pending = null;
    this.onPending(null);
  }

  /** The commands whose keys fit the current view, with each sequence. */
  active() {
    const view = this.scope();
    const out = [];
    for (const b of this.bindings) {
      if (b.scope !== "global" && b.scope !== view) continue;
      if (!this.enabled(b.id)) continue;
      for (const keys of b.keys) out.push({ id: b.id, keys });
    }
    return out;
  }

  keydown(event) {
    if (this.paused || event.defaultPrevented || event.isComposing) return;
    const stroke = strokeOf(event);
    if (!stroke) return;
    // In a text field, plain typing is text; only strokes with Ctrl, Alt, or Meta,
    // and function keys, are commands there.
    const target = event.target;
    const typing = target instanceof HTMLElement
      && (target.isContentEditable || target.matches("input:not([type=checkbox], [type=radio]), textarea, select, [role=combobox]"));
    if (typing && !/^(Ctrl|Alt|Meta)\+|^F\d/.test(stroke)) return;
    // Modal dialogs own their keys, except the palette's own toggle.
    if (document.querySelector("dialog[open]") && !this.pending) {
      const toggles = this.active().filter((a) => a.id === "palette.open" && a.keys === stroke);
      if (!toggles.length) return;
    }

    const typed = this.pending ? `${this.pending.first} ${stroke}` : stroke;
    const candidates = this.active();
    const exact = candidates.find((a) => a.keys === typed);
    const longer = !this.pending && candidates.some((a) => a.keys.startsWith(`${typed} `));
    if (exact && !longer) {
      event.preventDefault();
      event.stopPropagation();
      this.clearPending();
      this.run(exact.id);
      return;
    }
    if (longer) {
      event.preventDefault();
      event.stopPropagation();
      clearTimeout(this.pending?.timer);
      // A stroke that is both a command and a chord's start waits for the second.
      this.pending = {
        first: stroke,
        fallback: exact?.id ?? null,
        timer: setTimeout(() => {
          const fallback = this.pending?.fallback;
          this.clearPending();
          if (fallback) this.run(fallback);
        }, CHORD_WAIT),
      };
      this.onPending(stroke);
      return;
    }
    if (this.pending) {
      event.preventDefault();
      this.clearPending();
    }
  }
}
