//! 16.1.1: the palettes of the font, or of one master, in the row of the entry `Color Palettes`. A double click on a swatch
//! changes its color.

use std::collections::HashMap;

use egui::{Align2, FontId, Sense, Stroke, StrokeKind, Ui, vec2};
use glyphcraft_kit::controls::{button, fresh, icon_button, pick, words, words_in};
use glyphcraft_kit::menu::{context_menu, menu_row};
use glyphcraft_kit::{Cx, Look, Value, all_unsorted, fill, gap, json, size};
use glyphcraft_widgets::Asked;
use glyphcraft_widgets::color_pick::{Name, Picker, Rgba, hex, paint_swatch, parse};
use glyphcraft_widgets::fields::Line;

use crate::sheet::Hand;

pub const ENTRY: &str = "Color Palettes";
/// The most palettes and the most swatches of each that show.
const MOST: usize = 50;
const SWATCHES: usize = 500;
const BACKGROUNDS: [&str; 3] = ["Any", "Light", "Dark"];
const MENU: f32 = 76.0;

#[derive(Default)]
pub struct Palettes {
    /// What the engine says, by the master with palettes of its own; none for the font's.
    told: HashMap<Option<String>, Asked>,
    /// The master, palette and swatch whose picker is open.
    picking: Option<(Option<String>, usize, usize)>,
    picker: Picker,
}

/// Whose palettes a row is about: the font's or one master's. `None` for exports and for several masters.
fn owner(about: &Value) -> Option<Option<String>> {
    match about.get("scope").and_then(Value::as_str)? {
        "font" => Some(None),
        "master" => match about.get("targets").and_then(Value::as_array)?.as_slice() {
            [one] => Some(Some(one.as_str()?.to_owned())),
            _ => None,
        },
        _ => None,
    }
}

impl Palettes {
    pub fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, about: &Value) {
        let Some(master) = owner(about) else {
            let (place, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::control()), Sense::hover());
            return words(ui, place, "Choose one master to change its palettes", Look::of(ui).quiet);
        };
        let to = |mut params: Value| {
            if let (Some(master), Some(map)) = (&master, params.as_object_mut()) {
                map.insert("master".to_owned(), json!(master));
            }
            params
        };
        let Some(answer) = self.told.entry(master.clone()).or_default().get(ui, cx, "colorPalette.list", &to(json!({}))) else { return };
        let list = |key: &str| answer.get(key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
        let (palettes, told) = (list("palettes"), list("info"));
        let names: Vec<&str> = list("names").iter().map(|name| name.as_str().unwrap_or_default()).collect();
        for (at, colors) in palettes.iter().take(MOST).enumerate() {
            let info = told.get(at);
            let flag = |key: &str| info.and_then(|info| info.get(key)?.as_bool()) == Some(true);
            let name = info.and_then(|info| info.get("name")?.as_str()).unwrap_or_default();
            let background = match (flag("light"), flag("dark")) {
                (true, false) => 1,
                (false, true) => 2,
                _ => 0,
            };
            ui.push_id(at, |ui| {
                ui.horizontal(|ui| {
                    let width = (ui.available_width() - MENU - size::control() - 2.0 * gap::s()).max(80.0);
                    let gray = fill!("Palette {number}", number = at.saturating_add(1));
                    if let Some(name) = Line::new("Palette", Some(name)).gray(gray).show(ui, width) {
                        hand.run(cx, "colorPalette.setPalette", to(json!({"palette": at, "name": name.trim()})));
                    }
                    let choices = BACKGROUNDS.map(str::to_owned);
                    if let Some(on) = pick(ui, "Used On", background, &all_unsorted(&choices), MENU).and_then(|on| BACKGROUNDS.get(on)) {
                        hand.run(cx, "colorPalette.setPalette", to(json!({"palette": at, "background": on.to_lowercase()})));
                    }
                    if palettes.len() > 1 && icon_button(ui, "minus", "Remove Palette", true) {
                        self.picking = None;
                        hand.run(cx, "colorPalette.removePalette", to(json!({"palette": at})));
                    }
                });
                let colors: Vec<Rgba> = colors.as_array().into_iter().flatten().filter_map(Value::as_str).map(parse).collect();
                self.swatches(ui, cx, hand, (&master, at), (&colors, &names), &to);
            });
        }
        if palettes.is_empty() {
            if button(ui, "Add Color") {
                hand.run(cx, "colorPalette.addColor", to(json!({})));
            }
        } else if button(ui, "Add Palette") {
            hand.run(cx, "colorPalette.addPalette", to(json!({})));
        }
    }

    /// The colors of a palette, and the cell that adds one to all of them.
    fn swatches(
        &mut self,
        ui: &mut Ui,
        cx: &Cx<'_>,
        hand: &Hand,
        (master, palette): (&Option<String>, usize),
        (colors, names): (&[Rgba], &[&str]),
        to: &dyn Fn(Value) -> Value,
    ) {
        let look = Look::of(ui);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(gap::xs(), gap::xs());
            for (at, color) in colors.iter().take(SWATCHES).enumerate() {
                let open = self.picking.as_ref().is_some_and(|(of, in_palette, of_color)| (of, *in_palette, *of_color) == (master, palette, at));
                let color = if open { self.picker.painted(*color) } else { *color };
                let (rect, response) = ui.allocate_exact_size(vec2(size::control(), size::control()), Sense::click());
                paint_swatch(ui, rect, color);
                ui.painter().rect_stroke(rect, size::RADIUS, Stroke::new(1.0, look.quiet.gamma_multiply(0.5)), StrokeKind::Inside);
                let mut change = response.double_clicked() && fresh(ui);
                context_menu(ui, &response, "Color", |ui| {
                    change |= menu_row(ui, "Change", true);
                    if menu_row(ui, "Delete", true) {
                        self.picking = None;
                        hand.run(cx, "colorPalette.removeColor", to(json!({"index": at})));
                    }
                });
                if change {
                    self.picking = Some((master.clone(), palette, at));
                }
                let name = names.get(at).copied().unwrap_or_default();
                let response =
                    response.on_hover_text(format!("{at}: {}", if name.is_empty() { hex(color) } else { format!("{name}, {}", hex(color)) }));
                if open {
                    let set = |color: Rgba| ("colorPalette.setColor", to(json!({"palette": palette, "index": at, "color": hex(color)})));
                    let mut stays = true;
                    let rename = |name: &str| ("colorPalette.setColor", to(json!({"index": at, "name": name})));
                    self.picker.show_named(ui, cx, (&response, &mut stays), color, &set, Some(Name { now: name, set: &rename }));
                    if !stays {
                        self.picking = None;
                    }
                }
            }
            let (rect, response) = ui.allocate_exact_size(vec2(size::control(), size::control()), Sense::click());
            let ground = if response.hovered() { look.hover } else { look.band };
            ui.painter().rect_filled(rect, size::RADIUS, ground);
            words_in(ui, rect, "+", FontId::proportional(size::WORDS), look.text, Align2::CENTER_CENTER);
            if response.on_hover_text("Add a color to all palettes").clicked() && fresh(ui) {
                hand.run(cx, "colorPalette.addColor", to(json!({})));
            }
        });
    }
}
