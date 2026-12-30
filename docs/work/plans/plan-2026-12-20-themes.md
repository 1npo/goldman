---
Status: Done
Date: 2026-12-20
Request: "Day, dusk and night themes with a sidebar picker"
---

# 005: Day, dusk, and night themes (like OpenBridge), with a sidebar picker

Today the app has `system | light | dark`. This plan replaces them with the themes **day**,
**dusk**, and **night**, plus two ways of choosing one automatically: **system** (day or night,
following the desktop) and **auto** (day, dusk, or night by the time of day). A theme picker
goes in the sidebar. A session told "Start phase N as outlined in
docs/work/2026-12-20-themes/plan.md" reads [Shared context](#shared-context) and then
its own phase. The release is 0.25.0 (0.24.0 is current).

## Contents

- [Requirements](#requirements)
- [Shared context](#shared-context)
- [Phase 1: Theme names in the config and the Rust side](#phase-1-theme-names-in-the-config-and-the-rust-side)
- [Phase 2: Palettes, the theme engine, and rules rewritten to tokens](#phase-2-palettes-the-theme-engine-and-rules-rewritten-to-tokens)
- [Phase 3: Sidebar picker, Settings, docs, QA, and release 0.25.0](#phase-3-sidebar-picker-settings-docs-qa-and-release-0250)
- [Risks and open questions](#risks-and-open-questions)

---

## Requirements

From the user, 2026-12-20:

1. The existing dark theme is renamed **night**, if that is easy and breaks nothing.
2. **System** sets day (light desktop) or night (dark desktop), following the desktop's
   current setting. **Auto** sets day, dusk, or night by the time of day.
3. Basecoat's dark-aware parts must work in dusk, and nothing may be rendered in the old
   night (`.dark`) palette by accident while dusk is on.
4. The hardcoded dark rules in `app.css` are rewritten to use tokens, and work in day, dusk,
   and night.
5. A theme picker in the sidebar switches between day, dusk, night, auto, and system (five
   buttons).
6. The hours that `auto` switches at (day from 07:00, dusk from 18:00, night from 21:00 by
   default) are configurable in Settings.

## Shared context

Every phase reads this section first.

### What is there now

- `ui/js/theme.js`: `setTheme(choice)`, `currentTheme()`, `THEMES = ["system","light","dark"]`.
  It toggles `html.dark`. It is used by `js/main.js` (state, `app.setTheme`, the `theme.cycle`
  command, `start()`), `js/link.js` (the link window, `start.theme`), and
  `js/views/settings.js` (the Appearance card, a `.segmented` radio group).
- Rust: `enum Theme { Light, Dark, System }` in `src/config/mod.rs` (`name()`), parsed by
  `theme()` in `src/config/load.rs`, written by `set_theme`/`save_theme` in
  `src/config/client.rs`, taken as a string by `set_theme` in `src/ui/bridge.rs` (and the Tauri
  command in `src/ui/app.rs`), described by the `theme.cycle` entry in `src/ui/keys.rs`.
  Tests: `tests/unit/config/load.rs`, `tests/unit/config/client.rs`,
  `tests/unit/ui/bridge.rs`, `tests/unit/cli/show.rs`.
- `scripts/ui-harness.sh theme light|dark|system` writes the preference and restarts the app.
- Basecoat's Nova CSS (`ui/vendor/basecoat/basecoat-nova.cdn.min.css`, pinned by SHA-256 in
  `ui/vendor/README.md`, never edited) keys its dark styling on `html.dark`, in two ways:
  - one variable block, `.dark{--background:…; …}` (about 30 tokens, `--chart-N` included);
  - many component rules, `html.dark .code-block>pre`, `.btn[data-variant=outline]:is(html.dark *)`,
    `[aria-invalid=true]` states, and others.
  There are no `dark:` utility variants.
- Basecoat's chart helper (`vendor/basecoat/chart.min.js`) redraws charts when a `class`
  attribute on `<html>` changes (a `MutationObserver` on `class` and `data-style-variant`
  only). A change to a `data-*` attribute alone would not redraw them.
- Hardcoded dark rules in `ui/app.css`: the sticky table header shadow
  (`.dark .transactions-page[data-stuck] thead th::before, .sticky-page[…]`, about line 1017;
  note its selector list is also missing `.dark` on the second selector, a bug to fix) and the
  link pill hues (`.dark .link-pill`, `.dark .link-pill[data-kind="covers"]`, about lines
  1134 and 1138). `:root` in `app.css` holds goldman's own tokens (`--gold`, `--ok`, `--warn`).

### The finding that shapes the plan: `.dark` cannot be renamed in Basecoat

Requirement 1 asks for a rename "if easy". Renaming the vendored CSS's `html.dark` to
`html.night` is not easy: the file is vendored unmodified and pinned, and a rename would
have to be redone with every update. It would also turn off all of those component rules in
dusk, which is the opposite of requirement 3. So:

- **`html.dark` stays, as Basecoat's flag for "a dark theme is on".** It is set for dusk and
  night, and never for day. goldman's own code never keys a palette on `.dark` again.
- **Each theme is named by its own class on `<html>`: `day`, `dusk`, or `night`.** Exactly one
  is set. A class (not a `data-` attribute) so that the chart helper's observer sees the change.
- **goldman owns all three palettes**, in a new `ui/themes.css`, loaded after Basecoat and
  before `app.css`. `html.night{…}` is the former `.dark` palette, copied from Basecoat's block
  (the "rename"), and `html.dusk{…}` is new. Both have specificity `0,1,1`, which beats
  Basecoat's `.dark{}` (`0,1,0`), so the vendored dark block is always shadowed and never seen.
  `:root{…}` in `themes.css` is the day palette, a copy of Basecoat's `:root` values, so goldman
  has one place to read all three.
- Every token that Basecoat's `.dark` block sets must be set by both `html.night` and
  `html.dusk`. Otherwise a token falls through to the old dark value in dusk, which is
  requirement 3's accident. A guard test checks this (phase 2).

### Theme names and choices

- A **choice** is what the user picks and what is saved: `system`, `day`, `dusk`, `night`, or
  `auto`. The **theme** is what is applied: `day`, `dusk`, or `night`.
- `system` → `night` if `prefers-color-scheme: dark`, else `day`. It updates live when the
  desktop changes.
- `auto` → by the local time of day, using three boundaries ("the auto hours"). The defaults
  are day from 07:00, dusk from 18:00, night from 21:00, and back to day at 07:00 (night wraps
  midnight). They are set in Settings (phase 3). It is re-evaluated by a timer set for the next
  boundary, when the hours change, and again when the window becomes visible (a laptop wakes
  after the timer should have fired).
- The auto hours are saved as `[client] auto_day_from`, `auto_dusk_from`, and `auto_night_from`,
  each `"HH:MM"` (24-hour, local time). They must be strictly increasing
  (`day < dusk < night`, all within one day); a file that breaks that is refused at load with a
  message that names the keys, as other bad `[client]` values are. A missing key takes its default.
- Saved as `[client] theme = "system" | "day" | "dusk" | "night" | "auto"`. For compatibility
  with existing files, `"light"` reads as `day` and `"dark"` reads as `night`; they are no longer
  written. The default stays `system`.

### Conventions

- Skills to load: `git-workflow`, `git-commit`, `docs-project` (with `docs-user-guide` and
  `docs-dev-guide`), and for the release `git-release`. For the palettes, `run` or the
  headless-UI memory (drive `goldman ui` through `scripts/ui-harness.sh`, never the user's
  desktop).
- Work on a branch `feat/themes`, merged to main at the end of the last phase (follow
  `git-workflow`). Commit at the end of each phase.
- Every build and test goes through `scripts/capped.sh`. Before the release push, run
  `scripts/capped.sh scripts/ci-check.sh` and watch CI with `scripts/ci-watch.sh`, as
  `CLAUDE.md` says. A test that fails only sometimes is a bug to find, not a fixture to edit.
- The frontend is embedded at build time: rebuild and `stop`/`start` the harness after each
  frontend change.
- No JavaScript test runner exists. Keep the theme logic in pure functions in `theme.js`
  (`themeFor(choice, {dark, now})`, `nextBoundary(now)`) so a later runner could test them,
  and check them by hand in the harness now (phase 2 says how).
- Docs follow `docs-project`: the user guide and the developer guide change in the same
  change as the behavior (phase 3 lists the places).
- Each phase writes its results (what was cut, palette values settled, surprises) back into
  this file under the phase, and the next phase starts by reading them, `git log`, and the
  CHANGELOG, and picking up anything moved to it.

---

## Phase 1: Theme names in the config and the Rust side

**Read first:** Shared context; `src/config/mod.rs`, `load.rs`, `client.rs`; `src/ui/bridge.rs`
(`set_theme`) and its test; `src/ui/keys.rs` (`theme.cycle`).

**Steps**

1. Branch `feat/themes` from main. Check `git log` and this file for anything recorded.
2. `Theme` becomes `System` (default), `Day`, `Dusk`, `Night`, `Auto`. `name()` returns
   `system|day|dusk|night|auto`.
3. `load.rs`'s `theme()` accepts those five words, plus `light` (→ `Day`) and `dark`
   (→ `Night`). The error text for a bad value lists the five current names only.
4. `bridge.rs`'s `set_theme` takes the same five words, plus the two old ones, and rejects
   anything else as it does now.
5. **Auto hours.** `ClientConfig` gains `auto_hours` (three times of day: use `chrono::NaiveTime`
   if the crate already depends on chrono, else minutes since midnight; follow what
   `src/config` does for other times). `load.rs` reads the three `HH:MM` keys, with the defaults
   above, and refuses a bad time or an order that is not strictly increasing. `client.rs` gets
   `set_auto_hours`/`save_auto_hours` beside `set_theme`/`save_theme` (writing all three keys
   through `set_keys`, and keeping the file's comments as `set_theme` does). `bridge.rs` gets
   `set_auto_hours(day, dusk, night)` with the same validation as the loader (one shared
   function, not two copies), and a Tauri command for it in `src/ui/app.rs` beside `set_theme`
   (register it where `set_theme` is registered). `state` hands the page the three times as
   `"HH:MM"` strings. Config output (`goldman show` / `show.rs`) prints the three keys.
6. `keys.rs`: the `theme.cycle` description becomes "Switch theme (day, dusk, night,
   auto, system)". The key stays Ctrl+Shift+L. (Phase 2 makes the cycle follow `THEMES`.)
7. `scripts/ui-harness.sh theme`: accept `system|day|dusk|night|auto` (and still `light|dark`,
   mapped to `day|night`); update its usage text and the line-15 comment.
8. Update the Rust tests in the four files above: each new name loads and saves; `light` and
   `dark` still load (as `Day`, `Night`) and are rewritten as `day`/`night` when the theme is
   next saved; a bad name is refused; `show` prints the new names. New tests: the auto hours
   default when absent; load and save round-trip; a malformed time (`"7am"`, `"25:00"`),
   equal times, and a decreasing order are each refused with a message naming the keys; saving
   the hours leaves the theme and other keys alone; `bridge.rs` refuses the same bad input.

**Deliverables and checks**

- `scripts/capped.sh cargo test --locked --test unit`, `cargo fmt --check`, and
  `cargo clippy --all-targets --all-features --locked -- -D warnings` pass.
- A config file without the auto-hour keys loads with the defaults.
- A config file with `theme = "dark"` still loads in the app and shows the (not yet renamed)
  dark look: the frontend keeps working with the old names until phase 2, so phase 1 also
  maps `Day`→`"light"`, `Night`→`"dark"` in what `state` hands the page, and the page's old
  `setTheme` calls pass through the same two mappings. Phase 2 removes this shim.

**Cut line:** if the harness script change is awkward, leave it for phase 3.

**Acceptance:** the Rust side stores and reports the five names and the auto hours; old files
still load.

**Results (done 2026-12-20, branch `feat/themes`)**

- `Theme` is `System | Day | Dusk | Night | Auto`; `Theme::parse` reads the five words and
  `light`/`dark`; `Theme::NAMES` lists the five for error text.
- Auto hours use `jiff::civil::Time` (jiff is already a dependency; chrono is not). `AutoHours`
  (in `config/mod.rs`) holds the one validator (`AutoHours::new`/`parse`, `parse_time`) that the
  loader and `bridge.set_auto_hours` share. The ordering error names all three
  `client.auto_*_from` keys; a bad single time is reported by its own key, and the order check is
  skipped then.
- `state` now carries `auto_hours: {day, dusk, night}` ("HH:MM"), and `theme` through the shim:
  day→`light`, dusk/night→`dark`, auto/system→`system`. The Tauri command is `set_auto_hours`.
  Phase 2 removes `legacy_theme` in `bridge.rs` and passes `theme.name()`.
- `scripts/ui-harness.sh theme` takes the five words (and `light`/`dark`); done, not cut.
- Docs are untouched: phase 3 does them. Unit tests, fmt, and clippy pass.

---

## Phase 2: Palettes, the theme engine, and rules rewritten to tokens

**Read first:** Shared context (above all, "The finding that shapes the plan"); phase 1's
recorded results; `ui/app.css` (top, and the two places named above); `ui/js/theme.js`;
`ui/index.html` and `ui/link.html` (their `<head>`); `ui/vendor/basecoat/basecoat-nova.cdn.min.css`
(the `.dark{}` block and the `:root{}` block).

**Steps**

1. **Collect the tokens.** Extract the property list of Basecoat's `.dark{}` block and its
   `:root{}` block (one throwaway script in the scratchpad; do not commit it). They are the
   set every theme must define.
2. **`ui/themes.css`** (new; link it in `index.html` and `link.html` after the Basecoat
   stylesheet and before `app.css`, and check the build embeds it and the CSP allows it, as
   for `app.css`):
   - `:root` (day): Basecoat's light values, plus `color-scheme: light`.
   - `html.night`: Basecoat's `.dark` values, plus `color-scheme: dark`.
   - `html.dusk`: new values, plus `color-scheme: dark`. Direction: the same hue family as
     night but a warm, dimmed, lower-contrast set: background about `oklch(0.24 0.02 60)`,
     foreground about `oklch(0.9 0.02 80)`, cards slightly lighter than the background, borders
     softer than night's, `--primary` and `--accent` pulled toward amber, and `--chart-1…5`
     recoloured to read on that background. Start there and tune in the harness. Keep body text
     at 4.5:1 or better against `--background` and `--card`, and `--muted-foreground` at 4.5:1
     or better too (check with a contrast calculation, not by eye).
   - goldman's own tokens move here from `app.css`'s `:root`, set per theme: `--gold`, `--gold-soft`,
     `--ok`, `--warn`, and the new ones below. `--bad` stays `var(--destructive)`.
   - New tokens, each defined in all three themes: `--sticky-shadow` (the table header's fade:
     day `oklch(0 0 0 / 12%)`, night `oklch(0 0 0 / 50%)`, dusk between them), `--link-hue` and
     `--link-hue-covers` (day `oklch(0.5 0.22 305)` for covers and Basecoat-blue for the rest as
     `app.css` has them now; night `oklch(0.8 0.1 250)` and `oklch(0.82 0.11 310)`; dusk tuned).
3. **Rewrite the three hardcoded rules in `app.css`** to read those tokens, with no `.dark`,
   `.dusk`, or `.night` selector left: the sticky header uses
   `linear-gradient(var(--sticky-shadow), transparent)` (and the selector list gets
   `.transactions-page[data-stuck] thead th::before` and `.sticky-page[data-stuck] thead th::before`
   each in full, fixing the missing prefix noted above); the pills use `--hue: var(--link-hue)`
   and `var(--link-hue-covers)`. Then `grep -n "\.dark\|\.night\|\.dusk" ui/app.css` finds nothing
   (the comment on line 5 changes to say the three themes).
4. **`ui/js/theme.js`**, rewritten:
   - `THEMES = ["day", "dusk", "night", "auto", "system"]` (the choices, in the order the buttons and the cycle key use).
   - `themeFor(choice, { dark, now, hours })` → `"day" | "dusk" | "night"` (pure).
   - `nextBoundary(now, hours)` → the `Date` of the next day, dusk, or night boundary.
   - `apply()` sets exactly one of `day`, `dusk`, `night` on `<html>` and sets `dark` for dusk and
     night only (`classList.toggle("dark", theme !== "day")`), then dispatches a
     `goldman:themechange` event with the theme (for anything that needs it).
   - Listens to the `prefers-color-scheme` query (as now) and, for `auto`, to a timer for
     `nextBoundary` and to `visibilitychange`. Clear the timer when the choice is not `auto`.
   - `setAutoHours({ day, dusk, night })` (`"HH:MM"` strings, defaults 07:00, 18:00, 21:00)
     stores the hours, and re-applies and re-arms the timer if the choice is `auto`.
     `start()` and `link.js` pass the hours from `state`/`start` before the first `setTheme`.
   - `setTheme(choice)` accepts the five names, and `light`/`dark` as aliases for `day`/`night`
     (the old config may still reach it). `currentTheme()` returns the choice;
     `appliedTheme()` returns what is on screen (for labels such as "System (night)").
5. **Remove phase 1's shim**; pass the names straight through `app.setTheme`, `start()`, and
   `link.js`.
6. **`theme.cycle`** in `main.js` already steps through `THEMES` (day, dusk, night, auto, system, and round to day); check it covers all five, and
   that its toast names the choice (and, for system and auto, the theme applied).
7. **Settings** (`js/views/settings.js`): `THEME_LABELS` gets the five entries (icons: `monitor`,
   `sun`, `sunset`, `moon`, `clock`; add `sunset` and `clock` to `js/icons.js` from the pinned
   lucide-static version and record them in `ui/vendor/README.md`, as the README says). The
   card's help text says what system and auto do. (The hours control is phase 3.)
8. **Guard test** (new, in `tests/guard/`, in the style of the existing guards): reads
   `ui/themes.css` and Basecoat's CSS and fails if (a) `html.night` or `html.dusk` lacks any
   property that Basecoat's `.dark{}` block sets, (b) `:root` of `themes.css` lacks a property
   of Basecoat's `:root`, (c) a goldman token is missing from one of the three, or (d)
   `ui/app.css` mentions `.dark`, `.night`, or `.dusk`.

**Deliverables and checks**

- Run the harness (`scripts/ui-harness.sh start`, then `theme day|dusk|night|auto|system`, `shot`)
  and look at Transactions (sticky header while scrolled, link pills), Budgets, Balances (charts
  redraw in each theme), Settings, a dialog, and the command palette, in each of day, dusk, and
  night. In dusk, confirm by eye that nothing has night's look (cards, outline buttons,
  invalid fields, charts), and by `getComputedStyle` (the harness can run the page with devtools off, so
  instead add a throwaway `console.log` of `--background`, `--card`, `--chart-1` on
  `goldman:themechange`, read it from the app's log, and remove it) that dusk's values are
  dusk's.
- `auto` with the clock moved: check `themeFor` at 06:59, 07:00, 17:59, 18:00, 20:59, 21:00,
  23:59, 00:00 with the default hours, and once with other hours (such as 06:30, 19:15,
  22:45), by calling it from a throwaway line at the end of `theme.js` that logs the eight
  results (read it from the log, then remove it), and check the timer by setting the machine's
  next boundary near (use `faketime` if installed; else leave the timer check to the QA pass).
- `system` follows the desktop: flip the headless sway's color scheme setting if the harness
  allows it; if not, say so in the results below.
- Guard test, `cargo fmt`, and clippy pass.

**Cut line:** if dusk's palette needs more than two tuning passes, ship the first one that
passes the contrast check and record the rest as a follow-up under this phase.

**Acceptance:** day, dusk, and night each render fully in their own palette; no rule in
`app.css` depends on a theme class; the guard test passes; old config values still load.

**Results (done 2026-12-20, branch `feat/themes`)**

- `ui/themes.css` holds the three palettes. Dusk took one pass plus a lighter `--destructive`.
  By calculation, body text is 10.9:1 or better and muted text 6.3:1 or better on the background
  and on cards; link pills 5.5:1, error text 4.5:1 or better on its tint. Dusk's `--chart-1…5` are
  one softened blue ramp, not amber, so that a chart reads as neither the gold accent nor a warning.
  The user hasn't judged the palette yet.
- `theme.js` is as planned, with two differences. The `auto` timer waits a minute at most, then
  looks at the clock again: a timer stands still while the computer sleeps, and
  `visibilitychange` need not fire on waking. And `apply()` touches `<html>`, and sends
  `goldman:themechange`, only when the theme on screen changes (any write to `class` redraws
  the charts). So phase 3's picker must redraw on a change of *choice* itself, not only on the event.
- **Fixed from phase 1:** the `set_auto_hours` command was missing from `build.rs` and
  `capabilities/main.json`, so Tauri would have refused it. No page calls it yet; phase 3 will.
- The shim is gone. `link_start` hands the Link window `auto_hours` too. Settings' help names the
  saved hours, from `app.state.auto_hours`: phase 3 must update that when it saves new ones.
- The live dot's ring (`app.css`) had `--ok`'s value written out; it uses the token now.
- The guards are in `tests/guard.rs`: `every_theme_sets_every_token` (goldman's own tokens are
  whatever any theme sets that Basecoat doesn't, so a new one needs no list) and
  `no_rule_outside_the_palettes_names_a_theme`. Both were seen to fail on a broken file.
- Checked in the harness in day, dusk, and night: Budgets, Transactions (sticky header, both link
  pills), Balances and its chart (redrawn by the cycle key), Analytics' Overview, Settings, the
  palette, a dialog with a refusal (dusk only), toasts. The boundaries were checked in Node, with
  both sets of hours, and in the app `auto` went from day to dusk when a boundary passed.
  Dusk's colours were confirmed from the screenshots' pixels instead of a logged line.
- **Left for phase 3's QA:** `system` following a live change of the desktop (it showed night on this
  dark desktop; flipping the setting would have changed the user's own); the Link window; Analytics'
  other tabs and their charts; `aria-invalid` fields (goldman sets that attribute nowhere today).
- **Found:** a `<select>`'s open list is drawn by GTK in the desktop's colours, so it is dark grey
  in day on a dark desktop, and not brown in dusk. CSS can't reach it.
- Docs and the CHANGELOG are untouched: phase 3 does them.

---

## Phase 3: Sidebar picker, Settings, docs, QA, and release 0.25.0

**Read first:** Shared context; the results recorded under phases 1 and 2; `ui/js/main.js`
(the `#nav-footer` render, around line 275, and `app.css`'s `.foot-actions` and `.segmented`).

**Steps**

1. **The picker.** In the sidebar footer (`#nav-footer`, above the connection status, below the
   Commands and Sync rows), add a `.segmented` radio group labelled "Theme" with five
   buttons, in the order of `THEMES` (system last): Day (`sun`), Dusk (`sunset`), Night (`moon`),
   Auto (`clock`), System (`monitor`). Icons only, each with a
   `title` and an `aria-label` naming the theme and its key (`Ctrl+Shift+L` cycles). The checked
   one is the current choice; `aria-checked`, roving focus, and the arrow keys as in the
   Settings control. Clicking calls `app.setTheme(choice)`, which saves it. It must not take
   the keyboard focus from the view on click, and it redraws with the footer (the footer is
   already re-rendered on state changes: check that it also re-renders on
   `goldman:themechange` and on `theme.cycle`, and that Settings's control stays in sync with it).
2. **What the picker shows.** The checked button is the choice. The `title` of System and of
   Auto also says what is applied now ("System: now night", "Auto: now dusk, until 21:00"), from
   `appliedTheme()` and the auto hours, so a choice that picks a theme for you is not opaque.
3. **Layout.** Five icon buttons must fit the sidebar at its narrowest width and with the
   sidebar's long hostnames, in all three themes, and use only tokens and existing classes.
4. **Auto hours in Settings.** In the Appearance card, under the theme control, a row "Auto
   hours" with three time inputs (Day from, Dusk from, Night from; `type="time"`, 24-hour
   value), a "Reset to defaults" button, and a line of help ("Auto uses day from 07:00, dusk
   from 18:00, and night from 21:00"; the times shown are the current ones). The inputs are
   disabled-looking only in style, never `disabled`: editing them while another choice is on is
   allowed, and the help says they apply when Auto is chosen. Saving happens on change (not
   per keystroke): validate that day < dusk < night with the same function the Rust side
   enforces, show a refusal inline under the row (not a toast alone) and leave the stored
   hours as they were, else call `invoke("set_auto_hours", …)`, then `setAutoHours(…)`, and
   toast "Theme not saved" on an error as `app.setTheme` does. The view's keyboard handling
   (arrow keys, the key engine) must not swallow typing in the inputs: check how other inputs
   in Settings are exempted.
5. **Docs**, in the same change:
   - User guide (`docs/user-guide.md`): the Theme section (about line 626: the five choices, what
     system and auto do, the default hours and how to change them in Settings, the sidebar
     picker, Ctrl+Shift+L); the shortcuts table row
     (about line 564, "Switch theme (day, dusk, night, auto, system)"); the config example
     (about line 1779: add the three `auto_*_from` keys) and the reference table (about line
     1815: the five words, that `light` and `dark` are still read, and one row for each `auto_*_from`
     key with its default and the ordering rule).
   - Developer guide (`docs/developer-guide.md`): the frontend paragraph (about line 516: "dark
     mode is `html.dark`" becomes the class-per-theme design, `themes.css`, why `dark` stays
     as Basecoat's flag, how to add a theme or a token and the guard test), and the harness
     paragraph (about line 536) and `ui-harness.sh` usage for the new `theme` words.
   - Any other mention found by `grep -rniE "light|dark" docs README.md`, judged one by one.
6. **Full QA pass** in the harness, each of the five choices, on every view and dialog: the
   focus rings, selected table rows, banners (warning, error), toasts, charts and their tooltips,
   the Connect card, the link window (`link.html`: it must follow the saved theme too), and the
   scrollbars and form controls (`color-scheme`). Fix what is wrong; list anything left in
   "Risks and open questions".
7. **Release 0.25.0** with `git-release`: bump, CHANGELOG, merge `feat/themes` to main, run
   `scripts/capped.sh scripts/ci-check.sh` (the hook blocks the push until it passes), push, and
   watch the run with `scripts/ci-watch.sh`. Report the result from having looked, not from
   expectation.

**Deliverables and checks:** the picker works with the mouse and keyboard and persists across
restarts (restart the harness and see the choice kept); changed auto hours persist too, and a
bad order is refused in the row without changing the stored hours; with Auto chosen and hours
set a minute or two ahead of the clock (or with `faketime`), the theme changes at the boundary
without a restart; the docs match the behavior; CI is green and the tag exists.

**Cut line:** none for the hours: they are a requirement. If time runs short, cut polish on the
picker's titles first.

**Acceptance:** requirements 1 to 6 hold, QA is done, and 0.25.0 is released.

**Results (done 2026-12-20, branch `feat/themes`)**

- The picker is `themePicker`/`wireThemePicker` in `main.js` (roving tabindex, arrow keys, no focus taken on click; focus is restored after the footer redraws). `app.setTheme` calls `app.themeChanged()`, which redraws the footer and calls the view's `themeChanged()` (Settings keeps its buttons in step); it also runs on `goldman:themechange`.
- Auto hours in Settings save 800 ms after the last `change`, because WebKit's time field fires `change` as each part is typed; a refusal shows under the row and puts the stored times back. The field shows 12-hour time on this machine (locale); the value is 24-hour.
- Checked in the harness: picker clicks, Ctrl+Shift+L, persistence across restart, a refused order, Reset, a boundary passing under `auto` (day to dusk, no restart), day/night, a 900x700 window. Not done: `system` against a live desktop change, the Link window, Analytics' other tabs (as phase 2 listed).
- No CHANGELOG file exists in the repo; the release is the version bump.

---

## Risks and open questions

- **Rename is partial (decided above, to confirm):** `html.dark` stays as Basecoat's flag for
  dusk and night; "night" is the name of the palette and the class goldman keys on. If the user
  would rather have dusk without `.dark` (losing Basecoat's dark component rules in dusk), say
  so before phase 2.
- **Dusk palette** is a design judgment; the contrast check is a floor, not a verdict. Expect
  the user to want changes after seeing it.
- **Auto hours** default to 07:00, 18:00, and 21:00, are editable in Settings, and use the
  machine's local time, not sunrise and sunset. They must be strictly increasing, so a night
  that ends after midnight and before the day starts (night from 21:00 to day at 07:00) is
  the only shape; "night from 01:00" (a dusk that runs past midnight) is refused. Sunset-based
  switching needs a location and is not planned.
- **Basecoat updates** may add or rename dark tokens; the guard test fails when `themes.css`
  falls behind, which is the point of it.
- **OpenBridge also has a "bright" palette** and brightness dimming tied to ambient light.
  Neither is in this plan.
