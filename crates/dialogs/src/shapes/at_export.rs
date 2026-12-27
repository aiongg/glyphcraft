//! 23.1.2 Use at Export: the filter of the filter window goes to the exports that are ticked, and the drawings stay.

use std::cell::RefCell;
use std::collections::BTreeSet;

use glyphcraft_kit::controls::{check, pick};
use glyphcraft_kit::engine::model::{Font, Instance};
use glyphcraft_kit::{Cx, Part, Room, Ui, Value, json, plain, size};
use glyphcraft_widgets::form;

use super::listed;

const LIST: f32 = 220.0;

/// What the filter window hands over: the filters with their values, and the letters it was about.
pub struct Handed {
    pub steps: Vec<Value>,
    pub letters: Vec<String>,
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
        Room::Size([form::LABEL + LIST + 60.0, 320.0])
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
        if font.instances.is_empty() {
            ui.label("The font has no exports yet. Add one in Font Info › Exports.");
            return;
        }
        let choices = ["All".to_owned(), format!("Only {}", listed(&handed.letters))];
        if let Some(at) = form::row(ui, "Glyphs", |ui| pick(ui, "Glyphs", usize::from(self.only), &choices, LIST)) {
            self.only = at == 1;
        }
        let (list, high) = form::listing(ui, size::CONTROL, font.instances.len());
        list.show_rows(ui, high, font.instances.len(), |ui, seen| {
            for (at, instance) in font.instances.iter().enumerate().skip(seen.start).take(seen.len()) {
                ui.push_id(at, |ui| {
                    if let Some(on) = form::row(ui, if at == 0 { "Exports" } else { "" }, |ui| check(ui, &instance.name, self.ticked.contains(&at))) {
                        if on {
                            self.ticked.insert(at);
                        } else {
                            self.ticked.remove(&at);
                        }
                    }
                });
            }
        });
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
                Some(said.join(" "))
            }
            Err(e) => Some(plain(&e)),
        });
        true
    }
}
