//! The Edit View text as the window draws it, headless: `editView.layout` lays out a tab's text session
//! ([`crate::text_session`]) at Edit View's line width and answers with every item's place, the kerned gaps, the
//! selection boxes, the text cursor, the metrics labels, the measurement line and the group members; `editView.hit`
//! turns a point into the cursor index and the glyph item under it. Outlines are not part of the reply: a caller
//! draws each item's glyph through `font.glyphOutlines`. Behaviour notes: `docs/spec/03b-edit-view-display.md`, Text
//! mode; the geometry is `glyphcraft_textlayout::edit_view`.

use std::collections::HashMap;
use std::sync::Arc;

use glyphcraft_model::{Font, Glyph, Layer, Master};
use glyphcraft_spacing::kerning::{GroupSide, Position, facing, members};
use glyphcraft_spacing::{Field, glyph_metric, glyph_sidebearings_at_height};
use glyphcraft_textlayout::edit_view::{self as geometry, Rect};
use glyphcraft_textlayout::{Direction, Item, LENGTH_RANGE, Layout, MAX_ITEMS, Options, Shaping, Text};
use serde_json::{Value, json};

use super::layer_display::vertical_span;
use super::text::{no_tab, tab};
use super::*;
use crate::params::Params;
use crate::prelude::*;
use crate::preview_shapers::{PreviewPlace, shaper};
use crate::text_session::{SessionTextExt, TextSession};

/// The setting that sets where Edit View text wraps, in thousandths of an em.
pub const TEXT_VIEW_WIDTH: &str = "appearance.textViewWidth";
/// The setting's default, ten em.
pub const DEFAULT_TEXT_VIEW_WIDTH: f64 = 10_000.0;
/// Most members Show Group Members draws for one glyph; a larger group gives its first ones in glyph order.
pub const MAX_MEMBERS: usize = 200;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "editView.layout",
            "Edit View Text Layout",
            [],
            None,
            "{tab?: id (default: the showing tab's, else \"1\"), master?: id (default: the one the tab draws in, else the first), width?: units (default: appearance.textViewWidth × unitsPerEm / 1000), layers?: [{item: index, layer: id | null}] (items shown in another layer of their glyph for this call), origin?: \"text\" | \"edited\" (default \"text\": the first line's baseline at y = 0; \"edited\": the edited item's origin at 0, 0), selection?: {start, end} (default: the tab's), metrics?: bool (default false), measurement?: bool | {height?: units} (default: whether Show Measurement Line is on; height default: the tab's, set by dragging the line with editView.pointer, else half the master's x-height), groupMembers?: bool (default: whether Show Group Members is on)} \
             the tab's text laid out as Edit View draws it, y up → {tab, master, origin, direction, bidi (the tab has lines of both directions on: editView.setWritingDirection), levels: [UAX #9 level per item of the text, line breaks included] | null (with `bidi`; an item at an odd level reads right to left, one at an even level left to right; null when every item runs in the tab's direction), lineHeight, ascender, descender, edited: {index, glyph, x, y} | null (the item that shows the current glyph, in text coordinates), \
             items: [{index, glyph, layer, x, y, advance, line, missing?: char, extra?: [{glyph, x, y}]}] (every item but line breaks; `layer` is the layer of its glyph it draws, `glyph` null for a missing character), \
             kerned: [{box: [x0, y0, x1, y1], negative}] (the stretch kerning adds or takes between an item and the one before it in its run, while the tab shows kerning), selection: [box] (the selected items' advance boxes, one per item, so a selection over runs of both directions can leave gaps), caret: [[x, y], [x, y]] | null (the cursor, while nothing is selected), \
             rect: box | null (every glyph's advance box from the descender to the ascender), labels: [{item, box, sides: [start, end] | null, advance, overlap: [start, end]}] (with `metrics`: left and right sidebearings, top and bottom in vertical text, null for an empty layer; `overlap` is how far a neighbour's negative kerning reaches into the box at its left and right), \
             measurement: {height, rules: [y], glyphs: [{item, x0, x1, bottom, top, y, sides: [left, right] | null}]} | null (horizontal text only), members: [{glyph, item, side, x, y}] (with `groupMembers`: the edited glyph's group on its side facing the glyph before it and, in the same run, that glyph's group facing it, each member's facing side lined up with the glyph it stands for), features: [tags] (the tab's active preview features, set with editView.setFeature; the text is shaped with them through the master's preview font), shapingError: string | null (why the text is not shaped as the features ask)}. Boxes are [x0, y0, x1, y1] from the descender to the ascender of each line, one line height wide in vertical text",
            has_doc,
            layout_query
        ).on_showing_tab(no_tab),
        cmd!(
            query "editView.hit",
            "Edit View Hit Test",
            [],
            None,
            "{tab?: id (default: the showing tab's, else \"1\"), x: number, y: number, master?, width?, layers?, origin? (as editView.layout)} where a click at (x, y) lands in the tab's text → {index (the cursor place nearest to the point: the line under it, then the nearer edge of the item there), item: index | null (the glyph item whose advance box, across the line's full height, holds the point), side: \"left\" | \"right\" | \"top\" | \"bottom\" | null (the half of that item's box the point is in; top and bottom in vertical text)}",
            has_doc,
            hit_query
        ).on_showing_tab(no_tab),
    ]
}

/// The width at which Edit View text wraps, in font units: `width` when given, else `appearance.textViewWidth` ×
/// `units_per_em` / 1000, kept within the layout's [`LENGTH_RANGE`].
pub(crate) fn line_width(s: &Session, p: &Params, units_per_em: u16) -> Result<f64> {
    if let Some(width) = p.opt_f64("width")? {
        if !LENGTH_RANGE.contains(&width) {
            return Err(p.bad(format!("`width` must lie between {} and {} units", LENGTH_RANGE.start(), LENGTH_RANGE.end())));
        }
        return Ok(width);
    }
    let thousandths = s.settings().get(TEXT_VIEW_WIDTH).ok().and_then(|v| v.as_f64()).filter(|w| w.is_finite()).unwrap_or(DEFAULT_TEXT_VIEW_WIDTH);
    Ok((thousandths * f64::from(units_per_em) / 1000.0).clamp(*LENGTH_RANGE.start(), *LENGTH_RANGE.end()))
}

/// The master `master` names, else the one the Edit View tab `tab` draws in, else the first.
pub(crate) fn chosen_master<'f>(s: &Session, p: &Params, font: &'f Font, tab: &str) -> Result<&'f Master> {
    match p.opt_str("master")? {
        Some(id) => font.masters.iter().find(|m| m.id == id).ok_or_else(|| p.bad(format!("there is no master `{id}`"))),
        None => {
            let current = s.edit_tab(tab).and_then(|t| t.current_master(font));
            current.or_else(|| font.masters.first()).ok_or_else(|| p.bad("the font has no master"))
        }
    }
}

/// Gives the items of `text` whose glyph the Edit View tab `tab` shows in a picked layer that layer; an item with a
/// layer of its own keeps it.
pub(crate) fn tab_layers(s: &Session, tab: &str, font: &Font, text: &mut Text) {
    let Some(picked) = s.edit_tab(tab).map(|t| t.picked_layers(font)).filter(|l| !l.is_empty()) else { return };
    for at in 0..text.len() {
        if text.layer(at).is_none()
            && let Some(layer) = text.item_glyph(at).and_then(|name| picked.get(name)).copied()
        {
            text.set_layer(at, Some(layer));
        }
    }
}

/// Gives the items `layers` lists their own layer in `text` (`null`: none). The item must show a glyph that has the
/// layer.
pub(crate) fn apply_layers(p: &Params, font: &Font, text: &mut Text) -> Result<()> {
    let Some(list) = p.opt_array("layers")? else { return Ok(()) };
    if list.len() > MAX_ITEMS {
        return Err(p.bad(format!("`layers` holds at most {MAX_ITEMS} entries")));
    }
    for entry in list {
        let bad = || p.bad("`layers` must be a list of {item: index, layer: id | null}");
        let o = entry.as_object().ok_or_else(bad)?;
        let item = o.get("item").and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok()).ok_or_else(bad)?;
        let layer = match o.get("layer") {
            None | Some(Value::Null) => None,
            Some(Value::String(id)) => Some(id.as_str()),
            Some(_) => return Err(bad()),
        };
        let name = text.item_glyph(item).ok_or_else(|| p.bad(format!("item {item} of the text shows no glyph")))?;
        if let Some(id) = layer
            && !font.glyph(name).is_some_and(|g| g.layers.iter().any(|l| l.id == id))
        {
            return Err(p.bad(format!("glyph `{name}` has no layer `{id}`")));
        }
        text.set_layer(item, layer);
    }
    Ok(())
}

/// A tab's text laid out for Edit View, with what the replies read beside the layout.
pub(crate) struct TabLayout {
    pub font: Arc<Font>,
    pub master: String,
    /// The tab's text with the call's `layers` and `selection` applied.
    pub text: Text,
    pub session: TextSession,
    pub layout: Layout,
    /// The master's descender and ascender above the baseline.
    pub span: (f64, f64),
    /// The point the reply's coordinates are measured from, in text coordinates.
    pub shift: (f64, f64),
    pub edited: Option<usize>,
    /// Coordinates are measured from the edited item's origin (`origin: "edited"`).
    pub from_edited: bool,
}

impl TabLayout {
    /// The span a box covers: the descender (at most the ascender) to the ascender.
    pub fn heights(&self) -> (f64, f64) {
        (self.span.0.min(self.layout.ascender), self.layout.ascender)
    }

    fn point(&self, x: f64, y: f64) -> [f64; 2] {
        [x - self.shift.0, y - self.shift.1]
    }

    fn rect(&self, [x0, y0, x1, y1]: Rect) -> [f64; 4] {
        [x0 - self.shift.0, y0 - self.shift.1, x1 - self.shift.0, y1 - self.shift.1]
    }
}

/// Lays out tab `tab`'s text session (an empty text when the document has none) with the parameters
/// `master`, `width`, `layers`, `selection` and `origin`, as `editView.layout` reads them.
pub(crate) fn lay_out_tab(s: &mut Session, p: &Params, tab: &str) -> Result<TabLayout> {
    let session = s.text_session(tab).cloned().unwrap_or_default();
    let index = if session.kerning.shows_kerning() { Some(s.kern_index()?) } else { None };
    let font = Arc::clone(&s.doc()?.font);
    let master = chosen_master(s, p, &font, tab)?;
    let line_width = line_width(s, p, font.units_per_em)?;
    let mut text = session.text.clone();
    tab_layers(s, tab, &font, &mut text);
    apply_layers(p, &font, &mut text)?;
    if let Some(o) = p.opt_object("selection")? {
        let len = text.len();
        let at = |key: &str| {
            o.get(key)
                .and_then(Value::as_u64)
                .and_then(|n| usize::try_from(n).ok())
                .filter(|n| *n <= len)
                .ok_or_else(|| p.bad(format!("`selection.{key}` must be a whole number from 0 to the text's length ({len})")))
        };
        let (start, end) = (at("start")?, at("end")?);
        if start > end {
            return Err(p.bad("`selection` must run from a start to an end at or after it"));
        }
        text.select(start, end);
    }
    // Edit View shapes only while a feature is on; the shaper is the master's GSUB-only preview font.
    let (active, localized) = (session.features.active_tags(), session.features.localized_tags());
    let made = if session.features.any() { Some(shaper(s, &PreviewPlace::Master(master.id.clone()))?) } else { None };
    let shaping = match &made {
        Some(Ok(shaper)) => Some(Shaping { shaper: shaper.as_ref(), active: &active, localized }),
        _ => None,
    };
    let options = Options {
        direction: session.direction.layout(),
        kerning: session.kerning,
        line_width,
        index: index.as_deref(),
        cursive: true,
        bidi: session.bidi,
        shaping,
        ..Default::default()
    };
    let mut layout = glyphcraft_textlayout::layout(&font, &master.id, &text, &options).map_err(|e| p.bad(e.to_string()))?;
    if let Some(Err(why)) = &made {
        layout.shaping_error.get_or_insert_with(|| why.clone());
    }
    let span = vertical_span(&font, master);
    let edited = text.edited_index();
    let from_edited = match p.opt_str("origin")? {
        None | Some("text") => false,
        Some("edited") => true,
        Some(other) => return Err(p.bad(format!("`origin` must be \"text\" or \"edited\", got \"{other}\""))),
    };
    let shift = if from_edited { edited.and_then(|i| layout.placed.get(i)).map_or((0.0, 0.0), |g| (g.x, g.y)) } else { (0.0, 0.0) };
    let master = master.id.clone();
    Ok(TabLayout { font, master, text, session, layout, span, shift, edited, from_edited })
}

fn layout_query(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("editView.layout", v)?;
    let tab = tab(s, &p)?;
    let metrics = p.bool_or("metrics", false)?;
    let group_members = p.bool_or("groupMembers", s.view_switches().group_members)?;
    let measurement = match p.get("measurement") {
        None => s.view_switches().measurement_line.then_some(None),
        Some(Value::Bool(false)) => None,
        Some(Value::Bool(true)) => Some(None),
        Some(Value::Object(o)) => match o.get("height") {
            None | Some(Value::Null) => Some(None),
            Some(h) => Some(Some(h.as_f64().filter(|h| h.is_finite()).ok_or_else(|| p.bad("`measurement.height` must be a finite number"))?)),
        },
        Some(_) => return Err(p.bad("`measurement` must be true, false or {height?: number}")),
    };
    let laid = lay_out_tab(s, &p, &tab)?;
    let (font, layout, text) = (&*laid.font, &laid.layout, &laid.text);
    let heights = laid.heights();

    let items: Vec<Value> = layout
        .placed
        .iter()
        .enumerate()
        .filter_map(|(i, g)| {
            let missing = match text.items().get(i) {
                Some(Item::LineBreak) | None => return None,
                Some(Item::Missing(c)) => Some(c.to_string()),
                Some(Item::Glyph { .. } | Item::Placeholder) => None,
            };
            let name = g.glyph.as_deref();
            let layer =
                name.and_then(|n| font.glyph(n)).and_then(|glyph| item_layer(glyph, text.layer_of(i, &glyph.name), &laid.master)).map(|l| &l.id);
            let [x, y] = laid.point(g.x, g.y);
            let mut item = json!({"index": i, "glyph": name, "layer": layer, "x": x, "y": y, "advance": g.advance, "line": g.line});
            if let Some(m) = item.as_object_mut() {
                if let Some(c) = missing {
                    m.insert("missing".into(), json!(c));
                }
                if !g.extra.is_empty() {
                    let extra: Vec<Value> = g
                        .extra
                        .iter()
                        .map(|(name, x, y)| {
                            let [x, y] = laid.point(*x, *y);
                            json!({"glyph": &**name, "x": x, "y": y})
                        })
                        .collect();
                    m.insert("extra".into(), json!(extra));
                }
            }
            Some(item)
        })
        .collect();

    let kerned: Vec<Value> = if laid.session.kerning.shows_kerning() {
        geometry::kerned(layout, heights).into_iter().map(|(b, negative)| json!({"box": laid.rect(b), "negative": negative})).collect()
    } else {
        Vec::new()
    };
    let selection: Vec<[f64; 4]> = geometry::selection(layout, text.selection(), heights).into_iter().map(|b| laid.rect(b)).collect();
    let caret = text.selection().is_empty().then(|| {
        let [[x0, y0], [x1, y1]] = geometry::caret(layout, text.cursor(), heights);
        [laid.point(x0, y0), laid.point(x1, y1)]
    });
    let rect = geometry::text_rect(layout, laid.span).map(|b| laid.rect(b));
    let edited = laid.edited.and_then(|i| {
        let g = layout.placed.get(i)?;
        Some(json!({"index": i, "glyph": g.glyph.as_deref(), "x": g.x, "y": g.y}))
    });
    let labels = if metrics { metrics_labels(&laid) } else { Vec::new() };
    let measurement = match measurement {
        Some(height) if layout.direction != Direction::Vertical => measurement_line(&laid, height),
        _ => Value::Null,
    };
    let members: Vec<Value> = if group_members {
        members_shown(font, layout, laid.edited, &laid.master)
            .into_iter()
            .map(|m| {
                let [x, y] = laid.point(m.x, m.y);
                json!({"glyph": m.glyph, "item": m.item, "side": m.side.name(), "x": x, "y": y})
            })
            .collect()
    } else {
        Vec::new()
    };
    Ok(json!({
        "tab": tab,
        "master": laid.master,
        "origin": if laid.from_edited { "edited" } else { "text" },
        "direction": laid.session.direction.name(),
        "bidi": laid.session.bidi,
        "levels": layout.levels,
        "lineHeight": layout.line_height,
        "ascender": layout.ascender,
        "descender": heights.0,
        "edited": edited,
        "items": items,
        "kerned": kerned,
        "selection": selection,
        "caret": caret,
        "rect": rect,
        "labels": labels,
        "measurement": measurement,
        "members": members,
        "features": laid.session.features.active,
        "shapingError": layout.shaping_error,
    }))
}

fn hit_query(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("editView.hit", v)?;
    let tab = tab(s, &p)?;
    let (x, y) = (p.f64("x")?, p.f64("y")?);
    let laid = lay_out_tab(s, &p, &tab)?;
    let (x, y) = (x + laid.shift.0, y + laid.shift.1);
    Ok(hit_reply(&laid.layout, x, y))
}

/// Where a click at the text point (x, y) lands: the cursor index, the glyph item under it and the half of that item.
pub(crate) fn hit_reply(layout: &Layout, x: f64, y: f64) -> Value {
    let index = layout.hit(x, y);
    let item = geometry::item_at(layout, x, y);
    let side = item.map(|i| {
        let far = geometry::far_half(layout, i, x, y);
        match (layout.direction, far) {
            (Direction::Vertical, false) => "top",
            (Direction::Vertical, true) => "bottom",
            (_, false) => "left",
            (_, true) => "right",
        }
    });
    json!({"index": index, "item": item, "side": side})
}

/// The layer an item draws `glyph` in: `own`, the item's own, while the glyph has it, else the glyph's layer of
/// `master`.
pub(crate) fn item_layer<'f>(glyph: &'f Glyph, own: Option<&str>, master: &str) -> Option<&'f Layer> {
    own.and_then(|id| glyph.layers.iter().find(|l| l.id == id)).or_else(|| glyph.layer(master))
}

/// A glyph of the text and the own layer of the item that shows it: what its measurements depend on.
type ItemKey<'a> = (&'a str, Option<&'a str>);

/// Each glyph's metrics labels (`spacing.metricsOverlayInTextMode`).
fn metrics_labels(laid: &TabLayout) -> Vec<Value> {
    let (font, layout, text) = (&*laid.font, &laid.layout, &laid.text);
    let vertical = layout.direction == Direction::Vertical;
    let (a, b) = if vertical { (Field::Top, Field::Bottom) } else { (Field::Left, Field::Right) };
    let mut sides: HashMap<ItemKey<'_>, Option<(f64, f64)>> = HashMap::new();
    let mut out = Vec::new();
    for (i, p) in layout.placed.iter().enumerate() {
        let Some(name) = p.glyph.as_deref() else { continue };
        let own = text.layer_of(i, name);
        let measured = *sides.entry((name, own)).or_insert_with(|| {
            let glyph = font.glyph(name)?;
            let layer = item_layer(glyph, own, &laid.master)?;
            match (glyph_metric(font, glyph, layer, a), glyph_metric(font, glyph, layer, b)) {
                (Ok(Some(a)), Ok(Some(b))) if a.is_finite() && b.is_finite() => Some((a, b)),
                _ => None,
            }
        });
        let bounds = geometry::band(layout, p.line, (p.offset, p.offset + p.advance), laid.heights());
        // Negative kerning lays a neighbour over the advance: the labels keep to the part it does not cover.
        let reach = |kern: f64| if kern.is_finite() { kern.min(0.0).abs() } else { 0.0 };
        let next = layout.placed.get(i + 1).filter(|n| n.line == p.line).map_or(0.0, |n| reach(n.kern));
        let (start, end) = (reach(p.kern), next);
        let overlap = if layout.run_direction(i) == Direction::Rtl { [end, start] } else { [start, end] };
        out.push(json!({
            "item": i,
            "box": laid.rect(bounds),
            "sides": measured.map(|(a, b)| [a, b]),
            "advance": p.advance,
            "overlap": overlap,
        }));
    }
    out
}

/// The measurement line (`measurementLine.semantics`): at `height` above the baseline (default: the tab's, as
/// `editView.pointer` sets it, else half the master's x-height) on every line, each glyph's sidebearings measured on it.
fn measurement_line(laid: &TabLayout, height: Option<f64>) -> Value {
    let (font, layout, text) = (&*laid.font, &laid.layout, &laid.text);
    let height =
        height.or(laid.session.measurement_height.filter(|h| h.is_finite())).unwrap_or_else(|| crate::view_state::half_x_height(font, &laid.master));
    let rules: Vec<f64> = layout.lines.iter().map(|l| l.baseline + height - laid.shift.1).collect();
    let mut sides: HashMap<ItemKey<'_>, Option<(f64, f64)>> = HashMap::new();
    let mut glyphs = Vec::new();
    for (item, p) in layout.placed.iter().enumerate() {
        let Some(name) = p.glyph.as_deref() else { continue };
        let own = text.layer_of(item, name);
        let measured = *sides.entry((name, own)).or_insert_with(|| {
            let glyph = font.glyph(name)?;
            let layer = item_layer(glyph, own, &laid.master)?;
            match glyph_sidebearings_at_height(font, glyph, layer, height) {
                Ok(Some((l, r))) if l.is_finite() && r.is_finite() => Some((l, r)),
                _ => None,
            }
        });
        let (sx, sy) = laid.shift;
        glyphs.push(json!({
            "item": item,
            "x0": p.x - sx,
            "x1": p.x + p.advance - sx,
            "bottom": p.y + layout.ascender - layout.line_height - sy,
            "top": p.y + layout.ascender - sy,
            "y": p.y + height - sy,
            "sides": measured.map(|(l, r)| [l, r]),
        }));
    }
    json!({"height": height, "rules": rules, "glyphs": glyphs})
}

/// One member Show Group Members draws: the glyph, the item it stands in for, the side its group is on, and where
/// its origin goes in text coordinates.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Member {
    pub glyph: String,
    pub item: usize,
    pub side: GroupSide,
    pub x: f64,
    pub y: f64,
}

/// The members to draw (`kerning.groupMembersDisplayScope`): the edited glyph with the group of its side that faces
/// the glyph before it, and that glyph, on the same line and in the same run, with the group of its side that faces the
/// edited glyph. The sides are those of the run the edited glyph stands in. Each member is placed so its facing side
/// lines up with the glyph it stands in for.
pub(crate) fn members_shown(font: &Font, layout: &Layout, edited: Option<usize>, master: &str) -> Vec<Member> {
    let Some(edited) = edited else { return Vec::new() };
    let direction = layout.run_direction(edited);
    let line = layout.placed.get(edited).map(|p| p.line);
    let before = edited.checked_sub(1).filter(|i| layout.placed.get(*i).map(|p| p.line) == line && layout.same_run(*i, edited));
    let mut out = Vec::new();
    for (item, position) in [(before, Position::First), (Some(edited), Position::Second)] {
        let Some(item) = item else { continue };
        let side = facing(direction, position);
        let Some(placed) = layout.placed.get(item) else { continue };
        let Some(name) = placed.glyph.as_deref() else { continue };
        let Some(group) = font.glyph(name).and_then(|g| side.of(&g.kern_groups)) else { continue };
        for member in members(font, side, group).into_iter().filter(|m| *m != name).take(MAX_MEMBERS) {
            let Some(width) = font.glyph(member).and_then(|g| g.layer(master)).map(|l| l.width) else { continue };
            let x = match side {
                GroupSide::Right => placed.x + placed.advance - width,
                GroupSide::Left | GroupSide::Top | GroupSide::Bottom => placed.x,
            };
            if x.is_finite() {
                out.push(Member { glyph: member.to_string(), item, side, x, y: placed.y });
            }
        }
    }
    out
}
