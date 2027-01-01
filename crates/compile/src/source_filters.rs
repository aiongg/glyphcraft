//! The filters of a source's ufo2ft filter list that change more than its components
//! (`compile.sourceFilters`, `docs/spec/40-compile.md` § 1.3). Ported from ufo2ft 3.9.1's
//! `filters/transformations.py`, `dottedCircle.py`, `sortContours.py`, `reverseContourDirection.py`
//! and the running order of `preProcessor.py` (MIT License, see `NOTICE`).
//!
//! | Filter | Where it runs |
//! |---|---|
//! | `transformations` | on the source, before anything is drawn ([`apply`]): outlines, components, anchors, stored hint positions and advances of the glyphs it names |
//! | `dottedCircle` | on the source ([`apply`]): draws U+25CC when the font has none and gives it an anchor for every mark |
//! | `sortContours`, `reverseContourDirection` | on the outlines ([`OutlineFilters`]): with `pre`, on each glyph's own contours before components are drawn in, else on the final contours, after overlap removal and before the curve conversion |
//!
//! [`apply`] is the first step of every build. It takes the entries it ran out of the list of the
//! font it returns, so running it on its own result changes nothing. Entries with `pre` run before
//! the others, each group in list order, as ufo2ft runs them. An entry with options the filter
//! does not take is left out with a warning, where ufo2ft stops the build. The component filters
//! are read by [`crate::components_opt`], `propagateAnchors` by the mark writer's input.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::convert::Infallible;
use std::sync::Arc;

use glyphcraft_geom::{Affine, BezPath, Point, Shape as _};
use glyphcraft_model::attach::map_cap_place;
use glyphcraft_model::drawing::{self, Change, NodeAt, NoteMut, PartAt};
use glyphcraft_model::plist::{Dict, Value};
use glyphcraft_model::{
    Anchor, Family, Font, GlyphTable, Guide, Hint, HoiCurve, Layer, LayerSide, MAX_COORDINATE, MAX_OUTLINE_ELEMENTS, Metrics, Node, NodeKind, Path,
    RawShape, ResolvedGlyph, Shape, Target, Transform, hint_place, is_ufo_family, nib, ufo_classes,
};

use crate::components_opt::{FILTERS_KEY, FilterEntry, MAX_FILTERS, Scope, filter_entries, filter_key, filter_setting, in_ufo2ft};
use crate::{CompileError, MAX_EXPANDED_ELEMENTS, ot_round};

const TRANSFORMATIONS: &str = "transformations";
const DOTTED_CIRCLE: &str = "dottedCircle";
/// The name of the module that held the dotted circle filter before, which ufo2ft still finds.
const DOTTED_CIRCLE_OLD: &str = "dottedCircleFilter";
const SORT_CONTOURS: &str = "sortContours";
const REVERSE_DIRECTION: &str = "reverseContourDirection";

/// The dotted circle.
const CIRCLE: u32 = 0x25CC;
/// The name a dotted circle drawn here gets.
const CIRCLE_NAME: &str = "uni25CC";
/// Most dots a dotted circle is drawn with.
const MAX_DOTS: f64 = 360.0;
/// The handle length of a quarter circle of radius 1.
const CIRCULAR_SUPERNESS: f64 = 0.551_784_777_779_014;
/// The kept UFO file that holds the glyph class map.
const UFO_LIB: &str = "lib.plist";

/// One filter to run on the source of one master.
enum Step {
    Transform(Transformation),
    DottedCircle(Circle),
}

/// `font` with the `transformations` and `dottedCircle` filters of its masters' filter lists run,
/// and those entries taken out of the lists; borrowed when no list has one. Filters that are not
/// built in are named in `warnings`. A result the model refuses (points moved out of range) is an
/// error.
pub fn apply<'a>(font: &'a Font, warnings: &mut Vec<String>) -> Result<Cow<'a, Font>, CompileError> {
    report(font, warnings);
    let mut plans: Vec<(&str, Vec<Step>)> = Vec::with_capacity(font.masters.len());
    for m in font.masters.iter() {
        plans.push((m.id.as_str(), steps(font, &m.id, warnings)?));
    }
    if plans.iter().all(|(_, steps)| steps.is_empty()) {
        return Ok(Cow::Borrowed(font));
    }
    let mut out = font.clone();
    take_out(&mut out);
    for (master, steps) in &plans {
        crate::check_stop()?;
        transform(&mut out, master, steps.iter().take(circle_at(steps)));
    }
    let circle = plans.iter().flat_map(|(_, steps)| steps).find_map(|s| if let Step::DottedCircle(c) = s { Some(*c) } else { None });
    if let Some(circle) = circle {
        circle.run(font, &mut out, warnings)?;
    }
    for (master, steps) in &plans {
        crate::check_stop()?;
        transform(&mut out, master, steps.iter().skip(circle_at(steps)));
    }
    out.check()?;
    Ok(Cow::Owned(out))
}

/// Where the first dotted circle filter is in `steps`; their number when there is none.
fn circle_at(steps: &[Step]) -> usize {
    steps.iter().position(|s| matches!(s, Step::DottedCircle(_))).unwrap_or(steps.len())
}

fn transform<'s>(font: &mut Font, master: &str, steps: impl Iterator<Item = &'s Step>) {
    for step in steps {
        if let Step::Transform(t) = step {
            t.run(font, master);
        }
    }
}

fn warn(warnings: &mut Vec<String>, text: String) {
    if !warnings.contains(&text) {
        warnings.push(text);
    }
}

/// Is `key` a filter [`apply`] runs?
fn runs_here(key: &str) -> bool {
    matches!(key, TRANSFORMATIONS | DOTTED_CIRCLE | DOTTED_CIRCLE_OLD)
}

/// Warns about filter lists and glyph lists that cannot be read and filters no stage applies, once
/// each.
fn report(font: &Font, warnings: &mut Vec<String>) {
    for m in font.masters.iter() {
        let Some(setting) = filter_setting(font, &m.id) else { continue };
        let Some(entries) = setting.as_array() else {
            warn(warnings, format!("the filter list ({FILTERS_KEY}) is not a list, so its filters were not applied"));
            continue;
        };
        if entries.items.len() > MAX_FILTERS {
            warn(warnings, format!("the filter list ({FILTERS_KEY}) has {} entries; only the first {MAX_FILTERS} were read", entries.items.len()));
        }
        for entry in entries.items.iter().take(MAX_FILTERS).filter_map(Value::as_dict) {
            let Some(name) = entry.get("name").and_then(Value::as_str) else { continue };
            if let Some(why) = not_applied(&filter_key(name), entry.get("namespace")) {
                warn(warnings, format!("the {name} filter of the filter list was not applied: {why}"));
            }
        }
        let mut notes = Vec::new();
        filter_entries(setting, &in_ufo2ft, &mut notes);
        notes.into_iter().for_each(|note| warn(warnings, note));
    }
}

/// Why no stage applies the filter `key` of `namespace`; `None` for one that is applied, or whose
/// work a stage does without it.
fn not_applied(key: &str, namespace: Option<&Value>) -> Option<&'static str> {
    // The reference format's own filters: corners are fitted when the source is prepared, and open
    // corners are erased whatever the namespace.
    if key == "eraseOpenCorners" || (key == "cornerComponents" && namespace.and_then(Value::as_str) == Some("glyphsLib.filters")) {
        return None;
    }
    if !in_ufo2ft(key, namespace) {
        return Some("only the built-in filters are known");
    }
    match key {
        "decomposeComponents" | "decomposeTransformedComponents" | "flattenComponents" | "propagateAnchors" => None,
        key if runs_here(key) => None,
        SORT_CONTOURS | REVERSE_DIRECTION => None,
        "removeOverlaps" => Some("the export's own setting says whether overlaps are removed"),
        "cubicToQuadratic" => Some("the export's own settings say how curves are converted"),
        "explodeColorLayerGlyphs" => Some("the export's own color settings say which layers become glyphs"),
        "explicitClosingLine" => Some("closing lines are written as the outline format needs them"),
        "skipExportGlyphs" => Some("a glyph's own setting says whether it is exported"),
        _ => Some("only the built-in filters are known"),
    }
}

/// Takes the entries [`apply`] runs out of every filter list of `font`.
fn take_out(font: &mut Font) {
    let clean = |data: &mut Dict| {
        let Some(Value::Array(list)) = data.get_mut(FILTERS_KEY) else { return };
        list.items.retain(|entry| {
            let Some(dict) = entry.as_dict() else { return true };
            let Some(name) = dict.get("name").and_then(Value::as_str) else { return true };
            let key = filter_key(name);
            !(runs_here(&key) && in_ufo2ft(&key, dict.get("namespace")))
        });
    };
    if font.info.user_data.get(FILTERS_KEY).is_some() {
        clean(&mut Arc::make_mut(&mut font.info).user_data.0);
    }
    if font.masters.iter().any(|m| m.user_data.get(FILTERS_KEY).is_some()) {
        for m in Arc::make_mut(&mut font.masters).iter_mut() {
            clean(&mut m.user_data.0);
        }
    }
}

/// The filters [`apply`] runs on `master`, in running order.
fn steps(font: &Font, master: &str, warnings: &mut Vec<String>) -> Result<Vec<Step>, CompileError> {
    let Some(setting) = filter_setting(font, master) else { return Ok(Vec::new()) };
    let entries = filter_entries(setting, &|key, namespace| runs_here(key) && in_ufo2ft(key, namespace), &mut Vec::new());
    let mut out = Vec::new();
    if !entries.is_empty() {
        let metrics = metrics(font, master)?;
        let (pre, post): (Vec<FilterEntry>, Vec<FilterEntry>) = entries.into_iter().partition(|e| e.pre);
        for entry in pre.into_iter().chain(post) {
            let name = entry.name;
            let step = if entry.key == TRANSFORMATIONS {
                Transformation::read(entry, &metrics).map(|t| t.map(Step::Transform))
            } else {
                Circle::read(&entry).map(|c| Some(Step::DottedCircle(c)))
            };
            match step {
                Ok(step) => out.extend(step),
                Err(why) => warn(warnings, format!("the {name} filter was not applied: {why}")),
            }
        }
    }
    Ok(out)
}

/// The metrics of `master`, with the format's defaults for those it does not state.
fn metrics(font: &Font, master: &str) -> Result<Metrics, CompileError> {
    let bare = Font { glyphs: GlyphTable::default(), ..font.clone() };
    Ok(bare.resolve(&Target::Master(master.to_string()))?.metrics)
}

/// The numbers `entry` gives for the options `known`, each with its default.
fn numbers<const N: usize>(entry: &FilterEntry, known: [(&str, f64); N]) -> Result<[f64; N], String> {
    if entry.args.is_some_and(|args| args.as_array().is_none_or(|list| !list.items.is_empty())) {
        return Err("it takes its options by name".into());
    }
    let mut out = known.map(|(_, default)| default);
    let Some(options) = entry.options else { return Ok(out) };
    let Some(options) = options.as_dict() else { return Err("its options are not a dictionary".into()) };
    for (key, value) in &options.entries {
        let slot = known.iter().position(|(name, _)| *name == key.as_str()).and_then(|i| out.get_mut(i));
        let Some(slot) = slot else { return Err(format!("it has no option `{}`", key.as_str().escape_debug())) };
        *slot = crate::info::float(value).ok_or_else(|| format!("its {} is not a number", key.as_str()))?;
    }
    Ok(out)
}

/// A `transformations` entry: the affine map it applies, and to which glyphs.
struct Transformation {
    matrix: Affine,
    scope: Scope,
}

impl Transformation {
    /// `None` when the entry's options leave everything in place.
    fn read(entry: FilterEntry, metrics: &Metrics) -> Result<Option<Self>, String> {
        let options = [("OffsetX", 0.0), ("OffsetY", 0.0), ("ScaleX", 100.0), ("ScaleY", 100.0), ("Slant", 0.0), ("Origin", 4.0)];
        let [dx, dy, sx, sy, slant, origin] = numbers(&entry, options)?;
        // The height that stays in place when the glyph is scaled or slanted.
        let height = match origin {
            0.0 => metrics.cap_height,
            1.0 => ot_round(metrics.cap_height / 2.0),
            2.0 => metrics.x_height,
            3.0 => ot_round(metrics.x_height / 2.0),
            4.0 => 0.0,
            other => return Err(format!("its Origin is {other}, not a whole number from 0 to 4")),
        };
        let mut matrix = Affine::translate((dx, dy));
        if sx != 100.0 || sy != 100.0 || slant != 0.0 {
            let slanted = Affine::new([1.0, 0.0, slant.to_radians().tan(), 1.0, 0.0, 0.0]);
            matrix = matrix
                * Affine::translate((0.0, height))
                * Affine::scale_non_uniform(sx / 100.0, sy / 100.0)
                * slanted
                * Affine::translate((0.0, -height));
        }
        if matrix == Affine::IDENTITY {
            return Ok(None);
        }
        let usable = |m: Affine| m.as_coeffs().iter().all(|v| v.is_finite() && v.abs() <= MAX_COORDINATE);
        if !usable(matrix) || !usable(matrix.inverse()) {
            return Err("its scale, slant or offset is out of range".into());
        }
        Ok(Some(Self { matrix, scope: entry.scope }))
    }

    /// Transforms the glyphs of the scope on every layer of `master`: intermediate and alternate
    /// layers are sources of the master they belong to.
    fn run(&self, font: &mut Font, master: &str) {
        let inside: HashSet<String> = font.glyphs.iter().filter(|g| self.scope.contains(&g.name)).map(|g| g.name.clone()).collect();
        for i in 0..font.glyphs.len() {
            // Looked at first: taking a glyph for editing copies it.
            let Some(g) = font.glyphs.as_arcs().get(i) else { continue };
            if !inside.contains(&g.name) || g.layers.iter().all(|l| l.master != master) {
                continue;
            }
            let Some(mut glyph) = font.glyphs.get_mut_at(i) else { continue };
            for layer in glyph.layers.iter_mut().filter(|l| l.master == master) {
                self.layer(layer, &inside);
            }
        }
    }

    /// Transforms what an export reads of `layer`: its foreground and its advances. The vertical
    /// origin counts from the ascender, which stays.
    fn layer(&self, layer: &mut Layer, inside: &HashSet<String>) {
        let mut change = Filtered { by: self, inside };
        let Ok(()) = drawing::change_advances(layer, &mut change);
        let Ok(()) = drawing::change_side(layer, LayerSide::Foreground, &mut change);
    }

    /// The transform of a component placed by `t` in a transformed glyph. When its base glyph is
    /// transformed as well, the map already applied there is taken back first.
    fn component(&self, t: Affine, base_too: bool) -> Affine {
        if !base_too {
            return self.matrix * t;
        }
        let [a, b, c, d, e, f] = t.as_coeffs();
        if [a, b, c, d] == [1.0, 0.0, 0.0, 1.0] {
            // The same product without its rounding errors: a move stays a move.
            let [xx, xy, yx, yy, _, _] = self.matrix.as_coeffs();
            return Affine::translate((xx * e + yx * f, xy * e + yy * f));
        }
        self.matrix * t * self.matrix.inverse()
    }
}

/// What a `transformations` filter does with each part of a drawing: `inside` are the glyphs it
/// transforms.
struct Filtered<'a> {
    by: &'a Transformation,
    inside: &'a HashSet<String>,
}

impl Filtered<'_> {
    fn point(&self, x: &mut f64, y: &mut f64) {
        let p = self.by.matrix * Point::new(*x, *y);
        (*x, *y) = (p.x, p.y);
    }
}

impl Change for Filtered<'_> {
    type Error = Infallible;

    fn width(&mut self, width: &mut f64) -> Result<(), Infallible> {
        let [xx, ..] = self.by.matrix.as_coeffs();
        *width *= xx;
        Ok(())
    }

    fn vert_width(&mut self, height: &mut f64) -> Result<(), Infallible> {
        let [_, _, _, yy, _, _] = self.by.matrix.as_coeffs();
        *height *= yy;
        Ok(())
    }

    fn vert_origin(&mut self, _origin: &mut f64) -> Result<(), Infallible> {
        Ok(())
    }

    fn node(&mut self, _at: NodeAt, x: &mut f64, y: &mut f64) -> Result<(), Infallible> {
        self.point(x, y);
        Ok(())
    }

    fn curve(&mut self, _at: NodeAt, curve: &mut HoiCurve) -> Result<(), Infallible> {
        if let Some((x, y)) = curve.position_mut() {
            self.point(x, y);
        }
        if self.by.matrix.determinant() < 0.0 {
            curve.mirror();
        }
        Ok(())
    }

    /// ufo2ft knows no strokes; they keep their weight, as the editor's transformations leave it.
    fn node_widths(&mut self, _at: NodeAt, _widths: &mut [f64; 2]) -> Result<(), Infallible> {
        Ok(())
    }

    fn component(&mut self, _at: PartAt, base: &str, placement: &mut Transform) -> Result<(), Infallible> {
        let before = placement.affine();
        let after = self.by.component(before, self.inside.contains(base));
        if after != before {
            *placement = Transform::Matrix(after.as_coeffs());
        }
        Ok(())
    }

    /// No outline: an export leaves images and unread shapes out.
    fn image(&mut self, _side: LayerSide, _shape: Option<usize>, _placement: &mut Transform) -> Result<(), Infallible> {
        Ok(())
    }

    fn raw(&mut self, _at: PartAt, _shape: &mut RawShape) -> Result<(), Infallible> {
        Ok(())
    }

    fn stroke(&mut self, _at: PartAt, _size: &mut f64) -> Result<(), Infallible> {
        Ok(())
    }

    /// Turned with the glyph, whose paths are all transformed.
    fn nib(&mut self, _at: PartAt, angle: &mut f64) -> Result<(), Infallible> {
        *angle = nib::turned(*angle, self.by.matrix);
        Ok(())
    }

    fn shadow(&mut self, _at: PartAt, _blur: &mut f64, _offset: &mut [f64; 2]) -> Result<(), Infallible> {
        Ok(())
    }

    fn anchor(&mut self, _at: PartAt, x: &mut f64, y: &mut f64) -> Result<(), Infallible> {
        self.point(x, y);
        Ok(())
    }

    /// Guides and annotations are no part of a font.
    fn guide(&mut self, _at: PartAt, _guide: &mut Guide) -> Result<(), Infallible> {
        Ok(())
    }

    fn hint(&mut self, _at: PartAt, hint: &mut Hint) -> Result<bool, Infallible> {
        map_cap_place(hint, |v| Ok::<f64, Infallible>(v * self.by.matrix.determinant().abs().sqrt()))?;
        hint_place::map(hint, self.by.matrix, Ok)
    }

    fn annotation(&mut self, _at: PartAt, _note: NoteMut<'_>) -> Result<(), Infallible> {
        Ok(())
    }
}

/// A `dottedCircle` entry: how the circle is drawn when the font has none.
#[derive(Clone, Copy)]
struct Circle {
    /// The space above and below, from the baseline and the x-height.
    margin: f64,
    sidebearing: f64,
    dots: f64,
}

impl Circle {
    fn read(entry: &FilterEntry) -> Result<Self, String> {
        let [margin, sidebearing, dots] = numbers(entry, [("margin", 80.0), ("sidebearing", 160.0), ("dots", 12.0)])?;
        if !(1.0..=MAX_DOTS).contains(&dots) || dots.fract() != 0.0 {
            return Err(format!("its dots is {dots}, not a whole number from 1 to {MAX_DOTS}"));
        }
        if margin.abs() > MAX_COORDINATE || sidebearing.abs() > MAX_COORDINATE {
            return Err("its margin or sidebearing is out of range".into());
        }
        Ok(Self { margin, sidebearing, dots })
    }

    /// Gives `out` a dotted circle, drawn on every master when `source` has none, with an anchor for
    /// every kind of mark. `source` is the font before any filter: the anchors are averaged there.
    /// A dotted circle that does not export is left alone.
    fn run(self, source: &Font, out: &mut Font, warnings: &mut Vec<String>) -> Result<(), CompileError> {
        let name = match source.glyphs.iter().find(|g| g.unicodes.contains(&CIRCLE)) {
            Some(g) if !g.export => return Ok(()),
            Some(g) => g.name.clone(),
            None if source.glyph(CIRCLE_NAME).is_some() => {
                warn(warnings, format!("no dotted circle was drawn: `{CIRCLE_NAME}` is in the font without the code point U+25CC"));
                return Ok(());
            }
            None => {
                let mut drawn = Vec::with_capacity(source.masters.len());
                for m in source.masters.iter() {
                    let Some(layer) = self.draw(metrics(source, &m.id)?.x_height) else {
                        warn(warnings, "no dotted circle was drawn: its margins leave no room below the x-height".into());
                        return Ok(());
                    };
                    drawn.push((m.id.as_str(), layer));
                }
                out.add_glyph(CIRCLE_NAME, vec![CIRCLE], 0.0)?;
                let mut glyph = out.glyph_mut(CIRCLE_NAME)?;
                for (master, (shapes, width)) in drawn {
                    if let Some(layer) = glyph.layer_mut(master) {
                        (layer.shapes, layer.width) = (shapes, width);
                    }
                }
                CIRCLE_NAME.to_string()
            }
        };
        let mut budget = MAX_EXPANDED_ELEMENTS;
        let mut added = false;
        for m in source.masters.iter() {
            let wanted = average_anchors(source, &m.id, &mut budget, warnings)?;
            let mut glyph = out.glyph_mut(&name)?;
            let Some(layer) = glyph.layer_mut(&m.id) else { continue };
            for (anchor, x_share, y) in wanted {
                if !layer.anchors.iter().any(|a| a.name == anchor) {
                    layer.anchors.push(Anchor::new(anchor, ot_round(layer.width * x_share), ot_round(y)));
                    added = true;
                }
            }
        }
        if added {
            make_base(source, out, &name, warnings)?;
        }
        Ok(())
    }

    /// The dots, spread over the circle, and the advance; `None` when the margins leave no room.
    fn draw(self, x_height: f64) -> Option<(Vec<Shape>, f64)> {
        let big = (x_height - 2.0 * self.margin) / 2.0;
        if !(big.is_finite() && big > 0.0) {
            return None;
        }
        let little = big / 6.0;
        let (middle_x, middle_y) = (self.sidebearing + big, x_height / 2.0);
        let step = std::f64::consts::TAU / self.dots;
        // `dots` is a whole number from 1 to [`MAX_DOTS`].
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let count = self.dots as usize;
        let shapes = std::iter::successors(Some(0.0_f64), |t| Some(t + 1.0)).take(count).map(|t| {
            let angle = t * step;
            dot(Point::new(middle_x + big * angle.cos(), middle_y + big * angle.sin()), little)
        });
        // The first dot is the rightmost one.
        Some((shapes.collect(), middle_x + big + little + self.sidebearing))
    }
}

/// A filled circle.
fn dot(center: Point, radius: f64) -> Shape {
    let handle = radius * CIRCULAR_SUPERNESS;
    let at = |dx: f64, dy: f64, kind: NodeKind| Node { smooth: kind != NodeKind::OffCurve, ..Node::new(center.x + dx, center.y + dy, kind) };
    let (on, off) = (NodeKind::Curve, NodeKind::OffCurve);
    Shape::Path(Path::new(
        true,
        vec![
            at(-radius, 0.0, on),
            at(-radius, handle, off),
            at(-handle, radius, off),
            at(0.0, radius, on),
            at(handle, radius, off),
            at(radius, handle, off),
            at(radius, 0.0, on),
            at(radius, -handle, off),
            at(handle, -radius, off),
            at(0.0, -radius, on),
            at(-handle, -radius, off),
            at(-radius, -handle, off),
        ],
    ))
}

/// Each anchor of `master` that a mark attaches to (`top` for a mark's `_top`), in glyph order:
/// its name, its average x as a share of the glyph's outline width (its advance, for a glyph
/// without an outline), and its average y. `budget` is how many path elements may still be drawn
/// to measure outlines; past it every glyph counts with its advance.
fn average_anchors(font: &Font, master: &str, budget: &mut usize, warnings: &mut Vec<String>) -> Result<Vec<(String, f64, f64)>, CompileError> {
    let mut marks: HashSet<&str> = HashSet::new();
    let mut index: HashMap<&str, usize> = HashMap::new();
    let mut sums: Vec<(&str, f64, f64, f64)> = Vec::new();
    for g in font.glyphs.iter() {
        let Some(layer) = g.layer(master) else { continue };
        marks.extend(layer.anchors.iter().filter_map(|a| a.name.strip_prefix('_')));
        if layer.anchors.iter().all(|a| a.name.starts_with('_')) {
            continue;
        }
        crate::check_stop()?;
        let width = outline_width(font, layer, budget, warnings).unwrap_or(layer.width);
        if width == 0.0 || !width.is_finite() {
            continue;
        }
        for a in layer.anchors.iter().filter(|a| !a.name.starts_with('_')) {
            let i = *index.entry(a.name.as_str()).or_insert_with(|| {
                sums.push((a.name.as_str(), 0.0, 0.0, 0.0));
                sums.len().saturating_sub(1)
            });
            if let Some((_, x, y, count)) = sums.get_mut(i) {
                (*x, *y, *count) = (*x + a.x / width, *y + a.y, *count + 1.0);
            }
        }
    }
    Ok(sums.into_iter().filter(|(name, ..)| marks.contains(name)).map(|(name, x, y, count)| (name.to_string(), x / count, y / count)).collect())
}

/// The width of the outline of `layer`, components included; `None` for one without an outline.
fn outline_width(font: &Font, layer: &Layer, budget: &mut usize, warnings: &mut Vec<String>) -> Option<f64> {
    if *budget == 0 {
        return None;
    }
    let contours = crate::drawing::layer_outline(font, layer);
    *budget = budget.saturating_sub(contours.as_ref().map_or(MAX_OUTLINE_ELEMENTS, |list| list.iter().map(|c| c.elements().len()).sum()));
    if *budget == 0 {
        warn(warnings, "the dotted circle's anchors were placed by advances: the font's outlines are too large to measure".into());
    }
    contours.ok()?.iter().filter(|c| !c.elements().is_empty()).map(BezPath::bounding_box).reduce(|a, b| a.union(b)).map(|b| b.width())
}

/// Classes `name` as a base in a UFO that states glyph classes, so that marks attach to it.
fn make_base(source: &Font, out: &mut Font, name: &str, warnings: &mut Vec<String>) -> Result<(), CompileError> {
    let mut code = source.features.prefixes.iter().chain(&source.features.features).filter(|s| !s.disabled);
    if code.any(|s| s.code.contains("GlyphClassDef") && !s.code.contains(name)) {
        warn(warnings, format!("the feature code states the GDEF glyph classes without `{name}`: add it to the base glyphs there"));
    }
    let mapped = source.masters.iter().any(|m| ufo_classes::kept_map(&m.extra).is_some());
    if !is_ufo_family(source.source.format) || !(mapped || source.glyphs.iter().any(|g| g.info.opentype_category.is_some())) {
        return Ok(());
    }
    out.glyph_mut(name)?.info.opentype_category = Some("base".into());
    if mapped {
        for m in Arc::make_mut(&mut out.masters).iter_mut() {
            let Some(mut map) = ufo_classes::kept_map(&m.extra).cloned() else { continue };
            let Some(mut lib) = m.extra.get(Family::Ufo, UFO_LIB).and_then(Value::as_dict).cloned() else { continue };
            map.insert(name, Value::String("base".into()));
            lib.insert(ufo_classes::OPENTYPE_CATEGORIES, Value::Dict(map));
            m.extra.insert(Family::Ufo, UFO_LIB, Value::Dict(lib));
        }
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum OutlineStep {
    Sort,
    Reverse,
}

/// The `sortContours` and `reverseContourDirection` entries of a filter list that run before
/// components are drawn in (`pre`), or those that run on the final contours.
#[derive(Clone, Debug, Default)]
pub(crate) struct OutlineFilters(Vec<(OutlineStep, Scope)>);

impl OutlineFilters {
    pub(crate) fn of(font: Option<&Font>, master: &str, pre: bool) -> Self {
        let Some(setting) = font.and_then(|f| filter_setting(f, master)) else { return Self::default() };
        let wanted = |key: &str, namespace: Option<&Value>| matches!(key, SORT_CONTOURS | REVERSE_DIRECTION) && in_ufo2ft(key, namespace);
        // [`report`] says what is wrong with these entries' glyph lists.
        let entries = filter_entries(setting, &wanted, &mut Vec::new());
        let step = |key: &str| if key == SORT_CONTOURS { OutlineStep::Sort } else { OutlineStep::Reverse };
        Self(entries.into_iter().filter(|e| e.pre == pre).map(|e| (step(&e.key), e.scope)).collect())
    }

    fn sorts(&self, name: &str) -> bool {
        self.0.iter().any(|(step, scope)| *step == OutlineStep::Sort && scope.contains(name))
    }

    /// Runs the filters on the contours of the glyph `name`, given at each of its sources. The
    /// sources of a variable font are sorted alike, in the order of the first.
    pub(crate) fn run(&self, name: &str, sources: &mut [Vec<BezPath>]) {
        self.run_ordered(name, sources, None);
    }

    fn run_ordered(&self, name: &str, sources: &mut [Vec<BezPath>], order: Option<&[usize]>) {
        for (step, _) in self.0.iter().filter(|(_, scope)| scope.contains(name)) {
            match step {
                OutlineStep::Reverse => sources.iter_mut().flatten().for_each(|c| *c = c.reverse_subpaths()),
                OutlineStep::Sort => {
                    let Some(first) = sources.first() else { return };
                    let order = order.map_or_else(|| sorted_order(first), <[usize]>::to_vec);
                    for list in sources.iter_mut().filter(|list| list.len() == order.len()) {
                        let mut slots: Vec<Option<BezPath>> = std::mem::take(list).into_iter().map(Some).collect();
                        list.extend(order.iter().filter_map(|&i| slots.get_mut(i)?.take()));
                    }
                }
            }
        }
    }

    /// Runs the filters on the own contours of each of `glyphs`. `orders` holds the order of the
    /// contours of the glyphs to sort, for a master of a variable font ([`contour_orders`]).
    pub(crate) fn run_on_glyphs(&self, glyphs: &mut [ResolvedGlyph], orders: Option<&HashMap<String, Vec<usize>>>, warnings: &mut Vec<String>) {
        if self.0.is_empty() {
            return;
        }
        for g in glyphs.iter_mut().filter(|g| !g.contours.is_empty()) {
            if !g.components.is_empty() && self.sorts(&g.name) {
                warn(warnings, format!("glyph `{}` has components, which the sortContours filter does not sort", g.name));
            }
            let order = orders.and_then(|o| o.get(&g.name)).map(Vec::as_slice);
            self.run_ordered(&g.name, std::slice::from_mut(&mut g.contours), order);
        }
    }
}

/// The order `sortContours` gives the own contours of each glyph it reaches at the master `origin`
/// of `font` before components are drawn in, which the other masters of a variable font take over;
/// `None` when no such entry is listed.
pub(crate) fn contour_orders(font: &Font, origin: &str) -> Result<Option<HashMap<String, Vec<usize>>>, CompileError> {
    let filters = OutlineFilters::of(Some(font), origin, true);
    if !filters.0.iter().any(|(step, _)| *step == OutlineStep::Sort) {
        return Ok(None);
    }
    let resolved = crate::drawing::resolve(font, &Target::Master(origin.to_string()))?;
    Ok(Some(resolved.glyphs.iter().filter(|g| filters.sorts(&g.name)).map(|g| (g.name.clone(), sorted_order(&g.contours))).collect()))
}

/// The indices of `contours` by the box of their points, control points included: left edge first,
/// then bottom, right and top. Contours with the same box keep their order.
fn sorted_order(contours: &[BezPath]) -> Vec<usize> {
    let mut keys: Vec<(usize, [f64; 4])> = contours.iter().map(control_box).enumerate().collect();
    keys.sort_by(|(_, a), (_, b)| a.iter().zip(b).map(|(x, y)| x.total_cmp(y)).find(|o| o.is_ne()).unwrap_or(std::cmp::Ordering::Equal));
    keys.into_iter().map(|(i, _)| i).collect()
}

/// Left, bottom, right and top of the points of `contour`; an empty one comes before all others.
fn control_box(contour: &BezPath) -> [f64; 4] {
    let mut points = crate::outline::points(contour);
    let Some(first) = points.next() else { return [f64::NEG_INFINITY; 4] };
    let found = points.fold([first.x, first.y, first.x, first.y], |[l, b, r, t], p| [l.min(p.x), b.min(p.y), r.max(p.x), t.max(p.y)]);
    // −0 and 0 are the same edge.
    found.map(|v| v + 0.0)
}

#[cfg(test)]
#[path = "source_filters_tests.rs"]
mod tests;
