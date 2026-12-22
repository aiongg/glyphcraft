//! Project compiles of the sources of AFDKO's makeotf tests, compared with the tables those tests
//! expect (P12.tests.15). No reference tool runs.
//!
//! The cases and their files are those of `tests/makeotf_test.py`, and of `bug617`, `bug876`,
//! `bug1040`, `bug1227`, `bug1273` and `bug1798` of `tests/addfeatures_test.py`, in AFDKO
//! (<https://github.com/adobe-type-tools/afdko>, Apache License 2.0, Copyright Adobe, commit
//! 21f20b682c23d937892e4929a0deae4b69418b6e), read from `corpus/`; without it the test is skipped.
//!
//! The expected dump is imported and dumped again, so both sides have one form, and every
//! element is compared. Not compared: dates and checksums, name ID 5 after its first semicolon
//! (the compiler's own stamp), and the operators, default widths and subroutines of charstrings,
//! which each compiler chooses. A charstring is compared by its advance, its points (a closing
//! line back to the start point left out) and its stems instead. Numbers are compared by value, the
//! CFF `version` too: the reader keeps a Type 1 version as a number, so 2.20 is written 2.2.
//!
//! The CID-keyed source is a Type 1 file we do not read (`cidfont.ps`). Its cases open the `CFF `
//! table of the expected dump, and take the CMap and variation sequence files, which the
//! reference ships and we do not, from the expected `cmap`.
//!
//! Left out: the command lines and messages of the tools, `bug148` (the reference's search for a
//! `vert` feature), `bug703` (a glyph layer only AFDKO's tools write), `bug222`, `bug280` and
//! `bug281` (output paths), `bug282` (a source without a PostScript name, which we name from its
//! family), `bug680` (its files are not pinned), `bug751`, the project files (`proj*.txt`: an
//! unknown setting is an error here), and `convertfonttocid_test.py` and `mergefonts_test.py`,
//! whose inputs are CID-keyed Type 1 files or whose results are.
//!
//! One run lists every difference by case. A difference that is a choice of ours has a row in
//! [`ACCEPTED`].
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing, clippy::string_slice)]

use std::collections::BTreeSet;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};

use glyphcraft_engine::Session;
use glyphcraft_tables::sfnt::tag_str;
use glyphcraft_tables::ttx::{self, Element};
use glyphcraft_tables::{Flavour, SfntFont, Tag};
use serde_json::{Value, json};

use crate::afdko_cases::{Drawn, drawn, read_dump, read_text, tree, with_expected};

/// The differences that are meant: the start of the case's name, a part of the message, why. A
/// row that covers nothing fails the test, so that the list stays true.
const ACCEPTED: &[(&str, &str, &str)] = &[
    ("source cidfont", "hmtx/mtx[cid23058]", "a negative advance is written as 0 with a warning, not wrapped to 65531"),
    ("source cidfont", "cid23058: advance", "as above"),
    ("source cidfont", "CFFFont/Notice", "a font that states only a notice opens with it as its copyright"),
    ("source cidfont", "CFFFont/Copyright", "as above"),
    ("source cidfont", "OS_2/achVendID", "as above: the vendor id is read from the trademark"),
    ("code pages bug1040", "OS_2/achVendID", "as above"),
    ("source cidfont", "name 3", "as above: it holds the vendor id"),
    ("source cidfont", "/StdHW", "a sub-font keeps its stem snaps only, as a CID-keyed UFO does"),
    ("source cidfont", "/StdVW", "as above"),
    ("cid-keyed type1", "/FontName", "the one sub-font is named after the font, not None_None"),
    ("cid-keyed no_notdef", "/FontName", "as above"),
    ("cid-keyed blank_notdef", "/FontName", "as above"),
    ("cid-keyed notdef_not1st", "/FontName", "as above"),
    ("cid-keyed type1", "/OtherBlues", "the one sub-font keeps the font's descender zone and stem snaps, which the reference loses"),
    ("cid-keyed no_notdef", "/OtherBlues", "as above"),
    ("cid-keyed blank_notdef", "/OtherBlues", "as above"),
    ("cid-keyed notdef_not1st", "/OtherBlues", "as above"),
    ("cid-keyed type1", "/StemSnap", "as above"),
    ("cid-keyed no_notdef", "/StemSnap", "as above"),
    ("cid-keyed blank_notdef", "/StemSnap", "as above"),
    ("cid-keyed notdef_not1st", "/StemSnap", "as above"),
];

/// What a case finds; `Err` is a step that failed, which is a finding too.
type Found = Result<Vec<String>, String>;

/// The folders of the suite and an empty folder of the case's own.
struct Place<'a> {
    tests: &'a Path,
    scratch: &'a Path,
}

impl Place<'_> {
    fn input(&self, name: &str) -> PathBuf {
        self.tests.join("makeotf_data/input").join(name)
    }
    fn expected(&self, name: &str) -> PathBuf {
        self.tests.join("makeotf_data/expected_output").join(name)
    }
    fn feature_input(&self, name: &str) -> PathBuf {
        self.tests.join("addfeatures_data/input").join(name)
    }
    fn feature_expected(&self, name: &str) -> PathBuf {
        self.tests.join("addfeatures_data/expected_output").join(name)
    }
}

type Check = Box<dyn Fn(&Place) -> Found>;

/// The two modes of a build and their option words.
const MODES: [(&str, &[&str]); 2] = [("dev", &[]), ("rel", &["release"])];

fn cases() -> Vec<(String, Check)> {
    let mut out: Vec<(String, Check)> = Vec::new();
    let mut add = |name: String, check: Check| out.push((name, check));

    // test_input_formats and test_build_font.
    for (source, base) in [("t1pfa.pfa", "t1pfa"), ("ufo2.ufo", "ufo2"), ("ufo3.ufo", "ufo3")] {
        for (mode, words) in MODES {
            add(
                format!("source {base} {mode}"),
                Box::new(move |at| compared(at, &at.input(source), json!({"projectOptions": words}), &at.expected(&format!("{base}-{mode}.ttx")))),
            );
        }
    }
    add("source font.pfa dev".into(), Box::new(|at| compared(at, &at.input("font.pfa"), json!({}), &at.expected("font_dev.ttx"))));
    add("source ttf dev".into(), Box::new(|at| truetype(at, json!({}), "ttf-dev.ttx")));
    add(
        "source ttf rel".into(),
        Box::new(|at| {
            let goadb = with_the_fonts_name(at, &at.input("GOADB.txt"), "g2\tg2", "negative\tnegative")?;
            // Our release builds leave the glyph names out of `post` unless asked for them.
            truetype(at, json!({"projectOptions": ["release"], "postFormat": 2, "goadb": goadb}), "ttf-rel.ttx")
        }),
    );
    for (mode, words) in MODES {
        add(format!("source cidfont {mode}"), Box::new(move |at| cid_keyed(at, &format!("cidfont-{mode}.ttx"), json!({"projectOptions": words}))));
    }

    // test_build_options_cs_cl_bug459.
    for (source, base, script, language) in [("t1pfa.pfa", "t1pfa", 1, 2), ("ufo2.ufo", "ufo2", 4, 5), ("ufo3.ufo", "ufo3", 4, 5)] {
        for (file, params) in [
            (format!("{base}-cmap.ttx"), json!({})),
            (format!("{base}-cmap_cs{script}.ttx"), json!({"cidMacScript": script})),
            (format!("{base}-cmap_cl{language}.ttx"), json!({"cidMacLanguage": language})),
        ] {
            add(
                format!("cmap {file}"),
                Box::new(move |at| {
                    let mut params = params.clone();
                    params["projectOptions"] = json!(["release"]);
                    compared(at, &at.input(source), params, &at.expected(&file))
                }),
            );
        }
    }
    for (file, params) in [
        ("cidfont-cmap.ttx", json!({})),
        ("cidfont-cmap_cs2.ttx", json!({"cidMacScript": 2})),
        ("cidfont-cmap_cl3.ttx", json!({"cidMacLanguage": 3})),
    ] {
        add(format!("cmap {file}"), Box::new(move |at| cid_keyed(at, file, params.clone())));
    }

    // test_cid_keyed_cff_bug470.
    for font in ["type1", "no_notdef", "blank_notdef", "notdef_not1st"] {
        add(
            format!("cid-keyed {font}"),
            Box::new(move |at| {
                compared(
                    at,
                    &at.input(&format!("bug470/{font}.pfa")),
                    json!({"cff": {"cidKeyed": true}}),
                    &at.expected(&format!("bug470/{font}.ttx")),
                )
            }),
        );
        for info in ["fi", "fi2"] {
            add(
                format!("sub-fonts {font} {info}"),
                Box::new(move |at| {
                    let params = json!({"cff": {"cidKeyed": true}, "fontinfo": at.input(&format!("bug470/{info}.txt"))});
                    compared(at, &at.input(&format!("bug470/{font}.pfa")), params, &at.expected(&format!("bug470/{font}-fi.ttx")))
                }),
            );
        }
    }

    // test_GOADB_options_bug497.
    for options in [
        "",
        "r",
        "ga",
        "r-ga",
        "nga",
        "r-nga",
        "gf",
        "r-gf",
        "gf-ga",
        "gf-ga-nga",
        "gf-nga",
        "gf-nga-ga",
        "r-ga-gf",
        "bit7n-bit8n-bit9n",
        "bit7y-bit8y-bit9y",
        "bit7y-bit8n-bit9n",
        "bit7y-bit8n-bit7n-bit8y",
    ] {
        let file = if options.is_empty() { "opts".to_string() } else { format!("opts-{options}") };
        add(format!("goadb {file}"), Box::new(move |at| goadb_options(at, options, &file)));
    }

    // test_update_cff_bbox_bug617, and test_recalculate_bbox_bug617 of addfeatures.
    add(
        "subset bug617".into(),
        Box::new(|at| {
            let params = json!({"projectOptions": ["release", "subset-to-goadb"], "goadb": at.input("bug617/goadb.txt")});
            compared(at, &at.input("bug617/font.pfa"), params, &at.expected("bug617.ttx"))
        }),
    );
    add(
        "every glyph bug617".into(),
        Box::new(|at| {
            let params = json!({"goadb": at.feature_input("bug617/goadb.txt")});
            compared(at, &at.feature_input("bug617/font.cff"), params, &at.feature_expected("bug617/no_gs_opt.ttx"))
        }),
    );

    // test_check_psname_in_fmndb_bug1171.
    add(
        "menu names found bug1171".into(),
        Box::new(|at| compared(at, &at.input("bug1171/font.ufo"), json!({"projectDefaults": true}), &at.expected("bug1171.ttx"))),
    );
    add(
        "menu names given bug1171".into(),
        Box::new(|at| {
            compared(at, &at.input("bug1171/font.ufo"), json!({"menuNames": at.input("bug1171/FontMenuNameDB")}), &at.expected("bug1171.ttx"))
        }),
    );

    // test_update_font_revision, and test_fetch_font_version_bug610.
    for (given, revision) in [("1", 1.001), ("2.345", 2.345), ("40000.000", 1.0)] {
        add(
            format!("revision {given}"),
            Box::new(move |at| {
                let params = json!({"featureFile": at.input("fontrev/fr_1_000.fea"), "bumpVersion": given});
                revision_is(at, &at.input("fontrev/font.ufo"), params, revision)
            }),
        );
    }
    for name in ["v0005", "ADBE"] {
        add(
            format!("revision bug610 {name}"),
            Box::new(move |at| {
                let params = json!({"projectOptions": ["release"], "featureFile": at.input(&format!("bug610/{name}.fea"))});
                revision_is(at, &at.input("t1pfa.pfa"), params, 0.005)
            }),
        );
    }
    add(
        "highest revision bug876".into(),
        Box::new(|at| {
            let params = json!({"featureFile": at.feature_input("bug876/feat.fea")});
            compared(at, &at.feature_input("bug876/font.cff"), params, &at.feature_expected("bug876.ttx"))
        }),
    );

    // Other cases of addfeatures_test.py.
    for (cmap, script, file) in [("UniCN-UTF32-H", 25, "SC"), ("UniJP-UTF32-H", 1, "JP"), ("UniKR-UTF32-H", 3, "KR"), ("UniTW-UTF32-H", 2, "TC")] {
        add(
            format!("code pages bug1040 {file}"),
            Box::new(move |at| {
                let params = json!({"cidCmap": at.feature_input(&format!("bug1040/{cmap}")), "cidMacScript": script});
                compared(at, &at.feature_input("bug1040/cidfont.cff"), params, &at.feature_expected(&format!("bug1040/expected_OS2_{file}.ttx")))
            }),
        );
    }
    add(
        "internal leading bug1227".into(),
        Box::new(|at| {
            let params = json!({"featureFile": at.feature_input("bug1227/bug1227.fea")});
            let (font, warnings) = built(at, &at.feature_input("font.cff"), params)?;
            let mut out = differences(&at.feature_expected("bug1227.ttx"), &font)?;
            out.extend(lacks(&warnings, "negative internal leading"));
            Ok(out)
        }),
    );
    add(
        "several code points bug1273".into(),
        Box::new(|at| {
            let params = json!({"goadb": at.feature_input("bug1273/GlyphOrderAndAliasDB")});
            compared(at, &at.feature_input("bug1273/font.cff"), params, &at.feature_expected("bug1273.ttx"))
        }),
    );
    add(
        "negative advance bug1798".into(),
        Box::new(|at| {
            // The reference reports an error and writes the wrapped number.
            let (_, warnings) = built(at, &at.feature_input("bug1798/font_negative_width.cff"), json!({}))?;
            Ok(lacks(&warnings, "the advance width -").into_iter().collect())
        }),
    );

    // Sources that build, and what is refused.
    for source in [
        "bug239/font.ufo",
        "bug700.ufo",
        "bug705.ufo",
        "bug164/d1/d2/font.ufo",
        "ufo-libplist-parsing/missing-libplist-namekeyed.ufo",
        "ufo-libplist-parsing/missing-libplist-cidkeyed.ufo",
    ] {
        add(format!("builds {source}"), Box::new(move |at| builds(at, &at.input(source), json!({}))));
    }
    for code in ["rel_to_main.fea", "rel_to_parent.fea"] {
        add(
            format!("includes bug164 {code}"),
            Box::new(move |at| builds(at, &at.input("bug164/d1/d2/font.pfa"), json!({"featureFile": at.input(&format!("bug164/d1/d2/{code}"))}))),
        );
    }
    add(
        "feature error bug736".into(),
        Box::new(|at| {
            let mut out = Vec::new();
            if built(at, &at.input("bug736/font.pfa"), json!({"featureFile": at.input("bug736/feat.fea")})).is_ok() {
                out.push("accepted feature code with a misspelt keyword".to_string());
            }
            if at.scratch.join("out.otf").exists() {
                out.push("wrote a font although the build failed".to_string());
            }
            Ok(out)
        }),
    );
    add(
        "selection bits clinum".into(),
        Box::new(|at| {
            let (font, _) = built(at, &at.input("clinum/font.otf"), json!({"fontinfo": at.input("clinum/fontinfo")}))?;
            let os2 = tree(&font, *b"OS/2")?;
            let value = |name: &str| os2.child(name).and_then(|e| e.attribute("value")).map(str::to_string);
            let found = (value("version"), value("fsSelection").map(|bits| bits.starts_with("00000001")));
            Ok(if found == (Some("4".to_string()), Some(true)) {
                Vec::new()
            } else {
                vec![format!("expected version 4 and bit 8 alone of 7 to 9, found {found:?}")]
            })
        }),
    );
    out
}

#[test]
fn every_case_of_the_reference_project_compiler_builds_as_expected() {
    let root = std::env::var_os("GLYPHCRAFT_CORPUS").map_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus"), PathBuf::from);
    let tests = root.join("afdko/tests");
    if !tests.join("makeotf_data").is_dir() {
        eprintln!("skipped: no {} (cargo xtask corpus --fetch)", tests.display());
        return;
    }
    let cases = cases();
    let mut found: Vec<(&str, String)> = Vec::new();
    for (i, (name, check)) in cases.iter().enumerate() {
        let scratch = std::env::temp_dir().join(format!("glyphcraft-makeotf-{i}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&scratch);
        std::fs::create_dir_all(&scratch).unwrap();
        let place = Place { tests: &tests, scratch: &scratch };
        // A panic counts as a finding, so that it hides no other case.
        let messages = match catch_unwind(AssertUnwindSafe(|| check(&place))) {
            Ok(Ok(messages)) => messages,
            Ok(Err(e)) => vec![e],
            Err(_) => vec!["panicked (message above)".into()],
        };
        found.extend(messages.into_iter().map(|m| (name.as_str(), m)));
        let _ = std::fs::remove_dir_all(&scratch);
    }

    let covers = |row: &(&str, &str, &str), case: &str, message: &str| case.starts_with(row.0) && message.contains(row.1);
    let mut lines: Vec<String> =
        found.iter().filter(|(c, m)| !ACCEPTED.iter().any(|row| covers(row, c, m))).map(|(c, m)| format!("{c}: {m}")).collect();
    let open = lines.len();
    for row in ACCEPTED.iter().filter(|row| !found.iter().any(|(c, m)| covers(row, c, m))) {
        lines.push(format!("{}: the accepted difference `{}` ({}) no longer shows: take its row out of ACCEPTED", row.0, row.1, row.2));
    }
    eprintln!("makeotf: {} cases, {} differences, {} of them accepted", cases.len(), found.len(), found.len() - open);
    assert!(lines.is_empty(), "makeotf: {} findings in {} cases:\n{}", lines.len(), cases.len(), lines.join("\n"));
}

// ── Building ───────────────────────────────────────────────────────────────────────────────────

/// The project compile of `source` with `params`, and its warnings.
fn built(at: &Place, source: &Path, params: Value) -> Result<(SfntFont, Vec<String>), String> {
    let mut s = Session::new();
    s.execute("file.open", &json!({"path": source, "keepGlyphNames": true})).map_err(|e| format!("file.open: {e}"))?;
    let truetype = params["formats"][0] == "ttf";
    let file = at.scratch.join(if truetype { "out.ttf" } else { "out.otf" });
    let mut all = json!({"formats": ["otf"], "projectOptions": [], "destination": file, "timestamp": 0});
    for (key, value) in params.as_object().unwrap() {
        all[key] = value.clone();
    }
    let result = s.execute("font.compile", &all).map_err(|e| format!("font.compile: {e}"))?;
    let bytes = std::fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    let warnings = result["warnings"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string);
    let of_fonts = result["fonts"].as_array().into_iter().flatten().filter_map(|f| f["warnings"].as_array()).flatten();
    let warnings = warnings.chain(of_fonts.filter_map(Value::as_str).map(str::to_string)).collect();
    Ok((glyphcraft_tables::read(&bytes, 0).map_err(|e| e.to_string())?, warnings))
}

fn compared(at: &Place, source: &Path, params: Value, expected: &Path) -> Found {
    differences(expected, &built(at, source, params)?.0)
}

/// `font.ttf` built as TrueType with `params`, compared with `expected`.
fn truetype(at: &Place, params: Value, expected: &str) -> Found {
    let expected = with_the_fonts_name(at, &at.expected(expected), "\"g2\"", "\"negative\"")?;
    let mut params = params;
    params["formats"] = json!(["ttf"]);
    compared(at, &at.input("font.ttf"), params, &expected)
}

/// A copy of `file`, a file of the suite about `font.ttf`, that calls the last glyph `negative`, as
/// the font's `post` table does. The suite calls it `g2`: tx 5.0.1, which makeotf takes the names
/// from, loses the names a `post` table spells out when there is only one.
fn with_the_fonts_name(at: &Place, file: &Path, theirs: &str, ours: &str) -> Result<PathBuf, String> {
    let text = read_text(file)?;
    if !text.contains(theirs) {
        return Err(format!("{} does not name the glyph `g2`", file.display()));
    }
    let copy = at.scratch.join(file.file_name().unwrap());
    std::fs::write(&copy, text.replace(theirs, ours)).map_err(|e| e.to_string())?;
    Ok(copy)
}

fn builds(at: &Place, source: &Path, params: Value) -> Found {
    let (font, _) = built(at, source, params)?;
    Ok([*b"head", *b"CFF "].into_iter().filter(|t| font.get(*t).is_none()).map(|t| format!("no '{}'", tag_str(t))).collect())
}

fn lacks(warnings: &[String], part: &str) -> Option<String> {
    (!warnings.iter().any(|w| w.contains(part))).then(|| format!("no warning has `{part}`: {warnings:?}"))
}

/// Whether `head.fontRevision` is `revision` to three decimals.
fn revision_is(at: &Place, source: &Path, params: Value, revision: f64) -> Found {
    let (font, _) = built(at, source, params)?;
    let head = tree(&font, *b"head")?;
    let found = head.child("fontRevision").and_then(|e| e.attribute("value")).and_then(|v| v.parse::<f64>().ok()).ok_or("no fontRevision")?;
    Ok(if (found - revision).abs() < 0.0005 { Vec::new() } else { vec![format!("expected the revision {revision}, found {found}")] })
}

/// A case of `test_GOADB_options_bug497`: the option words in the order given.
fn goadb_options(at: &Place, options: &str, file: &str) -> Found {
    let mut params = json!({"featureFile": at.input("bug497/feat.fea"), "menuNames": at.input("bug497/fmndb.txt")});
    let (mut words, mut on, mut off) = (Vec::new(), Vec::new(), Vec::new());
    for option in options.split('-').filter(|o| !o.is_empty()) {
        match option {
            "r" => words.push("release"),
            "ga" => words.push("apply-goadb"),
            "nga" => words.push("no-apply-goadb"),
            "gf" => params["goadb"] = json!(at.input("bug497/goadb.txt")),
            _ => {
                let bit: u32 = option[3..4].parse().map_err(|_| format!("`{option}` is no option"))?;
                if option.ends_with('y') { on.push(bit) } else { off.push(bit) }
            }
        }
    }
    params["projectOptions"] = json!(words);
    params["os2BitsOn"] = json!(on);
    params["os2BitsOff"] = json!(off);
    compared(at, &at.input("t1pfa.pfa"), params, &at.expected(&format!("bug497/{file}.ttx")))
}

/// The CID-keyed font of `cidfont-dev.ttx` compiled again, compared with `expected`.
fn cid_keyed(at: &Place, expected: &str, params: Value) -> Found {
    let whole = read_dump(&at.expected("cidfont-dev.ttx"))?;
    let font = with_expected(SfntFont::new(Flavour::Cff), &whole, &[])?;
    let source = at.scratch.join("cidfont.cff");
    std::fs::write(&source, font.get(*b"CFF ").ok_or("the expected dump has no CFF table")?).map_err(|e| e.to_string())?;

    // Code and CID of each mapping of a platform's subtable.
    let cmap = whole.child("cmap").ok_or("the expected dump has no cmap")?;
    let codes = |platform: &str| -> Vec<(u32, u32)> {
        let subtable = cmap.children.iter().find(|c| c.attribute("platformID") == Some(platform)).unwrap();
        subtable
            .children
            .iter()
            .filter(|m| m.name == "map")
            .map(|m| {
                let code = u32::from_str_radix(m.attribute("code").unwrap().trim_start_matches("0x"), 16).unwrap();
                (code, m.attribute("name").unwrap().trim_start_matches("cid").parse().unwrap())
            })
            .collect()
    };
    let unicode = codes("3");
    let hex = |code: u32, digits: usize| format!("<{code:0digits$X}>");
    let write = |name: &str, spaces: &str, count: usize, codes: &[(u32, u32)], digits: &dyn Fn(u32) -> usize| -> Result<PathBuf, String> {
        let mut text = format!(
            "/CIDSystemInfo 3 dict dup begin /Registry (Adobe) def /Ordering (Japan1) def /Supplement 0 def end def\n\
             /CMapName /{name} def\n{count} begincodespacerange\n{spaces}\nendcodespacerange\n"
        );
        for part in codes.chunks(100) {
            let lines: Vec<String> = part.iter().map(|&(code, cid)| format!("{} {cid}", hex(code, digits(code)))).collect();
            text.push_str(&format!("{} begincidchar\n{}\nendcidchar\n", part.len(), lines.join("\n")));
        }
        let path = at.scratch.join(name);
        std::fs::write(&path, text).map_err(|e| e.to_string())?;
        Ok(path)
    };
    let mut all = json!({
        "cidCmap": write("Unicode-H", "<00000000> <0010FFFF>", 1, &unicode, &|_| 8)?,
        "cidMacCmap": write("Mac-H", "<00> <80>\n<8140> <9FFC>", 2, &codes("1"), &|code| if code > 0xFF { 4 } else { 2 })?,
    });
    let sequences: String = unicode
        .iter()
        .filter(|(code, _)| [0x4E9C, 0x9BF5].contains(code))
        .map(|(code, cid)| format!("{code:04X} E0100; Adobe-Japan1; CID+{cid}\n"))
        .collect();
    let file = at.scratch.join("sequences.txt");
    std::fs::write(&file, sequences).map_err(|e| e.to_string())?;
    all["uvsFile"] = json!(file);
    for (key, value) in params.as_object().unwrap() {
        all[key] = value.clone();
    }
    compared(at, &source, all, &at.expected(expected))
}

// ── Comparing ──────────────────────────────────────────────────────────────────────────────────

/// How far apart two numbers of a dump may be: `CFF ` numbers pass through single precision.
const NEAR: f64 = 0.0001;
/// How far apart two points may be: a charstring holds 16 bits of fraction.
const POINT_NEAR: f64 = 0.01;

/// Every difference between the dump at `expected` and `got`, in the tables the dump holds; a dump
/// of a whole font also tells the tables it lacks and its glyph order.
fn differences(expected: &Path, got: &SfntFont) -> Found {
    let root = read_dump(expected)?;
    let whole = root.child("GlyphOrder").is_some();
    // A dump of some tables takes the glyph order, which it lacks, from our font.
    let want = with_expected(if whole { SfntFont::new(got.flavour) } else { got.clone() }, &root, &[])?;
    let tables: BTreeSet<Tag> = if whole {
        want.tags().into_iter().chain(got.tags()).collect()
    } else {
        want.tags().into_iter().filter(|t| root.child(&ttx::tag_to_xml(*t)).is_some()).collect()
    };
    let mut out = Vec::new();
    if whole {
        let order = |f: &SfntFont| ttx::glyph_order(f).map_err(|e| format!("the glyph order: {e}"));
        let (w, g) = (order(&want)?, order(got)?);
        if w != g {
            return Ok(vec![format!("glyph order: expected {w:?}, found {g:?}")]);
        }
    }
    for tag in tables {
        match (want.get(tag).is_some(), got.get(tag).is_some()) {
            (true, true) => {}
            (true, false) => out.push(format!("'{}' is missing", tag_str(tag))),
            (false, _) => out.push(format!("'{}' is not expected", tag_str(tag))),
        }
        if want.get(tag).is_none() || got.get(tag).is_none() {
            continue;
        }
        let (mut w, mut g) = (tree(&want, tag)?, tree(got, tag)?);
        match &tag {
            b"name" => {
                names(&w, &g, &mut out);
                continue;
            }
            b"CFF " => {
                charstrings(&want, got, &w, &g, &mut out)?;
                without_charstrings(&mut w);
                without_charstrings(&mut g);
            }
            // The TrueType programs are the same bytes or none; the offsets follow the outlines.
            b"loca" => continue,
            _ => {}
        }
        elements(&w, &g, "", &mut out);
    }
    Ok(out)
}

fn same_value(want: &str, got: &str) -> bool {
    let near = |w: &str, g: &str| match (w.parse::<f64>(), g.parse::<f64>()) {
        (Ok(w), Ok(g)) => (w - g).abs() < NEAR,
        _ => w == g,
    };
    let (w, g): (Vec<&str>, Vec<&str>) = (want.split_whitespace().collect(), got.split_whitespace().collect());
    w.len() == g.len() && w.iter().zip(&g).all(|(w, g)| near(w, g))
}

/// What tells an element from its siblings of the same name.
fn key(e: &Element) -> String {
    let parts: Vec<&str> = ["index", "name", "code", "platformID", "uv"].iter().filter_map(|a| e.attribute(a)).collect();
    // The `name` of a mapping and of a sub-font is a value, not a key.
    let parts = if e.attribute("code").is_some() { vec![e.attribute("code").unwrap_or_default()] } else { parts };
    if parts.is_empty() || e.name == "CFFFont" { String::new() } else { format!("[{}]", parts.join(" ")) }
}

/// The differences of two elements: attributes, text, and children matched by name and key.
fn elements(want: &Element, got: &Element, above: &str, out: &mut Vec<String>) {
    let path = format!("{above}{}{}", want.name, key(want));
    for (name, w) in &want.attributes {
        match got.attribute(name) {
            Some(g) if same_value(w, g) => {}
            g => out.push(format!("{path}: expected {name} {w:?}, found {:?}", g.unwrap_or("nothing"))),
        }
    }
    if !same_value(&want.text, &got.text) {
        out.push(format!("{path}: expected {:?}, found {:?}", want.text.trim(), got.text.trim()));
    }
    let below = format!("{path}/");
    let mut rest: Vec<&Element> = got.children.iter().collect();
    for w in &want.children {
        match rest.iter().position(|g| g.name == w.name && key(g) == key(w)) {
            Some(i) => elements(w, rest.remove(i), &below, out),
            None => out.push(format!("{below}{}{}: missing", w.name, key(w))),
        }
    }
    out.extend(rest.iter().map(|g| format!("{below}{}{}: not expected", g.name, key(g))));
}

/// The name records, by ID, platform and language; ID 5 up to its first semicolon.
fn names(want: &Element, got: &Element, out: &mut Vec<String>) {
    let records = |table: &Element| -> std::collections::BTreeMap<String, String> {
        let of = |r: &Element, a: &str| r.attribute(a).unwrap_or_default().to_string();
        table
            .children
            .iter()
            .filter(|r| r.name == "namerecord")
            .map(|r| {
                let text = r.text.trim();
                let text = if of(r, "nameID") == "5" { text.split(';').next().unwrap_or_default() } else { text };
                (format!("{} of platform {} language {}", of(r, "nameID"), of(r, "platformID"), of(r, "langID")), text.to_string())
            })
            .collect()
    };
    let (w, g) = (records(want), records(got));
    for id in w.keys().chain(g.keys()).collect::<BTreeSet<_>>() {
        if w.get(id) != g.get(id) {
            out.push(format!("name {id}: expected {:?}, found {:?}", w.get(id), g.get(id)));
        }
    }
}

/// Takes out what [`charstrings`] compares and what each compiler chooses.
fn without_charstrings(e: &mut Element) {
    e.children.retain(|c| !["CharStrings", "GlobalSubrs", "Subrs", "defaultWidthX", "nominalWidthX"].contains(&c.name.as_str()));
    e.children.iter_mut().for_each(without_charstrings);
}

/// The charstrings of two `CFF ` tables: sub-font, advance, points and stems by glyph.
fn charstrings(want: &SfntFont, got: &SfntFont, w: &Element, g: &Element, out: &mut Vec<String>) -> Result<(), String> {
    let (expected, found) = (drawn(want, &[])?, drawn(got, &[])?);
    let texts = |table: &Element| -> std::collections::BTreeMap<String, Element> {
        let list = table.child("CFFFont").and_then(|f| f.child("CharStrings"));
        list.into_iter().flat_map(|l| &l.children).map(|c| (c.attribute("name").unwrap_or_default().to_string(), c.clone())).collect()
    };
    let (w, g) = (texts(w), texts(g));
    for (name, glyph) in &expected {
        let Some(other) = found.get(name) else {
            out.push(format!("{name}: missing"));
            continue;
        };
        if (glyph.advance - other.advance).abs() > POINT_NEAR {
            out.push(format!("{name}: advance {} expected, found {}", glyph.advance, other.advance));
        }
        let (p, q) = (points(glyph), points(other));
        let same = p.len() == q.len()
            && p.iter().zip(&q).all(|(a, b)| a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a.0 - b.0).hypot(a.1 - b.1) <= POINT_NEAR));
        if !same {
            out.push(format!("{name}: points {p:?} expected, found {q:?}"));
        }
        let (Some(a), Some(b)) = (w.get(name), g.get(name)) else { continue };
        if a.attribute("fdSelectIndex") != b.attribute("fdSelectIndex") {
            out.push(format!("{name}: sub-font {:?} expected, found {:?}", a.attribute("fdSelectIndex"), b.attribute("fdSelectIndex")));
        }
        let (a, b) = (stems(&a.text), stems(&b.text));
        if a != b {
            out.push(format!("{name}: stems {a:?} expected, found {b:?}"));
        }
    }
    Ok(())
}

/// The points of each contour, without a last point that repeats the first.
fn points(glyph: &Drawn) -> Vec<Vec<(f64, f64)>> {
    use glyphcraft_geom::PathEl;
    glyph
        .contours
        .iter()
        .map(|contour| {
            let mut out: Vec<(f64, f64)> = contour
                .elements()
                .iter()
                .flat_map(|el| match *el {
                    PathEl::MoveTo(p) | PathEl::LineTo(p) => vec![p],
                    PathEl::QuadTo(a, p) => vec![a, p],
                    PathEl::CurveTo(a, b, p) => vec![a, b, p],
                    PathEl::ClosePath => Vec::new(),
                })
                .map(|p| (p.x, p.y))
                .collect();
            if out.len() > 1 && out.first() == out.last() {
                out.pop();
            }
            out
        })
        .collect()
}

/// The stems a charstring's text declares: horizontal or not, edge and width, in hundredths.
fn stems(text: &str) -> BTreeSet<(bool, i64, i64)> {
    let mut out = BTreeSet::new();
    let mut numbers: Vec<f64> = Vec::new();
    let mut vertical_seen = false;
    for word in text.split_whitespace() {
        if let Ok(n) = word.parse::<f64>() {
            numbers.push(n);
            continue;
        }
        let horizontal = matches!(word, "hstem" | "hstemhm");
        // The operands before the first mask are vertical stems when no `vstem` came before.
        let vertical = matches!(word, "vstem" | "vstemhm") || (matches!(word, "hintmask" | "cntrmask") && !vertical_seen);
        if horizontal || vertical {
            vertical_seen |= vertical;
            // An odd count starts with the advance width.
            let mut at = 0.0;
            for pair in numbers[numbers.len() % 2..].chunks(2) {
                let edge = at + pair[0];
                at = edge + pair[1];
                out.insert((horizontal, (edge * 100.0).round() as i64, (pair[1] * 100.0).round() as i64));
            }
        }
        numbers.clear();
    }
    out
}
