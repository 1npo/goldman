// How values read: instants in the local time zone, money as the server sends it,
// days and periods as the server names them (the server's days are civil dates, so
// they are formatted in UTC to stay the same day everywhere).

// Times of day are on a 12-hour clock, whatever the locale uses; a log's are not.
const dateTime = new Intl.DateTimeFormat(undefined, {
  year: "numeric", month: "short", day: "numeric", hour: "numeric", minute: "2-digit", hour12: true,
});

/** An RFC 3339 instant as a local date and time; "—" for none. */
export function when(instant) {
  if (!instant) return "—";
  const date = new Date(instant);
  return Number.isNaN(date.getTime()) ? instant : dateTime.format(date);
}

const shortTime = new Intl.DateTimeFormat(undefined, {
  month: "short", day: "numeric", hour: "numeric", minute: "2-digit", hour12: true,
});

const timeOnly = new Intl.DateTimeFormat(undefined, { hour: "numeric", minute: "2-digit", hour12: true });

/** A Date's local time of day: "9:00 PM". */
export function clockTime(date) {
  return timeOnly.format(date);
}

/** An instant for a table column: "Dec 20, 1:46 PM", with the year (as `when`) when it
 * isn't this year's; "—" for none. */
export function whenShort(instant) {
  if (!instant) return "—";
  const date = new Date(instant);
  if (Number.isNaN(date.getTime())) return instant;
  return date.getFullYear() === new Date().getFullYear() ? shortTime.format(date) : dateTime.format(date);
}

const exactTime = new Intl.DateTimeFormat(undefined, {
  month: "short", day: "2-digit", hour: "2-digit", minute: "2-digit", second: "2-digit", hourCycle: "h23",
});

/** An instant to the second, for a log: "Dec 20, 13:46:05". */
export function whenExact(instant) {
  const date = new Date(instant);
  return Number.isNaN(date.getTime()) ? String(instant) : exactTime.format(date);
}

/** How long `ms` is, in its two largest units: "3 d 4 h", "2 min 5 s", "0.4 s". */
export function duration(ms) {
  const seconds = Math.max(ms, 0) / 1000;
  if (seconds < 10) return `${seconds.toFixed(1)} s`;
  let left = Math.round(seconds);
  const parts = [];
  for (const [unit, length] of [["d", 86400], ["h", 3600], ["min", 60], ["s", 1]]) {
    const n = Math.floor(left / length);
    left -= n * length;
    if (n) parts.push(`${n} ${unit}`);
    else if (parts.length) break;
    if (parts.length === 2) break;
  }
  return parts.join(" ");
}

/** A file's size: "812 kB", "4.2 MB". */
export function size(bytes) {
  let n = bytes, unit = "B";
  for (const next of ["kB", "MB", "GB"]) {
    if (n < 1000) break;
    n /= 1000;
    unit = next;
  }
  return `${n < 10 && unit !== "B" ? n.toFixed(1) : Math.round(n)} ${unit}`;
}

const civil = (options) => new Intl.DateTimeFormat(undefined, { timeZone: "UTC", ...options });
const shortDay = civil({ month: "short", day: "numeric" });
const fullDay = civil({ year: "numeric", month: "short", day: "numeric" });
const weekday = civil({ weekday: "short", month: "short", day: "numeric" });
const monthYear = civil({ year: "numeric", month: "long" });

/** A `YYYY-MM-DD` day as a Date at midnight UTC. */
export function dayOf(text) {
  return new Date(`${text}T00:00:00Z`);
}

/** A `YYYY-MM-DD` day with its weekday: "Fri, Jan 1". */
export function weekdayDate(text) {
  return weekday.format(dayOf(text));
}

/** The month a `YYYY-MM-DD` day is in: "January 2027". */
export function monthName(text) {
  return monthYear.format(dayOf(text));
}

/** Whether `text` is a real day written `YYYY-MM-DD`. */
export function isDay(text) {
  if (!/^\d{4}-\d{2}-\d{2}$/.test(text)) return false;
  const date = dayOf(text);
  return !Number.isNaN(date.getTime()) && dayText(date) === text;
}

/** A Date at midnight UTC as `YYYY-MM-DD`. */
export function dayText(date) {
  return date.toISOString().slice(0, 10);
}

/** The day `n` days after `text` (before, when negative). */
export function addDays(text, n) {
  const date = dayOf(text);
  date.setUTCDate(date.getUTCDate() + n);
  return dayText(date);
}

/** Today in this device's time zone, as `YYYY-MM-DD`. */
export function today() {
  const now = new Date();
  return dayText(new Date(Date.UTC(now.getFullYear(), now.getMonth(), now.getDate())));
}

/** A day for a table: "Nov 21", with the year when it isn't this year's. */
export function day(text) {
  if (!text) return "—";
  const date = dayOf(text);
  if (Number.isNaN(date.getTime())) return text;
  return text.slice(0, 4) === today().slice(0, 4) ? shortDay.format(date) : fullDay.format(date);
}

const monthDay = civil({ month: "short", day: "2-digit" });

/** A day as its year and its month and day, for a narrow column: ["2026", "Nov 05"]. */
export function yearAndDay(text) {
  return [text.slice(0, 4), monthDay.format(dayOf(text))];
}

/** A day with its year: "Nov 21, 2026". */
export function fullDate(text) {
  return text ? fullDay.format(dayOf(text)) : "—";
}

/** A period `{kind, start, end}` (end exclusive) by name: "November 2026", "Q4 2026". */
export function periodName({ kind, start, end }) {
  const first = dayOf(start);
  const year = first.getUTCFullYear();
  switch (kind) {
    case "month": return monthYear.format(first);
    case "quarter": return `Q${Math.floor(first.getUTCMonth() / 3) + 1} ${year}`;
    case "year": return String(year);
    case "week": return `Week of ${fullDay.format(first)}`;
    default: return `${fullDate(start)} – ${fullDate(addDays(end, -1))}`;
  }
}

/** The days a period covers, for a subtitle: "Nov 16 – Nov 22, 2026". */
export function periodDays({ start, end }) {
  const last = addDays(end, -1);
  return start.slice(0, 4) === last.slice(0, 4)
    ? `${shortDay.format(dayOf(start))} – ${fullDay.format(dayOf(last))}`
    : `${fullDay.format(dayOf(start))} – ${fullDay.format(dayOf(last))}`;
}

const formatters = new Map();

/** Money `{amount, currency}` as "$1,234.56" (or "−$12.00"); exact, from the text. */
export function money(value) {
  if (!value) return "—";
  const { amount, currency } = value;
  const negative = amount.startsWith("-");
  const [whole, cents = ""] = amount.replace(/^[-+]/, "").split(".");
  let format = formatters.get(currency);
  if (!format) {
    format = new Intl.NumberFormat(undefined, { style: "currency", currency });
    formatters.set(currency, format);
  }
  // Format the whole part as a number (exact up to 2^53), then put the cents back.
  const parts = format.formatToParts(Number(whole));
  const decimal = format.formatToParts(1.5).find((p) => p.type === "decimal")?.value ?? ".";
  const fraction = format.resolvedOptions().maximumFractionDigits;
  let text = "";
  for (const p of parts) {
    if (p.type === "fraction" || p.type === "decimal") continue;
    text += p.value;
    if (p.type === "integer" && parts.findLast((q) => q.type === "integer") === p && fraction) {
      text += decimal + cents.padEnd(fraction, "0").slice(0, fraction);
    }
  }
  return negative ? `−${text}` : text;
}

/** An amount's value as a number, for sorting and bars only (never for display). */
export function amountOf(value) {
  return value ? Number(value.amount) : NaN;
}

/** A server's amount in whole cents, for sums and differences. */
export function centsOf(value) {
  return Math.round(amountOf(value) * 100);
}

/**
 * A typed amount in whole cents, read as the server reads it (`Money::parse`): an optional
 * sign and `$`, comma thousands, at most two decimals. Null when it isn't one.
 */
export function typedCents(text) {
  const found = text.trim().match(/^([+-])?\$?(-)?((?:\d{1,3}(?:,\d{3})+|\d*)(?:\.\d{1,2})?)$/);
  if (!found || !found[3] || (found[1] && found[2])) return null;
  const n = centsOf({ amount: found[3].replaceAll(",", "") });
  return found[1] === "-" || found[2] ? -n : n;
}

/** A fraction as a whole percent: "53%". */
export function percent(fraction) {
  const n = Math.round(fraction * 100);
  return n < 0 ? `−${-n}%` : `${n}%`;
}

/** Whole cents as money: `cents(-1250)` is `{amount: "-12.50", currency: "USD"}`. */
export function cents(n, currency = "USD") {
  const sign = n < 0 ? "-" : "";
  const abs = Math.abs(Math.round(n));
  return { amount: `${sign}${Math.floor(abs / 100)}.${String(abs % 100).padStart(2, "0")}`, currency };
}

/** A change as a signed whole percent: "+12%", "−5%", "0%"; "—" for none. */
export function change(fraction) {
  if (fraction === null || fraction === undefined || Number.isNaN(fraction)) return "—";
  const n = Math.round(fraction * 100);
  return n > 0 ? `+${n}%` : n < 0 ? `−${-n}%` : "0%";
}

const axisFormats = new Map();

/**
 * A number of dollars for a chart's axis: "$1.2K". Not exact; never for figures. `step`
 * is how far apart the labels are: under $100, "$21.1K" would name several of them, so
 * they are written out ("$21,140").
 */
export function axisMoney(value, step = Infinity, currency = "USD") {
  if (step < 100 && Math.abs(value) >= 1000) {
    return new Intl.NumberFormat(undefined, { style: "currency", currency, maximumFractionDigits: step < 1 ? 2 : 0 }).format(value);
  }
  let format = axisFormats.get(currency);
  if (!format) {
    format = new Intl.NumberFormat(undefined, {
      style: "currency", currency, notation: "compact", maximumFractionDigits: 1,
    });
    axisFormats.set(currency, format);
  }
  return format.format(value);
}

/** A month (a period of kind month) by its short name: "Nov", with "’25" off this year. */
export function monthShort(start) {
  const date = dayOf(start);
  const name = civil({ month: "short" }).format(date);
  return start.slice(0, 4) === today().slice(0, 4) ? name : `${name} ’${start.slice(2, 4)}`;
}

/**
 * Why a call to the server at `url` failed, for a message that has already named the
 * server: the bridge's message without its own opening.
 */
export function reasonOf(error, url) {
  const prefix = `Cannot reach the server at ${url}: `;
  const why = error?.message ?? String(error);
  return why.startsWith(prefix) ? why.slice(prefix.length) : why;
}
