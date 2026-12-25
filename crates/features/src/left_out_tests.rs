#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use super::*;

fn font() -> Font {
    let mut font = Font::new("Taken Out");
    for name in ["A", "B", "C", "a", "b", "c", "f", "i", "f_i", "a.sc", "b.sc"] {
        font.add_glyph(name, Vec::new(), 500.0).unwrap();
    }
    font
}

fn entry(name: &str, code: &str) -> Snippet {
    Snippet { name: name.into(), code: code.into(), ..Snippet::default() }
}

fn codes(list: &[Snippet]) -> Vec<(&str, &str)> {
    list.iter().map(|e| (e.name.as_str(), e.code.as_str())).collect()
}

/// Rules go with the glyph they need, a class keeps the rest, an entry left empty goes, and the
/// text around them stays as it is written. Automatic entries are left to Update.
#[test]
fn the_rules_of_glyphs_that_go_are_taken_out_of_the_code() {
    let mut font = font();
    let off = Snippet { disabled: true, ..entry("ss02", "sub f_i by A;\nsub A by B;") };
    let automatic = Snippet { automatic: true, ..entry("smcp", "sub b by b.sc;") };
    font.features = Arc::new(Features {
        prefixes: vec![entry("Lookups", "lookup join {\n    sub f i by f_i;\n} join;\n")],
        classes: vec![entry("Low", "a b c"), entry("Joined", "f_i"), entry("Token", "$[name endswith \".sc\"] b.sc")],
        features: vec![
            entry("liga", "# Joined letters\nlookup join;"),
            entry("ss01", "# Kept\nsub A by B; # and this\nsub @Low by A;\n    sub [a b.sc C] by B;\nsub b.sc by B;\nsub @Token by A;\n"),
            off,
            automatic,
        ],
    });
    let taken = take_out(&font, None, &HashSet::from(["f_i", "b.sc", "b"])).unwrap();
    assert!(taken.features.prefixes.is_empty());
    assert_eq!(codes(&taken.features.classes), [("Low", "a c"), ("Token", "$[name endswith \".sc\"]")]);
    assert_eq!(
        codes(&taken.features.features),
        [
            ("ss01", "# Kept\nsub A by B; # and this\nsub @Low by A;\n    sub [a C] by B;\nsub @Token by A;\n"),
            ("ss02", "sub A by B;"),
            ("smcp", "sub b by b.sc;"),
        ]
    );
    let rules: Vec<(&str, &str)> = taken.rules.iter().map(|r| (r.place.as_str(), r.rule.as_str())).collect();
    assert_eq!(
        rules,
        [("prefix `Lookups`, line 2", "sub f i by f_i;"), ("feature `ss01`, line 5", "sub b.sc by B;"), ("feature `ss02`, line 1", "sub f_i by A;"),]
    );
    assert_eq!(take_out(&font, None, &HashSet::from(["i.alt"])).unwrap().features, *font.features);
}

/// What is written goes by how the font's code is compiled: with a lookup for each type of rule or without.
#[test]
fn rules_keep_to_the_lookups_the_font_puts_them_in() {
    use glyphcraft_model::Param;
    use glyphcraft_model::plist::Value;
    for (on, code) in [(false, "sub a by b;\nsub b by c;"), (true, "sub a by b;\nlookup lookup_end_1 { } lookup_end_1; \nsub b by c;")] {
        let mut font = font();
        Arc::make_mut(&mut font.info).params.0.push(Param::new("MakeOTF Compatibility Mode", Value::Bool(on))); // brand-ok: the file-format key
        font.features = Arc::new(Features { features: vec![entry("liga", "sub a by b;\nsub f i by f_i;\nsub b by c;")], ..Features::default() });
        let taken = take_out(&font, None, &HashSet::from(["f_i"])).unwrap();
        assert_eq!(codes(&taken.features.features), [("liga", code)]);
    }
}

/// A language whose own rules go does not get the features of the default one.
#[test]
fn a_language_without_its_rules_keeps_its_statements() {
    let mut font = font();
    font.features = Arc::new(Features {
        prefixes: vec![entry("Start", "languagesystem latn dflt;")],
        features: vec![entry("liga", "sub f i by c;"), entry("locl", "script latn;\nlanguage TRK;\nsub a by f_i;")],
        ..Features::default()
    });
    let taken = take_out(&font, None, &HashSet::from(["f_i"])).unwrap();
    assert_eq!(codes(&taken.features.features), [("liga", "sub f i by c;"), ("locl", "script latn;\nlanguage TRK;\nignore sub .notdef'; ")]);
    assert_eq!(taken.rules.len(), 1);
}

/// A name used in several places is one error, which says so; other errors stay as they are.
#[test]
fn a_name_that_no_glyph_has_is_told_once() {
    let at = |name: Option<&str>, message: &str| EntryDiagnostic {
        place: None,
        diagnostic: Diagnostic { glyph: name.map(str::to_string), ..Diagnostic::request(glyphcraft_fea::Severity::Error, message) },
    };
    let none = Diagnostic::NO_GLYPH;
    let found = vec![at(Some("x"), none), at(None, "a fault"), at(Some("y"), none), at(Some("x"), none), at(None, "a fault")];
    let told = one_per_name(found);
    let messages: Vec<&str> = told.iter().map(EntryDiagnostic::message).collect();
    assert_eq!(messages, ["glyph not in font: x, in 2 places", "a fault", "glyph not in font: y", "a fault"]);
    assert_eq!(one_per_name(told.clone()), told);
}
