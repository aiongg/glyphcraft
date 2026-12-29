//! Part of `cmd::spacing`: what only this area uses of it.

pub use glyphcraft_engine_base::cmd::spacing::*;

use glyphcraft_model::Glyph;
use glyphcraft_model::guide_follow::{BothGuides, follow_width};
use glyphcraft_spacing::{self as spacing, Field};
use serde_json::{Map, Value, json};

use super::hold_parts::hold_parts;
use super::shared::{move_color_layers, shift_layer, shift_with_right_edge};
use super::*;
use crate::params::{Params, TargetKind};

/// Largest step a spacing shortcut takes, in units.
const MAX_AMOUNT: f64 = 32_767.0;

/// One spacing shortcut: an engine command for the Text tool, on the given glyphs. `true` when
/// it takes `amount`.
macro_rules! nudge_spec {
    ($id:literal, $label:literal, $sc:literal, $what:literal, true, $run:expr) => {
        nudge_spec!(@spec $id, $label, $sc, $run, concat!("{glyphs: [names], layer?: layer id (default: the first master), amount?: units (default 1), vertical?: bool (default false), keepComposites?: bool (default false)} ", $what, ". With `keepComposites`, components placed by hand that show the glyph are moved back by as much, so that the glyphs holding them keep their drawing. Metrics keys stay and may then be out of sync; locked glyphs are skipped, and so are glyphs aligned automatically on that layer, as alignment sets their metrics; a master that takes its metrics from another is refused. With `vertical: true` (top-to-bottom text) the left-sidebearing shortcuts act on the top sidebearing, the right-sidebearing ones on the bottom sidebearing, and the shifts move the outline up (left) or down (right) inside the vertical width by moving the vertical origin; the horizontal metrics stay and automatic alignment does not apply → {glyphs: [names moved], layer, widths: {glyph: width}, verticalWidths?: {glyph: vertical width} (with `vertical`), skipped: [names]}"))
    };
    ($id:literal, $label:literal, $sc:literal, $what:literal, false, $run:expr) => {
        nudge_spec!(@spec $id, $label, $sc, $run, concat!("{glyphs: [names], layer?: layer id (default: the first master), vertical?: bool (default false), keepComposites?: bool (default false)} ", $what, ". With `keepComposites`, components placed by hand that show the glyph are moved back by as much, so that the glyphs holding them keep their drawing. Metrics keys stay and may then be out of sync; locked glyphs are skipped, and so are glyphs aligned automatically on that layer, as alignment sets their metrics; a master that takes its metrics from another is refused. With `vertical: true` (top-to-bottom text) the left-sidebearing shortcuts act on the top sidebearing, the right-sidebearing ones on the bottom sidebearing, and the shifts move the outline up (left) or down (right) inside the vertical width by moving the vertical origin; the horizontal metrics stay and automatic alignment does not apply → {glyphs: [names moved], layer, widths: {glyph: width}, verticalWidths?: {glyph: vertical width} (with `vertical`), skipped: [names]}"))
    };
    (@spec $id:literal, $label:literal, $sc:literal, $run:expr, $params:expr) => {
        CommandSpec {
            id: $id,
            label: $label,
            menu: &[],
            shortcut: Some($sc),
            params: $params,
            enabled: has_doc,
            run: $run,
            journal: true,
            targets: &[TargetKind::Glyphs],
            when: Some("textMode"),
            context: &[],
            files: &[],
            writes_files: false,
            showing_tab: None,
            own_text: &[],
        }
    };
}

pub fn specs() -> Vec<CommandSpec> {
    let g: &'static [TargetKind] = &[TargetKind::Glyphs];
    vec![
        cmd!(
            "spacing.setLeftSidebearing",
            "Set Left Sidebearing",
            [],
            None,
            "{glyphs: [names], layer?: layer id (default: the first master), value: number or metrics key, beam?: height, keepComposites?: bool (default false)} set the left sidebearing of each glyph's layer. With `keepComposites`, components placed by hand that show the glyph are moved back by as much, so that the glyphs holding them keep their drawing. With `beam`, a number is the distance from the left edge to where the outline first meets the horizontal line at that height (the metrics beam), and layers the line misses are skipped. A number moves the layer's outlines, components, anchors, guides and background sideways and changes the width by the same amount, and removes the key the field holds. A figure alone on its layer that only its key kept from following its base stops being aligned. A key (`n`, `=n`, `=h+8`, `=|n`, `=|`, `=64`, `=H@200`, `==u` for this layer only) is stored and applied at once, one with a single `=` or none in every master; when the glyph it names changes later, the metric stays until glyph.updateMetrics. Empty layers and locked glyphs are skipped. On a layer aligned automatically the field takes only an offset, `=+N` or `=-N` (`==+N` for this layer only), which alignment adds to the derived value; `=+0` removes it; a number or another key is refused → {glyphs: [names changed], layer, values: {glyph: left sidebearing}, key?: text as shown, skipped: [names]}",
            has_doc,
            set_left
        )
        .targets(g),
        cmd!(
            "spacing.setRightSidebearing",
            "Set Right Sidebearing",
            [],
            None,
            "{glyphs: [names], layer?: layer id (default: the first master), value: number or metrics key, beam?: height, keepComposites?: bool (default false)} set the right sidebearing of each glyph's layer. `keepComposites` counts where the key centers the outline in the width: components placed by hand that show the glyph are then moved back by as much. With `beam`, a number is the distance from where the outline last meets the horizontal line at that height (the metrics beam) to the right edge, and layers the line misses are skipped. A number changes the width and removes the key the field holds; a key (`n`, `=n`, `=o-10`, `=|n`, `=|`, `=64`, `==u` for this layer only) is stored and applied at once, one with a single `=` or none in every master; when the glyph it names changes later, the metric stays until glyph.updateMetrics. A figure alone on its layer that only its key kept from following its base stops being aligned. Empty layers and locked glyphs are skipped. On a layer aligned automatically the field takes only an offset, `=+N` or `=-N` (`==+N` for this layer only), which alignment adds to the derived value; `=+0` removes it; a number or another key is refused → {glyphs: [names changed], layer, values: {glyph: right sidebearing}, key?: text as shown, skipped: [names]}",
            has_doc,
            set_right
        )
        .targets(g),
        cmd!(
            "spacing.setWidth",
            "Set Width",
            [],
            None,
            "{glyphs: [names], layer?: layer id (default: the first master), value: number or metrics key} set the advance width of each glyph's layer, from 0 to 65535; the right sidebearing takes the change. A number removes the key the field holds; a key (`n`, `=n`, `=n*2`, `=600`, `==u` for this layer only; no `|` or `@`) is stored and applied at once, one with a single `=` or none in every master; when the glyph it names changes later, the metric stays until glyph.updateMetrics. A figure alone on its layer that only its key kept from following its base stops being aligned. A layer aligned automatically takes its width from its components and refuses the field. Locked glyphs are skipped → {glyphs: [names changed], layer, values: {glyph: width}, key?: text as shown, skipped: [names]}",
            has_doc,
            set_width
        )
        .targets(g),
        cmd!(
            "spacing.setTopSidebearing",
            "Set Top Sidebearing",
            [],
            None,
            "{glyphs: [names], layer?: layer id (default: the first master), value: number or metrics key} set the top sidebearing of each glyph's layer: the vertical origin and the vertical width change by the same amount, so the bottom sidebearing stays. A number removes the key the field holds; a key (`n`, `=n+10`, `=|n` for the bottom sidebearing of n, `=|`, `==u`; no `@`) is stored and applied at once, one with a single `=` or none in every master; when the glyph it names changes later, the metric stays until glyph.updateMetrics. Empty layers and locked glyphs are skipped → {glyphs: [names changed], layer, values: {glyph: top sidebearing}, key?: text as shown, skipped: [names]}",
            has_doc,
            set_top
        )
        .targets(g),
        cmd!(
            "spacing.setBottomSidebearing",
            "Set Bottom Sidebearing",
            [],
            None,
            "{glyphs: [names], layer?: layer id (default: the first master), value: number or metrics key} set the bottom sidebearing of each glyph's layer by changing its vertical width. A number removes the key the field holds; a key (`n`, `=n+10`, `=|n` for the top sidebearing of n, `=|`, `==u`; no `@`) is stored and applied at once, one with a single `=` or none in every master; when the glyph it names changes later, the metric stays until glyph.updateMetrics. Empty layers and locked glyphs are skipped → {glyphs: [names changed], layer, values: {glyph: bottom sidebearing}, key?: text as shown, skipped: [names]}",
            has_doc,
            set_bottom
        )
        .targets(g),
        nudge_spec!("spacing.increaseLeftSidebearing", "Increase Left Sidebearing", "Ctrl+Left", "add `amount` (default 1) units of space left of each glyph's outline; the width grows by as much", true, |s, v| nudge(s, v, "spacing.increaseLeftSidebearing", "Increase Left Sidebearing", Nudge::Left, 1.0, Step::Amount)),
        nudge_spec!("spacing.increaseLeftSidebearingBy10", "Increase Left Sidebearing by 10", "Ctrl+Shift+Left", "add 10 units of space left of each glyph's outline; the width grows by as much", false, |s, v| nudge(s, v, "spacing.increaseLeftSidebearingBy10", "Increase Left Sidebearing by 10", Nudge::Left, 1.0, Step::Ten)),
        nudge_spec!("spacing.decreaseLeftSidebearing", "Decrease Left Sidebearing", "Ctrl+Right", "remove `amount` (default 1) units of space left of each glyph's outline; the width shrinks by as much", true, |s, v| nudge(s, v, "spacing.decreaseLeftSidebearing", "Decrease Left Sidebearing", Nudge::Left, -1.0, Step::Amount)),
        nudge_spec!("spacing.decreaseLeftSidebearingBy10", "Decrease Left Sidebearing by 10", "Ctrl+Shift+Right", "remove 10 units of space left of each glyph's outline; the width shrinks by as much", false, |s, v| nudge(s, v, "spacing.decreaseLeftSidebearingBy10", "Decrease Left Sidebearing by 10", Nudge::Left, -1.0, Step::Ten)),
        nudge_spec!("spacing.increaseRightSidebearing", "Increase Right Sidebearing", "Cmd+Right", "add `amount` (default 1) units of space right of each glyph's outline by widening it", true, |s, v| nudge(s, v, "spacing.increaseRightSidebearing", "Increase Right Sidebearing", Nudge::Right, 1.0, Step::Amount)),
        nudge_spec!("spacing.increaseRightSidebearingBy10", "Increase Right Sidebearing by 10", "Cmd+Shift+Right", "add 10 units of space right of each glyph's outline by widening it", false, |s, v| nudge(s, v, "spacing.increaseRightSidebearingBy10", "Increase Right Sidebearing by 10", Nudge::Right, 1.0, Step::Ten)),
        nudge_spec!("spacing.decreaseRightSidebearing", "Decrease Right Sidebearing", "Cmd+Left", "remove `amount` (default 1) units of space right of each glyph's outline by narrowing it", true, |s, v| nudge(s, v, "spacing.decreaseRightSidebearing", "Decrease Right Sidebearing", Nudge::Right, -1.0, Step::Amount)),
        nudge_spec!("spacing.decreaseRightSidebearingBy10", "Decrease Right Sidebearing by 10", "Cmd+Shift+Left", "remove 10 units of space right of each glyph's outline by narrowing it", false, |s, v| nudge(s, v, "spacing.decreaseRightSidebearingBy10", "Decrease Right Sidebearing by 10", Nudge::Right, -1.0, Step::Ten)),
        nudge_spec!("spacing.shiftOutlineLeft", "Shift Outline Left", "Cmd+Ctrl+Left", "move each glyph's outline `amount` (default 1) units left inside its width, which stays", true, |s, v| nudge(s, v, "spacing.shiftOutlineLeft", "Shift Outline Left", Nudge::Shift, -1.0, Step::Amount)),
        nudge_spec!("spacing.shiftOutlineLeftBy10", "Shift Outline Left by 10", "Cmd+Ctrl+Shift+Left", "move each glyph's outline 10 units left inside its width, which stays", false, |s, v| nudge(s, v, "spacing.shiftOutlineLeftBy10", "Shift Outline Left by 10", Nudge::Shift, -1.0, Step::Ten)),
        nudge_spec!("spacing.shiftOutlineRight", "Shift Outline Right", "Cmd+Ctrl+Right", "move each glyph's outline `amount` (default 1) units right inside its width, which stays", true, |s, v| nudge(s, v, "spacing.shiftOutlineRight", "Shift Outline Right", Nudge::Shift, 1.0, Step::Amount)),
        cmd!(
            query "spacing.getDerivedMetrics",
            "Get Derived Metrics",
            [],
            None,
            "{glyph: name, layer?: id (default: the first master's layer)} whether automatic alignment sets the layer's width and left and right sidebearings, and the values it gives them: the advances of the base components (marks attached by anchors do not count) plus the offsets of the `=+N` and `=-N` keys, which are listed as a field shows them. Values are null when the layer is not aligned, and a sidebearing is null when the bases draw nothing → {glyph, layer, aligned: bool, width, left, right, offsets: {left: key | null, right: key | null}, error?: why the components cannot be aligned}",
            has_doc,
            get_derived_metrics
        )
        .targets(&[TargetKind::Layer]),
        nudge_spec!("spacing.shiftOutlineRightBy10", "Shift Outline Right by 10", "Cmd+Ctrl+Shift+Right", "move each glyph's outline 10 units right inside its width, which stays", false, |s, v| nudge(s, v, "spacing.shiftOutlineRightBy10", "Shift Outline Right by 10", Nudge::Shift, 1.0, Step::Ten)),
    ]
}

// ── The setters ────────────────────────────────────────────────────────────────────────────────

fn set_left(s: &mut Session, v: &Value) -> Result<Value> {
    set_metric(s, v, "spacing.setLeftSidebearing", "Set Left Sidebearing", Field::Left)
}

fn set_right(s: &mut Session, v: &Value) -> Result<Value> {
    set_metric(s, v, "spacing.setRightSidebearing", "Set Right Sidebearing", Field::Right)
}

fn set_width(s: &mut Session, v: &Value) -> Result<Value> {
    set_metric(s, v, "spacing.setWidth", "Set Width", Field::Width)
}

fn set_top(s: &mut Session, v: &Value) -> Result<Value> {
    set_metric(s, v, "spacing.setTopSidebearing", "Set Top Sidebearing", Field::Top)
}

fn set_bottom(s: &mut Session, v: &Value) -> Result<Value> {
    set_metric(s, v, "spacing.setBottomSidebearing", "Set Bottom Sidebearing", Field::Bottom)
}

// ── The shortcuts ──────────────────────────────────────────────────────────────────────────────

/// Which edge a shortcut moves.
#[derive(Clone, Copy)]
enum Nudge {
    /// The left edge of the outline: contents and width move together.
    Left,
    /// The right edge of the advance: the width.
    Right,
    /// The contents inside an unchanged width.
    Shift,
}

#[derive(Clone, Copy)]
enum Step {
    /// `amount`, 1 by default.
    Amount,
    /// Always 10.
    Ten,
}

fn nudge(s: &mut Session, v: &Value, id: &'static str, label: &str, edge: Nudge, sign: f64, step: Step) -> Result<Value> {
    let p = Params::new(id, v)?;
    let font = s.font()?;
    let mut names = glyph_names(&p, font)?;
    let layer = layer_id(&p, font)?;
    let amount = match step {
        Step::Ten => 10.0,
        Step::Amount => p.opt_f64("amount")?.unwrap_or(1.0),
    };
    if amount.abs() > MAX_AMOUNT {
        return Err(p.bad(format!("`amount` must be between -{MAX_AMOUNT} and {MAX_AMOUNT}, got {amount}")));
    }
    let d = sign * amount;
    let vertical = p.bool_or("vertical", false)?;
    let keep = p.bool_or("keepComposites", false)?;
    let mut widths = Map::new();
    let mut vertical_widths = Map::new();
    let mut moved_glyphs = Vec::new();
    let mut skipped = take_locked(font, &mut names);
    let data = s.glyph_data()?;
    s.edit(label, |font| {
        let both = BothGuides::of(font);
        for name in &names {
            if vertical {
                let (g, l) = find_layer(&p, font, name, &layer)?;
                let height = spacing::glyph_metric(font, g, l, Field::VertWidth).map_err(|e| p.bad(format!("glyph `{name}`: {e}")))?;
                let mut g = font.glyph_mut(name)?;
                let l = g.layers.iter_mut().find(|l| l.id == layer).ok_or_else(|| p.bad(format!("glyph `{name}` has no layer `{layer}`")))?;
                let moved = match edge {
                    Nudge::Left => apply(l, Field::Top, d, height, both),
                    Nudge::Right => apply(l, Field::Bottom, d, height, both),
                    // Moving the box up moves the outline down inside it.
                    Nudge::Shift => apply(l, Field::VertOrigin, -d, height, both),
                };
                moved.map_err(|e| p.bad(format!("glyph `{name}`: {e}")))?;
                widths.insert(name.clone(), json!(l.width));
                vertical_widths.insert(name.clone(), json!(l.info.vert_width.or(height)));
                moved_glyphs.push(name.clone());
                continue;
            }
            // Alignment would put the components and the width back at once.
            let aligned = |g: &Glyph| g.layers.iter().find(|l| l.id == layer).is_some_and(|l| spacing::derives_metrics(font, &data, g, l));
            if font.glyph(name).is_some_and(|g| aligned(g)) {
                skipped.push(name.clone());
                continue;
            }
            let mut g = font.glyph_mut(name)?;
            let l = g.layers.iter_mut().find(|l| l.id == layer).ok_or_else(|| p.bad(format!("glyph `{name}` has no layer `{layer}`")))?;
            let moved = match edge {
                Nudge::Left => shift_with_right_edge(l, d, both).and_then(|()| set_layer_width(l, l.width + d)),
                Nudge::Right => {
                    let before = l.width;
                    set_layer_width(l, l.width + d).map(|()| follow_width(l, before, both))
                }
                Nudge::Shift => shift_layer(l, d, both),
            };
            moved.map_err(|e| p.bad(format!("glyph `{name}`: {e}")))?;
            widths.insert(name.clone(), json!(l.width));
            if !matches!(edge, Nudge::Right) {
                move_color_layers(&mut g, &layer, d, matches!(edge, Nudge::Left), both).map_err(|e| p.bad(format!("glyph `{name}`: {e}")))?;
            }
            moved_glyphs.push(name.clone());
            drop(g);
            if keep && !matches!(edge, Nudge::Right) {
                hold_parts(font, &data, name, &layer, d).map_err(|e| p.bad(e))?;
            }
        }
        Ok(())
    })?;
    let mut out = json!({ "glyphs": moved_glyphs, "layer": layer, "widths": widths, "skipped": skipped });
    if let (true, Some(o)) = (vertical, out.as_object_mut()) {
        o.insert("verticalWidths".into(), Value::Object(vertical_widths));
    }
    Ok(out)
}
