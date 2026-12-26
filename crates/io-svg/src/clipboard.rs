//! The clipboard fragment: our own JSON for copied shapes, anchors and guides (the `clipboard`
//! format row). `edit.copy` puts it on the clipboard next to the SVG flavour; `edit.paste`
//! prefers it, because it keeps every attribute the model has.
//!
//! The document is one JSON object:
//!
//! ```json
//! {"format": "glyphcraft-clipboard", "version": 1, "unitsPerEm": 1000,
//!  "shapes": [{"path": {…}}, {"component": {…}}],
//!  "anchors": [{"name": "top", "x": 250, "y": 700}],
//!  "guides": [{"scope": "local", "guide": {"x": 0, "y": 500}}]}
//! ```
//!
//! Shapes, anchors, guides and hints are written as the native file writes them. Empty lists are left
//! out. `unitsPerEm` is that of the font they were copied from, so that a paste into a font of
//! another size can scale them; text without it is pasted as it is. A reader takes the versions
//! up to its own and refuses newer ones; fields it does not know are ignored. Pasted text is untrusted: [`decode`] caps its size and its counts and checks every
//! number before the engine sees it.
//!
//! `hints` is optional: the PostScript hints, TrueType instructions, corner, cap and segment components and brushes that hang on the
//! shapes, with these counted from 0. `hinting` says what their zone and stem numbers mean ([`FragmentHinting`]).
//!
//! `masters` is optional ([`FragmentMasters`]): the same parts as the other masters of the glyph draw them, with the masters of
//! that font, so that a paste into a font with the same ones can give each its own. `shapes` is what a reader without it pastes.
//! `glyph`, `document` and `session` say where the parts are from: a paste into the same glyph brings them back, one into another
//! adds them.
//!
//! ```json
//! {"masters": {"glyph": "n", "document": 1, "session": "9f86d081884c7d65", "axes": ["wght"],
//!              "masters": [{"id": "m01", "location": [400]}, {"id": "m02", "location": [700]}],
//!              "from": {"layer": "m01", "master": "m01", "location": [400]},
//!              "layers": [{"place": {"layer": "m02", "master": "m02", "location": [700]}, "shapes": […], "anchors": […]}]}}
//! ```

use glyphcraft_model::{
    Anchor, AxisRule, Component, Guide, Hint, MAX_COORDINATE, MAX_LAYER_GUIDES, MAX_LAYER_HINTS, MAX_NAME_LEN, MAX_OUTLINE_ELEMENTS, Path, Shape,
};
use serde::{Deserialize, Serialize};

/// The `format` value that marks our fragment.
pub const FRAGMENT_FORMAT: &str = "glyphcraft-clipboard";
/// The fragment version this build writes, and the newest it reads.
pub const FRAGMENT_VERSION: u32 = 1;
/// Largest fragment, in bytes.
pub const MAX_FRAGMENT_BYTES: usize = 16 << 20;
/// Most shapes one fragment may hold.
pub const MAX_FRAGMENT_SHAPES: usize = 10_000;
/// Most nodes all the fragment's paths may hold together.
pub const MAX_FRAGMENT_NODES: usize = MAX_OUTLINE_ELEMENTS;
/// Most anchors one fragment may hold.
pub const MAX_FRAGMENT_ANCHORS: usize = 4096;
/// Most guides one fragment may hold.
pub const MAX_FRAGMENT_GUIDES: usize = MAX_LAYER_GUIDES;
/// Most hints one drawing of a fragment may hold.
pub const MAX_FRAGMENT_HINTS: usize = MAX_LAYER_HINTS;
/// Most layers beside its own whose drawing one fragment may hold.
pub const MAX_FRAGMENT_LAYERS: usize = 64;
/// Most masters one fragment may name.
pub const MAX_FRAGMENT_MASTERS: usize = 1_024;

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum ClipboardError {
    #[error("the clipboard text is {size} bytes; the limit is {MAX_FRAGMENT_BYTES}")]
    TooLarge { size: usize },
    #[error("the clipboard text is not JSON: {0}")]
    NotJson(String),
    #[error("the clipboard text is not a GlyphCraft fragment")]
    NotAFragment,
    #[error("the clipboard fragment has version {0}; this version reads up to {FRAGMENT_VERSION}")]
    TooNew(u32),
    #[error("the clipboard fragment holds more than {limit} {what}")]
    TooMany { what: &'static str, limit: usize },
    #[error("the clipboard fragment is not valid: {0}")]
    Invalid(String),
    #[error("the fragment could not be written: {0}")]
    Encode(String),
}

/// A shape on the clipboard. Its JSON is the model's ([`Shape`]) for the same kind.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FragmentShape {
    Path(Path),
    Component(Component),
}

impl FragmentShape {
    /// The clipboard form of a shape; `None` for images and raw shapes, which are not copied.
    pub fn from_shape(shape: &Shape) -> Option<Self> {
        match shape {
            Shape::Path(p) => Some(FragmentShape::Path(p.clone())),
            Shape::Component(c) => Some(FragmentShape::Component(c.clone())),
            Shape::Image(_) | Shape::Raw(_) => None,
        }
    }

    pub fn into_shape(self) -> Shape {
        match self {
            FragmentShape::Path(p) => Shape::Path(p),
            FragmentShape::Component(c) => Shape::Component(c),
        }
    }
}

/// Whether a copied guide belonged to the layer or to the master.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GuideScope {
    Local,
    Global,
}

impl From<GuideScope> for glyphcraft_model::guide_follow::Holder {
    fn from(scope: GuideScope) -> Self {
        match scope {
            GuideScope::Local => Self::Layer,
            GuideScope::Global => Self::Master,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FragmentGuide {
    pub scope: GuideScope,
    pub guide: Guide,
}

/// What a copy holds, in glyph coordinates as they were in the source layer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fragment {
    pub shapes: Vec<FragmentShape>,
    pub anchors: Vec<Anchor>,
    pub guides: Vec<FragmentGuide>,
    /// What hangs on the shapes, which it counts as `shapes` has them. Not checked: one can name a shape or a node that is not there.
    pub hints: Vec<Hint>,
    /// What the TrueType instructions among the hints refer to in the source font.
    pub hinting: Option<FragmentHinting>,
    /// The units per em of the source font, as the text states it: not checked, and `None` when
    /// it states none.
    pub units_per_em: Option<u16>,
    /// The file format version of the source font, which says how a shape's `mask` 2 reads: not
    /// checked, and `None` when the text states none.
    pub glyphs_version: Option<u32>,
    /// The same parts as the other layers of the source glyph draw them.
    pub masters: Option<FragmentMasters>,
}

/// What TrueType instructions say of the font they are from by number alone: its zones and stems, by what a person calls them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FragmentHinting {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub family: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub zones: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stems: Vec<String>,
}

/// The shapes and anchors of a fragment as the other layers of the source glyph draw them, and where these layers stand.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FragmentMasters {
    /// The glyph that the parts are from. `None` when the text doesn't say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub glyph: Option<String>,
    /// The number of its document in the session it was copied in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub document: Option<u64>,
    /// Which session that was, since each numbers its documents from 1. Without it `document` says nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// The axis tags of the source font, in its order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub axes: Vec<String>,
    /// Every master of the source font.
    pub masters: Vec<FragmentMaster>,
    /// The layer that the fragment's own shapes are from.
    pub from: FragmentPlace,
    /// Empty when the copy names the masters and holds nothing of theirs.
    pub layers: Vec<FragmentLayer>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FragmentMaster {
    pub id: String,
    /// In design coordinates, one for each axis.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub location: Vec<f64>,
}

/// Where a layer stands among those of its glyph, to find the same one in another glyph.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FragmentPlace {
    pub layer: String,
    pub master: String,
    /// In design coordinates, one for each axis: the layer's own, else its master's.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub location: Vec<f64>,
    /// An alternate layer's range on each axis.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub axis_rules: Vec<AxisRule>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FragmentLayer {
    pub place: FragmentPlace,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shapes: Vec<FragmentShape>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub anchors: Vec<Anchor>,
    /// What hangs on `shapes`, as [`Fragment::hints`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hints: Vec<Hint>,
}

impl FragmentLayer {
    /// Whether [`decode`] takes the layer.
    pub fn is_sound(&self) -> bool {
        check_parts(&self.shapes, &self.anchors, &self.hints, &mut 0).is_ok()
    }
}

impl Fragment {
    pub fn is_empty(&self) -> bool {
        self.shapes.is_empty() && self.anchors.is_empty() && self.guides.is_empty()
    }
}

fn empty<T>(v: &&[T]) -> bool {
    v.is_empty()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct WireOut<'a> {
    format: &'static str,
    version: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    units_per_em: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    glyphs_version: Option<u32>,
    #[serde(skip_serializing_if = "empty")]
    shapes: &'a [FragmentShape],
    #[serde(skip_serializing_if = "empty")]
    anchors: &'a [Anchor],
    #[serde(skip_serializing_if = "empty")]
    guides: &'a [FragmentGuide],
    #[serde(skip_serializing_if = "empty")]
    hints: &'a [Hint],
    #[serde(skip_serializing_if = "Option::is_none")]
    hinting: Option<&'a FragmentHinting>,
    #[serde(skip_serializing_if = "Option::is_none")]
    masters: Option<&'a FragmentMasters>,
}

/// Read first, so that text that is not ours gets a plain answer instead of a parse error about
/// a field deep inside.
#[derive(Deserialize)]
struct Header {
    #[serde(default)]
    format: Option<String>,
    #[serde(default)]
    version: Option<u32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireIn {
    #[serde(default)]
    units_per_em: Option<u16>,
    #[serde(default)]
    glyphs_version: Option<u32>,
    #[serde(default)]
    shapes: Vec<FragmentShape>,
    #[serde(default)]
    anchors: Vec<Anchor>,
    #[serde(default)]
    guides: Vec<FragmentGuide>,
    #[serde(default)]
    hints: Vec<Hint>,
    #[serde(default)]
    hinting: Option<FragmentHinting>,
    #[serde(default)]
    masters: Option<FragmentMasters>,
}

/// The fragment as clipboard text. Fails when the text would be larger than a paste accepts.
pub fn encode(fragment: &Fragment) -> Result<String, ClipboardError> {
    let wire = WireOut {
        format: FRAGMENT_FORMAT,
        version: FRAGMENT_VERSION,
        units_per_em: fragment.units_per_em,
        glyphs_version: fragment.glyphs_version,
        shapes: &fragment.shapes,
        anchors: &fragment.anchors,
        guides: &fragment.guides,
        hints: &fragment.hints,
        hinting: fragment.hinting.as_ref(),
        masters: fragment.masters.as_ref(),
    };
    let text = serde_json::to_string(&wire).map_err(|e| ClipboardError::Encode(e.to_string()))?;
    if text.len() > MAX_FRAGMENT_BYTES {
        return Err(ClipboardError::TooLarge { size: text.len() });
    }
    Ok(text)
}

/// A fragment from clipboard text, checked: sizes and counts within the limits, every path a
/// well-formed node list, every coordinate finite and within the model's range, every name
/// usable.
pub fn decode(text: &str) -> Result<Fragment, ClipboardError> {
    if text.len() > MAX_FRAGMENT_BYTES {
        return Err(ClipboardError::TooLarge { size: text.len() });
    }
    let header: Header = serde_json::from_str(text).map_err(|e| match e.classify() {
        serde_json::error::Category::Data => ClipboardError::NotAFragment,
        _ => ClipboardError::NotJson(e.to_string()),
    })?;
    if header.format.as_deref() != Some(FRAGMENT_FORMAT) {
        return Err(ClipboardError::NotAFragment);
    }
    match header.version {
        None | Some(0) => return Err(ClipboardError::NotAFragment),
        Some(v) if v > FRAGMENT_VERSION => return Err(ClipboardError::TooNew(v)),
        Some(_) => {}
    }
    let wire: WireIn = serde_json::from_str(text).map_err(|e| ClipboardError::Invalid(e.to_string()))?;
    let fragment = Fragment {
        shapes: wire.shapes,
        anchors: wire.anchors,
        guides: wire.guides,
        hints: wire.hints,
        hinting: wire.hinting,
        units_per_em: wire.units_per_em,
        glyphs_version: wire.glyphs_version,
        masters: wire.masters,
    };
    check(&fragment)?;
    Ok(fragment)
}

/// Does `text` look like our fragment (rather than SVG or plain text)? A quick test for choosing a
/// flavour; [`decode`] decides.
pub fn looks_like_fragment(text: &str) -> bool {
    text.trim_start().starts_with('{') && text.contains(FRAGMENT_FORMAT)
}

/// Whether [`decode`] takes what `f` holds: for a fragment that is made of other text from outside.
pub fn check(f: &Fragment) -> Result<(), ClipboardError> {
    // The nodes of all layers count together.
    let mut nodes = 0usize;
    check_parts(&f.shapes, &f.anchors, &f.hints, &mut nodes)?;
    if f.guides.len() > MAX_FRAGMENT_GUIDES {
        return Err(too_many("guides", MAX_FRAGMENT_GUIDES));
    }
    for g in &f.guides {
        if !(in_range(g.guide.x) && in_range(g.guide.y) && g.guide.angle.is_finite()) {
            return Err(ClipboardError::Invalid(format!("a guide's position or angle is not a number or lies beyond ±{MAX_COORDINATE}")));
        }
    }
    let Some(masters) = &f.masters else { return Ok(()) };
    if let Some(glyph) = &masters.glyph {
        check_name("glyph", glyph)?;
    }
    if masters.masters.len() > MAX_FRAGMENT_MASTERS {
        return Err(too_many("masters", MAX_FRAGMENT_MASTERS));
    }
    if masters.layers.len() > MAX_FRAGMENT_LAYERS {
        return Err(too_many("layers", MAX_FRAGMENT_LAYERS));
    }
    masters.layers.iter().try_for_each(|layer| check_parts(&layer.shapes, &layer.anchors, &layer.hints, &mut nodes))
}

/// Checks what one layer draws, and adds its nodes to `nodes`.
fn check_parts(shapes: &[FragmentShape], anchors: &[Anchor], hints: &[Hint], nodes: &mut usize) -> Result<(), ClipboardError> {
    if shapes.len() > MAX_FRAGMENT_SHAPES {
        return Err(too_many("shapes", MAX_FRAGMENT_SHAPES));
    }
    if anchors.len() > MAX_FRAGMENT_ANCHORS {
        return Err(too_many("anchors", MAX_FRAGMENT_ANCHORS));
    }
    if hints.len() > MAX_FRAGMENT_HINTS {
        return Err(too_many("hints", MAX_FRAGMENT_HINTS));
    }
    for shape in shapes {
        match shape {
            FragmentShape::Path(p) => {
                *nodes = nodes.saturating_add(p.nodes.len());
                if *nodes > MAX_FRAGMENT_NODES {
                    return Err(too_many("nodes", MAX_FRAGMENT_NODES));
                }
                p.to_bez().map_err(|m| ClipboardError::Invalid(format!("a path: {m}")))?;
            }
            FragmentShape::Component(c) => {
                check_name("component glyph", &c.glyph)?;
                if !c.transform.numbers().iter().all(|v| v.is_finite()) {
                    return Err(ClipboardError::Invalid(format!("the transform of the component of `{}` is not a number", c.glyph)));
                }
            }
        }
    }
    for a in anchors {
        check_name("anchor", &a.name)?;
        if !(in_range(a.x) && in_range(a.y)) {
            return Err(ClipboardError::Invalid(format!("anchor `{}` lies beyond ±{MAX_COORDINATE} or is not a number", a.name)));
        }
    }
    Ok(())
}

fn too_many(what: &'static str, limit: usize) -> ClipboardError {
    ClipboardError::TooMany { what, limit }
}

fn in_range(v: f64) -> bool {
    v.is_finite() && v.abs() <= MAX_COORDINATE
}

/// The model's rule for names: not empty, at most [`MAX_NAME_LEN`] bytes, no control characters.
fn check_name(what: &str, name: &str) -> Result<(), ClipboardError> {
    let problem = if name.trim().is_empty() {
        "is empty"
    } else if name.len() > MAX_NAME_LEN {
        "is too long"
    } else if name.chars().any(char::is_control) {
        "contains a control character"
    } else {
        return Ok(());
    };
    Err(ClipboardError::Invalid(format!("a {what} name {problem}")))
}
