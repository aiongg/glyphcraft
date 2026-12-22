//! How large an SVG file becomes once usvg follows its references, counted before usvg reads it.
//!
//! usvg copies what a `use` names into its place, a marker's content to each vertex of a marked
//! path, and a clip path, mask, filter, pattern or gradient in bounding-box units to each
//! element that uses it. A small file can double itself that way until memory runs out, which no
//! panic guard catches, so a file whose copies hold more than [`MAX_SVG_EXPANDED_BYTES`] is
//! refused.
//!
//! The count errs high: every number of a path is taken as a vertex, every copy as a full one,
//! and a style sheet rule applies to every element its last simple selector could match. What
//! usvg shares between its users (clip paths, masks, filters, patterns and gradients in user
//! space) counts once. A reference back to an element being counted counts as nothing, as usvg
//! drops it.

use std::collections::{HashMap, HashSet};

use usvg::roxmltree::{Document, Node, NodeId};

use crate::{ColorError, MAX_SVG_FILE_BYTES};

/// Most bytes of attributes and elements an SVG file may hold with its references followed. A
/// file that draws more would also give a document past [`crate::MAX_SVG_DOCUMENT_BYTES`].
pub const MAX_SVG_EXPANDED_BYTES: usize = 4 * MAX_SVG_FILE_BYTES;
/// Most tests of a style sheet rule against an element, every rule tried on every element.
const MAX_SVG_RULE_TESTS: usize = 500_000_000;
/// Deepest nesting of elements with their references followed.
const MAX_SVG_REFERENCE_DEPTH: usize = 512;
/// Most elements visited while counting; only a file that refers back to itself visits one twice.
const MAX_SVG_COUNT_VISITS: usize = 4_000_000;
/// What one element costs besides its attributes.
const ELEMENT_BYTES: usize = 64;

/// Elements whose content is drawn only where something refers to them.
const DRAWN_BY_REFERENCE: &[&str] = &["defs", "symbol", "clipPath", "mask", "pattern", "marker", "filter", "linearGradient", "radialGradient"];

/// Refuses a file whose references expand past the limits; gives the bytes it expands to.
pub(crate) fn check(xml: &Document) -> Result<usize, ColorError> {
    let mut css = String::new();
    let mut ids: HashMap<&str, Vec<Node>> = HashMap::new();
    for node in xml.descendants().filter(Node::is_element) {
        if let Some(id) = node.attribute("id") {
            ids.entry(id).or_default().push(node);
        }
        if node.tag_name().name() == "style" {
            css.push_str(node.text().unwrap_or(""));
            css.push('\n');
        }
    }
    let rules = Rules::read(&css);
    let mut count = Count { ids: &ids, rules: &rules, memo: HashMap::new(), open: HashMap::new(), shared: HashSet::new(), once: 0, visits: 0 };
    let (weight, _) = count.weight(xml.root_element(), 0)?;
    let bytes = weight.bytes.saturating_add(count.once);
    if bytes > MAX_SVG_EXPANDED_BYTES {
        return Err(ColorError::LimitExceeded { what: "bytes in an SVG file with its references followed", limit: MAX_SVG_EXPANDED_BYTES });
    }
    if rules.total.saturating_mul(weight.elements) > MAX_SVG_RULE_TESTS {
        return Err(ColorError::LimitExceeded { what: "tests of an SVG file's style rules against its elements", limit: MAX_SVG_RULE_TESTS });
    }
    Ok(bytes)
}

/// What one element amounts to with its references followed.
#[derive(Clone, Copy, Debug, Default)]
struct Weight {
    bytes: usize,
    elements: usize,
    /// Shapes it draws: a fill or stroke set on it reaches each.
    shapes: usize,
    /// Vertices of those shapes: a marker set on it is drawn at each.
    vertices: usize,
}

impl Weight {
    fn add(&mut self, other: Weight) {
        self.bytes = self.bytes.saturating_add(other.bytes);
        self.elements = self.elements.saturating_add(other.elements);
        self.shapes = self.shapes.saturating_add(other.shapes);
        self.vertices = self.vertices.saturating_add(other.vertices);
    }

    fn larger(self, other: Weight) -> Weight {
        Weight {
            bytes: self.bytes.max(other.bytes),
            elements: self.elements.max(other.elements),
            shapes: self.shapes.max(other.shapes),
            vertices: self.vertices.max(other.vertices),
        }
    }
}

/// How often what a property names is copied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Copies {
    Once,
    PerShape,
    PerVertex,
}

fn copies(property: &str) -> Copies {
    match property.trim() {
        "fill" | "stroke" => Copies::PerShape,
        p if p.starts_with("marker") => Copies::PerVertex,
        _ => Copies::Once,
    }
}

struct Count<'s, 'a, 'input> {
    /// Every element of an id: a file may repeat one, and the heaviest counts.
    ids: &'s HashMap<&'a str, Vec<Node<'a, 'input>>>,
    rules: &'s Rules,
    memo: HashMap<NodeId, Weight>,
    /// The elements being counted, with their depth.
    open: HashMap<NodeId, usize>,
    /// Elements usvg shares, counted in `once`.
    shared: HashSet<NodeId>,
    once: usize,
    visits: usize,
}

impl<'a, 'input> Count<'_, 'a, 'input> {
    /// The weight of `node`, and the least depth of an open element it refers back to. A weight
    /// that left such a reference out holds only below that element, so it is not remembered.
    fn weight(&mut self, node: Node<'a, 'input>, depth: usize) -> Result<(Weight, usize), ColorError> {
        if let Some(known) = self.memo.get(&node.id()) {
            return Ok((*known, usize::MAX));
        }
        if let Some(&at) = self.open.get(&node.id()) {
            return Ok((Weight::default(), at));
        }
        if depth > MAX_SVG_REFERENCE_DEPTH {
            return Err(ColorError::LimitExceeded { what: "levels of nested SVG elements and references", limit: MAX_SVG_REFERENCE_DEPTH });
        }
        self.visits += 1;
        if self.visits > MAX_SVG_COUNT_VISITS {
            return Err(ColorError::LimitExceeded { what: "SVG elements that refer back to themselves", limit: MAX_SVG_COUNT_VISITS });
        }
        self.open.insert(node.id(), depth);
        let mut back = usize::MAX;
        let name = node.tag_name().name();
        let attributes: usize = node.attributes().map(|a| a.value().len()).sum();
        let mut w = Weight { bytes: ELEMENT_BYTES.saturating_add(attributes), elements: 1, shapes: 0, vertices: 0 };
        if let Some(vertices) = shape_vertices(node) {
            w.shapes = 1;
            w.vertices = vertices;
        }
        for child in node.children().filter(|c| c.is_element() && !DRAWN_BY_REFERENCE.contains(&c.tag_name().name())) {
            let (below, b) = self.weight(child, depth + 1)?;
            w.add(below);
            back = back.min(b);
        }
        // `use` draws its target as its own content, so a paint set on the `use` reaches it.
        let link = node.attributes().find(|a| a.name() == "href").and_then(|a| a.value().trim().strip_prefix('#'));
        if let Some(id) = link.filter(|_| name != "a") {
            let (target, b) = self.target(id, depth)?;
            back = back.min(b);
            if name == "use" {
                w.add(target);
            } else {
                w.bytes = w.bytes.saturating_add(target.bytes);
            }
        }
        for (copies, id) in self.references(node) {
            let (target, b) = self.target(&id, depth)?;
            back = back.min(b);
            let times = match copies {
                Copies::Once => 1,
                Copies::PerShape => w.shapes,
                Copies::PerVertex => w.vertices,
            };
            w.bytes = w.bytes.saturating_add(target.bytes.saturating_mul(times));
        }
        self.open.remove(&node.id());
        if back >= depth {
            self.memo.insert(node.id(), w);
            back = usize::MAX;
        }
        Ok((w, back))
    }

    /// The weight of the element `id`; nothing for one usvg shares, which is counted once.
    fn target(&mut self, id: &str, depth: usize) -> Result<(Weight, usize), ColorError> {
        let nodes = self.ids.get(id).cloned().unwrap_or_default();
        let (mut out, mut back) = (Weight::default(), usize::MAX);
        for node in nodes {
            let (w, b) = self.weight(node, depth + 1)?;
            back = back.min(b);
            if !is_shared(node) {
                out = out.larger(w);
            } else if self.shared.insert(node.id()) {
                self.once = self.once.saturating_add(w.bytes);
            }
        }
        Ok((out, back))
    }

    /// What `node`'s attributes, its `style` and the style sheet's rules refer to with `url(#…)`.
    fn references(&self, node: Node<'a, 'input>) -> Vec<(Copies, String)> {
        let mut out = Vec::new();
        for a in node.attributes() {
            if a.name() == "style" {
                declarations(a.value(), &mut out);
            } else if let Some(id) = local_url(a.value()) {
                out.push((copies(a.name()), id.to_string()));
            }
        }
        self.rules.matching(node, &mut out);
        out
    }
}

/// Whether usvg converts `node` once however many elements refer to it: a clip path, mask,
/// filter, pattern or gradient whose units are all user space.
fn is_shared(node: Node) -> bool {
    let user = |name: &str, default: bool| node.attribute(name).map_or(default, |v| v == "userSpaceOnUse");
    match node.tag_name().name() {
        "clipPath" => user("clipPathUnits", true),
        "mask" => user("maskUnits", false) && user("maskContentUnits", true),
        "filter" => user("filterUnits", false) && user("primitiveUnits", true),
        "pattern" => user("patternUnits", false) && user("patternContentUnits", true),
        "linearGradient" | "radialGradient" => user("gradientUnits", false),
        _ => false,
    }
}

/// At most how many vertices a basic shape or path has; `None` for any other element.
fn shape_vertices(node: Node) -> Option<usize> {
    let data = match node.tag_name().name() {
        "path" => node.attribute("d"),
        "polyline" | "polygon" => node.attribute("points"),
        "rect" | "circle" | "ellipse" | "line" => None,
        _ => return None,
    };
    let bytes = data.unwrap_or("").as_bytes();
    let numbers = bytes.iter().zip(std::iter::once(&b' ').chain(bytes)).filter(|(c, before)| c.is_ascii_digit() && !before.is_ascii_digit()).count();
    Some(numbers.saturating_add(8))
}

/// The id in the first `url(#id)` of `text`.
fn local_url(text: &str) -> Option<&str> {
    let (_, after) = text.split_once("url(")?;
    let id = after.trim_start().trim_start_matches(['"', '\'']).trim_start().strip_prefix('#')?;
    let end = id.find(['"', '\'', ')']).unwrap_or(id.len());
    id.get(..end).map(str::trim)
}

/// The references of the declarations `property: value; …`.
fn declarations(text: &str, out: &mut Vec<(Copies, String)>) {
    for (property, value) in text.split(';').filter_map(|d| d.split_once(':')) {
        if let Some(id) = local_url(value) {
            out.push((copies(property), id.to_string()));
        }
    }
}

/// The rules of a file's style sheets that refer to an element, by the class, id or element name
/// their last simple selector asks for.
#[derive(Default)]
struct Rules {
    /// Every rule, those without a reference included.
    total: usize,
    references: Vec<Vec<(Copies, String)>>,
    classes: HashMap<String, Vec<usize>>,
    ids: HashMap<String, Vec<usize>>,
    names: HashMap<String, Vec<usize>>,
    any: Vec<usize>,
}

impl Rules {
    fn read(css: &str) -> Rules {
        let mut plain = String::with_capacity(css.len());
        let mut rest = css;
        while let Some((before, comment)) = rest.split_once("/*") {
            plain.push_str(before);
            rest = comment.split_once("*/").map_or("", |(_, after)| after);
        }
        plain.push_str(rest);
        let mut out = Rules::default();
        for (selectors, body) in plain.split('}').filter_map(|rule| rule.split_once('{')) {
            let selectors = selectors.split(',');
            let mut references = Vec::new();
            declarations(body, &mut references);
            let index = out.references.len();
            let has_references = !references.is_empty();
            if has_references {
                out.references.push(references);
            }
            for selector in selectors {
                out.total = out.total.saturating_add(1);
                if has_references {
                    out.file(selector, index);
                }
            }
        }
        out
    }

    /// Files rule `index` under what the last part of `selector` asks of an element.
    fn file(&mut self, selector: &str, index: usize) {
        let last = selector.trim().rsplit([' ', '\t', '\n', '\r', '>', '+', '~']).next().unwrap_or("");
        let word = |s: &str| s.split(['.', '#', '[', ':']).next().unwrap_or("").to_string();
        if last.contains('[') || last.contains(']') {
            self.any.push(index);
        } else if let Some((_, class)) = last.split_once('.') {
            self.classes.entry(word(class)).or_default().push(index);
        } else if let Some((_, id)) = last.split_once('#') {
            self.ids.entry(word(id)).or_default().push(index);
        } else {
            match word(last) {
                name if name.is_empty() || name == "*" => self.any.push(index),
                name => self.names.entry(name).or_default().push(index),
            }
        }
    }

    fn matching(&self, node: Node, out: &mut Vec<(Copies, String)>) {
        if self.references.is_empty() {
            return;
        }
        let classes = node.attribute("class").unwrap_or("").split_ascii_whitespace().filter_map(|c| self.classes.get(c));
        let id = node.attribute("id").and_then(|i| self.ids.get(i));
        let name = self.names.get(node.tag_name().name());
        for &index in classes.chain(id).chain(name).flatten().chain(&self.any) {
            out.extend(self.references.get(index).into_iter().flatten().cloned());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn size(body: &str) -> Result<usize, ColorError> {
        let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink">{body}</svg>"#);
        check(&Document::parse(&svg).unwrap())
    }

    /// A path of `n` line segments, about `6 n` bytes.
    fn path(n: usize, attributes: &str) -> String {
        format!(r#"<path {attributes} d="M0 0{}"/>"#, "L1 100".repeat(n))
    }

    #[test]
    fn references_that_multiply_a_file_are_refused_however_they_are_written() {
        // Ten copies of ten copies of … of a 6 KB path: 6 GB.
        let mut doubling = format!("<defs>{}", path(1_000, r#"id="g0""#));
        for i in 1..=6 {
            doubling.push_str(&format!(r##"<g id="g{i}">{}</g>"##, format!(r##"<use xlink:href="#g{}"/>"##, i - 1).repeat(10)));
        }
        doubling.push_str(r##"</defs><use href="#g6"/>"##);
        let content = path(10_000, "");
        let shapes = |attributes: &str| format!("<rect width=\"9\" height=\"9\" {attributes}/>").repeat(2_000);
        let files = [
            ("use", doubling),
            ("marker", format!(r#"<marker id="m">{content}</marker>{}"#, path(10_000, r#"marker-mid="url(#m)""#))),
            ("inherited marker", format!(r#"<marker id="m">{content}</marker><g style="marker: url('#m')">{}</g>"#, path(10_000, ""))),
            (
                "marker by class",
                format!(r#"<style>g > .k {{ marker-end: url(#m) }}</style><marker id="m">{content}</marker>{}"#, path(10_000, r#"class="a k""#)),
            ),
            (
                "clip in box units",
                format!(r#"<clipPath id="c" clipPathUnits="objectBoundingBox">{content}</clipPath>{}"#, shapes(r#"clip-path="url(#c)""#)),
            ),
            ("mask", format!(r#"<mask id="c">{content}</mask>{}"#, shapes(r#"mask="url(#c)""#))),
            ("inherited pattern", format!(r#"<pattern id="p" width="1" height="1">{content}</pattern><g fill="url(#p)">{}</g>"#, shapes(""))),
        ];
        for (what, body) in &files {
            assert!(matches!(size(body), Err(ColorError::LimitExceeded { .. })), "{what}: {:?}", size(body));
        }
    }

    #[test]
    fn ordinary_references_and_cycles_are_accepted() {
        let content = path(10_000, "");
        let shapes = |attributes: &str| format!("<rect width=\"9\" height=\"9\" {attributes}/>").repeat(2_000);
        // A clip path in user space is shared, so 2,000 elements may use a large one.
        let clipped = size(&format!(r#"<clipPath id="c">{content}</clipPath>{}"#, shapes(r#"clip-path="url(#c)""#))).unwrap();
        assert!(clipped < 1_000_000, "{clipped}");
        // Arrow heads, styled by a rule that matches the marker's own path too.
        let arrows = format!(
            r#"<style>path {{ marker-end: url(#a) }}</style><defs><marker id="a"><path d="M0 0L9 3L0 6z"/></marker></defs>{}"#,
            path(1_000, "")
        );
        assert!(size(&arrows).is_ok(), "{:?}", size(&arrows));
        // References back to an element being drawn, which usvg skips.
        assert!(size(r##"<g id="a"><use href="#b"/></g><g id="b"><use href="#a"/></g>"##).is_ok());
        // What nothing draws costs nothing.
        assert!(size(&format!("<defs>{content}</defs>")).unwrap() < 1_000);
    }
}
