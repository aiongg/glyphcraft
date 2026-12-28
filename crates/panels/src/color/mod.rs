//! 20.1.1 Color: the color of the selected shape and the palettes of the font. A click chooses a swatch, and gives it to the
//! shapes selected in a color drawing; a double click changes it with the picker. A master with palettes of its own shows
//! and changes those.

mod shape;

use egui::{Rect, Sense, Stroke, StrokeKind, Ui, vec2};
use glyphcraft_kit::controls::{Heading, field_row, fresh, pick, words_in};
use glyphcraft_kit::menu::{context_menu, menu_row};
use glyphcraft_kit::{Cx, Look, Part, Value, gap, json, size};
use glyphcraft_widgets::Asked;
use glyphcraft_widgets::blocks::segments;
use glyphcraft_widgets::color_pick::{Name, Picker, Rgba, hex, paint_swatch, parse};

use shape::{Selected, Shapes};

/// The side of a swatch.
const CELL: f32 = 26.0;
/// The most swatches shown.
const MOST: usize = 500;
const BACKGROUNDS: [&str; 3] = ["Any", "Light", "Dark"];

#[derive(Default)]
pub struct Color {
    list: Asked,
    /// The palette that shows.
    palette: usize,
    chosen: Option<usize>,
    /// The swatch whose picker is open.
    picking: Option<usize>,
    picker: Picker,
    shapes: Shapes,
    /// The palette that new colors of a shape go into, as it was when the pointer went down.
    held: Vec<Rgba>,
}

/// One palette of the answer.
struct Palette {
    name: String,
    light: bool,
    dark: bool,
    colors: Vec<Rgba>,
}

impl Part for Color {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        if cx.doc().is_none() {
            return;
        }
        egui::ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| self.sections(ui, cx));
    }
}

impl Color {
    fn sections(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let master = cx.master();
        let question = match master {
            Some(master) => json!({"master": master}),
            None => json!({}),
        };
        let Some(answer) = self.list.get(ui, cx, "colorPalette.list", &question) else { return };
        let palettes = read(&answer.value);
        // Edits go to the master's own palettes only where it has them: naming a master that has none would give it some.
        let own = (answer.value["source"].as_str() == Some("master")).then(|| answer.value["master"].as_str()).flatten();
        let to = |mut params: Value| {
            if let (Some(master), Some(map)) = (own, params.as_object_mut()) {
                map.insert("master".to_owned(), Value::from(master));
            }
            params
        };
        self.palette = self.palette.min(palettes.len().saturating_sub(1));
        let at = self.palette;
        let selected = Selected::of(cx);
        // Shapes take their colors from the first palette, which is the normal one.
        if !ui.input(|input| input.pointer.any_down()) {
            self.held = palettes.first().map(|palette| palette.colors.clone()).unwrap_or_default();
        }
        let _ = Heading::new("Shape").show(ui, |ui| match &selected {
            Some(selected) => {
                ui.spacing_mut().item_spacing = vec2(gap::XS, gap::S);
                let held = self.held.clone();
                self.shapes.show(ui, cx, selected, &shape::Palette { colors: &held, master: own });
            }
            None => {
                let words = egui::RichText::new("Select a shape in a color layer").color(Look::of(ui).quiet);
                ui.add(egui::Label::new(words).wrap());
            }
        });
        let buttons = [("plus", "Add Palette", true), ("trash", "Remove Palette", palettes.len() > 1)];
        let pressed = Heading::new("Palettes").buttons(&buttons).show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(gap::XS, gap::S);
            let shown = palettes.get(at);
            if palettes.len() > 1 {
                let names: Vec<String> = palettes.iter().map(|palette| palette.name.clone()).collect();
                if let Some(picked) = pick(ui, "Palette", at, &names, ui.available_width()) {
                    (self.palette, self.chosen, self.picking) = (picked, None, None);
                }
            }
            if own.is_some() {
                ui.label(egui::RichText::new("This master has its own palettes").color(Look::of(ui).quiet));
            }
            let colors = shown.map(|palette| palette.colors.as_slice()).unwrap_or_default();
            // Shapes name a place in the palette, whichever of the palettes shows.
            let named = answer.get("names").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
            let named: Vec<&str> = named.iter().map(|name| name.as_str().unwrap_or_default()).collect();
            self.swatches(ui, cx, (colors, &named), selected.as_ref(), &to);
            let Some(shown) = shown else { return };
            let now = match (shown.light, shown.dark) {
                (true, false) => 1,
                (false, true) => 2,
                _ => 0,
            };
            field_row(ui, "Used On", |ui| {
                if let Some(background) = segments(ui, "Used On", now, &BACKGROUNDS, ui.available_width()).and_then(|at| BACKGROUNDS.get(at)) {
                    cx.run("colorPalette.setPalette", to(json!({"palette": at, "background": background.to_lowercase()})));
                }
            });
        });
        match pressed {
            Some(0) => {
                cx.run("colorPalette.addPalette", to(json!({})));
                (self.palette, self.chosen, self.picking) = (palettes.len(), None, None);
            }
            Some(1) => {
                cx.run("colorPalette.removePalette", to(json!({"palette": at})));
                (self.palette, self.chosen, self.picking) = (at.saturating_sub(1), None, None);
            }
            _ => {}
        }
    }

    /// The colors of the palette that shows, and the cell that adds one.
    fn swatches(&mut self, ui: &mut Ui, cx: &Cx<'_>, (colors, names): (&[Rgba], &[&str]), selected: Option<&Selected>, to: &dyn Fn(Value) -> Value) {
        let shown = colors.len().min(MOST);
        let step = CELL + gap::XS;
        let across = ((ui.available_width() + gap::XS) / step).floor().max(1.0) as usize;
        let lines = (shown + 1).div_ceil(across);
        let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), lines as f32 * step - gap::XS), Sense::hover());
        let cell = |at: usize| Rect::from_min_size(area.min + vec2((at % across) as f32 * step, (at / across) as f32 * step), vec2(CELL, CELL));
        let look = Look::of(ui);
        for (at, color) in colors.iter().take(shown).enumerate() {
            let rect = cell(at);
            let response = ui.interact(rect, ui.scope_id().with(("swatch", self.palette, at)), Sense::click());
            let color = if self.picking == Some(at) { self.picker.painted(*color) } else { *color };
            paint_swatch(ui, rect, color);
            let chosen = self.chosen == Some(at);
            let edge = if chosen { Stroke::new(2.0, look.text) } else { Stroke::new(1.0, look.quiet.gamma_multiply(0.5)) };
            ui.painter().rect_stroke(rect, size::RADIUS, edge, if chosen { StrokeKind::Outside } else { StrokeKind::Inside });
            if response.clicked() && fresh(ui) {
                self.chosen = Some(at);
                if let Some(selected) = selected {
                    shape::use_swatch(cx, selected, at);
                }
            }
            if response.double_clicked() && fresh(ui) {
                self.picking = Some(at);
            }
            context_menu(ui, &response, "Color", |ui| {
                if menu_row(ui, "Change", true) {
                    (self.chosen, self.picking) = (Some(at), Some(at));
                }
                if menu_row(ui, "Delete", true) {
                    cx.run("colorPalette.removeColor", to(json!({"index": at})));
                    (self.chosen, self.picking) = (None, None);
                }
            });
            let name = names.get(at).copied().unwrap_or_default();
            let response = response.on_hover_text(if name.is_empty() { hex(color) } else { format!("{name}, {}", hex(color)) });
            if self.picking == Some(at) {
                let palette = self.palette;
                let set = |color: Rgba| ("colorPalette.setColor", to(json!({"palette": palette, "index": at, "color": hex(color)})));
                let mut open = true;
                let rename = |name: &str| ("colorPalette.setColor", to(json!({"index": at, "name": name})));
                self.picker.show_named(ui, cx, (&response, &mut open), color, &set, Some(Name { now: name, set: &rename }));
                if !open {
                    self.picking = None;
                }
            }
        }
        let rect = cell(shown);
        let response = ui.interact(rect, ui.scope_id().with("add"), Sense::click()).on_hover_text("Add Color");
        let ground = if response.hovered() { look.hover } else { look.band };
        ui.painter().rect_filled(rect, size::RADIUS, ground);
        words_in(ui, rect, "+", egui::FontId::proportional(size::WORDS), look.text, egui::Align2::CENTER_CENTER);
        if response.clicked() && fresh(ui) {
            cx.run("colorPalette.addColor", to(json!({})));
            self.chosen = Some(colors.len());
        }
    }
}

fn read(answer: &Value) -> Vec<Palette> {
    let list = |key: &str| answer[key].as_array().map(Vec::as_slice).unwrap_or_default();
    let told = list("info");
    list("palettes")
        .iter()
        .enumerate()
        .map(|(at, colors)| {
            let info = told.get(at);
            let flag = |key: &str| info.is_some_and(|info| info[key].as_bool() == Some(true));
            Palette {
                name: info.and_then(|info| info["name"].as_str()).map_or_else(|| format!("Palette {}", at + 1), str::to_owned),
                light: flag("light"),
                dark: flag("dark"),
                colors: colors.as_array().into_iter().flatten().filter_map(Value::as_str).map(parse).collect(),
            }
        })
        .collect()
}
