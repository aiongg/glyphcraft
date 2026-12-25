//! The colours of Settings › Appearance (`settings.appearance`), under the section's other groups (`super::settings_rows`).
//!
//! | Control | Posts |
//! |---|---|
//! | a colour well, light or dark | `settings.set appearance.color.<item>.{light,dark}` as `#RRGGBBAA` |
//! | Standard | `settings.resetColors {}`: both colour sets back to their defaults |
//!
//! A line under the wells says which set the canvas is drawn in (`app::appearance`).

use craft::behavior::ColumnWidth;
use craft::ui::buttons::Button;
use craft::ui::contract::{Show as _, ShowContainer as _};
use craft::ui::display::{Shade, Text};
use craft::ui::layout::empty_cell;
use craft::ui::layout_components::Grid;
use craft::ui::runtime::env::{Env, Label};
use egui::Ui;
use serde_json::json;

use super::settings_rows::{group, note, set};
use crate::app::models::color::{Rgba8, hex, parse_hex};
use crate::app::{GlyphCraftApp, Msg};
use crate::canvas::tokens::{color_id, from_theme};
use crate::panels::attributes::color_field;

craft::ui::words! {
    /// The words of Settings › Appearance.
    pub struct AppearanceWords {
        colors: "glyphcraftAppearance.colors" = "Colors";
        light: "glyphcraftAppearance.light" = "Light";
        dark: "glyphcraftAppearance.dark" = "Dark";
        /// A color of one of the two sets: `Canvas (Dark)`.
        in_set: template "glyphcraftAppearance.inSet" = "{color} ({set})";
        light_in_use: "glyphcraftAppearance.lightInUse" = "The canvas is drawn with the Light colors.";
        dark_in_use: "glyphcraftAppearance.darkInUse" = "The canvas is drawn with the Dark colors.";
        corner_nodes: "glyphcraftAppearance.cornerNodes" = "Corner Nodes";
        smooth_nodes: "glyphcraftAppearance.smoothNodes" = "Smooth Nodes";
        alignment_zones: "glyphcraftAppearance.alignmentZones" = "Alignment Zones";
        metric_lines: "glyphcraftAppearance.metricLines" = "Metric Lines";
        foreground_stroke: "glyphcraftAppearance.foregroundStroke" = "Foreground Layer Stroke";
        background_stroke: "glyphcraftAppearance.backgroundStroke" = "Background Layer Stroke";
        other_layers_stroke: "glyphcraftAppearance.otherLayersStroke" = "Other Layers Stroke";
        canvas: "glyphcraftAppearance.canvas" = "Canvas";
        kerning_negative: "glyphcraftAppearance.kerningNegative" = "Negative Kerning";
        kerning_positive: "glyphcraftAppearance.kerningPositive" = "Positive Kerning";
        kerning_group_text: "glyphcraftAppearance.kerningGroupText" = "Kerning: Groups";
        kerning_glyph_text: "glyphcraftAppearance.kerningGlyphText" = "Kerning: Glyphs";
        standard: "glyphcraftAppearance.standard" = "Standard";
        standard_note: "glyphcraftAppearance.standardNote" = "Standard returns every color, light and dark, to its default.";
    }
}

type ItemWords = fn(&AppearanceWords) -> &Label;

/// The colour items, in the handbook's order, the metric lines (ours) beside the zones: the part of `appearance.color.<item>.<set>` and the row's label.
const ITEMS: [(&str, ItemWords); 12] = [
    ("cornerNodes", |w| &w.corner_nodes),
    ("smoothNodes", |w| &w.smooth_nodes),
    ("alignmentZones", |w| &w.alignment_zones),
    ("metricLines", |w| &w.metric_lines),
    ("foregroundStroke", |w| &w.foreground_stroke),
    ("backgroundStroke", |w| &w.background_stroke),
    ("otherLayersStroke", |w| &w.other_layers_stroke),
    ("canvas", |w| &w.canvas),
    ("kerningNegative", |w| &w.kerning_negative),
    ("kerningPositive", |w| &w.kerning_positive),
    ("kerningGroupText", |w| &w.kerning_group_text),
    ("kerningGlyphText", |w| &w.kerning_glyph_text),
];

/// One colour item's two wells.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ColorRow {
    pub item: &'static str,
    pub light: Option<Rgba8>,
    pub dark: Option<Rgba8>,
}

/// What the section shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AppearanceModel {
    pub colors: Vec<ColorRow>,
    /// The canvas is drawn with the dark set.
    pub canvas_dark: bool,
}

impl AppearanceModel {
    pub fn of(app: &GlyphCraftApp) -> AppearanceModel {
        let settings = app.session.settings();
        // A colour nobody chose shows as the theme draws it.
        let color = |item: &str, dark: bool| {
            let id = color_id(item, dark);
            let themed = if settings.stored().contains_key(&id) { None } else { from_theme(item, app.view.look(dark)) };
            themed.map(|c| c.to_srgba_unmultiplied()).or_else(|| settings.get(&id).ok().and_then(|v| v.as_str().and_then(parse_hex)))
        };
        AppearanceModel {
            colors: ITEMS.iter().map(|(item, _)| ColorRow { item, light: color(item, false), dark: color(item, true) }).collect(),
            canvas_dark: app.models.appearance.edit_view_dark(),
        }
    }
}

/// The colour grid's columns: the item, its light colour, its dark colour.
const COLOR_COLUMNS: [ColumnWidth; 3] = [ColumnWidth::Content, ColumnWidth::Content, ColumnWidth::Content];

/// The colours, under their heading.
pub fn section(ui: &mut Ui, model: &AppearanceModel, sent: &mut Vec<Msg>) {
    let words = Env::of(ui).words::<AppearanceWords>();
    group(ui, "colors", &words.colors, |ui| {
        // One grid, so the wells of every row line up under the Light and Dark headings.
        let _ = Grid::new(&COLOR_COLUMNS).show(ui, |ui, _| {
            empty_cell(ui);
            Text::new(words.light.clone()).shade(Shade::Muted).show(ui);
            Text::new(words.dark.clone()).shade(Shade::Muted).show(ui);
            for (row, (_, label_of)) in model.colors.iter().zip(ITEMS.iter()) {
                let label = label_of(&words);
                Text::new(label.clone()).show(ui);
                for (dark, color, set_name) in [(false, row.light, &words.light), (true, row.dark, &words.dark)] {
                    let well = Label::from(words.in_set.fill(&[("color", label.as_str()), ("set", set_name.as_str())]));
                    if let Some(picked) = color_field(ui, &well, color, ("glyphcraftAppearance.color", row.item, dark)) {
                        sent.push(set(&color_id(row.item, dark), json!(hex(picked))));
                    }
                }
            }
        });
        note(ui, if model.canvas_dark { &words.dark_in_use } else { &words.light_in_use });
        if Button::new(words.standard.clone()).show(ui).clicked() {
            sent.push(Msg::run("settings.resetColors", json!({})));
        }
        note(ui, &words.standard_note);
    });
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::Arc;

    use craft::host::Host;
    use craft::ui::testing::Fixture;
    use egui::{Key, Modifiers};
    use glyphcraft_engine::Session;
    use serde_json::json;

    use super::{AppearanceModel, section};
    use crate::app::{APP, GlyphCraftApp, Msg};

    fn shown(model: AppearanceModel) -> (Fixture, Rc<RefCell<Vec<Msg>>>) {
        let posted = Rc::new(RefCell::new(Vec::<Msg>::new()));
        let seen = Rc::clone(&posted);
        let mut fixture = Fixture::new(move |ui| {
            let mut sent = Vec::new();
            section(ui, &model, &mut sent);
            seen.borrow_mut().extend(sent);
        });
        fixture.settle();
        (fixture, posted)
    }

    /// The section reads the stored settings; a colour typed into a well and Standard post their
    /// commands, and the posted commands change the settings the canvas reads.
    #[test]
    fn appearance_controls_write_their_settings() {
        let mut app = GlyphCraftApp::with_edit_tab(Session::with_document(), Arc::new(Host::builder(APP).build()));
        let model = AppearanceModel::of(&app);
        assert_eq!(model.colors.len(), 12);
        let lines = model.colors.iter().find(|r| r.item == "metricLines").and_then(|r| r.light.zip(r.dark));
        let of = |look: &crate::places::tokens::Look| look.level.to_srgba_unmultiplied();
        assert_eq!(lines, Some((of(&crate::places::tokens::LIGHT), of(&crate::places::tokens::DARK))));
        assert_eq!(
            model.colors.iter().find(|r| r.item == "canvas").and_then(|r| r.dark),
            Some(crate::places::tokens::DARK.paper.to_srgba_unmultiplied())
        );
        assert!(!model.canvas_dark);

        let (mut fixture, posted) = shown(model);
        fixture.room(egui::vec2(700.0, 1400.0)).settle();
        assert!(fixture.texts().iter().any(|t| t.text == "The canvas is drawn with the Light colors."));
        let well = fixture.by_label("Corner Nodes (Dark)").expect("the dark corner-node field");
        fixture.click(&well).key(Key::A, Modifiers::COMMAND).type_text("#ff000080").key(Key::Enter, Modifiers::NONE).settle();
        let standard = fixture.by_label("Standard").expect("Standard");
        fixture.click(&standard).settle();
        let set = |id: &str, value: serde_json::Value| Msg::run("settings.set", json!({ "id": id, "value": value }));
        let expected = vec![set("appearance.color.cornerNodes.dark", json!("#FF000080")), Msg::run("settings.resetColors", json!({}))];
        assert_eq!(*posted.borrow(), expected);

        for msg in [set("appearance.alwaysLightModeEditView", json!(true)), set("appearance.color.cornerNodes.dark", json!("#FF000080"))] {
            app.run_now(msg, false).unwrap();
        }
        app.set_system_dark(true);
        app.drain();
        let model = AppearanceModel::of(&app);
        assert!(!model.canvas_dark, "Edit View is kept light under the dark window");
        assert_eq!(model.colors.iter().find(|r| r.item == "cornerNodes").and_then(|r| r.dark), Some([0xff, 0, 0, 0x80]));
        app.run_now(Msg::run("settings.resetColors", json!({})), false).unwrap();
        let model = AppearanceModel::of(&app);
        assert_eq!(model.colors.iter().find(|r| r.item == "cornerNodes").and_then(|r| r.dark), Some([0x2d, 0x6c, 0xdf, 0xff]));
        assert_eq!(app.session.settings().get_bool("appearance.alwaysLightModeEditView"), Some(true), "Standard leaves the switches alone");
    }
}
