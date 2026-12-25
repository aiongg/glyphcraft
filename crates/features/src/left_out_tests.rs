#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use super::*;

fn font() -> Font {
    let mut font = Font::new("Taken Out");
    // A new family has the plain letters already.
    for name in ["f_i", "a.sc", "b.sc"] {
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

/// Entries that are off are in no font, so they keep nothing for those that are on; automatic ones are written anew.
#[test]
fn entries_that_are_off_or_automatic_keep_no_language_and_no_feature() {
    let turkish = |rule: &str| format!("script latn;\nlanguage TRK;\n{rule}");
    let off = |entry: Snippet| Snippet { disabled: true, ..entry };
    let automatic = |entry: Snippet| Snippet { automatic: true, ..entry };
    let start = entry("Start", "languagesystem latn dflt;");
    let liga = entry("liga", "sub a c by i;");
    let locl = entry("locl", &turkish("sub a by b.sc;"));
    let kept = turkish("ignore sub .notdef'; ");
    let gone = HashSet::from(["b.sc"]);
    let taken = |prefixes: &[&Snippet], features: &[&Snippet]| {
        let list = |entries: &[&Snippet]| entries.iter().map(|e| (*e).clone()).collect::<Vec<_>>();
        let mut font = font();
        font.features = Arc::new(Features { prefixes: list(prefixes), features: list(features), ..Features::default() });
        take_out(&font, None, &gone).unwrap()
    };

    let ss09 = off(entry("ss09", &turkish("sub b by c;")));
    let found = taken(&[&start], &[&liga, &locl, &ss09]);
    assert_eq!(codes(&found.features.features)[1..], [("locl", kept.as_str()), ("ss09", ss09.code.as_str())]);

    // A language system that is off lists nothing.
    let listed = off(entry("More", "languagesystem latn TRK;"));
    let found = taken(&[&start, &listed], &[&liga, &locl]);
    assert_eq!(codes(&found.features.features)[1..], [("locl", kept.as_str())]);

    // `aalt` loses the line of a feature that is only there switched off; one that is off itself loses its rules too.
    let aalt = entry("aalt", "feature liga;\nfeature ss01;");
    let ss01 = entry("ss01", "sub b by b.sc;");
    let other = off(entry("ss01", "sub b by c;\nsub c by b.sc;"));
    let found = taken(&[&start], &[&aalt, &liga, &ss01, &other]);
    assert_eq!(codes(&found.features.features), [("aalt", "feature liga;"), ("liga", "sub a c by i;"), ("ss01", "sub b by c;")]);
    assert_eq!(found.rules.len(), 2);

    // The rule goes into the entry written by hand, whatever the automatic one before it had or still has.
    let ss02 = entry("ss02", &turkish("sub b by b.sc;"));
    for rule in ["sub a by b.sc;", "sub a by b.sc;\nsub f by i;"] {
        let written = automatic(entry("locl", &turkish(rule)));
        let found = taken(&[&start], &[&liga, &written, &ss02]);
        assert_eq!(codes(&found.features.features)[1..], [("locl", written.code.as_str()), ("ss02", kept.as_str())]);
    }
}

/// What is copied within a rule is copied with its tokens.
#[test]
fn tokens_are_copied_as_they_are_written() {
    let alt = "$[name endswith \".alt\"]";
    for (code, want, rules) in [
        (format!("sub [a b]' [{alt}] by [a.sc b.sc];"), format!("sub [a]' [{alt}] by [a.sc]; ignore sub b' [{alt}];"), 0),
        (
            format!("sub [a b]' [c b.sc {alt}] {alt} by [a.sc b.sc];"),
            format!("sub [a]' [c {alt}] {alt} by [a.sc]; ignore sub b' [c {alt}] {alt};"),
            0,
        ),
        ("sub @Mixed [a b]' by [a.sc b.sc];".to_string(), "sub @Mixed [a]' by [a.sc]; ignore sub @Mixed b';".to_string(), 0),
        // The glyphs of a reverse rule become themselves, also those only a token tells.
        (format!("rsub [{alt}]' b by b.sc;\nrsub c' b by i;"), format!("rsub [{alt}]' b by [{alt}];\nrsub c' b by i;"), 1),
        (format!("rsub [c b.sc {alt}]' b by b.sc;\nrsub c' b by i;"), format!("rsub [c {alt}]' b by [c {alt}];\nrsub c' b by i;"), 1),
        ("rsub @Mixed' b by b.sc;\nrsub c' b by i;".to_string(), "rsub @Mixed' b by @Mixed;\nrsub c' b by i;".to_string(), 1),
        // Classes whose sizes are not known stay as long as they were, with the missing name for an error: the glyphs
        // behind it would else go with others.
        ("sub @Mixed by [a.sc c i];\nsub f by i;".to_string(), "sub [@Mixed b.sc] by [a.sc c i];\nsub f by i;".to_string(), 0),
        ("sub [a c i] by @Mixed;".to_string(), "sub [a c i] by [@Mixed b.sc];".to_string(), 0),
        ("sub [a @Mixed] by [i @Mixed];".to_string(), "sub [a @Mixed b.sc] by [i @Mixed b.sc];".to_string(), 0),
        (format!("sub [a b.sc {alt}] by [i c f];"), format!("sub [a b.sc {alt}] by [i c f];"), 0),
    ] {
        let mut font = font();
        let mixed = entry("Mixed", &format!("c b.sc {alt}"));
        font.features = Arc::new(Features { classes: vec![mixed], features: vec![entry("calt", &code)], ..Features::default() });
        let taken = take_out(&font, None, &HashSet::from(["b.sc"])).unwrap();
        assert_eq!(codes(&taken.features.features), [("calt", want.as_str())], "{code}");
        assert_eq!(codes(&taken.features.classes), [("Mixed", format!("c {alt}").as_str())]);
        assert_eq!(taken.rules.len(), rules, "{code}");
    }
}

/// A lookup block that is written has a name no entry has, on or off, in one removal and in a later one.
#[test]
fn the_lookups_written_have_names_of_their_own() {
    // Each glyph that goes stood between two rules.
    let parted = |tag: &str, glyph: &str| {
        let code = format!("pos {glyph} 5;\npos {glyph} b.sc -10;\npos {glyph} 10;\npos {glyph} f_i -10;\npos {glyph} 20;");
        entry(tag, &code)
    };
    let names = |features: &Features| {
        let code: Vec<&str> = features.features.iter().map(|e| e.code.as_str()).collect();
        let code = code.join("\n");
        code.split("lookup ").skip(1).map(|rest| rest.split_whitespace().next().unwrap().to_string()).collect::<Vec<_>>()
    };
    let mut font = font();
    let off = Snippet { disabled: true, ..parted("ss01", "b") };
    font.features = Arc::new(Features { features: vec![parted("kern", "a"), off], ..Features::default() });
    for (gone, count) in [("b.sc", 2), ("f_i", 4)] {
        let mut features = take_out(&font, None, &HashSet::from([gone])).unwrap().features;
        let found = names(&features);
        assert_eq!((found.len(), found.iter().collect::<HashSet<_>>().len()), (count, count), "{found:?}");
        // The other one is on for the next glyph.
        for entry in &mut features.features {
            entry.disabled = !entry.disabled;
        }
        font.remove_glyph(gone).unwrap();
        font.features = Arc::new(features);
    }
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
