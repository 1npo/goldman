// The theme. A choice is what the user picks: "day", "dusk", or "night"; "system", which
// follows the desktop (night when it is dark, else day); or "auto", which goes by the
// time of day. The theme is what is on screen: day, dusk, or night, as a class on <html>
// that themes.css keys its palettes on. Dusk and night also set `dark`, Basecoat's flag
// for its dark component rules.

/** The choices, in the order the theme buttons and the cycle key use. */
export const THEMES = ["day", "dusk", "night", "auto", "system"];

const APPLIED = ["day", "dusk", "night"];

/** The old names, which a config file may still hold. */
const ALIASES = { light: "day", dark: "night" };

/** The longest `auto` waits before it looks at the clock again: a timer stands still
    while the computer sleeps, and knows nothing of a clock that was changed. */
const LONGEST_WAIT = 60_000;

const query = window.matchMedia("(prefers-color-scheme: dark)");
let choice = "system";
let applied = null;
let hours = { day: "07:00", dusk: "18:00", night: "21:00" };
let timer = null;

/** `date`'s local time as "HH:MM", which sorts as the times do. */
const clock = (date) =>
  `${String(date.getHours()).padStart(2, "0")}:${String(date.getMinutes()).padStart(2, "0")}`;

/** The theme `choice` gives: `dark` is the desktop's setting, `now` a Date, `hours` the auto hours. */
export function themeFor(choice, { dark, now, hours }) {
  if (choice === "system") return dark ? "night" : "day";
  if (choice !== "auto") return choice;
  const time = clock(now);
  if (time < hours.day || time >= hours.night) return "night";
  return time < hours.dusk ? "day" : "dusk";
}

/** When `auto` next switches after `now`: the Date of the next of the three auto hours. */
export function nextBoundary(now, hours) {
  const at = (days, time) => {
    const [h, m] = time.split(":").map(Number);
    return new Date(now.getFullYear(), now.getMonth(), now.getDate() + days, h, m);
  };
  const today = [hours.day, hours.dusk, hours.night].map((time) => at(0, time));
  return today.find((date) => date > now) ?? at(1, hours.day);
}

/** Shows the theme the choice gives now, and for `auto` sets the timer for the next one. */
function apply() {
  const now = new Date();
  const theme = themeFor(choice, { dark: query.matches, now, hours });
  clearTimeout(timer);
  timer = choice === "auto"
    ? setTimeout(apply, Math.min(nextBoundary(now, hours) - now, LONGEST_WAIT))
    : null;
  // Even a class set to what it was makes Basecoat redraw the charts.
  if (theme === applied) return;
  applied = theme;
  const classes = document.documentElement.classList;
  for (const name of APPLIED) classes.toggle(name, name === theme);
  classes.toggle("dark", theme !== "day");
  document.dispatchEvent(new CustomEvent("goldman:themechange", { detail: { theme } }));
}

query.addEventListener("change", apply);
document.addEventListener("visibilitychange", () => {
  if (!document.hidden) apply();
});

export function setTheme(name) {
  choice = ALIASES[name] ?? name;
  apply();
}

/** Sets when `auto` switches: {day, dusk, night}, each "HH:MM". */
export function setAutoHours({ day, dusk, night }) {
  hours = { day, dusk, night };
  apply();
}

/** The choice: one of THEMES. */
export function currentTheme() {
  return choice;
}

/** The theme on screen: day, dusk, or night. */
export function appliedTheme() {
  return applied;
}
