//! The compiler's view of a font: one master or instance, resolved.
//!
//! [`Font::resolve`] gives what every table builder of a compiler reads, and nothing else: the
//! glyphs in the font's order with the drawing of each at one location (contours as Bézier paths,
//! components as glyph name and transform), the metrics and names that apply there, and the font
//! information with the master's and instance's own properties and parameters in place of the
//! font's. It reads no [`crate::Extra`], keeps no node types, layers, guides or other editing data,
//! and is one-way: nothing is written back from it (`docs/spec/30-source-formats.md` › Compiler
//! view).
//!
//! Which drawing a glyph has at the location:
//!
//! | Target | Layer |
//! |---|---|
//! | a master | the glyph's master layer for it |
//! | an instance at a master's location | that master's layer |
//! | an instance between or beyond masters | none: an error; the compiler resolves the font `glyphcraft_interp` interpolates at the instance instead |
//!
//! Alternate layers (the ones with axis rules) and intermediate layers are not used: at a
//! master's location the master layer is the drawing; a variable font makes alternate layers
//! separate glyphs with feature variations. The result's notes say when a font has any.
//!
//! A static instance of a UFO or designspace source takes its font information as fontmake's
//! instancer gives it (ufo2ft's `Instantiator`, glyphsLib's `apply_instance_data_to_ufo`, both
//! read for this port; ufo2ft MIT, glyphsLib Apache-2.0): the masters' names that belong to one
//! style ([`strip_instance_info`]) are left out unless the source has one master and the
//! instance sits at it, the style-map names come from the instance, and `usWeightClass` and
//! `usWidthClass` come from the instance's location on a `wght` or `wdth` axis
//! ([`location_class`]) unless the instance's own parameters set them.
//!
//! The master's alignment zones and stems come along for PostScript hinting values; the
//! zones as blue values follow glyphsLib's `to_ufo_blue_values` (Apache-2.0, see `NOTICE`).
//!
//! Glyphs come in export order ([`crate::glyph_order`]: the `glyphOrder` parameter, then stored
//! order). Each carries the production name and categories it stores; [`Resolved::apply_glyph_data`]
//! fills the ones it does not store from the glyph database, as both reference compilers do for
//! the reference's format. A UFO states its production names and categories in its own lib, so
//! its glyphs get nothing from the database.

use std::collections::HashSet;
use std::sync::Arc;

use glyphcraft_geom::{Affine, BezPath, Point};

use glyphcraft_glyphdata::GlyphData;

use crate::mark_widths::MarkWidths;
use crate::master_lists::{FAMILY_NAMES, SELECTION_FLAGS, Stated, default_text, merged_names, remove_default, states_records};
use crate::param_names::{self, ParamKey, STYLE_FLAGS, canonical_params};
use crate::{
    AlignmentZone, Font, Glyph, Layer, Master, MetricDef, MetricValue, ModelError, Params, Properties, PropertyValue, Shape, SourceFormat, metric,
    param_flag,
};

/// The parameter that keeps source glyph names in compiled fonts.
pub const DONT_USE_PRODUCTION_NAMES: &str = "Don't use Production Names";

/// What to resolve.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// The master with this id.
    Master(String),
    /// The instance at this index of [`Font::instances`]. It must sit exactly at a master.
    Instance(usize),
}

/// One master or instance of a font, as a compiler reads it.
#[derive(Clone, Debug, PartialEq)]
pub struct Resolved {
    /// The format the font was read from. The two families of formats derive some table fields
    /// differently (the names, the style flags), as the reference compilers do.
    pub format: SourceFormat,
    pub units_per_em: u16,
    pub family_name: String,
    /// The master's name, or the instance's.
    pub style_name: String,
    pub version_major: u16,
    pub version_minor: u16,
    /// The id of the master whose layers are drawn.
    pub master: String,
    /// The design location, axis by axis in the font's axis order.
    pub location: Vec<f64>,
    /// The font's axes, with the location in user coordinates.
    pub axes: Vec<ResolvedAxis>,
    pub metrics: Metrics,
    /// The master's alignment zones, overshoots first ([`Font::alignment_zones`]).
    pub zones: Vec<AlignmentZone>,
    /// The master's horizontal stem widths (measured vertically, such as crossbars), in the
    /// order of the font's stem definitions.
    pub stems_h: Vec<f64>,
    /// The master's vertical stem widths.
    pub stems_v: Vec<f64>,
    /// The font's properties, with the master's and then the instance's of the same key in their
    /// place.
    pub properties: Properties,
    /// The font's enabled parameters, with the master's and then the instance's of the same name
    /// in their place, each under the name [`param_names::canonical_params`] gives it.
    pub params: Params,
    /// The font calls for vertical metrics: some layer has a vertical width or origin of its own, or a font made here has
    /// vertical kerning or a glyph ending in `.vert`.
    pub vertical_data: bool,
    /// The font's creation date, as the source states it.
    pub date: Option<String>,
    /// Style linking of the instance (none for a master).
    pub style: Option<StyleLinking>,
    /// The index of the instance in [`Font::instances`]; `None` for a master.
    pub instance: Option<usize>,
    /// An instance's weight as an OS/2 weight class would hold it (before rounding) and its width
    /// as a percentage of the normal width ([`crate::axes::instance_class_value`]); `None` for a
    /// master.
    pub instance_classes: Option<(f64, f64)>,
    /// The weight and width classes the static instance states for itself ([`stated_class`]), which win over its location.
    pub stated_classes: (Option<i64>, Option<i64>),
    /// Glyphs are written under their production names: neither the *Don't use Production
    /// Names* parameter nor the font's *Use Custom Naming* setting (`disablesNiceNames`) is on.
    pub production_names: bool,
    /// Every glyph of the font, in export order, exported or not.
    pub glyphs: Vec<ResolvedGlyph>,
    /// What resolving left out or chose, for the compile report.
    pub notes: Vec<String>,
}

/// The metrics at the location. Where the font has no value for one, the value its format means
/// takes its place ([`Metrics::defaults`]); the model itself keeps the value absent.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Metrics {
    pub ascender: f64,
    pub descender: f64,
    pub x_height: f64,
    pub cap_height: f64,
    /// Clockwise, in degrees, as the reference's format states it (OpenType's is the negative).
    pub italic_angle: f64,
}

impl Metrics {
    /// What a font of `format` means when a master has no value for a metric. The `.glyphs`
    /// format (and the native one, shaped like it) means fixed values: ascender 800, descender
    /// −200, x-height 500, cap height 700 (glyphsLib's master defaults, which fontc's reader
    /// follows). A UFO means fractions of the em (ufo2ft's `fontInfoData`): 0.8, −0.2, 0.5 and
    /// 0.7. The italic angle is 0 in both.
    pub fn defaults(format: SourceFormat, units_per_em: u16) -> Self {
        let upm = f64::from(units_per_em);
        if is_ufo_family(format) {
            Self { ascender: 0.8 * upm, descender: -0.2 * upm, x_height: 0.5 * upm, cap_height: 0.7 * upm, italic_angle: 0.0 }
        } else {
            Self { ascender: 800.0, descender: -200.0, x_height: 500.0, cap_height: 700.0, italic_angle: 0.0 }
        }
    }
}

/// Whether `format` is a UFO or a designspace (whose masters are UFOs).
pub fn is_ufo_family(format: SourceFormat) -> bool {
    matches!(format, SourceFormat::Ufo | SourceFormat::Ufoz | SourceFormat::Designspace)
}

/// An axis of the font at the location.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedAxis {
    /// The OpenType tag (the first four characters of a longer one).
    pub tag: String,
    /// The location on this axis, in user coordinates.
    pub user: f64,
    /// Whether the axis has a range (a variable font varies along it), not a single value.
    pub variable: bool,
}

/// An instance's style-linking settings.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StyleLinking {
    pub is_bold: bool,
    pub is_italic: bool,
    pub link_style: Option<String>,
}

/// One glyph at the location.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedGlyph {
    pub name: String,
    pub unicodes: Vec<u32>,
    /// Written to compiled fonts?
    pub export: bool,
    /// The production name the glyph states, or the glyph database's after
    /// [`Resolved::apply_glyph_data`].
    pub production_name: Option<String>,
    /// The category and subcategory (`Mark`, `Nonspacing`…) the glyph states, or the glyph
    /// database's after [`Resolved::apply_glyph_data`].
    pub category: Option<String>,
    pub sub_category: Option<String>,
    pub width: f64,
    /// The UFO states the advance 0 for this non-spacing mark, and `width` as drawn beside it
    /// ([`crate::mark_widths`]).
    pub no_advance: bool,
    /// The vertical advance, when the layer states one.
    pub vert_width: Option<f64>,
    /// The vertical origin, measured down from the ascender, when the layer states one.
    pub vert_origin: Option<f64>,
    /// The contours in shape order, each a closed or open Bézier path in font units. A closed
    /// contour that starts with a line ends with an explicit line back to its start
    /// ([`crate::Path::to_contour`]).
    pub contours: Vec<BezPath>,
    /// The components in shape order.
    pub components: Vec<ResolvedComponent>,
    pub anchors: Vec<(String, Point)>,
}

/// A reference to another glyph.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedComponent {
    pub base: String,
    pub transform: Affine,
    /// Its contours run the other way ([`crate::Component::is_reversed`]), which `glyf` cannot
    /// say: a glyph with such a component is written as contours.
    pub reversed: bool,
}

impl ResolvedGlyph {
    /// A glyph with no drawing.
    pub fn new(name: impl Into<String>, width: f64) -> Self {
        Self {
            name: name.into(),
            unicodes: Vec::new(),
            export: true,
            production_name: None,
            category: None,
            sub_category: None,
            width,
            no_advance: false,
            vert_width: None,
            vert_origin: None,
            contours: Vec::new(),
            components: Vec::new(),
            anchors: Vec::new(),
        }
    }
}

/// How close two design coordinates must be to count as the same location.
const SAME_LOCATION: f64 = 1e-9;

/// Blue values from alignment zones, as glyphsLib's `to_ufo_blue_values` writes them
/// (`builder/blue_values.py`, glyphsLib 6.15.0, Apache-2.0, see `NOTICE`): zones in ascending
/// order of position and size; a zone at 0 or of positive size goes to `BlueValues`, the rest to
/// `OtherBlues`, each as its two edges in ascending order. Values that are not finite are kept;
/// callers check them.
pub fn blue_values(zones: &[AlignmentZone]) -> (Vec<f64>, Vec<f64>) {
    let mut sorted = zones.to_vec();
    // Python's sort of (position, size) pairs: stable, and `-0` equals `0` as there.
    let cmp = |a: f64, b: f64| a.partial_cmp(&b).unwrap_or(std::cmp::Ordering::Equal);
    sorted.sort_by(|a, b| cmp(a.pos, b.pos).then(cmp(a.size, b.size)));
    let (mut blues, mut other) = (Vec::new(), Vec::new());
    for z in sorted {
        let list = if z.pos == 0.0 || z.size >= 0.0 { &mut blues } else { &mut other };
        let (a, b) = (z.pos, z.pos + z.size);
        list.extend(if a <= b { [a, b] } else { [b, a] });
    }
    (blues, other)
}

/// Whether a master's alignment zones or stem widths take the place of `p`, a list of a UFO's
/// `fontinfo.plist` that was kept as written ([`crate::Param::is_as_written`]). Its reader gives a master
/// such a list or zones and stems, never both, so those of a master that has both were set later.
/// Zones replace both lists of blue values, since one list of zones makes both. A list whose value
/// the user set ([`crate::Param::is_set_by_user`]) is never replaced: like any other custom
/// parameter it comes before the zones and stems, and the other list of blue values, if the user did
/// not set it too, is still the zones'. The writers and the compiler share this rule.
pub fn replaces_as_written(p: &crate::Param, zones: &[AlignmentZone], stems_h: &[f64], stems_v: &[f64]) -> bool {
    if !p.is_as_written() || p.is_set_by_user() {
        return false;
    }
    let set = |stems: &[f64]| stems.iter().any(|v| *v != 0.0);
    match p.name.as_str() {
        "postscriptBlueValues" | "postscriptOtherBlues" => !zones.is_empty(),
        "postscriptStemSnapH" => set(stems_h),
        "postscriptStemSnapV" => set(stems_v),
        _ => false,
    }
}

/// What [`Font::resolve_drawn`] asks for each glyph's layer: its whole drawing as contours, an
/// error, or `None` to take the layer's shapes as they are.
pub type DrawLayer<'a> = dyn FnMut(&Glyph, &Layer) -> Option<Result<Vec<BezPath>, String>> + 'a;

/// The key of a master's `extra` (designspace family) for a source that names a layer of a UFO that no
/// source uses through its default layer: a dictionary whose `layer` is the layer's name in the files.
/// The master has the font information, kerning and other data of that UFO, and the layer's glyphs.
pub const OWN_LAYER: &str = "ownLayer";

impl Master {
    /// The UFO layer this master of a designspace was read from in the place of its UFO's default
    /// layer ([`OWN_LAYER`]).
    pub fn own_layer(&self) -> Option<&str> {
        self.extra.get(crate::Family::Designspace, OWN_LAYER)?.as_dict()?.get("layer")?.as_str()
    }
}

impl Font {
    /// States the heights a master has no value for: ascender, cap height, x-height and descender, as the font's format means
    /// them ([`Metrics::defaults`]), which is what an export has. For a font that goes where leaving one out means something
    /// else, or can't be written. `defined` leaves alone what the font has no definition of. A source that gives only glyphs has
    /// no heights and gets none. Whether anything was stated.
    pub fn state_left_out_heights(&mut self, defined: bool) -> bool {
        let d = Metrics::defaults(self.source.format, self.units_per_em);
        let gives: Vec<bool> = self.masters.iter().map(|m| m.own_layer().is_none() && !self.gives_only_glyphs(m)).collect();
        let mut stated = false;
        for (kind, pos) in
            [(metric::ASCENDER, d.ascender), (metric::CAP_HEIGHT, d.cap_height), (metric::X_HEIGHT, d.x_height), (metric::DESCENDER, d.descender)]
        {
            let id = |font: &Font| font.metrics.iter().find(|d| d.is_plain(kind)).map(|d| d.id);
            let lacks = |m: &Master, id: Option<crate::MetricId>| id.is_none_or(|id| m.metric_values.on(id).is_none());
            let known = id(self);
            if (defined && known.is_none()) || !self.masters.iter().zip(&gives).any(|(m, gives)| *gives && lacks(m, known)) {
                continue;
            }
            if known.is_none() {
                self.metrics.edit().push(MetricDef::new(kind));
            }
            let Some(id) = id(self) else { continue };
            for (m, _) in Arc::make_mut(&mut self.masters).iter_mut().zip(&gives).filter(|(m, gives)| **gives && lacks(m, Some(id))) {
                m.metric_values.set(id, MetricValue { pos, over: 0.0 });
            }
            stated = true;
        }
        stated
    }

    /// States each height that a master leaves out while it has a value for a later definition, as the font's format means it. A file
    /// has the values as a list, where one left out in the middle reads as 0. A UFO names its values, and its writer leaves these out.
    pub(crate) fn state_heights_in_gaps(&mut self) {
        if is_ufo_family(self.source.format) {
            return;
        }
        let d = Metrics::defaults(self.source.format, self.units_per_em);
        let heights =
            [(metric::ASCENDER, d.ascender), (metric::CAP_HEIGHT, d.cap_height), (metric::X_HEIGHT, d.x_height), (metric::DESCENDER, d.descender)];
        let places: Vec<(usize, crate::MetricId, f64)> = heights
            .into_iter()
            .filter_map(|(kind, pos)| {
                let place = self.metrics.iter().position(|d| d.is_plain(kind))?;
                Some((place, self.metrics.get(place)?.id, pos))
            })
            .collect();
        let gaps: Vec<Vec<(crate::MetricId, f64)>> = self
            .masters
            .iter()
            .map(|m| {
                // Values without a definition stand after all of those.
                let loose = m.metric_values.keys().any(|key| self.metrics.place(*key).is_none());
                let end = if loose { self.metrics.len() } else { self.metrics.iter().rposition(|d| m.metric_values.on(d.id).is_some()).unwrap_or(0) };
                let gives = m.own_layer().is_none() && !self.gives_only_glyphs(m);
                let left_out = |(place, id, _): &&(usize, crate::MetricId, f64)| gives && *place < end && m.metric_values.on(*id).is_none();
                places.iter().filter(left_out).map(|(_, id, pos)| (*id, *pos)).collect()
            })
            .collect();
        if gaps.iter().all(Vec::is_empty) {
            return;
        }
        for (m, gaps) in Arc::make_mut(&mut self.masters).iter_mut().zip(gaps) {
            gaps.into_iter().for_each(|(id, pos)| m.metric_values.set(id, MetricValue { pos, over: 0.0 }));
        }
    }

    /// A master's alignment zones as the reference reads a format 3 master: the overshoot of
    /// every metric but the italic angle that has one, in the font's metric order, then the
    /// master's other zones (glyphsLib's `GSFontMaster.alignmentZones`).
    pub fn alignment_zones(&self, master: &Master) -> Vec<AlignmentZone> {
        self.metrics
            .with(&master.metric_values)
            .filter(|(d, v)| d.kind != metric::ITALIC_ANGLE && v.over != 0.0)
            .map(|(_, v)| AlignmentZone { pos: v.pos, size: v.over })
            .chain(master.zones.iter().copied())
            .collect()
    }

    /// A master's stem widths of one direction, in the order of the font's stem definitions.
    pub fn stem_widths(&self, master: &Master, horizontal: bool) -> Vec<f64> {
        self.stems.with(&master.stem_values).filter(|(d, _)| d.horizontal == horizontal).map(|(_, v)| *v).collect()
    }

    /// A master's standard stem of one direction: its first width above zero. A stem definition without a width in the
    /// master holds 0 there. A master without a width has that of the list an export takes in place of stems: a source of a
    /// designspace whose stems do not answer to those of the default source keeps them as such a list.
    pub fn first_stem(&self, master: &Master, horizontal: bool) -> Option<f64> {
        let first = |widths: Vec<f64>| widths.into_iter().find(|v| v.is_finite() && *v > 0.0);
        first(self.stem_widths(master, horizontal)).or_else(|| {
            let name = if horizontal { "postscriptStemSnapH" } else { "postscriptStemSnapV" };
            let list = self.hint_list_master(master, name).params.get(name).or_else(|| self.info.params.get(name))?;
            first(crate::hint_list(name, list)?)
        })
    }

    /// The master whose list `name`, one of [`crate::HINT_LISTS`], an instance at `master` takes:
    /// `master`, or for a source that is a layer of another source's UFO, and so has no font
    /// information in the files, the master that UFO belongs to, unless `master` was given a list.
    pub fn hint_list_master<'a>(&'a self, master: &'a Master, name: &str) -> &'a Master {
        if master.params.0.iter().any(|p| !p.disabled && p.name == name) { master } else { self.ufo_master(master) }
    }

    /// The master whose UFO `master` of a designspace is in: another one for a source that is a layer of
    /// that one's UFO, else `master`.
    pub fn ufo_master<'a>(&'a self, master: &'a Master) -> &'a Master {
        let stated = |m: &'a Master, key: &str| m.extra.get(crate::Family::Designspace, key).and_then(glyphcraft_plist::Value::as_str);
        let Some(file) = stated(master, "filename").filter(|_| stated(master, "layer").is_some()) else { return master };
        // `./A.ufo` is `A.ufo`; the same spelling comes first, as in the designspace reader.
        let place = |f: &str| f.split('/').filter(|part| *part != ".").map(str::to_string).collect::<Vec<_>>();
        let mains = || self.masters.iter().filter(move |m| stated(m, "layer").is_none());
        mains()
            .find(|m| stated(m, "filename") == Some(file))
            .or_else(|| mains().find(|m| stated(m, "filename").is_some_and(|f| place(f) == place(file))))
            .unwrap_or(master)
    }

    /// Whether master `m` of a designspace gives a font its glyphs and nothing else: it is a layer of a
    /// UFO that no source uses through its default layer ([`Master::own_layer`]), and not the default
    /// source. As in ufo2ft, its font information, kerning and features count for nothing.
    pub fn gives_only_glyphs(&self, m: &Master) -> bool {
        let of_such = || m.extra.get(crate::Family::Designspace, "layer").is_some() && self.ufo_master(m).own_layer().is_some();
        if m.own_layer().is_some() { crate::axes::default_source(self).is_some_and(|d| d.id != m.id) } else { of_such() }
    }

    /// The master that a static build of this font uses when nothing else is asked for: the
    /// first one.
    pub fn default_target(&self) -> Result<Target, ModelError> {
        Ok(Target::Master(self.default_master()?.id.clone()))
    }

    /// The first master at `location` (design coordinates parallel to [`Font::axes`]); `None`
    /// when the location lies between or beyond the masters, where a static instance needs
    /// interpolation.
    pub fn master_at(&self, location: &[f64]) -> Option<&Master> {
        self.masters.iter().find(|m| {
            let place = m.location.in_order(&self.axes);
            (0..self.axes.len().max(place.len()).max(location.len()))
                .all(|a| (axis_value(&place, a) - axis_value(location, a)).abs() <= SAME_LOCATION)
        })
    }

    /// The font as a compiler reads it at `target` (see the module notes).
    ///
    /// The font is assumed valid ([`Font::check`]); a path that is not is still an error, not a
    /// panic.
    pub fn resolve(&self, target: &Target) -> Result<Resolved, ModelError> {
        self.resolve_drawn(target, &mut |_, _| None)
    }

    /// [`Font::resolve`], with `draw` asked first for the contours of each glyph's layer. Where it
    /// answers, its contours are the glyph's whole drawing (the layer's components included) in
    /// place of the layer's paths and components; an error it gives is the glyph's. A compiler
    /// passes the composite of strokes and masks here, which the model cannot compute.
    pub fn resolve_drawn(&self, target: &Target, draw: &mut DrawLayer<'_>) -> Result<Resolved, ModelError> {
        let mut notes = Vec::new();
        let (master, instance) = match target {
            Target::Master(id) => (self.master(id)?, None),
            Target::Instance(i) => {
                let inst = self.instances.get(*i).ok_or(ModelError::NoSuchInstance(*i))?;
                let label = if inst.name.is_empty() { format!("#{i}") } else { inst.name.clone() };
                if inst.kind.is_some() {
                    return Err(ModelError::NotStatic(label));
                }
                let master = self.master_at(&inst.location.in_order(&self.axes)).ok_or(ModelError::BetweenMasters(label))?;
                (master, Some(inst))
            }
        };

        let mut properties = self.info.properties.clone();
        let enabled = Params(self.info.params.0.iter().filter(|p| !p.disabled).cloned().collect());
        let mut params = canonical_params(&enabled);
        let ufo_instance = instance.is_some() && is_ufo_family(self.source.format);
        let lone = self.masters.len() == 1;
        if ufo_instance && !lone {
            // fontmake's instancer takes the default source's information and interpolates its
            // numbers; at a master, the numbers are that master's. So are the lists of blue values and
            // stem widths, which the instancer interpolates too. The flags of `fsSelection` are numbers here only:
            // the file states a list of bits, which comes from the default source.
            let own = |p: &&crate::Param| {
                let number = matches!(p.value, glyphcraft_plist::Value::Number(_)) && !SELECTION_FLAGS.contains(&p.name.as_str());
                number || crate::HINT_LISTS.contains(&p.name.as_str())
            };
            let mut numbers = Params(master.params.0.iter().filter(own).cloned().collect());
            for name in crate::HINT_LISTS {
                let of = self.hint_list_master(master, name);
                if of.id != master.id {
                    numbers.0.extend(of.params.0.iter().filter(|p| p.name == name).cloned());
                }
            }
            overlay(&mut properties, &mut params, &Properties::default(), &numbers, false);
        } else {
            let whole = is_ufo_family(self.source.format);
            if whole {
                notes.extend(crate::master_lists::taken_over(self, master));
            }
            overlay(&mut properties, &mut params, &master.properties, &master.params, whole);
        }
        if ufo_instance {
            // The embedding type is copied from the default source, so its file decides.
            let of_document = self.extra.get(crate::Family::Designspace, crate::axes::DEFAULT_SOURCE).filter(|_| !lone);
            let source = of_document.and_then(|_| crate::axes::default_source(self)).unwrap_or(master);
            for (param, _, value) in crate::ufo_instance::glyphs_defaults(self, &params, source) {
                params.set(param, value);
            }
            if !lone {
                let panose = crate::ufo_instance::shared_panose(self, params.get(crate::ufo_instance::PANOSE).is_some());
                match panose {
                    Some(digits) => params.set(crate::ufo_instance::PANOSE, digits),
                    None => {
                        params.remove(crate::ufo_instance::PANOSE);
                    }
                }
            }
        }
        if let Some(inst) = instance {
            if is_ufo_family(self.source.format) {
                strip_instance_info(&mut properties, &mut params, lone);
                for (tag, name) in [("wght", WEIGHT_CLASS), ("wdth", WIDTH_CLASS)] {
                    if let Some(class) = location_class(self, &inst.location.in_order(&self.axes), tag) {
                        params.set(name, glyphcraft_plist::Value::Number(glyphcraft_plist::Number::int(class)));
                    }
                }
            }
            overlay(&mut properties, &mut params, &inst.properties, &inst.params, false);
        }
        if instance.is_some() || master.params.get(STYLE_FLAGS).is_none() {
            params.remove(STYLE_FLAGS);
        }
        let style_name = match instance {
            Some(inst) if !inst.name.is_empty() => inst.name.clone(),
            _ => self.master_name(master).to_string(),
        };
        // A master's value list may be shorter than the definitions: a value it does not have is
        // absent, and the format's default applies (the editor shows it as zero).
        let defaults = Metrics::defaults(self.source.format, self.units_per_em);
        let pos = |kind: &str, default: f64| {
            self.metrics.iter().find(|d| d.is_plain(kind)).and_then(|d| master.metric_values.on(d.id)).map_or(default, |v| v.pos)
        };
        let metrics = Metrics {
            ascender: pos(metric::ASCENDER, defaults.ascender),
            descender: pos(metric::DESCENDER, defaults.descender),
            x_height: pos(metric::X_HEIGHT, defaults.x_height),
            cap_height: pos(metric::CAP_HEIGHT, defaults.cap_height),
            italic_angle: pos(metric::ITALIC_ANGLE, defaults.italic_angle),
        };
        let axes = (0..self.axes.len())
            .filter_map(|i| {
                let axis = self.axes.get(i)?;
                let user = match instance {
                    Some(inst) => crate::axes::instance_axis_value(self, i, inst),
                    None => crate::axes::mapping(self, i).to_user(master.location.design(&self.axes, i)),
                };
                let range = crate::axes::range(self, i);
                Some(ResolvedAxis { tag: axis.tag.chars().take(4).collect(), user, variable: range.minimum < range.maximum })
            })
            .collect();

        let marks = is_ufo_family(self.source.format).then(|| MarkWidths::of(self));
        let mut glyphs = Vec::with_capacity(self.glyphs.len());
        let (mut alternates, mut undrawable, mut missing) = (0usize, 0usize, Vec::new());
        // Such a source has the glyphs of its layer, whatever others its UFO has.
        let of_layer = master.own_layer().is_some() || self.gives_only_glyphs(master);
        for g in crate::glyph_order(self).into_iter().filter_map(|i| self.glyphs.as_arcs().get(i)) {
            let bad = |message: String| ModelError::BadOutline { glyph: g.name.clone(), message };
            let mut out = ResolvedGlyph::new(g.name.clone(), 0.0);
            out.unicodes.clone_from(&g.unicodes);
            out.export = g.export;
            if of_layer && g.layer(&master.id).is_none() {
                out.export = false;
            }
            let stated = |v: &Option<String>| v.clone().filter(|v| !v.is_empty());
            out.production_name = stated(&g.info.production);
            out.category = stated(&g.info.category);
            out.sub_category = stated(&g.info.sub_category);
            if g.layers.iter().any(|l| l.master == master.id && !l.is_master_layer() && !l.info.attrs.axis_rules.is_empty()) {
                alternates += 1;
            }
            let Some(layer) = crate::alternates::normal_layer(g, &master.id) else {
                if out.export {
                    missing.push(g.name.clone());
                }
                glyphs.push(out);
                continue;
            };
            out.width = layer.width;
            out.no_advance = marks.as_ref().is_some_and(|m| m.is_zero(g, layer));
            out.vert_width = layer.info.vert_width;
            out.vert_origin = layer.info.vert_origin;
            let shapes: &[Shape] = match draw(g, layer) {
                Some(drawn) => {
                    out.contours = drawn.map_err(bad)?.into_iter().filter(|c| !c.elements().is_empty()).collect();
                    undrawable += layer.shapes.iter().filter(|s| matches!(s, Shape::Raw(_))).count();
                    &[]
                }
                None => &layer.shapes,
            };
            for shape in shapes {
                match shape {
                    Shape::Path(p) => {
                        let contour = p.to_contour().map_err(bad)?;
                        if !contour.elements().is_empty() {
                            out.contours.push(contour);
                        }
                    }
                    Shape::Component(c) => {
                        if c.transform.numbers().iter().any(|v| !v.is_finite()) {
                            return Err(bad("a component transform is not a number".into()));
                        }
                        let transform = c.affine();
                        if !transform.as_coeffs().iter().all(|v| v.is_finite()) {
                            return Err(bad("a component transform is not a number".into()));
                        }
                        // A composite cannot refer to another master's drawing.
                        if crate::pinned::is_redirected(self, c, layer)
                            && let Ok(paths) = crate::pinned::component_paths(self, c, &master.id)
                        {
                            for p in paths {
                                let contour = p.to_contour().map_err(bad)?;
                                if !contour.elements().is_empty() {
                                    out.contours.push(contour);
                                }
                            }
                            continue;
                        }
                        out.components.push(ResolvedComponent { base: c.glyph.clone(), transform, reversed: c.is_reversed() });
                    }
                    Shape::Image(_) => {}
                    Shape::Raw(_) => undrawable += 1,
                }
            }
            out.anchors = layer.anchors.iter().map(|a| (a.name.clone(), Point::new(a.x, a.y))).collect();
            if !is_ufo_family(self.source.format) {
                apply_origin_anchor(&mut out);
            }
            glyphs.push(out);
        }
        if alternates > 0 {
            notes.push(format!(
                "{alternates} {glyphs} alternate layers for master `{}`; the master layers were used (a variable font makes alternate layers glyphs of their own with feature variations)",
                self.master_label(master), glyphs = crate::noun(alternates, "glyph has", "glyphs have")));
        }
        if undrawable > 0 {
            notes.push(format!(
                "{undrawable} {shapes} left out",
                shapes = crate::noun(
                    undrawable,
                    "shape that only its source format can describe (shape groups, unusual node types) was",
                    "shapes that only their source format can describe (shape groups, unusual node types) were"
                )
            ));
        }
        if !missing.is_empty() {
            let shown: Vec<&str> = missing.iter().take(5).map(String::as_str).collect();
            notes.push(format!(
                "{} {glyphs} written empty, without a layer for master `{}`: {}{}",
                missing.len(),
                self.master_label(master),
                shown.join(", "),
                if missing.len() > shown.len() { ", …" } else { "" },
                glyphs = crate::noun(missing.len(), "glyph was", "glyphs were")
            ));
        }

        let production_names =
            !params.get(DONT_USE_PRODUCTION_NAMES).and_then(param_flag).unwrap_or(false) && self.info.settings.disables_nice_names != Some(true);
        Ok(Resolved {
            format: self.source.format,
            units_per_em: self.units_per_em,
            family_name: self.family_name.clone(),
            style_name,
            version_major: self.version_major,
            version_minor: self.version_minor,
            master: master.id.clone(),
            location: instance.map_or(&master.location, |i| &i.location).in_order(&self.axes).into_owned(),
            axes,
            metrics,
            zones: self.alignment_zones(master),
            stems_h: self.stem_widths(master, true),
            stems_v: self.stem_widths(master, false),
            properties,
            params,
            vertical_data: self.glyphs.iter().flat_map(|g| &g.layers).any(|l| l.info.vert_width.is_some() || l.info.vert_origin.is_some())
                || (self.source.format == SourceFormat::Native
                    && (!self.kerning.vertical.is_empty() || self.glyphs.iter().any(|g| g.export && g.name.ends_with(".vert")))),
            date: self.info.date.clone(),
            style: instance.map(|i| StyleLinking { is_bold: i.is_bold, is_italic: i.is_italic, link_style: i.link_style.clone() }),
            instance: match target {
                Target::Instance(i) => Some(*i),
                Target::Master(_) => None,
            },
            instance_classes: instance.map(|i| (crate::axes::instance_class_value(i, "wght"), crate::axes::instance_class_value(i, "wdth"))),
            stated_classes: instance.map_or((None, None), |i| (stated_class(self, i, "wght"), stated_class(self, i, "wdth"))),
            production_names,
            glyphs,
            notes,
        })
    }
}

impl Resolved {
    /// Fills each glyph's production name, category and subcategory that the glyph does not
    /// store from `data`, field by field (`compile.productionNames`). Nothing for a UFO or a
    /// designspace: there the source's own maps are the only ones the compilers read.
    pub fn apply_glyph_data(&mut self, data: &GlyphData) {
        if is_ufo_family(self.format) {
            return;
        }
        for g in &mut self.glyphs {
            if g.production_name.is_some() && g.category.is_some() && g.sub_category.is_some() {
                continue;
            }
            let info = data.lookup(&g.name, &g.unicodes);
            if g.production_name.is_none() {
                g.production_name = Some(info.production_name.value);
            }
            if g.category.is_none() {
                g.category = info.category.map(|c| c.value.as_str().to_string());
            }
            if g.sub_category.is_none() {
                g.sub_category = info.sub_category.map(|c| c.value.as_str().to_string());
            }
        }
    }
}

/// The anchor that moves a layer's drawing (the reference's format; glyphsLib and fontc apply
/// it the same way).
pub const ORIGIN_ANCHOR: &str = "*origin";

/// Moves the drawing and the other anchors so that the `*origin` anchor's position becomes
/// (0, 0), and drops that anchor. The advance stays.
fn apply_origin_anchor(g: &mut ResolvedGlyph) {
    let Some(origin) = g.anchors.iter().rfind(|(n, _)| n == ORIGIN_ANCHOR).map(|(_, p)| *p) else { return };
    if !(origin.x.is_finite() && origin.y.is_finite()) {
        return;
    }
    let shift = Affine::translate((-origin.x, -origin.y));
    for c in &mut g.contours {
        c.apply_affine(shift);
    }
    for c in &mut g.components {
        c.transform = shift * c.transform;
    }
    g.anchors.retain(|(n, _)| n != ORIGIN_ANCHOR);
    for (_, p) in &mut g.anchors {
        *p = shift * *p;
    }
}

const WEIGHT_CLASS: &str = "weightClass";
const WIDTH_CLASS: &str = "widthClass";

/// Font information of a UFO's that names one style, as the model holds it (parameters, then
/// properties): fontmake's instancer leaves it out of a static instance between masters
/// (everything outside ufo2ft's `UFO_INFO_ATTRIBUTES_TO_COPY_TO_INSTANCES` that does not
/// interpolate).
const INSTANCE_OWN_PARAMS: &[&str] = &[
    "postscriptFontName",
    "postscriptFullName",
    "postscriptWeightName",
    "postscriptUniqueID",
    "preferredFamilyName",
    "openTypeNamePreferredFamilyName",
    "preferredSubfamilyName",
    "openTypeNamePreferredSubfamilyName",
    "compatibleFullName",
    "openTypeNameCompatibleFullName",
    "WWSFamilyName",
    "openTypeNameWWSFamilyName",
    "WWSSubfamilyName",
    "openTypeNameWWSSubfamilyName",
    "uniqueID",
    "openTypeNameUniqueID",
    "macintoshFONDName",
    "macintoshFONDFamilyID",
    "woffMetadataUniqueID",
    "year",
];
const INSTANCE_OWN_PROPERTIES: &[&str] = &[
    "postscriptFontName",
    "postscriptFullName",
    "postscriptFullNames",
    "preferredFamilyNames",
    "preferredSubfamilyNames",
    "compatibleFullNames",
    "WWSFamilyName",
    "WWSSubfamilyName",
    "uniqueID",
];
/// The style-map names, which an instance of a designspace always states (its reader fills what
/// the document leaves out).
const STYLE_MAP_PARAMS: [&str; 2] = ["styleMapFamilyName", "styleMapStyleName"];
const STYLE_MAP_PROPERTIES: [&str; 2] = ["styleMapFamilyNames", "styleMapStyleNames"];

/// Removes from a UFO-family source's font or master information what a static instance does
/// not take from it: the style-map names always, and the other names of one style
/// ([`INSTANCE_OWN_PARAMS`]) unless `lone` (the source has one master and the instance sits at
/// it, where fontmake copies all of the master's information).
pub fn strip_instance_info(properties: &mut Properties, params: &mut Params, lone: bool) {
    let (own_params, own_properties): (&[&str], &[&str]) = if lone { (&[], &[]) } else { (INSTANCE_OWN_PARAMS, INSTANCE_OWN_PROPERTIES) };
    for name in STYLE_MAP_PARAMS.iter().chain(own_params) {
        params.remove(name);
    }
    for key in STYLE_MAP_PROPERTIES.iter().chain(own_properties) {
        properties.remove(key);
    }
}

/// The OS/2 weight class (`wght`) or width class (`wdth`) that glyphsLib gives a static instance
/// at `location` of a UFO-family source ([`user_class`] of the user value). `None` when the font
/// has no such axis.
pub fn location_class(font: &Font, location: &[f64], tag: &str) -> Option<i64> {
    let i = font.axes.iter().position(|a| a.tag == tag)?;
    user_class(tag, crate::axes::mapping(font, i).to_user(axis_value(location, i)))
}

/// The OS/2 class a static instance states for itself, which its static font gets: the weight class on any font, the width
/// class where the font has no `wdth` axis to give one. `None` where it states none or one outside its range, and where a
/// parameter of the instance states the class.
pub fn stated_class(font: &Font, inst: &crate::Instance, tag: &str) -> Option<i64> {
    let (class, param) = if tag == "wght" { (&inst.weight_class, WEIGHT_CLASS) } else { (&inst.width_class, WIDTH_CLASS) };
    if inst.params.get(param).is_some() || (tag == "wdth" && font.axes.iter().any(|a| a.tag == tag)) {
        return None;
    }
    let value = crate::axes::style_value(tag, class.as_ref()?)?;
    if tag == "wght" && !(1.0..=1000.0).contains(&value) {
        return None;
    }
    user_class(tag, value)
}

/// The OS/2 class glyphsLib gives a `wght` or `wdth` user value: the value, truncated and kept
/// within 1 to 1,000, for weight; the class whose width percentage is nearest (the lower on a
/// tie) for width. `None` when the value is not finite.
pub fn user_class(tag: &str, user: f64) -> Option<i64> {
    const WIDTHS: [f64; 9] = [50.0, 62.5, 75.0, 87.5, 100.0, 112.5, 125.0, 150.0, 200.0];
    if !user.is_finite() {
        return None;
    }
    if tag == "wght" {
        #[allow(clippy::cast_possible_truncation)]
        return Some(user.trunc().clamp(1.0, 1000.0) as i64);
    }
    let mut best = (5, f64::INFINITY);
    for (class, w) in (1..).zip(WIDTHS) {
        let d = (w - user).abs();
        if d < best.1 {
            best = (class, d);
        }
    }
    Some(best.0)
}

/// A location's value on axis `i`: the reference's defaults where the location is short.
fn axis_value(location: &[f64], i: usize) -> f64 {
    crate::axes::design_value(location, i)
}

/// Parameters that hold a name property's value in format version 2, and in the parameters of a
/// master or instance of any version (glyphsLib's `GLYPHS_UFO_CUSTOM_PARAMS_GLYPHS3_PROPERTIES`):
/// (parameter, property).
const NAME_PARAMS: [(&str, &str); 8] = [
    ("description", "descriptions"),
    ("license", "licenses"),
    ("licenseURL", "licenseURL"),
    ("sampleText", "sampleTexts"),
    ("trademark", "trademarks"),
    ("uniqueID", "uniqueID"),
    ("vendorID", "vendorID"),
    ("versionString", "versionString"),
];

/// Whether a parameter's value is on, read as the compiler reads it ([`crate::param_flag`]).
fn is_on(v: &glyphcraft_plist::Value) -> bool {
    crate::param_flag(v).unwrap_or(false)
}

/// Puts `own` properties and enabled parameters in place of those of the same key or name, in
/// any spelling ([`crate::param_names`]; `params` is under catalogue names already). An
/// own parameter of [`NAME_PARAMS`] also takes the place of the property it holds, as glyphsLib
/// writes a master's parameters over the font's names, and a `familyName` that of the family name for all languages.
///
/// The lists that a font states in several parameters follow [`crate::master_lists`]. `whole`: the own
/// ones are those of a master of a UFO or a designspace, whose lists take the place of the font's.
/// Otherwise the rows of [`crate::master_lists::ADDED_PARAMS`] are added after the others, and a flag of
/// `fsSelection` that is off does not replace one that is on: glyphsLib adds the bit for the
/// font's parameter and for the master's, and never clears it (fontc reads the font's only, which
/// gives the same bit).
fn overlay(properties: &mut Properties, params: &mut Params, own_properties: &Properties, own_params: &Params, whole: bool) {
    let records = whole && states_records(own_properties, own_params);
    if whole {
        *properties = merged_names(properties, own_properties, records);
    }
    for p in own_properties.0.iter().filter(|_| !whole) {
        match properties.0.iter_mut().find(|q| q.key == p.key) {
            Some(q) => *q = p.clone(),
            None => properties.0.push(p.clone()),
        }
    }
    for (param, property) in NAME_PARAMS {
        if own_params.0.iter().any(|p| !p.disabled && p.name == param) && own_properties.get(property).is_none() {
            properties.remove(property);
        }
    }
    // The family name for all languages: a version 4 file has the font's in `familyNames`, an older one in a key of its own.
    // The other languages stay in both.
    let names_family = |p: &crate::Param| !p.disabled && p.name == "familyName" && p.value.as_str().is_some_and(|name| !name.is_empty());
    if own_params.0.iter().any(names_family) && own_properties.get(FAMILY_NAMES).and_then(default_text).is_none() {
        for p in properties.0.iter_mut().filter(|p| p.key == FAMILY_NAMES) {
            remove_default(p);
        }
        properties.0.retain(|p| p.key != FAMILY_NAMES || !matches!(&p.value, PropertyValue::Localized(values) if values.is_empty()));
    }
    let own_params = canonical_params(own_params);
    let stated = Stated::of(own_params.0.iter().filter(|p| !p.disabled).map(|p| p.name.as_str()), whole).with_records(records);
    let on: Vec<&str> = SELECTION_FLAGS.into_iter().filter(|name| params.0.iter().any(|q| q.name == *name && is_on(&q.value))).collect();
    let kept_on = |p: &crate::Param| stated.keeps_flags_on() && on.contains(&p.name.as_str()) && !is_on(&p.value);
    let own: Vec<&crate::Param> = own_params.0.iter().filter(|p| !p.disabled && !kept_on(p)).collect();
    let replaced: HashSet<ParamKey<'_>> = own.iter().copied().map(param_names::key).collect();
    params.0.retain(|p| !stated.covers(&p.name) && (stated.adds(&p.name) || !replaced.contains(&param_names::key(p))));
    params.0.extend(own.into_iter().cloned());
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use glyphcraft_geom::PathEl;
    use glyphcraft_plist::Value;

    use super::*;
    use crate::{AxisRule, Component, Instance, Layer, Param, Path, PerAxis};

    fn int(i: i64) -> Value {
        Value::Number(glyphcraft_plist::Number::int(i))
    }

    fn font() -> Font {
        let mut f = Font::new("Resolve");
        f.glyph_mut("A").unwrap().layers[0].shapes.push(Shape::Path(Path::rect(0.0, 0.0, 100.0, 100.0)));
        f.glyph_mut("B").unwrap().layers[0].shapes.push(Shape::Component(Component::new("A", 10.0, 20.0)));
        f
    }

    /// A UFO and a `.glyphs` file mean different heights where a master states none; stated, they stay what an export had.
    #[test]
    fn heights_left_out_are_stated_as_the_format_means_them() {
        let mut f = Font::new("R");
        f.source.format = SourceFormat::Ufo;
        f.units_per_em = 2000;
        f.metrics = [metric::X_HEIGHT].iter().map(|kind| MetricDef::new(kind)).collect();
        let id = f.metrics[0].id;
        Arc::make_mut(&mut f.masters)[0].metric_values = Default::default();
        Arc::make_mut(&mut f.masters)[0].metric_values.set(id, MetricValue { pos: 900.0, over: 0.0 });
        assert!(!f.state_left_out_heights(true), "the only one the font has is stated");
        assert!(f.state_left_out_heights(false));
        f.source.format = SourceFormat::Glyphs;
        let m = f.resolve(&Target::Master(f.masters[0].id.clone())).unwrap().metrics;
        assert_eq!([m.ascender, m.cap_height, m.x_height, m.descender], [1600.0, 1400.0, 900.0, -400.0]);
    }

    #[test]
    fn a_master_resolves_to_its_layers_metrics_and_names() {
        let f = font();
        let r = f.resolve(&f.default_target().unwrap()).unwrap();
        assert_eq!((r.style_name.as_str(), r.master.as_str(), r.units_per_em), ("Regular", "m01", 1000));
        assert_eq!(r.metrics.ascender, 800.0);
        assert_eq!(r.metrics.italic_angle, 0.0, "no definition: the format's default");
        assert_eq!(r.glyphs.len(), f.glyphs.len());
        let a = r.glyphs.iter().find(|g| g.name == "A").unwrap();
        assert_eq!((a.width, a.unicodes.as_slice(), a.contours.len()), (600.0, [0x41].as_slice(), 1));
        // The closing line is explicit: four lines, the last back to the start.
        let lines = a.contours[0].elements().iter().filter(|e| matches!(e, PathEl::LineTo(_))).count();
        assert_eq!(lines, 4);
        let b = r.glyphs.iter().find(|g| g.name == "B").unwrap();
        assert_eq!(b.components, [ResolvedComponent { base: "A".into(), transform: Affine::translate((10.0, 20.0)), reversed: false }]);
        assert!(r.notes.is_empty(), "{:?}", r.notes);
        assert!(matches!(f.resolve(&Target::Master("nope".into())), Err(ModelError::NoSuchMaster(_))));
    }

    #[test]
    fn a_metric_the_master_has_no_value_for_is_the_formats_default() {
        let mut f = font();
        f.units_per_em = 2000;
        // The definitions stay; the master's list stops after the ascender.
        let i = f.metrics.iter().position(|d| d.kind == metric::ASCENDER).unwrap();
        for def in &f.metrics[i + 1..] {
            Arc::make_mut(&mut f.masters)[0].metric_values.take(def.id);
        }
        Arc::make_mut(&mut f.masters)[0].metric_values.on_mut(f.metrics[i].id).unwrap().pos = 1500.0;
        let r = f.resolve(&f.default_target().unwrap()).unwrap();
        assert_eq!((r.metrics.ascender, r.metrics.descender, r.metrics.x_height, r.metrics.cap_height), (1500.0, -200.0, 500.0, 700.0));
        // A UFO means fractions of the em instead.
        f.source.format = SourceFormat::Ufo;
        let r = f.resolve(&f.default_target().unwrap()).unwrap();
        assert_eq!((r.metrics.ascender, r.metrics.descender, r.metrics.x_height, r.metrics.cap_height), (1500.0, -400.0, 1000.0, 1400.0));
        // A value of zero that the master states stays zero.
        Arc::make_mut(&mut f.masters)[0].metric_values.on_mut(f.metrics[i].id).unwrap().pos = 0.0;
        assert_eq!(f.resolve(&f.default_target().unwrap()).unwrap().metrics.ascender, 0.0);
    }

    #[test]
    fn an_origin_anchor_moves_the_drawing() {
        let mut f = font();
        let mut g = f.glyph_mut("B").unwrap();
        g.layers[0].anchors.push(crate::Anchor::new("*origin", -20.0, 5.0));
        g.layers[0].anchors.push(crate::Anchor::new("top", 100.0, 700.0));
        g.layers[0].shapes.push(Shape::Path(Path::rect(0.0, 0.0, 10.0, 10.0)));
        drop(g);
        let r = f.resolve(&f.default_target().unwrap()).unwrap();
        let b = r.glyphs.iter().find(|g| g.name == "B").unwrap();
        assert_eq!(b.components[0].transform, Affine::translate((30.0, 15.0)));
        let first = b.contours[0].elements().first().and_then(|e| e.end_point()).unwrap();
        assert_eq!(first, Point::new(20.0, -5.0), "contours move by the anchor too");
        assert_eq!(b.anchors, [("top".to_string(), Point::new(120.0, 695.0))], "the origin anchor itself is gone");
        // A UFO has no such anchor: one of that name is just an anchor.
        f.source.format = SourceFormat::Ufo;
        let r = f.resolve(&f.default_target().unwrap()).unwrap();
        assert_eq!(r.glyphs.iter().find(|g| g.name == "B").unwrap().anchors.len(), 2);
    }

    #[test]
    fn a_designspace_instance_at_another_master_takes_the_default_sources_information() {
        // fontinfo_var.designspace and wght_var.designspace in the corpus, as fontmake builds
        // their instances.
        let mut f = font();
        f.source.format = SourceFormat::Designspace;
        f.axes.edit().push(crate::Axis { name: "Weight".into(), tag: "wght".into(), ..Default::default() });
        let panose = |first: i64| Value::Array(glyphcraft_plist::Array { items: (first..first + 10).map(int).collect(), ..Default::default() });
        Arc::make_mut(&mut f.info).params.0.push(Param::new("panose", panose(2)));
        let masters = Arc::make_mut(&mut f.masters);
        masters[0].location = PerAxis::as_read(vec![100.0]);
        let mut bold = masters[0].clone();
        bold.id = "m02".into();
        bold.name = "Bold".into();
        bold.location = PerAxis::as_read(vec![400.0]);
        bold.params.0.push(Param::new("vendorID", Value::String("RODS".into())));
        bold.params.0.push(Param::new("panose", panose(3)));
        bold.params.0.push(Param::new("hheaAscender", int(950)));
        let list = |name: &str, width: i64| {
            let mut p = Param::new(name, Value::Array(glyphcraft_plist::Array { items: vec![int(width)], ..Default::default() }));
            p.mark_hint_list();
            p
        };
        bold.params.0.push(list("postscriptStemSnapV", 120));
        // Kept as the file had it: the user did not set it.
        let mut kept = Param::new("postscriptOtherBlues", list("postscriptOtherBlues", -200).value);
        kept.extra.push(crate::Family::Ufo, crate::AS_WRITTEN, int(1));
        assert!(kept.is_as_written() && !kept.is_set_by_user());
        bold.params.0.push(kept);
        masters[0].params.0.push(list("postscriptStemSnapH", 40));
        masters.push(bold);
        Arc::make_mut(&mut f.extra).insert(crate::Family::Designspace, "defaultSource", Value::String("m01".into()));
        Arc::make_mut(&mut f.instances).push(Instance { name: "Bold".into(), location: PerAxis::as_read(vec![400.0]), ..Default::default() });
        let r = f.resolve(&Target::Instance(0)).unwrap();
        assert_eq!(r.params.get("vendorID"), None, "text comes from the default source");
        assert_eq!(r.params.get("hheaAscender"), Some(&int(950)), "numbers are the master's");
        assert_eq!(r.params.get("postscriptStemSnapV"), Some(&list("postscriptStemSnapV", 120).value), "so are the lists the user set");
        assert_eq!(r.params.get("postscriptOtherBlues"), Some(&list("postscriptOtherBlues", -200).value), "and those kept as written");
        assert_eq!(r.params.get("postscriptStemSnapH"), None, "the default source's list is its own");
        assert_eq!(r.params.get("panose"), None, "no digit is shared");
        assert_eq!(r.params.get("underlinePosition"), Some(&int(-100)), "glyphsLib's default: no file states one");
        assert_eq!(r.params.get("fsType").and_then(Value::as_array).map(|a| a.items.clone()), Some(vec![int(3)]));
        // At the master itself, the master's build keeps its own information.
        let m = f.resolve(&Target::Master("m02".into())).unwrap();
        assert_eq!(m.params.get("vendorID"), Some(&Value::String("RODS".into())));
        // A layer of the bold source's UFO has the lists of that UFO, and one of its own first.
        let masters = Arc::make_mut(&mut f.masters);
        masters[1].extra.insert(crate::Family::Designspace, "filename", Value::String("Bold.ufo".into()));
        let mut medium = Master { id: "m03".into(), name: "Medium".into(), location: PerAxis::as_read(vec![200.0]), ..Default::default() };
        medium.extra.insert(crate::Family::Designspace, "filename", Value::String("./Bold.ufo".into()));
        medium.extra.insert(crate::Family::Designspace, "layer", Value::String("medium".into()));
        medium.params.0.push(list("postscriptStemSnapV", 90));
        masters.push(medium);
        Arc::make_mut(&mut f.instances)[0].location = PerAxis::as_read(vec![200.0]);
        let r = f.resolve(&Target::Instance(0)).unwrap();
        assert_eq!(r.params.get("postscriptOtherBlues"), Some(&list("postscriptOtherBlues", -200).value));
        assert_eq!(r.params.get("postscriptStemSnapV"), Some(&list("postscriptStemSnapV", 90).value));
    }

    #[test]
    fn a_master_with_a_list_of_stem_widths_has_a_first_stem() {
        let mut f = font();
        f.stems = vec![crate::StemDef { horizontal: true, ..Default::default() }].into();
        let list = |name: &str, widths: &[i64]| {
            Param::new(name, Value::Array(glyphcraft_plist::Array { items: widths.iter().copied().map(int).collect(), ..Default::default() }))
        };
        let master = &mut Arc::make_mut(&mut f.masters)[0];
        master.stem_values = crate::Keyed::as_read(vec![50.0]);
        master.params.0.push(list("postscriptStemSnapH", &[70]));
        master.params.0.push(Param { disabled: true, ..list("postscriptStemSnapV", &[60]) });
        master.params.0.push(list("postscriptStemSnapV", &[0, 90, 95]));
        let master = &f.masters[0];
        assert_eq!((f.first_stem(master, true), f.first_stem(master, false)), (Some(50.0), Some(90.0)), "a stem comes first");
    }

    #[test]
    fn axes_resolve_to_the_targets_user_location() {
        let mut f = font();
        f.axes.edit().push(crate::Axis { name: "Weight".into(), tag: "wght".into(), ..Default::default() });
        Arc::make_mut(&mut f.masters)[0].location = PerAxis::as_read(vec![700.0]);
        let r = f.resolve(&f.default_target().unwrap()).unwrap();
        assert_eq!(r.axes, [ResolvedAxis { tag: "wght".into(), user: 700.0, variable: false }]);
    }

    #[test]
    fn an_instance_takes_its_masters_layers_and_overrides_the_information() {
        let mut f = font();
        Arc::make_mut(&mut f.info).properties.set("designer", "Font", false);
        Arc::make_mut(&mut f.info).properties.set("copyright", "Font", false);
        Arc::make_mut(&mut f.info).params.0.push(Param::new("underlinePosition", int(-100)));
        Arc::make_mut(&mut f.info).params.0.push(Param::new("fsType", int(8)));
        let mut off = Param::new("winAscent", int(1));
        off.disabled = true;
        Arc::make_mut(&mut f.info).params.0.push(off);
        let master = &mut Arc::make_mut(&mut f.masters)[0];
        master.properties.set("designer", "Master", false);
        master.params.0.push(Param::new("underlinePosition", int(-150)));
        let mut inst = Instance { name: "Display".into(), is_bold: true, ..Default::default() };
        inst.properties.set("copyright", "Instance", false);
        inst.params.0.push(Param::new("fsType", int(0)));
        Arc::make_mut(&mut f.instances).push(inst);
        let r = f.resolve(&Target::Instance(0)).unwrap();
        assert_eq!(r.style_name, "Display");
        assert_eq!((r.properties.value("designer"), r.properties.value("copyright")), (Some("Master"), Some("Instance")));
        assert_eq!(r.params.get("underlinePosition"), Some(&int(-150)));
        assert_eq!(r.params.get("fsType"), Some(&int(0)));
        assert_eq!(r.params.get("winAscent"), None, "disabled parameters are not compiled");
        assert_eq!(r.style.as_ref().map(|s| s.is_bold), Some(true));

        // A variable font's settings are no static target.
        Arc::make_mut(&mut f.instances).push(Instance { name: "VF".into(), kind: Some("variable".into()), ..Default::default() });
        assert!(matches!(f.resolve(&Target::Instance(1)), Err(ModelError::NotStatic(n)) if n == "VF"));
    }

    #[test]
    fn layers_that_are_not_compiled_are_noted() {
        let mut f = font();
        let mut g = f.glyph_mut("A").unwrap();
        let mut alt = Layer::new("m01", 600.0);
        alt.id = "alt".into();
        alt.info.attrs.axis_rules = PerAxis::as_read(vec![AxisRule { min: Some(500.0), max: None }]);
        g.layers.push(alt);
        drop(g);
        f.glyph_mut("C").unwrap().layers.clear();
        let r = f.resolve(&f.default_target().unwrap()).unwrap();
        assert!(r.notes.iter().any(|n| n.contains("alternate layers")), "{:?}", r.notes);
        assert!(r.notes.iter().any(|n| n.contains("without a layer") && n.contains('C')), "{:?}", r.notes);
        let a = r.glyphs.iter().find(|g| g.name == "A").unwrap();
        assert_eq!(a.contours.len(), 1, "the master layer, not the alternate");
    }
}
