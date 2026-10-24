//! The CSS contract of the desktop shell (decision U13): the shell's stylesheet uses
//! only the ui-kit's tokens, and every class it names is a class the shell's views set.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::Path;

/// The shell's stylesheet.
fn shell_css() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/shell.css");
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path:?}: {error}"))
}

/// The code of `code` up to its first test module, whatever gate carries it: the probe
/// classes of the tests are not part of the view contract, and a module gated
/// `#[cfg(all(test, feature = "gui-tests"))]` is a test module as much as one gated
/// plain `#[cfg(test)]` (round-11 review note, Finding 5).
fn strip_test_code(code: &str) -> String {
    let cuts = ["#[cfg(test)]", "#[cfg(all(test"];
    let at = cuts.iter().filter_map(|cut| code.find(cut)).min();
    match at {
        Some(start) => code[..start].to_owned(),
        None => code.to_owned(),
    }
}

/// The shell's own sources: the files that set the classes the stylesheet names.
fn view_sources() -> Vec<(String, String)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ui");
    let mut found = Vec::new();
    let mut stack = vec![root];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap_or_else(|error| panic!("{dir:?}: {error}")) {
            let path = entry
                .unwrap_or_else(|error| panic!("{dir:?}: {error}"))
                .path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            let name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            if !name.ends_with(".rs") {
                continue;
            }
            let code =
                std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path:?}: {error}"));
            // A test's probe class is not part of the view contract.
            let code = strip_test_code(&code);
            found.push((name, code));
        }
    }
    found.sort_by(|a, b| a.0.cmp(&b.0));
    found
}

/// The comment-free slices of `css`, in order.
fn strip_comments(css: &str) -> String {
    let mut parts = Vec::new();
    for (index, part) in css.split("/*").enumerate() {
        if index == 0 {
            parts.push(part);
        } else if let Some(end) = part.find("*/") {
            parts.push(&part[end + 2..]);
        }
    }
    parts.join("")
}

/// The class selectors of a stylesheet: every `.name` outside `{ … }` blocks.
fn class_selectors(css: &str) -> Vec<String> {
    let code = strip_comments(css);
    let mut selector_text = String::new();
    let mut in_block = false;
    for character in code.chars() {
        match character {
            '{' => in_block = true,
            '}' => in_block = false,
            _ if !in_block => selector_text.push(character),
            _ => {}
        }
    }
    let mut found = Vec::new();
    let mut rest = selector_text.as_str();
    while let Some(dot) = rest.find('.') {
        let tail = &rest[dot + 1..];
        let length = tail
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
            .unwrap_or(tail.len());
        if length > 0 {
            found.push(tail[..length].to_owned());
        }
        rest = &tail[length..];
    }
    found.sort();
    found.dedup();
    found
}

/// The class names the shell's views set: the string literals of `.class("…")` and
/// `.toggle_class("…")`.
fn view_classes() -> Vec<String> {
    let mut found = Vec::new();
    for (_, code) in view_sources() {
        for marker in [".class(\"", ".toggle_class(\""] {
            let mut rest = code.as_str();
            while let Some(at) = rest.find(marker) {
                let tail = &rest[at + marker.len()..];
                let end = tail.find('"').unwrap_or(tail.len());
                if end > 0 {
                    found.push(tail[..end].to_owned());
                }
                rest = &tail[end..];
            }
        }
    }
    found.sort();
    found.dedup();
    found
}

/// The CSS keyword colours the contract treats as literals: the 16 basic named colours
/// plus `transparent`.
const NAMED_COLOURS: [&str; 17] = [
    "aqua",
    "black",
    "blue",
    "fuchsia",
    "gray",
    "green",
    "lime",
    "maroon",
    "navy",
    "olive",
    "purple",
    "red",
    "silver",
    "teal",
    "transparent",
    "white",
    "yellow",
];

/// The alphanumeric runs of `code`, lower-cased.
fn keyword_runs(code: &str) -> impl Iterator<Item = String> + '_ {
    code.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
        .filter(|run| !run.is_empty())
        .map(str::to_ascii_lowercase)
}

/// Whether one comment-stripped line carries a literal colour in any form the contract
/// tracks: a hex `#…`, a functional colour or a keyword colour.
fn has_literal_colour(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    lower.contains('#')
        || lower.contains("rgb(")
        || lower.contains("rgba(")
        || lower.contains("hsl(")
        || lower.contains("hsla(")
        || lower.contains("oklch(")
        || lower.contains("color-mix(")
        || keyword_runs(line).any(|run| NAMED_COLOURS.contains(&run.as_str()))
}

#[test]
fn the_shell_css_contains_no_literal_colours() {
    let css = shell_css();
    for (number, line) in strip_comments(&css).lines().enumerate() {
        assert!(
            !has_literal_colour(line),
            "shell.css line {} has a literal colour: {line}",
            number + 1
        );
    }
}

#[test]
fn every_colour_of_the_shell_css_is_a_ui_token() {
    let css = shell_css();
    let mut used = Vec::new();
    let mut rest = css.as_str();
    while let Some(start) = rest.find("var(") {
        let tail = &rest[start + 4..];
        let end = tail.find(')').unwrap_or(tail.len());
        used.push(tail[..end].trim().to_owned());
        rest = &tail[end..];
    }
    assert!(!used.is_empty(), "the shell css uses no token at all");
    for token in used {
        assert!(
            token.starts_with("--ui-"),
            "{token} is not one of the ui-kit's tokens"
        );
    }
}

#[test]
fn every_class_the_views_set_has_a_rule_and_every_rule_has_a_class() {
    let styled = class_selectors(&shell_css());
    let set_by_views = view_classes();
    assert!(!styled.is_empty(), "the shell css has no rule at all");
    for selector in &styled {
        assert!(
            set_by_views.contains(selector),
            "{selector} is styled by shell.css but set by no view"
        );
    }
    for name in &set_by_views {
        assert!(
            styled.contains(name),
            "{name} is set by a view but shell.css has no rule for it"
        );
    }
}

#[test]
fn the_scanner_cuts_test_code_behind_every_gate() {
    // A probe class inside a gated test module must not be read as a view class
    // (round-11 review note, Finding 5).
    let plain = "fn a() { .class(\"real\"); }\n#[cfg(test)]\nmod t { .class(\"probe\"); }";
    let gated = "fn a() { .class(\"real\"); }\n#[cfg(all(test, feature = \"gui-tests\"))]\nmod t { .class(\"probe\"); }";
    assert_eq!(strip_test_code(plain), "fn a() { .class(\"real\"); }\n");
    assert_eq!(strip_test_code(gated), "fn a() { .class(\"real\"); }\n");
    // Production code after the gate does not exist, but a file without a test module
    // is taken as it is.
    let none = "fn a() { .class(\"real\"); }";
    assert_eq!(strip_test_code(none), none);
}

#[test]
fn the_scanner_catches_the_forms_it_must_catch() {
    // The scanner itself must not rot.
    assert!(has_literal_colour(".x { color: #fff; }"));
    assert!(has_literal_colour(".x { color: rgb(1, 2, 3); }"));
    assert!(has_literal_colour(".x { color: white; }"));
    assert!(!has_literal_colour(".x { color: var(--ui-text); }"));
    assert!(!has_literal_colour(
        ".transparent-panel { color: var(--ui-text); }"
    ));
}
