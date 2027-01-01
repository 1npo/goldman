// The Budgets view's Overview card: the month's income and spending as two bars, then
// the sums they come from (Income, Spend, Remaining). Every segment of a bar is a line
// of a sum, and every sum adds up in whole cents.

import { html, raw } from "./dom.js";
import { cents, centsOf, day, money } from "./format.js";

const SOURCES = { paychecks: "Paychecks", other: "Other" };

const usd = (value) => money(cents(value));
const signed = (value) => `${value > 0 ? "+" : ""}${usd(value)}`;
const isBad = (state) => state === "over" || state === "short";

/** The numbers of a month's plan (from `GET /budgets/plan`), in cents. */
export function sums(plan) {
  const income = { plan: centsOf(plan.expected_income), actual: centsOf(plan.income) };
  // Interest is a contribution, not income: it pays for part of the target.
  const interest = { plan: centsOf(plan.interest.expected), actual: centsOf(plan.interest.received) };
  const cap = centsOf(plan.spending_cap), spent = centsOf(plan.spent);
  const target = centsOf(plan.contribution_target), given = centsOf(plan.contributed);
  const over = Math.max(spent - cap, 0);
  // Contributions fill the target, then the surplus (what no budget claims, so it is
  // never planned), and the rest is excess. `room` is how much of it there is to fill.
  const surplus = Math.max(centsOf(plan.unallocated), 0);
  const toTarget = Math.min(given, target);
  const toSurplus = Math.min(given - toTarget, surplus);
  const extra = given - toTarget - toSurplus;

  const groups = [{
    kind: "spend", name: "Categories", plan: cap, actual: spent, state: over ? "over" : "",
    parts: [
      { kind: "spend", name: "Budget", plan: cap, actual: spent - over, planned: true },
      over && { kind: "over", name: "Excess", plan: 0, actual: over },
    ].filter(Boolean),
  }];
  if (target || given || surplus) {
    let state = "met";
    if (given < target) state = "short";
    else if (given > target) state = "gain";
    groups.push({
      kind: "give", name: "Contributions", plan: target, actual: given, state,
      parts: [
        { kind: "give", name: "Target", plan: target, actual: toTarget, planned: true },
        surplus && { kind: "surplus", name: "Surplus", plan: 0, actual: toSurplus, room: surplus },
        extra && { kind: "extra", name: "Excess", plan: 0, actual: extra },
      ].filter(Boolean),
    });
  }
  const spend = { plan: cap + target, actual: spent + given };
  return {
    income, interest, groups, spend, over: over > 0,
    sources: plan.sources.map((s) => ({
      name: SOURCES[s.kind] ?? s.kind, plan: centsOf(s.expected), actual: centsOf(s.received),
    })),
    left: {
      plan: income.plan + interest.plan - spend.plan,
      actual: income.actual + interest.actual - spend.actual,
    },
  };
}

const size = (part) => part.room ?? Math.max(part.plan, part.actual);
const width = (group) => group.parts.reduce((sum, part) => sum + size(part), 0);
const share = (part, whole) => (whole > 0 ? Math.max(part / whole, 0) * 100 : 0).toFixed(3);

/** A bar's piece, whose tip the keyboard reaches too: a Tab stop named by its `title`. */
const focusable = (key, title) =>
  html`tabindex="0" role="img" data-focus="${key}" aria-label="${title}" title="${title}"`;

function segment(part, whole) {
  const goal = part.room ?? part.plan;
  const short = part.kind === "give" && part.actual < part.plan;
  return html`<div class="month-part${part.planned ? " planned" : ""}${short ? " short" : ""}" data-kind="${part.kind}"
    data-width="${share(size(part), whole)}" ${focusable(`month-part:${part.kind}-${part.name}`, `${part.name}: ${usd(part.actual)}${goal ? ` of ${usd(goal)}` : ""}`)}>
    <span data-width="${share(part.actual, size(part))}"></span></div>`;
}

/**
 * A group's bracket under the bar: its total, and its parts when it has several. A part of
 * the contributions is named under its own segment; the categories' budget and excess sit
 * side by side at the start, so that the excess isn't taken for a contribution.
 */
function groupLabel(group, whole) {
  const split = group.parts.length > 1;
  return html`<div class="month-group" data-width="${share(width(group), whole)}">
    <p class="month-label">${split ? "" : html`<i data-kind="${group.kind}"></i>`}${group.name}</p>
    <p><strong>${usd(group.actual)}</strong> <span class="muted">of ${usd(group.plan)}</span></p>
    ${split ? html`<div class="month-slots">${group.parts.map((part) => html`<div ${group.kind === "spend" ? "" : raw(`data-width="${share(size(part), width(group))}"`)}>
      <span class="month-label"><i data-kind="${part.kind}"></i>${part.name}</span><span>${usd(size(part))}</span></div>`)}</div>` : ""}
  </div>`;
}

function bars(m, upcoming) {
  const { income, spend, groups } = m;
  const whole = Math.max(income.plan, groups.reduce((sum, g) => sum + width(g), 0));
  const coming = income.plan - income.actual;
  const expected = upcoming.map((u) => `${day(u.date)}: ${u.name}, ${money(u.amount)}`).join("\n");
  return html`<section class="sum-card month-bars" aria-label="Income and spending">
    <h4 class="bar-name of-income">Income</h4>
    <div>
      <div class="income-labels" data-width="${share(income.plan, whole)}">
        <div><span class="month-label">Received</span><strong>${usd(income.actual)}</strong></div>
        <div ${expected ? html`tabindex="0" role="group" data-focus="expected-income" title="Still expected\n${expected}"` : ""}><span class="month-label">Expected</span><strong>${usd(income.plan)}</strong></div>
      </div>
      <div class="income-bar"><span data-width="${share(income.actual, whole)}" ${focusable("income-received", `Received ${usd(income.actual)}`)}></span>
        ${coming > 0 ? html`<b data-width="${share(coming, whole)}" ${focusable("income-coming", `Still to come ${usd(coming)}`)}></b>` : ""}</div>
    </div>
    <h4 class="bar-name of-spend">Spend</h4>
    <div>
      <div class="allocated" data-width="${share(spend.plan, whole)}"><span class="month-label">Allocated</span>
        <p><strong>${usd(spend.plan)}</strong></p></div>
      <div class="month-bar">${groups.flatMap((g) => g.parts).map((part) => segment(part, whole))}</div>
      <div class="month-groups">${groups.map((g) => groupLabel(g, whole))}</div>
    </div>
  </section>`;
}

const num = (text, tone = "") => html`<td class="num ${tone}">${text}</td>`;

function line(l, first, mark) {
  const bad = isBad(l.state) ? "negative" : "";
  return html`<tr class="${l.part ? "part" : ""}${l.last ? " last" : ""}"><td class="op">${first || l.part ? "" : l.sign ?? "+"}</td>
    <th scope="row">${l.kind ? html`<i data-kind="${l.kind}"></i>` : ""}${l.name}${l.state ? mark(l.state === "gain" ? "met" : l.state) : ""}</th>
    ${num(usd(l.plan))}${num(usd(l.actual), bad)}${num(signed(l.actual - l.plan), `diff ${bad || (l.state === "gain" ? "positive" : "")}`)}</tr>`;
}

/** One sum: its lines, then their total. `tones` colors the total's three amounts. */
function sum(title, [planned, actual], lines, total, tones, mark) {
  return html`<section class="sum-card"><table class="ledger">
    <thead><tr><th scope="colgroup" colspan="2">${title}</th>${[planned, actual, "Difference"].map((h) => html`<th scope="col" class="num">${h}</th>`)}</tr></thead>
    <tbody>${lines.map((l, n) => line(l, n === 0, mark))}
      <tr class="total"><td class="op">=</td><th scope="row">Total</th>
        ${num(usd(total.plan), tones.plan)}${num(usd(total.actual), tones.actual)}${num(signed(total.actual - total.plan), `diff ${tones.diff ?? ""}`)}</tr>
    </tbody></table></section>`;
}

/** The card. `mark(standing)` is the icon that goes with a standing. */
export function overview(plan, mark) {
  const m = sums(plan);
  const { income, interest, spend, left } = m;
  const spendLines = m.groups.flatMap((g) => [g, ...(g.parts.length > 1
    ? g.parts.map((part, n) => ({ ...part, part: true, last: n === g.parts.length - 1 })) : [])]);
  let past = "";
  if (spend.actual > spend.plan) past = m.over ? "negative" : "positive";
  return html`<section class="card sums overview" aria-labelledby="overview-title">
    <h3 id="overview-title">Overview</h3>
    ${bars(m, plan.upcoming)}
    ${sum("Income", ["Expected", "Received"], m.sources, income, {}, mark)}
    ${sum("Spend", ["Plan", "Actual"], spendLines, spend, { diff: past }, mark)}
    ${sum("Remaining", ["Plan", "Actual"], [
      { name: "Income", ...income },
      ...(interest.plan || interest.actual ? [{ name: "Interest", ...interest }] : []),
      { name: "Spend", sign: "−", ...spend },
    ], left, { plan: left.plan < 0 ? "negative" : "", actual: left.actual < 0 && m.over ? "negative" : "" }, mark)}
  </section>`;
}
