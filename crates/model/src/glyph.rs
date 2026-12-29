//! Glyphs, their layers, and what a layer holds.

use glyphcraft_geom::{Affine, BezPath, Point, Vec2};
use serde::{Deserialize, Serialize};

use crate::{
    AnchorInfoBox, ComponentInfoBox, Extra, Family, GlyphInfoBox, Hoi, Image, KernGroups, LayerInfoBox, MAX_COORDINATE, NodeId, NodeInfo,
    NodeInfoBox, Orientation, PathInfoBox, ShapeId, UserData, in_range, node_width, width_points,
};
use glyphcraft_plist::Value;

fn yes() -> bool {
    true
}
fn is_true(b: &bool) -> bool {
    *b
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Glyph {
    pub name: String,
    /// Code points this glyph is mapped from (none for unencoded glyphs), in source order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unicodes: Vec<u32>,
    /// Is the glyph written to compiled fonts?
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub export: bool,
    #[serde(default, skip_serializing_if = "KernGroups::is_empty")]
    pub kern_groups: KernGroups,
    /// Production name, classification, metrics keys, colour, tags, note and the rest of the
    /// glyph's metadata ([`crate::GlyphInfo`]); most glyphs have none.
    #[serde(default, skip_serializing_if = "GlyphInfoBox::is_default")]
    pub info: GlyphInfoBox,
    /// Master layers and all others, in file order.
    #[serde(default)]
    pub layers: Vec<Layer>,
    /// The file a multi-file source stored this glyph in, when it is not the one that format's
    /// naming rule gives (a package's `glyphs/*.glyph`, a UFO's `.glif`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_name: Option<String>,
    #[serde(default, skip_serializing_if = "Extra::is_empty")]
    pub extra: Extra,
}

/// One drawing of a glyph. A *master layer* has the id of its master; every other layer (backup,
/// The user data key of a layer that is locked as a whole ([`Layer::is_held`]).
pub const HELD_KEY: &str = "com.glyphcraft.locked";

/// intermediate, alternate, colour) has an id of its own and names its master in `master`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Layer {
    pub id: String,
    /// The master this layer belongs to (its own id, for a master layer).
    pub master: String,
    pub width: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shapes: Vec<Shape>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub anchors: Vec<Anchor>,
    /// Name, attributes, vertical metrics, guides, hints, annotations, image, background and the
    /// rest of the layer's data ([`crate::LayerInfo`]); most layers have none.
    #[serde(default, skip_serializing_if = "LayerInfoBox::is_default")]
    pub info: LayerInfoBox,
    #[serde(default, skip_serializing_if = "Extra::is_empty")]
    pub extra: Extra,
}

impl Layer {
    /// A master layer for `master`.
    pub fn new(master: impl Into<String>, width: f64) -> Self {
        let master = master.into();
        Self { id: master.clone(), master, width, shapes: Vec::new(), anchors: Vec::new(), info: LayerInfoBox::default(), extra: Extra::new() }
    }

    /// Whether the layer is locked as a whole: locked with `layers.setLocked`, and everything on it still is. Its width, paths,
    /// components and anchors stay as they are. Unlocking any one thing opens it.
    pub fn is_held(&self) -> bool {
        self.info.user_data.get(HELD_KEY).is_some()
            && self.shapes.iter().all(|shape| match shape {
                Shape::Path(path) => path.info.locked,
                Shape::Component(part) => part.info.locked,
                _ => true,
            })
            && self.anchors.iter().all(|anchor| anchor.info.locked)
    }

    pub fn is_master_layer(&self) -> bool {
        self.id == self.master
    }

    /// Whether the layer's outline is a source of the glyph: a master layer, or an intermediate or alternate layer that
    /// is not a colour, bitmap or smart-glyph layer.
    pub fn is_source_layer(&self) -> bool {
        let a = &self.info.attrs;
        let special = !a.coordinates.is_empty() || !a.axis_rules.is_empty();
        let outline = a.color_palette.is_none() && !a.full_color && !a.svg && a.sbix_size.is_none() && a.smart_poles.is_empty();
        self.is_master_layer() || (special && outline)
    }

    /// Whether the layer has no part in the font: a kept version of a drawing or a layer to draw on. It is neither a
    /// source nor a colour, bitmap or smart-glyph layer, so what it holds does not count when a font is compiled.
    pub fn is_backup_layer(&self) -> bool {
        !self.is_master_layer() && self.info.attrs.is_empty()
    }
}

impl Glyph {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            unicodes: Vec::new(),
            export: true,
            kern_groups: KernGroups::default(),
            info: GlyphInfoBox::default(),
            layers: Vec::new(),
            file_name: None,
            extra: Extra::new(),
        }
    }

    /// The master layer of `master`.
    pub fn layer(&self, master: &str) -> Option<&Layer> {
        self.layers.iter().find(|l| l.id == master && l.master == master)
    }

    pub fn layer_mut(&mut self, master: &str) -> Option<&mut Layer> {
        self.layers.iter_mut().find(|l| l.id == master && l.master == master)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Shape {
    Path(Path),
    Component(Component),
    /// An image placed among the shapes (`.glyphs` format version 4). Outlines and compiled fonts
    /// leave it out.
    Image(Box<Image>),
    /// A shape the model cannot represent yet (a shape group of format version 4, a path with
    /// quartic, Hobby or spiral nodes), kept exactly as read so that saving to the same format
    /// puts it back. Outlines and compiled fonts leave it out.
    Raw(RawShape),
}

impl Shape {
    /// Which shape of its document this is.
    pub fn id(&self) -> ShapeId {
        match self {
            Shape::Path(path) => path.id,
            Shape::Component(component) => component.id,
            Shape::Image(image) => image.id,
            Shape::Raw(raw) => raw.id,
        }
    }

    pub fn set_id(&mut self, id: ShapeId) {
        match self {
            Shape::Path(path) => path.id = id,
            Shape::Component(component) => component.id = id,
            Shape::Image(image) => image.id = id,
            Shape::Raw(raw) => raw.id = id,
        }
    }
}

#[derive(Clone, Debug)]
pub struct RawShape {
    /// Which shape of the open document this is. It is in no file and no part of what two of them are compared by.
    pub id: ShapeId,
    pub family: Family,
    pub value: Value,
}

impl RawShape {
    pub fn new(family: Family, value: Value) -> Self {
        Self { id: ShapeId::default(), family, value }
    }
}

impl PartialEq for RawShape {
    fn eq(&self, other: &Self) -> bool {
        let Self { id: _, family, value } = self;
        *family == other.family && *value == other.value
    }
}

/// In the native file a raw shape is `{"family", "value"}`, with the value as property-list text
/// in its family's syntax (see [`Extra`]'s native form).
#[derive(Serialize, Deserialize)]
struct RawShapeRepr {
    family: Family,
    value: String,
}

impl Serialize for RawShape {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        RawShapeRepr { family: self.family, value: crate::extra::value_text(self.family, &self.value) }.serialize(s)
    }
}

impl<'de> Deserialize<'de> for RawShape {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let r = RawShapeRepr::deserialize(d)?;
        let value =
            crate::extra::parse_value_text(r.family, &r.value).map_err(|e| <D::Error as serde::de::Error>::custom(format!("raw shape: {e}")))?;
        Ok(RawShape::new(r.family, value))
    }
}

/// A contour. Nodes are in path direction; off-curve nodes come before the on-curve node that ends
/// their segment (two before a [`NodeKind::Curve`], one or more before a [`NodeKind::QCurve`]). In
/// a closed path the segment that ends at the first node wraps around from the last nodes.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Path {
    /// Which shape of the open document this is. It is in no file and no part of what two paths are compared by.
    #[serde(skip)]
    pub id: ShapeId,
    #[serde(default = "yes")]
    pub closed: bool,
    pub nodes: Vec<Node>,
    /// Lock, drawing attributes and identifier ([`crate::PathInfo`]); most paths have none.
    #[serde(default, skip_serializing_if = "PathInfoBox::is_default")]
    pub info: PathInfoBox,
    #[serde(default, skip_serializing_if = "Extra::is_empty")]
    pub extra: Extra,
}

impl PartialEq for Path {
    fn eq(&self, other: &Self) -> bool {
        let Self { id: _, closed, nodes, info, extra } = self;
        *closed == other.closed && *nodes == other.nodes && *info == other.info && *extra == other.extra
    }
}

/// A point of a path: 32 bytes, its rare data ([`NodeInfo`]) behind one pointer.
#[derive(Clone, Debug)]
pub struct Node {
    pub x: f64,
    pub y: f64,
    pub kind: NodeKind,
    /// Which node of its layer this is, while the document is open. It is in no file and no part of what two nodes are compared by.
    pub id: NodeId,
    /// The segments on either side meet without a corner (an on-curve node).
    pub smooth: bool,
    /// The reference's tangent join, where only the curve side follows the straight side
    /// (`.glyphs` version 4 `t`). It means something only with `smooth`; other formats write
    /// such a node as smooth.
    pub tangent: bool,
    pub locked: bool,
    pub orientation: Orientation,
    /// Name, identifier, user data and unknown keys.
    pub info: NodeInfoBox,
}

impl PartialEq for Node {
    fn eq(&self, other: &Self) -> bool {
        let Self { x, y, kind, id: _, smooth, tangent, locked, orientation, info } = self;
        *x == other.x
            && *y == other.y
            && *kind == other.kind
            && *smooth == other.smooth
            && *tangent == other.tangent
            && *locked == other.locked
            && *orientation == other.orientation
            && *info == other.info
    }
}

/// A node in the native file: one flat object (`x`, `y`, `type`, then what is set of `smooth`,
/// `tangent`, `super_smooth`, `locked`, `orientation`, `name`, `identifier`, `user_data`, `hoi`,
/// `extra`).
#[derive(Serialize)]
struct NodeOut<'a> {
    x: f64,
    y: f64,
    #[serde(rename = "type")]
    kind: NodeKind,
    #[serde(skip_serializing_if = "is_false")]
    smooth: bool,
    #[serde(skip_serializing_if = "is_false")]
    tangent: bool,
    #[serde(skip_serializing_if = "is_false")]
    super_smooth: bool,
    #[serde(skip_serializing_if = "is_false")]
    locked: bool,
    #[serde(skip_serializing_if = "Orientation::is_left")]
    orientation: Orientation,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    identifier: Option<&'a str>,
    #[serde(skip_serializing_if = "UserData::is_empty")]
    user_data: &'a UserData,
    #[serde(skip_serializing_if = "Hoi::is_empty")]
    hoi: &'a Hoi,
    #[serde(skip_serializing_if = "Extra::is_empty")]
    extra: &'a Extra,
}

#[derive(Deserialize)]
struct NodeIn {
    x: f64,
    y: f64,
    #[serde(rename = "type")]
    kind: NodeKind,
    #[serde(default)]
    smooth: bool,
    #[serde(default)]
    tangent: bool,
    #[serde(default)]
    super_smooth: bool,
    #[serde(default)]
    locked: bool,
    #[serde(default)]
    orientation: Orientation,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    identifier: Option<String>,
    #[serde(default)]
    user_data: UserData,
    #[serde(default)]
    hoi: Hoi,
    #[serde(default)]
    extra: Extra,
}

fn is_false(b: &bool) -> bool {
    !*b
}

impl Serialize for Node {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let i = &*self.info;
        NodeOut {
            x: self.x,
            y: self.y,
            kind: self.kind,
            smooth: self.smooth,
            tangent: self.tangent,
            super_smooth: i.super_smooth,
            locked: self.locked,
            orientation: self.orientation,
            name: i.name.as_deref(),
            identifier: i.identifier.as_deref(),
            user_data: &i.user_data,
            hoi: &i.hoi,
            extra: &i.extra,
        }
        .serialize(s)
    }
}

impl<'de> Deserialize<'de> for Node {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let n = NodeIn::deserialize(d)?;
        let info =
            NodeInfo { name: n.name, identifier: n.identifier, user_data: n.user_data, hoi: n.hoi, super_smooth: n.super_smooth, extra: n.extra };
        Ok(Node {
            x: n.x,
            y: n.y,
            kind: n.kind,
            id: NodeId::default(),
            smooth: n.smooth,
            tangent: n.tangent,
            locked: n.locked,
            orientation: n.orientation,
            info: crate::Rare::new(info),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NodeKind {
    /// On-curve, ends a straight segment.
    Line,
    /// On-curve, ends a cubic segment (two off-curve nodes before it).
    Curve,
    /// On-curve, ends a quadratic segment (off-curve nodes before it).
    QCurve,
    /// A control point.
    OffCurve,
}

/// How a component is placed. Sources write it in one of two forms and both are kept as written,
/// because a general matrix has no unique decomposition (`roundtrip.componentTransformKept`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Transform {
    /// Position, scale, rotation in degrees counter-clockwise, and slant in degrees, applied as
    /// translate · slant · rotate · scale (the order fontc and glyphsLib use).
    Decomposed { pos: (f64, f64), scale: (f64, f64), angle: f64, slant: (f64, f64) },
    /// The six numbers `[xx, yx, xy, yy, dx, dy]`.
    Matrix([f64; 6]),
}

impl Default for Transform {
    fn default() -> Self {
        Transform::Decomposed { pos: (0.0, 0.0), scale: (1.0, 1.0), angle: 0.0, slant: (0.0, 0.0) }
    }
}

impl Transform {
    pub fn translate(dx: f64, dy: f64) -> Self {
        Transform::Decomposed { pos: (dx, dy), scale: (1.0, 1.0), angle: 0.0, slant: (0.0, 0.0) }
    }

    pub fn affine(&self) -> Affine {
        match *self {
            Transform::Matrix(m) => Affine::new(m),
            Transform::Decomposed { pos, scale, angle, slant } => {
                let slant = Affine::new([1.0, slant.1.to_radians().tan(), slant.0.to_radians().tan(), 1.0, 0.0, 0.0]);
                Affine::translate((pos.0, pos.1)) * slant * Affine::rotate(angle.to_radians()) * Affine::scale_non_uniform(scale.0, scale.1)
            }
        }
    }

    pub fn is_identity(&self) -> bool {
        match *self {
            Transform::Matrix(m) => m == [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            Transform::Decomposed { pos, scale, angle, slant } => pos == (0.0, 0.0) && scale == (1.0, 1.0) && angle == 0.0 && slant == (0.0, 0.0),
        }
    }

    /// Every number in the transform, for range checks.
    pub fn numbers(&self) -> Vec<f64> {
        match *self {
            Transform::Matrix(m) => m.to_vec(),
            Transform::Decomposed { pos, scale, angle, slant } => vec![pos.0, pos.1, scale.0, scale.1, angle, slant.0, slant.1],
        }
    }
}

fn is_default_transform(t: &Transform) -> bool {
    *t == Transform::default()
}

/// A reference to another glyph.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Component {
    /// Which shape of the open document this is. It is in no file and no part of what two components are compared by.
    #[serde(skip)]
    pub id: ShapeId,
    pub glyph: String,
    /// Left out of the native file only in its default form, so an identity matrix read from a
    /// matrix-writing format stays a matrix.
    #[serde(default, skip_serializing_if = "is_default_transform")]
    pub transform: Transform,
    /// Alignment, attachment anchor, smart values, source master, lock, orientation, drawing
    /// attributes, identifier and user data ([`crate::ComponentInfo`]).
    #[serde(default, skip_serializing_if = "ComponentInfoBox::is_default")]
    pub info: ComponentInfoBox,
    #[serde(default, skip_serializing_if = "Extra::is_empty")]
    pub extra: Extra,
}

impl PartialEq for Component {
    fn eq(&self, other: &Self) -> bool {
        let Self { id: _, glyph, transform, info, extra } = self;
        *glyph == other.glyph && *transform == other.transform && *info == other.info && *extra == other.extra
    }
}

impl Component {
    /// A reference to `glyph` moved by `(dx, dy)`.
    pub fn new(glyph: impl Into<String>, dx: f64, dy: f64) -> Self {
        Self {
            id: ShapeId::default(),
            glyph: glyph.into(),
            transform: Transform::translate(dx, dy),
            info: ComponentInfoBox::default(),
            extra: Extra::new(),
        }
    }

    pub fn affine(&self) -> Affine {
        self.transform.affine()
    }

    /// The layer of its base glyph the component is pinned to (`master_id`): the master layer of
    /// that master, or the layer with that id. `None` for a component that follows the layer it
    /// is on, and for one pinned to a layer the base glyph does not have.
    pub fn pinned_layer<'g>(&self, base: &'g Glyph) -> Option<&'g Layer> {
        let id = self.info.master_id.as_deref()?;
        base.layer(id).or_else(|| base.layers.iter().find(|l| l.id == id))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Anchor {
    pub name: String,
    pub x: f64,
    pub y: f64,
    /// Lock, orientation, colour, identifier and user data ([`crate::AnchorInfo`]).
    #[serde(default, skip_serializing_if = "AnchorInfoBox::is_default")]
    pub info: AnchorInfoBox,
    #[serde(default, skip_serializing_if = "Extra::is_empty")]
    pub extra: Extra,
}

impl Anchor {
    pub fn new(name: impl Into<String>, x: f64, y: f64) -> Self {
        Self { name: name.into(), x, y, info: AnchorInfoBox::default(), extra: Extra::new() }
    }
}

impl Node {
    pub fn new(x: f64, y: f64, kind: NodeKind) -> Self {
        Self {
            x,
            y,
            kind,
            id: NodeId::default(),
            smooth: false,
            tangent: false,
            locked: false,
            orientation: Orientation::Left,
            info: NodeInfoBox::default(),
        }
    }
    pub fn point(&self) -> Point {
        Point::new(self.x, self.y)
    }
    /// Puts the node at `to`. The points its interpolation curves are drawn by go as far.
    pub fn move_to(&mut self, to: Point) {
        let by = to - self.point();
        (self.x, self.y) = (to.x, to.y);
        // Writing through an empty box would allocate one.
        if by == Vec2::ZERO || self.info.hoi.is_empty() {
            return;
        }
        for axis in &mut self.info.hoi.0 {
            if let Some((x, y)) = axis.curve.position_mut() {
                *x += by.x;
                *y += by.y;
            }
        }
    }
    /// Maps the node by `m`, with its interpolation curves.
    pub fn map(&mut self, m: Affine) {
        let to = m * self.point();
        (self.x, self.y) = (to.x, to.y);
        if self.info.hoi.is_empty() {
            return;
        }
        let mirrored = m.determinant() < 0.0;
        for axis in &mut self.info.hoi.0 {
            if let Some((x, y)) = axis.curve.position_mut() {
                let to = m * Point::new(*x, *y);
                (*x, *y) = (to.x, to.y);
            }
            if mirrored {
                axis.curve.mirror();
            }
        }
    }
    pub fn on_curve(&self) -> bool {
        self.kind != NodeKind::OffCurve
    }
}

impl Path {
    pub fn new(closed: bool, nodes: Vec<Node>) -> Self {
        Self { id: ShapeId::default(), closed, nodes, info: PathInfoBox::default(), extra: Extra::new() }
    }

    /// The index of the node the path starts at. A closed path starts at its first on-curve node,
    /// whatever its list begins with: off-curve nodes listed before that one belong to the last
    /// segment, as fontTools' `PointToSegmentPen` reads them. 0 for an open path and for one without
    /// on-curve nodes, whose lists are taken as they are.
    pub fn start(&self) -> usize {
        if self.closed { self.nodes.iter().position(Node::on_curve).unwrap_or(0) } else { 0 }
    }

    /// The nodes from the start node ([`Path::start`]) round. Nodes of matching paths on two layers
    /// correspond by their place in this order; an index into `nodes` names a node of one path only.
    pub fn from_start(&self) -> impl Iterator<Item = &Node> + Clone {
        let (before, rest) = self.nodes.split_at(self.start().min(self.nodes.len()));
        rest.iter().chain(before)
    }

    /// [`Path::from_start`], to change the nodes.
    pub fn from_start_mut(&mut self) -> impl Iterator<Item = &mut Node> {
        let start = self.start().min(self.nodes.len());
        let (before, rest) = self.nodes.split_at_mut(start);
        rest.iter_mut().chain(before)
    }

    /// The indices of the nodes in the order of [`Path::from_start`].
    pub fn indices_from_start(&self) -> impl Iterator<Item = usize> + Clone + use<> {
        let start = self.start();
        (start..self.nodes.len()).chain(0..start)
    }

    /// The index in `other` of the node that corresponds to node `node` of this path: the one as far
    /// from the start. `None` when either path has no such node.
    pub fn counterpart(&self, node: usize, other: &Path) -> Option<usize> {
        self.counterparts(other)(node)
    }

    /// [`Path::counterpart`] for many nodes of the same two paths: their starts are looked up once.
    pub fn counterparts(&self, other: &Path) -> impl Fn(usize) -> Option<usize> + use<> {
        let (len, there) = (self.nodes.len(), other.nodes.len());
        let (from, to) = (self.start(), other.start());
        move |node| {
            if node >= len {
                return None;
            }
            let place = (node + len - from) % len;
            (place < there).then(|| (place + to) % there)
        }
    }

    /// Whether the two paths have the same nodes but for their positions: both open or both closed,
    /// with as many nodes and, from the start on, the same kinds.
    pub fn same_structure(&self, other: &Path) -> bool {
        self.closed == other.closed
            && self.nodes.len() == other.nodes.len()
            && self.from_start().zip(other.from_start()).all(|(a, b)| a.kind == b.kind)
    }

    /// Lists the nodes with the start node at the same index as in `other`, so that corresponding
    /// nodes have the same index; the contour stays the same. Does nothing and returns `false` when
    /// that is so already or the paths do not have the same number of nodes.
    pub fn list_like(&mut self, other: &Path) -> bool {
        let (from, to, len) = (self.start(), other.start(), self.nodes.len());
        if from == to || !self.closed || !other.closed || other.nodes.len() != len {
            return false;
        }
        self.nodes.rotate_left((from + len - to) % len);
        true
    }

    /// Reverses a path's direction. A closed path keeps its start node, the first on-curve node, as
    /// glyphsLib's `GSPath.reverse` does (the `.glyphs` format lists that node last), and the node
    /// list then begins with it; each on-curve node takes the kind of the segment that now ends at
    /// it.
    pub fn reverse(&mut self) {
        if self.closed {
            if let Some(start) = self.nodes.iter().position(Node::on_curve) {
                self.nodes.rotate_left(start);
            }
            if let Some(rest) = self.nodes.get_mut(1..) {
                rest.reverse();
            }
        } else {
            self.nodes.reverse();
        }
        self.move_kinds_on();
    }

    /// Turns the path round without choosing another first node: the first node stays, the others
    /// follow in the opposite order, and turning a closed path twice gives it back. A path of
    /// off-curve nodes alone starts between its last node and its first, so its whole list is
    /// turned round, which keeps that start.
    pub fn turn(&mut self) {
        let from = self.turns_from();
        if let Some(rest) = self.nodes.get_mut(from..) {
            rest.reverse();
        }
        self.move_kinds_on();
    }

    /// The indices of the nodes in the order [`Path::turn`] puts them.
    pub fn turned_order(&self) -> Vec<usize> {
        let from = self.turns_from();
        (0..from).chain((from..self.nodes.len()).rev()).collect()
    }

    /// The first node [`Path::turn`] moves.
    fn turns_from(&self) -> usize {
        usize::from(self.closed && self.nodes.iter().any(Node::on_curve))
    }

    /// Gives each on-curve node of a path whose nodes were just put in the opposite order the kind
    /// and the width points of the segment that now ends at it.
    fn move_kinds_on(&mut self) {
        // A segment of the reversed path ended, before, at the on-curve node it now starts from: the
        // one before its end in the new order, so the kinds move on by one node. An open path's
        // first node ends no segment.
        let mut on: Vec<&mut Node> = self.nodes.iter_mut().filter(|n| n.on_curve()).collect();
        let kinds: Vec<NodeKind> = on.iter().map(|n| n.kind).collect();
        let before = if self.closed { kinds.last() } else { kinds.first() };
        for (n, kind) in on.iter_mut().zip(before.into_iter().chain(&kinds)) {
            n.kind = *kind;
        }
        for n in on.iter_mut() {
            if let Some(pen) = node_width::pen(n) {
                let [before, after] = pen.rates;
                // What is read is taken back.
                let _ = node_width::set_pen(n, node_width::Pen { rates: [after, before], ..pen });
            }
        }
        if on.iter().any(|n| width_points::stated(n)) {
            let points: Vec<_> = on.iter().map(|n| width_points::turned(&width_points::get(n))).collect();
            let before = points.last().filter(|_| self.closed).cloned().unwrap_or_default();
            for (n, points) in on.iter_mut().zip(std::iter::once(before).chain(points)) {
                // Points keep their distances, so they are always taken.
                let _ = width_points::set(n, &points);
            }
        }
    }

    /// A closed rectangle, counter-clockwise from the bottom left.
    pub fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Self {
        let n = |x, y| Node::new(x, y, NodeKind::Line);
        Self::new(true, vec![n(x0, y0), n(x1, y0), n(x1, y1), n(x0, y1)])
    }

    /// The indices of the stray handles: off-curve nodes before a line node, which no segment
    /// uses. Outlines are drawn without them; the path keeps them for editing.
    pub fn stray_handles(&self) -> Vec<usize> {
        let len = self.nodes.len();
        let mut out = Vec::new();
        for (i, n) in self.nodes.iter().enumerate() {
            if n.kind != NodeKind::Line {
                continue;
            }
            let start = out.len();
            let mut anchored = false;
            for back in 1..len {
                if !self.closed && back > i {
                    break;
                }
                let j = (i + len - back) % len;
                if self.nodes.get(j).is_some_and(Node::on_curve) {
                    anchored = true;
                    break;
                }
                out.push(j);
            }
            // A closed path's only on-curve node is its own predecessor. Off-curve nodes that
            // start an open path are a different fault.
            if !anchored && !self.closed {
                out.truncate(start);
            }
        }
        out.sort_unstable();
        out
    }

    /// The contour as Bézier segments, without its stray handles ([`Path::stray_handles`]) and with
    /// its super-smooth nodes at their effective places ([`Path::resolved`]), or what is wrong with
    /// its node list.
    pub fn to_bez(&self) -> Result<BezPath, String> {
        self.resolved().bez_segments(false)
    }

    /// The path through the nodes where they were drawn, for editing: [`Path::to_bez`] without
    /// the effective places of super-smooth nodes. The outline does not run here.
    pub fn to_drawn_bez(&self) -> Result<BezPath, String> {
        self.bez_segments(false)
    }

    /// [`Path::to_bez`] in the form compilers read: a closed contour that starts with a line
    /// node also ends with an explicit line back to its start, before the close (fontTools'
    /// segment pens with `outputImpliedClosingLine`, which fontc follows). Point lists made
    /// from it then keep a closing point that sits on the start, as the reference compilers'
    /// do.
    pub fn to_contour(&self) -> Result<BezPath, String> {
        self.resolved().bez_segments(true)
    }

    fn bez_segments(&self, closing_line: bool) -> Result<BezPath, String> {
        let mut out = BezPath::new();
        if self.nodes.is_empty() {
            return Ok(out);
        }
        if let Some(n) = self.nodes.iter().find(|n| !(in_range(n.x) && in_range(n.y))) {
            return Err(format!("a node's coordinate ({}, {}) is not a number or is beyond ±{MAX_COORDINATE}", n.x, n.y));
        }
        // Start at the first on-curve node; a closed path may begin with off-curve nodes that
        // belong to its last segment.
        let Some(first) = self.nodes.iter().position(Node::on_curve) else {
            return self.all_off_curve();
        };
        if !self.closed && first != 0 {
            return Err("an open path must start with an on-curve node".into());
        }
        let count = self.nodes.len();
        let Some(start) = self.nodes.get(first) else { return Ok(out) };
        out.move_to(start.point());
        let mut pending: Vec<Point> = Vec::new();
        // Walk every node after the start once; a closed path comes back around to the start.
        let steps = if self.closed { count } else { count - first - 1 };
        for step in 1..=steps {
            let Some(node) = self.nodes.get((first + step) % count) else { continue };
            match node.kind {
                NodeKind::OffCurve => pending.push(node.point()),
                NodeKind::Line => {
                    // Stray handles.
                    pending.clear();
                    // The closing line back to the start is implied by `close_path`.
                    if closing_line || !(self.closed && step == steps) {
                        out.line_to(node.point());
                    }
                }
                NodeKind::Curve => {
                    let [c1, c2] = pending.as_slice() else {
                        return Err(format!("a curve node needs two off-curve nodes before it, found {}", pending.len()));
                    };
                    out.curve_to(*c1, *c2, node.point());
                    pending.clear();
                }
                NodeKind::QCurve => {
                    let Some((last, rest)) = pending.split_last() else {
                        return Err("a qcurve node needs at least one off-curve node before it".into());
                    };
                    // Consecutive off-curve nodes have an implied on-curve point halfway between.
                    let mut prev = None::<Point>;
                    for c in rest {
                        if let Some(p) = prev {
                            out.quad_to(p, p.midpoint(*c));
                        }
                        prev = Some(*c);
                    }
                    if let Some(p) = prev {
                        out.quad_to(p, p.midpoint(*last));
                    }
                    out.quad_to(*last, node.point());
                    pending.clear();
                }
            }
        }
        if !pending.is_empty() {
            return Err("off-curve nodes at the end of the path have no on-curve node".into());
        }
        if self.closed {
            out.close_path();
        }
        Ok(out)
    }

    /// A closed contour made only of off-curve nodes: a quadratic spline whose on-curve points are
    /// the midpoints between neighbours (legal in TrueType outlines and in UFO).
    fn all_off_curve(&self) -> Result<BezPath, String> {
        if !self.closed {
            return Err("an open path needs at least one on-curve node".into());
        }
        let points: Vec<Point> = self.nodes.iter().map(Node::point).collect();
        let (Some(first), Some(last)) = (points.first(), points.last()) else { return Ok(BezPath::new()) };
        if points.len() < 2 {
            return Err("a path of off-curve nodes needs at least two of them".into());
        }
        let mut out = BezPath::new();
        out.move_to(last.midpoint(*first));
        for (i, p) in points.iter().enumerate() {
            let next = points.get(i + 1).unwrap_or(first);
            out.quad_to(*p, p.midpoint(*next));
        }
        out.close_path();
        Ok(out)
    }
}
