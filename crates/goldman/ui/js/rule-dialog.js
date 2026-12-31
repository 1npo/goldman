// The dialog that adds or edits a rule: a card of "and" rows for each "or" alternative,
// the category and priority, what the rule would match, and a sample to test. The server
// judges everything (/rules/preview and /rules/test, which refuse a rule as saving it
// would); the dialog only checks what it can say beside a field before asking.

import { api } from "./tauri.js";
import { $, $$, announce, html, messageOf, raw, render } from "./dom.js";
import { spinner } from "./spinner.js";
import { icon } from "./icons.js";
import { form } from "./form.js";
import { choose } from "./picker.js";
import { compactTable, statTiles } from "./results.js";
import { day, money, typedCents } from "./format.js";
import { countTiles, DEFAULT_PRIORITY, FIELDS, OPS, whenList } from "./rules.js";

/** How many of the newest matches are listed. */
const SAMPLES = 4;

const WHY_KEPT = { manual: "Set by hand", already: "Already there", earlier: "Earlier rule" };

/** A condition row as the dialog holds it: what each kind of field has typed stays. */
const newRow = () => ({ field: "name", op: "contains", value: "", min: "", max: "" });

const toRow = (c) => ({
  ...newRow(), field: c.field,
  ...(c.field === "amount" ? { min: c.min ?? "", max: c.max ?? "" } : { op: c.op, value: c.value }),
});

/** A row as the server takes it. */
function toCondition(row) {
  if (row.field !== "amount") return { field: row.field, op: row.op, value: row.value };
  const min = row.min.trim(), max = row.max.trim();
  return { field: "amount", op: "between", ...(min ? { min } : {}), ...(max ? { max } : {}) };
}

/** The picker's items for transaction categories, grouped by budget category, found by description too. */
function categoryItems(txnCategories, budgetCategories) {
  const parents = new Map(budgetCategories.map((c) => [c.id, c.name]));
  return txnCategories.filter((c) => !c.archived_at).map((c) => ({
    value: c.id, label: c.name, group: parents.get(c.budget_category_id) ?? "", keywords: c.description ?? "",
    detail: c.description ?? "",
  })).sort((a, b) => a.group.localeCompare(b.group) || a.label.localeCompare(b.label));
}

const option = (value, label, chosen) => html`<option value="${value}" ${value === chosen ? "selected" : ""}>${label}</option>`;

/**
 * Adds a rule, or edits `rule`. `prefill` gives a new rule's starting values (from a
 * transaction: `when` and `transaction_category_id`). `categories` and `txnCategories`
 * are the server's lists. Resolves with the saved rule and the preview of it, or null
 * when cancelled.
 */
export async function ruleDialog({ rule = null, prefill = {}, categories, txnCategories }) {
  const start = rule ?? { when: { any: [] }, transaction_category_id: null, priority: DEFAULT_PRIORITY, ...prefill };
  const groups = start.when.any.map((g) => g.all.map(toRow));
  if (!groups.length) groups.push([newRow()]);

  let categoryId = start.transaction_category_id;
  // Matches and tests are the same whatever the category: the server wants one, so
  // until one is chosen they are asked with this, and nothing that depends on it is shown.
  const anyCategory = txnCategories.find((c) => !c.archived_at)?.id;
  const nameOf = (id) => txnCategories.find((c) => c.id === id)?.name ?? `category ${id}`;
  /** A regex's error from the server, or "" when it compiles, by the pattern. */
  const patterns = new Map();
  let accounts = null;
  // What is missing is said only once the user has tried to save or test: a row added
  // after that starts clean (`row.need`).
  let needCategory = false;
  let timer = null;
  let asked = 0;
  let said = "";
  let dialog = null;
  let showError = () => {};
  let requestError = false;

  /** A request that failed, as a red box first in the dialog; null takes ours away. */
  const report = (message) => {
    if (message) showError(message);
    else if (requestError) showError(null);
    requestError = Boolean(message);
  };

  const needConditions = () => {
    for (const row of groups.flat()) row.need = true;
  };

  const rowError = (row, required = row.need) => {
    if (row.field !== "amount") {
      if (!row.value.trim()) return required ? "Required" : "";
      return row.op === "regex" ? patterns.get(row.value) ?? "" : "";
    }
    const min = row.min.trim(), max = row.max.trim();
    if (!min && !max) return required ? "From or to required" : "";
    const [low, high] = [min, max].map((text) => (text ? typedCents(text) : undefined));
    if (low === null || high === null) return "Not a number";
    return low > high ? "From is above to" : "";
  };

  /** Whether every condition can be sent to the server. */
  const complete = () => groups.flat().every((row) => !rowError(row, true)
    && (row.field === "amount" || row.op !== "regex" || patterns.get(row.value) === ""));

  const priority = () => {
    const n = Number.parseInt($("#rule-priority", dialog).value, 10);
    return Number.isFinite(n) ? n : DEFAULT_PRIORITY;
  };

  /** The rule the dialog describes now, as the server takes it. */
  const draft = (category = categoryId ?? anyCategory) => ({
    when: { any: groups.map((rows) => ({ all: rows.map(toCondition) })) },
    category_id: category,
    priority: priority(),
  });

  const rowMarkup = (row, g, i) => {
    const only = groups.length === 1 && groups[g].length === 1;
    const amount = row.field === "amount";
    return html`<div class="rule-row" data-g="${g}" data-r="${i}">
      <span class="rule-join">${i ? "and" : "When"}</span>
      <select class="select" data-part="field" aria-label="Field">
        ${Object.entries(FIELDS).map(([value, label]) => option(value, label, row.field))}
      </select>
      <select class="select" data-part="op" aria-label="How it matches">
        ${amount ? option("between", "between", "between")
          : Object.entries(OPS).map(([value, label]) => option(value, label, row.op))}
      </select>
      ${amount ? html`<div class="rule-range">
          <input class="input" data-part="min" inputmode="decimal" autocomplete="off" placeholder="any" aria-label="From" value="${row.min}">
          <span class="muted">to</span>
          <input class="input" data-part="max" inputmode="decimal" autocomplete="off" placeholder="any" aria-label="To" value="${row.max}">
        </div>`
      : html`<input class="input mono" data-part="value" autocomplete="off" spellcheck="false" aria-label="Value" value="${row.value}">`}
      <button type="button" class="btn" data-variant="ghost" data-size="icon-sm" data-remove aria-label="Remove condition"
        ${only ? "disabled" : ""}>${raw(icon("x"))}</button>
      <p class="field-error" id="rule-error-${g}-${i}" role="alert" hidden></p>
    </div>`;
  };

  /** The cards again, after a row came, went, or changed its field; `focus` is a selector. */
  const drawGroups = (focus) => {
    const box = $("#rule-groups", dialog);
    render(box, html`${groups.map((rows, g) => html`
      ${g ? html`<div class="rule-or">or</div>` : ""}
      <div class="rule-group">
        ${rows.map((row, i) => rowMarkup(row, g, i))}
        <button type="button" class="btn" data-variant="ghost" data-size="sm" data-add-and="${g}">${raw(icon("plus"))} and</button>
      </div>`)}`);
    paint();
    if (focus) $(focus, box)?.focus();
  };

  const rowSelector = (g, i) => `.rule-row[data-g="${g}"][data-r="${i}"]`;

  const say = (element, message, ...inputs) => {
    element.textContent = message;
    element.hidden = !message;
    for (const input of inputs) {
      input.setAttribute("aria-invalid", String(Boolean(message)));
      if (message) input.setAttribute("aria-describedby", element.id);
      else input.removeAttribute("aria-describedby");
    }
  };

  /** Each error beside its field. */
  const paint = () => {
    for (const el of $$(".rule-row", dialog)) {
      const message = rowError(groups[el.dataset.g][el.dataset.r]);
      say($(".field-error", el), message, ...$$("input", el));
    }
    const category = $("#rule-category", dialog);
    say($("#rule-category-error", dialog), needCategory && !categoryId ? "Required" : "", category);
    const number = $("#rule-priority", dialog);
    say($("#rule-priority-error", dialog), number.validity.badInput ? "Not a number" : "", number);
  };

  /** Asks the server about each regex not yet asked about: it, not this page, knows its syntax. */
  const checkPatterns = async () => {
    const unknown = groups.flat().filter((r) => r.field !== "amount" && r.op === "regex" && r.value.trim() && !patterns.has(r.value));
    for (const row of unknown) {
      try {
        await api("POST", "/rules/test", {
          text: "", draft: { when: { any: [{ all: [toCondition(row)] }] }, category_id: anyCategory },
        });
        patterns.set(row.value, "");
      } catch (e) {
        if (e.status !== 422) throw e;
        patterns.set(row.value, `Invalid regex: ${messageOf(e).split(/\berror: |regular expression: /).at(-1).trim()}`);
      }
    }
  };

  const sampleRows = (p) => compactTable({
    caption: "Some of the matches",
    className: "rule-sample",
    rows: p.recent.slice(0, SAMPLES),
    row: (m) => {
      if (!categoryId || m.outcome === "change") return null;
      const why = m.outcome === "manual" && m.source === "inherited" ? "Inherited" : WHY_KEPT[m.outcome];
      return { className: "kept", title: why };
    },
    columns: [
      { label: "Date", className: "nowrap", cell: (m) => day(m.transaction.date) },
      { label: "Description", className: "rule-sample-name", cell: (m) => m.transaction.merchant_name || m.transaction.name },
      { label: "Current category", cell: (m) => (m.transaction_category_id === null ? "—" : nameOf(m.transaction_category_id)) },
      { label: "Amount", num: true, cell: (m) => money(m.transaction.amount) },
    ],
  });

  /** What the rule would match; hidden until every condition is complete. */
  const showMatches = async (n) => {
    const box = $("#rule-matches", dialog);
    if (!complete()) {
      box.hidden = true;
      return;
    }
    if (box.hidden) {
      render(box, html`<h3>Matches ${spinner()}</h3>`);
      box.hidden = false;
    }
    try {
      const p = await api("POST", "/rules/preview", { ...(rule ? { id: rule.id } : {}), rule: draft() });
      if (n !== asked) return;
      const tiles = categoryId ? countTiles(p) : [];
      render(box, html`<h3>Matches <span class="badge" data-variant="secondary">${p.matches.toLocaleString()}</span></h3>
        ${tiles.length ? statTiles(tiles) : ""}
        ${p.recent.length ? sampleRows(p) : ""}`);
      const found = `${p.matches.toLocaleString()} ${p.matches === 1 ? "match" : "matches"}`;
      // Asked again as each letter is typed: said when the count changes.
      if (found !== said) announce(found);
      said = found;
    } catch (e) {
      if (n !== asked) return;
      box.hidden = true;
      throw e;
    }
  };

  const categoryOf = (outcome) => (outcome.draft && !categoryId ? "Not chosen" : outcome.category?.name ?? "None");
  const decidedBy = (outcome) => (outcome.draft ? "This rule" : outcome.rule ? `Rule ${outcome.rule.id}` : "No rule");

  const verdict = ({ outcomes, depends_on: dependsOn, draft_matches: matches }) => {
    if (outcomes.length > 1) {
      return html`${statTiles([{ label: "Depends on", value: dependsOn.map((f) => FIELDS[f] ?? f).join(", ") }])}
        ${compactTable({
          caption: "What it could be",
          rows: outcomes,
          columns: [
            { label: "Category", cell: categoryOf },
            { label: "When", cell: (o) => (o.rule ? whenList(o.rule) : "—") },
            { label: "Decided by", className: "nowrap", cell: decidedBy },
          ],
        })}`;
    }
    const [outcome] = outcomes;
    return statTiles([
      { label: "Category", value: categoryOf(outcome) },
      { label: "Decided by", value: decidedBy(outcome) },
      outcome.rule && { label: "Priority", value: String(outcome.rule.priority) },
      { label: "This rule", value: matches === null ? "Unknown" : matches ? "Matches" : "Doesn't match" },
      outcome.rule && { label: "When", value: whenList(outcome.rule), wide: true },
    ].filter(Boolean));
  };

  /** Shows the sample fields the conditions use, with the accounts to pick from. */
  const showSampleFields = async () => {
    const used = new Set(groups.flat().map((row) => row.field));
    for (const el of $$("[data-sample]", dialog)) el.hidden = !used.has(el.dataset.sample);
    if (used.has("account") && !accounts) {
      accounts = await api("GET", "/accounts");
      render($("#rule-test-account", dialog), html`<option value="">Choose an account…</option>
        ${[...new Set(accounts.map((a) => a.name))].map((name) => option(name, name, ""))}`);
    }
  };

  /** What the rules would make of the sample, with this one among them. */
  const showTest = async (n) => {
    const out = $("#rule-test-result", dialog);
    // What is typed in a field no condition uses any more isn't asked about.
    const value = (id) => ($(`#${id}`, dialog).closest("[hidden]") ? "" : $(`#${id}`, dialog).value.trim());
    const text = value("rule-test-text");
    const amount = value("rule-test-amount");
    const account = $("#rule-test-account", dialog).closest("[hidden]") ? "" : $("#rule-test-account", dialog).value;
    const plaid = value("rule-test-plaid");
    const badAmount = Boolean(amount) && typedCents(amount) === null;
    say($("#rule-test-amount-error", dialog), badAmount ? "Not a number" : "", $("#rule-test-amount", dialog));
    const anything = text || amount || account || plaid;
    say($("#rule-test-text-error", dialog), anything && !text ? "Required" : "", $("#rule-test-text", dialog));
    if (text && !complete()) {
      needConditions();
      paint();
    }
    if (!text || badAmount || !complete()) {
      render(out, html``);
      return;
    }
    try {
      const answer = await api("POST", "/rules/test", {
        text,
        ...(amount ? { amount } : {}), ...(account ? { account } : {}), ...(plaid ? { plaid_category: plaid } : {}),
        draft: draft(), ...(rule ? { id: rule.id } : {}),
      });
      if (n === asked) render(out, verdict(answer));
    } catch (e) {
      if (n !== asked) return;
      render(out, html``);
      throw e;
    }
  };

  /** Checks what is typed with the server and shows what it says. */
  const refresh = async () => {
    const n = ++asked;
    try {
      await checkPatterns();
      await showSampleFields();
      if (n !== asked) return;
      paint();
      await Promise.all([showMatches(n), showTest(n)]);
      if (n === asked) report(null);
    } catch (e) {
      if (n === asked) report(messageOf(e));
    }
  };

  const later = () => {
    clearTimeout(timer);
    timer = setTimeout(refresh, 250);
  };

  const showCategory = () => {
    const name = txnCategories.find((c) => c.id === categoryId)?.name;
    const parent = categories.find((b) => b.id === txnCategories.find((c) => c.id === categoryId)?.budget_category_id)?.name;
    render($("#rule-category", dialog), categoryId
      ? html`${raw(icon("tag"))}<span>${name}</span><span class="muted">${parent && parent !== name ? `in ${parent}` : ""}</span>`
      : html`${raw(icon("tag"))}<span class="rule-category-none">Choose a category…</span>`);
  };

  const fields = html`
    <div class="rule-conditions">
      <div id="rule-groups"></div>
      <button type="button" class="btn rule-add-or" data-variant="outline" data-size="sm" id="rule-add-or">${raw(icon("plus"))} or</button>
    </div>
    <div class="labeled-rows">
      <span id="rule-category-label">Set transaction category to</span>
      <div>
        <button type="button" class="btn rule-category" data-variant="outline" id="rule-category" aria-labelledby="rule-category-label rule-category"></button>
        <p class="field-error" id="rule-category-error" role="alert" hidden></p>
      </div>
      <label for="rule-priority">Priority</label>
      <div>
        <input class="input rule-priority" id="rule-priority" name="priority" type="number" step="1" value="${start.priority}">
        <p class="field-error" id="rule-priority-error" role="alert" hidden></p>
      </div>
    </div>
    <section class="rule-matches-box" id="rule-matches" hidden></section>
    <section class="rule-test" aria-labelledby="rule-test-title">
      <h3 id="rule-test-title">${raw(icon("flask-conical"))} Test here</h3>
      <div class="rule-test-inputs">
        <div class="field rule-test-wide">
          <label for="rule-test-text">Description</label>
          <input class="input" id="rule-test-text" autocomplete="off" spellcheck="false" placeholder="e.g. CHASE CREDIT CRD AUTOPAY">
          <p class="field-error" id="rule-test-text-error" role="alert" hidden></p>
        </div>
        <div class="field" data-sample="amount" hidden>
          <label for="rule-test-amount">Amount</label>
          <input class="input" id="rule-test-amount" inputmode="decimal" autocomplete="off" placeholder="e.g. 75.00">
          <p class="field-error" id="rule-test-amount-error" role="alert" hidden></p>
        </div>
        <div class="field" data-sample="account" hidden>
          <label for="rule-test-account">Account</label>
          <select class="select" id="rule-test-account"></select>
        </div>
        <div class="field" data-sample="plaid_pfc" hidden>
          <label for="rule-test-plaid">Plaid category</label>
          <input class="input" id="rule-test-plaid" autocomplete="off" spellcheck="false" placeholder="e.g. FOOD_AND_DRINK">
        </div>
      </div>
      <div id="rule-test-result" aria-live="polite"></div>
    </section>`;

  const wire = (opened, error) => {
    dialog = opened;
    showError = error;
    dialog.classList.add("rule-dialog");
    showCategory();
    drawGroups();

    const conditions = $("#rule-groups", dialog);
    const changed = (event) => {
      const part = event.target.dataset.part;
      if (!part) return;
      const { g, r } = event.target.closest(".rule-row").dataset;
      const row = groups[g][r];
      // An amount's only kind is "between": the text kind stays for another field.
      if (part === "op" && row.field === "amount") return;
      if (row[part] === event.target.value) return;
      row[part] = event.target.value;
      if (part === "field") drawGroups(`${rowSelector(g, r)} [data-part="field"]`);
      else paint();
      later();
    };
    conditions.addEventListener("input", changed);
    conditions.addEventListener("change", changed);
    conditions.addEventListener("click", (event) => {
      const add = event.target.closest("[data-add-and]");
      const remove = event.target.closest("[data-remove]");
      if (add) {
        const g = Number(add.dataset.addAnd);
        groups[g].push(newRow());
        drawGroups(`${rowSelector(g, groups[g].length - 1)} [data-part="field"]`);
      } else if (remove) {
        const g = Number(remove.closest(".rule-row").dataset.g);
        const r = Number(remove.closest(".rule-row").dataset.r);
        groups[g].splice(r, 1);
        const gone = !groups[g].length;
        if (gone) groups.splice(g, 1);
        const at = gone ? Math.max(g - 1, 0) : g;
        drawGroups(`${rowSelector(at, Math.max((gone ? groups[at].length : r) - 1, 0))} [data-part="field"]`);
      } else {
        return;
      }
      later();
    });
    $("#rule-add-or", dialog).addEventListener("click", () => {
      groups.push([newRow()]);
      drawGroups(`${rowSelector(groups.length - 1, 0)} [data-part="field"]`);
      later();
    });
    $("#rule-priority", dialog).addEventListener("input", () => {
      paint();
      later();
    });
    for (const input of $$(".rule-test input, .rule-test select", dialog)) {
      input.addEventListener("input", later);
      input.addEventListener("change", later);
      // Enter there tests; it doesn't save the rule.
      input.addEventListener("keydown", (e) => {
        if (e.key === "Enter") e.preventDefault();
      });
    }
    $("#rule-category", dialog).addEventListener("click", async () => {
      const picked = await choose({
        title: "The rule's category",
        placeholder: "Type a category…",
        items: categoryItems(txnCategories, categories),
        current: categoryId,
      });
      if (picked !== null) {
        categoryId = picked;
        showCategory();
        paint();
        refresh();
      }
      $("#rule-category", dialog).focus();
    });
    refresh();
  };

  return form({
    title: rule ? `Edit rule ${rule.id}` : "New rule",
    fields,
    submit: rule ? "Save" : "Add the rule",
    errorFirst: true,
    init: wire,
    check: async () => {
      needConditions();
      needCategory = true;
      await checkPatterns();
      paint();
      const wrong = $$(".rule-conditions [aria-invalid=true], .labeled-rows [aria-invalid=true]", dialog);
      wrong[0]?.focus();
      return !wrong.length;
    },
    save: async () => {
      clearTimeout(timer);
      asked++; // an answer still on its way is about what is being saved
      const body = draft(categoryId);
      const saved = rule ? await api("PUT", `/rules/${rule.id}`, body) : await api("POST", "/rules", body);
      let preview = null;
      try {
        preview = await api("POST", "/rules/preview", { id: saved.id });
      } catch {
        // It is saved; without the preview, applying it is simply not offered.
      }
      return { rule: saved, preview };
    },
  });
}
