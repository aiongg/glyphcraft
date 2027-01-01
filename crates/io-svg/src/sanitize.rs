//! The first pass over an SVG document: checks it against the limits and writes the subset that
//! carries geometry, and with [`Keep::Paint`] what is filled and stroked, as a new document for usvg.
//! Everything else is left out and counted in [`Dropped`].
//!
//! The rewrite is what keeps usvg's work bounded and side-effect free: without `image`, `style`,
//! `filter`, `pattern`, `marker` or `clipPath` elements, and without a paint that refers to one, usvg
//! has nothing to load, decode or multiply except the shapes we counted.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use glyphcraft_geom::svg_path::most_elements;
use usvg::roxmltree::{self, Document, Node, NodeId, ParsingOptions};

use crate::{Dropped, MAX_SVG_DEPTH, MAX_SVG_ELEMENTS, MAX_SVG_EXPANDED_ELEMENTS, MAX_SVG_NUMBER, MAX_SVG_NUMBERS, SvgError};

const SVG_NS: &str = "http://www.w3.org/2000/svg";
const XLINK_NS: &str = "http://www.w3.org/1999/xlink";
/// XML nodes of every kind (elements, text, comments) the parser may build.
const MAX_XML_NODES: u32 = 400_000;

/// Elements that carry geometry or structure. Everything else is left out with its content.
const GEOMETRY_ELEMENTS: &[&str] =
    &["svg", "g", "defs", "symbol", "use", "a", "switch", "path", "rect", "circle", "ellipse", "line", "polyline", "polygon"];
/// Elements left out without being reported: they never draw anything.
const SILENT_ELEMENTS: &[&str] = &["title", "desc", "metadata"];
/// Attributes kept on the elements above: geometry, placement, references and the conditions
/// `switch` reads.
const GEOMETRY_ATTRIBUTES: &[&str] = &[
    "id",
    "transform",
    "x",
    "y",
    "width",
    "height",
    "viewBox",
    "preserveAspectRatio",
    "rx",
    "ry",
    "cx",
    "cy",
    "r",
    "x1",
    "y1",
    "x2",
    "y2",
    "points",
    "d",
    "href",
    "systemLanguage",
    "requiredFeatures",
    "requiredExtensions",
];
/// Properties kept, from the `style` attribute or else the attribute of their own, so that hidden
/// parts stay hidden: drawing applications hide a layer with `style="display:none"`.
const HIDING_PROPERTIES: &[&str] = &["display", "visibility"];
/// Properties kept beside the geometry of a drawing that is read as it looks. They come from `style`, a class or an attribute
/// of their own.
const PAINT_PROPERTIES: &[&str] =
    &["display", "visibility", "fill", "fill-opacity", "fill-rule", "stroke", "stroke-opacity", "stroke-width", "stroke-linecap", "stroke-linejoin"];
/// Attributes that are read through those, or that change next to nothing.
const PAINT_ATTRIBUTES: &[&str] = &["class", "color", "stroke-miterlimit"];
/// Properties in `style` that change the look of a drawing and are not read.
const LOST_PROPERTIES: &[&str] = &["opacity", "stroke-dasharray", "clip-path", "mask", "filter", "mix-blend-mode"];
/// Most values read from the style sheets of a document, and the longest one.
const MAX_CLASS_VALUES: usize = 20_000;
const MAX_VALUE: usize = 100;
/// Most classes of one element that count.
const MAX_CLASSES: usize = 16;
/// What a line or curve of a path counts for among the numbers.
const NUMBERS_OF_A_CURVE: usize = 6;
/// The kept attributes whose numbers are counted and range-checked.
const NUMERIC_ATTRIBUTES: &[&str] =
    &["transform", "x", "y", "width", "height", "viewBox", "rx", "ry", "cx", "cy", "r", "x1", "y1", "x2", "y2", "points", "d"];
/// Attributes left out without being reported: they describe the file, not the drawing.
const SILENT_ATTRIBUTES: &[&str] = &["version", "baseProfile"];

/// What of a drawing goes on to usvg.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Keep {
    /// Its geometry alone.
    Geometry,
    /// What it takes to tell how it looks in one colour: also what is filled, what is stroked and how.
    Paint,
}

impl Keep {
    fn properties(self) -> &'static [&'static str] {
        match self {
            Keep::Geometry => HIDING_PROPERTIES,
            Keep::Paint => PAINT_PROPERTIES,
        }
    }
}

pub(crate) struct Sanitized {
    /// The document with nothing but what is kept. Its root has no `viewBox`, so usvg's coordinates are the
    /// source's user units.
    pub text: String,
    /// The root element's `viewBox` as `[x, y, width, height]`, when it has a usable one.
    pub view_box: Option<[f64; 4]>,
    /// The root element says how large the drawing's box is: by a `viewBox`, or a width and a height that are lengths of
    /// their own.
    pub artboard: bool,
    pub dropped: Dropped,
}

pub(crate) fn sanitize(text: &str, keep: Keep) -> Result<Sanitized, SvgError> {
    // The XML parser recurses once per open element, so nesting is checked before it runs.
    let nesting = markup_nesting(text.as_bytes());
    if nesting.body > MAX_SVG_DEPTH || nesting.literals > MAX_SVG_DEPTH {
        return Err(SvgError::TooDeep);
    }
    let options = ParsingOptions { allow_dtd: true, nodes_limit: MAX_XML_NODES, ..ParsingOptions::default() };
    let doc = Document::parse_with_options(text, options).map_err(|e| match e {
        roxmltree::Error::NodesLimitReached => SvgError::TooManyElements,
        e => SvgError::Parse(e.to_string()),
    })?;
    let root = doc.root_element();
    if !(is_svg_element(root) && root.tag_name().name() == "svg") {
        return Err(SvgError::NoSvgRoot);
    }
    let mut survey = survey(&doc, keep)?;
    let mut ctx = Measure { kept: &survey.kept, ids: &survey.ids, memo: HashMap::new() };
    measure(root, 0, &mut ctx)?;

    let view_box = root.attribute("viewBox").and_then(parse_view_box);
    let length = |name: &str| root.attribute(name).is_some_and(|v| positive_length(v) && !v.trim_end().ends_with('%'));
    let artboard = view_box.is_some() || (length("width") && length("height"));
    let mut out = String::with_capacity(text.len().min(1 << 20));
    let classes = if keep == Keep::Paint { Classes::read(&doc) } else { Classes::default() };
    if keep == Keep::Paint && !classes.others {
        survey.dropped.elements.remove("style");
    }
    Writer { kept: &survey.kept, keep, classes }.root(root, view_box, &mut out);
    Ok(Sanitized { text: out, view_box, artboard, dropped: survey.dropped })
}

/// The deepest element nesting in the markup (`body`) and inside any quoted literal of the
/// document type declaration (`literals`), where entity values live. The parser expands an
/// entity by parsing its value as content, at most ten entities deep, so the two bounds together
/// bound its recursion.
#[derive(Debug, Default, PartialEq)]
struct Nesting {
    body: usize,
    literals: usize,
}

/// A linear scan that follows the XML markup closely enough to count open elements: comments,
/// CDATA sections, processing instructions and declarations are skipped, and quotes are honoured
/// inside tags. An attribute value cannot contain `<`, so every `<` outside those constructs is
/// a tag. Malformed markup may be miscounted; the parser rejects it at that point.
fn markup_nesting(b: &[u8]) -> Nesting {
    let mut out = Nesting::default();
    out.body = scan_nesting(b, &mut out.literals, false);
    out
}

fn scan_nesting(b: &[u8], literals: &mut usize, in_literal: bool) -> usize {
    let at = |i: usize, s: &[u8]| b.get(i..).is_some_and(|t| t.starts_with(s));
    let find = |from: usize, s: &[u8]| b.get(from..).and_then(|t| t.windows(s.len()).position(|w| w == s)).map_or(b.len(), |p| from + p + s.len());
    let (mut i, mut depth, mut max) = (0usize, 0usize, 0usize);
    while let Some(p) = b.get(i..).and_then(|t| t.iter().position(|&c| c == b'<')) {
        i += p;
        if at(i, b"<!--") {
            i = find(i + 4, b"-->");
        } else if at(i, b"<![CDATA[") {
            i = find(i + 9, b"]]>");
        } else if at(i, b"<?") {
            i = find(i + 2, b"?>");
        } else if at(i, b"<!") {
            // A declaration, with an internal subset in brackets. Its quoted literals are
            // scanned as markup, once: a literal's own literals are not entity values.
            i += 2;
            let mut brackets = 0usize;
            while let Some(&c) = b.get(i) {
                if at(i, b"<!--") {
                    i = find(i + 4, b"-->");
                    continue;
                }
                if at(i, b"<?") {
                    i = find(i + 2, b"?>");
                    continue;
                }
                i += 1;
                match c {
                    b'"' | b'\'' => {
                        let end = b.get(i..).and_then(|t| t.iter().position(|&q| q == c)).map_or(b.len(), |q| i + q);
                        if !in_literal {
                            let inner = scan_nesting(b.get(i..end).unwrap_or_default(), literals, true);
                            *literals = (*literals).max(inner);
                        }
                        i = end.saturating_add(1);
                    }
                    b'[' => brackets += 1,
                    b']' => brackets = brackets.saturating_sub(1),
                    b'>' if brackets == 0 => break,
                    _ => {}
                }
            }
        } else if at(i, b"</") {
            depth = depth.saturating_sub(1);
            i = find(i + 2, b">");
        } else {
            i += 1;
            let mut quote = None;
            let mut empty = false;
            while let Some(&c) = b.get(i) {
                i += 1;
                match (quote, c) {
                    (Some(q), c) if c == q => quote = None,
                    (Some(_), _) => {}
                    (None, b'"' | b'\'') => quote = Some(c),
                    (None, b'>') => break,
                    (None, b'/') if b.get(i) == Some(&b'>') => {
                        empty = true;
                        i += 1;
                        break;
                    }
                    (None, b'<') => {
                        i -= 1;
                        break;
                    }
                    _ => {}
                }
            }
            if !empty {
                depth += 1;
                max = max.max(depth);
            }
        }
    }
    max
}

fn is_svg_element(node: Node) -> bool {
    node.is_element() && matches!(node.tag_name().namespace(), None | Some(SVG_NS))
}

struct Survey<'a, 'input> {
    kept: HashSet<NodeId>,
    /// Kept elements by `id`; a list, because a file may repeat an id.
    ids: HashMap<&'a str, Vec<Node<'a, 'input>>>,
    dropped: Dropped,
}

/// One pass over every element, without recursion: counts and depth against the limits, which
/// elements are kept, their ids, and what is left out.
fn survey<'a, 'input>(doc: &'a Document<'input>, looks: Keep) -> Result<Survey<'a, 'input>, SvgError> {
    let mut s = Survey { kept: HashSet::new(), ids: HashMap::new(), dropped: Dropped::default() };
    let mut elements = 0usize;
    let mut stack: Vec<(Node<'a, 'input>, usize, bool)> = vec![(doc.root_element(), 1, true)];
    while let Some((node, depth, parent_kept)) = stack.pop() {
        elements += 1;
        if elements > MAX_SVG_ELEMENTS {
            return Err(SvgError::TooManyElements);
        }
        if depth > MAX_SVG_DEPTH {
            return Err(SvgError::TooDeep);
        }
        let name = node.tag_name().name();
        let keep = parent_kept && is_svg_element(node) && GEOMETRY_ELEMENTS.contains(&name);
        if keep {
            s.kept.insert(node.id());
            if let Some(id) = node.attribute("id") {
                s.ids.entry(id).or_default().push(node);
            }
            for a in node.attributes() {
                let n = a.name();
                if looks == Keep::Paint && n == "style" {
                    for lost in LOST_PROPERTIES.iter().filter(|name| declared(a.value(), name).is_some()) {
                        *s.dropped.attributes.entry((*lost).to_string()).or_insert(0) += 1;
                    }
                    continue;
                }
                let silent = a.namespace().is_some()
                    || SILENT_ATTRIBUTES.contains(&n)
                    || n.starts_with("data-")
                    || (looks == Keep::Paint && PAINT_ATTRIBUTES.contains(&n));
                if !(silent || GEOMETRY_ATTRIBUTES.contains(&n) || looks.properties().contains(&n)) {
                    *s.dropped.attributes.entry(n.to_string()).or_insert(0) += 1;
                }
            }
        } else if parent_kept && is_svg_element(node) && !SILENT_ELEMENTS.contains(&name) {
            // Reported once, at the top of the part that is left out.
            *s.dropped.elements.entry(name.to_string()).or_insert(0) += 1;
        }
        for child in node.children().filter(Node::is_element) {
            stack.push((child, depth + 1, keep));
        }
    }
    Ok(s)
}

/// What one element amounts to once its `use` references are expanded.
#[derive(Clone, Copy, Default)]
struct Weight {
    elements: usize,
    numbers: usize,
    height: usize,
}

impl Weight {
    fn absorb(&mut self, below: Weight) -> Result<(), SvgError> {
        self.elements = self.elements.saturating_add(below.elements);
        self.numbers = self.numbers.saturating_add(below.numbers);
        self.height = self.height.max(below.height);
        if self.elements > MAX_SVG_EXPANDED_ELEMENTS {
            return Err(SvgError::TooManyExpanded);
        }
        if self.numbers > MAX_SVG_NUMBERS {
            return Err(SvgError::TooMuchData);
        }
        Ok(())
    }

    fn larger(self, other: Weight) -> Weight {
        Weight { elements: self.elements.max(other.elements), numbers: self.numbers.max(other.numbers), height: self.height.max(other.height) }
    }
}

struct Measure<'s, 'a, 'input> {
    kept: &'s HashSet<NodeId>,
    ids: &'s HashMap<&'a str, Vec<Node<'a, 'input>>>,
    memo: HashMap<NodeId, Weight>,
}

/// The size of `node` with every `use` reference expanded, as usvg will expand it: elements,
/// numbers of geometry, and height. Each element is measured once (`memo`), so a document that
/// doubles itself through `use` costs linear work here. `level` bounds the recursion; a `use`
/// that refers to its own ancestor runs into it.
fn measure<'a, 'input>(node: Node<'a, 'input>, level: usize, ctx: &mut Measure<'_, 'a, 'input>) -> Result<Weight, SvgError> {
    if level > MAX_SVG_DEPTH {
        return Err(SvgError::TooDeep);
    }
    if let Some(w) = ctx.memo.get(&node.id()) {
        return Ok(*w);
    }
    let mut w = Weight { elements: 1, numbers: own_numbers(node)?, height: 0 };
    if node.tag_name().name() == "use" {
        let targets: Vec<Node<'a, 'input>> = href(node).and_then(|id| ctx.ids.get(id)).cloned().unwrap_or_default();
        let mut largest = Weight::default();
        for target in targets {
            largest = largest.larger(measure(target, level + 1, ctx)?);
        }
        w.absorb(largest)?;
    } else {
        for child in node.children() {
            if ctx.kept.contains(&child.id()) {
                let below = measure(child, level + 1, ctx)?;
                w.absorb(below)?;
            }
        }
    }
    w.height += 1;
    if w.height > MAX_SVG_DEPTH {
        return Err(SvgError::TooDeep);
    }
    ctx.memo.insert(node.id(), w);
    Ok(w)
}

/// The id a `use` element refers to (`#id` in `href` or `xlink:href`).
fn href<'a>(node: Node<'a, '_>) -> Option<&'a str> {
    node.attribute((XLINK_NS, "href")).or_else(|| node.attribute("href")).map(str::trim).and_then(|s| s.strip_prefix('#'))
}

/// How many numbers the element's geometry attributes hold; an error for one out of range.
fn own_numbers(node: Node) -> Result<usize, SvgError> {
    let mut count = 0usize;
    let mut bad = false;
    for a in node.attributes() {
        if a.namespace().is_some() || !NUMERIC_ATTRIBUTES.contains(&a.name()) {
            continue;
        }
        let before = count;
        for_each_number(a.value(), |v| {
            count += 1;
            bad = !(v.is_finite() && v.abs() <= MAX_SVG_NUMBER);
            !bad
        });
        if bad {
            return Err(SvgError::NumberOutOfRange);
        }
        if a.name() == "d" {
            // An arc is a few numbers, and can become very many curves.
            let curves = most_elements(a.value()).ok_or(SvgError::NumberOutOfRange)?;
            count = count.max(before.saturating_add(curves.saturating_mul(NUMBERS_OF_A_CURVE)));
        }
    }
    Ok(count)
}

/// Calls `f` on each number in `s` (SVG number syntax: sign, digits, point, exponent), in order,
/// until `f` returns false. A lone sign or point is skipped. Units and letters between numbers
/// are ignored, so this reads path data, point lists, transforms and lengths alike.
pub(crate) fn for_each_number(s: &str, mut f: impl FnMut(f64) -> bool) {
    let b = s.as_bytes();
    let digit = |i: usize| b.get(i).is_some_and(u8::is_ascii_digit);
    let mut i = 0usize;
    while let Some(&c) = b.get(i) {
        let starts = c.is_ascii_digit() || c == b'.' || ((c == b'-' || c == b'+') && (digit(i + 1) || b.get(i + 1) == Some(&b'.')));
        if !starts {
            i += 1;
            continue;
        }
        let start = i;
        if c == b'-' || c == b'+' {
            i += 1;
        }
        while digit(i) {
            i += 1;
        }
        if b.get(i) == Some(&b'.') {
            i += 1;
            while digit(i) {
                i += 1;
            }
        }
        if matches!(b.get(i), Some(b'e' | b'E')) {
            let mut j = i + 1;
            if matches!(b.get(j), Some(b'-' | b'+')) {
                j += 1;
            }
            if digit(j) {
                i = j;
                while digit(i) {
                    i += 1;
                }
            }
        }
        if i == start {
            i += 1;
            continue;
        }
        if let Some(Ok(v)) = s.get(start..i).map(str::parse::<f64>)
            && !f(v)
        {
            return;
        }
    }
}

/// `x y width height`, separated by spaces or commas, with a positive size.
fn parse_view_box(s: &str) -> Option<[f64; 4]> {
    let mut v = Vec::with_capacity(4);
    for t in s.split(|c: char| c.is_whitespace() || c == ',').filter(|t| !t.is_empty()) {
        if v.len() == 4 {
            return None;
        }
        v.push(t.parse::<f64>().ok()?);
    }
    let [x, y, w, h] = v.as_slice() else { return None };
    let all_finite = [x, y, w, h].iter().all(|n| n.is_finite());
    (all_finite && *w > 0.0 && *h > 0.0).then_some([*x, *y, *w, *h])
}

/// Does this length start with a positive number?
fn positive_length(s: &str) -> bool {
    let mut first = None;
    for_each_number(s, |v| {
        first = Some(v);
        false
    });
    first.is_some_and(|v| v > 0.0)
}

/// What the style sheets of a document give the elements of a class. Only rules for classes are read
/// (`.a, .b { fill: red }`), which is how drawing applications write them.
#[derive(Default)]
struct Classes {
    /// By class and property: the place of the declaration among all, since the last one counts, and its value.
    values: HashMap<(String, &'static str), (usize, String)>,
    /// There are rules for something else.
    others: bool,
}

impl Classes {
    fn read(doc: &Document) -> Classes {
        let mut out = Classes::default();
        let mut met = 0usize;
        for sheet in doc.descendants().filter(|n| is_svg_element(*n) && n.tag_name().name() == "style") {
            let text: String = sheet.children().filter_map(|n| n.text()).collect();
            for rule in without_comments(&text).split('}') {
                let Some((selectors, body)) = rule.split_once('{') else { continue };
                let short = |name: &&'static str| Some((*name, declared(body, name).filter(|value| value.len() <= MAX_VALUE)?));
                let values: Vec<(&'static str, &str)> = PAINT_PROPERTIES.iter().filter_map(short).collect();
                for selector in selectors.split(',') {
                    let plain = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_');
                    let Some(class) = selector.trim().strip_prefix('.').filter(|c| !c.is_empty() && c.chars().all(plain)) else {
                        out.others = true;
                        continue;
                    };
                    for (name, value) in &values {
                        if met >= MAX_CLASS_VALUES {
                            out.others = true;
                            return out;
                        }
                        out.values.insert((class.to_string(), *name), (met, (*value).to_string()));
                        met += 1;
                    }
                }
            }
        }
        out
    }

    fn value(&self, node: Node, name: &'static str) -> Option<&str> {
        let classes = node.attribute("class")?.split_whitespace().take(MAX_CLASSES);
        let values = classes.filter_map(|class| self.values.get(&(class.to_string(), name)));
        values.max_by_key(|(place, _)| *place).map(|(_, value)| value.as_str())
    }
}

/// `css` without its comments.
fn without_comments(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    while let Some((before, comment)) = rest.split_once("/*") {
        out.push_str(before);
        rest = comment.split_once("*/").map_or("", |(_, after)| after);
    }
    out.push_str(rest);
    out
}

/// Writes the new document.
struct Writer<'k> {
    kept: &'k HashSet<NodeId>,
    keep: Keep,
    classes: Classes,
}

impl Writer<'_> {
    /// The root `<svg>`: no `viewBox`, so that usvg places nothing and its coordinates are the
    /// source's user units; with a `viewBox`, its size as width and height, so that percentages
    /// resolve as in the source.
    fn root(&self, root: Node, view_box: Option<[f64; 4]>, out: &mut String) {
        out.push_str(r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink""#);
        match view_box {
            Some([_, _, w, h]) => {
                let _ = write!(out, r#" width="{w}" height="{h}""#);
            }
            None => {
                for name in ["width", "height"] {
                    if let Some(v) = root.attribute(name).filter(|v| positive_length(v)) {
                        write_attribute(out, name, v);
                    }
                }
            }
        }
        const PLACEMENT: &[&str] = &["viewBox", "preserveAspectRatio", "width", "height", "x", "y"];
        for a in root.attributes() {
            if a.namespace().is_none() && GEOMETRY_ATTRIBUTES.contains(&a.name()) && !PLACEMENT.contains(&a.name()) {
                write_attribute(out, a.name(), a.value());
            }
        }
        self.properties(root, out);
        out.push('>');
        self.children(root, out);
        out.push_str("</svg>");
    }

    /// The kept children of `node`. Recursion depth is bounded by [`MAX_SVG_DEPTH`], which the
    /// survey checked for every element.
    fn children(&self, node: Node, out: &mut String) {
        for child in node.children() {
            if self.kept.contains(&child.id()) {
                self.element(child, out);
            }
        }
    }

    fn element(&self, node: Node, out: &mut String) {
        let name = node.tag_name().name();
        out.push('<');
        out.push_str(name);
        // One link, the one `href` reads (and so the one `measure` counted).
        if let Some(link) = node.attribute((XLINK_NS, "href")).or_else(|| node.attribute("href")) {
            write_attribute(out, "xlink:href", link);
        }
        for a in node.attributes() {
            if a.namespace().is_none() && a.name() != "href" && GEOMETRY_ATTRIBUTES.contains(&a.name()) {
                write_attribute(out, a.name(), a.value());
            }
        }
        self.properties(node, out);
        if node.children().any(|c| self.kept.contains(&c.id())) {
            out.push('>');
            self.children(node, out);
            out.push_str("</");
            out.push_str(name);
            out.push('>');
        } else {
            out.push_str("/>");
        }
    }

    /// The kept properties of `node` as attributes: from `style`, else from its classes, else from the attribute.
    fn properties(&self, node: Node, out: &mut String) {
        for name in self.keep.properties() {
            let own = node.attribute("style").and_then(|style| declared(style, name));
            let Some(value) = own.or_else(|| self.classes.value(node, name)).or_else(|| node.attribute(*name)) else { continue };
            // A gradient or a pattern paints; what it looks like is left out with it.
            let served = value.get(..4).is_some_and(|start| start.eq_ignore_ascii_case("url("));
            write_attribute(out, name, if served { "#000" } else { value });
        }
    }
}

/// The value the declarations `style` give `name`: the last one's, without `!important`.
fn declared<'a>(style: &'a str, name: &str) -> Option<&'a str> {
    let mut declarations = style.split(';').filter_map(|d| d.split_once(':'));
    let (_, value) = declarations.rfind(|(property, _)| property.trim().eq_ignore_ascii_case(name))?;
    Some(value.split('!').next().unwrap_or(value).trim())
}

fn write_attribute(out: &mut String, name: &str, value: &str) {
    out.push(' ');
    out.push_str(name);
    out.push_str("=\"");
    for c in value.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
    out.push('"');
}
