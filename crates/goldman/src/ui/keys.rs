//! Keybindings: every action the UI offers is a named command with default keys, and
//! `keybindings.toml` (beside `config.toml`) overrides them.
//!
//! A binding is one stroke (`Ctrl+K`, `?`) or a chord of two (`G B`). Strokes are
//! written as modifiers (`Ctrl`, `Alt`, `Shift`, `Meta`, in that order) and a key joined
//! by `+`. Letters are case-blind and shown in capitals, so Shift is written out
//! (`Shift+R`); for other characters Shift is part of the character (`?`, not
//! `Shift+/`), because where it is depends on the keyboard layout. Named keys are
//! `Enter`, `Escape`, `ArrowUp`, `F5`, and so on (see [`NAMED`]).
//!
//! The file maps a command to a stroke, a list of them, or `[]` to unbind it:
//!
//! ```toml
//! "palette.open" = "Ctrl+P"
//! "view.budgets" = ["1", "G B"]
//! "app.quit" = []
//! ```
//!
//! The JavaScript side (`ui/js/keys.js`) writes strokes from key events in the same
//! form, so the two compare as text.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde::Serialize;

/// Where a command's keys work: everywhere, or in one view only. Two commands whose
/// scopes overlap can't share keys.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Scope {
    Global,
    View(&'static str),
}

impl Scope {
    fn overlaps(self, other: Self) -> bool {
        match (self, other) {
            (Self::View(a), Self::View(b)) => a == b,
            _ => true,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Global => "global",
            Self::View(view) => view,
        }
    }
}

/// A command the UI offers: the palette lists it, keys run it.
#[derive(Clone, Copy, Debug)]
pub struct Command {
    pub id: &'static str,
    pub title: &'static str,
    pub scope: Scope,
    pub defaults: &'static [&'static str],
}

const fn global(
    id: &'static str,
    title: &'static str,
    defaults: &'static [&'static str],
) -> Command {
    Command {
        id,
        title,
        scope: Scope::Global,
        defaults,
    }
}

/// A command whose keys work only in one view.
const fn in_view(
    view: &'static str,
    id: &'static str,
    title: &'static str,
    defaults: &'static [&'static str],
) -> Command {
    Command {
        id,
        title,
        scope: Scope::View(view),
        defaults,
    }
}

/// Every command, in the order the palette and the settings screen list them.
pub const COMMANDS: &[Command] = &[
    global("palette.open", "Open the command palette", &["Ctrl+K"]),
    global("classify.reclassify", "Re-categorize transactions…", &[]),
    global("view.budgets", "Go to Budgets", &["1", "G B"]),
    global("view.categories", "Go to Categories", &["G Y"]),
    global("view.rules", "Go to Rules", &["G R"]),
    global("view.transactions", "Go to Transactions", &["2", "G T"]),
    global("view.balances", "Go to Balances", &["3", "G W"]),
    global("view.analytics", "Go to Analytics", &["4", "G N"]),
    global("view.alerts", "Go to Alerts", &["5", "G L"]),
    global("view.institutions", "Go to Institutions", &["6", "G I"]),
    global("view.settings", "Open settings", &["Ctrl+,"]),
    global("view.keybindings", "Show keyboard shortcuts", &["?"]),
    global("view.system", "Go to System", &["G S"]),
    global("view.connect", "Connect to a server", &["G C"]),
    global("server.disconnect", "Disconnect from the server…", &[]),
    global("view.about", "About goldman", &["G A"]),
    global("view.next", "Go to the next page", &["Ctrl+PageDown"]),
    global("view.previous", "Go to the previous page", &["Ctrl+PageUp"]),
    global("app.refresh", "Refresh", &["Ctrl+R", "F5"]),
    global(
        "server.sync",
        "Sync with the institutions now",
        &["Ctrl+Shift+R"],
    ),
    global(
        "theme.cycle",
        "Switch theme (day, dusk, night, auto, system)",
        &["Ctrl+Shift+L"],
    ),
    global(
        "sidebar.toggle",
        "Collapse or expand the sidebar",
        &["Ctrl+B"],
    ),
    global("app.quit", "Quit", &["Ctrl+Q"]),
    in_view(
        "budgets",
        "budgets.period.previous",
        "Budgets: previous month",
        &["["],
    ),
    in_view(
        "budgets",
        "budgets.period.next",
        "Budgets: next month",
        &["]"],
    ),
    in_view(
        "budgets",
        "budgets.period.current",
        "Budgets: this month",
        &["."],
    ),
    in_view(
        "budgets",
        "budgets.edit-cap",
        "Budgets: edit the cap",
        &["E"],
    ),
    in_view("budgets", "budgets.add", "Budgets: add a budget", &["A"]),
    in_view(
        "budgets",
        "budgets.show-transactions",
        "Budgets: show the category's transactions",
        &["T"],
    ),
    in_view("budgets", "budgets.sort", "Budgets: sort by…", &["S"]),
    in_view(
        "budgets",
        "budgets.sort.reverse",
        "Budgets: reverse the sort",
        &["Shift+S"],
    ),
    in_view(
        "categories",
        "categories.add",
        "Categories: add a category…",
        &["A"],
    ),
    in_view(
        "categories",
        "categories.rename",
        "Categories: rename",
        &["R"],
    ),
    in_view(
        "categories",
        "categories.describe",
        "Categories: edit the description",
        &["D"],
    ),
    in_view(
        "categories",
        "categories.assign",
        "Categories: move to another budget category…",
        &["M"],
    ),
    in_view(
        "categories",
        "categories.archive",
        "Categories: archive or restore",
        &["Delete"],
    ),
    in_view(
        "categories",
        "categories.show-archived",
        "Categories: show or hide archived ones",
        &["V"],
    ),
    in_view(
        "categories",
        "categories.show-transactions",
        "Categories: show the category's transactions",
        &["T"],
    ),
    in_view("rules", "rules.search", "Rules: search", &["/"]),
    in_view("rules", "rules.add", "Rules: add a rule…", &["A"]),
    in_view("rules", "rules.edit", "Rules: edit…", &["E"]),
    in_view("rules", "rules.toggle", "Rules: disable or enable", &["D"]),
    in_view(
        "rules",
        "rules.apply",
        "Rules: apply to existing transactions…",
        &["R"],
    ),
    in_view("rules", "rules.delete", "Rules: delete…", &["Delete"]),
    in_view(
        "rules",
        "rules.show-disabled",
        "Rules: show or hide disabled ones",
        &["V"],
    ),
    in_view(
        "rules",
        "rules.show-seeds",
        "Rules: show or hide those from Plaid's categories",
        &["P"],
    ),
    in_view(
        "transactions",
        "transactions.search",
        "Transactions: search",
        &["/"],
    ),
    in_view(
        "transactions",
        "transactions.filter.open",
        "Transactions: filter…",
        &["F"],
    ),
    in_view(
        "transactions",
        "transactions.filter.category",
        "Transactions: filter by budget category",
        &["C"],
    ),
    in_view(
        "transactions",
        "transactions.filter.transaction-category",
        "Transactions: filter by transaction category",
        &["T"],
    ),
    in_view(
        "transactions",
        "transactions.filter.account",
        "Transactions: filter by account",
        &["A"],
    ),
    in_view(
        "transactions",
        "transactions.filter.dates",
        "Transactions: filter by dates",
        &["D"],
    ),
    in_view(
        "transactions",
        "transactions.filter.review",
        "Transactions: only those without a category",
        &["R"],
    ),
    in_view(
        "transactions",
        "transactions.filter.clear",
        "Transactions: clear the filters",
        &["X"],
    ),
    in_view(
        "transactions",
        "transactions.categorize",
        "Transactions: change the category",
        &["E"],
    ),
    in_view(
        "transactions",
        "transactions.bulk-category",
        "Transactions: change the category of the selected rows",
        &["Shift+E"],
    ),
    in_view(
        "transactions",
        "transactions.bulk-recategorize",
        "Transactions: re-categorize the selected rows",
        &["Shift+C"],
    ),
    in_view(
        "transactions",
        "transactions.make-rule",
        "Transactions: make a rule from this…",
        &["M"],
    ),
    in_view(
        "transactions",
        "transactions.link",
        "Transactions: link to a charge",
        &["L"],
    ),
    in_view(
        "transactions",
        "transactions.link-refund",
        "Transactions: link a refund to its purchase",
        &["Shift+L"],
    ),
    in_view(
        "transactions",
        "transactions.unlink",
        "Transactions: unlink",
        &["U"],
    ),
    in_view(
        "transactions",
        "transactions.show-linked",
        "Transactions: show what it is linked with",
        &["V"],
    ),
    in_view(
        "transactions",
        "transactions.sort",
        "Transactions: sort by…",
        &["S"],
    ),
    in_view(
        "transactions",
        "transactions.sort.reverse",
        "Transactions: reverse the sort",
        &["Shift+S"],
    ),
    in_view(
        "transactions",
        "transactions.columns",
        "Transactions: move, show, or hide columns…",
        &["O"],
    ),
    in_view(
        "analytics",
        "analytics.period.previous",
        "Analytics: previous period",
        &["["],
    ),
    in_view(
        "analytics",
        "analytics.period.next",
        "Analytics: next period",
        &["]"],
    ),
    in_view(
        "analytics",
        "analytics.period.current",
        "Analytics: this period",
        &["."],
    ),
    in_view(
        "analytics",
        "analytics.period.kind",
        "Analytics: switch period (week, month, quarter, year)",
        &["K"],
    ),
    in_view(
        "analytics",
        "analytics.tab.next",
        "Analytics: next view",
        &["V"],
    ),
    in_view(
        "analytics",
        "analytics.tab.previous",
        "Analytics: previous view",
        &["Shift+V"],
    ),
    in_view(
        "analytics",
        "analytics.show-transactions",
        "Analytics: show the selected row's transactions",
        &["T"],
    ),
    in_view("analytics", "analytics.sort", "Analytics: sort by…", &["S"]),
    in_view(
        "analytics",
        "analytics.sort.reverse",
        "Analytics: reverse the sort",
        &["Shift+S"],
    ),
    in_view(
        "balances",
        "balances.show-transactions",
        "Balances: show the account's transactions",
        &["T"],
    ),
    in_view("balances", "balances.sort", "Balances: sort by…", &["S"]),
    in_view(
        "balances",
        "balances.sort.reverse",
        "Balances: reverse the sort",
        &["Shift+S"],
    ),
    in_view(
        "balances",
        "balances.range",
        "Balances: choose the chart's range…",
        &["R"],
    ),
    in_view(
        "balances",
        "balances.zoom-in",
        "Balances: zoom the chart in",
        &["+", "="],
    ),
    in_view(
        "balances",
        "balances.zoom-out",
        "Balances: zoom the chart out",
        &["-"],
    ),
    in_view(
        "balances",
        "balances.zoom-reset",
        "Balances: show the whole chart",
        &["0"],
    ),
    in_view("alerts", "alerts.sort", "Alerts: sort by…", &["S"]),
    in_view(
        "alerts",
        "alerts.sort.reverse",
        "Alerts: reverse the sort",
        &["Shift+S"],
    ),
    in_view(
        "institutions",
        "institutions.link",
        "Institutions: link an account",
        &["A"],
    ),
    in_view(
        "institutions",
        "institutions.fix",
        "Institutions: fix the login",
        &["F"],
    ),
    in_view(
        "institutions",
        "institutions.remove",
        "Institutions: remove",
        &["Delete"],
    ),
    in_view(
        "institutions",
        "institutions.sort",
        "Institutions: sort by…",
        &["S"],
    ),
    in_view(
        "institutions",
        "institutions.sort.reverse",
        "Institutions: reverse the sort",
        &["Shift+S"],
    ),
];

/// The command called `id`.
#[must_use]
pub fn command(id: &str) -> Option<&'static Command> {
    COMMANDS.iter().find(|c| c.id == id)
}

/// Named keys: what may be written (any case), and how each is written back.
pub const NAMED: &[(&[&str], &str)] = &[
    (&["enter", "return"], "Enter"),
    (&["escape", "esc"], "Escape"),
    (&["tab"], "Tab"),
    (&["space", "spacebar"], "Space"),
    (&["backspace"], "Backspace"),
    (&["delete", "del"], "Delete"),
    (&["insert", "ins"], "Insert"),
    (&["home"], "Home"),
    (&["end"], "End"),
    (&["pageup", "pgup"], "PageUp"),
    (&["pagedown", "pgdn"], "PageDown"),
    (&["arrowup", "up"], "ArrowUp"),
    (&["arrowdown", "down"], "ArrowDown"),
    (&["arrowleft", "left"], "ArrowLeft"),
    (&["arrowright", "right"], "ArrowRight"),
];

/// Strokes that can't start a binding: they close dialogs and move the focus.
const RESERVED: &[&str] = &["Escape", "Tab", "Shift+Tab"];

const MODIFIERS: [(&str, &[&str]); 4] = [
    ("Ctrl", &["ctrl", "control"]),
    ("Alt", &["alt", "option"]),
    ("Shift", &["shift"]),
    ("Meta", &["meta", "super", "cmd", "command", "win"]),
];

/// A key sequence in its written form: one stroke, or two separated by a space.
pub type Keys = String;

/// `text` as a binding, written the standard way, or why it isn't one.
pub fn parse_keys(text: &str) -> Result<Keys, String> {
    let strokes: Vec<&str> = text.split_whitespace().collect();
    if strokes.is_empty() || strokes.len() > 2 {
        return Err(format!(
            "'{text}' is not a key: give one stroke (Ctrl+K) or two (G B)"
        ));
    }
    let strokes = strokes
        .into_iter()
        .map(parse_stroke)
        .collect::<Result<Vec<_>, _>>()?;
    if RESERVED.contains(&strokes[0].as_str()) {
        return Err(format!(
            "{} is kept for closing dialogs and moving between controls",
            strokes[0]
        ));
    }
    Ok(strokes.join(" "))
}

/// One stroke written the standard way.
fn parse_stroke(text: &str) -> Result<String, String> {
    let bad = |why: &str| format!("'{text}' is not a key: {why}");
    // The key may itself be `+` (`Ctrl++`).
    let (mods, key) = if text == "+" {
        ("", "+")
    } else if let Some(mods) = text.strip_suffix("++") {
        (mods, "+")
    } else {
        text.rsplit_once('+').unwrap_or(("", text))
    };
    if key.is_empty() {
        return Err(bad("no key after the modifiers"));
    }
    let mut held = [false; 4];
    for word in mods.split('+').filter(|w| !w.is_empty()) {
        let lower = word.to_ascii_lowercase();
        let i = MODIFIERS
            .iter()
            .position(|(_, names)| names.contains(&lower.as_str()))
            .ok_or_else(|| bad(&format!("unknown modifier '{word}'")))?;
        if held[i] {
            return Err(bad(&format!("{} given twice", MODIFIERS[i].0)));
        }
        held[i] = true;
    }
    let mut chars = key.chars();
    let key = match (chars.next(), chars.next()) {
        (Some(c), None) if c.is_ascii_alphabetic() => c.to_ascii_uppercase().to_string(),
        (Some(c), None) if !c.is_whitespace() && !c.is_control() => {
            if held[2] {
                return Err(bad(
                    "write the character Shift types instead (? rather than Shift+/)",
                ));
            }
            c.to_string()
        }
        _ => {
            let lower = key.to_ascii_lowercase();
            if let Some((_, name)) = NAMED
                .iter()
                .find(|(names, _)| names.contains(&lower.as_str()))
            {
                (*name).to_owned()
            } else if let Some(n) = lower.strip_prefix('f').and_then(|n| n.parse::<u8>().ok())
                && (1..=12).contains(&n)
            {
                format!("F{n}")
            } else {
                return Err(bad(&format!("unknown key '{key}'")));
            }
        }
    };
    let mut out: Vec<&str> = MODIFIERS
        .iter()
        .zip(held)
        .filter(|(_, on)| *on)
        .map(|((name, _), _)| *name)
        .collect();
    out.push(&key);
    Ok(out.join("+"))
}

/// The defaults with the user's overrides on top.
#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub struct Keymap {
    /// Command id to its keys, for the commands the user changed.
    overrides: BTreeMap<String, Vec<Keys>>,
}

/// Two commands that can't both have their keys: the same keys, or one the start of
/// the other's chord, in scopes that overlap.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Conflict {
    /// The keys, or the shorter of the two.
    pub keys: Keys,
    pub commands: [&'static str; 2],
}

/// The keymap as the UI shows it.
#[derive(Clone, Debug, Serialize)]
pub struct Bindings {
    pub commands: Vec<Binding>,
    pub conflicts: Vec<Conflict>,
    /// What in `keybindings.toml` was ignored, and why.
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Binding {
    pub id: &'static str,
    pub title: &'static str,
    pub scope: &'static str,
    pub keys: Vec<Keys>,
    pub defaults: Vec<Keys>,
    pub customized: bool,
}

impl Keymap {
    /// The keymap `keybindings.toml` holds, and what in it was ignored: a file that
    /// isn't TOML, an unknown command, a value that isn't keys. The rest is used.
    #[must_use]
    pub fn parse(text: &str) -> (Self, Vec<String>) {
        let mut warnings = Vec::new();
        let table: toml::Table = match text.parse() {
            Ok(table) => table,
            Err(e) => {
                let why = e.message().to_owned();
                return (
                    Self::default(),
                    vec![format!(
                        "keybindings.toml is not valid TOML ({why}); using the defaults"
                    )],
                );
            }
        };
        let mut entries = Vec::new();
        flatten("", &table, &mut entries);
        let mut map = Self::default();
        for (id, value) in entries {
            if command(&id).is_none() {
                warnings.push(format!("keybindings.toml: no command is called '{id}'"));
                continue;
            }
            let texts: Option<Vec<&str>> = match &value {
                toml::Value::String(s) => Some(vec![s.as_str()]),
                toml::Value::Array(items) => items.iter().map(toml::Value::as_str).collect(),
                _ => None,
            };
            let Some(texts) = texts else {
                warnings.push(format!(
                    "keybindings.toml: '{id}' must be a key or a list of keys"
                ));
                continue;
            };
            match texts
                .into_iter()
                .map(parse_keys)
                .collect::<Result<Vec<_>, _>>()
            {
                Ok(keys) => {
                    map.overrides.insert(id, dedup(keys));
                }
                Err(why) => warnings.push(format!("keybindings.toml: '{id}': {why}")),
            }
        }
        (map, warnings)
    }

    /// The keys that run `id` now.
    #[must_use]
    pub fn keys(&self, id: &str) -> Vec<Keys> {
        if let Some(keys) = self.overrides.get(id) {
            return keys.clone();
        }
        command(id).map_or_else(Vec::new, defaults)
    }

    /// Binds `id` to `keys` (none unbinds it). Keys equal to the defaults remove the
    /// override. Conflicts are allowed, and reported by [`Keymap::conflicts`].
    pub fn set(&mut self, id: &str, keys: &[String]) -> Result<(), String> {
        let command = command(id).ok_or_else(|| format!("No command is called '{id}'"))?;
        let keys = dedup(
            keys.iter()
                .map(|k| parse_keys(k))
                .collect::<Result<Vec<_>, _>>()?,
        );
        if keys == defaults(command) {
            self.overrides.remove(id);
        } else {
            self.overrides.insert(id.to_owned(), keys);
        }
        Ok(())
    }

    /// Back to the defaults: one command's, or every command's.
    pub fn reset(&mut self, id: Option<&str>) {
        match id {
            Some(id) => {
                self.overrides.remove(id);
            }
            None => self.overrides.clear(),
        }
    }

    /// Every pair of commands whose keys collide.
    #[must_use]
    pub fn conflicts(&self) -> Vec<Conflict> {
        let bound: Vec<(&Command, Keys)> = COMMANDS
            .iter()
            .flat_map(|c| self.keys(c.id).into_iter().map(move |k| (c, k)))
            .collect();
        let mut found = Vec::new();
        for (i, (a, ka)) in bound.iter().enumerate() {
            for (b, kb) in &bound[i + 1..] {
                if a.id == b.id || !a.scope.overlaps(b.scope) {
                    continue;
                }
                let (short, long) = if ka.len() <= kb.len() {
                    (ka, kb)
                } else {
                    (kb, ka)
                };
                if long == short || long.starts_with(&format!("{short} ")) {
                    found.push(Conflict {
                        keys: short.clone(),
                        commands: [a.id, b.id],
                    });
                }
            }
        }
        found
    }

    /// The whole keymap for the UI.
    #[must_use]
    pub fn bindings(&self, warnings: Vec<String>) -> Bindings {
        Bindings {
            commands: COMMANDS
                .iter()
                .map(|c| Binding {
                    id: c.id,
                    title: c.title,
                    scope: c.scope.name(),
                    keys: self.keys(c.id),
                    defaults: defaults(c),
                    customized: self.overrides.contains_key(c.id),
                })
                .collect(),
            conflicts: self.conflicts(),
            warnings,
        }
    }

    /// `keybindings.toml` holding the overrides, commands in palette order.
    #[must_use]
    pub fn to_toml(&self) -> String {
        let mut out = String::from(
            "# goldman's keybindings: the commands whose keys differ from the defaults.\n\
             # A command takes a key (\"Ctrl+K\"), a chord (\"G B\"), a list of them, or []\n\
             # for none. The settings screen rewrites this file; comments are not kept.\n",
        );
        for c in COMMANDS {
            if let Some(keys) = self.overrides.get(c.id) {
                let list: Vec<String> = keys.iter().map(|k| toml_string(k)).collect();
                let value = match list.as_slice() {
                    [one] => one.clone(),
                    _ => format!("[{}]", list.join(", ")),
                };
                let _ = writeln!(out, "{} = {value}", toml_string(c.id));
            }
        }
        out
    }
}

fn defaults(command: &Command) -> Vec<Keys> {
    command
        .defaults
        .iter()
        .map(|k| parse_keys(k).expect("a default key is valid"))
        .collect()
}

/// `keys` without repeats, in order.
fn dedup(keys: Vec<Keys>) -> Vec<Keys> {
    let mut out: Vec<Keys> = Vec::with_capacity(keys.len());
    for k in keys {
        if !out.contains(&k) {
            out.push(k);
        }
    }
    out
}

/// `"palette.open" = …` and `[palette] open = …` (or `palette.open = …`) mean the
/// same: the dotted path of each value.
fn flatten(prefix: &str, table: &toml::Table, out: &mut Vec<(String, toml::Value)>) {
    for (key, value) in table {
        let path = if prefix.is_empty() {
            key.clone()
        } else {
            format!("{prefix}.{key}")
        };
        match value {
            toml::Value::Table(inner) => flatten(&path, inner, out),
            other => out.push((path, other.clone())),
        }
    }
}

fn toml_string(text: &str) -> String {
    toml::Value::String(text.to_owned()).to_string()
}
