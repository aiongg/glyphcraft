//! What belongs to a layer's drawing, in one list, for every change that has to take all of it
//! along: a move, a scale, a slant, a turn, a mirror, a change of units per em.
//!
//! [`change_layer`] goes through a layer and hands every value measured in font units to a
//! [`Change`], one method a kind of value. The commands differ in what they do with a kind (a
//! Palette button moves what is selected, a new units per em scales the advance too), and each
//! says so in its own [`Change`]; none keeps a list of its own.
//!
//! Every struct is taken apart here without `..`. A new field does not compile until this module
//! says what it is: a value of the drawing, which gets a method that every change then has to
//! have, or one that no change of the drawing touches (`_`).
//!
//! | Kept by every change | Why |
//! |---|---|
//! | ids, names, identifiers, locks, colours, user data, unknown keys | no measure |
//! | metrics keys, a layer's coordinates and ranges, smart values | formulas and design coordinates |
//! | hints on nodes | they follow the nodes |
//! | stroke position, gradient, opacity, image crop | shares of the stroke or the box, image pixels |
//! | the mask of an image | goes with the image ([`Image::place`]) |

use crate::{
    Anchor, AnchorInfo, Annotation, Background, Component, ComponentInfo, Guide, Hint, Hoi, HoiAxis, HoiCurve, Image, Layer, LayerAttrs, LayerInfo,
    LayerSide, Node, NodeInfo, Path, PathInfo, RawShape, Shadow, Shape, ShapeAttrs, Transform, nib, node_width, width_points,
};

/// Where a shape, an anchor, a guide, a hint or an annotation is: its side and its index there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PartAt {
    pub side: LayerSide,
    pub index: usize,
}

/// Where a node is: its side, the index of its path among the shapes, and its own in the path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NodeAt {
    pub side: LayerSide,
    pub shape: usize,
    pub node: usize,
}

/// What a change does to each kind of value a drawing holds. No method has a default: a change
/// that leaves a kind alone says so.
pub trait Change {
    type Error;

    /// The advance width.
    fn width(&mut self, width: &mut f64) -> Result<(), Self::Error>;
    /// The advance height, where the layer states one.
    fn vert_width(&mut self, height: &mut f64) -> Result<(), Self::Error>;
    /// The vertical origin, down from the ascender, where the layer states one.
    fn vert_origin(&mut self, origin: &mut f64) -> Result<(), Self::Error>;

    fn node(&mut self, at: NodeAt, x: &mut f64, y: &mut f64) -> Result<(), Self::Error>;
    /// One axis' interpolation curve of a node ([`HoiCurve::position_mut`], [`HoiCurve::mirror`]).
    fn curve(&mut self, at: NodeAt, curve: &mut HoiCurve) -> Result<(), Self::Error>;
    /// The `[left, right]` stroke widths of a node that has its own, and of each width point on the
    /// segment it ends ([`crate::width_points`]). One past
    /// [`node_width::valid_side`] is not stored.
    fn node_widths(&mut self, at: NodeAt, widths: &mut [f64; 2]) -> Result<(), Self::Error>;

    /// The placement of a component of the glyph `base`.
    fn component(&mut self, at: PartAt, base: &str, placement: &mut Transform) -> Result<(), Self::Error>;
    /// The placement of an image: the shape with index `shape`, or the side's own placed image.
    fn image(&mut self, side: LayerSide, shape: Option<usize>, placement: &mut Transform) -> Result<(), Self::Error>;
    /// A shape kept as it was read.
    fn raw(&mut self, at: PartAt, shape: &mut RawShape) -> Result<(), Self::Error>;

    /// A stroke width or height of a shape. An expression that is no number is not handed over.
    fn stroke(&mut self, at: PartAt, size: &mut f64) -> Result<(), Self::Error>;
    /// The angle of the nib a shape's stroke is drawn with ([`crate::nib`]), in degrees.
    fn nib(&mut self, at: PartAt, angle: &mut f64) -> Result<(), Self::Error>;
    /// The blur and the offset of a shape's drop or inner shadow.
    fn shadow(&mut self, at: PartAt, blur: &mut f64, offset: &mut [f64; 2]) -> Result<(), Self::Error>;

    fn anchor(&mut self, at: PartAt, x: &mut f64, y: &mut f64) -> Result<(), Self::Error>;
    /// A guide: its x counts from what it is referenced to ([`crate::guide_follow`]), and it has
    /// an angle and lengths of its own ([`crate::guide_data::scale_lengths`]).
    fn guide(&mut self, at: PartAt, guide: &mut Guide) -> Result<(), Self::Error>;
    /// A hint, whose numbers may be a position ([`crate::hint_place`]). `false` leaves it out.
    fn hint(&mut self, at: PartAt, hint: &mut Hint) -> Result<bool, Self::Error>;
    fn annotation(&mut self, at: PartAt, note: NoteMut<'_>) -> Result<(), Self::Error>;
}

/// The measures of an annotation.
pub struct NoteMut<'a> {
    pub x: &'a mut f64,
    pub y: &'a mut f64,
    /// Degrees.
    pub angle: &'a mut f64,
    /// A text box's or a circle's width.
    pub width: &'a mut f64,
}

/// The advances and both sides of `layer`, in this order. An error leaves the layer changed in
/// part: a caller that goes on with it works on a copy.
pub fn change_layer<C: Change>(layer: &mut Layer, change: &mut C) -> Result<(), C::Error> {
    change_advances(layer, change)?;
    change_side(layer, LayerSide::Foreground, change)?;
    change_side(layer, LayerSide::Background, change)
}

/// The advance width and the vertical metrics of `layer`.
pub fn change_advances<C: Change>(layer: &mut Layer, change: &mut C) -> Result<(), C::Error> {
    let parts = take_apart(layer);
    change.width(parts.width)?;
    if let Some(height) = parts.vert_width {
        change.vert_width(height)?;
    }
    if let Some(origin) = parts.vert_origin {
        change.vert_origin(origin)?;
    }
    Ok(())
}

/// Everything drawn on one side of `layer`; nothing where it has no background or no mask. A mask goes with its image, so
/// [`change_layer`] does not come here for it.
pub fn change_side<C: Change>(layer: &mut Layer, side: LayerSide, change: &mut C) -> Result<(), C::Error> {
    let parts = take_apart(layer);
    let drawn = match side {
        LayerSide::Foreground => Some(parts.foreground),
        LayerSide::Background => parts.background,
        LayerSide::Mask | LayerSide::BackgroundMask => {
            let shapes = layer.image_on_mut(side).and_then(|image| image.mask.as_mut()).map(|mask| &mut mask.shapes);
            for (index, shape) in shapes.into_iter().flatten().enumerate() {
                change_shape(shape, PartAt { side, index }, change)?;
            }
            return Ok(());
        }
    };
    let Some(SideParts { shapes, anchors, more }) = drawn else { return Ok(()) };
    for (index, shape) in shapes.iter_mut().enumerate() {
        change_shape(shape, PartAt { side, index }, change)?;
    }
    for (index, anchor) in anchors.iter_mut().enumerate() {
        let Anchor { name: _, x, y, info, extra: _ } = anchor;
        let AnchorInfo { locked: _, orientation: _, color: _, identifier: _, user_data: _ } = &**info;
        change.anchor(PartAt { side, index }, x, y)?;
    }
    let Some(MoreParts { guides, hints, annotations, image }) = more else { return Ok(()) };
    for (index, guide) in guides.iter_mut().enumerate() {
        // Handed over whole, since what its x counts from depends on its orientation.
        let Guide {
            id: _,
            x: _,
            y: _,
            angle: _,
            name: _,
            locked: _,
            angle_locked: _,
            show_measurement: _,
            filter: _,
            orientation: _,
            color: _,
            identifier: _,
            extra: _,
        } = &*guide;
        change.guide(PartAt { side, index }, guide)?;
    }
    change_hints(hints, side, change)?;
    for (index, note) in annotations.iter_mut().enumerate() {
        let Annotation { id: _, kind: _, x, y, angle, text: _, width, extra: _ } = note;
        change.annotation(PartAt { side, index }, NoteMut { x, y, angle, width })?;
    }
    if let Some(image) = image {
        change_image(image, side, None, change)?;
    }
    Ok(())
}

/// The placement of an image; its mask goes with it.
fn change_image<C: Change>(image: &mut Image, side: LayerSide, shape: Option<usize>, change: &mut C) -> Result<(), C::Error> {
    let Image { id: _, path: _, page: _, transform, crop: _, mask: _, scan: _, own: _, pivot: _, at: _, alpha: _, locked: _, extra: _ } = &*image;
    let mut placed = *transform;
    change.image(side, shape, &mut placed)?;
    image.place(placed);
    Ok(())
}

/// The drawing attributes of the shape at `at`: its stroke and its shadows.
pub fn change_attrs<C: Change>(attrs: &mut ShapeAttrs, at: PartAt, change: &mut C) -> Result<(), C::Error> {
    let ShapeAttrs {
        stroke_width,
        stroke_height,
        stroke_pos: _,
        line_cap_start: _,
        line_cap_end: _,
        line_join: _,
        fill: _,
        fill_color: _,
        stroke_color: _,
        gradient: _,
        shadow,
        shadow_in,
        color: _,
        mask: _,
        reverse_paths: _,
        hidden: _,
        opacity: _,
        extra: _,
    } = attrs;
    let has_nib = stroke_height.is_some();
    for size in [stroke_width, stroke_height].into_iter().flatten() {
        let Some(old) = size.number() else { continue };
        let mut new = old;
        change.stroke(at, &mut new)?;
        // A size that stays keeps its spelling.
        if new != old {
            size.set_number(new);
        }
    }
    for shadow in [shadow, shadow_in].into_iter().flatten() {
        let Shadow { blur, color: _, offset } = shadow;
        change.shadow(at, blur, offset)?;
    }
    // The angle is among the other entries of the attributes.
    if has_nib {
        let old = nib::stored(attrs).angle;
        let mut new = old;
        change.nib(at, &mut new)?;
        if new != old {
            nib::set_angle(attrs, new);
        }
    }
    Ok(())
}

/// What a layer holds, by side.
struct LayerPartsList<'a> {
    width: &'a mut f64,
    vert_width: Option<&'a mut f64>,
    vert_origin: Option<&'a mut f64>,
    foreground: SideParts<'a>,
    background: Option<SideParts<'a>>,
}

struct SideParts<'a> {
    shapes: &'a mut Vec<Shape>,
    anchors: &'a mut Vec<Anchor>,
    /// `None` for a layer without any of it.
    more: Option<MoreParts<'a>>,
}

struct MoreParts<'a> {
    guides: &'a mut Vec<Guide>,
    hints: &'a mut Vec<Hint>,
    annotations: &'a mut Vec<Annotation>,
    image: Option<&'a mut Image>,
}

fn take_apart(layer: &mut Layer) -> LayerPartsList<'_> {
    let Layer { id: _, master: _, width, shapes, anchors, info, extra: _ } = layer;
    // Writing through an empty box would allocate one; most layers have no extra data.
    if info.is_default() {
        let foreground = SideParts { shapes, anchors, more: None };
        return LayerPartsList { width, vert_width: None, vert_origin: None, foreground, background: None };
    }
    let LayerInfo {
        name: _,
        attrs,
        vert_width,
        vert_origin,
        metrics_keys: _,
        color: _,
        visible: _,
        guides,
        hints,
        annotations,
        image,
        background,
        user_data: _,
    } = &mut **info;
    let LayerAttrs { coordinates: _, axis_rules: _, color_palette: _, full_color: _, sbix_size: _, svg: _, smart_poles: _, extra: _ } = &*attrs;
    let more = Some(MoreParts { guides, hints, annotations, image: image.as_mut() });
    LayerPartsList {
        width,
        vert_width: vert_width.as_mut(),
        vert_origin: vert_origin.as_mut(),
        foreground: SideParts { shapes, anchors, more },
        background: background.as_mut().map(|background| {
            let Background { shapes, anchors, guides, hints, annotations, image, extra: _ } = background;
            SideParts { shapes, anchors, more: Some(MoreParts { guides, hints, annotations, image: image.as_mut() }) }
        }),
    }
}

fn change_shape<C: Change>(shape: &mut Shape, at: PartAt, change: &mut C) -> Result<(), C::Error> {
    match shape {
        Shape::Path(path) => {
            let Path { id: _, closed: _, nodes, info, extra: _ } = path;
            for (node, n) in nodes.iter_mut().enumerate() {
                change_node(n, NodeAt { side: at.side, shape: at.index, node }, change)?;
            }
            if !info.is_default() {
                let PathInfo { locked: _, attrs, identifier: _ } = &mut **info;
                change_attrs(attrs, at, change)?;
            }
        }
        Shape::Component(component) => {
            let Component { id: _, glyph, transform, info, extra: _ } = component;
            change.component(at, glyph, transform)?;
            if !info.is_default() {
                let ComponentInfo {
                    alignment: _,
                    anchor: _,
                    smart_values: _,
                    master_id: _,
                    locked: _,
                    orientation: _,
                    attrs,
                    identifier: _,
                    user_data: _,
                } = &mut **info;
                change_attrs(attrs, at, change)?;
            }
        }
        Shape::Image(image) => change_image(image, at.side, Some(at.index), change)?,
        Shape::Raw(raw) => change.raw(at, raw)?,
    }
    Ok(())
}

fn change_node<C: Change>(node: &mut Node, at: NodeAt, change: &mut C) -> Result<(), C::Error> {
    let widths = node_width::get(node);
    let Node { id: _, x, y, kind: _, smooth: _, tangent: _, locked: _, orientation: _, info } = &mut *node;
    change.node(at, x, y)?;
    if info.is_default() {
        return Ok(());
    }
    // The node's stroke widths are in its user data.
    let NodeInfo { name: _, identifier: _, user_data: _, hoi, super_smooth: _, extra: _ } = &mut **info;
    let Hoi(axes) = hoi;
    for HoiAxis { axis: _, curve } in axes {
        change.curve(at, curve)?;
    }
    if let Some(old) = widths {
        let mut new = old;
        change.node_widths(at, &mut new)?;
        if new != old {
            // Refuses only what the change should have refused, and then keeps the old widths.
            let _ = node_width::set(node, Some(new));
        }
    }
    let old = width_points::get(node);
    let mut new = old.clone();
    for point in &mut new {
        change.node_widths(at, &mut point.sides)?;
    }
    if new != old {
        let _ = width_points::set(node, &new);
    }
    Ok(())
}

fn change_hints<C: Change>(hints: &mut Vec<Hint>, side: LayerSide, change: &mut C) -> Result<(), C::Error> {
    let mut index = 0;
    let mut failed = None;
    hints.retain_mut(|hint| {
        let at = PartAt { side, index };
        index += 1;
        if failed.is_some() {
            return true;
        }
        let Hint { id: _, family: _, value: _ } = &*hint;
        change.hint(at, hint).unwrap_or_else(|e| {
            failed = Some(e);
            true
        })
    });
    failed.map_or(Ok(()), Err)
}
