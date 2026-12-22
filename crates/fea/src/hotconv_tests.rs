//! Diagnostics of feature files, against the tests of AFDKO's `addfeatures` (P12.tests.11): code
//! the specification forbids gives an error where the mistake is, valid code compiles, rules
//! that contradict each other are reported, and layout data larger than a 16-bit offset reaches
//! is still written whole.
//!
//! The cases follow AFDKO `tests/addfeatures_test.py` and the files of
//! `tests/addfeatures_data/input` (`spec`, `bug313`, `bug731`, `bug1017`) at commit 21f20b68,
//! Apache License 2.0, Copyright 2014-2021 Adobe. The files are read from `corpus/afdko`; the
//! tests that need them are skipped without it. AFDKO checks only that it refuses the `.bad`
//! files; the line each mistake is on ([`BAD`]) is read off the file.
//!
//! The tests over files list every difference in one failure. A difference that is meant has a
//! row, with its reason, in the test's list of accepted ones, and a row that no longer applies
//! fails the test too.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};

use read_fonts::tables::gpos::{Gpos, PairPos, PositionSubtables};
use read_fonts::tables::gsub::{Gsub, SingleSubst, SubstitutionSubtables};
use read_fonts::{FontData, FontRead};

use crate::*;

fn corpus() -> Option<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/afdko/tests/addfeatures_data/input");
    if dir.is_dir() {
        return Some(dir);
    }
    eprintln!("corpus/afdko absent: skipped");
    None
}

fn names(list: Vec<String>) -> GlyphOrder {
    GlyphOrder::new(list).unwrap()
}

/// `.notdef`, then `count` glyphs named by `prefix` and a number from 0.
fn numbered(prefix: &str, count: usize) -> GlyphOrder {
    names(std::iter::once(".notdef".to_string()).chain((0..count).map(|i| format!("{prefix}{i}"))).collect())
}

/// The glyphs of `spec/font.cff`.
fn spec_order() -> GlyphOrder {
    const OTHERS: &str = ".notdef space slash fraction semicolon period comma ampersand quotedblleft quotedblright quoteleft quoteright \
        onequarter onehalf threequarters onesuperior twosuperior threesuperior ordfeminine ordmasculine A.alt1 A.alt2 A.alt3 B.alt1 B.alt2 B.alt3 \
        C.alt1 C.alt2 C.alt3 a.alt1 a.alt2 a.alt3 a.end b.alt c.mid d.alt d.mid e.begin e.mid e.end m.begin n.end s.end z.end Eng Eng.alt1 Eng.alt2 \
        Eng.alt3 f_l c_h c_k c_s c_t f_f f_f_i f_f_l f_i o_f_f_i s_t f_i.begin a_n_d T_h T_h.swash germandbls ydieresis yacute breve grave acute \
        dieresis macron circumflex cedilla umlaut ogonek caron damma hamza sukun kasratan lam_meem_jeem noon.final noon.initial by feature lookup \
        sub table A.1234 A.5678 -A NameMe.215";
    const DIGITS: &str = "zero one two three four five six seven eight nine";
    let mut list: Vec<String> = OTHERS.split_whitespace().map(String::from).collect();
    list.extend(DIGITS.split_whitespace().flat_map(|d| [d.to_string(), format!("{d}.oldstyle")]));
    list.extend(('A'..='Z').flat_map(|c| [c.to_string(), format!("{c}.sc"), format!("{c}.swash"), c.to_ascii_lowercase().to_string()]));
    names(list)
}

/// The glyphs of `spec/fontcid.cff`, by the names other tools give CIDs.
fn cid_order() -> GlyphOrder {
    names(std::iter::once(".notdef".to_string()).chain((1..=213).map(|cid| format!("cid{cid:05}"))).collect())
}

fn compile_file(path: &Path, order: &GlyphOrder) -> Result<Compiled, Vec<Diagnostic>> {
    let text = std::fs::read_to_string(path).unwrap();
    let name = path.file_name().unwrap().to_str().unwrap();
    let files = VirtualFiles::new(name, &text).unwrap().with_include_dir(path.parent().unwrap().to_path_buf());
    let result = catch_unwind(AssertUnwindSafe(|| compile(&CompileRequest::new(&files, order))));
    result.unwrap_or_else(|_| Err(vec![Diagnostic::request(Severity::Error, "PANIC")]))
}

/// The line a message is on, from 1; `None` for a message about the request as a whole.
fn line_of(text: &str, d: &Diagnostic) -> Option<usize> {
    (!d.file.is_empty()).then(|| 1 + text.bytes().take(d.span.start).filter(|b| *b == b'\n').count())
}

/// The names of the files in `dir` that end in `end`, without it, sorted.
fn stems(dir: &Path, end: &str) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .filter_map(|e| e.file_name().to_str().and_then(|n| n.strip_suffix(end)).map(String::from))
        .collect();
    out.sort();
    out
}

/// Fails with each finding (a file and what happened to it) that has no row in `accepted`, and
/// each row that matches no finding.
fn report(what: &str, found: &[(String, String)], accepted: &[(&str, &str, &str)]) {
    let mut lines = Vec::new();
    for (file, outcome) in found {
        if !accepted.iter().any(|(f, start, _)| f == file && outcome.starts_with(start)) {
            lines.push(format!("{file}: {outcome}"));
        }
    }
    for (file, start, why) in accepted {
        if !found.iter().any(|(f, outcome)| f == file && outcome.starts_with(start)) {
            lines.push(format!("{file}: no longer `{start}` ({why}): take its row out"));
        }
    }
    assert!(lines.is_empty(), "{what}: {} differences\n{}", lines.len(), lines.join("\n"));
}

// ------------------------------------------------------------------------------------------
// The specification's files

/// The files of `spec` that hold a mistake, each with the line it is on.
#[rustfmt::skip]
const BAD: &[(&str, usize)] = &[
    ("2-1", 5), ("2-2", 5), ("2-3", 9), ("2-4", 3), ("2-5", 2), ("2eii-1", 3), ("2eii-2", 3), ("2ev-2", 3), ("2ev-3", 7), ("2ev-5", 2),
    ("2evii-1", 4), ("2evii-2", 5), ("2eviii-2", 3), ("2eviii-3", 6), ("2fi-1", 3), ("2fi-2", 3), ("2fii-1.cid", 3), ("2fii-2", 3), ("2gi-2", 3),
    ("2gi-3", 3), ("2gi-4", 3), ("2gi-5", 3), ("2gi-7.cid", 3), ("2gi-9", 2), ("2gii-2", 6), ("2gii-3", 4), ("2gii-4", 5), ("3-1", 1), ("4a-1", 4),
    ("4a-2", 7), ("4a-3", 3), ("4bi-1", 6), ("4bii-10", 6), ("4bii-11", 6), ("4bii-12", 4), ("4bii-4", 3), ("4bii-5", 3), ("4bii-6", 3),
    ("4bii-7", 3), ("4bii-8", 5), ("4bii-9", 6), ("4c-1", 4), ("4d-1", 100), ("4d-3", 5), ("4d-4", 5), ("4d-5", 3), ("4d-6", 3), ("4d-7", 5),
    ("4d-9", 5), ("4e-1", 4), ("4e-10", 32770), ("4e-11", 3), ("4e-2", 4), ("4e-3", 7), ("4e-4", 3), ("4e-5", 3), ("4e-6", 6), ("4e-7", 7),
    ("4e-8", 4), ("4e-9", 2), ("4f-1", 3), ("4g-1", 4), ("4g-2", 4), ("5-1", 3), ("5a-1", 4), ("5c-1", 4), ("5c-2", 3), ("5c-3", 4), ("5d-1", 4),
    ("5f-1", 4), ("5f-10", 8), ("5f-2", 4), ("5f-3", 4), ("5f-4", 8), ("5f-5", 8), ("5f-6", 4), ("5f-7", 4), ("5f-8", 3), ("5f-9", 4), ("5h-1", 4),
    ("5h-3", 4), ("5h-4", 4), ("5h-5", 3), ("6-1", 3), ("6-2", 3), ("6-3", 3), ("6bii-1", 6), ("6c-1", 8), ("6c-2", 6), ("6d-1", 7), ("6d-2", 4),
    ("6h-1", 8), ("6h-2", 8), ("6h-3", 3), ("6h-4", 4), ("6hiv-1", 5), ("6hiv-2", 5), ("6hv-1", 4), ("6hv-2", 4), ("6hv-3", 5), ("6hvi-2", 4),
    ("6hvi-4", 3), ("8a-1", 2), ("8a-10", 3), ("8a-3", 7), ("8a-8", 3), ("8b-1", 4), ("8b-10", 3), ("8b-11", 3), ("8b-12", 3), ("8b-2", 4),
    ("8b-3", 3), ("8b-4", 3), ("8b-5", 3), ("8b-6", 3), ("8b-7", 3), ("8b-8", 3), ("8b-9", 3), ("8c-1", 4), ("8c-2", 4), ("8c-3", 4), ("8c-4", 4),
    ("8d-1", 6), ("8d-10", 5), ("8d-11", 5), ("8d-12", 5), ("8d-2", 10), ("8d-3", 14), ("8d-4", 4), ("8d-5", 4), ("8d-6", 4), ("8d-7", 4),
    ("8d-8", 4), ("8d-9", 5), ("9-1", 7), ("9-2", 2), ("9a-2", 4), ("9a-3", 3), ("9a-5", 6), ("9b-1", 4), ("9b-2", 4), ("9c-1", 3), ("9d-1", 2),
    ("9e-1", 3), ("9e-10", 3), ("9e-11", 3), ("9e-13", 3), ("9e-15", 2), ("9e-2", 3), ("9e-3", 3), ("9e-4", 3), ("9e-5", 3), ("9e-6", 3),
    ("9e-7", 3), ("9e-8", 3), ("9e-9", 3), ("9f-1", 3), ("9f-11", 3), ("9f-12", 3), ("9f-17", 3), ("9f-2", 3), ("9f-4", 3), ("9f-5", 3), ("9f-8", 4),
    ("9g-1", 2), ("9h-2", 6), ("9h-3", 7), ("9h-4", 6), ("9i-10", 7), ("9i-11", 7), ("9i-12", 4), ("9i-13", 11), ("9i-14", 6), ("9i-15", 7),
    ("9i-16", 9), ("9i-17", 9), ("9i-18", 10), ("9i-19", 2), ("9i-23", 7), ("9i-24", 7), ("9i-7", 6), ("9i-8", 3), ("9i-9", 3),
];

const REPEATED_SYSTEM: &str = "naming a script or language again adds rules to it, as feaLib and fea-rs read it";

/// The mistakes that are not reported as an error on their line.
const BAD_ACCEPTED: &[(&str, &str, &str)] = &[
    ("2ev-2", "warning", "the later value record of a name counts"),
    ("2gi-9", "error on line 5", "members a range names and the font lacks are left out (row fea.glyphRange.missingMembers); here none is left"),
    ("4bii-10", "nothing", REPEATED_SYSTEM),
    ("4bii-11", "nothing", REPEATED_SYSTEM),
    ("4bii-8", "nothing", REPEATED_SYSTEM),
    ("4bii-9", "nothing", REPEATED_SYSTEM),
    ("4d-1", "nothing", "a lookup flag has room for 255 mark attachment classes; the limit of 15 is AFDKO's"),
    ("4e-10", "nothing", "a table holds 65,535 lookups; the limit of 8,192 is AFDKO's"),
    ("5f-3", "nothing", "a contextual rule without an action ends the lookup there, as `ignore` does; feaLib and fea-rs read it so"),
    ("8a-1", "nothing", "extension lookups are used where they are needed, whatever the keyword says"),
    ("8d-1", "warning", "the first of two name groups counts"),
    ("8d-2", "warning", "the first of two name groups counts"),
    ("8d-3", "warning", "the first of two name groups counts"),
    ("9-1", "warning", "the later of two blocks for a table counts"),
    ("9a-5", "warning", "the first of two tag lists counts"),
    ("9e-15", "nothing", "a Macintosh name may be written in UTF-8; it is encoded in Mac Roman"),
    ("9h-2", "warning", "the later value of a glyph counts"),
    ("9h-3", "warning", "the later value of a glyph counts"),
];

#[test]
fn each_mistake_in_the_specification_files_is_an_error_on_its_line() {
    let Some(dir) = corpus().map(|d| d.join("spec")) else { return };
    let (order, cids) = (spec_order(), cid_order());
    let files = stems(&dir, ".bad.fea");
    let listed: Vec<&str> = BAD.iter().map(|(f, _)| *f).collect();
    let unlisted: Vec<&String> = files.iter().filter(|f| !listed.contains(&f.as_str())).collect();
    assert!(unlisted.is_empty() && files.len() == BAD.len(), "BAD has {} files of {}; it lacks {unlisted:?}", BAD.len(), files.len());
    let mut found = Vec::new();
    for (file, line) in BAD {
        let path = dir.join(format!("{file}.bad.fea"));
        let text = std::fs::read_to_string(&path).unwrap();
        let result = compile_file(&path, if file.ends_with(".cid") { &cids } else { &order });
        let failed = result.is_err();
        let messages = result.map_or_else(|d| d, |c| c.warnings);
        let on_line = |error: bool| messages.iter().any(|d| d.is_error() == error && line_of(&text, d) == Some(*line));
        let internal = messages.iter().find(|d| d.message.contains("please report") || d.message == "PANIC");
        let outcome = if let Some(d) = internal {
            format!("fails inside the compiler: {}", d.message)
        } else if failed && on_line(true) {
            continue;
        } else if failed {
            let first = messages.iter().find(|d| d.is_error()).expect("a failed compile has an error");
            let place = line_of(&text, first).map_or("no line".to_string(), |l| format!("line {l}"));
            format!("error on {place}, not {line}: {}", first.message)
        } else if on_line(false) {
            format!("warning on line {line}")
        } else {
            format!("nothing on line {line}: {}", text.lines().nth(line - 1).unwrap_or_default().trim())
        };
        found.push((file.to_string(), outcome));
    }
    report("mistakes", &found, BAD_ACCEPTED);
}

const CID: &str = "glyph orders are by name, so a CID never names a glyph (row fea.cid)";

/// The valid files that do not compile.
const VALID_ACCEPTED: &[(&str, &str, &str)] = &[
    ("2ev-1.cid", "CID not in font", CID),
    ("2gi-6.cid", "CID not in font", CID),
    ("2gi-8.cid", "Range member", CID),
    ("4d-2", "duplicate value in lookupflag", "AFDKO reads a repeated flag once; feaLib and fea-rs refuse it"),
    ("5h-2", "'ignore' keyword must be followed by", "`ignore rsub` is AFDKO's alone; feaLib and fea-rs refuse it"),
    (
        "8a-7",
        "only Single and Alternate rules",
        "AFDKO leaves the other rules of `aalt` out; the specification forbids them (row fea.aalt.restrictions)",
    ),
    ("9f-3", "expected value in unicode character range", "AFDKO leaves the 129th number of a list out, and refuses the same number alone"),
    ("9f-6", "not a valid code page", "AFDKO leaves the numbers after the 63rd out, and refuses the same numbers alone"),
    ("9f-9", "Expected OS/2 table keyword", "`fsType` is an older spelling of FSType (row fea.table.os2.fsType)"),
    ("9i-2", "ElidedFallbackNameID 2 must name a record", "the code is compiled without the font's own names"),
];

#[test]
fn the_valid_specification_files_compile() {
    let Some(dir) = corpus().map(|d| d.join("spec")) else { return };
    let (order, cids) = (spec_order(), cid_order());
    let files: Vec<String> = stems(&dir, ".fea").into_iter().filter(|f| !f.ends_with(".bad")).collect();
    assert!(files.len() >= 59, "only {} valid files", files.len());
    let mut found = Vec::new();
    for file in files {
        if let Err(d) = compile_file(&dir.join(format!("{file}.fea")), if file.ends_with(".cid") { &cids } else { &order }) {
            let first = d.iter().find(|d| d.is_error()).map_or("no error", |d| d.message.as_str());
            found.push((file, first.to_string()));
        }
    }
    report("valid files", &found, VALID_ACCEPTED);
}

// ------------------------------------------------------------------------------------------
// AFDKO's files of conflicting rules and offset overflows

/// The messages AFDKO's test expects of a `bug313` file, as ours: `error` or `warning` and the
/// line, or `silent` when nothing is reported.
const CONFLICTS: &[(&str, &str, usize)] = &[
    ("conflicting_single_sub", "warning", 8),
    ("conflicting_ligature_sub", "error", 8),
    ("conflicting_single_pos", "warning", 8),
    ("cv_params_not_in_cvxx_sub", "error", 7),
    ("featureparam_in_not_size_pos", "error", 7),
    ("features_name_not_in_ssxx_sub", "error", 7),
    ("kernpair_warnings_pos", "warning", 15),
    ("kernpair_warnings_pos", "warning", 17),
    ("mark_class_glyph_conflict", "error", 17),
    ("mark_class_glyph_conflict_2", "error", 16),
    ("size_withfamilyID_0_pos", "error", 9),
    ("size_withfamilyID_3_pos", "error", 9),
    // Rules that repeat an earlier one with the same result are not reported: nothing is lost.
    ("duplicate_single_sub", "silent", 0),
    ("duplicate_alternate_sub", "silent", 0),
    ("duplicate_multiple_sub", "silent", 0),
    ("duplicate_ligature_sub", "silent", 0),
    ("duplicate_single_pos", "silent", 0),
    ("mark_ligature_conflict_pos", "silent", 0),
    ("cursive_duplicate_glyph_pos", "silent", 0),
    ("base_anchor_errors_pos", "silent", 0),
    // Two statements may give a glyph anchors for two mark classes.
    ("base_glyph_conflict_pos", "silent", 0),
    // Names without one for Windows in English compile as written.
    ("features_name_missing_win_dflt_sub", "silent", 0),
];

#[test]
fn conflicting_rules_are_reported_where_afdko_reports_them() {
    let Some(dir) = corpus().map(|d| d.join("bug313")) else { return };
    let order = numbered("glyph", 200);
    let mut wrong = String::new();
    for (file, expected, line) in CONFLICTS {
        let path = dir.join(format!("test_{file}.fea"));
        let text = std::fs::read_to_string(&path).unwrap();
        let result = compile_file(&path, &order);
        let compiled = result.is_ok();
        let messages = result.map_or_else(|d| d, |c| c.warnings);
        let there = messages.iter().any(|d| line_of(&text, d) == Some(*line) && d.is_error() == (*expected == "error"));
        let holds = match *expected {
            "silent" => compiled && messages.is_empty(),
            "warning" => compiled && there,
            _ => !compiled && there,
        };
        if !holds {
            writeln!(wrong, "{file}: expected {expected} (line {line}), got {messages:#?}").unwrap();
        }
    }
    assert!(wrong.is_empty(), "{wrong}");
}

const IN_LOOKUP: &str = "an include statement inside a lookup block is not read (row fea.include.contexts)";

/// AFDKO reports an offset overflow for these files. Subtables are split or moved to extension
/// lookups here, so they compile.
#[test]
fn files_that_overflow_afdkos_offsets_compile() {
    const ACCEPTED: &[(&str, &str, &str)] = &[
        ("test_class_pair_class_def_overflow", "error", IN_LOOKUP),
        ("test_class_pair_subtable_overflow", "error", IN_LOOKUP),
        ("test_contextual_overflow", "error", IN_LOOKUP),
        ("test_cursive_subtable_overflow", "error", IN_LOOKUP),
        ("test_mark_to_ligature_subtable_overflow", "error", IN_LOOKUP),
        ("test_named_lookup", "error", IN_LOOKUP),
        ("test_singlepos_subtable_overflow", "error", IN_LOOKUP),
    ];
    let Some(dir) = corpus() else { return };
    let order = numbered("glyph", 200);
    let bug313 = dir.join("bug313");
    let known: Vec<String> = CONFLICTS.iter().map(|(f, _, _)| format!("test_{f}")).collect();
    let mut paths: Vec<(String, PathBuf)> = stems(&bug313, ".fea")
        .into_iter()
        .filter(|f| f.contains("overflow") || (f.starts_with("test_") && !known.contains(f)))
        .map(|f| (f.clone(), bug313.join(format!("{f}.fea"))))
        .collect();
    paths.push(("bug731".into(), dir.join("bug731/feat.fea")));
    assert!(paths.len() > 15, "{paths:?}");
    let mut found = Vec::new();
    for (file, path) in paths {
        if let Err(d) = compile_file(&path, &order) {
            let first = d.iter().find(|d| d.is_error()).map_or("none", |d| d.message.as_str());
            found.push((file, format!("error: {first}")));
        }
    }
    report("overflow files", &found, ACCEPTED);
}

// ------------------------------------------------------------------------------------------
// Conflicts, built in code

const LETTERS: &str = ".notdef a b c d e f f_i i j grave acute alt1 alt2 alt3 alt4";

fn letters() -> GlyphOrder {
    names(LETTERS.split_whitespace().map(String::from).collect())
}

fn compile_text(code: &str, order: &GlyphOrder) -> Result<Compiled, Vec<Diagnostic>> {
    let files = VirtualFiles::new("features.fea", code).unwrap();
    compile(&CompileRequest::new(&files, order))
}

const TOP: &str = "markClass acute <anchor 0 0> @TOP; markClass grave <anchor 0 0> @LOW; ";

#[test]
fn a_rule_that_loses_to_another_is_a_warning_at_the_rule() {
    // The code, the message, and the start of the rule it is at.
    let cases = [
        ("feature test { sub a by b; sub a by c; } test;", "replaced by another rule", "sub a by c"),
        ("lookup L { sub b by c; } L; feature test { sub a by b; lookup L; sub a by c; } test;", "replaced by another rule", "sub a by c"),
        ("feature test { sub a by b c; sub a by c b; } test;", "replaced by another rule", "sub a by c b"),
        ("feature test { sub a from [b c]; sub a from [c b]; } test;", "replaced by another rule", "sub a from [c"),
        ("@X = [a b]; @Y = [c d]; feature test { sub @X by @Y; sub b by c; } test;", "`b` is replaced", "sub b by c"),
        ("feature test { sub a by NULL; sub a by b; } test;", "replaced by another rule", "sub a by b"),
        ("lookup L { pos a 10; pos [a b] 20; } L;", "`a` has another position", "pos [a b]"),
        ("feature test { pos a b 10; pos a b 20; } test;", "pair `a` `b`", "pos a b 20"),
        ("feature test { enum pos a [b c] 10; pos a c 20; } test;", "pair `a` `c`", "pos a c 20"),
        ("feature test { pos [a b] c 10; pos [a b] c 20; } test;", "these two classes", "pos [a b] c 20"),
        ("feature test { pos [a b] c 10; pos [b d] c 20; } test;", "start with `b`", "pos [b d]"),
        (
            "feature test { pos cursive a <anchor 0 0> <anchor 9 0>; pos cursive a <anchor 0 0> <anchor 8 0>; } test;",
            "other cursive",
            "pos cursive a <anchor 0 0> <anchor 8",
        ),
        ("feature test { pos base a <anchor 1 1> mark @TOP; pos base a <anchor 2 2> mark @TOP; } test;", "mark class @TOP", "pos base a <anchor 2"),
        (
            "feature test { pos mark acute <anchor 1 1> mark @LOW; pos mark acute <anchor 2 2> mark @LOW; } test;",
            "mark class @LOW",
            "pos mark acute <anchor 2",
        ),
        (
            "feature test { pos ligature f_i <anchor 1 1> mark @TOP; pos ligature f_i <anchor 2 2> mark @LOW; } test;",
            "takes the place of",
            "pos ligature f_i <anchor 2",
        ),
        ("markClass acute <anchor 5 5> @TOP;", "already in the mark class", "markClass acute <anchor 5"),
        ("table OS/2 { FSType 4; } OS/2; table OS/2 { WeightClass 400; } OS/2;", "takes the place of the earlier one", "table OS/2 { Weight"),
    ];
    for (code, message, at) in cases {
        let code = format!("{TOP}\n# x\n {code}");
        let c = compile_text(&code, &letters()).unwrap_or_else(|d| panic!("{code}: {d:#?}"));
        let found: Vec<&Diagnostic> = c.warnings.iter().filter(|d| d.message.contains(message)).collect();
        assert_eq!(found.len(), 1, "{code}: {:#?}", c.warnings);
        assert_eq!(found[0].severity, Severity::Warning);
        assert_eq!(found[0].file, "features.fea");
        assert!(code[found[0].span.start..].starts_with(at), "{code}: at {:?}", &code[found[0].span.clone()]);
        // The list of errors shown while editing has it too.
        let files = VirtualFiles::new("features.fea", &code).unwrap();
        assert!(validate(&CompileRequest::new(&files, &letters())).iter().any(|d| d.message.contains(message)), "{code}");
    }
}

#[test]
fn rules_that_do_not_contradict_are_not_reported() {
    for code in [
        // The same result twice.
        "feature test { sub a by b; sub a by b; sub [a b] by [b c]; } test;",
        "feature test { pos a 10; pos a <0 0 10 0>; } test;",
        "feature test { pos base a <anchor 1 1> mark @TOP; pos base a <anchor 1 1> mark @TOP <anchor 2 2> mark @LOW; } test;",
        // An exception before an enumerated class, and before a class pair.
        "feature test { pos a b 10; enum pos a [b c] 20; pos [a d] [b c] 30; } test;",
        // Another lookup: a named one, another script, other flags, another type of rule, a subtable.
        "lookup A { sub a by b; } A; lookup B { sub a by c; } B; feature test { sub a by d; lookup A; lookup B; } test;",
        "feature test { sub a by b; script latn; sub a by c; language DEU; sub a by d; } test;",
        "feature test { pos a 10; lookupflag IgnoreMarks; pos a 20; } test;",
        "feature test { pos a 10; pos a b 5; pos a 20; } test;",
        "feature test { pos [a b] c 10; subtable; pos [b d] c 20; } test;",
        // Classes that share no first glyph with an earlier subtable.
        "feature test { pos [a b] [c d] 10; pos [e f] [d i] 20; } test;",
        // Alternates collected for `aalt`.
        "feature aalt { sub a by b; sub a by c; } aalt;",
    ] {
        let code = format!("{TOP}{code}");
        let c = compile_text(&code, &letters()).unwrap_or_else(|d| panic!("{code}: {d:#?}"));
        assert!(c.warnings.is_empty(), "{code}: {:#?}", c.warnings);
    }
}

#[test]
fn a_conflict_in_an_included_file_is_reported_there() {
    let mut files = VirtualFiles::new("main.fea", "feature test {\n sub a by b;\n include(more.fea);\n} test;").unwrap();
    files.insert("more.fea", "sub c by d;\nsub a by c;\n").unwrap();
    let c = compile(&CompileRequest::new(&files, &letters())).unwrap();
    let found = c.warnings.iter().find(|d| d.message.contains("replaced by another rule")).unwrap();
    assert_eq!((found.file.as_str(), found.span.start), ("more.fea", 12));
}

#[test]
fn a_glyph_in_two_mark_attachment_classes_is_an_error() {
    let code = "feature test { lookupflag MarkAttachmentType [acute grave]; sub a by b; lookupflag MarkAttachmentType [grave]; sub c by d; } test;";
    let d = compile_text(code, &letters()).unwrap_err();
    assert!(d.iter().any(|d| d.is_error() && d.message.contains("`grave` is in another")), "{d:#?}");
    // The same class again, written another way, and a class of its own.
    let code = "@M = [grave acute]; feature test { lookupflag MarkAttachmentType [acute grave]; sub a by b; lookupflag MarkAttachmentType @M; sub c by d; \
        lookupflag MarkAttachmentType [i]; sub e by f; } test;";
    assert!(compile_text(code, &letters()).is_ok());
    // One byte of the lookup flag holds the class.
    let mut code = String::from("feature test {\n");
    for i in 0..256 {
        writeln!(code, "lookupflag MarkAttachmentType [g{i}]; sub g{i} by g300;").unwrap();
    }
    code.push_str("} test;");
    let d = compile_text(&code, &numbered("g", 301)).unwrap_err();
    assert!(d.iter().any(|d| d.is_error() && d.message.contains("more than 255")), "{d:#?}");
}

// ------------------------------------------------------------------------------------------
// Mistakes fea-rs passes over or fails on, built in code

#[test]
fn mistakes_that_stopped_the_compiler_have_a_message() {
    const STAT: &str = "table STAT { ElidedFallbackName { name \"R\"; }; ";
    let stat = |rest: &str| format!("{STAT}{rest} }} STAT;");
    let device = |d: &str| format!("feature test {{ pos a <0 0 10 0 <device NULL> <device NULL> {d} <device NULL>>; }} test;");
    let cv = |body: &str| format!("feature cv01 {{ cvParameters {{ {body} }}; sub a by b; }} cv01;");
    let cases = [
        (stat("DesignAxis wght 0 { name \"W\"; }; AxisValue { name \"R\"; };"), "needs a location"),
        (stat("DesignAxis wght 0 { name \"W\"; }; AxisValue { location wght 400; };"), "needs a name"),
        (stat("DesignAxis wght 0 { };"), "needs a name"),
        (stat("DesignAxis wght -1 { name \"W\"; };"), "may not be negative"),
        (stat("DesignAxis wght 0 { name \"W\"; }; DesignAxis wght 1 { name \"W\"; };"), "declared twice"),
        (stat("DesignAxis wght 0 { name \"W\"; }; AxisValue { location wdth 100; name \"R\"; };"), "no DesignAxis"),
        (stat("DesignAxis wght 0 { name \"W\"; }; AxisValue { location wght 400; location ital 1; name \"R\"; };"), "no DesignAxis"),
        (stat("DesignAxis wght 0 { name \"W\"; }; AxisValue { location wght 40000.5; name \"R\"; };"), "from -32768"),
        (stat("DesignAxis wght 0 { name 0 \"W\"; };"), "platform is 1"),
        ("table STAT { ElidedFallbackNameID -1; DesignAxis wght 0 { name \"W\"; }; } STAT;".to_string(), "may not be negative"),
        ("table OS/2 { Panose 1 2 3 4 5 6 7 8 9 10 11; } OS/2;".to_string(), "takes 10 numbers"),
        ("table OS/2 { Panose 1 2 3; } OS/2;".to_string(), "takes 10 numbers"),
        (device("<device 11 200>"), "outside -128 to 127"),
        (device("<device -5 1>"), "not negative"),
        (device("<device 12 1, 11 1>"), "ascending order"),
        ("markClass acute <anchor 0 0 <device 11 300> <device NULL>> @X;".to_string(), "outside -128 to 127"),
        (cv("FeatUILabelNameID { name 0 \"x\"; };"), "platform is 1"),
        (cv("FeatUILabelNameID { name 3 1 0x409 \"\\zz\"; };"), "hexadecimal digits"),
        (cv("FeatUILabelNameID { name 1 0 0 \"\\8\"; };"), "hexadecimal digits"),
        (cv("Character 0xD800;"), "surrogate"),
        (cv("Character 0X41;"), "cannot be read"),
        ("feature size { parameters 4000.5 0; } size;".to_string(), "at most 3276.7"),
        ("lookup one { sub a by b; } two;".to_string(), "`one` is closed as `two`"),
        ("@A = [g1234 - g5678];".to_string(), "at most 3 digits"),
    ];
    for (code, message) in &cases {
        let d = compile_text(code, &letters()).map(|_| ()).expect_err(code);
        assert!(d.iter().any(|d| d.is_error() && d.message.contains(message)), "{code}: {d:#?}");
        assert!(!d.iter().any(|d| d.message.contains("please report")), "{code}: {d:#?}");
    }
    // The closing name is where the message is.
    let code = "lookup one {\n sub a by b;\n} two;";
    assert_eq!(line_of(code, &compile_text(code, &letters()).unwrap_err()[0]), Some(3));
    // The limits themselves are fine.
    for code in [
        device("<device 11 -128, 14 127>"),
        cv("FeatUILabelNameID { name 1 0 0 \"\\8A\"; name \"\\00e9\"; };"),
        stat("DesignAxis wght 0 { name \"W\"; }; AxisValue { location wght 400 -32768 32767.99998; name \"R\"; };"),
    ] {
        assert!(compile_text(&code, &letters()).is_ok(), "{code}");
    }
}

#[test]
fn a_counting_range_has_its_last_member() {
    let order = names([".notdef", "a", "x.8", "x.9", "g08", "g09", "g10", "h1", "h2", "h3"].map(String::from).to_vec());
    for (range, by) in [("[g08-g10]", "[h1-h3]"), ("[g08 - g10]", "[h1 -h3]"), ("[a x.8-x.9]", "[h1 - h2 h3]")] {
        let code = format!("@F = {range}; feature test {{ sub @F by {by}; }} test;");
        let c = compile_text(&code, &order).unwrap_or_else(|d| panic!("{code}: {d:#?}"));
        assert!(c.warnings.is_empty(), "{code}: {:#?}", c.warnings);
        let got = &substitutions(&c)[0];
        assert_eq!(got.len(), 3, "{code}: {got:?}");
        let last = if range.contains("g08") { "g10" } else { "x.9" };
        let id = |n: &str| order.id(n).unwrap().to_u16();
        assert_eq!(got.get(&vec![id(last)]), Some(&vec![id("h3")]), "{code}: {got:?}");
    }
    // A member the font lacks is left out of a range with spaces as of one without.
    let c = compile_text("feature test { sub [x.7 - x.9] by a; } test;", &order).unwrap();
    assert!(c.warnings.iter().any(|d| d.message.contains("leaves out 1 glyph")), "{:#?}", c.warnings);
    assert_eq!(substitutions(&c)[0].len(), 2);
    // Ends that name one glyph are no range.
    assert!(compile_text("@A = [h1 - h1];", &order).is_err());
}

// ------------------------------------------------------------------------------------------
// Reading the rules back

/// The substitutions of each lookup of the compiled `GSUB`, contextual lookups left empty: the
/// glyphs replaced and what replaces them. As in a shaper, the first subtable that has a glyph
/// counts.
fn substitutions(c: &Compiled) -> Vec<BTreeMap<Vec<u16>, Vec<u16>>> {
    let gsub = Gsub::read(FontData::new(c.gsub.as_deref().unwrap())).unwrap();
    let mut out = Vec::new();
    for lookup in gsub.lookup_list().unwrap().lookups().iter() {
        let mut rules: BTreeMap<Vec<u16>, Vec<u16>> = BTreeMap::new();
        let mut add = |from: Vec<u16>, to: Vec<u16>| {
            rules.entry(from).or_insert(to);
        };
        match lookup.unwrap().subtables().unwrap() {
            SubstitutionSubtables::Single(tables) => {
                for table in tables.iter() {
                    match table.unwrap() {
                        SingleSubst::Format1(t) => {
                            for g in t.coverage().unwrap().iter() {
                                add(vec![g.to_u16()], vec![g.to_u16().wrapping_add_signed(t.delta_glyph_id())]);
                            }
                        }
                        SingleSubst::Format2(t) => {
                            for (g, to) in t.coverage().unwrap().iter().zip(t.substitute_glyph_ids()) {
                                add(vec![g.to_u16()], vec![to.get().to_u16()]);
                            }
                        }
                    }
                }
            }
            SubstitutionSubtables::Multiple(tables) => {
                for table in tables.iter() {
                    let t = table.unwrap();
                    for (g, sequence) in t.coverage().unwrap().iter().zip(t.sequences().iter()) {
                        add(vec![g.to_u16()], sequence.unwrap().substitute_glyph_ids().iter().map(|g| g.get().to_u16()).collect());
                    }
                }
            }
            SubstitutionSubtables::Alternate(tables) => {
                for table in tables.iter() {
                    let t = table.unwrap();
                    for (g, set) in t.coverage().unwrap().iter().zip(t.alternate_sets().iter()) {
                        add(vec![g.to_u16()], set.unwrap().alternate_glyph_ids().iter().map(|g| g.get().to_u16()).collect());
                    }
                }
            }
            SubstitutionSubtables::Ligature(tables) => {
                for table in tables.iter() {
                    let t = table.unwrap();
                    for (g, set) in t.coverage().unwrap().iter().zip(t.ligature_sets().iter()) {
                        for ligature in set.unwrap().ligatures().iter() {
                            let ligature = ligature.unwrap();
                            let mut from = vec![g.to_u16()];
                            from.extend(ligature.component_glyph_ids().iter().map(|g| g.get().to_u16()));
                            add(from, vec![ligature.ligature_glyph().to_u16()]);
                        }
                    }
                }
            }
            _ => {}
        }
        out.push(rules);
    }
    out
}

/// The x advance of each pair of the first lookup of the compiled `GPOS`, for second glyphs up
/// to `last`.
fn pairs(c: &Compiled, last: u16) -> HashMap<(u16, u16), i16> {
    let gpos = Gpos::read(FontData::new(c.gpos.as_deref().unwrap())).unwrap();
    let lookup = gpos.lookup_list().unwrap().lookups().get(0).unwrap();
    let PositionSubtables::Pair(tables) = lookup.subtables().unwrap() else { panic!("not a pair lookup") };
    let mut out = HashMap::new();
    for table in tables.iter() {
        match table.unwrap() {
            PairPos::Format1(t) => {
                for (first, set) in t.coverage().unwrap().iter().zip(t.pair_sets().iter()) {
                    for record in set.unwrap().pair_value_records().iter() {
                        let record = record.unwrap();
                        let key = (first.to_u16(), record.second_glyph().to_u16());
                        out.entry(key).or_insert(record.value_record1().x_advance().unwrap_or(0));
                    }
                }
            }
            PairPos::Format2(t) => {
                let (classes1, classes2) = (t.class_def1().unwrap(), t.class_def2().unwrap());
                let seconds: Vec<(u16, usize)> = (0..=last).map(|g| (g, usize::from(classes2.get(GlyphId16::new(g))))).collect();
                for first in t.coverage().unwrap().iter() {
                    let row = t.class1_records().get(usize::from(classes1.get(first))).unwrap();
                    for &(second, class) in seconds.iter().filter(|(_, class)| *class != 0) {
                        let value = row.class2_records().get(class).unwrap().value_record1().x_advance().unwrap_or(0);
                        out.entry((first.to_u16(), second)).or_insert(value);
                    }
                }
            }
        }
    }
    out
}

// ------------------------------------------------------------------------------------------
// Overflows, built in code: every rule is in the font. Glyph `g{i}` has the id i + 1.

fn build(code: &str, glyphs: usize) -> Compiled {
    compile_text(code, &numbered("g", glyphs)).unwrap_or_else(|d| panic!("{:#?}", &d[..d.len().min(3)]))
}

fn id(i: usize) -> u16 {
    u16::try_from(i + 1).unwrap()
}

#[test]
fn many_single_substitution_lookups_keep_every_rule() {
    // 200 lookups of 250 rules, each about 1000 bytes.
    let (lookups, rules) = (200, 250);
    let target = |l: usize, r: usize| (r * 7 + l * 13) % 1000;
    let mut code = String::new();
    for l in 0..lookups {
        writeln!(code, "lookup L{l} {{").unwrap();
        for r in 0..rules {
            writeln!(code, "sub g{r} by g{};", target(l, r)).unwrap();
        }
        writeln!(code, "}} L{l};").unwrap();
    }
    let calls: String = (0..lookups).map(|l| format!("lookup L{l}; ")).collect();
    let c = build(&format!("{code}feature test {{ {calls} }} test;"), 1000);
    let got = substitutions(&c);
    assert_eq!(got.len(), lookups);
    for (l, got) in got.iter().enumerate() {
        let want: BTreeMap<Vec<u16>, Vec<u16>> = (0..rules).map(|r| (vec![id(r)], vec![id(target(l, r))])).collect();
        assert!(*got == want, "lookup {l}");
    }
}

#[test]
fn one_lookup_of_forty_thousand_single_substitutions_keeps_every_rule() {
    let count = 40_000;
    let target = |r: usize| (r * 3 + 1) % 50_000;
    let list = |f: &dyn Fn(usize) -> usize| (0..count).map(|r| format!("g{} ", f(r))).collect::<String>();
    let c = build(&format!("feature test {{ sub [{}] by [{}]; }} test;", list(&|r| r), list(&target)), 50_000);
    let want: BTreeMap<Vec<u16>, Vec<u16>> = (0..count).map(|r| (vec![id(r)], vec![id(target(r))])).collect();
    assert!(substitutions(&c)[0] == want);
}

#[test]
fn one_lookup_of_long_multiple_substitutions_keeps_every_rule() {
    // 6,000 sequences of 8 glyphs: about 130 kB.
    let count = 6_000;
    let sequence = |r: usize| (0..8).map(|k| (r * (k + 1) + k) % count).collect::<Vec<usize>>();
    let mut code = String::from("feature test {\n");
    for r in 0..count {
        let by: String = sequence(r).iter().map(|g| format!(" g{g}")).collect();
        writeln!(code, "sub g{r} by{by};").unwrap();
    }
    let c = build(&format!("{code}}} test;"), count);
    let want: BTreeMap<Vec<u16>, Vec<u16>> = (0..count).map(|r| (vec![id(r)], sequence(r).into_iter().map(id).collect())).collect();
    let got = substitutions(&c);
    assert_eq!(got.len(), 1);
    assert!(got[0] == want);
}

#[test]
fn one_lookup_of_long_alternate_sets_keeps_every_rule() {
    // 1,000 sets of 60 glyphs: about 130 kB.
    let (count, size) = (1_000, 60);
    let set = |r: usize| (0..size).map(|k| (r + 17 * k) % count).collect::<Vec<usize>>();
    let mut code = String::from("feature test {\n");
    for r in 0..count {
        let from: String = set(r).iter().map(|g| format!("g{g} ")).collect();
        writeln!(code, "sub g{r} from [{from}];").unwrap();
    }
    let c = build(&format!("{code}}} test;"), count);
    let want: BTreeMap<Vec<u16>, Vec<u16>> = (0..count).map(|r| (vec![id(r)], set(r).into_iter().map(id).collect())).collect();
    let got = substitutions(&c);
    assert_eq!(got.len(), 1);
    assert!(got[0] == want);
}

#[test]
fn one_lookup_of_many_ligatures_keeps_every_rule() {
    // 10,000 ligatures of three glyphs: about 100 kB.
    let mut code = String::from("feature test {\n");
    let mut want = BTreeMap::new();
    for r in 0..10_000 {
        let (a, b, c, by) = (r / 100, 100 + r % 100, 200 + r % 7, 300 + r % 311);
        writeln!(code, "sub g{a} g{b} g{c} by g{by};").unwrap();
        want.insert(vec![id(a), id(b), id(c)], vec![id(by)]);
    }
    let c = build(&format!("{code}}} test;"), 700);
    assert!(substitutions(&c)[0] == want);
}

#[test]
fn one_lookup_of_many_pairs_keeps_every_pair() {
    // 40,000 glyph pairs: 160 kB.
    let value = |a: usize, b: usize| i16::try_from((a * 31 + b * 7) % 900).unwrap() + 1;
    let mut code = String::from("feature test {\n");
    let mut want = HashMap::new();
    for a in 0..200 {
        for b in 200..400 {
            writeln!(code, "pos g{a} g{b} {};", value(a, b)).unwrap();
            want.insert((id(a), id(b)), value(a, b));
        }
    }
    let c = build(&format!("{code}}} test;"), 400);
    assert!(pairs(&c, 400) == want);
    // The same as 200 by 200 classes of one glyph: 80 kB in one subtable.
    let classes = code.replace("pos g", "pos [g").replace(" g", "] g");
    let c = build(&format!("{classes}}} test;"), 400);
    assert!(pairs(&c, 400) == want);
}

#[test]
fn one_lookup_of_many_base_anchors_keeps_every_anchor() {
    // 4,000 bases with an anchor for each of three classes: more than 90 kB.
    let (bases, classes) = (4_000, 3);
    let anchor = |b: usize, k: usize| i16::try_from(b + k * 4_000).unwrap();
    let mut code = String::new();
    for k in 0..classes {
        writeln!(code, "markClass g{} <anchor {k} 0> @M{k};", bases + k).unwrap();
    }
    code.push_str("feature test {\n");
    for b in 0..bases {
        let marks: String = (0..classes).map(|k| format!(" <anchor {} 0> mark @M{k}", anchor(b, k))).collect();
        writeln!(code, "pos base g{b}{marks};").unwrap();
    }
    let c = build(&format!("{code}}} test;"), bases + classes);
    let gpos = Gpos::read(FontData::new(c.gpos.as_deref().unwrap())).unwrap();
    let lookup = gpos.lookup_list().unwrap().lookups().get(0).unwrap();
    let PositionSubtables::MarkToBase(tables) = lookup.subtables().unwrap() else { panic!("not mark to base") };
    // The x of each base glyph's anchor for each mark glyph.
    let mut got: HashMap<(u16, u16), i16> = HashMap::new();
    for table in tables.iter() {
        let t = table.unwrap();
        let array = t.base_array().unwrap();
        let marks = t.mark_array().unwrap();
        let marks: Vec<(u16, usize)> =
            t.mark_coverage().unwrap().iter().zip(marks.mark_records()).map(|(g, r)| (g.to_u16(), usize::from(r.mark_class()))).collect();
        for (base, record) in t.base_coverage().unwrap().iter().zip(array.base_records().iter()) {
            let anchors = record.unwrap().base_anchors(array.offset_data());
            for (mark, class) in &marks {
                if let Some(anchor) = anchors.get(*class) {
                    got.entry((base.to_u16(), *mark)).or_insert(anchor.unwrap().x_coordinate());
                }
            }
        }
    }
    let want: HashMap<(u16, u16), i16> =
        (0..bases).flat_map(|b| (0..classes).map(move |k| ((id(b), id(bases + k)), i16::try_from(b + k * 4_000).unwrap()))).collect();
    assert!(got == want, "{} anchors of {}", got.len(), want.len());
}

#[test]
fn many_contextual_rules_keep_every_substitution() {
    // 3,000 rules with contexts of their own, each with an in-line substitution.
    let mut code = String::from("feature test {\n");
    let mut want = BTreeMap::new();
    for r in 0..3_000 {
        writeln!(code, "sub g{} g{r}' g{} by g{};", (r * 11) % 3_000, (r * 17) % 3_000, 3_000 + r % 500).unwrap();
        want.insert(vec![id(r)], vec![id(3_000 + r % 500)]);
    }
    let c = build(&format!("{code}}} test;"), 3_500);
    let got: BTreeMap<Vec<u16>, Vec<u16>> = substitutions(&c).into_iter().flatten().collect();
    assert!(got == want, "{} substitutions of {}", got.len(), want.len());
}

#[test]
fn cursive_anchors_too_many_for_one_subtable_are_an_error_and_two_lookups_hold_them() {
    // Both glyphs of a cursive pair must be in the same subtable, so it cannot be split: 5,000
    // glyphs with two anchors of their own take about 100 kB.
    let rules = |range: std::ops::Range<usize>| -> String { range.map(|r| format!("pos cursive g{r} <anchor {r} 1> <anchor {r} 2>;\n")).collect() };
    let order = numbered("g", 5_000);
    let d = compile_text(&format!("feature test {{\n{}}} test;", rules(0..5_000)), &order).unwrap_err();
    assert!(d.iter().any(|d| d.message.contains("GPOS table could not be written")), "{:#?}", &d[..d.len().min(3)]);
    let two = format!("feature test {{\nlookup A {{\n{}}} A;\nlookup B {{\n{}}} B;\n}} test;", rules(0..2_500), rules(2_500..5_000));
    assert!(compile_text(&two, &order).is_ok());
}
