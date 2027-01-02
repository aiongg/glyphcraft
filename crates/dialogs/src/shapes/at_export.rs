//! 23.1.2 Use at Export: the filter of the filter window goes to the exports that are ticked, and the drawings stay.

use std::cell::RefCell;
use std::collections::BTreeSet;

use glyphcraft_kit::engine::model::{Font, Instance};
use glyphcraft_kit::{Cx, Label, Look, Part, Room, Ui, Value, json, own, plain, size, t, way};
use glyphcraft_widgets::blocks::{StyleRow, StyleRows, Tabs, headline_quiet};
use glyphcraft_widgets::form;
use glyphcraft_widgets::sample_word::StyleWords;

/// What the filter window hands over: the filters with their values, the letters it was about, and what the filter is
/// called with its value.
pub struct Handed {
    pub steps: Vec<Value>,
    pub letters: Vec<String>,
    pub name: &'static str,
    pub value: String,
}

thread_local! {
    static HANDED: RefCell<Option<Handed>> = const { RefCell::new(None) };
}

pub fn open(cx: &Cx<'_>, handed: Handed) {
    HANDED.set(Some(handed));
    cx.open("23.1.2");
}

#[derive(Default)]
pub struct AtExport {
    handed: Option<Handed>,
    /// The places of the ticked exports in the font.
    ticked: BTreeSet<usize>,
    /// Only the letters of the filter window get the filter.
    only: bool,
    words: StyleWords,
}

/// The instance that stands where the master does, else the nearest one, each axis as long as the masters are apart on it.
fn fitting(font: &Font, master: &str) -> BTreeSet<usize> {
    let Ok(master) = font.master(master) else { return BTreeSet::new() };
    let places = |at: usize| font.masters.iter().map(move |master| master.location.design(&font.axes, at)).filter(|place| place.is_finite());
    let apart = |instance: &Instance| -> f64 {
        let axis = |at: usize| {
            let (least, most) = places(at).fold((f64::INFINITY, f64::NEG_INFINITY), |(least, most), place| (least.min(place), most.max(place)));
            let long = if most > least { most - least } else { 1.0 };
            ((master.location.design(&font.axes, at) - instance.location.design(&font.axes, at)) / long).powi(2)
        };
        (0..font.axes.len()).map(axis).sum()
    };
    let single = font.instances.iter().enumerate().filter(|(_, instance)| instance.kind.as_deref() != Some("variable"));
    single.map(|(at, instance)| (at, apart(instance))).min_by(|a, b| a.1.total_cmp(&b.1)).map(|(at, _)| at).into_iter().collect()
}

impl Part for AtExport {
    fn room(&self) -> Room {
        Room::Size([340.0, 560.0])
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(font) = cx.font() else { return };
        if self.handed.is_none() {
            self.handed = HANDED.take();
            self.ticked = cx.master().map(|master| fitting(font, master)).unwrap_or_default();
            // Letters that were selected on purpose stay the only ones.
            self.only = self.handed.as_ref().is_some_and(|handed| handed.letters.len() > 1);
        }
        let Some(handed) = &self.handed else { return };
        let count = font.instances.len();
        head(ui, handed.name, &handed.value, count);
        if count == 0 {
            headline_quiet(ui, "No instances in Font Info › Exports");
            return;
        }
        for (at, instance) in font.instances.iter().enumerate().filter(|(_, instance)| instance.kind.as_deref() != Some("variable")) {
            let location: serde_json::Map<String, Value> =
                font.axes.iter().map(|axis| axis.tag.clone()).zip(instance.location.in_order(&font.axes).iter().map(|place| json!(place))).collect();
            self.words.ask(ui, cx, font, &at.to_string(), &instance.name, &Value::Object(location));
        }
        let keys: Vec<String> = (0..count).map(|at| at.to_string()).collect();
        let all = StyleRow { name: "All".into(), word: None, on: Some(self.ticked.len() == count), ends: Vec::new() };
        let style = |((at, instance), key): ((usize, &Instance), &String)| StyleRow {
            name: own(instance.name.clone()),
            word: self.words.word(key),
            on: Some(self.ticked.contains(&at)),
            ends: Vec::new(),
        };
        let rows: Vec<StyleRow<'_>> = std::iter::once(all).chain(font.instances.iter().enumerate().zip(&keys).map(style)).collect();
        if let Some(row) = StyleRows::new("Exports", &rows).inked().show(ui) {
            match row.checked_sub(1) {
                None if self.ticked.len() == count => self.ticked.clear(),
                None => self.ticked = (0..count).collect(),
                Some(at) => {
                    if !self.ticked.remove(&at) {
                        self.ticked.insert(at);
                    }
                }
            }
            ui.ctx().request_repaint();
        }
        ui.add_space(glyphcraft_kit::gap::s());
        let selected = glyphcraft_kit::fill!("Selected {count}", count = handed.letters.len());
        let off: &[usize] = if handed.letters.is_empty() { &[1] } else { &[] };
        let only = self.only;
        let names = [Label::from("All"), selected];
        if let Some(at) = form::row(ui, "Glyphs", |ui| Tabs::new("Glyphs", &names, usize::from(only)).off(off).fitted().show(ui)) {
            self.only = at == 1;
            ui.ctx().request_repaint();
        }
    }

    fn label(&self, button: &str, _: &Cx<'_>) -> Option<Label<'static>> {
        let styles = self.ticked.len();
        (button == "Add Filter" && styles > 0).then(|| glyphcraft_kit::count!(styles, "Add to {n} Instance", "Add to {n} Instances"))
    }

    fn ready(&self, button: &str, _: &Cx<'_>) -> bool {
        button != "Add Filter" || self.handed.is_some() && !self.ticked.is_empty()
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        let Some(handed) = self.handed.as_ref().filter(|_| button == "Add Filter") else { return true };
        let mut params = json!({"instances": self.ticked, "steps": handed.steps});
        if let Some(params) = params.as_object_mut().filter(|_| self.only) {
            params.insert("include".to_owned(), json!(handed.letters));
        }
        cx.work(move |session, _, _| match session.execute("filter.addToExport", &params) {
            Ok(answer) => {
                let names = |key: &str| answer.get(key).and_then(Value::as_array).map(Vec::len).unwrap_or(0);
                let warnings = answer.get("warnings").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str);
                let mut said = vec![match (names("instances"), names("unchanged")) {
                    (0, _) => "These exports have the filter already.".to_owned(),
                    (1, _) => "The filter was added to 1 export. It is listed in Font Info › Exports.".to_owned(),
                    (n, _) => format!("The filter was added to {n} exports. It is listed in Font Info › Exports."),
                }];
                said.extend(warnings.map(str::to_owned));
                Some(said.join("\n"))
            }
            Err(e) => Some(plain(&e)),
        });
        true
    }
}

/// The filter and its value at the start, how many styles the font has at the end.
fn head(ui: &mut Ui, name: &'static str, value: &str, styles: usize) {
    let look = Look::of(ui);
    ui.horizontal(|ui| {
        ui.set_min_height(size::control());
        ui.label(egui::RichText::new(t(name)).strong().size(size::WORDS).color(look.text));
        ui.label(egui::RichText::new(value).size(size::WORDS).color(look.quiet));
        ui.with_layout(way::from_end(egui::Align::Center), |ui| {
            let count = glyphcraft_kit::count!(styles, "{n} instance", "{n} instances");
            ui.label(egui::RichText::new(count.shown()).size(size::WORDS).color(look.quiet));
        });
    });
}
