//! What feature code is compiled for, and the values its tokens read there (M8.5).
//!
//! Rows: `token.numberValue.simple`, `token.glyphProperty.layerChoice`,
//! `fontInfo.numbers.tokensInterpolate` (masters).
//!
//! [`MasterValues`] reads the master layer of each glyph: its width, its sidebearings as the
//! spacing crate measures them (slanted back in an italic master), its anchors (those passed on
//! from components when the caller gives an [`AnchorSource`]). The exported
//! glyphs are those whose export flag is on, in the font's order.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use glyphcraft_glyphquery::ClassResolver;
use glyphcraft_glyphquery::predicate::Predicate;
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Font, Layer, Master};
use glyphcraft_spacing::Field;

use crate::FeatureError;
use crate::fea_variable::FeatureAxes;

/// The build feature code is assembled, expanded and compiled for. Not the same as
/// `glyphcraft_model::Target`, which names what the outline compiler resolves: feature code also
/// has a variable-font target.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Target {
    /// The master with this id: a static export of it, or the Edit View preview.
    Master(String),
    /// The instance at this index of `Font::instances` (M9: interpolated values).
    Instance(usize),
    /// The variable font (M9: values per master location, `features::variable::lower`).
    Variable,
}

impl Target {
    pub fn is_variable(&self) -> bool {
        matches!(self, Target::Variable)
    }
}

/// A glyph metric a property token reads (`${glyph:width}`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GlyphMetric {
    Width,
    Lsb,
    Rsb,
    Tsb,
    Bsb,
}

impl GlyphMetric {
    /// The property name as tokens spell it (`width`, `LSB`); matched exactly.
    pub fn from_name(name: &str) -> Option<GlyphMetric> {
        match name {
            "width" => Some(GlyphMetric::Width),
            "LSB" => Some(GlyphMetric::Lsb),
            "RSB" => Some(GlyphMetric::Rsb),
            "TSB" => Some(GlyphMetric::Tsb),
            "BSB" => Some(GlyphMetric::Bsb),
            _ => None,
        }
    }
}

/// The values tokens are evaluated against for one target. M8 implements it for a master
/// ([`MasterValues`]); M9 for instances and the variable font. Every number is finite.
pub trait TargetValues {
    fn target(&self) -> &Target;

    /// The number value `name` (Font Info › Masters › Number Values), or `None` when the font
    /// has no number of that name.
    fn number_value(&self, name: &str) -> Option<f64>;

    /// A metric of `glyph`'s layer for the target, or `None` for a glyph or layer that does not
    /// exist (or a vertical metric of a font without vertical metrics).
    fn glyph_metric(&self, glyph: &str, metric: GlyphMetric) -> Option<f64>;

    /// The position of anchor `anchor` of `glyph` for the target (after propagation), or `None`.
    fn anchor(&self, glyph: &str, anchor: &str) -> Option<(f64, f64)>;

    /// [`TargetValues::glyph_metric`] on the master at `master`, parallel to
    /// [`FeatureAxes::masters`]: what a property token of the variable font reads there.
    fn master_glyph_metric(&self, _master: usize, glyph: &str, metric: GlyphMetric) -> Option<f64> {
        self.glyph_metric(glyph, metric)
    }

    /// [`TargetValues::anchor`] on the master at `master`, as for
    /// [`TargetValues::master_glyph_metric`].
    fn master_anchor(&self, _master: usize, glyph: &str, anchor: &str) -> Option<(f64, f64)> {
        self.anchor(glyph, anchor)
    }

    /// The glyphs the target exports, in the font's order.
    fn glyphs(&self) -> &[String];

    /// The glyphs `predicate` selects for the target, in the font's order (`$[…]` tokens). An
    /// error is a message for the user.
    fn select(&self, predicate: &Predicate) -> Result<Vec<String>, String>;

    /// The axes and masters the variable feature syntax reads (`(wght:700) 14`, `condition`).
    /// Default: none, so any axis the code names is unknown.
    fn feature_axes(&self) -> FeatureAxes {
        FeatureAxes::default()
    }

    /// The target's internal location, parallel to [`TargetValues::feature_axes`]; empty for
    /// the variable font. A missing value is the axis origin.
    fn location(&self) -> Vec<f64> {
        Vec::new()
    }
}

/// The anchors of the glyphs of one master, by glyph name: `(name, x, y)`.
pub type AnchorMap = HashMap<String, Vec<(String, f64, f64)>>;

/// Where [`MasterValues`] reads anchors from: a master id to that master's anchors. A glyph the
/// map leaves out reads its layer's stored anchors. The compiler passes propagated anchors this
/// way, since this crate does not depend on `glyphcraft-components`.
pub type AnchorSource<'a> = Box<dyn Fn(&str) -> AnchorMap + 'a>;

/// [`TargetValues`] for one master: its number values, its layers' metrics through the spacing
/// crate's sidebearings, and its anchors: those of an [`AnchorSource`] when one is given
/// ([`MasterValues::with_anchors`]), else the layer's stored anchors.
pub struct MasterValues<'a> {
    target: Target,
    font: &'a Font,
    data: &'a GlyphData,
    master: &'a Master,
    glyphs: Vec<String>,
    anchors: Option<AnchorSource<'a>>,
    /// What `anchors` gave, by master id: each master is asked once.
    loaded: RefCell<HashMap<String, Rc<AnchorMap>>>,
    /// The feature classes `class(…)` reads, resolved once for every predicate token, with
    /// one work cap for all of them.
    classes: RefCell<ClassResolver<'a>>,
    /// The axes and location the variable feature syntax reads, when they are not the font's.
    feature_axes: Option<(FeatureAxes, Vec<f64>)>,
}

impl<'a> MasterValues<'a> {
    /// Refused: a master the font does not have.
    pub fn new(font: &'a Font, data: &'a GlyphData, master: &str) -> Result<Self, FeatureError> {
        let Some(found) = font.masters.iter().find(|m| m.id == master) else {
            return Err(FeatureError::Unsupported(format!("the font has no master `{master}`")));
        };
        let glyphs = font.glyphs.as_arcs().iter().filter(|g| g.export).map(|g| g.name.clone()).collect();
        let classes = RefCell::new(ClassResolver::new(font, data, Some(found.id.as_str())));
        Ok(Self {
            target: Target::Master(master.to_string()),
            font,
            data,
            master: found,
            glyphs,
            anchors: None,
            loaded: RefCell::default(),
            classes,
            feature_axes: None,
        })
    }

    /// The values of the variable font whose origin is this master: the variable feature syntax
    /// becomes condition sets and variable values, and number tokens that differ between the
    /// masters stay for the feature compiler to resolve at each master.
    pub fn for_variable_font(mut self) -> Self {
        self.target = Target::Variable;
        self
    }

    /// [`MasterValues::for_variable_font`] of the variable font whose masters `layout` holds, so that the code is read
    /// against the axes `crate::var_info::VariableFeatures::new` compiles it with.
    pub fn for_layout(self, layout: &crate::var_layout::VarLayout) -> Self {
        let (axes, location) = (FeatureAxes::of_layout(self.font, layout), self.location());
        self.with_feature_axes(axes, location).for_variable_font()
    }

    /// Reads anchors from `source` (propagated anchors) before the layers' stored ones.
    pub fn with_anchors(mut self, source: AnchorSource<'a>) -> Self {
        self.anchors = Some(source);
        self
    }

    /// Reads the variable feature syntax against `axes` at internal `location` instead of the
    /// font's own axes and the master's location: for an interpolated instance font, whose
    /// single master is not the source's origin.
    pub fn with_feature_axes(mut self, axes: FeatureAxes, location: Vec<f64>) -> Self {
        self.feature_axes = Some((axes, location));
        self
    }

    pub fn font(&self) -> &'a Font {
        self.font
    }

    pub fn glyph_data(&self) -> &'a GlyphData {
        self.data
    }

    /// The layer of `glyph` for `master`.
    fn layer(&self, glyph: &str, master: &Master) -> Option<&'a Layer> {
        self.font.glyph(glyph)?.layer(&master.id)
    }

    /// The anchors the source gives for `master`; `None` without a source.
    fn anchors_of(&self, master: &Master) -> Option<Rc<AnchorMap>> {
        let source = self.anchors.as_ref()?;
        if let Some(found) = self.loaded.borrow().get(&master.id) {
            return Some(Rc::clone(found));
        }
        let made = Rc::new(source(&master.id));
        self.loaded.borrow_mut().insert(master.id.clone(), Rc::clone(&made));
        Some(made)
    }

    fn metric_on(&self, master: &Master, glyph: &str, metric: GlyphMetric) -> Option<f64> {
        let glyph = self.font.glyph(glyph)?;
        let layer = glyph.layer(&master.id)?;
        let field = match metric {
            GlyphMetric::Width => Field::Width,
            GlyphMetric::Lsb => Field::Left,
            GlyphMetric::Rsb => Field::Right,
            GlyphMetric::Tsb => Field::Top,
            GlyphMetric::Bsb => Field::Bottom,
        };
        glyphcraft_spacing::glyph_metric(self.font, glyph, layer, field).ok().flatten().filter(|v| v.is_finite())
    }

    fn anchor_on(&self, master: &Master, glyph: &str, anchor: &str) -> Option<(f64, f64)> {
        let layer = self.layer(glyph, master)?;
        let passed = self.anchors_of(master);
        // A name stored twice reads its last position, as the mark writer does.
        let (x, y) = match passed.as_ref().and_then(|map| map.get(glyph)) {
            Some(list) => list.iter().rev().find(|(n, ..)| n == anchor).map(|&(_, x, y)| (x, y))?,
            None => layer.anchors.iter().rev().find(|a| a.name == anchor).map(|a| (a.x, a.y))?,
        };
        (x.is_finite() && y.is_finite()).then_some((x, y))
    }
}

impl TargetValues for MasterValues<'_> {
    fn target(&self) -> &Target {
        &self.target
    }

    fn number_value(&self, name: &str) -> Option<f64> {
        let index = self.font.numbers.iter().position(|n| n.name == name)?;
        // A master that stores fewer values than the font has names reads zero for the others.
        let value = self.master.number_values.get(index).copied().unwrap_or(0.0);
        Some(if value.is_finite() { value } else { 0.0 })
    }

    fn glyph_metric(&self, glyph: &str, metric: GlyphMetric) -> Option<f64> {
        self.metric_on(self.master, glyph, metric)
    }

    fn anchor(&self, glyph: &str, anchor: &str) -> Option<(f64, f64)> {
        self.anchor_on(self.master, glyph, anchor)
    }

    fn master_glyph_metric(&self, master: usize, glyph: &str, metric: GlyphMetric) -> Option<f64> {
        self.metric_on(self.font.masters.get(master)?, glyph, metric)
    }

    fn master_anchor(&self, master: usize, glyph: &str, anchor: &str) -> Option<(f64, f64)> {
        self.anchor_on(self.font.masters.get(master)?, glyph, anchor)
    }

    fn glyphs(&self) -> &[String] {
        &self.glyphs
    }

    /// Layer attributes read this master; `class(…)` reads the font's enabled feature classes;
    /// non-exporting glyphs are left out.
    fn select(&self, predicate: &Predicate) -> Result<Vec<String>, String> {
        let master = Some(self.master.id.as_str());
        let wanted = predicate.classes();
        let classes = {
            let mut resolver = self.classes.try_borrow_mut().map_err(|_| "the feature classes are already being read".to_string())?;
            resolver.classes(Some(wanted.as_slice())).map_err(|e| e.to_string())?
        };
        // The compatibility check is worked out only for a predicate that reads it.
        let incompatible =
            if predicate.reads(&glyphcraft_glyphquery::predicate::Attr::MasterCompatible) { incompatible_glyphs(self.font) } else { HashSet::new() };
        // Anchors are passed on only for a predicate that reads them.
        let anchors = if predicate.reads_anchors() { self.anchors_of(self.master) } else { None };
        let mut env = glyphcraft_glyphquery::Env::new(self.font, self.data, master).map_err(|e| e.to_string())?;
        if let Some(anchors) = &anchors {
            env = env.with_anchors(anchors);
        }
        let env = env.with_classes(classes).with_incompatible(&incompatible);
        let names = glyphcraft_glyphquery::predicate::evaluate(predicate, &env).map_err(|e| e.to_string())?;
        Ok(names.into_iter().filter(|n| self.font.glyph(n).is_some_and(|g| g.export)).collect())
    }

    fn feature_axes(&self) -> FeatureAxes {
        match &self.feature_axes {
            Some((axes, _)) => axes.clone(),
            None => FeatureAxes::from_font(self.font),
        }
    }

    fn location(&self) -> Vec<f64> {
        if let Some((_, location)) = &self.feature_axes {
            return location.clone();
        }
        (0..self.font.axes.len()).map(|i| glyphcraft_model::axes::design_value(&self.master.location, i)).collect()
    }
}

/// The glyphs whose masters cannot interpolate, as `interpolation.checkCompatibility` finds them
/// (a glyph whose sources cannot be read counts as incompatible); none without a usable
/// designspace.
fn incompatible_glyphs(font: &Font) -> HashSet<String> {
    let Ok(ds) = glyphcraft_interp::Designspace::new(font) else { return HashSet::new() };
    let pairs = glyphcraft_interp::compat::scope(font, &ds);
    font.glyphs
        .iter()
        .filter(|g| match glyphcraft_interp::GlyphSources::of(font, &ds, &g.name) {
            Ok(sources) => !glyphcraft_interp::compat::check_glyph(font, &sources, &pairs).ok,
            Err(_) => true,
        })
        .map(|g| g.name.clone())
        .collect()
}
