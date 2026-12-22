//! The cases of AFDKO's `tx` tests that were bugs once (P12.tests.14), against the reader of
//! Type 1 and CFF fonts, the abstract-font dump, the CFF literal view and the converter.
//!
//! The cases, their input files and expected dumps are those of `tests/tx_test.py` and
//! `tests/tx_data` in AFDKO (<https://github.com/adobe-type-tools/afdko>, Apache License 2.0,
//! Copyright 2014-2024 Adobe, commit 21f20b682c23d937892e4929a0deae4b69418b6e), and of
//! `Tests/cffLib/cffLib_test.py` in fontTools (MIT License, Copyright (c) 2017 Just van Rossum,
//! commit 9d3adb44ed3ce295dd2f3ef78a2d4acb8f567efd). The files are read from `corpus/`; a suite
//! that is not there is skipped. Some of them are damaged on purpose.
//!
//! Every case has a name, and one run reports every case that fails, with the lines that differ:
//! `- ` is in the expected dump only, `+ ` in ours only. A difference that is a choice of ours has
//! a row in [`ACCEPTED`]. The cases that need a font built in code are tests of their own below.
//!
//! Left out: the tests of tx's own options and of its PostScript, PDF, AFM and SVG output; the
//! instances by design vector and the `fvar` and `avar` errors (`crate::instance` and
//! `crate::variations` have their own tests); the multiple-master snapshots away from the default
//! instance; what `crates/decompile/tests/decompile/ps_fonts.rs` compares with tx already
//! (fontTools' `t1Lib` files, a CFF table with a supplemental encoding). UFO inputs are in
//! `crates/engine/tests/engine/tx_ufo_cases.rs`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing, clippy::string_slice)]

use std::collections::BTreeSet;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};

use glyphcraft_decompile::bare_cff::read_cff;
use glyphcraft_decompile::type1::{PsFont, read_type1};

use super::*;
use crate::instance::{AxisLimit, InstanceOptions, instantiate};
use crate::sfnt::Flavour;
use crate::text::{FONT_VIEW, GLYPHS_VIEW, GlyphDetail, ViewOptions, view};

/// The differences that are meant: the case, a part of the line, why. A row that covers nothing
/// fails the test, so that the list stays true.
const ACCEPTED: &[(&str, &str, &str)] = &[
    ("dump font.ttf", "glyph[0] {.notdef,", MACINTOSH),
    ("dump font.ttc", "glyph[0] {.notdef,", MACINTOSH),
    ("names post-v2.ttf", "glyph[0] {.notdef,", MACINTOSH),
    ("read type1-noPSname.pfa", "FontName            \"\"", "a font without a FontName prints an empty one, where tx leaves the line out"),
];
const MACINTOSH: &str = "tx prints a code of a Macintosh cmap subtable for .notdef; the dump lists Unicode code points";

/// The Type 1 forms the reader does not take: a Macintosh resource file, tx's binary `bidf` forms
/// and CIDFont resources.
const NOT_READ: [&str; 6] =
    ["type1.lwfn", "type1.bidf", "type1.bidf85", "cidfont-noPSname.ps", "cid_roundtrip/cidfont.subset", "pfa-start-pt-with-float.pfa"];

fn corpus(path: &str) -> Option<PathBuf> {
    let root = std::env::var_os("GLYPHCRAFT_CORPUS").map_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus"), PathBuf::from);
    let dir = root.join(path);
    if dir.is_dir() {
        return Some(dir);
    }
    eprintln!("skipped: no {}", dir.display());
    None
}

// ── Running cases ───────────────────────────────────────────────────────────────────────────────

/// The lines that differ, or what stopped the case.
type Outcome = std::result::Result<Vec<String>, String>;

struct Case<'a> {
    name: String,
    run: Box<dyn Fn() -> Outcome + 'a>,
}

fn case<'a>(name: impl Into<String>, run: impl Fn() -> Outcome + 'a) -> Case<'a> {
    Case { name: name.into(), run: Box::new(run) }
}

/// Runs every case and fails with all that differ. `accepted` is [`ACCEPTED`] or a part of it.
fn run_all(cases: &[Case], accepted: &[(&str, &str, &str)]) {
    /// Most lines shown of one case.
    const SHOWN: usize = 12;
    let mut used = BTreeSet::new();
    let mut failed = Vec::new();
    for c in cases {
        let outcome = catch_unwind(AssertUnwindSafe(|| (c.run)())).unwrap_or_else(|p| {
            let text = p.downcast_ref::<String>().cloned().or_else(|| p.downcast_ref::<&str>().map(|s| (*s).to_string()));
            Err(format!("panicked: {}", text.unwrap_or_default()))
        });
        match outcome {
            Err(message) => failed.push(format!("{}: {message}", c.name)),
            Ok(lines) => {
                let left: Vec<String> = lines
                    .into_iter()
                    .filter(|line| {
                        let row = accepted.iter().position(|(name, part, _)| *name == c.name && line.contains(part));
                        used.extend(row);
                        row.is_none()
                    })
                    .collect();
                if !left.is_empty() {
                    let more = left.len().saturating_sub(SHOWN);
                    let tail = if more > 0 { format!("\n    … and {more} more") } else { String::new() };
                    failed.push(format!("{}:\n    {}{tail}", c.name, left[..left.len().min(SHOWN)].join("\n    ")));
                }
            }
        }
    }
    let ran = |name: &str| cases.iter().any(|c| c.name == name);
    for (i, (name, part, _)) in accepted.iter().enumerate() {
        if ran(name) && !used.contains(&i) {
            failed.push(format!("{name}: the accepted difference `{part}` no longer shows"));
        }
    }
    assert!(failed.is_empty(), "{} of {} cases fail:\n{}", failed.len(), cases.len(), failed.join("\n"));
}

/// The lines of `expected` and `got` that a longest common subsequence leaves out. Two long texts
/// are compared line by line instead.
fn differing(expected: &str, got: &str) -> Vec<String> {
    let (a, b): (Vec<&str>, Vec<&str>) = (expected.lines().map(str::trim_end).collect(), got.lines().map(str::trim_end).collect());
    if a == b {
        return Vec::new();
    }
    if a.len().saturating_mul(b.len()) > 4_000_000 {
        let mut out: Vec<String> = a.iter().zip(&b).filter(|(x, y)| x != y).flat_map(|(x, y)| [format!("- {x}"), format!("+ {y}")]).collect();
        if a.len() != b.len() {
            out.push(format!("- {} lines, + {} lines", a.len(), b.len()));
        }
        return out;
    }
    let mut common = vec![vec![0u32; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            common[i][j] = if a[i] == b[j] { common[i + 1][j + 1] + 1 } else { common[i + 1][j].max(common[i][j + 1]) };
        }
    }
    let (mut i, mut j, mut out) = (0, 0, Vec::new());
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            (i, j) = (i + 1, j + 1);
        } else if j == b.len() || (i < a.len() && common[i + 1][j] >= common[i][j + 1]) {
            out.push(format!("- {}", a[i]));
            i += 1;
        } else {
            out.push(format!("+ {}", b[j]));
            j += 1;
        }
    }
    out
}

fn text<T, E: std::fmt::Display>(r: std::result::Result<T, E>) -> std::result::Result<T, String> {
    r.map_err(|e| e.to_string())
}

fn bytes_of(path: &Path) -> std::result::Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// An expected dump without the line that names tx's input file.
fn expected(dir: &Path, name: &str) -> std::result::Result<String, String> {
    let text = String::from_utf8_lossy(&bytes_of(&dir.join("expected_output").join(name))?).into_owned();
    Ok(text.lines().filter(|l| !l.starts_with("## Filename")).map(|l| format!("{l}\n")).collect())
}

fn open(dir: &Path, name: &str, face: u32) -> std::result::Result<SfntFont, String> {
    text(crate::sfnt::read(&bytes_of(&dir.join("input").join(name))?, face))
}

fn font_view(font: &SfntFont) -> std::result::Result<String, String> {
    text(view(font, &ViewOptions { view: FONT_VIEW.into(), ..ViewOptions::default() }))
}

fn glyphs_view(font: &SfntFont, glyph_detail: GlyphDetail) -> std::result::Result<String, String> {
    text(view(font, &ViewOptions { view: GLYPHS_VIEW.into(), glyph_detail, ..ViewOptions::default() }))
}

/// A glyph listing without its glyph names, for fonts that store none: tools make up different ones.
fn unnamed(listing: &str) -> String {
    listing
        .lines()
        .map(|l| match (l.starts_with("glyph["), l.find('{'), l.find(',')) {
            (true, Some(open), Some(comma)) if open < comma => format!("{}{}\n", &l[..=open], &l[comma..]),
            _ => format!("{l}\n"),
        })
        .collect()
}

/// `outcome` must be a failure whose message holds `part`.
fn refused<T>(outcome: std::result::Result<T, String>, part: &str) -> Outcome {
    match outcome {
        Err(e) if e.contains(part) => Ok(Vec::new()),
        Err(e) => Err(format!("fails with `{e}`, not with `{part}`")),
        Ok(_) => Err(format!("is accepted; expected a failure with `{part}`")),
    }
}

fn converted(font: &SfntFont, target: ConvertTarget, subroutinize: bool) -> std::result::Result<SfntFont, String> {
    let options = ConvertOptions { subroutinize: Some(subroutinize), ..ConvertOptions::new(target) };
    text(convert_with(font, &options))?.font.ok_or_else(|| "no font".to_string())
}

/// `font` at its default location, with `CFF ` outlines.
fn at_default(font: &SfntFont) -> std::result::Result<SfntFont, String> {
    let limits = text(crate::variations::fvar_axes(font))?.into_iter().map(|a| (a.tag, AxisLimit::Drop)).collect();
    text(instantiate(font, &InstanceOptions { limits, downgrade_cff2: true, ..InstanceOptions::default() }))
}

// ── The cases that read the suites ──────────────────────────────────────────────────────────────

#[test]
fn tx_dump_cases() {
    let Some(dir) = corpus("afdko/tests/tx_data") else { return };
    let dir = dir.as_path();
    let both = |font: &SfntFont, detail| Ok::<_, String>(font_view(font)? + &glyphs_view(font, detail)?);
    let mut cases = vec![
        // bug 1343: FontBBox values.
        case("dump font.otf", move || Ok(differing(&expected(dir, "font.otf.dump3.txt")?, &both(&open(dir, "font.otf", 0)?, GlyphDetail::Long)?))),
        case("dump font.ttf", move || Ok(differing(&expected(dir, "font.ttf.dump3.txt")?, &both(&open(dir, "font.ttf", 0)?, GlyphDetail::Long)?))),
        case("dump font.ttc", move || {
            let faces = both(&open(dir, "font.ttc", 0)?, GlyphDetail::Long)? + &both(&open(dir, "font.ttc", 1)?, GlyphDetail::Long)?;
            Ok(differing(&expected(dir, "font.ttc.dump3.txt")?, &faces))
        }),
        // Glyph names of the standard Macintosh set in `post`.
        case("names post-v2.ttf", move || {
            Ok(differing(&expected(dir, "post-v2.txt")?, &glyphs_view(&open(dir, "post-v2.ttf", 0)?, GlyphDetail::Short)?))
        }),
        // Names `post` holds and no glyph uses.
        case("dump SourceSansPro-Regular-cff2-unused-post.otf", move || {
            let font = open(dir, "SourceSansPro-Regular-cff2-unused-post.otf", 0)?;
            Ok(differing(&expected(dir, "ssr-cff2-unused-post.txt")?, &both(&font, GlyphDetail::Short)?))
        }),
        case("dump seac.otf", move || Ok(differing(&expected(dir, "seac.dump.txt")?, &glyphs_view(&open(dir, "seac.otf", 0)?, GlyphDetail::Long)?))),
        // bug 444: a charstring of 71,057 bytes.
        case("dump CJK-VarTest.otf", move || Ok(differing(&expected(dir, "CJK-VarTest_read.txt")?, &font_view(&open(dir, "CJK-VarTest.otf", 0)?)?))),
        // FDSelect format 4.
        case("dump fdselect4.otf", move || {
            let ours = both(&open(dir, "fdselect4.otf", 0)?, GlyphDetail::Short)?;
            Ok(differing(&unnamed(&expected(dir, "fdselect4.otf.dump")?), &unnamed(&ours)))
        }),
        // A charset that names more glyphs than the font has.
        case("dump bad_charset.otf", move || {
            Ok(differing(&expected(dir, "bad_charset.txt")?, &both(&open(dir, "bad/bad_charset.otf", 0)?, GlyphDetail::Short)?))
        }),
        // PR 905: no `post` and no `maxp`, so neither glyph names nor a glyph count.
        case("dump pr905.otf", move || {
            let ours = both(&open(dir, "bad/pr905.otf", 0)?, GlyphDetail::Short)?;
            Ok(differing(&unnamed(&expected(dir, "pr905.dump")?), &unnamed(&ours)))
        }),
        // A font matrix other than the default one, kept through a conversion.
        case("font matrix nonstdfmtx.otf", move || {
            let font = open(dir, "nonstdfmtx.otf", 0)?;
            let lines = |dump: &str, keys: &[&str]| {
                dump.lines().filter(|l| keys.iter().any(|k| l.starts_with(k))).map(|l| format!("{l}\n")).collect::<String>()
            };
            // tx prints the matrix in single precision.
            let of_cff = expected(dir, "nonstdfmtx_cff.txt")?.replace("0.00050000002", "0.0005");
            let keys = ["sup.UnitsPerEm", "FontMatrix"];
            let mut out = differing(&lines(&of_cff, &keys), &lines(&font_view(&converted(&font, ConvertTarget::Cff, true)?)?, &keys));
            let cff2 = font_view(&converted(&font, ConvertTarget::Cff2, false)?)?;
            out.extend(differing(&lines(&expected(dir, "nonstdfmtx_cff2.txt")?, &keys[..1]), &lines(&cff2, &keys[..1])));
            Ok(out)
        }),
    ];
    // The table's own structures (`tx -dcf`). bug 846: many calls are not deep ones.
    for (name, expected_name, parts) in [
        ("SHSansJPVFTest_SUBR.otf", "SHSansJPVFTest_SUBR.dcf.txt", ""),
        ("fdselect4.otf", "fdselect4.otf.dcf", ""),
        ("seac.otf", "seac.dcf.txt", "c"),
    ] {
        cases.push(case(format!("structures {name}"), move || {
            let bytes = bytes_of(&dir.join("input").join(name))?;
            let font = text(crate::sfnt::read(&bytes, 0))?;
            let options = ViewOptions {
                view: "literal".into(),
                cff_parts: parts.into(),
                table_offsets: crate::text::table_offsets(&bytes, 0),
                ..ViewOptions::default()
            };
            Ok(differing(&expected(dir, expected_name)?, &text(view(&font, &options))?))
        }));
    }
    run_all(&cases, ACCEPTED);
}

/// The Private DICT and the glyphs of a dump, whatever its line breaks: one line per glyph, without
/// its index and sorted, since `.notdef` comes first here and stays in its place in tx's dump.
fn private_and_glyphs(dump: &str) -> String {
    let rest = dump.split_once("## Private\n").map_or("", |(_, rest)| rest);
    let (private, glyphs) = rest.split_once("## glyph[tag]").unwrap_or((rest, ""));
    let mut lines: Vec<String> = glyphs
        .split("\nglyph[")
        .skip(1)
        .map(|g| g.split_once("] ").map_or(g, |(_, g)| g).split_whitespace().collect::<Vec<_>>().join(" ") + "\n")
        .collect();
    lines.sort();
    private.to_string() + &lines.concat()
}

#[test]
fn tx_type1_and_bare_cff_cases() {
    let Some(dir) = corpus("afdko/tests/tx_data") else { return };
    let dir = dir.as_path();
    let read = |name: &str| -> std::result::Result<PsFont, String> { text(read_type1(&bytes_of(&dir.join("input").join(name))?, &mut Vec::new())) };
    let read = &read;
    let wrapped =
        |name: &str| -> std::result::Result<SfntFont, String> { Ok(text(read_postscript(&bytes_of(&dir.join("input").join(name))?))?.font) };
    let wrapped = &wrapped;
    let mut cases = Vec::new();
    // The same font as hexadecimal and binary PFA and as PFB.
    for name in ["type1.pfa", "type1.pfabin", "type1.pfb"] {
        cases.push(case(format!("read {name}"), move || {
            let ps = read(name)?;
            Ok(differing(&expected(dir, "type1.dump3.txt")?, &(ps.dump_dicts() + &ps.dump_glyphs())))
        }));
    }
    cases.push(case("read flex.pfa", move || Ok(differing(&expected(dir, "flex.txt")?, &read("flex.pfa")?.dump_glyphs()))));
    // bug 437: no PostScript name.
    cases.push(case("read type1-noPSname.pfa", move || {
        Ok(differing(&expected(dir, "bug437/dump-type1.txt")?, &read("type1-noPSname.pfa")?.dump_dicts()))
    }));
    // Multiple masters at the default instance. The names tx gives the snapshot are left out.
    for name in ["zx", "zy"] {
        cases.push(case(format!("read {name}.pfb"), move || {
            let ps = read(&format!("{name}.pfb"))?;
            let ours = private_and_glyphs(&(ps.dump_dicts() + &ps.dump_glyphs()));
            Ok(differing(&private_and_glyphs(&expected(dir, &format!("{name}.dump2.txt"))?), &ours))
        }));
    }
    cases.push(case("read font.cff", move || {
        let ps = text(read_cff(&bytes_of(&dir.join("input/font.cff"))?, &mut Vec::new()))?;
        Ok(differing(&expected(dir, "font.cff.dump3.txt")?, &(ps.dump_dicts() + &ps.dump_glyphs())))
    }));
    for name in NOT_READ {
        cases.push(case(format!("refuse {name}"), move || {
            refused(text(read_postscript(&bytes_of(&dir.join("input").join(name))?)), "neither a Type 1 font nor a bare CFF table")
        }));
    }
    // bug 618: the FontBBox a font states is wrong; the converted font has the real one.
    cases.push(case("FontBBox bug618.pfa", move || {
        let dump = font_view(&wrapped("bug618.pfa")?)?;
        let ours: String = dump.lines().filter(|l| l.starts_with("FontBBox")).collect();
        Ok(differing("FontBBox            {25,-13,560,739}", &ours))
    }));
    // Issue 1769: a major version of 0.
    cases.push(case("version version_zero.pfa", move || {
        let font = wrapped("version_zero.pfa")?;
        let revision = font.get(*b"head").and_then(|h| h.get(4..8)).map(<[u8]>::to_vec);
        Ok(differing("Some([0, 0, 128, 0])", &format!("{revision:?}")))
    }));
    // A contour that comes back to its start by a line or a curve of its own keeps that step.
    let doubled: [(&str, &str); 3] = [
        ("line.pfa", "572 363 move\n777 334 line\n622 339 line\n572 363 line\n"),
        (
            "curve-diff-sides.pfa",
            "572 363 move\n579 369 705 342 777 334 curve\n622 339 line\n601 342 570 355 572 363 curve\n574 365 572 360 572 363 curve\n",
        ),
        (
            "curve-same-sides.pfa",
            "572 363 move\n574 365 705 342 777 334 curve\n622 339 line\n605 347 572 360 572 363 curve\n574 365 572 360 572 363 curve\n",
        ),
    ];
    for (name, path) in doubled {
        cases.push(case(format!("start points {name}"), move || {
            let dump = glyphs_view(&wrapped(&format!("dup-start-pts/{name}"))?, GlyphDetail::Long)?;
            let ours: String = dump
                .split_once("{A,")
                .map_or("", |(_, a)| a)
                .lines()
                .skip(2)
                .take_while(|l| !l.contains("endchar"))
                .map(|l| format!("{}\n", l.trim()))
                .collect();
            Ok(differing(path, &ours))
        }));
    }
    // bug 494 and others: a Type 1 font draws the same with its charstrings subroutinised.
    for name in ["bug494.pfa", "type1.pfa", "flex.pfa", "overlap.pfa"] {
        cases.push(case(format!("round trip {name}"), move || {
            let font = wrapped(name)?;
            let before = glyphs_view(&font, GlyphDetail::Long)?;
            let mut out = Vec::new();
            for (target, subroutinize) in [(ConvertTarget::Cff, true), (ConvertTarget::Cff2, true), (ConvertTarget::Cff2, false)] {
                out.extend(differing(&before, &glyphs_view(&converted(&font, target, subroutinize)?, GlyphDetail::Long)?));
            }
            Ok(out)
        }));
    }
    run_all(&cases, ACCEPTED);
}

#[test]
fn tx_round_trip_cases() {
    let Some(dir) = corpus("afdko/tests/tx_data") else { return };
    let dir = dir.as_path();
    // Each font with its charstrings expanded and subroutinised again, and at its default location
    // as CFF, which names a CID-keyed result's glyphs by CID.
    let fonts = [
        "AdobeVFPrototype_mod.otf",
        "CJK-VarTest.otf",    // bug 444: a charstring of 71,057 bytes.
        "CJK-VarTest2.otf",   // One that no encoding brings under 65,536 bytes.
        "SHSVF_9b3b.otf",     // bug 684: a charstring that fills the operand stack.
        "SHSansJPVFTest.otf", // PR 835: masters some glyphs leave out.
        "SHSansJPVFTest_SUBR.otf",
        "bug356.otf", // bug 356: glyphs that vary over no region.
        "bug684.otf",
        "bug1218.otf",
        "bad/bug897.otf", // bug 897: widths in the Private DICTs of a CFF2 table.
        "cff2_vf.otf",    // bug 354: 33 horizontal stems.
        "cff2_vf_many_axes.otf",
        "cid.otf",
        "fdselect4.otf",
        "regular_CFF2.otf", // bug 353: CFF2 without variations.
    ];
    let mut cases = Vec::new();
    for name in fonts {
        cases.push(case(format!("round trip {name}"), move || {
            let font = open(dir, name, 0)?;
            let before = unnamed(&glyphs_view(&font, GlyphDetail::Long)?);
            let mut out = Vec::new();
            for subroutinize in [false, true] {
                let cff2 = converted(&font, ConvertTarget::Cff2, subroutinize)?;
                out.extend(differing(&before, &unnamed(&glyphs_view(&cff2, GlyphDetail::Long)?)));
            }
            let fixed = if font.get(*b"fvar").is_some() { at_default(&font)? } else { font };
            let cff = converted(&fixed, ConvertTarget::Cff, true)?;
            out.extend(differing(&before, &unnamed(&glyphs_view(&cff, GlyphDetail::Long)?)));
            Ok(out)
        }));
    }
    // FDSelect format 4 written: 257 Font DICTs do not fit another format.
    cases.push(case("structures FDArrayTest257FontDicts.otf", move || {
        let font = open(dir, "FDArrayTest257FontDicts.otf", 0)?;
        let formats = |f: &SfntFont| -> std::result::Result<String, String> {
            let options = ViewOptions { view: "literal".into(), cff_parts: "f".into(), ..ViewOptions::default() };
            Ok(text(view(f, &options))?.lines().filter(|l| l.starts_with("format")).map(|l| format!("{l}\n")).collect())
        };
        let mut out = differing("format =4\n", &formats(&font)?);
        // The subroutiniser takes 256 Font DICTs, the most `CFF ` has; the table is kept as it is.
        let kept = text(convert_with(&font, &ConvertOptions::new(ConvertTarget::Cff2)))?.font.ok_or("no font")?;
        out.extend(differing("format =4\n", &formats(&kept)?));
        Ok(out)
    }));
    // bug 897: a CFF2 Private DICT states no widths; the CFF one does.
    cases.push(case("widths font.otf", move || {
        let font = open(dir, "font.otf", 0)?;
        let private = |f: &SfntFont| -> std::result::Result<bool, String> {
            let options = ViewOptions { view: "literal".into(), cff_parts: "p".into(), ..ViewOptions::default() };
            let dump = text(view(f, &options))?;
            Ok(dump.contains("defaultWidthX") || dump.contains("nominalWidthX"))
        };
        let states = (private(&font)?, private(&converted(&font, ConvertTarget::Cff2, false)?)?);
        Ok(differing("(true, false)", &format!("{states:?}")))
    }));
    run_all(&cases, ACCEPTED);
}

#[test]
fn tx_damaged_font_cases() {
    let Some(dir) = corpus("afdko/tests/tx_data/input/bad") else { return };
    let dir = dir.as_path();
    let load = |name: &str| -> std::result::Result<SfntFont, String> { text(crate::sfnt::read(&bytes_of(&dir.join(name))?, 0)) };
    let load = &load;
    let targets = [("cff", ConvertTarget::Cff), ("cff2", ConvertTarget::Cff2), ("ttf", ConvertTarget::TrueType { max_error: 1.0 })];
    let mut cases = Vec::new();
    // bug 775: a subroutine that calls itself. bug 895: a charstring and a Private DICT cut short.
    // PR 955: more glyphs than a CFF table holds. A variable font is snapshotted first.
    for (name, message) in [
        ("subr_test_font_infinite_recursion.otf", "nest more than 10 deep"),
        ("bug895_charstring.otf", "cut short"),
        ("bug895_private_dict.otf", "cut short"),
        ("TooManyGlyphsCFF2.otf", "65537 glyphs"),
    ] {
        for (to, target) in targets {
            cases.push(case(format!("convert {name} to {to}"), move || {
                let font = load(name)?;
                let fixed = if font.get(*b"fvar").is_some() && to != "cff2" { at_default(&font) } else { Ok(font) };
                refused(fixed.and_then(|f| converted(&f, target, true)), message)
            }));
        }
    }
    cases.push(case("dump subr_test_font_infinite_recursion.otf", move || {
        refused(glyphs_view(&load("subr_test_font_infinite_recursion.otf")?, GlyphDetail::Long), "nesting depth")
    }));
    cases.push(case("dump bug895_charstring.otf", move || {
        refused(glyphs_view(&load("bug895_charstring.otf")?, GlyphDetail::Long), "the charstring cannot be read")
    }));
    // bug 940: a table outside the file.
    cases.push(case("open bug940_private_blend.otf", move || refused(load("bug940_private_blend.otf"), "lies outside the file")));
    run_all(&cases, &[]);
}

#[test]
fn cfflib_cases() {
    let Some(dir) = corpus("fonttools/Tests/cffLib/data") else { return };
    let dir = dir.as_path();
    let binary = |name: &str| -> std::result::Result<SfntFont, String> { text(crate::sfnt::read(&bytes_of(&dir.join(name))?, 0)) };
    let binary = &binary;
    let from_ttx = |name: &str| -> std::result::Result<SfntFont, String> {
        let xml = String::from_utf8_lossy(&bytes_of(&dir.join(name))?).into_owned();
        text(crate::ttx::import(SfntFont::new(Flavour::Cff), &xml, &crate::ttx::ImportOptions::default()))
    };
    let from_ttx = &from_ttx;
    let cases = [
        // Local subroutines through CFF2 and back.
        case("test_roundtrip_with_local_subrs", move || {
            let font = binary("CFFToCFF2-1.otf")?;
            let cff2 = converted(&font, ConvertTarget::Cff2, true)?;
            let back = converted(&cff2, ConvertTarget::Cff, true)?;
            Ok(differing(&unnamed(&glyphs_view(&font, GlyphDetail::Long)?), &unnamed(&glyphs_view(&back, GlyphDetail::Long)?)))
        }),
        case("test_unique_glyph_names", move || {
            let names = text(crate::ttx::glyph_order(&binary("LinLibertine_RBI.otf")?))?;
            let distinct: BTreeSet<&String> = names.iter().collect();
            Ok(differing(&names.len().to_string(), &distinct.len().to_string()))
        }),
        case("test_FDSelect_format_4", move || {
            let font = from_ttx("TestFDSelect4.ttx")?;
            let options = ViewOptions { view: "literal".into(), cff_parts: "f".into(), ..ViewOptions::default() };
            let ranges = text(view(&font, &options))?;
            Ok(differing("true", &(ranges.contains("format =4") && ranges.contains("[0]={0,0}") && ranges.contains("[1]={2,1}")).to_string()))
        }),
    ];
    run_all(&cases, &[]);
}

// ── Fonts built in code ─────────────────────────────────────────────────────────────────────────

fn index(items: &[Vec<u8>]) -> Vec<u8> {
    let mut out = u16::try_from(items.len()).unwrap().to_be_bytes().to_vec();
    if items.is_empty() {
        return out;
    }
    out.push(2);
    let mut at = 1usize;
    for len in std::iter::once(0).chain(items.iter().map(Vec::len)) {
        at += len;
        out.extend(u16::try_from(at).unwrap().to_be_bytes());
    }
    out.extend(items.concat());
    out
}

/// A DICT integer in five bytes, so that a position never changes the length of a DICT.
fn int(v: usize) -> Vec<u8> {
    [vec![29], u32::try_from(v).unwrap().to_be_bytes().to_vec()].concat()
}

/// A `CFF ` table of `glyphs` empty glyphs whose Top DICT starts with `top`. `font_dicts` makes it
/// CID-keyed: the entries each Font DICT starts with; glyph n takes CID n and Font DICT 0.
/// Otherwise its charset is the predefined `charset`.
fn cff_table(top: &[u8], charset: u8, glyphs: usize, font_dicts: Option<&[&[u8]]>) -> Vec<u8> {
    let build = |at: [usize; 5]| -> (Vec<u8>, [usize; 5]) {
        let [charstrings, private, custom_charset, fd_array, fd_select] = at;
        let private_entry = [int(0), int(private), vec![18]].concat();
        let mut dict = Vec::new();
        match font_dicts {
            // The registry and ordering are both string 391, the supplement 0.
            Some(_) => dict.extend([int(391), int(391), int(0), vec![12, 30], top.to_vec(), int(custom_charset), vec![15]].concat()),
            None => dict.extend([top.to_vec(), vec![139 + charset, 15], private_entry.clone()].concat()),
        }
        dict.extend([int(charstrings), vec![17]].concat());
        if font_dicts.is_some() {
            dict.extend([int(fd_array), vec![12, 36], int(fd_select), vec![12, 37]].concat());
        }
        let mut out = vec![1, 0, 4, 4];
        out.extend(index(&[b"T".to_vec()]));
        out.extend(index(&[dict]));
        out.extend(index(&[b"x".to_vec()]));
        out.extend(index(&[]));
        let mut places = [0; 5];
        places[0] = out.len();
        out.extend(index(&vec![vec![14]; glyphs]));
        places[1] = out.len();
        places[2] = out.len();
        out.push(0);
        for cid in 1..glyphs {
            out.extend(u16::try_from(cid).unwrap().to_be_bytes());
        }
        places[3] = out.len();
        out.extend(index(&font_dicts.unwrap_or_default().iter().map(|fd| [fd.to_vec(), private_entry.clone()].concat()).collect::<Vec<_>>()));
        places[4] = out.len();
        out.extend(vec![0; glyphs + 1]);
        (out, places)
    };
    let (_, places) = build([0; 5]);
    let (table, again) = build(places);
    assert_eq!(places, again);
    table
}

fn cff_of(table: Vec<u8>) -> SfntFont {
    let mut font = SfntFont::new(Flavour::Cff);
    font.insert(CFF, table);
    font
}

#[test]
fn the_expert_charsets_name_glyphs_in_every_reader() {
    // The glyph count is one past the end of ExpertSubset; its last glyph has no name there.
    for (charset, second, third, count, last) in
        [(1u8, "space", "exclamsmall", 166, "Ydieresissmall"), (2, "space", "dollaroldstyle", 88, "glyph00087")]
    {
        let table = cff_table(&[], charset, count, None);
        let ps = read_cff(&table, &mut Vec::new()).unwrap();
        let names: Vec<&str> = ps.glyphs.iter().map(|g| g.name.as_str()).collect();
        assert_eq!(
            (names.len(), names[0], names[1], names[2], names[count - 1]),
            (count, ".notdef", second, third, last),
            "bare CFF, charset {charset}"
        );
    }
    let dump = |charset: u8, glyphs: usize| {
        let options = crate::ttx::DumpOptions { tables: vec![CFF], strict: true, ..crate::ttx::DumpOptions::default() };
        crate::ttx::dump(&cff_of(cff_table(&[], charset, glyphs, None)), &options).unwrap()
    };
    assert!(dump(1, 166).contains("<CharString name=\"Ydieresissmall\""));
    assert!(dump(2, 87).contains("<CharString name=\"commainferior\""));
}

#[test]
fn a_font_dict_matrix_is_multiplied_with_the_top_dict_matrix() {
    // Reals: .0005, .001 and .5; integers 0 and 1 are the bytes 139 and 140.
    let (r0005, r001, half): (&[u8], &[u8], &[u8]) = (&[30, 0xA0, 0x00, 0x5F], &[30, 0xA0, 0x01, 0xFF], &[30, 0xA5, 0xFF]);
    let matrix = |scale: &[u8]| [scale, &[139, 139], scale, &[139, 139, 12, 7]].concat();
    let one = matrix(&[140]);
    let lines = |top: &[u8], fds: &[&[u8]]| -> Vec<String> {
        let dump = font_view(&cff_of(cff_table(top, 0, 3, Some(fds)))).unwrap();
        dump.lines()
            .filter(|l| l.starts_with("sup.UnitsPerEm") || l.starts_with("FontMatrix"))
            .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
            .collect()
    };
    // The units are the last matrix's, as tx has them.
    assert_eq!(
        lines(&matrix(r0005), &[&one, &matrix(half)]),
        ["sup.UnitsPerEm 4000", "FontMatrix {0.0005,0,0,0.0005,0,0}", "FontMatrix {0.00025,0,0,0.00025,0,0}"]
    );
    // A product that is the default matrix, and a Font DICT without one, print nothing.
    assert_eq!(lines(&matrix(r001), &[&one, &[]]), Vec::<String>::new());
    assert_eq!(lines(&one, &[&matrix(r0005)]), ["sup.UnitsPerEm 2000", "FontMatrix {0.0005,0,0,0.0005,0,0}"]);
    assert_eq!(lines(&[], &[&matrix(r0005)]), ["sup.UnitsPerEm 2000", "FontMatrix {0.0005,0,0,0.0005,0,0}"]);
}

/// A Type 1 font in the plain text form `detype1` writes, with `clear` in its clear text,
/// `private` in its Private dictionary and glyph `A` run by `program`.
fn plain_type1(clear: &str, private: &str, program: &str) -> Vec<u8> {
    format!(
        "%!PS-AdobeFont-1.0: T1\n/FontName /T1 def\n/Encoding StandardEncoding def\n/FontBBox {{0 0 0 0}} def\n{clear}\n%currentfile eexec\n\
         dup /Private 8 dict dup begin\n{private}\n/Subrs 0 array\nND\n2 index /CharStrings 2 dict dup begin\n\
         /.notdef ## RD {{ 0 500 hsbw endchar }} ND\n/A ## RD {{ {program} endchar }} ND\nend\n"
    )
    .into_bytes()
}

#[test]
fn a_glyph_with_more_stems_than_a_charstring_holds_keeps_its_outline() {
    let glyph = |stems: usize| {
        let stems: String = (0..stems).map(|i| format!("{} 2 vstem ", 5 * i)).collect();
        let input =
            read_postscript(&plain_type1("", "/BlueValues [] def", &format!("0 600 hsbw {stems} 10 20 rmoveto 100 hlineto 200 vlineto closepath")))
                .unwrap();
        let dump = glyphs_view(&input.font, GlyphDetail::Long).unwrap();
        (dump.matches(" vstem\n").count(), dump.contains("  10 20 move\n  110 20 line\n  110 220 line\n  endchar}"), input.notes.join("; "))
    };
    assert_eq!(glyph(96), (96, true, String::new()));
    let (stems, drawn, notes) = glyph(97);
    assert_eq!((stems, drawn), (0, true));
    assert!(notes.contains("the hints of 1 glyph"), "{notes}");
}

#[test]
fn a_multiple_master_font_reads_at_its_weight_vector() {
    // Three designs: each value is followed, after all values, by what designs 2 and 3 add to it.
    let clear = "/WeightVector [0.5 0.25 0.25 ] def\n/$Blend {0.25 mul exch 0.25 mul add add } bind def";
    let private = "/BlueValues [-10 0 ] def\n/StdHW [50] def\n/BlueValues [[-10 -20 -30][0 0 0]] def\n/StdHW [[40 60 100]] def";
    let program = "0 500 100 201 3 14 callothersubr pop hsbw \
                   10 20 4 8 40 80 6 15 callothersubr pop pop rmoveto 100 hlineto 50 vlineto closepath";
    let mut warnings = Vec::new();
    let ps = read_type1(&plain_type1(clear, private, program), &mut warnings).unwrap();
    // 500 + 25 + 50.25 is 575.25; (10 + 1 + 2, 20 + 10 + 20) is (13, 50).
    assert!(ps.dump_glyphs().contains("{A,0x41,\n  575 width\n  13 50 move\n  113 50 line\n  113 100 line\n  endchar}"), "{}", ps.dump_glyphs());
    // -10/2 - 20/4 - 30/4 and 40/2 + 60/4 + 100/4.
    assert_eq!((ps.private.blue_values.as_slice(), ps.private.std_hw), (&[-17.5, 0.0][..], Some(60.0)));
    assert!(warnings.iter().any(|w| w.contains("default instance")), "{warnings:?}");

    // The same charstring without weights, and with too few operands for them, is reported.
    for (clear, program) in [("", program), (clear, "0 500 100 2 14 callothersubr pop hsbw")] {
        let mut warnings = Vec::new();
        read_type1(&plain_type1(clear, "", program), &mut warnings).unwrap();
        assert!(warnings.iter().any(|w| w.contains("A (a blend that does not fit")), "{warnings:?}");
    }
}
