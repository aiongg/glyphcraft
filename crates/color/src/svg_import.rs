//! Referenced SVG files as glyph documents (M11.10): the file of an svg layer, parsed with usvg
//! and written back with the layer's image transform and the `glyph<ID>` id.
//!
//! Rows: `color.svg.threeSources`, `color.svg.imageTransform`, `color.svg.layerHoldsFile`.
//!
//! Contract (`docs/plans/M11.md` § 3 › Limits):
//! - Files over [`crate::MAX_SVG_FILE_BYTES`], nested deeper than [`crate::MAX_SVG_DEPTH`], or
//!   with external references are refused with [`crate::ColorError::BadSvg`].
//! - Files whose references (`use`, markers, clip paths, masks, filters, patterns) copy more than
//!   [`crate::MAX_SVG_EXPANDED_BYTES`] into place are refused ([`crate::svg_expand`]).
//! - usvg runs without text and without system fonts; embedded bitmaps are kept. Text and embedded
//!   images that cannot be used are left out, and [`ImportedSvg::notes`] says so.
//! - An embedded JPEG whose Exif orientation turns it is replaced by a PNG of the upright image,
//!   because usvg and many renderers place and draw the pixels as they are stored. Those of one
//!   file hold at most [`MAX_PIXELS`] pixels together.
//!
//! Placement: the file's user space (y down, its top left at the origin) is placed like a
//! bitmap's pixel grid, with its bottom left at the image's origin on the layer and one user
//! unit per font unit before the layer's image transform. The result goes into a group inside
//! the glyph group, whose own transform flips y at the baseline. Content outside the file's
//! width and height is kept, not clipped.
//!
//! The file is checked before usvg sees it: its text is checked for deep nesting and for entities
//! that expand too far ([`check_text`]), the XML is parsed once with a node limit, its
//! element depth measured without recursion, and every link checked to be local (`#id`) or
//! embedded (`data:`). usvg then reads the parsed tree with a resolver that never opens a file
//! and drops compressed embedded SVG images, whose unpacked size has no bound. Any other embedded
//! SVG image meets the same checks as the file, and all of them together expand to at most
//! [`crate::MAX_SVG_EXPANDED_BYTES`].

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use glyphcraft_geom::Affine;
use glyphcraft_imagery::{MAX_PIXELS, decode_rgba, is_turned, to_png};
use usvg::roxmltree;

use crate::svg::matrix;
use crate::{ColorError, MAX_SVG_DEPTH, MAX_SVG_DOCUMENT_BYTES, MAX_SVG_EXPANDED_BYTES, MAX_SVG_FILE_BYTES};

/// Most XML nodes read from one SVG file (usvg's own limit for its tree).
const MAX_SVG_NODES: u32 = 1_000_000;

/// An SVG file as a glyph document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportedSvg {
    pub text: String,
    /// What of the file the document leaves out, one line for each reason.
    pub notes: Vec<String>,
}

/// The document of glyph `gid` drawing the SVG file `svg`, placed by `transform` (the layer's
/// image transform, font units, y up).
pub fn import(svg: &[u8], transform: Affine, gid: u16) -> Result<ImportedSvg, ColorError> {
    import_placed(svg, |_, _| transform, gid)
}

/// [`import`] with the transform chosen by `place` from the width and height usvg gives the
/// file's viewport (its `width` and `height`, else its `viewBox`'s, else 100).
pub(crate) fn import_placed(svg: &[u8], place: impl FnOnce(f64, f64) -> Affine, gid: u16) -> Result<ImportedSvg, ColorError> {
    let xml = parse(file_text(svg)?)?;
    check_references(&xml)?;
    crate::svg_expand::check(&xml)?;
    let mut notes = Vec::new();
    if xml.descendants().any(|n| n.is_text() && n.text().is_some_and(|t| !t.trim().is_empty()) && in_text(n)) {
        notes.push("its text is left out: only shapes and images are read, so convert the text to outlines".to_string());
    }

    // What the embedded SVG images may still expand to, the pixels that may still be decoded to
    // turn embedded JPEGs, and how many images were left out.
    let room = AtomicUsize::new(MAX_SVG_EXPANDED_BYTES);
    let pixels = AtomicU64::new(MAX_PIXELS);
    let refused = AtomicUsize::new(0);
    let embedded: usvg::ImageHrefDataResolverFn<'_> = Box::new(|mime: &str, data: Arc<Vec<u8>>, options: &usvg::Options| {
        let kind = if is_turned(&data) {
            upright(&data, &pixels)
        } else if embedded_fits(&data, &room) {
            (usvg::ImageHrefResolver::default_data_resolver())(mime, data, options)
        } else {
            None
        };
        if kind.is_none() {
            refused.fetch_add(1, Ordering::Relaxed);
        }
        kind
    });
    let options = usvg::Options {
        resources_dir: None,
        image_href_resolver: usvg::ImageHrefResolver { resolve_data: embedded, resolve_string: Box::new(no_file) },
        ..usvg::Options::default()
    };
    let tree = usvg::Tree::from_xmltree(&xml, &options).map_err(|e| ColorError::BadSvg(e.to_string()))?;
    if refused.load(Ordering::Relaxed) > 0 {
        notes.push("an embedded image is left out: it is damaged, compressed SVG, or an image past the limits".to_string());
    }
    let height = f64::from(tree.size().height());
    let transform = place(f64::from(tree.size().width()), height);

    // Ids from the file get a prefix, so none of them can be the glyph group's `glyph<ID>`.
    let write = usvg::WriteOptions {
        id_prefix: Some("svg-".to_string()),
        indent: usvg::Indent::None,
        attributes_indent: usvg::Indent::None,
        ..usvg::WriteOptions::default()
    };
    let written = tree.to_string(&write);
    let (xlink, content) = root_content(&written).ok_or_else(|| ColorError::BadSvg("usvg wrote a document without a root element".to_string()))?;

    let flip = Affine::new([1.0, 0.0, 0.0, -1.0, 0.0, height]);
    let placement = matrix(transform * flip)?;
    let mut out = String::with_capacity(content.len() + 256);
    out.push_str(r#"<svg xmlns="http://www.w3.org/2000/svg""#);
    if xlink {
        out.push_str(r#" xmlns:xlink="http://www.w3.org/1999/xlink""#);
    }
    out.push_str(r#" version="1.1"><g id="glyph"#);
    out.push_str(&gid.to_string());
    out.push_str(r#"" transform="matrix(1 0 0 -1 0 0)"><g transform=""#);
    out.push_str(&placement);
    out.push_str(r#"">"#);
    out.push_str(content);
    out.push_str("</g></g></svg>");
    if out.len() > MAX_SVG_DOCUMENT_BYTES {
        return Err(ColorError::LimitExceeded { what: "bytes in one SVG document", limit: MAX_SVG_DOCUMENT_BYTES });
    }
    Ok(ImportedSvg { text: out, notes })
}

/// The text of the SVG file `svg`, which is neither compressed nor larger than
/// [`MAX_SVG_FILE_BYTES`].
pub(crate) fn file_text(svg: &[u8]) -> Result<&str, ColorError> {
    if svg.len() > MAX_SVG_FILE_BYTES {
        return Err(ColorError::BadSvg(format!("it is {} bytes; at most {MAX_SVG_FILE_BYTES} are read", svg.len())));
    }
    if svg.starts_with(&[0x1f, 0x8b]) {
        return Err(ColorError::BadSvg("compressed SVG files are not read; save it uncompressed".to_string()));
    }
    std::str::from_utf8(svg).map_err(|_| ColorError::BadSvg("it is not UTF-8 text".to_string()))
}

/// `text` as XML within the limits on size and nesting, with every number usvg cannot take
/// refused.
pub(crate) fn parse(text: &str) -> Result<roxmltree::Document<'_>, ColorError> {
    check_text(text)?;
    let options = roxmltree::ParsingOptions { allow_dtd: true, nodes_limit: MAX_SVG_NODES, ..roxmltree::ParsingOptions::default() };
    let xml = roxmltree::Document::parse_with_options(text, options).map_err(|e| ColorError::BadSvg(e.to_string()))?;
    check_depth(&xml)?;
    crate::svg_filter::check_orders(&xml)?;
    Ok(xml)
}

/// Whether `node` lies in a `text` element.
fn in_text(node: roxmltree::Node) -> bool {
    node.ancestors().any(|a| a.is_element() && a.tag_name().name() == "text")
}

/// Whether usvg may read the embedded image `data`: anything but compressed data, and an SVG
/// image (text that starts a tag) only when it meets the checks a file does and expands to no
/// more than `room` has left.
fn embedded_fits(data: &[u8], room: &AtomicUsize) -> bool {
    if data.starts_with(&[0x1f, 0x8b]) {
        return false;
    }
    let starts_a_tag = |t: &&str| t.trim_start_matches('\u{feff}').trim_start().starts_with('<');
    let Some(text) = std::str::from_utf8(data).ok().filter(starts_a_tag) else { return true };
    let Ok(size) = parse(text).and_then(|xml| crate::svg_expand::check(&xml)) else { return false };
    room.try_update(Ordering::Relaxed, Ordering::Relaxed, |left| left.checked_sub(size)).is_ok()
}

/// The embedded image `data`, which its orientation turns, as a PNG of the upright image; `None`
/// when it cannot be decoded within the `left` pixels, which its own are taken from.
fn upright(data: &[u8], left: &AtomicU64) -> Option<usvg::ImageKind> {
    let image = decode_rgba(data, left.load(Ordering::Relaxed)).ok()?;
    let used = u64::from(image.width).saturating_mul(u64::from(image.height));
    left.try_update(Ordering::Relaxed, Ordering::Relaxed, |left| left.checked_sub(used)).ok()?;
    Some(usvg::ImageKind::PNG(Arc::new(to_png(&image).ok()?)))
}

/// A link to a file is never followed.
fn no_file(_: &str, _: &usvg::Options) -> Option<usvg::ImageKind> {
    None
}

/// Whether usvg's root element declares the xlink namespace, and what it holds.
fn root_content(written: &str) -> Option<(bool, &str)> {
    let start = written.find("<svg")?;
    let rest = written.get(start..)?;
    let open_end = rest.find('>')?;
    let head = rest.get(..open_end)?;
    let xlink = head.contains("xmlns:xlink");
    if head.ends_with('/') {
        return Some((xlink, ""));
    }
    let content = rest.get(open_end + 1..)?.trim_end().strip_suffix("</svg>")?;
    Some((xlink, content))
}

/// Refuses text the XML parser would run out of stack or memory on: elements nested deeper than
/// [`MAX_SVG_DEPTH`], entity declarations that hold markup, and entities that expand to more than
/// [`MAX_SVG_EXPANDED_BYTES`]. Every reader that parses SVG text from a file calls it first.
pub fn check_text(text: &str) -> Result<(), ColorError> {
    check_text_depth(text)?;
    crate::svg_entities::check(text)
}

/// Refuses text whose elements nest deeper than [`MAX_SVG_DEPTH`], and entity declarations that
/// hold markup, before the XML parser sees it: the parser recurses on nesting and would run out
/// of stack on a deep file before [`check_depth`] could refuse it. The scan counts start and end
/// tags without recursion, skipping comments, CDATA, processing instructions and quoted
/// attribute values.
fn check_text_depth(text: &str) -> Result<(), ColorError> {
    let bytes = text.as_bytes();
    // The index just past the first `end` at or after `from`, or the end of the text.
    let past = |from: usize, end: &[u8]| -> usize {
        bytes.get(from..).and_then(|rest| rest.windows(end.len()).position(|w| w == end)).map_or(bytes.len(), |at| from + at + end.len())
    };
    // The index just past the `>` that closes a declaration or tag opened before `from`, with
    // quoted text skipped, and whether the quoted text held a `<`.
    let close = |from: usize, stop_at_bracket: bool| -> (usize, bool) {
        let mut quote = None;
        let mut markup = false;
        for (i, &b) in bytes.iter().enumerate().skip(from) {
            match (quote, b) {
                (Some(q), _) if b == q => quote = None,
                (Some(_), b'<') => markup = true,
                (Some(_), _) => {}
                (None, b'"' | b'\'') => quote = Some(b),
                (None, b'>') => return (i + 1, markup),
                (None, b'[') if stop_at_bracket => return (i + 1, markup),
                (None, _) => {}
            }
        }
        (bytes.len(), markup)
    };
    let mut depth = 0usize;
    let mut i = 0;
    while let Some(at) = bytes.get(i..).and_then(|rest| rest.iter().position(|&b| b == b'<')) {
        let start = i + at;
        let rest = bytes.get(start..).unwrap_or_default();
        i = if rest.starts_with(b"<!--") {
            past(start + 4, b"-->")
        } else if rest.starts_with(b"<![CDATA[") {
            past(start + 9, b"]]>")
        } else if rest.starts_with(b"<?") {
            past(start + 2, b"?>")
        } else if rest.starts_with(b"<!DOCTYPE") {
            close(start + 9, true).0
        } else if rest.starts_with(b"<!") {
            let (end, markup) = close(start + 2, false);
            if markup && rest.starts_with(b"<!ENTITY") {
                return Err(ColorError::BadSvg("it declares an entity that holds markup".to_string()));
            }
            end
        } else if rest.starts_with(b"</") {
            depth = depth.saturating_sub(1);
            close(start + 2, false).0
        } else {
            let (end, _) = close(start + 1, false);
            if end < 2 || bytes.get(end - 2) != Some(&b'/') {
                depth += 1;
                if depth > MAX_SVG_DEPTH {
                    return Err(ColorError::BadSvg(format!("its elements are nested more than {MAX_SVG_DEPTH} deep")));
                }
            }
            end
        };
    }
    Ok(())
}

/// Refuses elements nested deeper than [`MAX_SVG_DEPTH`]. Nodes come in document order, so a
/// node's parent always has its depth already.
fn check_depth(xml: &roxmltree::Document) -> Result<(), ColorError> {
    let mut depths: Vec<u16> = vec![0; xml.descendants().count()];
    for node in xml.descendants() {
        let Some(parent) = node.parent() else { continue };
        let depth = depths.get(parent.id().get_usize()).copied().unwrap_or(0).saturating_add(1);
        if usize::from(depth) > MAX_SVG_DEPTH {
            return Err(ColorError::BadSvg(format!("its elements are nested more than {MAX_SVG_DEPTH} deep")));
        }
        if let Some(slot) = depths.get_mut(node.id().get_usize()) {
            *slot = depth;
        }
    }
    Ok(())
}

/// Refuses links to anything outside the file: `href` values other than `#id` and `data:`
/// URLs, `url(…)` values other than `url(#id)`, style sheet imports and linked style sheets.
fn check_references(xml: &roxmltree::Document) -> Result<(), ColorError> {
    let external = |what: &str| {
        let shown: String = what.chars().take(80).collect();
        Err(ColorError::BadSvg(format!("it refers to `{shown}` outside the file; only references within the file and embedded data are read")))
    };
    for node in xml.descendants() {
        if let Some(pi) = node.pi()
            && pi.target == "xml-stylesheet"
        {
            return external(pi.value.unwrap_or("a style sheet"));
        }
        if node.is_text() && node.parent().is_some_and(|p| p.tag_name().name() == "style") {
            let css = node.text().unwrap_or("");
            if css.contains("@import") {
                return external("@import");
            }
            if let Some(url) = external_url(css) {
                return external(url);
            }
        }
        for attr in node.attributes() {
            let value = attr.value();
            if attr.name() == "href" {
                let v = value.trim();
                let local = v.starts_with('#') || v.get(..5).is_some_and(|scheme| scheme.eq_ignore_ascii_case("data:"));
                if !local {
                    return external(v);
                }
            }
            if let Some(url) = external_url(value) {
                return external(url);
            }
        }
    }
    Ok(())
}

/// The first `url(…)` in `text` that does not point to an element of the file.
fn external_url(text: &str) -> Option<&str> {
    let mut rest = text;
    while let Some(at) = rest.find("url(") {
        let after = rest.get(at + 4..)?;
        let target = after.trim_start().trim_start_matches(['"', '\'']);
        if !target.starts_with('#') {
            let end = target.find(')').unwrap_or(target.len());
            return target.get(..end);
        }
        rest = after;
    }
    None
}

#[cfg(test)]
mod tests {
    use glyphcraft_geom::Affine;

    use super::import;
    use crate::strike::pick_size;
    use crate::{ColorError, MAX_SVG_FILE_BYTES};

    const SQUARE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="50" viewBox="0 0 100 50"><rect id="glyph1" x="10" y="10" width="20" height="20" fill="#ff0000"/></svg>"##;

    fn bad(svg: &[u8]) -> bool {
        matches!(import(svg, Affine::IDENTITY, 1), Err(ColorError::BadSvg(_)) | Err(ColorError::LimitExceeded { .. }))
    }

    #[test]
    fn svg_layer_moved_and_scaled_is_written_with_its_placement() {
        // Moved by (200, -100) and scaled by 2: the file's bottom left (0, 50) lands on (200, -100).
        let placement = Affine::translate((200.0, -100.0)) * Affine::scale(2.0);
        let doc = import(SQUARE.as_bytes(), placement, 5).unwrap().text;
        assert!(doc.starts_with(r#"<svg xmlns="http://www.w3.org/2000/svg""#), "{doc}");
        assert!(doc.contains(r#"<g id="glyph5" transform="matrix(1 0 0 -1 0 0)"><g transform="matrix(2 0 0 -2 200 0)">"#), "{doc}");
        // The file's own id is prefixed, so the document has one element with the glyph's id.
        assert!(doc.contains(r#"id="svg-glyph1""#) && doc.matches("id=\"glyph").count() == 1, "{doc}");
        assert!(doc.ends_with("</g></g></svg>"), "{doc}");
        let tree = usvg::Tree::from_str(&doc, &usvg::Options::default()).unwrap();
        // The square spans x 10 to 30 and y 10 to 30 in the file; placed, it is x 220 to 260 and
        // y (font units, up) -100 + 2 × (50 − 30) = -60 to -20, so SVG y 20 to 60.
        let b = tree.root().abs_bounding_box();
        let near = |a: f32, b: f32| (a - b).abs() < 0.01;
        assert!(near(b.left(), 220.0) && near(b.right(), 260.0) && near(b.top(), 20.0) && near(b.bottom(), 60.0), "{b:?}");
    }

    #[test]
    fn svg_with_an_embedded_bitmap_keeps_it() {
        let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8DwHwAFBQIAX8jx0gAAAABJRU5ErkJggg==";
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="10" height="10"><image width="10" height="10" xlink:href="data:image/png;base64,{png}"/></svg>"#
        );
        let doc = import(svg.as_bytes(), Affine::IDENTITY, 2).unwrap().text;
        assert!(doc.contains("<image") && doc.contains("data:image/png;base64,"), "{doc}");
        assert!(usvg::Tree::from_str(&doc, &usvg::Options::default()).is_ok(), "{doc}");
    }

    /// A grey baseline JPEG stored as 16 × 8 pixels, its left half 128 and its right half 228,
    /// whose Exif data states `orientation`.
    fn photo(orientation: u8) -> Vec<u8> {
        let mut b = vec![0xFF, 0xD8, 0xFF, 0xE1, 0, 34];
        b.extend(b"Exif\0\0MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01");
        b.extend([0, orientation, 0, 0, 0, 0, 0, 0]);
        b.extend([0xFF, 0xDB, 0, 0x43, 0]);
        b.extend([1; 64]);
        b.extend([0xFF, 0xC0, 0, 11, 8, 0, 8, 0, 16, 1, 1, 0x11, 0]);
        // DC differences of 0 and 10 bits, and end of block as the one AC code.
        b.extend([0xFF, 0xC4, 0, 21, 0x00, 1, 1]);
        b.extend([0; 14]);
        b.extend([0, 10]);
        b.extend([0xFF, 0xC4, 0, 20, 0x10, 1]);
        b.extend([0; 15]);
        b.push(0);
        b.extend([0xFF, 0xDA, 0, 8, 1, 1, 0, 0, 63, 0]);
        // The first block's difference is 0, the second's 800: 100 above the first.
        b.extend([0x2C, 0x81, 0xFF, 0xD9]);
        b
    }

    #[test]
    fn an_embedded_jpeg_its_orientation_turns_goes_in_upright() {
        // In a square, an image keeps its proportions: 16 × 8 pixels fill the width, 8 × 16 the height.
        let svg = |jpeg: &[u8]| {
            let escaped: String = jpeg.iter().map(|b| format!("%{b:02X}")).collect();
            format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><image width="16" height="16" href="data:image/jpeg,{escaped}"/></svg>"#
            )
        };
        for (orientation, media, width, height) in [(1, "image/jpeg", 16.0, 8.0), (3, "image/png", 16.0, 8.0), (6, "image/png", 8.0, 16.0)] {
            let doc = import(svg(&photo(orientation)).as_bytes(), Affine::IDENTITY, 2).unwrap();
            assert_eq!(doc.notes, Vec::<String>::new());
            assert!(doc.text.contains(&format!("data:{media};base64,")), "{orientation}: {}", doc.text);
            let tree = usvg::Tree::from_str(&doc.text, &usvg::Options::default()).unwrap();
            let b = tree.root().abs_bounding_box();
            assert!((b.width() - width).abs() < 0.01 && (b.height() - height).abs() < 0.01, "{orientation}: {b:?}");
        }
        // One that states a turn but cannot be decoded is left out, with a note.
        let cut: Vec<u8> = photo(6).into_iter().take(60).collect();
        let lost = import(svg(&cut).as_bytes(), Affine::IDENTITY, 2).unwrap().notes;
        assert!(matches!(lost.as_slice(), [n] if n.contains("embedded image")), "{lost:?}");
    }

    #[test]
    fn hostile_svg_files_are_refused() {
        // Nested 10,000 deep.
        let deep = format!(r#"<svg xmlns="http://www.w3.org/2000/svg">{}{}</svg>"#, "<g>".repeat(10_000), "</g>".repeat(10_000));
        assert!(bad(deep.as_bytes()));
        // Nesting built from entities is refused before it is expanded.
        let entities = r#"<!DOCTYPE svg [<!ENTITY a "<g><g></g></g>">]><svg xmlns="http://www.w3.org/2000/svg">&a;</svg>"#;
        assert!(bad(entities.as_bytes()));
        // Comments, CDATA and quoted `>` do not count as tags.
        let quoted =
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><!-- <g> --><g id="a>b"><rect width="5" height="5"/></g></svg>"#;
        assert!(import(quoted.as_bytes(), Affine::IDENTITY, 1).is_ok());
        // A file over the limit is refused before it is parsed.
        let mut big = SQUARE.as_bytes().to_vec();
        big.resize(MAX_SVG_FILE_BYTES + 1, b' ');
        assert!(bad(&big));
        // External references: an image file, a use of another file, a paint from another file,
        // a style sheet import, a linked style sheet.
        let wrap = |body: &str| {
            format!(r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="10" height="10">{body}</svg>"#)
        };
        assert!(bad(wrap(r#"<image width="10" height="10" xlink:href="/etc/passwd.png"/>"#).as_bytes()));
        assert!(bad(wrap(r#"<image width="10" height="10" href="https://example.com/a.png"/>"#).as_bytes()));
        assert!(bad(wrap(r#"<use href="other.svg#a"/>"#).as_bytes()));
        assert!(bad(wrap(r#"<rect width="5" height="5" fill="url(other.svg#g)"/>"#).as_bytes()));
        assert!(bad(wrap(r#"<style>@import "a.css";</style>"#).as_bytes()));
        let linked = format!(r#"<?xml-stylesheet href="a.css"?>{}"#, wrap(""));
        assert!(bad(linked.as_bytes()));
        // Local references are fine.
        let local = wrap(
            r##"<defs><linearGradient id="g"><stop offset="0"/></linearGradient></defs><rect id="r" width="5" height="5" fill="url('#g')"/><use href="#r"/>"##,
        );
        assert!(import(local.as_bytes(), Affine::IDENTITY, 1).is_ok());
        // Compressed, not UTF-8, not XML.
        assert!(bad(&[0x1f, 0x8b, 8, 0]));
        assert!(bad(&[0xff, 0xfe, 0xfd]));
        assert!(bad(b"<svg"));
        // A placement that is not a number.
        assert!(bad_placement());
    }

    #[test]
    fn what_a_file_loses_is_noted() {
        let wrap = |body: &str| format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><rect width="5" height="5"/>{body}</svg>"#);
        let notes = |body: &str| import(wrap(body).as_bytes(), Affine::IDENTITY, 1).unwrap().notes;
        assert_eq!(notes(""), Vec::<String>::new());
        assert_eq!(notes("<title>A</title><text>  </text>"), Vec::<String>::new(), "nothing drawn is lost");
        let text = notes("<text x=\"1\"><tspan>Hi</tspan></text>");
        assert!(matches!(text.as_slice(), [n] if n.contains("text")), "{text:?}");

        // An embedded SVG image is read as the file is: one past the limits is left out.
        let image = |svg: &str| {
            let escaped: String = svg.bytes().map(|b| format!("%{b:02X}")).collect();
            format!(r#"<image width="5" height="5" href="data:image/svg+xml,{escaped}"/>"#)
        };
        assert_eq!(notes(&image(SQUARE)), Vec::<String>::new());
        let order = r#"<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9"><filter id="f"><feConvolveMatrix order="65536" kernelMatrix=""/></filter><rect width="9" height="9" filter="url(#f)"/></svg>"#;
        let mut copies =
            format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9"><defs><path id="g0" d="M0 0{}"/>"#, "L1 100".repeat(1_000));
        for i in 1..=6 {
            copies.push_str(&format!(r##"<g id="g{i}">{}</g>"##, format!(r##"<use href="#g{}"/>"##, i - 1).repeat(10)));
        }
        copies.push_str(r##"</defs><use href="#g6"/></svg>"##);
        for hostile in [order, copies.as_str()] {
            let lost = notes(&image(hostile));
            assert!(matches!(lost.as_slice(), [n] if n.contains("embedded image")), "{lost:?}");
        }
        // The same copies in the file itself refuse it.
        assert!(bad(copies.as_bytes()));
    }

    #[test]
    fn sbix_to_svg_takes_the_exact_then_the_next_larger_then_the_largest_smaller_size() {
        let sizes = [32, 160, 64, 512];
        assert_eq!(pick_size(&sizes, 64), Some(64));
        assert_eq!(pick_size(&sizes, 128), Some(160));
        assert_eq!(pick_size(&sizes, 600), Some(512));
        assert_eq!(pick_size(&sizes, 1), Some(32));
        assert_eq!(pick_size(&[], 128), None);
    }

    fn bad_placement() -> bool {
        matches!(import(SQUARE.as_bytes(), Affine::scale(f64::NAN), 1), Err(ColorError::BadSvg(_)))
    }
}
