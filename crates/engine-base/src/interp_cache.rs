//! Interpolation results kept between commands and frames (M9.20; M9.22 reads the compatibility
//! table).
//!
//! Contract (`docs/plans/M9.md` § 3 › Caching): one cache per document. It holds the
//! [`Designspace`], each glyph's sources and compatibility, and the instance layers the preview
//! draws, for one font revision. [`InterpCache::sync`] brings it to a new revision by comparing
//! pointers with the font it holds:
//!
//! | What changed | What is dropped |
//! |---|---|
//! | nothing (the same font `Arc`) | nothing |
//! | axes, masters, instances, font info, metrics, stems, numbers or units per em | everything |
//! | some glyphs (their `Arc`s differ, or they were added or removed) | those glyphs' entries |
//! | the kerning, or a glyph's kerning groups | each instance's interpolated master and kerning |
//!
//! So an edit to one glyph costs one pass of pointer comparisons over the glyph table, and the
//! other glyphs keep their compatibility and instance layers.
//!
//! Errors are not cached, with one exception: a glyph an instance view could not interpolate is
//! remembered until the glyph or the font level changes, so a preview does not retry it every
//! frame. Work that was asked to stop says nothing about the font: it fails with
//! [`InterpError::Cancelled`] and leaves nothing behind. The instance layers kept are capped at
//! [`MAX_INSTANCE_LAYERS`]; past it the oldest are dropped.
//!
//! An instance view ([`InterpCache::instance_view`]) is a font the preview lays out and draws
//! like any other: one master at the instance, named [`view_master_id`], with the instance's
//! metrics and kerning, holding the glyphs asked for and the glyphs they are drawn with (the ones
//! their components use and their corners, caps, segments and brushes attach, nested ones too), each
//! with its interpolated layer. Instance layers come from `glyphcraft_interp::instance`'s
//! [`instance_font_with_notes`] run on a copy of the font reduced to the glyphs still missing, so
//! the preview applies exactly what a static instance applies: intermediate and alternate layers,
//! manual master weights, Local Interpolation and InterpolationWeightY
//! (`preview.respectsInstanceData`).
//!
//! In every one of these, components that need more than one layer of their base glyph (smart ones and
//! those pinned to another layer) are drawn as paths before the interpolation ([`parts_drawn`]), as in
//! an exported instance: the view has one layer of each glyph.
//!
//! A location view ([`InterpCache::location_view`]) is the same at any location, for a preview that
//! sweeps an axis. It holds the kerning of its own glyphs only, so a step costs the glyphs shown,
//! not the font.
//!
//! Location drawings ([`InterpCache::location_drawings`]) are a location view without kerning, for a
//! caller that draws letters one by one and keeps them itself. Everything but the glyphs is kept
//! until something else than glyphs or kerning changes, so each step of a drag costs the letters
//! that follow it.
//!
//! Who uses it: the preview of instances and `preview.render` (M9.20), the compatibility
//! indicators and the Master Compatibility view (M9.22). Commands may build a designspace
//! directly; the cache only saves work.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

use glyphcraft_color::AssetStore;
use glyphcraft_color::export::has_color_layers;
use glyphcraft_color::layers::kind;
use glyphcraft_compile::CompileError;
use glyphcraft_compile::color::variable::interpolate_color_layers;
use glyphcraft_components::propagate::{needs_layers, pass_part_anchors};
use glyphcraft_interp::compat::{check_glyph, scope};
use glyphcraft_interp::doc_rules::DocRules;
use glyphcraft_interp::instance::{instance_font_with_notes, instance_glyphs, instance_rules, is_drawn, options_for};
use glyphcraft_interp::{
    Compat, Designspace, GlyphSources, InterpError, InterpOptions, MAX_AXES, MAX_COORDINATE, MasterPairs, MismatchKind, ModelCache,
};
use glyphcraft_model::attach::used_glyph;
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::smart_stuff::draw_smart_stuff;
use glyphcraft_model::{Font, Glyph, GlyphTable, Instance, KernFirst, KernTable, Kerning, Layer, MAX_COMPONENT_DEPTH, Master, MasterKerning, Shape};

use crate::EngineError;

/// Most interpolated instance layers kept.
pub const MAX_INSTANCE_LAYERS: usize = 100_000;
/// Most glyphs one instance view holds: the glyphs asked for and those they are drawn with.
pub const MAX_VIEW_GLYPHS: usize = 10_000;
/// Most levels of parts below a glyph: components in components, then what the last of them attaches with its components.
const MAX_PART_DEPTH: usize = 2 * MAX_COMPONENT_DEPTH + 1;
/// Instance views kept at once; past it they are all dropped.
const MAX_VIEWS: usize = 64;
/// Most pairs of layers one [`InterpCache::reason`] names.
const MAX_REASON_PAIRS: usize = 4;
/// Location views kept at once (the last steps of an axis sweep); past it the oldest are dropped.
const MAX_LOCATION_VIEWS: usize = 8;
/// Locations whose [`LocationBase`] is kept: more than a font has weights in a row; past it the
/// oldest are dropped.
const MAX_LOCATION_BASES: usize = 64;
/// The start of the id of an instance view's one master; the instance's index follows.
pub const VIEW_MASTER_PREFIX: &str = "preview-instance-";

/// The id of the master of instance `instance`'s view. Caches keyed by layer id (the canvas's
/// composite outlines) keep the view's layers apart from the document's own through it.
pub fn view_master_id(instance: usize) -> String {
    format!("{VIEW_MASTER_PREFIX}{instance}")
}

/// An instance's interpolated master and kerning, both under [`view_master_id`].
pub struct InstanceBase {
    master: Master,
    kerning: Arc<Kerning>,
}

/// What the drawings at one location have in common, whatever the glyphs hold.
pub struct LocationBase {
    /// The font without glyphs and kerning, with an instance at the location.
    probe: Font,
    /// The index of that instance.
    instance: usize,
    options: InterpOptions,
    /// The document's rules, which swap glyphs.
    rules: Option<DocRules>,
    /// The instance: its one master, no glyphs and no kerning.
    view: Font,
}

/// A location's bits and the glyphs a location view was asked for.
pub type LocationKey = (Vec<u64>, Vec<String>);

/// Where a view with colour layers is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    Instance(usize),
    /// By the bits of the internal coordinates.
    Location(Vec<u64>),
}

/// The place of a view with colour layers and the glyphs it was asked for.
pub type ColorViewKey = (Place, Vec<String>);

/// The interpolation cache of one document.
#[derive(Default)]
pub struct InterpCache {
    /// The font and revision the entries belong to.
    font: Option<(Arc<Font>, u64)>,
    designspace: Option<Arc<Designspace>>,
    sources: HashMap<String, Arc<GlyphSources>>,
    compat: HashMap<String, Arc<Compat>>,
    /// The reasons of the incompatible glyphs they were asked for ([`InterpCache::reason`]).
    reasons: HashMap<String, Arc<str>>,
    /// Every glyph has its answer in `compat`.
    all_checked: bool,
    /// The glyphs before this position have theirs ([`InterpCache::check_some`]).
    checked_to: usize,
    /// The masters the compatibility check covers ([`scope`]), built with the first check.
    scope: Option<Arc<MasterPairs>>,
    /// Keyed by glyph name and instance index, with the generation the layer was added in.
    instance_layers: HashMap<(String, usize), (Arc<Layer>, u64)>,
    /// The instance layers in the order they were added, oldest first. An entry whose
    /// generation differs from the map's is stale and skipped.
    instance_order: VecDeque<((String, usize), u64)>,
    generation: u64,
    /// Glyphs an instance view could not interpolate, until they change.
    instance_failed: HashSet<(String, usize)>,
    /// By instance index.
    instance_bases: HashMap<usize, Arc<InstanceBase>>,
    /// Instance views by instance and the glyphs they were asked for.
    views: HashMap<(usize, Vec<String>), Arc<Font>>,
    /// Location views, oldest first, by the location's bits and the glyphs they were asked for.
    location_views: VecDeque<(LocationKey, Arc<Font>)>,
    /// By the location's bits, oldest first.
    location_bases: VecDeque<(Vec<u64>, Arc<LocationBase>)>,
    /// The instance and location views with colour layers ([`Place`]), oldest first.
    color_views: VecDeque<(ColorViewKey, Arc<Font>)>,
    models: ModelCache,
}

impl InterpCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// Brings the cache to `font` at `revision`, dropping what the change made stale.
    pub fn sync(&mut self, font: &Arc<Font>, revision: u64) {
        let Some((old, _)) = self.font.take() else {
            self.clear();
            self.font = Some((Arc::clone(font), revision));
            return;
        };
        if !Arc::ptr_eq(&old, font) {
            if same_font_level(&old, font) {
                let changed = changed_glyphs(&old, font);
                if changed.groups || !same(&old.kerning, &font.kerning) {
                    self.instance_bases.clear();
                }
                self.invalidate(&changed.names);
                // A corner or attachment glyph decides whether its hosts are compatible.
                self.invalidate(&hosts(font, &changed.names));
                // Also those that were drawn with what changed: a part that has lost its layers is no part any more.
                let kept: HashSet<&str> = self.instance_layers.keys().chain(&self.instance_failed).map(|(name, _)| name.as_str()).collect();
                let stale: Vec<String> = [old.as_ref(), font.as_ref()].iter().flat_map(|f| drawn_with(f, &kept, &changed.names)).collect();
                self.invalidate(&stale);
                self.views.clear();
                self.location_views.clear();
                self.color_views.clear();
                if !same_ground(&old, font) {
                    self.location_bases.clear();
                }
            } else {
                self.clear();
            }
        }
        self.font = Some((Arc::clone(font), revision));
    }

    /// The designspace of `font`.
    pub fn designspace(&mut self, font: &Arc<Font>, revision: u64) -> Result<Arc<Designspace>, InterpError> {
        self.sync(font, revision);
        self.designspace_of(font)
    }

    fn designspace_of(&mut self, font: &Font) -> Result<Arc<Designspace>, InterpError> {
        if let Some(ds) = &self.designspace {
            return Ok(Arc::clone(ds));
        }
        let ds = Arc::new(Designspace::new(font)?);
        self.designspace = Some(Arc::clone(&ds));
        Ok(ds)
    }

    /// The compatibility of `glyph`.
    ///
    /// A glyph whose sources cannot be read (two of its own layers at one location, for one) cannot interpolate:
    /// it is incompatible, with no mismatch to show, as `interpolation.checkCompatibility`
    /// reports it. Masters that sit at one location are no fault of the glyph: its drawings are compared. An unknown glyph and a font without a usable designspace are errors.
    pub fn compat(&mut self, font: &Arc<Font>, revision: u64, glyph: &str) -> Result<Arc<Compat>, InterpError> {
        self.sync(font, revision);
        if let Some(c) = self.compat.get(glyph) {
            return Ok(Arc::clone(c));
        }
        if font.glyph(glyph).is_none() {
            return Err(InterpError::UnknownGlyph(glyph.to_string()));
        }
        let (ds, scope) = self.designspace_and_scope(font)?;
        let sources = match self.sources.get(glyph) {
            Some(s) => Some(Arc::clone(s)),
            None => match GlyphSources::of(font, &ds, glyph) {
                Ok(s) => {
                    let s = Arc::new(s);
                    self.sources.insert(glyph.to_string(), Arc::clone(&s));
                    Some(s)
                }
                // Not kept: nothing can be interpolated from masters that sit at one location.
                Err(_) => GlyphSources::to_compare(font, &ds, glyph).ok().map(Arc::new),
            },
        };
        let result = match sources {
            Some(s) => check_glyph(font, &s, &scope),
            None => Compat { ok: false, ..Compat::default() },
        };
        let result = Arc::new(result);
        self.compat.insert(glyph.to_string(), Arc::clone(&result));
        Ok(result)
    }

    /// Whether the editor shows incompatibility indicators: off while the font's Enforce
    /// Compatibility Check parameter is present and unchecked.
    pub fn indicators(&mut self, font: &Arc<Font>, revision: u64) -> Result<bool, InterpError> {
        self.sync(font, revision);
        Ok(self.designspace_and_scope(font)?.1.indicators)
    }

    /// The glyphs of `font` whose layers cannot interpolate, in glyph order.
    pub fn incompatible(&mut self, font: &Arc<Font>, revision: u64) -> Result<Vec<String>, InterpError> {
        let mut out = Vec::new();
        for g in font.glyphs.iter() {
            if !self.compat(font, revision, &g.name)?.ok {
                out.push(g.name.clone());
            }
        }
        Ok(out)
    }

    /// The compatibility of `glyph` if it has been worked out for this font; nothing is worked out.
    pub fn known_compat(&mut self, font: &Arc<Font>, revision: u64, glyph: &str) -> Option<Arc<Compat>> {
        self.sync(font, revision);
        self.compat.get(glyph).cloned()
    }

    /// Works out the compatibility of glyphs not checked yet, those of `first` in their order and then, with `rest`, the
    /// font's others in glyph order, until about `work` nodes were compared; at least one glyph while one waits. Returns
    /// whether glyphs still wait. Without a usable designspace nothing can be checked and nothing waits.
    ///
    /// The window calls it once a pass, so a large font's indicators never take a frame of their own.
    pub fn check_some(&mut self, font: &Arc<Font>, revision: u64, first: &[String], rest: bool, work: usize) -> bool {
        self.sync(font, revision);
        if self.all_checked || self.designspace_and_scope(font).is_err() {
            return false;
        }
        let from = self.checked_to;
        let others = font.glyphs.iter().enumerate().skip(from).filter(|_| rest).map(|(at, g)| (Some(at), g.name.as_str()));
        let mut spent = 0usize;
        let mut checked = false;
        for (at, name) in first.iter().map(|name| (None, name.as_str())).chain(others) {
            if let Some(at) = at {
                self.checked_to = at;
            }
            if self.compat.contains_key(name) {
                continue;
            }
            let Some(glyph) = font.glyph(name) else { continue };
            if checked && spent >= work {
                return true;
            }
            checked = true;
            spent = spent.saturating_add(check_work(glyph));
            let _ = self.compat(font, revision, name);
        }
        self.all_checked = rest;
        false
    }

    /// The glyphs known to be incompatible and how many have not been checked; none of either without a designspace.
    pub fn known_incompatible(&mut self, font: &Arc<Font>, revision: u64) -> (HashSet<String>, usize) {
        self.sync(font, revision);
        if self.designspace_and_scope(font).is_err() {
            return (HashSet::new(), 0);
        }
        let known = self.compat.iter().filter(|(_, c)| !c.ok).map(|(name, _)| name.clone()).collect();
        (known, font.glyphs.len().saturating_sub(self.compat.len()))
    }

    /// The glyphs known to lack a weight: their drawings don't match, or a master has no layer of them. Not the ones that
    /// differ in their anchors alone, whose weights can be calculated all the same, nor a glyph nobody has drawn.
    pub fn known_unmatched(&mut self, font: &Arc<Font>, revision: u64) -> HashSet<String> {
        self.sync(font, revision);
        let Ok((_, pairs)) = self.designspace_and_scope(font) else { return HashSet::new() };
        let of_anchors = |kind: &MismatchKind| matches!(kind, MismatchKind::AnchorCount { .. } | MismatchKind::AnchorName { .. });
        // With no difference named, the sources can't be read.
        let differs = |c: &Compat| !c.ok && (c.first_mismatch.is_empty() || c.first_mismatch.iter().any(|m| !of_anchors(&m.kind)));
        // A source that is one layer of a UFO has only the glyphs it changes.
        let whole = |id: &&String| font.masters.iter().any(|m| m.id == **id && !font.gives_only_glyphs(m));
        let whole: Vec<&String> = pairs.masters.iter().filter(whole).collect();
        let unmatched = |name: &str, compat: &Compat| {
            font.glyph(name).is_some_and(|glyph| {
                let drawn = || glyph.layers.iter().any(|l| l.is_source_layer() && is_drawn(l));
                (differs(compat) || whole.iter().any(|id| glyph.layer(id).is_none())) && drawn()
            })
        };
        self.compat.iter().filter(|(name, c)| unmatched(name, c)).map(|(name, _)| name.clone()).collect()
    }

    /// Why `glyph`'s layers cannot interpolate, on one line with the layers' names: the first difference of each pair of
    /// layers that differ, of [`MAX_REASON_PAIRS`] at most, and how many pairs more there are. `None` when they can.
    ///
    /// The line is kept until the glyph changes, as its compatibility is: the window reads those of every incompatible
    /// glyph each time it projects Font View.
    pub fn reason(&mut self, font: &Arc<Font>, revision: u64, glyph: &str) -> Option<Arc<str>> {
        let c = self.compat(font, revision, glyph).ok()?;
        if c.ok {
            return None;
        }
        if let Some(line) = self.reasons.get(glyph) {
            return Some(Arc::clone(line));
        }
        let mut line = c.first_mismatch.iter().take(MAX_REASON_PAIRS).map(ToString::to_string).collect::<Vec<_>>().join("; ");
        let more = c.first_mismatch.len().saturating_sub(MAX_REASON_PAIRS);
        if more > 0 {
            line.push_str(&format!("; and {more} more"));
        }
        if c.first_mismatch.is_empty() {
            let unread = self.designspace_of(font).ok().and_then(|ds| GlyphSources::to_compare(font, &ds, glyph).err());
            line = unread.map_or_else(|| "one of its layers cannot be read".to_string(), |e| e.to_string());
        }
        let line: Arc<str> = line.into();
        self.reasons.insert(glyph.to_string(), Arc::clone(&line));
        Some(line)
    }

    /// The designspace and the compatibility scope, built once per font revision. The
    /// designspace is shared with [`InterpCache::designspace`]'s entry when that is already built.
    fn designspace_and_scope(&mut self, font: &Font) -> Result<(Arc<Designspace>, Arc<MasterPairs>), InterpError> {
        let ds = self.designspace_of(font)?;
        let pairs = match &self.scope {
            Some(p) => Arc::clone(p),
            None => {
                let p = Arc::new(scope(font, &ds));
                self.scope = Some(Arc::clone(&p));
                p
            }
        };
        Ok((ds, pairs))
    }

    /// `glyph` interpolated at the instance at `instance` (an index into `Font::instances`), as
    /// the static instance makes it. Its id and master are the origin master's.
    pub fn instance_layer(&mut self, font: &Arc<Font>, revision: u64, glyph: &str, instance: usize) -> Result<Arc<Layer>, InterpError> {
        self.sync(font, revision);
        let key = (glyph.to_string(), instance);
        if let Some((layer, _)) = self.instance_layers.get(&key) {
            return Ok(Arc::clone(layer));
        }
        if font.instances.get(instance).is_none() {
            return Err(InterpError::UnknownInstance(instance));
        }
        if font.glyph(glyph).is_none() {
            return Err(InterpError::UnknownGlyph(glyph.to_string()));
        }
        let options = options_for(font, instance)?;
        let drawn = parts_drawn(font, std::slice::from_ref(&key.0));
        let layers = interpolate_glyphs(drawn.as_ref().unwrap_or(font), instance, &options, std::slice::from_ref(&key.0))?;
        let Some((_, layer)) = layers.into_iter().next() else {
            // The instance leaves out a glyph without a layer in the origin master.
            let origin = self.designspace_of(font)?.origin().map(|m| m.id.clone()).unwrap_or_default();
            return Err(InterpError::UnknownLayer { glyph: glyph.to_string(), layer: origin });
        };
        self.instance_failed.remove(&key);
        Ok(self.store(key, layer))
    }

    /// A font for previewing the instance at `instance`: one master at the instance (its id is
    /// [`view_master_id`]) with the instance's metrics and kerning, holding `glyphs` and the
    /// glyphs they are drawn with, in that order, each with its interpolated layer as the
    /// master layer. A glyph that cannot be interpolated is left out. The view is kept until the
    /// font or the glyphs asked for change.
    pub fn instance_view(&mut self, font: &Arc<Font>, revision: u64, instance: usize, glyphs: &[String]) -> Result<Arc<Font>, InterpError> {
        self.sync(font, revision);
        if font.instances.get(instance).is_none() {
            return Err(InterpError::UnknownInstance(instance));
        }
        let key = (instance, glyphs.to_vec());
        if let Some(view) = self.views.get(&key) {
            return Ok(Arc::clone(view));
        }
        if glyphs.len() > MAX_VIEW_GLYPHS {
            return Err(InterpError::LimitExceeded { what: "glyphs in one preview", limit: MAX_VIEW_GLYPHS });
        }
        let base = self.base(font, instance)?;
        let options = options_for(font, instance)?;

        // The glyphs asked for, then those they are drawn with, one nesting level at a time.
        let mut seen: HashSet<String> = HashSet::new();
        let mut level: Vec<String> = glyphs.iter().filter(|n| seen.insert((*n).clone())).cloned().collect();
        let mut order: Vec<String> = Vec::new();
        for _ in 0..=MAX_PART_DEPTH {
            if level.is_empty() {
                break;
            }
            self.fill_instance(font, instance, &options, &level)?;
            let mut next = Vec::new();
            for name in &level {
                let Some((layer, _)) = self.instance_layers.get(&(name.clone(), instance)) else { continue };
                for part in parts_of(layer) {
                    if seen.len() < MAX_VIEW_GLYPHS && seen.insert(part.to_string()) {
                        next.push(part.to_string());
                    }
                }
            }
            order.append(&mut level);
            level = next;
        }

        let id = view_master_id(instance);
        let mut out = Vec::with_capacity(order.len());
        for name in &order {
            let (Some(g), Some((layer, _))) = (font.glyphs.get(name), self.instance_layers.get(&(name.clone(), instance))) else { continue };
            let mut layer = Layer::clone(layer);
            layer.id.clone_from(&id);
            layer.master.clone_from(&id);
            out.push(Arc::new(Glyph { layers: vec![layer], ..Glyph::clone(g) }));
        }
        let mut view = Font::clone(font);
        view.masters = Arc::new(vec![base.master.clone()]);
        view.kerning = Arc::clone(&base.kerning);
        view.glyphs = GlyphTable::from_glyphs(out);
        let view = Arc::new(view);
        if self.views.len() >= MAX_VIEWS {
            self.views.clear();
        }
        self.views.insert(key, Arc::clone(&view));
        Ok(view)
    }

    /// A font for previewing `location` (internal coordinates, one per font axis): one master there
    /// with the metrics interpolated, holding `glyphs` and the glyphs they are drawn with, each
    /// with its interpolated layer as the master layer, and the kerning between them. A glyph that
    /// cannot be interpolated is left out. The last few views are kept.
    pub fn location_view(&mut self, font: &Arc<Font>, revision: u64, location: &[f64], glyphs: &[String]) -> Result<Arc<Font>, InterpError> {
        self.sync(font, revision);
        within_limits(location, glyphs)?;
        let key: LocationKey = (location.iter().map(|v| v.to_bits()).collect(), glyphs.to_vec());
        if let Some((_, view)) = self.location_views.iter().find(|(k, _)| *k == key) {
            return Ok(Arc::clone(view));
        }

        let names = with_parts(font, glyphs);
        let (mut probe, instance) = probe_at(font, location);
        let options = options_for(&probe, instance)?;
        probe.kerning = Arc::new(kerning_between(font, &names));
        probe.glyphs = subset(font, &names);
        let view = view_of(&probe, instance, &options)?;
        let view = Arc::new(view);
        while self.location_views.len() >= MAX_LOCATION_VIEWS {
            self.location_views.pop_front();
        }
        self.location_views.push_back((key, Arc::clone(&view)));
        Ok(view)
    }

    /// [`InterpCache::location_view`] without the kerning, for a caller that draws the glyphs one by
    /// one and keeps what it made: the view itself is not kept.
    pub fn location_drawings(&mut self, font: &Arc<Font>, revision: u64, location: &[f64], glyphs: &[String]) -> Result<Arc<Font>, InterpError> {
        self.sync(font, revision);
        within_limits(location, glyphs)?;
        let base = self.location_base(font, location)?;
        let names = with_parts(font, glyphs);
        let source = subset(font, &names);
        let make = |names: &[String]| {
            let glyphs = GlyphTable::from_glyphs(names.iter().filter_map(|n| source.get(n).cloned()).collect());
            instance_glyphs(&Font { glyphs, ..base.probe.clone() }, base.instance, &base.options, base.rules.as_ref())
        };
        let glyphs = match make(&names) {
            Ok(glyphs) => glyphs,
            Err(InterpError::Cancelled) => return Err(InterpError::Cancelled),
            // One glyph that cannot be interpolated does not take the others with it.
            Err(_) => {
                let mut drawn = Vec::new();
                for name in &names {
                    match make(std::slice::from_ref(name)) {
                        Ok(one) => drawn.extend(one.iter().cloned()),
                        Err(InterpError::Cancelled) => return Err(InterpError::Cancelled),
                        Err(_) => {}
                    }
                }
                GlyphTable::from_glyphs(drawn)
            }
        };
        Ok(Arc::new(Font { glyphs, ..base.view.clone() }))
    }

    fn location_base(&mut self, font: &Font, location: &[f64]) -> Result<Arc<LocationBase>, InterpError> {
        let key: Vec<u64> = location.iter().map(|v| v.to_bits()).collect();
        if let Some((_, base)) = self.location_bases.iter().find(|(k, _)| *k == key) {
            return Ok(Arc::clone(base));
        }
        let (mut probe, instance) = probe_at(font, location);
        probe.glyphs = GlyphTable::default();
        probe.kerning = Arc::default();
        let options = options_for(&probe, instance)?;
        let rules = instance_rules(&probe);
        let (view, _) = instance_font_with_notes(&probe, instance, &options)?;
        let base = Arc::new(LocationBase { probe, instance, options, rules, view });
        while self.location_bases.len() >= MAX_LOCATION_BASES {
            self.location_bases.pop_front();
        }
        self.location_bases.push_back((key, Arc::clone(&base)));
        Ok(base)
    }

    /// [`InterpCache::instance_view`] with each glyph's colour layers as the static instance has them
    /// (`glyphcraft_compile::color::variable`), and the glyphs any layer is drawn with. The plain view
    /// for a font without colour layers, and when the colour layers cannot be interpolated. Their files are named as
    /// `files`, the document's store, has them ([`AssetStore::on_layer`]): the view's master has no UFO of its own.
    pub fn instance_color_view(
        &mut self,
        font: &Arc<Font>,
        revision: u64,
        instance: usize,
        glyphs: &[String],
        files: &dyn AssetStore,
    ) -> Result<Arc<Font>, InterpError> {
        if !has_color_layers(font) {
            return self.instance_view(font, revision, instance, glyphs);
        }
        let names = with_parts(font, glyphs);
        let view = self.instance_view(font, revision, instance, &names)?;
        self.color_view(font, (Place::Instance(instance), names), view, instance, files)
    }

    /// [`InterpCache::location_view`] with each glyph's colour layers interpolated there, as
    /// [`InterpCache::instance_color_view`] has them.
    pub fn location_color_view(
        &mut self,
        font: &Arc<Font>,
        revision: u64,
        location: &[f64],
        glyphs: &[String],
        files: &dyn AssetStore,
    ) -> Result<Arc<Font>, InterpError> {
        if !has_color_layers(font) {
            return self.location_view(font, revision, location, glyphs);
        }
        let names = with_parts(font, glyphs);
        let view = self.location_view(font, revision, location, &names)?;
        let (probe, instance) = probe_at(font, location);
        let place = Place::Location(location.iter().map(|v| v.to_bits()).collect());
        self.color_view(&probe, (place, names), view, instance, files)
    }

    /// `view`, of the instance at `instance` of `font`, with its glyphs' colour layers added.
    fn color_view(
        &mut self,
        font: &Font,
        key: (Place, Vec<String>),
        view: Arc<Font>,
        instance: usize,
        files: &dyn AssetStore,
    ) -> Result<Arc<Font>, InterpError> {
        if let Some((_, kept)) = self.color_views.iter().find(|(k, _)| *k == key) {
            return Ok(Arc::clone(kept));
        }
        let mut reduced = Font::clone(font);
        reduced.glyphs = subset(font, &key.1);
        name_files(&mut reduced.glyphs, files);
        let mut out = Font::clone(&view);
        let added = match options_for(&reduced, instance) {
            Ok(options) => match interpolate_color_layers(&reduced, instance, &options, &mut out, &mut Vec::new()) {
                Err(CompileError::Cancelled) => return Err(InterpError::Cancelled),
                made => made.is_ok(),
            },
            Err(_) => false,
        };
        let out = if added { Arc::new(out) } else { view };
        while self.color_views.len() >= MAX_VIEWS {
            self.color_views.pop_front();
        }
        self.color_views.push_back((key, Arc::clone(&out)));
        Ok(out)
    }

    /// Interpolates the glyphs of `names` at `instance` that are neither kept nor known to
    /// fail: all in one run, or one by one when the run fails, so one glyph that cannot be
    /// interpolated does not take the others with it.
    fn fill_instance(&mut self, font: &Font, instance: usize, options: &InterpOptions, names: &[String]) -> Result<(), InterpError> {
        let mut todo: Vec<String> = Vec::new();
        for name in names {
            let key = (name.clone(), instance);
            if self.instance_layers.contains_key(&key) || self.instance_failed.contains(&key) || font.glyph(name).is_none() || todo.contains(name) {
                continue;
            }
            todo.push(name.clone());
        }
        if todo.is_empty() {
            return Ok(());
        }
        let drawn = parts_drawn(font, &todo);
        let font = drawn.as_ref().unwrap_or(font);
        let runs: Vec<Vec<String>> = match interpolate_glyphs(font, instance, options, &todo) {
            Ok(layers) => {
                self.keep(instance, &todo, layers);
                return Ok(());
            }
            Err(InterpError::Cancelled) => return Err(InterpError::Cancelled),
            Err(_) if todo.len() > 1 => todo.iter().map(|n| vec![n.clone()]).collect(),
            Err(_) => vec![],
        };
        for run in &runs {
            match interpolate_glyphs(font, instance, options, run) {
                Ok(layers) => self.keep(instance, run, layers),
                Err(InterpError::Cancelled) => return Err(InterpError::Cancelled),
                Err(_) => self.instance_failed.extend(run.iter().map(|n| (n.clone(), instance))),
            }
        }
        if runs.is_empty() {
            self.instance_failed.extend(todo.into_iter().map(|n| (n, instance)));
        }
        Ok(())
    }

    /// Keeps the layers of a run over `asked`; a glyph the run gave no layer is remembered as
    /// failed.
    fn keep(&mut self, instance: usize, asked: &[String], layers: Vec<(String, Layer)>) {
        let mut given = HashSet::new();
        for (name, layer) in layers {
            given.insert(name.clone());
            self.store((name, instance), layer);
        }
        for name in asked.iter().filter(|n| !given.contains(*n)) {
            self.instance_failed.insert((name.clone(), instance));
        }
    }

    fn store(&mut self, key: (String, usize), layer: Layer) -> Arc<Layer> {
        self.generation = self.generation.wrapping_add(1);
        let layer = Arc::new(layer);
        self.instance_order.push_back((key.clone(), self.generation));
        self.instance_layers.insert(key, (Arc::clone(&layer), self.generation));
        while self.instance_layers.len() > MAX_INSTANCE_LAYERS {
            let Some((oldest, generation)) = self.instance_order.pop_front() else { break };
            if self.instance_layers.get(&oldest).is_some_and(|(_, g)| *g == generation) {
                self.instance_layers.remove(&oldest);
            }
        }
        // Re-added and dropped layers leave stale entries behind; keep the queue near the map.
        if self.instance_order.len() > 2 * MAX_INSTANCE_LAYERS {
            let kept = &self.instance_layers;
            self.instance_order.retain(|(k, g)| kept.get(k).is_some_and(|(_, x)| x == g));
        }
        layer
    }

    /// The instance's master and kerning, interpolated from a copy of the font whose glyphs have
    /// no layers: the kerning groups are all the kerning needs from them.
    fn base(&mut self, font: &Font, instance: usize) -> Result<Arc<InstanceBase>, InterpError> {
        if let Some(b) = self.instance_bases.get(&instance) {
            return Ok(Arc::clone(b));
        }
        let options = options_for(font, instance)?;
        let mut shells = Font::clone(font);
        shells.glyphs = GlyphTable::from_glyphs(
            font.glyphs
                .iter()
                .map(|g| {
                    let mut shell = Glyph::new(g.name.clone());
                    shell.kern_groups = g.kern_groups.clone();
                    Arc::new(shell)
                })
                .collect(),
        );
        let (out, _) = instance_font_with_notes(&shells, instance, &options)?;
        let id = view_master_id(instance);
        let mut master = out.masters.first().cloned().ok_or_else(|| InterpError::BadMasterSetup("the instance has no master".into()))?;
        master.id.clone_from(&id);
        let mut kerning = Kerning::clone(&out.kerning);
        for table in [&mut kerning.ltr, &mut kerning.rtl, &mut kerning.vertical] {
            for m in &mut table.0 {
                m.master.clone_from(&id);
            }
        }
        for (m, _) in kerning.context.iter_mut().flat_map(|c| &mut c.values) {
            m.clone_from(&id);
        }
        let base = Arc::new(InstanceBase { master, kerning: Arc::new(kerning) });
        self.instance_bases.insert(instance, Arc::clone(&base));
        Ok(base)
    }

    /// Drops the entries of `glyphs`.
    pub fn invalidate(&mut self, glyphs: &[String]) {
        if glyphs.is_empty() {
            return;
        }
        let names: HashSet<&str> = glyphs.iter().map(String::as_str).collect();
        for g in glyphs {
            self.sources.remove(g);
            self.compat.remove(g);
            self.reasons.remove(g);
        }
        self.all_checked = false;
        self.checked_to = 0;
        self.instance_layers.retain(|(name, _), _| !names.contains(name.as_str()));
        self.instance_failed.retain(|(name, _)| !names.contains(name.as_str()));
        self.views.clear();
        self.location_views.clear();
        self.color_views.clear();
    }

    /// Drops everything.
    pub fn clear(&mut self) {
        self.font = None;
        self.designspace = None;
        self.sources.clear();
        self.compat.clear();
        self.reasons.clear();
        self.all_checked = false;
        self.checked_to = 0;
        self.scope = None;
        self.instance_layers.clear();
        self.instance_order.clear();
        self.instance_failed.clear();
        self.instance_bases.clear();
        self.views.clear();
        self.location_views.clear();
        self.location_bases.clear();
        self.color_views.clear();
        self.models.clear();
    }
}

/// About how much work checking `glyph` is, in nodes: its nodes, components and anchors, and a fixed share per layer for
/// reading its sources.
fn check_work(glyph: &Glyph) -> usize {
    const PER_LAYER: usize = 64;
    let of = |l: &Layer| {
        let shapes: usize = l.shapes.iter().map(|s| if let Shape::Path(p) = s { p.nodes.len() } else { 1 }).sum();
        shapes.saturating_add(l.anchors.len()).saturating_add(PER_LAYER)
    };
    glyph.layers.iter().map(of).fold(1, usize::saturating_add)
}

/// `names` of `font` at `instance`, through the static instance of a copy of the font that holds
/// only those glyphs and no kerning. A glyph the instance leaves out has no entry.
fn interpolate_glyphs(font: &Font, instance: usize, options: &InterpOptions, names: &[String]) -> Result<Vec<(String, Layer)>, InterpError> {
    let mut reduced = Font::clone(font);
    reduced.glyphs = GlyphTable::from_glyphs(names.iter().filter_map(|n| font.glyphs.get(n).cloned()).collect());
    reduced.kerning = Arc::default();
    let (out, _) = instance_font_with_notes(&reduced, instance, options)?;
    Ok(out.glyphs.iter().filter_map(|g| g.layers.first().map(|l| (g.name.clone(), l.clone()))).collect())
}

/// The glyphs `layer` is drawn with: those its components use, and those its corners, caps, segments and brushes attach.
pub fn parts_of(layer: &Layer) -> impl Iterator<Item = &str> {
    let components = layer.shapes.iter().filter_map(|shape| if let Shape::Component(c) = shape { Some(c.glyph.as_str()) } else { None });
    components.chain(layer.info.hints.iter().filter_map(used_glyph).map(|(_, name)| name))
}

/// `glyphs` and the glyphs they are drawn with ([`parts_of`]) in any of their layers, one nesting level after the other, at
/// most [`MAX_VIEW_GLYPHS`]. Each is there once.
pub fn with_parts(font: &Font, glyphs: &[String]) -> Vec<String> {
    let mut seen: HashSet<&str> = HashSet::new();
    let mut out: Vec<String> = Vec::new();
    let mut level: Vec<&str> = glyphs.iter().map(String::as_str).filter(|n| seen.insert(*n)).collect();
    for _ in 0..=MAX_PART_DEPTH {
        let mut next: Vec<&str> = Vec::new();
        for name in level {
            let Some(g) = font.glyphs.get(name) else { continue };
            if out.len() >= MAX_VIEW_GLYPHS {
                return out;
            }
            out.push(g.name.clone());
            for part in g.layers.iter().flat_map(parts_of) {
                if seen.len() < MAX_VIEW_GLYPHS && seen.insert(part) {
                    next.push(part);
                }
            }
        }
        if next.is_empty() {
            break;
        }
        level = next;
    }
    out
}

/// A copy of `font` with one more instance, at `location`, and that instance's index.
fn probe_at(font: &Font, location: &[f64]) -> (Font, usize) {
    let mut probe = Font::clone(font);
    let instance = probe.instances.len();
    Arc::make_mut(&mut probe.instances).push(Instance {
        name: "Preview Location".into(),
        location: font.axes.at(location.iter().copied()),
        exports: false,
        ..Instance::default()
    });
    (probe, instance)
}

/// The font's kerning between the glyphs `names` and their kerning groups. A side spelled in a
/// way this does not know stays.
fn kerning_between(font: &Font, names: &[String]) -> Kerning {
    let glyphs: HashSet<&str> = names.iter().map(String::as_str).collect();
    let mut groups: HashSet<&str> = HashSet::new();
    for g in names.iter().filter_map(|n| font.glyphs.get(n)) {
        let k = &g.kern_groups;
        groups.extend([&k.left, &k.right, &k.top, &k.bottom].into_iter().filter_map(|g| g.as_deref()));
    }
    let kept = |side: &str| {
        if font.glyphs.get(side).is_some() {
            return glyphs.contains(side);
        }
        match glyphcraft_model::side_group(side) {
            Some(group) => groups.is_empty() || groups.contains(group),
            None => true,
        }
    };
    // Only the pairs that stay are copied: a font can have a hundred thousand.
    let between = |table: &KernTable| {
        let firsts = |master: &MasterKerning| -> Vec<KernFirst> {
            let pairs = master.firsts.iter().filter(|f| kept(&f.first)).map(|f| {
                let seconds = f.seconds.iter().filter(|(second, _)| kept(second)).cloned().collect();
                KernFirst { first: f.first.clone(), seconds }
            });
            pairs.filter(|f: &KernFirst| !f.seconds.is_empty()).collect()
        };
        let masters = table.0.iter().map(|m| MasterKerning { master: m.master.clone(), firsts: firsts(m) });
        KernTable(masters.filter(|m| !m.firsts.is_empty()).collect())
    };
    let all = &font.kerning;
    Kerning { ltr: between(&all.ltr), rtl: between(&all.rtl), vertical: between(&all.vertical), context: all.context.clone() }
}

/// The first of `name` and its parts that `view` lacks although `font` has it: a view leaves out
/// what does not blend.
pub fn unblended(font: &Font, view: Option<&Font>, name: &Arc<str>) -> Option<Arc<str>> {
    let Some((view, master)) = view.and_then(|view| Some((view, view.masters.first()?))) else { return Some(Arc::clone(name)) };
    let mut seen: HashSet<Arc<str>> = HashSet::from([Arc::clone(name)]);
    let mut open = vec![Arc::clone(name)];
    while let Some(name) = open.pop() {
        let Some(layer) = view.glyph(&name).and_then(|glyph| glyph.layer(&master.id)) else {
            if font.glyph(&name).is_some() {
                return Some(name);
            }
            continue;
        };
        for part in parts_of(layer) {
            let part: Arc<str> = part.into();
            if seen.insert(Arc::clone(&part)) {
                open.push(part);
            }
        }
    }
    None
}

/// Refuses a location or a number of glyphs past the limits of a view.
fn within_limits(location: &[f64], glyphs: &[String]) -> Result<(), InterpError> {
    if location.len() > MAX_AXES {
        return Err(InterpError::LimitExceeded { what: "coordinates in one location", limit: MAX_AXES });
    }
    if let Some(v) = location.iter().find(|v| !v.is_finite() || v.abs() > MAX_COORDINATE) {
        return Err(InterpError::BadNumber { what: format!("the coordinate {v}") });
    }
    if glyphs.len() > MAX_VIEW_GLYPHS {
        return Err(InterpError::LimitExceeded { what: "glyphs in one preview", limit: MAX_VIEW_GLYPHS });
    }
    Ok(())
}

fn same<T: PartialEq>(a: &Arc<T>, b: &Arc<T>) -> bool {
    Arc::ptr_eq(a, b) || a == b
}

/// Whether everything the designspace, the compatibility scope and the instance masters read
/// is the same in both fonts.
fn same_font_level(a: &Font, b: &Font) -> bool {
    a.units_per_em == b.units_per_em
        && a.axes == b.axes
        && same(&a.masters, &b.masters)
        && same(&a.instances, &b.instances)
        && same(&a.info, &b.info)
        && a.metrics == b.metrics
        && a.stems == b.stems
        && a.numbers == b.numbers
}

/// Whether two fonts of the same font level ([`same_font_level`]) are also alike in the rest of what
/// a [`LocationBase`] is made of.
fn same_ground(a: &Font, b: &Font) -> bool {
    a.source == b.source && same(&a.features, &b.features) && same(&a.groups, &b.groups) && same(&a.extra, &b.extra)
}

/// The glyphs that differ between two fonts.
struct Changed {
    /// Changed, added or removed.
    names: Vec<String>,
    /// Some kerning group changed with them.
    groups: bool,
}

fn changed_glyphs(old: &Font, new: &Font) -> Changed {
    let mut out = Changed { names: Vec::new(), groups: false };
    for g in new.glyphs.iter() {
        match old.glyphs.get(&g.name) {
            Some(o) if Arc::ptr_eq(o, g) => {}
            Some(o) => {
                out.groups |= o.kern_groups != g.kern_groups;
                out.names.push(g.name.clone());
            }
            None => {
                out.groups |= !g.kern_groups.is_empty();
                out.names.push(g.name.clone());
            }
        }
    }
    for o in old.glyphs.iter() {
        if new.glyphs.get(&o.name).is_none() {
            out.groups |= !o.kern_groups.is_empty();
            out.names.push(o.name.clone());
        }
    }
    out
}

/// `probe` at its instance. One glyph that cannot be interpolated does not take the others with it.
fn view_of(probe: &Font, instance: usize, options: &InterpOptions) -> Result<Font, InterpError> {
    match instance_font_with_notes(probe, instance, options) {
        Ok((view, _)) => Ok(view),
        Err(InterpError::Cancelled) => Err(InterpError::Cancelled),
        Err(_) => {
            let mut shells = probe.clone();
            shells.glyphs = GlyphTable::from_glyphs(probe.glyphs.iter().map(|g| Arc::new(Glyph { layers: Vec::new(), ..Glyph::clone(g) })).collect());
            let (mut view, _) = instance_font_with_notes(&shells, instance, options)?;
            let mut drawn = Vec::new();
            for g in probe.glyphs.iter() {
                let layers = match interpolate_glyphs(probe, instance, options, std::slice::from_ref(&g.name)) {
                    Ok(layers) => layers,
                    Err(InterpError::Cancelled) => return Err(InterpError::Cancelled),
                    Err(_) => continue,
                };
                let Some((_, layer)) = layers.into_iter().next() else { continue };
                drawn.push(Arc::new(Glyph { layers: vec![layer], ..Glyph::clone(g) }));
            }
            view.glyphs = GlyphTable::from_glyphs(drawn);
            Ok(view)
        }
    }
}

/// `names` of `font` and what they are made of at `place`, as the anchors of their components are read there: every
/// component is still one, and what smart and pinned ones pass on is in the glyphs. `None` at a master, and when none of
/// them has such a part: a view then says the same.
pub fn anchors_at(font: &Font, data: &GlyphData, place: &crate::cmd::preview_line::Place, names: &[String]) -> Result<Option<Font>, InterpError> {
    use crate::cmd::preview_line::Place;
    if matches!(place, Place::Master(_)) {
        return Ok(None);
    }
    let names = with_parts(font, names);
    let hosts: Vec<String> = names.iter().filter(|n| font.glyphs.get(n).is_some_and(|g| needs_layers(font, g))).cloned().collect();
    if hosts.is_empty() {
        return Ok(None);
    }
    let glyphs = GlyphTable::from_glyphs(names.iter().filter_map(|n| font.glyphs.get(n).cloned()).collect());
    let reduced = Font { glyphs, kerning: Arc::default(), ..Font::clone(font) };
    let mut passed = reduced.clone();
    pass_part_anchors(&reduced, Some(data), &mut passed, &hosts);
    let (probe, instance) = match place {
        Place::Location(at) => probe_at(&passed, at),
        Place::Instance(i) => (passed, *i),
        Place::Master(_) => return Ok(None),
    };
    let options = options_for(&probe, instance)?;
    view_of(&probe, instance, &options).map(Some)
}

/// The glyphs `names` of `font` alone, with the components that need the layers of their base glyphs drawn as paths in
/// every layer, before anything is interpolated, as an export has them. `None` when none of the glyphs has one.
fn parts_drawn(font: &Font, names: &[String]) -> Option<Font> {
    let hosts: HashSet<&str> = names.iter().filter(|n| font.glyphs.get(n).is_some_and(|g| needs_layers(font, g))).map(String::as_str).collect();
    if hosts.is_empty() {
        return None;
    }
    let hosts_in_order: Vec<String> = names.iter().filter(|n| hosts.contains(n.as_str())).cloned().collect();
    let read = parts_read(font, &hosts_in_order);
    let glyphs = read.iter().filter_map(|n| font.glyphs.get(n).cloned()).collect();
    let reduced = Font { glyphs: GlyphTable::from_glyphs(glyphs), kerning: Arc::default(), ..Font::clone(font) };
    // A part without a drawing at a master has one there from its other masters.
    let whole = glyphcraft_compile::not_drawn::with_parts_drawn(&reduced);
    let (drawn, _) = draw_smart_stuff(whole.as_ref().unwrap_or(&reduced));
    let one = |name: &String| if hosts.contains(name.as_str()) { drawn.glyphs.get(name) } else { font.glyphs.get(name) };
    let glyphs = GlyphTable::from_glyphs(names.iter().filter_map(|n| one(n).cloned()).collect());
    Some(Font { glyphs, ..Font::clone(font) })
}

/// The glyphs `names` of `font` as they are interpolated ([`parts_drawn`]).
fn subset(font: &Font, names: &[String]) -> GlyphTable {
    match parts_drawn(font, names) {
        Some(drawn) => drawn.glyphs,
        None => GlyphTable::from_glyphs(names.iter().filter_map(|n| font.glyphs.get(n).cloned()).collect()),
    }
}

/// Names the files of the colour layers of `glyphs` as `files` has them for the master of each layer.
fn name_files(glyphs: &mut GlyphTable, files: &dyn AssetStore) {
    let own = |l: &Layer| {
        kind(l)?;
        match files.on_layer(&l.master, l.info.image.as_ref()?.path.as_deref()?) {
            Cow::Owned(name) => Some(name),
            Cow::Borrowed(_) => None,
        }
    };
    for i in 0..glyphs.len() {
        // Only glyphs with such files are copied.
        if !glyphs.as_arcs().get(i).is_some_and(|g| g.layers.iter().any(|l| own(l).is_some())) {
            continue;
        }
        let Some(mut glyph) = glyphs.get_mut_at(i) else { continue };
        for layer in &mut glyph.layers {
            let Some(name) = own(layer) else { continue };
            if let Some(image) = &mut layer.info.image {
                image.path = Some(name);
            }
        }
    }
}

/// What `hosts` are drawn with: [`with_parts`], and the names among those parts that the font lacks. A picture of a letter
/// between masters is out of date once one of them changed.
pub fn parts_read(font: &Font, hosts: &[String]) -> Vec<String> {
    let mut read = with_parts(font, hosts);
    let used = read.iter().filter_map(|n| font.glyphs.get(n)).flat_map(|g| &g.layers).flat_map(parts_of);
    let lacks: HashSet<&str> = used.filter(|n| font.glyphs.get(n).is_none()).collect();
    let lacks: Vec<String> = lacks.into_iter().map(str::to_string).collect();
    read.extend(lacks);
    read
}

/// Those of `kept` whose interpolated layers hold drawings of `glyphs` ([`parts_drawn`]).
fn drawn_with(font: &Font, kept: &HashSet<&str>, glyphs: &[String]) -> Vec<String> {
    if glyphs.is_empty() {
        return Vec::new();
    }
    let changed: HashSet<&str> = glyphs.iter().map(String::as_str).collect();
    let needs = |name: &str| font.glyphs.get(name).is_some_and(|g| needs_layers(font, g));
    let hosts = kept.iter().filter(|name| needs(name)).map(|name| name.to_string());
    hosts.filter(|host| parts_read(font, std::slice::from_ref(host)).iter().any(|n| changed.contains(n.as_str()))).collect()
}

/// The glyphs with a corner or attachment hint that names one of `glyphs`.
fn hosts(font: &Font, glyphs: &[String]) -> Vec<String> {
    if glyphs.is_empty() {
        return Vec::new();
    }
    let names: HashSet<&str> = glyphs.iter().map(String::as_str).collect();
    let uses = |l: &Layer| l.info.hints.iter().filter_map(used_glyph).any(|(_, name)| names.contains(name));
    font.glyphs.iter().filter(|g| g.layers.iter().any(uses)).map(|g| g.name.clone()).collect()
}

/// What an [`InterpCache`] knows of a glyph's compatibility.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KnownCompat {
    Unchecked,
    Compatible,
    /// Why its layers cannot interpolate ([`InterpCache::reason`]).
    Differs(Arc<str>),
}

/// The interpolation area's session slot: the caches of each open document, by document id.
/// They are brought up to date with the font on every call.
#[derive(Default)]
struct InterpSlot(HashMap<u64, DocCaches>);

#[derive(Default)]
struct DocCaches {
    /// Of the document's font.
    own: InterpCache,
    followed: Option<Followed>,
}

/// A document's font as a place on its axes is interpolated from it: with what is built on a left-out or missing drawing in
/// its finished place ([`glyphcraft_compile::followers`]).
struct Followed {
    of: Arc<Font>,
    data: Arc<GlyphData>,
    /// `None`: nothing follows such a drawing, so the document's font serves.
    font: Option<Arc<Font>>,
    /// Of `font`. A cache that was given two fonts in turn would keep nothing.
    cache: InterpCache,
}

/// The active document's compatibility, designspace and instances, through its
/// [`InterpCache`]. An instance or a location is shown as a finished font has it, so there, what is built on a left-out or
/// missing drawing follows the finished one ([`SessionInterpExt::font_between`]).
pub trait SessionInterpExt {
    /// The compatibility of `glyph` in the active document; `None` when there is no document,
    /// no such glyph or no designspace to check against.
    fn glyph_compat(&mut self, glyph: &str) -> Option<Arc<Compat>>;

    /// Whether the active document shows incompatibility indicators: not while its Enforce
    /// Compatibility Check parameter is present and unchecked, nor without a designspace.
    fn compat_indicators(&mut self) -> bool;

    /// Whether glyph `glyph` shows the incompatibility indicators: its layers cannot
    /// interpolate and the font does not turn the indicators off.
    fn shows_incompatible(&mut self, glyph: &str) -> bool;

    /// The compatibility of `glyph` in the active document if it is already worked out
    /// ([`InterpCache::known_compat`]).
    fn known_compat(&mut self, glyph: &str) -> Option<Arc<Compat>>;

    /// What is known of each of `glyphs`.
    fn known_compat_states(&mut self, glyphs: &[&str]) -> Vec<KnownCompat>;

    /// Works out the compatibility of some of the active document's glyphs and returns whether others still wait
    /// ([`InterpCache::check_some`]).
    fn check_some_compat(&mut self, first: &[String], rest: bool, work: usize) -> bool;

    /// The active document's glyphs known to be incompatible and how many are not checked yet
    /// ([`InterpCache::known_incompatible`]).
    fn known_incompatible(&mut self) -> (HashSet<String>, usize);
    /// The glyphs known to lack a weight ([`InterpCache::known_unmatched`]).
    fn known_unmatched(&mut self) -> HashSet<String>;

    /// Why `glyph`'s layers cannot interpolate, with the layers' names ([`InterpCache::reason`]); `None` when they can.
    fn compat_reason(&mut self, glyph: &str) -> Option<Arc<str>>;

    /// The active document's glyphs whose layers cannot interpolate (empty without a
    /// designspace), which the Master Compatible smart-filter rule reads.
    fn incompatible_glyphs(&mut self) -> HashSet<String>;

    /// The active document's designspace.
    fn designspace(&mut self) -> Result<Arc<Designspace>, String>;

    /// The font that the views of an instance or a location of the active document are interpolated from: the document with what
    /// is built on a left-out or missing drawing in its finished place. Those drawings are in it with their mark.
    fn font_between(&mut self) -> Result<Arc<Font>, ViewError>;

    /// Glyph `glyph` of the active document at the instance at `instance`
    /// ([`InterpCache::instance_layer`]).
    fn instance_layer(&mut self, glyph: &str, instance: usize) -> Result<Arc<Layer>, String>;

    /// The active document's view of the instance at `instance` holding `glyphs`
    /// ([`InterpCache::instance_view`]).
    fn instance_view(&mut self, instance: usize, glyphs: &[String]) -> Result<Arc<Font>, ViewError>;

    /// The active document's view of a location holding `glyphs` ([`InterpCache::location_view`]).
    fn location_view(&mut self, location: &[f64], glyphs: &[String]) -> Result<Arc<Font>, ViewError>;

    /// [`SessionInterpExt::location_view`] without the kerning ([`InterpCache::location_drawings`]).
    fn location_drawings(&mut self, location: &[f64], glyphs: &[String]) -> Result<Arc<Font>, ViewError>;

    /// [`SessionInterpExt::instance_view`] with colour layers ([`InterpCache::instance_color_view`]).
    fn instance_color_view(&mut self, instance: usize, glyphs: &[String]) -> Result<Arc<Font>, ViewError>;

    /// [`SessionInterpExt::location_view`] with colour layers ([`InterpCache::location_color_view`]).
    fn location_color_view(&mut self, location: &[f64], glyphs: &[String]) -> Result<Arc<Font>, ViewError>;
}

/// Why the active document has no view of a place.
#[derive(Debug, thiserror::Error)]
pub enum ViewError {
    #[error("no document open")]
    NoDocument,
    #[error("{0}")]
    GlyphData(String),
    #[error(transparent)]
    Interp(#[from] InterpError),
}

impl ViewError {
    /// The error of a command that needs the view: cancelled when the work was asked to stop, else
    /// what `bad` makes of the message.
    pub fn refusing(self, bad: impl FnOnce(String) -> EngineError) -> EngineError {
        match self {
            ViewError::Interp(InterpError::Cancelled) => EngineError::Cancelled,
            other => bad(other.to_string()),
        }
    }
}

fn interp_cache(s: &mut crate::Session) -> Option<(&mut InterpCache, Arc<Font>, u64)> {
    let (caches, font, revision) = doc_caches(s)?;
    Some((&mut caches.own, font, revision))
}

/// The font to interpolate a place of the active document from, and its cache.
fn view_cache(s: &mut crate::Session) -> Result<(&mut InterpCache, Arc<Font>, u64), ViewError> {
    if s.active().is_none() {
        return Err(ViewError::NoDocument);
    }
    let data = s.glyph_data().map_err(|e| ViewError::GlyphData(e.to_string()))?;
    let (caches, font, revision) = doc_caches(s).ok_or(ViewError::NoDocument)?;
    let is_of = |followed: &Followed| Arc::ptr_eq(&followed.of, &font) && Arc::ptr_eq(&followed.data, &data);
    if !caches.followed.as_ref().is_some_and(is_of) {
        let before = caches.followed.as_ref().and_then(|followed| followed.font.as_deref());
        let made = crate::finished::with_followers(&font, Some(&data), before);
        // Work that was asked to stop says nothing about the font.
        crate::work::check().map_err(|_| InterpError::Cancelled)?;
        let cache = caches.followed.take().map(|followed| followed.cache).unwrap_or_default();
        caches.followed = Some(Followed { of: Arc::clone(&font), data, font: made, cache });
    }
    match &mut caches.followed {
        Some(Followed { font: Some(followed), cache, .. }) => Ok((cache, Arc::clone(followed), revision)),
        _ => Ok((&mut caches.own, font, revision)),
    }
}

fn doc_caches(s: &mut crate::Session) -> Option<(&mut DocCaches, Arc<Font>, u64)> {
    let doc = s.doc().ok()?;
    let (id, font, revision) = (doc.id, Arc::clone(&doc.font), doc.revision);
    let open: Vec<u64> = s.documents().iter().map(|d| d.id).collect();
    let caches = &mut s.slot_mut::<InterpSlot>().0;
    caches.retain(|id, _| open.contains(id));
    Some((caches.entry(id).or_default(), font, revision))
}

impl SessionInterpExt for crate::Session {
    fn glyph_compat(&mut self, glyph: &str) -> Option<Arc<Compat>> {
        let (cache, font, revision) = interp_cache(self)?;
        cache.compat(&font, revision, glyph).ok()
    }

    fn compat_indicators(&mut self) -> bool {
        let Some((cache, font, revision)) = interp_cache(self) else { return false };
        cache.indicators(&font, revision).unwrap_or(false)
    }

    fn shows_incompatible(&mut self, glyph: &str) -> bool {
        let Some((cache, font, revision)) = interp_cache(self) else { return false };
        cache.indicators(&font, revision).unwrap_or(false) && cache.compat(&font, revision, glyph).is_ok_and(|c| !c.ok)
    }

    fn known_compat(&mut self, glyph: &str) -> Option<Arc<Compat>> {
        let (cache, font, revision) = interp_cache(self)?;
        cache.known_compat(&font, revision, glyph)
    }

    fn known_compat_states(&mut self, glyphs: &[&str]) -> Vec<KnownCompat> {
        let Some((cache, font, revision)) = interp_cache(self) else { return vec![KnownCompat::Unchecked; glyphs.len()] };
        cache.sync(&font, revision);
        let mut state = |glyph: &str| match cache.compat.get(glyph).map(|c| c.ok) {
            None => KnownCompat::Unchecked,
            Some(true) => KnownCompat::Compatible,
            Some(false) => cache.reason(&font, revision, glyph).map_or(KnownCompat::Compatible, KnownCompat::Differs),
        };
        glyphs.iter().map(|g| state(g)).collect()
    }

    fn check_some_compat(&mut self, first: &[String], rest: bool, work: usize) -> bool {
        let Some((cache, font, revision)) = interp_cache(self) else { return false };
        cache.check_some(&font, revision, first, rest, work)
    }

    fn known_incompatible(&mut self) -> (HashSet<String>, usize) {
        let Some((cache, font, revision)) = interp_cache(self) else { return Default::default() };
        cache.known_incompatible(&font, revision)
    }

    fn known_unmatched(&mut self) -> HashSet<String> {
        let Some((cache, font, revision)) = interp_cache(self) else { return HashSet::new() };
        cache.known_unmatched(&font, revision)
    }

    fn compat_reason(&mut self, glyph: &str) -> Option<Arc<str>> {
        let (cache, font, revision) = interp_cache(self)?;
        cache.reason(&font, revision, glyph)
    }

    fn incompatible_glyphs(&mut self) -> HashSet<String> {
        let Some((cache, font, revision)) = interp_cache(self) else { return HashSet::new() };
        cache.incompatible(&font, revision).map(|v| v.into_iter().collect()).unwrap_or_default()
    }

    fn designspace(&mut self) -> Result<Arc<Designspace>, String> {
        let (cache, font, revision) = interp_cache(self).ok_or("no document open")?;
        cache.designspace(&font, revision).map_err(|e| e.to_string())
    }

    fn font_between(&mut self) -> Result<Arc<Font>, ViewError> {
        view_cache(self).map(|(_, font, _)| font)
    }

    fn instance_layer(&mut self, glyph: &str, instance: usize) -> Result<Arc<Layer>, String> {
        let (cache, font, revision) = view_cache(self).map_err(|e| e.to_string())?;
        cache.instance_layer(&font, revision, glyph, instance).map_err(|e| e.to_string())
    }

    fn instance_view(&mut self, instance: usize, glyphs: &[String]) -> Result<Arc<Font>, ViewError> {
        let (cache, font, revision) = view_cache(self)?;
        Ok(cache.instance_view(&font, revision, instance, glyphs)?)
    }

    fn location_view(&mut self, location: &[f64], glyphs: &[String]) -> Result<Arc<Font>, ViewError> {
        let (cache, font, revision) = view_cache(self)?;
        Ok(cache.location_view(&font, revision, location, glyphs)?)
    }

    fn location_drawings(&mut self, location: &[f64], glyphs: &[String]) -> Result<Arc<Font>, ViewError> {
        let (cache, font, revision) = view_cache(self)?;
        Ok(cache.location_drawings(&font, revision, location, glyphs)?)
    }

    fn instance_color_view(&mut self, instance: usize, glyphs: &[String]) -> Result<Arc<Font>, ViewError> {
        let files = self.files_seen();
        let (cache, font, revision) = view_cache(self)?;
        Ok(cache.instance_color_view(&font, revision, instance, glyphs, files.as_ref())?)
    }

    fn location_color_view(&mut self, location: &[f64], glyphs: &[String]) -> Result<Arc<Font>, ViewError> {
        let files = self.files_seen();
        let (cache, font, revision) = view_cache(self)?;
        Ok(cache.location_color_view(&font, revision, location, glyphs, files.as_ref())?)
    }
}

#[cfg(test)]
mod tests {
    use glyphcraft_geom::Shape as _;
    use glyphcraft_model::plist::Value;
    use glyphcraft_model::{Axis, Component, Family, PartProperty, Path, PerAxis, SmartPole, SmartValue, SourceFormat};

    use super::*;

    fn glyph(name: &str, thin: f64, black: f64) -> Arc<Glyph> {
        let mut g = Glyph::new(name);
        for (master, w) in [("thin", thin), ("black", black)] {
            let mut l = Layer::new(master, w + 100.0);
            l.shapes = vec![Shape::Path(Path::rect(0.0, 0.0, w, 700.0))];
            g.layers.push(l);
        }
        Arc::new(g)
    }

    /// Thin (100) and Black (900), an instance at 500; `a` 100 to 300 wide, `b` 200 to 600.
    fn font() -> Arc<Font> {
        let mut f = Font::new("Cache");
        f.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
        f.masters = Arc::new(
            [("thin", 100.0), ("black", 900.0)]
                .iter()
                .map(|(id, w)| Master { id: (*id).into(), name: (*id).into(), location: PerAxis::as_read(vec![*w]), ..Master::default() })
                .collect(),
        );
        f.instances = Arc::new(vec![Instance { name: "Medium".into(), location: PerAxis::as_read(vec![500.0]), ..Instance::default() }]);
        f.glyphs = GlyphTable::from_glyphs(vec![glyph("a", 100.0, 300.0), glyph("b", 200.0, 600.0)]);
        Arc::new(f)
    }

    fn width(layer: &Layer) -> f64 {
        layer.width
    }

    #[test]
    fn a_location_view_holds_the_glyphs_there_and_their_kerning() {
        let mut f = Font::clone(&font());
        let pair = |master: &str, v: f64| MasterKerning {
            master: master.into(),
            firsts: vec![KernFirst { first: "a".into(), seconds: vec![("a".into(), v), ("b".into(), v)] }],
        };
        f.kerning = Arc::new(Kerning { ltr: KernTable(vec![pair("thin", -10.0), pair("black", -50.0)]), ..Kerning::default() });
        let f = Arc::new(f);
        let mut cache = InterpCache::new();
        let view = cache.location_view(&f, 1, &[300.0], &["a".to_string()]).unwrap();
        assert_eq!(view.glyphs.iter().map(|g| g.name.as_str()).collect::<Vec<_>>(), ["a"]);
        let master = view.masters.first().unwrap();
        let layer = view.glyph("a").unwrap().layer(&master.id).unwrap();
        assert_eq!(layer.width, 250.0, "a quarter of the way from 200 to 400");
        let kerning: Vec<_> = view.kerning.ltr.0.iter().flat_map(|m| &m.firsts).flat_map(|f| &f.seconds).cloned().collect();
        assert_eq!(kerning, [("a".to_string(), -20.0)], "the pair with the glyph left out is not interpolated");
        let again = cache.location_view(&f, 1, &[300.0], &["a".to_string()]).unwrap();
        assert!(Arc::ptr_eq(&view, &again), "a repeated frame costs nothing");
        assert!(cache.location_view(&f, 1, &[f64::NAN], &["a".to_string()]).is_err());
    }

    /// `font()` as a designspace whose rule swaps `a` and `b` from 600 on, with `c` made of `a` and `d` whose drawings differ.
    fn font_with_a_rule() -> Font {
        let mut f = Font::clone(&font());
        let mut c = Glyph::new("c");
        let mut d = Glyph::new("d");
        for (master, nodes) in [("thin", 1), ("black", 2)] {
            let mut l = Layer::new(master, 500.0);
            l.shapes = vec![Shape::Component(Component::new("a", 0.0, 0.0))];
            c.layers.push(l);
            let mut l = Layer::new(master, 500.0);
            l.shapes = vec![Shape::Path(Path::rect(0.0, 0.0, 100.0, 700.0)); nodes];
            d.layers.push(l);
        }
        let glyphs = f.glyphs.iter().cloned().chain([Arc::new(c), Arc::new(d)]).collect();
        f.glyphs = GlyphTable::from_glyphs(glyphs);
        f.source.format = SourceFormat::Designspace;
        let rules = r#"<designspace format="5.0"><rules><rule name="heavy"><conditionset><condition name="Weight" minimum="600" maximum="900"/></conditionset><sub name="a" with="b"/></rule></rules></designspace>"#;
        Arc::make_mut(&mut f.extra).insert(Family::Designspace, "document", Value::String(rules.into()));
        f
    }

    /// `font()` with the smart part `_smart.bar`, 100 wide at Width 0 and 300 at 100 in both masters; `c` has it at 100 in
    /// Thin and at 50 in Black, and `d` is `b` with the drawing of Black in both.
    fn font_with_parts() -> Font {
        let mut f = Font::clone(&font());
        let mut bar = Glyph::new("_smart.bar");
        let (mut c, mut d) = (Glyph::new("c"), Glyph::new("d"));
        for (master, width) in [("thin", 100.0), ("black", 50.0)] {
            for (top, wide) in [(false, 100.0), (true, 300.0)] {
                let mut l = Layer::new(master, 400.0);
                l.id = if top { format!("{master}-wide") } else { master.into() };
                l.info.attrs.smart_poles = vec![SmartPole { property: "Width".into(), top }];
                l.shapes = vec![Shape::Path(Path::rect(0.0, 0.0, wide, 700.0))];
                bar.layers.push(l);
            }
            let mut part = Component::new("_smart.bar", 0.0, 0.0);
            part.info.smart_values = vec![SmartValue { property: "Width".into(), value: width }];
            let mut l = Layer::new(master, 400.0);
            l.shapes = vec![Shape::Component(part)];
            c.layers.push(l);
            let mut pinned = Component::new("b", 0.0, 0.0);
            pinned.info.master_id = Some("black".into());
            let mut l = Layer::new(master, 700.0);
            l.shapes = vec![Shape::Component(pinned)];
            d.layers.push(l);
        }
        bar.info.parts = vec![PartProperty {
            name: "Width".into(),
            bottom_value: 0.0,
            top_value: 100.0,
            bottom_name: None,
            top_name: None,
            extra: Default::default(),
        }];
        f.glyphs = GlyphTable::from_glyphs(f.glyphs.iter().cloned().chain([bar, c, d].map(Arc::new)).collect());
        f
    }

    /// Between masters a smart part follows its value and a pinned one its layer, in every view, and also after the part itself
    /// was changed.
    #[test]
    fn parts_that_need_several_layers_are_drawn_between_masters() {
        let names = ["c".to_string(), "d".to_string()];
        let wide = |view: &Font, name: &str| {
            let id = &view.masters.first().unwrap().id;
            view.outline(name, id).unwrap().bounding_box().width()
        };
        let f = Arc::new(font_with_parts());
        let mut cache = InterpCache::new();
        let mut check = |f: &Arc<Font>, revision: u64, c: f64| {
            let views = [
                cache.location_drawings(f, revision, &[500.0], &names).unwrap(),
                cache.location_view(f, revision, &[500.0], &names).unwrap(),
                cache.instance_view(f, revision, 0, &names).unwrap(),
            ];
            for (i, view) in views.iter().enumerate() {
                assert_eq!((wide(view, "c"), wide(view, "d")), (c, 600.0), "view {i} at revision {revision}");
            }
        };
        // 300 in Thin and 200 in Black.
        check(&f, 1, 250.0);
        let mut edited = Font::clone(&f);
        for l in &mut edited.glyph_mut("_smart.bar").unwrap().layers {
            if l.id.ends_with("-wide") {
                l.shapes = vec![Shape::Path(Path::rect(0.0, 0.0, 500.0, 700.0))];
            }
        }
        check(&Arc::new(edited), 2, 400.0);
    }

    /// Between masters a corner and a cap are drawn as in the instance of the whole font, also on a part of the glyph asked
    /// for, in every view.
    #[test]
    fn corners_and_caps_are_drawn_between_masters() {
        use glyphcraft_model::attach::CapHint;
        use glyphcraft_model::corner::CornerHint;
        let mut plain = Font::clone(&font());
        let mut c = Glyph::new("c");
        let open = |points: [(f64, f64); 4], size: f64| {
            let nodes = points.iter().map(|&(x, y)| glyphcraft_model::Node::new(x * size, y * size, glyphcraft_model::NodeKind::Line)).collect();
            vec![Shape::Path(Path::new(false, nodes))]
        };
        let (mut corner, mut cap) = (Glyph::new("_corner.one"), Glyph::new("_cap.flag"));
        for (master, size) in [("thin", 0.5), ("black", 1.0)] {
            let mut l = Layer::new(master, 500.0);
            l.shapes = vec![Shape::Component(Component::new("a", 0.0, 0.0))];
            c.layers.push(l);
            let mut l = Layer::new(master, 100.0);
            l.shapes = open([(0.0, 50.0), (-50.0, 50.0), (-50.0, 0.0), (25.0, 0.0)], size);
            corner.layers.push(l);
            let mut l = Layer::new(master, 100.0);
            l.shapes = open([(0.0, 20.0), (-40.0, -30.0), (100.0, -30.0), (100.0, 20.0)], size);
            l.anchors.push(glyphcraft_model::Anchor::new("origin", 0.0, 0.0));
            cap.layers.push(l);
        }
        plain.glyphs = GlyphTable::from_glyphs(plain.glyphs.iter().cloned().chain([c, corner, cap].map(Arc::new)).collect());
        let mut f = plain.clone();
        for (name, hint) in
            [("a", CornerHint::new("_corner.one", 0, 3).to_hint()), ("b", CapHint { fit: true, ..CapHint::new("_cap.flag", 0, 1) }.to_hint())]
        {
            for l in &mut f.glyph_mut(name).unwrap().layers {
                l.info.hints.push(hint.clone());
            }
        }
        let outline = |view: &Font, name: &str| view.outline(name, &view.masters.first().unwrap().id).unwrap();
        let whole = |f: &Font| instance_font_with_notes(f, 0, &options_for(f, 0).unwrap()).unwrap().0;
        let (whole, plain) = (whole(&f), whole(&plain));
        let f = Arc::new(f);
        for name in ["a", "b", "c"] {
            let expected = outline(&whole, name);
            assert_ne!(expected, outline(&plain, name), "{name} has something attached");
            let asked = [name.to_string()];
            let mut cache = InterpCache::new();
            let views = [
                cache.location_drawings(&f, 1, &[500.0], &asked).unwrap(),
                cache.location_view(&f, 1, &[500.0], &asked).unwrap(),
                cache.instance_view(&f, 1, 0, &asked).unwrap(),
            ];
            for (i, view) in views.iter().enumerate() {
                assert_eq!(outline(view, name), expected, "{name} in view {i}");
            }
        }
    }

    /// A glyph that was drawn as paths follows its part also once that needs no layers of its own any more.
    #[test]
    fn a_part_that_loses_its_layers_leaves_no_old_picture() {
        let mut f = font_with_parts();
        let mut side = Layer::new("black", 900.0);
        side.id = "side".into();
        side.shapes = vec![Shape::Path(Path::rect(0.0, 0.0, 900.0, 700.0))];
        f.glyph_mut("b").unwrap().layers.push(side);
        for l in &mut f.glyph_mut("d").unwrap().layers {
            for shape in &mut l.shapes {
                if let Shape::Component(c) = shape {
                    c.info.master_id = Some("side".into());
                }
            }
        }
        for l in &mut f.glyph_mut("c").unwrap().layers {
            for shape in &mut l.shapes {
                if let Shape::Component(c) = shape {
                    c.info.smart_values.clear();
                }
            }
        }
        let f = Arc::new(f);
        let names = ["c".to_string(), "d".to_string()];
        type Change = fn(&mut Font);
        let changes: [(&str, &str, Change); 3] = [
            ("the pinned layer goes", "d", |f| f.glyph_mut("b").unwrap().layers.retain(|l| l.id != "side")),
            ("the last property goes", "c", |f| f.glyph_mut("_smart.bar").unwrap().info.parts.clear()),
            ("the part goes", "c", |f| drop(f.glyphs.remove("_smart.bar"))),
        ];
        for (what, host, change) in changes {
            let shapes = |cache: &mut InterpCache, f: &Arc<Font>, revision: u64| {
                let layer = cache.instance_layer(f, revision, host, 0).unwrap();
                let view = cache.instance_view(f, revision, 0, &names).unwrap();
                (layer.shapes.clone(), view.glyph(host).unwrap().layers[0].shapes.clone())
            };
            let mut cache = InterpCache::new();
            let before = shapes(&mut cache, &f, 1);
            let mut edited = Font::clone(&f);
            change(&mut edited);
            let edited = Arc::new(edited);
            let after = shapes(&mut cache, &edited, 2);
            assert_ne!(after, before, "{what}");
            assert_eq!(after, shapes(&mut InterpCache::new(), &edited, 1), "{what}");
        }
    }

    /// What a corner of a part is made of counts as well, and only for the glyphs that are kept.
    #[test]
    fn a_glyph_is_drawn_with_the_parts_of_what_its_part_attaches() {
        let mut f = font_with_parts();
        let hint = glyphcraft_model::corner::CornerHint::new("_corner.one", 0, 3).to_hint();
        f.glyph_mut("_smart.bar").unwrap().layers[0].info.hints.push(hint);
        let mut corner = Glyph::new("_corner.one");
        let mut l = Layer::new("thin", 100.0);
        l.shapes = vec![Shape::Component(Component::new("a", 0.0, 0.0))];
        corner.layers.push(l);
        f.glyphs = GlyphTable::from_glyphs(f.glyphs.iter().cloned().chain([Arc::new(corner)]).collect());
        let with = |kept: &[&str], changed: &str| drawn_with(&f, &kept.iter().copied().collect(), &[changed.to_string()]);
        assert_eq!(with(&["c", "d"], "a"), ["c"]);
        assert_eq!(with(&["c", "d"], "b"), ["d"]);
        assert!(with(&["d"], "a").is_empty());
    }

    #[test]
    fn location_drawings_are_those_of_the_location_view() {
        let ruled = Arc::new(font_with_a_rule());
        let drawn = |view: &Font| -> Vec<(String, Vec<Layer>)> { view.glyphs.iter().map(|g| (g.name.clone(), g.layers.clone())).collect() };
        for (f, at, names) in [
            (font(), 300.0, vec!["a"]),
            (Arc::clone(&ruled), 300.0, vec!["a", "b", "c"]),
            (Arc::clone(&ruled), 700.0, vec!["a", "b", "c"]),
            (ruled, 700.0, vec!["c", "d"]),
        ] {
            let names: Vec<String> = names.into_iter().map(String::from).collect();
            let mut cache = InterpCache::new();
            let view = cache.location_view(&f, 1, &[at], &names).unwrap();
            let drawings = cache.location_drawings(&f, 1, &[at], &names).unwrap();
            assert_eq!(drawn(&drawings), drawn(&view), "{names:?} at {at}");
            assert!(!drawings.glyphs.is_empty() && drawings.glyph("d").is_none());
            assert_eq!(drawings.masters.first().map(|m| &m.id), view.masters.first().map(|m| &m.id));
        }
        assert!(InterpCache::new().location_drawings(&font(), 1, &[f64::NAN], &["a".to_string()]).is_err());
    }

    #[test]
    fn what_the_drawings_at_a_location_share_outlasts_an_edit_to_a_glyph() {
        let mut f = font_with_a_rule();
        let mut cache = InterpCache::new();
        let names = ["a".to_string(), "b".to_string()];
        let mut widths = |f: &Font, revision: u64| {
            let view = cache.location_drawings(&Arc::new(f.clone()), revision, &[700.0], &names).unwrap();
            let id = &view.masters.first().unwrap().id;
            let widths: Vec<f64> = view.glyphs.iter().map(|g| g.layer(id).unwrap().width).collect();
            (widths, Arc::clone(&cache.location_bases.front().unwrap().1))
        };
        let (before, base) = widths(&f, 1);
        assert_eq!(before, [600.0, 350.0], "the rule swaps the two");
        f.glyphs.get_mut("a").unwrap().layers.iter_mut().for_each(|l| l.width += 10.0);
        f.kerning = Arc::new(Kerning { ltr: KernTable(vec![MasterKerning { master: "thin".into(), firsts: Vec::new() }]), ..Kerning::default() });
        let (after, kept) = widths(&f, 2);
        assert_eq!(after, [600.0, 360.0]);
        assert!(Arc::ptr_eq(&base, &kept));
        Arc::make_mut(&mut f.extra).insert(Family::Designspace, "document", Value::String("<designspace/>".into()));
        let (unruled, _) = widths(&f, 3);
        assert_eq!(unruled, [360.0, 600.0], "without the rule nothing is swapped");
        Arc::make_mut(&mut f.masters).iter_mut().filter(|m| m.id == "black").for_each(|m| m.location = PerAxis::as_read(vec![700.0]));
        assert_eq!(widths(&f, 4).0, [410.0, 700.0], "the black drawing now stands there");
    }

    #[test]
    fn an_edit_to_one_glyph_keeps_the_other_glyphs_entries() {
        let f = font();
        let mut cache = InterpCache::new();
        let a = cache.instance_layer(&f, 1, "a", 0).unwrap();
        let b = cache.instance_layer(&f, 1, "b", 0).unwrap();
        assert_eq!((width(&a), width(&b)), (300.0, 500.0));
        let compat_b = cache.compat(&f, 1, "b").unwrap();
        let ds = cache.designspace(&f, 1).unwrap();

        // Edit `a` only, as a command does: a new font sharing every other `Arc`.
        let mut edited = Font::clone(&f);
        let mut g = Glyph::clone(edited.glyphs.get("a").unwrap());
        g.layers[1].width = 600.0;
        let at = edited.glyphs.position("a").unwrap();
        let mut glyphs: Vec<Arc<Glyph>> = edited.glyphs.iter().cloned().collect();
        glyphs[at] = Arc::new(g);
        edited.glyphs = GlyphTable::from_glyphs(glyphs);
        let edited = Arc::new(edited);

        let a2 = cache.instance_layer(&edited, 2, "a", 0).unwrap();
        assert_eq!(width(&a2), 400.0, "the edited glyph is interpolated again");
        assert!(Arc::ptr_eq(&cache.instance_layer(&edited, 2, "b", 0).unwrap(), &b), "the other glyph's layer is kept");
        assert!(Arc::ptr_eq(&cache.compat(&edited, 2, "b").unwrap(), &compat_b));
        assert!(Arc::ptr_eq(&cache.designspace(&edited, 2).unwrap(), &ds), "the designspace is kept");

        // An edit to one glyph leaves one glyph to check, however little work a pass may do.
        assert!(cache.known_compat(&edited, 2, "a").is_none(), "the edited glyph waits for its check");
        assert!(!cache.check_some(&edited, 2, &[], true, 0), "it is the only one");

        // A change to the masters drops everything.
        let mut moved = Font::clone(&edited);
        Arc::make_mut(&mut moved.masters)[1].location = PerAxis::as_read(vec![700.0]);
        let moved = Arc::new(moved);
        assert!(!Arc::ptr_eq(&cache.designspace(&moved, 3).unwrap(), &ds));
        assert!(!Arc::ptr_eq(&cache.instance_layer(&moved, 3, "b", 0).unwrap(), &b));
    }

    /// A host is checked again when the corner glyph it names changes.
    #[test]
    fn an_edit_to_a_corner_glyph_drops_its_hosts_compatibility() {
        let mut f = Font::clone(&font());
        let mut host = Glyph::clone(&glyph("a", 100.0, 300.0));
        // Node 0 of the closed path is the last in file order.
        host.layers[0].info.hints.push(glyphcraft_model::corner::CornerHint::new("_corner.one", 0, 3).to_hint());
        f.glyphs = GlyphTable::from_glyphs(vec![Arc::new(host), glyph("b", 200.0, 600.0)]);
        let f = Arc::new(f);
        let mut cache = InterpCache::new();
        assert!(cache.compat(&f, 1, "a").unwrap().ok, "a corner glyph the font lacks is left out");

        let mut corner = Glyph::new("_corner.one");
        for master in ["thin", "black"] {
            let mut l = Layer::new(master, 100.0);
            let points = [(0.0, 50.0), (-50.0, 50.0), (-50.0, 0.0), (25.0, 0.0)];
            let nodes = points.iter().map(|&(x, y)| glyphcraft_model::Node::new(x, y, glyphcraft_model::NodeKind::Line)).collect();
            l.shapes = vec![Shape::Path(Path::new(false, nodes))];
            corner.layers.push(l);
        }
        let mut glyphs: Vec<Arc<Glyph>> = f.glyphs.iter().cloned().collect();
        glyphs.push(Arc::new(corner));
        let mut edited = Font::clone(&f);
        edited.glyphs = GlyphTable::from_glyphs(glyphs);
        assert!(!cache.compat(&Arc::new(edited), 2, "a").unwrap().ok, "the corner is on one master only");
    }

    /// A font of many glyphs is checked in slices: the glyphs asked for come first, the rest wait for later passes, and
    /// an edit of one glyph leaves only that glyph to check.
    #[test]
    fn a_large_font_is_checked_in_slices_with_the_glyphs_in_view_first() {
        let count = 3_000;
        let name = |i: usize| format!("g{i}");
        let mut f = Font::clone(&font());
        // Glyph 2,990 has a second path on Black.
        let mut glyphs: Vec<Arc<Glyph>> = (0..count).map(|i| glyph(&name(i), 100.0, 300.0)).collect();
        let mut broken = Glyph::clone(&glyphs[2_990]);
        broken.layers[1].shapes.push(Shape::Path(Path::rect(400.0, 0.0, 500.0, 700.0)));
        glyphs[2_990] = Arc::new(broken);
        f.glyphs = GlyphTable::from_glyphs(glyphs.clone());
        let f = Arc::new(f);
        let mut cache = InterpCache::new();
        let in_view: Vec<String> = (2_980..3_000).map(name).collect();
        let work = 20 * check_work(&glyphs[0]);
        assert!(cache.check_some(&f, 1, &in_view, true, work), "the rest of the font waits");
        assert!(in_view.iter().all(|n| cache.known_compat(&f, 1, n).is_some()), "every glyph in view is answered");
        let (bad, waiting) = cache.known_incompatible(&f, 1);
        assert_eq!(bad.into_iter().collect::<Vec<_>>(), [name(2_990)]);
        assert!((count - 22..=count - 20).contains(&waiting), "one pass checks the glyphs in view and no more: {waiting} wait");
        let reason = cache.reason(&f, 1, &name(2_990)).unwrap();
        assert_eq!(&*reason, "thin and black differ: 1 shape against 2");
        assert!(cache.reason(&f, 1, &name(2_980)).is_none());

        let mut passes = 1;
        while cache.check_some(&f, 1, &[], true, work) {
            passes += 1;
            assert!(passes < count, "the passes come to an end");
        }
        assert_eq!(cache.known_incompatible(&f, 1).1, 0);
        assert!(cache.all_checked, "later passes look at no glyph");

        let mut edited = Font::clone(&f);
        glyphs[7] = glyph(&name(7), 120.0, 300.0);
        edited.glyphs = GlyphTable::from_glyphs(glyphs);
        let edited = Arc::new(edited);
        assert_eq!(cache.known_incompatible(&edited, 2).1, 1, "one glyph is checked again");
        assert!(Arc::ptr_eq(&cache.reason(&edited, 2, &name(2_990)).unwrap(), &reason), "the other glyphs' reasons are kept");
        assert!(!cache.check_some(&edited, 2, &[], true, 0), "one pass does it");
    }

    #[test]
    fn a_glyph_is_unmatched_by_its_drawings_and_not_by_its_anchors() {
        let changed = |name: &str, change: fn(&mut Glyph)| {
            let mut g = Glyph::clone(&glyph(name, 100.0, 300.0));
            change(&mut g);
            Arc::new(g)
        };
        let anchor = |g: &mut Glyph| g.layers[1].anchors.push(glyphcraft_model::Anchor::new("top", 100.0, 700.0));
        let mut f = Font::clone(&font());
        f.glyphs = GlyphTable::from_glyphs(vec![
            changed("fine", |_| {}),
            changed("anchor", anchor),
            changed("path", |g| g.layers[1].shapes.push(Shape::Path(Path::rect(400.0, 0.0, 500.0, 700.0)))),
            changed("empty", |g| g.layers[1].shapes.clear()),
            changed("absent", |g| g.layers.truncate(1)),
            changed("undrawn", |g| {
                g.layers.truncate(1);
                g.layers[0].shapes.clear();
            }),
        ]);
        let f = Arc::new(f);
        let mut cache = InterpCache::new();
        assert!(!cache.check_some(&f, 1, &[], true, usize::MAX));
        assert!(cache.known_incompatible(&f, 1).0.contains("anchor"));
        let mut unmatched: Vec<String> = cache.known_unmatched(&f, 1).into_iter().collect();
        unmatched.sort();
        assert_eq!(unmatched, ["absent", "empty", "path"]);
    }

    #[test]
    fn an_instance_view_holds_the_glyphs_and_their_components_under_its_own_master() {
        let mut f = Font::clone(&font());
        let mut composite = Glyph::new("c");
        for master in ["thin", "black"] {
            let mut l = Layer::new(master, 500.0);
            l.shapes = vec![Shape::Component(glyphcraft_model::Component::new("a", 0.0, 0.0))];
            composite.layers.push(l);
        }
        f.glyphs.push(composite);
        let f = Arc::new(f);
        let mut cache = InterpCache::new();
        let view = cache.instance_view(&f, 1, 0, &["c".to_string()]).unwrap();
        let id = view_master_id(0);
        assert_eq!(view.masters.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), [id.as_str()]);
        assert_eq!(view.glyphs.iter().map(|g| g.name.as_str()).collect::<Vec<_>>(), ["c", "a"]);
        assert_eq!(view.glyph("a").unwrap().layer(&id).unwrap().width, 300.0);
        assert!(Arc::ptr_eq(&cache.instance_view(&f, 1, 0, &["c".to_string()]).unwrap(), &view), "the view is kept");
        assert!(cache.instance_view(&f, 1, 5, &["c".to_string()]).is_err());
    }

    #[test]
    fn a_stopped_view_is_cancelled_and_leaves_no_glyph_marked_as_failed() {
        let f = font();
        let mut cache = InterpCache::new();
        // Keeps the instance's master and kerning, so the next view stops at its glyphs.
        cache.instance_view(&f, 1, 0, &["a".to_string()]).unwrap();
        let asked = ["b".to_string()];
        let stopped = glyphcraft_compile::stop::with(Some(std::rc::Rc::new(|| true)), || cache.instance_view(&f, 1, 0, &asked));
        assert!(matches!(stopped, Err(InterpError::Cancelled)), "{:?}", stopped.err());
        assert!(cache.instance_view(&f, 1, 0, &asked).unwrap().glyph("b").is_some());
    }
}
