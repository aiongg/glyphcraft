//! `SVG ` in a new order.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use read_fonts::types::GlyphId;
use read_fonts::{FontData, FontRead};

use super::*;

/// A table of `records` (first glyph, last glyph, document) over `docs`.
fn table(records: &[(u16, u16, usize)], docs: &[&[u8]]) -> Vec<u8> {
    let mut out = vec![0, 0];
    put_u32(&mut out, 10);
    put_u32(&mut out, 0);
    put_u16(&mut out, records.len() as u16);
    for (start, end, doc) in records {
        let before: usize = docs[..*doc].iter().map(|d| d.len()).sum();
        put_u16(&mut out, *start);
        put_u16(&mut out, *end);
        put_u32(&mut out, (2 + 12 * records.len() + before) as u32);
        put_u32(&mut out, docs[*doc].len() as u32);
    }
    docs.iter().for_each(|d| out.extend_from_slice(d));
    out
}

/// The records as (first glyph, last glyph, document text).
fn records(table: &[u8]) -> Vec<(u16, u16, String)> {
    let svg = read_fonts::tables::svg::Svg::read(FontData::new(table)).unwrap();
    let list = svg.svg_document_list().unwrap();
    list.document_records()
        .iter()
        .map(|r| {
            let doc = svg.glyph_data(GlyphId::from(r.start_glyph_id().to_u16())).unwrap();
            let doc = if doc.starts_with(&GZIP_MAGIC) { gunzip(doc, 1 << 20, 1 << 20).unwrap() } else { doc.to_vec() };
            (r.start_glyph_id().to_u16(), r.end_glyph_id().to_u16(), String::from_utf8(doc).unwrap())
        })
        .collect()
}

const FIRST: &str = r##"<?xml version="1.0"?>
<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink">
  <style>#glyph2 > path { fill: red } g#glyph3{} #glyph21 {}</style>
  <!-- glyph1 -->
  <g id="glyph1"><path d="M0 0" fill="url(#glyph3)" style="stroke:url('#glyph2');clip-path:url(#glyph1.clip)"/></g>
  <g id='glyph2'><use xlink:href="#glyph1"/><text>#glyph1</text></g>
  <g id="glyph3"><use href="#glyph3"/></g>
  <g id="glyph10"/><g id="glyph1.clip"/><g id="glyph03"/>
</svg>"##;

const FIRST_MOVED: &str = r##"<?xml version="1.0"?>
<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink">
  <style>#glyph4 > path { fill: red } g#glyph1{} #glyph21 {}</style>
  <!-- glyph1 -->
  <g id="glyph3"><path d="M0 0" fill="url(#glyph1)" style="stroke:url('#glyph4');clip-path:url(#glyph1.clip)"/></g>
  <g id='glyph4'><use xlink:href="#glyph3"/><text>#glyph1</text></g>
  <g id="glyph1"><use href="#glyph1"/></g>
  <g id="glyph10"/><g id="glyph1.clip"/><g id="glyph03"/>
</svg>"##;

/// 1 becomes 3, 2 becomes 4, 3 becomes 1, 4 becomes 2; 0 and 5 stay.
fn order() -> Order {
    Order::new(vec![0, 3, 4, 1, 2, 5])
}

fn second(four: u16) -> String {
    let path = "M0 0L10 10".repeat(40);
    format!(r#"<svg xmlns="http://www.w3.org/2000/svg"><path id="glyph{four}" d="{path}"/><path id="glyph5" d="{path}"/></svg>"#)
}

#[test]
fn document_ranges_split_and_glyph_ids_follow() {
    let packed = gzip(second(4).as_bytes());
    let input = table(&[(1, 3, 0), (4, 5, 1)], &[FIRST.as_bytes(), &packed]);
    let out = svg(&input, &order()).unwrap();
    let (a, b) = (FIRST_MOVED.to_string(), second(2));
    assert_eq!(records(&out), [(1, 1, a.clone()), (2, 2, b.clone()), (3, 4, a), (5, 5, b)]);
    assert!(out.len() < input.len() + 2 * 12 + packed.len(), "each document is stored once");

    assert_eq!(svg(&out, &order().inverse()).unwrap(), input, "the inverse order restores the table");
}

#[test]
fn a_document_without_glyph_ids_to_change_keeps_its_bytes() {
    // Not the bytes this tool's own compression writes: a stored block.
    let text = br#"<svg><g id="glyph5"/></svg>"#;
    let mut packed = vec![0x1F, 0x8B, 8, 0, 0, 0, 0, 0, 0, 255, 1];
    packed.extend((text.len() as u16).to_le_bytes());
    packed.extend((!(text.len() as u16)).to_le_bytes());
    packed.extend_from_slice(text);
    let crc = glyphcraft_container::gzip::crc32(&glyphcraft_container::gzip::crc_table(), text);
    packed.extend(crc.to_le_bytes());
    packed.extend((text.len() as u32).to_le_bytes());
    let input = table(&[(5, 5, 0)], &[&packed]);
    assert_eq!(svg(&input, &order()).unwrap(), input);
}

#[test]
fn damaged_and_hostile_svg_tables_are_refused() {
    let input = table(&[(1, 3, 0)], &[FIRST.as_bytes()]);
    for len in 0..input.len() {
        assert!(svg(&input[..len], &order()).is_err(), "{len} bytes");
    }
    assert!(svg(&table(&[(1, 2, 0)], &[b"<svg><g>"]), &order()).is_err(), "ids cannot be changed in a document that cannot be read");
    assert!(svg(&table(&[(4, 6, 0)], &[b"<svg/>"]), &order()).is_err(), "a glyph past the glyph count");
    // Records that list every glyph again and again, and a backwards one, which lists none.
    let many = vec![(0, 5, 0); 60_000];
    assert!(svg(&table(&many, &[b"<svg/>"]), &order()).unwrap_err().to_string().contains("overlap"));
    let out = svg(&table(&[(1, 1, 0), (3, 2, 0)], &[b"<svg/>"]), &order()).unwrap();
    assert_eq!(records(&out), [(3, 3, "<svg/>".to_string())]);
}
