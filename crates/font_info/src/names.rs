//! The names that programs show for a stylistic set (7.1.3), and the texts of a character variant: each once for all languages,
//! and once more for every language that has its own.

use egui::Ui;
use glyphcraft_kit::controls::icon_button;
use glyphcraft_kit::engine::features::variant_names::{self, Field, MAX_FORMS};
use glyphcraft_kit::engine::model::Snippet;
use glyphcraft_kit::menu::{menu_button, menu_row};
use glyphcraft_kit::{Label, Value, fill, gap, json, ours, own, size};
use glyphcraft_widgets::fields::{Cursor, Line};
use glyphcraft_widgets::finder::Finder;
use glyphcraft_widgets::form::row;

use crate::features::Key;
use crate::languages;
use crate::sheet::with;

/// The language of a text that has no other one.
const MAIN: &str = "dflt";

/// What a text is of: a stylistic set, or one field of a character variant.
#[derive(Clone, Copy, PartialEq, Eq)]
enum What {
    Set,
    Variant(Field),
}

/// A command and its parameters.
type Run = (&'static str, Value);

#[derive(Default)]
pub struct Names {
    language: Finder,
    /// The text a language is being added to.
    speaking: Option<What>,
    /// The entry whose empty rows are open, whether *Sample Text* is one, and how many forms have a row.
    open: Option<(Key, bool, usize)>,
    cursor: Option<(Field, Cursor)>,
}

fn is_set(tag: &str) -> bool {
    tag.strip_prefix("ss").and_then(|number| number.parse::<u8>().ok()).is_some_and(|number| (1..=20).contains(&number))
}

impl Names {
    /// The rows for a feature that has names; gives what a person changed.
    pub fn show(&mut self, ui: &mut Ui, key: &Key, entry: &Snippet) -> Option<Run> {
        let mut run = None;
        if is_set(&key.name) {
            let all: Vec<(&str, &str)> = entry.labels.iter().map(|label| (label.language.as_str(), label.value.as_str())).collect();
            self.text(ui, key, What::Set, &"Name".into(), &all, &mut run);
        } else if variant_names::is_variant(&key.name) {
            self.variant(ui, key, &entry.code, &mut run);
        } else {
            return None;
        }
        ui.add_space(gap::xs());
        run
    }

    fn variant(&mut self, ui: &mut Ui, key: &Key, code: &str, run: &mut Option<Run>) {
        self.open.take_if(|(of, ..)| of != key);
        let (_, sample, forms) = self.open.clone().unwrap_or_else(|| (key.clone(), false, 0));
        let names = variant_names::read(code);
        let forms = forms.max(names.forms.len());
        let mut fields: Vec<(Field, Label<'static>)> = vec![(Field::Name, "Name".into())];
        if sample || !names.sample.is_empty() {
            fields.push((Field::Sample, "Sample Text".into()));
        }
        fields.extend((0..forms).map(|form| (Field::Form(form), fill!("Form {number}", number = form + 1))));
        for (field, label) in &fields {
            let all: Vec<(&str, &str)> = names.of(*field).iter().map(|name| (name.language.as_str(), name.text.as_str())).collect();
            self.text(ui, key, What::Variant(*field), label, &all, run);
        }
        let mut add = None;
        row(ui, "", |ui| {
            menu_button(ui, "plus", "Add a text", true, |ui| {
                if menu_row(ui, "Sample Text", !fields.iter().any(|(field, _)| *field == Field::Sample)) {
                    add = Some((Field::Sample, true, forms));
                }
                if menu_row(ui, "Name of a Form", forms < MAX_FORMS) {
                    add = Some((Field::Form(forms), sample, forms.saturating_add(1)));
                }
            });
        });
        if let Some((field, sample, forms)) = add {
            self.open = Some((key.clone(), sample, forms));
            self.cursor = Some((field, Cursor::default()));
        }
    }

    /// One text: a row for all languages, and a row for each language of its own.
    fn text(&mut self, ui: &mut Ui, key: &Key, what: What, label: &Label<'_>, all: &[(&str, &str)], run: &mut Option<Run>) {
        let main = all.iter().find(|(tag, _)| *tag == MAIN).map(|(_, text)| *text).unwrap_or_default();
        self.cursor.take_if(|(_, cursor)| cursor.granted());
        let cursor = self.cursor.as_ref().filter(|(field, _)| what == What::Variant(*field)).map(|(_, cursor)| cursor.clone());
        let mut speak = false;
        ui.push_id(label.english(), |ui| {
            row(ui, label, |ui| {
                let width = ui.available_width() - size::control() - gap::s();
                if let Some(text) = Line::new(label, Some(main)).cursor(cursor).show(ui, width).filter(|text| text != main) {
                    *run = set(key, what, MAIN, text.trim());
                }
                speak = icon_button(ui, "language", "Add a language", true);
            });
        });
        for (tag, text) in all.iter().filter(|(tag, _)| *tag != MAIN) {
            let language = ours(languages::name(tag));
            ui.push_id((label.english(), *tag), |ui| {
                row(ui, own(format!("    {language}")), |ui| {
                    let width = ui.available_width() - size::control() - gap::s();
                    let typed = Line::new(&language, Some(text)).show(ui, width).filter(|typed| !typed.trim().is_empty());
                    if let Some(typed) = typed {
                        *run = set(key, what, tag, typed.trim());
                    }
                    if icon_button(ui, "minus", "Remove this language", true) {
                        *run = set(key, what, tag, "");
                    }
                });
            });
        }
        if speak {
            self.speaking = Some(what);
            self.language.open(ui);
        }
        if self.speaking == Some(what) && self.language.is_open() {
            let taken: Vec<&str> = all.iter().map(|(tag, _)| *tag).collect();
            if let Some(tag) = self.language.show(ui, "Add a language", &languages::choices(&taken)) {
                *run = set(key, what, &tag, if main.is_empty() { &key.name } else { main });
            }
        }
    }
}

/// The command that gives a text to a language; an empty one goes.
fn set(key: &Key, what: What, language: &str, text: &str) -> Option<Run> {
    let own = |more: &[(&str, Value)]| with(&json!({"tag": key.name, "index": key.index, "language": language}), more);
    match what {
        What::Set if text.is_empty() => Some(("font.features.removeLabel", own(&[]))),
        What::Set => Some(("font.features.setLabel", own(&[("name", json!(text))]))),
        What::Variant(field) => {
            let (field, form) = match field {
                Field::Name => ("name", None),
                Field::Sample => ("sample", None),
                Field::Form(at) => ("form", Some(("form", json!(at.saturating_add(1))))),
            };
            let more: Vec<(&str, Value)> = [("field", json!(field)), ("name", json!(text))].into_iter().chain(form).collect();
            Some(("font.features.setVariantName", own(&more)))
        }
    }
}
