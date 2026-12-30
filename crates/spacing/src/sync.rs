//! The out-of-sync scan, its cache, and the order Update Metrics sets metrics in.
//!
//! Scanned layers: master layers and the layers with attributes (intermediate, alternate, colour,
//! smart); backup layers are not. Layers of a master that takes its metrics from another master
//! ([`crate::metrics_source`]) are not scanned either. A key is out of sync when its value differs
//! from the layer's metric rounded half up. A sidebearing key on an empty layer has nothing to
//! compare with and is not listed, nor is a left, right or width key on a layer whose metrics
//! automatic alignment derives ([`crate::aligned`]).

use std::cell::Cell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::{Arc, Weak};

use glyphcraft_components::AnchorCache;
use glyphcraft_components::align::derives_width_cached;
use glyphcraft_components::propagate::PROPAGATE_ANCHORS_PARAM;
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::shown_metrics::italic_entries;
use glyphcraft_model::{Axes, Defs, Font, FontInfo, Glyph, Layer, MAX_COMPONENT_DEPTH, Master, MetricDef, Shape, param_flag};

use crate::aligned::{alignment_off, derived_field, is_derived_field};
use crate::eval::{Collect, Ctx, EvalError, LayerBounds, Read, centres_in_width, effective_key};
use crate::keys::{Body, Key, Scope, parse_stored};
use crate::{Field, LayerAt, Referenced, key_master, reference, round_half_up};

#[derive(Clone, Debug, PartialEq)]
pub enum Problem {
    /// The key gives `value`; the layer's metric is `actual`.
    OutOfSync { value: f64, actual: f64 },
    /// The key names a glyph the font does not have.
    Unlinked { glyph: String },
    /// The key cannot be read or evaluated.
    Error(EvalError),
}

/// One key that needs attention.
#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    pub glyph: String,
    pub layer: String,
    pub field: Field,
    /// Where the key is stored: on the glyph, or on the layer.
    pub scope: Scope,
    /// The key as stored.
    pub key: String,
    pub problem: Problem,
}

fn scanned(ctx: &mut Ctx<'_>, layer: &Layer) -> bool {
    (layer.is_master_layer() || !layer.info.attrs.is_empty()) && ctx.own_metrics(layer)
}

/// One metric a glyph's scan measured on its own layers: (layer index, field, result).
type Measurement = (usize, Field, Result<Option<f64>, EvalError>);
/// The metrics a glyph's scan measured on its own layers.
type Measured = Vec<Measurement>;

/// The own-layer measurements of one glyph's scan: those of an earlier scan that still hold, and
/// those of this one.
struct Own<'p> {
    prior: &'p [Measurement],
    measured: Measured,
}

impl Own<'_> {
    fn none() -> Own<'static> {
        Own { prior: &[], measured: Vec::new() }
    }

    /// The metric of layer `index` of `glyph`, from the earlier scan when it has it.
    fn metric(&mut self, ctx: &mut Ctx<'_>, glyph: &Glyph, layer: &Layer, index: usize, field: Field) -> Result<Option<f64>, EvalError> {
        let result = match self.prior.iter().find(|(i, f, _)| *i == index && *f == field) {
            Some((_, _, r)) => r.clone(),
            None => ctx.metric(glyph, layer, field),
        };
        self.measured.push((index, field, result.clone()));
        result
    }
}

fn scan_into<'a>(ctx: &mut Ctx<'a>, glyph: &'a Glyph, out: &mut Vec<Finding>, own: &mut Own<'_>) {
    for (index, layer) in glyph.layers.iter().enumerate() {
        if !scanned(ctx, layer) {
            continue;
        }
        for field in Field::ALL {
            let Some((scope, text)) = effective_key(glyph, layer, field) else { continue };
            // Alignment sets these metrics and applies their offset keys itself.
            if ctx.derived_field(glyph, layer, field) {
                continue;
            }
            let problem = match check(ctx, own, glyph, (index, layer), field, scope, text) {
                Ok(None) => continue,
                Ok(Some(p)) => p,
                // Nothing to compare with: alignment leaves the components in their place.
                Err(EvalError::NothingToOffset(_)) => continue,
                Err(EvalError::Unlinked(name)) => Problem::Unlinked { glyph: name },
                Err(e) => Problem::Error(e),
            };
            out.push(Finding { glyph: glyph.name.clone(), layer: layer.id.clone(), field, scope, key: text.to_string(), problem });
        }
    }
}

fn check<'a>(
    ctx: &mut Ctx<'a>,
    own: &mut Own<'_>,
    glyph: &'a Glyph,
    (index, layer): (usize, &'a Layer),
    field: Field,
    scope: Scope,
    text: &'a str,
) -> Result<Option<Problem>, EvalError> {
    let key = ctx.parse(text, scope, field)?;
    let value = ctx.value(glyph, layer, field, &key)?;
    let Some(actual) = own.metric(ctx, glyph, layer, index, field)? else { return Ok(None) };
    let tolerance = ctx.sync_tolerance(glyph, layer);
    Ok(((round_half_up(actual) - value).abs() > tolerance).then_some(Problem::OutOfSync { value, actual }))
}

/// Whether the key of `field` on `layer` of `glyph` gives the layer's metric, as the scan judges it: within the layer's
/// tolerance, and always on a field automatic alignment derives, whose offset keys alignment applies itself. `None`
/// without a key, or when the key has no value or the layer no such metric.
pub fn in_sync_with(font: &Font, data: &GlyphData, interp: Option<&dyn LayerAt>, glyph: &Glyph, layer: &Layer, field: Field) -> Option<bool> {
    let (scope, text) = effective_key(glyph, layer, field)?;
    if derived_field(font, data, glyph, layer, field) {
        return Some(true);
    }
    let mut ctx = Ctx::new(font, data).interpolating(interp);
    ctx.metric(glyph, layer, field).ok().flatten()?;
    check(&mut ctx, &mut Own::none(), glyph, (0, layer), field, scope, text).ok().map(|problem| problem.is_none())
}

/// Every key of the font that is out of sync, unlinked or in error, in glyph order. `data` is the document's glyph data.
pub fn scan(font: &Font, data: &GlyphData) -> Vec<Finding> {
    scan_with(font, data, None)
}

/// [`scan`], where keys on intermediate layers read referenced glyphs interpolated by `interp`
/// ([`crate::reference`]).
pub fn scan_with(font: &Font, data: &GlyphData, interp: Option<&dyn LayerAt>) -> Vec<Finding> {
    let mut ctx = Ctx::new(font, data).interpolating(interp);
    let mut out = Vec::new();
    for g in font.glyphs.as_arcs() {
        scan_into(&mut ctx, g, &mut out, &mut Own::none());
    }
    out
}

/// [`scan`] for one glyph.
pub fn scan_glyph(font: &Font, data: &GlyphData, glyph: &Glyph) -> Vec<Finding> {
    scan_glyph_with(font, data, None, glyph)
}

/// [`scan_glyph`] with interpolation, as [`scan_with`].
pub fn scan_glyph_with(font: &Font, data: &GlyphData, interp: Option<&dyn LayerAt>, glyph: &Glyph) -> Vec<Finding> {
    let mut out = Vec::new();
    scan_into(&mut Ctx::new(font, data).interpolating(interp), glyph, &mut out, &mut Own::none());
    out
}

/// The scan's result kept across edits. Copy-on-write keeps the `Arc` of every glyph an edit did
/// not touch, so [`SyncCache::update`] looks only at the glyphs whose `Arc` changed, the glyphs
/// that appeared, and the glyphs whose results read a changed, added or removed glyph name: the
/// glyphs a key reads (and the chains behind them), the glyphs every measured layer shows through
/// components, and every name a key looked up, found or not. A renamed glyph counts as one name
/// removed and one added.
///
/// An edit that only moves points or anchors or sets widths and vertical metrics ([`Edit::Metrics`]) changes
/// no key, chain or component, so of the glyphs that read the edited one only those that read a
/// metric with another value now are scanned again, and what they depend on stays as it was. Any
/// other edit scans every reader again. A glyph scanned again reuses its own measured metrics
/// when neither it nor any glyph its components show changed, and the measured bounds of every
/// layer are kept while its glyph's `Arc` and what it shows stay. A change to the axes, the
/// masters, the metrics or the units per em, or of the font's Disable Automatic Alignment option
/// or `italicAngle` parameters,
/// recomputes everything, and so does other glyph data or a change to whether components pass on their anchors, which
/// decide with the categories of the glyphs what alignment sets; with interpolation ([`SyncCache::update_with`]) so does a change to the
/// font info (where the designspace's parameters live) or to whether it interpolates.
///
/// A key on an intermediate layer that reads a glyph interpolated there reads all of that glyph's
/// layers: an edit to any of them checks the key again.
#[derive(Default)]
pub struct SyncCache {
    /// The font of the last update; the `Weak` keeps its address from being reused.
    font: Weak<Font>,
    axes: Option<Axes>,
    info: Option<Arc<FontInfo>>,
    interpolating: bool,
    masters: Option<Arc<Vec<Master>>>,
    metrics: Option<Defs<MetricDef>>,
    units_per_em: u16,
    /// The font's Disable Automatic Alignment option at the last update.
    alignment_off: bool,
    /// The glyph data of the last update.
    data: Option<GlyphData>,
    entries: HashMap<String, Kept>,
    /// Glyph name → the glyphs whose results read it or looked it up.
    readers: HashMap<String, HashSet<String>>,
    /// The bounds measured on the layers of the glyphs `entries` keeps alive.
    bounds: LayerBounds,
    computed: u64,
}

/// What an edit to a glyph can have changed for the keys that read it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Edit {
    /// Widths and vertical metrics, and with `outline` the paths of layers without components.
    Metrics { outline: bool },
    /// Anything: keys, layers, components, smart-glyph settings.
    Any,
}

/// Whether components pass on their anchors by the font's parameter for it.
fn passes_anchors_on(info: &FontInfo) -> bool {
    info.params.get(PROPAGATE_ANCHORS_PARAM).and_then(param_flag).unwrap_or(true)
}

fn edit(old: &Glyph, new: &Glyph) -> Edit {
    let mut outline = false;
    // What a glyph is decides whether alignment sets the metrics of those that show it.
    let is = |g: &Glyph| (g.info.category.clone(), g.info.sub_category.clone(), g.unicodes.clone());
    if old.layers.len() != new.layers.len()
        || old.info.metrics_keys != new.info.metrics_keys
        || old.info.parts != new.info.parts
        || is(old) != is(new)
    {
        return Edit::Any;
    }
    for (a, b) in old.layers.iter().zip(&new.layers) {
        if a.id != b.id || a.master != b.master || a.info.attrs != b.info.attrs || a.info.metrics_keys != b.info.metrics_keys {
            return Edit::Any;
        }
        // An anchor holds a component by its name, wherever it is.
        if !a.anchors.iter().map(|anchor| &anchor.name).eq(b.anchors.iter().map(|anchor| &anchor.name)) {
            return Edit::Any;
        }
        if a.shapes == b.shapes {
            continue;
        }
        // A component brings other glyphs into the outline and can make alignment set the metrics,
        // as the kinds of shapes of a layer decide.
        if a.shapes.iter().chain(&b.shapes).any(|s| !matches!(s, Shape::Path(_))) {
            return Edit::Any;
        }
        outline = true;
    }
    Edit::Metrics { outline }
}

struct Kept {
    glyph: Arc<Glyph>,
    findings: Vec<Finding>,
    /// The names this glyph's results depend on (see [`SyncCache`]).
    deps: Vec<String>,
    /// The glyphs this glyph's layers show through components, all the way down.
    shows: Vec<String>,
    measured: Measured,
    /// The metrics the keys' values were read from.
    reads: Vec<Read>,
}

impl Kept {
    /// Whether a metric this glyph's results were read from has another value now. `edited` had
    /// edits to their metrics only, `reshaped` of them to their paths too.
    fn read_changed(&self, ctx: &mut Ctx<'_>, edited: &HashSet<String>, reshaped: &HashSet<String>) -> bool {
        self.shows.iter().any(|s| reshaped.contains(s))
            || self.reads.iter().any(|r| (edited.contains(&r.glyph) || (r.composite && !reshaped.is_empty())) && ctx.differs(r))
    }
}

/// The names that parsing `glyph`'s keys looks up (found or not), with the glyph each key names.
/// Every key of every layer is read, so this covers the keys a chain through `glyph` parses.
pub(crate) fn lookups(font: &Font, glyph: &Glyph, out: &mut HashSet<String>) {
    let sets = glyph.layers.iter().map(|l| (Scope::Local, &l.info.metrics_keys)).chain(std::iter::once((Scope::Glyph, &glyph.info.metrics_keys)));
    let asked: Cell<Vec<String>> = Cell::new(Vec::new());
    for (scope, keys) in sets {
        for field in Field::ALL {
            let Some(text) = field.key_in(keys).filter(|t| !t.trim().is_empty()) else { continue };
            let parsed = parse_stored(text, scope, field, |n| {
                let mut v = asked.take();
                v.push(n.to_string());
                asked.set(v);
                font.glyph(n).is_some()
            });
            if let Some(name) = parsed.as_ref().ok().and_then(Key::glyph) {
                out.insert(name.to_string());
            }
            out.extend(asked.take());
        }
    }
}

/// The glyphs `glyph`'s layers show through components (each layer reading its bases' layers of
/// its master), named whether or not they exist. One level deeper than outlines go, and each
/// base once per layer.
fn shows(font: &Font, glyph: &Glyph) -> Vec<String> {
    let mut out: HashSet<String> = HashSet::new();
    for layer in &glyph.layers {
        let mut seen: HashSet<&str> = HashSet::new();
        let mut stack: Vec<(&Layer, usize)> = vec![(layer, 0)];
        while let Some((l, depth)) = stack.pop() {
            for shape in &l.shapes {
                let Shape::Component(c) = shape else { continue };
                if !seen.insert(c.glyph.as_str()) {
                    continue;
                }
                if !out.contains(&c.glyph) {
                    out.insert(c.glyph.clone());
                }
                if depth <= MAX_COMPONENT_DEPTH
                    && let Some(base) = font.glyph(&c.glyph).and_then(|g| g.layer(&layer.master))
                {
                    stack.push((base, depth + 1));
                }
            }
        }
    }
    out.into_iter().collect()
}

impl SyncCache {
    /// Brings the cache up to date with `font`. `data` is the document's glyph data.
    pub fn update(&mut self, font: &Arc<Font>, data: &GlyphData) {
        self.update_with(font, data, None);
    }

    /// [`SyncCache::update`], where keys on intermediate layers read referenced glyphs
    /// interpolated by `interp` ([`crate::reference`]).
    pub fn update_with(&mut self, font: &Arc<Font>, data: &GlyphData, interp: Option<&dyn LayerAt>) {
        let interpolating = interp.is_some();
        let same_data = self.data.as_ref().is_some_and(|d| d.is_same(data));
        if std::ptr::eq(self.font.as_ptr(), Arc::as_ptr(font)) && self.interpolating == interpolating && same_data {
            return;
        }
        let same = self.interpolating == interpolating
            && same_data
            && self.axes.as_ref().is_some_and(|a| a.shares(&font.axes))
            && (!interpolating || self.info.as_ref().is_some_and(|i| Arc::ptr_eq(i, &font.info)))
            // The font's `italicAngle` entries set the angle sidebearings are measured at.
            && self.info.as_ref().is_some_and(|i| Arc::ptr_eq(i, &font.info) || italic_entries(&i.params) == italic_entries(&font.info.params))
            && self.info.as_ref().is_some_and(|i| passes_anchors_on(i) == passes_anchors_on(&font.info))
            && self.masters.as_ref().is_some_and(|m| Arc::ptr_eq(m, &font.masters))
            && self.metrics.as_ref().is_some_and(|m| m.shares(&font.metrics))
            && self.units_per_em == font.units_per_em
            && self.alignment_off == alignment_off(font);
        if !same {
            self.entries.clear();
            self.readers.clear();
            self.bounds.clear();
        }
        // The names whose glyph is new, gone or edited beyond its metrics; those whose metrics
        // alone were edited; and those of them whose paths were.
        let mut touched: HashSet<String> = HashSet::new();
        let mut edited: HashSet<String> = HashSet::new();
        let mut reshaped: HashSet<String> = HashSet::new();
        let mut matched = 0usize;
        for g in font.glyphs.as_arcs() {
            match self.entries.get(&g.name) {
                Some(k) => {
                    matched += 1;
                    if Arc::ptr_eq(&k.glyph, g) {
                        continue;
                    }
                    self.bounds.forget(&k.glyph);
                    match edit(&k.glyph, g) {
                        Edit::Any => {
                            touched.insert(g.name.clone());
                        }
                        Edit::Metrics { outline } => {
                            edited.insert(g.name.clone());
                            if outline {
                                reshaped.insert(g.name.clone());
                            }
                        }
                    }
                }
                None => {
                    touched.insert(g.name.clone());
                }
            }
        }
        let mut dirty = touched.clone();
        if matched != self.entries.len() {
            let gone: Vec<String> = self.entries.keys().filter(|n| font.glyph(n).is_none()).cloned().collect();
            for name in gone {
                if let Some(old) = self.entries.remove(&name) {
                    self.bounds.forget(&old.glyph);
                    self.unlink(&name, &old.deps);
                }
                touched.insert(name);
            }
        }
        for name in &touched {
            if let Some(readers) = self.readers.get(name) {
                dirty.extend(readers.iter().cloned());
            }
        }
        if !touched.is_empty() || !reshaped.is_empty() {
            self.bounds.forget_composites();
        }
        let mut ctx = Ctx::with_bounds(font, data, std::mem::take(&mut self.bounds)).interpolating(interp);
        // The glyphs whose findings change without what they depend on changing. A glyph that
        // measured nothing of its own has no such record and is scanned as a new one is.
        let mut again: HashSet<String> = HashSet::new();
        for name in &edited {
            for reader in std::iter::once(name).chain(self.readers.get(name).into_iter().flatten()) {
                if dirty.contains(reader) || again.contains(reader) {
                    continue;
                }
                let Some(k) = self.entries.get(reader) else { continue };
                if reader != name && !edited.contains(reader) && !k.read_changed(&mut ctx, &edited, &reshaped) {
                    continue;
                }
                if k.measured.is_empty() {
                    dirty.insert(reader.clone());
                } else {
                    again.insert(reader.clone());
                }
            }
        }
        for g in font.glyphs.as_arcs().iter().filter(|g| again.contains(&g.name)) {
            let Some(k) = self.entries.get_mut(&g.name) else { continue };
            let reuse = Arc::ptr_eq(&k.glyph, g) && !k.shows.iter().any(|s| reshaped.contains(s));
            let prior = std::mem::take(&mut k.measured);
            ctx.start(Collect::Reads);
            let mut own = Own { prior: if reuse { prior.as_slice() } else { &[] }, measured: Vec::new() };
            k.findings.clear();
            scan_into(&mut ctx, g, &mut k.findings, &mut own);
            k.measured = own.measured;
            k.reads = std::mem::take(&mut ctx.reads);
            k.glyph = g.clone();
            self.computed = self.computed.saturating_add(1);
        }
        let mut looked_up: HashMap<String, HashSet<String>> = HashMap::new();
        for g in font.glyphs.as_arcs().iter().filter(|g| dirty.contains(&g.name)) {
            let old = self.entries.remove(&g.name);
            let shows_changed = |k: &Kept| k.shows.iter().any(|s| touched.contains(s) || reshaped.contains(s));
            let prior = match &old {
                Some(k) if Arc::ptr_eq(&k.glyph, g) && !shows_changed(k) => k.measured.as_slice(),
                _ => &[],
            };
            ctx.start(Collect::ReadsAndNames);
            let mut own = Own { prior, measured: Vec::new() };
            let mut findings = Vec::new();
            scan_into(&mut ctx, g, &mut findings, &mut own);
            let measured = own.measured;
            let reads = std::mem::take(&mut ctx.reads);
            let mut names: HashSet<String> = std::mem::take(&mut ctx.deps);
            // A reused measurement read the glyph and what it shows without telling `ctx`.
            let shown = if measured.is_empty() { Vec::new() } else { shows(font, g) };
            if !measured.is_empty() {
                names.insert(g.name.clone());
                names.extend(shown.iter().cloned());
            }
            let mut read: Vec<String> = names.iter().cloned().collect();
            read.push(g.name.clone());
            for r in &read {
                let Some(rg) = font.glyph(r) else { continue };
                let found = looked_up.entry(r.clone()).or_insert_with(|| {
                    let mut out = HashSet::new();
                    lookups(font, rg, &mut out);
                    out
                });
                names.extend(found.iter().cloned());
            }
            if let Some(old) = &old {
                self.unlink(&g.name, &old.deps);
            }
            let deps: Vec<String> = names.into_iter().collect();
            for d in &deps {
                self.readers.entry(d.clone()).or_default().insert(g.name.clone());
            }
            self.entries.insert(g.name.clone(), Kept { glyph: g.clone(), findings, deps, shows: shown, measured, reads });
            self.computed = self.computed.saturating_add(1);
        }
        self.bounds = ctx.bounds;
        self.axes = Some(font.axes.clone());
        self.info = Some(font.info.clone());
        self.interpolating = interpolating;
        self.masters = Some(font.masters.clone());
        self.metrics = Some(font.metrics.clone());
        self.units_per_em = font.units_per_em;
        self.alignment_off = alignment_off(font);
        self.data = Some(data.clone());
        self.font = Arc::downgrade(font);
    }

    /// Takes `reader` off the reader lists of `deps`.
    fn unlink(&mut self, reader: &str, deps: &[String]) {
        for d in deps {
            if let Some(r) = self.readers.get_mut(d) {
                r.remove(reader);
                if r.is_empty() {
                    self.readers.remove(d);
                }
            }
        }
    }

    /// The findings of one glyph as of the last update.
    pub fn glyph(&self, name: &str) -> &[Finding] {
        self.entries.get(name).map_or(&[], |k| k.findings.as_slice())
    }

    /// Every finding as of the last update, in `font`'s glyph order.
    pub fn all<'a>(&'a self, font: &'a Font) -> impl Iterator<Item = &'a Finding> + 'a {
        font.glyphs.as_arcs().iter().flat_map(move |g| self.glyph(&g.name).iter())
    }

    /// Every finding as of the last update, in no order, without a look at the font.
    pub fn findings(&self) -> impl Iterator<Item = &Finding> {
        self.entries.values().flat_map(|k| &k.findings)
    }

    /// How many glyphs were scanned since the cache was made.
    pub fn computed(&self) -> u64 {
        self.computed
    }
}

/// One metric of one layer.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Slot {
    pub glyph: String,
    pub layer: String,
    pub field: Field,
}

/// The fields whose update changes `field` as measured: setting the left sidebearing moves the
/// outline and keeps the right one (the width follows); setting the right sidebearing or the
/// width moves the right edge. Vertically, setting the top sidebearing moves the vertical origin
/// and keeps the bottom edge (the vertical width follows); setting the bottom sidebearing or the
/// vertical width moves the bottom edge; setting the vertical origin moves the whole box. A key that
/// centres the outline in a fixed width ([`centres_in_width`]) changes both sidebearings instead and
/// leaves the width; [`order`] adds that.
fn writers(field: Field) -> &'static [Field] {
    match field {
        Field::Left => &[Field::Left],
        Field::Right => &[Field::Right, Field::Width],
        Field::Width => &[Field::Left, Field::Right, Field::Width],
        Field::Top => &[Field::Top, Field::VertOrigin],
        Field::Bottom => &[Field::Bottom, Field::VertWidth, Field::VertOrigin],
        Field::VertWidth => &[Field::Top, Field::Bottom, Field::VertWidth],
        Field::VertOrigin => &[Field::Top, Field::VertOrigin],
    }
}

/// `slots` ordered so that a metric comes after the metrics in `slots` its key reads, a
/// composite's sidebearings (its own, and the ones a key reads) come after the left sidebearings of
/// the glyphs its components show and the right ones that centre (updating those moves their
/// outlines, and so the composite's), a key that centres the outline in the width comes after the
/// width,
/// and a metric comes after the ones of its own layer that would change it again (the width after
/// the left sidebearing), so that Update Metrics settles a chain in one run. Otherwise the given
/// order is kept; slots in a cycle come last, in the given order. A slot given twice appears once.
pub fn update_order(font: &Font, data: &GlyphData, slots: &[Slot]) -> Vec<Slot> {
    update_order_with(font, data, slots, None)
}

/// [`update_order`], where a key on an intermediate layer that reads a glyph interpolated by
/// `interp` comes after the metrics in `slots` of every layer of that glyph.
pub fn update_order_with(font: &Font, data: &GlyphData, slots: &[Slot], interp: Option<&dyn LayerAt>) -> Vec<Slot> {
    order(font, data, slots, interp, false).concat()
}

/// [`update_order_with`] in batches, for a caller that aligns the composites again between them. A slot whose key reads
/// a layer automatic alignment derives ([`crate::aligned`]) is in a batch after the ones that set the sidebearings and
/// the width of the glyphs that layer shows, so it reads what alignment makes of them. Slots that need no alignment come
/// in the earliest batch they can, which keeps the batches as few as the longest chain of such reads.
pub fn update_batches_with(font: &Font, data: &GlyphData, slots: &[Slot], interp: Option<&dyn LayerAt>) -> Vec<Vec<Slot>> {
    order(font, data, slots, interp, true)
}

/// The batches of [`update_batches_with`]; one, in the order of [`update_order_with`], without `aligns`.
fn order(font: &Font, data: &GlyphData, slots: &[Slot], interp: Option<&dyn LayerAt>, aligns: bool) -> Vec<Vec<Slot>> {
    let mut index: HashMap<(&str, &str, Field), usize> = HashMap::new();
    let mut unique: Vec<&Slot> = Vec::new();
    for s in slots {
        if let std::collections::hash_map::Entry::Vacant(e) = index.entry((s.glyph.as_str(), s.layer.as_str(), s.field)) {
            e.insert(unique.len());
            unique.push(s);
        }
    }
    let mut after: Vec<Vec<usize>> = vec![Vec::new(); unique.len()];
    // The slots that centre the outline in a fixed width, and per layer the ones that move its outline sideways.
    let centres: Vec<bool> = unique
        .iter()
        .map(|s| {
            let Some(g) = font.glyph(&s.glyph) else { return false };
            g.layers.iter().find(|l| l.id == s.layer).is_some_and(|l| centres_in_width(font, g, l, s.field))
        })
        .collect();
    let is_centring = |i: usize| centres.get(i).copied().unwrap_or(false);
    let mut movers: HashMap<(&str, &str), Vec<usize>> = HashMap::new();
    for (i, s) in unique.iter().enumerate() {
        if s.field == Field::Left || (s.field == Field::Right && is_centring(i)) {
            movers.entry((s.glyph.as_str(), s.layer.as_str())).or_default().push(i);
        }
    }
    let mut waiting: Vec<usize> = vec![0; unique.len()];
    let mut shown: HashMap<(&str, &str), Vec<usize>> = HashMap::new();
    let mut derived: HashMap<(&str, &str), Vec<usize>> = HashMap::new();
    // The slots that read what alignment sets.
    let mut reads_aligned = vec![false; unique.len()];
    let mut anchors = AnchorCache::new(data);
    for (i, s) in unique.iter().enumerate() {
        let Some((r, layers, f)) = reads(font, s, interp.is_some()) else { continue };
        for rl in layers {
            if aligns && is_derived_field(f) && derives_width_cached(font, r, rl, &mut anchors) {
                if let Some(aligned) = reads_aligned.get_mut(i) {
                    *aligned = true;
                }
                let deps = derived.entry((r.name.as_str(), rl.id.as_str())).or_insert_with(|| base_slots(font, rl, &index));
                for &j in deps.iter() {
                    wait_for(&mut after, &mut waiting, i, j);
                }
            }
            for w in writers(f) {
                if let Some(&j) = index.get(&(r.name.as_str(), rl.id.as_str(), *w)) {
                    wait_for(&mut after, &mut waiting, i, j);
                }
            }
            // Centring sets both sidebearings.
            for side in [f, f.opposite()].into_iter().filter(|side| side.is_sidebearing()) {
                if let Some(&j) = index.get(&(r.name.as_str(), rl.id.as_str(), side))
                    && is_centring(j)
                {
                    wait_for(&mut after, &mut waiting, i, j);
                }
            }
            if matches!(f, Field::Left | Field::Right) {
                let deps = shown.entry((r.name.as_str(), rl.id.as_str())).or_insert_with(|| component_slots(font, rl, &movers));
                for &j in deps.iter() {
                    wait_for(&mut after, &mut waiting, i, j);
                }
            }
        }
    }
    for (i, s) in unique.iter().enumerate() {
        if !matches!(s.field, Field::Left | Field::Right) {
            continue;
        }
        let Some(layer) = font.glyph(&s.glyph).and_then(|g| g.layers.iter().find(|l| l.id == s.layer)) else { continue };
        let deps = shown.entry((s.glyph.as_str(), s.layer.as_str())).or_insert_with(|| component_slots(font, layer, &movers));
        for &j in deps.iter() {
            wait_for(&mut after, &mut waiting, i, j);
        }
    }
    // On one layer, a metric waits for the ones whose update changes it while its own leaves them
    // alone. Two that change each other (the right sidebearing and the width) keep the given order,
    // and so does a metric the other one's key reads.
    for (i, s) in unique.iter().enumerate() {
        // Centring waits for the width; the width does not wait for it.
        if is_centring(i)
            && let Some(&j) = s.field.width_field().and_then(|w| index.get(&(s.glyph.as_str(), s.layer.as_str(), w)))
        {
            wait_for(&mut after, &mut waiting, i, j);
        }
        for w in writers(s.field) {
            if *w == s.field || writers(*w).contains(&s.field) {
                continue;
            }
            let Some(&j) = index.get(&(s.glyph.as_str(), s.layer.as_str(), *w)) else { continue };
            if !after.get(i).is_some_and(|waits| waits.contains(&j)) {
                wait_for(&mut after, &mut waiting, i, j);
            }
        }
    }
    let is_held = |i: usize| reads_aligned.get(i).copied().unwrap_or(false);
    // `held` slots wait for the next batch.
    let (mut held, mut ready): (BTreeSet<usize>, BTreeSet<usize>) =
        waiting.iter().enumerate().filter(|(_, n)| **n == 0).map(|(i, _)| i).partition(|i| is_held(*i));
    let mut done = vec![false; unique.len()];
    let mut out = Vec::new();
    while !ready.is_empty() || !held.is_empty() {
        let mut batch = Vec::new();
        while let Some(i) = ready.pop_first() {
            if let Some(d) = done.get_mut(i) {
                *d = true;
            }
            if let Some(s) = unique.get(i) {
                batch.push((*s).clone());
            }
            for &k in after.get(i).map_or(&[][..], Vec::as_slice) {
                if let Some(n) = waiting.get_mut(k) {
                    *n = n.saturating_sub(1);
                    if *n == 0 {
                        let next = if is_held(k) { &mut held } else { &mut ready };
                        next.insert(k);
                    }
                }
            }
        }
        if !batch.is_empty() {
            out.push(batch);
        }
        ready = std::mem::take(&mut held);
    }
    let cyclic: Vec<Slot> = unique.iter().enumerate().filter(|(i, _)| !done.get(*i).copied().unwrap_or(true)).map(|(_, s)| (*s).clone()).collect();
    if !cyclic.is_empty() {
        out.push(cyclic);
    }
    out
}

/// The slots in `index` that set the left or right sidebearing or the width of a glyph `layer` shows through components,
/// at any depth up to [`MAX_COMPONENT_DEPTH`]; each base layer is visited once.
fn base_slots(font: &Font, layer: &Layer, index: &HashMap<(&str, &str, Field), usize>) -> Vec<usize> {
    let mut out = Vec::new();
    let master = layer.master.as_str();
    let mut seen: HashSet<&str> = HashSet::new();
    let mut stack: Vec<(&Layer, usize)> = vec![(layer, 0)];
    while let Some((l, depth)) = stack.pop() {
        for shape in &l.shapes {
            let Shape::Component(c) = shape else { continue };
            let Some(base) = font.glyph(&c.glyph) else { continue };
            let Some(bl) = base.layer(master) else { continue };
            if !seen.insert(base.name.as_str()) {
                continue;
            }
            out.extend(
                [Field::Left, Field::Right, Field::Width].iter().filter_map(|f| index.get(&(base.name.as_str(), bl.id.as_str(), *f))).copied(),
            );
            if depth < MAX_COMPONENT_DEPTH {
                stack.push((bl, depth + 1));
            }
        }
    }
    out
}

/// Makes slot `i` wait for slot `j`.
fn wait_for(after: &mut [Vec<usize>], waiting: &mut [usize], i: usize, j: usize) {
    if i != j
        && let (Some(list), Some(n)) = (after.get_mut(j), waiting.get_mut(i))
    {
        list.push(i);
        *n += 1;
    }
}

/// The slots of `movers`, which move the outline of their layer sideways, for the glyphs `layer` shows through
/// components. The walk stops at a base glyph that has such a slot (that slot waits for what lies below it)
/// and at [`MAX_COMPONENT_DEPTH`]; each base layer is visited once.
fn component_slots(font: &Font, layer: &Layer, movers: &HashMap<(&str, &str), Vec<usize>>) -> Vec<usize> {
    let mut out = Vec::new();
    let master = layer.master.as_str();
    let mut seen: HashSet<&str> = HashSet::new();
    let mut stack: Vec<(&Layer, usize)> = vec![(layer, 0)];
    while let Some((l, depth)) = stack.pop() {
        for shape in &l.shapes {
            let Shape::Component(c) = shape else { continue };
            let Some(base) = font.glyph(&c.glyph) else { continue };
            let Some(bl) = base.layer(master) else { continue };
            if !seen.insert(base.name.as_str()) {
                continue;
            }
            match movers.get(&(base.name.as_str(), bl.id.as_str())) {
                Some(list) => out.extend(list),
                None if depth < MAX_COMPONENT_DEPTH => stack.push((bl, depth + 1)),
                None => {}
            }
        }
    }
    out
}

/// The glyph, layers and field a slot's key reads: every layer of the glyph when it reads the
/// glyph interpolated.
fn reads<'a>(font: &'a Font, s: &Slot, interpolating: bool) -> Option<(&'a Glyph, Vec<&'a Layer>, Field)> {
    let g = font.glyph(&s.glyph)?;
    let l = g.layers.iter().find(|l| l.id == s.layer)?;
    let (scope, text) = effective_key(g, l, s.field)?;
    let key = parse_stored(text, scope, s.field, |n| font.glyph(n).is_some()).ok()?;
    match &key.body {
        Body::SelfMirror => Some((g, vec![l], s.field.opposite())),
        Body::Name { name, mirrored, .. } => {
            let r = font.glyph(name)?;
            let target = match &key.master {
                Some(m) => Referenced::Layer(r.layer(&key_master(font, m)?.id)?),
                None => reference(font, r, l, interpolating)?,
            };
            let layers = match target {
                Referenced::Layer(rl) => vec![rl],
                Referenced::At(_) => r.layers.iter().collect(),
            };
            Some((r, layers, if *mirrored { s.field.opposite() } else { s.field }))
        }
        Body::Constant(_) | Body::Signed(_) => None,
    }
}
