#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]
//! What the text of the code loses without some glyphs is what the same code compiles to without those rules.
//! `cut_tests.rs` has what a font's tables lose.

use std::sync::OnceLock;

use crate::*;

/// The glyphs of the font, then those only its source has: more than glyph ids can number, so that the code
/// is compiled from the rewritten text.
fn order() -> &'static GlyphOrder {
    static ORDER: OnceLock<GlyphOrder> = OnceLock::new();
    ORDER.get_or_init(|| {
        let names = |list: &str| list.split_whitespace().map(String::from).collect::<Vec<_>>();
        let left_out = names("b.sc f_i grave ka-deva").into_iter().chain((0..MAX_GLYPHS).map(|n| format!("unused{n}")));
        let left_out = left_out.map(|name| LeftOutGlyph { name, ..LeftOutGlyph::default() });
        GlyphOrder::new(names(".notdef a b c f i a.sc c.sc acute d")).unwrap().with_left_out(left_out)
    })
}

fn compiled(code: &str) -> Result<Compiled, Vec<Diagnostic>> {
    let files = VirtualFiles::new("features.fea", code).unwrap();
    compile(&CompileRequest::new(&files, order()))
}

#[test]
fn code_loses_what_needs_a_missing_glyph_and_nothing_else() {
    let marks = "markClass acute <anchor 0 0> @TOP;";
    let cases: &[(&str, &str, &[&str])] = &[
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
        // Without its rule `except` still keeps the later ones from applying, and the rule does so without its
        // result; without its patterns the rule stays one in context.
        (
            "feature calt { except a b sub b by b.sc; sub b' by c; } calt;",
            "feature calt { ignore sub a' b; ignore sub b'; sub b' by c; } calt;",
            &["sub b by b.sc;"],
        ),
        ("feature calt { sub c by a; except b.sc a sub a by b; } calt;", "feature calt { sub c by a; sub a' by b; } calt;", &[]),
    ];
    for &(code, same_as, rules) in cases {
        let got = compiled(code).unwrap_or_else(|d| panic!("{code}: {d:#?}"));
        let want = compiled(same_as).unwrap_or_else(|d| panic!("{same_as}: {d:#?}"));
        assert_eq!((&got.gsub, &got.gpos, &got.gdef), (&want.gsub, &want.gpos, &want.gdef), "{code}");
        assert_eq!(got.left_out.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(), rules, "{code}");
    }
    // Nothing but the class definitions is left of a font's code, which is no error.
    let none = compiled(&format!("{marks} feature liga {{ sub f i by f_i; }} liga;")).unwrap();
    assert_eq!((none.gsub, none.left_out[0].needs.clone()), (None, vec!["f_i".to_string()]));
}

/// The rules of two lookups stay in two, those of one in one, whatever goes between them.
#[test]
fn rules_stay_in_the_lookups_they_were_in() {
    let cases: &[(&str, &str, &[&str])] = &[
        // A rule of another type, in both tables.
        (
            "feature ccmp { sub f i by a; sub b.sc' c by b; sub a c by c.sc; } ccmp;",
            "feature ccmp { lookup x { sub f i by a; } x; lookup y { sub a c by c.sc; } y; } ccmp;",
            &["sub b.sc' c by b;"],
        ),
        // One that loses its result alone still stands between them.
        (
            "feature ccmp { sub f i by a; sub b' c by b.sc; sub a c by c.sc; } ccmp;",
            "feature ccmp { sub f i by a; ignore sub b' c; sub a c by c.sc; } ccmp;",
            &["sub b' c by b.sc;"],
        ),
        (
            "feature kern { pos a 5; pos a b.sc -10; pos a 10; } kern;",
            "feature kern { lookup x { pos a 5; } x; lookup y { pos a 10; } y; } kern;",
            &["pos a b.sc -10;"],
        ),
        // A lookup block.
        (
            "feature ss01 { sub a by b; lookup l { sub f i by f_i; } l; sub b by c; } ss01;",
            "feature ss01 { lookup x { sub a by b; } x; lookup y { sub b by c; } y; } ss01;",
            &["sub f i by f_i;"],
        ),
        // Other lookup flags, which are the same without the glyph.
        (
            "feature ss01 { lookupflag UseMarkFilteringSet [acute grave]; sub a by b; lookupflag UseMarkFilteringSet [acute]; sub b by c; } ss01;",
            "feature ss01 { lookupflag UseMarkFilteringSet [acute]; lookup x { sub a by b; } x; lookup y { sub b by c; } y; } ss01;",
            &[],
        ),
        // The first of three, which made the second one a ligature lookup's.
        (
            "feature ss01 { sub f i by f_i; sub a by b; sub b by c d; } ss01;",
            "feature ss01 { lookup x { sub a by b; } x; lookup y { sub b by c d; } y; } ss01;",
            &["sub f i by f_i;"],
        ),
        // The one that held the others in a one-to-many lookup.
        (
            "feature ss01 { sub a by b; sub f by f_i i; sub b by NULL; } ss01;",
            "feature ss01 { sub b by NULL; sub a by b; } ss01;",
            &["sub f by f_i i;"],
        ),
        // In a lookup block, which holds no other.
        (
            "feature ss01 { lookup l { sub a by f; sub b by b.sc b; sub f i by c; } l; } ss01;",
            "feature ss01 { lookup x { sub a by f; } x; lookup y { ignore sub .notdef'; } y; lookup z { sub f i by c; } z; } ss01;",
            &["sub b by b.sc b;"],
        ),
        // What a lookup block set holds behind it.
        (
            "feature ss01 { lookup l { lookupflag IgnoreMarks; sub f i by f_i; } l; sub a c by c.sc; } ss01;",
            "feature ss01 { lookupflag IgnoreMarks; sub a c by c.sc; } ss01;",
            &["sub f i by f_i;"],
        ),
        (
            "languagesystem DFLT dflt; feature ss01 { sub a by b; lookup l { script latn; lookupflag RightToLeft; lookupflag IgnoreMarks; sub f i by f_i; \
             } l; sub a c by c.sc; } ss01;",
            "languagesystem DFLT dflt; feature ss01 { sub a by b; script latn; lookupflag IgnoreMarks; sub a c by c.sc; } ss01;",
            &["sub f i by f_i;"],
        ),
    ];
    for &(code, same_as, rules) in cases {
        let got = compiled(code).unwrap_or_else(|d| panic!("{code}: {d:#?}"));
        let want = compiled(same_as).unwrap_or_else(|d| panic!("{same_as}: {d:#?}"));
        assert_eq!((&got.gsub, &got.gpos, &got.gdef), (&want.gsub, &want.gpos, &want.gdef), "{code}");
        assert_eq!(got.left_out.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(), rules, "{code}");
    }

    // With a lookup for each type the ligature stood between two single substitutions, without it among them.
    let files = |code: &str| VirtualFiles::new("features.fea", code).unwrap();
    let order = order();
    let gsub = |code: &str, lookup_per_rule_type| {
        compile(&CompileRequest { lookup_per_rule_type, ..CompileRequest::new(&files(code), order) }).unwrap().gsub
    };
    let code = "feature liga { sub a by b; sub f i by f_i; sub b by c; } liga;";
    assert_eq!(gsub(code, true), gsub("feature liga { lookup x { sub a by b; } x; lookup y { sub b by c; } y; } liga;", true));
    assert_eq!(gsub(code, false), gsub("feature liga { sub a by b; sub b by c; } liga;", false));
}

/// A lookup block's name stands for its last lookup, also when nothing of that is left: not for the one before it.
#[test]
fn the_name_of_a_lookup_block_keeps_to_its_last_lookup() {
    let latn = "languagesystem DFLT dflt; languagesystem latn dflt;";
    let cases = [
        // A block outside a feature, called by a feature and in context.
        (
            "lookup l { sub a by b; sub b by c c; sub f i by f_i; } l; feature ss01 { lookup l; } ss01;".to_string(),
            "lookup x { sub b by c c; sub a by b; } x; lookup l { ignore sub .notdef'; } l; feature ss01 { lookup l; } ss01;".to_string(),
        ),
        (
            "lookup l { sub a by b; sub b by c c; sub f i by f_i; } l; feature calt { sub a' lookup l c; } calt;".into(),
            "lookup x { sub b by c c; sub a by b; } x; lookup l { ignore sub .notdef'; } l; feature calt { sub a' lookup l c; } calt;".into(),
        ),
        // A block in a feature.
        (
            "feature ss01 { lookup l { sub a by b; sub b by c c; sub f i by f_i; } l; } ss01; feature ss02 { lookup l; } ss02;".into(),
            "feature ss01 { lookup x { sub b by c c; sub a by b; } x; lookup l { ignore sub .notdef'; } l; } ss01; feature ss02 { lookup l; } ss02;"
                .into(),
        ),
        // An `ignore` rule, in both tables.
        (
            "lookup l { sub a by b; ignore sub b.sc' c; } l; feature ss01 { lookup l; } ss01;".into(),
            "lookup x { sub a by b; } x; lookup l { ignore sub .notdef'; } l; feature ss01 { lookup l; } ss01;".into(),
        ),
        (
            "lookup l { pos a 5; ignore pos b.sc' c; } l; feature kern { lookup l; } kern;".into(),
            "lookup x { pos a 5; } x; lookup l { ignore pos .notdef'; } l; feature kern { lookup l; } kern;".into(),
        ),
        // The last script part, with a rule and with a call.
        (
            format!("{latn} feature ss01 {{ lookup l {{ sub a by b; script latn; sub f i by f_i; }} l; }} ss01; feature ss02 {{ lookup l; }} ss02;"),
            format!(
                "{latn} feature ss01 {{ lookup x {{ sub a by b; }} x; script latn; lookup l {{ ignore sub .notdef'; }} l; }} ss01; \
                 feature ss02 {{ lookup l; }} ss02;"
            ),
        ),
        (
            format!(
                "{latn} lookup m {{ sub f i by f_i; }} m; feature ss01 {{ lookup l {{ sub a by b; script latn; lookup m; }} l; }} ss01; \
                 feature ss02 {{ lookup l; }} ss02;"
            ),
            format!(
                "{latn} feature ss01 {{ lookup x {{ sub a by b; }} x; script latn; lookup l {{ ignore sub .notdef'; }} l; }} ss01; \
                 feature ss02 {{ lookup l; }} ss02;"
            ),
        ),
        // A block outside a feature may have any name.
        (
            "lookup size { sub a by b; sub b by c c; sub f i by f_i; } size; feature ss01 { lookup size; } ss01;".into(),
            "lookup x { sub b by c c; sub a by b; } x; lookup l { ignore sub .notdef'; } l; feature ss01 { lookup l; } ss01;".into(),
        ),
        // The last lookup is still there.
        (
            "lookup l { sub a by b; sub b by c c; sub f i by f_i; sub f i by c; } l; feature ss01 { lookup l; } ss01;".into(),
            "lookup x { sub b by c c; sub a by b; } x; lookup l { sub f i by c; } l; feature ss01 { lookup l; } ss01;".into(),
        ),
    ];
    for (code, same_as) in &cases {
        let got = compiled(code).unwrap_or_else(|d| panic!("{code}: {d:#?}"));
        let want = compiled(same_as).unwrap_or_else(|d| panic!("{same_as}: {d:#?}"));
        assert_eq!((&got.gsub, &got.gpos), (&want.gsub, &want.gpos), "{code}");
    }
}

/// Where lookups are kept apart in code that is written back to the source: only a feature block's own rules go by type,
/// and what an include statement in a block brings is not known.
#[test]
fn lookups_are_kept_apart_in_the_source() {
    let ends = |code: &str, lookup_per_rule_type: bool| {
        let mut files = VirtualFiles::new("features.fea", code).unwrap();
        files.insert("x.fea", "sub c by d;").unwrap();
        let cut = left_out_rules(&files, order(), &Limits::default(), lookup_per_rule_type, &SourceCode::default())
            .unwrap_or_else(|d| panic!("{code}: {d:#?}"));
        cut.edits.iter().flat_map(|(_, edits)| edits).filter(|(_, with)| with.contains("lookup_end_") || with.contains("ignore")).count()
    };
    let body = "sub a by b; sub f i by f_i; sub b by c;";
    let types = [
        (format!("feature ss01 {{ {body} }} ss01;"), 1),
        (format!("variation ss01 heavy {{ {body} }} ss01;"), 0),
        (format!("feature ss01 {{ lookup l {{ {body} }} l; }} ss01;"), 0),
    ];
    for (code, count) in &types {
        assert_eq!((ends(code, true), ends(code, false)), (*count, 0), "{code}");
    }
    for (body, count) in [
        ("sub a by b; sub b.sc' c by b; include(x.fea); sub b by c;", 1),
        ("sub a by b; include(x.fea); sub b.sc' c by b; sub b by c;", 1),
        ("sub a by b; include(x.fea); sub b by b.sc; sub b by c;", 0),
        ("sub a by b; include(x.fea); sub b by c;", 0),
        ("lookup l { sub a by b; ignore sub b.sc' c; include(x.fea); sub b by c; } l;", 1),
        ("lookup l { sub a by b; include(x.fea); ignore sub b.sc' c; sub b by c; } l;", 1),
    ] {
        assert_eq!(ends(&format!("feature ss01 {{ {body} }} ss01;"), false), count, "{body}");
    }
}

/// Where kerned classes overlap, a rule kerns the first glyphs it did, and in the same subtable.
#[test]
fn kerned_classes_gain_no_pairs() {
    let cases = [
        // `a` never reached the second rule: the first settles all its pairs.
        ("pos [a b.sc] c 10; pos [a] d 5;", "pos [a] c 10;"),
        ("pos [a b.sc] c 10; pos [a b] d 5;", "pos [a] c 10; pos [b] d 5;"),
        ("pos [a] [b.sc] 10; pos [a] [b.sc c] 5; pos b c 5;", "pos b c 5;"),
        // The pairs of glyphs come first, but not before the classes of the subtable before theirs.
        ("pos [a] [b.sc] 10; pos a c 5;", "pos a c 5;"),
        ("pos [a] [b.sc] 10; subtable; pos a c 5; enum pos [a b] d 5;", "pos b d 5;"),
        // One subtable without the glyph, and a rule behind that would not fit in it.
        ("pos [a b.sc] [c] 10; pos [b a] [d] 5; pos [b a] [c f] 7;", "pos [a] [c] 10; pos [b] [c f] 7; pos [b] [d] 5;"),
        ("pos [a b.sc] [c] 10; pos [b] [d] 5; pos [i a] [c f] 7;", "pos [a] [c] 10; pos [b] [d] 5; pos [i] [c f] 7;"),
        // A value that might be an error keeps a rule that nothing reaches, for no pair.
        ("pos [a b.sc] c 10; pos [a] d <0 0 5 0>;", "pos [a] c 10;"),
        // Another lookup begins anew.
        ("pos [a b.sc] c 10; lookupflag IgnoreMarks; pos [a] d 5;", "pos [a] c 10; lookupflag IgnoreMarks; pos [a] d 5;"),
    ];
    for (code, same_as) in cases {
        let gpos = |code: &str| compiled(&format!("feature kern {{ {code} }} kern;")).unwrap_or_else(|d| panic!("{code}: {d:#?}")).gpos;
        assert_eq!(gpos(code), gpos(same_as), "{code}");
    }
}

/// A rule that stays keeps its errors: names no glyph has, and classes of different sizes.
#[test]
fn a_rule_that_stays_keeps_its_errors() {
    for code in [
        "feature smcp { sub [a nosuch] by [a.sc b.sc]; } smcp;",
        "feature smcp { sub [a b nosuch] by [nosuch b.sc a.sc]; } smcp;",
        "feature calt { ignore sub nosuch b.sc', c a'; sub a' by c; } calt;",
        "feature kern { pos [a b.sc nosuch] c 10; } kern;",
    ] {
        let found = compiled(code).expect_err(code);
        assert!(found.iter().any(|d| d.glyph.as_deref() == Some("nosuch")), "{code}: {found:#?}");
        assert!(found.iter().all(|d| d.glyph.as_deref() != Some("b.sc")), "{code}: {found:#?}");
    }
    for code in [
        "feature smcp { sub [a b c] by [a.sc b.sc]; } smcp;",
        "@x = [a b c]; @y = [a.sc b.sc]; feature smcp { sub @x by @y; } smcp;",
        "feature smcp { sub [a b c]' f by [a.sc b.sc]; } smcp;",
        "feature smcp { sub a by [b.sc c]; } smcp;",
        "feature smcp { sub [a b.sc] by [a.sc b c]; } smcp;",
        // Beside another place of the result a class of one glyph is a class.
        "feature ccmp { sub [a b.sc] by [c] d; } ccmp;",
        "feature ccmp { sub [a b.sc]' f by [c] d; } ccmp;",
        // Names of values and anchors.
        "feature kern { pos [a b.sc] c 10; pos [a] d <NOSUCH>; } kern;",
        "markClass acute <anchor 0 0> @TOP; markClass grave <anchor 0 0> @LOW; feature mark { pos base a <anchor 1 1> mark @TOP <anchor NOSUCH> \
         mark @LOW; } mark;",
        // Statements that cannot be read, in a block that has lost its rule.
        "feature ss01 { sub f i by f_i; nonsense a; } ss01;",
        "feature ss01 { sub f i by f_i; except a b; } ss01;",
        "feature ss01 { sub f i by f_i; feature liga; } ss01; feature liga { sub f i by f_i; } liga;",
    ] {
        let found = compiled(code).expect_err(code);
        assert!(found.iter().all(|d| d.glyph.is_none()), "{code}: {found:#?}");
    }
}

/// Long named classes in many rules are refused before the rules are written out with them.
#[test]
fn what_is_written_stays_within_the_limits() {
    let names = |letter: char, count: usize| (0..count).map(|n| format!("{letter}{n}")).collect::<Vec<_>>();
    let all = [vec![".notdef".to_string()], names('x', 100), names('y', 99)].concat();
    let gone = LeftOutGlyph { name: "y99".into(), ..LeftOutGlyph::default() };
    let order = GlyphOrder::new(all).unwrap().with_left_out([gone]);
    let rules = "sub @x by @y;\n".repeat(1_000);
    let code = format!("@x = [{}];\n@y = [{}];\nfeature ss01 {{\n{rules}}} ss01;", names('x', 100).join(" "), names('y', 100).join(" "));
    let files = VirtualFiles::new("features.fea", &code).unwrap();
    let cut = |limits: Limits| {
        left_out_rules(&files, &order, &limits, false, &SourceCode::default())
            .map(|cut| cut.edits.iter().flat_map(|(_, edits)| edits).map(|(_, with)| with.len()).sum::<usize>())
    };
    let few = cut(Limits { class_members: 1_000, ..Limits::NATIVE }).unwrap_err();
    assert_eq!(few[0].message, "glyph classes expand to more than 1000 glyphs in all");
    let small = cut(Limits { text_bytes: 100_000, ..Limits::NATIVE }).unwrap_err();
    assert_eq!(small[0].message, "the feature code is larger than 100000 bytes");
    assert!(cut(Limits::NATIVE).unwrap() <= Limits::NATIVE.text_bytes);

    // A class counts once where it is used, as in the check of the whole code.
    let files = VirtualFiles::new("features.fea", "feature smcp { sub [a b c] by [a.sc b.sc c.sc]; } smcp;").unwrap();
    let order = self::order();
    let limited = |class_members| {
        let limits = Limits { class_members, ..Limits::NATIVE };
        compile(&CompileRequest { limits, ..CompileRequest::new(&files, order) })
    };
    assert!(limited(6).is_ok());
    assert!(limited(5).is_err());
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
    let first = first_pass(&CompileRequest::new(&files, order)).unwrap();
    assert_eq!(first.features, [(Tag::new(b"kern"), true), (Tag::new(b"mark"), false)]);
}

/// A language that only a rule that goes gave a record of its own keeps it, by a rule that does nothing. Where no
/// other record would take its text, or another rule keeps it, nothing is written.
#[test]
fn a_language_keeps_the_record_its_text_is_shaped_with() {
    let written = |code: &str| {
        let files = VirtualFiles::new("features.fea", code).unwrap();
        let cut = left_out_rules(&files, order(), &Limits::default(), false, &SourceCode::default()).unwrap_or_else(|d| panic!("{code}: {d:#?}"));
        let mut out = String::new();
        let mut from = 0;
        for (range, with) in cut.edits.iter().flat_map(|(_, edits)| edits) {
            out += code.get(from..range.start).unwrap();
            out += with;
            from = range.end;
        }
        (out + code.get(from..).unwrap()).split_whitespace().collect::<Vec<_>>().join(" ")
    };
    let liga = "languagesystem latn dflt; feature liga { sub f i by c; } liga;";
    for (code, want) in [
        (
            "feature locl { script latn; language TRK; sub a by b.sc; } locl;",
            "feature locl { script latn; language TRK; ignore sub .notdef'; } locl;",
        ),
        // Before a lookup of the other table.
        (
            "feature locl { script latn; language TRK; pos a 5; sub a by b.sc; } locl;",
            "feature locl { script latn; language TRK; ignore sub .notdef'; pos a 5; } locl;",
        ),
        // In place of a lookup block, and once for two languages that have the same rules.
        (
            "feature locl { script cyrl; lookup l { sub a by b.sc; } l; language BGR; language SRB; } locl;",
            "feature locl { script cyrl; ignore sub .notdef'; language BGR; language SRB; } locl;",
        ),
        // Another rule of the language.
        (
            "feature locl { script latn; language TRK; sub a by b.sc; sub b by c; } locl;",
            "feature locl { script latn; language TRK; sub b by c; } locl;",
        ),
        // The language has the default rules, or the table has no other record.
        ("feature locl { sub a by b.sc; } locl;", ""),
        ("feature kern { script latn; language TRK; pos a b.sc 5; } kern;", ""),
    ] {
        assert_eq!(written(&format!("{liga} {code}")), format!("{liga} {want}").trim_end(), "{code}");
    }
}

/// A contextual rule that loses only its result still keeps the later rules of its lookup from the glyphs in its context.
#[test]
fn a_contextual_rule_without_its_result_still_stops_others() {
    let cases = [
        ("sub a' b by b.sc;", "ignore sub a' b;"),
        ("sub c f' i' a by f_i;", "ignore sub c f' i' a;"),
        ("sub a' b by c b.sc;", "ignore sub a' b;"),
        ("sub a' [b b.sc] from [b.sc f_i];", "ignore sub a' [b];"),
        ("sub [a b]' c by b.sc;", "ignore sub [a b]' c;"),
        ("substitute \\a' b by b.sc;", "ignore substitute \\a' b;"),
        // Some glyphs of a class, by name or in place, beside others in the context.
        ("sub [a b]' c by [a.sc b.sc];", "sub [a]' c by [a.sc]; ignore sub b' c;"),
        (
            "@l = [a b c]; @s = [b.sc b.sc c.sc]; sub @l [d b.sc @l] @l' by @s;",
            "@l = [a b c]; @s = [c.sc]; sub @l [d @l] [c]' by [c.sc]; ignore sub @l [d @l] [a b]';",
        ),
        ("sub [b.sc a]' c by [a b.sc];", "ignore sub [a]' c;"),
        // Without a place it could never apply.
        ("sub b.sc' c by b.sc;", ""),
        ("sub a' b.sc by b.sc;", ""),
        // `except` marks the glyphs of its rule.
        ("except a c sub a c by b.sc;", "ignore sub a' c; ignore sub a' c';"),
        ("except b.sc c sub [a b] by [a.sc b.sc];", "sub [a]' by [a.sc]; ignore sub b';"),
        // A reverse rule leaves the glyph as it is.
        ("rsub a' b by b.sc;", "rsub a' b by a;"),
        ("rsub [a b]' [b b.sc] by b.sc;", "rsub [a b]' [b] by [a b];"),
        ("rsub [a b b.sc]' b by [a.sc b.sc c];", "rsub [a b]' b by [a.sc b];"),
        ("rsub a' b.sc by b.sc;", ""),
    ];
    for (code, same_as) in cases {
        // Another rule keeps the feature, and is of the lookup.
        let after = if code.contains("rsub") { "rsub [a b]' by c;" } else { "sub [a b f]' by c;" };
        let gsub = |code: &str| {
            let code = format!("feature calt {{ {code} {after} }} calt;");
            compiled(&code).unwrap_or_else(|d| panic!("{code}: {d:#?}")).gsub
        };
        assert_eq!(gsub(code), gsub(same_as), "{code}");
    }
}

/// Rules in files that are written anew neither keep a language's record nor are written to keep it.
#[test]
fn a_file_written_anew_keeps_no_record() {
    let own = "script latn;\nlanguage TRK;\n";
    let mut files = VirtualFiles::new("features.fea", "include(auto.fea);\ninclude(hand.fea);").unwrap();
    let auto =
        format!("languagesystem latn dflt;\nfeature liga {{ sub a c by d; }} liga;\nfeature locl {{ {own}sub a by b.sc;\nsub f by i; }} locl;");
    files.insert("auto.fea", &auto).unwrap();
    files.insert("hand.fea", &format!("feature ss01 {{ {own}sub b by b.sc; }} ss01;")).unwrap();
    let kept = |remade: &[&'static str]| {
        let code = SourceCode { remade: remade.iter().copied().collect(), ..SourceCode::default() };
        let cut = left_out_rules(&files, order(), &Limits::default(), false, &code).unwrap();
        cut.edits.into_iter().filter(|(_, edits)| edits.iter().any(|(_, with)| with.contains("ignore"))).map(|(path, _)| path).collect::<Vec<_>>()
    };
    assert_eq!(kept(&[]), Vec::<String>::new());
    assert_eq!(kept(&["auto.fea"]), ["hand.fea"]);
}
