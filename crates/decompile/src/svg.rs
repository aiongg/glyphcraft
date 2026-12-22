//! The `SVG ` table read into svg layers (`color.open.compiledColorTables`).
//!
//! - Each document record covers a range of glyphs. Every glyph of the range gets one svg layer
//!   (`LayerAttrs::svg`) on every master. A gzip-compressed document is inflated up to
//!   [`MAX_SVG_FILE_BYTES`]; a document that is not UTF-8 SVG text is left out with a warning.
//! - An svg layer holds a standalone file, not a table document, so the file is the document's
//!   content placed as an svg layer expects it: the document's user space has the baseline at
//!   y = 0 and grows downward, and the layer's file space has its bottom left at the layer's
//!   origin. The file is a `units_per_em` square that moves the content down by that much, with
//!   the layer's image transform the identity. Of the root element, the namespace declarations and
//!   the attributes that style its children are kept; its size, position and `viewBox`, which the
//!   table's renderers ignore, are not.
//! - A document shared by a range of glyphs holds one `glyph<id>` element for each. A glyph's
//!   file keeps its own element and drops the others, so the layer draws only that glyph.
//! - Documents made from paints come back as svg layers too: no paint is recovered. Exporting the
//!   layers again writes documents that draw the same, not the same bytes: the export reads the
//!   file with usvg and writes it back.
//! - Limits: [`MAX_SVG_FILE_BYTES`] per document (inflated), [`MAX_SVG_TOTAL_BYTES`] of files for
//!   the whole font, [`MAX_SVG_NODES`] XML nodes per document.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use glyphcraft_color::MAX_SVG_FILE_BYTES;
use glyphcraft_container::gzip::{self, GunzipError};
use glyphcraft_model::{Image, Layer, Transform};
use skrifa::raw::FontRef;
use skrifa::raw::types::Tag;

use crate::Decompiled;

/// Most bytes of svg layer files made from one table, all glyphs together.
pub const MAX_SVG_TOTAL_BYTES: usize = 256 << 20;
/// Most XML nodes read from one document.
pub const MAX_SVG_NODES: u32 = 1_000_000;

/// A document record: its glyph range and where its bytes lie in the table.
struct Record {
    first: u16,
    last: u16,
    at: usize,
    len: usize,
}

/// A document, parsed once for all the glyphs its record covers.
struct Parsed {
    text: String,
    /// The root's namespace declarations and inherited attributes, as text for a start tag: the
    /// first go on the file's root, the second on the group around the content.
    namespaces: String,
    attributes: String,
    /// The root element's content, from its first child to its last.
    content: Range<usize>,
    /// The outermost elements whose id is `glyph<number>`, in document order.
    glyphs: Vec<(u32, Range<usize>)>,
}

fn be16(data: &[u8], at: usize) -> Option<u16> {
    data.get(at..at.checked_add(2)?).and_then(|b| <[u8; 2]>::try_from(b).ok()).map(u16::from_be_bytes)
}

fn be32(data: &[u8], at: usize) -> Option<u32> {
    data.get(at..at.checked_add(4)?).and_then(|b| <[u8; 4]>::try_from(b).ok()).map(u32::from_be_bytes)
}

/// The records of the table's document list; the second value is how many the table declares
/// beyond what it holds.
fn records(data: &[u8]) -> Option<(Vec<Record>, usize)> {
    let list = usize::try_from(be32(data, 2)?).ok()?;
    let count = usize::from(be16(data, list)?);
    let mut out = Vec::new();
    for i in 0..count {
        let base = list.checked_add(2)?.checked_add(i.checked_mul(12)?)?;
        let (Some(first), Some(last), Some(offset), Some(len)) = (be16(data, base), be16(data, base + 2), be32(data, base + 4), be32(data, base + 8))
        else {
            return Some((out, count - i));
        };
        let at = list.checked_add(usize::try_from(offset).ok()?)?;
        out.push(Record { first, last, at, len: usize::try_from(len).ok()? });
    }
    Some((out, 0))
}

/// The text of a document record, inflated when it is compressed.
fn text(data: &[u8], r: &Record) -> Result<String, String> {
    let bytes = data.get(r.at..r.at.saturating_add(r.len)).ok_or("its bytes lie outside the table")?;
    let raw = if bytes.starts_with(&gzip::MAGIC) {
        gzip::gunzip(bytes, MAX_SVG_FILE_BYTES).map_err(|e| match e {
            GunzipError::TooLarge => format!("it inflates to more than {MAX_SVG_FILE_BYTES} bytes"),
            GunzipError::Invalid(why) => format!("it is damaged ({why})"),
        })?
    } else if bytes.len() > MAX_SVG_FILE_BYTES {
        return Err(format!("it is {} bytes; at most {MAX_SVG_FILE_BYTES} are read", bytes.len()));
    } else {
        bytes.to_vec()
    };
    String::from_utf8(raw).map_err(|_| "it is not UTF-8 text".to_string())
}

fn parse(text: String) -> Result<Parsed, String> {
    let options = roxmltree::ParsingOptions { allow_dtd: true, nodes_limit: MAX_SVG_NODES, ..roxmltree::ParsingOptions::default() };
    let (content, glyphs, namespaces, attributes) = {
        let xml = roxmltree::Document::parse_with_options(&text, options).map_err(|e| e.to_string())?;
        let root = xml.root_element();
        if root.tag_name().name() != "svg" {
            return Err("its root element is not `svg`".into());
        }
        let content = match (root.first_child(), root.last_child()) {
            (Some(a), Some(b)) => a.range().start..b.range().end,
            _ => 0..0,
        };
        let mut glyphs: Vec<(u32, Range<usize>)> = Vec::new();
        let mut covered = 0usize;
        for node in root.descendants().skip(1).filter(|n| n.is_element()) {
            let Some(number) = node.attribute("id").and_then(|id| id.strip_prefix("glyph")).and_then(|n| n.parse::<u32>().ok()) else { continue };
            let range = node.range();
            // An element inside one already taken goes with it.
            if range.start < covered {
                continue;
            }
            covered = range.end;
            glyphs.push((number, range));
        }
        let mut namespaces = String::new();
        for ns in root.namespaces() {
            // `svg` elements without a prefix, `xlink` and `xml` are declared already.
            if let Some(prefix) = ns.name().filter(|p| !matches!(*p, "xml" | "xlink")) {
                namespaces.push_str(&format!(" xmlns:{prefix}=\"{}\"", escape(ns.uri())));
            }
        }
        let mut attributes = String::new();
        for a in root.attributes().filter(|a| a.namespace().is_none() && !ROOT_ONLY.contains(&a.name())) {
            attributes.push_str(&format!(" {}=\"{}\"", a.name(), escape(a.value())));
        }
        (content, glyphs, namespaces, attributes)
    };
    Ok(Parsed { text, namespaces, attributes, content, glyphs })
}

/// Attributes of a root `svg` element that say nothing about its children. A `transform` is left
/// out too: SVG 1.1 has none there.
const ROOT_ONLY: &[&str] = &[
    "id",
    "version",
    "baseProfile",
    "x",
    "y",
    "width",
    "height",
    "viewBox",
    "preserveAspectRatio",
    "zoomAndPan",
    "contentScriptType",
    "contentStyleType",
    "transform",
];

/// `s` as the text of an attribute in double quotes.
fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('"', "&quot;").replace(['\n', '\r', '\t'], " ")
}

impl Parsed {
    /// The layer file for `gid`: the content in a square of `upm` units, moved down by `upm`. A
    /// document of several glyphs (`shared`) keeps only `gid`'s element among the `glyph<id>` ones.
    fn file(&self, gid: u16, upm: u16, shared: bool) -> String {
        let u = upm;
        let mut out = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink"{} width="{u}" height="{u}" viewBox="0 0 {u} {u}"><g transform="translate(0 {u})"{}>"#,
            self.namespaces, self.attributes
        );
        let mut at = self.content.start;
        if shared {
            for (number, range) in &self.glyphs {
                if *number == u32::from(gid) || range.start < at {
                    continue;
                }
                out.push_str(self.text.get(at..range.start).unwrap_or_default());
                at = range.end;
            }
        }
        out.push_str(self.text.get(at..self.content.end).unwrap_or_default());
        out.push_str("</g></svg>");
        out
    }
}

/// Reads the `SVG ` table of `sfnt`, if there is one.
pub(crate) fn import(sfnt: &FontRef, d: &mut Decompiled) {
    let Some(table) = sfnt.table_data(Tag::new(b"SVG ")) else { return };
    let data = table.as_bytes();
    let Some((records, missing)) = records(data) else {
        d.warnings.push("the `SVG ` table could not be read: its SVG colour glyphs open with their outlines only".into());
        return;
    };
    if missing > 0 {
        d.warnings.push(format!("the `SVG ` table lists {missing} more documents than it holds; they are left out"));
    }
    let names: Vec<String> = d.font.glyphs.as_arcs().iter().map(|g| g.name.clone()).collect();
    let masters: Vec<String> = d.font.masters.iter().map(|m| m.id.as_str().to_string()).collect();
    let upm = d.font.units_per_em;
    let mut parsed: HashMap<(usize, usize), Result<Arc<Parsed>, String>> = HashMap::new();
    let mut seen: HashSet<u16> = HashSet::new();
    let mut budget = MAX_SVG_TOTAL_BYTES;
    let (mut left_out, mut overlaps, mut over_budget) = (Vec::<String>::new(), 0usize, false);
    for r in &records {
        if r.first > r.last {
            left_out.push(format!("glyphs {} to {}: the range is reversed", r.first, r.last));
            continue;
        }
        let doc = parsed.entry((r.at, r.len)).or_insert_with(|| text(data, r).and_then(parse).map(Arc::new));
        let doc = match doc {
            Ok(doc) => Arc::clone(doc),
            Err(why) => {
                left_out.push(format!("glyphs {} to {}: {why}", r.first, r.last));
                continue;
            }
        };
        let shared = r.first != r.last;
        for gid in r.first..=r.last {
            let Some(name) = names.get(usize::from(gid)) else { break };
            if !seen.insert(gid) {
                overlaps += 1;
                continue;
            }
            let file = doc.file(gid, upm, shared);
            if file.len() > budget {
                over_budget = true;
                break;
            }
            budget -= file.len();
            let path = format!("Images/svg-{gid}.svg");
            d.assets.insert(path.clone(), file.into_bytes());
            let Some(mut glyph) = d.font.glyphs.get_mut(name) else { continue };
            for master in &masters {
                let Some(width) = glyph.layers.iter().find(|l| l.id == *master).map(|l| l.width) else { continue };
                let mut layer = Layer::new(master.as_str(), width);
                let mut n = 0usize;
                layer.id = loop {
                    let id = if n == 0 { format!("{master}.svg") } else { format!("{master}.svg.{n}") };
                    n += 1;
                    if !glyph.layers.iter().any(|l| l.id == id) {
                        break id;
                    }
                };
                layer.info.name = Some("svg".into());
                layer.info.attrs.svg = true;
                let transform = Transform::Decomposed { pos: (0.0, 0.0), scale: (1.0, 1.0), angle: 0.0, slant: (0.0, 0.0) };
                layer.info.image = Some(Image { path: Some(path.clone()), transform, ..Image::default() });
                glyph.layers.push(layer);
            }
        }
        if over_budget {
            break;
        }
    }
    if !left_out.is_empty() {
        let shown: Vec<&str> = left_out.iter().take(5).map(String::as_str).collect();
        let more = left_out.len().saturating_sub(5);
        d.warnings.push(format!(
            "{} documents of the `SVG ` table could not be read and are left out ({}{})",
            left_out.len(),
            shown.join("; "),
            if more > 0 { format!("; and {more} more") } else { String::new() }
        ));
    }
    if overlaps > 0 {
        d.warnings.push(format!("the `SVG ` table has more than one document for {overlaps} glyphs; the first of each was read"));
    }
    if over_budget {
        d.warnings.push(format!(
            "the `SVG ` documents make more than {MAX_SVG_TOTAL_BYTES} bytes of files: the later glyphs open with their outlines only"
        ));
    }
}

#[cfg(test)]
mod tests;
