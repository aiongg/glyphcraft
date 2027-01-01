//! The font document: its info, masters, glyph table and checks.
//!
//! [`NameParts::joined`] ports the master name rule of glyphsLib's `GSFontMaster._joinName`
//! (`glyphsLib/classes.py`, version 6.15.0, Apache-2.0).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::{Deref, DerefMut};
use std::sync::{Arc, OnceLock};

use glyphcraft_geom::{BezPath, Point};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::axis_list::{Axes, Defs};
use crate::features::{Features, Group};
use crate::glyph::{Component, Glyph, Layer, Path, Shape};
use crate::glyph_info::check_glyph_info;
use crate::ids::{AxisId, MetricId, NumberId, ShapeId, StemId, StyleId};
use crate::info::{Params, Properties, UserData, param_flag};
use crate::kerning::Kerning;
use crate::layer_info::check_layer_info;
use crate::per_axis::{Keyed, PerAxis};
use crate::strike::BitmapStrike;
use crate::{
    Extra, LayerSide, MAX_COMPONENT_DEPTH, MAX_COORDINATE, MAX_GLYPHS, MAX_OUTLINE_ELEMENTS, MAX_UNICODES, ModelError, ScanPage, UPM_RANGE,
    check_name, in_range,
};

/// Where a document came from, so that saving can go back to the same format and version.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    pub format: SourceFormat,
    /// The `.glyphs` format version (2, 3 or 4) the document was read in, and is written in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub glyphs_version: Option<u32>,
    /// The `.glyphs` format version whose form the values kept from the file are in (hints, unread
    /// values, spellings), where that is not `glyphs_version`: the version was changed since, and no
    /// `.glyphs` file was written yet. Read it through [`Source::kept_version`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub glyphs_kept_version: Option<u32>,
    /// The UFO format version (2 or 3) the document was read in, and is written in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ufo_version: Option<u32>,
    /// The version of the app that last saved the source, as the source states it (the
    /// reference's `.appVersion`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_version: Option<String>,
    /// A native file that was gzip-compressed, and is written so again. Not stored in the file:
    /// the reader sets it from the file's first bytes.
    #[serde(skip)]
    pub compressed: bool,
    /// A version 3 or 4 `.glyphs` file whose left-to-right kerning was read from the version 2
    /// `kerning` key, having no `kerningLTR`, and is written so again. Stored in a native file
    /// only when set, so a `.glyphs` file saved through one keeps its key.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub glyphs_v2_kerning: bool,
    /// The document was opened from a compiled font with TrueType outlines. Opening turned its
    /// contours the PostScript way, as every source draws them, and a TrueType export turns them
    /// back. Stored only when set.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub truetype_outlines: bool,
    /// The layout tables of the compiled font the document was opened from. Not stored in a file.
    #[serde(skip)]
    pub opened_layout: OpenedLayout,
}

/// What text is shaped with in a font just opened from a compiled one, before its feature code is compiled and when that has
/// an error: the font's own layout tables. They hold only while the document has the glyphs and the feature code it was
/// opened with ([`LayoutTables::of`]); after such an edit only a compile tells how text is shaped.
#[derive(Clone, Debug, Default)]
pub struct OpenedLayout(pub Option<Arc<LayoutTables>>);

/// Two fonts that differ in nothing else are the same: the tables only stand in for a compile.
impl PartialEq for OpenedLayout {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// See [`OpenedLayout`].
#[derive(Debug, Default)]
pub struct LayoutTables {
    /// A font of the layout tables and of what a shaper reads beside them: `cmap`, the advances and the counts.
    pub font: Vec<u8>,
    /// The names of its glyphs that the document does not have, by glyph id. The others are the document's, in its order.
    pub gone: BTreeMap<u16, String>,
    /// The `GPOS` lookups the document's kerning and anchors were read from.
    pub given_back: Vec<u16>,
    /// Stands for the glyphs and the feature code of the document as it was opened.
    pub of: u64,
}

impl Source {
    /// The `.glyphs` format version whose form the values kept from the file are in: 3 for a document
    /// that came from no `.glyphs` file.
    pub fn kept_version(&self) -> u32 {
        self.glyphs_kept_version.or(self.glyphs_version).unwrap_or(3)
    }

    /// Makes `to` the `.glyphs` format version the document is written in. What it keeps stays in the
    /// form it has, until the `.glyphs` writer converts it.
    pub fn set_glyphs_version(&mut self, to: u32) {
        let kept = self.kept_version();
        self.glyphs_version = Some(to);
        self.glyphs_kept_version = (kept != to).then_some(kept);
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SourceFormat {
    /// Made in GlyphCraft, or read from a `.glyphcraft` file.
    #[default]
    Native,
    /// A native font whose file is a folder. Only the format of a document's file: a font that was read from one has
    /// [`SourceFormat::Native`].
    #[serde(skip)]
    NativeFolder,
    Glyphs,
    GlyphsPackage,
    Ufo,
    /// A UFO in a ZIP archive, read only: saved with Save As.
    Ufoz,
    Designspace,
    Binary,
}

impl SourceFormat {
    /// Whether it is GlyphCraft's own, as a single file or as a folder.
    pub fn is_native(self) -> bool {
        matches!(self, SourceFormat::Native | SourceFormat::NativeFolder)
    }
}

/// A font-level metric definition. The masters carry the values ([`Master::metric_values`]).
///
/// Two are equal when they say the same, whichever metrics of their documents they are.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MetricDef {
    /// Which metric of its document this is, whatever it says and wherever it stands ([`crate::ids`]).
    #[serde(skip)]
    pub id: MetricId,
    /// The kind, spelled as the format spells it: [`metric::ASCENDER`] and its neighbours, or any
    /// other text a file uses.
    pub kind: String,
    /// A name, for a second metric of the same kind (for example a small-cap height).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// A glyph predicate: the metric applies only to the glyphs it selects.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filter: Option<String>,
    #[serde(default, skip_serializing_if = "Extra::is_empty")]
    pub extra: Extra,
}

impl MetricDef {
    pub fn new(kind: &str) -> Self {
        Self { id: MetricId::default(), kind: kind.to_string(), name: None, filter: None, extra: Extra::new() }
    }

    /// A plain definition of this kind: no name and no filter.
    pub fn is_plain(&self, kind: &str) -> bool {
        self.kind == kind && self.name.is_none() && self.filter.is_none()
    }
}

impl PartialEq for MetricDef {
    fn eq(&self, other: &Self) -> bool {
        let Self { id: _, kind, name, filter, extra } = self;
        *kind == other.kind && *name == other.name && *filter == other.filter && *extra == other.extra
    }
}

/// The metric kinds, spelled as the reference's format version 3 spells them.
pub mod metric {
    pub const ASCENDER: &str = "ascender";
    pub const CAP_HEIGHT: &str = "cap height";
    pub const X_HEIGHT: &str = "x-height";
    pub const BASELINE: &str = "baseline";
    pub const DESCENDER: &str = "descender";
    pub const ITALIC_ANGLE: &str = "italic angle";
}

/// A master's value for one metric: a position and an overshoot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MetricValue {
    #[serde(default)]
    pub pos: f64,
    #[serde(default)]
    pub over: f64,
}

/// A stem definition. The masters carry the widths ([`Master::stem_values`]).
///
/// Two are equal when they say the same, whichever stems of their documents they are.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct StemDef {
    /// Which stem of its document this is, whatever it says and wherever it stands ([`crate::ids`]).
    #[serde(skip)]
    pub id: StemId,
    /// May be empty: format version 2 stems have no names.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// Measured vertically (a horizontal stem, such as a crossbar).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub horizontal: bool,
    /// The glyphs it applies to, as a glyph predicate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filter: Option<String>,
    #[serde(default, skip_serializing_if = "Extra::is_empty")]
    pub extra: Extra,
}

impl PartialEq for StemDef {
    fn eq(&self, other: &Self) -> bool {
        let Self { id: _, name, horizontal, filter, extra } = self;
        *name == other.name && *horizontal == other.horizontal && *filter == other.filter && *extra == other.extra
    }
}

/// A named number, usable in feature code and metrics keys. The masters carry the values
/// ([`Master::number_values`]).
///
/// Two are equal when they say the same, whichever numbers of their documents they are.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct NumberDef {
    /// Which number of its document this is, whatever it says and wherever it stands ([`crate::ids`]).
    #[serde(skip)]
    pub id: NumberId,
    pub name: String,
    #[serde(default, skip_serializing_if = "Extra::is_empty")]
    pub extra: Extra,
}

impl PartialEq for NumberDef {
    fn eq(&self, other: &Self) -> bool {
        let Self { id: _, name, extra } = self;
        *name == other.name && *extra == other.extra
    }
}

/// A guideline: a line through a point at an angle in degrees, stored as the source states it
/// (`docs/spec/30-source-formats.md` § 2.9 has the open question on its direction).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Guide {
    /// Which one of the open document this is. It is in no file and no part of what two guides are compared by.
    #[serde(skip)]
    pub id: ShapeId,
    /// As stored: for a guide referenced to the right, the distance from the right sidebearing.
    #[serde(default)]
    pub x: f64,
    #[serde(default)]
    pub y: f64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub angle: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
    /// The angle cannot be changed by dragging.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub angle_locked: bool,
    /// Measurements along the guide are shown.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub show_measurement: bool,
    /// The glyphs it is shown in, as a glyph predicate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filter: Option<String>,
    /// The sidebearing the guide follows (`left`, `center` or `right`), which can be what `x`
    /// counts from: [`crate::guide_follow`] gives the guide's place in a layer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orientation: Option<String>,
    /// A UFO guideline's colour, as the UFO writes it (`"r,g,b,a"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// A UFO guideline's identifier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identifier: Option<String>,
    #[serde(default, skip_serializing_if = "crate::guide_follow::no_unknown_data", serialize_with = "crate::guide_follow::serialize_unknown_data")]
    pub extra: Extra,
}

impl PartialEq for Guide {
    fn eq(&self, other: &Self) -> bool {
        let Self { id: _, x, y, angle, name, locked, angle_locked, show_measurement, filter, orientation, color, identifier, extra } = self;
        *x == other.x
            && *y == other.y
            && *angle == other.angle
            && *name == other.name
            && *locked == other.locked
            && *angle_locked == other.angle_locked
            && *show_measurement == other.show_measurement
            && *filter == other.filter
            && *orientation == other.orientation
            && *color == other.color
            && *identifier == other.identifier
            && *extra == other.extra
    }
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

/// An alignment zone that is not a metric's overshoot: a position and a size (negative for a zone
/// below the position).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AlignmentZone {
    #[serde(default)]
    pub pos: f64,
    #[serde(default)]
    pub size: f64,
}

/// A master's name parts in format version 2: weight, width and custom name. A part that is
/// `None` is absent (the reference reads the weight and width as `Regular` then).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct NameParts {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weight: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom: Option<String>,
}

impl NameParts {
    pub fn is_empty(&self) -> bool {
        *self == NameParts::default()
    }

    /// The master name the parts make, by the reference's rule: width, weight and custom name
    /// without empty parts and without a `Regular` that has company; with an italic angle,
    /// `Italic` is added unless the custom name says `Italic` or `Oblique` (a lone `Regular`
    /// becomes `Italic`).
    pub fn joined(&self, italic: bool) -> String {
        let weight = self.weight.as_deref().unwrap_or("Regular");
        let width = self.width.as_deref().unwrap_or("Regular");
        let custom = self.custom.as_deref().unwrap_or("");
        let mut names: Vec<&str> = [width, weight, custom].into_iter().filter(|n| !n.is_empty()).collect();
        while names.len() > 1 {
            match names.iter().position(|n| *n == "Regular") {
                Some(i) => {
                    names.remove(i);
                }
                None => break,
            }
        }
        if italic {
            if names == ["Regular"] {
                return "Italic".into();
            }
            if !custom.contains("Italic") && !custom.contains("Oblique") {
                names.push("Italic");
            }
        }
        names.join(" ")
    }
}

/// A weight or width class as a source states it: a number (`700`, or a width class `1` to `9`),
/// or a name, as format version 2 writes them (`Bold`, `Condensed`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum StyleClass {
    Number(f64),
    Name(String),
}

/// A design axis of the family (weight, width…).
///
/// The user-to-design map of the axes is the font's `Axis Mappings` parameter, as in the
/// reference's format; [`crate::axes`] derives what a source does not state.
///
/// Two are equal when they say the same, whichever axes of their documents they are.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Axis {
    /// Which axis of its document this is, whatever it is called and wherever it stands
    /// ([`crate::ids`]).
    #[serde(skip)]
    pub id: AxisId,
    pub name: String,
    /// The OpenType axis tag. A source may write a longer one, whose first four characters are
    /// the exported tag.
    pub tag: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    /// The range in user coordinates, as a designspace states it. `None`: derived from the
    /// masters, the instances and the axis parameters ([`crate::axes::range`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub range: Option<AxisRange>,
    /// A discrete axis's user values (designspace 5); empty for a continuous axis.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub values: Vec<f64>,
    /// The axis name in other languages.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub label_names: Vec<LangName>,
    /// The axis's STAT labels.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<AxisLabel>,
    /// The axis's place in the STAT design-axis order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ordering: Option<u32>,
    #[serde(default, skip_serializing_if = "Extra::is_empty")]
    pub extra: Extra,
}

impl PartialEq for Axis {
    fn eq(&self, other: &Self) -> bool {
        let Self { id: _, name, tag, hidden, range, values, label_names, labels, ordering, extra } = self;
        *name == other.name
            && *tag == other.tag
            && *hidden == other.hidden
            && *range == other.range
            && *values == other.values
            && *label_names == other.label_names
            && *labels == other.labels
            && *ordering == other.ordering
            && *extra == other.extra
    }
}

/// An axis's minimum, default and maximum in user coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct AxisRange {
    pub minimum: f64,
    pub default: f64,
    pub maximum: f64,
}

/// A name in one language. The language is a BCP 47 tag (`de`, `fa-IR`), as a designspace writes
/// it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LangName {
    pub language: String,
    pub name: String,
}

/// A STAT label of an axis: a name for one user value, or for a range of them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AxisLabel {
    pub name: String,
    pub user_value: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_minimum: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_maximum: Option<f64>,
    /// The value this one is style-linked to (bold to regular, for example).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub linked_user_value: Option<f64>,
    /// Left out of names built from labels (`Regular`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub elidable: bool,
    /// The STAT flag for a label that older applications may use for the same location.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub older_sibling: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub names: Vec<LangName>,
}

/// A named instance: a static font to export, or another export setting.
///
/// Two are equal when they say the same, whichever entries of their documents they are.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Instance {
    /// Which entry of its document this is, whatever it is called and wherever it stands
    /// ([`crate::ids`]).
    #[serde(skip)]
    pub style_id: StyleId,
    /// The style name (may be empty: format version 4 keeps it among the instance's properties).
    #[serde(default)]
    pub name: String,
    /// Design-space coordinates.
    #[serde(default, skip_serializing_if = "PerAxis::is_empty", serialize_with = "crate::per_axis::write")]
    pub location: PerAxis<f64>,
    /// Whether the instance is exported.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub exports: bool,
    #[serde(default, skip_serializing_if = "Properties::is_empty")]
    pub properties: Properties,
    #[serde(default, skip_serializing_if = "Params::is_empty")]
    pub params: Params,
    #[serde(default, skip_serializing_if = "UserData::is_empty")]
    pub user_data: UserData,
    /// The name the file gives the entry (format version 4), which is data. Which entry this is
    /// says [`Instance::style_id`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// What the instance makes, as the reference names it (`variable` for a variable font's
    /// settings); `None` is a static font.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// Shown in the editor's preview of all instances.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub visible: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weight_class: Option<StyleClass>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width_class: Option<StyleClass>,
    /// Style linking: the bold and italic flags and the style they link to.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_bold: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_italic: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link_style: Option<String>,
    /// Master weights set by hand (master id, weight), used when `manual_interpolation` is on.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub interpolation: Vec<(String, f64)>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub manual_interpolation: bool,
    /// Which style-map names the source states for this instance (a designspace may leave them
    /// out); `None`: both. A font made from the instance takes it into [`FontInfo`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style_map_stated: Option<StyleMapStated>,
    #[serde(default, skip_serializing_if = "Extra::is_empty")]
    pub extra: Extra,
}

/// The parameter that keeps a static instance out of the static fonts when it is off.
pub const EXPORT_AS_STATIC: &str = "Export as Static Font";
/// The parameter that keeps a static instance out of the variable fonts when it is off.
pub const INCLUDE_IN_VARIABLE: &str = "Include in Variable Font";

impl Instance {
    /// Whether the export of all styles makes a static font of this entry: it is an active static instance, and
    /// [`EXPORT_AS_STATIC`] is not off.
    pub fn makes_static_font(&self) -> bool {
        self.exports && self.kind.is_none() && self.allows(EXPORT_AS_STATIC)
    }

    /// Whether the variable fonts name this entry: it is an active static instance, and [`INCLUDE_IN_VARIABLE`] is
    /// not off.
    pub fn is_named_in_variable_fonts(&self) -> bool {
        self.exports && self.kind.is_none() && self.allows(INCLUDE_IN_VARIABLE)
    }

    /// Whether the yes-or-no parameter `name` is on, as it is when absent or not readable.
    pub fn allows(&self, name: &str) -> bool {
        self.params.get(name).and_then(param_flag).unwrap_or(true)
    }

    /// Turns the yes-or-no parameter `name`, which is on when absent, on or off.
    pub fn set_allowed(&mut self, name: &str, on: bool) {
        if self.allows(name) == on {
            return;
        }
        if on {
            self.params.remove(name);
        } else {
            self.params.set(name, glyphcraft_plist::Value::Number(glyphcraft_plist::Number::int(0)));
        }
    }
}

impl PartialEq for Instance {
    fn eq(&self, other: &Self) -> bool {
        let Self {
            style_id: _,
            name,
            location,
            exports,
            properties,
            params,
            user_data,
            id,
            kind,
            visible,
            weight_class,
            width_class,
            is_bold,
            is_italic,
            link_style,
            interpolation,
            manual_interpolation,
            style_map_stated,
            extra,
        } = self;
        *name == other.name
            && *location == other.location
            && *exports == other.exports
            && *properties == other.properties
            && *params == other.params
            && *user_data == other.user_data
            && *id == other.id
            && *kind == other.kind
            && *visible == other.visible
            && *weight_class == other.weight_class
            && *width_class == other.width_class
            && *is_bold == other.is_bold
            && *is_italic == other.is_italic
            && *link_style == other.link_style
            && *interpolation == other.interpolation
            && *manual_interpolation == other.manual_interpolation
            && *style_map_stated == other.style_map_stated
            && *extra == other.extra
    }
}

/// Which of the two style-map names (family, style) a source states. The others are computed:
/// compilers derive them from the style name, and a UFO leaves them out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StyleMapStated {
    #[serde(default)]
    pub family: bool,
    #[serde(default)]
    pub style: bool,
}

impl Default for Instance {
    fn default() -> Self {
        Self {
            style_id: StyleId::default(),
            name: String::new(),
            location: PerAxis::default(),
            exports: true,
            properties: Properties::default(),
            params: Params::default(),
            user_data: UserData::default(),
            id: None,
            kind: None,
            visible: true,
            weight_class: None,
            width_class: None,
            is_bold: false,
            is_italic: false,
            link_style: None,
            interpolation: Vec::new(),
            manual_interpolation: false,
            style_map_stated: None,
            extra: Extra::new(),
        }
    }
}

fn yes() -> bool {
    true
}
fn is_true(b: &bool) -> bool {
    *b
}

/// One design of the family (a weight, a width…).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Master {
    pub id: String,
    pub name: String,
    /// Design-space coordinates.
    #[serde(default, skip_serializing_if = "PerAxis::is_empty", serialize_with = "crate::per_axis::write")]
    pub location: PerAxis<f64>,
    /// For the metrics in [`Font::metrics`]; a missing value is zero.
    #[serde(default, rename = "metricValues", skip_serializing_if = "Keyed::is_empty", serialize_with = "crate::per_axis::write")]
    pub metric_values: Keyed<MetricId, MetricValue>,
    /// The icon the master is shown with (the reference's icon names, such as `Light`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// Shown in the editor's preview of all masters.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub visible: bool,
    /// Format version 2's name parts, from which the reference derives the name.
    #[serde(default, skip_serializing_if = "NameParts::is_empty")]
    pub name_parts: NameParts,
    /// For the stems in [`Font::stems`]; a missing value is zero.
    #[serde(default, skip_serializing_if = "Keyed::is_empty", serialize_with = "crate::per_axis::write")]
    pub stem_values: Keyed<StemId, f64>,
    /// For the numbers in [`Font::numbers`]; a missing value is zero.
    #[serde(default, skip_serializing_if = "Keyed::is_empty", serialize_with = "crate::per_axis::write")]
    pub number_values: Keyed<NumberId, f64>,
    /// Alignment zones beyond the metrics' overshoots ([`MetricValue::over`]), which hold most.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub zones: Vec<AlignmentZone>,
    /// Guides shown in every glyph of the master.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub guides: Vec<Guide>,
    #[serde(default, skip_serializing_if = "Properties::is_empty")]
    pub properties: Properties,
    #[serde(default, skip_serializing_if = "Params::is_empty")]
    pub params: Params,
    #[serde(default, skip_serializing_if = "UserData::is_empty")]
    pub user_data: UserData,
    #[serde(default, skip_serializing_if = "Extra::is_empty")]
    pub extra: Extra,
}

/// Font-wide information beyond the family name, version and units per em.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FontInfo {
    /// Names and other strings, localised where the format allows.
    #[serde(default, skip_serializing_if = "Properties::is_empty")]
    pub properties: Properties,
    /// Custom parameters: table values, export options, UFO font-info fields.
    #[serde(default, skip_serializing_if = "Params::is_empty")]
    pub params: Params,
    #[serde(default, skip_serializing_if = "Settings::is_empty")]
    pub settings: Settings,
    /// The creation date as the source writes it (`2026-10-08 12:00:00 +0000`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
    #[serde(default, skip_serializing_if = "UserData::is_empty")]
    pub user_data: UserData,
    /// Which style-map names are stated, when the font was made from an instance that leaves some
    /// to be computed; `None`: both. The UFO writer leaves the others out of `fontinfo.plist`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style_map_stated: Option<StyleMapStated>,
    /// Names for combinations of axis values (`STAT` axis value format 4; a designspace's
    /// location labels). At most [`MAX_LOCATION_LABELS`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub location_labels: Vec<LocationLabel>,
    /// Unicode variation sequences, ordered by selector and base character
    /// ([`crate::effective_variation_sequences`] adds those glyph names stand for).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub variation_sequences: Vec<crate::VariationSequence>,
}

/// Most location labels one font keeps.
pub const MAX_LOCATION_LABELS: usize = 1000;

/// A name for one place in the design space.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LocationLabel {
    pub name: String,
    /// `(axis tag, user value)`; an axis not listed sits at its default.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub location: Vec<(String, f64)>,
    /// Left out of names built from labels.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub elidable: bool,
    /// The STAT flag for a label that older applications may use for the same location.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub older_sibling: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub names: Vec<LangName>,
}

impl FontInfo {
    pub fn is_empty(&self) -> bool {
        *self == FontInfo::default()
    }
}

/// Editor settings saved with the document.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    /// Components are not aligned automatically.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disables_automatic_alignment: Option<bool>,
    /// Glyph names are kept as typed, not turned into the nice names of the glyph data.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disables_nice_names: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grid_length: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grid_sub_division: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keyboard_increment: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keyboard_increment_big: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keyboard_increment_huge: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep_alternates_together: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_remove_overlap: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snap_to_objects: Option<bool>,
    /// `default`, `variable`, `layerFont` or `iconSet`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_type: Option<String>,
    #[serde(default, skip_serializing_if = "Extra::is_empty")]
    pub extra: Extra,
}

impl Settings {
    pub fn is_empty(&self) -> bool {
        *self == Settings::default()
    }
}

/// A font source: one family, all its masters and glyphs.
///
/// The parts are behind [`Arc`]s, so cloning a font (an undo snapshot, a background save) copies a
/// handful of pointers, and an edit copies only what it changes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct Font {
    #[serde(default)]
    pub source: Source,
    pub family_name: String,
    pub units_per_em: u16,
    #[serde(default = "one")]
    pub version_major: u16,
    #[serde(default)]
    pub version_minor: u16,
    #[serde(default, skip_serializing_if = "Axes::is_empty")]
    pub axes: Axes,
    #[serde(default)]
    pub metrics: Defs<MetricDef>,
    #[serde(default, skip_serializing_if = "Defs::is_empty")]
    pub stems: Defs<StemDef>,
    #[serde(default, skip_serializing_if = "Defs::is_empty")]
    pub numbers: Defs<NumberDef>,
    pub masters: Arc<Vec<Master>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub instances: Arc<Vec<Instance>>,
    #[serde(default, skip_serializing_if = "FontInfo::is_empty")]
    pub info: Arc<FontInfo>,
    /// In glyph order.
    pub glyphs: GlyphTable,
    #[serde(default, skip_serializing_if = "Kerning::is_empty")]
    pub kerning: Arc<Kerning>,
    #[serde(default, skip_serializing_if = "Features::is_empty")]
    pub features: Arc<Features>,
    /// Named glyph lists outside the feature code (a UFO's groups that are not kerning groups),
    /// in file order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Arc<Vec<Group>>,
    /// The texts of the edit tabs, saved with the document.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub display_strings: Arc<Vec<String>>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// Files a multi-file source holds beside what the model reads (a package's feature files and
    /// UI state, a UFO's `data/` and `images/`), by relative path, written back unchanged.
    #[serde(default, skip_serializing_if = "FileStore::is_empty")]
    pub files: Arc<FileStore>,
    /// Bitmap images of the glyphs at fixed pixel sizes (`crate::strike`), sorted by size and
    /// depth.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bitmap_strikes: Arc<Vec<BitmapStrike>>,
    /// The pages of scans that have adjustments or were traced in Trace Pages; an image says which one it lies on ([`crate::Image::scan`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty", serialize_with = "crate::scan::write_scans")]
    pub scans: Arc<Vec<ScanPage>>,
    #[serde(default, skip_serializing_if = "Extra::is_empty")]
    pub extra: Arc<Extra>,
}

/// A font is written as a file has it ([`Font::as_file`]), whatever happened to its axes and other definitions since it was read.
impl Serialize for Font {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        // The derived function, which writes the fields as they are.
        Font::serialize(&self.as_file(), s)
    }
}

impl<'de> Deserialize<'de> for Font {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Font, D::Error> {
        Font::deserialize(d)
    }
}

/// Relative path (with `/`) → contents. In the native file each file is base64 text.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FileStore(pub std::collections::BTreeMap<String, Arc<[u8]>>);

impl FileStore {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl Serialize for FileStore {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use base64::Engine as _;
        use serde::ser::SerializeMap as _;
        // The text of one file at a time: together they can have hundreds of MB.
        let mut map = s.serialize_map(Some(self.0.len()))?;
        for (path, bytes) in &self.0 {
            map.serialize_entry(path, &base64::engine::general_purpose::STANDARD.encode(bytes))?;
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for FileStore {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        use base64::Engine as _;
        let m = std::collections::BTreeMap::<String, String>::deserialize(d)?;
        let mut out = std::collections::BTreeMap::new();
        for (k, v) in m {
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(v.as_bytes())
                .map_err(|e| <D::Error as serde::de::Error>::custom(format!("file `{k}`: {e}")))?;
            out.insert(k, Arc::from(bytes));
        }
        Ok(FileStore(out))
    }
}

fn one() -> u16 {
    1
}

/// The glyphs in order, with an index by name. Read it as a slice; change it through its methods
/// (or [`Font::glyph_mut`]) so the index stays right.
#[derive(Clone, Debug, Default)]
pub struct GlyphTable {
    order: Arc<Vec<Arc<Glyph>>>,
    /// Name → position of the first glyph with that name.
    index: Arc<HashMap<String, usize>>,
    /// Code point and position of each glyph with it, sorted. Only there after [`GlyphTable::index_codes`]; every change
    /// drops it.
    codes: OnceLock<Arc<Vec<(u32, usize)>>>,
}

impl PartialEq for GlyphTable {
    fn eq(&self, other: &Self) -> bool {
        self.order == other.order
    }
}

impl Deref for GlyphTable {
    type Target = [Arc<Glyph>];
    fn deref(&self) -> &[Arc<Glyph>] {
        &self.order
    }
}

impl GlyphTable {
    pub fn from_glyphs(glyphs: Vec<Arc<Glyph>>) -> Self {
        let mut t = Self { order: Arc::new(glyphs), index: Arc::default(), codes: OnceLock::new() };
        t.reindex();
        t
    }

    fn reindex(&mut self) {
        self.codes.take();
        let mut index = HashMap::with_capacity(self.order.len());
        for (i, g) in self.order.iter().enumerate() {
            index.entry(g.name.clone()).or_insert(i);
        }
        self.index = Arc::new(index);
    }

    /// The position of each glyph by name, to keep for a later comparison: fonts share it until their names or their order
    /// differ.
    pub fn names(&self) -> &Arc<HashMap<String, usize>> {
        &self.index
    }

    pub fn position(&self, name: &str) -> Option<usize> {
        self.index.get(name).copied()
    }

    pub fn get(&self, name: &str) -> Option<&Arc<Glyph>> {
        self.position(name).and_then(|i| self.order.get(i))
    }

    /// The glyphs that are not the very same in `before`, each with the one of its name there. Most keep their place, so only
    /// the others are looked up by name.
    pub fn changed_since<'a>(&'a self, before: &'a GlyphTable) -> impl Iterator<Item = (&'a Arc<Glyph>, Option<&'a Arc<Glyph>>)> {
        self.order.iter().enumerate().filter_map(|(at, now)| {
            if before.order.get(at).is_some_and(|was| Arc::ptr_eq(was, now)) {
                return None;
            }
            let was = before.get(&now.name);
            (!was.is_some_and(|was| Arc::ptr_eq(was, now))).then_some((now, was))
        })
    }

    /// The glyphs of `before` whose names this one lacks.
    pub fn gone_since<'a>(&'a self, before: &'a GlyphTable) -> impl Iterator<Item = &'a Arc<Glyph>> {
        let all = if Arc::ptr_eq(&self.index, &before.index) { &[] } else { before.order.as_slice() };
        let in_place = |at: usize, was: &Glyph| self.order.get(at).is_some_and(|now| now.name == was.name);
        all.iter().enumerate().filter(move |(at, was)| !in_place(*at, was) && self.get(&was.name).is_none()).map(|(_, was)| was)
    }

    /// Makes [`GlyphTable::find_by_code`] fast until the next change. For code that asks it for many characters without
    /// changing the font: building the index takes longer than one search.
    pub fn index_codes(&self) {
        self.codes.get_or_init(|| {
            let mut codes: Vec<(u32, usize)> =
                self.order.iter().enumerate().flat_map(|(i, g)| g.unicodes.iter().map(move |code| (*code, i))).collect();
            codes.sort_unstable();
            Arc::new(codes)
        });
    }

    /// The first glyph with the code point `code` for which `fits` is true.
    pub fn find_by_code(&self, code: u32, mut fits: impl FnMut(&Glyph) -> bool) -> Option<&Arc<Glyph>> {
        let Some(codes) = self.codes.get() else {
            return self.order.iter().find(|g| g.unicodes.contains(&code) && fits(g));
        };
        let from = codes.partition_point(|(own, _)| *own < code);
        let with_code = codes.iter().skip(from).take_while(|(own, _)| *own == code);
        with_code.filter_map(|(_, i)| self.order.get(*i)).find(|g| fits(g))
    }

    pub fn push(&mut self, glyph: Glyph) {
        self.codes.take();
        let i = self.order.len();
        let name = glyph.name.clone();
        Arc::make_mut(&mut self.order).push(Arc::new(glyph));
        Arc::make_mut(&mut self.index).entry(name).or_insert(i);
    }

    /// Inserts a glyph at `index` (at the end when `index` is past it).
    pub fn insert(&mut self, index: usize, glyph: Glyph) {
        let order = Arc::make_mut(&mut self.order);
        order.insert(index.min(order.len()), Arc::new(glyph));
        self.reindex();
    }

    /// Removes the first glyph called `name`.
    pub fn remove(&mut self, name: &str) -> Option<Arc<Glyph>> {
        let i = self.position(name)?;
        let order = Arc::make_mut(&mut self.order);
        if i >= order.len() {
            return None;
        }
        let g = order.remove(i);
        self.reindex();
        Some(g)
    }

    /// Keeps the glyphs for which `keep` is true.
    pub fn retain(&mut self, keep: impl FnMut(&Arc<Glyph>) -> bool) {
        Arc::make_mut(&mut self.order).retain(keep);
        self.reindex();
    }

    /// The glyph at `i` for editing; only it is copied if a snapshot still shares it. A rename
    /// through the returned guard updates the index when the guard is dropped.
    pub fn get_mut_at(&mut self, i: usize) -> Option<GlyphMut<'_>> {
        self.codes.take();
        let order = Arc::make_mut(&mut self.order);
        let slot = order.get_mut(i)?;
        let before = slot.name.clone();
        Some(GlyphMut { glyph: Arc::make_mut(slot), before, index: &mut self.index, position: i })
    }

    pub fn get_mut(&mut self, name: &str) -> Option<GlyphMut<'_>> {
        let i = self.position(name)?;
        self.get_mut_at(i)
    }

    /// Puts `glyph` at `i`, in the place of one with the same name.
    pub(crate) fn share_at(&mut self, i: usize, glyph: Arc<Glyph>) {
        self.codes.take();
        if let Some(slot) = Arc::make_mut(&mut self.order).get_mut(i) {
            debug_assert_eq!(slot.name, glyph.name);
            *slot = glyph;
        }
    }

    /// Whether another font has this very list, and so all of its glyphs.
    pub(crate) fn is_shared(&self) -> bool {
        Arc::strong_count(&self.order) > 1
    }

    /// The glyph pointers themselves, for code that compares snapshots.
    pub fn as_arcs(&self) -> &[Arc<Glyph>] {
        &self.order
    }
}

/// A glyph being edited (see [`GlyphTable::get_mut`]).
pub struct GlyphMut<'a> {
    glyph: &'a mut Glyph,
    before: String,
    index: &'a mut Arc<HashMap<String, usize>>,
    position: usize,
}

impl Deref for GlyphMut<'_> {
    type Target = Glyph;
    fn deref(&self) -> &Glyph {
        self.glyph
    }
}

impl DerefMut for GlyphMut<'_> {
    fn deref_mut(&mut self) -> &mut Glyph {
        self.glyph
    }
}

impl Drop for GlyphMut<'_> {
    fn drop(&mut self) {
        if self.glyph.name != self.before {
            let index = Arc::make_mut(self.index);
            if index.get(&self.before) == Some(&self.position) {
                index.remove(&self.before);
            }
            index.entry(self.glyph.name.clone()).or_insert(self.position);
        }
    }
}

impl Serialize for GlyphTable {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.order.serialize(s)
    }
}

/// Reads a list of glyphs, in whatever form `T` holds one: more than a font can have are refused as they are counted, since
/// one takes many times the memory of its shortest text.
pub fn read_glyphs<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Vec<T>, D::Error> {
    struct Glyphs<T>(std::marker::PhantomData<T>);
    impl<'de, T: Deserialize<'de>> serde::de::Visitor<'de> for Glyphs<T> {
        type Value = Vec<T>;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a list of glyphs")
        }
        fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<Vec<T>, A::Error> {
            let mut out = Vec::new();
            while let Some(glyph) = seq.next_element()? {
                if out.len() >= MAX_GLYPHS {
                    return Err(serde::de::Error::custom(ModelError::TooManyGlyphs));
                }
                out.push(glyph);
            }
            Ok(out)
        }
    }
    d.deserialize_seq(Glyphs(std::marker::PhantomData))
}

impl<'de> Deserialize<'de> for GlyphTable {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        read_glyphs(d).map(GlyphTable::from_glyphs)
    }
}

impl Font {
    /// The name of `master`, one of the font's: a master whose name a `.glyphs` source leaves out
    /// is `Regular`, or `Italic` with an italic angle (glyphsLib's `GSFontMaster.name`). A UFO
    /// without a style name has none.
    pub fn master_name<'a>(&self, master: &'a Master) -> &'a str {
        if !master.name.is_empty() || crate::is_ufo_family(self.source.format) {
            return &master.name;
        }
        let angle = self.metrics.iter().find(|d| d.is_plain(metric::ITALIC_ANGLE)).and_then(|d| master.metric_values.on(d.id));
        if angle.is_some_and(|v| v.pos != 0.0) { "Italic" } else { "Regular" }
    }

    /// What a message calls `master`, one of the font's: its name, else its id. In a designspace
    /// the id is the name the file gives the source, also where the UFO has no style name.
    /// [`Master::name`] itself can be empty, so no message prints it.
    pub fn master_label<'a>(&self, master: &'a Master) -> &'a str {
        let name = self.master_name(master);
        if name.is_empty() { &master.id } else { name }
    }

    /// A new family with one Regular master and the starting glyph set: `.notdef`, `space` and
    /// the basic Latin letters (empty, encoded, ready to draw).
    pub fn new(family_name: impl Into<String>) -> Self {
        let master_id = "m01".to_string();
        let defs = [metric::ASCENDER, metric::CAP_HEIGHT, metric::X_HEIGHT, metric::BASELINE, metric::DESCENDER];
        let values = [800.0, 700.0, 500.0, 0.0, -200.0];
        let overs = [16.0, 16.0, 16.0, -16.0, -16.0];
        let master = Master {
            id: master_id.clone(),
            name: "Regular".into(),
            metric_values: Keyed::as_read(values.iter().zip(overs).map(|(&pos, over)| MetricValue { pos, over }).collect()),
            ..Default::default()
        };
        let mut glyphs = Vec::new();
        let mut notdef = Glyph::new(".notdef");
        let mut layer = Layer::new(&master_id, 500.0);
        layer.shapes.push(Shape::Path(Path::rect(50.0, 0.0, 450.0, 700.0)));
        // The inner contour runs the other way, so it is a hole under the non-zero rule.
        let mut inner = Path::rect(100.0, 50.0, 400.0, 650.0);
        inner.nodes.reverse();
        layer.shapes.push(Shape::Path(inner));
        notdef.layers.push(layer);
        glyphs.push(Arc::new(notdef));
        let mut space = Glyph::new("space");
        space.unicodes.push(0x20);
        space.layers.push(Layer::new(&master_id, 250.0));
        glyphs.push(Arc::new(space));
        for c in ('A'..='Z').chain('a'..='z') {
            let mut g = Glyph::new(c.to_string());
            g.unicodes.push(c as u32);
            g.layers.push(Layer::new(&master_id, 600.0));
            glyphs.push(Arc::new(g));
        }
        Self {
            source: Source::default(),
            family_name: family_name.into(),
            units_per_em: 1000,
            version_major: 1,
            version_minor: 0,
            axes: Default::default(),
            metrics: defs.iter().map(|k| MetricDef::new(k)).collect(),
            stems: Defs::default(),
            numbers: Defs::default(),
            masters: Arc::new(vec![master]),
            instances: Arc::default(),
            info: Arc::default(),
            glyphs: GlyphTable::from_glyphs(glyphs),
            kerning: Arc::default(),
            features: Arc::default(),
            groups: Arc::default(),
            display_strings: Arc::default(),
            note: String::new(),
            files: Arc::default(),
            bitmap_strikes: Arc::default(),
            scans: Arc::default(),
            extra: Arc::default(),
        }
    }

    /// The first master: the one a command works on when none is named. The master that a variable font is built from, and that
    /// stands at the axes' defaults, is [`crate::axes::origin`].
    pub fn default_master(&self) -> Result<&Master, ModelError> {
        self.masters.first().ok_or(ModelError::NoMaster)
    }

    pub fn master(&self, id: &str) -> Result<&Master, ModelError> {
        self.masters.iter().find(|m| m.id == id).ok_or_else(|| ModelError::NoSuchMaster(id.to_string()))
    }

    /// The value of the plain metric `kind` (no name, no filter) for `master`, if the font
    /// defines one. A master without a value for it has zero.
    pub fn metric(&self, master: &Master, kind: &str) -> Option<MetricValue> {
        let def = self.metrics.iter().find(|d| d.is_plain(kind))?;
        Some(master.metric_values.on(def.id).copied().unwrap_or_default())
    }

    /// The position of the plain metric `kind` for `master`, or `default` when the font has none.
    pub fn metric_pos(&self, master: &Master, kind: &str, default: f64) -> f64 {
        self.metric(master, kind).map_or(default, |v| v.pos)
    }

    /// The top and the bottom a letter without a height or origin of its own takes in a column: the typographic ascender
    /// and descender of `master`, as an exported font states them, else its ascender and descender.
    pub fn column_em(&self, master: &Master) -> (f64, f64) {
        let upm = f64::from(self.units_per_em);
        let stated = |name: &str| {
            let value = master.params.get(name).or_else(|| self.info.params.get(name))?;
            value.as_num().map(|n| n.as_f64()).filter(|n| n.is_finite())
        };
        (
            stated("typoAscender").unwrap_or_else(|| self.metric_pos(master, crate::metric::ASCENDER, upm * 0.8)),
            stated("typoDescender").unwrap_or_else(|| self.metric_pos(master, crate::metric::DESCENDER, -upm * 0.2)),
        )
    }

    /// Sets the position of the plain metric `kind` for `master`, adding the definition (with a
    /// zero value for the other masters) when the font has none.
    pub fn set_metric_pos(&mut self, master_id: &str, kind: &str, pos: f64) -> Result<(), ModelError> {
        if !self.masters.iter().any(|m| m.id == master_id) {
            return Err(ModelError::NoSuchMaster(master_id.to_string()));
        }
        if !self.metrics.iter().any(|d| d.is_plain(kind)) {
            self.metrics.edit().push(MetricDef::new(kind));
        }
        let Some(id) = self.metrics.iter().find(|d| d.is_plain(kind)).map(|d| d.id) else { return Ok(()) };
        for m in Arc::make_mut(&mut self.masters).iter_mut().filter(|m| m.id == master_id) {
            if let Some(v) = m.metric_values.entry(&self.metrics, id) {
                v.pos = pos;
            }
        }
        Ok(())
    }

    /// The glyph called `name`.
    pub fn glyph(&self, name: &str) -> Option<&Arc<Glyph>> {
        self.glyphs.get(name)
    }

    /// The glyph that a character shows: the first exported one with the code point, which is the one a font file maps it to;
    /// the first one with it where none is exported, so that a draft can still be typed.
    pub fn encoded_glyph(&self, code: u32) -> Option<&Arc<Glyph>> {
        self.exported_first().find(|g| g.unicodes.contains(&code))
    }

    /// Every code point of the font with its [`Font::encoded_glyph`].
    pub fn encoded_glyphs(&self) -> HashMap<u32, &Arc<Glyph>> {
        let mut out = HashMap::new();
        for glyph in self.exported_first() {
            for code in &glyph.unicodes {
                out.entry(*code).or_insert(glyph);
            }
        }
        out
    }

    fn exported_first(&self) -> impl Iterator<Item = &Arc<Glyph>> {
        self.glyphs.iter().filter(|g| g.export).chain(self.glyphs.iter().filter(|g| !g.export))
    }

    /// The glyph for editing. Only this glyph is copied if a snapshot still shares it.
    pub fn glyph_mut(&mut self, name: &str) -> Result<GlyphMut<'_>, ModelError> {
        self.glyphs.get_mut(name).ok_or_else(|| ModelError::NoSuchGlyph(name.to_string()))
    }

    /// Appends a glyph with an empty layer for every master.
    pub fn add_glyph(&mut self, name: &str, unicodes: Vec<u32>, width: f64) -> Result<(), ModelError> {
        self.add_glyph_at(self.glyphs.len(), name, unicodes, width)
    }

    /// Inserts a glyph with an empty layer for every master at `index` of the stored order (at
    /// the end when `index` is past it). [`crate::insertion_index`] gives a new glyph's place.
    pub fn add_glyph_at(&mut self, index: usize, name: &str, unicodes: Vec<u32>, width: f64) -> Result<(), ModelError> {
        if name.is_empty() {
            return Err(ModelError::EmptyGlyphName);
        }
        if self.glyph(name).is_some() {
            return Err(ModelError::DuplicateGlyph(name.to_string()));
        }
        if self.glyphs.len() >= MAX_GLYPHS {
            return Err(ModelError::TooManyGlyphs);
        }
        let mut g = Glyph::new(name);
        g.unicodes = unicodes;
        g.layers = self.masters.iter().map(|m| Layer::new(&m.id, width)).collect();
        self.glyphs.insert(index, g);
        Ok(())
    }

    /// Removes the first glyph called `name`, and what [`Font::forget_glyphs`] takes out when no other glyph has that name.
    pub fn remove_glyph(&mut self, name: &str) -> Result<(), ModelError> {
        self.glyphs.remove(name).ok_or_else(|| ModelError::NoSuchGlyph(name.to_string()))?;
        if self.glyph(name).is_none() {
            self.forget_glyphs(|n| n == name);
        }
        Ok(())
    }

    /// Takes out what belongs to glyphs that are gone, by name: their variation sequences, their bitmaps, and the references
    /// to them in the bitmaps of other glyphs. A new glyph with one of the names would take these over. Whatever removes
    /// glyphs from a document calls it.
    pub fn forget_glyphs(&mut self, gone: impl Fn(&str) -> bool) {
        if self.info.variation_sequences.iter().any(|s| gone(&s.glyph)) {
            Arc::make_mut(&mut self.info).variation_sequences.retain(|s| !gone(&s.glyph));
        }
        let named = |s: &BitmapStrike| s.glyphs.iter().any(|g| gone(&g.glyph) || g.references.iter().any(|r| gone(&r.glyph)));
        if self.bitmap_strikes.iter().any(named) {
            for s in Arc::make_mut(&mut self.bitmap_strikes).iter_mut() {
                s.glyphs.retain(|g| !gone(&g.glyph));
                for g in s.glyphs.iter_mut() {
                    g.references.retain(|r| !gone(&r.glyph));
                }
            }
        }
    }

    /// The outline of `glyph` on `master` with its components resolved, in font units.
    ///
    /// Cap components ([`crate::attach`]) and corner components ([`crate::corner`]) are fitted
    /// into the paths they sit on, caps first, and smart
    /// components are drawn interpolated ([`crate::smart`]), after the layer's other shapes, as
    /// the reference compilers order them. A cap or corner that cannot be fitted is left out on its
    /// own, a layer past a work or node limit is drawn with none, and a smart component that
    /// cannot be interpolated is drawn as a plain component. A component pinned to a master or
    /// layer of its base glyph ([`Component::pinned_layer`]) is drawn from there, and so is what
    /// its base glyph is made of; one with a location of its own ([`crate::pinned`]) is drawn
    /// interpolated there, or without it when its base glyph cannot be interpolated.
    ///
    /// Bounded work: components nest at most [`MAX_COMPONENT_DEPTH`] deep, at most
    /// [`MAX_OUTLINE_ELEMENTS`] shapes are looked at and the result has at most as many segments,
    /// every point is within [`MAX_COORDINATE`], and at most
    /// [`crate::smart::MAX_SMART_DRAWS_PER_LAYER`] smart components are drawn.
    pub fn outline(&self, glyph: &str, master: &str) -> Result<BezPath, ModelError> {
        let g = self.glyph(glyph).ok_or_else(|| ModelError::NoSuchGlyph(glyph.to_string()))?;
        self.outline_of(g, master)
    }

    /// [`Font::outline`] for a glyph already in hand (no lookup by name for the glyph itself).
    pub fn outline_of(&self, glyph: &Glyph, master: &str) -> Result<BezPath, ModelError> {
        let mut budget = OutlineBudget::default();
        self.outline_at(glyph, master, 0, &mut budget)
    }

    /// The outline of one layer of `glyph` (a master layer or any other), with its components
    /// resolved as [`Font::outline_of`] does, read for the layer's master.
    pub fn layer_outline_of(&self, glyph: &Glyph, layer: &Layer) -> Result<BezPath, ModelError> {
        let mut budget = OutlineBudget::default();
        self.layer_outline(glyph, layer, 0, &mut budget)
    }

    fn outline_at(&self, g: &Glyph, master: &str, depth: usize, budget: &mut OutlineBudget) -> Result<BezPath, ModelError> {
        match g.layer(master) {
            Some(layer) => self.layer_outline(g, layer, depth, budget),
            None if depth > MAX_COMPONENT_DEPTH => Err(ModelError::ComponentCycle(g.name.clone())),
            None => Ok(BezPath::new()),
        }
    }

    /// The outline of one layer of `g`, its components read for the layer's master.
    fn layer_outline(&self, g: &Glyph, layer: &Layer, depth: usize, budget: &mut OutlineBudget) -> Result<BezPath, ModelError> {
        let (glyph, master) = (g.name.as_str(), layer.master.as_str());
        if depth > MAX_COMPONENT_DEPTH {
            return Err(ModelError::ComponentCycle(glyph.to_string()));
        }
        budget.look(layer.shapes.len().saturating_add(1), glyph)?;
        let bad = |message: &str| ModelError::BadOutline { glyph: glyph.to_string(), message: message.to_string() };
        let mut out = BezPath::new();
        // Caps and other attachments go in first, then corners. One that cannot be fitted is left
        // out, as the compile leaves it.
        budget.read = budget.read.saturating_add(crate::attach::fitting_cost(self, layer));
        let cornered = crate::pinned::fitted(self, layer);
        let shapes = cornered.as_deref().unwrap_or(&layer.shapes);
        // Smart components come after the layer's other shapes.
        let mut tail = BezPath::new();
        for shape in shapes {
            let part = match shape {
                Shape::Path(p) => {
                    budget.read = budget.read.saturating_add(p.nodes.len());
                    p.to_bez().map_err(|message| bad(&message))?
                }
                Shape::Component(c) => {
                    if c.transform.numbers().iter().any(|v| !v.is_finite()) {
                        return Err(bad("a component transform is not a number"));
                    }
                    let drawn = crate::smart::component_shapes_counted(self, c, master, &mut budget.smart_draws, &mut budget.read).ok().flatten();
                    if let Some(drawn) = drawn {
                        let part = self.shapes_outline(&drawn, master, depth + 1, budget, glyph)?;
                        budget.charge(&part, glyph)?;
                        tail.extend(part);
                        continue;
                    }
                    self.plain_component_outline(c, master, depth + 1, budget, glyph)?
                }
                Shape::Image(_) | Shape::Raw(_) => continue,
            };
            // Charge what this glyph adds, including what its components brought, so nested
            // references cannot multiply the work past the budget.
            budget.charge(&part, glyph)?;
            out.extend(part);
        }
        out.extend(tail);
        Ok(out)
    }

    /// The outline of shapes a smart component drew: paths as they are, components resolved.
    fn shapes_outline(&self, shapes: &[Shape], master: &str, depth: usize, budget: &mut OutlineBudget, glyph: &str) -> Result<BezPath, ModelError> {
        let mut out = BezPath::new();
        for shape in shapes {
            match shape {
                Shape::Path(p) => {
                    budget.read = budget.read.saturating_add(p.nodes.len());
                    out.extend(p.to_bez().map_err(|message| ModelError::BadOutline { glyph: glyph.to_string(), message })?);
                }
                Shape::Component(c) => out.extend(self.plain_component_outline(c, master, depth, budget, glyph)?),
                Shape::Image(_) | Shape::Raw(_) => {}
            }
        }
        Ok(out)
    }

    /// The outline the component `c` draws on a layer of `master`, its transform applied: a smart
    /// component interpolated as [`Font::outline`] draws it, any other its base glyph's outline, on
    /// the master or layer the component is pinned to.
    pub fn component_outline(&self, c: &Component, master: &str) -> Result<BezPath, ModelError> {
        self.component_outline_counted(c, master).0
    }

    /// [`Font::component_outline`], and an estimate of what it took: the nodes, shapes and path elements that were read and put
    /// together, and the fitting of attachments and corners ([`crate::attach::fitting_cost`]). A component that draws nothing or
    /// cannot be resolved may take as much as a large one. The number is known only afterwards: it stops nothing. The search for
    /// a layer among many, and the copies of what a layer holds beside its shapes and hints, are not in it.
    pub fn component_outline_counted(&self, c: &Component, master: &str) -> (Result<BezPath, ModelError>, usize) {
        let mut budget = OutlineBudget::default();
        let drawn = crate::smart::component_shapes_counted(self, c, master, &mut budget.smart_draws, &mut budget.read).ok().flatten();
        let out = match drawn {
            Some(drawn) => self.shapes_outline(&drawn, master, 1, &mut budget, &c.glyph),
            None => self.plain_component_outline(c, master, 1, &mut budget, &c.glyph),
        };
        let past = if matches!(out, Err(ModelError::OutlineTooLarge(_))) { MAX_OUTLINE_ELEMENTS } else { 0 };
        (out, budget.spent().saturating_add(past))
    }

    /// The outline of the plain component `c` of `glyph`: its base glyph's outline, transformed.
    fn plain_component_outline(
        &self,
        c: &Component,
        master: &str,
        depth: usize,
        budget: &mut OutlineBudget,
        glyph: &str,
    ) -> Result<BezPath, ModelError> {
        let bad = |message: String| ModelError::BadOutline { glyph: glyph.to_string(), message };
        if c.transform.numbers().iter().any(|v| !v.is_finite()) {
            return Err(bad("a component transform is not a number".into()));
        }
        let base = self.glyph(&c.glyph).ok_or_else(|| ModelError::NoSuchGlyph(c.glyph.clone()))?;
        // One that cannot be drawn with its strokes kept is scaled as a whole.
        if crate::kept_outline::is_kept(self, c)
            && let Ok(paths) = crate::pinned::component_paths_counted(self, c, master, &mut budget.read)
        {
            let mut out = BezPath::new();
            for p in &paths {
                out.extend(p.to_bez().map_err(bad)?);
            }
            return Ok(out);
        }
        let located =
            c.location().and_then(|at| crate::pinned::located_paths(self, base, &at, master, depth, &mut budget.visits, &mut budget.read).ok());
        let mut inner = match (located, c.pinned_layer(base)) {
            (Some(paths), _) => {
                let mut out = BezPath::new();
                for p in &paths {
                    budget.read = budget.read.saturating_add(p.nodes.len());
                    out.extend(p.to_bez().map_err(bad)?);
                }
                out
            }
            (None, Some(layer)) => self.layer_outline(base, layer, depth, budget)?,
            (None, None) => self.outline_at(base, master, depth, budget)?,
        };
        inner.apply_affine(c.affine());
        // A transform can push points anywhere: hold the result to the same limits.
        let far = |p: Point| !(in_range(p.x) && in_range(p.y));
        let off_limits = inner.elements().iter().any(|el| match *el {
            glyphcraft_geom::PathEl::MoveTo(p) | glyphcraft_geom::PathEl::LineTo(p) => far(p),
            glyphcraft_geom::PathEl::QuadTo(a, p) => far(a) || far(p),
            glyphcraft_geom::PathEl::CurveTo(a, b, p) => far(a) || far(b) || far(p),
            glyphcraft_geom::PathEl::ClosePath => false,
        });
        if off_limits {
            return Err(bad(format!("a component of `{}` puts points beyond ±{MAX_COORDINATE}", c.glyph)));
        }
        Ok(inner)
    }

    /// The checks that concern the font as a whole (not the inside of any glyph).
    fn check_font_level(&self) -> Result<(), ModelError> {
        if !UPM_RANGE.contains(&self.units_per_em) {
            return Err(ModelError::BadUnitsPerEm(u32::from(self.units_per_em)));
        }
        // A source may leave the family name empty; a compiled font then gets a stand-in.
        if !self.family_name.is_empty() {
            check_name("family", &self.family_name)?;
        }
        if self.masters.is_empty() {
            return Err(ModelError::NoMaster);
        }
        let mut ids = HashSet::new();
        for m in self.masters.iter() {
            // A master may have no name of its own: the reference derives one from its axis values.
            if !m.name.is_empty() {
                check_name("master", &m.name)?;
            }
            check_name("master id", &m.id)?;
            if !ids.insert(m.id.as_str()) {
                return Err(ModelError::DuplicateMaster(m.id.clone()));
            }
            if !m.metric_values.values().all(|v| in_range(v.pos) && in_range(v.over)) {
                return Err(ModelError::BadMetric(if m.name.is_empty() { m.id.clone() } else { m.name.clone() }));
            }
        }
        if self.glyphs.len() > MAX_GLYPHS {
            return Err(ModelError::TooManyGlyphs);
        }
        Ok(())
    }

    /// Every glyph has a name of its own.
    fn check_glyph_names(&self) -> Result<(), ModelError> {
        let mut names = HashSet::new();
        for g in self.glyphs.iter() {
            if g.name.is_empty() {
                return Err(ModelError::EmptyGlyphName);
            }
            if !names.insert(g.name.as_str()) {
                return Err(ModelError::DuplicateGlyph(g.name.clone()));
            }
        }
        Ok(())
    }

    /// Whether the glyphs have the names of `before`'s, place by place.
    fn named_as(&self, before: &Font) -> bool {
        let (now, was) = (self.glyphs.as_arcs(), before.glyphs.as_arcs());
        now.len() == was.len() && now.iter().zip(was).all(|(a, b)| Arc::ptr_eq(a, b) || a.name == b.name)
    }

    /// The checks inside one glyph: its name, code points, layers, and that every path is a
    /// well-formed node list within the coordinate limits. (Whether components resolve is checked
    /// when an outline is asked for: a component may name a glyph that is added later.)
    pub fn check_glyph(&self, g: &Glyph) -> Result<(), ModelError> {
        check_glyph_with(g, &|id| self.masters.iter().any(|m| m.id == id))
    }

    /// [`Font::check_glyph`] for many glyphs: the masters are looked up in a set, so that a font with
    /// many masters and many layers is not a product of the two.
    fn check_glyphs<'a>(&self, mut glyphs: impl Iterator<Item = &'a Arc<Glyph>>) -> Result<(), ModelError> {
        let masters: HashSet<&str> = self.masters.iter().map(|m| m.id.as_str()).collect();
        glyphs.try_for_each(|g| check_glyph_with(g, &|id| masters.contains(id)))
    }

    /// The numbers outside the glyphs that have no range of their own are finite. JSON has no other
    /// number: one would be stored as `null`, and the native file could not be read again. With
    /// `before`, only the parts no longer shared with it are looked at.
    fn check_numbers(&self, before: Option<&Font>) -> Result<(), ModelError> {
        fn changed<T>(now: &Arc<T>, before: Option<&Arc<T>>) -> bool {
            before.is_none_or(|b| !Arc::ptr_eq(now, b))
        }
        fn finite(mut values: impl Iterator<Item = f64>) -> bool {
            values.all(f64::is_finite)
        }
        let label = |what: &str, name: &str| ModelError::NotFinite(format!("{what} `{name}`"));
        if changed(&self.masters, before.map(|b| &b.masters)) {
            for m in self.masters.iter() {
                let lists = m.location.values().chain(m.stem_values.values()).chain(m.number_values.values()).copied();
                let zones = m.zones.iter().flat_map(|z| [z.pos, z.size]);
                let guides = m.guides.iter().flat_map(|g| [g.x, g.y, g.angle]);
                if !finite(lists.chain(zones).chain(guides)) {
                    return Err(label("master", if m.name.is_empty() { &m.id } else { &m.name }));
                }
            }
        }
        if before.is_none_or(|b| !self.axes.shares(&b.axes)) {
            for a in self.axes.iter() {
                let range = a.range.iter().flat_map(|r| [r.minimum, r.default, r.maximum]);
                let labels = a.labels.iter().flat_map(|l| [Some(l.user_value), l.user_minimum, l.user_maximum, l.linked_user_value]).flatten();
                if !finite(range.chain(a.values.iter().copied()).chain(labels)) {
                    return Err(label("axis", &a.name));
                }
            }
        }
        if changed(&self.instances, before.map(|b| &b.instances)) {
            let class = |c: &Option<StyleClass>| if let Some(StyleClass::Number(n)) = c { Some(*n) } else { None };
            for i in self.instances.iter() {
                let classes = [class(&i.weight_class), class(&i.width_class)].into_iter().flatten();
                if !finite(i.location.values().copied().chain(i.interpolation.iter().map(|(_, w)| *w)).chain(classes)) {
                    return Err(label("instance", &i.name));
                }
            }
        }
        if changed(&self.info, before.map(|b| &b.info)) {
            let s = &self.info.settings;
            let settings = [s.grid_length, s.grid_sub_division, s.keyboard_increment, s.keyboard_increment_big, s.keyboard_increment_huge];
            if !finite(settings.into_iter().flatten()) {
                return Err(ModelError::NotFinite("the font's settings".into()));
            }
            for l in &self.info.location_labels {
                if !finite(l.location.iter().map(|(_, v)| *v)) {
                    return Err(label("location label", &l.name));
                }
            }
        }
        if changed(&self.kerning, before.map(|b| &b.kerning)) {
            let k = &self.kerning;
            for m in k.ltr.0.iter().chain(&k.rtl.0).chain(&k.vertical.0) {
                if let Some(f) = m.firsts.iter().find(|f| !finite(f.seconds.iter().map(|(_, v)| *v))) {
                    return Err(label("the kerning pairs of", &f.first));
                }
            }
            if let Some(c) = k.context.iter().find(|c| !finite(c.values.iter().map(|(_, v)| *v))) {
                return Err(label("the kerning context", &c.context));
            }
        }
        Ok(())
    }

    /// Every invariant a font must satisfy: what a file must pass to load, and what every
    /// command must leave true. `Err` names the first problem.
    pub fn check(&self) -> Result<(), ModelError> {
        self.check_font_level()?;
        self.check_glyph_names()?;
        self.check_numbers(None)?;
        crate::strike::check_strikes(&self.bitmap_strikes)?;
        crate::scan::check_scans(&self.scans).map_err(ModelError::BadScan)?;
        self.check_glyphs(self.glyphs.iter())
    }

    /// [`Font::check`] for a font that was valid as `before` and has since been edited: only the
    /// glyphs that are no longer shared with `before` are looked into. This is what keeps an edit
    /// to one glyph from costing a pass over the whole font.
    pub fn check_changed(&self, before: &Font) -> Result<(), ModelError> {
        self.check_font_level()?;
        if !self.named_as(before) {
            self.check_glyph_names()?;
        }
        self.check_numbers(Some(before))?;
        // Strikes can hold many megabytes of pixels: they are checked only when an edit changed them.
        if !Arc::ptr_eq(&self.bitmap_strikes, &before.bitmap_strikes) {
            crate::strike::check_strikes(&self.bitmap_strikes)?;
        }
        if !Arc::ptr_eq(&self.scans, &before.scans) {
            crate::scan::check_scans(&self.scans).map_err(ModelError::BadScan)?;
        }
        // The only thing a glyph's check reads of the masters is which ids there are, so a glyph
        // that was not edited can become wrong only when an id is gone.
        if !Arc::ptr_eq(&self.masters, &before.masters) {
            let ids: HashSet<&str> = self.masters.iter().map(|m| m.id.as_str()).collect();
            if before.masters.iter().any(|m| !ids.contains(m.id.as_str())) {
                return self.check_glyphs(self.glyphs.iter());
            }
        }
        if Arc::ptr_eq(&self.glyphs.order, &before.glyphs.order) {
            return Ok(());
        }
        let shared: HashSet<*const Glyph> = before.glyphs.iter().map(Arc::as_ptr).collect();
        self.check_glyphs(self.glyphs.iter().filter(|g| !shared.contains(&Arc::as_ptr(g))))
    }

    /// Whether this font has the same contents as `before`, compared cheaply: parts still shared
    /// with `before` are equal without looking inside, so after an edit only what was copied is
    /// compared. This is how an edit that changed nothing is told apart.
    pub fn same_as(&self, before: &Font) -> bool {
        fn arc_eq<T: PartialEq>(a: &Arc<T>, b: &Arc<T>) -> bool {
            Arc::ptr_eq(a, b) || a == b
        }
        self.source == before.source
            && self.family_name == before.family_name
            && self.units_per_em == before.units_per_em
            && self.version_major == before.version_major
            && self.version_minor == before.version_minor
            && self.metrics == before.metrics
            && self.stems == before.stems
            && self.numbers == before.numbers
            && arc_eq(&self.masters, &before.masters)
            && arc_eq(&self.extra, &before.extra)
            && arc_eq(&self.files, &before.files)
            && arc_eq(&self.bitmap_strikes, &before.bitmap_strikes)
            && arc_eq(&self.scans, &before.scans)
            && arc_eq(&self.kerning, &before.kerning)
            && arc_eq(&self.features, &before.features)
            && arc_eq(&self.groups, &before.groups)
            && arc_eq(&self.display_strings, &before.display_strings)
            && self.note == before.note
            && self.axes == before.axes
            && arc_eq(&self.instances, &before.instances)
            && arc_eq(&self.info, &before.info)
            && (Arc::ptr_eq(&self.glyphs.order, &before.glyphs.order)
                || self.glyphs.len() == before.glyphs.len() && self.glyphs.iter().zip(before.glyphs.iter()).all(|(a, b)| arc_eq(a, b)))
    }
}

impl Layer {
    /// The checks [`Font::check_glyph`] makes on one layer that need neither the font nor the
    /// glyph: the advance width, the shapes ([`check_shapes`]), anchor positions, the layer's data
    /// and its background's shapes. For data built outside the model (a filter module's output)
    /// before it replaces a layer. `Err` names the first problem.
    pub fn check_contents(&self) -> Result<(), String> {
        let bad = |message: String| ModelError::BadOutline { glyph: String::new(), message };
        let text = |e: ModelError| match e {
            ModelError::BadOutline { message, .. } => message,
            e => e.to_string(),
        };
        if !in_range(self.width) {
            return Err(format!("the advance width {} is not a number or is beyond ±{MAX_COORDINATE}", self.width));
        }
        check_shapes(&self.shapes, &bad).map_err(text)?;
        if self.anchors.iter().any(|a| !(in_range(a.x) && in_range(a.y))) {
            return Err("an anchor position is not a number or is out of range".into());
        }
        check_layer_info(&self.info)?;
        if let Some(b) = &self.info.background {
            check_shapes(&b.shapes, &bad).map_err(text)?;
        }
        check_masks(self, &bad).map_err(text)?;
        Ok(())
    }
}

/// The checks of [`Font::check_glyph`], with `has_master` telling which ids are masters'.
fn check_glyph_with(g: &Glyph, has_master: &dyn Fn(&str) -> bool) -> Result<(), ModelError> {
    let bad = |message: String| ModelError::BadOutline { glyph: g.name.clone(), message };
    if g.name.is_empty() {
        return Err(ModelError::EmptyGlyphName);
    }
    check_name("glyph", &g.name)?;
    if g.unicodes.len() > MAX_UNICODES {
        return Err(ModelError::TooManyUnicodes { glyph: g.name.clone() });
    }
    if let Some(&value) = g.unicodes.iter().find(|u| char::from_u32(**u).is_none()) {
        return Err(ModelError::BadUnicode { glyph: g.name.clone(), value });
    }
    check_glyph_info(g)?;
    let mut layer_ids = HashSet::new();
    for l in &g.layers {
        if !has_master(&l.master) {
            return Err(ModelError::NoSuchMaster(l.master.clone()));
        }
        if !layer_ids.insert(l.id.as_str()) {
            return Err(ModelError::DuplicateLayer { glyph: g.name.clone(), master: l.id.clone() });
        }
        if !in_range(l.width) {
            return Err(bad(format!("the advance width {} is not a number or is beyond ±{MAX_COORDINATE}", l.width)));
        }
        check_shapes(&l.shapes, &bad)?;
        if l.anchors.iter().any(|a| !(in_range(a.x) && in_range(a.y))) {
            return Err(bad("an anchor position is not a number or is out of range".into()));
        }
        check_layer_info(&l.info).map_err(|message| ModelError::BadLayerInfo { glyph: g.name.clone(), layer: l.id.clone(), message })?;
        if let Some(b) = &l.info.background {
            check_shapes(&b.shapes, &bad)?;
        }
        check_masks(l, &bad)?;
    }
    Ok(())
}

/// The shapes of the masks of a layer keep the limits of its own.
fn check_masks(layer: &Layer, bad: &dyn Fn(String) -> ModelError) -> Result<(), ModelError> {
    let masks = [LayerSide::Mask, LayerSide::BackgroundMask].into_iter().filter_map(|side| layer.mask_on(side));
    masks.into_iter().try_for_each(|mask| check_shapes(&mask.shapes, bad))
}

/// Every path is a well-formed node list within the coordinate limits, every component names a
/// glyph and has a finite transform, every image has a finite placement, and the shapes' data
/// keeps its limits (`crate::shape_info`).
fn check_shapes(shapes: &[Shape], bad: &dyn Fn(String) -> ModelError) -> Result<(), ModelError> {
    for shape in shapes {
        match shape {
            Shape::Path(p) => {
                p.to_bez().map_err(bad)?;
                for n in p.nodes.iter().filter(|n| !n.info.is_default()) {
                    n.info.hoi.check().map_err(bad)?;
                }
                if !p.info.is_default() {
                    crate::shape_info::check_attrs(&p.info.attrs).map_err(bad)?;
                }
            }
            Shape::Component(c) => {
                check_name("component glyph", &c.glyph)?;
                if c.transform.numbers().iter().any(|v| !v.is_finite()) {
                    return Err(bad("a component transform is not a number".into()));
                }
                if !c.info.is_default() {
                    crate::shape_info::check_component_info(&c.info).map_err(bad)?;
                }
            }
            Shape::Image(i) => {
                let numbers = i.transform.numbers().into_iter().chain(i.crop.into_iter().flatten()).chain(i.alpha);
                if !numbers.into_iter().all(f64::is_finite) {
                    return Err(bad("an image's placement, crop or alpha is not a number".into()));
                }
            }
            Shape::Raw(_) => {}
        }
    }
    Ok(())
}

/// What resolving one outline may still spend.
struct OutlineBudget {
    /// Path elements.
    elements: usize,
    /// Shapes looked at: components of glyphs that draw nothing add no elements.
    shapes: usize,
    /// Smart components drawn.
    smart_draws: usize,
    /// Components looked at while components at a location of their own are drawn.
    visits: usize,
    /// What was read so far: the nodes of paths, those of every layer an interpolated component is made from, and an estimate of
    /// the fitting of attachments and corners. It has no limit of its own.
    read: usize,
}

impl Default for OutlineBudget {
    fn default() -> Self {
        Self {
            elements: MAX_OUTLINE_ELEMENTS,
            shapes: MAX_OUTLINE_ELEMENTS,
            smart_draws: crate::smart::MAX_SMART_DRAWS_PER_LAYER,
            visits: crate::pinned::MAX_PINNED_VISITS,
            read: 0,
        }
    }
}

impl OutlineBudget {
    /// What was taken from it so far, all kinds together.
    fn spent(&self) -> usize {
        let full = Self::default();
        let taken = [
            (full.elements, self.elements),
            (full.shapes, self.shapes),
            (full.smart_draws, self.smart_draws),
            (full.visits, self.visits),
            (self.read, 0),
        ];
        taken.iter().fold(0, |sum, (full, left)| sum.saturating_add(full.saturating_sub(*left)))
    }

    fn look(&mut self, shapes: usize, glyph: &str) -> Result<(), ModelError> {
        self.shapes = self.shapes.checked_sub(shapes).ok_or_else(|| ModelError::OutlineTooLarge(glyph.to_string()))?;
        Ok(())
    }

    fn charge(&mut self, part: &BezPath, glyph: &str) -> Result<(), ModelError> {
        self.elements = self.elements.checked_sub(part.elements().len()).ok_or_else(|| ModelError::OutlineTooLarge(glyph.to_string()))?;
        Ok(())
    }
}
