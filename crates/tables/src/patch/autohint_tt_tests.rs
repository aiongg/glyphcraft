//! Replacing glyph programs in a font built in code.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use glyphcraft_compile::{Options, compile_ttf};
use glyphcraft_model::{Component, Font, Path, Shape};

use super::*;
use crate::sfnt;

/// Pushes a value and pops it: works in any font.
const FREE: [u8; 3] = [0xB0, 1, 0x21];
/// Calls function 0: needs the `fpgm` it was written for.
const CALLS: [u8; 3] = [0xB0, 0, 0x2B];

/// Glyph ids of `x`, `H` and the composite `xx`.
struct Ids {
    x: usize,
    h: usize,
    xx: usize,
}

/// An unhinted font with the boxes `x` and `H` and the composite `xx`, and with tables that
/// describe earlier hinting.
fn font() -> (SfntFont, Ids) {
    let mut f = Font::new("Patch Sans");
    for (name, top) in [("x", 500.0), ("H", 700.0)] {
        f.glyph_mut(name).unwrap().layers[0].shapes.push(Shape::Path(Path::rect(50.0, 0.0, 451.0, top)));
    }
    f.add_glyph("xx", Vec::new(), 600.0).unwrap();
    f.glyph_mut("xx").unwrap().layers[0].shapes.push(Shape::Component(Component::new("x", 0.0, 0.0)));
    let built = compile_ttf(&f, &Options::default()).unwrap();
    let gid = |name: &str| built.glyph_order.iter().position(|n| n == name).unwrap();
    let ids = Ids { x: gid("x"), h: gid("H"), xx: gid("xx") };
    let mut font = sfnt::read(&built.bytes, 0).unwrap();
    for tag in MEASURED_TABLES {
        font.insert(tag, vec![0; 8]);
    }
    (font, ids)
}

fn hinting(fpgm: &[u8], glyphs: &[(usize, &[u8])]) -> TtHinting {
    let mut hinting = TtHinting { cvt: vec![500, -12], fpgm: fpgm.to_vec(), prep: vec![0xB0, 0, 0x21], ..TtHinting::default() };
    hinting.glyphs = glyphs.iter().map(|(gid, p)| (*gid, SimpleGlyph { instructions: p.to_vec(), ..SimpleGlyph::default() })).collect();
    hinting.limits.max_stack_elements = 7;
    hinting.limits.max_function_defs = 1;
    hinting
}

fn glyph(font: &SfntFont, gid: usize) -> &[u8] {
    let (start, end) = glyph_ranges(font).unwrap()[gid];
    &font.get(GLYF).unwrap()[start..end]
}

fn own(font: &SfntFont, gid: usize) -> Vec<u8> {
    program(glyph(font, gid), gid).unwrap().to_vec()
}

fn maxp(font: &SfntFont, at: usize) -> u16 {
    be_u16(font.get(MAXP).unwrap(), at).unwrap()
}

#[test]
fn programs_go_into_the_glyphs_and_nothing_else_moves() {
    let (before, ids) = font();
    let run = hinting(&[0x2D], &[(ids.x, &FREE), (ids.h, &CALLS)]);
    let r = set_tt_hinting(&before, &run, &|_| true).unwrap();
    assert!(r.dropped.is_empty() && r.kept.is_empty());
    assert_eq!((own(&r.font, ids.x), own(&r.font, ids.h)), (FREE.to_vec(), CALLS.to_vec()));
    assert_eq!(tt_outlines(&r.font).unwrap(), tt_outlines(&before).unwrap(), "every point is where it was");
    assert_eq!(tt_outlines(&before).unwrap()[ids.xx], TtOutline::Composite);
    assert_eq!(glyph(&r.font, ids.xx), glyph(&before, ids.xx));

    let changed = [GLYF, *b"loca", HEAD, MAXP, *b"gasp"];
    for (tag, data) in before.tables.iter().filter(|(t, _)| !changed.contains(t) && !MEASURED_TABLES.contains(t)) {
        assert_eq!(r.font.get(*tag), Some(data.as_slice()), "{}", crate::sfnt::tag_str(*tag));
    }
    assert!(MEASURED_TABLES.iter().all(|t| r.font.get(*t).is_none()));
    assert_eq!(r.font.get(*b"cvt "), Some(&[1, 244, 255, 244][..]));
    assert_eq!((maxp(&r.font, 14), maxp(&r.font, 20), maxp(&r.font, 24), maxp(&r.font, 26)), (1, 1, 7, 3));
    let flags = be_u16(r.font.get(HEAD).unwrap(), 16).unwrap();
    assert_eq!(flags & (DEPENDS_ON_SIZE | INTEGER_PPEM | ALTERS_ADVANCES), DEPENDS_ON_SIZE | INTEGER_PPEM);

    assert_eq!(set_tt_hinting(&r.font, &run, &|_| true).unwrap().font, r.font, "a second run changes nothing");

    // Without a program from the autohinter a selected glyph has none; Dehint gives the
    // outlines back without any hinting table.
    let fewer = set_tt_hinting(&r.font, &hinting(&[0x2D], &[(ids.x, &FREE)]), &|_| true).unwrap();
    assert!(own(&fewer.font, ids.h).is_empty());
    let bare = remove_tt_hinting(&r.font, &|_| true).unwrap().font;
    assert_eq!(tt_outlines(&bare).unwrap(), tt_outlines(&before).unwrap());
    assert!(own(&bare, ids.x).is_empty() && PROGRAM_TABLES.iter().all(|t| bare.get(*t).is_none()));
    assert_eq!((maxp(&bare, 14), maxp(&bare, 24), maxp(&bare, 26)), (1, 0, 0));
}

#[test]
fn a_glyph_not_selected_keeps_only_a_program_that_still_works() {
    let (plain, ids) = font();
    let first = set_tt_hinting(&plain, &hinting(&[0x2D], &[(ids.x, &FREE), (ids.h, &CALLS)]), &|_| true).unwrap().font;
    let x_only = |gid: usize| gid == ids.x;
    let new: [u8; 5] = [0xB0, 1, 0x21, 0xB0, 1];

    let same = set_tt_hinting(&first, &hinting(&[0x2D], &[(ids.x, &new)]), &x_only).unwrap();
    assert_eq!((same.kept, same.dropped), (vec![ids.h], vec![]), "the same font programs");
    assert_eq!(glyph(&same.font, ids.h), glyph(&first, ids.h));

    let other = set_tt_hinting(&first, &hinting(&[0x2D, 0x2D], &[(ids.x, &new)]), &x_only).unwrap();
    assert_eq!((other.kept, other.dropped), (vec![], vec![ids.h]), "a call into the old fpgm");
    assert!(own(&other.font, ids.h).is_empty());

    // A program that stands on its own stays, and maxp still covers it.
    let h_only = |gid: usize| gid == ids.h;
    let mut small = hinting(&[0x2D, 0x2D], &[(ids.h, &[0x21])]);
    small.limits.max_stack_elements = 2;
    let kept = set_tt_hinting(&first, &small, &h_only).unwrap();
    assert_eq!((kept.kept, kept.dropped), (vec![ids.x], vec![]));
    assert_eq!((maxp(&kept.font, 24), maxp(&kept.font, 26)), (7, 3));

    // Dehinting one glyph leaves the font programs to the others.
    let one = remove_tt_hinting(&first, &x_only).unwrap();
    assert!(own(&one.font, ids.x).is_empty() && one.font.get(*b"fpgm").is_some());
    assert_eq!(own(&one.font, ids.h), CALLS);
}

#[test]
fn the_version_note_and_family_suffix_are_written_once() {
    let (plain, ids) = font();
    let texts = |font: &SfntFont, id: u16| -> Vec<String> {
        names::parse(font.get(NAME).unwrap()).unwrap().1.into_iter().filter(|r| r.id == id).filter_map(|r| r.text).collect()
    };
    let mut run = hinting(&[0x2D], &[(ids.x, &FREE)]);
    run.version_suffix = Some("; GlyphCraft TrueType autohinter (--symbol)".into());
    run.family_suffix = Some(" Hinted".into());
    let once = set_tt_hinting(&plain, &run, &|_| true).unwrap().font;
    assert!(!texts(&once, 5).is_empty() && texts(&once, 5).iter().all(|t| t.ends_with(" autohinter (--symbol)")), "{:?}", texts(&once, 5));
    assert!(texts(&once, 1).iter().all(|t| t == "Patch Sans Hinted"), "{:?}", texts(&once, 1));
    assert_eq!(set_tt_hinting(&once, &run, &|_| true).unwrap().font, once);

    run.version_suffix = None;
    let without = set_tt_hinting(&once, &run, &|_| true).unwrap().font;
    assert_eq!(texts(&without, 5), texts(&plain, 5), "a run without the note removes the earlier one");
}

#[test]
fn fonts_whose_programs_cannot_be_replaced_are_refused() {
    let (plain, ids) = font();
    let run = hinting(&[0x2D], &[(ids.x, &FREE)]);
    let refused = |change: &dyn Fn(&mut SfntFont)| {
        let mut font = plain.clone();
        change(&mut font);
        tt_outlines(&font).and_then(|_| set_tt_hinting(&font, &run, &|_| true)).unwrap_err().to_string()
    };
    assert!(refused(&|f| f.insert(*b"gvar", vec![0; 20])).contains("variable"));
    assert!(refused(&|f| drop(f.remove(GLYF))).contains("glyf"));
    // Damaged data is an error, not a panic.
    refused(&|f| f.insert(MAXP, vec![0, 0, 0x50, 0]));
    refused(&|f| f.insert(*b"loca", vec![0; 4]));
    refused(&|f| {
        let mut glyf = f.get(GLYF).unwrap().to_vec();
        glyf.truncate(20);
        f.insert(GLYF, glyf);
    });
}
