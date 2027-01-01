//! Edit › Copy and Paste › Copy Attributes and Paste Attributes (rows `edit.copyAttributes`, `edit.pasteAttributes`): how a path is
//! drawn, or what a node is, from the selection onto the selected paths or nodes.
//!
//! - Copying a path takes its stroke (width, height, position, join, caps, cap axis), fill, colours, gradient, shadows
//!   and mask. Copying one node of a path takes its type and its name.
//! - Pasting replaces what was copied: a path's attributes on every named path (a point names its path), colours,
//!   gradient and shadows on full-colour layers only; a node's type on every named on-curve node, and its name when it
//!   had one. No point moves.
//! - A stroke's width and height and the shadows are lengths: pasted into a font of other units per em than they were
//!   copied in, they are scaled to it ([`super::paste_scale`]). A mask keeps doing what it does in a font of another
//!   file format version.
//! - Copying a glyph's tags (`tags: true`) takes its tag list; pasting adds the tags to every glyph in `glyphs`, keeping the
//!   tags those glyphs have.
//! - The text is untrusted: its numbers, colours, stroke, name and tags are checked before anything changes.

pub use glyphcraft_engine_base::cmd::attributes_clipboard::*;

use std::collections::BTreeSet;

use glyphcraft_model::plist::{Str, Value as Plist};
use glyphcraft_model::{Family, LayerParts, MAX_GLYPH_TAGS, MAX_NAME_LEN, Node, Path, Shape, ShapeAttrs, nib};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::attributes::is_full_color;
use super::glyph_info::{sorted_tags, tag};
use super::paste_scale::{self, PasteScale};
use super::stroke::{CAP_AXIS_KEY, MASK_MODE_KEY, cap_axis, stroke_style};
use super::*;
use crate::params::{Params, TargetKind as K, Targets};

/// The newest version of that text this version writes and reads.
const ATTRIBUTES_VERSION: u32 = 1;
/// Longest clipboard text read as copied attributes, in bytes.
const MAX_ATTRIBUTES_TEXT: usize = 1 << 20;

pub fn specs() -> Vec<CommandSpec> {
    const TARGETS: &[K] = &[K::Layer, K::Points, K::Shapes];
    vec![
        cmd!(
            query "edit.copyAttributes",
            "Copy Attributes",
            ["Edit", "Copy and Paste"],
            None,
            "{glyph: name, layer?: id (default: the first master's layer), side?: \"foreground\" | \"background\", points?: [[shape, node]], shapes?: [index], tags?: bool} the attributes of the first path in `shapes`, or of the first path whose on-curve nodes are all in `points`: stroke, fill, colors, gradient, shadows and mask. Else, with one on-curve node in `points`, the node's type, whether it is super-smooth, and its name; else the attributes of the first point's path. With `tags: true` (and no `points`, `shapes`, `layer` or `side`) the glyph's tags instead → {text: string (for edit.pasteAttributes), kind: \"path\" | \"node\" | \"tags\", tags?: [string]}",
            has_doc,
            copy
        ).own_text(const { &["text"] })
        .targets(TARGETS),
        cmd!(
            "edit.pasteAttributes",
            "Paste Attributes",
            ["Edit", "Copy and Paste"],
            None,
            "{glyph?: name (needed for a copied path or node), layer?: id (default: the first master's layer), side?: \"foreground\" | \"background\", points?: [[shape, node]], shapes?: [index], glyphs?: [names], text: string (from edit.copyAttributes), scale?: bool (default true)} with copied tags and `glyphs`, adds the tags to every glyph in `glyphs` (those it has stay; no `points` or `shapes`) → {glyphs, kind: \"tags\", changed: count of glyphs that gained a tag, tags}. Otherwise gives the copied attributes to what the targets name, replacing what it has: a path's to every path in `shapes` and of `points` (colors, gradient and shadows on a full-color layer only), a node's type to every on-curve node in `points`, with its name when it has one, and whether it is super-smooth (a node that is not between two curves never gets that). Stroke widths and shadows copied in a font of other units per em are scaled to this font's; `scale: false` keeps the numbers. No point moves → {glyph, kind: \"path\" | \"node\", changed: count, selection, scaled?: {from, to} (units per em)}",
            has_doc,
            paste
        )
        .targets(TARGETS),
    ]
}

/// Copied attributes as clipboard text.
#[derive(Serialize, Deserialize)]
struct Clip {
    format: String,
    version: u32,
    /// The units per em of the font a path's attributes come from.
    #[serde(default, rename = "unitsPerEm", skip_serializing_if = "Option::is_none")]
    units_per_em: Option<u16>,
    /// The file format version of that font, as its mask reads ([`paste_scale::mask_version`]).
    #[serde(default, rename = "glyphsVersion", skip_serializing_if = "Option::is_none")]
    glyphs_version: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    path: Option<ShapeAttrs>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    node: Option<NodeAttrs>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tags: Option<Vec<String>>,
}

#[derive(Clone, Serialize, Deserialize)]
struct NodeAttrs {
    smooth: bool,
    #[serde(default, rename = "superSmooth", skip_serializing_if = "std::ops::Not::not")]
    super_smooth: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
}

#[derive(Deserialize)]
struct Header {
    format: Option<String>,
    version: Option<u32>,
}

/// Puts the copied attributes of `from` in `to`; colours, gradient and shadows with `color` only.
fn put(to: &mut ShapeAttrs, from: &ShapeAttrs, color: bool) {
    to.stroke_width.clone_from(&from.stroke_width);
    to.stroke_height.clone_from(&from.stroke_height);
    to.stroke_pos.clone_from(&from.stroke_pos);
    to.line_cap_start = from.line_cap_start;
    to.line_cap_end = from.line_cap_end;
    to.line_join = from.line_join;
    nib::set(to, nib::stored(from));
    to.fill = from.fill;
    to.mask = from.mask;
    if from.extra.get(Family::Native, CAP_AXIS_KEY).is_some() {
        to.extra.insert(Family::Native, CAP_AXIS_KEY, Plist::String(Str::from(cap_axis(from).name())));
    } else {
        to.extra.remove(Family::Native, CAP_AXIS_KEY);
    }
    match from.extra.get(Family::Native, MASK_MODE_KEY) {
        Some(mode) => to.extra.insert(Family::Native, MASK_MODE_KEY, mode.clone()),
        None => {
            to.extra.remove(Family::Native, MASK_MODE_KEY);
        }
    }
    if color {
        to.fill_color.clone_from(&from.fill_color);
        to.stroke_color.clone_from(&from.stroke_color);
        to.gradient.clone_from(&from.gradient);
        to.shadow.clone_from(&from.shadow);
        to.shadow_in.clone_from(&from.shadow_in);
    }
}

/// `points` and `shapes` only, and at least one of them.
fn targets(p: &Params) -> Result<Targets> {
    let t = Targets::parse(p)?;
    if !(t.segments.is_empty() && t.anchors.is_empty() && t.guides.is_empty() && t.annotations.is_empty()) {
        return Err(p.bad("takes only `points` and `shapes`"));
    }
    if t.points.is_empty() && t.shapes.is_empty() {
        return Err(p.bad("give paths in `shapes`, or nodes in `points`"));
    }
    Ok(t)
}

/// The first path of `t` that is named whole.
fn whole_path<'f>(parts: LayerParts<'f>, t: &Targets) -> Option<&'f Path> {
    let named = t.shapes.iter().find_map(|&i| match parts.shapes.get(i) {
        Some(Shape::Path(path)) => Some(path),
        _ => None,
    });
    named.or_else(|| {
        super::node::group(&t.points).into_iter().find_map(|(i, set)| {
            let path = match parts.shapes.get(i) {
                Some(Shape::Path(path)) => path,
                _ => return None,
            };
            path.nodes.iter().enumerate().all(|(k, n)| !n.on_curve() || set.contains(&k)).then_some(path)
        })
    })
}

fn copy(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("edit.copyAttributes", v)?;
    if p.bool_or("tags", false)? {
        return copy_tags(s, &p);
    }
    let t = targets(&p)?;
    let r = t.resolve(s.font()?)?;
    let on_curve: Vec<&Node> = t.points.iter().filter_map(|&(i, k)| r.parts.node(i, k)).filter(|n| n.on_curve()).collect();
    let mut clip = Clip {
        format: ATTRIBUTES_FORMAT.into(),
        version: ATTRIBUTES_VERSION,
        units_per_em: None,
        glyphs_version: None,
        path: None,
        node: None,
        tags: None,
    };
    if let (None, [node]) = (whole_path(r.parts, &t), on_curve.as_slice()) {
        clip.node = Some(NodeAttrs { smooth: node.smooth, super_smooth: node.is_super_smooth(), name: node.info.name.clone() });
    } else {
        let first = || {
            t.points.first().and_then(|&(i, _)| match r.parts.shapes.get(i) {
                Some(Shape::Path(path)) => Some(path),
                _ => None,
            })
        };
        let path = whole_path(r.parts, &t).or_else(first).ok_or_else(|| p.bad("none of the targets is a path or a node"))?;
        let mut attrs = ShapeAttrs::default();
        put(&mut attrs, &path.info.attrs, true);
        clip.path = Some(attrs);
        let font = s.font()?;
        clip.units_per_em = Some(font.units_per_em);
        clip.glyphs_version = Some(paste_scale::mask_version(font));
    }
    let kind = if clip.node.is_some() { "node" } else { "path" };
    let text = serde_json::to_string(&clip).map_err(|e| p.bad(format!("the attributes cannot be written as text: {e}")))?;
    Ok(json!({"text": text, "kind": kind}))
}

/// `edit.copyAttributes` with `tags`: the tags of `glyph`.
fn copy_tags(s: &mut Session, p: &Params) -> Result<Value> {
    if let Some(key) = ["points", "shapes", "layer", "side"].into_iter().find(|k| p.get(k).is_some()) {
        return Err(p.bad(format!("`tags` copies a glyph's tags: leave out `{key}`")));
    }
    let name = p.str("glyph")?;
    let font = s.font()?;
    let glyph = font.glyph(name).ok_or_else(|| p.bad(format!("the font has no glyph `{name}`")))?;
    let tags = glyph.info.tags.clone();
    let clip = Clip {
        format: ATTRIBUTES_FORMAT.into(),
        version: ATTRIBUTES_VERSION,
        units_per_em: None,
        glyphs_version: None,
        path: None,
        node: None,
        tags: Some(tags.clone()),
    };
    let text = serde_json::to_string(&clip).map_err(|e| p.bad(format!("the tags cannot be written as text: {e}")))?;
    Ok(json!({"text": text, "kind": "tags", "tags": tags}))
}

/// Refuses a path's copied attributes with a number, colour or stroke out of range.
fn check_path(p: &Params, attrs: &ShapeAttrs) -> Result<()> {
    attrs.check().map_err(|m| p.bad(m))?;
    if let Some(style) = stroke_style(attrs).map_err(|m| p.bad(m))? {
        style.check().map_err(|e| p.bad(e.to_string()))?;
    }
    Ok(())
}

/// The attributes in `text`, checked.
fn read(p: &Params, text: &str) -> Result<Clip> {
    if text.len() > MAX_ATTRIBUTES_TEXT {
        return Err(p.bad(format!("`text` is larger than {} KiB", MAX_ATTRIBUTES_TEXT >> 10)));
    }
    let none = || p.bad("`text` holds no copied attributes: copy them with Copy Attributes first");
    let header: Header = serde_json::from_str(text).map_err(|_| none())?;
    if header.format.as_deref() != Some(ATTRIBUTES_FORMAT) {
        return Err(none());
    }
    if header.version.is_none_or(|v| v > ATTRIBUTES_VERSION) {
        return Err(p.bad("the copied attributes are from a newer version"));
    }
    let mut clip: Clip = serde_json::from_str(text).map_err(|e| p.bad(format!("the copied attributes cannot be read: {e}")))?;
    if let Some(tags) = &clip.tags {
        if clip.path.is_some() || clip.node.is_some() {
            return Err(none());
        }
        if tags.len() > MAX_GLYPH_TAGS {
            return Err(p.bad(format!("the copied tags are more than the {MAX_GLYPH_TAGS} a glyph may have")));
        }
        let cleaned = tags.iter().map(|t| tag(p, t)).collect::<Result<Vec<String>>>()?;
        clip.tags = Some(sorted_tags(cleaned));
        return Ok(clip);
    }
    match (&clip.path, &clip.node) {
        (Some(attrs), None) => check_path(p, attrs)?,
        (None, Some(node)) => {
            let bad = |n: &String| n.trim().is_empty() || n.len() > MAX_NAME_LEN || n.chars().any(char::is_control);
            if node.name.as_ref().is_some_and(bad) {
                return Err(p.bad(format!("the copied node name is empty, longer than {MAX_NAME_LEN} bytes or holds control characters")));
            }
        }
        _ => return Err(none()),
    }
    Ok(clip)
}

/// `edit.pasteAttributes` of copied tags: adds `tags` to every glyph of `glyphs`, as one undo step.
fn paste_tags(s: &mut Session, p: &Params, tags: &[String]) -> Result<Value> {
    if let Some(key) = ["points", "shapes"].into_iter().find(|k| p.get(k).is_some()) {
        return Err(p.bad(format!("the copied text holds glyph tags: they go to `glyphs`, so leave out `{key}`")));
    }
    let names = p.opt_glyphs("glyphs", s.font()?)?.ok_or_else(|| p.bad("the copied text holds glyph tags: give the glyphs to tag in `glyphs`"))?;
    if names.is_empty() {
        return Err(p.bad("`glyphs` is empty"));
    }
    let font = s.font()?;
    let lacking = |name: &String| font.glyph(name).map(|g| tags.iter().filter(|t| !g.info.tags.contains(t)).count());
    if let Some(full) =
        names.iter().find(|n| lacking(n).is_some_and(|new| new > 0 && font.glyph(n).is_some_and(|g| g.info.tags.len() + new > MAX_GLYPH_TAGS)))
    {
        return Err(p.bad(format!("glyph `{full}` would have more than {MAX_GLYPH_TAGS} tags")));
    }
    let changed: Vec<String> = names.iter().filter(|n| lacking(n).is_some_and(|new| new > 0)).cloned().collect();
    if !changed.is_empty() {
        s.edit("Paste Tags", |font| {
            for name in &changed {
                let mut g = font.glyph_mut(name)?;
                let mut all = g.info.tags.clone();
                all.extend(tags.iter().cloned());
                g.info.tags = sorted_tags(all);
                g.info.tidy();
            }
            Ok(())
        })?;
    }
    Ok(json!({"glyphs": names, "kind": "tags", "changed": changed.len(), "tags": tags}))
}

fn paste(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("edit.pasteAttributes", v)?;
    let mut clip = read(&p, p.str("text")?)?;
    if let Some(tags) = &clip.tags {
        return paste_tags(s, &p, tags);
    }
    let t = targets(&p)?;
    let mut scale = None;
    if let Some(attrs) = &mut clip.path {
        if let Some(from) = clip.glyphs_version {
            glyphcraft_io_glyphs::keep_attrs_mask_mode(attrs, from, paste_scale::mask_version(s.font()?));
        }
        scale = PasteScale::new(&p, clip.units_per_em, s.font()?)?;
        if let Some(scale) = &scale {
            scale.scaler.attrs(attrs, "a copied stroke or shadow").map_err(|e| paste_scale::refused(&p, &e))?;
            check_path(&p, attrs)?;
        }
    }
    let changed = s.edit("Paste Attributes", |font| {
        t.edit_layer(font, |layer| {
            let color = is_full_color(layer);
            let mut parts = layer.parts_mut(t.side);
            let mut count = 0usize;
            if let Some(attrs) = &clip.path {
                let paths: BTreeSet<usize> = t.shapes.iter().copied().chain(t.points.iter().map(|&(i, _)| i)).collect();
                for i in paths {
                    let Some(path) = parts.path_mut(i) else { continue };
                    put(&mut path.info.attrs, attrs, color);
                    path.info.tidy();
                    count += 1;
                }
            }
            if let Some(node) = &clip.node {
                for &(i, k) in &t.points {
                    let Some(path) = parts.path_mut(i) else { continue };
                    // Only a node between two curves, or a line and a curve, can be super-smooth.
                    let super_smooth = node.super_smooth && (path.joint(k).is_some() || path.line_joint(k));
                    let Some(n) = path.nodes.get_mut(k).filter(|n| n.on_curve()) else { continue };
                    n.set_super_smooth(super_smooth);
                    n.smooth = node.smooth;
                    n.tangent = n.tangent && node.smooth;
                    if node.name.is_some() && n.info.name != node.name {
                        n.info.name.clone_from(&node.name);
                    }
                    count += 1;
                }
            }
            if count == 0 {
                return Err(p.bad(if clip.node.is_some() { "none of `points` is an on-curve node" } else { "none of the targets is a path" }));
            }
            Ok(count)
        })
    })?;
    let kind = if clip.node.is_some() { "node" } else { "path" };
    let mut out = json!({"glyph": t.glyph, "kind": kind, "changed": changed, "selection": t.to_json()});
    if let Some(scale) = &scale {
        scale.report(&mut out);
    }
    Ok(out)
}
