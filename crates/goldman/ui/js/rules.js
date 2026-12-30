// How a rule reads, shared by the Rules page, the rule dialog (rule-dialog.js) and the
// Transactions page, and applying a stored rule to the transactions it matches now.
//
// A rule's conditions come at two levels: it matches when every condition of any one
// group of `when.any` holds. A condition is `{field, op, value}`, or
// `{field: "amount", op: "between", min?, max?}`, the amounts being dollars as text.

import { api } from "./tauri.js";
import { html, messageOf, toast } from "./dom.js";
import { form } from "./form.js";
import { statTiles } from "./results.js";
import { money } from "./format.js";

export const FIELDS = {
  merchant: "Merchant", name: "Description", plaid_pfc: "Plaid category", account: "Account", amount: "Amount",
};
/** The kinds a text condition can be; an amount condition is only ever "between". */
export const OPS = {
  contains: "contains", not_contains: "does not contain", exact: "is", not_exact: "is not", regex: "matches the regex",
};

/** The default priority of a rule made by hand (the server's `DEFAULT_RULE_PRIORITY`). */
export const DEFAULT_PRIORITY = 100;

const dollars = (amount) => money({ amount, currency: "USD" });

/** An amount condition's range: "$10.00 to $50.00", "at least $10.00", "at most $50.00". */
function range({ min, max }) {
  if (min && max) return `${dollars(min)} to ${dollars(max)}`;
  return min ? `at least ${dollars(min)}` : `at most ${dollars(max)}`;
}

/** One condition: `Description contains “TRANSFER TO SAV”`, `Amount at least $50.00`. */
function conditionText(c) {
  if (c.field === "amount") return `Amount ${range(c)}`;
  return `${FIELDS[c.field] ?? c.field} ${OPS[c.op] ?? c.op} “${c.value}”`;
}

/** A rule's conditions in one line, for a title or a search. */
export function whenText(rule) {
  return rule.when.any.map((g) => g.all.map(conditionText).join(" and ")).join(" or ");
}

/** A rule's conditions a line each, "and" or "or" beside each one after the first. */
export function whenList(rule) {
  const rows = rule.when.any.flatMap((group, g) =>
    group.all.map((condition, i) => ({ join: i ? "and" : g ? "or" : "", condition })));
  return html`<div class="when-list" ${rows.length > 1 ? "data-joined" : ""}>${rows.map(({ join, condition }) => html`
    <div class="when-row" data-join="${join}">${rows.length > 1 ? html`<span class="when-join">${join}</span>` : ""}<span>${conditionText(condition)}</span></div>`)}</div>`;
}

/**
 * Whether `rule` is one Plaid category condition, with or without an amount range: what
 * `goldman rules init` makes (the server's `Conditions::simple`).
 */
export function isPlaidRule(rule) {
  const [group, ...others] = rule.when.any;
  if (!group || others.length || group.all.length > 2) return false;
  const text = group.all.filter((c) => c.field !== "amount");
  return text.length === 1 && text[0].field === "plaid_pfc";
}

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

/** A preview's counts by what the rule would do, for `statTiles`; zeros are left out. */
export function countTiles(p) {
  return [
    { label: "Will change", value: p.change },
    { label: "Already there", value: p.already },
    { label: "Earlier rule", value: p.earlier },
    { label: "Set by hand", value: p.manual },
  ].filter((tile) => tile.value);
}

/**
 * Offers to run a just-saved rule over the transactions it would change now, and does
 * it: a confirm with the counts, then a toast that lists what moved. Resolves with the
 * number moved (0 when declined or nothing to do).
 */
export async function offerApply(rule, preview, txnCategories) {
  if (!rule.enabled || !preview?.change) return 0;
  const name = txnCategories.find((c) => c.id === rule.transaction_category_id)?.name
    ?? `category ${rule.transaction_category_id}`;
  const go = await form({
    title: "Apply to existing transactions?",
    fields: html`<p>Matching transactions will move to the <strong>${name}</strong> category. Transactions you categorized by hand won't change.</p>
      ${statTiles([{ label: "New category", value: name, wide: true }, ...countTiles(preview)])}`,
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
