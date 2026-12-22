//! UFO sources of AFDKO's `tx` tests that broke its reader once, opened and compiled to a CFF
//! font (P12.tests.14).
//!
//! The cases and their files are those of `tests/tx_test.py` and `tests/tx_data` in AFDKO
//! (<https://github.com/adobe-type-tools/afdko>, Apache License 2.0, Copyright 2014-2024 Adobe,
//! commit 21f20b682c23d937892e4929a0deae4b69418b6e), read from `corpus/`; without it the test is
//! skipped. A case compares the outlines with the Type 1 font the suite expects, or checks that the
//! source is read, with the warning it deserves, or refused with a message. One run reports every
//! case that fails, by name.
//!
//! Where ours differs from tx on purpose: a property list that is not well formed is refused, where
//! tx reads past the fault; data a CID-keyed font lacks (a CID, a sub-font of a glyph) gives a
//! warning, where tx stops; quadratic curves are converted. Left out: the cases whose expected
//! outlines come from the layer of processed glyphs AFDKO's tools write, which only they read, and
//! the hints and dictionary values, which `P12.tests.15` compares.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing, clippy::string_slice)]

use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};

use glyphcraft_compile::{Compiled, Flavour, Options, compile};
use glyphcraft_engine::io::open;
use glyphcraft_tables::SfntFont;
use glyphcraft_tables::convert::read_postscript;
use glyphcraft_tables::text::{GLYPHS_VIEW, GlyphDetail, ViewOptions, view};

/// Sources whose glyphs draw as the expected Type 1 font of the same name draws them.
const SAME: &[&str] = &[
    "trademark",
    "bug705", // Guidelines.
    "fontmatrix-unitsperem",
    "ufo-advance-height-weight", // bug 1673: `height` before `width`.
    "ufo-fontinfo-parsing/missing-width",
    "ufo-fontinfo-parsing/version-major-dup",
    "ufo-fontinfo-parsing/version-minor-only",
    "ufo-glifs-parsing/dup-glif",
    "ufo-glifs-parsing/empty-flexlist",
    "ufo-glifs-parsing/empty-stems",
    "ufo-glifs-parsing/empty-stems-2",
    "ufo-glifs-parsing/flex",
    "ufo-glifs-parsing/flex3",
    "ufo-glifs-parsing/missing-autohint",
    "ufo-glifs-parsing/missing-autohint-2",
    "ufo-glifs-parsing/missing-contours",
    "ufo-glifs-parsing/missing-flexlist",
    "ufo-glifs-parsing/missing-hintsetlist",
    "ufo-glifs-parsing/missing-point-tag",
    "ufo-glifs-parsing/missing-stems",
    "ufo-glifs-parsing/one-stem-hstem",
    "ufo-glifs-parsing/one-stem-hstem3",
    "ufo-glifs-parsing/wrong-amount-stems-hstem",
    "ufo-glifs-parsing/wrong-amount-stems-hstem3",
    "ufo-glifs-parsing/wrong-type-stem-hstem",
];

/// Sources that are read and compiled, with a part of a warning (none when empty).
const READ: &[(&str, &str)] = &[
    ("bug1396_unknown_key_string", ""),
    ("bug1467_unknown_key_array", ""),
    ("bug701", ""), // `<dict/>`.
    ("bug473", "`f:a` is written to the font as"),
    ("nonCIDKeyed_nonFDArrayDict", ""),
    ("ufo2-noPSname", ""),
    ("ufo3-noPSname", ""),
    ("ufo-fontinfo-parsing/missing-fontinfoplist", ""),
    ("ufo-libplist-parsing/missing-libplist-namekeyed", ""),
    ("ufo-libplist-parsing/missing-libplist-cidkeyed", ""),
    ("ufo-libplist-parsing/duplicate-gliforder", ""),
    ("ufo-libplist-parsing/empty-dict", ""),
    ("ufo-libplist-parsing/missing-cidfontname", ""),
    ("ufo-libplist-parsing/missing-cidmap", "the CID map leaves out `cid00000`"),
    ("ufo-libplist-parsing/num_fdarrays_fdselect_mismatch", ""),
    ("ufo-contentsplist-parsing/not-in-default", "foo"),
    ("ufo-glifs-parsing/missing-glif", "missing (missing.glif)"),
    ("ufo-glifs-parsing/qcurve-glyph", ""),
    ("ufo-glifs-parsing/FDArraySelect.17.VKana_subset", "the CID map leaves out `monkey`"),
    ("ufo-groups-parsing/groups-keyname-missing", "belong to no sub-font"),
    ("ufo-groups-parsing/groups-missing-cidkeyed", "belong to no sub-font"),
];

/// Sources that are refused, with a part of the message.
const REFUSED: &[(&str, &str)] = &[
    ("cidkeyed_missing_lib/missing_CID", "`com.adobe.type.postscriptCIDMap` gives the glyph `cid00000` no CID"),
    ("ufo-contentsplist-parsing/empty-parse", "glyphs/contents.plist"),
    ("ufo-contentsplist-parsing/unable-to-parse", "glyphs/contents.plist"),
    ("ufo-contentsplist-parsing/wrong-type", "not `<plist>`"),
    ("ufo-contentsplist-parsing/wrong-keyvalue-type-int", "`foo` has no file name"),
    ("ufo-fontinfo-parsing/garbage-unitsPerEm", "is not a whole number"),
    ("ufo-fontinfo-parsing/missing-key-name", "fontinfo.plist"),
    ("ufo-fontinfo-parsing/missing-key-value", "fontinfo.plist"),
    ("ufo-glifs-parsing/empty-contour-point", "`<point>` has no `x`"),
    ("ufo-glifs-parsing/null-component-filepath", "is not a file name"),
    ("ufo-glifs-parsing/null-filepath-glyph", "glyphs/contents.plist"),
    ("ufo-groups-parsing/groups-fdselect-not-parseable-index", "does not name a sub-font index"),
    ("ufo-libplist-parsing/ros-key/missing-registry-value", "not Registry-Ordering-Supplement"),
    ("ufo-libplist-parsing/ros-key/missing-ordering-value", "not Registry-Ordering-Supplement"),
    ("ufo-libplist-parsing/ros-key/missing-supplement-value", "not Registry-Ordering-Supplement"),
    ("ufo-libplist-parsing/ros-key/missing-ros-value", "not Registry-Ordering-Supplement"),
];

fn suite() -> Option<PathBuf> {
    let root = std::env::var_os("GLYPHCRAFT_CORPUS").map_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus"), PathBuf::from);
    let dir = root.join("afdko/tests/tx_data");
    if dir.is_dir() {
        return Some(dir);
    }
    eprintln!("skipped: no {}", dir.display());
    None
}

/// The source compiled as it is drawn, and every warning of reading and compiling it.
fn built(dir: &Path, name: &str) -> Result<(Compiled, Vec<String>), String> {
    let (font, mut warnings) = open(&dir.join("input").join(format!("{name}.ufo")), None).map_err(|e| e.to_string())?;
    let target = font.default_target().map_err(|e| e.to_string())?;
    let options = Options { remove_overlap: false, keep_direction: true, skip_features: true, ..Options::default() };
    let out = compile(&font, &target, Flavour::Cff, &options).map_err(|e| e.to_string())?;
    warnings.extend(out.warnings.iter().cloned());
    Ok((out, warnings))
}

/// Each glyph's width and path, by name.
fn drawings(font: &SfntFont) -> Result<BTreeMap<String, String>, String> {
    let options = ViewOptions { view: GLYPHS_VIEW.into(), glyph_detail: GlyphDetail::Long, no_hints: true, ..ViewOptions::default() };
    let dump = view(font, &options).map_err(|e| e.to_string())?;
    let glyph = |g: &str| Some((g.split_once('{')?.1.split_once(',')?.0.to_string(), g.split_once('\n')?.1.trim_end().to_string()));
    Ok(dump.split("\nglyph[").skip(1).filter_map(glyph).collect())
}

fn same(dir: &Path, name: &str) -> Result<(), String> {
    let (out, _) = built(dir, name)?;
    let bytes = std::fs::read(dir.join("expected_output").join(format!("{name}.pfa"))).map_err(|e| e.to_string())?;
    let mut want = drawings(&read_postscript(&bytes).map_err(|e| e.to_string())?.font)?;
    let mut got = drawings(&glyphcraft_tables::read(&out.bytes, 0).map_err(|e| e.to_string())?)?;
    if out.warnings.iter().any(|w| w.contains("has no `.notdef` glyph")) {
        // Each tool draws its own.
        want.remove(".notdef");
        got.remove(".notdef");
    }
    if want.is_empty() {
        return Err("the expected font has no glyphs".into());
    }
    let names: std::collections::BTreeSet<&String> = want.keys().chain(got.keys()).collect();
    let differ: Vec<String> = names
        .into_iter()
        .filter(|n| want.get(*n) != got.get(*n))
        .map(|n| format!("{n}: expected {:?}, found {:?}", want.get(n), got.get(n)))
        .collect();
    if differ.is_empty() { Ok(()) } else { Err(differ.join("; ")) }
}

/// The glyph a CID-keyed source has on CID 0 is glyph 0, as it is drawn, and every glyph has its CID.
fn cid_zero(dir: &Path) -> Result<(), String> {
    let (out, warnings) = built(dir, "cid_roundtrip/testCID")?;
    let dump = drawings(&glyphcraft_tables::read(&out.bytes, 0).map_err(|e| e.to_string())?)?;
    let first = dump.get(".notdef").cloned().unwrap_or_default();
    let last_cid = dump.keys().next_back().cloned().unwrap_or_default();
    let found =
        (out.glyph_order.len(), out.glyph_order.first().map(String::as_str), last_cid.as_str(), first.starts_with("  1000 width\n  100 -120 move\n"));
    if found != (135, Some("cid00000"), "cid34468", true) {
        return Err(format!("{found:?}: {first}"));
    }
    match warnings.iter().find(|w| w.contains("cid00000") || w.contains(".notdef")) {
        Some(w) => Err(format!("warns: {w}")),
        None => Ok(()),
    }
}

#[test]
fn tx_ufo_sources_draw_read_or_fail_as_expected() {
    let Some(dir) = suite() else { return };
    let dir = dir.as_path();
    let mut failed = Vec::new();
    let mut check = |name: &str, run: &dyn Fn() -> Result<(), String>| {
        let outcome = catch_unwind(AssertUnwindSafe(run)).unwrap_or_else(|_| Err("panicked".into()));
        if let Err(message) = outcome {
            failed.push(format!("{name}: {}", message.chars().take(600).collect::<String>()));
        }
    };
    for name in SAME {
        check(name, &|| same(dir, name));
    }
    for (name, warning) in READ {
        check(name, &|| {
            let (_, warnings) = built(dir, name)?;
            if warning.is_empty() || warnings.iter().any(|w| w.contains(warning)) {
                Ok(())
            } else {
                Err(format!("no warning says `{warning}`: {warnings:?}"))
            }
        });
    }
    for (name, message) in REFUSED {
        check(name, &|| match built(dir, name) {
            Err(e) if e.contains(message) => Ok(()),
            Err(e) => Err(format!("fails with `{e}`, not with `{message}`")),
            Ok(_) => Err(format!("is accepted; expected a failure with `{message}`")),
        });
    }
    check("cid_roundtrip/testCID", &|| cid_zero(dir));
    assert!(failed.is_empty(), "{} cases fail:\n{}", failed.len(), failed.join("\n"));
}
