//! The canvas's colours and sizes: the one place that holds their values.
//!
//! The colours and the handle size that Settings › Appearance lists come from the user's settings
//! (`appearance.color.<item>.light`/`.dark`, `appearance.handleSize`); their defaults are the setting defaults in
//! `glyphcraft_engine::settings`, except the ones that go with the theme ([`from_theme`]): the canvas, the outline, the
//! metric lines and the words of the Kerning window. The set used is the one of the appearance the canvas is drawn in
//! (`app::appearance`); the colours no setting covers come from the theme too where they are shades of its paper and
//! ink, and have a fixed value here where they mean something. Node, handle and anchor sizes scale with the handle-size step.
//! `appearance.guideOpacity` fades alignment zones and guides; [`HEIGHT_OPACITY`] fades metric lines and their names.

use egui::Color32;
use glyphcraft_engine::color::export;
use glyphcraft_engine::model::Master;
use glyphcraft_engine::settings::{COLOR_PREFIX, UserSettings};

use crate::places::tokens::Look;

use super::overlays::tokens::OverlayTokens;
use super::text::tokens::TextTokens;
use super::tools::tokens::ToolTokens;

/// The master custom parameters that colour the canvas while their master is the active one.
pub const MASTER_BACKGROUND: &str = "Master Background Color";
pub const MASTER_BACKGROUND_DARK: &str = "Master Background Color Dark";

/// The setting with the opacity of the metric lines, on top of that of their colour.
pub const HEIGHT_OPACITY: &str = "appearance.guideOpacity.metricLines";

/// The canvas's colours and sizes for one appearance.
#[derive(Clone, Debug, PartialEq)]
pub struct Tokens {
    /// The canvas behind the glyphs (`appearance.color.canvas`).
    pub canvas: Color32,
    /// The active master's background (Master Background Color, or its Dark form on a dark canvas), painted over
    /// `canvas`; `None` when the master sets none it can be read from.
    pub master_canvas: Option<Color32>,
    /// The edited layer's outline (`appearance.color.foregroundStroke`).
    pub outline: Color32,
    /// The paths as drawn under a composite that strokes or masks change.
    pub source_outline: Color32,
    pub metric_line: Color32,
    pub metric_name: Color32,
    /// Alignment zones, as bands (`appearance.color.alignmentZones`).
    pub zone_fill: Color32,
    /// Corner on-curve nodes (`appearance.color.cornerNodes`).
    pub node_corner: Color32,
    /// Smooth on-curve nodes (`appearance.color.smoothNodes`).
    pub node_smooth: Color32,
    pub node_handle: Color32,
    pub handle_line: Color32,
    /// The strokes across the ends of an open path, and the triangle at its first node.
    pub open_end: Color32,
    pub open_end_start: Color32,
    pub duplicate_node: Color32,
    /// Behind a node on a metric line (diamond) or in an alignment zone (circle).
    pub metric_highlight: Color32,
    /// Extra Nodes: where paths cross.
    pub extra_node: Color32,
    pub component_aligned: Color32,
    pub component_manual: Color32,
    pub component_shiftable: Color32,
    pub component_placeholder: Color32,
    /// The box and the character of a part that is not drawn yet.
    pub component_to_draw: Color32,
    /// The number of its character, in its box.
    pub component_to_draw_number: Color32,
    pub anchor: Color32,
    /// The faint band along a corner or cap component's fitted outline.
    pub attachment_band: Color32,
    /// The band of a selected corner component.
    pub attachment_band_selected: Color32,
    /// The other side of the layer under Show Background (`appearance.color.backgroundStroke`).
    pub background_outline: Color32,
    /// Another visible layer of the glyph (`appearance.color.otherLayersStroke`).
    pub visible_layer_outline: Color32,
    /// The reference font's glyph behind the outline (`view.setReferenceFont`).
    pub reference_outline: Color32,
    /// Laid over the canvas while the background is the side being edited.
    pub background_tint: Color32,
    /// Text mode's tint of a gap the kerning closes (`appearance.color.kerningNegative`).
    pub kerning_negative: Color32,
    /// Text mode's tint of a gap the kerning opens (`appearance.color.kerningPositive`).
    pub kerning_positive: Color32,
    /// A group's name in the Kerning window (`appearance.color.kerningGroupText`).
    pub kerning_group_text: Color32,
    /// A glyph's name in the Kerning window (`appearance.color.kerningGlyphText`).
    pub kerning_glyph_text: Color32,
    /// How opaque guides are drawn, from 0 to 1 (`appearance.guideOpacity`); the zone colour above already carries it.
    pub guide_opacity: f32,
    /// That of the lines of the heights and their names, which Guide Opacity does not fade.
    pub height_opacity: f32,

    pub outline_width: f32,
    pub source_outline_width: f32,
    pub metric_line_width: f32,
    pub handle_line_width: f32,
    /// Side of a corner node.
    pub node_size: f32,
    pub smooth_node_radius: f32,
    pub handle_radius: f32,
    pub start_arrow_size: f32,
    pub open_end_length: f32,
    pub duplicate_node_radius: f32,
    pub metric_highlight_size: f32,
    pub extra_node_radius: f32,
    pub component_outline_width: f32,
    /// The outline of a selected component.
    pub component_selected_width: f32,
    /// How opaque the fill of a component in its state's colour is, from 0 to 1.
    pub component_fill_opacity: f32,
    /// How opaque the mark cloud is, from 0 to 1, and the outlines of its marks on the edited glyph.
    pub mark_cloud_opacity: f32,
    pub mark_cloud_outline_opacity: f32,
    /// Width and height of an anchor marker.
    pub anchor_size: f32,
    /// Width of the band along a corner or cap component.
    pub attachment_band_width: f32,
    /// Text size of metric names, anchor names and placeholder labels.
    pub label_size: f32,
    /// Room between a line or a marker and its label.
    pub label_gap: f32,
    /// How deep the rulers at the left and at the top of the canvas are, which the labels of the guides keep clear of; 0 without.
    pub metric_name_inset: f32,
    pub background_outline_width: f32,
    pub visible_layer_outline_width: f32,
    pub reference_outline_width: f32,
    /// Share of the canvas left free on each side when a glyph is fitted into it.
    pub fit_margin: f64,
    /// The Master Compatibility view (`canvas::compatibility`).
    pub compat: CompatTokens,
    /// The selection and the tools' overlays.
    pub tools: ToolTokens,
    /// Guides, grids, measurements, annotations, display aids and audit markers.
    pub overlays: OverlayTokens,
    /// The edit view's text.
    pub text: TextTokens,
    /// Nodes, handles and anchors as marks with an edge; `None` draws them solid, each kind in its colour.
    pub hollow: Option<Hollow>,
}

/// Marks with an edge: a square for a corner, a circle for a smooth node, a small circle for a handle, a diamond for an
/// anchor, all with the same inside. A selected one is filled with the tools' `selection`, without a ring. The start of
/// a path is an arrowhead in its direction in place of the square or circle. Metric lines under a node and its zones are
/// not marked, and the inside of the edited glyph is tinted.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hollow {
    pub inside: Color32,
    /// The edge of a corner node and of a smooth one.
    pub node: Color32,
    pub smooth: Color32,
    pub handle: Color32,
    pub node_width: f32,
    pub handle_width: f32,
    /// How much larger a selected node is.
    pub selected_scale: f32,
    /// The edge of an anchor and its name; a selected one has [`Tokens::anchor`] for both.
    pub anchor: Color32,
    pub anchor_width: f32,
    pub anchor_name: Color32,
    /// The inside of the edited glyph.
    pub glyph: Color32,
    /// What keeps the masters from matching ([`super::Unlike`]).
    pub warn: Color32,
    /// The glyph is small: handles only at selected nodes, and the name of an anchor only under the pointer or when it is
    /// selected.
    pub apart: bool,
}

/// The handle-size steps of `appearance.handleSize` and how much each scales nodes, handles and anchors.
pub const HANDLE_SIZES: [(&str, f32); 3] = [("small", 0.75), ("regular", 1.0), ("large", 1.5)];

impl Default for Tokens {
    /// The tokens with every setting at its default.
    fn default() -> Self {
        Tokens::from_settings(&UserSettings::new(), false)
    }
}

impl Tokens {
    /// The tokens for the settings `settings`, in the dark appearance when `dark`.
    pub fn from_settings(settings: &UserSettings, dark: bool) -> Tokens {
        let color = |item: &str, standard: Color32| {
            settings.get(&color_id(item, dark)).ok().and_then(|v| v.as_str().and_then(parse_color)).unwrap_or(standard)
        };
        let step = settings.get("appearance.handleSize").ok().and_then(|v| v.as_str().map(str::to_owned));
        let scale = HANDLE_SIZES.iter().find(|(name, _)| step.as_deref() == Some(*name)).map_or(1.0, |(_, s)| *s);
        let mut tokens = Tokens::standard(dark);
        tokens.canvas = color("canvas", tokens.canvas);
        tokens.outline = color("foregroundStroke", tokens.outline);
        tokens.metric_line = color("metricLines", tokens.metric_line);
        tokens.zone_fill = color("alignmentZones", tokens.zone_fill);
        tokens.node_corner = color("cornerNodes", tokens.node_corner);
        tokens.node_smooth = color("smoothNodes", tokens.node_smooth);
        tokens.background_outline = color("backgroundStroke", tokens.background_outline);
        tokens.visible_layer_outline = color("otherLayersStroke", tokens.visible_layer_outline);
        tokens.kerning_negative = color("kerningNegative", tokens.kerning_negative);
        tokens.kerning_positive = color("kerningPositive", tokens.kerning_positive);
        tokens.kerning_group_text = color("kerningGroupText", tokens.kerning_group_text);
        tokens.kerning_glyph_text = color("kerningGlyphText", tokens.kerning_glyph_text);
        let opacity = guide_opacity(settings);
        tokens.guide_opacity = opacity;
        tokens.height_opacity = height_opacity(settings);
        tokens.metric_line = tokens.metric_line.gamma_multiply(tokens.height_opacity);
        tokens.metric_name = tokens.metric_name.gamma_multiply(tokens.height_opacity);
        tokens.zone_fill = tokens.zone_fill.gamma_multiply(opacity);
        tokens.scale_handles(scale);
        tokens
    }

    /// The tokens for `settings` in the theme that has `look`: the colours the person chose stay, the rest of the paper,
    /// the ink and the lines are the theme's.
    pub fn in_look(settings: &UserSettings, look: &Look) -> Tokens {
        let mut tokens = Tokens::from_settings(settings, look.dark);
        let own = |item: &str, plain: Color32| in_theme(settings, item, look).unwrap_or(plain);
        tokens.canvas = own("canvas", tokens.canvas);
        tokens.outline = own("foregroundStroke", tokens.outline);
        tokens.kerning_group_text = own("kerningGroupText", tokens.kerning_group_text);
        tokens.kerning_glyph_text = own("kerningGlyphText", tokens.kerning_glyph_text);
        tokens.source_outline = look.pale;
        tokens.component_to_draw = look.pale;
        tokens.component_to_draw_number = look.quiet;
        tokens.metric_line = metric_line(settings, look);
        tokens.metric_name = look.quiet.gamma_multiply(tokens.height_opacity);
        tokens.node_handle = look.dot;
        tokens.handle_line = look.dot;
        tokens.component_manual = look.dot;
        tokens
    }

    /// Multiplies every node, handle and anchor size by `scale`.
    fn scale_handles(&mut self, scale: f32) {
        for size in [
            &mut self.node_size,
            &mut self.smooth_node_radius,
            &mut self.handle_radius,
            &mut self.start_arrow_size,
            &mut self.duplicate_node_radius,
            &mut self.metric_highlight_size,
            &mut self.extra_node_radius,
            &mut self.anchor_size,
        ] {
            *size *= scale;
        }
    }

    /// The values the settings do not cover, and the fallbacks for those they do, in the dark appearance when `dark`.
    fn standard(dark: bool) -> Tokens {
        let light = Tokens::standard_light();
        if !dark {
            return light;
        }
        Tokens {
            canvas: Color32::from_rgb(0x1e, 0x1e, 0x1e),
            kerning_group_text: Color32::from_rgb(0x6e, 0xa8, 0xff),
            kerning_glyph_text: Color32::from_rgb(0xe0, 0xb4, 0x45),
            outline: Color32::from_rgb(0xe6, 0xe6, 0xe6),
            source_outline: Color32::from_rgb(0x5a, 0x5a, 0x5a),
            component_to_draw: Color32::from_rgb(0x5a, 0x5a, 0x5a),
            component_to_draw_number: Color32::from_rgb(0xa0, 0xa0, 0xa0),
            metric_line: Color32::from_rgb(0x41, 0x46, 0x4b),
            metric_name: Color32::from_rgb(0x8c, 0x96, 0xa4),
            node_handle: Color32::from_rgb(0xa0, 0xa0, 0xa0),
            handle_line: Color32::from_rgb(0x70, 0x70, 0x70),
            component_manual: Color32::from_rgb(0xa0, 0xa0, 0xa0),
            // Editing the background lifts the dark canvas a little, where a darker tint would not show.
            background_tint: Color32::from_rgba_unmultiplied(0xff, 0xff, 0xff, 0x10),
            ..light
        }
    }

    fn standard_light() -> Tokens {
        Tokens {
            canvas: Color32::from_rgb(0xf4, 0xf4, 0xf4),
            master_canvas: None,
            outline: Color32::from_rgb(0x20, 0x20, 0x20),
            source_outline: Color32::from_rgb(0xb4, 0xb4, 0xb4),
            metric_line: Color32::from_rgb(0xcf, 0xd3, 0xd7),
            metric_name: Color32::from_rgb(0x80, 0x88, 0x94),
            zone_fill: Color32::from_rgba_unmultiplied(0x9a, 0xb8, 0xdc, 0x38),
            node_corner: Color32::from_rgb(0x2d, 0x6c, 0xdf),
            node_smooth: Color32::from_rgb(0x2f, 0xa8, 0x4f),
            node_handle: Color32::from_rgb(0x88, 0x88, 0x88),
            handle_line: Color32::from_rgb(0xa8, 0xa8, 0xa8),
            open_end: Color32::from_rgb(0x1e, 0x7b, 0xe6),
            open_end_start: Color32::from_rgb(0x8c, 0xc4, 0xf5),
            duplicate_node: Color32::from_rgb(0xe0, 0x30, 0x30),
            metric_highlight: Color32::from_rgb(0xdc, 0xc4, 0x8c),
            extra_node: Color32::from_rgb(0x9a, 0x5c, 0xd0),
            component_aligned: Color32::from_rgb(0x3c, 0xa0, 0x50),
            component_manual: Color32::from_rgb(0x8c, 0x8c, 0x8c),
            component_shiftable: Color32::from_rgb(0x3c, 0x78, 0xd8),
            component_placeholder: Color32::from_rgb(0xd0, 0x40, 0x40),
            component_to_draw: Color32::from_rgb(0xb4, 0xb4, 0xb4),
            component_to_draw_number: Color32::from_rgb(0x6e, 0x6e, 0x6e),
            anchor: Color32::from_rgb(0xe8, 0x8a, 0x1a),
            attachment_band: Color32::from_rgba_unmultiplied(0x50, 0x96, 0xf0, 0x40),
            attachment_band_selected: Color32::from_rgba_unmultiplied(0x50, 0x96, 0xf0, 0xb0),
            background_outline: Color32::from_rgba_unmultiplied(0xe0, 0x40, 0x40, 0x90),
            visible_layer_outline: Color32::from_rgba_unmultiplied(0x2d, 0x8c, 0xeb, 0xb0),
            reference_outline: Color32::from_rgba_unmultiplied(0x30, 0xa0, 0x60, 0xa0),
            background_tint: Color32::from_rgba_unmultiplied(0x00, 0x00, 0x00, 0x18),
            kerning_negative: Color32::from_rgba_unmultiplied(0x8c, 0xc8, 0xf5, 0x90),
            kerning_positive: Color32::from_rgba_unmultiplied(0xf5, 0xdc, 0x46, 0xa0),
            kerning_group_text: Color32::from_rgb(0x1c, 0x5f, 0xd0),
            kerning_glyph_text: Color32::from_rgb(0x8f, 0x65, 0x00),
            guide_opacity: 1.0,
            height_opacity: 1.0,
            outline_width: 1.5,
            source_outline_width: 1.0,
            metric_line_width: 1.0,
            handle_line_width: 1.0,
            node_size: 7.0,
            smooth_node_radius: 4.0,
            handle_radius: 2.5,
            start_arrow_size: 11.0,
            open_end_length: 16.0,
            duplicate_node_radius: 7.5,
            metric_highlight_size: 18.0,
            extra_node_radius: 2.5,
            component_outline_width: 2.0,
            component_selected_width: 3.0,
            component_fill_opacity: 0.14,
            mark_cloud_opacity: 0.16,
            mark_cloud_outline_opacity: 0.4,
            anchor_size: 9.0,
            attachment_band_width: 10.0,
            label_size: 10.0,
            label_gap: 4.0,
            metric_name_inset: 0.0,
            background_outline_width: 1.0,
            visible_layer_outline_width: 0.75,
            reference_outline_width: 1.0,
            fit_margin: 0.08,
            compat: CompatTokens::standard(),
            tools: ToolTokens::standard(),
            overlays: OverlayTokens::standard(),
            text: TextTokens::standard(),
            hollow: None,
        }
    }
}

/// The colours and sizes of the Master Compatibility view.
#[derive(Clone, Debug, PartialEq)]
pub struct CompatTokens {
    /// Segments that match, turn more than the warning angle, or do not match.
    pub ok: Color32,
    pub warn: Color32,
    pub bad: Color32,
    /// The lines that join corresponding points across the layers.
    pub line: Color32,
    /// The tints of the shapes, by shape index in turn.
    pub tints: [Color32; 6],
    pub segment_width: f32,
    pub tint_width: f32,
    pub line_width: f32,
    pub label_size: f32,
    /// How far a label sits from its point, in screen points.
    pub label_gap: f32,
    /// Dash and gap lengths of anchor lines and of a dragged line.
    pub dash: f32,
    pub dash_gap: f32,
    /// The checkered fill of components: the side of a square.
    pub checker: f32,
    /// The ends of the lines that can be dragged, and the ring around the one under the pointer.
    pub end_radius: f32,
    pub end_ring_radius: f32,
    /// The lines of the selected nodes and the line end being dragged.
    pub probe: Color32,
}

impl CompatTokens {
    pub fn standard() -> CompatTokens {
        CompatTokens {
            ok: Color32::from_rgb(0x2f, 0xa8, 0x4f),
            warn: Color32::from_rgb(0xe0, 0xb0, 0x20),
            bad: Color32::from_rgb(0xe0, 0x30, 0x30),
            line: Color32::from_rgba_unmultiplied(0x60, 0x60, 0x60, 0xa0),
            tints: [
                Color32::from_rgba_unmultiplied(0x2d, 0x6c, 0xdf, 0x70),
                Color32::from_rgba_unmultiplied(0xe8, 0x8a, 0x1a, 0x70),
                Color32::from_rgba_unmultiplied(0x9a, 0x5c, 0xd0, 0x70),
                Color32::from_rgba_unmultiplied(0x1a, 0xa0, 0xa0, 0x70),
                Color32::from_rgba_unmultiplied(0xd0, 0x40, 0x90, 0x70),
                Color32::from_rgba_unmultiplied(0x80, 0x80, 0x20, 0x70),
            ],
            segment_width: 2.0,
            tint_width: 4.0,
            line_width: 1.0,
            label_size: 10.0,
            label_gap: 4.0,
            dash: 4.0,
            dash_gap: 3.0,
            checker: 8.0,
            end_radius: 3.5,
            end_ring_radius: 7.0,
            probe: Color32::from_rgb(0xf0, 0x8c, 0x1e),
        }
    }

    /// The tint of shape `index`, opaque when `solid`.
    pub fn tint(&self, index: usize, solid: bool) -> Color32 {
        let base = self.tints.get(index % self.tints.len()).copied().unwrap_or(self.line);
        if solid { Color32::from_rgb(base.r(), base.g(), base.b()) } else { base }
    }
}

/// The setting id of the colour `item`, in the dark set when `dark`.
pub fn color_id(item: &str, dark: bool) -> String {
    format!("{COLOR_PREFIX}{item}.{}", if dark { "dark" } else { "light" })
}

/// What the theme that has `look` gives the colour `item` while the person chose none; `None` for a colour that is the
/// same under every theme.
pub fn from_theme(item: &str, look: &Look) -> Option<Color32> {
    match item {
        "canvas" => Some(look.paper),
        "foregroundStroke" => Some(look.ink),
        "metricLines" => Some(look.level),
        "kerningGroupText" => Some(look.hold),
        "kerningGlyphText" => Some(look.warn),
        _ => None,
    }
}

/// The colour `item` the person chose for the dark set when `dark`, else for the light one.
pub fn chosen(settings: &UserSettings, item: &str, dark: bool) -> Option<Color32> {
    settings.stored().get(&color_id(item, dark)).and_then(|v| v.as_str()).and_then(parse_color)
}

/// The colour `item` under the theme that has `look`: the one the person chose, else the theme's.
pub fn in_theme(settings: &UserSettings, item: &str, look: &Look) -> Option<Color32> {
    chosen(settings, item, look.dark).or_else(|| from_theme(item, look))
}

/// The lines of the heights under the theme that has `look`, faded by their own opacity: the same wherever they are drawn.
pub fn metric_line(settings: &UserSettings, look: &Look) -> Color32 {
    in_theme(settings, "metricLines", look).unwrap_or(look.level).gamma_multiply(height_opacity(settings))
}

/// `appearance.guideOpacity` as a share of 1.
fn guide_opacity(settings: &UserSettings) -> f32 {
    opacity(settings, "appearance.guideOpacity")
}

/// [`HEIGHT_OPACITY`] as a share of 1.
fn height_opacity(settings: &UserSettings) -> f32 {
    opacity(settings, HEIGHT_OPACITY)
}

fn opacity(settings: &UserSettings, id: &str) -> f32 {
    let percent = settings.get(id).ok().and_then(|v| v.as_f64()).filter(|p| p.is_finite()).unwrap_or(100.0);
    #[allow(clippy::cast_possible_truncation)]
    let share = (percent.clamp(0.0, 100.0) / 100.0) as f32;
    share
}

/// The canvas colour `master` sets for the dark appearance when `dark`, else for the light one: its Master Background
/// Color Dark or Master Background Color, read as `R,G,B[,A]` from 0 to 255 or `#RRGGBB[AA]`. A value that cannot be
/// read sets nothing, and the dark canvas does not fall back to the light value.
pub fn master_background(master: &Master, dark: bool) -> Option<Color32> {
    let name = if dark { MASTER_BACKGROUND_DARK } else { MASTER_BACKGROUND };
    let c = master.params.get(name).and_then(export::master_color)?;
    Some(Color32::from_rgba_unmultiplied(c.r, c.g, c.b, c.a))
}

/// A colour setting's value: `#rrggbb` or `#rrggbbaa`.
pub fn parse_color(text: &str) -> Option<Color32> {
    let hex = text.strip_prefix('#')?;
    if !hex.is_ascii() || !(hex.len() == 6 || hex.len() == 8) {
        return None;
    }
    let byte = |i: usize| hex.get(i..i + 2).and_then(|b| u8::from_str_radix(b, 16).ok());
    let alpha = if hex.len() == 8 { byte(6)? } else { 0xff };
    Some(Color32::from_rgba_unmultiplied(byte(0)?, byte(2)?, byte(4)?, alpha))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn stored_colours_and_handle_size_reach_the_tokens() {
        let standard = Tokens::default();
        let mut settings = UserSettings::new();
        settings.set("appearance.color.cornerNodes.light", json!("#ff000080")).unwrap();
        settings.set("appearance.handleSize", json!("large")).unwrap();
        let tokens = Tokens::from_settings(&settings, false);
        assert_eq!(tokens.node_corner, Color32::from_rgba_unmultiplied(0xff, 0, 0, 0x80));
        assert_eq!(tokens.node_size, standard.node_size * 1.5);
        assert_eq!(tokens.node_smooth, standard.node_smooth, "an unset color keeps its default");
        assert_eq!(Tokens::from_settings(&settings, true).node_corner, standard.node_corner, "the dark value is separate");
    }

    #[test]
    fn kerning_colours_and_guide_opacity_reach_the_tokens() {
        let standard = Tokens::default();
        let mut settings = UserSettings::new();
        settings.set("appearance.color.kerningPositive.dark", json!("#00ff00")).unwrap();
        settings.set("appearance.guideOpacity", json!(50)).unwrap();
        let light = Tokens::from_settings(&settings, false);
        let dark = Tokens::from_settings(&settings, true);
        assert_eq!(dark.kerning_positive, Color32::from_rgb(0, 0xff, 0));
        assert_eq!(light.kerning_positive, standard.kerning_positive, "the light value is separate");
        assert_eq!(light.kerning_negative, standard.kerning_negative);
        assert_eq!(light.guide_opacity, 0.5);
        assert!(light.metric_line == standard.metric_line && light.zone_fill.a() < standard.zone_fill.a());
        let hints = crate::canvas::hinting::tokens::HintTokens::with_opacity(light.guide_opacity);
        assert!(hints.ps_vertical.a() < crate::canvas::hinting::tokens::HintTokens::standard().ps_vertical.a(), "hint bands fade too");
        assert_eq!(standard.guide_opacity, 1.0);
        assert_eq!(standard.metric_line, Tokens::standard(false).metric_line, "full opacity leaves the colors alone");
    }

    /// The canvas and the ink are the theme's until the person chooses a colour; that one stays under every theme.
    #[test]
    fn a_chosen_colour_stays_and_the_rest_follows_the_theme() {
        use crate::places::tokens::{DARK, LIGHT};

        let theme = Look { paper: DARK.hold, ink: LIGHT.bad, ..DARK };
        let mut settings = UserSettings::new();
        let plain = Tokens::in_look(&settings, &theme);
        assert_eq!((plain.canvas, plain.outline), (theme.paper, theme.ink));
        assert_eq!(plain.node_corner, Tokens::from_settings(&settings, true).node_corner, "a colour with a meaning");
        // The default written out is a choice too.
        settings.set("appearance.color.canvas.dark", json!("#1e1e1e")).unwrap();
        settings.set("appearance.color.foregroundStroke.light", json!("#ff0000")).unwrap();
        let chosen = Tokens::in_look(&settings, &theme);
        assert_eq!((chosen.canvas, chosen.outline), (Color32::from_rgb(0x1e, 0x1e, 0x1e), theme.ink), "the light set is separate");
    }

    /// One colour for the lines of the heights: the theme's until the person chooses one, light and dark apart, under every
    /// theme, with their own opacity on top, and the theme's again after a reset.
    #[test]
    fn the_metric_lines_have_the_chosen_colour_or_that_of_the_theme() {
        use crate::places::tokens::{DARK, LIGHT};

        let other = Look { level: LIGHT.bad, ..LIGHT };
        let mut settings = UserSettings::new();
        assert_eq!([LIGHT, DARK, other].map(|look| metric_line(&settings, &look)), [LIGHT.level, DARK.level, LIGHT.bad]);
        // What the engine calls the default is what our theme draws.
        assert_eq!([false, true].map(|dark| Tokens::from_settings(&settings, dark).metric_line), [LIGHT.level, DARK.level]);

        let red = Color32::from_rgb(0xff, 0, 0);
        settings.set("appearance.color.metricLines.light", json!("#ff0000")).unwrap();
        assert_eq!([LIGHT, DARK, other].map(|look| metric_line(&settings, &look)), [red, DARK.level, red]);
        assert_eq!(Tokens::in_look(&settings, &other).metric_line, red);
        settings.set("appearance.guideOpacity", json!(20)).unwrap();
        assert_eq!(metric_line(&settings, &LIGHT), red, "Guide Opacity leaves them");
        settings.set("appearance.guideOpacity.metricLines", json!(50)).unwrap();
        assert_eq!(metric_line(&settings, &LIGHT), red.gamma_multiply(0.5));
        assert_eq!(Tokens::in_look(&settings, &DARK).metric_line, DARK.level.gamma_multiply(0.5));

        settings.set("appearance.color.metricLines.light", serde_json::Value::Null).unwrap();
        settings.set("appearance.guideOpacity.metricLines", serde_json::Value::Null).unwrap();
        assert_eq!(metric_line(&settings, &other), LIGHT.bad);
    }

    /// The two sets have their own canvas and outline defaults, and a stored corner-node colour reaches the tokens in
    /// the set it was stored for.
    #[test]
    fn each_appearance_takes_its_own_colour_set() {
        let standard = UserSettings::new();
        let light = Tokens::from_settings(&standard, false);
        let dark = Tokens::from_settings(&standard, true);
        assert_eq!(light.canvas, Color32::from_rgb(0xf4, 0xf4, 0xf4));
        assert_eq!(dark.canvas, Color32::from_rgb(0x1e, 0x1e, 0x1e));
        assert_eq!(dark.outline, Color32::from_rgb(0xe6, 0xe6, 0xe6));
        assert_eq!(dark.node_corner, light.node_corner, "the node colors share one default");
        let mut settings = UserSettings::new();
        settings.set("appearance.color.cornerNodes.dark", json!("#11223344")).unwrap();
        settings.set("appearance.color.canvas.light", json!("#ffffff")).unwrap();
        assert_eq!(Tokens::from_settings(&settings, true).node_corner, Color32::from_rgba_unmultiplied(0x11, 0x22, 0x33, 0x44));
        assert_eq!(Tokens::from_settings(&settings, false).node_corner, light.node_corner);
        assert_eq!(Tokens::from_settings(&settings, false).canvas, Color32::WHITE);
        assert_eq!(Tokens::from_settings(&settings, true).canvas, dark.canvas);
    }
}
