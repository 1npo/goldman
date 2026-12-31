// What the Amazon import dialog (amazon-import.js) works out from an export's rows,
// [{kind, date, cents}]: what each kind holds between two days, and the timeline's months
// or years. No DOM here. Days are `YYYY-MM-DD`, which compare as text, and both ends of a
// range are included, and until both ends are days it holds nothing.

import { addDays, dayOf, dayText, isDay } from "./format.js";

/** The kinds of order data, in the order shown: [value the app takes, label]. */
export const KINDS = [["orders", "Orders"], ["digital", "Digital Orders"], ["returns", "Returns"]];

export const isZip = (name) => /\.zip$/i.test(name);

const within = (row, from, to) => isDay(from) && isDay(to) && row.date >= from && row.date <= to;

/** Why `from` to `to` isn't a range, short enough to stand beside the fields, or null when
 * it is one. */
export function rangeProblem(from, to) {
  for (const [name, text] of [["From", from], ["To", to]]) {
    if (!isDay(text)) return `${name}: use YYYY-MM-DD`;
  }
  return from > to ? "From is after To" : null;
}

/** The first and last day of any row, or null for none. */
export function span(rows) {
  if (!rows.length) return null;
  let [first, last] = [rows[0].date, rows[0].date];
  for (const { date } of rows) {
    if (date < first) first = date;
    if (date > last) last = date;
  }
  return { first, last };
}

/** The range first offered: from `since` (the oldest transaction from anywhere else), or
 * with none from the first row, to the last row. */
export function preset(rows, since) {
  const all = span(rows);
  return { from: since ?? all?.first ?? "", to: all?.last ?? "" };
}

/** What `kind` holds from `from` to `to`: {count, cents, first, last}. */
export function summary(rows, kind, from, to) {
  const found = rows.filter((r) => r.kind === kind && within(r, from, to));
  const days = span(found);
  return {
    count: found.length,
    cents: found.reduce((sum, r) => sum + r.cents, 0),
    first: days?.first ?? null,
    last: days?.last ?? null,
  };
}

/** How many rows an import of `kinds` from `from` to `to` takes. */
export function selected(rows, kinds, from, to) {
  return rows.filter((r) => kinds.has(r.kind) && within(r, from, to)).length;
}

/** The first day of the month or year after the one starting on `start`. */
function following(start, unit) {
  const date = dayOf(start);
  if (unit === "year") date.setUTCFullYear(date.getUTCFullYear() + 1);
  else date.setUTCMonth(date.getUTCMonth() + 1);
  return dayText(date);
}

/**
 * The months or years (`unit`) from the first row to the last, empty ones too: each
 * {start, end, counts: {orders, digital, returns}, out}, `counts` being the rows an
 * import of `kinds` from `from` to `to` takes and `out` the ones it leaves.
 */
export function buckets(rows, unit, kinds, from, to) {
  const all = span(rows);
  if (!all) return [];
  const startOf = (day) => (unit === "year" ? `${day.slice(0, 4)}-01-01` : `${day.slice(0, 7)}-01`);
  const found = new Map();
  for (let start = startOf(all.first); start <= all.last; start = following(start, unit)) {
    found.set(start, {
      start, end: addDays(following(start, unit), -1), counts: { orders: 0, digital: 0, returns: 0 }, out: 0,
    });
  }
  for (const row of rows) {
    const bucket = found.get(startOf(row.date));
    if (kinds.has(row.kind) && within(row, from, to)) bucket.counts[row.kind] += 1;
    else bucket.out += 1;
  }
  return [...found.values()];
}

/**
 * Where `from` to `to` lies across buckets of equal width, as fractions of the whole:
 * {left, right}. Each day has its own share of its bucket. Null when it shows nothing.
 */
export function place(list, from, to) {
  if (!list.length || !isDay(from) || !isDay(to) || from > to) return null;
  const at = (day, after) => {
    if (day < list[0].start) return 0;
    const i = list.findIndex((b) => day <= b.end);
    if (i < 0) return 1;
    const days = (a, b) => (dayOf(b) - dayOf(a)) / 86400000;
    return (i + (days(list[i].start, day) + (after ? 1 : 0)) / (days(list[i].start, list[i].end) + 1)) / list.length;
  };
  const [left, right] = [at(from, false), at(to, true)];
  return right > left ? { left, right } : null;
}

/** The top of the chart's scale: the fullest bucket, rounded up to a ten by month and to
 * a fifty by year. */
export function ceiling(list, unit) {
  const step = unit === "year" ? 50 : 10;
  const most = Math.max(0, ...list.map((b) => b.counts.orders + b.counts.digital + b.counts.returns + b.out));
  return Math.max(step, Math.ceil(most / step) * step);
}

/** The days after an arrow key moves the `end` ("from" or "to") of the range by `by` days:
 * not past its other end, and no further out than the rows, whose span is `days`. */
export function nudged(from, to, end, by, { first, last }) {
  if (end === "from") {
    const [low, day] = [from < first ? from : first, addDays(from, by)];
    return { from: day > to ? to : day < low ? low : day };
  }
  const [high, day] = [to > last ? to : last, addDays(to, by)];
  return { to: day < from ? from : day > high ? high : day };
}

/** The bucket a fraction of the timeline's width falls in. */
export const bucketAt = (list, fraction) => Math.min(list.length - 1, Math.max(0, Math.floor(fraction * list.length)));

/** The days buckets `a` to `b` cover, in either order, kept within the rows' own days. */
export function daysOf(list, a, b, { first, last }) {
  const [low, high] = a < b ? [a, b] : [b, a];
  return {
    from: list[low].start > first ? list[low].start : first,
    to: list[high].end < last ? list[high].end : last,
  };
}

/** The first and last bucket that `from` to `to` touches. */
export function touched(list, from, to) {
  const index = (day) => {
    const i = list.findIndex((b) => day <= b.end);
    return i < 0 ? list.length - 1 : i;
  };
  return [index(from), index(to)];
}

/**
 * The days a drag on the timeline gives with the pointer over bucket `here`, as
 * {from?, to?}. The drag is what the press found: the `part` taken hold of ("from" or "to"
 * for an end of the range, "range" for all of it, "new" to draw one), the bucket under it
 * (`start`), and, but for "new", the range's first and last bucket (`i`, `j`) and days
 * (`from`, `to`). `days` is the rows' own span.
 */
export function dragged(list, { part, start, i, j, from, to }, here, days) {
  if (part === "from") return { from: daysOf(list, Math.min(here, j), j, days).from };
  if (part === "to") return { to: daysOf(list, i, Math.max(here, i), days).to };
  if (part === "new") return daysOf(list, start, here, days);
  const by = Math.max(-i, Math.min(here - start, list.length - 1 - j));
  // A range that stays put keeps its days: whole months would add to it.
  return by ? daysOf(list, i + by, j + by, days) : { from, to };
}

/**
 * What a press on bucket `start` takes hold of, for [dragged]: an end of the range when
 * it is on that end's `handle`, all of it when inside, else a new one. A range over the
 * whole timeline has nowhere to move, so a press inside it draws a new one.
 */
export function pressed(list, from, to, start, handle) {
  if (!place(list, from, to)) return { part: "new", start };
  const [i, j] = touched(list, from, to);
  const inside = start >= i && start <= j && (i > 0 || j < list.length - 1);
  return { part: handle ?? (inside ? "range" : "new"), start, i, j, from, to };
}

/** The labels under a timeline, in order: the bucket each starts at (`i`) and the middle of
 * what it names, as a fraction of the width (`at`). Each month of a short monthly timeline,
 * else each year, leaving out one that would run into a fuller neighbour. */
export function ticks(list, unit) {
  const months = unit === "month" && list.length <= 18;
  const named = [];
  list.forEach((b, i) => {
    const last = named.at(-1);
    if (!months && last && list[last.i].start.slice(0, 4) === b.start.slice(0, 4)) last.size += 1;
    else named.push({ i, size: 1 });
  });
  const gap = months ? 0.05 : 0.07;
  const marked = [];
  for (const tick of named) {
    tick.at = (tick.i + tick.size / 2) / list.length;
    const last = marked.at(-1);
    if (last && tick.at - last.at < gap) {
      if (tick.size <= last.size) continue;
      marked.pop();
    }
    marked.push(tick);
  }
  return marked.map(({ i, at }) => ({ i, at }));
}

/** `bytes` of a name as base64 of its UTF-8, which is all an IPC header carries. */
export const headerName = (name) => btoa(String.fromCharCode(...new TextEncoder().encode(name)));
