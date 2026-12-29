// Rules, shared by the Rules page and the Transactions page: the dialog that adds or
// edits a rule (with a live preview of what it would match), and applying a stored rule
// to the transactions it matches now. The server checks every rule the same way
// (`validate_rule`); the dialog shows its answer as the user types.

import { api } from "./tauri.js";
import { $, html, raw, render, messageOf, toast } from "./dom.js";
import { spinner } from "./spinner.js";
import { icon } from "./icons.js";
import { form } from "./form.js";
import { choose } from "./picker.js";
import { fullDate, money } from "./format.js";

export const FIELDS = { merchant: "Merchant", name: "Description", plaid_pfc: "Plaid category", account: "Account" };
export const KINDS = { contains: "contains", exact: "is", regex: "matches the regex" };

/** The default priority of a rule made by hand (the server's `DEFAULT_RULE_PRIORITY`). */
export const DEFAULT_PRIORITY = 100;

/** A rule's condition as a sentence: `Description contains "TRANSFER TO SAV"`. */
export function whenText(rule) {
  return `${FIELDS[rule.field] ?? rule.field} ${KINDS[rule.match_kind] ?? rule.match_kind} “${rule.pattern}”`;
}

/** A rule's spend bounds: "$10.00 to $50.00", "at least $10.00", or "" for none. */
export function spendText(rule) {
  const low = rule.min_spend && money(rule.min_spend);
  const high = rule.max_spend && money(rule.max_spend);
  if (low && high) return `${low} to ${high}`;
  if (low) return `at least ${low}`;
  if (high) return `at most ${high}`;
  return "";
}

/** A bound as the dialog's field shows it: "10.00", or "". */
const boundValue = (m) => (m ? String(m.amount) : "");

const plural = (n, one, many = `${one}s`) => `${n.toLocaleString()} ${n === 1 ? one : many}`;

/** What a preview says, in a line: "Matches 12 transactions: 10 would change, 2 chosen by hand stay." */
export function previewText(p) {
  if (!p.matches) return "Matches no transaction yet.";
  const kept = [
    p.already && `${p.already.toLocaleString()} already there`,
    p.manual && `${p.manual.toLocaleString()} chosen by hand`,
    p.earlier && `${p.earlier.toLocaleString()} decided by an earlier rule`,
  ].filter(Boolean);
  return `Matches ${plural(p.matches, "transaction")}: ${p.change ? `${p.change.toLocaleString()} would change` : "none would change"}${
    kept.length ? `; ${kept.join(", ")} stay` : ""}.`;
}

/** The picker's items for transaction categories, grouped by budget category, found by description too. */
function categoryItems(txnCategories, budgetCategories) {
  const parents = new Map(budgetCategories.map((c) => [c.id, c.name]));
  return txnCategories.filter((c) => !c.archived_at).map((c) => ({
    value: c.id, label: c.name, group: parents.get(c.budget_category_id) ?? "", keywords: c.description ?? "",
    detail: c.description ?? "",
  })).sort((a, b) => a.group.localeCompare(b.group) || a.label.localeCompare(b.label));
}

/** Whether `rule` (a draft) matches the text `text`, roughly as the server would. */
function draftMatches(rule, text) {
  const t = text.toLowerCase();
  const p = rule.pattern.toLowerCase();
  if (!p.trim()) return null;
  if (rule.match_kind === "exact") return t === p;
  if (rule.match_kind === "contains") return t.includes(p);
  try {
    return new RegExp(rule.pattern, "i").test(text);
  } catch {
    return null;
  }
}

/**
 * Adds a rule, or edits `rule`. `prefill` gives a new rule's starting values (from a
 * transaction). `categories` and `txnCategories` are the server's lists. Resolves with
 * the saved rule and its last preview, or null when cancelled.
 */
export async function ruleDialog({ rule = null, prefill = {}, categories, txnCategories }) {
  const start = rule ?? {
    field: "name", match_kind: "contains", pattern: "", transaction_category_id: null, priority: DEFAULT_PRIORITY,
    min_spend: null, max_spend: null, enabled: true, ...prefill,
  };
  let categoryId = start.transaction_category_id;
  const nameOf = (id) => txnCategories.find((c) => c.id === id)?.name;
  const parentOf = (id) => {
    const c = txnCategories.find((t) => t.id === id);
    return categories.find((b) => b.id === c?.budget_category_id)?.name;
  };
  let preview = null;
  let timer = null;
  let asked = 0;

  const option = (value, label, chosen) => html`<option value="${value}" ${value === chosen ? "selected" : ""}>${label}</option>`;
  const fields = html`
    <div class="rule-when">
      <div class="field">
        <label for="rule-field">When the</label>
        <select class="select" id="rule-field" name="field">
          ${Object.entries(FIELDS).map(([v, l]) => option(v, l.toLowerCase(), start.field))}
        </select>
      </div>
      <div class="field">
        <label for="rule-kind" class="sr-only">How it matches</label>
        <select class="select" id="rule-kind" name="match_kind">
          ${Object.entries(KINDS).map(([v, l]) => option(v, l, start.match_kind))}
        </select>
      </div>
    </div>
    <div class="field">
      <label for="rule-pattern">Text</label>
      <input class="input mono" id="rule-pattern" name="pattern" autocomplete="off" spellcheck="false" required value="${start.pattern}">
      <p class="hint">Case is ignored. A regex may match anywhere in the text.</p>
    </div>
    <div class="field rule-try">
      <label for="rule-try">Try it on</label>
      <input class="input" id="rule-try" autocomplete="off" spellcheck="false" placeholder="Paste a transaction's text">
      <p class="hint" id="rule-try-result" aria-live="polite"></p>
    </div>
    <div class="field">
      <label for="rule-category" id="rule-category-label">Its category is</label>
      <button type="button" class="btn rule-category" data-variant="outline" id="rule-category" aria-labelledby="rule-category-label rule-category"></button>
    </div>
    <fieldset class="field rule-spend">
      <legend>Only when the spend is</legend>
      <div class="rule-spend-row">
        <label for="rule-min" class="sr-only">At least</label>
        <input class="input" id="rule-min" name="min_spend" inputmode="decimal" autocomplete="off" placeholder="any" value="${boundValue(start.min_spend)}">
        <span class="muted">to</span>
        <label for="rule-max" class="sr-only">At most</label>
        <input class="input" id="rule-max" name="max_spend" inputmode="decimal" autocomplete="off" placeholder="any" value="${boundValue(start.max_spend)}">
      </div>
      <p class="hint">Purchases are positive, refunds and income negative. Leave both empty for any amount.</p>
    </fieldset>
    <div class="field">
      <label for="rule-priority">Priority</label>
      <input class="input rule-priority" id="rule-priority" name="priority" type="number" step="1" value="${start.priority}">
      <p class="hint">Lower is tried first; the first rule that matches decides. Yours start at ${DEFAULT_PRIORITY}, those from Plaid's categories at 900 and 1000.</p>
    </div>
    <div class="rule-preview" id="rule-preview" role="status" aria-live="polite"></div>`;

  /** The rule the form describes now, as the server takes it. */
  const draft = (dialog) => {
    const v = (id) => $(`#${id}`, dialog).value;
    const priority = Number.parseInt(v("rule-priority"), 10);
    return {
      field: v("rule-field"), match_kind: v("rule-kind"), pattern: v("rule-pattern"),
      ...(categoryId ? { category_id: categoryId } : {}),
      priority: Number.isFinite(priority) ? priority : DEFAULT_PRIORITY,
      min_spend: v("rule-min").trim() || null, max_spend: v("rule-max").trim() || null,
    };
  };

  /** Checks the draft with the server and shows what it would match. */
  const refreshPreview = async (dialog) => {
    const box = $("#rule-preview", dialog);
    const body = draft(dialog);
    const n = ++asked;
    if (!body.pattern.trim()) {
      preview = null;
      render(box, html`<p class="muted">Type the text to match to see what the rule would catch.</p>`);
      return;
    }
    if (!categoryId) {
      preview = null;
      // The server checks a regex once there is a whole rule to preview; say early if it is broken.
      let broken = null;
      if (body.match_kind === "regex") {
        try {
          new RegExp(body.pattern);
        } catch (e) {
          broken = e.message;
        }
      }
      render(box, broken
        ? html`<p class="rule-invalid">${raw(icon("circle-alert"))}<span>That is not a valid regular expression: ${broken}</span></p>`
        : html`<p class="muted">Choose its category to see what the rule would catch.</p>`);
      return;
    }
    render(box, html`<p class="muted">${spinner()} Checking…</p>`);
    try {
      const p = await api("POST", "/rules/preview", { ...(rule ? { id: rule.id } : {}), rule: body });
      if (n !== asked) return;
      preview = p;
      const outcome = { change: "changes", manual: "chosen by hand", already: "already there", earlier: "earlier rule" };
      render(box, html`<p>${previewText(p)}</p>
        ${p.recent.length ? html`<ul class="rule-matches">${p.recent.slice(0, 5).map((m) => html`<li>
          <span class="rule-match-name">${m.transaction.merchant_name || m.transaction.name}</span>
          <span class="muted">${fullDate(m.transaction.date)}</span>
          <span class="amount">${money(m.transaction.amount)}</span>
          <span class="badge" ${m.outcome === "change" ? "" : raw('data-variant="outline"')}>${outcome[m.outcome]}</span>
        </li>`)}</ul>` : ""}`);
    } catch (e) {
      if (n !== asked) return;
      preview = null;
      render(box, html`<p class="rule-invalid">${raw(icon("circle-alert"))}<span>${messageOf(e)}</span></p>`);
    }
  };

  const tryText = async (dialog) => {
    const text = $("#rule-try", dialog).value;
    const out = $("#rule-try-result", dialog);
    if (!text.trim()) {
      out.textContent = "";
      return;
    }
    const mine = draftMatches(draft(dialog), text);
    let now = "";
    try {
      const found = await api("GET", `/rules/test?text=${encodeURIComponent(text)}`);
      if (found.rule && found.rule.id !== rule?.id) now = ` Now rule ${found.rule.id} (${whenText(found.rule)}) sends it to ${found.category?.name ?? "?"}.`;
    } catch {
      // The test is a help, not a check: say only what the draft does.
    }
    out.textContent = `${mine === null ? "Type a valid pattern first." : mine ? "This rule matches it." : "This rule doesn't match it."}${now}`;
  };

  const showCategory = (dialog) => {
    const button = $("#rule-category", dialog);
    render(button, categoryId
      ? html`${raw(icon("tag"))}<span>${nameOf(categoryId)}</span><span class="muted">${
        parentOf(categoryId) && parentOf(categoryId) !== nameOf(categoryId) ? `in ${parentOf(categoryId)}` : ""}</span>`
      : html`${raw(icon("tag"))}<span class="rule-category-none">Choose a category…</span>`);
  };

  return form({
    title: rule ? `Edit rule ${rule.id}` : "New rule",
    description: "Rules are for what a category's description can't tell the decision model. A manual choice is never changed by a rule.",
    fields,
    submit: rule ? "Save" : "Add the rule",
    errorFirst: true,
    init: (dialog) => {
      dialog.classList.add("rule-dialog");
      showCategory(dialog);
      const later = () => {
        clearTimeout(timer);
        timer = setTimeout(() => refreshPreview(dialog), 250);
      };
      for (const el of dialog.querySelectorAll("#rule-field, #rule-kind, #rule-pattern, #rule-min, #rule-max, #rule-priority")) {
        el.addEventListener("input", later);
        el.addEventListener("change", later);
      }
      let tryTimer = null;
      // Enter there tries the text; it doesn't save the rule.
      $("#rule-try", dialog).addEventListener("keydown", (e) => {
        if (e.key === "Enter") e.preventDefault();
      });
      $("#rule-try", dialog).addEventListener("input", () => {
        clearTimeout(tryTimer);
        tryTimer = setTimeout(() => tryText(dialog), 250);
      });
      $("#rule-category", dialog).addEventListener("click", async () => {
        const picked = await choose({
          title: "The rule's category",
          placeholder: "Type a category…",
          items: categoryItems(txnCategories, categories),
          current: categoryId,
        });
        if (picked !== null) {
          categoryId = picked;
          showCategory(dialog);
          refreshPreview(dialog);
        }
        $("#rule-category", dialog).focus();
      });
      refreshPreview(dialog);
    },
    save: async () => {
      const dialog = $(".rule-dialog");
      const body = draft(dialog);
      if (!body.pattern.trim()) throw new Error("Type the text to match.");
      if (!categoryId) throw new Error("Choose the rule's category.");
      const saved = rule
        ? await api("PUT", `/rules/${rule.id}`, body)
        : await api("POST", "/rules", { ...body, category: nameOf(categoryId) });
      return { rule: saved, preview };
    },
  });
}

/**
 * Offers to run a just-saved rule over the transactions it would change now, and does
 * it: a confirm that says how many, then a toast that lists what moved. Resolves with
 * the number moved (0 when declined or nothing to do).
 */
export async function offerApply(rule, preview, txnCategories) {
  if (!rule.enabled || !preview?.change) return 0;
  const name = txnCategories.find((c) => c.id === rule.transaction_category_id)?.name ?? "its category";
  const go = await form({
    title: `Apply it to ${plural(preview.change, "existing transaction")}?`,
    description: `They move to ${name}, set by this rule. Transactions you chose a category for by hand stay as they are${
      preview.earlier ? `, and so do ${preview.earlier.toLocaleString()} an earlier rule decides` : ""}.`,
    fields: "",
    submit: "Apply",
    errorFirst: true,
    save: () => true,
  });
  if (!go) return 0;
  return applyRule(rule, txnCategories);
}

/** Runs stored `rule` over what it matches now and says what moved. */
export async function applyRule(rule, txnCategories) {
  const nameOf = (id) => (id === null ? "no category" : txnCategories.find((c) => c.id === id)?.name ?? `category ${id}`);
  try {
    const { changed, alerts } = await api("POST", `/rules/${rule.id}/apply`, {});
    if (!changed.length) {
      toast("info", "Nothing to change", "Every transaction the rule matches is already where it should be, or was chosen by hand.");
      return 0;
    }
    // What they had before, counted: a rule's matches mostly share one description.
    const before = new Map();
    for (const c of changed) before.set(c.from, (before.get(c.from) ?? 0) + 1);
    const parts = [...before].map(([from, n]) => (from === null ? `${n} had no category` : `${n} ${n === 1 ? "was" : "were"} in ${nameOf(from)}`));
    const sent = alerts?.subjects?.length ?? 0;
    const lines = [`${parts.join(", ")}.`];
    if (sent) lines.push(`${sent} budget ${sent === 1 ? "alert" : "alerts"} sent.`);
    toast("success", `Moved ${plural(changed.length, "transaction")} to ${nameOf(rule.transaction_category_id)}`, lines.join(" "));
    return changed.length;
  } catch (e) {
    toast("error", "The rule was not applied", messageOf(e));
    return 0;
  }
}
