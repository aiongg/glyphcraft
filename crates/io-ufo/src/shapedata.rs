//! GlyphCraft's own data of single shapes, which follows its object by identifier: what a GLIF
//! element cannot say of a node, a contour, a component or an anchor is a key of that object's
//! dictionary in `public.objectLibs`, so it stays with the object when another tool adds or
//! removes others.
//!
//! | Object lib key | Holds |
//! |---|---|
//! | `com.glyphcraft.node` | `locked`, `orientation` (`right` or `center`), `tangent`, and `smooth` for the first node of an open path |
//! | `com.glyphcraft.superSmooth` | a super-smooth node's drawn place ([`glyphcraft_model::super_smooth_entry`]); the `<point>` is an ordinary smooth one at the effective place |
//! | `com.glyphcraft.path` | `contourName`, and `more`: the drawing attributes [`crate::pathkeys`] has no form for, as JSON |
//! | `com.glyphcraft.component` | `orientation`, `masterId`, `attributes` (the form of [`crate::pathkeys`]), `more`, `userData`; in a background also `alignment`, `anchor`, `locked`, `smartValues` |
//! | `com.glyphcraft.anchor` | `locked`, `orientation` |
//!
//! An object gets an identifier only when it has something to keep and none of its own that the file
//! can have: one that is not valid, or that another object of the glyph has, is not written
//! ([`Ids`]). The identifier is derived from the glyph's name and the object's place, and is taken
//! off again on reading while it still matches.
//!
//! A GLIF holds one image, behind the outline, so images placed among the shapes are in the GLIF
//! lib key [`IMAGE_SHAPES`]: `count`, how many contours and components there are, and `images`, a
//! list of `{index, image, shown?}`, the image as JSON. A layer without a layer image shows its
//! first image shape with a path as the GLIF's `<image>`, which other tools read; its entry has
//! `shown`, and reading takes the `<image>` back while it is the same.
//!
//! On reading, data whose object is gone, or that no longer agrees with it, is dropped with a
//! warning; an entry that does not read stays in the lib with a warning.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use glyphcraft_model::fc_keys::CONTOUR_NAME;
use glyphcraft_model::super_smooth_entry::{Entry, KEY as SUPER_SMOOTH};
use glyphcraft_model::{Alignment, Component, Family, Font, Image, Layer, NodeKind, Orientation, Shape, ShapeAttrs, SmartValue, UserData};
use glyphcraft_plist::{Dict, Num, Value};

use crate::glyphkeys::{self, Glif, Written, array, dict, int, number, string};
use crate::libkeys::sorted_keys;
use crate::pathkeys;
use crate::shapekeys::{OBJECT_LIBS, alignment_number, alignment_of, derived_id, is_contour};
use crate::valid;

pub(crate) const NODE: &str = "com.glyphcraft.node";
pub(crate) const PATH: &str = "com.glyphcraft.path";
pub(crate) const COMPONENT: &str = "com.glyphcraft.component";
pub(crate) const ANCHOR: &str = "com.glyphcraft.anchor";
pub(crate) const IMAGE_SHAPES: &str = "com.glyphcraft.imageShapes";
const KEYS: [&str; 5] = [NODE, SUPER_SMOOTH, PATH, COMPONENT, ANCHOR];
/// Longest JSON text read for one object.
const MAX_JSON: usize = 1 << 20;
/// Most images among the shapes of one layer.
const MAX_IMAGES: usize = 10_000;

/// An object of a layer by its place: a node or path by the number of its contour, a component by
/// its number among the components, an anchor by its number.
#[derive(Clone, Copy)]
enum At {
    Node { shape: usize, contour: usize, node: usize },
    Path { shape: usize, contour: usize },
    Component { shape: usize, component: usize },
    Anchor(usize),
}

const PATH_NAME: &str = "\0path";
const COMPONENT_NAME: &str = "\0component";

fn node_name(node: usize) -> String {
    format!("\0node{node}")
}

fn node_id(glyph: &str, contour: usize, node: usize) -> String {
    derived_id(glyph, contour, &node_name(node))
}

fn path_id(glyph: &str, contour: usize) -> String {
    derived_id(glyph, contour, PATH_NAME)
}

fn component_id(glyph: &str, component: usize) -> String {
    derived_id(glyph, component, COMPONENT_NAME)
}

/// An object of a layer by its place among the shapes or the anchors.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Slot {
    Guide,
    /// A shape, or with the second number a node of it.
    Shape(usize, Option<usize>),
    Anchor(usize),
}

/// The identifiers of a layer's objects as its GLIF has them. The writer takes off one that is not
/// valid, or that an object written before has, as copied objects may: data kept under it would be
/// lost, or go to the other object.
pub(crate) struct Ids {
    owners: HashMap<String, Slot>,
    made: BTreeMap<Slot, String>,
}

impl Ids {
    /// `paths_first`: the contours are written before the components.
    pub(crate) fn of(l: &Layer, paths_first: bool) -> Self {
        let mut owners: HashMap<String, Slot> = HashMap::new();
        let mut take = |id: Option<&String>, slot: Slot| {
            if let Some(id) = id.filter(|i| valid::identifier(i)) {
                owners.entry(id.clone()).or_insert(slot);
            }
        };
        // In the order the writer has them.
        l.info.guides.iter().for_each(|g| take(g.identifier.as_ref(), Slot::Guide));
        let passes: &[Option<bool>] = if paths_first { &[Some(false), Some(true)] } else { &[None] };
        for components in passes {
            for (i, s) in l.shapes.iter().enumerate() {
                if components.is_some_and(|c| c != matches!(s, Shape::Component(_))) {
                    continue;
                }
                match s {
                    Shape::Path(p) => {
                        take(p.info.identifier.as_ref(), Slot::Shape(i, None));
                        p.nodes.iter().enumerate().for_each(|(j, n)| take(n.info.identifier.as_ref(), Slot::Shape(i, Some(j))));
                    }
                    Shape::Component(c) => take(c.info.identifier.as_ref(), Slot::Shape(i, None)),
                    _ => {}
                }
            }
        }
        l.anchors.iter().enumerate().for_each(|(k, a)| take(a.info.identifier.as_ref(), Slot::Anchor(k)));
        Self { owners, made: BTreeMap::new() }
    }

    /// The identifier the object at `slot` is written with: its `own` when the file has it there,
    /// else one derived from `glyph`, `index` and `name` that no object has.
    pub(crate) fn id(&mut self, own: Option<&String>, slot: Slot, glyph: &str, index: usize, name: &str) -> String {
        if let Some(id) = own.filter(|id| self.owners.get(*id) == Some(&slot)) {
            return id.clone();
        }
        if let Some(id) = self.made.get(&slot) {
            return id.clone();
        }
        let mut id = derived_id(glyph, index, name);
        let mut n = 0usize;
        // One derived earlier may have moved to another place with its object.
        while self.owners.contains_key(&id) {
            n += 1;
            id = derived_id(glyph, index, &format!("{name}\0{n}"));
        }
        self.owners.insert(id.clone(), slot);
        self.made.insert(slot, id.clone());
        id
    }

    /// Notes the derived identifiers in `w`.
    pub(crate) fn note(self, w: &mut Written) {
        for (slot, id) in self.made {
            match slot {
                Slot::Guide => {}
                Slot::Shape(shape, node) => w.shape_ids.push((shape, node, id)),
                Slot::Anchor(k) => w.anchor_ids.push((k, id)),
            }
        }
    }
}

fn orientation_name(o: Orientation) -> Option<&'static str> {
    match o {
        Orientation::Left => None,
        Orientation::Right => Some("right"),
        Orientation::Center => Some("center"),
    }
}

fn orientation_of(v: &Value) -> Option<Orientation> {
    match v.as_str()? {
        "right" => Some(Orientation::Right),
        "center" => Some(Orientation::Center),
        _ => None,
    }
}

/// The attributes `more` holds, as JSON; `None` when there are none, or they break the limits.
fn more(a: &ShapeAttrs) -> Option<Value> {
    let rest = pathkeys::rest(a);
    if rest.is_empty() || rest.check().is_err() {
        return None;
    }
    serde_json::to_string(&rest).ok().filter(|t| t.len() <= MAX_JSON).map(|t| string(&t))
}

fn read_more(v: &Value) -> Option<ShapeAttrs> {
    let text = v.as_str().filter(|t| t.len() <= MAX_JSON)?;
    let a: ShapeAttrs = serde_json::from_str(text).ok()?;
    (a.check().is_ok() && pathkeys::rest(&a) == a).then_some(a)
}

/// Whether [`entries`] keeps all of a shape's drawing attributes.
pub(crate) fn keeps_attrs(a: &ShapeAttrs) -> bool {
    a.check().is_ok() && (pathkeys::rest(a).is_empty() || more(a).is_some())
}

// ── writing ────────────────────────────────────────────────────────────────────────────────────

fn component_data(x: &Component, background: bool, glyphs_version: u32) -> Vec<(&'static str, Value)> {
    let i = &*x.info;
    let mut e: Vec<(&'static str, Value)> = Vec::new();
    if let Some(o) = orientation_name(i.orientation) {
        e.push(("orientation", string(o)));
    }
    if let Some(m) = &i.master_id {
        e.push(("masterId", string(m)));
    }
    let held = pathkeys::attrs_dict(&i.attrs, false, glyphs_version);
    if held.as_dict().is_some_and(|d| !d.is_empty()) {
        e.push(("attributes", held));
    }
    if let Some(v) = more(&i.attrs) {
        e.push(("more", v));
    }
    if !i.user_data.is_empty() {
        e.push(("userData", sorted_keys(Value::Dict(i.user_data.0.clone()).without_spellings())));
    }
    // In a foreground these are in glyphsLib's keys.
    if background {
        if let Some(a) = alignment_number(i.alignment) {
            e.push(("alignment", int(a)));
        }
        if let Some(a) = &i.anchor {
            e.push(("anchor", string(a)));
        }
        if i.locked {
            e.push(("locked", Value::Bool(true)));
        }
        if !i.smart_values.is_empty() {
            let pairs = i.smart_values.iter().map(|s| array(vec![string(&s.property), number(s.value)])).collect();
            e.push(("smartValues", array(pairs)));
        }
    }
    e
}

/// The object lib entries of a layer's shapes and anchors, as `(identifier, key, value)`, under
/// the identifiers `ids` gives them.
pub(crate) fn entries(c: &Glif<'_>, ids: &mut Ids) -> Vec<(String, &'static str, Value)> {
    let glyph = c.glyph.name.as_str();
    let version = c.font.source.glyphs_version.unwrap_or(3);
    let mut out = Vec::new();
    let (mut contour, mut component) = (0usize, 0usize);
    for (shape, s) in c.layer.shapes.iter().enumerate() {
        match s {
            Shape::Path(p) => {
                for (node, n) in p.nodes.iter().enumerate() {
                    let mut e: Vec<(&str, Value)> = Vec::new();
                    if n.locked {
                        e.push(("locked", Value::Bool(true)));
                    }
                    if let Some(o) = orientation_name(n.orientation) {
                        e.push(("orientation", string(o)));
                    }
                    if n.tangent {
                        e.push(("tangent", Value::Bool(true)));
                    }
                    if !p.closed && node == 0 && n.smooth {
                        e.push(("smooth", Value::Bool(true)));
                    }
                    let place = Entry::of(p, node).and_then(Entry::to_value);
                    if e.is_empty() && place.is_none() {
                        continue;
                    }
                    let id = ids.id(n.info.identifier.as_ref(), Slot::Shape(shape, Some(node)), glyph, contour, &node_name(node));
                    if let Some(v) = place {
                        out.push((id.clone(), SUPER_SMOOTH, v));
                    }
                    if !e.is_empty() {
                        out.push((id, NODE, dict(e)));
                    }
                }
                let mut e: Vec<(&str, Value)> = Vec::new();
                if let Some(name) = p.extra.get(Family::Native, CONTOUR_NAME).and_then(Value::as_str) {
                    e.push(("contourName", string(name)));
                }
                if let Some(v) = more(&p.info.attrs) {
                    e.push(("more", v));
                }
                if !e.is_empty() {
                    let id = ids.id(p.info.identifier.as_ref(), Slot::Shape(shape, None), glyph, contour, PATH_NAME);
                    out.push((id, PATH, dict(e)));
                }
            }
            Shape::Component(x) => {
                let e = component_data(x, c.background, version);
                if !e.is_empty() {
                    let id = ids.id(x.info.identifier.as_ref(), Slot::Shape(shape, None), glyph, component, COMPONENT_NAME);
                    out.push((id, COMPONENT, dict(e)));
                }
                component += 1;
            }
            _ => {}
        }
        if is_contour(s) {
            contour += 1;
        }
    }
    for (k, a) in c.layer.anchors.iter().enumerate() {
        let mut e: Vec<(&str, Value)> = Vec::new();
        if a.info.locked {
            e.push(("locked", Value::Bool(true)));
        }
        if let Some(o) = orientation_name(a.info.orientation) {
            e.push(("orientation", string(o)));
        }
        if e.is_empty() {
            continue;
        }
        let id = ids.id(a.info.identifier.as_ref(), Slot::Anchor(k), glyph, k, &a.name);
        out.push((id, ANCHOR, dict(e)));
    }
    out
}

/// Gives the shapes of `l` the identifiers [`Ids`] made, by their place in the layer.
pub(crate) fn identify(l: &mut Layer, ids: &[(usize, Option<usize>, String)]) {
    for (shape, node, id) in ids {
        match (l.shapes.get_mut(*shape), node) {
            (Some(Shape::Path(p)), Some(j)) => {
                if let Some(n) = p.nodes.get_mut(*j) {
                    n.info.identifier = Some(id.clone());
                }
            }
            (Some(Shape::Path(p)), None) => p.info.identifier = Some(id.clone()),
            (Some(Shape::Component(c)), None) => c.info.identifier = Some(id.clone()),
            _ => {}
        }
    }
}

fn holds(s: &Shape) -> bool {
    matches!(s, Shape::Component(_)) || is_contour(s)
}

/// The image shape a GLIF of `format` shows as its `<image>`: the first with a path, in a layer
/// without a layer image.
pub(crate) fn shown_image(l: &Layer, format: u32) -> Option<&Image> {
    if format < 2 || l.info.image.is_some() {
        return None;
    }
    l.shapes.iter().find_map(|s| match s {
        Shape::Image(i) if i.path.is_some() => Some(&**i),
        _ => None,
    })
}

/// An image shape's JSON; `None` for one [`IMAGE_SHAPES`] cannot hold.
fn image_json(i: &Image) -> Option<String> {
    serde_json::to_string(i).ok().filter(|t| t.len() <= MAX_JSON)
}

/// How many of the images among `shapes`, one side of a layer, [`image_entry`] leaves out.
pub(crate) fn images_left_out(shapes: &[Shape]) -> usize {
    let mut room = MAX_IMAGES;
    let mut lost = 0usize;
    for s in shapes {
        let Shape::Image(i) = s else { continue };
        if room > 0 && image_json(i).is_some() {
            room -= 1;
        } else {
            lost += 1;
        }
    }
    lost
}

/// The [`IMAGE_SHAPES`] value of a layer with images among its shapes.
pub(crate) fn image_entry(l: &Layer, format: u32) -> Option<Value> {
    let shapes = &l.shapes;
    let shown = shown_image(l, format);
    let written = shapes.iter().filter(|s| holds(s) || matches!(s, Shape::Image(_)));
    let images: Vec<Value> = written
        .enumerate()
        .filter_map(|(index, s)| match s {
            Shape::Image(i) => {
                let text = image_json(i)?;
                let mut e = vec![("image", string(&text)), ("index", int(i64::try_from(index).ok()?))];
                if shown.is_some_and(|x| std::ptr::eq(x, &**i)) {
                    e.push(("shown", Value::Bool(true)));
                }
                Some(dict(e))
            }
            _ => None,
        })
        .take(MAX_IMAGES)
        .collect();
    if images.is_empty() {
        return None;
    }
    let count = i64::try_from(shapes.iter().filter(|s| holds(s)).count()).ok()?;
    Some(dict(vec![("count", int(count)), ("images", array(images))]))
}

/// An object libs value without GlyphCraft's keys; `None` when nothing is left.
pub(crate) fn without_own(v: &Value) -> Option<Value> {
    let mut v = v.without_spellings();
    if let Value::Dict(libs) = &mut v {
        for (_, e) in &mut libs.entries {
            if let Value::Dict(e) = e {
                e.entries.retain(|(k, _)| !KEYS.contains(&k.as_str()));
            }
        }
        libs.entries.retain(|(_, e)| e.as_dict().is_none_or(|e| !e.is_empty()));
        if libs.is_empty() {
            return None;
        }
    }
    Some(v)
}

// ── reading ────────────────────────────────────────────────────────────────────────────────────

/// How one object lib value was taken.
#[derive(Clone, Copy, PartialEq)]
enum Taken {
    All,
    /// The object is gone or no longer agrees with the value, or with part of it.
    Dropped,
    /// It does not read; it stays.
    Unread,
}

fn read_flag(d: &Dict, key: &str) -> Option<bool> {
    d.get(key).map_or(Some(false), Value::as_bool)
}

fn read_orientation(d: &Dict) -> Option<Orientation> {
    d.get("orientation").map_or(Some(Orientation::Left), orientation_of)
}

fn known(d: &Dict, keys: &[&str]) -> bool {
    d.entries.iter().all(|(k, _)| keys.contains(&k.as_str()))
}

fn apply_node(l: &mut Layer, shape: usize, node: usize, d: &Dict) -> Option<Taken> {
    if !known(d, &["locked", "orientation", "tangent", "smooth"]) {
        return None;
    }
    let (locked, orientation) = (read_flag(d, "locked")?, read_orientation(d)?);
    let (tangent, smooth) = (read_flag(d, "tangent")?, read_flag(d, "smooth")?);
    let Some(Shape::Path(p)) = l.shapes.get_mut(shape) else { return Some(Taken::Dropped) };
    let start = !p.closed && node == 0;
    let Some(n) = p.nodes.get_mut(node) else { return Some(Taken::Dropped) };
    n.locked = locked;
    n.orientation = orientation;
    let mut taken = Taken::All;
    if smooth {
        if start && n.kind != NodeKind::OffCurve {
            n.smooth = true;
        } else {
            taken = Taken::Dropped;
        }
    }
    if tangent {
        if n.smooth && n.kind != NodeKind::OffCurve {
            n.tangent = true;
        } else {
            taken = Taken::Dropped;
        }
    }
    Some(taken)
}

/// Dropped when the outline is not the one the entry was written with: another tool changed it, and
/// the node is the ordinary one the file has.
fn apply_super_smooth(l: &mut Layer, shape: usize, node: usize, v: &Value) -> Option<Taken> {
    let entry = Entry::from_value(v)?;
    let Some(Shape::Path(p)) = l.shapes.get_mut(shape) else { return Some(Taken::Dropped) };
    Some(if entry.restore(p, node) { Taken::All } else { Taken::Dropped })
}

fn apply_path(l: &mut Layer, shape: usize, d: &Dict) -> Option<Taken> {
    if !known(d, &["contourName", "more"]) {
        return None;
    }
    let name = match d.get("contourName") {
        Some(v) => Some(v.as_str()?),
        None => None,
    };
    let more = match d.get("more") {
        Some(v) => Some(read_more(v)?),
        None => None,
    };
    let Some(Shape::Path(p)) = l.shapes.get_mut(shape) else { return Some(Taken::Dropped) };
    if let Some(name) = name {
        p.extra.insert(Family::Native, CONTOUR_NAME, string(name));
    }
    if let Some(more) = more {
        p.info.attrs = more;
    }
    Some(Taken::All)
}

fn read_smart(v: &Value) -> Option<Vec<SmartValue>> {
    let items = &v.as_array()?.items;
    if items.len() > glyphcraft_model::MAX_PART_PROPERTIES {
        return None;
    }
    items
        .iter()
        .map(|pair| match pair.as_array()?.items.as_slice() {
            [name, value] => {
                Some(SmartValue { property: name.as_str()?.to_string(), value: value.as_num().map(Num::as_f64).filter(|f| f.is_finite())? })
            }
            _ => None,
        })
        .collect()
}

fn apply_component(l: &mut Layer, shape: usize, background: bool, d: &Dict) -> Option<Taken> {
    const KNOWN: [&str; 9] = ["orientation", "masterId", "attributes", "more", "userData", "alignment", "anchor", "locked", "smartValues"];
    if !known(d, &KNOWN) || !background && ["alignment", "anchor", "locked", "smartValues"].iter().any(|k| d.get(k).is_some()) {
        return None;
    }
    let mut attrs = match d.get("attributes") {
        Some(v) => pathkeys::read_dict(v.as_dict()?).filter(|(locked, _)| !locked)?.1,
        None => ShapeAttrs::default(),
    };
    if let Some(v) = d.get("more") {
        pathkeys::merge_rest(&mut attrs, &read_more(v)?);
    }
    if attrs.check().is_err() {
        return None;
    }
    let text = |key: &str| match d.get(key) {
        Some(v) => v.as_str().map(|s| Some(s.to_string())),
        None => Some(None),
    };
    let (master_id, anchor) = (text("masterId")?, text("anchor")?);
    let orientation = read_orientation(d)?;
    let user_data = match d.get("userData") {
        Some(v) => UserData(v.as_dict()?.clone()),
        None => UserData::default(),
    };
    let alignment = match d.get("alignment") {
        Some(v) => alignment_of(v.as_num()?)?,
        None => Alignment::Default,
    };
    let locked = read_flag(d, "locked")?;
    let smart = match d.get("smartValues") {
        Some(v) => read_smart(v)?,
        None => Vec::new(),
    };
    let Some(Shape::Component(c)) = l.shapes.get_mut(shape) else { return Some(Taken::Dropped) };
    c.info.orientation = orientation;
    c.info.master_id = master_id;
    c.info.attrs = attrs;
    c.info.user_data = user_data;
    if background {
        c.info.alignment = alignment;
        c.info.anchor = anchor;
        c.info.locked = locked;
        c.info.smart_values = smart;
    }
    c.info.tidy();
    Some(Taken::All)
}

fn apply_anchor(l: &mut Layer, k: usize, d: &Dict) -> Option<Taken> {
    if !known(d, &["locked", "orientation"]) {
        return None;
    }
    let (locked, orientation) = (read_flag(d, "locked")?, read_orientation(d)?);
    let Some(a) = l.anchors.get_mut(k) else { return Some(Taken::Dropped) };
    a.info.locked = locked;
    a.info.orientation = orientation;
    a.info.tidy();
    Some(Taken::All)
}

/// The layer's objects that have an identifier.
fn identified(l: &Layer) -> HashMap<String, At> {
    let mut out = HashMap::new();
    let (mut contour, mut component) = (0usize, 0usize);
    for (shape, s) in l.shapes.iter().enumerate() {
        match s {
            Shape::Path(p) => {
                if let Some(id) = &p.info.identifier {
                    out.entry(id.clone()).or_insert(At::Path { shape, contour });
                }
                for (node, n) in p.nodes.iter().enumerate() {
                    if let Some(id) = &n.info.identifier {
                        out.entry(id.clone()).or_insert(At::Node { shape, contour, node });
                    }
                }
            }
            Shape::Component(c) => {
                if let Some(id) = &c.info.identifier {
                    out.entry(id.clone()).or_insert(At::Component { shape, component });
                }
                component += 1;
            }
            _ => {}
        }
        if is_contour(s) {
            contour += 1;
        }
    }
    for (k, a) in l.anchors.iter().enumerate() {
        if let Some(id) = &a.info.identifier {
            out.entry(id.clone()).or_insert(At::Anchor(k));
        }
    }
    out
}

/// Takes off the identifier of the object at `at` while it is the one [`Ids`] derives first.
fn unidentify(glyph: &str, l: &mut Layer, at: At, id: &str) {
    match at {
        At::Node { shape, contour, node } if id == node_id(glyph, contour, node) => {
            if let Some(Shape::Path(p)) = l.shapes.get_mut(shape)
                && let Some(n) = p.nodes.get_mut(node)
            {
                n.info.identifier = None;
                n.info.tidy();
            }
        }
        At::Path { shape, contour } if id == path_id(glyph, contour) => {
            if let Some(Shape::Path(p)) = l.shapes.get_mut(shape) {
                p.info.identifier = None;
                p.info.tidy();
            }
        }
        At::Component { shape, component } if id == component_id(glyph, component) => {
            if let Some(Shape::Component(c)) = l.shapes.get_mut(shape) {
                c.info.identifier = None;
                c.info.tidy();
            }
        }
        At::Anchor(k) => {
            if let Some(a) = l.anchors.get_mut(k)
                && id == derived_id(glyph, k, &a.name)
            {
                a.info.identifier = None;
                a.info.tidy();
            }
        }
        _ => {}
    }
}

/// Glyphs with data that was not taken, for the warnings.
#[derive(Default)]
struct Found {
    dropped: BTreeSet<String>,
    unread: BTreeSet<String>,
}

impl Found {
    fn note(&mut self, glyph: &str, t: Taken) {
        match t {
            Taken::All => {}
            Taken::Dropped => {
                self.dropped.insert(glyph.to_string());
            }
            Taken::Unread => {
                self.unread.insert(glyph.to_string());
            }
        }
    }
}

/// Moves GlyphCraft's keys of `libs` into the objects of `l`.
fn take_objects(glyph: &str, l: &mut Layer, background: bool, libs: &mut Dict, found: &mut Found) {
    let objects = identified(l);
    let mut emptied: HashSet<String> = HashSet::new();
    for (id, entry) in &mut libs.entries {
        let Value::Dict(entry) = entry else { continue };
        if !entry.entries.iter().any(|(k, _)| KEYS.contains(&k.as_str())) {
            continue;
        }
        let at = objects.get(id.as_str()).copied();
        entry.entries.retain(|(k, v)| {
            let k = k.as_str();
            if !KEYS.contains(&k) {
                return true;
            }
            let taken = match (at, v.as_dict()) {
                (_, None) => None,
                (Some(At::Node { shape, node, .. }), Some(d)) if k == NODE => apply_node(l, shape, node, d),
                (Some(At::Node { shape, node, .. }), Some(_)) if k == SUPER_SMOOTH => apply_super_smooth(l, shape, node, v),
                (Some(At::Path { shape, .. }), Some(d)) if k == PATH => apply_path(l, shape, d),
                (Some(At::Component { shape, .. }), Some(d)) if k == COMPONENT => apply_component(l, shape, background, d),
                (Some(At::Anchor(i)), Some(d)) if k == ANCHOR => apply_anchor(l, i, d),
                _ => Some(Taken::Dropped),
            }
            .unwrap_or(Taken::Unread);
            found.note(glyph, taken);
            taken == Taken::Unread
        });
        if entry.is_empty() {
            emptied.insert(id.as_str().to_string());
            // An anchor's user data takes its identifier off with it.
            if let Some(at) = at {
                unidentify(glyph, l, at, id.as_str());
            }
        }
    }
    libs.entries.retain(|(id, _)| !emptied.contains(id.as_str()));
}

/// Takes GlyphCraft's object lib keys out of one lib dictionary.
fn take_lib(glyph: &str, l: &mut Layer, background: bool, lib: &mut Dict, found: &mut Found) {
    let Some(Value::Dict(libs)) = lib.get_mut(OBJECT_LIBS) else { return };
    let before = libs.len();
    take_objects(glyph, l, background, libs, found);
    if libs.is_empty() && before > 0 {
        lib.entries.retain(|(k, _)| k.as_str() != OBJECT_LIBS);
    }
}

/// Whether the GLIF's `<image>`, read as `file`, still shows `stored`.
fn same_image(file: &Image, stored: &Image) -> bool {
    // A matrix in the file is the stored placement with its numbers rounded as written.
    let (a, b) = (file.transform.affine().as_coeffs(), stored.transform.affine().as_coeffs());
    let alpha = |i: &Image| i.alpha.unwrap_or(glyphkeys::DEFAULT_ALPHA);
    file.path == stored.path
        && a.iter().zip(b).all(|(a, b)| (a - b).abs() <= 1e-3)
        && file.crop.unwrap_or_default() == stored.crop.unwrap_or_default()
        && alpha(file) == alpha(stored)
        && file.locked == stored.locked
}

/// The count of other shapes, and each image with its place and whether the `<image>` shows it.
type ImageEntry = (usize, Vec<(usize, Image, bool)>);

/// An [`IMAGE_SHAPES`] value: the count of other shapes, and each image with its place and
/// whether it is the one the `<image>` shows.
fn read_image_entry(v: &Value) -> Option<ImageEntry> {
    let place = |v: &Value| match v.as_num()? {
        Num::Int(i) => usize::try_from(i).ok(),
        Num::Float(_) => None,
    };
    let d = v.as_dict()?;
    let count = place(d.get("count")?)?;
    let items = &d.get("images")?.as_array()?.items;
    if items.len() > MAX_IMAGES {
        return None;
    }
    let images = items
        .iter()
        .map(|e| {
            let e = e.as_dict()?;
            let text = e.get("image")?.as_str().filter(|t| t.len() <= MAX_JSON)?;
            let image: Image = serde_json::from_str(text).ok()?;
            let numbers = image.transform.numbers().into_iter().chain(image.crop.into_iter().flatten()).chain(image.alpha);
            let shown = read_flag(e, "shown")?;
            if !numbers.into_iter().all(f64::is_finite) {
                return None;
            }
            Some((place(e.get("index")?)?, image, shown))
        })
        .collect::<Option<Vec<_>>>()?;
    Some((count, images))
}

/// Puts the images of an [`IMAGE_SHAPES`] value back among the shapes of `l`.
fn place_images(l: &mut Layer, v: &Value) -> Taken {
    let Some((count, images)) = read_image_entry(v) else { return Taken::Unread };
    let fits = count == l.shapes.iter().filter(|s| holds(s)).count()
        && !l.shapes.iter().any(|s| matches!(s, Shape::Image(_)))
        && images.iter().enumerate().all(|(n, (i, ..))| *i <= count.saturating_add(n))
        && images.windows(2).all(|w| matches!(w, [(a, ..), (b, ..)] if a < b));
    if !fits {
        return Taken::Dropped;
    }
    let mut taken = Taken::All;
    for (index, image, shown) in images {
        if shown {
            // Another tool's image, or none, takes the place of ours.
            if !l.info.image.as_ref().is_some_and(|file| same_image(file, &image)) {
                taken = Taken::Dropped;
                continue;
            }
            l.info.image = None;
        }
        l.shapes.insert(index.min(l.shapes.len()), Shape::Image(Box::new(image)));
    }
    l.info.tidy();
    taken
}

fn has_own(lib: &Dict) -> bool {
    lib.get(IMAGE_SHAPES).is_some()
        || lib.get(OBJECT_LIBS).and_then(Value::as_dict).is_some_and(|libs| {
            libs.entries.iter().filter_map(|(_, e)| e.as_dict()).any(|e| e.entries.iter().any(|(k, _)| KEYS.contains(&k.as_str())))
        })
}

fn background_lib(l: &Layer) -> Option<&Dict> {
    l.info.background.as_ref().and_then(|b| b.extra.get(Family::Ufo, "lib")).and_then(Value::as_dict)
}

/// Runs `f` on every glyph with a GlyphCraft shape key, for each layer and then its background.
fn each_lib(font: &mut Font, mut f: impl FnMut(&str, &mut Layer, bool, &mut Dict)) {
    for i in 0..font.glyphs.len() {
        let wanted = font
            .glyphs
            .as_arcs()
            .get(i)
            .is_some_and(|g| g.layers.iter().any(|l| has_own(&l.info.user_data.0) || background_lib(l).is_some_and(has_own)));
        if !wanted {
            continue;
        }
        let Some(mut g) = font.glyphs.get_mut_at(i) else { continue };
        let name = g.name.clone();
        for l in &mut g.layers {
            if has_own(&l.info.user_data.0) {
                let mut lib = l.info.user_data.0.clone();
                f(&name, l, false, &mut lib);
                l.info.user_data = UserData(lib);
                l.info.tidy();
            }
            let Some(mut lib) = background_lib(l).filter(|d| has_own(d)).cloned() else { continue };
            let Some(mut b) = l.info.background.take() else { continue };
            // The background's shapes and anchors as a layer's.
            let mut stand_in = Layer::new(l.master.clone(), 0.0);
            stand_in.shapes = std::mem::take(&mut b.shapes);
            stand_in.anchors = std::mem::take(&mut b.anchors);
            stand_in.info.image = b.image.take();
            f(&name, &mut stand_in, true, &mut lib);
            b.shapes = stand_in.shapes;
            b.anchors = stand_in.anchors;
            b.image = stand_in.info.image.take();
            if lib.is_empty() {
                b.extra.remove(Family::Ufo, "lib");
            } else {
                b.extra.insert(Family::Ufo, "lib", Value::Dict(lib));
            }
            l.info.background = Some(b);
        }
    }
}

fn warnings(found: Found) -> Vec<String> {
    let line = |what: &str, names: BTreeSet<String>| {
        let names: Vec<String> = names.into_iter().collect();
        (!names.is_empty()).then(|| format!("{what}: {}", crate::ufo::listed(&names)))
    };
    let dropped = line("GlyphCraft's data of shapes that are gone or no longer fit it was dropped", found.dropped);
    let unread = line("GlyphCraft's data of shapes that could not be read was left in the lib", found.unread);
    dropped.into_iter().chain(unread).collect()
}

/// Types the object lib keys of every layer. Runs before glyphsLib's keys are read, which take
/// what is left of the object libs.
pub(crate) fn read(font: &mut Font) -> Vec<String> {
    let mut found = Found::default();
    each_lib(font, |glyph, l, background, lib| take_lib(glyph, l, background, lib, &mut found));
    warnings(found)
}

/// Puts the images among the shapes back. Runs after glyphsLib's keys are read, which order the
/// paths and components.
pub(crate) fn read_images(font: &mut Font) -> Vec<String> {
    let mut found = Found::default();
    each_lib(font, |glyph, l, _, lib| {
        let Some(v) = lib.get(IMAGE_SHAPES) else { return };
        let taken = place_images(l, v);
        found.note(glyph, taken);
        if taken != Taken::Unread {
            lib.entries.retain(|(k, _)| k.as_str() != IMAGE_SHAPES);
        }
    });
    warnings(found)
}

#[cfg(test)]
#[path = "shapedata_tests.rs"]
mod tests;
