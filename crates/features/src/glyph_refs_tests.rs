//! The glyph names of feature code: what is one, which are undefined, and renaming them.

use std::collections::{HashMap, HashSet};

use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Features, Font, Snippet};

use super::*;

fn names_of(code: &str, form: Form, font: &[&str]) -> Vec<String> {
    mentions(code, form, &|n| font.contains(&n))
        .into_iter()
        .map(|m| match m {
            Mention::Name { name, .. } => name,
            Mention::Range { first, last, .. } => format!("{first}..{last}"),
        })
        .collect()
}

#[test]
fn only_glyph_names_are_read() {
    let code = concat!(
        "feature liga { # sub comment by x;\n",
        "  script latn; language TRK exclude_dflt;\n",
        "  lookupflag UseMarkFilteringSet [m1];\n",
        "  lookup liga useExtension { sub f i by f_i; } liga;\n",
        "  ignore sub a' b;\n",
        "  enum pos \\by [c d] -10;\n",
        "  pos a' lookup liga e <-10 0 wght 0>;\n",
        "  pos base g <anchor 1 2> mark @TOP;\n",
        "  sub @c by $[name endsWith \"z\"];\n",
        "  featureNames { name \"sub q by r;\"; };\n",
        "} liga;\n",
        "anon sbit {\n sub y by z;\n} sbit;\n",
        "table vmtx { VertOriginY h 880; } vmtx;\n",
        "@K = [i-k o - q \\123];\n",
    );
    let expected = ["m1", "f", "i", "f_i", "a", "b", "by", "c", "d", "a", "e", "g", "h", "i..k", "o..q"];
    assert_eq!(names_of(code, Form::Statements, &["a"]), expected);
}

#[test]
fn a_hyphen_is_part_of_a_name_the_font_has_and_else_splits_a_range() {
    assert_eq!(names_of("be-cy a-c x.sc-z.sc io-cy", Form::Members, &["be-cy"]), ["be-cy", "a..c", "x.sc..z.sc", "io-cy"]);
}

fn entry(name: &str, code: &str) -> Snippet {
    Snippet { name: name.into(), code: code.into(), ..Snippet::default() }
}

#[test]
fn undefined_glyphs_are_listed_once_per_entry_with_their_line() {
    let data = GlyphData::new().unwrap();
    let mut font = Font::new("T");
    font.glyph_mut("B").unwrap().export = false;
    font.features = std::sync::Arc::new(Features {
        prefixes: vec![entry("P", "languagesystem DFLT dflt;\ninclude(other.fea);\nsub .notdef by A;")],
        classes: vec![entry("Cl", "A nope\nB")],
        features: vec![
            entry("liga", "# nope\nsub [A-C] by A;\nsub nope nope by liga;\nsub B by A;\n"),
            Snippet { disabled: true, ..entry("calt", "sub gone by A;") },
        ],
    });
    let found: Vec<(String, &str, String, usize, bool)> =
        undefined_glyphs(&font, &data).unwrap().into_iter().map(|u| (u.name, u.kind, u.entry, u.line, u.not_exported)).collect();
    let row = |n: &str, k: &'static str, e: &str, l, x| (n.to_string(), k, e.to_string(), l, x);
    assert_eq!(
        found,
        [
            row("nope", "class", "Cl", 1, false),
            row("B", "class", "Cl", 2, true),
            row("nope", "feature", "liga", 3, false),
            row("liga", "feature", "liga", 3, false),
            row("B", "feature", "liga", 4, true),
        ]
    );

    font.features = std::sync::Arc::new(Features { features: vec![entry("big", &" ".repeat(MAX_ENTRY_BYTES + 1))], ..Features::default() });
    assert!(undefined_glyphs(&font, &data).unwrap_err().contains("big"));
}

fn rewrite(code: &str, form: Form, font: &[&str], renames: &[(&str, &str)]) -> Rewritten {
    let known: HashSet<&str> = font.iter().copied().collect();
    let map: HashMap<&str, &str> = renames.iter().copied().collect();
    Renamer::new(&known, &map).rewrite(code, form)
}

#[test]
fn names_swap_at_once_and_ranges_that_no_longer_sort_are_written_out() {
    let font = ["a", "b", "c", "d"];
    let swap = [("a", "b"), ("b", "a")];
    let r = rewrite("markClass [a-c] <anchor 0 0> @a; # a\nsub a by b; sub \\a by c;", Form::Statements, &font, &swap);
    assert_eq!(r.code.as_deref(), Some("markClass [b a c] <anchor 0 0> @a; # a\nsub b by a; sub \\b by c;"));
    assert!(r.still_used.is_empty(), "{:?}", r.still_used);
    assert_eq!(rewrite("a - c d", Form::Members, &font, &swap).code.as_deref(), Some("b a c d"));
}

#[test]
fn a_range_stays_a_range_when_its_ends_still_stand_for_its_members() {
    let font = ["a", "b", "c"];
    let renames = [("a", "a.sc"), ("b", "b.sc"), ("c", "c.sc")];
    assert_eq!(rewrite("[a-c] [a - c]", Form::Members, &font, &renames).code.as_deref(), Some("[a.sc-c.sc] [a.sc - c.sc]"));
    assert_eq!(rewrite("[a-c]", Form::Members, &font, &[("z", "y")]).code, None);
}

#[test]
fn what_cannot_be_rewritten_is_reported() {
    let font = ["a", "b"];
    let renames = [("a", "by"), ("b", "two words")];
    let r = rewrite("sub a by b; pos a ${a:width}; sub x by [$[name == a]];", Form::Statements, &font, &renames);
    assert_eq!(r.code.as_deref(), Some("sub \\by by b; pos \\by ${by:width}; sub x by [$[name == a]];"), "a keyword is escaped");
    assert_eq!(r.still_used, ["b", "a"]);
}

#[test]
fn ranges_past_the_budget_and_overlong_words_are_not_passed_over() {
    let mut font = Font::new("T");
    // The same 1,000 names again and again: the list of undefined ones is not full before the
    // budget is spent.
    let ranges = "g000-g999 ".repeat(MAX_RANGE_NAMES / 1_000 + 1);
    font.features = std::sync::Arc::new(Features { classes: vec![entry("Big", &ranges)], ..Features::default() });
    assert!(undefined_glyphs(&font, &GlyphData::new().unwrap()).unwrap_err().contains("names"));

    let long = "a-".repeat(MAX_RANGE_WORD);
    assert_eq!(names_of(&long, Form::Members, &["a"]), std::slice::from_ref(&long), "read as one name, not split");
}
