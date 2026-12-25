//! The canvas in the look of the window: its tokens with the colours of [`Look`]. A colour the person chose in the settings
//! stays.

use egui::Color32;
use glyphcraft_engine::settings::UserSettings;

use crate::canvas::hinting::tokens::HintTokens;
use crate::canvas::tokens::{Hollow, Tokens, chosen};
use crate::places::edit::layers::{self, DrawsOn};
use crate::places::tokens::{Look, size};

/// What Edit draws the colour items `items` with under `settings` in `look`, for the settings to show: the colours of
/// [`tokens`], and for the canvas the chosen one, which Edit lays on the paper, else the paper's. `None` for an item Edit
/// has no use for.
pub fn drawn<const N: usize>(settings: &UserSettings, look: &Look, items: [&str; N]) -> [Option<Color32>; N] {
    let t = tokens(&Tokens::in_look(settings, look), look, false);
    items.map(|item| match item {
        "canvas" => Some(chosen(settings, "canvas", look.dark).unwrap_or(look.paper)),
        "foregroundStroke" => Some(t.outline),
        "cornerNodes" => Some(t.node_corner),
        "smoothNodes" => Some(t.node_smooth),
        "metricLines" => Some(t.metric_line),
        "backgroundStroke" => Some(t.background_outline),
        "otherLayersStroke" => Some(t.visible_layer_outline),
        _ => None,
    })
}

/// `from`, the canvas's tokens, with the colours and weights of the window. `rulers`: they show.
pub fn tokens(from: &Tokens, look: &Look, rulers: bool) -> Tokens {
    let plain = Tokens::from_settings(&UserSettings::new(), look.dark);
    let own = |now: Color32, plain: Color32, new: Color32| if now == plain { new } else { now };
    let mut t = from.clone();
    t.canvas = own(from.canvas, plain.canvas, look.paper);
    t.outline = own(from.outline, plain.outline, look.ink);
    t.zone_fill = own(from.zone_fill, plain.zone_fill, look.hair.gamma_multiply(0.5));
    // Under this look a node has the accent, of whatever kind it is, until the person chooses a colour for the kind.
    t.node_corner = own(from.node_corner, plain.node_corner, look.hold);
    t.node_smooth = own(from.node_smooth, plain.node_smooth, look.hold);
    t.metric_name = look.quiet.gamma_multiply(from.height_opacity);
    t.label_size = size::CAPTION;
    t.metric_name_inset = if rulers { crate::places::shared::rulers::band() } else { 0.0 };
    t.source_outline = look.pale;
    t.outline_width = 1.3;
    t.handle_line = look.between;
    t.open_end = look.hold;
    t.open_end_start = look.hold;
    t.duplicate_node = look.bad;
    t.component_aligned = look.ink;
    t.component_manual = look.ink;
    t.component_shiftable = look.ink;
    t.component_placeholder = look.bad;
    t.component_to_draw = look.pale;
    t.component_to_draw_number = look.quiet;
    t.component_outline_width = t.outline_width;
    t.component_selected_width = 2.2;
    t.component_fill_opacity = 0.0;
    t.anchor = look.hold;
    t.anchor_size = 12.0;
    t.handle_radius *= 1.2;
    t.hollow = Some(Hollow {
        inside: look.paper,
        node: t.node_corner,
        smooth: t.node_smooth,
        handle: look.between,
        node_width: 1.2,
        handle_width: 1.1,
        selected_scale: 1.15,
        anchor: look.marks[1],
        anchor_width: 1.5,
        anchor_name: look.quiet,
        glyph: look.pale.gamma_multiply(0.55),
        warn: look.warn,
        apart: false,
    });

    t.tools.selection = look.hold;
    t.tools.marquee_fill = look.hold.gamma_multiply(0.08);
    t.tools.marquee_stroke = look.hold;
    t.tools.snap_line = look.hold;
    t.tools.hover_point = look.hold;
    t.tools.measure_ruler = look.hold;
    t.tools.draw_preview = look.hold;
    t.tools.adds = look.hold;
    t.tools.removes = look.bad;
    t.tools.eraser = look.quiet;
    t.tools.sign_back = look.paper;
    t.tools.component_marker = look.hold.gamma_multiply(0.45);
    t.tools.locked_point = look.bad;
    t.tools.knife_line = look.bad;
    t.tools.bounding_box = look.dot;
    t.tools.transform_origin = look.hold;
    t.tools.smart_handle = look.quiet;
    t.tools.badge_fill = look.text;
    t.tools.badge_text = look.paper;

    t.overlays.guide_local = look.hold.gamma_multiply(0.6);
    t.overlays.guide_global = look.hold.gamma_multiply(0.6);
    t.overlays.guide_name_size = size::CAPTION;
    t.overlays.grid_line = look.hair;
    t.overlays.cjk_grid = look.pale;
    t.overlays.measure_on_curve = look.text;
    t.overlays.measure_off_curve = look.quiet;
    t.overlays.measure_delta = look.hold;
    t.overlays.measure_ruler = look.hold;
    t.overlays.measure_label_size = size::CAPTION;
    t.overlays.audit_fail = look.bad;
    t.overlays.audit_warn = look.warn;
    t.overlays.audit_info = look.hold;
    t.overlays.ghost = look.pale;

    t.text.selection = look.soft;
    t.text.cursor = look.hold;
    t.text.cursor_width = 2.0;
    t.text.glyph = look.ink;
    t.text.metrics_label = look.quiet;
    t.text.metrics_label_size = size::SMALL;
    t
}

/// The marks of a glyph with little room: smaller nodes and anchors, and only what is needed of handles and names.
pub fn small(t: &mut Tokens) {
    t.node_size *= 5.0 / 7.0;
    t.smooth_node_radius *= 5.0 / 8.0;
    t.start_arrow_size *= 0.75;
    t.anchor_size *= 8.0 / 12.0;
    if let Some(hollow) = &mut t.hollow {
        hollow.selected_scale = 6.0 / 5.0;
        hollow.apart = true;
    }
}

/// The strength of the bar of a hint, and of a selected one.
const BAR: f32 = 0.24;
const BAR_SELECTED: f32 = 0.5;
/// How far a bar sticks out of the letter, in points.
const BAR_OUT: f32 = 14.0;

/// The PostScript hints: bars of one color as long as the letter.
pub fn hint_tokens(from: &HintTokens, look: &Look) -> HintTokens {
    let bar = look.marks[0];
    let quiet = bar.gamma_multiply(BAR);
    HintTokens {
        ps_horizontal: quiet,
        ps_vertical: quiet,
        ps_ghost: quiet,
        ps_beam: Some(BAR_OUT),
        ps_bar_selected: Some((bar.gamma_multiply(BAR_SELECTED), look.hold)),
        ps_badge: look.quiet,
        ps_badge_selected: look.hold,
        ps_badge_text: look.paper,
        ps_marker: look.hold,
        ps_warning: look.bad,
        ..*from
    }
}

/// What one draws in the background has the color it shows behind the glyph, and no filling: the glyph lies under it.
pub fn in_background(t: &mut Tokens, look: &Look, on: DrawsOn) {
    t.outline = match on {
        DrawsOn::Outline => look.marks[1],
        DrawsOn::Layer => layers::own_color(look),
    };
    (t.component_aligned, t.component_manual, t.component_shiftable) = (t.outline, t.outline, t.outline);
    if let Some(hollow) = &mut t.hollow {
        hollow.glyph = Color32::TRANSPARENT;
    }
}

/// The letter as a pale shape, on which nothing but the hints can be taken.
pub fn under_hints(t: &mut Tokens, look: &Look) {
    t.outline = look.pale;
    t.source_outline = Color32::TRANSPARENT;
    (t.component_aligned, t.component_manual, t.component_shiftable) = (look.pale, look.pale, look.pale);
    if let Some(hollow) = &mut t.hollow {
        hollow.glyph = look.pale;
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::places::tokens::{DARK, LIGHT};

    /// The nodes have the accent until the person chooses a colour for a kind, in the appearance it was chosen for.
    #[test]
    fn a_chosen_colour_of_nodes_shows_in_edit() {
        let mut settings = UserSettings::new();
        let edges = |settings: &UserSettings, look: &Look| {
            let mark = tokens(&Tokens::in_look(settings, look), look, false).hollow.unwrap();
            (mark.node, mark.smooth)
        };
        assert_eq!(edges(&settings, &LIGHT), (LIGHT.hold, LIGHT.hold));
        settings.set("appearance.color.smoothNodes.light", json!("#ff0000")).unwrap();
        assert_eq!(edges(&settings, &LIGHT), (LIGHT.hold, Color32::from_rgb(0xff, 0, 0)));
        assert_eq!(edges(&settings, &DARK), (DARK.hold, DARK.hold));
        // A stored colour that is the one the code falls back to counts as none.
        settings.set("appearance.color.cornerNodes.light", json!("#2d6cdf")).unwrap();
        assert_eq!(edges(&settings, &LIGHT).0, LIGHT.hold);
    }
}
