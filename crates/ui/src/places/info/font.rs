//! The page Font (card I1): units and grid, how names and components behave, how far the arrows go, and the version of the
//! file.

use std::ops::RangeInclusive;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, Label, WordSet as _};
use egui::{Rect, Ui, vec2};
use glyphcraft_engine::fontinfo::UPM_RANGE;
use serde_json::{Map, Value, json};

use super::fields::{self, Fields};
use crate::app::models::font_exports::sentence;
use crate::app::models::font_info::{FieldWarning, field_warnings};
use crate::app::plain_text;
use crate::app::tongue::Tongue;
use crate::panels::font_info::param_value::number_json;
use crate::places::PlaceCx;
use crate::places::kit::panel::{self, Button, Choice, List, Number, Section, Turn};
use crate::places::tokens::{Look, part};

craft::ui::words! {
    /// The words of the page Font.
    pub struct FontPageWords {
        units_and_grid: "glyphcraftInfoFont.unitsAndGrid" = "Units and grid";
        units: "glyphcraftInfoFont.units" = "Units per em";
        grid: "glyphcraftInfoFont.grid" = "Grid step";
        subdivision: "glyphcraftInfoFont.subdivision" = "Subdivision";
        scale: "glyphcraftInfoFont.scale" = "Scale Font…";
        new_units: "glyphcraftInfoFont.newUnits" = "New units per em";
        scale_now: "glyphcraftInfoFont.scaleNow" = "Scale";
        wrong: "glyphcraftInfoFont.wrong" = "A number";
        behavior: "glyphcraftInfoFont.behavior" = "Behavior";
        own_names: "glyphcraftInfoFont.ownNames" = "Keep custom glyph names";
        align: "glyphcraftInfoFont.align" = "Align components automatically";
        alternates: "glyphcraftInfoFont.alternates" = "Keep alternates beside base glyph";
        arrows: "glyphcraftInfoFont.arrows" = "Arrow keys";
        shift: "glyphcraftInfoFont.shift" = "With Shift";
        command: "glyphcraftInfoFont.command" = "With Command";
        ctrl: "glyphcraftInfoFont.ctrl" = "With Ctrl";
        file: "glyphcraftInfoFont.file" = "Files";
        format: "glyphcraftInfoFont.format" = "File format";
        format_2: "glyphcraftInfoFont.format2" = "Version 2";
        format_3: "glyphcraftInfoFont.format3" = "Version 3";
        format_4: "glyphcraftInfoFont.format4" = "Version 4";
        kind: "glyphcraftInfoFont.kind" = "Font type";
        kind_default: "glyphcraftInfoFont.kindDefault" = "Default";
        kind_variable: "glyphcraftInfoFont.kindVariable" = "Variable";
    }
}

/// The units, which leave the glyphs as they are.
const UNITS: &str = "unitsPerEm";
/// The button that scales the glyphs to other units.
pub const SCALE: &str = "scaleToUnitsPerEm";
const GRID: &str = "gridSpacing";
const SUBDIVISION: &str = "gridSubdivision";
const SHIFT: &str = "keyboardIncrementShift";
const COMMAND: &str = "keyboardIncrementCmd";
const OWN_NAMES: &str = "useCustomNaming";
const BY_HAND: &str = "disableAutomaticAlignment";
const ALTERNATES: &str = "keepAlternatesNextToBase";
const FORMAT: &str = "fileFormatVersion";
const KIND: &str = "fontType";

/// The units most fonts have.
const COMMON: [f64; 4] = [1000.0, 1024.0, 2000.0, 2048.0];
/// The most a grid step, an arrow and a subdivision take, and the least an arrow does.
const FAR: f64 = 10_000.0;
const FINEST: f64 = 1000.0;
const NEAR: f64 = 0.001;

/// The name of a field, in the language of the words.
type Named = fn(&FontPageWords) -> &Label;

/// What the page knows of the font, for one revision of it.
#[derive(Default)]
pub struct Settings {
    of: Option<(u64, u64)>,
    /// The answer of `font.settings.get`.
    values: Value,
    warnings: Vec<FieldWarning>,
    /// The units Scale Font is to give while it is open, and what they were before a drag.
    scale: Option<(f64, f64)>,
}

/// The command that changes one setting.
fn set(key: &str, value: Value) -> CommandRef {
    let mut params = Map::new();
    params.insert(key.to_string(), value);
    CommandRef::with_params("font.settings.set", Value::Object(params))
}

/// The field for a number of units per em.
fn units_field(name: &str, units: f64) -> Number<'_> {
    Number::new(name, Some(units)).common(&COMMON).decimals(0).range(f64::from(*UPM_RANGE.start())..=f64::from(*UPM_RANGE.end()))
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
        fields.unfold(cx, "info.units", &[UNITS, SCALE, GRID, SUBDIVISION]);
        Section::new("info.units", words.units_and_grid.as_str()).show(ui, cx, |ui, cx| {
            self.units(ui, cx, fields, &words);
            self.number(ui, cx, fields, (GRID, |words| &words.grid), (0.0..=FAR, 3), &words);
            self.number(ui, cx, fields, (SUBDIVISION, |words| &words.subdivision), (1.0..=FINEST, 0), &words);
            self.scale(ui, cx, fields, &words);
        });
        fields.unfold(cx, "info.behavior", &[OWN_NAMES, BY_HAND, ALTERNATES]);
        Section::new("info.behavior", words.behavior.as_str()).show(ui, cx, |ui, cx| {
            // The font states that components are placed by hand; the switch says the opposite.
            let switches = [(OWN_NAMES, &words.own_names, true), (BY_HAND, &words.align, false), (ALTERNATES, &words.alternates, true)];
            for (key, name, as_stated) in switches {
                let stated = self.values.get(key).and_then(Value::as_bool).unwrap_or(false);
                if let Some(on) = fields.switch(ui, key, name.as_str(), stated == as_stated) {
                    let command = set(key, json!(on == as_stated));
                    fields.run(cx, key, &command.id, command.params);
                }
            }
        });
        fields.unfold(cx, "info.file", &[FORMAT, KIND]);
        Section::new("info.file", words.file.as_str()).show(ui, cx, |ui, cx| {
            let format = self.values.get(FORMAT).and_then(Value::as_i64).unwrap_or(3);
            let formats =
                [Choice::new(2_i64, words.format_2.as_str()), Choice::new(3, words.format_3.as_str()), Choice::new(4, words.format_4.as_str())];
            let name = words.format.as_str();
            if let Some(picked) = fields.list_row(ui, FORMAT, name, List::new(name, Some(&format), &formats)) {
                fields.run(cx, FORMAT, "font.settings.set", json!({ FORMAT: picked }));
            }
            let kind = self.values.get(KIND).and_then(Value::as_str).unwrap_or("default").to_string();
            let kinds =
                [Choice::new("default".to_string(), words.kind_default.as_str()), Choice::new("variable".to_string(), words.kind_variable.as_str())];
            let name = words.kind.as_str();
            if let Some(picked) = fields.list_row(ui, KIND, name, List::new(name, Some(&kind), &kinds)) {
                fields.run(cx, KIND, "font.settings.set", json!({ KIND: picked }));
            }
        });
        fields.unfold(cx, "info.arrows", &[SHIFT, COMMAND]);
        Section::new("info.arrows", words.arrows.as_str()).show(ui, cx, |ui, cx| {
            let command: Named = if cfg!(target_os = "macos") { |words| &words.command } else { |words| &words.ctrl };
            self.number(ui, cx, fields, (SHIFT, |words| &words.shift), (NEAR..=FAR, 3), &words);
            self.number(ui, cx, fields, (COMMAND, command), (NEAR..=FAR, 3), &words);
        });
    }

    /// The units, with what the engine says against them.
    fn units(&self, ui: &mut Ui, cx: &mut PlaceCx<'_>, fields: &mut Fields, words: &FontPageWords) {
        let name = words.units.as_str();
        let rect = panel::row(ui, name);
        let now = f64::from(cx.view.doc.font.units_per_em);
        if let Some(turn) = fields.number(ui, UNITS, units_field(name, now), rect, words.wrong.as_str()) {
            let command = |to: f64| CommandRef::with_params("font.info.set", json!({ "values": { UNITS: number_json(to) } }));
            fields.turn(cx, UNITS, FontPageWords::english().units.as_str(), turn, command);
        }
        fields.fault(ui, UNITS);
        for warning in self.warnings.iter().filter(|warning| warning.field == UNITS) {
            let why = plain_text::refusal(&Tongue::of(ui), &warning.message, None);
            fields::lines(ui, &sentence(&why), Look::of(ui).warn);
        }
    }

    /// A row for the setting `key`, a number in `range` with so many decimals.
    fn number(
        &self,
        ui: &mut Ui,
        cx: &mut PlaceCx<'_>,
        fields: &mut Fields,
        (key, named): (&'static str, Named),
        (range, decimals): (RangeInclusive<f64>, usize),
        words: &FontPageWords,
    ) {
        let name = named(words).as_str();
        let rect = panel::row(ui, name);
        let number = Number::new(name, self.values.get(key).and_then(Value::as_f64)).range(range).decimals(decimals);
        if let Some(turn) = fields.number(ui, key, number, rect, words.wrong.as_str()) {
            fields.turn(cx, key, named(&FontPageWords::english()).as_str(), turn, |to| set(key, number_json(to)));
        }
        fields.fault(ui, key);
    }

    /// The button that scales the glyphs along with the units, and the popover that asks for the units.
    fn scale(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, fields: &mut Fields, words: &FontPageWords) {
        let rect = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), part::field()));
        if fields.reach(ui, SCALE, rect) {
            fields.found();
        }
        let opener = fields::button(ui, Button::new(words.scale.as_str()));
        let now = f64::from(cx.view.doc.font.units_per_em);
        let (mut to, mut before) = self.scale.unwrap_or((now, now));
        let pressed = panel::popover(ui, &opener, words.scale.as_str(), part::POPOVER, |ui| {
            let rect = panel::row(ui, words.units.as_str());
            match units_field(words.new_units.as_str(), to).show(ui, rect) {
                Some(Turn::Begin) => before = to,
                Some(Turn::Back) => to = before,
                Some(Turn::To(units) | Turn::Done(units) | Turn::Put(units)) => to = units,
                None => {}
            }
            let rect = panel::one(ui);
            Button::new(words.scale_now.as_str()).main().show(ui, rect).clicked()
        });
        self.scale = pressed.is_some().then_some((to, before));
        if pressed == Some(true) {
            panel::shut(ui, &opener);
            self.scale = None;
            if to != now {
                fields.run(cx, SCALE, "font.info.scaleToUnitsPerEm", json!({ "unitsPerEm": number_json(to) }));
            }
        }
        fields.fault(ui, SCALE);
    }
}
