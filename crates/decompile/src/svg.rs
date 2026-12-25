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
//!   table's renderers ignore, are not. The file declares those of the document's own entities that
//!   it names, directly or through others; an entity kept outside the document is never read.
//! - A glyph's file draws the document's `glyph<id>` element alone, as the table's specification
//!   has it: the content is in a `defs`, followed by a `use` of that element
//!   ([`glyphcraft_color::svg_draw::glyph_alone`] draws the document the same way). Of the other
//!   glyphs' elements the file has only those the glyph refers to, directly or through others, and
//!   the style sheets in them; everything outside them stays.
//! - A document without that element is kept whole when no other glyph uses it. When others do,
//!   nothing in it says what the glyph is: the glyph gets no layer, with a warning.
//! - Documents made from paints come back as svg layers too: no paint is recovered. Exporting the
//!   layers again writes documents that draw the same, not the same bytes: the export reads the
//!   file with usvg and writes it back.
//! - Limits: [`MAX_SVG_FILE_BYTES`] per document (inflated), [`MAX_SVG_TOTAL_BYTES`] of files for
//!   the whole font and as much text in its documents (inflated), [`MAX_SVG_NODES`] XML nodes per
//!   document, [`MAX_COLOR_LAYERS`] layers, and the limits on nesting and entities of
//!   [`glyphcraft_color::svg_import::check_text`].

use std::collections::hash_map::Entry;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use glyphcraft_color::MAX_SVG_FILE_BYTES;
use glyphcraft_container::gzip::{self, GunzipError};
use glyphcraft_model::{Image, Transform};
use skrifa::raw::FontRef;
use skrifa::raw::types::Tag;

use crate::Decompiled;
use crate::bitmap::{MAX_COLOR_LAYERS, add_color_layers, masters_by_id};

/// Most bytes of svg layer files made from one table, all glyphs together, and of text in the
/// documents read for them.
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

/// A document, parsed once for all the glyphs its records cover.
struct Parsed {
    text: String,
    /// The root's namespace declarations and inherited attributes, as text for a start tag: the
    /// first go on the file's root, the second on the group around the content.
    namespaces: String,
    attributes: String,
    /// The root element's content, from its first child to its last.
    content: Range<usize>,
    /// The number of the glyph whose element the root is.
    root: Option<u32>,
    entities: Entities,
    /// The content without the parts: the outermost elements below the root whose id is
    /// `glyph<number>`. The style sheets in a part are here too, at its place.
    common: String,
    /// The parts, each with its place in `common`, in document order.
    parts: Vec<(usize, Range<usize>)>,
    /// The part that holds the first element of each glyph, as a node of `links`.
    glyphs: HashMap<u32, usize>,
    /// What each node refers to: [`EVERY`], [`OUTSIDE`], the parts from [`PARTS`] on, then the
    /// rules and the class and id names of the style sheets.
    links: Vec<Vec<usize>>,
}

/// The node of [`Parsed::links`] for what applies to every glyph: the root's attributes and the
/// style rules that name no class or id.
const EVERY: usize = 0;
/// The node for the content outside the parts.
const OUTSIDE: usize = 1;
/// The node of the first part.
const PARTS: usize = 2;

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

/// Most bytes one byte of deflate data inflates to.
const MAX_INFLATION: usize = 1_032;

/// The text of a document record, inflated when it is compressed. What reading it cost is taken
/// from `left`; `None` when a document has more text than that.
fn text(data: &[u8], r: &Record, left: &mut usize) -> Option<Result<String, String>> {
    let Some(bytes) = data.get(r.at..r.at.saturating_add(r.len)) else { return Some(Err("its bytes lie outside the table".into())) };
    let raw = if bytes.starts_with(&gzip::MAGIC) {
        let limit = MAX_SVG_FILE_BYTES.min(*left);
        match gzip::gunzip(bytes, limit) {
            Ok(raw) => raw,
            Err(GunzipError::TooLarge) if limit < MAX_SVG_FILE_BYTES => return None,
            Err(e) => {
                // How much was inflated before the error is not known; this is the most it can be.
                *left = left.saturating_sub(bytes.len().saturating_mul(MAX_INFLATION).min(limit));
                return Some(Err(match e {
                    GunzipError::TooLarge => format!("it inflates to more than {MAX_SVG_FILE_BYTES} bytes"),
                    GunzipError::Invalid(why) => format!("it is damaged ({why})"),
                }));
            }
        }
    } else if bytes.len() > MAX_SVG_FILE_BYTES {
        return Some(Err(format!("it is {} bytes; at most {MAX_SVG_FILE_BYTES} are read", bytes.len())));
    } else if bytes.len() > *left {
        return None;
    } else {
        bytes.to_vec()
    };
    *left = left.checked_sub(raw.len().max(1))?;
    Some(String::from_utf8(raw).map_err(|_| "it is not UTF-8 text".to_string()))
}

fn parse(text: String) -> Result<Parsed, String> {
    // The parser recurses on nested elements and expands entities without a limit on their size.
    glyphcraft_color::svg_import::check_text(&text).map_err(|e| e.to_string())?;
    let options = roxmltree::ParsingOptions { allow_dtd: true, nodes_limit: MAX_SVG_NODES, ..roxmltree::ParsingOptions::default() };
    let (namespaces, attributes, content, root, entities, common, parts, glyphs, links) = {
        let xml = roxmltree::Document::parse_with_options(&text, options).map_err(|e| e.to_string())?;
        let root = xml.root_element();
        if root.tag_name().name() != "svg" {
            return Err("its root element is not `svg`".into());
        }
        // Between the root's tags. The range of a child is no guide: that of text from an entity lies
        // in the entity's declaration.
        let whole = root.range();
        let content = unquoted(&text, whole.start, b">")
            .and_then(|open| text.get(open..whole.end)?.rfind("</").map(|len| open..open.saturating_add(len)))
            .unwrap_or(0..0);
        let entities = Entities::read(text.get(..whole.start).unwrap_or_default());

        let mut parts: Vec<Range<usize>> = Vec::new();
        let mut glyphs: HashMap<u32, usize> = HashMap::new();
        // The node with the first element of each id, the one a reference means.
        let mut ids: HashMap<&str, usize> = HashMap::new();
        let mut references: Vec<(usize, &str)> = Vec::new();
        // The classes and ids elements have, by node.
        let mut names: Vec<(usize, &str)> = Vec::new();
        let mut sheets: Vec<Sheet> = Vec::new();
        let mut covered = 0usize;
        for element in root.descendants().filter(|n| n.is_element()) {
            let id = element.attribute("id");
            let number = id.and_then(glyph_number);
            let range = element.range();
            let node = if element == root {
                EVERY
            } else if range.start < covered {
                // Inside the last part.
                PARTS + parts.len().saturating_sub(1)
            } else if number.is_some() {
                covered = range.end;
                parts.push(range);
                PARTS + parts.len().saturating_sub(1)
            } else {
                OUTSIDE
            };
            if let Some(number) = number {
                glyphs.entry(number).or_insert(node);
            }
            if let Some(id) = id {
                ids.entry(id).or_insert(node);
                names.push((node, id));
            }
            names.extend(element.attribute("class").into_iter().flat_map(str::split_ascii_whitespace).map(|class| (node, class)));
            for a in element.attributes() {
                if a.name() == "href" {
                    references.extend(a.value().trim().strip_prefix('#').map(|id| (node, id)));
                }
                references.extend(url_ids(a.value()).map(|id| (node, id)));
            }
            if element.tag_name().name() == "style" {
                let css: String = element.descendants().filter(|n| n.is_text()).filter_map(|n| n.text()).collect();
                let mut tag = "<style".to_string();
                for name in ["type", "media"] {
                    if let Some(value) = element.attribute(name) {
                        tag.push_str(&format!(" {name}=\"{}\"", escape(value)));
                    }
                }
                sheets.push(Sheet { node, text: format!("{tag}>{}</style>", escape(&css).replace('>', "&gt;")), css: without_comments(&css) });
            }
        }

        let mut links: Vec<Vec<usize>> = vec![Vec::new(); PARTS + parts.len()];
        // The nodes of the names that style rules select.
        let mut selected: HashMap<&str, usize> = HashMap::new();
        for (selectors, body) in sheets.iter().flat_map(|s| style_rules(&s.css)) {
            let rule = links.len();
            links.push(url_ids(body).filter_map(|id| ids.get(id).copied()).collect());
            for selector in selectors.split(',') {
                let from = match last_name(selector) {
                    None => EVERY,
                    Some(name) => *selected.entry(name).or_insert_with(|| {
                        links.push(Vec::new());
                        links.len().saturating_sub(1)
                    }),
                };
                link(&mut links, from, rule);
            }
        }
        for (node, id) in references {
            if let Some(to) = ids.get(id) {
                link(&mut links, node, *to);
            }
        }
        for (node, name) in names {
            if let Some(to) = selected.get(name) {
                link(&mut links, node, *to);
            }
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

        let mut common = String::new();
        let mut placed: Vec<(usize, Range<usize>)> = Vec::with_capacity(parts.len());
        let mut at = content.start;
        let mut inside = sheets.iter().filter(|s| s.node >= PARTS).peekable();
        for (i, range) in parts.into_iter().enumerate() {
            common.push_str(text.get(at..range.start).unwrap_or_default());
            at = range.end;
            while let Some(sheet) = inside.next_if(|s| s.node == PARTS + i) {
                common.push_str(&sheet.text);
            }
            placed.push((common.len(), range));
        }
        common.push_str(text.get(at..content.end).unwrap_or_default());
        let number = root.attribute("id").and_then(glyph_number);
        (namespaces, attributes, content, number, entities, common, placed, glyphs, links)
    };
    Ok(Parsed { text, namespaces, attributes, content, root, entities, common, parts, glyphs, links })
}

/// The entities a document declares with their text in it.
struct Entities {
    /// The place in `declared` of each name's first declaration, the one that counts.
    names: HashMap<String, usize>,
    /// Each declaration as it is written, with the places of those its text names.
    declared: Vec<(String, BTreeSet<usize>)>,
}

impl Entities {
    /// The entities of `prolog`, the text before the root element of a document the parser has read.
    fn read(prolog: &str) -> Self {
        let mut found: Vec<(&str, &str, &str)> = Vec::new();
        let mut rest = prolog;
        while let Some(tag) = rest.find('<').and_then(|at| rest.get(at..)) {
            let past = |from: usize, end: &str| tag.get(from..)?.find(end).map(|at| from.saturating_add(at).saturating_add(end.len()));
            let end = if tag.starts_with("<!--") {
                past(4, "-->")
            } else if tag.starts_with("<?") {
                past(2, "?>")
            } else if tag.starts_with("<!DOCTYPE") {
                unquoted(tag, 0, b"[>")
            } else if tag.starts_with("<!ENTITY") {
                unquoted(tag, 0, b">")
            } else {
                past(2, ">")
            };
            let Some((whole, behind)) = end.and_then(|end| tag.split_at_checked(end)) else { break };
            found.extend(entity(whole).map(|(name, value)| (name, whole, value)));
            rest = behind;
        }
        let mut names: HashMap<String, usize> = HashMap::new();
        for (at, (name, ..)) in found.iter().enumerate() {
            names.entry((*name).to_string()).or_insert(at);
        }
        let declared = found
            .iter()
            .map(|(_, whole, value)| ((*whole).to_string(), references(value).filter_map(|name| names.get(name).copied()).collect()))
            .collect();
        Self { names, declared }
    }

    /// A document type that declares the entities `text` names, directly or through others; empty when
    /// it names none.
    fn for_text(&self, text: &str) -> String {
        if self.names.is_empty() {
            return String::new();
        }
        let mut needed: BTreeSet<usize> = BTreeSet::new();
        let mut open: Vec<usize> = references(text).filter_map(|name| self.names.get(name).copied()).filter(|at| needed.insert(*at)).collect();
        while let Some((_, named)) = open.pop().and_then(|at| self.declared.get(at)) {
            open.extend(named.iter().copied().filter(|at| needed.insert(*at)));
        }
        if needed.is_empty() {
            return String::new();
        }
        let declarations: String = needed.iter().filter_map(|at| self.declared.get(*at)).map(|(whole, _)| whole.as_str()).collect();
        format!("<!DOCTYPE svg [{declarations}]>")
    }
}

/// The name and text of an entity declaration; `None` for other tags and an entity whose text is in
/// another file.
fn entity(tag: &str) -> Option<(&str, &str)> {
    let rest = tag.strip_prefix("<!ENTITY")?.trim_start();
    let rest = rest.strip_prefix('%').map_or(rest, str::trim_start);
    let (name, rest) = rest.split_once(|c: char| c.is_ascii_whitespace())?;
    let rest = rest.trim_start();
    let quote = rest.chars().next().filter(|c| matches!(c, '"' | '\''))?;
    let (value, _) = rest.get(1..)?.split_once(quote)?;
    Some((name, value))
}

/// The names between each `&` of `text` and the next `;`, which are entities, or not where the `&` is
/// in a comment or `CDATA`.
fn references(text: &str) -> impl Iterator<Item = &str> {
    text.split('&').skip(1).filter_map(|rest| rest.split_once(';')).map(|(name, _)| name)
}

/// The index just past the first of `ends` in `text` at or after `from`, quoted text skipped.
fn unquoted(text: &str, from: usize, ends: &[u8]) -> Option<usize> {
    let mut quote = None;
    for (at, b) in text.bytes().enumerate().skip(from) {
        match quote {
            Some(q) if b == q => quote = None,
            Some(_) => {}
            None if matches!(b, b'"' | b'\'') => quote = Some(b),
            None if ends.contains(&b) => return Some(at.saturating_add(1)),
            None => {}
        }
    }
    None
}

/// A `style` element: the node it is in, the element written anew, and its rules without comments.
struct Sheet {
    node: usize,
    text: String,
    css: String,
}

fn link(links: &mut [Vec<usize>], from: usize, to: usize) {
    if let Some(list) = links.get_mut(from) {
        list.push(to);
    }
}

/// The number of an id `glyph<number>` as the table's specification spells it, without zeros before it.
fn glyph_number(id: &str) -> Option<u32> {
    let digits = id.strip_prefix("glyph")?;
    digits.parse::<u32>().ok().filter(|n| n.to_string() == digits)
}

/// The ids `text`, an attribute's value or style text, refers to as `url(#id)`.
fn url_ids(text: &str) -> impl Iterator<Item = &str> {
    text.split("url(").skip(1).filter_map(|rest| {
        let id = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '"' || c == '\'').strip_prefix('#')?;
        id.split([')', '"', '\'']).next().map(str::trim_end)
    })
}

/// The rules of a style sheet that refer to elements, as selectors and declarations.
fn style_rules(css: &str) -> impl Iterator<Item = (&str, &str)> {
    css.split('}').filter_map(|rule| rule.rsplit_once('{')).filter(|(_, body)| body.contains("url("))
}

/// The last class or id a selector names, which an element has or has around it where the selector
/// applies; `None` when it names none, or may name it in a form not read here.
fn last_name(selector: &str) -> Option<&str> {
    if selector.contains(['(', '[', '\\', '"', '\'']) {
        return None;
    }
    let (_, name) = selector.rsplit_once(['.', '#'])?;
    name.split(|c: char| c.is_ascii() && !c.is_ascii_alphanumeric() && c != '-' && c != '_').next().filter(|n| !n.is_empty())
}

/// `css` with a space for each comment.
fn without_comments(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    while let Some((before, after)) = rest.split_once("/*") {
        out.push_str(before);
        out.push(' ');
        rest = after.split_once("*/").map_or("", |(_, after)| after);
    }
    out.push_str(rest);
    out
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
    /// The layer file for `gid`: in a square of `upm` units, moved down by `upm`, the glyph's
    /// element alone, or the whole content when the root is that element or the document has none.
    /// `None` when it has none and is `shared` with other glyphs.
    fn file(&self, gid: u16, upm: u16, shared: bool) -> Option<String> {
        let (u, number) = (upm, u32::from(gid));
        let element = self.glyphs.get(&number).filter(|_| self.root != Some(number));
        if element.is_none() && self.root != Some(number) && shared {
            return None;
        }
        let mut out = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink"{} width="{u}" height="{u}" viewBox="0 0 {u} {u}"><g transform="translate(0 {u})"{}>"#,
            self.namespaces, self.attributes
        );
        if let Some(element) = element {
            out.push_str("<defs>");
            let mut at = 0usize;
            for (place, range) in self.needed(*element).into_iter().filter_map(|part| self.parts.get(part)) {
                out.push_str(self.common.get(at..*place).unwrap_or_default());
                out.push_str(self.text.get(range.clone()).unwrap_or_default());
                at = *place;
            }
            out.push_str(self.common.get(at..).unwrap_or_default());
            out.push_str(&format!("</defs><use xlink:href=\"#glyph{number}\"/>"));
        } else {
            out.push_str(self.text.get(self.content.clone()).unwrap_or_default());
        }
        out.push_str("</g></svg>");
        let doctype = self.entities.for_text(&out);
        out.insert_str(0, &doctype);
        Some(out)
    }

    /// The parts, by place in `parts`, that the node `glyph` needs: its own and those it refers to,
    /// directly or through others.
    fn needed(&self, glyph: usize) -> BTreeSet<usize> {
        let mut seen: HashSet<usize> = HashSet::from([EVERY, glyph]);
        let mut open = vec![EVERY, glyph];
        let mut parts = BTreeSet::new();
        while let Some(node) = open.pop() {
            if let Some(part) = node.checked_sub(PARTS).filter(|p| *p < self.parts.len()) {
                parts.insert(part);
            }
            open.extend(self.links.get(node).into_iter().flatten().copied().filter(|to| seen.insert(*to)));
        }
        parts
    }
}

/// Reads the `SVG ` table of `sfnt`, if there is one.
pub(crate) fn import(sfnt: &FontRef, d: &mut Decompiled) {
    import_within(sfnt, d, MAX_SVG_TOTAL_BYTES);
}

/// [`import`] with the most bytes of text read from the documents.
fn import_within(sfnt: &FontRef, d: &mut Decompiled, text_limit: usize) {
    let Some(table) = sfnt.table_data(Tag::new(b"SVG ")) else { return };
    let data = table.as_bytes();
    let Some((records, missing)) = records(data) else {
        d.warnings.push("the `SVG ` table could not be read: its SVG color glyphs open with their outlines only".into());
        return;
    };
    if missing > 0 {
        d.warnings.push(format!(
            "the `SVG ` table lists {missing} more {documents} left out",
            documents = glyphcraft_model::noun(missing, "document than it holds; it is", "documents than it holds; they are")
        ));
    }
    let names: Vec<String> = d.font.glyphs.as_arcs().iter().map(|g| g.name.clone()).collect();
    let masters = masters_by_id(&d.font);
    let mut room = MAX_COLOR_LAYERS;
    let upm = d.font.units_per_em;
    let mut parsed: HashMap<(usize, usize), Result<Arc<Parsed>, String>> = HashMap::new();
    let mut seen: HashSet<u16> = HashSet::new();
    let mut budget = MAX_SVG_TOTAL_BYTES;
    let mut text_left = text_limit;
    let (mut left_out, mut overlaps, mut unnamed) = (Vec::<String>::new(), 0usize, 0usize);
    // How many glyphs each document is for, all its records together.
    let mut users: HashMap<(usize, usize), usize> = HashMap::new();
    for r in records.iter().filter(|r| r.first <= r.last) {
        *users.entry((r.at, r.len)).or_default() += usize::from(r.last - r.first) + 1;
    }
    // The limit that stopped the reading.
    let mut stopped: Option<String> = None;
    for r in &records {
        if r.first > r.last {
            left_out.push(format!("glyphs {} to {}: the range is reversed", r.first, r.last));
            continue;
        }
        let doc = match parsed.entry((r.at, r.len)) {
            Entry::Occupied(known) => known.into_mut(),
            Entry::Vacant(new) => {
                let Some(text) = text(data, r, &mut text_left) else {
                    stopped = Some(format!("hold more than {text_limit} bytes of text"));
                    break;
                };
                new.insert(text.and_then(parse).map(Arc::new))
            }
        };
        let doc = match doc {
            Ok(doc) => Arc::clone(doc),
            Err(why) => {
                left_out.push(format!("glyphs {} to {}: {why}", r.first, r.last));
                continue;
            }
        };
        let shared = users.get(&(r.at, r.len)).is_some_and(|n| *n > 1);
        for gid in r.first..=r.last {
            let Some(name) = names.get(usize::from(gid)) else { break };
            if !seen.insert(gid) {
                overlaps += 1;
                continue;
            }
            let Some(file) = doc.file(gid, upm, shared) else {
                unnamed += 1;
                continue;
            };
            if file.len() > budget {
                stopped = Some(format!("make more than {MAX_SVG_TOTAL_BYTES} bytes of files"));
                break;
            }
            budget -= file.len();
            let path = format!("Images/svg-{gid}.svg");
            let Some(mut glyph) = d.font.glyphs.get_mut(name) else { continue };
            let added = add_color_layers(&mut glyph, &masters, "svg", &mut room, |layer| {
                layer.info.name = Some("svg".into());
                layer.info.attrs.svg = true;
                let transform = Transform::Decomposed { pos: (0.0, 0.0), scale: (1.0, 1.0), angle: 0.0, slant: (0.0, 0.0) };
                layer.info.image = Some(Image { path: Some(path.clone()), transform, ..Image::default() });
            });
            if added.is_none() {
                stopped = Some(format!("make more than {MAX_COLOR_LAYERS} layers"));
                break;
            }
            d.assets.insert(path, file.into_bytes());
        }
        if stopped.is_some() {
            break;
        }
    }
    if !left_out.is_empty() {
        let shown: Vec<&str> = left_out.iter().take(5).map(String::as_str).collect();
        let more = left_out.len().saturating_sub(5);
        d.warnings.push(format!(
            "{} {documents} left out ({}{})",
            left_out.len(),
            shown.join("; "),
            if more > 0 { format!("; and {more} more") } else { String::new() },
            documents = glyphcraft_model::noun(
                left_out.len(),
                "document of the `SVG ` table could not be read and is",
                "documents of the `SVG ` table could not be read and are"
            )
        ));
    }
    if overlaps > 0 {
        d.warnings.push(format!(
            "the `SVG ` table has more than one document for {overlaps} {glyphs} was read",
            glyphs = glyphcraft_model::noun(overlaps, "glyph; the first", "glyphs; the first of each")
        ));
    }
    if unnamed > 0 {
        d.warnings.push(format!(
            "{unnamed} {glyphs}",
            glyphs = glyphcraft_model::noun(
                unnamed,
                "glyph uses a document of the `SVG ` table that has no element with its id (`glyph<ID>`): it opens with its outlines only",
                "glyphs share a document of the `SVG ` table that has no element with their id (`glyph<ID>`): they open with their outlines only"
            )
        ));
    }
    if let Some(why) = stopped {
        d.warnings.push(format!("the `SVG ` documents {why}: the later glyphs open with their outlines only"));
    }
}

#[cfg(test)]
pub(crate) mod tests;
