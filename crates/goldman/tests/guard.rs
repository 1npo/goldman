//! Fails when a unit-test file reaches a system boundary. Unit tests (`tests/unit/`),
//! the cases they share with the integration target (`tests/cases/`), and the fakes
//! (`tests/fakes/`) read and write no disk and open no
//! sockets or subprocesses; anything that needs one is an integration test
//! (`tests/integration/`). The fakes stand in for the boundary instead.
//!
//! Fails too when a theme's palette in `ui/themes.css` is incomplete, or a rule in
//! `ui/app.css` names a theme instead of using its tokens, or a theme's colours fall below
//! the contrast WCAG asks for.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

const FORBIDDEN: &[&str] = &[
    "std::fs",
    "tokio::fs",
    "std::net",
    "tokio::net",
    "std::process",
    "tokio::process",
    "tempfile",
    "reqwest",
    "rusqlite",
    "SqliteDb",
    "TcpListener",
    "TcpStream",
    "Command::new",
];

fn rust_files(dir: &Path, found: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.map(|e| e.expect("directory entry").path()) {
        if entry.is_dir() {
            rust_files(&entry, found);
        } else if entry.extension().is_some_and(|e| e == "rs") {
            found.push(entry);
        }
    }
}

#[test]
fn unit_tests_and_fakes_touch_no_system_boundary() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let mut files = Vec::new();
    rust_files(&root.join("unit"), &mut files);
    rust_files(&root.join("fakes"), &mut files);
    rust_files(&root.join("cases"), &mut files);
    assert!(
        !files.is_empty(),
        "found no unit-test files under {}",
        root.display()
    );

    let mut violations = Vec::new();
    for file in &files {
        let text = fs::read_to_string(file).expect("readable source");
        for (number, line) in text.lines().enumerate() {
            if line.trim_start().starts_with("//") {
                continue;
            }
            for word in FORBIDDEN.iter().filter(|word| line.contains(**word)) {
                violations.push(format!(
                    "{}:{}: `{word}`",
                    file.strip_prefix(&root).unwrap_or(file).display(),
                    number + 1
                ));
            }
        }
    }

    assert!(
        violations.is_empty(),
        "unit tests must use fakes, not the system; move these to tests/integration/ (or write the case against `Database`):\n{}",
        violations.join("\n")
    );
}

fn ui_file(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("ui").join(name);
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// `css` without its comments.
fn without_comments(css: &str) -> String {
    let mut parts = css.split("/*");
    let mut code = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        code.push_str(part.split_once("*/").expect("a closed comment").1);
    }
    code
}

/// The properties set by the rule that starts with `opening` (its selector, brace, and
/// any first characters that tell it from others). Quoted text, such as an inline SVG,
/// may hold semicolons and braces.
fn properties(css: &str, opening: &str) -> BTreeSet<String> {
    let start = css
        .find(opening)
        .unwrap_or_else(|| panic!("no rule starts with `{opening}`"));
    let body = &css[start + opening.find('{').expect("an opening brace") + 1..];
    let mut found = BTreeSet::new();
    let mut declaration = String::new();
    let mut quote = None;
    for c in body.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            None if c == '"' || c == '\'' => quote = Some(c),
            None if c == ';' || c == '}' => {
                if let Some((name, _)) = declaration.split_once(':') {
                    found.insert(name.trim().to_owned());
                }
                declaration.clear();
                if c == '}' {
                    return found;
                }
                continue;
            }
            Some(_) | None => {}
        }
        declaration.push(c);
    }
    panic!("the rule `{opening}` is never closed");
}

/// UI-B005.
#[test]
fn every_theme_sets_every_token() {
    let basecoat = ui_file("vendor/basecoat/basecoat-nova.cdn.min.css");
    let basecoat_light = properties(&basecoat, ":root{--radius");
    let basecoat_dark = properties(&basecoat, ".dark{--background");
    let themes = without_comments(&ui_file("themes.css"));
    let [day, dusk, night] =
        [":root {", "html.dusk {", "html.night {"].map(|rule| properties(&themes, rule));

    // goldman's own tokens: whatever any theme sets that Basecoat doesn't.
    let own: BTreeSet<String> = [&day, &dusk, &night]
        .into_iter()
        .flatten()
        .filter(|name| !basecoat_light.contains(*name) && !basecoat_dark.contains(*name))
        .cloned()
        .collect();
    assert!(own.contains("--gold"), "goldman's own tokens: {own:?}");

    for (theme, set, basecoat) in [
        ("day", &day, &basecoat_light),
        ("dusk", &dusk, &basecoat_dark),
        ("night", &night, &basecoat_dark),
    ] {
        let missing: Vec<&String> = basecoat.union(&own).filter(|n| !set.contains(*n)).collect();
        assert!(
            missing.is_empty(),
            "ui/themes.css: {theme} must set {missing:?}, or it shows another theme's value"
        );
    }
}

/// UI-B005.
#[test]
fn no_rule_outside_the_palettes_names_a_theme() {
    let css = without_comments(&ui_file("app.css"));
    let named: Vec<&str> = css
        .lines()
        .filter(|line| {
            [".dark", ".day", ".dusk", ".night"]
                .iter()
                .any(|class| line.contains(class))
        })
        .collect();
    assert!(
        named.is_empty(),
        "ui/app.css must use a token that ui/themes.css sets per theme, not:\n{}",
        named.join("\n")
    );
}

type Rgb = [f64; 3];

/// Gamma-encoded sRGB of an `OKLab` colour, clipped to the gamut.
fn oklab_to_rgb([l, a, b]: [f64; 3]) -> Rgb {
    let cube = |x: f64, y: f64| (l + x * a + y * b).powi(3);
    let long = cube(0.396_337_777_4, 0.215_803_757_3);
    let medium = cube(-0.105_561_345_8, -0.063_854_172_8);
    let short = cube(-0.089_484_177_5, -1.291_485_548_0);
    [
        4.076_741_662_1 * long - 3.307_711_591_3 * medium + 0.230_969_929_2 * short,
        -1.268_438_004_6 * long + 2.609_757_401_1 * medium - 0.341_319_396_5 * short,
        -0.004_196_086_3 * long - 0.703_418_614_7 * medium + 1.707_614_701_0 * short,
    ]
    .map(|c| {
        let c = c.clamp(0.0, 1.0);
        if c <= 0.003_130_8 {
            12.92 * c
        } else {
            1.055 * c.powf(1.0 / 2.4) - 0.055
        }
    })
}

fn linear(c: f64) -> f64 {
    if c <= 0.040_45 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn rgb_to_oklab(rgb: Rgb) -> [f64; 3] {
    let [r, g, b] = rgb.map(linear);
    let long = (0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_992_9 * b).cbrt();
    let medium = (0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b).cbrt();
    let short = (0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b).cbrt();
    [
        0.210_454_255_3 * long + 0.793_617_785_0 * medium - 0.004_072_046_8 * short,
        1.977_998_495_1 * long - 2.428_592_205_0 * medium + 0.450_593_709_9 * short,
        0.025_904_037_1 * long + 0.782_771_766_2 * medium - 0.808_675_766_0 * short,
    ]
}

/// One theme: the properties a browser would see with that theme's class on `<html>`.
struct Palette(BTreeMap<String, String>);

impl Palette {
    /// The colour and alpha of a value: `oklch()`, `#rrggbb`, `black`, `white`, or `var()`.
    fn value(&self, value: &str) -> (Rgb, f64) {
        let value = value.trim();
        let number = |text: &str| -> f64 {
            text.parse()
                .unwrap_or_else(|_| panic!("not a number in `{value}`"))
        };
        if let Some(name) = value.strip_prefix("var(").and_then(|v| v.strip_suffix(')')) {
            self.token(name)
        } else if let Some(hex) = value.strip_prefix('#') {
            let channel = |i: usize| {
                let pair = hex.get(i..i + 2).expect("six hex digits");
                f64::from(u8::from_str_radix(pair, 16).expect("hex digits")) / 255.0
            };
            ([channel(0), channel(2), channel(4)], 1.0)
        } else if let Some(body) = value
            .strip_prefix("oklch(")
            .and_then(|v| v.strip_suffix(')'))
        {
            let (colour, alpha) = match body.split_once('/') {
                Some((colour, alpha)) => {
                    (colour, number(alpha.trim().trim_end_matches('%')) / 100.0)
                }
                None => (body, 1.0),
            };
            let parts: Vec<f64> = colour.split_whitespace().map(number).collect();
            let [l, c, h] = parts[..] else {
                panic!("not an oklch colour: `{value}`");
            };
            let (sin, cos) = h.to_radians().sin_cos();
            (oklab_to_rgb([l, c * cos, c * sin]), alpha)
        } else {
            match value {
                "black" => ([0.0; 3], 1.0),
                "white" => ([1.0; 3], 1.0),
                _ => panic!("not a colour this test reads: `{value}`"),
            }
        }
    }

    fn token(&self, name: &str) -> (Rgb, f64) {
        let value = self
            .0
            .get(name)
            .unwrap_or_else(|| panic!("ui/themes.css sets no {name}"));
        self.value(value)
    }

    /// A colour as app.css makes it: `--a` (the token), `--a@14` (at 14% of its alpha),
    /// or `--a 70 --b` (`color-mix(in oklab, var(--a) 70%, var(--b))`, both opaque).
    fn colour(&self, expression: &str) -> (Rgb, f64) {
        let one = |name: &str| {
            if name.starts_with("--") {
                self.token(name)
            } else {
                self.value(name)
            }
        };
        match expression.split_whitespace().collect::<Vec<_>>()[..] {
            [a, share, b] => {
                let share: f64 = share.parse::<f64>().expect("a percentage") / 100.0;
                let [a, b] = [a, b].map(|name| rgb_to_oklab(one(name).0));
                let mix = [0, 1, 2].map(|i| a[i] * share + b[i] * (1.0 - share));
                (oklab_to_rgb(mix), 1.0)
            }
            [single] => match single.split_once('@') {
                Some((name, share)) => {
                    let (colour, alpha) = one(name);
                    let share: f64 = share.parse().expect("a percentage");
                    (colour, alpha * share / 100.0)
                }
                None => one(single),
            },
            _ => panic!("not a colour: `{expression}`"),
        }
    }

    /// The WCAG contrast of `front` against `layers`, the first of which is opaque and
    /// each of the rest painted over the ones before it.
    fn contrast(&self, front: &str, layers: &[&str]) -> f64 {
        let paint = |under: Rgb, (over, alpha): (Rgb, f64)| {
            [0, 1, 2].map(|i| over[i] * alpha + under[i] * (1.0 - alpha))
        };
        let behind = layers
            .iter()
            .fold([0.0; 3], |under, layer| paint(under, self.colour(layer)));
        let luminance = |rgb: Rgb| {
            let [r, g, b] = rgb.map(linear);
            0.2126 * r + 0.7152 * g + 0.0722 * b
        };
        let a = luminance(paint(behind, self.colour(front)));
        let b = luminance(behind);
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }
}

/// The declarations of the rule that starts with `opening` in `themes`.
fn declarations(themes: &str, opening: &str) -> BTreeMap<String, String> {
    let start = themes
        .find(opening)
        .unwrap_or_else(|| panic!("no rule starts with `{opening}`"));
    let body = &themes[start + opening.len()..];
    let body = &body[..body.find("\n}").expect("a closed rule")];
    body.lines()
        .filter_map(|line| line.trim().strip_suffix(';')?.split_once(':'))
        .filter(|(name, _)| name.starts_with("--"))
        .map(|(name, value)| (name.to_owned(), value.trim().to_owned()))
        .collect()
}

/// What is behind a colour, bottom layer first.
type Behind = &'static [&'static str];

const PAGE: Behind = &["--background"];
const CARD: Behind = &["--card"];
const POPOVER: Behind = &["--popover"];
const SIDEBAR: Behind = &["--sidebar"];
const MUTED: Behind = &["--muted"];
const ACCENT: Behind = &["--accent"];
/// A table's selected row.
const SELECTED: Behind = &["--card", "--gold-soft"];
/// A row under the pointer.
const HOVERED: Behind = &["--card", "--muted@50"];
/// Card headings and footers of keys.
const BAND: Behind = &["--card", "--muted@45"];
const LOG: Behind = &["--card", "--muted@30"];

/// WCAG 1.4.3: words, at 4.5:1.
const TEXT: &[(&str, &[Behind])] = &[
    (
        "--foreground",
        &[PAGE, CARD, POPOVER, SIDEBAR, MUTED, ACCENT],
    ),
    ("--card-foreground", &[CARD]),
    ("--popover-foreground", &[POPOVER]),
    ("--sidebar-foreground", &[SIDEBAR]),
    ("--sidebar-accent-foreground", &[&["--sidebar-accent"]]),
    ("--accent-foreground", &[ACCENT]),
    ("--primary-foreground", &[&["--primary"]]),
    ("--secondary-foreground", &[&["--secondary"]]),
    (
        "--muted-foreground",
        &[
            PAGE,
            CARD,
            POPOVER,
            SIDEBAR,
            MUTED,
            &["--sidebar-accent"],
            SELECTED,
            HOVERED,
            BAND,
            &["--popover", "--muted@45"],
        ],
    ),
    // Placeholders, over the fill Basecoat gives a dark field.
    (
        "--muted-foreground 80 --foreground",
        &[
            &["--background", "--input@30"],
            &["--card", "--input@30"],
            &["--popover", "--input@30"],
        ],
    ),
    // The date of the chosen release in About.
    ("--muted-foreground 60 --accent-foreground", &[ACCENT]),
    ("--gold-text", &[PAGE, CARD, POPOVER, ACCENT, SELECTED]),
    ("--ok-text", &[PAGE, CARD, POPOVER, MUTED, SELECTED]),
    ("--warn-text", &[CARD, SELECTED, HOVERED, LOG]),
    ("--destructive", &[CARD, POPOVER, MUTED, SELECTED, LOG]),
    // Destructive buttons and badges, and a form's error.
    (
        "--destructive-text",
        &[
            &["--destructive 10 --card"],
            &["--destructive 15 --card"],
            &["--card", "--destructive@12"],
            &["--popover", "--destructive@12"],
        ],
    ),
    // Amounts, the Connect button, and an alert's title.
    ("--ok 70 --foreground", &[SELECTED]),
    ("--destructive 90 --foreground", &[SELECTED]),
    ("--ok 45 --foreground", &[&["--card", "--ok@30"]]),
    ("--warn 60 --foreground", &[&["--card", "--warn@12"]]),
    (
        "--destructive 60 --foreground",
        &[&["--card", "--destructive@12"]],
    ),
    // Link pills, at rest and under the pointer, and the production pill.
    (
        "--link-hue",
        &[
            &["--link-hue 14 --card"],
            &["--link-hue 20 --card"],
            &["--sidebar", "--link-hue@14"],
        ],
    ),
    (
        "--link-hue-covers",
        &[
            &["--link-hue-covers 14 --card"],
            &["--link-hue-covers 20 --card"],
        ],
    ),
];

/// WCAG 1.4.11: edges, icons, focus, and the parts of a chart, at 3:1.
const MARKS: &[(&str, &[Behind])] = &[
    ("--input", &[PAGE, CARD, POPOVER]),
    // The thumb of a switch that is off, in a dark theme.
    ("--foreground", &[&["--input"]]),
    (
        "--ring",
        &[PAGE, CARD, POPOVER, SIDEBAR, MUTED, ACCENT, SELECTED],
    ),
    (
        "--gold",
        &[PAGE, CARD, POPOVER, SIDEBAR, MUTED, ACCENT, SELECTED],
    ),
    ("--ok", &[CARD, SIDEBAR, MUTED]),
    ("--warn", &[CARD, SIDEBAR, MUTED]),
    ("--destructive", &[CARD, SIDEBAR, MUTED]),
    // Status dots on their pill's tint, and alert icons on their box's.
    (
        "--ok 85 --foreground",
        &[&["--card", "--gold-soft", "--ok@14"]],
    ),
    (
        "--warn 85 --foreground",
        &[&["--card", "--gold-soft", "--warn@14"]],
    ),
    (
        "--destructive 85 --foreground",
        &[&["--card", "--gold-soft", "--destructive@14"]],
    ),
    ("--chart-1", &[CARD]),
    ("--chart-2", &[CARD]),
    ("--chart-3", &[CARD]),
    ("--chart-4", &[CARD]),
    ("--chart-5", &[CARD]),
    // The Overview's darker parts.
    ("--ok 80 black", &[CARD]),
    ("--destructive 80 black", &[CARD]),
    (
        "--kind-orders",
        &[POPOVER, &["--popover", "--kind-orders@8"]],
    ),
    (
        "--kind-digital",
        &[POPOVER, &["--popover", "--kind-digital@8"]],
    ),
    (
        "--kind-returns",
        &[POPOVER, &["--popover", "--kind-returns@8"]],
    ),
];

/// WCAG 2.2 AA (1.4.3 and 1.4.11), in every theme. It checks the pairs listed here, with
/// the mixes app.css makes of them; it can't tell that a rule in app.css uses a mark's
/// token for text.
/// UI-B011.
#[test]
fn every_theme_has_enough_contrast() {
    let themes = without_comments(&ui_file("themes.css"));
    let day = declarations(&themes, ":root {");
    let mut low = Vec::new();
    for (theme, rule) in [
        ("day", ":root {"),
        ("dusk", "html.dusk {"),
        ("night", "html.night {"),
    ] {
        let mut set = day.clone();
        set.extend(declarations(&themes, rule));
        let palette = Palette(set);
        for (pairs, minimum) in [(TEXT, 4.5), (MARKS, 3.0)] {
            for (front, backs) in pairs {
                for behind in *backs {
                    let contrast = palette.contrast(front, behind);
                    if contrast < minimum {
                        low.push(format!(
                            "{theme}: `{front}` on {behind:?} is {contrast:.2}:1, needs {minimum}:1"
                        ));
                    }
                }
            }
        }
    }

    assert!(
        low.is_empty(),
        "ui/themes.css falls below WCAG contrast:\n{}",
        low.join("\n")
    );
}
