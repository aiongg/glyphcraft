//! `check.layout.shapingRegression`: the project's shaping test files, in the JSON format of
//! FontBakery's `shaping/regression`, `shaping/forbidden` and `shaping/collides` checks
//! (Apache-2.0). The rules that choose the glyph pairs to test for collisions follow
//! collidoscope (MIT).
//!
//! Where the check departs from those sources:
//! - a test with a mistake is reported and the other tests still run;
//! - overlap is measured on the flattened outlines along scanlines;
//! - a glyph takes part in cursive attachment when the `GPOS` table gives it an entry or exit
//!   anchor, wherever the anchor lies;
//! - generated inputs (`input_type: "pattern"`) are not supported and are reported.

use std::collections::{BTreeSet, HashSet};

use read_fonts::TableProvider;
use read_fonts::tables::gpos::PositionSubtables;
use read_fonts::types::{GlyphId, Tag};
use serde_json::{Map, Value};
use skrifa::MetadataProvider;
use skrifa::instance::{Location as VarLocation, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::string::StringId;

use super::components::Names;
use crate::profile::ProjectValue;
use crate::services::{MAX_SHAPED_GLYPHS, ShapeRequest, ShapedGlyph};
use crate::{BinaryCtx, Hit, Params, Sink};

/// Most tests one font runs, over all the files.
const MAX_TESTS: usize = 10_000;
/// Longest input, in characters, checked for collisions.
const MAX_COLLISION_GLYPHS: usize = 256;
/// Most outline edges one glyph may flatten to.
const MAX_GLYPH_EDGES: usize = 20_000;
/// Most edge and scanline steps the collision tests of one font take.
const MAX_OVERLAP_WORK: usize = 200_000_000;
/// Most outline edges kept between tests; past it the kept outlines are dropped and read again.
const MAX_KEPT_EDGES: usize = 2_000_000;
/// Scanlines across the height two outlines share.
const SCANLINES: u16 = 128;
/// Overlap smaller than this, in square font units, is two outlines that only touch.
const MIN_OVERLAP_AREA: f64 = 1.0;
const NOTDEF: &str = ".notdef";
/// Characters of an input, expectation or name a message quotes.
const MAX_QUOTED: usize = 200;

pub(crate) fn shaping_regression(ctx: &BinaryCtx<'_>, _: &Params<'_>, sink: &mut Sink) {
    let Some(ProjectValue::Text(path)) = ctx.value("shapingTests") else {
        sink.skip("the project value shapingTests names no test files");
        return;
    };
    let files = match ctx.services.shaping_tests(path) {
        Ok(files) => files,
        Err(e) => {
            sink.skip(e.reason);
            return;
        }
    };
    if files.is_empty() {
        sink.skip(format!("`{}` holds no .json test files", quoted(path)));
        return;
    }
    // Shaping no text tells whether the run has a shaper at all.
    if let Err(e) = ctx.services.shape(ctx.shaper_bytes(), &ShapeRequest::default()) {
        sink.skip(e.reason);
        return;
    }
    let mut run = Run::new(ctx);
    for file in &files {
        let parsed = match &file.text {
            Ok(text) => serde_json::from_str::<Value>(text).map_err(|e| format!("is not valid JSON: {e}")),
            Err(e) => Err(format!("cannot be read: {e}")),
        };
        let result = parsed.and_then(|doc| run.file(&file.name, &doc, sink));
        if let Err(problem) = result {
            test_file_problem(sink, &file.name, &problem);
        }
        if let Some(reason) = run.stopped.take() {
            sink.skip(reason);
            return;
        }
    }
}

fn test_file_problem(sink: &mut Sink, file: &str, problem: &str) {
    sink.push(Hit::new("shaping-test-file", format!("The shaping test file {} {problem}.", quoted(file))));
}

fn quoted(text: &str) -> String {
    match text.char_indices().nth(MAX_QUOTED) {
        Some((end, _)) => format!("{}…", text.get(..end).unwrap_or_default()),
        None => text.to_string(),
    }
}

/// The name the test files know this font by: the file's, or for a font compiled from a source
/// the usual name of its export (`Family-Style.ttf`, `Family[wght].ttf`).
fn font_file_name(ctx: &BinaryCtx<'_>) -> String {
    if let Some(file) = &ctx.file {
        return file.name().to_string();
    }
    let name = |id: StringId| ctx.font.localized_strings(id).english_or_first().map(|s| s.chars().collect::<String>());
    let axes: Vec<String> = ctx.font.axes().iter().map(|a| a.tag().to_string()).collect();
    let extension = if ctx.font.table_data(Tag::new(b"glyf")).is_some() { "ttf" } else { "otf" };
    if axes.is_empty() {
        let stem = name(StringId::POSTSCRIPT_NAME).unwrap_or_default();
        format!("{stem}.{extension}")
    } else {
        let family = name(StringId::TYPOGRAPHIC_FAMILY_NAME).or_else(|| name(StringId::FAMILY_NAME)).unwrap_or_default();
        format!("{}[{}].{extension}", family.replace(' ', ""), axes.join(","))
    }
}

/// Whether `only` or `exclude` names the font: a list of file names, or one text that the file
/// name occurs in. `Some(None)` when it names nothing at all; `None` when it is neither.
fn names_font(filter: &Value, font: &str) -> Option<Option<bool>> {
    match filter {
        Value::String(text) => Some((!text.is_empty()).then(|| text.contains(font))),
        Value::Array(list) => Some((!list.is_empty()).then(|| list.iter().any(|v| v.as_str() == Some(font)))),
        _ => None,
    }
}

/// The collision rules of `configuration.collidoscope`; a rule left out is off, except that
/// `bases` left out leaves a pair of bases to the other rules.
struct Collisions {
    bases: Option<bool>,
    marks: bool,
    faraway: bool,
    adjacent_clusters: bool,
    cursive: bool,
    /// Report only overlaps larger than this share of either glyph's area.
    area: Option<f64>,
    right_to_left: bool,
}

impl Collisions {
    fn read(configuration: &Map<String, Value>) -> Result<Option<Self>, String> {
        let Some(rules) = configuration.get("collidoscope") else { return Ok(None) };
        let rules = rules.as_object().ok_or("has a `configuration.collidoscope` that is not an object")?;
        let on = |key: &str| rules.get(key).is_some_and(|v| v.as_bool() == Some(true) || v.as_f64().is_some_and(|n| n != 0.0));
        Ok(Some(Self {
            bases: rules.get("bases").map(|_| on("bases")),
            marks: on("marks"),
            faraway: on("faraway"),
            adjacent_clusters: on("adjacent_clusters"),
            cursive: on("cursive"),
            area: rules.get("area").and_then(Value::as_f64).filter(|a| *a > 0.0),
            right_to_left: configuration.get("direction").and_then(Value::as_str).is_some_and(|d| d.eq_ignore_ascii_case("rtl")),
        }))
    }
}

/// A glyph's outline as straight edges, placed at the origin.
struct Outline {
    edges: Vec<[[f64; 2]; 2]>,
    min: [f64; 2],
    max: [f64; 2],
}

#[derive(Default)]
struct Flatten {
    edges: Vec<[[f64; 2]; 2]>,
    start: [f64; 2],
    at: [f64; 2],
    overflow: bool,
}

impl Flatten {
    const STEPS: u8 = 8;

    fn edge(&mut self, to: [f64; 2]) {
        if self.edges.len() >= MAX_GLYPH_EDGES {
            self.overflow = true;
        } else if to != self.at && to.iter().all(|v| v.is_finite()) {
            self.edges.push([self.at, to]);
            self.at = to;
        }
    }

    fn curve(&mut self, point: impl Fn(f64) -> [f64; 2]) {
        for step in 1..=Self::STEPS {
            self.edge(point(f64::from(step) / f64::from(Self::STEPS)));
        }
    }
}

fn mix(a: [f64; 2], b: [f64; 2], t: f64) -> [f64; 2] {
    let [ax, ay] = a;
    let [bx, by] = b;
    [ax + (bx - ax) * t, ay + (by - ay) * t]
}

impl OutlinePen for Flatten {
    fn move_to(&mut self, x: f32, y: f32) {
        self.close();
        self.start = [f64::from(x), f64::from(y)];
        self.at = self.start;
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.edge([f64::from(x), f64::from(y)]);
    }
    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        let (a, c, b) = (self.at, [f64::from(cx0), f64::from(cy0)], [f64::from(x), f64::from(y)]);
        self.curve(|t| mix(mix(a, c, t), mix(c, b, t), t));
    }
    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        let (a, c, d, b) = (self.at, [f64::from(cx0), f64::from(cy0)], [f64::from(cx1), f64::from(cy1)], [f64::from(x), f64::from(y)]);
        self.curve(|t| {
            let m = mix(c, d, t);
            mix(mix(mix(a, c, t), m, t), mix(m, mix(d, b, t), t), t)
        });
    }
    fn close(&mut self) {
        self.edge(self.start);
    }
}

/// The stretches of the horizontal line at `y` inside the outline (non-zero winding).
fn spans(outline: &Outline, origin: [f64; 2], y: f64) -> Vec<(f64, f64)> {
    let [ox, oy] = origin;
    let y = y - oy;
    let mut crossings: Vec<(f64, i32)> = Vec::new();
    for [[x0, y0], [x1, y1]] in &outline.edges {
        if (*y0 <= y) != (*y1 <= y) {
            let x = x0 + (x1 - x0) * (y - y0) / (y1 - y0);
            crossings.push((x + ox, if y1 > y0 { 1 } else { -1 }));
        }
    }
    crossings.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out = Vec::new();
    let (mut winding, mut from) = (0i32, 0.0);
    for (x, turn) in crossings {
        if winding == 0 {
            from = x;
        }
        winding = winding.saturating_add(turn);
        if winding == 0 {
            out.push((from, x));
        }
    }
    out
}

/// The length two sets of stretches share. The stretches of each set are in order and apart.
fn shared(mut a: &[(f64, f64)], mut b: &[(f64, f64)]) -> f64 {
    let mut length = 0.0;
    while let (Some((&(a0, a1), after_a)), Some((&(b0, b1), after_b))) = (a.split_first(), b.split_first()) {
        length += (a1.min(b1) - a0.max(b0)).max(0.0);
        if a1 < b1 {
            a = after_a;
        } else {
            b = after_b;
        }
    }
    length
}

/// The area of `outline`, from its own scanlines.
fn area(outline: &Outline) -> f64 {
    let step = (outline.max[1] - outline.min[1]) / f64::from(SCANLINES);
    (0..SCANLINES)
        .map(|i| spans(outline, [0.0, 0.0], outline.min[1] + (f64::from(i) + 0.5) * step).iter().map(|(a, b)| b - a).sum::<f64>() * step)
        .sum()
}

/// The bottom and height of what the boxes of two placed outlines share, when they share any.
fn shared_height(a: &Outline, at_a: [f64; 2], b: &Outline, at_b: [f64; 2]) -> Option<(f64, f64)> {
    let ([ax0, ay0], [ax1, ay1], [bx0, by0], [bx1, by1]) = (a.min, a.max, b.min, b.max);
    let ([x, y], [u, v]) = (at_a, at_b);
    let width = (ax1 + x).min(bx1 + u) - (ax0 + x).max(bx0 + u);
    let bottom = (ay0 + y).max(by0 + v);
    let height = (ay1 + y).min(by1 + v) - bottom;
    (width > 0.0 && height > 0.0).then_some((bottom, height))
}

/// The area two placed outlines share between `bottom` and `bottom + height`.
fn overlap(a: &Outline, at_a: [f64; 2], b: &Outline, at_b: [f64; 2], (bottom, height): (f64, f64)) -> f64 {
    let step = height / f64::from(SCANLINES);
    (0..SCANLINES)
        .map(|i| {
            let y = bottom + (f64::from(i) + 0.5) * step;
            shared(&spans(a, at_a, y), &spans(b, at_b, y)) * step
        })
        .sum()
}

/// What one font's tests share.
struct Run<'a, 'c> {
    ctx: &'c BinaryCtx<'a>,
    font: String,
    names: Names,
    cursive: Option<HashSet<u32>>,
    outlines: std::collections::BTreeMap<(u32, String), Option<std::rc::Rc<Outline>>>,
    /// The edges `outlines` holds.
    kept_edges: usize,
    tests: usize,
    work: usize,
    /// Why no more tests can run.
    stopped: Option<String>,
}

/// One test's input, shaped.
struct Shaped {
    /// The byte offset of each character of the input: clusters in test files count characters.
    starts: Vec<usize>,
    glyphs: Vec<ShapedGlyph>,
}

impl Shaped {
    /// The number of the character at the byte offset `cluster`.
    fn character(&self, cluster: u32) -> u32 {
        let byte = usize::try_from(cluster).unwrap_or(usize::MAX);
        u32::try_from(self.starts.partition_point(|s| *s < byte)).unwrap_or(u32::MAX)
    }
}

impl<'a, 'c> Run<'a, 'c> {
    fn new(ctx: &'c BinaryCtx<'a>) -> Self {
        Self {
            ctx,
            font: font_file_name(ctx),
            names: Names::new(&ctx.font),
            cursive: None,
            outlines: Default::default(),
            kept_edges: 0,
            tests: 0,
            work: 0,
            stopped: None,
        }
    }

    fn name(&self, glyph: u32) -> String {
        self.names.get(glyph).map_or_else(|| format!("gid{glyph}"), str::to_string)
    }

    /// Runs the tests of one file; `Err` says what is wrong with the file as a whole.
    fn file(&mut self, file: &str, doc: &Value, sink: &mut Sink) -> Result<(), String> {
        let empty = Map::new();
        let configuration = match doc.get("configuration") {
            None => &empty,
            Some(c) => c.as_object().ok_or("has a `configuration` that is not an object")?,
        };
        let defaults = match configuration.get("defaults") {
            None => &empty,
            Some(d) => d.as_object().ok_or("has a `configuration.defaults` that is not an object")?,
        };
        let forbidden: Vec<&str> = match configuration.get("forbidden_glyphs") {
            None => Vec::new(),
            Some(list) => list
                .as_array()
                .and_then(|l| l.iter().map(Value::as_str).collect())
                .ok_or("has a `configuration.forbidden_glyphs` that is not a list of glyph names")?,
        };
        let collisions = Collisions::read(configuration)?;
        let tests = doc.get("tests").and_then(Value::as_array).ok_or("has no `tests` list")?;
        for (number, test) in tests.iter().enumerate() {
            if self.tests >= MAX_TESTS {
                self.stopped = Some(format!("the test files hold more than {MAX_TESTS} tests"));
                break;
            }
            self.tests += 1;
            if let Err(problem) = self.test(file, test, defaults, &forbidden, collisions.as_ref(), sink) {
                test_file_problem(sink, file, &format!("has a mistake in test {}: {problem}", number.saturating_add(1)));
            }
            if self.stopped.is_some() {
                break;
            }
        }
        Ok(())
    }

    fn test(
        &mut self,
        file: &str,
        test: &Value,
        defaults: &Map<String, Value>,
        forbidden: &[&str],
        collisions: Option<&Collisions>,
        sink: &mut Sink,
    ) -> Result<(), String> {
        let test = test.as_object().ok_or("it is not an object")?;
        let get = |key: &str| test.get(key).or_else(|| defaults.get(key)).filter(|v| !v.is_null());
        let filter = |key: &str| match test.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(v) => names_font(v, &self.font).ok_or_else(|| format!("`{key}` is not a list of file names")),
        };
        // An `only` that lists nothing restricts nothing.
        if filter("only")? == Some(false) || filter("exclude")? == Some(true) {
            return Ok(());
        }
        if get("input_type").is_some_and(|v| v.as_str() != Some("string")) {
            return Err("only `input_type` \"string\" is supported".into());
        }
        let text = test.get("input").and_then(Value::as_str).ok_or("it has no `input` text")?;
        let expectation = match test.get("expectation") {
            None => None,
            Some(Value::String(s)) => Some(s.as_str()),
            Some(Value::Object(by_font)) => Some(
                by_font
                    .get(&self.font)
                    .or_else(|| by_font.get("default"))
                    .and_then(Value::as_str)
                    .ok_or_else(|| format!("`expectation` has no text for {} and none for `default`", quoted(&self.font)))?,
            ),
            Some(_) => return Err("`expectation` is neither a text nor an object".into()),
        };
        if expectation.is_none() && forbidden.is_empty() && collisions.is_none() {
            return Ok(());
        }
        let request = request(text, &get)?;
        let glyphs = match self.ctx.services.shape(self.ctx.shaper_bytes(), &request) {
            Ok(glyphs) => glyphs,
            Err(e) => return Err(format!("the input cannot be shaped: {}", e.reason)),
        };
        if glyphs.len() >= MAX_SHAPED_GLYPHS {
            return Err(format!("the input shapes to more than {MAX_SHAPED_GLYPHS} glyphs"));
        }
        let shaped = Shaped { starts: text.char_indices().map(|(i, _)| i).collect(), glyphs };
        let place = || format!("{}: shaping `{}`", quoted(file), quoted(text));

        if let Some(expected) = expectation {
            let got = self.serialise(&shaped, !expected.contains('+'));
            if got != expected {
                let message = format!("{} gives `{}`, not `{}`.", place(), quoted(&got), quoted(expected));
                sink.push(Hit::new("shaping-differs", message));
            }
        }
        // Glyph 0 is .notdef in a font that stores no names too.
        let nameless = self.names.synthesized;
        let name = |g: &ShapedGlyph| if nameless && g.glyph_id == 0 { NOTDEF.to_string() } else { self.name(g.glyph_id) };
        let found: BTreeSet<String> = shaped.glyphs.iter().map(name).filter(|n| forbidden.contains(&n.as_str())).collect();
        for name in found {
            sink.push(Hit::new("forbidden-glyph", format!("{} gives the forbidden glyph {name}.", place())));
        }
        if let Some(rules) = collisions {
            let allowed: Vec<&str> = match get("allowedcollisions") {
                None => Vec::new(),
                Some(list) => list.as_array().and_then(|l| l.iter().map(Value::as_str).collect()).ok_or("`allowedcollisions` is not a list")?,
            };
            let pairs: Vec<String> = self.colliding(&shaped, rules, &request)?.into_iter().filter(|p| !allowed.contains(&p.as_str())).collect();
            if !pairs.is_empty() {
                sink.push(Hit::new("collision", format!("{} makes glyphs collide: {}.", place(), quoted(&pairs.join(", ")))));
            }
        }
        if nameless && let Some(name) = forbidden.iter().find(|n| **n != NOTDEF && !n.starts_with("gid")) {
            return Err(format!("the font stores no glyph names, so the forbidden glyph {} cannot be looked for", quoted(name)));
        }
        Ok(())
    }

    /// The buffer as HarfBuzz serialises it: `name=cluster@x,y+advance` joined with `|`, the
    /// cluster counting characters and the offset left out when zero; or the names alone.
    fn serialise(&self, shaped: &Shaped, names_only: bool) -> String {
        let parts: Vec<String> = shaped
            .glyphs
            .iter()
            .map(|g| {
                let name = self.name(g.glyph_id);
                if names_only {
                    return name;
                }
                let cluster = shaped.character(g.cluster);
                let offset = if g.x_offset != 0 || g.y_offset != 0 { format!("@{},{}", g.x_offset, g.y_offset) } else { String::new() };
                format!("{name}={cluster}{offset}+{}", g.x_advance)
            })
            .collect();
        parts.join("|")
    }

    fn is_mark(&self, glyph: u32) -> bool {
        let classes = self.ctx.font.gdef().ok().and_then(|g| g.glyph_class_def()).and_then(Result::ok);
        classes.zip(u16::try_from(glyph).ok()).is_some_and(|(c, g)| c.get(GlyphId::new(u32::from(g))) == 3)
    }

    fn joins_cursively(&mut self, glyph: u32) -> bool {
        let font = &self.ctx.font;
        self.cursive
            .get_or_insert_with(|| {
                let mut out = HashSet::new();
                let Some(lookups) = font.gpos().ok().and_then(|g| g.lookup_list().ok()) else { return out };
                for lookup in lookups.lookups().iter().take(10_000).flatten() {
                    let Ok(PositionSubtables::Cursive(subtables)) = lookup.subtables() else { continue };
                    for subtable in subtables.iter().take(256).flatten() {
                        let Ok(coverage) = subtable.coverage() else { continue };
                        for g in coverage.iter().take(usize::from(u16::MAX)) {
                            out.insert(u32::from(g.to_u16()));
                        }
                        if out.len() >= usize::from(u16::MAX) {
                            return out;
                        }
                    }
                }
                out
            })
            .contains(&glyph)
    }

    fn outline(&mut self, glyph: u32, location: &VarLocation, key: &str) -> Option<std::rc::Rc<Outline>> {
        let key = (glyph, key.to_string());
        if let Some(kept) = self.outlines.get(&key) {
            return kept.clone();
        }
        let outline = self.draw(glyph, location).map(std::rc::Rc::new);
        // An outline that is not there takes room too.
        let edges = outline.as_ref().map_or(1, |o| o.edges.len());
        if self.kept_edges.saturating_add(edges) > MAX_KEPT_EDGES {
            self.outlines.clear();
            self.kept_edges = 0;
        }
        self.kept_edges = self.kept_edges.saturating_add(edges);
        self.outlines.insert(key, outline.clone());
        outline
    }

    fn draw(&self, glyph: u32, location: &VarLocation) -> Option<Outline> {
        let drawn = self.ctx.font.outline_glyphs().get(GlyphId::new(glyph))?;
        let mut pen = Flatten::default();
        drawn.draw(DrawSettings::unhinted(Size::unscaled(), location), &mut pen).ok()?;
        pen.close();
        if pen.overflow || pen.edges.is_empty() {
            return None;
        }
        let (mut min, mut max) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
        for [x, y] in pen.edges.iter().flatten() {
            min = [min[0].min(*x), min[1].min(*y)];
            max = [max[0].max(*x), max[1].max(*y)];
        }
        Some(Outline { edges: pen.edges, min, max })
    }

    /// The pairs of glyph names that overlap, of the pairs the rules select.
    fn colliding(&mut self, shaped: &Shaped, rules: &Collisions, request: &ShapeRequest) -> Result<BTreeSet<String>, String> {
        let mut out = BTreeSet::new();
        if shaped.glyphs.len() > MAX_COLLISION_GLYPHS {
            return Err(format!("the input shapes to more than {MAX_COLLISION_GLYPHS} glyphs, too many to test for collisions"));
        }
        let location = self.ctx.font.axes().location(request.location.iter().map(|(tag, value)| (tag.as_str(), *value as f32)));
        let key = format!("{:?}", request.location);
        let (mut pen, mut placed) = ([0.0f64; 2], Vec::with_capacity(shaped.glyphs.len()));
        for g in &shaped.glyphs {
            let origin = [pen[0] + f64::from(g.x_offset), pen[1] + f64::from(g.y_offset)];
            placed.push((g.glyph_id, shaped.character(g.cluster), origin, self.is_mark(g.glyph_id)));
            pen = [pen[0] + f64::from(g.x_advance), pen[1] + f64::from(g.y_advance)];
        }
        if rules.right_to_left {
            placed.reverse();
        }
        for (i, &(left, left_cluster, left_at, left_mark)) in placed.iter().enumerate() {
            // The first glyph after `left` of the other kind, mark or base.
            let beyond = placed.iter().enumerate().skip(i + 1).find(|(_, p)| p.3 != left_mark).map_or(placed.len(), |(k, _)| k);
            for (j, &(right, right_cluster, right_at, right_mark)) in placed.iter().enumerate().skip(i + 1) {
                let bases = !left_mark && !right_mark;
                if bases && rules.bases == Some(false) {
                    continue;
                }
                let selected = (bases && rules.bases == Some(true))
                    || (rules.marks && left_mark && right_mark)
                    || (rules.faraway && j >= beyond)
                    || (rules.adjacent_clusters && left_cluster.abs_diff(right_cluster) < 2);
                if !selected {
                    continue;
                }
                if rules.cursive && self.joins_cursively(left) && self.joins_cursively(right) && !placed.iter().take(j).skip(i + 1).any(|p| !p.3) {
                    continue;
                }
                let (Some(a), Some(b)) = (self.outline(left, &location, &key), self.outline(right, &location, &key)) else { continue };
                let Some(band) = shared_height(&a, left_at, &b, right_at) else { continue };
                // The overlap, and each glyph's own area under an `area` rule.
                let passes = if rules.area.is_some() { 2 } else { 1 };
                self.work = self.work.saturating_add((a.edges.len() + b.edges.len()).saturating_mul(usize::from(SCANLINES) * passes));
                if self.work > MAX_OVERLAP_WORK {
                    self.stopped = Some("testing the outlines for collisions takes too long; shorten the test inputs".into());
                    return Ok(out);
                }
                let common = overlap(&a, left_at, &b, right_at, band);
                let collides = common >= MIN_OVERLAP_AREA && rules.area.is_none_or(|share| common > share * area(&a) || common > share * area(&b));
                if collides {
                    out.insert(format!("{}/{}", self.name(left), self.name(right)));
                }
            }
        }
        Ok(out)
    }
}

/// The shaping settings of a test, each its own or the file's default.
fn request<'v>(text: &str, get: &impl Fn(&str) -> Option<&'v Value>) -> Result<ShapeRequest, String> {
    let word = |key: &str| get(key).map(|v| v.as_str().map(str::to_string).ok_or_else(|| format!("`{key}` is not a text"))).transpose();
    let object = |key: &str| get(key).map(|v| v.as_object().ok_or_else(|| format!("`{key}` is not an object"))).transpose();
    let mut features = Vec::new();
    for (tag, v) in object("features")?.into_iter().flatten() {
        let value = v.as_bool().map(u32::from).or_else(|| v.as_u64().and_then(|n| u32::try_from(n).ok()));
        features.push((tag.clone(), value.ok_or_else(|| format!("the feature `{}` is neither true, false nor a number", quoted(tag)))?));
    }
    let mut location = Vec::new();
    for (tag, v) in object("variations")?.into_iter().flatten() {
        let value = v.as_f64().filter(|n| n.is_finite()).ok_or_else(|| format!("the variation `{}` is not a number", quoted(tag)))?;
        location.push((tag.clone(), value));
    }
    Ok(ShapeRequest {
        text: text.to_string(),
        script: word("script")?,
        language: word("language")?,
        direction: Some(word("direction")?.unwrap_or_else(|| "auto".into())),
        features,
        location,
    })
}

#[cfg(test)]
mod tests {
    use super::shared;

    #[test]
    fn stretches_share_what_every_pair_of_them_shares() {
        let a = [(0.0, 10.0), (20.0, 30.0), (40.0, 41.0)];
        let b = [(5.0, 25.0), (26.0, 28.0), (29.0, 45.0)];
        assert_eq!(shared(&a, &b), 5.0 + 5.0 + 2.0 + 1.0 + 1.0);
        assert_eq!(shared(&b, &a), shared(&a, &b));
        assert_eq!(shared(&a, &[]), 0.0);
    }
}
