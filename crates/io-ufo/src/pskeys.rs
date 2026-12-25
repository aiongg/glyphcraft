//! The GLIF lib keys of PostScript hints and the model's PostScript hints
//! (`autohint.ps.writeToDefaultLayer`, `autohint.ps.hintAll`, `hinting.ps.manual.hintKinds`).
//!
//! Ported from AFDKO 5.0.1 `otfautohint/ufoFont.py` and `glyphData.py` (Apache-2.0, Copyright
//! 2014 Adobe; see `NOTICE`): the dictionary `GlyphDataWrapper` writes, the glyph id of its
//! `HashPointPen` and the numbers of `norm_float`. The public key is written from the UFO 3
//! specification (GLIF `lib`, `public.postscript.hints`).
//!
//! | UFO | Model |
//! |---|---|
//! | `com.adobe.type.autohint.v2`: `id`, `hintSetList` (each a `pointTag` and `stems`), `flexList` | the stems of all hint sets as the layer's PostScript hints, and the dictionary itself in the layer's user data ([`RECORD_KEY`]) |
//! | `public.postscript.hints`: the same with `formatVersion` `"1"` | the same |
//!
//! A stem is `hstem` or `vstem`, a position and a width; `hstem3` and `vstem3` hold several such
//! pairs. A width of −20 is a ghost hint at a top edge, −21 one at a bottom edge. The
//! specification calls the numbers edges, but its example writes positions and widths, as
//! otfautohint does, and so they are read.
//!
//! **The record.** The model keeps stems alone, not which of them apply from which point nor the
//! flex curves. The dictionary read, or made by an autohint command ([`set_autohint`]), stays
//! beside them as the record. It is current while its `id` names the layer's outline, the points
//! it names exist and its stems are the layer's hints. The writer writes a current record, and
//! leaves the same stems out of `com.schriftgestaltung.hints` unless the file had stems there.
//! A record that is no longer current is not written: the hints then go under
//! `com.schriftgestaltung.hints`, which follow the outline.
//!
//! **Reading.** A dictionary whose id is not the outline's, or that cannot be read, gives no
//! hints: it stays user data, written back as it was, and [`read_warnings`] says why. So does,
//! without a warning, one whose stems differ from hints the layer has of its own.
//!
//! **The id** is a text of the advance and of every point (type and position), or its SHA-512
//! from 128 characters. A layer with components, open contours or shapes the model does not read
//! has none here: otfautohint writes closed contours only.

use std::collections::{HashMap, HashSet};

use glyphcraft_hinting::imported::remove_imported_program;
use glyphcraft_hinting::ps::{has_ps_hints, stem_hint};
use glyphcraft_hinting::settings::{IMPORTED_GLYPH_PROGRAM_KEY, IMPORTED_OUTLINE_KEY};
use glyphcraft_hinting::{Edge, NodeRef, PsHint, ps_hints, set_ps_hints};
use glyphcraft_model::super_smooth::resolved_shapes;
use glyphcraft_model::{Font, Layer, MAX_COORDINATE, Node, NodeKind, Path, Shape};
use glyphcraft_plist::{Dict, Value};

use crate::glyphkeys::{array, string};

/// otfautohint's key.
pub(crate) const AUTOHINT: &str = "com.adobe.type.autohint.v2"; // brand-ok: a key in UFO files
/// The key of its older form, replaced along with the other's.
const AUTOHINT_V1: &str = "com.adobe.type.autohint"; // brand-ok: a key in UFO files
/// The UFO specification's key.
pub(crate) const PUBLIC: &str = "public.postscript.hints";
/// The layer user-data key of the record; it never goes to a GLIF.
pub const RECORD_KEY: &str = "com.glyphcraft.psAutohint"; // brand-ok: a key in our own files
const ID: &str = "id";
const HINT_SETS: &str = "hintSetList";
const FLEX: &str = "flexList";
const POINT_TAG: &str = "pointTag";
const STEMS: &str = "stems";
const VERSION: &str = "formatVersion";
const FORMAT_VERSION: &str = "1";
/// What otfautohint calls the points it names, before a number of four digits.
const TOOL_NAME: &str = "hintRef";
/// The name its earlier versions gave them.
const OLD_TOOL_NAME: &str = "hintSet";
/// Most different stems one dictionary may hold: twice what a charstring can.
const MAX_STEMS: usize = 192;
/// Longest id text built before it is hashed.
const MAX_ID_TEXT: usize = 1 << 22;
/// Values this close are the same edge.
const SAME_EDGE: f64 = 1e-3;

// ── the id ─────────────────────────────────────────────────────────────────────────────────────

/// How an id is made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Form {
    /// otfautohint's `HashPointPen`.
    Autohint,
    /// The specification's, points in the file's order.
    Public,
    /// The specification's, with a contour whose first points are handles starting from its last
    /// on-curve point, as in the specification's example.
    PublicFromOnCurve,
}

/// `v` rounded to `places` decimals, a whole number without a fraction.
fn number(v: f64, places: usize) -> Option<String> {
    let r = rounded(v, places)?;
    Some(if r == 0.0 { "0".to_string() } else { format!("{r}") })
}

fn rounded(v: f64, places: usize) -> Option<f64> {
    format!("{v:.places$}").parse::<f64>().ok().filter(|r| r.is_finite())
}

/// The id of the layer's outline with the advance `width`, its super-smooth nodes where the file has
/// them; `None` when it has none (module notes).
fn outline_id(layer: &Layer, width: f64, form: Form) -> Option<String> {
    // otfautohint rounds to nine places, then to four.
    let coordinate = |v: f64| if form == Form::Autohint { number(rounded(v, 9)?, 4) } else { number(v, 3) };
    let mut text = format!("w{}", coordinate(width)?);
    for shape in resolved_shapes(&layer.shapes).iter() {
        let p = match shape {
            Shape::Path(p) if p.closed => p,
            Shape::Image(_) => continue,
            _ => return None,
        };
        if form != Form::Autohint && p.nodes.len() < 2 {
            continue;
        }
        let first = match p.nodes.first() {
            Some(n) if form == Form::PublicFromOnCurve && !n.on_curve() => p.nodes.iter().rposition(Node::on_curve).unwrap_or(0),
            _ => 0,
        };
        for n in p.nodes.iter().skip(first).chain(p.nodes.iter().take(first)) {
            match n.kind {
                NodeKind::Line => text.push('l'),
                NodeKind::Curve => text.push('c'),
                NodeKind::QCurve => text.push('q'),
                NodeKind::OffCurve if form == Form::Autohint => {}
                NodeKind::OffCurve => text.push(' '),
            }
            text.push_str(&coordinate(n.x)?);
            if form != Form::Autohint {
                text.push(',');
            }
            text.push_str(&coordinate(n.y)?);
        }
        if text.len() > MAX_ID_TEXT {
            return None;
        }
    }
    Some(crate::ttkeys::hashed(text))
}

/// Whether two layers draw the same outline with the same advance, as otfautohint tells it.
pub fn same_outline(a: &Layer, b: &Layer) -> bool {
    let id = |l: &Layer| outline_id(l, l.width, Form::Autohint);
    id(a).is_some_and(|x| id(b).is_some_and(|y| x == y))
}

// ── reading a dictionary ───────────────────────────────────────────────────────────────────────

/// A stem as the hinter has it: a ghost's second edge is below its first.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Stem {
    horizontal: bool,
    lb: f64,
    rt: f64,
}

fn paths(layer: &Layer) -> impl Iterator<Item = &Path> {
    layer.shapes.iter().filter_map(|s| if let Shape::Path(p) = s { Some(p) } else { None })
}

fn paths_mut(layer: &mut Layer) -> impl Iterator<Item = &mut Path> {
    layer.shapes.iter_mut().filter_map(|s| if let Shape::Path(p) = s { Some(p) } else { None })
}

/// The stems one `stems` entry holds, added to `out`.
fn read_stem(text: &str, out: &mut Vec<Stem>) -> Result<(), String> {
    let bad = || "a stem is not `hstem` or `vstem` with positions and widths".to_string();
    let mut words = text.split_whitespace();
    let horizontal = match words.next() {
        Some("hstem" | "hstem3") => true,
        Some("vstem" | "vstem3") => false,
        _ => return Err(bad()),
    };
    let mut any = false;
    while let Some(position) = words.next() {
        let value = |w: &str| w.parse::<f64>().ok().filter(|v| v.is_finite() && v.abs() <= MAX_COORDINATE);
        let (Some(lb), Some(width)) = (value(position), words.next().and_then(value)) else { return Err(bad()) };
        let rt = rounded(lb + width, 4).ok_or_else(bad)?;
        let stem = Stem { horizontal, lb, rt };
        if !out.contains(&stem) {
            if out.len() >= MAX_STEMS {
                return Err(format!("it has more than {MAX_STEMS} stems"));
            }
            out.push(stem);
        }
        any = true;
    }
    if any { Ok(()) } else { Err(bad()) }
}

/// The stems of all hint sets of dictionary `v`, horizontal ones first, each direction from its
/// lowest edge, and the form of its id; or why it does not belong to the layer's outline with the
/// advance `width`.
fn read(layer: &Layer, width: f64, v: &Value) -> Result<(Vec<Stem>, Form), String> {
    let d = v.as_dict().ok_or("it is not a dictionary")?;
    let forms: &[Form] = match d.get(VERSION) {
        None => &[Form::Autohint],
        Some(version) if version.as_str() == Some(FORMAT_VERSION) => &[Form::Public, Form::PublicFromOnCurve],
        Some(_) => return Err(format!("its formatVersion is not \"{FORMAT_VERSION}\"")),
    };
    let id = d.get(ID).and_then(Value::as_str).ok_or("it has no id")?;
    if outline_id(layer, width, Form::Autohint).is_none() {
        return Err("the outline has components or open contours".into());
    }
    let form =
        forms.iter().copied().find(|f| outline_id(layer, width, *f).as_deref() == Some(id)).ok_or("the outline is not the one that was hinted")?;
    let names: HashSet<&str> = paths(layer).flat_map(|p| &p.nodes).filter_map(|n| n.info.name.as_deref()).collect();
    let point = |v: Option<&Value>| match v.and_then(Value::as_str) {
        Some(name) if names.contains(name) => Ok(()),
        _ => Err("it names a point the outline does not have".to_string()),
    };
    let list = |v: Option<&Value>, what: &str| match v {
        None => Ok(Vec::new()),
        Some(v) => v.as_array().map(|a| a.items.to_vec()).ok_or_else(|| format!("its {what} is not a list")),
    };
    let mut stems = Vec::new();
    for set in list(d.get(HINT_SETS), HINT_SETS)? {
        let set = set.as_dict().ok_or("a hint set is not a dictionary")?;
        point(set.get(POINT_TAG))?;
        for stem in list(set.get(STEMS), STEMS)? {
            read_stem(stem.as_str().ok_or("a stem is not text")?, &mut stems)?;
        }
    }
    for name in list(d.get(FLEX), FLEX)? {
        point(Some(&name))?;
    }
    stems.sort_by(|a, b| b.horizontal.cmp(&a.horizontal).then(a.lb.total_cmp(&b.lb)).then(a.rt.total_cmp(&b.rt)));
    Ok((stems, form))
}

fn hints_of(layer: &Layer, stems: &[Stem]) -> Vec<PsHint> {
    let layer = &*layer.resolved();
    stems.iter().map(|s| stem_hint(layer, s.horizontal, s.lb, s.rt)).collect()
}

/// Whether `hints` are the layer's PostScript hints, in any order.
fn are_the_layers(layer: &Layer, hints: &[PsHint]) -> bool {
    let Ok(have) = ps_hints(layer) else { return false };
    if have.len() != hints.len() {
        return false;
    }
    let edge = |a: &Edge, b: &Edge| match (a, b) {
        (Edge::Value(a), Edge::Value(b)) => (a - b).abs() < SAME_EDGE,
        _ => a == b,
    };
    let same = |a: &PsHint, b: &PsHint| {
        a.horizontal == b.horizontal
            && a.kind == b.kind
            && edge(&a.origin, &b.origin)
            && match (&a.other, &b.other) {
                (Some(a), Some(b)) => edge(a, b),
                (None, None) => true,
                _ => false,
            }
    };
    let mut left: Vec<&PsHint> = hints.iter().collect();
    have.iter().all(|(_, h)| left.iter().position(|x| same(x, h)).map(|i| left.swap_remove(i)).is_some())
}

/// `v` with the id `id`.
fn with_id(v: &Value, id: &str) -> Value {
    let mut v = v.without_spellings();
    if let Value::Dict(d) = &mut v {
        d.insert(ID, string(id));
    }
    v
}

// ── GLIF libs ──────────────────────────────────────────────────────────────────────────────────

/// Takes the dictionary `v` of a GLIF whose advance is `width`: its stems become the layer's
/// PostScript hints unless the layer has the same ones, and it becomes the record. `None`, and
/// nothing changed, when it does not belong to the outline or the layer has other hints.
pub(crate) fn glyph_to_model(layer: &mut Layer, width: f64, v: &Value) -> Option<()> {
    let (stems, form) = read(layer, width, v).ok()?;
    // The advance of a non-spacing mark is written as 0: the record goes with the model's.
    let id = outline_id(layer, layer.width, form)?;
    let hints = hints_of(layer, &stems);
    if has_ps_hints(layer) {
        if !are_the_layers(layer, &hints) {
            return None;
        }
    } else if !hints.is_empty() {
        set_ps_hints(layer, &hints).ok()?;
    }
    layer.info.user_data.0.insert(RECORD_KEY, with_id(v, &id));
    Some(())
}

/// The layer's record while it is current, and its form.
fn current(layer: &Layer) -> Option<(&Value, Form)> {
    let v = layer.info.user_data.get(RECORD_KEY)?;
    let (stems, form) = read(layer, layer.width, v).ok()?;
    are_the_layers(layer, &hints_of(layer, &stems)).then_some((v, form))
}

/// Whether the layer's hints are those an autohinter made for the outline it has now.
pub fn is_current(layer: &Layer) -> bool {
    current(layer).is_some()
}

/// The key and value of a GLIF whose advance is `width`: the layer's record while it is current.
pub(crate) fn glyph_to_ufo(layer: &Layer, width: f64) -> Option<(&'static str, Value)> {
    let (v, form) = current(layer)?;
    let key = if form == Form::Autohint { AUTOHINT } else { PUBLIC };
    Some((key, with_id(v, &outline_id(layer, width, form)?)))
}

/// Warnings about the dictionaries a read left as user data because they do not belong to the
/// outline or cannot be read, with the reason.
pub(crate) fn read_warnings(font: &Font) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for g in font.glyphs.iter() {
        for l in &g.layers {
            for key in [AUTOHINT, PUBLIC] {
                let Some(v) = l.info.user_data.get(key) else { continue };
                // A non-spacing mark's file says 0 for the advance the model has.
                let Err(reason) = read(l, l.width, v) else { continue };
                if read(l, 0.0, v).is_ok() {
                    continue;
                }
                found.push(match l.info.name.as_deref().filter(|_| !l.is_master_layer()) {
                    Some(layer) => format!("`{}` on layer `{layer}` ({reason})", g.name),
                    None => format!("`{}` ({reason})", g.name),
                });
            }
        }
    }
    crate::ttkeys::listed(found).map(|list| format!("these PostScript hints were not used: {list}")).into_iter().collect()
}

// ── the autohinter's result ────────────────────────────────────────────────────────────────────

/// The stems that apply from a point on, each a position and a width.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HintStems {
    pub h: Vec<(f64, f64)>,
    pub v: Vec<(f64, f64)>,
    /// The horizontal, and the vertical, stems control counters (`hstem3`, `vstem3`).
    pub counters: (bool, bool),
}

/// What the autohinter says at one point of the outline: an on-curve point that ends a line or
/// starts a contour, or the first handle of a curve.
#[derive(Clone, Debug, PartialEq)]
pub struct HintMark {
    pub node: NodeRef,
    /// The hint set that takes over before the segment.
    pub stems: Option<HintStems>,
    /// The curve and the next one are a flex.
    pub flex: bool,
}

/// Makes `marks`, in drawing order, the layer's hints: the stems its PostScript hints (any it had
/// are replaced), the marked points named, and the record set. A point keeps a name no other
/// point has; the names of an earlier run go. Hint dictionaries read for the layer are dropped.
/// An error changes nothing.
pub fn set_autohint(layer: &mut Layer, marks: &[HintMark]) -> Result<(), String> {
    let mut l = layer.clone();
    clear(&mut l);
    for n in paths_mut(&mut l).flat_map(|p| p.nodes.iter_mut()) {
        if n.info.name.as_deref().is_some_and(is_tool_name) {
            n.info.name = None;
            n.info.tidy();
        }
    }
    let mut names: HashMap<String, usize> = HashMap::new();
    for name in paths(&l).flat_map(|p| &p.nodes).filter_map(|n| n.info.name.clone()) {
        *names.entry(name).or_default() += 1;
    }
    let (mut sets, mut flex) = (Vec::new(), Vec::new());
    let mut next = 0usize;
    for mark in marks {
        let node = paths_mut(&mut l).nth(mark.node.path).and_then(|p| p.nodes.get_mut(mark.node.node)).ok_or("a hint names a missing point")?;
        let name = match node.info.name.clone() {
            Some(name) if names.get(&name) == Some(&1) => name,
            Some(name) => return Err(format!("several points are named `{name}`")),
            None => {
                let mut name = format!("{TOOL_NAME}{next:04}");
                while names.contains_key(&name) {
                    next += 1;
                    name = format!("{TOOL_NAME}{next:04}");
                }
                names.insert(name.clone(), 1);
                node.info.name = Some(name.clone());
                name
            }
        };
        next += 1;
        if mark.flex {
            flex.push(string(&name));
        }
        if let Some(stems) = &mark.stems {
            let mut d = Dict::new();
            d.insert(POINT_TAG, string(&name));
            d.insert(STEMS, array(stem_texts(stems)?));
            sets.push(Value::Dict(d));
        }
    }
    let id = outline_id(&l, l.width, Form::Autohint).ok_or("the outline has components or open contours")?;
    // Keys in plistlib's sorted order.
    let mut d = Dict::new();
    if !flex.is_empty() {
        d.insert(FLEX, array(flex));
    }
    d.insert(HINT_SETS, array(sets));
    d.insert(ID, string(&id));
    let record = Value::Dict(d);
    set_ps_hints(&mut l, &[]).map_err(|e| e.to_string())?;
    let width = l.width;
    if glyph_to_model(&mut l, width, &record).is_none() || !is_current(&l) {
        return Err("the hints do not read back".into());
    }
    *layer = l;
    Ok(())
}

fn is_tool_name(name: &str) -> bool {
    [TOOL_NAME, OLD_TOOL_NAME].iter().any(|t| name.strip_prefix(*t).is_some_and(|n| n.len() >= 4 && n.bytes().all(|b| b.is_ascii_digit())))
}

fn stem_texts(stems: &HintStems) -> Result<Vec<Value>, String> {
    let mut out = Vec::new();
    for (name, list, counter) in [("hstem", &stems.h, stems.counters.0), ("vstem", &stems.v, stems.counters.1)] {
        let pairs = list
            .iter()
            .map(|(p, w)| Some(format!("{} {}", number(*p, 4)?, number(*w, 4)?)))
            .collect::<Option<Vec<_>>>()
            .ok_or("a stem is not a number")?;
        if counter && !pairs.is_empty() {
            out.push(string(&format!("{name}3 {}", pairs.join(" "))));
        } else {
            out.extend(pairs.iter().map(|p| string(&format!("{name} {p}"))));
        }
    }
    Ok(out)
}

/// Drops the layer's record and the hint dictionaries read for it; its hints stay.
pub fn clear(layer: &mut Layer) {
    let has = |l: &Layer, key: &str| l.info.user_data.get(key).is_some();
    for key in [RECORD_KEY, AUTOHINT, AUTOHINT_V1, PUBLIC] {
        while has(layer, key) {
            let data = &mut layer.info.user_data.0;
            let Some(i) = data.entries.iter().position(|(k, _)| k.as_str() == key) else { break };
            data.remove_at(i);
        }
    }
    layer.info.tidy();
}

/// Gives `to`, a layer without PostScript hints, the hints, the record and the point names of
/// `from`, when `from`'s record is current and both draw the same outline. Whether it did.
pub fn take_autohint(to: &mut Layer, from: &Layer) -> bool {
    let Some((record, _)) = current(from).filter(|_| !has_ps_hints(to) && same_outline(to, from)) else { return false };
    let mut l = to.clone();
    clear(&mut l);
    for (a, b) in paths_mut(&mut l).zip(paths(from)) {
        if a.nodes.len() != b.nodes.len() {
            return false;
        }
        for (a, b) in a.nodes.iter_mut().zip(&b.nodes) {
            if a.info.name.is_none() && b.info.name.is_some() {
                a.info.name = b.info.name.clone();
            }
        }
    }
    let width = l.width;
    if glyph_to_model(&mut l, width, record).is_none() {
        return false;
    }
    *to = l;
    true
}

/// Puts `from`'s hints, record and imported TrueType program on `to`, which is about to get
/// `from`'s shapes, in place of those `to` has: they name nodes and places of the shapes that go.
/// Nothing changes when `from` has no PostScript hints and both layers have the same shapes, which
/// `to`'s hints then still fit. Whether `to` lost hints without getting any.
pub fn copy_hints(to: &mut Layer, from: &Layer) -> bool {
    let same = same_shapes(to, from);
    if same && !has_ps_hints(from) {
        return false;
    }
    let lost = !to.info.hints.is_empty() && from.info.hints.is_empty();
    clear(to);
    if to.info.hints != from.info.hints {
        to.info.hints = from.info.hints.clone();
    }
    let program: &[&str] = if same { &[] } else { &[IMPORTED_GLYPH_PROGRAM_KEY, IMPORTED_OUTLINE_KEY] };
    if !same {
        remove_imported_program(to);
    }
    for key in program.iter().copied().chain([RECORD_KEY]) {
        if let Some(v) = from.info.user_data.get(key) {
            to.info.user_data.0.insert(key, v.clone());
        }
    }
    to.info.tidy();
    lost
}

/// Whether two layers have the same shapes, node for node.
fn same_shapes(a: &Layer, b: &Layer) -> bool {
    let same_node = |a: &Node, b: &Node| a.kind == b.kind && a.x == b.x && a.y == b.y && a.is_super_smooth() == b.is_super_smooth();
    a.shapes.len() == b.shapes.len()
        && a.shapes.iter().zip(&b.shapes).all(|(a, b)| match (a, b) {
            (Shape::Path(a), Shape::Path(b)) => {
                a.closed == b.closed && a.nodes.len() == b.nodes.len() && a.nodes.iter().zip(&b.nodes).all(|(a, b)| same_node(a, b))
            }
            (Shape::Component(a), Shape::Component(b)) => a.glyph == b.glyph && a.transform.affine().as_coeffs() == b.transform.affine().as_coeffs(),
            (Shape::Image(_), Shape::Image(_)) => true,
            _ => false,
        })
}

#[cfg(test)]
#[path = "pskeys_tests.rs"]
mod tests;
