//! The page Font: units and grid, how far the arrows go, how names and parts behave, and the version of the file.

use craft::ui::contract::Entry;
use craft::ui::runtime::env::{Env, Label};
use egui::{Rect, Ui, vec2};
use serde_json::{Map, Value, json};

use crate::app::models::font_exports::sentence;
use crate::app::models::font_info::{FieldWarning, field_warnings};
use crate::panels::font_info::param_value::number_json;
use crate::places::release::parts::{self, Field, Fields};
use crate::places::tokens::{Look, font, gap, size};
use crate::places::{PlaceCx, kit, weights};

craft::ui::words! {
    /// The words of the page Font.
    pub struct FontPageWords {
        title: "glyphcraftInfoFont.title" = "Font";
        units: "glyphcraftInfoFont.units" = "Units";
        scale: "glyphcraftInfoFont.scale" = "Scale glyphs to";
        wrong: "glyphcraftInfoFont.wrong" = "A number";
        grid: "glyphcraftInfoFont.grid" = "Grid";
        subdivision: "glyphcraftInfoFont.subdivision" = "Subdivision";
        shift: "glyphcraftInfoFont.shift" = "Arrow with Shift";
        command: "glyphcraftInfoFont.command" = "Arrow with Cmd";
        ctrl: "glyphcraftInfoFont.ctrl" = "Arrow with Ctrl";
        letters: "glyphcraftInfoFont.letters" = "Glyphs";
        own_names: "glyphcraftInfoFont.ownNames" = "Own glyph names";
        by_hand: "glyphcraftInfoFont.byHand" = "Components placed by hand";
        alternates: "glyphcraftInfoFont.alternates" = "Alternates beside base glyph";
        file: "glyphcraftInfoFont.file" = "File";
        format: "glyphcraftInfoFont.format" = "File format";
        format_2: "glyphcraftInfoFont.format2" = "Version 2";
        format_3: "glyphcraftInfoFont.format3" = "Version 3";
        format_4: "glyphcraftInfoFont.format4" = "Version 4";
        kind: "glyphcraftInfoFont.kind" = "Font type";
        kind_default: "glyphcraftInfoFont.kindDefault" = "Default";
        kind_variable: "glyphcraftInfoFont.kindVariable" = "Variable";
        axes: "glyphcraftInfoFont.axes" = "Axes…";
        heights: "glyphcraftInfoFont.heights" = "Heights…";
    }
}

/// The units, which leave the letters as they are.
const UNITS: &str = "unitsPerEm";
/// The field that scales the letters to other units.
pub const SCALE: &str = "scaleToUnitsPerEm";

/// What the page knows of the font, for one revision of it.
#[derive(Default)]
pub struct Settings {
    of: Option<(u64, u64)>,
    /// The answer of `font.settings.get`.
    values: Value,
    warnings: Vec<FieldWarning>,
}

/// A typed number.
fn number(text: &str) -> Option<f64> {
    text.trim().replace(',', ".").parse().ok().filter(|n: &f64| n.is_finite())
}

/// Changes one setting.
fn set(fields: &mut Fields, cx: &mut PlaceCx<'_>, key: &str, value: Value) {
    let mut params = Map::new();
    params.insert(key.to_string(), value);
    fields.run(cx, key, "font.settings.set", Value::Object(params));
}

impl Settings {
    fn read(&mut self, cx: &mut PlaceCx<'_>) {
        let now = (cx.view.doc.id, cx.view.doc.revision);
        if self.of != Some(now) {
            self.of = Some(now);
            self.values = cx.query("font.settings.get", &json!({})).unwrap_or_default();
            self.warnings = cx.query("font.info.get", &json!({ "keys": ["warnings"] })).map(|reply| field_warnings(&reply)).unwrap_or_default();
        }
    }

    pub fn page(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, fields: &mut Fields) {
        self.read(cx);
        let words = Env::of(ui).words::<FontPageWords>();
        parts::page(ui, words.title.as_str(), |ui| {
            ui.add_space(gap::S);
            self.units(ui, cx, fields, &words);
            let command = if cfg!(target_os = "macos") { &words.command } else { &words.ctrl };
            let numbers = [
                ("gridSpacing", &words.grid),
                ("gridSubdivision", &words.subdivision),
                ("keyboardIncrementShift", &words.shift),
                ("keyboardIncrementCmd", command),
            ];
            for (key, title) in numbers {
                let now = self.values.get(key).and_then(Value::as_f64).map(|n| n.to_string()).unwrap_or_default();
                let shown = Field { key, title: title.as_str(), text: &now, placeholder: "" };
                match parts::number_field(ui, cx, fields, &shown).map(|text| number(&text)) {
                    Some(Some(n)) => set(fields, cx, key, number_json(n)),
                    Some(None) => fields.refuse(key, words.wrong.as_str()),
                    None => {}
                }
            }
            parts::head(ui, words.letters.as_str());
            let flags: [(&str, &Label); 3] = [
                ("useCustomNaming", &words.own_names),
                ("disableAutomaticAlignment", &words.by_hand),
                ("keepAlternatesNextToBase", &words.alternates),
            ];
            for (key, title) in flags {
                let on = self.values.get(key).and_then(Value::as_bool).unwrap_or(false);
                let room = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), size::control()));
                if fields.reach(ui, key, room) {
                    fields.found();
                }
                if kit::switch(ui, title.as_str(), on) {
                    set(fields, cx, key, json!(!on));
                }
                fields.fault(ui, key);
            }
            ui.add_space(gap::S);
            parts::beside(ui, "elsewhere", |ui| {
                for (title, view) in [(&words.axes, "axes"), (&words.heights, "masters")] {
                    if kit::button(ui, title.as_str(), false, true).clicked() {
                        cx.go(weights::DEF.id, json!({ "view": view }));
                    }
                }
            });
            parts::head(ui, words.file.as_str());
            let format = self.values.get("fileFormatVersion").and_then(Value::as_i64).unwrap_or(3);
            let formats = [Entry::new(2_i64, words.format_2.clone()), Entry::new(3, words.format_3.clone()), Entry::new(4, words.format_4.clone())];
            if let Some(picked) = parts::choice(ui, fields, ("fileFormatVersion", words.format.as_str()), &format, &formats) {
                set(fields, cx, "fileFormatVersion", json!(picked));
            }
            let kind = self.values.get("fontType").and_then(Value::as_str).unwrap_or("default").to_string();
            let kinds =
                [Entry::new("default".to_string(), words.kind_default.clone()), Entry::new("variable".to_string(), words.kind_variable.clone())];
            if let Some(picked) = parts::choice(ui, fields, ("fontType", words.kind.as_str()), &kind, &kinds) {
                set(fields, cx, "fontType", json!(picked));
            }
        });
    }

    /// The units, and the field that scales the letters along with them.
    fn units(&self, ui: &mut Ui, cx: &mut PlaceCx<'_>, fields: &mut Fields, words: &FontPageWords) {
        let now = cx.view.doc.font.units_per_em.to_string();
        let shown = [
            (Field { key: UNITS, title: words.units.as_str(), text: &now, placeholder: "" }, "font.info.set"),
            (Field { key: SCALE, title: words.scale.as_str(), text: "", placeholder: &now }, "font.info.scaleToUnitsPerEm"),
        ];
        for (field, command) in shown {
            match parts::field(ui, cx, fields, &field).map(|text| number(&text)) {
                Some(Some(n)) if field.key == UNITS => fields.run(cx, UNITS, command, json!({ "values": { "unitsPerEm": number_json(n) } })),
                Some(Some(n)) => fields.run(cx, SCALE, command, json!({ "unitsPerEm": number_json(n) })),
                Some(None) => fields.refuse(field.key, words.wrong.as_str()),
                None => {}
            }
            for warning in self.warnings.iter().filter(|warning| warning.field == field.key) {
                ui.add_space(gap::XS);
                parts::lines(ui, &sentence(&warning.message), font(size::SMALL), Look::of(ui).warn);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::number;

    #[test]
    fn a_number_is_typed_with_a_point_or_a_comma() {
        assert_eq!(["1000", " 0.5", "2,5", "", "x", "inf"].map(number), [Some(1000.0), Some(0.5), Some(2.5), None, None, None]);
    }
}
