//! The pages Images and Metrics.

use egui::{Align, Layout, Sense, Ui, vec2};
use glyphcraft_kit::controls::{number, pick, words};
use glyphcraft_kit::{Cx, Label, Look, Value, all_own, count, gap, json, plain, size, way};
use glyphcraft_widgets::blocks::{Drawn, GlyphLine, Tabs};

use super::choices::{METRICS, PICTURES, PNG};
use super::{Export, set};

/// The column of the names, which are [`ROWS`].
const NAMES: f32 = 86.0;
const ROWS: [&str; 4] = ["Glyphs", "Master", "Format", "Pixels per Em"];
const MASTER: f32 = 210.0;

/// A row with its name at the start; without one only its room.
fn row<'l>(ui: &mut Ui, name: impl Into<Label<'l>>, add: impl FnOnce(&mut Ui)) {
    let names = super::place::column(ui, NAMES, &ROWS);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        let (rect, _) = ui.allocate_exact_size(vec2(names, size::control()), Sense::hover());
        words(ui, rect, name, Look::of(ui).text);
        ui.allocate_ui_with_layout(vec2(ui.available_width(), size::control()), way::layout(Layout::top_down(Align::Min)), add);
    });
    ui.add_space(gap::m());
}

fn selected(cx: &Cx<'_>) -> Vec<String> {
    match cx.tab() {
        Some(tab) => tab.open_letter().map(str::to_owned).into_iter().collect(),
        None => cx.stand.picked.iter().cloned().collect(),
    }
}

/// The master whose glyphs are taken is the one in view.
fn master(ui: &mut Ui, cx: &Cx<'_>) {
    let Some(font) = cx.font() else { return };
    row(ui, "Master", |ui| {
        let names: Vec<String> = font.masters.iter().map(|master| master.name.clone()).collect();
        let now = font.masters.iter().position(|master| cx.master() == Some(master.id.as_str())).unwrap_or(0);
        if let Some(id) = pick(ui, "Master", now, &all_own(&names), MASTER).and_then(|at| font.masters.get(at)).map(|master| master.id.clone()) {
            cx.desk(move |desk, stand| desk.show_master(stand, &id));
        }
    });
}

impl Export {
    /// What the page Images exports, without the folder; `None` while no glyph is selected.
    pub(super) fn pictures(&self, cx: &Cx<'_>) -> Option<Value> {
        let font = cx.font()?;
        let mut params = json!({
            "format": PICTURES.get(self.choices.picture).map_or("svg", |one| one.1),
            "pixelsPerEm": self.choices.pixels,
        });
        // Without a layer the first master is drawn, in color where a glyph has any.
        if let Some(master) = cx.master().filter(|master| font.masters.first().is_none_or(|first| first.id != *master)) {
            set(&mut params, "layer", json!(master));
        }
        if self.choices.selected {
            let glyphs = selected(cx);
            if glyphs.is_empty() {
                return None;
            }
            set(&mut params, "glyphs", json!(glyphs));
        }
        Some(params)
    }

    /// How many pictures there will be (a glyph without a drawing has none), and how many of them replace a file of the folder.
    pub(super) fn picture_count(&self, ui: &Ui, cx: &Cx<'_>, params: &Value) -> Option<(usize, usize)> {
        let mut asked = params.clone();
        set(&mut asked, "check", json!(true));
        if !self.choices.folder.is_empty() {
            set(&mut asked, "directory", json!(self.choices.folder));
        }
        let about = asked.to_string();
        let now = self.drawn.get(ui, cx, &about, move |session| session.execute("glyph.exportArtwork", &asked).map_err(|e| plain(&e)));
        let answer = now.or_else(|| self.drawn.last(cx))?;
        match answer.as_ref() {
            Ok(found) => {
                let replaced = found.get("replaced").and_then(Value::as_u64).and_then(|count| usize::try_from(count).ok());
                found.get("files").and_then(Value::as_array).map(|files| (files.len(), replaced.unwrap_or(0)))
            }
            Err(_) => Some((0, 0)),
        }
    }

    pub(super) fn images_page(&mut self, ui: &mut Ui, cx: &Cx<'_>, counted: Option<(usize, usize)>) {
        let count = counted.map(|counted| counted.0);
        let Some(font) = cx.font() else { return };
        row(ui, "Glyphs", |ui| {
            if let Some(at) = Tabs::new("Glyphs", &["All", "Selected"], usize::from(self.choices.selected)).fitted().show(ui) {
                self.choices.selected = at == 1;
            }
        });
        row(ui, "", |ui| {
            if self.choices.selected {
                let glyphs = selected(cx);
                GlyphLine::new(count.unwrap_or(glyphs.len())).show(ui, Drawn::of(cx), glyphs.iter().map(String::as_str));
            } else {
                GlyphLine::new(count.unwrap_or(font.glyphs.len())).show(ui, Drawn::of(cx), font.glyphs.iter().map(|glyph| glyph.name.as_ref()));
            }
        });
        master(ui, cx);
        row(ui, "Format", |ui| {
            let names = PICTURES.map(|one| one.0);
            if let Some(at) = Tabs::new("Format", &names, self.choices.picture).fitted().show(ui) {
                self.choices.picture = at;
            }
        });
        if self.choices.picture == PNG {
            row(ui, "Pixels per Em", |ui| {
                if let Some(pixels) = number(ui, "Pixels per Em", Some(self.choices.pixels), true, size::FIELD) {
                    self.choices.pixels = pixels.round().clamp(1.0, 16384.0);
                }
            });
        }
        row(ui, "", |ui| self.place(ui, cx, false));
        if let Some(replaced) = counted.map(|counted| counted.1).filter(|replaced| *replaced > 0) {
            row(ui, "", |ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::control()), Sense::hover());
                words(ui, rect, count!(replaced, "Replaces {n} file in this folder", "Replaces {n} files in this folder"), Look::of(ui).text);
            });
        }
        // The distance to the buttons is that of every page.
        ui.add_space(-gap::m());
    }

    pub(super) fn metrics(&self, cx: &Cx<'_>) -> Value {
        let mut params = json!({ "format": METRICS.get(self.choices.metrics).map_or("metrics", |one| one.1) });
        if let Some(master) = cx.master() {
            set(&mut params, "master", json!(master));
        }
        params
    }

    pub(super) fn metrics_page(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        master(ui, cx);
        row(ui, "Format", |ui| {
            let names = METRICS.map(|one| one.0);
            if let Some(at) = Tabs::new("Format", &names, self.choices.metrics).fitted().show(ui) {
                self.choices.metrics = at;
            }
        });
        row(ui, "", |ui| self.place(ui, cx, false));
        // The distance to the buttons is that of every page.
        ui.add_space(-gap::m());
    }
}
