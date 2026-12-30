//! The line `preview.render` draws: its glyphs shaped with the features asked for, laid out as Edit View lays text out,
//! at a master, an instance or a location, in one colour or with each glyph's colour drawing, with its nodes on request.
//! [`request`] turns the arguments of the render tools (`ui.render`, the MCP tool `render`) into the command that draws
//! them.
//!
//! The previews' lines as data, for a front end that draws them itself (rows `preview.line`, `preview.location`,
//! `preview.editViewLine`):
//! - `preview.line`: where each glyph of the line stands at a master, an instance or a location, or the one glyph once
//!   per visible static instance; the outlines come from `font.glyphOutlines`.
//! - `preview.location`: the location a preview shows, from what it shows, the sliders' location and an axis sweep.
//!   The sliders and the sweep are view state, passed as parameters.
//! - `preview.editViewLine`: the line a viewer outside the window draws for a tab, as `preview.render` parameters.

pub use glyphcraft_engine_base::cmd::preview_line::*;

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use base64::Engine as _;
use glyphcraft_color::layers::kind;
use glyphcraft_fontinfo::target;
use glyphcraft_geom::{Affine, BezPath, Point};
use glyphcraft_model::{Font, Glyph, Layer, Master, NodeKind, Shape};
use glyphcraft_render::color::artwork::{self, Item as Art, Leaf};
use glyphcraft_render::color::composite_image;
use glyphcraft_render::{DEFAULT_EM_PIXELS, Image, MAX_PIXELS, RenderError, Style, render_path, span};
use glyphcraft_textlayout::shaping::Tag;
use glyphcraft_textlayout::{Direction, Item, Layout, Options, PreviewShaper, Shaping, Text, bidi, tag};
use serde_json::{Map, Value, json};

use super::edit_view_layout::chosen_master;
use super::preview::{MAX_RENDER_GLYPHS, MAX_RENDER_HEIGHT, MIN_RENDER_HEIGHT, preview_range};
use super::stroke::{CornerCache, OpenCorners, shown_outline};
use super::tab_previews::{Asks, from_showing_tab, leaves_out};
use super::text::no_tab;
use super::*;
use crate::color_drawing::{ColorArt, ColorFiles, Content, Held, Mode, PlacedColor, Sources, cell_color, cell_mode, content, raster};
use crate::interp_cache::view_master_id;
use crate::params::Params;
use crate::prelude::*;
use crate::preview_shapers::{PreviewPlace, text_shaper};
use crate::text_session::WritingDirection;

/// Most features one line is shaped with.
pub const MAX_FEATURES: usize = 256;
/// Image pixels per pixel of an SVG drawing, for the colour glyphs an SVG path cannot hold.
const SVG_IMAGE_SCALE: f64 = 2.0;
/// Most bytes of PNG an SVG drawing embeds; glyphs past it are left out with a warning.
const MAX_SVG_IMAGE_BYTES: usize = 8 << 20;

/// Most nodes a line shows; the ones after them are left out with a warning.
pub const MAX_SHOWN_NODES: usize = 50_000;
/// The colour of nodes, handles and their lines, and their sizes in pixels.
const NODE_COLOR: [u8; 4] = [0x1e, 0x88, 0xe5, 0xff];
const NODE_SIZE: f64 = 5.0;
const HANDLE_SIZE: f64 = 3.0;
const HANDLE_LINE: f64 = 1.0;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "preview.line",
            "Preview Line",
            [],
            None,
            "{target?: \"master\" | \"instance\" | \"location\" | \"all\" (default: \"instance\" with `instance`, \"location\" with `location`, else \"master\"), master?: id or name (with \"master\": the master drawn; with \"all\": the strip's edges; default the first), instance?: id|name|index (with \"instance\": a static instance), location?: {axis tag: internal value} (with \"location\": axes not named stand at the origin master), text?: string, glyphs?: [names] (at most 1000 glyphs together; \"all\" shows the first), masters?: [id | null] (with \"master\" and `glyphs`: the master each of them is shown in, null for that of the line; two glyphs of one master are kerned in it, others in that of the line; glyphs in another master are drawn as outlines), settings?: \"area\" | \"panel\" (default area: which preview of the tab fills in what is left out), features?: [tags], script?: tag, language?: tag, direction?: \"ltr\" | \"rtl\" (default: that of the line's first letter), bidi?: bool (default false: runs of both directions, as preview.render), size?: pixels (8 to 2048: the strip height, for `scale`), color?: bool, palette?: index from 0 (with color), dark?: bool (with color: a dark ground, so Master Color Dark and white text color)} the preview line as data, laid out as `preview.render` draws it: each glyph where it stands on one line, with the advances and the kerning of the master or the instance, shaped with the features asked for. While an Edit View tab shows, what is left out comes from it: the text (with its direction and features) without `text` and `glyphs`, and what its preview shows (preview.setInstance) without `target`, `master`, `instance` and `location`; without a tab, `text` or `glyphs` is required. \"all\" is the first glyph once for each static instance whose eye is on, side by side by its advance there. A glyph that cannot be interpolated is left out with a warning. Draw each glyph from `font.glyphOutlines` at the same place; with `color`, a glyph with a `key` draws as `font.glyphArtwork` gives it under that key, with the same master, palette and dark → {target, extent: [0, length] (font units; x runs from the line's left end in either direction), items: [{glyph, x, y?: above the baseline, left out on it, advance, source: the master id, the instance's name (`#index` when the name does not find it), or \"location\", key?: string | null (with `color`; null: drawn as an outline)}], instances: [{index, name, visible, chosen}] (every static instance; chosen: the one the line shows), location: {axis tag: internal value} | null (\"all\"), range: [lower, upper] (the strip's edges, from Preview Descender and Preview Ascender), direction, scale: pixels per font unit | null (with `size`), warnings}",
            has_doc,
            line_query
        ).on_showing_tab(leaves_out),
        cmd!(
            query "preview.location",
            "Previewed Location",
            [],
            None,
            "{shows?: \"master\" | \"instance\" | \"location\" | \"all\" (what the preview shows; default \"master\"), master?: id or name (the current master; default the first), instance?: id|name|index (with \"instance\": a static instance), sliders?: {axis tag: internal value} (the location the sliders set; read only with \"location\": axes not named stand at their origin), sweep?: {axis: tag, position: 0 to 1 (from the axis minimum to its maximum)} (an Animate Axis sweep under way)} the location a preview shows, which the views that follow it (Glyph Sources) read: its instance's, the sliders' with \"location\", else the current master's; the swept axis where the sweep is → {location: {axis tag: internal value}, values: [internal value per font axis]}",
            has_doc,
            previewed_location
        ),
        cmd!(
            query "preview.editViewLine",
            "Edit View Preview Line",
            [],
            None,
            "{tab?: id (the text session; default: the showing tab's, else \"1\"), master?: id or name (default: the one the tab draws in, else the first), features?: [tags] (default: the tab's active features; invalid tags are dropped, at most 256 kept), localized?: bool (Localized Forms is on; default: whether `script` or `language` is given), script?: tag, language?: tag (with `localized`; an invalid tag reads DFLT or dflt)} the line a viewer outside the window draws for the tab: its glyphs in text order (a placeholder's is the current glyph's; at most 1000), its direction, and whether Edit View draws the current glyph in color → {tab, shown: false while the tab has no glyph, line: {glyphs, master, features, script?, language?, direction, bidi?: true (the tab has lines of both directions on and is not top to bottom), color} (the parameters `preview.render` takes for it)}",
            has_doc,
            edit_view_line
        ).on_showing_tab(no_tab),
    ]
}

/// The nodes a line shows, in font units: each with its on-curve mark, and the handles' lines.
#[derive(Default)]
pub(super) struct Nodes {
    marks: Vec<(Point, bool)>,
    lines: Vec<(Point, Point)>,
}

impl Nodes {
    /// Adds the nodes of `layer`'s own paths, where the outline has them, moved by `at`. Answers whether they fit.
    pub fn add(&mut self, layer: &Layer, at: (f64, f64)) -> bool {
        for shape in &layer.shapes {
            let Shape::Path(path) = shape else { continue };
            let path = path.resolved();
            if self.marks.len().saturating_add(path.nodes.len()) > MAX_SHOWN_NODES {
                return false;
            }
            let place = |i: usize| path.nodes.get(i).map(|n| (Point::new(n.x + at.0, n.y + at.1), n.kind == NodeKind::OffCurve));
            let count = path.nodes.len();
            for i in 0..count {
                let Some((p, off)) = place(i) else { continue };
                self.marks.push((p, !off));
                let next = if i + 1 < count { Some(i + 1) } else { path.closed.then_some(0) };
                if let Some((q, next_off)) = next.and_then(place)
                    && off != next_off
                {
                    self.lines.push((p, q));
                }
            }
        }
        true
    }

    pub fn is_empty(&self) -> bool {
        self.marks.is_empty()
    }

    /// The marks and lines as one filled outline in pixels.
    fn path(&self, to_pixels: Affine) -> BezPath {
        let mut out = BezPath::new();
        let mut quad = |corners: [(f64, f64); 4]| {
            if corners.iter().any(|(x, y)| !(x.is_finite() && y.is_finite())) {
                return;
            }
            let [a, b, c, d] = corners;
            out.move_to(a);
            out.line_to(b);
            out.line_to(c);
            out.line_to(d);
            out.close_path();
        };
        for (a, b) in &self.lines {
            let (a, b) = (to_pixels * *a, to_pixels * *b);
            let d = b - a;
            let length = d.hypot();
            if length > 0.0 && length.is_finite() {
                let n = (-d.y / length * HANDLE_LINE / 2.0, d.x / length * HANDLE_LINE / 2.0);
                quad([(a.x + n.0, a.y + n.1), (b.x + n.0, b.y + n.1), (b.x - n.0, b.y - n.1), (a.x - n.0, a.y - n.1)]);
            }
        }
        for (p, on) in &self.marks {
            let p = to_pixels * *p;
            let r = if *on { NODE_SIZE } else { HANDLE_SIZE } / 2.0;
            // The lines' winding, so an overlap stays filled.
            quad([(p.x - r, p.y - r), (p.x - r, p.y + r), (p.x + r, p.y + r), (p.x + r, p.y - r)]);
        }
        out
    }

    /// Draws the nodes over `image`.
    pub fn draw_over(&self, image: &mut Image, to_pixels: Affine) -> std::result::Result<(), RenderError> {
        if self.is_empty() {
            return Ok(());
        }
        // Marks and lines apart: a line crossing a mark the other way round must not cut it out.
        for part in [Nodes { marks: Vec::new(), lines: self.lines.clone() }, Nodes { marks: self.marks.clone(), lines: Vec::new() }] {
            let style = Style { ink: NODE_COLOR, background: [0; 4], anti_alias: true };
            let over = render_path(&part.path(to_pixels), Affine::IDENTITY, image.width, image.height, &style)?;
            composite_image(image, &over, 0, 0);
        }
        Ok(())
    }

    /// The nodes as SVG elements.
    pub fn svg(&self, to_pixels: Affine) -> String {
        if self.is_empty() {
            return String::new();
        }
        let [r, g, b, _] = NODE_COLOR;
        let lines = Nodes { marks: Vec::new(), lines: self.lines.clone() }.path(to_pixels).to_svg();
        let marks = Nodes { marks: self.marks.clone(), lines: Vec::new() }.path(to_pixels).to_svg();
        format!("<g fill=\"#{r:02x}{g:02x}{b:02x}\"><path d=\"{lines}\"/><path d=\"{marks}\"/></g>")
    }
}

/// A line ready to draw, in font units: the baseline at y = 0, from x = 0 to `length`.
pub(super) struct Line {
    /// The glyphs drawn, in text order, as shaped.
    pub glyphs: Vec<String>,
    /// The master each of `glyphs` is shown in, where that isn't the line's.
    pub masters: Vec<Option<String>>,
    /// Each glyph of `glyphs`: its origin's x on the line and y above the baseline, and its advance (0 for the extra glyphs
    /// shaping made of an item).
    pub advances: Vec<(f64, f64, f64)>,
    /// The glyphs drawn in the text colour.
    pub ink: BezPath,
    pub colors: Vec<PlacedColor>,
    /// Each glyph of `glyphs`: its colour drawing, when it has one.
    pub arts: Vec<Option<Arc<ColorArt>>>,
    pub length: f64,
    pub nodes: Nodes,
    /// The strip's lower and upper edge.
    pub range: (f64, f64),
    /// The master's descender and ascender.
    pub span: (f64, f64),
    pub units_per_em: f64,
    pub direction: Direction,
    /// The master drawn (an instance's is its view's), and the reply's `instance`.
    pub master: String,
    pub label: Value,
    /// The font the glyphs are drawn from: the document's, or the instance's view.
    pub view: Arc<Font>,
    /// Each glyph drawn with the layer it was drawn from, where it stands, and the layer's identity for reporter
    /// drawings; filled only when the render draws reporters.
    pub placed: Vec<Placed>,
}

/// A glyph drawn at a place in the line.
pub(super) struct Placed {
    pub glyph: Arc<Glyph>,
    pub layer: Layer,
    pub at: (f64, f64),
    /// Tells this layer from the same layer id at another place (master, instance, location).
    pub label: String,
}

/// How the line is shaped.
pub(super) struct Features {
    pub(super) active: Vec<Tag>,
    pub(super) localized: Option<(Tag, Tag)>,
}

fn tag_of(p: &Params, key: &str, text: &str) -> Result<Tag> {
    tag(text).ok_or_else(|| {
        p.bad(format!("`{key}`: a tag is one to four printable ASCII characters, got \"{}\"", text.chars().take(16).collect::<String>()))
    })
}

/// The preview shaper at `place` for `asked`, with a warning for each feature the font lacks; `None`, with a warning,
/// when the preview font cannot be built.
pub(super) fn shaper_for(s: &mut Session, place: &PreviewPlace, asked: &Features, warnings: &mut Vec<String>) -> Result<Option<Arc<PreviewShaper>>> {
    Ok(match text_shaper(s, place)? {
        Ok(made) => {
            if let Some(why) = made.wrong {
                warnings.push(format!("the features are applied as far as the code is right: {why}"));
            }
            let made = made.shaper;
            let missing: Vec<String> =
                asked.active.iter().filter(|t| !made.features().contains(t)).map(|t| t.to_string().trim_end().to_string()).collect();
            if !missing.is_empty() {
                warnings.push(format!(
                    "the font has no substitution feature {}",
                    missing.iter().map(|t| format!("`{t}`")).collect::<Vec<_>>().join(", ")
                ));
            }
            Some(made)
        }
        Err(why) => {
            warnings.push(format!("the features are not applied: {why}"));
            None
        }
    })
}

/// `features`, `script` and `language`; `None` without any: the line is not shaped.
pub(super) fn features(p: &Params) -> Result<Option<Features>> {
    let asked = p.opt_strings("features")?.unwrap_or_default();
    if asked.len() > MAX_FEATURES {
        return Err(p.bad(format!("`features` holds at most {MAX_FEATURES} tags")));
    }
    let active = asked.into_iter().map(|t| tag_of(p, "features", t)).collect::<Result<Vec<_>>>()?;
    let script = p.opt_str("script")?.map(|t| tag_of(p, "script", t)).transpose()?;
    let language = p.opt_str("language")?.map(|t| tag_of(p, "language", t)).transpose()?;
    let localized = (script.is_some() || language.is_some()).then(|| (script.unwrap_or(Tag::new(b"DFLT")), language.unwrap_or(Tag::new(b"dflt"))));
    Ok((!active.is_empty() || localized.is_some()).then_some(Features { active, localized }))
}

/// The items `glyphs` and then `text` name. A character no glyph has is skipped with a warning.
fn items(p: &Params, font: &Font, warnings: &mut Vec<String>) -> Result<Vec<Item>> {
    let too_many = || p.bad(format!("at most {MAX_RENDER_GLYPHS} glyphs can be drawn"));
    let names = p.opt_strings("glyphs")?.unwrap_or_default();
    let text = p.opt_str("text")?.unwrap_or_default();
    if names.len() > MAX_RENDER_GLYPHS || text.chars().count().saturating_add(names.len()) > MAX_RENDER_GLYPHS {
        return Err(too_many());
    }
    let mut out = Vec::new();
    for name in names {
        if font.glyph(name).is_none() {
            return Err(p.bad(format!("there is no glyph `{name}`")));
        }
        out.push(Item::glyph(name));
    }
    if !text.is_empty() {
        let map = font.encoded_glyphs();
        for ch in text.chars().filter(|c| !c.is_control()) {
            match map.get(&u32::from(ch)) {
                Some(g) => out.push(Item::Glyph { name: Arc::from(g.name.as_str()), typed: Some(ch) }),
                None => warnings.push(format!("no glyph has the character U+{:04X}", u32::from(ch))),
            }
        }
    }
    if out.is_empty() {
        return Err(p.bad("give `glyphs` or `text` with something to draw"));
    }
    Ok(out)
}

/// The masters `masters` names for the first items of the line, those of `glyphs`.
fn masters(p: &Params, font: &Font) -> Result<Vec<Option<String>>> {
    let count = p.opt_strings("glyphs")?.map_or(0, |names| names.len());
    let list = match p.get("masters") {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(Value::Array(list)) if list.len() == count => list,
        Some(_) => return Err(p.bad("`masters` must hold a master id or null for each of `glyphs`")),
    };
    let known = |id: &Value| match id {
        Value::Null => Ok(None),
        id => {
            let known = id.as_str().filter(|id| font.master(id).is_ok());
            known.map(|id| Some(id.to_owned())).ok_or_else(|| p.bad("`masters` must hold a master id or null for each of `glyphs`"))
        }
    };
    list.iter().map(known).collect()
}

/// `direction`, else the direction of the first letter of the line.
pub(super) fn direction(p: &Params, font: &Font, items: &[Item]) -> Result<Direction> {
    match p.opt_str("direction")? {
        Some("ltr") => return Ok(Direction::Ltr),
        Some("rtl") => return Ok(Direction::Rtl),
        Some(other) => return Err(p.bad(format!("`direction` must be 'ltr' or 'rtl', got '{other}'"))),
        None => {}
    }
    let letter = items
        .iter()
        .filter_map(|i| match i {
            Item::Glyph { name, typed } => typed.or_else(|| font.glyph(name)?.unicodes.iter().find_map(|u| char::from_u32(*u))),
            _ => None,
        })
        .find(|c| bidi::is_strong_rtl(*c) || c.is_alphabetic());
    Ok(if letter.is_some_and(bidi::is_strong_rtl) { Direction::Rtl } else { Direction::Ltr })
}

/// `location` as internal coordinates: the axes it does not name stand where the origin master does.
fn location(p: &Params, font: &Font) -> Result<Option<Vec<f64>>> {
    let map = match p.get("location") {
        None => return Ok(None),
        Some(Value::Object(map)) => map,
        Some(_) => return Err(p.bad("`location` must be an object of axis tags and values")),
    };
    if let Some(tag) = map.keys().find(|t| !font.axes.iter().any(|a| a.tag == **t)) {
        return Err(p.bad(format!("`location`: the font has no axis `{}`", tag.chars().take(16).collect::<String>())));
    }
    let origin = glyphcraft_model::axes::origin(font).ok_or_else(|| p.bad("the font has no master"))?;
    let at = |(i, axis): (usize, &glyphcraft_model::Axis)| match map.get(&axis.tag) {
        None => Ok(origin.location.design(&font.axes, i)),
        Some(v) => v.as_f64().filter(|v| v.is_finite()).ok_or_else(|| p.bad(format!("`location`: `{}` must be a number", axis.tag))),
    };
    font.axes.iter().enumerate().map(at).collect::<Result<Vec<f64>>>().map(Some)
}

/// `instance`, `location`, `layer` or `master`: one of them at most.
pub(super) fn place(p: &Params, font: &Font) -> Result<Place> {
    let named_instance = p.get("instance").filter(|v| v.as_str() != Some("master"));
    let given = [named_instance.is_some(), p.get("location").is_some(), p.get("master").is_some()];
    if given.iter().filter(|g| **g).count() > 1 {
        return Err(p.bad("give one of `instance`, `location` and `master`, not several"));
    }
    if let Some(raw) = named_instance {
        let r = target::parse(raw).map_err(|e| p.bad(e.to_string()))?;
        return Ok(Place::Instance(target::instance(font, &r).map_err(|e| p.bad(e.to_string()))?));
    }
    if let Some(location) = location(p, font)? {
        return Ok(Place::Location(location));
    }
    let master = match p.opt_str("master")? {
        Some(m) => font
            .masters
            .iter()
            .find(|x| x.id == m)
            .or_else(|| font.masters.iter().find(|x| x.name == m))
            .ok_or_else(|| p.bad(format!("no master has the id or name `{m}`")))?,
        None => font.masters.first().ok_or_else(|| p.bad("the font has no master"))?,
    };
    Ok(Place::Master(master.id.clone()))
}

/// The id of `glyph`'s layer named by its id or its name.
fn layer_id(p: &Params, font: &Font, glyph: &str, layer: &str) -> Result<String> {
    let g = font.glyph(glyph).ok_or_else(|| p.bad(format!("there is no glyph `{glyph}`")))?;
    let found = g.layers.iter().find(|l| l.id == layer).or_else(|| g.layers.iter().find(|l| l.info.name.as_deref() == Some(layer)));
    found.map(|l| l.id.clone()).ok_or_else(|| p.bad(format!("glyph `{glyph}` has no layer `{layer}`")))
}

/// `layers` and `layer`: the layer ids some glyphs are drawn in. `layer` is of the one glyph of `items`.
fn layers(p: &Params, font: &Font, items: &[Item], place: &Place) -> Result<BTreeMap<String, String>> {
    let mut out = BTreeMap::new();
    match p.get("layers") {
        None => {}
        Some(Value::Object(map)) if map.len() <= MAX_RENDER_GLYPHS => {
            for (glyph, layer) in map {
                let layer = layer.as_str().ok_or_else(|| p.bad("`layers` must be an object of glyph names and layer ids or names"))?;
                out.insert(glyph.clone(), layer_id(p, font, glyph, layer)?);
            }
        }
        Some(_) => return Err(p.bad(format!("`layers` must be an object of at most {MAX_RENDER_GLYPHS} glyph names and layer ids or names"))),
    }
    if let Some(layer) = p.opt_str("layer")? {
        let [Item::Glyph { name, .. }] = items else { return Err(p.bad("`layer` needs exactly one glyph")) };
        out.insert(name.to_string(), layer_id(p, font, name, layer)?);
    }
    if !out.is_empty() && !matches!(place, Place::Master(_)) {
        return Err(p.bad("`layer` and `layers` draw at a master: give no `instance` and no `location`"));
    }
    Ok(out)
}

/// The font `place` draws from, holding at least `names`, and the master to draw in; with the glyphs' colour layers.
pub(super) fn view_at(s: &mut Session, p: &Params, place: &Place, names: &[String], color: bool) -> Result<(Arc<Font>, String)> {
    let view = match place {
        Place::Master(m) => return Ok((Arc::clone(&s.doc()?.font), m.clone())),
        Place::Instance(i) if color => s.instance_color_view(*i, names),
        Place::Instance(i) => s.instance_view(*i, names),
        Place::Location(at) if color => s.location_color_view(at, names),
        Place::Location(at) => s.location_view(at, names),
    }
    .map_err(|e| e.refusing(|why| p.bad(why)))?;
    let master = view.masters.first().map(|m| m.id.clone()).ok_or_else(|| p.bad("the font has no master"))?;
    Ok((view, master))
}

/// `palette`, which the font must have when colour is drawn.
pub(super) fn palette(p: &Params, font: &Font, master: &str, color: bool) -> Result<usize> {
    let Some(v) = p.get("palette") else { return Ok(0) };
    let index = v.as_u64().and_then(|i| usize::try_from(i).ok()).ok_or_else(|| p.bad("`palette` must be a palette index from 0"))?;
    if !color {
        return Err(p.bad("`palette` needs `color`"));
    }
    let has = index == 0 || glyphcraft_color::palette::read(font, Some(master)).is_ok_and(|all| all.palette(index).is_some());
    if has { Ok(index) } else { Err(p.bad(format!("the font has no palette {index}"))) }
}

/// Text holding `items`.
pub(super) fn text_of(p: &Params, items: Vec<Item>) -> Result<Text> {
    let mut text = Text::new();
    text.replace(0..0, items).map_err(|e| p.bad(e.to_string()))?;
    Ok(text)
}

/// The glyphs `layout` draws, in text order.
fn drawn(layout: &Layout) -> impl Iterator<Item = (&Arc<str>, f64, f64, usize)> {
    layout.placed.iter().enumerate().flat_map(|(i, p)| {
        let first = p.glyph.as_ref().map(|g| (g, p.x, p.y, i));
        first.into_iter().chain(p.extra.iter().map(move |(g, x, y)| (g, *x, *y, i)))
    })
}

/// `layer` of `name` as it is filled: strokes expanded, masks applied, open corners closed.
pub(super) fn filled(font: &Font, corners: &OpenCorners, cache: &CornerCache, name: &str, layer: &Layer) -> BezPath {
    corners.fill(font, name, layer, cache).unwrap_or_else(|_| {
        let outline = font.glyph(name).and_then(|g| shown_outline(font, g, &layer.master).ok()).unwrap_or_default();
        corners.filled(&layer.master, name, &outline).unwrap_or(outline)
    })
}

/// The line the parameters ask for. `invert` draws Master Colors for a dark ground.
pub(super) fn line(s: &mut Session, p: &Params, invert: bool, want_placed: bool, warnings: &mut Vec<String>) -> Result<Line> {
    let font = Arc::clone(&s.doc()?.font);
    let mut items = items(p, &font, warnings)?;
    let mut place = place(p, &font)?;
    let color = p.bool_or("color", false)?;
    let direction = direction(p, &font, &items)?;
    let bidi = p.bool_or("bidi", false)?;
    let asked = features(p)?;
    let first = font.masters.first().map(|m| m.id.clone()).ok_or_else(|| p.bad("the font has no master"))?;

    let own_layers = layers(p, &font, &items, &place)?;
    let mut own_masters = if matches!(place, Place::Master(_)) { masters(p, &font)? } else { Vec::new() };
    if p.get("layer").is_some()
        && p.get("master").is_none()
        && let [Item::Glyph { name, .. }] = items.as_slice()
    {
        // The layer's own master, whose metrics it has.
        let layer = own_layers.get(&**name).and_then(|id| font.glyph(name)?.layers.iter().find(|l| l.id == *id));
        if let Some(layer) = layer.filter(|l| font.masters.iter().any(|m| m.id == l.master)) {
            place = Place::Master(layer.master.clone());
        }
    }
    // A location is shaped as the first master is: the preview font's substitutions are a master's.
    let shaped_at = match &place {
        Place::Master(m) => PreviewPlace::Master(m.clone()),
        Place::Instance(i) => PreviewPlace::Instance(*i),
        Place::Location(_) => PreviewPlace::Master(first.clone()),
    };
    let shown_nodes = p.bool_or("showNodes", false)?;
    let home = match &place {
        Place::Master(m) => m.clone(),
        Place::Instance(_) | Place::Location(_) => first.clone(),
    };
    let palette = palette(p, &font, &home, color)?;
    let shaper_of = match &asked {
        Some(f) => shaper_for(s, &shaped_at, f, warnings)?,
        None => None,
    };
    let shaping = match (&shaper_of, &asked) {
        (Some(shaper), Some(f)) => Some(Shaping { shaper, active: &f.active, localized: f.localized }),
        _ => None,
    };

    // The glyphs the instance is interpolated for: the text's own and the ones they shape to.
    let wanted = |items: &[Item]| -> Result<Vec<String>> {
        let text = text_of(p, items.to_vec())?;
        let plain = Options {
            direction,
            bidi,
            kerning: glyphcraft_textlayout::KerningMode::None,
            single_line: true,
            shaping,
            cursive: true,
            ..Options::default()
        };
        let layout = glyphcraft_textlayout::layout(&font, &first, &text, &plain).map_err(|e| p.bad(e.to_string()))?;
        let mut seen = std::collections::HashSet::new();
        let typed = items.iter().filter_map(|i| if let Item::Glyph { name, .. } = i { Some(name) } else { None });
        Ok(typed.chain(drawn(&layout).map(|(name, ..)| name)).filter(|n| seen.insert((*n).clone())).map(|n| n.to_string()).collect())
    };
    let names = if matches!(place, Place::Master(_)) { Vec::new() } else { wanted(&items)? };
    let (view, master) = view_at(s, p, &place, &names, color)?;
    let label = match &place {
        Place::Master(_) => json!("master"),
        Place::Instance(i) => json!(font.instances.get(*i).map(target::instance_name).unwrap_or_default()),
        Place::Location(_) => Value::Null,
    };
    let mut shown_in = own_masters.drain(..);
    let mut masters = BTreeMap::new();
    let mut kept = 0usize;
    items.retain(|item| {
        let own = shown_in.next().flatten();
        let Item::Glyph { name, .. } = item else {
            kept = kept.saturating_add(1);
            return true;
        };
        let layer = view.glyph(name).and_then(|g| g.layer(own.as_deref().unwrap_or(&master)));
        let has = own_layers.contains_key(&**name) || layer.is_some();
        if has {
            if let Some(own) = own {
                masters.insert(kept, own);
            }
            kept = kept.saturating_add(1);
        }
        if !has {
            warnings.push(match place {
                Place::Instance(_) => format!("`{name}` cannot be interpolated at the instance and is left out"),
                Place::Location(_) => format!("`{name}` cannot be interpolated at the location and is left out"),
                Place::Master(_) => format!("`{name}` has no layer in the master and is left out"),
            });
        }
        has
    });
    let index = match place {
        Place::Master(_) => Some(s.kern_index()?),
        Place::Instance(_) | Place::Location(_) => None,
    };
    let text = text_of(p, items)?;
    let options = Options {
        direction,
        bidi,
        single_line: true,
        index: index.as_deref(),
        layers: Some(&own_layers),
        masters: Some(&masters),
        shaping,
        cursive: true,
        ..Options::default()
    };
    let layout = glyphcraft_textlayout::layout(&view, &master, &text, &options).map_err(|e| p.bad(e.to_string()))?;
    if let Some(error) = &layout.shaping_error {
        warnings.push(error.clone());
    }
    let length = layout.lines.first().map_or(0.0, |l| l.length);
    let length = if length.is_finite() { length.max(0.0) } else { 0.0 };
    let shift = if direction == Direction::Rtl { length } else { 0.0 };

    // A layered font draws its own masters whatever the instance; colour layers are the view's.
    let mode = color.then(|| match cell_mode(&font, &home, invert) {
        layered @ Mode::Layered { .. } => (Arc::clone(&font), layered),
        Mode::Layers { kind, .. } => (Arc::clone(&view), Mode::Layers { master: master.clone(), kind }),
    });
    let assets: Arc<dyn glyphcraft_color::AssetStore> = s.files_seen();
    let mut files = ColorFiles::default();
    let (mut held, mut crowded) = (Held::default(), false);
    let text_color = if invert { [1.0; 4] } else { crate::color_drawing::TEXT };
    let corners = OpenCorners::of(&view);
    let cache = s.corner_cache.clone();
    let mut found: HashMap<(&str, &str), (Option<Arc<ColorArt>>, BezPath)> = HashMap::new();
    let mut out = Line {
        glyphs: Vec::new(),
        masters: Vec::new(),
        advances: Vec::new(),
        ink: BezPath::new(),
        colors: Vec::new(),
        arts: Vec::new(),
        nodes: Nodes::default(),
        length,
        span: span(&view, view.master(&master).map_err(|e| p.bad(e.to_string()))?),
        units_per_em: f64::from(view.units_per_em).max(1.0),
        range: preview_range(&view, view.master(&master).map_err(|e| p.bad(e.to_string()))?),
        direction,
        master: master.clone(),
        label,
        view: Arc::clone(&view),
        placed: Vec::new(),
    };
    let place_key = format!("{place:?}");
    let mut left_out = false;
    let mut last_item = None;
    for (name, x, y, item) in drawn(&layout) {
        let Some(glyph) = view.glyph(name) else { continue };
        let own = masters.get(&item).or_else(|| own_layers.get(&**name)).and_then(|id| glyph.layers.iter().find(|l| l.id == *id));
        let Some(layer) = own.or_else(|| glyph.layer(&master)) else { continue };
        if out.glyphs.len() >= MAX_RENDER_GLYPHS {
            warnings.push(format!("only the first {MAX_RENDER_GLYPHS} glyphs are drawn"));
            break;
        }
        out.glyphs.push(name.to_string());
        out.masters.push(masters.get(&item).cloned());
        let first_of_item = last_item != Some(item);
        last_item = Some(item);
        let advance = if first_of_item { layout.placed.get(item).map_or(0.0, |placed| placed.advance) } else { 0.0 };
        out.advances.push((x + shift, y, if advance.is_finite() { advance } else { 0.0 }));
        let (art, outline) = found.entry((&**name, layer.id.as_str())).or_insert_with(|| {
            let art = mode.as_ref().and_then(|(source, mode)| {
                let mut src = Sources { assets: assets.as_ref(), files: &mut files, text: text_color, palette };
                match own {
                    // A colour layer asked for by name is drawn itself; another layer in the ink.
                    Some(layer) => {
                        let mode = Mode::Layers { master: master.clone(), kind: kind(layer)? };
                        content(&view, glyph, &mode, Some(layer), &mut src).filter(|c| !c.is_empty()).map(|c| Arc::new(ColorArt::new(c)))
                    }
                    None => cell_color(source, source.glyph(name)?, mode, &mut src),
                }
            });
            let art = art.filter(|art| {
                let fits = held.take(&art.content);
                crowded |= !fits;
                fits
            });
            let outline = if art.is_some() { BezPath::new() } else { filled(&view, &corners, &cache, name, layer) };
            (art, outline)
        });
        if want_placed {
            out.placed.push(Placed {
                glyph: Arc::clone(glyph),
                layer: layer.clone(),
                at: (x + shift, y),
                label: format!("{}|{place_key}", layer.id),
            });
        }
        if shown_nodes && !left_out {
            left_out = !out.nodes.add(layer, (x + shift, y));
        }
        out.arts.push(art.clone());
        match art {
            Some(art) => out.colors.push(PlacedColor { at: [x + shift, y], art: Arc::clone(art) }),
            None => {
                let mut moved = outline.clone();
                moved.apply_affine(Affine::translate((x + shift, y)));
                out.ink.extend(moved.elements().iter().copied());
            }
        }
    }
    if left_out {
        warnings.push(format!("only the first {MAX_SHOWN_NODES} nodes are shown"));
    }
    if crowded {
        warnings.push("some color glyphs are drawn as outlines: the line's images are too large together".to_string());
    }
    Ok(out)
}

/// The arguments the render tools take and hand on as they are.
const REQUEST_KEYS: &[&str] = &[
    "reporters",
    "glyphs",
    "text",
    "master",
    "layer",
    "layers",
    "instance",
    "location",
    "features",
    "script",
    "language",
    "direction",
    "color",
    "palette",
    "showNodes",
    "invert",
    "scale",
];

/// The arguments of the render tools, in the order their help gives them.
pub const RENDER_KEYS: &[&str] = &[
    "glyphs",
    "text",
    "master",
    "layer",
    "layers",
    "instance",
    "location",
    "features",
    "script",
    "language",
    "direction",
    "color",
    "palette",
    "showNodes",
    "invert",
    "compare",
    "size",
    "scale",
];

/// The command that draws what the render tools' arguments ask for, and its parameters: `preview.compare` with
/// `compare`, else `preview.render`. `size` is pixels per em here.
pub fn request(args: &Map<String, Value>) -> (&'static str, Value) {
    let given = |key: &str| args.get(key).filter(|v| !v.is_null());
    let mut params: Map<String, Value> = REQUEST_KEYS.iter().filter_map(|k| given(k).map(|v| ((*k).to_string(), v.clone()))).collect();
    match given("size") {
        Some(size) if given("scale").is_none() => {
            params.insert("perEm".into(), size.clone());
        }
        None if given("scale").is_none() => {
            params.insert("perEm".into(), json!(DEFAULT_EM_PIXELS));
        }
        _ => {}
    }
    match given("compare") {
        None => ("preview.render", Value::Object(params)),
        Some(Value::Object(compare)) => {
            params.extend(compare.iter().filter(|(k, _)| matches!(k.as_str(), "revision" | "steps")).map(|(k, v)| (k.clone(), v.clone())));
            ("preview.compare", Value::Object(params))
        }
        // The command says what `revision` must be.
        Some(other) => {
            params.insert("revision".into(), other.clone());
            ("preview.compare", Value::Object(params))
        }
    }
}

/// A line as pixels: `ink` filled on the ground and each colour drawing laid over it. `to_pixels` maps the line's font
/// units to pixels. A colour drawing past its work budget is filled in the ink.
pub fn line_picture(
    ink: &BezPath,
    colors: &[PlacedColor],
    to_pixels: Affine,
    width: u32,
    height: u32,
    style: &Style,
) -> std::result::Result<Image, RenderError> {
    let mut image = render_path(ink, to_pixels, width, height, style)?;
    raster::draw_over(&mut image, colors, to_pixels, style.ink.map(|c| f32::from(c) / 255.0));
    Ok(image)
}

fn hex(c: [f32; 4]) -> String {
    let [r, g, b, _] = c.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// The colour glyphs of a line as SVG elements: flat fills as paths, every other drawing as an image.
pub(super) fn svg_colors(colors: &[PlacedColor], to_pixels: Affine, width: u32, height: u32, ink: [f32; 4], warnings: &mut Vec<String>) -> String {
    let mut out = String::new();
    let mut bytes = 0usize;
    let mut left_out = 0usize;
    for placed in colors {
        let place = to_pixels * Affine::translate((placed.at[0], placed.at[1]));
        if let Content::Items(items) = &placed.art.content
            && let Some(paths) = flat(items, place)
        {
            out.push_str(&paths);
            continue;
        }
        let Some(image) = svg_image(placed, to_pixels, width, height, ink) else { continue };
        if bytes.saturating_add(image.len()) > MAX_SVG_IMAGE_BYTES {
            left_out += 1;
            continue;
        }
        bytes += image.len();
        out.push_str(&image);
    }
    if left_out > 0 {
        warnings.push(format!(
            "{left_out} {glyphs} too large together; draw fewer glyphs, a smaller size or a PNG",
            glyphs = glyphcraft_model::noun(
                left_out,
                "color glyph is left out of the SVG: the images are",
                "color glyphs are left out of the SVG: their images are"
            )
        ));
    }
    out
}

/// Items that are all one outline in one colour, as SVG paths.
fn flat(items: &[Art], place: Affine) -> Option<String> {
    let mut out = String::new();
    for item in items {
        let Art::Fill(d) = item else { return None };
        let ([clip], Leaf::Solid(c)) = (d.clips.as_slice(), &d.leaf) else { return None };
        let [.., alpha] = *c;
        out.push_str(&format!("<path d=\"{}\" fill=\"{}\" fill-opacity=\"{}\"/>", (place * clip.clone()).to_svg(), hex(*c), alpha.clamp(0.0, 1.0)));
    }
    Some(out)
}

/// One colour drawing as an embedded PNG where it falls on the picture; `None` outside it.
fn svg_image(placed: &PlacedColor, to_pixels: Affine, width: u32, height: u32, ink: [f32; 4]) -> Option<String> {
    let place = to_pixels * Affine::translate((placed.at[0], placed.at[1]));
    let b = match &placed.art.content {
        Content::Items(items) => place.transform_rect_bbox(artwork::bounds(items)?),
        Content::Bitmap { bitmap, place: own } => {
            (place * *own).transform_rect_bbox(glyphcraft_geom::Rect::new(0.0, 0.0, f64::from(bitmap.image.width), f64::from(bitmap.image.height)))
        }
    };
    let (x0, y0) = (b.x0.max(0.0).floor(), b.y0.max(0.0).floor());
    let (x1, y1) = (b.x1.min(f64::from(width)).ceil(), b.y1.min(f64::from(height)).ceil());
    let (w, h) = ((x1 - x0) * SVG_IMAGE_SCALE, (y1 - y0) * SVG_IMAGE_SCALE);
    if !(w >= 1.0 && h >= 1.0 && w * h <= MAX_PIXELS as f64) {
        return None;
    }
    let (pw, ph) = (w as u32, h as u32);
    let mut image = Image::from_rgba_premultiplied(pw, ph, vec![0; (pw as usize).checked_mul(ph as usize)?.checked_mul(4)?]).ok()?;
    let to_image = Affine::scale(SVG_IMAGE_SCALE) * Affine::translate((-x0, -y0)) * to_pixels;
    raster::draw_over(&mut image, std::slice::from_ref(placed), to_image, ink);
    let png = base64::engine::general_purpose::STANDARD.encode(image.png().ok()?);
    Some(format!("<image x=\"{x0}\" y=\"{y0}\" width=\"{}\" height=\"{}\" href=\"data:image/png;base64,{png}\"/>", x1 - x0, y1 - y0))
}

/// What a preview shows: `target` of `preview.line`, `shows` of `preview.location`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shows {
    Master,
    Instance,
    Location,
    All,
}

impl Shows {
    fn name(self) -> &'static str {
        match self {
            Shows::Master => "master",
            Shows::Instance => "instance",
            Shows::Location => "location",
            Shows::All => "all",
        }
    }
}

fn shows_of(p: &Params, key: &str) -> Result<Option<Shows>> {
    Ok(match p.opt_str(key)? {
        None => None,
        Some("master") => Some(Shows::Master),
        Some("instance") => Some(Shows::Instance),
        Some("location") => Some(Shows::Location),
        Some("all") => Some(Shows::All),
        Some(other) => {
            let other: String = other.chars().take(16).collect();
            return Err(p.bad(format!("`{key}` must be \"master\", \"instance\", \"location\" or \"all\", got \"{other}\"")));
        }
    })
}

/// Whether the instance at `index` is a static instance, not a variable font setting.
pub(super) fn is_static(font: &Font, index: usize) -> bool {
    font.instances.get(index).is_some_and(|i| i.kind.as_deref() != Some("variable"))
}

/// How a preview names the instance at `index`: its name when that finds it, else `#index`.
pub fn instance_key(font: &Font, index: usize) -> String {
    match font.instances.get(index).map(target::instance_name) {
        Some(name) if !name.is_empty() && font.instances.iter().position(|i| target::instance_name(i) == name) == Some(index) => name.to_string(),
        _ => format!("#{index}"),
    }
}

/// The static instance `instance` names, which goes only with an instance target and is required by it.
fn static_instance(p: &Params, font: &Font, shows: Shows) -> Result<Option<usize>> {
    let Some(raw) = p.get("instance") else {
        return if shows == Shows::Instance { Err(p.bad("`instance` is required to show an instance")) } else { Ok(None) };
    };
    if shows != Shows::Instance {
        return Err(p.bad(format!("`instance` goes with \"instance\", not \"{}\"", shows.name())));
    }
    let index = target::parse(raw).and_then(|r| target::instance(font, &r)).map_err(|e| p.bad(format!("`instance`: {e}")))?;
    if !is_static(font, index) {
        return Err(p.bad(format!("instance {index} is a variable font setting, not a static instance")));
    }
    Ok(Some(index))
}

/// The master `master` names by id or name, else the first.
fn master_of<'f>(p: &Params, font: &'f Font) -> Result<&'f Master> {
    match p.opt_str("master")? {
        Some(m) => font
            .masters
            .iter()
            .find(|x| x.id == m)
            .or_else(|| font.masters.iter().find(|x| x.name == m))
            .ok_or_else(|| p.bad(format!("no master has the id or name `{}`", m.chars().take(64).collect::<String>()))),
        None => font.masters.first().ok_or_else(|| p.bad("the font has no master")),
    }
}

/// `values` (internal coordinates, one per font axis) by axis tag.
pub(super) fn location_object(font: &Font, values: &[f64]) -> Value {
    let map: Map<String, Value> =
        font.axes.iter().enumerate().map(|(i, axis)| (axis.tag.clone(), json!(glyphcraft_model::axes::design_value(values, i)))).collect();
    Value::Object(map)
}

/// The instance pop-up: every static instance, its eye, and whether the line shows it.
fn instance_entries(font: &Font, chosen: Option<usize>) -> Vec<Value> {
    (0..font.instances.len())
        .filter(|i| is_static(font, *i))
        .map(|i| {
            json!({
                "index": i,
                "name": instance_key(font, i),
                "visible": font.instances.get(i).is_some_and(|x| x.visible),
                "chosen": chosen == Some(i),
            })
        })
        .collect()
}

/// Pixels per font unit that fit the strip `range` into `size` pixels of height; `None` without `size`.
fn scale_of(p: &Params, range: (f64, f64)) -> Result<Option<f64>> {
    let Some(size) = p.opt_f64("size")? else { return Ok(None) };
    if !(MIN_RENDER_HEIGHT..=MAX_RENDER_HEIGHT).contains(&size) {
        return Err(p.bad(format!("`size` must be from {MIN_RENDER_HEIGHT} to {MAX_RENDER_HEIGHT} pixels")));
    }
    let height = range.1 - range.0;
    Ok((height.is_finite() && height > 0.0).then_some(size / height))
}

/// `color` and `dark` of `preview.line`.
fn color_of(p: &Params) -> Result<(bool, bool)> {
    let color = p.bool_or("color", false)?;
    let dark = p.bool_or("dark", false)?;
    if dark && !color {
        return Err(p.bad("`dark` needs `color`"));
    }
    Ok((color, dark))
}

/// The keys `font.glyphArtwork` gives the drawings of a line's glyphs, each worked out once.
#[derive(Default)]
struct Keys(HashMap<String, String>);

impl Keys {
    fn add(&mut self, item: &mut Value, glyph: &str, art: Option<&ColorArt>) {
        let key = art.map(|a| self.0.entry(glyph.to_string()).or_insert_with(|| crate::color_drawing::data_key(&a.content)).clone());
        if let Value::Object(map) = item {
            map.insert("key".into(), json!(key));
        }
    }
}

/// `preview.line`.
fn line_query(s: &mut Session, v: &Value) -> Result<Value> {
    let (filled, mut warnings) = from_showing_tab(s, "preview.line", v, Asks::Line)?;
    let p = Params::new("preview.line", &filled)?;
    let font = Arc::clone(&s.doc()?.font);
    let shows = match shows_of(&p, "target")? {
        Some(shows) => shows,
        None if p.get("instance").is_some() => Shows::Instance,
        None if p.get("location").is_some() => Shows::Location,
        None => Shows::Master,
    };
    let instance = static_instance(&p, &font, shows)?;
    if p.get("location").is_some() && shows != Shows::Location {
        return Err(p.bad(format!("`location` goes with \"location\", not \"{}\"", shows.name())));
    }
    if p.get("master").is_some() && !matches!(shows, Shows::Master | Shows::All) {
        return Err(p.bad(format!("`master` goes with \"master\" or \"all\", not \"{}\"", shows.name())));
    }
    if shows == Shows::All {
        return all_line(s, &p, &font, warnings);
    }
    if shows == Shows::Location && font.axes.is_empty() {
        return Err(p.bad("the font has no axes: there is no location to show"));
    }

    // The arguments of the line `preview.render` draws.
    let mut forwarded = Map::new();
    for key in ["text", "glyphs", "masters", "features", "script", "language", "direction", "bidi", "color", "palette"] {
        if let Some(value) = p.get(key) {
            forwarded.insert(key.to_string(), value.clone());
        }
    }
    match (shows, instance) {
        (Shows::Instance, Some(i)) => {
            forwarded.insert("instance".into(), json!(i));
        }
        (Shows::Location, _) => {
            forwarded.insert("location".into(), p.get("location").cloned().unwrap_or_else(|| json!({})));
        }
        _ => {
            forwarded.insert("master".into(), json!(master_of(&p, &font)?.id));
        }
    }
    let forwarded = Value::Object(forwarded);
    let fp = Params::new("preview.line", &forwarded)?;
    let located: Vec<f64> = match (shows, instance) {
        (Shows::Instance, Some(i)) => font.instances.get(i).map(|x| x.location.in_order(&font.axes).into_owned()).unwrap_or_default(),
        (Shows::Location, _) => location(&fp, &font)?.unwrap_or_default(),
        _ => master_of(&p, &font)?.location.in_order(&font.axes).into_owned(),
    };

    let (color, dark) = color_of(&p)?;
    let drawn_line = line(s, &fp, dark, false, &mut warnings)?;
    let source = match (shows, instance) {
        (Shows::Instance, Some(i)) => instance_key(&font, i),
        (Shows::Location, _) => "location".to_string(),
        _ => drawn_line.master.clone(),
    };
    let mut keys = Keys::default();
    let items: Vec<Value> = drawn_line
        .glyphs
        .iter()
        .zip(&drawn_line.advances)
        .zip(&drawn_line.arts)
        .zip(&drawn_line.masters)
        .map(|(((glyph, (x, y, advance)), art), own)| {
            let mut item = json!({"glyph": glyph, "x": x, "advance": advance, "source": own.as_ref().unwrap_or(&source)});
            if *y != 0.0 {
                item["y"] = json!(y);
            }
            if color {
                keys.add(&mut item, glyph, art.as_deref());
            }
            item
        })
        .collect();
    let scale = scale_of(&p, drawn_line.range)?;
    Ok(json!({
        "target": shows.name(),
        "extent": [0.0, drawn_line.length],
        "items": items,
        "instances": instance_entries(&font, instance),
        "location": location_object(&font, &located),
        "range": [drawn_line.range.0, drawn_line.range.1],
        "direction": if drawn_line.direction == Direction::Rtl { "rtl" } else { "ltr" },
        "scale": scale,
        "warnings": warnings,
    }))
}

/// `preview.line` with target "all": the first glyph asked for once per static instance whose eye is on, in font order,
/// each from the instance's view and placed after the advances before it. An instance the glyph cannot be interpolated
/// at is left out with a warning.
fn all_line(s: &mut Session, p: &Params, font: &Arc<Font>, mut warnings: Vec<String>) -> Result<Value> {
    let glyph = items(p, font, &mut warnings)?
        .into_iter()
        .find_map(|item| match item {
            Item::Glyph { name, .. } => Some(name.to_string()),
            _ => None,
        })
        .ok_or_else(|| p.bad("give `glyphs` or `text` with a glyph to show"))?;
    let range = preview_range(font, master_of(p, font)?);
    let scale = scale_of(p, range)?;
    let asked = [glyph.clone()];
    let (color, dark) = color_of(p)?;
    if !color && p.get("palette").is_some() {
        return Err(p.bad("`palette` needs `color`"));
    }
    let shown: Vec<usize> = (0..font.instances.len()).filter(|i| is_static(font, *i) && font.instances.get(*i).is_some_and(|x| x.visible)).collect();
    let mut x = 0.0;
    let mut items = Vec::new();
    for i in shown {
        let key = instance_key(font, i);
        let width = s.instance_view(i, &asked).ok().and_then(|view| view.glyph(&glyph).and_then(|g| g.layer(&view_master_id(i))).map(|l| l.width));
        let Some(width) = width else {
            warnings.push(format!("`{glyph}` cannot be interpolated at instance {key} and is left out"));
            continue;
        };
        let advance = if width.is_finite() { width.max(0.0) } else { 0.0 };
        let mut item = json!({"glyph": glyph, "x": x, "advance": advance, "source": key});
        if color {
            let mut one = Map::new();
            one.insert("glyphs".into(), json!(asked));
            one.insert("instance".into(), json!(i));
            one.insert("color".into(), json!(true));
            if let Some(palette) = p.get("palette") {
                one.insert("palette".into(), palette.clone());
            }
            let one = Value::Object(one);
            let drawn_one = line(s, &Params::new("preview.line", &one)?, dark, false, &mut warnings)?;
            Keys::default().add(&mut item, &glyph, drawn_one.arts.first().and_then(|a| a.as_deref()));
        }
        items.push(item);
        x += advance;
    }
    Ok(json!({
        "target": "all",
        "extent": [0.0, x],
        "items": items,
        "instances": instance_entries(font, None),
        "location": Value::Null,
        "range": [range.0, range.1],
        "direction": "ltr",
        "scale": scale,
        "warnings": warnings,
    }))
}

/// `preview.location`: the location a preview that shows `shows` is at, one internal coordinate per font axis: its
/// instance's, the location the sliders set, else the current master's. With a sweep, its axis is where the sweep is.
fn previewed_location(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("preview.location", v)?;
    let font = Arc::clone(&s.doc()?.font);
    let shows = shows_of(&p, "shows")?.unwrap_or(Shows::Master);
    let instance = static_instance(&p, &font, shows)?;
    let base: Vec<f64> = match instance.and_then(|i| font.instances.get(i)) {
        Some(i) => i.location.in_order(&font.axes).into_owned(),
        None => master_of(&p, &font)?.location.in_order(&font.axes).into_owned(),
    };
    let mut out: Vec<f64> = (0..font.axes.len()).map(|i| glyphcraft_model::axes::design_value(&base, i)).collect();
    let sliders = p.opt_object("sliders")?;
    let sweep = p.opt_object("sweep")?;
    if shows == Shows::Location || sweep.is_some() {
        let designspace = s.designspace().map_err(|e| p.bad(e))?;
        if shows == Shows::Location {
            if let Some(tag) = sliders.and_then(|map| map.keys().find(|t| designspace.axis(t).is_none())) {
                return Err(p.bad(format!("`sliders`: the font has no axis `{}`", tag.chars().take(16).collect::<String>())));
            }
            for axis in designspace.axes() {
                let value = match sliders.and_then(|map| map.get(&axis.tag)) {
                    None => axis.internal.default,
                    Some(v) => v.as_f64().filter(|v| v.is_finite()).ok_or_else(|| p.bad(format!("`sliders.{}` must be a number", axis.tag)))?,
                };
                if let Some(slot) = out.get_mut(axis.font_axis) {
                    *slot = value;
                }
            }
        }
        if let Some(sweep) = sweep {
            let tag = sweep.get("axis").and_then(Value::as_str).ok_or_else(|| p.bad("`sweep.axis` must be an axis tag"))?;
            let position = sweep
                .get("position")
                .and_then(Value::as_f64)
                .filter(|v| v.is_finite() && (0.0..=1.0).contains(v))
                .ok_or_else(|| p.bad("`sweep.position` must be a number from 0 to 1"))?;
            let (_, axis) = designspace
                .axis(tag)
                .ok_or_else(|| p.bad(format!("`sweep.axis`: the font has no axis `{}`", tag.chars().take(16).collect::<String>())))?;
            if let Some(slot) = out.get_mut(axis.font_axis) {
                *slot = axis.internal.minimum + position * (axis.internal.maximum - axis.internal.minimum);
            }
        }
    }
    Ok(json!({"location": location_object(&font, &out), "values": out}))
}

/// `preview.editViewLine`: the line Edit View's tab shows, as a viewer outside the window draws it with
/// `preview.render`. The tab's text is the engine's text session; the master, the features and Localized Forms are the
/// window's when it gives them, else the tab's.
fn edit_view_line(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("preview.editViewLine", v)?;
    let tab = super::text::tab(s, &p)?;
    let tab = tab.as_str();
    let font = Arc::clone(&s.doc()?.font);
    let master = if p.get("master").is_some() { master_of(&p, &font)? } else { chosen_master(s, &p, &font, tab)? };
    let own: Vec<&str> = s.text_session(tab).map(|t| t.features.active.iter().map(String::as_str).collect()).unwrap_or_default();
    let features: Vec<String> =
        p.opt_strings("features")?.unwrap_or(own).into_iter().filter(|t| tag(t).is_some()).take(MAX_FEATURES).map(str::to_string).collect();
    let localized = p.bool_or("localized", p.get("script").is_some() || p.get("language").is_some())?;
    // As Edit View shapes: a tag it cannot take is the default.
    let known = |key: &str, default: &str| -> Result<String> { Ok(p.opt_str(key)?.filter(|t| tag(t).is_some()).unwrap_or(default).to_string()) };
    let (script, language) = if localized { (Some(known("script", "DFLT")?), Some(known("language", "dflt")?)) } else { (None, None) };

    let session = s.text_session(tab);
    let glyphs: Vec<String> = session
        .map(|t| {
            (0..t.text.len())
                .filter_map(|i| t.text.item_glyph(i))
                .filter(|g| font.glyph(g).is_some())
                .take(MAX_RENDER_GLYPHS)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let rtl = session.is_some_and(|t| t.direction == WritingDirection::Rtl);
    let bidi = session.is_some_and(|t| t.bidi && t.direction != WritingDirection::Ttb);
    let color = session
        .and_then(|t| t.text.current_glyph())
        .and_then(|name| font.glyph(name))
        .and_then(|g| Some((g, g.layer(&master.id)?)))
        .is_some_and(|(g, layer)| crate::color_drawing::mode(&font, g, layer, false).is_some());

    let shown = !glyphs.is_empty();
    let mut line = Map::new();
    line.insert("glyphs".into(), json!(glyphs));
    line.insert("master".into(), json!(master.id));
    line.insert("features".into(), json!(features));
    if let Some(script) = script {
        line.insert("script".into(), json!(script));
    }
    if let Some(language) = language {
        line.insert("language".into(), json!(language));
    }
    line.insert("direction".into(), json!(if rtl { "rtl" } else { "ltr" }));
    if bidi {
        line.insert("bidi".into(), json!(true));
    }
    line.insert("color".into(), json!(color));
    Ok(json!({"tab": tab, "shown": shown, "line": line}))
}
