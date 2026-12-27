#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_model::Font;
use glyphcraft_spacing::kerning::GroupSide;

use super::*;

/// The default test font (`A`–`Z`, `a`–`z` at 600, `space` at 250) with `dieresiscomb` (no
/// character), `odieresis`, `exclamdown`, `exclam` and `slash`.
fn font() -> Font {
    let mut f = Font::new("Text");
    f.add_glyph("dieresiscomb", vec![], 0.0).unwrap();
    f.add_glyph("odieresis", vec![0xF6], 600.0).unwrap();
    f.add_glyph("exclamdown", vec![0xA1], 300.0).unwrap();
    f.add_glyph("exclam", vec![0x21], 300.0).unwrap();
    f.add_glyph("slash", vec![0x2F], 400.0).unwrap();
    f
}

fn kern(f: &mut Font, direction: Direction, first: &str, second: &str, value: f64) {
    direction.table_mut(Arc::make_mut(&mut f.kerning)).set("m01", first, second, value);
}

fn names(layout: &Layout) -> Vec<Option<&str>> {
    layout.placed.iter().map(|p| p.glyph.as_deref()).collect()
}

fn text(f: &Font, s: &str) -> Text {
    Text::from_display_string(f, s).unwrap()
}

#[test]
fn display_strings_read_name_escapes_and_write_back() {
    let f = font();
    let t = text(&f, "o/dieresiscomb ö");
    assert_eq!(
        t.items(),
        [Item::Glyph { name: "o".into(), typed: Some('o') }, Item::glyph("dieresiscomb"), Item::Glyph { name: "odieresis".into(), typed: Some('ö') },],
        "a space after a name ends it and is dropped"
    );
    assert_eq!(t.to_display_string(&f), "o/dieresiscomb ö");

    let t = text(&f, "/exclamdown Hola /Placeholder/exclam\nsecond line");
    assert_eq!(t.len(), 1 + 5 + 2 + 1 + 11);
    assert_eq!(t.items()[6], Item::Placeholder);
    assert_eq!(t.items()[7], Item::glyph("exclam"));
    assert_eq!(t.items()[8], Item::LineBreak);
    assert_eq!(t.to_display_string(&f), "/exclamdown Hola /Placeholder/exclam\nsecond line");

    // A bare slash is the slash character; an unneeded space after a name is not written back.
    let t = text(&f, "a/ b//A /B");
    assert_eq!(t.items()[1], Item::Glyph { name: "slash".into(), typed: Some('/') });
    assert_eq!(t.items()[2], Item::Glyph { name: "b".into(), typed: Some('b') });
    assert_eq!(t.items()[3], Item::Glyph { name: "slash".into(), typed: Some('/') });
    assert_eq!(t.to_display_string(&f), "a/ b//A/B");
    assert_eq!(text(&f, &t.to_display_string(&f)).items(), t.items());

    // Names the font lacks and characters no glyph encodes are kept.
    let t = text(&f, "/nosuch é\r\n");
    assert_eq!(t.items(), [Item::glyph("nosuch"), Item::Missing('é'), Item::LineBreak]);
    assert_eq!(t.to_display_string(&f), "/nosuch é\n");
    let l = layout(&f, "m01", &t, &Options::default()).unwrap();
    assert_eq!(names(&l), [None, None, None]);
    assert_eq!(l.placed[1].advance, 500.0, "a missing character takes half the em");

    assert_eq!(text(&f, "A/dieresiscomb").to_plain_text(&f), "A", "a glyph without a character has no plain text");
    let long = format!("/{}", "x".repeat(300));
    assert!(matches!(Text::from_display_string(&f, &long), Err(TextError::NameTooLong { .. })));
}

#[test]
fn placeholders_show_the_glyph_after_the_cursor() {
    let f = font();
    let mut t = text(&f, "n/Placeholder n");
    assert_eq!(t.current_glyph(), Some("n"));
    t.insert(3, vec![Item::Glyph { name: "o".into(), typed: Some('o') }]).unwrap();
    t.set_cursor(3);
    assert_eq!(t.current_glyph(), Some("o"));
    let l = layout(&f, "m01", &t, &Options::default()).unwrap();
    assert_eq!(names(&l), [Some("n"), Some("o"), Some("n"), Some("o")]);
    // Next to a placeholder, the current glyph stays; at the end, it is the glyph before.
    t.set_cursor(1);
    assert_eq!(t.current_glyph(), Some("o"));
    assert_eq!(t.to_plain_text(&f), "nono");
    t.set_cursor(4);
    assert_eq!(t.current_glyph(), Some("o"));
    t.set_cursor(2);
    assert_eq!(t.current_glyph(), Some("n"));
    assert_eq!(t.to_plain_text(&f), "nnno");
}

#[test]
fn right_to_left_reverses_each_line_and_kerns_from_its_own_table() {
    let mut f = font();
    kern(&mut f, Direction::Ltr, "A", "V", -50.0);
    kern(&mut f, Direction::Rtl, "A", "V", -77.0);
    let t = text(&f, "AV\nA");
    let rtl = Options { direction: Direction::Rtl, ..Options::default() };
    let l = layout(&f, "m01", &t, &rtl).unwrap();
    let (a, v) = (&l.placed[0], &l.placed[1]);
    assert_eq!((a.x, a.y), (-600.0, 0.0), "the first glyph ends at x = 0");
    assert_eq!(v.x, -600.0 - 600.0 + 77.0, "the second glyph stands to its left, kerned");
    assert_eq!(v.kern, -77.0);
    assert_eq!(l.placed[3].x, -600.0, "each line starts again at the right");
    assert!(l.placed[3].y < 0.0);
    assert_eq!(l.hit(-100.0, 100.0), 0, "the right half of the first glyph is before it");
    assert_eq!(l.hit(-500.0, 100.0), 1);
    assert_eq!(l.caret(1), (-523.0, 0.0), "the cursor stands at the start of the kerned glyph");
}

#[test]
fn bidi_keeps_latin_words_in_order_in_right_to_left_text() {
    let mut f = font();
    f.add_glyph("alef", vec![0x5D0], 500.0).unwrap();
    f.add_glyph("bet", vec![0x5D1], 450.0).unwrap();
    f.add_glyph("one", vec![0x31], 550.0).unwrap();
    f.add_glyph("two", vec![0x32], 550.0).unwrap();
    kern(&mut f, Direction::Ltr, "f", "o", -40.0);
    kern(&mut f, Direction::Rtl, "f", "o", -99.0);
    kern(&mut f, Direction::Rtl, "alef", "space", -30.0);
    let t = text(&f, "\u{5d0} brown fox \u{5d1} 12");
    let x = |l: &Layout, i: usize| l.placed[i].x;

    // Without bidi every letter runs right to left, the Latin ones reversed.
    let plain = layout(&f, "m01", &t, &Options { direction: Direction::Rtl, ..Options::default() }).unwrap();
    assert!(x(&plain, 3) < x(&plain, 2));

    let l = layout(&f, "m01", &t, &Options { direction: Direction::Rtl, bidi: true, ..Options::default() }).unwrap();
    // alef ␣ b r o w n ␣ f o x ␣ bet ␣ 1 2: the runs right to left, letters and digits in order.
    let latin: Vec<f64> = (2..7).chain(8..11).map(|i| x(&l, i)).collect();
    assert!(latin.windows(2).all(|p| p[0] < p[1]), "brown fox reads left to right: {latin:?}");
    assert_eq!(x(&l, 0), -500.0, "alef starts the line at the right");
    assert_eq!(x(&l, 1), -500.0 - 250.0 + 30.0, "the space after it kerns from the right-to-left table");
    assert_eq!(x(&l, 10) + 600.0, x(&l, 1), "the Latin run ends where the space begins");
    assert_eq!(x(&l, 9) - x(&l, 8), 600.0 - 40.0, "f o kerns from the left-to-right table");
    assert_eq!(l.placed[9].kern, -40.0);
    assert!(x(&l, 12) < x(&l, 2), "bet stands left of the Latin run");
    assert!(x(&l, 14) < x(&l, 15) && x(&l, 15) < x(&l, 12), "the number reads left to right, left of bet");
    assert_eq!(x(&l, 14), -l.lines[0].length, "the line ends at its length");

    // An embedding gives a range its own direction: a left-to-right range holding a Hebrew word
    // and a Latin word sets them left to right.
    let t = text(&f, "\u{5d0}\u{5d1} fox");
    let embeddings = [Embedding { items: 0..6, rtl: false }];
    let l = layout(&f, "m01", &t, &Options { direction: Direction::Rtl, bidi: true, embeddings: &embeddings, ..Options::default() }).unwrap();
    assert!(x(&l, 1) < x(&l, 0), "the Hebrew letters still read right to left");
    assert!(x(&l, 0) < x(&l, 3), "the Hebrew word stands left of the Latin one");
    // Ranges are taken in order of their start, whatever their order in the list.
    let listed_later = [Embedding { items: 4..6, rtl: true }, Embedding { items: 0..6, rtl: false }];
    let later = layout(&f, "m01", &t, &Options { direction: Direction::Rtl, bidi: true, embeddings: &listed_later, ..Options::default() }).unwrap();
    assert_eq!(later.placed, l.placed);
    let l = layout(&f, "m01", &t, &Options { direction: Direction::Rtl, bidi: true, ..Options::default() }).unwrap();
    assert!(x(&l, 3) < x(&l, 1), "without it, the Latin word stands left");
}

/// The test font with `alef` (500), `bet` (450), `gimel` (400), `one` and `two` (550) and
/// `acutecomb` (0, a combining mark).
fn bidi_font() -> Font {
    let mut f = font();
    f.add_glyph("alef", vec![0x5D0], 500.0).unwrap();
    f.add_glyph("bet", vec![0x5D1], 450.0).unwrap();
    f.add_glyph("gimel", vec![0x5D2], 400.0).unwrap();
    f.add_glyph("one", vec![0x31], 550.0).unwrap();
    f.add_glyph("two", vec![0x32], 550.0).unwrap();
    f.add_glyph("acutecomb", vec![0x301], 0.0).unwrap();
    kern(&mut f, Direction::Ltr, "f", "o", -40.0);
    kern(&mut f, Direction::Rtl, "f", "o", -99.0);
    f
}

#[test]
fn bidi_lines_start_at_their_edge_and_a_trailing_space_kerns_with_nothing() {
    let mut f = bidi_font();
    kern(&mut f, Direction::Ltr, "x", "space", -100.0);
    // alef ␣ b r o w n ␣ f o x ␣ | j u m p s ⏎ | bet ␣ f o x ´: the first line wraps before
    // "jumps", so the space after "fox" trails it and takes the paragraph's level.
    let t = text(&f, "\u{5d0} brown fox jumps\n\u{5d1} fox\u{301}");
    let opts = Options { direction: Direction::Rtl, bidi: true, line_width: 7000.0, line_height: Some(1000.0), ..Options::default() };
    let l = layout(&f, "m01", &t, &opts).unwrap();
    let x = |i: usize| l.placed[i].x;
    let ranges: Vec<_> = l.lines.iter().map(|line| line.items.clone()).collect();
    assert_eq!(ranges, [0..12, 12..18, 18..24]);

    assert_eq!(x(0), -500.0, "alef ends the first line at x = 0");
    let latin: Vec<f64> = (2..7).chain(8..11).map(x).collect();
    assert!(latin.windows(2).all(|p| p[0] < p[1]), "brown fox reads left to right: {latin:?}");
    assert_eq!(l.placed[11].kern, 0.0, "the trailing space stands apart from x and does not kern with it");
    assert_eq!(x(10) + 600.0, -750.0, "the Latin run ends where the space after alef begins");
    assert_eq!(l.lines[0].length, 6050.0 - 40.0);
    assert_eq!(x(11), -l.lines[0].length, "the trailing space stands at the far left");

    assert_eq!(x(16) + 600.0, 0.0, "a line of Latin letters ends at x = 0");
    let jumps: Vec<f64> = (12..17).map(x).collect();
    assert!(jumps.windows(2).all(|p| p[0] < p[1]), "jumps reads left to right: {jumps:?}");
    assert_eq!(l.placed[12].y, -1000.0);

    assert_eq!(x(18), -450.0, "bet ends the third line at x = 0");
    assert_eq!(l.placed[18].y, -2000.0);
    assert_eq!(x(20), -l.lines[2].length, "fox starts the line at its length");
    assert_eq!(x(21) - x(20), 600.0 - 40.0, "f o kerns from the left-to-right table");
    assert_eq!(x(23), x(22) + 600.0, "the combining mark follows x, not the Hebrew letter");
}

#[test]
fn bidi_trailing_space_before_a_break_and_blank_lines_measure_their_own_items() {
    let mut f = bidi_font();
    kern(&mut f, Direction::Ltr, "x", "space", -100.0);
    // alef ␣ f o x ␣ ⏎ | ⏎ | ␣ ␣ ␣ ⏎ | bet
    let t = text(&f, "\u{5d0} fox \n\n   \n\u{5d1}");
    let opts = Options { direction: Direction::Rtl, bidi: true, line_height: Some(1000.0), ..Options::default() };
    let l = layout(&f, "m01", &t, &opts).unwrap();
    let ranges: Vec<_> = l.lines.iter().map(|line| line.items.clone()).collect();
    assert_eq!(ranges, [0..7, 7..8, 8..12, 12..13]);
    assert_eq!(l.placed[5].kern, 0.0, "the space before the break does not kern with x");
    assert_eq!(l.lines[1].length, 0.0, "an empty line has no length");
    assert_eq!(l.lines[2].length, 3.0 * 250.0, "a line of blanks is as long as its spaces");
}

#[test]
fn bidi_reverses_a_right_to_left_run_in_left_to_right_text_and_off_changes_nothing() {
    let f = bidi_font();
    let t = text(&f, "ab \u{5d0}\u{5d1}\u{5d2} cd");
    let l = layout(&f, "m01", &t, &Options { bidi: true, ..Options::default() }).unwrap();
    let xs: Vec<f64> = l.placed.iter().map(|p| p.x).collect();
    // a b ␣ alef bet gimel ␣ c d: the Hebrew run reads right to left.
    assert_eq!(xs, [0.0, 600.0, 1200.0, 2300.0, 1850.0, 1450.0, 2800.0, 3050.0, 3650.0]);

    // Without bidi every item follows the direction in text order, as in Edit View.
    let t = text(&f, "\u{5d0} fox\u{301} 12");
    let ltr = layout(&f, "m01", &t, &Options::default()).unwrap();
    let xs: Vec<f64> = ltr.placed.iter().map(|p| p.x).collect();
    assert_eq!(xs, [0.0, 500.0, 750.0, 1310.0, 1910.0, 2510.0, 2510.0, 2760.0, 3310.0]);
    let rtl = layout(&f, "m01", &t, &Options { direction: Direction::Rtl, ..Options::default() }).unwrap();
    let xs: Vec<f64> = rtl.placed.iter().map(|p| p.x).collect();
    assert_eq!(xs, [-500.0, -750.0, -1350.0, -1851.0, -2451.0, -2451.0, -2701.0, -3251.0, -3801.0]);
}

#[test]
fn bidi_orders_numbers_and_embeddings_as_the_unicode_algorithm_does() {
    let mut f = bidi_font();
    f.add_glyph("onearabic", vec![0x661], 500.0).unwrap();
    f.add_glyph("twoarabic", vec![0x662], 500.0).unwrap();
    let rtl = |t: &Text, embeddings: &[Embedding]| {
        layout(&f, "m01", t, &Options { direction: Direction::Rtl, bidi: true, embeddings, ..Options::default() }).unwrap()
    };
    // alef ␣ 1 2 ␣ 2 1 in a right-to-left paragraph reads, from the left: 21 12 alef.
    let t = text(&f, "\u{5d0} 12 21");
    let l = rtl(&t, &[]);
    let x = |i: usize| l.placed[i].x;
    assert!(x(5) < x(6) && x(6) < x(2) && x(2) < x(3) && x(3) < x(0), "{:?}", l.placed.iter().map(|p| p.x).collect::<Vec<_>>());
    assert_eq!(l.levels.as_deref(), Some(&[1, 1, 2, 2, 1, 2, 2][..]));

    // Arabic-Indic digits after a Latin word in left-to-right text stay in order, one level up.
    let t = text(&f, "ab \u{661}\u{662}");
    let l = layout(&f, "m01", &t, &Options { bidi: true, ..Options::default() }).unwrap();
    assert_eq!(l.levels.as_deref(), Some(&[0, 0, 0, 2, 2][..]));
    assert!(l.placed[3].x < l.placed[4].x);

    // An embedding reaching over a line break is closed before it and opened again after it: in
    // both lines alef stands left of c, which it does not without the embedding.
    let t = text(&f, "\u{5d0} c\n\u{5d0} c");
    let l = rtl(&t, &[Embedding { items: 0..7, rtl: false }]);
    assert!(l.placed[0].x < l.placed[2].x && l.placed[4].x < l.placed[6].x);
    assert_eq!(l.levels.as_deref(), Some(&[3, 2, 2, 1, 3, 2, 2][..]));
    let l = rtl(&t, &[]);
    assert!(l.placed[2].x < l.placed[0].x && l.placed[6].x < l.placed[4].x);
}

#[test]
fn vertical_text_uses_vertical_widths_and_origins() {
    let mut f = font();
    {
        let mut g = f.glyph_mut("A").unwrap();
        g.layers[0].info.vert_width = Some(700.0);
        g.layers[0].info.vert_origin = Some(50.0);
    }
    let t = text(&f, "AB");
    let l = layout(&f, "m01", &t, &Options { direction: Direction::Vertical, ..Options::default() }).unwrap();
    let (a, b) = (&l.placed[0], &l.placed[1]);
    assert_eq!(a.advance, 700.0);
    assert_eq!(b.advance, 1000.0, "without a vertical width the ascender to the descender");
    // The top of A's advance box (ascender 800 less the origin 50) sits at y = 0.
    assert_eq!((a.x, a.y), (-300.0, -750.0));
    assert_eq!(b.y, -700.0 - 800.0);
    assert_eq!(l.hit(0.0, -1000.0), 1);
    assert_eq!(l.caret(2), (0.0, -1700.0));
}

#[test]
fn lines_wrap_after_the_last_space_or_before_the_overflowing_glyph() {
    let f = font();
    let t = text(&f, "AA AA\nAAAA");
    let opts = Options { line_width: 2000.0, line_height: Some(1000.0), ..Options::default() };
    let l = layout(&f, "m01", &t, &opts).unwrap();
    let ranges: Vec<_> = l.lines.iter().map(|line| line.items.clone()).collect();
    assert_eq!(ranges, [0..3, 3..6, 6..9, 9..10]);
    assert_eq!(l.placed[3].offset, 0.0);
    assert_eq!(l.placed[3].y, -1000.0);
    assert_eq!(l.lines[0].length, 1450.0, "a space hangs at the end of its line");
    assert_eq!(l.hit(5000.0, -1000.0), 5, "past the end of a line is before its line break");
    assert_eq!(l.hit(650.0, -2000.0), 7);

    let one = layout(&f, "m01", &t, &Options { single_line: true, line_width: 1.0, ..opts }).unwrap();
    assert_eq!(one.lines.len(), 1, "the preview line neither wraps nor breaks");
    assert_eq!(one.placed[9].x, 600.0 * 7.0 + 250.0);
}

#[test]
fn kerning_modes() {
    let mut f = font();
    f.glyph_mut("V").unwrap().kern_groups.left = Some("V".into());
    f.glyph_mut("W").unwrap().kern_groups.left = Some("V".into());
    kern(&mut f, Direction::Ltr, "A", "@MMK_R_V", -50.0);
    let t = text(&f, "AWA");
    let x_of = |mode: KerningMode| {
        let l = layout(&f, "m01", &t, &Options { kerning: mode, ..Options::default() }).unwrap();
        (l.placed[1].x, l.placed[1].kern, l.placed[2].kern)
    };
    assert_eq!(x_of(KerningMode::None), (600.0, 0.0, 0.0));
    assert_eq!(x_of(KerningMode::Kerning), (550.0, -50.0, 0.0));
    assert_eq!(x_of(KerningMode::Locked), (550.0, -50.0, 0.0));
    let index = glyphcraft_spacing::kerning::KernIndex::new(&f);
    let l = layout(&f, "m01", &t, &Options { index: Some(&index), ..Options::default() }).unwrap();
    assert_eq!(l.placed[1].kern, -50.0);
    assert_eq!(GroupSide::Left.name(), "left");
    assert_eq!(KerningMode::from_name("locked"), Some(KerningMode::Locked));
}

#[test]
fn edits_stay_within_the_item_limit() {
    let f = font();
    let full = "a".repeat(MAX_ITEMS);
    let mut t = text(&f, &full);
    assert_eq!(t.len(), MAX_ITEMS);
    assert!(matches!(Text::from_display_string(&f, &format!("{full}a")), Err(TextError::TooManyItems { limit: MAX_ITEMS })));
    let before = t.clone();
    assert!(t.insert(5, vec![Item::Placeholder]).is_err());
    assert!(t.replace(5..20, vec![Item::Placeholder; 16]).is_err());
    assert!(t.delete(5..MAX_ITEMS + 1).is_err());
    assert_eq!(t, before, "a failed edit changes nothing");
    t.replace(5..20, vec![Item::Placeholder; 15]).unwrap();
    assert_eq!((t.len(), t.cursor()), (MAX_ITEMS, 20));
    t.select(2, 0);
    assert_eq!(t.selection(), 0..2);
    t.delete(t.selection()).unwrap();
    assert_eq!(t.len(), MAX_ITEMS - 2);
    assert!(Text::with_limit(MAX_PREVIEW_ITEMS + 1).is_err());
    assert!(layout(&f, "m01", &t, &Options { line_width: f64::NAN, ..Options::default() }).is_err());
    assert!(layout(&f, "nope", &t, &Options::default()).is_err());
}

#[test]
fn a_picked_layer_gives_its_glyph_its_width() {
    let mut f = font();
    f.glyph_mut("A").unwrap().layers.push(glyphcraft_model::Layer::new("alt", 900.0));
    let t = text(&f, "AB");
    let picked = std::collections::BTreeMap::from([("A".to_string(), "alt".to_string()), ("B".to_string(), "none".to_string())]);
    let l = layout(&f, "m01", &t, &Options { layers: Some(&picked), ..Options::default() }).unwrap();
    assert_eq!((l.placed[0].advance, l.placed[1].advance), (900.0, 600.0), "a layer the glyph lacks is ignored");
}

/// Items shown in another master kern among themselves in that master; a pair of two masters kerns in the text's.
#[test]
fn a_pair_kerns_in_the_master_both_items_show() {
    let mut f = font();
    let mut bold = f.masters[0].clone();
    bold.id = "m02".into();
    Arc::make_mut(&mut f.masters).push(bold);
    for name in ["A", "B"] {
        f.glyph_mut(name).unwrap().layers.push(glyphcraft_model::Layer::new("m02", 700.0));
    }
    kern(&mut f, Direction::Ltr, "A", "B", -10.0);
    Direction::Ltr.table_mut(Arc::make_mut(&mut f.kerning)).set("m02", "A", "B", -30.0);
    let mut t = text(&f, "ABAB");
    for item in [0, 1, 2] {
        assert!(t.set_layer(item, Some("m02")));
    }
    let l = layout(&f, "m01", &t, &Options::default()).unwrap();
    let kerns: Vec<f64> = l.placed.iter().map(|p| p.kern).collect();
    assert_eq!(kerns, [0.0, -30.0, 0.0, -10.0]);
    let master = |first| kerning_master(&f, "m01", &t, None, first, first + 1).map(|m| m.id.clone());
    assert_eq!((master(0).as_deref(), master(2).as_deref()), (Some("m02"), Some("m01")));
    // A layer picked for the glyph counts like an item's own.
    let picked = std::collections::BTreeMap::from([("B".to_string(), "m02".to_string())]);
    let l = layout(&f, "m01", &t, &Options { layers: Some(&picked), ..Options::default() }).unwrap();
    assert_eq!(l.placed[3].kern, -30.0);
    assert!(kerning_master(&f, "gone", &t, None, 0, 1).is_none());
}

/// An item's own layer moves with it through edits and gives that item, and no other, its width.
#[test]
fn insert_and_delete_keep_item_layers_aligned() {
    let mut f = font();
    f.glyph_mut("A").unwrap().layers.push(glyphcraft_model::Layer::new("alt", 900.0));
    let mut t = text(&f, "AAB");
    assert!(t.set_layer(1, Some("alt")));
    assert!(!t.set_layer(3, Some("alt")), "the text has no item 3");
    let layers = |t: &Text| (0..t.len()).map(|i| t.layer(i).map(str::to_string)).collect::<Vec<_>>();
    let own = Some("alt".to_string());
    t.insert(0, vec![Item::glyph("o"), Item::LineBreak]).unwrap();
    assert_eq!(layers(&t), [None, None, None, own.clone(), None]);
    t.delete(0..2).unwrap();
    t.replace(2..3, vec![Item::glyph("A"), Item::glyph("B")]).unwrap();
    assert_eq!(layers(&t), [None, own.clone(), None, None]);
    assert!(t.replace(0..9, Vec::new()).is_err());
    assert_eq!(layers(&t), [None, own, None, None], "a refused edit changes nothing");
    let picked = std::collections::BTreeMap::from([("A".to_string(), "m01".to_string())]);
    let l = layout(&f, "m01", &t, &Options { layers: Some(&picked), kerning: KerningMode::None, ..Options::default() }).unwrap();
    let advances: Vec<f64> = l.placed.iter().map(|p| p.advance).collect();
    assert_eq!(advances, [600.0, 900.0, 600.0, 600.0], "the item's own layer comes before the layer picked for its glyph");
    t.delete(1..2).unwrap();
    assert_eq!(layers(&t), [None, None, None]);
}

/// As an export maps them. A draft that nothing else stands for can still be typed.
#[test]
fn a_character_shows_the_exported_one_of_the_glyphs_with_its_code_point() {
    let mut f = Font { glyphs: Default::default(), ..Font::new("Drafts") };
    for (name, code, export) in [("a.old", 0x61, false), ("a", 0x61, true), ("a.late", 0x61, true), ("b.old", 0x62, false)] {
        f.add_glyph(name, vec![code], 500.0).unwrap();
        f.glyph_mut(name).unwrap().export = export;
    }
    let map = Charmap::new(&f);
    assert_eq!(['a', 'b', 'c'].map(|c| map.glyph(c).map(|name| &**name)), [Some("a"), Some("b.old"), None]);
}

#[test]
fn a_prefix_reads_the_first_items_only() {
    let f = font();
    let map = Charmap::new(&f);
    let bad = format!("/{}", "n".repeat(300));
    assert_eq!(parse_prefix(&map, &format!("AB{bad}"), 2).unwrap().0.len(), 2);
    assert!(parse_prefix(&map, &format!("AB{bad}"), 2).unwrap().1);
    assert!(!parse_prefix(&map, "AB", 2).unwrap().1);
    assert!(parse_prefix(&map, &format!("A{bad}"), 2).is_err());
}

/// Cursive attachment puts each glyph's `entry` anchor on the `exit` anchor of the glyph before it, with the kerning of the
/// two on top, and the rises add up along the chain. Glyphs of a left-to-right script leave the first one on the baseline
/// whichever way the text runs, as their lookup in the exported font does.
#[test]
fn cursive_attachment_joins_entry_to_exit_in_right_to_left_text() {
    let mut f = font();
    kern(&mut f, Direction::Rtl, "a", "b", -40.0);
    for (glyph, anchors) in
        [("a", vec![("exit", 50.0, 100.0)]), ("b", vec![("entry", 550.0, 300.0), ("exit", 20.0, 120.0)]), ("c", vec![("entry", 580.0, 100.0)])]
    {
        let mut g = f.glyphs.get_mut(glyph).unwrap();
        for (name, x, y) in anchors {
            g.layers[0].anchors.push(glyphcraft_model::Anchor::new(name, x, y));
        }
    }
    let t = text(&f, "abc");
    let options = Options { direction: Direction::Rtl, cursive: true, ..Options::default() };
    let l = layout(&f, "m01", &t, &options).unwrap();
    let (a, b, c) = (&l.placed[0], &l.placed[1], &l.placed[2]);
    // Each entry anchor lands on the exit anchor before it; the kerning closes the first pair by 40.
    assert_eq!((a.x + 50.0 + 40.0, a.y + 100.0), (b.x + 550.0, b.y + 300.0));
    assert_eq!(b.kern, -40.0);
    assert_eq!((b.x + 20.0, b.y + 120.0), (c.x + 580.0, c.y + 100.0));
    assert!(b.cursive && c.cursive && !a.cursive);
    assert_eq!(b.y, -200.0, "the rise follows the anchors");
    assert_eq!(c.y, -180.0, "rises add up along the chain");

    let plain = layout(&f, "m01", &t, &Options { direction: Direction::Rtl, ..Options::default() }).unwrap();
    assert_eq!(plain.placed[1].kern, -40.0, "without the option the pair is kerned");
}

/// What HarfBuzz makes of the exported font, glyph by glyph: letters left to right with kerning at a join, an accent between
/// two letters, a pair of anchors with a suffix, one that states its direction, and right-to-left letters, whose last one
/// stands on the baseline.
#[test]
fn the_line_joins_letters_where_the_exported_font_does() {
    let mut f = Font::new("Test");
    let glyphs: [(&str, Option<u32>, &[(&str, f64, f64)]); 9] = [
        ("a", None, &[("exit", 520.0, 100.0)]),
        ("b", None, &[("entry", 30.0, 0.0), ("exit", 560.0, 220.0)]),
        ("c", None, &[("entry", -20.0, 50.0), ("exit", 610.0, -40.0)]),
        ("e", None, &[("entry.1", 10.0, 300.0), ("exit.1", 500.0, 310.0)]),
        ("f", None, &[("entry.1", 40.0, 10.0), ("exit", 555.0, 77.0)]),
        ("g", None, &[("entry.RTL", 500.0, 10.0), ("exit.RTL", 20.0, 60.0)]),
        ("beh-ar", Some(0x628), &[("entry", 540.0, 10.0), ("exit", 10.0, 120.0)]),
        ("reh-ar", Some(0x631), &[("entry", 580.0, -30.0), ("exit", 25.0, -90.0)]),
        ("acutecomb", Some(0x301), &[]),
    ];
    for (name, code, anchors) in glyphs {
        if let Some(code) = code {
            f.add_glyph(name, vec![code], if name == "acutecomb" { 0.0 } else { 600.0 }).unwrap();
        }
        for (anchor, x, y) in anchors {
            f.glyph_mut(name).unwrap().layers[0].anchors.push(glyphcraft_model::Anchor::new(*anchor, *x, *y));
        }
    }
    kern(&mut f, Direction::Ltr, "a", "b", -40.0);
    kern(&mut f, Direction::Ltr, "b", "c", 25.0);
    kern(&mut f, Direction::Rtl, "beh-ar", "reh-ar", -35.0);
    let at = |text: &[&str], direction: Direction| -> Vec<(f64, f64)> {
        let mut t = Text::new();
        t.insert(0, text.iter().map(|g| Item::glyph(g)).collect()).unwrap();
        let options = Options { direction, cursive: true, ..Options::default() };
        layout(&f, "m01", &t, &options).unwrap().placed.iter().map(|p| (p.x, p.y)).collect()
    };
    let ltr = Direction::Ltr;
    assert_eq!(at(&["a", "b", "c", "a"], ltr), [(0.0, 0.0), (450.0, 100.0), (1055.0, 270.0), (1655.0, 0.0)]);
    let accented = at(&["a", "acutecomb", "b"], ltr);
    assert_eq!((accented[0], accented[2]), ((0.0, 0.0), (450.0, 100.0)));
    assert_eq!(at(&["e", "f", "a"], ltr)[1..], [(460.0, 300.0), (1060.0, 0.0)], "`a` has no entry");
    assert_eq!(at(&["g", "g"], ltr), [(0.0, -50.0), (-480.0, 0.0)]);
    let rtl = at(&["beh-ar", "reh-ar", "beh-ar"], Direction::Rtl);
    let from = rtl[2];
    assert_eq!(rtl.iter().map(|p| (p.0 - from.0, p.1)).collect::<Vec<_>>(), [(1050.0, -50.0), (515.0, 100.0), (0.0, 0.0)]);
}

#[test]
fn break_opportunities_keep_closing_punctuation_and_clusters_on_their_line() {
    let mut f = bidi_font();
    f.add_glyph("macroncomb", vec![0x304], 300.0).unwrap();
    let opts = Options { line_height: Some(1000.0), break_opportunities: true, ..Options::default() };
    let ranges = |l: &Layout| l.lines.iter().map(|line| line.items.clone()).collect::<Vec<_>>();

    // a b ␣ c d ␣ ) at 600, 600, 250, 600, 600, 250, 500 (missing): the parenthesis overflows
    // 3,000, and no line may start with it, so the line breaks after the first space.
    let t = text(&f, "ab cd )");
    let l = layout(&f, "m01", &t, &Options { line_width: 3000.0, ..opts }).unwrap();
    assert_eq!(ranges(&l), [0..3, 3..7]);
    let after_space = layout(&f, "m01", &t, &Options { line_width: 3000.0, break_opportunities: false, ..opts }).unwrap();
    assert_eq!(ranges(&after_space), [0..6, 6..7], "without opportunities the line breaks after the last space");

    // A word wider than the line breaks before the cluster that overflows: d with its macron.
    let t = text(&f, "abcd\u{304}e");
    let l = layout(&f, "m01", &t, &Options { line_width: 2500.0, ..opts }).unwrap();
    assert_eq!(ranges(&l), [0..3, 3..6]);
    assert_eq!((l.placed[3].x, l.placed[3].y), (0.0, -1000.0));

    // A hard break other than a line break ends its line too.
    let t = text(&f, "ab\u{2028}cd");
    let l = layout(&f, "m01", &t, &opts).unwrap();
    assert_eq!(ranges(&l), [0..3, 3..5]);
}

#[test]
fn a_mixed_direction_paragraph_breaks_first_and_each_line_is_reordered_on_its_own() {
    let f = bidi_font();
    // a b ␣ alef bet ␣ gimel alef ␣ c d in left-to-right text.
    let t = text(&f, "ab \u{5d0}\u{5d1} \u{5d2}\u{5d0} cd");
    let opts = Options { bidi: true, break_opportunities: true, line_height: Some(1000.0), ..Options::default() };
    let x = |l: &Layout, i: usize| l.placed[i].x;

    // On one line the Hebrew words form one run, reversed whole: the second word stands left of
    // the first.
    let one = layout(&f, "m01", &t, &opts).unwrap();
    assert_eq!(one.lines.len(), 1);
    assert!(x(&one, 6) < x(&one, 3), "{:?}", one.placed.iter().map(|p| p.x).collect::<Vec<_>>());

    // Broken after the first Hebrew word, each line reverses only its own part of the run.
    let l = layout(&f, "m01", &t, &Options { line_width: 3000.0, ..opts }).unwrap();
    let ranges: Vec<_> = l.lines.iter().map(|line| line.items.clone()).collect();
    assert_eq!(ranges, [0..6, 6..11]);
    let xs: Vec<f64> = l.placed.iter().map(|p| p.x).collect();
    assert_eq!(xs, [0.0, 600.0, 1200.0, 1900.0, 1450.0, 2400.0, 500.0, 0.0, 900.0, 1150.0, 1750.0]);
    assert_eq!(l.levels.as_deref(), Some(&[0, 0, 0, 1, 1, 0, 1, 1, 0, 0, 0][..]));
    assert_eq!(l.placed[6].y, -1000.0);
}

#[test]
fn words_end_at_spaces_and_line_breaks_and_the_edited_item_follows_the_cursor() {
    let f = font();
    let t = text(&f, "ab  cd\nef");
    // Forward: past the gap, then to the end of the next word; backward: to the start of the word before.
    assert_eq!(t.word_boundary(0, true), 2);
    assert_eq!(t.word_boundary(2, true), 6);
    assert_eq!(t.word_boundary(6, true), 9);
    assert_eq!(t.word_boundary(9, false), 7);
    assert_eq!(t.word_boundary(7, false), 4);
    assert_eq!(t.word_boundary(3, false), 0);
    assert_eq!(t.word_boundary(99, false), 7);
    // The glyph `space` entered by name ends a word as a typed space does.
    assert_eq!(text(&f, "a/space b").word_boundary(0, true), 1);

    let mut t = text(&f, "n/Placeholder o");
    t.set_cursor(1);
    assert_eq!(t.current_glyph(), Some("n"));
    // The placeholder after the cursor shows the current glyph, so it is the edited item.
    assert_eq!(t.edited_index(), Some(1));
    assert_eq!(t.item_glyph(1), Some("n"));
    t.set_cursor(3);
    assert_eq!((t.current_glyph(), t.edited_index()), (Some("o"), Some(2)));
    assert_eq!(t.item_glyph(9), None);
}

/// "ab אבג 12" in left-to-right text: a b ␣ alef bet gimel ␣ 1 2.
const MIXED: &str = "ab \u{5d0}\u{5d1}\u{5d2} 12";

#[test]
fn bidi_carets_visit_the_runs_in_logical_order_and_stand_on_each_items_leading_edge() {
    let f = bidi_font();
    let t = text(&f, MIXED);
    let l = layout(&f, "m01", &t, &Options { bidi: true, ..Options::default() }).unwrap();
    let p = &l.placed;
    // Left-to-right items: the left edge. Right-to-left items: the right edge.
    assert_eq!(l.caret(0).0, p[0].x);
    assert_eq!(l.caret(3).0, p[3].x + 500.0);
    assert_eq!(l.caret(4).0, p[4].x + 450.0);
    assert_eq!(l.caret(5).0, p[5].x + 400.0);
    assert_eq!(l.caret(7).0, p[7].x);
    // The end of the text stands at the line's far end, where the Hebrew run begins.
    assert_eq!(l.caret(9).0, p[3].x + 500.0);
    // The Hebrew run moves leftwards as the cursor moves forward through it.
    assert!(l.caret(3).0 > l.caret(4).0 && l.caret(4).0 > l.caret(5).0);
    // Arrow keys move one item in logical order whatever the run's direction.
    let mut i = 0;
    let mut visited = vec![i];
    while l.step(i, true) != i {
        i = l.step(i, true);
        visited.push(i);
    }
    assert_eq!(visited, (0..=9).collect::<Vec<_>>());
    assert_eq!(l.step(0, false), 0);
    assert_eq!(l.step(5, false), 4);
}

#[test]
fn bidi_hit_testing_takes_the_cursor_on_either_side_of_a_run_boundary() {
    let f = bidi_font();
    let t = text(&f, MIXED);
    let l = layout(&f, "m01", &t, &Options { bidi: true, ..Options::default() }).unwrap();
    let p = &l.placed;
    // The space (item 2) ends where the right-to-left run begins, which reads 12 ␣ gimel bet
    // alef from the left: the same point, two cursors.
    let boundary = p[2].x + 250.0;
    assert_eq!(boundary, p[7].x);
    assert_eq!(l.hit(boundary - 10.0, 0.0), 3, "after the space, before alef");
    assert_eq!(l.hit(boundary + 10.0, 0.0), 7, "before the digit 1");
    assert_eq!(l.hit(p[5].x + 10.0, 0.0), 6, "gimel's left half is its end side");
    assert_eq!(l.hit(p[3].x + 450.0, 0.0), 3);
    assert_eq!(l.hit(p[3].x + 50.0, 0.0), 4);
    assert_eq!(l.hit(-500.0, 0.0), 0);
    assert_eq!(l.hit(1.0e6, 0.0), 9);
    for i in 0..=9 {
        let (x, y) = l.caret(i);
        let back = l.hit(x, y);
        assert_eq!(l.caret(back).0, x, "index {i} came back as {back}");
    }
}

#[test]
fn bidi_hit_testing_in_right_to_left_text_and_across_lines() {
    let f = bidi_font();
    let t = text(&f, "\u{5d0}\u{5d1} ab\n\u{5d2} 12");
    let l = layout(&f, "m01", &t, &Options { direction: Direction::Rtl, bidi: true, line_height: Some(1000.0), ..Options::default() }).unwrap();
    let p = &l.placed;
    assert_eq!(l.caret(0).0, 0.0);
    assert_eq!(l.caret(1).0, p[1].x + 450.0);
    assert_eq!(l.caret(3).0, p[3].x);
    assert_eq!(l.hit(p[3].x + 10.0, 0.0), 3);
    assert_eq!(l.hit(-10.0, -1000.0), 6, "gimel's right half is before it");
    assert_eq!(l.caret(6), (p[6].x + 400.0, -1000.0));
}

#[test]
fn bidi_layout_of_edit_view_options_equals_text_preview_layout_on_twenty_mixed_strings() {
    let f = bidi_font();
    let words = ["ab", "\u{5d0}\u{5d1}", "12", "cd", "\u{5d2}", "x", "\u{5d0}\u{5d1}\u{5d2}", "21", "fo"];
    let strings: Vec<String> = (0..20usize)
        .map(|k| {
            let n = 2 + k % 4;
            (0..n).map(|j| words[(k * 7 + j * 3 + k / 3) % words.len()]).collect::<Vec<_>>().join(" ")
        })
        .collect();
    for direction in [Direction::Ltr, Direction::Rtl] {
        for s in &strings {
            let t = text(&f, s);
            let edit = Options { direction, bidi: true, ..Options::default() };
            let preview = Options { break_opportunities: true, ..edit };
            let (a, b) = (layout(&f, "m01", &t, &edit).unwrap(), layout(&f, "m01", &t, &preview).unwrap());
            assert_eq!(a.placed, b.placed, "{s:?} {direction:?}");
            assert_eq!(a.levels, b.levels, "{s:?} {direction:?}");
            assert_eq!(a.lines, b.lines, "{s:?} {direction:?}");
        }
    }
}

/// Text Preview's plain-text layout: a missing character is listed as fallback, each line's runs
/// follow the levels, and lines say why they end.
#[test]
fn preview_layout_lists_fallbacks_runs_and_line_ends() {
    let f = font();
    let what = preview::PreviewText {
        text: "ab \u{5d0}\u{5d1} cd\nef",
        vertical: false,
        rtl: Some(false),
        runs: &[],
        line_width: 10_000.0,
        index: None,
        measure: None,
    };
    let (text, layout) = preview::lay_out(&f, "m01", &what).unwrap();
    let mut drawn = Vec::new();
    let shaped = std::collections::HashMap::new();
    assert_eq!(preview::drawn(&text, &layout, &shaped, 0..layout.lines.len(), usize::MAX, &mut drawn), None);
    let fallbacks: Vec<(usize, char)> =
        drawn.iter().filter_map(|d| if let preview::Source::Fallback(c) = d.source { Some((d.item, c)) } else { None }).collect();
    assert_eq!(fallbacks, [(3, '\u{5d0}'), (4, '\u{5d1}')], "the Hebrew letters the font lacks");
    let runs = preview::runs(&layout, 0);
    assert!(runs.iter().any(|(r, level)| *r == (3..5) && *level == 1), "{runs:?}");
    let ends = preview::line_ends(what.text, &layout);
    assert_eq!(ends.last(), Some(&preview::LineEnd::End));
    assert!(ends.contains(&preview::LineEnd::Mandatory), "{ends:?}");
    assert!(preview::drawn(&text, &layout, &shaped, 0..layout.lines.len(), 2, &mut Vec::new()).is_some(), "a limit stops the list");
}

/// `\r\n` ends one line, as `\n` does, and each character keeps its item, so item numbers stay
/// character numbers. A `\r` alone is a line break too.
#[test]
fn preview_layout_breaks_one_line_at_a_carriage_return_and_line_feed() {
    let f = font();
    for (text, rtl) in [("ab\r\ncd\re", false), ("ab\r\ncd\re", true)] {
        let what = preview::PreviewText { text, vertical: false, rtl: Some(rtl), runs: &[], line_width: 10_000.0, index: None, measure: None };
        let (laid, layout) = preview::lay_out(&f, "m01", &what).unwrap();
        assert_eq!(laid.len(), text.chars().count());
        let lines: Vec<_> = layout.lines.iter().map(|l| (l.items.clone(), l.length)).collect();
        assert_eq!(lines, [(0..4, 1200.0), (4..7, 1200.0), (7..8, 600.0)], "rtl: {rtl}");
        let mut drawn = Vec::new();
        preview::drawn(&laid, &layout, &std::collections::HashMap::new(), 0..layout.lines.len(), usize::MAX, &mut drawn);
        assert_eq!(drawn.len(), 5, "the line ends draw nothing");
        assert_eq!(preview::line_ends(text, &layout), [preview::LineEnd::Mandatory, preview::LineEnd::Mandatory, preview::LineEnd::End]);
    }
}

/// The lists `/!` and `/:group` stand for are read no further than the text's limit, however often
/// the text names them.
#[test]
fn space_center_lists_stop_at_the_limit() {
    let mut f = font();
    let names: Vec<String> = (0..5_000).map(|i| format!("g{i}")).collect();
    for name in &names {
        f.add_glyph(name, vec![], 500.0).unwrap();
        f.glyph_mut(name).unwrap().kern_groups.left = Some("all".into());
    }
    let map = Charmap::new(&f);
    let cx = space_center::Context { current: None, selection: &names };
    for text in ["/!".repeat(5_000), "/:all".repeat(2_000)] {
        let started = std::time::Instant::now();
        let mut problems = Vec::new();
        let tokens = space_center::tokens(&f, &map, &text, &cx, 100, &mut problems);
        assert_eq!(tokens.len(), 100);
        assert_eq!(problems, ["the text is cut at 100 glyphs"]);
        assert!(started.elapsed() < std::time::Duration::from_secs(1), "took {:?}", started.elapsed());
    }
    // A list that fills the text exactly is not cut.
    let mut problems = Vec::new();
    assert_eq!(space_center::tokens(&f, &map, "/!", &cx, names.len(), &mut problems).len(), names.len());
    assert!(problems.is_empty(), "{problems:?}");
}

/// Kerning stands between an item and the one before it, which in a run against the layout's direction is on the item's
/// far side.
#[test]
fn a_kerned_gap_stands_between_its_two_glyphs_in_a_run_of_the_other_direction() {
    let mut f = bidi_font();
    kern(&mut f, Direction::Rtl, "alef", "bet", -30.0);
    // Left to right: a ␣ bet alef.
    let l = layout(&f, "m01", &text(&f, "a \u{5d0}\u{5d1}"), &Options { bidi: true, ..Options::default() }).unwrap();
    assert_eq!((l.placed[3].x, l.placed[2].x), (850.0, 1270.0));
    assert_eq!(edit_view::kerned(&l, (0.0, 100.0)), [([1270.0, 0.0, 1300.0, 100.0], true, false)]);
    // Right to left: f o ␣ alef, with f o kerned from the left-to-right table.
    let rtl = Options { direction: Direction::Rtl, bidi: true, ..Options::default() };
    let l = layout(&f, "m01", &text(&f, "\u{5d0} fo"), &rtl).unwrap();
    assert_eq!((l.placed[2].x, l.placed[3].x), (-1910.0, -1350.0));
    assert_eq!(edit_view::kerned(&l, (0.0, 100.0)), [([-1350.0, 0.0, -1310.0, 100.0], true, false)]);
}

/// A glyph entered by name and the glyph a placeholder shows take the direction of what they stand for.
#[test]
fn bidi_reads_glyphs_entered_by_name_and_placeholders_in_their_own_direction() {
    let mut f = bidi_font();
    for name in ["bet.fina", "alef_bet", "lam_alef-ar", "mystery"] {
        f.add_glyph(name, vec![], 300.0).unwrap();
    }
    f.add_glyph("lam-ar", vec![0x644], 350.0).unwrap();
    f.add_glyph("gimel.alt", vec![0xE001], 420.0).unwrap();
    let levels = |f: &Font, t: &Text| layout(f, "m01", t, &Options { bidi: true, ..Options::default() }).unwrap().levels;

    let t = text(&f, "a/alef/bet.fina b");
    let l = layout(&f, "m01", &t, &Options { bidi: true, ..Options::default() }).unwrap();
    assert_eq!(l.levels.as_deref(), Some(&[0, 1, 1, 0][..]));
    assert_eq!((l.placed[2].x, l.placed[1].x, l.placed[3].x), (600.0, 900.0, 1400.0), "bet.fina stands left of alef");

    // A ligature reads as its first component, a private-use code point says nothing.
    assert_eq!(levels(&f, &text(&f, "/alef_bet/lam_alef-ar/gimel.alt")).as_deref(), Some(&[1, 1, 1][..]));

    // A glyph nothing is known about is neutral until it stores a direction.
    let t = text(&f, "/mystery/mystery");
    assert_eq!(levels(&f, &t), None);
    f.glyph_mut("mystery").unwrap().info.direction = Some("RTL".into());
    assert_eq!(levels(&f, &t).as_deref(), Some(&[1, 1][..]));

    let mut t = text(&f, "a/Placeholder/Placeholder");
    t.set_current_glyph(Some("alef"));
    assert_eq!(levels(&f, &t).as_deref(), Some(&[0, 1, 1][..]));
    t.set_current_glyph(Some("n"));
    assert_eq!(levels(&f, &t), None);
}

/// Cursive attachment joins right-to-left runs in text of either direction, and no left-to-right run.
#[test]
fn cursive_attachment_follows_the_run_in_mixed_lines() {
    let mut f = bidi_font();
    for (name, entry, exit) in [
        ("alef", (480.0, 0.0), (20.0, 100.0)),
        ("bet", (400.0, 50.0), (10.0, 0.0)),
        ("a", (5.0, 0.0), (590.0, 30.0)),
        ("b", (8.0, 0.0), (580.0, 0.0)),
    ] {
        let mut g = f.glyph_mut(name).unwrap();
        g.layers[0].anchors.push(glyphcraft_model::Anchor::new("entry", entry.0, entry.1));
        g.layers[0].anchors.push(glyphcraft_model::Anchor::new("exit", exit.0, exit.1));
    }
    let t = text(&f, "ab \u{5d0}\u{5d1}");
    for direction in [Direction::Ltr, Direction::Rtl] {
        let l = layout(&f, "m01", &t, &Options { direction, bidi: true, cursive: true, ..Options::default() }).unwrap();
        let (alef, bet) = (&l.placed[3], &l.placed[4]);
        assert!(bet.cursive, "{direction:?}");
        assert_eq!((alef.x + 20.0, alef.y + 100.0), (bet.x + 400.0, bet.y + 50.0), "exit meets entry, {direction:?}");
        assert_eq!((alef.y, bet.y), (-50.0, 0.0), "the last letter stands on the baseline, {direction:?}");
        assert_eq!((l.placed[1].x, l.placed[1].y), (l.placed[0].x + 585.0, 30.0), "a b join left to right, {direction:?}");
    }
}

/// The cursor after a wrapped line's last item is the start of the next line; the item under the point is not.
#[test]
fn a_point_on_the_far_half_of_a_wrapped_lines_last_item_finds_that_item() {
    let f = font();
    let l = layout(&f, "m01", &text(&f, "ab cd"), &Options { line_width: 1500.0, ..Options::default() }).unwrap();
    assert_eq!(l.lines[0].items, 0..3);
    assert_eq!((l.hit(1400.0, 100.0), l.line_at(1400.0, 100.0)), (3, 0));
    assert_eq!(edit_view::item_at(&l, 1400.0, 100.0), Some(2));
}
