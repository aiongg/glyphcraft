#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_color::layers::{ColorLayerKind, kind};
use glyphcraft_color::paint::{ColorRef, Paint};
use glyphcraft_color::svg_draw;
use glyphcraft_color::{AssetStore, MAX_SVG_FILE_BYTES, MemoryAssets};
use glyphcraft_compile::{AssetsRef, Options, compile_ttf};
use glyphcraft_container::gzip::gzip;
use glyphcraft_geom::{Affine, BezPath, Shape as _};
use glyphcraft_model::{Font, Image, Layer, Path, Shape, Transform};
use skrifa::raw::FontRef;
use skrifa::raw::types::Tag;

const CIRCLE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="1000" height="1000" viewBox="0 0 1000 1000"><circle cx="500" cy="500" r="400" fill="#ff0000"/></svg>"##;

fn svg_layer(master: &str, path: &str) -> Layer {
    let mut l = Layer::new(master, 600.0);
    l.id = format!("{path} layer");
    l.info.attrs.svg = true;
    let transform = Transform::Decomposed { pos: (0.0, 0.0), scale: (1.0, 1.0), angle: 0.0, slant: (0.0, 0.0) };
    l.info.image = Some(Image { path: Some(path.into()), transform, ..Image::default() });
    l
}

fn options(assets: MemoryAssets) -> Options {
    Options { assets: AssetsRef(Some(Arc::new(assets))), ..Options::default() }
}

/// The documents of an `SVG ` table: first glyph, last glyph, text (uncompressed ones only).
fn documents(table: &[u8]) -> Vec<(u16, u16, String)> {
    let be16 = |at: usize| u16::from_be_bytes([table[at], table[at + 1]]);
    let be32 = |at: usize| u32::from_be_bytes([table[at], table[at + 1], table[at + 2], table[at + 3]]) as usize;
    let list = be32(2);
    (0..be16(list) as usize)
        .map(|i| {
            let r = list + 2 + 12 * i;
            let (at, len) = (list + be32(r + 4), be32(r + 8));
            (be16(r), be16(r + 2), String::from_utf8(table[at..at + len].to_vec()).unwrap())
        })
        .collect()
}

/// A table holding `docs` as given: first glyph, last glyph, bytes.
pub(crate) fn svg_table(docs: &[(u16, u16, Vec<u8>)]) -> Vec<u8> {
    let mut out = vec![0, 0];
    out.extend(10u32.to_be_bytes());
    out.extend(0u32.to_be_bytes());
    out.extend((docs.len() as u16).to_be_bytes());
    let mut at = 2 + 12 * docs.len();
    for (first, last, bytes) in docs {
        out.extend(first.to_be_bytes());
        out.extend(last.to_be_bytes());
        out.extend((at as u32).to_be_bytes());
        out.extend((bytes.len() as u32).to_be_bytes());
        at += bytes.len();
    }
    for (_, _, bytes) in docs {
        out.extend(bytes);
    }
    out
}

pub(crate) fn base() -> Vec<u8> {
    let mut f = Font::new("Plain");
    f.glyph_mut("A").unwrap().layers[0].shapes.push(Shape::Path(Path::rect(0.0, 0.0, 10.0, 10.0)));
    compile_ttf(&f, &Options::default()).unwrap().bytes
}

pub(crate) fn gid(font: &[u8], name: &str) -> u16 {
    crate::decompile(font, None).unwrap().font.glyphs.iter().position(|g| g.name == name).unwrap() as u16
}

pub(crate) fn with_svg(base: &[u8], table: Vec<u8>) -> Vec<u8> {
    let mut b = write_fonts::FontBuilder::new();
    b.add_raw(write_fonts::types::Tag::new(b"SVG "), table);
    b.copy_missing_tables(FontRef::new(base).unwrap());
    b.build()
}

fn svg_layer_of(d: &crate::Decompiled, glyph: &str) -> Option<String> {
    let layer = d.font.glyph(glyph)?.layers.iter().find(|l| kind(l) == Some(ColorLayerKind::Svg))?;
    let path = layer.info.image.as_ref()?.path.clone()?;
    Some(String::from_utf8(d.assets.read(&path).unwrap().to_vec()).unwrap())
}

#[test]
fn svg_layers_open_back_as_svg_layers_that_export_documents_for_the_same_glyphs() {
    let mut f = Font::new("Vector Bitmap");
    let master = f.masters[0].id.clone();
    f.glyph_mut("A").unwrap().layers[0].shapes.push(Shape::Path(Path::rect(0.0, 0.0, 10.0, 10.0)));
    let mut assets = MemoryAssets::new();
    assets.insert("a.svg", CIRCLE.as_bytes().to_vec());
    assets.insert("b.svg", CIRCLE.as_bytes().to_vec());
    f.glyph_mut("A").unwrap().layers.push(svg_layer(&master, "a.svg"));
    f.glyph_mut("B").unwrap().layers.push(svg_layer(&master, "b.svg"));
    let bytes = compile_ttf(&f, &options(assets)).unwrap().bytes;
    let (a, b) = (gid(&bytes, "A"), gid(&bytes, "B"));

    let d = crate::decompile(&bytes, None).unwrap();
    assert!(!d.warnings.iter().any(|w| w.contains("SVG")), "{:?}", d.warnings);
    d.font.check().unwrap();
    let file = svg_layer_of(&d, "A").unwrap();
    assert!(file.contains(&format!("id=\"glyph{a}\"")), "the document's own glyph element is kept: {file}");
    assert!(svg_layer_of(&d, "B").is_some());
    assert!(svg_layer_of(&d, "C").is_none());
    let layer = d.font.glyph("A").unwrap().layers.iter().find(|l| l.info.attrs.svg).unwrap();
    assert_eq!(layer.width, d.font.glyph("A").unwrap().layers[0].width);

    // Exported again, the same glyphs have documents that draw their glyph element.
    let again = compile_ttf(&d.font, &options(d.assets.clone())).unwrap().bytes;
    let table = FontRef::new(&again).unwrap().table_data(Tag::new(b"SVG ")).unwrap();
    let docs = documents(table.as_bytes());
    let firsts: Vec<u16> = docs.iter().map(|d| d.0).collect();
    assert_eq!(firsts, [a.min(b), a.max(b)]);
    assert!(docs.iter().all(|(first, _, text)| text.contains(&format!("id=\"glyph{first}\""))));
}

#[test]
fn a_document_shared_by_a_range_gives_each_glyph_its_own_element_and_gzip_is_inflated() {
    let plain = base();
    let (a, b, c) = (gid(&plain, "A"), gid(&plain, "B"), gid(&plain, "C"));
    assert_eq!((b, c), (a + 1, a + 2));
    let shared = format!(
        r##"<?xml version="1.0"?><svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><defs><linearGradient id="g"/></defs><g id="glyph{a}"><rect id="one" width="1" height="1"/></g><g id="glyph{b}"><rect id="two" width="2" height="2"/></g></svg>"##
    );
    let alone = r#"<svg xmlns="http://www.w3.org/2000/svg"><path id="three" d="M0 0L5 5"/></svg>"#;
    let table = svg_table(&[(a, b, shared.into_bytes()), (c, c, gzip(alone.as_bytes()))]);
    let d = crate::decompile(&with_svg(&plain, table), None).unwrap();
    assert!(d.warnings.iter().all(|w| !w.contains("SVG")), "{:?}", d.warnings);
    let (fa, fb, fc) = (svg_layer_of(&d, "A").unwrap(), svg_layer_of(&d, "B").unwrap(), svg_layer_of(&d, "C").unwrap());
    assert!(fa.contains("id=\"one\"") && !fa.contains("id=\"two\"") && fa.contains("linearGradient"), "{fa}");
    assert!(fb.contains("id=\"two\"") && !fb.contains("id=\"one\"") && fb.contains("linearGradient"), "{fb}");
    assert!(fc.contains("id=\"three\""), "{fc}");
    assert!(!fa.contains("<?xml"), "the file is a standalone document without the declaration");
}

#[test]
fn a_gzip_bomb_a_reversed_range_and_a_record_outside_the_table_warn() {
    let plain = base();
    let (a, b, c) = (gid(&plain, "A"), gid(&plain, "B"), gid(&plain, "C"));
    // About 16 KiB of gzip that inflates to one byte more than a document may hold.
    let bomb = gzip(&vec![b' '; MAX_SVG_FILE_BYTES + 1]);
    assert!(bomb.len() < 1 << 20);
    let mut table = svg_table(&[(a, a, bomb), (b, a, b"<svg/>".to_vec()), (c, c, b"<svg/>".to_vec())]);
    // The last record's length now reaches past the end of the table.
    let at = 10 + 2 + 12 * 2 + 8;
    table[at..at + 4].copy_from_slice(&u32::MAX.to_be_bytes());
    let d = crate::decompile(&with_svg(&plain, table), None).unwrap();
    let text = d.warnings.join("\n");
    assert!(text.contains("3 documents of the `SVG ` table could not be read"), "{text}");
    assert!(text.contains("inflates to more than"), "{text}");
    assert!(text.contains("the range is reversed") && text.contains("outside the table"), "{text}");
    assert!(svg_layer_of(&d, "A").is_none() && svg_layer_of(&d, "C").is_none());
    d.font.check().unwrap();
}

/// Colours, styles and namespace prefixes the root element gives its children stay with them.
#[test]
fn what_the_root_element_says_about_its_children_is_kept() {
    let font = base();
    let a = gid(&font, "A");
    let doc = r##"<s:svg xmlns:s="http://www.w3.org/2000/svg" xmlns:note="https://example.test/a&amp;b" id="glyph1" fill="#00ff00" style="opacity:.5" viewBox="0 0 9 9" note:by="x"><s:path note:kind="box" d="M0 0H5V5Z"/></s:svg>"##;
    let d = crate::decompile(&with_svg(&font, svg_table(&[(a, a, doc.as_bytes().to_vec())])), None).unwrap();
    let file = svg_layer_of(&d, "A").unwrap_or_else(|| panic!("{:?}", d.warnings));
    let xml = roxmltree::Document::parse(&file).unwrap_or_else(|e| panic!("{e}: {file}"));
    let group = xml.root_element().first_element_child().unwrap();
    assert_eq!((group.attribute("fill"), group.attribute("style"), group.attribute("viewBox")), (Some("#00ff00"), Some("opacity:.5"), None));
    let path = group.first_element_child().unwrap();
    assert_eq!((path.tag_name().name(), path.tag_name().namespace()), ("path", Some("http://www.w3.org/2000/svg")));
    assert_eq!(path.attribute(("https://example.test/a&b", "kind")), Some("box"));
}

/// What a layer file draws: each shape's box (x0, y0, x1, y1; font units, y up) and its paint.
fn drawn(file: &str) -> Vec<([i64; 4], Paint)> {
    let shapes = svg_draw::shapes(file.as_bytes(), Affine::IDENTITY).unwrap_or_else(|e| panic!("{e}: {file}"));
    let box_of = |o: &BezPath| {
        let b = o.bounding_box();
        [b.x0, b.y0, b.x1, b.y1].map(|v| v.round() as i64)
    };
    shapes.into_iter().map(|s| (box_of(&s.outline), s.paint)).collect()
}

fn solid(paint: &Paint, rgb: [u8; 3]) -> bool {
    matches!(paint, Paint::Solid(ColorRef::Rgba(c)) if c[..3].iter().zip(rgb).all(|(v, want)| (v * 255.0).round() == f64::from(want)))
}

/// A glyph's layer draws its element alone, with what the element refers to wherever that is.
#[test]
fn a_layer_draws_the_glyphs_element_alone_with_what_it_refers_to() {
    let font = base();
    let (a, b, c) = (gid(&font, "A"), gid(&font, "B"), gid(&font, "C"));
    let doc = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" viewBox="0 0 1000 1000" fill="#ff0000">
        <style>/* .sky */ g .far {{ fill: url(#far) }} .sky {{ fill: url(#sky) }}</style>
        <rect id="loose" x="0" y="-1000" width="1000" height="1000"/>
        <linearGradient id="sky" xlink:href="#far"/>
        <g transform="translate(500 0)" fill="#123456"><g id="glyph{a}"><rect id="one" y="-300" width="200" height="300"/><use xlink:href="#part"/></g></g>
        <g id="glyph{b}"><style>.own {{ fill: #00ff00 }}</style><rect id="part" x="300" y="-50" width="40" height="50" class="sky"/></g>
        <g id="glyph{c}"><linearGradient id="far"><stop offset="0" stop-color="#0000ff"/><stop offset="1" stop-color="#ffffff"/></linearGradient>
        <rect id="three" class="own" x="10" y="-70" width="60" height="70"/></g></svg>"##
    );
    // One record for the three; one each, all of the same bytes; and a copy of the document each.
    let one = svg_table(&[(a, c, doc.clone().into_bytes())]);
    let copies = svg_table(&[a, b, c].map(|g| (g, g, doc.clone().into_bytes())));
    let mut same = copies.clone();
    for record in [1, 2] {
        same.copy_within(16..24, 16 + 12 * record);
    }
    for (what, table) in [("a range", one), ("one place", same), ("copies", copies)] {
        let d = crate::decompile(&with_svg(&font, table), None).unwrap();
        assert!(d.warnings.iter().all(|w| !w.contains("SVG")), "{what}: {:?}", d.warnings);
        let [fa, fb, fc] = ["A", "B", "C"].map(|g| svg_layer_of(&d, g).unwrap());

        // Not at x 500 and not dark blue: what lies around the element says nothing about it.
        let shapes = drawn(&fa);
        assert_eq!(shapes.iter().map(|s| s.0).collect::<Vec<_>>(), [[0, 0, 200, 300], [300, 0, 340, 50]], "{what}: {fa}");
        assert!(solid(&shapes[0].1, [255, 0, 0]) && matches!(shapes[1].1, Paint::Linear { .. }), "{what}: {shapes:?}");
        let shapes = drawn(&fb);
        assert!(matches!(shapes[..], [([300, 0, 340, 50], Paint::Linear { .. })]), "{what}: {shapes:?}");
        // The style sheet that colours it is in another glyph's element, which is not in the file.
        let shapes = drawn(&fc);
        assert!(matches!(&shapes[..], [([10, 0, 70, 70], paint)] if solid(paint, [0, 255, 0])), "{what}: {shapes:?}");
        assert!(!fc.contains("id=\"part\"") && !fc.contains("id=\"one\"") && !fb.contains("id=\"one\""), "{what}: {fb} {fc}");
    }
}

/// An element's number is written without zeros before it, an element may lie in another glyph's, and of two with one id the first counts.
#[test]
fn a_glyphs_element_is_the_first_with_exactly_its_id() {
    let font = base();
    let (a, b, c) = (gid(&font, "A"), gid(&font, "B"), gid(&font, "C"));
    let doc = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg"><rect id="glyph0{a}" y="-10" width="10" height="10"/>
        <g id="glyph{a}"><rect y="-20" width="20" height="20"/><rect id="glyph{b}" y="-30" width="30" height="30"/></g>
        <rect id="glyph{b}" y="-40" width="40" height="40"/></svg>"##
    );
    let d = crate::decompile(&with_svg(&font, svg_table(&[(a, c, doc.into_bytes())])), None).unwrap();
    let boxes = |g: &str| svg_layer_of(&d, g).map(|f| drawn(&f).into_iter().map(|s| s.0).collect::<Vec<_>>());
    assert_eq!(boxes("A"), Some(vec![[0, 0, 20, 20], [0, 0, 30, 30]]));
    assert_eq!(boxes("B"), Some(vec![[0, 0, 30, 30]]));
    // Nothing in the document says what `C` is.
    assert_eq!(boxes("C"), None);
    assert!(d.warnings.iter().any(|w| w.starts_with("1 glyphs share a document")), "{:?}", d.warnings);
}

/// The text of an entity is in the document type, which is not part of the root element. Here entities
/// also stand first and last in the root, one names another, and a comment holds a declaration.
#[test]
fn a_layer_file_declares_the_entities_it_names() {
    let font = base();
    let (a, b, c) = (gid(&font, "A"), gid(&font, "B"), gid(&font, "C"));
    let shared = format!(
        r##"<?xml version="1.0"?><!-- <!ENTITY st0 "fill:#123456"> -->
        <!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd" [
        <!ENTITY far SYSTEM "far.txt"> <!ENTITY ns_note 'https://example.test/note'> <!ENTITY gap "  ">
        <!ENTITY st0 "fill:&red;;stroke:none"> <!ENTITY red "#ff0000"> <!ENTITY st1 'fill:#00ff00'> <!ENTITY red "#654321"> ]>
        <svg xmlns="http://www.w3.org/2000/svg" xmlns:note="&ns_note;">&gap;<g id="glyph{a}"><rect style="&st0;" y="-300" width="200" height="300"/></g>
        <g id="glyph{b}"><rect style="&st1;" x="300" y="-50" width="40" height="50"/></g>&gap;</svg>"##
    );
    let alone = r##"<!DOCTYPE svg [<!ENTITY blue "#0000ff">]><svg xmlns="http://www.w3.org/2000/svg"><rect fill="&blue;" y="-70" width="60" height="70"/></svg>"##;
    let table = svg_table(&[(a, b, shared.into_bytes()), (c, c, alone.as_bytes().to_vec())]);
    let d = crate::decompile(&with_svg(&font, table), None).unwrap();
    assert!(d.warnings.iter().all(|w| !w.contains("SVG")), "{:?}", d.warnings);
    let [fa, fb, fc] = ["A", "B", "C"].map(|g| svg_layer_of(&d, g).unwrap());
    for (file, at, rgb) in [(&fa, [0, 0, 200, 300], [255, 0, 0]), (&fb, [300, 0, 340, 50], [0, 255, 0]), (&fc, [0, 0, 60, 70], [0, 0, 255])] {
        let shapes = drawn(file);
        assert!(matches!(&shapes[..], [(found, paint)] if *found == at && solid(paint, rgb)), "{shapes:?}: {file}");
    }
    // Only those it names, and none that is kept in another file.
    assert!(fa.contains("<!ENTITY red") && !fa.contains("<!ENTITY st1") && !fa.contains("SYSTEM"), "{fa}");
    assert!(fb.contains("<!ENTITY st1") && !fb.contains("<!ENTITY red"), "{fb}");
    let again = compile_ttf(&d.font, &options(d.assets.clone())).unwrap().bytes;
    let table = FontRef::new(&again).unwrap().table_data(Tag::new(b"SVG ")).unwrap();
    assert_eq!(documents(table.as_bytes()).iter().map(|d| d.0).collect::<Vec<_>>(), [a, b, c]);
}

/// The XML parser recurses on nested elements, and copies an entity's text at every reference.
#[test]
fn documents_the_xml_parser_cannot_take_are_left_out() {
    let font = base();
    let (a, b, c) = (gid(&font, "A"), gid(&font, "B"), gid(&font, "C"));
    let deep = format!("<svg xmlns=\"http://www.w3.org/2000/svg\">{}{}</svg>", "<g>".repeat(200_000), "</g>".repeat(200_000));
    let long = "x".repeat(1_000_000);
    let entity = format!("<!DOCTYPE svg [<!ENTITY e \"{long}\">]><svg xmlns=\"http://www.w3.org/2000/svg\">{}</svg>", "&e;".repeat(100_000));
    let table = svg_table(&[(a, a, gzip(deep.as_bytes())), (b, b, gzip(entity.as_bytes())), (c, c, CIRCLE.as_bytes().to_vec())]);
    let d = crate::decompile(&with_svg(&font, table), None).unwrap();
    let text = d.warnings.join("\n");
    assert!(text.contains("2 documents of the `SVG ` table") && text.contains("nested") && text.contains("entities expand"), "{text}");
    assert!(svg_layer_of(&d, "A").is_none() && svg_layer_of(&d, "B").is_none() && svg_layer_of(&d, "C").is_some());
}

/// Records may point at overlapping bytes, so a small table can hold many large documents.
#[test]
fn the_text_of_all_documents_together_is_limited() {
    let font = base();
    let (a, b, c) = (gid(&font, "A"), gid(&font, "B"), gid(&font, "C"));
    let docs = [a, b, c].map(|g| (g, g, gzip(CIRCLE.as_bytes())));
    let bytes = with_svg(&font, svg_table(&docs));
    let sfnt = FontRef::new(&bytes).unwrap();
    let mut d = crate::decompile(&font, None).unwrap();
    // Room for two documents and part of the third.
    super::import_within(&sfnt, &mut d, CIRCLE.len() * 5 / 2);
    assert!(svg_layer_of(&d, "A").is_some() && svg_layer_of(&d, "B").is_some() && svg_layer_of(&d, "C").is_none());
    assert!(d.warnings.iter().any(|w| w.contains("bytes of text: the later glyphs")), "{:?}", d.warnings);
}
