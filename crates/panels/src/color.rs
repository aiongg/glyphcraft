//! 20.1.1 Color: the color of the selected shape and the palettes of the font. A click chooses a swatch, a double click
//! changes its color with the picker, where a drag is one step of Undo. A master with palettes of its own shows and changes
//! those.

use craft::behavior::GesturePhase;
use craft::color_ui::ui::{ColorPopover, PickedColor};
use craft::theme::Srgba;
use craft::ui::contract::Bind;
use egui::{Color32, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use glyphcraft_kit::controls::{Heading, field_row, fresh, pick, segments, words_in};
use glyphcraft_kit::menu::{context_menu, menu_row};
use glyphcraft_kit::part::Live;
use glyphcraft_kit::{Ask, Cx, Look, Part, Value, gap, json, size};
use glyphcraft_widgets::Asked;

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
    /// What the picker holds during a drag. The font's answer is a frame behind and rounded to bytes, and the picker would
    /// take either for a change from elsewhere and give the drag up.
    dragged: Option<PickedColor>,
}

/// One palette of the answer.
struct Palette {
    name: String,
    light: bool,
    dark: bool,
    colors: Vec<[u8; 4]>,
}

impl Part for Color {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        if cx.doc().is_none() {
            return;
        }
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            let _ = Heading::new("Shape").show(ui, |ui| {
                let words = egui::RichText::new("Select a shape in a color layer").color(Look::of(ui).quiet);
                ui.add(egui::Label::new(words).wrap());
            });
            self.palettes(ui, cx);
        });
    }
}

impl Color {
    fn palettes(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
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
            self.swatches(ui, cx, shown.map(|palette| palette.colors.as_slice()).unwrap_or_default(), &to);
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
    fn swatches(&mut self, ui: &mut Ui, cx: &Cx<'_>, colors: &[[u8; 4]], to: &dyn Fn(Value) -> Value) {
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
            let color = self.dragged.filter(|_| self.picking == Some(at)).map_or(*color, |dragged| to_bytes(&dragged));
            paint_swatch(ui, rect, color);
            let chosen = self.chosen == Some(at);
            let edge = if chosen { Stroke::new(2.0, look.text) } else { Stroke::new(1.0, look.quiet.gamma_multiply(0.5)) };
            ui.painter().rect_stroke(rect, size::RADIUS, edge, if chosen { StrokeKind::Outside } else { StrokeKind::Inside });
            if response.clicked() && fresh(ui) {
                self.chosen = Some(at);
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
            if self.picking == Some(at) {
                self.picker(ui, cx, &response.on_hover_text(hex(color)), at, color, to);
            } else {
                response.on_hover_text(hex(color));
            }
        }
        let rect = cell(shown);
        let response = ui.interact(rect, ui.scope_id().with("add"), Sense::click()).on_hover_text("Add Color");
        let ground = if response.hovered() { look.hover } else { look.soft };
        ui.painter().rect_filled(rect, size::RADIUS, ground);
        words_in(ui, rect, "+", egui::FontId::proportional(size::WORDS), look.text, egui::Align2::CENTER_CENTER);
        if response.clicked() && fresh(ui) {
            cx.run("colorPalette.addColor", to(json!({})));
            self.chosen = Some(colors.len());
        }
    }

    fn picker(&mut self, ui: &mut Ui, cx: &Cx<'_>, swatch: &egui::Response, at: usize, color: [u8; 4], to: &dyn Fn(Value) -> Value) {
        let mut open = true;
        let [r, g, b, a] = color.map(|part| f32::from(part) / 255.0);
        let now = self.dragged.unwrap_or_else(|| PickedColor::rgb(Srgba::new(r, g, b, a)));
        let shown =
            ColorPopover::new("Change Color", Bind::given(now)).picker(|picker| picker.alpha(true)).anchor(swatch, Bind::bound(&mut open)).show(ui);
        let palette = self.palette;
        let set = |color: [u8; 4]| to(json!({"palette": palette, "index": at, "color": hex(color)}));
        for event in shown.events.iter() {
            let color = event.value().map(to_bytes);
            let live = |live| cx.ask(Ask::Live(live));
            match (event.phase(), color) {
                (None, Some(color)) => cx.run("colorPalette.setColor", set(color)),
                (Some(GesturePhase::Begin), _) => live(Live::Begin("Set Palette Color".to_owned())),
                (Some(GesturePhase::Update), Some(color)) => {
                    self.dragged = event.value().copied();
                    live(Live::Preview("colorPalette.setColor".to_owned(), set(color)));
                }
                (Some(GesturePhase::Commit), color) => {
                    if let Some(color) = color {
                        live(Live::Preview("colorPalette.setColor".to_owned(), set(color)));
                    }
                    live(Live::Commit);
                }
                (Some(GesturePhase::Cancel), _) => live(Live::Cancel),
                _ => {}
            }
        }
        if !ui.input(|input| input.pointer.any_down()) {
            self.dragged = None;
        }
        if !open {
            self.picking = None;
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
                colors: colors.as_array().into_iter().flatten().filter_map(Value::as_str).map(bytes).collect(),
            }
        })
        .collect()
}

fn to_bytes(picked: &PickedColor) -> [u8; 4] {
    let color = picked.color;
    [color.r, color.g, color.b, color.a].map(|part| (part.clamp(0.0, 1.0) * 255.0).round() as u8)
}

/// `#RRGGBBAA` as its four bytes; what is missing is black and opaque.
fn bytes(text: &str) -> [u8; 4] {
    let part = |at: usize, or: u8| text.get(1 + 2 * at..3 + 2 * at).and_then(|two| u8::from_str_radix(two, 16).ok()).unwrap_or(or);
    [part(0, 0), part(1, 0), part(2, 0), part(3, 255)]
}

fn hex([r, g, b, a]: [u8; 4]) -> String {
    format!("#{r:02X}{g:02X}{b:02X}{a:02X}")
}

/// A color, over a checkered ground where it lets light through.
fn paint_swatch(ui: &Ui, rect: Rect, [r, g, b, a]: [u8; 4]) {
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    if a < 255 {
        painter.rect_filled(rect, size::RADIUS, Color32::WHITE);
        let half = rect.width() / 4.0;
        for row in 0..4 {
            for column in 0..4 {
                if (row + column) % 2 == 1 {
                    let min = pos2(rect.left() + column as f32 * half, rect.top() + row as f32 * half);
                    painter.rect_filled(Rect::from_min_size(min, vec2(half, half)), 0.0, Color32::from_gray(200));
                }
            }
        }
    }
    painter.rect_filled(rect, size::RADIUS, Color32::from_rgba_unmultiplied(r, g, b, a));
}
