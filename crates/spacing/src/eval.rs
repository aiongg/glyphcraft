//! Evaluating metrics keys.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_components::AnchorCache;
use glyphcraft_components::align::{asks_for_width, derives_width_cached};
use glyphcraft_geom::Rect;
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Font, Glyph, Layer, MAX_COMPONENT_DEPTH, Shape};

use crate::aligned::{derived_field, is_derived_field};
use crate::keys::{Body, Key, KeyError, Op, Scope, parse_stored};
use crate::measure::{at_height, bounds_with, glyph_slant, metric_from, outline};
use crate::{Field, LayerAt, MAX_CHAIN, Referenced, key_master, metrics_source, reference, round_half_up};

/// The master parameter that widens the out-of-sync tolerance (units), for masters whose metrics
/// are linked to others'. The reference has it (4.0, build 3822); its number format is a guess.
pub const EXTRA_SYNC_THRESHOLD: &str = "Extra Sync Metrics Threshold for Linked Masters";
/// Largest extra threshold taken from [`EXTRA_SYNC_THRESHOLD`], in units.
pub const MAX_EXTRA_SYNC_THRESHOLD: f64 = 100.0;
/// Units a key's value may differ from the rounded metric before it is out of sync (a guess: none).
pub const SYNC_TOLERANCE: f64 = 0.0;
/// The same on a layer with a width key and a sidebearing key, where rounding the parts adds up
/// (a guess: one unit).
pub const SYNC_TOLERANCE_WIDTH_AND_SIDE: f64 = 1.0;

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum EvalError {
    #[error("{0}")]
    Key(#[from] KeyError),
    /// The key names a glyph the font does not have.
    #[error("no glyph is called `{0}`: the key is unlinked")]
    Unlinked(String),
    #[error("no glyph is called `{0}`")]
    NoSuchGlyph(String),
    #[error("glyph `{glyph}` has no layer `{layer}`")]
    NoSuchLayer { glyph: String, layer: String },
    #[error("the key names the master `{0}`, which the font does not have")]
    NoSuchMaster(String),
    #[error("glyph `{0}` has no layer for this master")]
    NoLayer(String),
    #[error("glyph `{0}` is empty here, so it has no sidebearing")]
    Empty(String),
    /// An offset key on a layer whose components automatic alignment leaves in their place.
    #[error(
        "automatic alignment leaves the components of `{0}` in their place, so there is no value to add to: type a number, or force their alignment"
    )]
    NothingToOffset(String),
    #[error("the key divides by zero")]
    DivisionByZero,
    #[error("the key's references lead back to it")]
    Cycle,
    #[error("the key's references run deeper than {MAX_CHAIN} steps")]
    TooDeep,
    #[error("the result {value} is outside {min} to {max}")]
    OutOfRange { value: f64, min: f64, max: f64 },
    #[error("the result is not a number")]
    NotFinite,
    #[error("the outline cannot be measured: {0}")]
    Measure(String),
    /// The key is on an intermediate layer and the glyph it names cannot be interpolated there.
    #[error("glyph `{glyph}` cannot be interpolated at this layer's location: {reason}")]
    Interpolation { glyph: String, reason: String },
}

/// The key that applies to one field of a layer, with where it is stored: the layer's own key,
/// else the glyph's. An empty text is no key.
pub fn effective_key<'a>(glyph: &'a Glyph, layer: &'a Layer, field: Field) -> Option<(Scope, &'a str)> {
    let some = |k: Option<&'a str>| k.filter(|t| !t.trim().is_empty());
    some(field.key_in(&layer.info.metrics_keys))
        .map(|k| (Scope::Local, k))
        .or_else(|| some(field.key_in(&glyph.info.metrics_keys)).map(|k| (Scope::Glyph, k)))
}

/// Whether `key` in `field` centres the outline of `layer` in a width that stays: `=|` in a sidebearing whose width (the
/// vertical width for top and bottom) has a key of its own. Its value is then half the sum of the two sidebearings, and
/// setting it moves the outline inside the width. Without a width key `=|` takes the opposite sidebearing and the width
/// follows.
pub fn key_centres_in_width(glyph: &Glyph, layer: &Layer, field: Field, key: &Key) -> bool {
    key.body == Body::SelfMirror && field.width_field().is_some_and(|w| effective_key(glyph, layer, w).is_some())
}

/// [`key_centres_in_width`] for the key that applies to `field`; false without one, or when it cannot be read.
pub fn centres_in_width(font: &Font, glyph: &Glyph, layer: &Layer, field: Field) -> bool {
    effective_key(glyph, layer, field)
        .and_then(|(scope, text)| parse_stored(text, scope, field, |n| font.glyph(n).is_some()).ok())
        .is_some_and(|key| key_centres_in_width(glyph, layer, field, &key))
}

/// The value of the key that applies to `field` of layer `layer` of `glyph`; `None` when no key
/// applies, which includes a field that automatic alignment derives ([`crate::aligned`]): there
/// alignment sets the metric, and applies an offset key itself. Nor does an offset key apply where alignment leaves the
/// components in their place. `data` is the document's glyph data.
pub fn evaluate(font: &Font, data: &GlyphData, glyph: &str, layer: &str, field: Field) -> Result<Option<f64>, EvalError> {
    evaluate_with(font, data, None, glyph, layer, field)
}

/// [`evaluate`], where a key on an intermediate layer reads the referenced glyph interpolated by
/// `interp` at that layer's location ([`crate::reference`]).
pub fn evaluate_with(
    font: &Font,
    data: &GlyphData,
    interp: Option<&dyn LayerAt>,
    glyph: &str,
    layer: &str,
    field: Field,
) -> Result<Option<f64>, EvalError> {
    let (g, l) = find(font, glyph, layer)?;
    if derived_field(font, data, g, l, field) {
        return Ok(None);
    }
    let Some((scope, text)) = effective_key(g, l, field) else { return Ok(None) };
    let key = parse_stored(text, scope, field, |n| font.glyph(n).is_some())?;
    match Ctx::new(font, data).interpolating(interp).value(g, l, field, &key) {
        Err(EvalError::NothingToOffset(_)) => Ok(None),
        value => value.map(Some),
    }
}

/// The value `key` gives in `field` of layer `layer` of `glyph`, whatever key is stored there.
pub fn evaluate_key(font: &Font, data: &GlyphData, glyph: &str, layer: &str, field: Field, key: &Key) -> Result<f64, EvalError> {
    evaluate_key_with(font, data, None, glyph, layer, field, key)
}

/// [`evaluate_key`] with interpolation, as [`evaluate_with`].
pub fn evaluate_key_with(
    font: &Font,
    data: &GlyphData,
    interp: Option<&dyn LayerAt>,
    glyph: &str,
    layer: &str,
    field: Field,
    key: &Key,
) -> Result<f64, EvalError> {
    let (g, l) = find(font, glyph, layer)?;
    Ctx::new(font, data).interpolating(interp).value(g, l, field, key)
}

fn find<'a>(font: &'a Font, glyph: &str, layer: &str) -> Result<(&'a Glyph, &'a Layer), EvalError> {
    let g = font.glyph(glyph).ok_or_else(|| EvalError::NoSuchGlyph(glyph.to_string()))?;
    let l = g.layers.iter().find(|l| l.id == layer).ok_or_else(|| EvalError::NoSuchLayer { glyph: glyph.into(), layer: layer.into() })?;
    Ok((g, l))
}

fn address<T>(t: &T) -> usize {
    std::ptr::from_ref(t) as usize
}

/// The measured bounds of layers, by the layer's address in memory: they hold while the layer's
/// glyph is kept alive and neither it nor what it shows through components changes.
#[derive(Clone, Debug, Default)]
pub(crate) struct LayerBounds {
    by_layer: HashMap<usize, Result<Option<Rect>, EvalError>>,
    /// The layers of `by_layer` that hold components.
    composites: Vec<usize>,
}

impl LayerBounds {
    pub(crate) fn clear(&mut self) {
        self.by_layer.clear();
        self.composites.clear();
    }

    /// Forgets the layers of `glyph`.
    pub(crate) fn forget(&mut self, glyph: &Glyph) {
        for layer in &glyph.layers {
            self.by_layer.remove(&address(layer));
        }
    }

    /// Forgets every layer that shows other glyphs.
    pub(crate) fn forget_composites(&mut self) {
        for at in self.composites.drain(..) {
            self.by_layer.remove(&at);
        }
    }
}

/// The layer a metric was read from.
#[derive(Clone, Debug, PartialEq)]
enum ReadLayer {
    /// Index of the layer in the glyph.
    Index(usize),
    /// The glyph interpolated at a location for a layer of master `master`.
    At { location: Arc<[f64]>, master: String },
}

/// One metric a key's value was read from.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Read {
    pub(crate) glyph: String,
    layer: ReadLayer,
    field: Field,
    /// The height of an `@` key.
    at: Option<f64>,
    /// The layer shows other glyphs.
    pub(crate) composite: bool,
    value: Result<Option<f64>, EvalError>,
}

/// What a run keeps of the results it computes, for the out-of-sync cache.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Collect {
    Nothing,
    /// The metrics read.
    Reads,
    /// The metrics read and the names of the glyphs the results depend on.
    ReadsAndNames,
}

/// A key's text by its place in memory, with what decides how it parses.
type KeyAt = (usize, usize, Scope, Field);

/// An interpolated layer by glyph name, master and the bits of its location.
type InterpKey = (String, String, Vec<u64>);

/// A glyph interpolated at one location, with its measured bounds once asked for. These bounds
/// are not kept in [`LayerBounds`]: the layer lives only as long as the run.
struct Interpolated {
    layer: Result<Arc<Layer>, String>,
    bounds: Option<Result<Option<Rect>, EvalError>>,
}

/// One evaluation run over one font: measured bounds and parsed keys are kept, and what the
/// results read is collected for the out-of-sync cache.
pub(crate) struct Ctx<'a> {
    pub(crate) font: &'a Font,
    /// Interpolates referenced glyphs for keys on intermediate layers; without it they read the
    /// master's layer.
    interp: Option<&'a dyn LayerAt>,
    interpolated: HashMap<InterpKey, Interpolated>,
    pub(crate) bounds: LayerBounds,
    /// The keys parsed, by the place of their text, which lives as long as the font.
    keys: HashMap<KeyAt, Result<Arc<Key>, KeyError>>,
    /// Whether alignment derives a layer's metrics, by layer address.
    derived: HashMap<usize, bool>,
    /// The anchors and categories that decide it.
    anchors: AnchorCache,
    /// The masters that show their own metrics.
    own_metrics: Option<Vec<&'a str>>,
    collect: Collect,
    /// The metrics the results read.
    pub(crate) reads: Vec<Read>,
    /// Glyphs whose data the results read.
    pub(crate) deps: HashSet<String>,
    /// Layers whose components were added to `deps`.
    walked: HashSet<usize>,
}

impl<'a> Ctx<'a> {
    pub(crate) fn new(font: &'a Font, data: &GlyphData) -> Self {
        Self::with_bounds(font, data, LayerBounds::default())
    }

    /// A run that starts from the bounds of an earlier one.
    pub(crate) fn with_bounds(font: &'a Font, data: &GlyphData, bounds: LayerBounds) -> Self {
        Self {
            font,
            interp: None,
            interpolated: HashMap::new(),
            bounds,
            keys: HashMap::new(),
            derived: HashMap::new(),
            anchors: AnchorCache::new(data),
            own_metrics: None,
            collect: Collect::Nothing,
            reads: Vec::new(),
            deps: HashSet::new(),
            walked: HashSet::new(),
        }
    }

    /// The same run, with keys on intermediate layers reading interpolated glyphs through `interp`.
    pub(crate) fn interpolating(mut self, interp: Option<&'a dyn LayerAt>) -> Self {
        self.interp = interp;
        self
    }

    /// What a key on `from` reads of `glyph` ([`crate::reference`]).
    pub(crate) fn reference<'g>(&self, glyph: &'g Glyph, from: &Layer) -> Option<Referenced<'g>> {
        reference(self.font, glyph, from, self.interp.is_some())
    }

    /// What `key` reads of `glyph`: the layer of the master the key names, else
    /// [`Self::reference`].
    fn target<'g>(&self, glyph: &'g Glyph, from: &Layer, key: &Key) -> Result<Option<Referenced<'g>>, EvalError> {
        let Some(name) = &key.master else { return Ok(self.reference(glyph, from)) };
        let m = key_master(self.font, name).ok_or_else(|| EvalError::NoSuchMaster(name.clone()))?;
        Ok(glyph.layer(&m.id).map(Referenced::Layer))
    }

    /// `glyph` interpolated at `location` for a layer of `master`, once per run.
    fn interpolated(&mut self, glyph: &Glyph, master: &str, location: &[f64]) -> &mut Interpolated {
        let font = self.font;
        let interp = self.interp;
        let key = (glyph.name.clone(), master.to_string(), location.iter().map(|v| v.to_bits()).collect());
        self.interpolated.entry(key).or_insert_with(|| {
            let layer = match interp {
                Some(i) => i.layer_at(font, glyph, location),
                None => Err("nothing interpolates here".to_string()),
            };
            // The interpolated layer stands for one of `master`: measured with its slant and its
            // vertical metrics, its components showing that master's layers.
            let layer = layer.map(|mut l| {
                l.master = master.to_string();
                l.id = master.to_string();
                Arc::new(l)
            });
            Interpolated { layer, bounds: None }
        })
    }

    /// The metric `field` of `glyph` interpolated at `location` for a layer of `master`; at height
    /// `at` for an `@` key.
    fn metric_interpolated(
        &mut self,
        glyph: &Glyph,
        master: &str,
        location: &[f64],
        field: Field,
        at: Option<f64>,
    ) -> Result<Option<f64>, EvalError> {
        let entry = self.interpolated(glyph, master, location);
        let layer = entry.layer.clone().map_err(|reason| EvalError::Interpolation { glyph: glyph.name.clone(), reason })?;
        let known = entry.bounds.clone();
        // The result reads every source of the glyph and what their components show.
        if self.collect == Collect::ReadsAndNames {
            for l in &glyph.layers {
                self.read(glyph, l);
            }
        }
        let font = self.font;
        if let Some(y) = at {
            let path = outline(font, &layer)?;
            match (at_height(&path, y, glyph_slant(font, glyph, &layer)), field) {
                (Some((first, _)), Field::Left) => return Ok(Some(first)),
                (Some((_, last)), Field::Right) => return Ok(Some(layer.width - last)),
                _ => {}
            }
        }
        let b = if field.is_sidebearing() {
            match known {
                Some(known) => known?,
                None => {
                    let slant = glyph_slant(font, glyph, &layer);
                    let measured = bounds_with(font, &layer, slant);
                    self.interpolated(glyph, master, location).bounds = Some(measured.clone());
                    measured?
                }
            }
        } else {
            None
        };
        Ok(metric_from(font, &layer, field, b))
    }

    /// Starts collecting what another result reads.
    pub(crate) fn start(&mut self, collect: Collect) {
        self.collect = collect;
        self.reads.clear();
        self.deps.clear();
        self.walked.clear();
    }

    /// The stored key `text`, parsed once however many layers and chains read it.
    pub(crate) fn parse(&mut self, text: &'a str, scope: Scope, field: Field) -> Result<Arc<Key>, KeyError> {
        let font = self.font;
        self.keys
            .entry((text.as_ptr() as usize, text.len(), scope, field))
            .or_insert_with(|| parse_stored(text, scope, field, |n| font.glyph(n).is_some()).map(Arc::new))
            .clone()
    }

    /// Whether alignment sets `field` of `glyph`'s layer `layer` ([`crate::derives_metrics`]), looked up once per layer. The
    /// glyphs the layer shows decide it with their categories and anchors, so the result depends on them.
    pub(crate) fn derived_field(&mut self, glyph: &Glyph, layer: &Layer, field: Field) -> bool {
        if !is_derived_field(field) {
            return false;
        }
        self.read(glyph, layer);
        let (font, anchors) = (self.font, &mut self.anchors);
        *self.derived.entry(address(layer)).or_insert_with(|| derives_width_cached(font, glyph, layer, anchors))
    }

    /// Whether `field` of `glyph`'s layer `layer` would be derived if alignment did not leave the components in their place: an
    /// offset key there has no value to add to ([`asks_for_width`]).
    fn nothing_to_offset(&mut self, glyph: &Glyph, layer: &Layer, field: Field) -> bool {
        is_derived_field(field) && asks_for_width(self.font, layer) && !self.derived_field(glyph, layer, field)
    }

    /// Whether `layer`'s master shows its own metrics ([`metrics_source`]).
    pub(crate) fn own_metrics(&mut self, layer: &Layer) -> bool {
        let font = self.font;
        let own = self.own_metrics.get_or_insert_with(|| {
            font.masters.iter().filter(|m| metrics_source(font, &m.id).is_some_and(|s| s.id == m.id)).map(|m| m.id.as_str()).collect()
        });
        own.iter().any(|id| *id == layer.master)
    }

    /// How many units a key's value may differ from the layer's rounded metric before the key is
    /// out of sync: [`SYNC_TOLERANCE`] on every layer, [`SYNC_TOLERANCE_WIDTH_AND_SIDE`] on a layer
    /// that has a width key and a sidebearing key, and the master's
    /// [`EXTRA_SYNC_THRESHOLD`] parameter on top.
    pub(crate) fn sync_tolerance(&self, glyph: &Glyph, layer: &Layer) -> f64 {
        let has = |f: Field| effective_key(glyph, layer, f).is_some();
        let mut tol = if has(Field::Width) && (has(Field::Left) || has(Field::Right)) { SYNC_TOLERANCE_WIDTH_AND_SIDE } else { SYNC_TOLERANCE };
        let extra = self.font.masters.iter().find(|m| m.id == layer.master).and_then(|m| m.params.get(EXTRA_SYNC_THRESHOLD)).and_then(|v| match v {
            glyphcraft_model::plist::Value::String(s) => s.as_str().trim().parse::<f64>().ok(),
            v => v.as_num().map(|n| n.as_f64()),
        });
        if let Some(e) = extra.filter(|e| e.is_finite() && *e > 0.0) {
            tol += e.min(MAX_EXTRA_SYNC_THRESHOLD);
        }
        tol
    }

    /// Whether the metric of `read` is another one now.
    pub(crate) fn differs(&mut self, read: &Read) -> bool {
        let font = self.font;
        let Some(g) = font.glyph(&read.glyph) else { return true };
        let now = match &read.layer {
            ReadLayer::At { location, master } => self.metric_interpolated(g, master, location, read.field, read.at),
            ReadLayer::Index(i) => {
                let Some(l) = g.layers.get(*i) else { return true };
                match read.at {
                    Some(y) => self.metric_at(g, l, read.field, y),
                    None => self.metric(g, l, read.field),
                }
            }
        };
        now != read.value
    }

    /// Records that a result read `value`, the metric `field` of `layer` of `glyph`.
    fn record(&mut self, glyph: &Glyph, layer: &Layer, field: Field, at: Option<f64>, value: &Result<Option<f64>, EvalError>) {
        if self.collect == Collect::Nothing {
            return;
        }
        let Some(index) = glyph.layers.iter().position(|l| std::ptr::eq(l, layer)) else { return };
        let composite = layer.shapes.iter().any(|s| matches!(s, Shape::Component(_)));
        self.reads.push(Read { glyph: glyph.name.clone(), layer: ReadLayer::Index(index), field, at, composite, value: value.clone() });
    }

    /// [`Self::record`] for a metric of `glyph` interpolated at `location`.
    fn record_interpolated(
        &mut self,
        glyph: &Glyph,
        master: &str,
        location: &[f64],
        field: Field,
        at: Option<f64>,
        value: &Result<Option<f64>, EvalError>,
    ) {
        if self.collect == Collect::Nothing {
            return;
        }
        let composite = glyph.layers.iter().any(|l| l.shapes.iter().any(|s| matches!(s, Shape::Component(_))));
        let layer = ReadLayer::At { location: location.into(), master: master.to_string() };
        self.reads.push(Read { glyph: glyph.name.clone(), layer, field, at, composite, value: value.clone() });
    }

    fn read(&mut self, glyph: &Glyph, layer: &Layer) {
        if self.collect != Collect::ReadsAndNames {
            return;
        }
        if !self.deps.contains(&glyph.name) {
            self.deps.insert(glyph.name.clone());
        }
        self.walk(layer, 0);
    }

    /// Adds the glyphs `layer`'s components come from, all the way down.
    fn walk(&mut self, layer: &Layer, depth: usize) {
        if depth > MAX_COMPONENT_DEPTH || !self.walked.insert(address(layer)) {
            return;
        }
        for shape in &layer.shapes {
            let Shape::Component(c) = shape else { continue };
            if !self.deps.contains(&c.glyph) {
                self.deps.insert(c.glyph.clone());
            }
            let font = self.font;
            if let Some(base) = font.glyph(&c.glyph).and_then(|g| g.layer(&layer.master)) {
                self.walk(base, depth + 1);
            }
        }
    }

    fn bounds(&mut self, glyph: &Glyph, layer: &Layer) -> Result<Option<Rect>, EvalError> {
        self.read(glyph, layer);
        let at = address(layer);
        if let Some(known) = self.bounds.by_layer.get(&at) {
            return known.clone();
        }
        let slant = glyph_slant(self.font, glyph, layer);
        let measured = bounds_with(self.font, layer, slant);
        if layer.shapes.iter().any(|s| matches!(s, Shape::Component(_))) {
            self.bounds.composites.push(at);
        }
        self.bounds.by_layer.insert(at, measured.clone());
        measured
    }

    /// A layer's current metric (`None`: a sidebearing of an empty layer).
    pub(crate) fn metric(&mut self, glyph: &Glyph, layer: &Layer, field: Field) -> Result<Option<f64>, EvalError> {
        let b = if field.is_sidebearing() {
            self.bounds(glyph, layer)?
        } else {
            self.read(glyph, layer);
            None
        };
        Ok(metric_from(self.font, layer, field, b))
    }

    /// The left or right sidebearing at height `y`, else at the bounds.
    fn metric_at(&mut self, glyph: &Glyph, layer: &Layer, field: Field, y: f64) -> Result<Option<f64>, EvalError> {
        self.read(glyph, layer);
        let path = outline(self.font, layer)?;
        match (at_height(&path, y, glyph_slant(self.font, glyph, layer)), field) {
            (Some((first, _)), Field::Left) => Ok(Some(first)),
            (Some((_, last)), Field::Right) => Ok(Some(layer.width - last)),
            _ => self.metric(glyph, layer, field),
        }
    }

    /// The value of `key` in `field` of `layer`: checked, rounded and range-checked.
    pub(crate) fn value(&mut self, glyph: &Glyph, layer: &Layer, field: Field, key: &Key) -> Result<f64, EvalError> {
        self.check_chain(glyph, layer, field, key)?;
        let raw = match &key.body {
            Body::Signed(_) if self.nothing_to_offset(glyph, layer, field) => return Err(EvalError::NothingToOffset(glyph.name.clone())),
            Body::Constant(v) | Body::Signed(v) => *v,
            Body::SelfMirror => {
                let v = self.metric(glyph, layer, field.opposite());
                self.record(glyph, layer, field.opposite(), None, &v);
                let opposite = v?.ok_or_else(|| EvalError::Empty(glyph.name.clone()))?;
                if key_centres_in_width(glyph, layer, field, key) {
                    let own = self.metric(glyph, layer, field);
                    self.record(glyph, layer, field, None, &own);
                    (own?.ok_or_else(|| EvalError::Empty(glyph.name.clone()))? + opposite) / 2.0
                } else {
                    opposite
                }
            }
            Body::Name { name, mirrored, op, .. } => {
                let font = self.font;
                let r = font.glyph(name).ok_or_else(|| EvalError::Unlinked(name.clone()))?;
                let rl = self.target(r, layer, key)?.ok_or_else(|| EvalError::NoLayer(name.clone()))?;
                let f = if *mirrored { field.opposite() } else { field };
                let at = key.at.filter(|_| matches!(f, Field::Left | Field::Right));
                let v = match rl {
                    Referenced::Layer(rl) => {
                        let v = match at {
                            Some(y) => self.metric_at(r, rl, f, y),
                            None => self.metric(r, rl, f),
                        };
                        self.record(r, rl, f, at, &v);
                        v
                    }
                    Referenced::At(location) => {
                        let v = self.metric_interpolated(r, &layer.master, &location, f, at);
                        self.record_interpolated(r, &layer.master, &location, f, at, &v);
                        v
                    }
                };
                let v = v?.ok_or_else(|| EvalError::Empty(name.clone()))?;
                match op {
                    None => v,
                    Some(o) => match o.op {
                        Op::Add => v + o.operand,
                        Op::Sub => v - o.operand,
                        Op::Mul => v * o.operand,
                        Op::Div if o.operand == 0.0 => return Err(EvalError::DivisionByZero),
                        Op::Div => v / o.operand,
                    },
                }
            }
        };
        if !raw.is_finite() {
            return Err(EvalError::NotFinite);
        }
        let value = round_half_up(raw);
        let range = field.range();
        if !range.contains(&value) {
            return Err(EvalError::OutOfRange { value, min: *range.start(), max: *range.end() });
        }
        Ok(value)
    }

    /// The metric `key` reads, one step: a glyph's layer and a field.
    fn step(&self, layer: &Layer, field: Field, key: &Key, own: &'a Glyph) -> Option<(&'a Glyph, Field, Option<Referenced<'a>>)> {
        match &key.body {
            Body::SelfMirror => Some((own, field.opposite(), None)),
            Body::Name { name, mirrored, .. } => {
                let r = self.font.glyph(name)?;
                let target = self.target(r, layer, key).ok()??;
                Some((r, if *mirrored { field.opposite() } else { field }, Some(target)))
            }
            Body::Constant(_) | Body::Signed(_) => None,
        }
    }

    /// Follows the references from `key`: an error when they come back to where they started or
    /// run deeper than [`MAX_CHAIN`] steps. A loop that does not pass the start belongs to other
    /// keys, which report it themselves.
    fn check_chain(&mut self, glyph: &Glyph, layer: &Layer, field: Field, key: &Key) -> Result<(), EvalError> {
        let font = self.font;
        let Some(own) = font.glyph(&glyph.name) else { return Ok(()) };
        let start = (address(layer), field);
        let mut seen = vec![start];
        let mut at_layer: &Layer = layer;
        let mut next = self.step(layer, field, key, own);
        let mut steps = 0usize;
        while let Some((g, f, target)) = next {
            let l = match target.or_else(|| self.reference(g, at_layer)) {
                Some(Referenced::Layer(l)) => l,
                // An interpolated metric comes from the glyph's outlines; no key applies there.
                Some(Referenced::At(_)) => {
                    if self.collect == Collect::ReadsAndNames && !self.deps.contains(&g.name) {
                        self.deps.insert(g.name.clone());
                    }
                    break;
                }
                None => break,
            };
            steps += 1;
            if steps > MAX_CHAIN {
                return Err(EvalError::TooDeep);
            }
            let node = (address(l), f);
            if node == start {
                return Err(EvalError::Cycle);
            }
            if seen.contains(&node) {
                break;
            }
            seen.push(node);
            if self.collect == Collect::ReadsAndNames && !self.deps.contains(&g.name) {
                self.deps.insert(g.name.clone());
            }
            // Alignment sets this metric: the key stored there does not continue the chain.
            if self.derived_field(g, l, f) {
                break;
            }
            let Some((scope, text)) = effective_key(g, l, f) else { break };
            let Ok(k) = self.parse(text, scope, f) else { break };
            next = self.step(l, f, &k, g);
            at_layer = l;
        }
        Ok(())
    }
}
