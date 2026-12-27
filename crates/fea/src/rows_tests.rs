//! One test per `fea.*` construct, with code from the
//! construct's section of the feature file specification, plus the guards of `check.rs`,
//! `resolve.rs` and `provider.rs` and the hostile inputs of `docs/plans/M8.md` § 5. A test
//! whose name ends in `_gap` pins a construct that is not supported: it must fail with a
//! message, never panic.

use std::collections::BTreeMap;

use crate::*;

const NAMES: &str = ".notdef space a b c d e f g h i j k l m n o p q r s t u v w x y z A B C D E F G H I J K L M N O P Q R S T U V W X Y Z \
    zero one two three four five six seven eight nine a.sc b.sc c.sc A.sc B.sc a.alt b.alt c.alt a.alt2 f_i f_f_i f_l f_f c_t \
    acute grave cedilla dieresis dotbelow acutecomb gravecomb lam_alef e.fina e.init hyphen period comma x-y sub by";

fn order() -> GlyphOrder {
    GlyphOrder::new(NAMES.split_whitespace().map(String::from).collect()).unwrap()
}

fn files(code: &str) -> VirtualFiles {
    VirtualFiles::new("features.fea", code).unwrap()
}

fn run_files(files: &VirtualFiles) -> Result<Compiled, Vec<Diagnostic>> {
    compile(&CompileRequest::new(files, &order()))
}

fn run(code: &str) -> Result<Compiled, Vec<Diagnostic>> {
    run_files(&files(code))
}

fn ok(code: &str) -> Compiled {
    run(code).unwrap_or_else(|d| panic!("expected to compile, got {d:#?}"))
}

/// Fails with at least one error, and with no internal failure of the compiler.
fn fails(code: &str) -> Vec<Diagnostic> {
    let d = run(code).expect_err("expected an error");
    assert!(d.iter().any(Diagnostic::is_error), "{d:#?}");
    assert!(!d.iter().any(|d| d.message.contains("please report")), "{d:#?}");
    d
}

fn fails_with(code: &str, needle: &str) {
    let d = fails(code);
    assert!(d.iter().any(|d| d.message.contains(needle)), "no `{needle}` in {d:#?}");
}

fn warns(c: &Compiled, needle: &str) -> bool {
    c.warnings.iter().any(|d| d.message.contains(needle))
}

fn be16(bytes: &[u8], at: usize) -> usize {
    usize::from(u16::from_be_bytes([bytes[at], bytes[at + 1]]))
}

/// The lookup types of a `GSUB` or `GPOS` table; an extension lookup reports 100 plus the type
/// it wraps.
fn lookup_types(bytes: &[u8], extension: usize) -> Vec<usize> {
    let list = be16(bytes, 8);
    (0..be16(bytes, list))
        .map(|i| {
            let lookup = list + be16(bytes, list + 2 + 2 * i);
            let kind = be16(bytes, lookup);
            if kind == extension {
                let sub = lookup + be16(bytes, lookup + 6);
                100 + be16(bytes, sub + 2)
            } else {
                kind
            }
        })
        .collect()
}

fn gsub(c: &Compiled) -> Vec<usize> {
    c.gsub.as_deref().map(|b| lookup_types(b, 7)).unwrap_or_default()
}

fn gpos(c: &Compiled) -> Vec<usize> {
    c.gpos.as_deref().map(|b| lookup_types(b, 9)).unwrap_or_default()
}

fn feature<'a>(c: &'a Compiled, tag: &[u8; 4]) -> Option<&'a FeatureSummary> {
    c.features.iter().find(|f| f.tag == Tag::new(tag))
}

fn tags(c: &Compiled) -> Vec<String> {
    c.features.iter().map(|f| f.tag.to_string()).collect()
}

fn langs(c: &Compiled, tag: &[u8; 4]) -> Vec<String> {
    feature(c, tag).map(|f| f.language_systems.iter().map(|(s, l)| format!("{s}/{l}")).collect()).unwrap_or_default()
}

fn count(haystack: &[u8], needle: &[u8]) -> usize {
    haystack.windows(needle.len()).filter(|w| *w == needle).count()
}

// ------------------------------------------------------------------------------------------
// Lexical structure

#[test]
fn fea_comment() {
    let c = ok("# a comment; with a semicolon\nfeature liga { sub f i by f_i; # behind a rule\n} liga;");
    assert_eq!(gsub(&c), [4]);
}

#[test]
fn fea_comment_right_behind_a_name() {
    let c = ok("feature liga {# opens\n sub f i by f_i# joined\n;# ends\n} liga# label\n;# include(nosuch.fea)");
    assert_eq!(gsub(&c), [4]);
    // The flags of an in-line attachment rule leave a comment behind.
    let code = "markClass acute <anchor 0 500> @TOP; feature mark { lookupflag RightToLeft # note\n;
        pos x base a <anchor 250 450> mark @TOP'; } mark;";
    assert_eq!(gpos(&ok(code)), [4, 8]);
}

#[test]
fn a_byte_order_mark_is_skipped_and_a_nul_is_refused() {
    let f = with_files("\u{feff}include(a.fea);", &[("a.fea", "\u{feff}feature liga { sub f i by f_i; } liga;")]);
    assert_eq!(gsub(&run_files(&f).unwrap()), [4]);
    // fea-rs would take the NUL for the end of the code and drop the second feature.
    let code = "feature liga { sub f i by f_i; } liga;\0 feature ss01 { sub a by b; } ss01;";
    let d = fails(code);
    assert!(d.iter().any(|d| d.message.contains("NUL") && d.span.start == code.find('\0').unwrap()), "{d:#?}");
}

#[test]
fn fea_whitespace() {
    let c = ok("feature liga {\r\n\tsub   f\r\ni\rby f_i;\n} liga;");
    assert_eq!(gsub(&c), [4]);
}

#[test]
fn fea_keywords() {
    fails("feature liga { sub feature by a; } liga;");
    // `locationDef` is read before fea-rs runs (`lift.rs`); `@light:` stands for its location.
    ok("locationDef wght=200 @light;");
    fails("locationDef wght=200 light;");
}

#[test]
fn fea_statement_terminator() {
    fails("feature liga { sub a by b } liga;");
    assert_eq!(gsub(&ok("feature liga { sub a by b;; } liga;")), [1]);
}

#[test]
fn fea_number() {
    assert_eq!(gpos(&ok("feature kern { pos a -20; } kern;")), [1]);
}

#[test]
fn fea_number_radix() {
    assert!(ok("table name { nameid 300 3 01 0x0409 \"x\"; } name;").name.is_some());
    assert!(ok("table OS/2 { FamilyClass 0x0105; } OS/2;").os2.family_class == Some(0x0105));
    for (written, value) in [("010", 8), ("10", 10), ("0x0108", 264), ("0X1a", 26), ("0", 0)] {
        assert_eq!(ok(&format!("table OS/2 {{ FSType {written}; }} OS/2;")).os2.fs_type, Some(value), "{written}");
    }
    fails_with("table OS/2 { FSType 09; } OS/2;", "is not a decimal, octal");
    fails_with("table OS/2 { FSType 0x; } OS/2;", "is not a decimal, octal");
    fails_with("table OS/2 { FSType 0x10000; } OS/2;", "outside 0 to 65535");
}

#[test]
fn fea_float() {
    assert_eq!(ok("table head { FontRevision 1.500; } head;").head.font_revision, Some(1.5));
}

#[test]
fn fea_metric() {
    assert_eq!(gpos(&ok("feature kern { pos a 10; } kern;")), [1]);
}

#[test]
fn fea_glyph_name() {
    assert_eq!(gsub(&ok("feature smcp { sub a by a.sc; sub c_t by c; } smcp;")), [1]);
    fails("feature smcp { sub a by nosuchglyph; } smcp;");
}

#[test]
fn fea_glyph_name_development() {
    assert_eq!(gsub(&ok("feature ss01 { sub x-y by a; } ss01;")), [1]);
}

#[test]
fn fea_glyph_name_escape() {
    assert_eq!(gsub(&ok("feature ss01 { sub \\sub by \\by; sub \\a by b; } ss01;")), [1]);
}

#[test]
fn fea_glyph_name_vs_range() {
    // `x-y` is a glyph; `a-c` is a range of three.
    let c = ok("@one = [x-y]; @three = [a-c]; feature ss01 { sub @one by a; sub @three by [d e f]; } ss01;");
    assert_eq!(gsub(&c), [1]);
}

#[test]
fn fea_cid_without_a_cid_map() {
    // A CID names no glyph in a font that is not CID-keyed.
    fails("feature ss01 { sub \\1 by a; } ss01;");
}

#[test]
fn fea_tag() {
    let c = ok("languagesystem DFLT dflt; languagesystem latn TRK; feature ss01 { sub a by b; } ss01;");
    assert_eq!(langs(&c, b"ss01"), ["DFLT/dflt", "latn/TRK "]);
}

#[test]
fn fea_tag_quoted() {
    // fea-rs does not read quoted tags; the lift pass writes them bare.
    let c = ok("languagesystem \"DFLT\" \"dflt\"; feature \"ss01\" { sub a by b; } \"ss01\";");
    assert_eq!(langs(&c, b"ss01"), ["DFLT/dflt"]);
    assert!(warns(&c, "quoted tag"));
    let c = ok("languagesystem latn dflt; languagesystem latn \"TRK \"; feature ss01 { script \"latn\"; language \"TRK \"; sub a by b; } ss01;");
    assert!(warns(&c, "quoted tag"));
    // A string that is no tag is left to the compiler.
    fails("feature ss01 { sub a by b; } \"too long\";");
}

#[test]
fn fea_tag_defaults() {
    let c = ok("languagesystem DFLT dflt; languagesystem latn dflt; feature ss01 { sub a by b; } ss01;");
    assert_eq!(langs(&c, b"ss01"), ["DFLT/dflt", "latn/dflt"]);
}

#[test]
fn fea_lookup_label() {
    assert_eq!(gsub(&ok("lookup Some_label.1 { sub a by b; } Some_label.1; feature ss01 { lookup Some_label.1; } ss01;")), [1]);
    fails("lookup 1abc { sub a by b; } 1abc;");
}

// ------------------------------------------------------------------------------------------
// Glyph classes

#[test]
fn fea_glyph_class() {
    assert_eq!(gsub(&ok("feature smcp { sub [a b c] by [a.sc b.sc c.sc]; } smcp;")), [1]);
}

#[test]
fn fea_glyph_range_letter() {
    assert_eq!(gsub(&ok("feature case { sub [a-c] by [A-C]; } case;")), [1]);
}

#[test]
fn fea_glyph_range_numeric() {
    let order = GlyphOrder::new([".notdef", "a", "g01", "g02", "g03", "h01", "h02", "h03"].map(String::from).to_vec()).unwrap();
    let files = files("feature ss01 { sub [g01-g03] by [h01-h03]; } ss01;");
    let c = compile(&CompileRequest::new(&files, &order)).unwrap();
    assert_eq!(gsub(&c), [1]);
    // Both ends belong to the range, also with spaces around the hyphen and in another digit run
    // than the last: a class of three replaces it.
    for range in ["g01-g03", "g01 - g03", "g01 -g03"] {
        let files = self::files(&format!("feature ss01 {{ sub [{range}] by [h01 h02 h03]; }} ss01;"));
        compile(&CompileRequest::new(&files, &order)).unwrap_or_else(|d| panic!("{range}: {d:#?}"));
    }
    let order = GlyphOrder::new([".notdef", "a", "g1.5", "g2.5", "g3.5", "h1", "h2", "h3"].map(String::from).to_vec()).unwrap();
    let files = self::files("feature ss01 { sub [g1.5-g3.5] by [h1 h2 h3]; } ss01;");
    compile(&CompileRequest::new(&files, &order)).unwrap_or_else(|d| panic!("{d:#?}"));
}

#[test]
fn fea_glyph_range_cid_without_a_cid_map() {
    fails("feature ss01 { sub [\\1-\\3] by a; } ss01;");
}

#[test]
fn fea_glyph_range_missing_members() {
    // The specification leaves a missing member out; fea-rs refuses the range, so the range
    // is written as the members the font has.
    const GLYPHS: [&str; 12] = [".notdef", "a", "b", "c", "a.sc", "c.sc", "g01", "g03", "h01", "h03", "i01", "i02"];
    let order = GlyphOrder::new(GLYPHS.map(String::from).to_vec()).unwrap();
    let files = files("feature smcp { sub [a c] by [a.sc-c.sc]; } smcp; feature ss01 { sub [g01-g03] by [h01-h03]; } ss01;");
    let c = compile(&CompileRequest::new(&files, &order)).unwrap_or_else(|d| panic!("{d:#?}"));
    assert_eq!(gsub(&c), [1, 1]);
    assert!(warns(&c, "leaves out glyphs the font does not have (1)"));
    // The members that are left must still pair up.
    let files = self::files("feature ss01 { sub [i01-i02] by [g01 g03 h01]; } ss01;");
    let d = compile(&CompileRequest::new(&files, &order)).unwrap_err();
    assert!(d.iter().any(|d| d.message.contains("needs the same number of glyphs")), "{d:#?}");
    // A range with every member present is left alone, as is a name that holds a hyphen.
    assert!(!warns(&ok("feature case { sub [a-c] by [A-C]; sub x-y by a; } case;"), "leaves out"));
    let files = self::files("feature smcp { sub [a c] by [a.sc - c.sc]; } smcp;");
    let c = compile(&CompileRequest::new(&files, &order)).unwrap_or_else(|d| panic!("{d:#?}"));
    assert!(warns(&c, "the range a.sc - c.sc leaves out glyphs the font does not have (1)"));
}

#[test]
fn fea_named_glyph_class() {
    let c = ok("@lower = [a b c]; @lower = [a b]; feature smcp { sub @lower by [a.sc b.sc]; } smcp;");
    assert_eq!(gsub(&c), [1]);
}

#[test]
fn fea_named_glyph_class_nesting() {
    assert_eq!(gsub(&ok("@ab = [a b]; @abc = [@ab c]; feature smcp { sub @abc by [a.sc b.sc c.sc]; } smcp;")), [1]);
}

#[test]
fn fea_named_glyph_class_alias() {
    assert_eq!(gsub(&ok("@ab = [a b]; @same = @ab; feature smcp { sub @same by [a.sc b.sc]; } smcp;")), [1]);
}

#[test]
fn fea_class_sharing() {
    // Two lookups with the same coverage: the packer stores it once (format 1, glyphs a b c).
    let c = ok("feature ss01 { lookup A { sub [a b c] by d; } A; lookup B { sub [a b c] by e; } B; } ss01;");
    let coverage = [0, 1, 0, 3, 0, 2, 0, 3, 0, 4];
    assert_eq!(count(c.gsub.as_deref().unwrap(), &coverage), 1);
}

// ------------------------------------------------------------------------------------------
// Value records, devices, anchors

#[test]
fn fea_value_record_single() {
    assert_eq!(gpos(&ok("feature kern { pos a 30; } kern;")), [1]);
}

#[test]
fn fea_value_record_vertical_single() {
    let horizontal = ok("feature kern { pos a 30; } kern;").gpos.unwrap();
    let vertical = ok("feature vkrn { pos a 30; } vkrn;").gpos.unwrap();
    // The value format differs: x advance (4) against y advance (8).
    assert_ne!(horizontal, vertical);
}

#[test]
fn fea_value_record_four() {
    assert_eq!(gpos(&ok("feature kern { pos a <10 20 30 40>; } kern;")), [1]);
}

#[test]
fn fea_value_record_device() {
    assert_eq!(gpos(&ok("feature kern { pos a <0 0 30 0 <device 0 0> <device 0 0> <device 11 -1, 12 -1> <device 0 0>>; } kern;")), [1]);
}

#[test]
fn fea_value_record_null() {
    assert_eq!(gpos(&ok("feature kern { pos a b <NULL>; pos a c 10; } kern;")), [2]);
}

#[test]
fn fea_value_record_named() {
    assert_eq!(gpos(&ok("valueRecordDef <10 0 20 0> WIDE; feature kern { pos a <WIDE>; } kern;")), [1]);
}

#[test]
fn fea_value_record_def() {
    assert_eq!(gpos(&ok("feature kern { valueRecordDef 15 TIGHT; pos a <TIGHT>; } kern;")), [1]);
}

#[test]
fn fea_device() {
    assert_eq!(gpos(&ok("feature kern { pos a <0 0 20 0 <device NULL> <device NULL> <device 11 1, 12 2> <device NULL>>; } kern;")), [1]);
}

#[test]
fn fea_device_null() {
    assert_eq!(gpos(&ok("feature kern { pos a <0 0 20 0 <device NULL> <device NULL> <device NULL> <device NULL>>; } kern;")), [1]);
}

#[test]
fn fea_contour_point() {
    assert_eq!(gpos(&ok("markClass acute <anchor 0 0> @TOP; feature mark { pos base a <anchor 250 450 contourpoint 5> mark @TOP; } mark;")), [4]);
}

#[test]
fn fea_anchor_coordinates() {
    assert_eq!(gpos(&ok("markClass acute <anchor 0 500> @TOP; feature mark { pos base a <anchor 250 450> mark @TOP; } mark;")), [4]);
}

#[test]
fn fea_anchor_contour_point() {
    assert_eq!(gpos(&ok("markClass acute <anchor 0 500 contourpoint 2> @TOP; feature mark { pos base a <anchor 250 450> mark @TOP; } mark;")), [4]);
}

#[test]
fn fea_anchor_device() {
    let code = "markClass acute <anchor 0 500> @TOP; feature mark { pos base a <anchor 250 450 <device 11 1> <device NULL>> mark @TOP; } mark;";
    assert_eq!(gpos(&ok(code)), [4]);
}

#[test]
fn fea_anchor_null() {
    let code = "markClass acute <anchor 0 500> @TOP; markClass dotbelow <anchor 0 0> @BOT; \
        feature mark { pos ligature f_i <anchor 100 500> mark @TOP <anchor NULL> ligComponent <anchor 400 500> mark @TOP; } mark;";
    assert_eq!(gpos(&ok(code)), [5]);
}

#[test]
fn fea_anchor_named() {
    let code = "anchorDef 250 450 TOP_A; markClass acute <anchor 0 500> @TOP; feature mark { pos base a <anchor TOP_A> mark @TOP; } mark;";
    assert_eq!(gpos(&ok(code)), [4]);
}

#[test]
fn fea_anchor_def() {
    let code = "anchorDef 0 500 ACC; anchorDef 0 500 contourpoint 3 ACC2; markClass acute <anchor ACC> @TOP; markClass grave <anchor ACC2> @TOP; \
        feature mark { pos base a <anchor 250 450> mark @TOP; } mark;";
    assert_eq!(gpos(&ok(code)), [4]);
}

// ------------------------------------------------------------------------------------------
// Including files

fn with_files(root: &str, others: &[(&str, &str)]) -> VirtualFiles {
    let mut f = files(root);
    for (path, text) in others {
        f.insert(path, text).unwrap();
    }
    f
}

#[test]
fn fea_include() {
    let f = with_files(
        "include(liga.fea)\ninclude(classes/lower.fea);",
        &[("liga.fea", "feature liga { sub f i by f_i; } liga;"), ("classes/lower.fea", "@lower = [a b];")],
    );
    assert_eq!(gsub(&run_files(&f).unwrap()), [4]);
}

#[test]
fn fea_include_contexts() {
    let f = with_files("feature liga { include(rule.fea); } liga;", &[("rule.fea", "sub f i by f_i;")]);
    assert_eq!(gsub(&run_files(&f).unwrap()), [4]);
    // Blocks fea-rs cannot include into, one inside another, a semicolon after the statement and
    // a comment on the included file's last line.
    let f = with_files(
        "lookup L { include(rule.fea) } L; feature ss01 { lookup L; lookup M { include(sub/more.fea); } M; } ss01;",
        &[("rule.fea", "sub a by b; # last"), ("sub/more.fea", "include(inner.fea);"), ("sub/inner.fea", "sub c d by e;")],
    );
    assert_eq!(gsub(&run_files(&f).unwrap()), [1, 4]);
    let f = with_files("table OS/2 { include(os2.fea); } OS/2;", &[("os2.fea", "fsType 010;")]);
    assert_eq!(run_files(&f).unwrap().os2.fs_type, Some(8));
    let f = with_files("feature ss01 { featureNames { include(n.fea); }; sub a by b; } ss01;", &[("n.fea", "name \"Alt\";")]);
    assert!(run_files(&f).unwrap().name.is_some());
    // The byte order mark of a file put in place does not come along.
    let f = with_files(
        "lookup L { include(rule.fea); } L; feature ss01 { lookup L; } ss01;",
        &[("rule.fea", "\u{feff}include(in.fea);"), ("in.fea", "\u{feff}sub a by b;")],
    );
    assert_eq!(gsub(&run_files(&f).unwrap()), [1]);
    // A missing file is named at its statement.
    for code in ["lookup L { include(gone.fea); } L;", "feature liga { include(gone.fea); } liga;"] {
        let d = run_files(&files(code)).unwrap_err();
        assert!(d.iter().any(|d| d.message.contains("`gone.fea` was not found") && d.file == "features.fea"), "{code}: {d:#?}");
    }
}

#[test]
fn an_error_in_code_included_into_a_block_names_the_file_and_the_place() {
    let table = "TypoAscender 800;\nTypoDescender nine;\n";
    let f = with_files("table OS/2 { include(os2.fea); } OS/2;", &[("os2.fea", table)]);
    let d = run_files(&f).unwrap_err();
    let error = d.iter().find(|d| d.is_error()).unwrap();
    assert_eq!(error.file, "os2.fea", "{d:#?}");
    assert!(error.span.start >= table.find("TypoDescender").unwrap() && error.span.end <= table.len(), "{d:#?}");
    let rule = "sub a by b;\nsub nosuch by c;\n";
    let at = rule.find("nosuch").unwrap();
    for code in ["lookup L { include(rule.fea); } L;", "feature liga { include(rule.fea); } liga;"] {
        let d = run_files(&with_files(code, &[("rule.fea", rule)])).unwrap_err();
        assert!(d.iter().any(|d| d.file == "rule.fea" && d.span == (at..at + 6)), "{code}: {d:#?}");
    }
}

fn run_with(order: &GlyphOrder, code: &str) -> Result<Compiled, Vec<Diagnostic>> {
    compile(&CompileRequest::new(&files(code), order))
}

#[test]
fn fea_a_variant_block_may_leave_any_of_its_texts_out() {
    for text in ["FeatUILabelNameID", "SampleTextNameID"] {
        let c = ok(&format!("feature cv01 {{ cvParameters {{ {text} {{ name \"Open a\"; }}; }}; sub a by a.alt; }} cv01;"));
        assert!(!warns(&c, "missing '"), "{text}: {:#?}", c.warnings);
    }
}

#[test]
fn fea_cid_and_ranges_name_the_glyphs_of_a_cid_keyed_font() {
    let cids = order().with_cids([("a", 1), ("b", 2), ("c", 3), ("d", 5), ("e", 101)]);
    let same = |by_cid: &str, by_name: &str| {
        let compiled = run_with(&cids, by_cid).unwrap_or_else(|d| panic!("{by_cid}: {d:#?}"));
        assert_eq!(compiled.gsub, ok(by_name).gsub, "{by_cid}");
        compiled
    };
    same("feature ss01 { sub \\1 by \\101; } ss01;", "feature ss01 { sub a by e; } ss01;");
    same("feature ss01 { sub [\\1-\\3] by \\101; } ss01;", "feature ss01 { sub [a b c] by e; } ss01;");
    let gap = same("@x = [\\2 - \\5]; feature ss01 { sub @x by \\1; } ss01;", "feature ss01 { sub [b c d] by a; } ss01;");
    assert!(warns(&gap, "leaves out CIDs the font does not have (1)"), "{:#?}", gap.warnings);
    // A value after a CID is no range.
    for code in ["pos \\1 \\2 -20;", "pos \\1 \\2-20;", "pos \\1 -20;", "enum pos [\\1-\\2] \\3 -20;"] {
        let named = code.replace("\\1", "a").replace("\\2", "b").replace("\\3", "c").replace("b-20", "b -20").replace("[a-b]", "[a b]");
        let compiled = run_with(&cids, &format!("feature kern {{ {code} }} kern;")).unwrap_or_else(|d| panic!("{code}: {d:#?}"));
        assert_eq!(compiled.gpos, ok(&format!("feature kern {{ {named} }} kern;")).gpos, "{code}");
    }
    let d = run_with(&cids, "feature ss01 { sub \\9 by a; } ss01;").unwrap_err();
    assert!(d.iter().any(|d| d.message.contains("CID not in font")), "{d:#?}");
}

#[test]
fn fea_glyph_name_production_names_stand_for_their_glyphs() {
    // `c` is a glyph's own name and another's production name: the glyph called `c` has it.
    let produced = order().with_production_names([("a", "uni0061"), ("b", "c")]);
    let code = "lookup uni0061 { sub uni0061 by c; } uni0061; feature ss01 { lookup uni0061; } ss01;";
    let named = "lookup uni0061 { sub a by c; } uni0061; feature ss01 { lookup uni0061; } ss01;";
    assert_eq!(run_with(&produced, code).unwrap().gsub, ok(named).gsub);
    let escaped = "feature ss01 { sub \\uni0061 by c; } ss01;";
    assert_eq!(run_with(&produced, escaped).unwrap().gsub, ok("feature ss01 { sub a by c; } ss01;").gsub);
    // Places after a replaced name are still places in the file.
    let code = "feature ss01 { sub uni0061 by nosuch; } ss01;";
    let d = run_with(&produced, code).unwrap_err();
    let at = code.find("nosuch").unwrap();
    assert!(d.iter().any(|d| d.span == (at..at + 6)), "{d:#?}");
    assert!(run(code).is_err_and(|d| d.iter().any(|d| d.span.start == code.find("uni0061").unwrap())));
}

#[test]
fn fea_include_resolution() {
    // Root folder first, then the including file's folder.
    let f = with_files(
        "include(sub/a.fea);",
        &[("sub/a.fea", "include(b.fea);"), ("sub/b.fea", "feature liga { sub f i by f_i; } liga;"), ("b.fea", "feature ss01 { sub a by b; } ss01;")],
    );
    assert_eq!(tags(&run_files(&f).unwrap()), ["ss01"]);
    let f = with_files("include(sub/a.fea);", &[("sub/a.fea", "include(b.fea);"), ("sub/b.fea", "feature liga { sub f i by f_i; } liga;")]);
    assert_eq!(tags(&run_files(&f).unwrap()), ["liga"]);
    // A path that leaves the file set is refused, not read.
    let d = run_files(&files("include(../../etc/passwd);")).unwrap_err();
    assert!(d.iter().any(Diagnostic::is_error));
}

#[test]
fn fea_include_depth() {
    let mut f = files("include(f1.fea);");
    for i in 1..60 {
        f.insert(&format!("f{i}.fea"), &format!("include(f{}.fea);", i + 1)).unwrap();
    }
    f.insert("f60.fea", "@x = [a];").unwrap();
    let d = run_files(&f).unwrap_err();
    assert!(d.iter().any(|d| d.message.contains("nested at most 50")), "{d:#?}");
    // A chain that goes too deep only by a second way to a file already followed: `b1` includes
    // the 40 files under `f20` at the bottom of 20 others.
    let mut f = files("include(f20.fea); include(b1.fea);");
    for i in 20..60 {
        f.insert(&format!("f{i}.fea"), &format!("include(f{}.fea);", i + 1)).unwrap();
    }
    f.insert("f60.fea", "@x = [a];").unwrap();
    for i in 1..20 {
        let next = if i == 19 { "f20.fea".to_string() } else { format!("b{}.fea", i + 1) };
        f.insert(&format!("b{i}.fea"), &format!("include({next});")).unwrap();
    }
    let d = run_files(&f).unwrap_err();
    assert!(d.iter().any(|d| d.message.contains("nested at most 50")), "{d:#?}");
    // The same file twice is allowed.
    let f = with_files("include(c.fea); include(c.fea); feature ss01 { sub @x by b; } ss01;", &[("c.fea", "@x = [a];")]);
    assert!(run_files(&f).is_ok());
}

// ------------------------------------------------------------------------------------------
// Features, lookups, language systems

#[test]
fn fea_feature_block() {
    assert_eq!(tags(&ok("feature liga { sub f i by f_i; } liga;")), ["liga"]);
    fails("feature liga { sub f i by f_i; } calt;");
}

#[test]
fn fea_rule_auto_type() {
    let c = ok("feature ss01 { sub a by b; } ss01; feature ss02 { sub f_i by f i; } ss02; feature ss03 { sub a from [a.alt a.alt2]; } ss03; \
        feature liga { sub f i by f_i; } liga; feature calt { sub a' b by c; } calt;");
    assert_eq!(gsub(&c), [1, 2, 3, 4, 6, 1]);
}

#[test]
fn fea_lookup_implicit() {
    let c = ok("feature ss01 { sub a by b; sub c by d; sub e from [a.alt a.alt2]; sub e by f; } ss01;");
    assert_eq!(gsub(&c), [1, 3, 1]);
    // fea-rs promotes single substitutions that share a run with a ligature.
    assert_eq!(gsub(&ok("feature ss01 { sub a by b; sub f i by f_i; } ss01;")), [4]);
}

#[test]
fn fea_lookup_per_rule_type() {
    // A project compile keeps each run of one substitution type in its own lookup, as the
    // reference's feature compiler does; an included file is written in place, and a comment
    // at its end does not take in the code after the include statement.
    let files = with_files(
        "feature liga { sub a by b; sub f i by f_i; include(more.fea); script latn; sub c by d; sub e by NULL; } liga;",
        &[("more.fea", "sub c by d; sub e f by c; # the end")],
    );
    let order = order();
    let compiled = |split| {
        let request = CompileRequest { lookup_per_rule_type: split, ..CompileRequest::new(&files, &order) };
        compile(&request).unwrap_or_else(|d| panic!("{d:#?}"))
    };
    assert_eq!(gsub(&compiled(false)), [4, 1, 2]);
    assert_eq!(gsub(&compiled(true)), [1, 4, 1, 4, 1, 2]);
    assert_eq!(validate(&CompileRequest { lookup_per_rule_type: true, ..CompileRequest::new(&files, &order) }), []);
}

/// `code` with `files` compiled as a project compile.
fn per_rule_type(code: &str, others: &[(&str, &str)]) -> Result<Compiled, Vec<Diagnostic>> {
    let files = with_files(code, others);
    let order = order();
    compile(&CompileRequest { lookup_per_rule_type: true, ..CompileRequest::new(&files, &order) })
}

#[test]
fn fea_lookup_per_rule_type_keeps_a_marker_at_the_end_of_an_include() {
    // The insertion marker ends the included file without a line break; the rule after the
    // include statement is still compiled.
    let c = per_rule_type("feature liga { sub a by b; include(more.fea); sub f i by f_i; } liga;", &[("more.fea", "sub c by d; # Automatic Code")])
        .unwrap_or_else(|d| panic!("{d:#?}"));
    assert_eq!(gsub(&c), [1, 4]);
}

#[test]
fn fea_lookup_per_rule_type_keeps_the_lookup_flags_across_a_break() {
    let c = per_rule_type("feature liga { lookupflag IgnoreMarks; sub a by b; sub f i by f_i; } liga;", &[]).unwrap_or_else(|d| panic!("{d:#?}"));
    assert_eq!(gsub(&c), [1, 4]);
    let bytes = c.gsub.as_deref().unwrap();
    let list = be16(bytes, 8);
    let flags: Vec<usize> = (0..be16(bytes, list)).map(|i| be16(bytes, list + be16(bytes, list + 2 + 2 * i) + 2)).collect();
    assert_eq!(flags, [8, 8]);
}

#[test]
fn fea_lookup_per_rule_type_counts_a_repeated_script_as_a_break() {
    // A second `script latn` ends the lookup though it changes nothing: no other break is needed.
    let c = per_rule_type(
        "languagesystem DFLT dflt; languagesystem latn dflt; feature liga { script latn; sub a by b; script latn; sub f i by f_i; } liga;",
        &[],
    )
    .unwrap_or_else(|d| panic!("{d:#?}"));
    assert_eq!(gsub(&c), [1, 4]);
}

#[test]
fn fea_lookup_per_rule_type_reports_a_message_in_an_included_file_where_it_is() {
    // The shadowed ligature is found while compiling the written-out code; the message names
    // the file two includes down and the rule's place in it, as an ordinary compile does.
    // fea-rs parses an included file in the context of the include statement in its own file,
    // so the feature block that holds `include(deeper.fea)` is in more.fea.
    let deeper = "sub f i by f_l;\n";
    let files = with_files(
        "include(more.fea);\n",
        &[("more.fea", "feature liga {\n  sub a by b;\n  sub f i by f_i;\n  include(deeper.fea);\n} liga;\n"), ("deeper.fea", deeper)],
    );
    let order = order();
    let shadowed = |split| {
        let request = CompileRequest { lookup_per_rule_type: split, ..CompileRequest::new(&files, &order) };
        let errors = compile(&request).err().unwrap();
        let d = errors.into_iter().find(|d| d.message.contains("shadows")).unwrap();
        (d.file, d.span)
    };
    let (file, span) = shadowed(true);
    assert_eq!(file, "deeper.fea");
    assert!(deeper.get(span.clone()).unwrap().trim_start().starts_with("sub f i by f_l"), "{span:?}");
    assert_eq!((file, span), shadowed(false));
}

#[test]
fn fea_lookup_per_rule_type_warns_when_it_cannot_keep_types_apart() {
    // Every name tried for the break lookups is taken: the rules share a lookup, with a warning.
    let c = per_rule_type("@fcTypeBreak_____________________ = [a]; feature liga { sub a by b; sub f i by f_i; } liga;", &[])
        .unwrap_or_else(|d| panic!("{d:#?}"));
    assert_eq!(gsub(&c), [4]);
    assert!(c.warnings.iter().any(|d| d.message.contains("may share a lookup")), "{:?}", c.warnings);
}

#[test]
fn fea_languagesystem() {
    let c = ok("languagesystem DFLT dflt; languagesystem latn dflt; languagesystem latn DEU; feature ss01 { sub a by b; } ss01;");
    assert_eq!(langs(&c, b"ss01"), ["DFLT/dflt", "latn/dflt", "latn/DEU "]);
}

#[test]
fn fea_languagesystem_default() {
    assert_eq!(langs(&ok("feature ss01 { sub a by b; } ss01;"), b"ss01"), ["DFLT/dflt"]);
}

#[test]
fn fea_languagesystem_order() {
    // fea-rs accepts a languagesystem statement after the first feature.
    assert!(run("feature ss01 { sub a by b; } ss01; languagesystem latn dflt;").is_ok());
}

#[test]
fn fea_script() {
    let c = ok("languagesystem DFLT dflt; languagesystem latn dflt; languagesystem cyrl dflt; feature locl { script latn; sub a by b; } locl;");
    assert_eq!(langs(&c, b"locl"), ["latn/dflt"]);
    fails("lookup L { script latn; sub a by b; } L;");
}

#[test]
fn fea_language() {
    let c = ok("languagesystem latn dflt; languagesystem latn DEU; feature locl { script latn; language DEU; sub a by b; } locl;");
    assert_eq!(langs(&c, b"locl"), ["latn/DEU "]);
}

#[test]
fn fea_language_default_inheritance() {
    let c = ok("languagesystem latn dflt; languagesystem latn DEU; languagesystem latn TRK; \
        feature locl { sub a by b; script latn; language DEU; sub c by d; } locl;");
    // DEU gets the default rules and its own; TRK is not named, so keeps the top-level ones.
    let f = feature(&c, b"locl").unwrap();
    assert!(f.language_systems.contains(&(Tag::new(b"latn"), Tag::new(b"DEU "))));
}

#[test]
fn fea_language_exclude_dflt() {
    let c = ok(
        "languagesystem latn dflt; languagesystem latn DEU; feature locl { sub a by b; script latn; language DEU exclude_dflt; sub c by d; } locl;",
    );
    assert!(feature(&c, b"locl").is_some());
}

#[test]
fn fea_language_include_dflt() {
    let c = ok(
        "languagesystem latn dflt; languagesystem latn DEU; feature locl { sub a by b; script latn; language DEU include_dflt; sub c by d; } locl;",
    );
    assert!(feature(&c, b"locl").is_some());
}

#[test]
fn fea_language_deprecated_keywords() {
    let c = ok(
        "languagesystem latn dflt; languagesystem latn DEU; feature locl { sub a by b; script latn; language DEU excludeDFLT; sub c by d; } locl;",
    );
    assert!(feature(&c, b"locl").is_some());
}

#[test]
fn fea_language_required() {
    let c = ok("languagesystem latn dflt; languagesystem latn DEU; feature ss01 { script latn; language DEU required; sub a by b; } ss01;");
    assert!(feature(&c, b"ss01").is_some());
}

#[test]
fn fea_parameters() {
    let c = ok("feature size { parameters 10.0 0; } size;");
    assert_eq!(tags(&c), ["size"]);
}

#[test]
fn fea_lookupflag_named() {
    let c = ok("feature liga { lookupflag RightToLeft IgnoreMarks; sub f i by f_i; } liga;");
    let gsub = c.gsub.unwrap();
    let list = be16(&gsub, 8);
    let lookup = list + be16(&gsub, list + 2);
    assert_eq!(be16(&gsub, lookup + 2), 0x0009);
}

#[test]
fn fea_lookupflag_mark_attachment_type() {
    let c = ok("@top = [acute grave]; feature liga { lookupflag MarkAttachmentType @top; sub f i by f_i; } liga;");
    assert!(c.gdef.is_some());
    // The same class again is fine, in any order; one that shares a glyph with another is not.
    let two = |second: &str| {
        format!(
            "@top = [acute grave]; feature liga {{ lookupflag MarkAttachmentType @top; sub f i by f_i; \
             lookupflag MarkAttachmentType {second}; sub f l by f_l; }} liga;"
        )
    };
    ok(&two("[grave acute]"));
    ok(&two("[dotbelow]"));
    fails_with(&two("[acute dotbelow]"), "`acute` is in another MarkAttachmentType class");
}

#[test]
fn fea_lookupflag_use_mark_filtering_set() {
    let c = ok("@top = [acute grave]; feature liga { lookupflag UseMarkFilteringSet @top; sub f i by f_i; } liga;");
    assert!(c.gdef.is_some());
}

#[test]
fn fea_lookupflag_numeric() {
    assert_eq!(gsub(&ok("feature liga { lookupflag 8; sub f i by f_i; } liga;")), [4]);
}

#[test]
fn fea_lookupflag_scope() {
    let c = ok("feature liga { lookupflag IgnoreMarks; sub f i by f_i; lookupflag 0; sub f l by f_l; } liga; feature ss01 { sub a by b; } ss01;");
    assert_eq!(gsub(&c).len(), 3);
}

#[test]
fn fea_lookup_block() {
    assert_eq!(gsub(&ok("feature liga { lookup LIG { sub f i by f_i; } LIG; } liga;")), [4]);
    fails("feature liga { lookup L { sub f i by f_i; pos a 10; } L; } liga;");
}

#[test]
fn fea_lookup_block_standalone() {
    let c = ok("lookup UNUSED { sub a by b; } UNUSED; feature ss01 { sub c by d; } ss01;");
    assert_eq!(gsub(&c).len(), 2);
}

#[test]
fn fea_lookup_block_use_extension() {
    assert_eq!(gsub(&ok("feature liga { lookup L useExtension { sub f i by f_i; } L; } liga;")), [104]);
}

#[test]
fn fea_lookup_reference() {
    assert_eq!(gsub(&ok("lookup L { sub a by b; } L; feature ss01 { lookup L; } ss01; feature ss02 { lookup L; } ss02;")), [1]);
}

#[test]
fn fea_mark_class() {
    let c = ok("markClass [acute grave] <anchor 0 500> @TOP; feature mark { pos base [a e] <anchor 250 450> mark @TOP; } mark;");
    assert_eq!(gpos(&c), [4]);
}

#[test]
fn fea_mark_class_rules() {
    // A mark class must be defined before a rule uses it.
    fails_with(
        "feature mark { pos base a <anchor 250 450> mark @TOP; } mark; markClass acute <anchor 0 500> @TOP;",
        "before the first rule that uses it",
    );
    fails_with("feature mark { pos base a <anchor 250 450> mark @TOP; } mark;", "undefined mark class");
    // A rule takes the marks its class has there, so more of them behind it are refused; another
    // class may follow.
    let rule = "markClass acute <anchor 0 500> @TOP; lookup one { pos base a <anchor 250 450> mark @TOP; } one;";
    fails_with(&format!("{rule} markClass grave <anchor 0 500> @TOP;"), "before the first rule that uses it");
    ok(&format!("{rule} markClass grave <anchor 0 500> @LOW; lookup two {{ pos base b <anchor 1 2> mark @LOW; }} two;"));
    // Mark classes used in one lookup must not share glyphs.
    fails(
        "markClass acute <anchor 0 500> @TOP; markClass acute <anchor 0 0> @BOT; \
        feature mark { pos base a <anchor 250 450> mark @TOP <anchor 250 0> mark @BOT; } mark;",
    );
}

#[test]
fn fea_mark_class_gdef_inference() {
    let c = ok(
        "markClass acute <anchor 0 500> @TOP; feature mark { pos base a <anchor 250 450> mark @TOP; } mark; feature liga { sub f i by f_i; } liga;",
    );
    assert!(c.gdef.is_some());
    assert!(!c.gdef_from_code);
}

#[test]
fn fea_subtable() {
    assert_eq!(gsub(&ok("feature ss01 { sub a by b; subtable; sub c by d; } ss01;")), [1]);
}

// ------------------------------------------------------------------------------------------
// GSUB

#[test]
fn fea_gsub1_glyph_by_glyph() {
    assert_eq!(gsub(&ok("feature smcp { sub a by a.sc; } smcp;")), [1]);
}

#[test]
fn fea_gsub1_class_by_glyph() {
    assert_eq!(gsub(&ok("feature ss01 { sub [a b c] by d; } ss01;")), [1]);
}

#[test]
fn fea_gsub1_class_by_class() {
    assert_eq!(gsub(&ok("feature smcp { sub [a b c] by [a.sc b.sc c.sc]; } smcp;")), [1]);
    fails("feature smcp { sub [a b c] by [a.sc b.sc]; } smcp;");
}

#[test]
fn fea_gsub1_null() {
    assert_eq!(gsub(&ok("feature ss01 { sub a by NULL; } ss01;")), [2]);
}

#[test]
fn fea_gsub2_multiple() {
    assert_eq!(gsub(&ok("feature ccmp { sub f_f_i by f f i; } ccmp;")), [2]);
}

#[test]
fn fea_gsub3_alternate() {
    assert_eq!(gsub(&ok("feature salt { sub a from [a.alt a.alt2]; } salt;")), [3]);
}

#[test]
fn fea_gsub4_ligature() {
    assert_eq!(gsub(&ok("feature liga { sub f f i by f_f_i; } liga;")), [4]);
}

#[test]
fn fea_gsub4_class_enumeration() {
    assert_eq!(gsub(&ok("feature liga { sub [f F] [i I] by f_i; } liga;")), [4]);
}

#[test]
fn fea_gsub4_sorting() {
    // The shorter ligature first in the source; the longer one must still match.
    assert_eq!(gsub(&ok("feature liga { sub f f by f_f; sub f f i by f_f_i; } liga;")), [4]);
}

#[test]
fn fea_gsub5_contextual() {
    assert_eq!(gsub(&ok("lookup L { sub a by b; } L; feature calt { sub [c d] a' lookup L e; } calt;")), [1, 6]);
}

#[test]
fn fea_gsub6_marking() {
    assert_eq!(gsub(&ok("feature calt { sub c a' b' by f_i; } calt;")), [6, 4]);
}

#[test]
fn fea_gsub6_lookup_references() {
    let c = ok("lookup A { sub a by b; } A; lookup B { sub c by d; } B; feature calt { sub x a' lookup A c' lookup B; } calt;");
    assert_eq!(gsub(&c), [1, 1, 6]);
    fails("lookup P { pos a 10; } P; feature calt { sub x a' lookup P; } calt;");
}

#[test]
fn fea_gsub6_inline_single() {
    assert_eq!(gsub(&ok("feature calt { sub x a' by b; } calt;")), [6, 1]);
}

#[test]
fn fea_gsub6_inline_ligature() {
    assert_eq!(gsub(&ok("feature calt { sub x f' i' by f_i; } calt;")), [6, 4]);
}

#[test]
fn fea_gsub6_ignore() {
    assert_eq!(gsub(&ok("feature calt { ignore sub x a'; sub a' b by c; } calt;")), [6, 1]);
    // fea-rs accepts an ignore rule without a marked glyph.
    assert!(run("feature calt { ignore sub x a; sub a' b by c; } calt;").is_ok());
}

#[test]
fn fea_gsub6_ignore_list() {
    assert_eq!(gsub(&ok("feature calt { ignore sub x a', y a'; sub a' b by c; } calt;")), [6, 1]);
    // A pattern without a mark beside one with a mark: its first glyph is the input.
    let c = ok("feature calt { ignore sub [a b] c, x a'; sub a' b by c; } calt;");
    assert!(warns(&c, "no marked glyph"));
    assert_eq!(c.gsub, ok("feature calt { ignore sub [a b]' c, x a'; sub a' b by c; } calt;").gsub);
    assert_eq!(gpos(&ok("feature kern { ignore pos a, b'; pos a' 20 b; } kern;")), [8, 1]);
}

#[test]
fn fea_gsub7_extension() {
    assert_eq!(gsub(&ok("lookup L useExtension { sub a by b; } L; feature ss01 { lookup L; } ss01;")), [101]);
}

#[test]
fn fea_gsub8_reverse() {
    assert_eq!(gsub(&ok("feature rclt { rsub [a b] c' d by c.alt; } rclt;")), [8]);
}

#[test]
fn fea_gsub8_null() {
    // The specification lets `by NULL` delete the glyph; the lookup type cannot hold that, and
    // feaLib refuses it too. AFDKO writes a lookup that matches nothing.
    fails_with("feature rclt { rsub a c' by NULL; } rclt;", "cannot delete a glyph");
    fails_with("feature rclt { rsub [a b]' c; } rclt;", "cannot delete a glyph");
    let d = fails("# one line before\nfeature rclt { rsub a c' by NULL; } rclt;");
    assert_eq!((d[0].file.as_str(), d[0].span.start), ("features.fea", 18 + "feature rclt { ".len()));
}

// ------------------------------------------------------------------------------------------
// GPOS

#[test]
fn fea_gpos1_single() {
    assert_eq!(gpos(&ok("feature kern { pos [a b] <0 0 20 0>; } kern;")), [1]);
}

#[test]
fn fea_gpos2_format_a() {
    assert_eq!(gpos(&ok("feature kern { pos a b -20; pos c <0 0 -30 0> d <0 0 10 0>; } kern;")), [2]);
}

#[test]
fn fea_gpos2_format_b() {
    assert_eq!(gpos(&ok("@L = [a b]; @R = [c d]; feature kern { pos @L @R -40; } kern;")), [2]);
}

#[test]
fn fea_gpos2_class_vs_specific() {
    assert_eq!(gpos(&ok("@L = [a b]; @R = [c d]; feature kern { pos a c -10; pos @L @R -40; } kern;")), [2]);
}

#[test]
fn fea_gpos2_enum() {
    assert_eq!(gpos(&ok("@R = [c d]; feature kern { enum pos a @R -10; } kern;")), [2]);
}

#[test]
fn fea_gpos2_conflicts() {
    let c = ok("@A = [a b]; feature kern { pos a c 100; enum pos @A c -50; } kern;");
    assert_eq!(gpos(&c), [2]);
}

#[test]
fn fea_gpos2_subtable_breaks() {
    let c = ok("@L1 = [a b]; @L2 = [b c]; @R = [d]; feature kern { pos @L1 @R -10; subtable; pos @L2 @R -20; } kern;");
    assert_eq!(gpos(&c), [2]);
    // Overlapping first classes without a break: fea-rs splits the subtable itself.
    assert_eq!(gpos(&ok("@L1 = [a b]; @L2 = [b c]; @R = [d]; feature kern { pos @L1 @R -10; pos @L2 @R -20; } kern;")), [2]);
}

#[test]
fn fea_gpos3_cursive() {
    assert_eq!(gpos(&ok("feature curs { pos cursive a <anchor NULL> <anchor 500 20>; pos cursive b <anchor 0 20> <anchor NULL>; } curs;")), [3]);
}

#[test]
fn fea_gpos4_mark_to_base() {
    assert_eq!(gpos(&ok("markClass acute <anchor 0 500> @TOP; feature mark { pos base [a b] <anchor 250 450> mark @TOP; } mark;")), [4]);
}

#[test]
fn fea_gpos5_mark_to_ligature() {
    let code = "markClass acute <anchor 0 500> @TOP; feature mark { pos ligature f_i <anchor 100 500> mark @TOP ligComponent <anchor 400 500> mark @TOP; } mark;";
    assert_eq!(gpos(&ok(code)), [5]);
}

#[test]
fn fea_gpos5_null_component() {
    let code = "markClass acute <anchor 0 500> @TOP; feature mark { pos ligature f_i <anchor NULL> ligComponent <anchor 400 500> mark @TOP; } mark;";
    assert_eq!(gpos(&ok(code)), [5]);
}

#[test]
fn fea_gpos6_mark_to_mark() {
    assert_eq!(gpos(&ok("markClass acute <anchor 0 500> @TOP; feature mkmk { pos mark grave <anchor 0 700> mark @TOP; } mkmk;")), [6]);
}

#[test]
fn fea_gpos7_contextual() {
    assert_eq!(gpos(&ok("lookup K { pos a 20; } K; feature kern { pos x a' lookup K b; } kern;")), [1, 8]);
}

#[test]
fn fea_gpos8_marking() {
    assert_eq!(gpos(&ok("feature kern { pos x a' 20 b; } kern;")), [8, 1]);
}

#[test]
fn fea_gpos8_lookup_references() {
    assert_eq!(gpos(&ok("lookup K { pos a 20; } K; feature kern { pos x a' lookup K; } kern;")), [1, 8]);
    fails("lookup S { sub a by b; } S; feature kern { pos x a' lookup S; } kern;");
}

#[test]
fn fea_gpos8_inline_single() {
    assert_eq!(gpos(&ok("feature kern { pos x a' <0 0 20 0> b' <0 0 -5 0>; } kern;")), [8, 1]);
}

#[test]
fn fea_gpos8_pair_shorthand() {
    // Each value becomes its own single positioning lookup.
    assert_eq!(gpos(&ok("feature kern { pos x a' 20 b; pos [y z] a' -20 c; } kern;")), [8, 1, 1]);
}

/// The `GPOS` of `code`, which must compile.
fn gpos_bytes(code: &str) -> Vec<u8> {
    ok(code).gpos.expect("a GPOS table").to_vec()
}

#[test]
fn fea_gpos8_inline_cursive() {
    let inline = "feature curs { pos x cursive a' <anchor 0 0> <anchor 500 0> b; } curs;";
    assert_eq!(gpos(&ok(inline)), [3, 8]);
    // The same as the attachment written in a named lookup and applied in context.
    let explicit = "lookup C { pos cursive a <anchor 0 0> <anchor 500 0>; } C; feature curs { pos x a' lookup C b; } curs;";
    assert_eq!(gpos_bytes(inline), gpos_bytes(explicit));
    fails_with("feature curs { pos x cursive a <anchor 0 0> <anchor 500 0>; } curs;", "its glyph marked");
}

#[test]
fn fea_gpos8_inline_mark() {
    // The base marked and the mark class not (specification §6.h.iii, example 4).
    let inline = "markClass acute <anchor 0 500> @TOP; feature mark { pos x base a' <anchor 250 450> mark @TOP; } mark;";
    assert_eq!(gpos(&ok(inline)), [4, 8]);
    let explicit = "markClass acute <anchor 0 500> @TOP; lookup M { pos base a <anchor 250 450> mark @TOP; } M; \
        feature mark { pos x a' @TOP' lookup M; } mark;";
    assert_eq!(gpos_bytes(inline), gpos_bytes(explicit));
    // The whole context behind `base`, as in AFDKO's own test file: the marked glyph is the base.
    let around = "markClass acute <anchor 0 500> @TOP; feature mark { pos base x a' e <anchor 250 450> mark @TOP; } mark;";
    assert_eq!(gpos_bytes(around), gpos_bytes(&explicit.replace("lookup M; }", "lookup M e; }")));
    fails_with("markClass acute <anchor 0 500> @TOP; feature mark { pos x base a <anchor 250 450> mark @TOP; } mark;", "marks the mark classes");
}

#[test]
fn fea_gpos8_inline_mark_merges_the_marked_classes() {
    // Specification §6.h.v: both marked classes form one input class; context goes before the
    // keyword and after the last clause, and a comment and a line break inside are kept out.
    let inline = "markClass acute <anchor 0 500> @TOP; markClass dotbelow <anchor 0 0> @BOTTOM;
        feature mark { pos [t v f] base [a e o u] <anchor 250 450> mark @TOP' # top
            <anchor 250 -10> mark @BOTTOM' [a e]; } mark;";
    assert_eq!(gpos(&ok(inline)), [4, 8]);
    let explicit = "markClass acute <anchor 0 500> @TOP; markClass dotbelow <anchor 0 0> @BOTTOM;
        lookup M { pos base [a e o u] <anchor 250 450> mark @TOP <anchor 250 -10> mark @BOTTOM; } M;
        feature mark { pos [t v f] [a e o u] [@TOP @BOTTOM]' lookup M [a e]; } mark;";
    assert_eq!(gpos_bytes(inline), gpos_bytes(explicit));
}

#[test]
fn fea_gpos8_inline_mark_ligature_and_mark_to_mark() {
    let inline = "markClass acute <anchor 0 500> @TOP;
        feature mark { pos ligature f_i <anchor 100 600> mark @TOP' ligComponent <anchor NULL> x; } mark;
        feature mkmk { pos a mark grave <anchor 0 800> mark @TOP'; } mkmk;";
    assert_eq!(gpos(&ok(inline)), [5, 8, 6, 8]);
}

#[test]
fn fea_gpos8_inline_attachment_keeps_the_lookup_flags() {
    let flags = |code: &str| {
        let bytes = gpos_bytes(code);
        let list = be16(&bytes, 8);
        (0..be16(&bytes, list)).map(|i| be16(&bytes, list + be16(&bytes, list + 2 + 2 * i) + 2)).collect::<Vec<_>>()
    };
    let code = "markClass acute <anchor 0 500> @TOP; feature mark { lookupflag RightToLeft; pos x base a <anchor 250 450> mark @TOP'; } mark;";
    assert_eq!(flags(code), [1, 1]);
    // A lookup of the generated name already in the code is not reused.
    let taken = "markClass acute <anchor 0 500> @TOP; lookup inline_attachment_1 { pos a 10; } inline_attachment_1;
        feature mark { lookup inline_attachment_1; pos x base a <anchor 250 450> mark @TOP'; } mark;";
    assert_eq!(gpos(&ok(taken)), [1, 4, 8]);
}

#[test]
fn fea_gpos8_inline_attachment_follows_the_flags_in_force() {
    let flags = |body: &str| {
        let bytes = gpos_bytes(&format!("markClass acute <anchor 0 500> @TOP; feature mark {{ {body} }} mark;"));
        let list = be16(&bytes, 8);
        (0..be16(&bytes, list)).map(|i| be16(&bytes, list + be16(&bytes, list + 2 + 2 * i) + 2)).collect::<Vec<_>>()
    };
    let rule = "pos x base a <anchor 250 450> mark @TOP';";
    // A script statement clears the flags, a language statement and a repeated script do not.
    assert_eq!(flags(&format!("lookupflag RightToLeft; script latn; {rule}")), [0, 0]);
    assert_eq!(flags(&format!("lookupflag RightToLeft; language TRK; {rule}")), [1, 1]);
    assert_eq!(flags(&format!("script latn; lookupflag RightToLeft; script latn; {rule}")), [1, 1]);
    // A script that is in force from the start, as the first one declared, does not either.
    let declared = gpos_bytes(&format!(
        "languagesystem latn dflt; markClass acute <anchor 0 500> @TOP; feature mark {{ lookupflag RightToLeft; script latn; {rule} }} mark;"
    ));
    assert_eq!(lookup_flags(&declared), [1, 1]);
    // The flags a lookup block sets stay in force behind it.
    assert_eq!(flags(&format!("lookup L {{ lookupflag RightToLeft; pos b 10; }} L; {rule}")), [1, 1, 1]);
}

#[test]
fn fea_gpos8_inline_attachment_writes_ranges_out() {
    let order = GlyphOrder::new([".notdef", "x", "acute", "a.sc", "c.sc", "g01", "g02"].map(String::from).to_vec()).unwrap();
    let code = |class: &str| {
        let code = format!("markClass acute <anchor 0 500> @TOP; feature mark {{ pos x base [{class}] <anchor 250 450> mark @TOP'; }} mark;");
        compile(&CompileRequest::new(&files(&code), &order)).unwrap_or_else(|d| panic!("{d:#?}")).gpos
    };
    assert_eq!(code("a.sc-c.sc g01-g02"), code("a.sc c.sc g01 g02"));
}

#[test]
fn fea_gpos8_inline_attachment_errors_point_at_the_rule() {
    // Context after the clauses stays where it is written, so its errors do too.
    let code = "markClass acute <anchor 0 500> @TOP;\nfeature mark {\n  pos x base a <anchor 250 450> mark @TOP' nosuch;\n} mark;";
    let at = code.find("nosuch").unwrap();
    let d = fails(code);
    assert!(d.iter().any(|d| d.span.start == at), "{d:#?}");
    // Outside a block there is nowhere to put the lookup.
    fails_with("markClass acute <anchor 0 500> @TOP; pos x base a <anchor 250 450> mark @TOP';", "inside a feature or lookup block");
}

#[test]
fn fea_gpos8_ignore() {
    assert_eq!(gpos(&ok("feature kern { ignore pos x a'; pos a' 20 b; } kern;")), [8, 1]);
}

#[test]
fn fea_gpos9_extension() {
    assert_eq!(gpos(&ok("lookup K useExtension { pos a 20; } K; feature kern { lookup K; } kern;")), [101]);
}

// ------------------------------------------------------------------------------------------
// Ordering

#[test]
fn fea_order_lookups() {
    let c = ok("feature ss02 { sub c by d; } ss02; feature ss01 { sub a by b; } ss01;");
    assert_eq!(gsub(&c), [1, 1]);
    let first = feature(&c, b"ss02").unwrap();
    assert_eq!(first.lookups, 1);
}

#[test]
fn fea_order_aalt_first() {
    let c = ok("feature smcp { sub a by a.sc; } smcp; feature aalt { feature smcp; } aalt;");
    assert_eq!(gsub(&c), [1, 1]);
    assert!(feature(&c, b"aalt").is_some());
}

#[test]
fn fea_order_rules() {
    // A second rule for the same glyph in one lookup is accepted without a message.
    assert_eq!(gsub(&ok("feature ss01 { sub a by b; sub a by c; } ss01;")), [1]);
}

#[test]
fn fea_order_subtables() {
    assert_eq!(gsub(&ok("feature liga { sub f i by f_i; subtable; sub f l by f_l; } liga;")), [4]);
}

// ------------------------------------------------------------------------------------------
// aalt, size, names, cvParameters

#[test]
fn fea_aalt_feature_reference() {
    let c = ok(
        "feature aalt { feature salt; feature smcp; } aalt; feature salt { sub a from [a.alt a.alt2]; } salt; feature smcp { sub b by b.sc; } smcp;",
    );
    assert!(feature(&c, b"aalt").is_some());
}

#[test]
fn fea_aalt_extra_rules() {
    let c = ok("feature aalt { feature smcp; sub c by c.alt; } aalt; feature smcp { sub a by a.sc; } smcp;");
    assert!(feature(&c, b"aalt").is_some());
}

#[test]
fn fea_aalt_grouping() {
    let c = ok(
        "feature aalt { feature smcp; feature salt; } aalt; feature smcp { sub a by a.sc; } smcp; feature salt { sub a by a.alt; sub b by b.alt; } salt;",
    );
    // a has two alternates (an alternate lookup), b one (a single lookup).
    assert!(gsub(&c).contains(&3));
    // The specification's example (§ 8.a), with a ligature that is not an alternate and a class
    // in a context. feaLib writes the same: the explicit rule first, then the features in the
    // order aalt names them, duplicates left out.
    let c =
        ok("feature aalt { feature salt; feature smcp; sub d by a.alt2; } aalt; feature smcp { sub [a-c] by [A.sc B.sc A]; sub f i by f_i; } smcp; \
         feature salt { sub a from [a.alt a.alt2 b.alt]; sub e [c d e]' f by [c.alt B C]; sub b by b.alt; sub b by b.alt; } salt;");
    let alternates = aalt_groups(c.gsub.as_deref().unwrap());
    let want = [("a", "a.alt a.alt2 b.alt A.sc"), ("b", "b.alt B.sc"), ("c", "c.alt A"), ("d", "a.alt2 B"), ("e", "C")];
    assert_eq!(alternates, want.map(|(g, alts)| (g.to_string(), alts.to_string())));
}

/// The glyphs the aalt lookups (the first ones, one single and one alternate substitution)
/// replace, each with its alternates.
fn aalt_groups(gsub: &[u8]) -> Vec<(String, String)> {
    use write_fonts_052::read::tables::gsub::{Gsub, SingleSubst, SubstitutionSubtables};
    use write_fonts_052::read::{FontData, FontRead};
    let names: Vec<&str> = NAMES.split_whitespace().collect();
    let name = |g: GlyphId16| names[usize::from(g.to_u16())].to_string();
    let table = Gsub::read(FontData::new(gsub)).unwrap();
    let mut out = Vec::new();
    for lookup in table.lookup_list().unwrap().lookups().iter().take(2) {
        match lookup.unwrap().subtables().unwrap() {
            SubstitutionSubtables::Single(all) => {
                for sub in all.iter() {
                    match sub.unwrap() {
                        SingleSubst::Format1(s) => {
                            for g in s.coverage().unwrap().iter() {
                                let to = i32::from(g.to_u16()) + i32::from(s.delta_glyph_id());
                                out.push((name(g), name(GlyphId16::new(to as u16))));
                            }
                        }
                        SingleSubst::Format2(s) => {
                            let to = s.substitute_glyph_ids().iter().map(|g| name(g.get()));
                            out.extend(s.coverage().unwrap().iter().map(name).zip(to));
                        }
                    }
                }
            }
            SubstitutionSubtables::Alternate(all) => {
                for sub in all.iter() {
                    let sub = sub.unwrap();
                    for (g, set) in sub.coverage().unwrap().iter().zip(sub.alternate_sets().iter()) {
                        let alts: Vec<String> = set.unwrap().alternate_glyph_ids().iter().map(|g| name(g.get())).collect();
                        out.push((name(g), alts.join(" ")));
                    }
                }
            }
            _ => panic!("not an aalt lookup"),
        }
    }
    out.sort();
    out
}

#[test]
fn fea_aalt_restrictions() {
    fails("languagesystem latn dflt; feature aalt { script latn; feature smcp; } aalt; feature smcp { sub a by a.sc; } smcp;");
}

#[test]
fn fea_size_parameters() {
    let c = ok("feature size { parameters 10.0 0; } size;");
    assert!(feature(&c, b"size").is_some());
    fails_with("feature size { parameters -10.0 0; } size;", "negative");
    fails_with("feature size { parameters 10.0 3; sizemenuname \"x\"; } size;", "range start");
}

#[test]
fn fea_size_sizemenuname() {
    let c = ok("feature size { parameters 10.0 3 80 139; sizemenuname \"Small\"; sizemenuname 1 \"Small\"; } size;");
    assert!(c.name.is_some());
}

#[test]
fn fea_size_restrictions() {
    for statement in ["script latn;", "language DEU;", "lookupflag 1;", "sub a by b;", "parameters 12.0 0;"] {
        let d = fails(&format!("languagesystem latn dflt; feature size {{ parameters 10.0 0; {statement} }} size;"));
        assert!(d.iter().any(|d| d.span.start == 60 && d.message.contains("statement")), "{statement}: {d:#?}");
    }
}

#[test]
fn fea_feature_names() {
    let c = ok("feature ss01 { featureNames { name \"Alternate a\"; name 1 \"Alternate a\"; }; sub a by a.alt; } ss01;");
    assert!(c.name.is_some());
    fails("feature ss21 { featureNames { name \"x\"; }; sub a by b; } ss21;");
}

#[test]
fn fea_cv_parameters() {
    let c = ok("feature cv01 { cvParameters { FeatUILabelNameID { name \"Alt a\"; }; Character 0x61; }; sub a by a.alt; } cv01;");
    assert!(c.name.is_some());
}

#[test]
fn fea_cv_parameters_character() {
    assert!(ok("feature cv01 { cvParameters { Character 0x10FFFF; Character 97; }; sub a by a.alt; } cv01;").gsub.is_some());
    assert!(ok("feature cv01 { cvParameters { Character 1114111; Character 40000; }; sub a by a.alt; } cv01;").gsub.is_some());
    fails_with("feature cv01 { cvParameters { Character 1114112; }; sub a by a.alt; } cv01;", "beyond Unicode");
}

// ------------------------------------------------------------------------------------------
// Table blocks

#[test]
fn fea_table_block() {
    let c = ok("table hhea { Ascender 800; } hhea; table OS/2 { WeightClass 700; } OS/2; table head { FontRevision 2.0; } head;");
    assert_eq!(c.hhea.ascender, Some(800));
    assert_eq!(c.os2.weight_class, Some(700));
    assert_eq!(c.head.font_revision, Some(2.0));
}

#[test]
fn a_repeated_table_block_is_reported() {
    let c = ok("table OS/2 { FSType 4; } OS/2; table OS/2 { XHeight 500; } OS/2;");
    assert!(warns(&c, "more than one `table OS/2` block"));
    assert!(!warns(&ok("table OS/2 { FSType 4; } OS/2; table hhea { Ascender 1; } hhea;"), "more than one"));
}

#[test]
fn fea_table_base_tag_list() {
    let c = ok("table BASE { HorizAxis.BaseTagList ideo romn; HorizAxis.BaseScriptList latn romn -120 0; } BASE;");
    assert!(c.base.is_some());
    assert!(ok("feature ss01 { sub a by b; } ss01;").base.is_none());
}

#[test]
fn fea_table_base_script_list() {
    fails("table BASE { HorizAxis.BaseTagList ideo romn; HorizAxis.BaseScriptList latn romn -120; } BASE;");
}

/// The records of a MinMax table: its own extents under the empty tag, then each feature's.
fn min_max(table: &write_fonts_052::tables::base::MinMax) -> Vec<(String, i16, i16)> {
    use write_fonts_052::tables::base::BaseCoord;
    let value = |c: Option<&BaseCoord>| match c {
        Some(BaseCoord::Format1(c)) => c.coordinate,
        other => panic!("{other:?}"),
    };
    let own = (String::new(), value(table.min_coord.as_ref()), value(table.max_coord.as_ref()));
    let features =
        table.feat_min_max_records.iter().map(|r| (r.feature_table_tag.to_string(), value(r.min_coord.as_ref()), value(r.max_coord.as_ref())));
    std::iter::once(own).chain(features).collect()
}

#[test]
fn fea_table_base_min_max() {
    use write_fonts_052::read::{FontData, FontRead};
    use write_fonts_052::tables::base::Base;
    let read = |c: &Compiled| Base::read(FontData::new(c.base.as_deref().unwrap())).unwrap();
    let lists = "HorizAxis.BaseTagList ideo romn; HorizAxis.BaseScriptList latn romn -120 0;";
    // As feaLib writes the extents: the default's, then the languages in tag order.
    let c = ok(&format!(
        "table BASE {{ {lists} HorizAxis.MinMax latn TRK -210, 800; HorizAxis.MinMax latn dflt -1, 2; HorizAxis.MinMax latn AZE -3, 800; }} BASE;"
    ));
    assert!(c.warnings.is_empty(), "{:?}", c.warnings);
    let base = read(&c);
    let script = &base.horiz_axis.as_ref().unwrap().base_script_list.base_script_records[0].base_script;
    assert_eq!(min_max(script.default_min_max.as_ref().unwrap()), [(String::new(), -1, 2)]);
    let languages: Vec<String> = script.base_lang_sys_records.iter().map(|r| r.base_lang_sys_tag.to_string()).collect();
    assert_eq!(languages, ["AZE ", "TRK "]);
    assert_eq!(min_max(&script.base_lang_sys_records[1].min_max), [(String::new(), -210, 800)]);
    // Per-feature extents, sorted by tag and added up over the statements of a language.
    let c = ok(&format!(
        "table BASE {{ {lists} HorizAxis.MinMax latn dflt -200, 800, liga -300, 900, calt -301, 901; HorizAxis.MinMax latn TRK -1, 1, smcp -2, 2; \
         HorizAxis.MinMax latn TRK -5, 5, dlig -6, 6; HorizAxis.MinMax grek dflt 0, 1; }} BASE;"
    ));
    let base = read(&c);
    let script = &base.horiz_axis.as_ref().unwrap().base_script_list.base_script_records[0].base_script;
    let want = |v: &[(&str, i16, i16)]| v.iter().map(|(t, a, b)| (t.to_string(), *a, *b)).collect::<Vec<_>>();
    assert_eq!(min_max(script.default_min_max.as_ref().unwrap()), want(&[("", -200, 800), ("calt", -301, 901), ("liga", -300, 900)]));
    assert_eq!(script.base_lang_sys_records.len(), 1);
    assert_eq!(min_max(&script.base_lang_sys_records[0].min_max), want(&[("", -5, 5), ("dlig", -6, 6), ("smcp", -2, 2)]));
    assert!(warns(&c, "the script `grek` was left out"));
}

#[test]
fn fea_table_gdef_glyph_class_def() {
    let c = ok("table GDEF { GlyphClassDef [a b], [f_i], [acute grave], ; } GDEF;");
    assert!(c.gdef.is_some());
    assert!(c.gdef_from_code);
}

#[test]
fn fea_table_gdef_attach() {
    assert!(ok("table GDEF { Attach a 1; Attach b 2 5; } GDEF;").gdef.is_some());
}

#[test]
fn fea_table_gdef_ligature_caret_by_pos() {
    assert!(ok("table GDEF { LigatureCaretByPos f_i 300; LigatureCaretByPos f_f_i 300 600; } GDEF;").gdef.is_some());
}

#[test]
fn fea_table_gdef_ligature_caret_by_index() {
    assert!(ok("table GDEF { LigatureCaretByIndex f_i 3; } GDEF;").gdef.is_some());
    fails("table GDEF { LigatureCaretByIndex f_i -3; } GDEF;");
}

#[test]
fn fea_table_gdef_ligature_caret_by_dev() {
    use write_fonts_052::read::{FontData, FontRead};
    use write_fonts_052::tables::gdef::{CaretValue, Gdef};
    use write_fonts_052::tables::layout::DeviceOrVariationIndex;
    let c = ok(
        "@L = [f_f_i f_l]; table GDEF { LigatureCaretByDev @L 600 <device NULL> 300 <device 11 -1, 13 2>; LigatureCaretByPos f_i 250 -32768; } GDEF;",
    );
    let gdef = Gdef::read(FontData::new(c.gdef.as_deref().unwrap())).unwrap();
    let carets = |glyph: usize| -> Vec<(i16, Option<DeviceOrVariationIndex>)> {
        let list = gdef.lig_caret_list.as_ref().unwrap();
        list.lig_glyphs[glyph]
            .caret_values
            .iter()
            .map(|c| match &**c {
                CaretValue::Format1(c) => (c.coordinate, None),
                CaretValue::Format3(c) => (c.coordinate, Some((*c.device).clone())),
                other => panic!("{other:?}"),
            })
            .collect()
    };
    // The glyphs in glyph order: f_i, f_f_i, f_l. The sizes 11, 12 and 13, as feaLib fills a device.
    assert_eq!(carets(0), [(-32768, None), (250, None)]);
    for glyph in [1, 2] {
        assert_eq!(carets(glyph), [(300, Some(DeviceOrVariationIndex::device(11, 13, &[-1, 0, 2]))), (600, None)]);
    }
    for bad in ["f_i <device 11 -1>", "f_i 300", "f_i", "", "f_i 300 <device 11>", "f_i 300 <device 11 200>", "f_i 300 <device 1 1, 9000 1>"] {
        fails_with(&format!("table GDEF {{ LigatureCaretByDev {bad}; }} GDEF;"), if bad.contains("9000") { "4096 sizes" } else { "evice" });
    }
}

#[test]
fn fea_table_gdef_derived_classes() {
    fails("table GDEF { MarkAttachClassDef [acute]; } GDEF;");
}

#[test]
fn fea_table_head_font_revision() {
    assert_eq!(ok("table head { FontRevision 1.1; FontRevision 1.25; } head;").head.font_revision, Some(1.25));
}

#[test]
fn a_font_revision_above_the_highest_is_capped_in_every_file_when_asked() {
    let head = "table head { FontRevision 40000.250; } head;";
    let included = |root: &str, part: &str| {
        let mut files = files(root);
        files.insert("part.fea", part).unwrap();
        files
    };
    for (files, file) in [
        (files(head), "features.fea"),
        (included("include(part.fea);", head), "part.fea"),
        (included("table head { include(part.fea); } head;", "FontRevision 40000.250;"), "part.fea"),
    ] {
        assert!(run_files(&files).is_err_and(|d| d.iter().any(|d| d.message.contains("16bit"))), "{file}");
        let order = order();
        let request = CompileRequest { revision: RevisionRule { cap: true, bump: None }, ..CompileRequest::new(&files, &order) };
        let c = compile(&request).unwrap_or_else(|d| panic!("{file}: {d:#?}"));
        assert_eq!(c.head.font_revision, Some(32767.25), "{file}");
        let warning = c.warnings.iter().find(|d| d.message.contains("is above 32767")).expect("a warning");
        // At the number, in the file that has it.
        let text = files.get(file).unwrap();
        assert_eq!((warning.file.as_str(), text.get(warning.span.clone())), (file, Some("40000.250")));
    }
}

#[test]
fn fea_table_hhea() {
    let c = ok("table hhea { CaretOffset -10; Ascender 900; Descender -200; LineGap 50; } hhea;");
    assert_eq!(
        c.hhea,
        MetricsValues { caret_offset: Some(-10), ascender: Some(900), descender: Some(-200), line_gap: Some(50), ..Default::default() }
    );
    // As AFDKO compiles the caret fields; a later statement counts.
    let c = ok("table hhea { CaretSlopeRise 5; CaretSlopeRise 1;\n CaretSlopeRun -2; CaretOffset 3; } hhea;");
    let want = MetricsValues { caret_slope_rise: Some(1), caret_slope_run: Some(-2), caret_offset: Some(3), ..Default::default() };
    assert_eq!((c.hhea, c.vhea), (want, MetricsValues::default()));
    // The statements of every block count.
    let c = ok("table hhea { Ascender 900; LineGap 5; } hhea; table hhea { Descender -200; LineGap 50; } hhea;");
    assert_eq!((c.hhea.ascender, c.hhea.descender, c.hhea.line_gap), (Some(900), Some(-200), Some(50)));
    fails_with("table hhea { CaretSlopeRise 40000; } hhea;", "outside -32768 to 32767");
    fails_with("table hhea { CaretSlopeRise; } hhea;", "one whole number");
    fails("table hhea { SubscriptXSize 1; } hhea;");
    // A message about the rest of the block keeps its place.
    let code = "table hhea { CaretSlopeRise 1; Nonsense 2; } hhea;";
    assert!(fails(code).iter().any(|d| d.span.start >= code.find("Nonsense").unwrap()));
}

#[test]
fn fea_table_name_nameid() {
    assert!(ok("table name { nameid 300 \"Wide\"; nameid 300 1 \"Wide\"; } name;").name.is_some());
}

#[test]
fn fea_table_name_reserved() {
    // fea-rs keeps a record with a reserved id; the lift pass drops it with a warning.
    let c = ok("table name { nameid 2 \"Bold\"; } name;");
    assert!(c.name.is_none() && warns(&c, "name ID 2"));
    let c = ok("table name { nameid 0x2 \"Bold\"; nameid 04 \"Full\"; } name;");
    assert!(c.name.is_none() && warns(&c, "name ID 2") && warns(&c, "name ID 4"));
    let c = ok("table name { nameid 6 \"X\"; nameid 7 \"Trademark\"; } name;");
    assert!(c.name.is_some() && warns(&c, "name ID 6") && !warns(&c, "name ID 7"));
}

#[test]
fn fea_table_name_strings() {
    assert!(ok("table name { nameid 300 3 1 0x0409 \"caf\\00e9\"; nameid 300 1 0 0 \"caf\\8e\"; } name;").name.is_some());
    fails("table name { nameid 300 3 1 0x0409 \"caf\\e9\"; } name;");
}

#[test]
fn fea_table_os2_fs_type() {
    assert_eq!(ok("table OS/2 { FSType 4; } OS/2;").os2.fs_type, Some(4));
    assert_eq!(ok("table OS/2 { FSType 40000; } OS/2;").os2.fs_type, Some(40000));
    fails_with("table OS/2 { FSType 70000; } OS/2;", "outside 0 to 65535");
    assert_eq!(ok("table OS/2 { fsType 4; } OS/2;").os2.fs_type, Some(4));
    assert_eq!(ok("table OS/2 { fsType 0x0104; } OS/2;").os2.fs_type, Some(260));
}

#[test]
fn fea_table_os2_panose() {
    assert_eq!(ok("table OS/2 { Panose 2 15 0 0 2 2 4 3 2 4; } OS/2;").os2.panose, Some([2, 15, 0, 0, 2, 2, 4, 3, 2, 4]));
}

#[test]
fn fea_table_os2_unicode_range() {
    assert_eq!(ok("table OS/2 { UnicodeRange 0 1 32; } OS/2;").os2.unicode_range, Some([0b11, 1, 0, 0]));
}

#[test]
fn fea_table_os2_code_page_range() {
    assert!(ok("table OS/2 { CodePageRange 1252 1251; } OS/2;").os2.code_page_range.is_some());
    fails("table OS/2 { CodePageRange 1234; } OS/2;");
}

#[test]
fn fea_table_os2_typo_metrics() {
    let c = ok("table OS/2 { TypoAscender 800; TypoDescender -200; TypoLineGap 100; } OS/2;");
    assert_eq!((c.os2.typo_ascender, c.os2.typo_descender, c.os2.typo_line_gap), (Some(800), Some(-200), Some(100)));
}

#[test]
fn fea_table_os2_win_metrics() {
    let c = ok("table OS/2 { winAscent 900; winDescent 250; } OS/2;");
    assert_eq!((c.os2.win_ascent, c.os2.win_descent), (Some(900), Some(250)));
    fails("table OS/2 { winAscent -900; } OS/2;");
}

#[test]
fn fea_table_os2_heights() {
    let c = ok("table OS/2 { XHeight 500; CapHeight 700; } OS/2;");
    assert_eq!((c.os2.x_height, c.os2.cap_height), (Some(500), Some(700)));
}

#[test]
fn fea_table_os2_classes() {
    let c = ok("table OS/2 { WeightClass 700; WidthClass 5; FamilyClass 0x0105; } OS/2;");
    assert_eq!((c.os2.weight_class, c.os2.width_class, c.os2.family_class), (Some(700), Some(5), Some(0x0105)));
    assert!(warns(&ok("table OS/2 { FamilyClass 0x0F00; } OS/2;"), "sFamilyClass"));
}

#[test]
fn fea_table_os2_vendor() {
    assert_eq!(ok("table OS/2 { Vendor \"ABCD\"; } OS/2;").os2.vendor_id, Some(Tag::new(b"ABCD")));
}

#[test]
fn fea_table_os2_optical_size() {
    let c = ok("table OS/2 { LowerOpSize 80; UpperOpSize 140; } OS/2;");
    assert_eq!((c.os2.lower_optical_point_size, c.os2.upper_optical_point_size), (Some(80), Some(140)));
}

#[test]
fn fea_table_os2_script_and_strikeout() {
    let c = ok("table OS/2 { SubscriptXSize 650; SubscriptXOffset 10; SubscriptYSize 600; SubscriptYOffset -75; \
        SuperscriptXSize 651; SuperscriptXOffset 11; SuperscriptYSize 601; SuperscriptYOffset 350; \
        StrikeoutSize 50; StrikeoutPosition 260; WeightClass 700; } OS/2;");
    let o = c.os2;
    assert_eq!((o.subscript_x_size, o.subscript_x_offset, o.subscript_y_size, o.subscript_y_offset), (Some(650), Some(10), Some(600), Some(-75)));
    assert_eq!(
        (o.superscript_x_size, o.superscript_x_offset, o.superscript_y_size, o.superscript_y_offset),
        (Some(651), Some(11), Some(601), Some(350))
    );
    assert_eq!((o.strikeout_size, o.strikeout_position, o.weight_class), (Some(50), Some(260), Some(700)));
    assert_eq!(ok("table OS/2 { StrikeoutSize 9; } OS/2;").os2, Os2Values { strikeout_size: Some(9), ..Default::default() });
}

#[test]
fn fea_table_vhea() {
    let c = ok("table vhea { VertTypoAscender 500; VertTypoDescender -500; VertTypoLineGap 0; } vhea;");
    assert_eq!(c.vhea, MetricsValues { ascender: Some(500), descender: Some(-500), line_gap: Some(0), ..Default::default() });
    let c = ok("table vhea { CaretOffset 0; CaretSlopeRise 2; CaretSlopeRun 1; } vhea;");
    let want = MetricsValues { caret_offset: Some(0), caret_slope_rise: Some(2), caret_slope_run: Some(1), ..Default::default() };
    assert_eq!((c.vhea, c.hhea), (want, MetricsValues::default()));
}

#[test]
fn fea_table_vmtx() {
    let id = |name: &str| order().id(name).unwrap();
    let c = ok("table vmtx {\n  VertOriginY a 880;\n  VertAdvanceY a 1000;\n  VertAdvanceY \\b 900;\n  VertAdvanceY a 1100;\n} vmtx;");
    assert_eq!(c.vmtx.origins, BTreeMap::from([(id("a"), Metric::fixed(880))]));
    // The later statement for a glyph wins.
    assert_eq!(c.vmtx.advances, BTreeMap::from([(id("a"), Metric::fixed(1100)), (id("b"), Metric::fixed(900))]));
    fails_with("table vmtx { VertAdvanceY a -1; } vmtx;", "cannot be negative");
    fails_with("table vmtx { VertOriginY nothere 880; } vmtx;", "which the font does not have");
    fails_with("table vmtx { VertOriginY [a b] 880; } vmtx;", "takes a glyph name and a number");
    fails_with("table vmtx { VertOriginY a 40000; } vmtx;", "outside -32768 to 32767");
    // A variable value needs axes.
    fails_with("table vmtx { VertOriginY a (880 wght=900:900); } vmtx;", "this font has no axes");
}

#[test]
fn fea_table_stat_elided_fallback_name() {
    let c = ok("table STAT { ElidedFallbackName { name \"Regular\"; }; DesignAxis wght 0 { name \"Weight\"; }; } STAT;");
    assert!(c.stat.is_some());
}

#[test]
fn fea_table_stat_design_axis() {
    let c = ok("table name { nameid 256 \"Regular\"; } name; \
        table STAT { ElidedFallbackNameID 256; DesignAxis wght 0 { name \"Weight\"; }; DesignAxis wdth 1 { name \"Width\"; }; } STAT;");
    assert!(c.stat.is_some());
}

#[test]
fn fea_table_stat_axis_value() {
    let c = ok("table name { nameid 256 \"Regular\"; } name; \
        table STAT { ElidedFallbackNameID 256; DesignAxis wght 0 { name \"Weight\"; }; \
        AxisValue { location wght 400; name \"Regular\"; flag ElidableAxisValueName; }; } STAT;");
    assert!(c.stat.is_some());
}

#[test]
fn fea_table_stat_location_formats() {
    let c = ok("table name { nameid 256 \"Regular\"; } name; \
        table STAT { ElidedFallbackNameID 256; DesignAxis wght 0 { name \"Weight\"; }; DesignAxis wdth 1 { name \"Width\"; }; \
        AxisValue { location wght 400 300 500; name \"Regular\"; }; AxisValue { location wght 700; location wdth 100; name \"Bold\"; }; } STAT;");
    assert!(c.stat.is_some());
}

// ------------------------------------------------------------------------------------------
// Anonymous blocks and legacy forms

#[test]
fn fea_anonymous() {
    let c = ok("anon sbit {\n  this is not feature syntax { ;\n} sbit;\nfeature ss01 { sub a by b; } ss01;");
    assert_eq!(tags(&c), ["ss01"]);
    let block = AnonymousBlock { tag: "sbit".into(), text: "  this is not feature syntax { ;\n".into() };
    assert_eq!(c.anonymous, [block]);
    assert!(warns(&c, "`sbit` is not compiled") && warns(&c, "this is not feature syntax { ;"));
    // Text fea-rs's lexer would stumble over.
    let c = ok("anonymous odd {\n\"one quote # and } odd\n} odd ; # end\nfeature ss01 { sub a by b; } ss01;");
    assert_eq!((c.anonymous[0].text.as_str(), tags(&c)), ("\"one quote # and } odd\n", vec!["ss01".to_string()]));
    fails("anon sbit { sub a by b;");
}

#[test]
fn fea_legacy_except() {
    // Each as AFDKO's feature compiler reads it.
    let same = |old: &str, new: &str| {
        let (old, new) = (ok(&format!("feature calt {{ {old} }} calt;")), ok(&format!("feature calt {{ {new} }} calt;")));
        assert_eq!(old.gsub, new.gsub);
        assert!(warns(&old, "`except` is the form"));
    };
    same("except a b sub a by a.alt;", "ignore sub a' b; sub a' by a.alt;");
    same("except x a', [y z] a' substitute a' by b;", "ignore sub x a', [y z] a'; sub a' by b;");
    same("except f i sub f i by f_i;", "ignore sub f' i; sub f' i' by f_i;");
    same("except x' a sub y a' b by b; sub c' d by e;", "ignore sub x' a; sub y a' b by b; sub c' d by e;");
    same("except x a' rsub a' b by b;", "ignore sub x a'; rsub a' b by b;");
    fails("feature kern { except x a pos a 5; } kern;");
    // A message about the rule is placed where the rule was written.
    let code = "feature calt { except x a sub a by nothere; } calt;";
    let d = fails(code);
    assert!(d.iter().any(|d| d.is_error() && code.get(d.span.clone()) == Some("nothere")), "{d:#?}");
}

#[test]
fn fea_legacy_bare_value_record() {
    let c = ok("feature kern { pos a 80 0 -160 0; } kern;");
    assert!(warns(&c, "without angle brackets"));
    let same = ok("feature kern { pos a <80 0 -160 0>; } kern;");
    assert_eq!(c.gpos, same.gpos);
    assert!(warns(&ok("feature kern { pos [a b] 80 0 -160 0; } kern;"), "without angle brackets"));
    // A pair or a single adjustment is not one.
    assert!(!warns(&ok("feature kern { pos a b -80; pos a 50; } kern;"), "without angle brackets"));
}

// ------------------------------------------------------------------------------------------
// Guards against fea-rs panics. Each input made fea-rs panic before its guard.

#[test]
fn a_cid_over_16_bits_is_refused() {
    fails_with("@a = [\\70000];", "CID 70000");
    fails_with("@a = [\\1-\\70000];", "CID 70000");
}

#[test]
fn numbers_outside_16_bits_are_refused() {
    for code in [
        "feature kern { pos a 40000; } kern;",
        "feature kern { pos a <40000 0 0 0>; } kern;",
        "table hhea { Ascender 40000; } hhea;",
        "table vhea { VertTypoAscender 40000; } vhea;",
        "table GDEF { LigatureCaretByPos f_i 40000; } GDEF;",
        "table BASE { HorizAxis.BaseTagList ideo romn; HorizAxis.BaseScriptList latn romn 40000 0; } BASE;",
        "table STAT { ElidedFallbackNameID 70000; } STAT;",
        "table STAT { ElidedFallbackName { name \"x\"; }; DesignAxis wght 70000 { name \"W\"; }; } STAT;",
        "table STAT { ElidedFallbackName { name \"x\"; }; DesignAxis wght 0 { name \"W\"; }; AxisValue { location wght 99999999999; name \"x\"; }; } STAT;",
        "table OS/2 { CodePageRange 99999; } OS/2;",
        "table OS/2 { winAscent 70000; } OS/2;",
        "feature kern { pos cursive a <anchor 0 0> <anchor 40000 0>; } kern;",
        "valueRecordDef 40000 FOO; feature kern { pos a <FOO>; } kern;",
    ] {
        fails_with(code, "outside -32768 to 32767");
    }
}

#[test]
fn a_stat_fallback_name_the_code_does_not_define_is_refused() {
    fails_with("table STAT { ElidedFallbackNameID 2; DesignAxis wght 0 { name \"Weight\"; }; } STAT;", "ElidedFallbackNameID 2");
}

#[test]
fn stat_blocks_fea_rs_cannot_build_are_refused() {
    let stat = |axis: &str, value: &str| {
        format!(
            "table STAT {{ ElidedFallbackName {{ name \"R\"; }}; DesignAxis wght {axis} {{ name \"W\"; }}; AxisValue {{ {value} name \"x\"; }}; }} STAT;"
        )
    };
    ok(&stat("0", "location wght 400;"));
    fails_with(&stat("-1", "location wght 400;"), "may not be negative");
    fails_with(&stat("0", ""), "needs a location");
    // One location on an unknown axis was dropped, two made fea-rs panic.
    fails_with(&stat("0", "location opsz 8;"), "axis `opsz`");
    fails_with(&stat("0", "location wght 400; location opsz 8;"), "axis `opsz`");
    fails_with("table STAT { ElidedFallbackNameID -2; } STAT;", "may not be negative");
}

#[test]
fn null_anchors_on_mark_classes_are_refused() {
    fails_with("markClass acute <anchor NULL> @TOP; feature mark { pos base a <anchor 1 2> mark @TOP; } mark;", "may not be NULL");
    for rule in ["base a", "mark grave", "ligature f_i"] {
        let code = format!("markClass acute <anchor 0 500> @TOP; feature mark {{ pos {rule} <anchor NULL> mark @TOP; }} mark;");
        fails_with(&code, "may not be NULL");
    }
}

#[test]
fn a_substitution_calling_a_positioning_lookup_is_refused_in_every_run() {
    let code = "lookup P { pos a 10; } P; feature calt { sub a' lookup P b; } calt;";
    fails_with(code, "holds positioning rules");
    let (files, order) = (files(code), order());
    let mut req = CompileRequest::new(&files, &order);
    let d = first_pass(&req).unwrap_err();
    assert!(d.iter().any(|d| d.message.contains("holds positioning rules")), "{d:#?}");
    req.gpos = false;
    assert!(compile(&req).is_err_and(|d| d.iter().any(|d| d.message.contains("holds positioning rules"))));
}

#[test]
fn an_empty_head_table_is_refused() {
    fails_with("table head { } head;", "FontRevision");
}

#[test]
fn a_size_feature_needs_menu_names_exactly_with_a_subfamily() {
    fails_with("feature size { parameters 10.0 3 80 139; } size;", "sizemenuname");
    fails_with("feature size { parameters 10.0 0; sizemenuname \"x\"; } size;", "sizemenuname");
}

#[test]
fn a_character_beyond_unicode_is_refused() {
    fails_with("feature cv01 { cvParameters { Character 0x1100000; }; sub a by b; } cv01;", "beyond Unicode");
}

#[test]
fn a_lone_surrogate_in_a_name_is_refused() {
    fails_with("table name { nameid 300 3 1 0x409 \"\\d800\"; } name;", "UTF-16");
    assert!(ok("table name { nameid 300 3 1 0x409 \"\\d83d\\de00\"; } name;").name.is_some());
}

#[test]
fn a_contextual_call_to_a_lookup_with_no_rules_is_refused() {
    fails_with("lookup E { } E; feature calt { sub a' lookup E b; } calt;", "lookup `E`, which has no rules");
    fails_with("lookup E { lookupflag IgnoreMarks; } E; feature kern { pos a' lookup E b; } kern;", "lookup `E`, which has no rules");
    fails_with("lookup E { } E; feature calt { sub [a b]' lookup E c' lookup E d; } calt;", "lookup `E`");
    // A feature that names the empty lookup directly is fine, and so is a call to one with rules.
    ok("lookup E { } E; feature liga { lookup E; } liga;");
    let c = ok("lookup F { sub a by b; } F; feature calt { sub a' lookup F b; } calt;");
    assert!(gsub(&c).contains(&6), "{:?}", gsub(&c));
}

#[test]
fn indices_past_16_bits_are_refused() {
    let mut lookups: String = (0..65_537).map(|i| format!("lookup L{i} {{ sub a by b; }} L{i};\n")).collect();
    lookups.push_str("feature liga { lookup L65536; } liga;");
    fails_with(&lookups, "65535 GSUB lookups");

    // Feature tags `Q` plus three letters or digits, none of them a tag fea-rs treats specially.
    let chars: Vec<char> = ('A'..='Z').chain('a'..='z').chain('0'..='9').collect();
    let tag = |i: usize| -> String {
        [Some('Q'), chars.get(i / 3844).copied(), chars.get(i / 62 % 62).copied(), chars.get(i % 62).copied()].into_iter().flatten().collect()
    };
    let mut features = String::from("lookup X { sub a by b; } X;\n");
    features.extend((0..65_537).map(|i| format!("feature {t} {{ lookup X; }} {t};\n", t = tag(i))));
    fails_with(&features, "65535 features");

    // Distinct sets of four of the 52 one-letter glyphs.
    let letters: Vec<&str> = NAMES.split_whitespace().filter(|n| n.len() == 1).collect();
    let n = letters.len();
    let sets = (0..n).flat_map(|a| (a + 1..n).flat_map(move |b| (b + 1..n).flat_map(move |c| (c + 1..n).map(move |d| [a, b, c, d]))));
    let mut flags = String::from("feature liga {\n");
    flags.extend(sets.take(65_537).map(|set| format!("lookupflag UseMarkFilteringSet [{}];\n", set.map(|i| letters[i]).join(" "))));
    flags.push_str("sub a by b; } liga;");
    fails_with(&flags, "65535 mark filtering sets");

    let mut labels = String::from("feature cv01 { cvParameters {\n");
    labels.extend((0..65_536).map(|_| "ParamUILabelNameID { name \"x\"; };\n"));
    labels.push_str("}; sub a by b; } cv01;");
    fails_with(&labels, "named parameters");
}

#[test]
#[ignore = "long: runs with the full command sweep (docs/testing.md)"]
fn rules_that_share_lookups_are_not_counted_as_many_lookups_long() {
    // The guard must not refuse these. The contextual cases put 70,000 or more rules in one
    // subtable, more than its 16-bit offsets can address, so the table writer may still fail:
    // that failure is a message, and the lookup counts are checked only when it compiles.
    let not_refused = |code: &str, table: fn(&Compiled) -> Vec<usize>| match run(code) {
        Ok(c) => assert!(table(&c).len() <= 2, "{:?}", table(&c)),
        Err(d) => assert!(!d.iter().any(|d| d.message.contains("the feature code makes more than")), "{d:#?}"),
    };

    // `ignore sub` and contextual `sub` rules go into one contextual lookup, and their inline
    // substitutions into one anonymous lookup: two lookups, not 120,000.
    let mut calt = String::from("feature calt {\n");
    calt.extend((0..40_000).map(|_| "ignore sub a' b;\nsub a' c by d;\n"));
    calt.push_str("} calt;");
    not_refused(&calt, gsub);

    // Inline value records that agree share one anonymous single positioning lookup.
    let mut kern = String::from("feature kern {\n");
    kern.extend((0..70_000).map(|_| "pos a' -20 b;\n"));
    kern.push_str("} kern;");
    not_refused(&kern, gpos);

    // Lookup references and flags set again to the same value do not end a lookup.
    let mut mixed = String::from("lookup X { sub e by f; } X;\nfeature liga {\n");
    mixed.extend((0..40_000).map(|_| "lookupflag IgnoreMarks;\nsub a by b;\nlookup X;\nlookupflag 8;\nsub c by d;\n"));
    mixed.push_str("} liga;");
    let c = ok(&mixed);
    assert!(gsub(&c).len() <= 2, "{:?}", gsub(&c));

    // Flags that change after a nested lookup block start a lookup each time, as elsewhere:
    // these make 70,000 lookups and must be refused before fea-rs passes a 16-bit index.
    let mut nested = String::from("feature liga {\nlookup N { sub e by f; } N;\nsub a by b;\n");
    nested.extend((0..35_000).map(|_| "lookupflag 8;\nsub a by b;\nlookupflag 0;\nsub c by d;\n"));
    nested.push_str("} liga;");
    fails_with(&nested, "65535 GSUB lookups");

    // So do flags that differ only in the mark attachment class they name.
    let mut classes = String::from("@A = [a];\n@B = [c];\nfeature liga {\n");
    classes.extend((0..35_000).map(|_| "lookupflag MarkAttachmentType @A;\nsub a by b;\nlookupflag MarkAttachmentType @B;\nsub c by d;\n"));
    classes.push_str("} liga;");
    fails_with(&classes, "65535 GSUB lookups");
}

#[test]
fn inline_results_that_conflict_are_counted_as_lookups() {
    // Each value for the same glyph needs an anonymous lookup of its own.
    let mut code = String::from("feature kern {\n");
    code.extend((0..65_600).map(|i| format!("pos a' <{} {} 0 0> b;\n", 1 + i % 300, 1 + i / 300)));
    code.push_str("} kern;");
    fails_with(&code, "65535 GPOS lookups");
}

#[test]
fn a_panic_on_the_compiler_thread_is_reported() {
    let result: Result<(), Vec<Diagnostic>> = crate::run::on_big_stack(|| panic!("boom"));
    let d = result.unwrap_err();
    assert!(d[0].message.contains("boom"), "{d:#?}");
}

// ------------------------------------------------------------------------------------------
// Hostile inputs (docs/plans/M8.md § 5)

#[test]
fn sixteen_megabytes_of_code_are_refused() {
    let code = "# filler line\n".repeat((16 << 20) / 14 + 1);
    fails_with(&code, "larger than");
}

#[test]
fn brackets_ten_thousand_deep_are_refused() {
    fails_with(&"[".repeat(10_000), "nested at most 64");
}

#[test]
fn a_class_doubled_forty_times_is_refused() {
    let mut code = String::from("@c0 = [a b];\n");
    for i in 1..=40 {
        code.push_str(&format!("@c{i} = [@c{} @c{}];\n", i - 1, i - 1));
    }
    fails_with(&code, "glyph classes expand");
}

#[test]
fn a_ligature_of_thirty_classes_of_a_hundred_is_refused() {
    let mut names = vec![".notdef".to_string(), "x".to_string()];
    names.extend((0..100).map(|i| format!("g{i}")));
    let order = GlyphOrder::new(names).unwrap();
    let class: Vec<String> = (0..100).map(|i| format!("g{i}")).collect();
    let code = format!("@L = [{}]; feature liga {{ sub {} by x; }} liga;", class.join(" "), vec!["@L"; 30].join(" "));
    let files = files(&code);
    let d = compile(&CompileRequest::new(&files, &order)).unwrap_err();
    assert!(d.iter().any(|d| d.message.contains("sequences")), "{d:#?}");
}

#[test]
fn an_include_cycle_is_refused() {
    let f = with_files("include(a.fea);", &[("a.fea", "include(b.fea);"), ("b.fea", "include(./x/../a.fea);")]);
    let d = run_files(&f).unwrap_err();
    assert!(d.iter().any(|d| d.message.contains("includes itself")), "{d:#?}");
    let d = run_files(&files("include(././features.fea);")).unwrap_err();
    assert!(d.iter().any(|d| d.message.contains("includes itself")), "{d:#?}");
}

#[test]
fn includes_that_double_at_each_level_are_refused() {
    let mut f = files("include(l0.fea); include(l0.fea);");
    for i in 0..40 {
        f.insert(&format!("l{i}.fea"), &format!("include(l{}.fea); include(l{}.fea); # padding to make each copy count\n", i + 1, i + 1)).unwrap();
    }
    f.insert("l40.fea", "@x = [a];").unwrap();
    let d = run_files(&f).unwrap_err();
    assert!(d.iter().any(|d| d.message.contains("more than")), "{d:#?}");
}

/// fea-rs follows an include after any byte (error recovery) and trims the path. Each level
/// includes the next once plainly, so the file is loaded, and once in the other spelling: a
/// pre-pass that missed the second would let fea-rs expand the chain 2^40 times.
#[test]
fn doubling_includes_after_any_byte_are_refused() {
    for (before, pad) in [("-", ""), ("1", ""), ("$", ""), (".", ""), ("x", ""), ("", " ")] {
        let stmts = |n: &str| format!("include({n}); {before}include({pad}{n}{pad});");
        let mut f = files(&stmts("l0.fea"));
        for i in 0..40 {
            let next = format!("l{}.fea", i + 1);
            f.insert(&format!("l{i}.fea"), &format!("{} # padding to make each copy count\n", stmts(&next))).unwrap();
        }
        f.insert("l40.fea", "@x = [a];").unwrap();
        let d = run_files(&f).unwrap_err();
        assert!(d.iter().any(|d| d.message.contains("more than")), "{before:?} {pad:?}: {d:#?}");
    }
}

/// A name runs on through `#` and quotes for fea-rs, so these hide nothing from it.
#[test]
fn doubling_includes_behind_a_glued_comment_or_quote_are_refused() {
    for hide in ["x#", "x\"", "xinclude("] {
        let stmts = |n: &str| format!("include({n});\n{hide} include({n});\n");
        let mut f = files(&stmts("l0.fea"));
        for i in 0..40 {
            f.insert(&format!("l{i}.fea"), &format!("{}# padding to make each copy count\n", stmts(&format!("l{}.fea", i + 1)))).unwrap();
        }
        f.insert("l40.fea", "@x = [a];").unwrap();
        // What counts is that this ends: where the lift pass makes a comment, one include is left.
        let _ = run_files(&f);
    }
}

#[test]
fn code_that_grows_when_written_out_is_refused() {
    // A few bytes of range stand for 65,536 names each.
    let code = format!("@a = [{}];", "a0-a65535 ".repeat(60_000));
    fails_with(&code, "too many glyphs");
    // Each use of the name would write 20 kilobytes.
    let far: Vec<String> = (0..64).map(|i| format!("a{i:03}=1{}", "0".repeat(300))).collect();
    let code = format!("locationDef {} @far; feature kern {{ {} }} kern;", far.join(","), "pos a (10 @far:20); ".repeat(100_000));
    fails_with(&code, "grows too large");
    // A location is read once, however often its name is used: this ends.
    let code = format!("locationDef wght={}700 @far; feature kern {{ {} }} kern;", "0".repeat(1 << 20), "pos a (10 @far:20); ".repeat(100_000));
    fails(&code);
    // The flags of the block go into each in-line rule's lookup.
    let rules = "pos x base a <anchor 1 2> mark @TOP'; ".repeat(10_000);
    let code = format!(
        "markClass acute <anchor 0 500> @TOP; feature mark {{ lookupflag UseMarkFilteringSet [{}]; {rules} }} mark;",
        "acute ".repeat(60_000)
    );
    fails_with(&code, "grows too large");
    // Every hyphen of a name could split a range.
    fails_with(&format!("@a = [{}a];", "a-".repeat(500_000)), "at most 256 bytes");
    fails_with(&format!("feature calt {{ ignore sub a{}; }} calt;", ", a".repeat(1_000_000)), "at most 65536 glyphs");
}

#[test]
fn doubling_includes_read_from_disk_are_refused() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-fea-disk-bomb-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for i in 0..40 {
        let next = i + 1;
        std::fs::write(dir.join(format!("l{i}.fea")), format!("include(l{next}.fea); $include(l{next}.fea); # padding\n")).unwrap();
    }
    std::fs::write(dir.join("l40.fea"), "@x = [a];").unwrap();
    let f = files("include(l0.fea); $include(l0.fea);").with_include_dir(dir.clone());
    let d = run_files(&f).unwrap_err();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(d.iter().any(|d| d.message.contains("more than")), "{d:#?}");
}

#[cfg(unix)]
#[test]
fn includes_that_make_new_paths_through_a_folder_link_stop() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-fea-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::os::unix::fs::symlink(&dir, dir.join("loop")).unwrap();
    std::fs::write(dir.join("f.fea"), "include(loop/f.fea);").unwrap();
    let f = files("include(f.fea);").with_include_dir(dir.clone());
    let d = run_files(&f).unwrap_err();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(d.iter().any(Diagnostic::is_error), "{d:#?}");
}

#[test]
fn an_included_file_is_read_from_the_source_folder() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-fea-read-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("features")).unwrap();
    std::fs::write(dir.join("features/shared.fea"), "feature liga { sub f i by f_i; } liga;").unwrap();
    let f = VirtualFiles::new("Font.ufo/features.fea", "include(../features/shared.fea);").unwrap().with_include_dir(dir.clone());
    let result = run_files(&f);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(tags(&result.unwrap()), ["liga"]);
}

/// An include may climb out of the include folder, as the reference compilers read it. What an
/// include check refuses gives the message a missing file gives, without the check's own.
#[test]
fn an_include_may_climb_out_of_the_folder_unless_the_check_refuses_it() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-fea-climb-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("source")).unwrap();
    std::fs::create_dir_all(dir.join("features")).unwrap();
    std::fs::write(dir.join("features/shared.fea"), "feature liga { sub f i by f_i; } liga;").unwrap();
    let f = files("include(../features/shared.fea);").with_include_dir(dir.join("source"));
    let read = run_files(&f);
    let check = crate::IncludeCheck(std::sync::Arc::new(|_: &std::path::Path| Err("outside the read root".to_string())));
    let checked = f.clone().with_include_check(check);
    let refused = run_files(&checked).unwrap_err();
    let refused_file = crate::included_files(&checked, &crate::Limits::default());
    std::fs::remove_file(dir.join("features/shared.fea")).unwrap();
    let missing = run_files(&checked).unwrap_err();
    let missing_file = crate::included_files(&checked, &crate::Limits::default());
    let unchecked = run_files(&f).unwrap_err();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(tags(&read.unwrap()), ["liga"]);
    assert_eq!(refused, missing);
    assert_eq!(refused_file, missing_file);
    let says = |d: &[Diagnostic], what: &str| d.iter().any(|d| d.is_error() && d.message.contains(what));
    assert!(says(&refused, "'../features/shared.fea': 'file not found, or may not be read'"), "{refused:#?}");
    assert!(says(&unchecked, "'file not found'"), "{unchecked:#?}");
}

#[test]
fn a_diagnostic_names_the_included_file() {
    let f = with_files("include(bad.fea);", &[("bad.fea", "feature liga { sub f i by nosuch; } liga;")]);
    let d = run_files(&f).unwrap_err();
    let bad = d.iter().find(|d| d.is_error()).unwrap();
    assert_eq!(bad.file, "bad.fea");
    assert_eq!("feature liga { sub f i by nosuch; } liga;".get(bad.span.clone()), Some("nosuch"));
}

// ------------------------------------------------------------------------------------------
// Generated lookups

fn gid(name: &str) -> GlyphId16 {
    order().id(name).unwrap()
}

fn kern_lookups() -> GeneratedLookups {
    let mut g = GeneratedLookups::default();
    g.lookups.push(GeneratedLookup {
        joined: false,
        class: String::new(),
        flags: LookupFlags::default(),
        filter_set: None,
        rules: GeneratedRules::Pair {
            glyph_pairs: vec![GlyphPair { left: gid("a"), right: gid("b"), value: Value { x_advance: Some((-30).into()), ..Value::default() } }],
            class_pairs: vec![],
        },
    });
    g.features.insert(FeatureKey { feature: Tag::new(b"kern"), script: Tag::new(b"DFLT"), language: Tag::new(b"dflt") }, vec![0]);
    g
}

fn compile_with(code: &str, generated: &GeneratedLookups) -> Result<Compiled, Vec<Diagnostic>> {
    let files = files(code);
    let order = order();
    let mut req = CompileRequest::new(&files, &order);
    req.generated = Some(generated);
    compile(&req)
}

#[test]
fn generated_kerning_goes_at_the_automatic_code_marker() {
    let generated = kern_lookups();
    let c = compile_with("feature kern { pos c d 10; # Automatic Code\n pos e f 20; } kern;", &generated).unwrap();
    assert_eq!(gpos(&c), [2, 2, 2]);
    // Without code the generated feature is added on its own.
    let c = compile_with("", &generated).unwrap();
    assert_eq!(tags(&c), ["kern"]);
    assert_eq!(gpos(&c), [2]);
}

#[test]
fn generated_marks_and_cursive_compile() {
    let mut g = GeneratedLookups::default();
    let anchor = |x: i16, y: i16| Anchor { x: x.into(), y: y.into() };
    g.lookups.push(GeneratedLookup {
        joined: false,
        class: "top".into(),
        flags: LookupFlags::default(),
        filter_set: None,
        rules: GeneratedRules::MarkToBase { marks: vec![(gid("acute"), anchor(0, 500))], bases: vec![(gid("a"), anchor(250, 450))] },
    });
    g.lookups.push(GeneratedLookup {
        joined: false,
        class: "top".into(),
        flags: LookupFlags::default(),
        filter_set: Some(vec![gid("acute")]),
        rules: GeneratedRules::MarkToMark { marks: vec![(gid("acute"), anchor(0, 500))], bases: vec![(gid("grave"), anchor(0, 700))] },
    });
    g.lookups.push(GeneratedLookup {
        joined: false,
        class: "top".into(),
        flags: LookupFlags::default(),
        filter_set: None,
        rules: GeneratedRules::MarkToLigature {
            marks: vec![(gid("acute"), anchor(0, 500))],
            ligatures: vec![(gid("f_i"), vec![Some(anchor(100, 500)), None])],
        },
    });
    g.lookups.push(GeneratedLookup {
        joined: false,
        class: String::new(),
        flags: LookupFlags(LookupFlags::RIGHT_TO_LEFT),
        filter_set: None,
        rules: GeneratedRules::Cursive { glyphs: vec![(gid("e.fina"), Some(anchor(0, 0)), None), (gid("e.init"), None, Some(anchor(500, 0)))] },
    });
    // An empty lookup is left out rather than built.
    g.lookups.push(GeneratedLookup {
        joined: false,
        class: "bottom".into(),
        flags: LookupFlags::default(),
        filter_set: None,
        rules: GeneratedRules::MarkToBase { marks: vec![], bases: vec![] },
    });
    let key = |t: &[u8; 4]| FeatureKey { feature: Tag::new(t), script: Tag::new(b"DFLT"), language: Tag::new(b"dflt") };
    g.features.insert(key(b"mark"), vec![0, 2, 4]);
    g.features.insert(key(b"mkmk"), vec![1]);
    g.features.insert(key(b"curs"), vec![3]);
    g.glyph_classes = BTreeMap::from([(gid("a"), GlyphClass::Base), (gid("acute"), GlyphClass::Mark), (gid("f_i"), GlyphClass::Ligature)]);
    g.carets.insert(gid("f_i"), vec![Metric::fixed(300)]);
    let c = compile_with("", &g).unwrap();
    assert_eq!(gpos(&c), [3, 4, 5, 6]);
    assert!(c.gdef.is_some());
    assert!(!c.gdef_from_code);
}

#[test]
fn joined_generated_entries_make_one_lookup() {
    let anchor = |x: i16, y: i16| Anchor { x: x.into(), y: y.into() };
    let entry = |class: &str, mark: &str, joined| GeneratedLookup {
        joined,
        class: class.into(),
        flags: LookupFlags::default(),
        filter_set: None,
        rules: GeneratedRules::MarkToBase { marks: vec![(gid(mark), anchor(0, 500))], bases: vec![(gid("a"), anchor(250, 450))] },
    };
    let mut g = GeneratedLookups { lookups: vec![entry("top", "acute", false), entry("bottom", "grave", true)], ..Default::default() };
    g.features.insert(FeatureKey { feature: Tag::new(b"mark"), script: Tag::new(b"DFLT"), language: Tag::new(b"dflt") }, vec![0, 1]);
    assert_eq!(gpos(&compile_with("", &g).unwrap()), [4]);
    // The first entry has nothing to join.
    g.lookups = vec![entry("top", "acute", true)];
    g.features.values_mut().for_each(|v| v.truncate(1));
    let d = compile_with("", &g).unwrap_err();
    assert!(d[0].message.contains("cannot be part of the lookup before it"), "{d:?}");
}

#[test]
fn generated_lookups_fea_rs_cannot_take_are_refused() {
    let mut shared = kern_lookups();
    shared.features.insert(FeatureKey { feature: Tag::new(b"mark"), script: Tag::new(b"DFLT"), language: Tag::new(b"dflt") }, vec![0]);
    let d = compile_with("", &shared).unwrap_err();
    assert!(d[0].message.contains("merged separately"), "{d:#?}");

    let mut other = kern_lookups();
    other.features.insert(FeatureKey { feature: Tag::new(b"liga"), script: Tag::new(b"DFLT"), language: Tag::new(b"dflt") }, vec![0]);
    assert!(compile_with("", &other).is_err());

    let mut outside = kern_lookups();
    if let GeneratedRules::Pair { glyph_pairs, .. } = &mut outside.lookups[0].rules {
        glyph_pairs[0].right = GlyphId16::new(60_000);
    }
    assert!(compile_with("", &outside).is_err());

    let mut variable = kern_lookups();
    if let GeneratedRules::Pair { glyph_pairs, .. } = &mut variable.lookups[0].rules {
        glyph_pairs[0].value.x_advance = Some(Metric { default: 1, deltas: vec![(Region::default(), 2)] });
    }
    assert!(compile_with("", &variable).is_err());
}

#[test]
fn validate_reports_errors_without_building() {
    let files = files("feature liga { sub f i by nosuch; } liga;");
    let d = validate(&CompileRequest::new(&files, &order()));
    assert!(d.iter().any(Diagnostic::is_error));
    let files = self::files("feature liga { sub f i by f_i; } liga;");
    assert!(!validate(&CompileRequest::new(&files, &order())).iter().any(Diagnostic::is_error));
}

#[test]
fn gpos_off_leaves_gpos_out() {
    let files = files("feature kern { pos a 10; } kern; feature liga { sub f i by f_i; } liga;");
    let order = order();
    let mut req = CompileRequest::new(&files, &order);
    req.gpos = false;
    let c = compile(&req).unwrap();
    assert!(c.gpos.is_none() && c.gsub.is_some());
}

#[test]
fn name_ids_move_above_the_source_names() {
    let files = files("feature ss01 { featureNames { name \"Alt\"; }; sub a by a.alt; } ss01;");
    let order = order();
    let mut req = CompileRequest::new(&files, &order);
    req.first_name_id = 300;
    let c = compile(&req).unwrap();
    let name = c.name.unwrap();
    // The single record's name id (at offset 6 + 6) is 300.
    assert_eq!(be16(&name, 12), 300);
}

// ------------------------------------------------------------------------------------------
// The fontTools feaLib test files: each compiles or fails with a message.

#[test]
fn fealib_test_files_compile_or_fail_with_a_message() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/fonttools/Tests/feaLib/data");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        eprintln!("corpus missing; skipped");
        return;
    };
    let (mut compiled, mut failed) = (0, 0);
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|e| e != "fea") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else { continue };
        let mut names: Vec<String> = vec![".notdef".into()];
        let mut seen = std::collections::HashSet::new();
        for word in text.split(|c: char| c.is_whitespace() || "[](){}<>;,'\"=@\\#$".contains(c)).flat_map(|w| w.split('-')) {
            if word.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_' || c == '.') && seen.insert(word.to_string()) {
                names.push(word.to_string());
            }
        }
        names.truncate(MAX_GLYPHS);
        let order = GlyphOrder::new(names).unwrap();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let files = VirtualFiles::new(&name, &text).unwrap().with_include_dir(dir.clone());
        match compile(&CompileRequest::new(&files, &order)) {
            Ok(_) => compiled += 1,
            Err(d) => {
                assert!(!d.is_empty() && !d.iter().any(|d| d.message.contains("please report")), "{name}: {d:#?}");
                failed += 1;
            }
        }
    }
    eprintln!("feaLib test files: {compiled} compiled, {failed} failed with messages");
    assert!(compiled > 0);
}

#[test]
fn number_value_and_predicate_syntax_left_in_the_code_fails_with_messages() {
    let deep = format!("@a = [$[{}name like \"a\"{}]];", "(".repeat(1_000), ")".repeat(1_000));
    let long = format!("feature kern {{ pos a 1{}; }} kern;", "0".repeat(400));
    for code in [
        "feature kern { pos a ${x/0}; } kern;",
        "feature kern { pos a ${a:anchors.",
        long.as_str(),
        deep.as_str(),
        "feature kern { pos a $tracking; } kern;",
    ] {
        fails(code);
    }
}

#[test]
fn feature_variations_need_a_variable_font_and_ranges_on_its_axes() {
    let wght = Tag::new(b"wght");
    let variation = |min: f64, max: f64| FeatureVariation {
        tag: Tag::new(b"rvrn"),
        conditions: vec![Condition { axis: wght, min, max }],
        substitutions: vec![(gid("a"), gid("b"))],
    };
    let mut g = GeneratedLookups { feature_variations: vec![variation(0.5, 1.0)], ..GeneratedLookups::default() };
    assert!(compile_with("", &g).is_err(), "a static font has no feature variations");
    g.axes = vec![wght];
    let c = compile_with("feature liga { sub f i by f_i; } liga;", &g).unwrap();
    assert_eq!(tags(&c), ["liga", "rvrn"]);
    for bad in [variation(0.5, 2.0), variation(1.0, 0.5), variation(f64::NAN, 1.0)] {
        g.feature_variations = vec![bad];
        assert!(compile_with("", &g).is_err());
    }
    g.feature_variations =
        vec![FeatureVariation { conditions: vec![Condition { axis: Tag::new(b"wdth"), min: 0.0, max: 1.0 }], ..variation(0.0, 1.0) }];
    assert!(compile_with("", &g).is_err(), "an axis the font does not have");
}

// ------------------------------------------------------------------------------------------
// Warnings the specification asks for (`advice.rs`)

#[test]
fn advice_warns_of_what_the_specification_asks_for_and_of_nothing_else() {
    const PAIRS: &str = "@L1 = [a b]; @L2 = [b c]; @R = [d]; @S = [e];";
    // (code, the warning's words or "" for none)
    let cases = [
        ("languagesystem DFLT dflt; feature ss01 { sub a by b; } ss01; languagesystem latn dflt;".to_string(), "after a feature block"),
        ("lookup x { sub a by b; } x; languagesystem latn dflt; feature ss01 { lookup x; } ss01;".to_string(), ""),
        (
            "languagesystem latn dflt; languagesystem latn DEU; feature ss01 { script latn; language DEU excludeDFLT; sub a by b; } ss01;".into(),
            "write `exclude_dflt`",
        ),
        (
            "languagesystem latn dflt; languagesystem latn DEU; feature ss01 { script latn; language DEU includeDFLT; sub a by b; } ss01;".into(),
            "write `include_dflt`",
        ),
        ("languagesystem latn dflt; languagesystem latn DEU; feature ss01 { script latn; language DEU exclude_dflt; sub a by b; } ss01;".into(), ""),
        ("table head { FontRevision 1.5; } head;".into(), "read as 1.500"),
        ("table head { FontRevision 1.05; } head;".into(), "read as 1.050"),
        ("table head { FontRevision 1.500; } head;".into(), ""),
        ("table head { FontRevision 1.0005; } head;".into(), "has 4 decimals"),
        // A break between classes that share a first glyph, written and made by the compiler.
        (format!("{PAIRS} feature kern {{ pos @L1 @R -10; subtable; pos @L2 @R -20; }} kern;"), "`b` of its first class"),
        (format!("{PAIRS} feature kern {{ pos @L1 @R -10; pos @L2 @R -20; }} kern;"), "`b` of its first class"),
        // A second class that does not fit starts a subtable the first class is already in.
        (format!("{PAIRS} @T = [d e]; feature kern {{ pos @L1 @R -10; pos @L1 @T -20; }} kern;"), "`a` of its first class"),
        (format!("{PAIRS} feature kern {{ pos @L1 @R -10; pos @L1 @S -20; pos @S @R -5; subtable; pos @R @S -5; }} kern;"), ""),
        (format!("{PAIRS} feature kern {{ pos a d -10; subtable; pos @L2 @R -20; }} kern;"), ""),
        // Another lookup starts afresh, also after a contextual rule.
        (format!("{PAIRS} feature kern {{ pos a' -5 d; pos @L1 @R -10; pos a' -5 e; pos @L2 @R -20; }} kern;"), ""),
        (format!("{PAIRS} feature kern {{ pos @L1 @R -10; lookupflag IgnoreMarks; pos @L2 @R -20; }} kern;"), ""),
        (format!("{PAIRS} lookup one {{ pos @L1 @R -10; }} one; lookup two {{ pos @L2 @R -20; }} two;"), ""),
    ];
    const WORDS: [&str; 5] = ["after a feature block", "is deprecated", "three decimal places", "may never apply", "never matches"];
    for (code, expected) in cases {
        let c = ok(&code);
        let advised: Vec<&str> = c.warnings.iter().map(|d| d.message.as_str()).filter(|m| WORDS.iter().any(|w| m.contains(w))).collect();
        if expected.is_empty() {
            assert!(advised.is_empty(), "{code}: {advised:?}");
        } else {
            assert_eq!(advised.len(), 1, "{code}: {advised:?}");
            assert!(advised[0].contains(expected), "{code}: {advised:?}");
        }
    }
}

#[test]
fn advice_is_placed_given_once_for_a_file_included_twice_and_kept_beside_errors() {
    let code = "include(rev.fea);\ninclude(rev.fea);\n";
    let mut files = files(code);
    let revision = "# revision\ntable head { FontRevision 1.5; } head;\n";
    files.insert("rev.fea", revision).unwrap();
    let c = run_files(&files).unwrap();
    let found: Vec<&Diagnostic> = c.warnings.iter().filter(|d| d.message.contains("three decimal places")).collect();
    assert_eq!(found.len(), 1, "{:?}", c.warnings);
    assert_eq!(found[0].file, "rev.fea");
    assert!(revision.get(found[0].span.clone()).is_some_and(|t| t.starts_with("FontRevision")), "{:?}", found[0]);
    let d = fails("table head { FontRevision 1.5; } head; feature ss01 { sub nosuch by b; } ss01;");
    assert!(d[0].is_error(), "errors come first: {d:?}");
    assert!(d.iter().any(|d| d.message.contains("three decimal places")), "{d:?}");
}

#[test]
fn rules_an_earlier_rule_covers_are_found() {
    let found = |code: &str| unreachable_rules(&CompileRequest::new(&files(code), &order()));
    let block = |rules: &str| format!("@V = [a e]; feature calt {{ {rules} }} calt;");
    let never = [
        "ignore sub a b'; sub a b' by c;",
        "sub b' by c; sub a b' by d;",
        "sub [b d]' @V by c; sub x b' a by z;",
        "sub b' c' by f; sub b' c' d by g;",
        "ignore sub @V b', d'; sub e d' by c;",
        "ignore pos a b'; pos a b' -10;",
        "sub a b' by c; subtable; sub a b' by d;",
    ];
    for rules in never {
        let d = found(&block(rules));
        assert_eq!(d.len(), 1, "{rules}: {d:?}");
        assert!(d[0].message.contains("never matches") && d[0].severity == Severity::Warning, "{d:?}");
    }
    let reachable = [
        "ignore sub a b'; sub b' by c;",
        "sub a b' by c; sub e b' by c;",
        "sub b' a by c; sub b' by d;",
        "sub [a b]' by c; sub [b d]' by e;",
        "sub b' c' by f; sub b' by g;",
        "ignore sub a b'; lookupflag IgnoreMarks; sub a b' by c;",
        "ignore sub a b'; sub c by d; sub a b' by c;",
        "ignore pos a b'; sub a b' by c;",
        "sub a by b; sub a by b;",
    ];
    for rules in reachable {
        assert_eq!(found(&block(rules)), [], "{rules}");
    }
    assert_eq!(found("feature calt { ignore sub a b'; } calt; feature liga { sub a b' by c; } liga;"), []);
    assert_eq!(found("feature calt { sub a b' by c"), [], "code that does not parse is the compiler's to report");
    // Notes only: the compile itself does not say them.
    assert!(!warns(&ok(&block("ignore sub a b'; sub a b' by c;")), "never matches"));
}

/// The flags of each lookup of a `GSUB` or `GPOS` table.
fn lookup_flags(bytes: &[u8]) -> Vec<usize> {
    let list = be16(bytes, 8);
    (0..be16(bytes, list)).map(|i| be16(bytes, list + be16(bytes, list + 2 + 2 * i) + 2)).collect()
}

// ------------------------------------------------------------------------------------------
// Code fea-rs 1.0.0 compiles in another way (`dialect.rs`)

#[test]
fn script_statements_follow_the_system_in_force() {
    let code = |body: &str| format!("languagesystem latn dflt; languagesystem latn DEU; feature ss01 {{ {body} }} ss01;");
    let flags = |body: &str| lookup_flags(ok(&code(body)).gsub.as_deref().unwrap());
    // A block starts in the first system by script and language, here latn/DEU: `script latn` goes to
    // latn/dflt and clears the flags. Where latn/dflt is in force from the start it keeps them.
    assert_eq!(flags("lookupflag IgnoreMarks; script latn; sub a by b;"), [0]);
    let only_default = ok("languagesystem latn dflt; feature ss01 { lookupflag IgnoreMarks; script latn; sub a by b; } ss01;");
    assert_eq!(lookup_flags(only_default.gsub.as_deref().unwrap()), [8]);
    assert_eq!(flags("lookupflag IgnoreMarks; script cyrl; sub a by b;"), [0]);
    // Naming it again ends the lookup and keeps the flags too.
    assert_eq!(flags("script latn; lookupflag IgnoreMarks; sub a by b; script latn; sub c by d;"), [8, 8]);
    // A language statement without a script is one of the script in force.
    let german = ok(&code("language DEU exclude_dflt; sub a by b;"));
    assert_eq!(langs(&german, b"ss01"), ["latn/DEU "]);
    // The first system is the first by script and language, in the order the files are included.
    let f = with_files(
        "include(systems.fea); feature ss01 { language dflt; sub a by b; } ss01;",
        &[("systems.fea", "languagesystem latn dflt; languagesystem cyrl dflt;")],
    );
    assert_eq!(langs(&run_files(&f).unwrap(), b"ss01"), ["cyrl/dflt"]);
}

/// A file included in a feature block compiles as its text at the include statement does.
#[test]
fn code_included_in_a_feature_block_is_part_of_the_block() {
    let flags = |c: &Compiled| lookup_flags(c.gsub.as_deref().unwrap());
    // What is before the include statement, in the file and behind the statement.
    let cases = [
        // `latn` is in force from the start, so the flags stay; `cyrl` clears them.
        ("lookupflag IgnoreMarks;", "script latn; sub a by b;", "sub c by d;"),
        ("lookupflag IgnoreMarks;", "script cyrl; sub a by b;", "sub c by d;"),
        ("script latn; lookupflag IgnoreMarks; sub a by b;", "script latn;", "sub c by d;"),
        ("script cyrl; lookupflag IgnoreMarks;", "sub a by b;", "script cyrl; sub c by d;"),
        // Flags and systems set in the file hold behind it.
        ("sub a by b;", "lookupflag IgnoreMarks;", "script latn; sub c by d;"),
        ("sub a by b;", "script cyrl; lookupflag IgnoreMarks;", "script cyrl; sub c by d;"),
        // Languages: the script in force, the default lookups before the file, one named again.
        ("lookupflag IgnoreMarks;", "language DEU exclude_dflt; sub a by b;", "sub c by d;"),
        ("sub a by b;", "language DEU; sub c by d;", "sub e by f;"),
        ("script latn; sub a by b;", "language DEU FRA; sub c by d;", "language TRK; sub e by f;"),
        ("script latn; language TRK; sub a by b;", "script latn; sub c by d;", "language TRK; sub e by f;"),
        ("sub a by b; language DEU;", "sub c by d;", "language DEU exclude_dflt; sub e by f;"),
        // In-line rules that clash, either one in the file, and with a class of the file.
        ("sub x a' by b;", "sub y [d a]' by c;", ""),
        ("", "sub x a' by b;", "sub y [d a]' by c;"),
        ("@T = [e f]; sub x a' by b;", "@T = [d a];", "sub y @T' by c;"),
        ("sub x a' from [b c];", "sub y [d a]' by f e;", ""),
        // A lookup block of the file that goes on behind a script statement.
        ("lookupflag IgnoreMarks;", "lookup L { sub a by b; script cyrl; sub c by d; } L;", "sub e by f;"),
    ];
    for (before, included, behind) in cases {
        let code = |middle: &str| format!("languagesystem latn dflt; feature ss01 {{ {before} {middle} {behind} }} ss01;");
        let written = ok(&code(included));
        let nested = format!("include(inner.fea); # {included}");
        for others in [&[("rule.fea", included)][..], &[("rule.fea", nested.as_str()), ("inner.fea", included)][..]] {
            let c = run_files(&with_files(&code("include(rule.fea);"), others)).unwrap_or_else(|d| panic!("{}: {d:#?}", code(included)));
            assert_eq!(flags(&c), flags(&written), "{}", code(included));
            assert_eq!(c.gsub, written.gsub, "{}", code(included));
        }
    }
    // The same file in two blocks takes the script and flags of each.
    let twice = "languagesystem latn dflt; feature ss01 { lookupflag IgnoreMarks; include(rule.fea); } ss01; feature ss02 { script cyrl; include(rule.fea); } ss02;";
    let c = run_files(&with_files(twice, &[("rule.fea", "script latn; sub a by b;")])).unwrap();
    assert_eq!(flags(&c), [8, 0]);
}

#[test]
fn includes_in_a_feature_block_keep_the_limits() {
    let chain = |length: usize| {
        let mut f = files("feature ss01 { include(f1.fea); } ss01;");
        for i in 1..length {
            f.insert(&format!("f{i}.fea"), &format!("include(f{}.fea);", i + 1)).unwrap();
        }
        f.insert(&format!("f{length}.fea"), "sub a by b;").unwrap();
        run_files(&f)
    };
    // The root file is one of the 50.
    assert_eq!(gsub(&chain(49).unwrap()), [1]);
    let d = chain(50).unwrap_err();
    assert!(d.iter().any(|d| d.message.contains("nested at most 50 deep")), "{d:#?}");
    let mut f = files("feature ss01 { include(l0.fea); } ss01;");
    for i in 0..40 {
        f.insert(&format!("l{i}.fea"), &format!("include(l{0}.fea); include(l{0}.fea);\n", i + 1)).unwrap();
    }
    f.insert("l40.fea", "sub a by b;").unwrap();
    let d = run_files(&f).unwrap_err();
    assert!(d.iter().any(|d| d.message.contains("comes to more than")), "{d:#?}");
}

#[test]
fn a_language_statement_names_several_languages() {
    let c = ok("feature locl { script latn; language DEU FRA DEU exclude_dflt required; sub a by b; language TRK; sub c by d; } locl;");
    assert_eq!(gsub(&c), [1, 1]);
    assert_eq!(count(c.gsub.as_deref().unwrap(), b"DEU "), 1);
    assert_eq!(count(c.gsub.as_deref().unwrap(), b"FRA "), 1);
    assert_eq!(feature(&c, b"locl").unwrap().lookups, 1);
    // Beside the script's default lookups, those before any script statement included, declared or not.
    let two = |body: &str| -> Vec<String> {
        let c = ok(&format!("languagesystem latn dflt; languagesystem latn DEU; feature ss01 {{ {body} language DEU FRA; sub c by d; }} ss01;"));
        c.features.iter().filter(|f| f.lookups == 2).flat_map(|f| f.language_systems.iter().map(|(_, l)| l.to_string())).collect()
    };
    assert_eq!(two("script latn; sub a by b;"), ["DEU ", "FRA "]);
    assert_eq!(two("sub a by b; script latn;"), ["DEU ", "FRA "]);
    // A language named again has the default lookups added in between.
    let c = ok("feature ss01 { script latn; language TRK; sub a by b; script latn; sub c by d; language TRK; sub e by f; } ss01;");
    let turkish = c.features.iter().find(|f| f.language_systems.iter().any(|(_, l)| l == "TRK ")).unwrap();
    assert_eq!(turkish.lookups, 3);
    fails_with("feature ss01 { language DEU dflt; sub a by b; } ss01;", "stands alone");
    // A statement that runs into the next one lacks its semicolon.
    fails_with("feature ss01 { language DEU sub a by b; } ss01;", "';'");
}

/// Which default lookups a language takes, as feaLib has it (checked with its commit 9d3adb44).
#[test]
fn a_language_takes_the_default_lookups_of_its_script() {
    // How many lookups `ss01` lists for a language.
    let listed = |systems: &str, body: &str, language: &str| {
        let c = ok(&format!("{systems} feature ss01 {{ {body} }} ss01;"));
        let has = |f: &&FeatureSummary| f.language_systems.iter().any(|(_, l)| l.to_string().trim_end() == language);
        c.features.iter().find(has).map_or(0, |f| f.lookups)
    };
    let (latin, both) = ("languagesystem latn dflt;", "languagesystem latn dflt; languagesystem latn DEU;");
    // The rules before it, whether the language is declared or not and without a script statement too.
    for systems in ["", latin, both] {
        assert_eq!(listed(systems, "sub a by b; language DEU; sub c by d;", "DEU"), 2, "{systems}");
        assert_eq!(listed(systems, "sub a by b; language DEU; sub c by d;", "dflt"), 1, "{systems}");
    }
    assert_eq!(listed(latin, "sub a by b; script latn; language DEU;", "DEU"), 1);
    // Not those of a default language that is not declared, nor what is left out.
    assert_eq!(listed("languagesystem DFLT dflt;", "sub a by b; script latn; language DEU; sub c by d;", "DEU"), 1);
    assert_eq!(listed(latin, "sub a by b; language DEU exclude_dflt; sub c by d;", "DEU"), 1);
    // `exclude_dflt` takes out what an earlier statement took; a later statement takes it again.
    assert_eq!(listed(both, "sub a by b; script latn; sub b by c; language DEU; sub c by d; language DEU exclude_dflt; sub d by e;", "DEU"), 2);
    assert_eq!(listed(both, "sub a by b; language DEU; sub c by d; language DEU exclude_dflt; sub d by e;", "DEU"), 2);
    assert_eq!(listed(latin, "sub a by b; language DEU exclude_dflt; sub c by d; language DEU; sub d by e;", "DEU"), 3);
    // Of several blocks of a feature, those before it in its own.
    let blocks = ok(&format!(
        "{latin} feature ss01 {{ sub a by b; }} ss01; feature ss01 {{ sub b by c; language DEU; sub c by d; }} ss01; feature ss01 {{ sub d by e; }} ss01;"
    ));
    let mut lists: Vec<_> = blocks.features.iter().map(|f| (f.language_systems.clone(), f.lookups)).collect();
    lists.sort();
    let latn = |language: &[u8; 4]| vec![(Tag::new(b"latn"), Tag::new(language))];
    assert_eq!(lists, [(latn(b"DEU "), 2), (latn(b"dflt"), 3)]);
    // The language system declared for it is not the font's.
    let first =
        first_pass(&CompileRequest::new(&files(&format!("{latin} feature ss01 {{ sub a by b; language DEU; sub c by d; }} ss01;")), &order()));
    assert_eq!(first.unwrap().language_systems, [(Tag::new(b"latn"), Tag::new(b"dflt"))]);
}

#[test]
fn a_lookup_block_goes_on_behind_a_script_statement() {
    let systems = "languagesystem DFLT dflt; languagesystem cyrl dflt;";
    let applied = "feature ss02 { lookup L; } ss02;";
    // The rules behind the statement are a lookup of their own, which has the name.
    let c = ok(&format!("{systems} feature ss01 {{ lookup L {{ sub a by b; script cyrl; sub c by d; }} L; }} ss01; {applied}"));
    assert_eq!(gsub(&c), [1, 1]);
    let written = "feature ss01 { lookup K { sub a by b; } K; script cyrl; lookup L { sub c by d; } L; } ss01;";
    assert_eq!(c.gsub, ok(&format!("{systems} {written} {applied}")).gsub);
    // Without rules behind it, or before it, there is one lookup.
    for body in ["sub a by b; script cyrl;", "script cyrl; sub a by b;"] {
        let c = ok(&format!("{systems} feature ss01 {{ lookup mark useExtension {{ {body} }} mark; }} ss01; feature ss02 {{ lookup mark; }} ss02;"));
        assert_eq!(gsub(&c), [101], "{body}");
        assert!(feature(&c, b"ss02").is_some(), "{body}");
    }
    // The rule behind such a block is not taken for one of it.
    let f = files(
        "feature ss01 { lookup L useExtension { sub a by b; script cyrl; } L; sub c by d; lookup K useExtension { } K; sub e from [a b]; } ss01;",
    );
    let c = compile(&CompileRequest { debug_lookups: true, ..CompileRequest::new(&f, &order()) }).unwrap();
    assert_eq!(gsub(&c), [101, 1, 3]);
    let names: Vec<_> = c.lookup_debug.unwrap().gsub.into_iter().take(2).map(|origin| origin.name).collect();
    assert_eq!(names, [Some("L".to_string()), None]);
}

#[test]
fn rules_in_extension_lookups_count_for_aalt_and_gdef() {
    let c = ok("feature aalt { feature calt; } aalt; lookup L useExtension { sub x a' by b; } L; feature calt { lookup L; } calt;");
    assert_eq!(gsub(&c), [1, 106, 101]);
    let mark = |keyword: &str| {
        ok(&format!(
            "markClass acute <anchor 0 500> @TOP; lookup M {keyword} {{ pos base a <anchor 250 450> mark @TOP; }} M; feature mark {{ lookup M; }} mark;"
        ))
        .gdef
    };
    assert_eq!(mark("useExtension"), mark(""));
}

#[test]
fn in_line_substitutions_are_the_rules_own() {
    // The second rule's `a b` cannot share a lookup with the first rule's.
    let c = ok("feature liga { sub x a' b' by c; sub a' [b d]' by e; } liga;");
    assert_eq!(gsub(&c), [6, 4, 4]);
    let c = ok("@T = [f a h]; lookup L { sub b a' by c; sub x @T' d by e; sub y h' by e; } L; feature calt { lookup L; } calt;");
    assert_eq!(gsub(&c), [6, 1, 1]);
    assert_eq!(gsub(&ok("feature calt { sub x a' by b c; sub y [a d]' by e f; } calt;")), [6, 2, 2]);
    // Without a clash they share it.
    assert_eq!(gsub(&ok("feature calt { sub x a' by b c; sub y [d e]' by e f; } calt;")), [6, 2]);
    // Without a conflict one rule and one lookup do.
    assert_eq!(gsub(&ok("feature calt { sub b a' by e; sub x [f a h]' d by e; } calt;")), [6, 1]);
    // Alternates and reverse substitutions without context.
    assert_eq!(gsub(&ok("feature calt { sub x a' from [a.alt a.alt2]; sub b' x from [c d]; } calt;")), [6, 3]);
    assert_eq!(gsub(&ok("feature calt { sub x a' from [a.alt a.alt2]; sub x b' by c d; } calt;")), [6, 3, 2]);
    fails("feature calt { sub x [a b]' from [c d]; } calt;");
    assert_eq!(gsub(&ok("feature ss01 { rsub a by b; } ss01;")), [8]);
    // A class of one glyph replaces a glyph.
    assert_eq!(ok("@B = [b]; feature ss01 { sub a by @B; sub c by [d]; } ss01;").gsub, ok("feature ss01 { sub a by b; sub c by d; } ss01;").gsub);
}

/// Rules that clash though something stands between them, each beside the code written for fea-rs by
/// hand: `by [c c]`, of which it reads every pair, or `subtable;`, behind which it begins new lookups.
#[test]
fn in_line_rules_clash_across_statements_that_keep_the_lookup() {
    // The rule before, the rule of a class (`{}`), and how the second is written; the class is `a` and
    // another glyph, `d`, of which the earlier rule makes nothing.
    let rules = [
        ("sub x a' by b;", "sub y {}' by c;", "sub y {}' by [c c];"),
        ("sub x h' a' by b;", "sub y h' {}' by c;", "subtable; sub y h' {}' by c;"),
        ("sub x a' by e f;", "sub y {}' by f e;", "subtable; sub y {}' by f e;"),
        ("sub x a' from [b c];", "sub y {}' by f e;", "subtable; sub y {}' by f e;"),
    ];
    let others = [("class.fea", "@U = [i j];"), ("rule.fea", "sub z i' by j;")];
    let compiled = |code: &str| run_files(&with_files(code, &others)).unwrap_or_else(|d| panic!("{code}: {d:#?}")).gsub;
    let feature = |body: &str| format!("lookup K {{ sub k by l; }} K; feature calt {{ {body} }} calt;");
    for (first, second, by_hand) in rules {
        for between in ["", "lookupflag 0;", "lookupflag IgnoreMarks;", "include(class.fea);", "include(rule.fea);", "lookup K;"] {
            let code = |second: &str| feature(&format!("{first} {between} {}", second.replace("{}", "[d a]")));
            assert_eq!(compiled(&code(second)), compiled(&code(by_hand)), "{}", code(second));
        }
        // The class is the one defined last before the rule, wherever others of its name are.
        let elsewhere = |second: &str| {
            let second = second.replace("{}", "@T");
            format!("feature ss02 {{ @T = [e f]; sub @T a' by c; }} ss02; feature ss01 {{ @T = [d a]; {first} {second} }} ss01; @T = [g h];")
        };
        assert_eq!(compiled(&elsewhere(second)), compiled(&elsewhere(by_hand)), "{}", elsewhere(second));
        let within = |second: &str| feature(&format!("@T = [e a]; @T = [d @T]; @T = [d a]; {first} {} @T = [g h];", second.replace("{}", "@T")));
        assert_eq!(compiled(&within(second)), compiled(&within(by_hand)), "{}", within(second));
    }
    // Without the class, the lookups are as many as the rules need.
    assert_eq!(gsub(&ok("feature calt { sub x a' by b; lookupflag 0; sub y [d a]' by c; } calt;")), [6, 1, 1]);
}

#[test]
fn the_default_lookups_each_language_takes_are_counted() {
    // 100 lookups for each of 100 languages: 10,000 entries of a list from 2 kB of code.
    let lookups = "lookup A; ".repeat(100);
    let languages: String = (0..100).map(|i| format!("language L{i:02}; ")).collect();
    let code = format!("lookup A {{ sub a by b; }} A; feature ss01 {{ script latn; {lookups} {languages} }} ss01;");
    let limited = |room: usize| {
        let limits = Limits { text_bytes: code.len() + room, ..Limits::default() };
        compile(&CompileRequest { limits, ..CompileRequest::new(&files(&code), &order()) })
    };
    let d = limited(100_000).expect_err("too many");
    assert!(d.iter().any(|d| d.message.contains("grows too large")), "{d:#?}");
    assert!(limited(200_000).is_ok());
}

#[test]
fn rotating_alternates_of_large_classes_stay_one_rule_each() {
    // Eight rules that each turn a class of 500 glyphs into another, between four classes: 24,000
    // glyphs in all. A rule for each glyph would read the classes around it 500 times.
    let glyph = |set: usize, i: usize| format!("s{set}.{i}");
    let names = std::iter::once(".notdef".to_string()).chain((0..9).flat_map(|set| (0..500).map(move |i| glyph(set, i))));
    let order = GlyphOrder::new(names.collect()).unwrap();
    let class = |set: usize| format!("@S{set} = [{}];", (0..500).map(|i| glyph(set, i)).collect::<Vec<_>>().join(" "));
    let rule = |set: usize| format!("sub @S{set} @S1 @S0' @S2 @S3 by @S{set};");
    let code =
        format!("{} feature calt {{ {} }} calt;", (0..9).map(class).collect::<Vec<_>>().join("\n"), (1..9).map(rule).collect::<Vec<_>>().join("\n"));
    let files = files(&code);
    let request = CompileRequest { limits: Limits { class_members: 40_000, ..Limits::WASM }, ..CompileRequest::new(&files, &order) };
    let c = compile(&request).unwrap_or_else(|d| panic!("{d:#?}"));
    assert_eq!(gsub(&c), [6, 1, 1, 1, 1, 1, 1, 1, 1]);
}

#[test]
fn what_is_written_for_the_compiler_counts_against_the_size_of_the_code() {
    let cases = [
        // A class as long as its target, alternates, one glyph for a class of one.
        ("feature calt { sub b a' by c; sub x [f a h]' d by e; } calt;", 10),
        ("feature calt { sub x a' from [b c d]; } calt;", 10),
        ("feature ss01 { sub a by [b]; } ss01;", 2),
        // New in-line lookups.
        ("feature liga { sub x a' b' by c; sub a' [b d]' by e; } liga;", 5),
        // Each language of a statement, and lists of the lookups they take.
        ("feature locl { script latn; language DEU FRA TRK; sub a by b; } locl;", 150),
        ("feature locl { script latn; sub a by b; sub c d by e; sub f by g h; language DEU FRA TRK; sub a by b; } locl;", 450),
        // A script statement, the flags in force, the parts of a lookup block, a declared system.
        ("languagesystem latn dflt; feature ss01 { lookupflag IgnoreMarks; language DEU; sub a by b; } ss01;", 20),
        ("feature ss01 { lookup L { sub a by b; script cyrl; sub c by d; } L; } ss01;", 60),
        ("languagesystem latn dflt; feature ss01 { sub a by b; language DEU; sub c by d; } ss01;", 150),
    ];
    for (code, room) in cases {
        let limited = |room: usize| {
            let limits = Limits { text_bytes: code.len() + room, ..Limits::default() };
            compile(&CompileRequest { limits, ..CompileRequest::new(&files(code), &order()) })
        };
        let d = limited(room).expect_err(code);
        assert!(d.iter().any(|d| d.message.contains("grows too large")), "{code}: {d:#?}");
        limited(10_000).unwrap_or_else(|d| panic!("{code}: {d:#?}"));
    }
}

#[test]
fn code_cut_short_is_no_trouble_to_rewrite() {
    let whole = "languagesystem latn dflt; @A = [a - c @A]; feature locl { lookup mark useExtension { script latn; language DEU FRA; \
        sub x [a b]' by @A; sub a' from [b c]; rsub [a b] by [c]; } mark; # Automatic Code\n } locl;";
    for end in 0..whole.len() {
        let (head, tail) = whole.split_at(end);
        let _ = run(head);
        let _ = run(tail);
    }
}

/// Values stated in several files count in the order their includes put them, whatever the files are
/// called: a file that includes shared values can change them behind the include, and not before it.
#[test]
fn lifted_values_follow_the_include_order() {
    let table = |rise: i32, advance: i32| {
        format!("table hhea {{ CaretSlopeRise {rise}; }} hhea;\ntable vmtx {{ VertAdvanceY a {advance}; }} vmtx;\nanon t{rise} {{\nx\n}} t{rise};\n")
    };
    for shared in ["a.fea", "z.fea"] {
        let include = format!("include({shared});\n");
        for (root, last) in [(format!("{}{include}", table(1, 100)), 2), (format!("{include}{}", table(1, 100)), 1)] {
            let c = run_files(&with_files(&root, &[(shared, &table(2, 200))])).unwrap_or_else(|d| panic!("{d:#?}"));
            assert_eq!(c.hhea.caret_slope_rise, Some(last), "{shared}: {root}");
            assert_eq!(c.vmtx.advances, BTreeMap::from([(gid("a"), Metric::fixed(if last == 1 { 100 } else { 200 }))]), "{shared}: {root}");
            let tags: Vec<&str> = c.anonymous.iter().map(|b| b.tag.as_str()).collect();
            assert_eq!(tags, if last == 1 { ["t2", "t1"] } else { ["t1", "t2"] }, "{shared}: {root}");
        }
    }
    // Two files side by side, and one included twice: the last include counts.
    let c = run_files(&with_files("include(z.fea);\ninclude(a.fea);\n", &[("a.fea", &table(1, 100)), ("z.fea", &table(2, 200))])).unwrap();
    assert_eq!(c.hhea.caret_slope_rise, Some(1));
}
