#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]
//! What the code loses without some glyphs is what the same code compiles to without those rules.

use crate::*;

/// The glyphs of the font, then those only its source has.
fn order() -> GlyphOrder {
    let names = |list: &str| list.split_whitespace().map(String::from).collect::<Vec<_>>();
    let left_out = names("b.sc f_i grave ka-deva").into_iter().map(|name| LeftOutGlyph { name, ..LeftOutGlyph::default() });
    GlyphOrder::new(names(".notdef a b c f i a.sc c.sc acute")).unwrap().with_left_out(left_out)
}

fn compiled(code: &str) -> Result<Compiled, Vec<Diagnostic>> {
    let files = VirtualFiles::new("features.fea", code).unwrap();
    compile(&CompileRequest::new(&files, &order()))
}

#[test]
fn code_loses_what_needs_a_missing_glyph_and_nothing_else() {
    let marks = "markClass acute <anchor 0 0> @TOP;";
    let cases: [(&str, &str, &[&str]); 12] = [
        // Classes lose the glyph; those that go in pairs lose the pair.
        ("@lc = [a b c]; @sc = [a.sc b.sc c.sc]; feature smcp { sub @lc by @sc; } smcp;", "feature smcp { sub [a c] by [a.sc c.sc]; } smcp;", &[]),
        ("feature smcp { sub [a-c] by [a.sc-c.sc]; } smcp;", "feature smcp { sub [a c] by [a.sc c.sc]; } smcp;", &[]),
        ("feature ss01 { sub a from [b.sc a.sc]; } ss01;", "feature ss01 { sub a from [a.sc]; } ss01;", &[]),
        ("feature liga { sub f i by f_i; sub a c by c.sc; } liga;", "feature liga { sub a c by c.sc; } liga;", &["sub f i by f_i;"]),
        // A lookup and a feature left empty go, and the call; `aalt` no longer names it.
        (
            "feature aalt { feature liga; feature smcp; } aalt; lookup l { sub f i by f_i; } l; feature liga { lookup l; } liga; \
             feature smcp { sub a by a.sc; } smcp;",
            "feature aalt { feature smcp; } aalt; feature smcp { sub a by a.sc; } smcp;",
            &["sub f i by f_i;"],
        ),
        // The rule that called it still keeps the next one from applying.
        (
            "lookup l { sub b by b.sc; } l; feature calt { sub [a b]' lookup l c; sub a' c by a.sc; } calt;",
            "feature calt { ignore sub [a b]' c; sub a' c by a.sc; } calt;",
            &["sub b by b.sc;", "sub [a b]' lookup l c;"],
        ),
        ("feature calt { ignore sub b.sc a', c a'; sub a' by a.sc; } calt;", "feature calt { ignore sub c a'; sub a' by a.sc; } calt;", &[]),
        // Classes hold behind the block that defines them.
        (
            "feature ss01 { @x = [a b.sc]; sub b by b.sc; } ss01; feature ss02 { sub @x by c; } ss02;",
            "feature ss02 { sub a by c; } ss02;",
            &["sub b by b.sc;"],
        ),
        (
            "markClass acute <anchor 0 0> @TOP; markClass grave <anchor 0 0> @LOW; feature mark { pos base a <anchor 1 1> mark @TOP <anchor 2 2> \
             mark @LOW; pos base c <anchor 3 3> mark @LOW; } mark;",
            "markClass acute <anchor 0 0> @TOP; feature mark { pos base a <anchor 1 1> mark @TOP; } mark;",
            &["pos base c <anchor 3 3> mark @LOW;"],
        ),
        ("feature kern { pos [a b.sc] c 10; enum pos f_i [a b] 5; } kern;", "feature kern { pos [a] c 10; } kern;", &["enum pos f_i [a b] 5;"]),
        // No mark is in the set, so every mark is skipped.
        (
            "feature ccmp { lookupflag UseMarkFilteringSet [grave]; sub f i by a; } ccmp;",
            "feature ccmp { lookupflag IgnoreMarks; sub f i by a; } ccmp;",
            &[],
        ),
        ("feature akhn { sub ka-deva by a; sub a by c; } akhn;", "feature akhn { sub a by c; } akhn;", &["sub ka-deva by a;"]),
    ];
    for (code, same_as, rules) in cases {
        let got = compiled(code).unwrap_or_else(|d| panic!("{code}: {d:#?}"));
        let want = compiled(same_as).unwrap_or_else(|d| panic!("{same_as}: {d:#?}"));
        assert_eq!((&got.gsub, &got.gpos, &got.gdef), (&want.gsub, &want.gpos, &want.gdef), "{code}");
        assert_eq!(got.left_out.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(), rules, "{code}");
    }
    // Nothing but the class definitions is left of a font's code, which is no error.
    let none = compiled(&format!("{marks} feature liga {{ sub f i by f_i; }} liga;")).unwrap();
    assert_eq!((none.gsub, none.left_out[0].needs.clone()), (None, vec!["f_i".to_string()]));
}

/// A name nothing has stays an error with its place, unless its rule goes for another glyph.
#[test]
fn a_name_that_no_glyph_has_is_an_error_at_its_place() {
    let code = "@sc = [a.sc b.sc]; feature liga { sub f i by f_i; sub a by nosuch; } liga;";
    let found = compiled(code).unwrap_err();
    let [one] = found.as_slice() else { panic!("{found:#?}") };
    assert_eq!((one.message.as_str(), one.glyph.as_deref()), (Diagnostic::NO_GLYPH, Some("nosuch")));
    assert_eq!(code.get(one.span.clone()), Some("nosuch"));
    assert!(compiled("feature liga { sub nosuch f by f_i; sub a by c; } liga;").is_ok());
}

/// Generated rules do not take the place of a feature that went with its glyphs.
#[test]
fn a_feature_left_out_whole_still_counts_as_written() {
    let files =
        VirtualFiles::new("features.fea", "feature mark { pos a b.sc 5; } mark; feature kern { pos a b.sc 5;\n# Automatic Code\n} kern;").unwrap();
    let order = order();
    let first = first_pass(&CompileRequest::new(&files, &order)).unwrap();
    assert_eq!(first.features, [(Tag::new(b"kern"), true), (Tag::new(b"mark"), false)]);
}
