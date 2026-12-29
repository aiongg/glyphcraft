//! The ported layouts on fonts built in code: pages, glyphs per page, glyph order, the elements
//! each layout draws, links from the palette to the outline pages, and the font-set rows; the
//! dumper's sheets (synopsis, cmap, vertical origins, text, feature rules), `show`, `hide` and
//! the page header.

use std::sync::Arc;

use glyphcraft_compile::{Flavour, HintingOptions, Options, compile, compile_ttf};
use glyphcraft_model::{Font, Path, Shape, Snippet};

use crate::font::{self, Face};
use crate::page::{self, Document, Ink, Item};
use crate::vector::Segment;
use crate::{GlyphDrawing, GlyphPage, ProofFormat, ProofOptions, Sheet, proof};

/// A font with `.notdef` and the given glyphs, each a rectangle `x0..x1` by `0..700`.
fn model(family: &str, glyphs: &[(&str, u32, f64, f64)]) -> Font {
    let mut f = Font::new(family);
    f.glyphs.retain(|g| g.name == ".notdef");
    for &(name, cp, x0, x1) in glyphs {
        f.add_glyph(name, vec![cp], 600.0).unwrap();
        f.glyph_mut(name).unwrap().layers[0].shapes.push(Shape::Path(Path::rect(x0, 0.0, x1, 700.0)));
    }
    f
}

fn ttf(family: &str, glyphs: &[(&str, u32, f64, f64)]) -> Vec<u8> {
    compile_ttf(&model(family, glyphs), &Options::default()).unwrap().bytes
}

/// The same glyphs as CFF, hinted by the export's autohinter.
fn otf(family: &str, glyphs: &[(&str, u32, f64, f64)]) -> Vec<u8> {
    let f = model(family, glyphs);
    let options = Options { hinting: HintingOptions { autohint: true, strip: false }, ..Options::default() };
    compile(&f, &f.default_target().unwrap(), Flavour::Cff, &options).unwrap().bytes
}

const ABC: &[(&str, u32, f64, f64)] = &[("A", 0x41, 60.0, 540.0), ("B", 0x42, 70.0, 520.0), ("I", 0x49, 100.0, 180.0)];

fn layout(fonts: &[Vec<u8>], options: &ProofOptions) -> Document {
    let loaded: Vec<_> = fonts.iter().map(|b| font::load(b, 0).unwrap()).collect();
    let locations: Vec<_> = loaded.iter().map(|l| font::location(&font::font_ref(&l.sfnt).unwrap(), &[]).unwrap()).collect();
    let mut faces: Vec<Face<'_>> = loaded.iter().zip(&locations).map(|(l, loc)| Face::new(font::font_ref(&l.sfnt).unwrap(), loc).unwrap()).collect();
    for f in &mut faces {
        f.scale = options.scale.unwrap_or([1.0, 1.0]);
    }
    let gids = faces[0].resolve(&options.glyphs).unwrap();
    page::layout(&faces, &gids, options, None).unwrap()
}

fn sheet(sheet: Sheet) -> ProofOptions {
    ProofOptions { sheets: vec![sheet], sizes: Vec::new(), ..ProofOptions::default() }
}

/// The names of the glyphs a page is about, in drawing order.
fn primary(doc: &Document, page: usize) -> Vec<String> {
    doc.pages[page]
        .items
        .iter()
        .filter_map(|it| match it {
            Item::Glyph { glyph, primary: true, .. } => Some(doc.glyphs[*glyph].name.clone()),
            _ => None,
        })
        .collect()
}

fn labels(doc: &Document, page: usize) -> Vec<String> {
    doc.pages[page].items.iter().filter_map(|it| if let Item::Label { text, .. } = it { Some(text.clone()) } else { None }).collect()
}

/// How many items of each kind a page holds: a small snapshot of its frame.
fn summary(doc: &Document, page: usize) -> String {
    let mut n = [0usize; 7];
    for it in &doc.pages[page].items {
        let k = match it {
            Item::Glyph { .. } | Item::Art { .. } => 0,
            Item::Line { .. } => 1,
            Item::Rect { .. } | Item::Band { .. } => 2,
            Item::Point { .. } => 3,
            Item::Label { .. } => 4,
            Item::Link { .. } => 5,
            Item::Sample { .. } => 6,
        };
        n[k] += 1;
    }
    format!("glyph {}, line {}, rect {}, point {}, label {}, link {}, sample {}", n[0], n[1], n[2], n[3], n[4], n[5], n[6])
}

#[test]
fn boxes_hints_and_digi_follow_glyph_order_with_their_glyphs_per_page() {
    let font = vec![ttf("Tiles", ABC)];
    let order = [".notdef", "A", "B", "I"];

    let boxes = layout(&font, &sheet(Sheet::Boxes));
    assert_eq!(boxes.pages.len(), 1, "156 glyphs per page");
    assert_eq!(primary(&boxes, 0), order);
    // Per glyph: the glyph, four centre marks, the advance box, name and side bearings; then the title.
    assert_eq!(summary(&boxes, 0), "glyph 4, line 16, rect 4, point 0, label 9, link 0, sample 0");
    assert!(labels(&boxes, 0).iter().any(|l| l == "L = 60, R = 60 Width = 600"), "{:?}", labels(&boxes, 0));

    let hints = layout(&font, &sheet(Sheet::Hints));
    assert_eq!(hints.pages.len(), 1, "four glyphs per page");
    assert_eq!(primary(&hints, 0), order);
    let two = layout(&font, &ProofOptions { glyphs_per_page: Some(2), ..sheet(Sheet::Hints) });
    assert_eq!(two.pages.len(), 2);
    assert_eq!(primary(&two, 1), ["B", "I"]);

    let digi = layout(&font, &sheet(Sheet::Digi));
    assert_eq!(digi.pages.len(), 4, "one glyph per page");
    for (page, name) in order.iter().enumerate() {
        assert_eq!(primary(&digi, page), [*name], "the left copy is the glyph the page is about");
    }
    let page = &digi.pages[1].items;
    let copies = page.iter().filter(|it| matches!(it, Item::Glyph { glyph: 1, .. })).count();
    assert!(copies >= 2, "both copies of A are drawn");
    assert!(page.iter().any(|it| matches!(it, Item::Point { on_curve: true, .. })), "the right copy marks points");
    assert!(labels(&digi, 1).iter().any(|l| l == "P 0"), "the right copy labels contours");
}

#[test]
fn hints_layout_draws_the_stems_of_a_cff_font_and_filters_by_group() {
    let font = vec![otf("Hinted", ABC)];
    let options = ProofOptions { glyphs: vec!["I".into()], ..sheet(Sheet::Hints) };
    let doc = layout(&font, &options);
    let text = labels(&doc, 0);
    assert!(text.iter().any(|l| l.starts_with("v(100, 180)")), "the stem of I: {text:?}");
    assert!(text.iter().any(|l| l.starts_with("Hints:  ") && !l.starts_with("Hints:  0")), "{text:?}");
    // A group the glyph does not have hides every stem.
    let filtered = layout(&font, &ProofOptions { hint_groups: vec![7], ..options.clone() });
    assert!(!labels(&filtered, 0).iter().any(|l| l.starts_with("v(") || l.starts_with("h(")));
    // A TrueType font has no PostScript hints.
    let tt = layout(&[ttf("Plain", ABC)], &options);
    assert!(labels(&tt, 0).iter().any(|l| l == "Hints:  0 horiz: 0, vert: 0"));
}

#[test]
fn palette_with_outlines_links_each_cell_to_its_outline_page() {
    let font = vec![ttf("Linked", ABC)];
    let doc = layout(&font, &ProofOptions { sizes: vec![60.0], ..sheet(Sheet::GridWithOutlines) });
    assert_eq!(doc.pages.len(), 1 + 4, "one grid page, then one outline page per glyph");
    let links: Vec<usize> = doc.pages[0].items.iter().filter_map(|it| if let Item::Link { page, .. } = it { Some(*page) } else { None }).collect();
    assert_eq!(links, [1, 2, 3, 4]);
    for (i, target) in links.iter().enumerate() {
        assert_eq!(primary(&doc, *target), [doc.glyphs[i].name.clone()], "the link of cell {i} opens that glyph's page");
    }
    let pdf = proof(&font[0], 0, &ProofOptions { format: ProofFormat::Pdf, sizes: vec![60.0], ..sheet(Sheet::GridWithOutlines) }).unwrap();
    let annotations = pdf.files[0].windows(14).filter(|w| w == b"/Subtype /Link").count();
    assert_eq!(annotations, 4, "a link annotation per cell");
}

#[test]
fn compare_sets_one_row_per_font_sorted_by_glyph_count() {
    let big = ttf("Big", ABC);
    let small = ttf("Small", &[("A", 0x41, 60.0, 540.0)]);
    let doc = layout(&[big, small], &sheet(Sheet::Compare));
    assert_eq!(doc.pages.len(), 1);
    let text = labels(&doc, 0);
    assert_eq!(text[0], "Glyph group 1 of 1");
    assert!(text[1].ends_with(" 0") && text[1].contains("Small"), "the font with fewer glyphs comes first: {text:?}");
    assert!(text[2].ends_with(" 1") && text[2].contains("Big"), "{text:?}");
    let fonts: Vec<usize> =
        doc.pages[0].items.iter().filter_map(|it| if let Item::Glyph { glyph, .. } = it { Some(doc.glyphs[*glyph].font) } else { None }).collect();
    assert_eq!(fonts, [1, 1, 0, 0, 0, 0], "two glyphs of the small font, then four of the big one");
}

#[test]
fn black_turns_every_mark_black_or_grey() {
    let font = vec![ttf("Black", ABC)];
    let doc = layout(&font, &ProofOptions { black: true, ..sheet(Sheet::GlyphPerPage) });
    for it in doc.pages.iter().flat_map(|p| &p.items) {
        if let Item::Point { ink, .. } | Item::Line { ink, .. } | Item::Label { ink, .. } | Item::Rect { ink, .. } = it {
            assert!(matches!(ink, Ink::Text | Ink::Rgb([0x80, 0x80, 0x80])), "{ink:?}");
        }
    }
    let hints = layout(&font, &ProofOptions { black: true, ..sheet(Sheet::Hints) });
    for it in &hints.pages[0].items {
        if let Item::Rect { ink: Ink::Rgb(c), .. } = it {
            assert!(c[0] == c[1] && c[1] == c[2], "gray or black: {c:?}");
        }
    }
}

/// `ABC` with a ligature, an alternate and two kerning pairs.
fn features_font() -> Vec<u8> {
    let mut f = model("Feat", ABC);
    let features = Arc::make_mut(&mut f.features);
    for (tag, code) in [("liga", "sub A B by I;"), ("salt", "sub A by B;"), ("kern", "pos A B -50; pos B A 20;")] {
        features.features.push(Snippet { name: tag.into(), code: code.into(), ..Default::default() });
    }
    compile_ttf(&f, &Options::default()).unwrap().bytes
}

/// The origins of the glyphs a page is about, in drawing order.
fn origins(doc: &Document, page: usize) -> Vec<[f64; 2]> {
    doc.pages[page].items.iter().filter_map(|it| if let Item::Glyph { x, y, primary: true, .. } = it { Some([*x, *y]) } else { None }).collect()
}

fn rects(doc: &Document, page: usize) -> usize {
    doc.pages[page].items.iter().filter(|it| matches!(it, Item::Rect { .. })).count()
}

#[test]
fn synopsis_cmap_vorg_and_text_show_their_glyphs_in_order() {
    let font = vec![ttf("Spot", ABC)];
    let order = [".notdef", "A", "B", "I"];

    let synopsis = layout(&font, &sheet(Sheet::Synopsis));
    assert_eq!(synopsis.pages.len(), 1, "320 cells per page");
    assert_eq!(primary(&synopsis, 0), order);
    let text = labels(&synopsis, 0);
    assert!(text.iter().any(|l| l == "A") && text.iter().any(|l| l == "600") && text.iter().any(|l| l == "3"), "{text:?}");
    assert!(text.iter().any(|l| l.ends_with("synopsis \u{2014} page 1 of 1")), "the title names the sheet: {text:?}");
    let one = layout(&font, &ProofOptions { glyphs_per_page: Some(1), ..sheet(Sheet::Synopsis) });
    assert_eq!(one.pages.len(), 4, "one cell per page");

    // Code-point order whatever the selection's order; .notdef has no code point.
    let cmap = layout(&font, &ProofOptions { glyphs: vec!["I".into(), "A".into()], ..sheet(Sheet::Cmap) });
    assert_eq!(primary(&cmap, 0), ["A", "I"]);
    assert!(labels(&cmap, 0).iter().any(|l| l == "A@1 0041"), "{:?}", labels(&cmap, 0));
    let unmapped = ProofOptions { glyphs: vec![".notdef".into()], ..sheet(Sheet::Cmap) };
    assert!(proof(&font[0], 0, &unmapped).is_err(), "nothing to show");

    // Without VORG every glyph is shown, each in its vertical em box.
    let vorg = layout(&font, &sheet(Sheet::Vorg));
    assert_eq!(primary(&vorg, 0), order);
    assert_eq!(rects(&vorg, 0), 4, "one em box per glyph");
    assert!(labels(&vorg, 0).iter().any(|l| l.starts_with("adv ")));

    // Text: the glyphs of the characters in order, a line break back at the left margin.
    let text = layout(&font, &sheet(Sheet::Text { text: "BIA\nA".into() }));
    assert_eq!(primary(&text, 0), ["B", "I", "A", "A"]);
    let at = origins(&text, 0);
    assert!(at[1][0] > at[0][0] && at[1][1] == at[0][1], "I follows B on the line");
    assert!(at[3][0] == at[0][0] && at[3][1] > at[0][1], "the second line starts under the first");
    assert_eq!(labels(&text, 0).len(), 1, "the text sheet labels nothing but the title");
    let glyphs = layout(&font, &sheet(Sheet::Text { text: String::new() }));
    assert_eq!(primary(&glyphs, 0), order, "without text the glyphs to show are set");

    for sheet_kind in [Sheet::Synopsis, Sheet::Cmap, Sheet::Vorg, Sheet::Text { text: "AB".into() }] {
        let pdf = proof(&font[0], 0, &ProofOptions { format: ProofFormat::Pdf, ..sheet(sheet_kind.clone()) }).unwrap();
        assert!(pdf.files[0].starts_with(b"%PDF-"), "{sheet_kind:?}");
    }
}

#[test]
fn show_hide_and_no_header_change_what_is_drawn() {
    let font = vec![ttf("Shown", ABC)];
    let plain = layout(&font, &sheet(Sheet::Synopsis));
    let boxed = layout(
        &font,
        &ProofOptions {
            show: vec!["em-box".into(), "bbox".into()],
            hide: vec!["name".into(), "numeric-labels".into()],
            header: false,
            ..sheet(Sheet::Synopsis)
        },
    );
    assert_eq!(rects(&plain, 0), 4, "one cell border per glyph");
    assert!(rects(&boxed, 0) >= 4 + 4 + 3, "cells, em boxes and the bounding boxes of A, B and I");
    assert!(labels(&boxed, 0).is_empty(), "no names, no numbers and no title: {:?}", labels(&boxed, 0));
    // The same element names reach the tile layouts.
    let tiles = layout(&font, &ProofOptions { hide: vec!["sidebearings".into(), "name".into()], ..sheet(Sheet::Boxes) });
    assert_eq!(labels(&tiles, 0).len(), 1, "only the title is left: {:?}", labels(&tiles, 0));
    let bad = ProofOptions { show: vec!["glitter".into()], ..sheet(Sheet::Synopsis) };
    assert!(proof(&font[0], 0, &bad).is_err());
}

#[test]
fn features_sheet_draws_each_rule_under_its_feature_and_lookup() {
    let font = vec![features_font()];
    let all = layout(&font, &sheet(Sheet::Features { tags: Vec::new(), font_order: false }));
    assert_eq!(all.pages.len(), 3, "one page per feature");
    let page_of = |doc: &Document, heading: &str| (0..doc.pages.len()).find(|p| labels(doc, *p).iter().any(|l| l == heading)).unwrap();
    let liga = page_of(&all, "GSUB feature liga");
    assert_eq!(primary(&all, liga), ["A", "B", "I"], "the components, then the ligature");
    assert!(labels(&all, liga).iter().any(|l| l.starts_with("lookup ") && l.contains("ligature substitution") && l.contains("DFLT/dflt")));
    assert!(labels(&all, liga).iter().any(|l| l == "+"));
    let salt = page_of(&all, "GSUB feature salt");
    assert_eq!(primary(&all, salt), ["A", "B"]);
    let kern = page_of(&all, "GPOS feature kern");
    assert_eq!(primary(&all, kern), ["A", "B", "B", "A"], "pairs by the first glyph's id");
    assert!(labels(&all, kern).iter().any(|l| l == "-50") && labels(&all, kern).iter().any(|l| l == "20"));
    let at = origins(&all, kern);
    let upem = 1000.0;
    let scale = super::spot::DEFAULT_SIZE / upem;
    assert!((at[1][0] - at[0][0] - 550.0 * scale).abs() < 1e-6, "B is set 50 units closer: {at:?}");

    // One feature, the rules whose first glyph is selected.
    let only = layout(&font, &ProofOptions { glyphs: vec!["B".into()], ..sheet(Sheet::Features { tags: vec![*b"kern"], font_order: true }) });
    assert_eq!(only.pages.len(), 1);
    assert_eq!(primary(&only, 0), ["B", "A"]);
    let missing = ProofOptions { format: ProofFormat::Pdf, ..sheet(Sheet::Features { tags: vec![*b"smcp"], font_order: false }) };
    assert!(proof(&font[0], 0, &missing).is_err(), "a feature the font lacks is refused");
    let pdf =
        proof(&font[0], 0, &ProofOptions { format: ProofFormat::Pdf, ..sheet(Sheet::Features { tags: Vec::new(), font_order: false }) }).unwrap();
    assert_eq!(pdf.pages, 3);
}

fn palt_font() -> Vec<u8> {
    let mut f = model("Palt", ABC);
    Arc::make_mut(&mut f.features).features.push(Snippet { name: "palt".into(), code: "pos A <0 0 -100 0>;".into(), ..Default::default() });
    compile_ttf(&f, &Options::default()).unwrap().bytes
}

fn rect_xs(doc: &Document, page: usize) -> Vec<f64> {
    doc.pages[page].items.iter().filter_map(|it| if let Item::Rect { x, .. } = it { Some(*x) } else { None }).collect()
}

#[test]
fn margins_move_the_content_and_leave_less_room() {
    let font = vec![ttf("Margins", ABC)];
    let plain = ProofOptions { sizes: vec![200.0], ..sheet(Sheet::GlyphGrid) };
    let wide = ProofOptions { margins: Some([36.0, 200.0, 36.0, 200.0]), ..plain.clone() };
    let (base, narrow) = (layout(&font, &plain), layout(&font, &wide));
    assert_eq!(base.pages.len(), 1);
    assert!(narrow.pages.len() > 1, "one column fits where two did");
    assert_eq!((narrow.pages[0].width, narrow.pages[0].height), (612.0, 792.0), "the page keeps its size");
    assert_eq!(rect_xs(&base, 0).first(), Some(&36.0));
    assert_eq!(rect_xs(&narrow, 0).first(), Some(&200.0), "the grid starts at the left margin");
    let title = narrow.pages[0]
        .items
        .iter()
        .find_map(|it| if let Item::Label { x, text, .. } = it { text.contains("page 1 of").then_some(*x) } else { None });
    assert_eq!(title, Some(200.0), "the title line follows the margin");
    let too_big = ProofOptions { margins: Some([400.0, 400.0, 400.0, 400.0]), ..plain };
    assert!(proof(&font[0], 0, &too_big).is_err(), "margins that leave no page are refused");
}

#[test]
fn scale_stretches_the_glyphs_and_their_advances() {
    let font = vec![ttf("Scale", ABC)];
    let doc = layout(&font, &ProofOptions { scale: Some([2.0, 1.0]), ..sheet(Sheet::GlyphGrid) });
    let a = doc.glyphs.iter().find(|g| g.name == "A").unwrap();
    assert_eq!(a.outline.advance, 1200.0);
    assert_eq!(a.outline.bounds.map(|b| (b[0], b[2], b[3])), Some((120.0, 1080.0, 700.0)));
    let bad = ProofOptions { scale: Some([0.0, 1.0]), ..sheet(Sheet::GlyphGrid) };
    assert!(proof(&font[0], 0, &bad).is_err());
}

#[test]
fn a_stretched_text_keeps_its_kerning_in_proportion() {
    let mut f = model("Kern", ABC);
    Arc::make_mut(&mut f.features).features.push(Snippet { name: "kern".into(), code: "pos A B -100;".into(), ..Default::default() });
    let font = vec![compile_ttf(&f, &Options::default()).unwrap().bytes];
    let step = |scale: Option<[f64; 2]>| {
        let options = ProofOptions { scale, glyphs: vec!["A".into(), "B".into()], ..sheet(Sheet::Text { text: String::new() }) };
        let at = origins(&layout(&font, &options), 0);
        at[1][0] - at[0][0]
    };
    assert!((step(Some([2.0, 1.0])) - 2.0 * step(None)).abs() < 1e-6, "{} and {}", step(Some([2.0, 1.0])), step(None));
}

#[test]
fn page_groups_share_the_proofs_page_limit() {
    let font = ttf("Groups", ABC);
    let group: Vec<String> = ["A", "B", "I"].iter().map(|s| s.to_string()).collect();
    let options = ProofOptions { page_groups: vec![group; crate::MAX_PAGES / 3 + 1], ..sheet(Sheet::GlyphPerPage) };
    assert!(proof(&font, 0, &options).unwrap_err().to_string().contains("pages"));
}

#[test]
fn units_rescale_the_printed_numbers_only() {
    let font = vec![ttf("Units", ABC)];
    let text = |units: Option<f64>| labels(&layout(&font, &ProofOptions { units, glyphs: vec!["A".into()], ..sheet(Sheet::Boxes) }), 0).join("|");
    assert!(text(None).contains("Width = 600"), "{}", text(None));
    assert!(text(Some(500.0)).contains("Width = 300"), "{}", text(Some(500.0)));
}

#[test]
fn vertical_text_runs_down_in_columns_from_the_right() {
    let font = vec![ttf("Vertical", ABC)];
    let vertical = |text: &str| ProofOptions { vertical: true, ..sheet(Sheet::Text { text: text.into() }) };
    let doc = layout(&font, &vertical("AB\nI"));
    let at = origins(&doc, 0);
    assert_eq!(primary(&doc, 0), ["A", "B", "I"]);
    assert!(at[1][1] > at[0][1] && at[1][0] == at[0][0], "B is under A: {at:?}");
    assert!(at[2][0] < at[1][0] && at[2][1] < at[1][1], "a line break starts the next column to the left: {at:?}");
    let horizontal = layout(&font, &sheet(Sheet::Text { text: "AB".into() }));
    let (h, v) = (origins(&horizontal, 0), origins(&layout(&font, &vertical("AB")), 0));
    assert!(h[1][0] > h[0][0] && h[1][1] == h[0][1] && v[1][0] == v[0][0], "the horizontal sheet runs across");
}

#[test]
fn palt_advances_join_the_pair_kerning_unless_left_out() {
    let font = vec![palt_font()];
    let gap = |palt_in_kern: bool| {
        let doc = layout(&font, &ProofOptions { palt_in_kern, ..sheet(Sheet::Text { text: "AB".into() }) });
        let at = origins(&doc, 0);
        at[1][0] - at[0][0]
    };
    let scale = super::spot::TEXT_SIZE / 1000.0;
    assert!((gap(false) - gap(true) - 100.0 * scale).abs() < 1e-6, "A's palt narrows the pair by 100 units: {} {}", gap(false), gap(true));
}

#[test]
fn fit_bbox_sets_the_rectangle_an_outline_page_shows() {
    let font = vec![ttf("Fit", ABC)];
    let scale_of = |fit: Option<[f64; 4]>| {
        let doc = layout(&font, &ProofOptions { fit_bbox: fit, glyphs: vec!["A".into()], ..sheet(Sheet::GlyphPerPage) });
        doc.pages[0].items.iter().find_map(|it| if let Item::Glyph { scale, primary: true, .. } = it { Some(*scale) } else { None }).unwrap()
    };
    assert!((scale_of(Some([0.0, 0.0, 1000.0, 1000.0])) - 0.54).abs() < 1e-9, "the page width over 1000 units");
    assert!(scale_of(None) != scale_of(Some([0.0, 0.0, 1000.0, 1000.0])));
}

#[test]
fn page_groups_start_each_group_on_a_page_and_keep_the_links_right() {
    let font = vec![ttf("Groups", ABC)];
    let groups = vec![vec!["A".to_string(), "B".to_string()], vec!["I".to_string()]];
    let grid = layout(&font, &ProofOptions { page_groups: groups.clone(), ..sheet(Sheet::GlyphGrid) });
    assert_eq!(grid.pages.len(), 2);
    assert_eq!((primary(&grid, 0), primary(&grid, 1)), (vec!["A".to_string(), "B".to_string()], vec!["I".to_string()]));
    assert!(labels(&grid, 1).iter().any(|l| l.ends_with("page 2 of 2")));
    // Palette with outlines: 1 grid and 2 outline pages, then 1 grid and 1 outline page.
    let linked = layout(&font, &ProofOptions { page_groups: groups, ..sheet(Sheet::GridWithOutlines) });
    assert_eq!(linked.pages.len(), 5);
    let link = |p: usize| linked.pages[p].items.iter().find_map(|it| if let Item::Link { page, .. } = it { Some(*page) } else { None });
    assert_eq!((link(0), link(3)), (Some(1), Some(4)));
    let missing = ProofOptions { page_groups: vec![vec!["nope".into()]], ..sheet(Sheet::GlyphGrid) };
    assert!(proof(&font[0], 0, &missing).is_err());
}

#[test]
fn a_baseline_from_base_needs_a_base_table() {
    let font = [ttf("NoBase", ABC)];
    assert!(proof(&font[0], 0, &ProofOptions { baseline_from_base: true, ..sheet(Sheet::Boxes) }).is_err());
}

#[test]
fn known_glyphs_are_told_from_those_the_font_lacks() {
    let font = ttf("Lenient", ABC);
    let selection = crate::Selection { glyphs: vec!["A".into(), "Z".into(), "I".into()], ..Default::default() };
    assert!(crate::select_glyphs(&font, 0, &selection).is_err());
    let (known, unknown) = crate::known_glyphs(&font, 0, &["I".into(), "q".into(), "A".into()]).unwrap();
    assert_eq!((known, unknown), (vec!["I".to_string(), "A".to_string()], vec!["q".to_string()]));
}

/// The primary glyph names of a proof's first page for `text` on the text sheet.
fn text_names(font: &[Vec<u8>], text: &str, extra: ProofOptions) -> Vec<String> {
    primary(&layout(font, &ProofOptions { sheets: vec![Sheet::Text { text: text.into() }], ..extra }), 0)
}

#[test]
fn text_sheet_is_shaped_with_substitutions_and_the_features_asked_for() {
    let font = vec![features_font()];
    let none = ProofOptions { sizes: Vec::new(), ..ProofOptions::default() };
    assert_eq!(text_names(&font, "AB", none.clone()), ["I"], "liga turns A B into the ligature glyph");
    let off = ProofOptions { shape_features: vec![(*b"liga", 0)], ..none.clone() };
    assert_eq!(text_names(&font, "AB", off), ["A", "B"], "a feature turned off");
    let salt = ProofOptions { shape_features: vec![(*b"salt", 1), (*b"liga", 0)], ..none };
    assert_eq!(text_names(&font, "AA", salt), ["B", "B"], "an alternate asked for");
}

#[test]
fn right_to_left_text_is_set_from_the_right() {
    let font = vec![ttf("Bidi", &[("alef", 0x5D0, 60.0, 540.0), ("bet", 0x5D1, 70.0, 520.0), ("A", 0x41, 60.0, 540.0)])];
    let none = ProofOptions { sizes: Vec::new(), ..ProofOptions::default() };
    // Logical order alef, bet: the first letter stands at the right.
    assert_eq!(text_names(&font, "\u{5D0}\u{5D1}", none.clone()), ["uni05D1", "uni05D0"]);
    // A left-to-right letter between right-to-left ones: the paragraph runs from the right.
    assert_eq!(text_names(&font, "\u{5D0}A\u{5D1}", none), ["uni05D1", "A", "uni05D0"]);
}

/// `A` and `B` rectangles and an empty `space`, each 600 wide.
fn spaced_font() -> Vec<u8> {
    let mut f = model("Spaced", ABC);
    f.add_glyph("space", vec![0x20], 600.0).unwrap();
    compile_ttf(&f, &Options::default()).unwrap().bytes
}

/// The glyph names of each line of a page with the size they are drawn at, by baseline.
fn lines_of(doc: &Document, page: usize) -> Vec<Vec<(String, f64)>> {
    let mut lines: Vec<(f64, Vec<(String, f64)>)> = Vec::new();
    for it in &doc.pages[page].items {
        if let Item::Glyph { glyph, y, scale, .. } = it {
            let entry = (doc.glyphs[*glyph].name.clone(), *scale);
            match lines.iter_mut().find(|(by, _)| (by - y).abs() < 1e-6) {
                Some((_, l)) => l.push(entry),
                None => lines.push((*y, vec![entry])),
            }
        }
    }
    lines.into_iter().map(|(_, l)| l).collect()
}

#[test]
fn text_sheet_breaks_lines_at_spaces_and_cuts_a_word_wider_than_the_line() {
    let font = vec![spaced_font()];
    let none = ProofOptions { sizes: Vec::new(), ..ProofOptions::default() };
    // 48 points: a letter is 28.8 wide, a line holds 18; a word of 4 letters and its space is 5 cells.
    let sentence = "AAAA ".repeat(12);
    let doc = layout(&font, &ProofOptions { sheets: vec![Sheet::Text { text: sentence }], ..none.clone() });
    let lines = lines_of(&doc, 0);
    assert!(lines.len() > 1, "the sentence wraps");
    for line in &lines {
        assert_ne!(line.first().map(|g| g.0.as_str()), Some("space"), "a line does not start with a space: {line:?}");
        let letters = line.iter().filter(|g| g.0 == "A").count();
        assert_eq!(letters % 4, 0, "words stay whole: {line:?}");
    }
    let long = "A".repeat(60);
    let doc = layout(&font, &ProofOptions { sheets: vec![Sheet::Text { text: long }], ..none });
    let lines = lines_of(&doc, 0);
    assert!(lines.len() >= 3 && lines.iter().map(Vec::len).sum::<usize>() == 60, "a word wider than the line is cut: {}", lines.len());
}

#[test]
fn text_runs_take_their_own_sizes_on_one_baseline() {
    use crate::TextRun;
    let font = vec![spaced_font()];
    let run = |text: &str, size| TextRun { text: text.into(), size: Some(size), ..TextRun::default() };
    let options = ProofOptions { runs: vec![run("AB", 24.0), run("AB", 72.0)], sizes: Vec::new(), ..sheet(Sheet::Text { text: String::new() }) };
    let doc = layout(&font, &options);
    let lines = lines_of(&doc, 0);
    assert_eq!(lines.len(), 1, "both runs share a line");
    let scales: Vec<f64> = lines[0].iter().map(|g| g.1).collect();
    assert_eq!(scales[0], scales[1]);
    assert!((scales[2] / scales[0] - 3.0).abs() < 1e-9, "the second run is three times the first: {scales:?}");
    assert_eq!(scales[2], scales[3]);
}

#[test]
fn a_text_run_with_its_own_font_draws_that_fonts_outlines() {
    use crate::TextRun;
    let main = spaced_font();
    let narrow = ttf("Narrow", &[("A", 0x41, 20.0, 120.0)]);
    let run = |text: &str, font| TextRun { text: text.into(), size: Some(40.0), font, ..TextRun::default() };
    let options =
        ProofOptions { runs: vec![run("A", None), run("A", Some(0))], run_fonts: vec![narrow], ..sheet(Sheet::Text { text: String::new() }) };
    let doc = layout(&[main], &options);
    let drawn: Vec<_> = doc.pages[0]
        .items
        .iter()
        .filter_map(|it| match it {
            Item::Glyph { glyph, .. } => doc.glyphs.get(*glyph),
            _ => None,
        })
        .collect();
    assert_eq!(drawn.len(), 2, "one glyph per run");
    assert_eq!(drawn[0].outline.bounds.map(|b| (b[0], b[2])), Some((60.0, 540.0)), "the first run uses the proof's font");
    assert_eq!(drawn[1].outline.bounds.map(|b| (b[0], b[2])), Some((20.0, 120.0)), "the second run uses its own font");
    assert_ne!(drawn[0].font, drawn[1].font, "the two fonts' glyphs are told apart");
}

#[test]
fn a_text_run_naming_a_font_the_proof_lacks_is_refused() {
    use crate::TextRun;
    let loaded = font::load(&spaced_font(), 0).unwrap();
    let location = font::location(&font::font_ref(&loaded.sfnt).unwrap(), &[]).unwrap();
    let face = Face::new(font::font_ref(&loaded.sfnt).unwrap(), &location).unwrap();
    let options =
        ProofOptions { runs: vec![TextRun { text: "A".into(), font: Some(3), ..TextRun::default() }], ..sheet(Sheet::Text { text: String::new() }) };
    let err = page::layout(&[face], &[0], &options, None).unwrap_err();
    assert!(err.to_string().contains("font 3"), "{err}");
}

/// `ABC` with a chained substitution (`B` after `A` becomes `I`) and a mark attachment (`B` on `A`).
fn lookups_font() -> Vec<u8> {
    let mut f = model("Lookups", ABC);
    let features = Arc::make_mut(&mut f.features);
    for (tag, code) in [("calt", "sub A B' by I;"), ("mark", "markClass B <anchor 100 600> @TOP; pos base A <anchor 300 700> mark @TOP;")] {
        features.features.push(Snippet { name: tag.into(), code: code.into(), ..Default::default() });
    }
    compile_ttf(&f, &Options::default()).unwrap().bytes
}

#[test]
fn features_sheet_draws_chained_and_mark_attachment_lookups() {
    let font = vec![lookups_font()];
    let all = layout(&font, &sheet(Sheet::Features { tags: vec![*b"calt", *b"mark"], font_order: false }));
    let page_of = |heading: &str| (0..all.pages.len()).find(|p| labels(&all, *p).iter().any(|l| l == heading)).unwrap();
    let calt = page_of("GSUB feature calt");
    let text = labels(&all, calt).join("|");
    assert!(text.contains("chained contextual substitution") && !text.contains("rules not drawn"), "{text}");
    // Backtrack A, input B, then the glyph the rule applies lookup 1 to; the result is applied by that lookup.
    assert_eq!(&primary(&all, calt)[..2], ["A", "B"]);
    assert!(text.contains("lookup "), "the lookups the rule applies are named: {text}");
    let mark = page_of("GPOS feature mark");
    let text = labels(&all, mark).join("|");
    assert!(text.contains("mark-to-base attachment") && !text.contains("rules not drawn"), "{text}");
    assert_eq!(primary(&all, mark), ["A", "B"], "the base, then the mark placed on it");
    // The mark's anchor (100, 600) meets the base's (300, 700): B is drawn 200 right of A, 100 up.
    let at = origins(&all, mark);
    let scale = super::spot::DEFAULT_SIZE / 1000.0;
    assert!((at[1][0] - at[0][0] - 200.0 * scale).abs() < 1e-6 && (at[0][1] - at[1][1] - 100.0 * scale).abs() < 1e-6, "{at:?}");
}

#[test]
fn a_note_is_printed_under_its_glyph_only_and_marks_its_points() {
    let font = vec![ttf("Notes", ABC)];
    let note = crate::GlyphNote { glyph: "A".into(), lines: vec!["thin apex".into()], points: vec![[100.0, 200.0]] };
    let plain = layout(&font, &sheet(Sheet::Digi));
    let noted = layout(&font, &ProofOptions { glyph_notes: vec![note], ..sheet(Sheet::Digi) });
    for (page, name) in [".notdef", "A", "B", "I"].iter().enumerate() {
        let has = labels(&noted, page).iter().any(|l| l == "thin apex");
        assert_eq!(has, *name == "A", "page of {name}");
    }
    let lines = |doc: &Document| doc.pages[1].items.iter().filter(|it| matches!(it, Item::Line { .. })).count();
    assert_eq!(lines(&noted), lines(&plain) + 2, "one cross for the point, on the left copy");
}

#[test]
fn cmap_codes_in_decimal_and_one_section_per_subtable() {
    let font = vec![ttf("Codes", ABC)];
    let options = ProofOptions { glyphs: vec!["A".into()], decimal_codes: true, ..sheet(Sheet::Cmap) };
    let decimal = layout(&font, &options);
    assert!(labels(&decimal, 0).iter().any(|l| l == "A@1 65"), "{:?}", labels(&decimal, 0));
    let split = layout(&font, &ProofOptions { cmap_subtables: true, ..options });
    let all: Vec<String> = (0..split.pages.len()).flat_map(|p| labels(&split, p)).collect();
    let headings = all.iter().filter(|l| l.starts_with("platform ")).count();
    assert!(headings >= 1, "{all:?}");
    assert_eq!(all.iter().filter(|l| *l == "A@1 65").count(), headings, "A once under each subtable");
}

#[test]
fn small_svg_glyph_scales_keep_their_precision() {
    let font = ttf("Scale", ABC);
    let options = ProofOptions { sizes: vec![5.0], ..sheet(Sheet::Text { text: "A".into() }) };
    let made = proof(&font, 0, &options).unwrap();
    let svg = String::from_utf8(made.files[0].clone()).unwrap();
    // The fixture's em is 1000 units; 5 pt is 0.005 points per unit.
    assert!(svg.contains("matrix(0.005 0 0 -0.005 "), "{svg}");
    let odd = ProofOptions { sizes: vec![5.4321], ..sheet(Sheet::Text { text: "A".into() }) };
    let made = proof(&font, 0, &odd).unwrap();
    assert!(String::from_utf8(made.files[0].clone()).unwrap().contains("matrix(0.0054321 0 0 -0.0054321 "));
}

#[test]
fn a_cid_keyed_font_keeps_its_baseline_on_a_sheet_without_hints() {
    use glyphcraft_model::cid::{CidFont, Ros, SubFont};
    let mut f = model("Cid", ABC);
    let mut all = SubFont::new("Cid-All");
    all.glyphs = [".notdef", "A", "B", "I"].map(String::from).to_vec();
    CidFont {
        ros: Ros { registry: "Test".into(), ordering: "Latin1".into(), supplement: 0 },
        font_name: Some("Cid-Regular".into()),
        cids: [(".notdef", 0), ("A", 1), ("B", 2), ("I", 3)].iter().map(|(n, c)| (n.to_string(), *c)).collect(),
        subfonts: vec![all],
    }
    .store(&mut f);
    let options = Options { remove_overlap: false, skip_features: true, ..Options::default() };
    let font = compile(&f, &f.default_target().unwrap(), Flavour::Cff, &options).unwrap().bytes;
    let fonts = [font];
    // The boxes stand on the baseline. The glyphs of this font are at one height for either: its ascender, 1000, is
    // the top of a tile.
    let boxes = |baseline: Option<f64>| -> Vec<f64> {
        let doc = layout(&fonts, &ProofOptions { baseline, ..sheet(Sheet::Boxes) });
        doc.pages[0].items.iter().filter_map(|it| if let Item::Rect { y, .. } = it { Some(*y) } else { None }).collect()
    };
    assert_ne!(boxes(Some(-120.0)), boxes(Some(0.0)));
    assert_eq!(boxes(None), boxes(Some(-120.0)));
}

/// Every glyph asked for gets its page, with its drawing on it, whatever parts are left out; a drawing that is given takes
/// the place of the compiled outline.
#[test]
fn a_page_of_one_glyph_keeps_its_glyph_whatever_is_left_out() {
    let font = [ttf("Parts", ABC)];
    let drawing = GlyphDrawing {
        glyph: "A".into(),
        outline: vec![Segment::Move([0.0, 0.0]), Segment::Line([300.0, 0.0]), Segment::Line([300.0, 300.0]), Segment::Close],
        anchors: vec![("top".into(), [150.0, 700.0])],
    };
    let bare = GlyphPage { filled: true, nodes: false, coordinates: false, anchors: false, metrics: false, names: false };
    for parts in [GlyphPage::default(), bare] {
        let options =
            ProofOptions { glyphs: vec!["A".into(), "B".into()], glyph_page: parts, drawings: vec![drawing.clone()], ..sheet(Sheet::GlyphPerPage) };
        let doc = layout(&font, &options);
        assert_eq!(doc.pages.len(), 2, "{parts:?}");
        assert_eq!((primary(&doc, 0), primary(&doc, 1)), (vec!["A".to_owned()], vec!["B".to_owned()]), "{parts:?}");
        assert_eq!(doc.glyphs[0].outline.els.len(), 4, "the drawing of A");
        assert_eq!(doc.glyphs[1].outline.els.len(), 5, "the compiled outline of B");
        assert_eq!(labels(&doc, 0).iter().any(|label| label == "top"), parts.anchors, "{parts:?}");
    }
}
