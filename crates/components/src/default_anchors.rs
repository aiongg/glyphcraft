//! Default anchors (M6.3): the anchors Set Anchors adds to a layer, from our own table.
//!
//! Rows: the Set Anchors default table (`glyph.setAnchors`), `segment.startEndAnchors` and
//! `brush.startEndAnchors` (the anchor rules only).
//!
//! Contract:
//! - [`default_anchor_names`] lists the anchors a glyph should have, by its name and category:
//!   a custom glyph data file's `anchors` first, then our table.
//! - [`font_anchors`], which Set Anchors adds, gives them the names the font uses for the same places
//!   ([`crate::own_names`]), and none for a place the layer has an anchor for. The names of a custom glyph data file stay
//!   as they are written there. [`font_anchor_names`] gives the names alone.
//! - [`default_anchors`] places them on one layer from its outline bounds and the master's
//!   metrics, and returns only the names the layer does not have yet. On a layer with components, one that propagation already gives the layer
//!   ([`crate::propagate`]) stands where that puts it, unless a part was turned by other than half a turn on the way: its
//!   places lie at the sides then, and the drawing as it stands gives them. At most [`crate::MAX_LAYER_ANCHORS`] in total.
//! - [`usual_place`] says where an anchor of one name goes, also on a letter the table gives none of that name.
//! - [`crate::first_places`] gives them to the parts of a letter that is built.
//!
//! The table (the published glyph database has none; `docs/plans/M6.md` § 3, D6):
//!
//! | Glyph | Anchors |
//! |---|---|
//! | `_segment.*` | `start`, `end` on the first and last node of its open path |
//! | `_brush.*` | `start`, `end` on the baseline at the left and right of the layer |
//! | mark above (combining class 230 and the other classes above) | `_top` on the line it was drawn over, `top` on the outline's top |
//! | mark above right (class 232, U+0358 among them) | `_topright` at the outline's left, on the line it was drawn over |
//! | mark below (classes 202, 218, 220, 222, 233, 240) | `_bottom` on the baseline, `bottom` on the outline's bottom |
//! | mark of a script whose marks have classes of their own, or none (`in_script`) | as a mark above, below or an overlay |
//! | accent with a width of its own (U+00B4, U+00B8, U+02DB), kana voiced sound mark | none |
//! | ogonek (U+0328) | `_ogonek` on the baseline at the outline's right |
//! | horn (U+031B) | `_topright` at the outline's left, on the line it was drawn over |
//! | `caroncomb.alt` | `_topright` at the outline's top left |
//! | overlay (class 1) | `_center` at half the x-height |
//! | Arabic mark in the bowl of a letter (`dotcenter-ar`) | `_center` at the middle of the outline |
//! | ligature (subcategory Ligature, or a name of parts joined by `_`) | `caret_1` … `caret_(n-1)` on the baseline, dividing the width equally |
//! | letter, except Han, Hangul, Kana, Yi and Bopomofo | `top` (x-height, ascender or cap height by case and outline; the outline's top without a case), `bottom` (baseline; the outline's bottom without a case) |
//! | A E I O U a e i idotless o u | also `ogonek` on the baseline at the outline's right |
//! | D H L O T d h l o t | also `center` at half the top's height |
//! | Arabic hah and ain, alone or at the end of a word | also `center` at the middle of the outline |
//! | L O U d l o t u | also `topright` at the outline's right, at the top's height |
//!
//! The line a mark was drawn over is the cap height for a `.case` mark and for one drawn wholly above the cap height, else
//! the x-height. A mark above that lies wholly under that line was drawn over a lower one: the x-height, or the baseline,
//! or its own lower edge where it reaches below that; so its `_top` is never above it. On an empty layer the `top` and
//! `bottom` of a mark stand [`EMPTY_MARK`] from its attaching anchor. Anchors centred on the outline, whatever the advance, follow the italic angle about its middle height.

use glyphcraft_geom::{BezPath, Rect, Shape as _};
use glyphcraft_glyphdata::{Case, Category, Direction, GlyphData, SubCategory};
use glyphcraft_model::{Anchor, Font, Glyph, Layer, Shape, metric, shown_metrics};

use crate::compose::{case_of, category_of};
use crate::dotted;
use crate::own_names::{Named, On, OwnNames};
use crate::propagate::upright_anchors;
use crate::{ComponentsError, MAX_ANCHOR_NAME_LEN, MAX_LAYER_ANCHORS};

/// Scripts whose letters take no marks in our table.
const NO_MARK_SCRIPTS: &[&str] = &["han", "hangul", "kana", "yi", "bopomofo"];
/// Combining classes of marks set above the base.
const ABOVE: &[u8] = &[214, 228, 230, 234];
/// The combining class of marks set above the base at its right.
const ABOVE_RIGHT: u8 = 232;
/// Combining classes of marks set below the base.
const BELOW: &[u8] = &[202, 218, 220, 222, 233, 240];
/// Combining classes that one script has for itself, of marks below: nukta, the Hebrew points under a letter, kasratan and
/// kasra, and the lower vowels of Telugu, Thai, Lao and Tibetan.
const BELOW_IN_SCRIPT: &[u8] = &[7, 10, 11, 12, 13, 14, 15, 16, 17, 18, 20, 22, 29, 32, 91, 103, 118, 129, 132];
/// The class of the kana voiced sound marks, which stand beside their letter.
const VOICED: u8 = 8;
/// The class of signs that take the vowel from a letter: below, but for [`VIRAMA_ABOVE`].
const VIRAMA: u8 = 9;
/// The class of the dagesh, inside its letter.
const DAGESH: u8 = 21;
/// Tamil, Telugu, Kannada, Malayalam, Sinhala, Myanmar.
const VIRAMA_ABOVE: &[u32] = &[0x0BCD, 0x0C4D, 0x0CCD, 0x0D4D, 0x0DCA, 0x103A];
/// Vowel signs and other marks below that have the combining class 0, first and last code point. The others of that class
/// stand above.
#[rustfmt::skip]
const BELOW_WITHOUT_CLASS: &[(u32, u32)] = &[
    (0x0941, 0x0944), (0x0956, 0x0957), (0x0962, 0x0963), // Devanagari
    (0x09C1, 0x09C4), (0x09E2, 0x09E3), // Bengali
    (0x0A41, 0x0A42), (0x0A51, 0x0A51), (0x0A75, 0x0A75), // Gurmukhi
    (0x0AC1, 0x0AC4), (0x0AE2, 0x0AE3), // Gujarati
    (0x0B41, 0x0B44), (0x0B62, 0x0B63), // Odia
    (0x0C62, 0x0C63), (0x0CE2, 0x0CE3), // Telugu, Kannada
    (0x0D41, 0x0D44), (0x0D62, 0x0D63), // Malayalam
    (0x0DD4, 0x0DD4), (0x0DD6, 0x0DD6), // Sinhala
    (0x0EBC, 0x0EBC), (0x0F8D, 0x0FBC), // Lao, Tibetan
    (0x102F, 0x1030), (0x103D, 0x103E), (0x1058, 0x1059), (0x105E, 0x1060), (0x1082, 0x1082), // Myanmar
    (0x17BB, 0x17BD), // Khmer
];
/// Nonspacing characters with nothing to draw: the grapheme joiner and the variation selectors.
const UNSEEN: &[(u32, u32)] = &[(0x034F, 0x034F), (0x180B, 0x180F), (0xFE00, 0xFE0F), (0xE0100, 0xE01EF)];
const OGONEK: u32 = 0x0328;
const HORN: u32 = 0x031B;
/// How high a mark without a drawing counts, in parts of the em: the mark after it on the same side stands so far from it.
pub const EMPTY_MARK: f64 = 0.2;
/// Steepest italic angle used to slant anchors, in degrees; beyond it the angle is ignored.
const MAX_ITALIC_ANGLE: f64 = 80.0;
/// How far, in font units, a mark may reach below the cap height and still count as drawn above it.
const TOUCHES: f64 = 1.0;

/// The names [`usual_place`] knows a place for.
pub(crate) const PLACED: &[&str] =
    &["_top", "top", "_bottom", "bottom", "_ogonek", "ogonek", "_center", "center", "_topright", "topright", "_topleft", "topleft"];

/// What a glyph is, for the table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Role {
    Segment,
    Brush,
    MarkAbove,
    MarkAboveRight,
    MarkBelow,
    MarkOgonek,
    MarkHorn,
    MarkCaronAlt,
    MarkOverlay,
    Ligature(usize),
    Letter,
    Other,
}

/// The anchor names a glyph called `glyph` should have.
pub fn default_anchor_names(font: &Font, data: &GlyphData, glyph: &str) -> Vec<String> {
    if glyph.is_empty() || glyph.len() > glyphcraft_model::MAX_NAME_LEN {
        return Vec::new();
    }
    custom_names(data, glyph).unwrap_or_else(|| {
        let (role, (base, suffix)) = (role(font, data, glyph), data.split_suffix(glyph));
        let mut names = table_names(role, base);
        if role == Role::Letter && data.lookup(base, &[]).unicode.is_some_and(|u| dotted::has_bowl(u.value, suffix)) {
            names.push("center".into());
        }
        names
    })
}

/// The names a custom glyph data file lists for `glyph`, or for it without its suffix.
fn custom_names(data: &GlyphData, glyph: &str) -> Option<Vec<String>> {
    let (base, _) = data.split_suffix(glyph);
    [glyph, base].into_iter().find_map(|name| {
        let list = data.record(name)?.anchors?;
        let names: Vec<String> = list
            .split(',')
            .map(str::trim)
            .filter(|n| !n.is_empty() && n.len() <= MAX_ANCHOR_NAME_LEN)
            .take(MAX_LAYER_ANCHORS)
            .map(str::to_string)
            .collect();
        (!names.is_empty()).then(|| dedup(names))
    })
}

/// [`default_anchor_names`] as the font names them, for `glyph`'s layer `layer`. `here`: the anchors the layer has; one that
/// does the job of a default stands for it.
pub fn font_anchor_names(font: &Font, data: &GlyphData, own: &OwnNames, glyph: &str, layer: &str, here: &[&str]) -> Vec<String> {
    let Some(g) = font.glyph(glyph) else { return Vec::new() };
    named(font, data, own, On { glyph: g, layer, here, given: &[] }).into_iter().map(|n| n.name).collect()
}

fn named(font: &Font, data: &GlyphData, own: &OwnNames, on: On<'_>) -> Vec<Named> {
    let defaults = default_anchor_names(font, data, &on.glyph.name);
    let custom = !own.is_plain() && custom_names(data, &on.glyph.name).is_some();
    let plain = OwnNames::default();
    (if custom { &plain } else { own }).named(font, data, on, defaults)
}

/// Where an anchor called `name` goes on `glyph`'s layer `layer`, whether or not it has one: the place [`default_anchors`]
/// gives it, also for a letter the table gives no anchor of that name, such as a `topright` on m. `None` for a name the
/// table does not know.
pub fn usual_place(font: &Font, data: &GlyphData, glyph: &str, layer: &str, name: &str) -> Option<(f64, f64)> {
    let g = font.glyph(glyph)?;
    let l = g.layers.iter().find(|l| l.id == layer)?;
    if !PLACED.contains(&name) {
        return None;
    }
    let (x, y) = Placer::new(font, data, g, l).ok()?.position(name, 0);
    Some((finite(x), finite(y)))
}

/// The height a mark was drawn over on `layer`, where its attaching anchor goes when it sits above a letter or at its side.
pub fn mark_line(font: &Font, data: &GlyphData, glyph: &str, layer: &str) -> Option<f64> {
    let g = font.glyph(glyph)?;
    let l = g.layers.iter().find(|l| l.id == layer)?;
    Placer::new(font, data, g, l).ok().map(|p| if p.role == Role::MarkAbove { p.top_line() } else { p.mark_line() })
}

/// The default anchors `glyph`'s layer `layer` lacks, placed on that layer.
pub fn default_anchors(font: &Font, data: &GlyphData, glyph: &str, layer: &str) -> Result<Vec<Anchor>, ComponentsError> {
    font_anchors(font, data, &OwnNames::default(), glyph, layer)
}

/// [`default_anchors`] by the names the font uses, `own`: those Set Anchors adds.
pub fn font_anchors(font: &Font, data: &GlyphData, own: &OwnNames, glyph: &str, layer: &str) -> Result<Vec<Anchor>, ComponentsError> {
    let g = font.glyph(glyph).ok_or_else(|| ComponentsError::MissingGlyph(glyph.to_string()))?;
    let l = g
        .layers
        .iter()
        .find(|l| l.id == layer)
        .ok_or_else(|| ComponentsError::MissingLayer { glyph: glyph.to_string(), layer: layer.to_string() })?;
    let room = MAX_LAYER_ANCHORS.saturating_sub(l.anchors.len());
    let here: Vec<&str> = l.anchors.iter().map(|a| a.name.as_str()).collect();
    // A letter made of components has the anchors of its base already, where that puts them.
    let parts = l.shapes.iter().any(|s| matches!(s, Shape::Component(_)));
    let of_parts = || if parts { upright_anchors(font, Some(data), glyph, layer).unwrap_or_default() } else { Vec::new() };
    let given = if own.is_plain() { Vec::new() } else { of_parts() };
    let given_names: Vec<&str> = given.iter().map(|a| a.name.as_str()).collect();
    let mut names = named(font, data, own, On { glyph: g, layer, here: &here, given: &given_names });
    names.retain(|n| !here.contains(&n.name.as_str()));
    names.truncate(room);
    if names.is_empty() {
        return Ok(Vec::new());
    }
    let given = if own.is_plain() { of_parts() } else { given };
    let place = Placer::new(font, data, g, l)?;
    let carets = names.iter().filter(|n| caret_index(&n.name).is_some()).count() + here.iter().filter(|n| caret_index(n).is_some()).count();
    Ok(names
        .into_iter()
        .map(|Named { name, like }| {
            let given = given.iter().find(|a| a.name == name).map(|a| (a.x, a.y));
            let (x, y) = given.unwrap_or_else(|| place.position(&like, carets));
            Anchor::new(name, finite(x), finite(y))
        })
        .collect())
}

fn finite(v: f64) -> f64 {
    if v.is_finite() { v.clamp(-glyphcraft_model::MAX_COORDINATE, glyphcraft_model::MAX_COORDINATE) } else { 0.0 }
}

fn dedup(names: Vec<String>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    names.into_iter().filter(|n| seen.insert(n.clone())).collect()
}

/// `N` of `caret_N`.
fn caret_index(name: &str) -> Option<usize> {
    name.strip_prefix("caret_")?.parse().ok()
}

pub(crate) fn role(font: &Font, data: &GlyphData, glyph: &str) -> Role {
    if glyph.starts_with("_segment.") {
        return Role::Segment;
    }
    if glyph.starts_with("_brush.") {
        return Role::Brush;
    }
    let (base, suffix) = data.split_suffix(glyph);
    let unicodes = font.glyph(glyph).map(|g| g.unicodes.clone()).unwrap_or_default();
    let info = data.lookup(glyph, &unicodes);
    let sub_category = match font.glyph(glyph).and_then(|g| g.info.sub_category.clone()) {
        Some(stored) => SubCategory::parse(&stored),
        None => info.sub_category.map(|s| s.value),
    };
    match category_of(font, data, glyph) {
        Some(Category::Mark) => {
            if base == "caroncomb" && suffix.is_some_and(|s| s.split('.').any(|p| p.starts_with("alt"))) {
                return Role::MarkCaronAlt;
            }
            // An accent with a width of its own, such as U+00B4, attaches to nothing.
            if matches!(sub_category, Some(SubCategory::Spacing | SubCategory::Modifier)) {
                return Role::Other;
            }
            let cp = data.lookup(base, &[]).unicode.map(|u| u.value).or(unicodes.first().copied());
            match cp {
                Some(OGONEK) => Role::MarkOgonek,
                Some(HORN) => Role::MarkHorn,
                Some(cp) => {
                    let class = data.canonical_combining_class(cp);
                    if class == 1 {
                        Role::MarkOverlay
                    } else if BELOW.contains(&class) {
                        Role::MarkBelow
                    } else if class == ABOVE_RIGHT {
                        Role::MarkAboveRight
                    } else if ABOVE.contains(&class) {
                        Role::MarkAbove
                    } else {
                        in_script(cp, class).unwrap_or_else(|| mark_by_name(base, sub_category))
                    }
                }
                None => mark_by_name(base, sub_category),
            }
        }
        Some(Category::Letter) => {
            let parts =
                if base.contains('_') && !base.starts_with('_') { data.split_ligature(base).map(|p| p.len()).filter(|n| *n >= 2) } else { None };
            if let Some(n) = parts {
                return Role::Ligature(n);
            }
            if sub_category == Some(SubCategory::Ligature) {
                return Role::Ligature(2);
            }
            if info.script.as_ref().is_some_and(|s| NO_MARK_SCRIPTS.contains(&s.value.as_str())) {
                return Role::Other;
            }
            Role::Letter
        }
        _ => Role::Other,
    }
}

/// The role of a mark whose class is one of its script's own, or none; `None` for one [`mark_by_name`] knows as well.
fn in_script(cp: u32, class: u8) -> Option<Role> {
    let among = |ranges: &[(u32, u32)]| ranges.iter().any(|(first, last)| (*first..=*last).contains(&cp));
    match class {
        VOICED => Some(Role::Other),
        VIRAMA if !VIRAMA_ABOVE.contains(&cp) => Some(Role::MarkBelow),
        DAGESH => Some(Role::MarkOverlay),
        class if BELOW_IN_SCRIPT.contains(&class) => Some(Role::MarkBelow),
        0 if among(UNSEEN) => Some(Role::Other),
        0 if among(BELOW_WITHOUT_CLASS) => Some(Role::MarkBelow),
        _ => None,
    }
}

/// A nonspacing mark without a combining class we know: below or in the middle when its name says so.
fn mark_by_name(base: &str, sub_category: Option<SubCategory>) -> Role {
    if base.contains("below") || base.contains("cedilla") {
        Role::MarkBelow
    } else if base.contains("center") {
        Role::MarkOverlay
    } else if base.contains("aboveright") {
        Role::MarkAboveRight
    } else if base.contains("ogonek") {
        Role::MarkOgonek
    } else if sub_category == Some(SubCategory::Nonspacing) {
        Role::MarkAbove
    } else {
        Role::Other
    }
}

fn table_names(role: Role, base: &str) -> Vec<String> {
    match role {
        Role::Segment | Role::Brush => vec!["start".into(), "end".into()],
        Role::MarkAbove => vec!["_top".into(), "top".into()],
        Role::MarkBelow => vec!["_bottom".into(), "bottom".into()],
        Role::MarkOgonek => vec!["_ogonek".into()],
        Role::MarkHorn | Role::MarkCaronAlt | Role::MarkAboveRight => vec!["_topright".into()],
        Role::MarkOverlay => vec!["_center".into()],
        Role::Ligature(n) => (1..n.min(MAX_LAYER_ANCHORS)).map(|i| format!("caret_{i}")).collect(),
        Role::Letter => {
            let mut v = vec!["top".to_string(), "bottom".to_string()];
            if matches!(base, "A" | "E" | "I" | "O" | "U" | "a" | "e" | "i" | "idotless" | "o" | "u") {
                v.push("ogonek".into());
            }
            if matches!(base, "D" | "H" | "L" | "O" | "T" | "d" | "h" | "l" | "o" | "t") {
                v.push("center".into());
            }
            if matches!(base, "L" | "O" | "U" | "d" | "l" | "o" | "t" | "u") {
                v.push("topright".into());
            }
            v
        }
        Role::Other => Vec::new(),
    }
}

/// Places anchors on one layer.
struct Placer {
    role: Role,
    bounds: Option<Rect>,
    width: f64,
    em: f64,
    x_height: f64,
    cap_height: f64,
    ascender: f64,
    /// `tan` of the italic angle.
    slope: f64,
    case: Option<Case>,
    case_mark: bool,
    rtl: bool,
    /// An Arabic glyph: what stands in the middle of it stands in the middle of its outline.
    arabic: bool,
    /// The first and last on-curve node of the layer's first open path.
    open_ends: Option<((f64, f64), (f64, f64))>,
}

impl Placer {
    fn new(font: &Font, data: &GlyphData, glyph: &Glyph, layer: &Layer) -> Result<Placer, ComponentsError> {
        let master = font.master(&layer.master)?;
        let upm = f64::from(font.units_per_em.max(1));
        let metric = |kind: &str, default: f64| {
            let v = font.metric_pos(master, kind, default);
            if v.is_finite() { v } else { default }
        };
        let angle = shown_metrics::glyph_italic_angle(font, master, Some(glyph), Some(data)).filter(|a| a.is_finite()).unwrap_or(0.0);
        let slope = if angle.abs() <= MAX_ITALIC_ANGLE { angle.to_radians().tan() } else { 0.0 };
        let outline = layer_outline(font, glyph, layer)?;
        let bounds = if outline.elements().is_empty() {
            None
        } else {
            Some(outline.bounding_box()).filter(|r| r.x0.is_finite() && r.y0.is_finite() && r.x1.is_finite() && r.y1.is_finite())
        };
        let (_, suffix) = data.split_suffix(&glyph.name);
        let info = data.lookup(&glyph.name, &glyph.unicodes);
        let open_ends = layer.shapes.iter().find_map(|s| match s {
            Shape::Path(p) if !p.closed => {
                let mut on = p.nodes.iter().filter(|n| n.on_curve());
                let first = on.next()?;
                let last = on.next_back().unwrap_or(first);
                Some(((first.x, first.y), (last.x, last.y)))
            }
            _ => None,
        });
        Ok(Placer {
            role: role(font, data, &glyph.name),
            bounds,
            width: if layer.width.is_finite() { layer.width } else { 0.0 },
            em: upm,
            x_height: metric(metric::X_HEIGHT, upm * 0.5),
            cap_height: metric(metric::CAP_HEIGHT, upm * 0.7),
            ascender: metric(metric::ASCENDER, upm * 0.8),
            slope,
            case: case_of(font, data, &glyph.name),
            case_mark: suffix.is_some_and(|s| s.split('.').any(|p| p == "case")),
            rtl: info.direction.value == Direction::Rtl,
            arabic: info.script.is_some_and(|s| s.value == "arabic"),
            open_ends,
        })
    }

    fn is_mark(&self) -> bool {
        matches!(
            self.role,
            Role::MarkAbove | Role::MarkAboveRight | Role::MarkBelow | Role::MarkOgonek | Role::MarkHorn | Role::MarkCaronAlt | Role::MarkOverlay
        )
    }

    /// Bounds, or a zero-height box across the advance for an empty layer.
    fn rect(&self) -> Rect {
        self.bounds.unwrap_or(Rect::new(0.0, 0.0, self.width, 0.0))
    }

    /// The horizontal centre an anchor is placed on: the outline's, or the advance's on an empty layer.
    fn centre(&self) -> f64 {
        match self.bounds {
            Some(r) => (r.x0 + r.x1) / 2.0,
            None => self.width / 2.0,
        }
    }

    /// `x`, moved along the italic angle from the outline's middle height to `y`.
    fn slant(&self, x: f64, y: f64) -> f64 {
        let r = self.rect();
        x + (y - (r.y0 + r.y1) / 2.0) * self.slope
    }

    /// The height of a mark's attaching anchor: the line the mark was drawn over. That is the cap height for a `.case`
    /// mark and for one that lies above it, else the x-height.
    fn mark_line(&self) -> f64 {
        let over = self.bounds.is_some_and(|r| r.y0 >= self.cap_height - TOUCHES);
        if self.case_mark || (over && self.cap_height > self.x_height) { self.cap_height } else { self.x_height }
    }

    /// The height of `_top`: [`Self::mark_line`], or a lower line for a mark that lies wholly under it, which would
    /// otherwise hang down into its letter.
    fn top_line(&self) -> f64 {
        let line = self.mark_line();
        match self.bounds {
            Some(r) if r.y1 > line => line,
            Some(r) if r.y1 > self.x_height => self.x_height,
            Some(r) => r.y0.min(0.0),
            None => line,
        }
    }

    /// The height of a letter's `top`.
    fn letter_top(&self) -> f64 {
        let r = self.rect();
        match self.case {
            Some(Case::Upper) => self.cap_height,
            Some(Case::Lower) => {
                if r.y1 > (self.x_height + self.ascender) / 2.0 {
                    self.ascender
                } else {
                    self.x_height
                }
            }
            _ => r.y1,
        }
    }

    fn letter_bottom(&self) -> f64 {
        match self.case {
            Some(Case::Upper | Case::Lower) => 0.0,
            _ => self.rect().y0,
        }
    }

    fn position(&self, name: &str, carets: usize) -> (f64, f64) {
        let r = self.rect();
        let centred = |y: f64| (self.slant(self.centre(), y), y);
        if let Some(i) = caret_index(name) {
            let n = match self.role {
                Role::Ligature(n) => n,
                _ => carets + 1,
            };
            return (self.width * i as f64 / n.max(1) as f64, 0.0);
        }
        match (name, self.role) {
            ("start", Role::Segment) => self.open_ends.map_or((0.0, 0.0), |(s, _)| s),
            ("end", Role::Segment) => self.open_ends.map_or((self.width, 0.0), |(_, e)| e),
            ("start", _) => (0.0, 0.0),
            ("end", _) => (self.width, 0.0),
            ("entry" | "#entry", _) => (if self.rtl { self.width } else { 0.0 }, 0.0),
            ("exit" | "#exit", _) => (if self.rtl { 0.0 } else { self.width }, 0.0),
            ("_top", _) => centred(self.top_line()),
            ("top", _) if self.is_mark() => centred(self.bounds.map_or(self.top_line() + EMPTY_MARK * self.em, |b| b.y1)),
            ("top", _) => centred(self.letter_top()),
            ("_bottom", _) => centred(0.0),
            ("bottom", _) if self.is_mark() => centred(self.bounds.map_or(-EMPTY_MARK * self.em, |b| b.y0)),
            ("bottom", _) => centred(self.letter_bottom()),
            ("ogonek" | "_ogonek", _) => (self.slant(r.x1, 0.0), 0.0),
            ("_center" | "center", _) if self.arabic && self.bounds.is_some() => centred((r.y0 + r.y1) / 2.0),
            ("_center", _) => centred(self.mark_line() / 2.0),
            ("center", _) => centred(self.letter_top().min(if self.case == Some(Case::Upper) { self.cap_height } else { self.x_height }) / 2.0),
            ("_topright", Role::MarkCaronAlt) => (r.x0, r.y1),
            ("_topright", _) => {
                let y = self.mark_line();
                (self.slant(r.x0, y), y)
            }
            ("topright", _) => {
                let y = self.letter_top();
                (self.slant(r.x1, y), y)
            }
            ("_topleft", _) => {
                let y = self.mark_line();
                (self.slant(r.x1, y), y)
            }
            ("topleft", _) => {
                let y = self.letter_top();
                (self.slant(r.x0, y), y)
            }
            _ => centred(0.0),
        }
    }
}

/// The outline of `layer` with its components resolved. A layer that is not a master layer is
/// drawn as if it were its master's, its components resolved on that master.
fn layer_outline(font: &Font, glyph: &Glyph, layer: &Layer) -> Result<BezPath, ComponentsError> {
    if layer.is_master_layer() {
        return Ok(font.outline_of(glyph, &layer.master)?);
    }
    let mut alone = Glyph::new(glyph.name.as_str());
    let mut copy = layer.clone();
    copy.id = copy.master.clone();
    alone.layers.push(copy);
    Ok(font.outline_of(&alone, &layer.master)?)
}
