//! The Edit View text as the window draws it, headless: `editView.layout` lays out a tab's text session
//! ([`crate::text_session`]) at Edit View's line width and answers with every item's place, the kerned gaps, the
//! selection boxes, the text cursor, the metrics labels, the measurement line and the group members; `editView.hit`
//! turns a point into the cursor index and the glyph item under it. Outlines are not part of the reply: a caller
//! draws each item's glyph through `font.glyphOutlines`. Behaviour notes: `docs/spec/03b-edit-view-display.md`, Text
//! mode; the geometry is `glyphcraft_textlayout::edit_view`.

pub use glyphcraft_engine_base::cmd::edit_view_layout::*;

use std::collections::HashMap;

use glyphcraft_model::Font;
use glyphcraft_spacing::kerning::{GroupSide, Position, facing, members};
use glyphcraft_spacing::{Field, glyph_metric, glyph_sidebearings_at_height};
use glyphcraft_textlayout::edit_view::{self as geometry};
use glyphcraft_textlayout::{Direction, Item, Layout};
use serde_json::{Value, json};

use super::text::{no_tab, tab};
use super::*;
use crate::params::Params;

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
             kerned: [{box: [x0, y0, x1, y1], negative, contextual}] (the stretch kerning adds or takes between an item and the one before it in its run, while the tab shows kerning; `contextual` where the letters beside the pair decide it, kerning.setContext), selection: [box] (the selected items' advance boxes, one per item, so a selection over runs of both directions can leave gaps), caret: [[x, y], [x, y]] | null (the cursor, while nothing is selected), \
             rect: box | null (every glyph's advance box from the descender to the ascender), labels: [{item, box, sides: [start, end] | null, advance, overlap: [start, end]}] (with `metrics`: left and right sidebearings, top and bottom in vertical text, null for an empty layer; `overlap` is how far a neighbor's negative kerning reaches into the box at its left and right), \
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
        geometry::kerned(layout, heights)
            .into_iter()
            .map(|(b, negative, contextual)| json!({"box": laid.rect(b), "negative": negative, "contextual": contextual}))
            .collect()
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
        // Negative kerning, or a join, lays a neighbour over the advance: the labels keep to the part it does not cover.
        let reach = |kern: f64| if kern.is_finite() { kern.min(0.0).abs() } else { 0.0 };
        let next = layout.placed.get(i + 1).filter(|n| n.line == p.line).map_or(0.0, |n| reach(n.kern + n.joined));
        let (start, end) = (reach(p.kern + p.joined), next);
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
