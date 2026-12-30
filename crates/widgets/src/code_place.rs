//! Opening Font Info at a place of its page Features: at the code an error is about, or at the forms a letter has for
//! languages.

use std::cell::RefCell;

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

thread_local! {
    /// The font and the letter of it whose forms for languages were asked for. A row of the menu bar asks too, which has no
    /// window to keep it in.
    static LETTER: RefCell<Option<(u64, String)>> = const { RefCell::new(None) };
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

/// What the window Contextual Alternates (22.2.18) is opened for.
#[derive(Clone, Debug)]
pub enum RuleAsked {
    /// The rule that stands at these bytes of the code of an entry, as an example of Font Info shows it.
    At { entry: Value, bytes: (usize, usize) },
    /// A new rule for one of two letters beside each other, the one that was typed first first.
    Between { pair: [String; 2] },
    /// A new rule in which `letter` changes, with the letter typed after it, else the one before.
    For { letter: String, next: Option<String>, previous: Option<String> },
}

fn asked_rule() -> Id {
    Id::unique("glyphcraft.contextualAlternate")
}

/// Opens Contextual Alternates for `ask`.
pub fn show_rule(ui: &Ui, cx: &Cx<'_>, ask: RuleAsked) {
    if let Some(doc) = cx.doc() {
        ui.data_mut(|data| data.insert_temp(asked_rule(), (doc.id, ask)));
        ui.ctx().request_repaint();
    }
    cx.open("22.2.18");
}

/// What the window was opened for in the font `font`, once.
pub fn take_rule_asked(ui: &Ui, font: u64) -> Option<RuleAsked> {
    ui.data_mut(|data| {
        let here = data.get_temp::<(u64, RuleAsked)>(asked_rule()).is_some_and(|(of, _)| of == font);
        if !here {
            return None;
        }
        let asked = data.get_temp::<(u64, RuleAsked)>(asked_rule());
        data.remove::<(u64, RuleAsked)>(asked_rule());
        asked.map(|(_, ask)| ask)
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

fn asked_name() -> Id {
    Id::unique("glyphcraft.nameInFontInfo")
}

/// Opens Font Info on its page Font with the cursor in the field of the name `key`, which is added if the font lacks it.
pub fn show_name(ui: &Ui, cx: &Cx<'_>, key: &'static str) {
    if let Some(doc) = cx.doc() {
        ui.data_mut(|data| data.insert_temp(asked_name(), (doc.id, key)));
    }
    show_names(ui, cx);
}

/// The name field that was asked for in the font `font`, once.
pub fn take_name(ui: &Ui, font: u64) -> Option<&'static str> {
    ui.data_mut(|data| {
        let here = data.get_temp::<(u64, &'static str)>(asked_name()).is_some_and(|asked| asked.0 == font);
        if here { data.remove_temp::<(u64, &'static str)>(asked_name()).map(|asked| asked.1) } else { None }
    })
}

fn asked_metrics() -> Id {
    Id::unique("glyphcraft.metricsInFontInfo")
}

/// Opens Font Info at the vertical metrics, of the master `id` when one is named.
pub fn show_metrics(ui: &Ui, cx: &Cx<'_>, id: Option<&str>) {
    if let Some(doc) = cx.doc() {
        ui.data_mut(|data| data.insert_temp(asked_metrics(), (doc.id, id.map(str::to_owned))));
        ui.ctx().request_repaint();
    }
    cx.open("22.1");
}

/// Whether the vertical metrics were asked for in the font `font`, and of which master; once.
pub fn take_metrics(ui: &Ui, font: u64) -> Option<Option<String>> {
    ui.data_mut(|data| {
        let here = data.get_temp::<(u64, Option<String>)>(asked_metrics()).is_some_and(|asked| asked.0 == font);
        if here { data.remove_temp::<(u64, Option<String>)>(asked_metrics()).map(|asked| asked.1) } else { None }
    })
}

fn asked_names() -> Id {
    Id::unique("glyphcraft.namesInFontInfo")
}

/// Opens Font Info on its page Font, not on the page used last.
pub fn show_names(ui: &Ui, cx: &Cx<'_>) {
    if let Some(doc) = cx.doc() {
        ui.data_mut(|data| data.insert_temp(asked_names(), doc.id));
        ui.ctx().request_repaint();
    }
    cx.open("22.1");
}

/// Whether the page Font was asked for in the font `font`, once.
pub fn take_names(ui: &Ui, font: u64) -> bool {
    ui.data_mut(|data| {
        let here = data.get_temp::<u64>(asked_names()) == Some(font);
        if here {
            data.remove_temp::<u64>(asked_names());
        }
        here
    })
}

/// Opens Font Info with the forms `letter` has for languages, where one for another language is added.
pub fn show_languages(cx: &Cx<'_>, letter: &str) {
    if let Some(doc) = cx.doc() {
        LETTER.set(Some((doc.id, letter.to_owned())));
    }
    cx.open("22.1");
}

/// The letter whose forms were asked for in the font `font`, once.
pub fn take_letter(font: u64) -> Option<String> {
    LETTER.with_borrow_mut(|asked| asked.take_if(|(of, _)| *of == font)).map(|(_, letter)| letter)
}
