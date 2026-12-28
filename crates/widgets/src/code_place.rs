//! Opening Font Info at a place of its page Features: at the code an error is about, or at the forms a letter has for
//! languages.

use egui::{Id, Ui};
use glyphcraft_kit::{Cx, Value};

/// A place in the feature code of a font.
#[derive(Clone, Debug, Default)]
pub struct CodePlace {
    /// The font with this id.
    pub font: u64,
    /// The entry as the engine names it: `kind`, `name` and `index`.
    pub entry: Value,
    /// From 1.
    pub line: usize,
    pub column: usize,
}

fn asked() -> Id {
    Id::unique("glyphcraft.codePlace")
}

fn asked_letter() -> Id {
    Id::unique("glyphcraft.letterForLanguages")
}

fn number(value: &Value, key: &str) -> usize {
    value.get(key).and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok()).unwrap_or(1)
}

/// Opens Font Info where `error` is: an object of the engine with `entry`, `line` and `column`. Without a place it opens as it
/// was last.
pub fn show_code(ui: &Ui, cx: &Cx<'_>, error: &Value) {
    if let Some((doc, entry)) = cx.doc().zip(error.get("entry").filter(|entry| entry.is_object())) {
        let place = CodePlace { font: doc.id, entry: entry.clone(), line: number(error, "line"), column: number(error, "column") };
        ui.data_mut(|data| data.insert_temp(asked(), place));
        ui.ctx().request_repaint();
    }
    cx.open("22.1");
}

/// The place that was asked for in the font `font`, once.
pub fn take_code_place(ui: &Ui, font: u64) -> Option<CodePlace> {
    ui.data_mut(|data| {
        let here = data.get_temp::<CodePlace>(asked()).is_some_and(|place| place.font == font);
        if here { data.remove_temp(asked()) } else { None }
    })
}

fn asked_master() -> Id {
    Id::unique("glyphcraft.masterForFontInfo")
}

/// Opens Font Info at the master `id`.
pub fn show_master(ui: &Ui, cx: &Cx<'_>, id: &str) {
    if let Some(doc) = cx.doc() {
        ui.data_mut(|data| data.insert_temp(asked_master(), (doc.id, id.to_owned())));
        ui.ctx().request_repaint();
    }
    cx.open("22.1");
}

/// The master that was asked for in the font `font`, once.
pub fn take_master(ui: &Ui, font: u64) -> Option<String> {
    ui.data_mut(|data| {
        let here = data.get_temp::<(u64, String)>(asked_master()).is_some_and(|asked| asked.0 == font);
        if here { data.remove_temp::<(u64, String)>(asked_master()).map(|asked| asked.1) } else { None }
    })
}

fn asked_exports() -> Id {
    Id::unique("glyphcraft.exportsInFontInfo")
}

/// Opens Font Info on its page Exports.
pub fn show_exports(ui: &Ui, cx: &Cx<'_>) {
    if let Some(doc) = cx.doc() {
        ui.data_mut(|data| data.insert_temp(asked_exports(), doc.id));
        ui.ctx().request_repaint();
    }
    cx.open("22.1");
}

/// Whether the page Exports was asked for in the font `font`, once.
pub fn take_exports(ui: &Ui, font: u64) -> bool {
    ui.data_mut(|data| {
        let here = data.get_temp::<u64>(asked_exports()) == Some(font);
        if here {
            data.remove_temp::<u64>(asked_exports());
        }
        here
    })
}

/// Opens Font Info with the forms `letter` has for languages, where one for another language is added.
pub fn show_languages(ui: &Ui, cx: &Cx<'_>, letter: &str) {
    if let Some(doc) = cx.doc() {
        ui.data_mut(|data| data.insert_temp(asked_letter(), (doc.id, letter.to_owned())));
        ui.ctx().request_repaint();
    }
    cx.open("22.1");
}

/// The letter whose forms were asked for in the font `font`, once.
pub fn take_letter(ui: &Ui, font: u64) -> Option<String> {
    ui.data_mut(|data| {
        let here = data.get_temp::<(u64, String)>(asked_letter()).is_some_and(|asked| asked.0 == font);
        if here { data.remove_temp::<(u64, String)>(asked_letter()).map(|asked| asked.1) } else { None }
    })
}
