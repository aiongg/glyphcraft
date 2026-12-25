//! The variable fonts under the styles: a row for each setting, whose gear unfolds what is set up for it.

use std::collections::BTreeSet;

use egui::{Rect, Ui, UiBuilder, vec2};
use serde_json::{Map, Value, json};

use super::{Files, FilesWords, list, text, version};
use crate::places::PlaceCx;
use crate::places::kit::Icon;
use crate::places::kit::panel::{self, HeadIcon, Row, RowTurn, Segment, Text};
use crate::places::tokens::part;

const EDIT: &str = "font.instance.editVariableFontSetting";

/// A variable font setting as the engine gives it.
#[derive(Clone, Debug, Default)]
pub(super) struct Setting {
    /// Its place among the font's instances; `None` while the font has no setting of its own.
    instance: Option<u64>,
    name: String,
    /// The file name stated for it, and the one its file has.
    file: String,
    stem: String,
    /// The id and name of each master, and whether it takes part. None where the engine could not say.
    masters: Vec<(String, String, bool)>,
}

impl Setting {
    fn read(of: &Value) -> Setting {
        let master = |m: &Value| (text(m, "id"), text(m, "name"), m.get("on").and_then(Value::as_bool) == Some(true));
        Setting {
            instance: of.get("instance").and_then(Value::as_u64),
            name: text(of, "name"),
            file: text(of, "fileName"),
            stem: text(of, "stem"),
            masters: list(of, "masters").map(master).collect(),
        }
    }

    /// The parameters that change `key` of this setting, the one at `nth`.
    fn change(&self, nth: usize, key: &str, value: Value) -> Value {
        let mut out = Map::new();
        match self.instance {
            Some(at) => out.insert("instance".into(), json!(at)),
            None => out.insert("setting".into(), json!(nth)),
        };
        out.insert(key.into(), value);
        Value::Object(out)
    }
}

/// What the rows say of the files.
pub(super) struct Said<'a> {
    /// The containers the files come in.
    pub containers: &'a str,
    /// What keeps them from being written.
    pub why: Option<String>,
    /// Draws the sign of that, or nothing, in the room of a style's check, which is this wide.
    pub mark: &'a dyn Fn(&Ui, Rect),
    pub room: f32,
}

impl Files {
    /// The settings for the font as it is, asked of the engine once for each of its states.
    pub(super) fn settings(&mut self, cx: &mut PlaceCx<'_>) -> Vec<Setting> {
        let of = version(cx);
        if let Some((_, kept)) = self.variable.as_ref().filter(|(at, _)| *at == of) {
            return kept.clone();
        }
        let reply = cx.query("font.instance.variableFontSettings", &json!({})).unwrap_or_default();
        let mut out: Vec<Setting> = list(&reply, "settings").map(Setting::read).collect();
        // The files have their row also where the engine cannot say what is set up; what stops them says why.
        if out.is_empty() {
            out.push(Setting::default());
        }
        self.variable = Some((of, out.clone()));
        out
    }
}

/// The rows, with the fields of those in `unfolded`. `cff2`: the outlines of the files.
pub(super) fn rows(
    ui: &mut Ui,
    cx: &mut PlaceCx<'_>,
    words: &FilesWords,
    settings: &[Setting],
    said: &Said<'_>,
    unfolded: &mut BTreeSet<usize>,
    cff2: &mut bool,
) {
    for (nth, setting) in settings.iter().enumerate() {
        let name = if settings.len() > 1 { setting.name.as_str() } else { words.variable.as_str() };
        let open = unfolded.contains(&nth);
        let turn = panel::list(ui, |ui| {
            let gear = HeadIcon::new("settings", Icon::Gear, words.variable_settings.as_str());
            let row = Row::new(("variable", nth), name).icons(vec![gear]).on(open).paint(said.room, said.mark);
            let row = row.quiet(if said.why.is_some() { super::pane::NONE } else { said.containers });
            let (response, turn) = row.show(ui);
            if let Some(why) = &said.why {
                let _ = response.on_hover_text(why);
            }
            turn
        });
        if matches!(turn, Some(RowTurn::Icon(_))) && !unfolded.remove(&nth) {
            unfolded.insert(nth);
        }
        if unfolded.contains(&nth) {
            // With one setting the outlines stand with its fields.
            let own = (settings.len() == 1).then_some(&mut *cff2);
            ui.push_id(("export.variable", nth), |ui| fields(ui, cx, words, nth, setting, own));
        }
    }
    if settings.len() > 1 {
        outlines(ui, words, words.variable_outlines.as_str(), cff2);
    }
}

/// The kind of outlines. It is of the export and not of the font, the same for every setting.
fn outlines(ui: &mut Ui, words: &FilesWords, label: &str, cff2: &mut bool) {
    let row = panel::row(ui, label);
    let kinds = [Segment::words(false, words.true_type.as_str()), Segment::words(true, words.cff2.as_str())];
    if let Some(picked) = panel::segments(ui, row, Some(*cff2), &kinds) {
        *cff2 = picked;
    }
}

fn fields(ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &FilesWords, nth: usize, setting: &Setting, cff2: Option<&mut bool>) {
    if !setting.masters.is_empty() {
        let row = panel::row(ui, words.name.as_str());
        if let Some(typed) = Text::new(words.name.as_str(), Some(&setting.name)).show(ui, row)
            && !typed.trim().is_empty()
        {
            cx.run(EDIT, setting.change(nth, "name", json!(typed)));
        }
        let row = panel::row(ui, words.file_name.as_str());
        if let Some(typed) = Text::new(words.file_name.as_str(), Some(&setting.file)).placeholder(&setting.stem).show(ui, row) {
            cx.run(EDIT, setting.change(nth, "fileName", json!(typed)));
        }
        let taking = setting.masters.iter().filter(|(_, _, on)| *on).count();
        for (at, (id, name, on)) in setting.masters.iter().enumerate() {
            // One master at least takes part.
            let alone = *on && taking == 1;
            // The label stands beside the first check, the checks in the column of the fields.
            let row = panel::row(ui, if at == 0 { words.master_checks.as_str() } else { "" });
            let room = Rect::from_center_size(row.center(), vec2(row.width(), part::check()));
            let mut beside = ui.new_child(UiBuilder::new().max_rect(room).id_salt(("master", at)));
            let turned = panel::check(&mut beside, name, Some(*on), alone);
            if let Some(turned) = turned {
                let on = setting.masters.iter().filter(|(other, _, on)| if other == id { turned } else { *on });
                let on: Vec<&str> = on.map(|(id, _, _)| id.as_str()).collect();
                cx.run(EDIT, setting.change(nth, "masters", json!(on)));
            }
        }
    }
    if let Some(cff2) = cff2 {
        outlines(ui, words, words.outlines.as_str(), cff2);
    }
}
