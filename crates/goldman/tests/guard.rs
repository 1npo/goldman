//! Fails when a unit-test file reaches a system boundary. Unit tests (`tests/unit/`),
//! the cases they share with the integration target (`tests/cases/`), and the fakes
//! (`tests/fakes/`) read and write no disk and open no
//! sockets or subprocesses; anything that needs one is an integration test
//! (`tests/integration/`). The fakes stand in for the boundary instead.
//!
//! Fails too when a theme's palette in `ui/themes.css` is incomplete, or a rule in
//! `ui/app.css` names a theme instead of using its tokens.

use std::collections::BTreeSet;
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
