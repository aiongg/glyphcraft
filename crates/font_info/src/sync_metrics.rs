//! 23.4.5 Sync Vertical Metrics: the line spacing all masters would get, beside what they have now.

use egui::Ui;
use glyphcraft_compile::info::GlobalMetrics;
use glyphcraft_kit::controls::check;
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::engine::model::Font;
use glyphcraft_kit::{Cx, Label, Part, Room, Value, json, own};
use glyphcraft_widgets::Beside;
use glyphcraft_widgets::blocks::{ValueRow, ValueTable, Valued};
use glyphcraft_widgets::form::refusal;

use crate::sheet::{as_number, batch, with};

const TYPO: &str = "Use Typo Metrics";
/// The columns, and in each row the entry of every column.
const COLUMNS: [&str; 3] = ["Typo", "Hhea", "Win"];
const ROWS: [(&str, [Option<usize>; 3]); 3] =
    [("Ascender", [Some(0), Some(3), Some(6)]), ("Descender", [Some(1), Some(4), Some(7)]), ("Line gap", [Some(2), Some(5), None])];
/// The entries, their names here, and whether the masters' lowest value is the widest one.
const ENTRIES: [(&str, &str, bool); 8] = [
    ("typoAscender", "Typo Ascender", false),
    ("typoDescender", "Typo Descender", true),
    ("typoLineGap", "Typo Line Gap", false),
    ("hheaAscender", "Hhea Ascender", false),
    ("hheaDescender", "Hhea Descender", true),
    ("hheaLineGap", "Hhea Line Gap", false),
    ("winAscent", "Win Ascent", false),
    ("winDescent", "Win Descent", false),
];

struct Plan {
    /// For each of [`ENTRIES`] the lowest and highest value the masters have now, and the one they would get.
    values: Vec<Valued>,
    /// What single exports say themselves, which goes: the export, the key of the entry and its value.
    exports: Vec<(String, String, f64)>,
}

pub struct SyncMetrics {
    plan: Beside<Plan>,
    typo: bool,
    /// The values on show, which Sync writes; none while they are calculated.
    values: Option<Vec<f64>>,
}

impl Default for SyncMetrics {
    fn default() -> SyncMetrics {
        SyncMetrics { plan: Beside::default(), typo: true, values: None }
    }
}

impl Part for SyncMetrics {
    fn room(&self) -> Room {
        Room::Size([430.0, 440.0])
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let worked = self.plan.get(ui, cx, "", work_out);
        let plan = match worked.as_deref() {
            Some(Err(e)) => {
                self.values = None;
                refusal(ui, e);
                return;
            }
            Some(Ok(plan)) => Some(plan),
            None => None,
        };
        let values = plan.map(|plan| plan.values.iter().map(|value| value.then).collect());
        if self.values != values {
            self.values = values;
            // Sync can be pressed from now on.
            ui.ctx().request_repaint();
        }
        let value = |entry: Option<usize>| plan?.values.get(entry?).copied();
        let rows: Vec<ValueRow<'_>> = ROWS.iter().map(|(name, entries)| (*name, entries.iter().map(|entry| value(*entry)).collect())).collect();
        let gone = plan.into_iter().flat_map(|plan| &plan.exports).map(|(export, key, old)| {
            let label = ENTRIES.iter().find(|(known, ..)| *known == key.as_str()).map_or_else(|| own(key), |(_, label, _)| Label::from(*label));
            (export.clone(), format!("{label} {old}"))
        });
        let gone: Vec<(String, String)> = gone.collect();
        ValueTable::new(&COLUMNS, &rows).waiting(plan.is_none()).gone(&gone).show(ui);
    }

    fn options(&mut self, ui: &mut Ui, _: &Cx<'_>) {
        if let Some(on) = check(ui, TYPO, self.typo) {
            self.typo = on;
        }
    }

    fn ready(&self, button: &str, _: &Cx<'_>) -> bool {
        button == "Cancel" || self.values.is_some()
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        if button != "Sync" {
            return true;
        }
        let Some(values) = self.values.clone() else { return false };
        let typo = self.typo;
        cx.work(move |session, _, _| {
            let masters: Vec<String> = session.font().ok()?.masters.iter().map(|master| master.id.clone()).collect();
            let about = json!({"scope": "master", "targets": masters});
            let mut steps: Vec<(&str, Value)> = ENTRIES.iter().zip(&values).map(|((key, ..), value)| set(&about, key, &json!(value))).collect();
            // Takes the values of single exports away.
            steps.push(("font.info.syncFamilyValues", json!({"values": ["verticalMetrics"]})));
            steps.push(set(&json!({"scope": "font"}), TYPO, &json!(typo)));
            batch(session, "Sync Vertical Metrics", steps).err()
        });
        true
    }
}

fn set(about: &Value, key: &str, value: &Value) -> (&'static str, Value) {
    let row = json!({"kind": "param", "key": key});
    ("font.info.editRow", with(about, &[("row", row), ("edit", json!({"kind": "value", "value": value}))]))
}

/// The values the compiler gives a master now, in the order of [`ENTRIES`].
fn now(font: &Font, master: &str) -> Result<[f64; 8], String> {
    let all = GlobalMetrics::of_master(font, master).map_err(|e| e.to_string())?;
    let typo = [all.typo_ascender, all.typo_descender, all.typo_line_gap];
    let [a, b, c] = typo;
    Ok([a, b, c, all.hhea_ascender, all.hhea_descender, all.hhea_line_gap, all.win_ascent, all.win_descent].map(f64::round))
}

/// Asks the engine what it would write for each master, and takes the widest value of all masters for every one.
fn work_out(session: &mut Session) -> Result<Plan, String> {
    let answer = session.execute("font.info.syncVerticalMetrics", &json!({"dryRun": true})).map_err(|e| glyphcraft_kit::plain(&e))?;
    let changed: Vec<&Value> = answer.get("changed").and_then(Value::as_array).into_iter().flatten().collect();
    let text = |entry: &Value, key: &str| entry.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();
    let model = session.font().map_err(|e| glyphcraft_kit::plain(&e))?;
    let old: Vec<[f64; 8]> = model.masters.iter().map(|master| now(model, &master.id)).collect::<Result<_, _>>()?;
    let mut values = Vec::new();
    for (at, (key, _, lowest)) in ENTRIES.iter().enumerate() {
        let have: Vec<f64> = old.iter().filter_map(|own| own.get(at).copied()).collect();
        let (from, to) = have.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(from, to), value| (from.min(*value), to.max(*value)));
        let told: Vec<&&Value> = changed.iter().filter(|entry| text(entry, "scope") == "master" && text(entry, "field") == *key).collect();
        let mut new: Vec<f64> = told.iter().filter_map(|entry| as_number(entry.get("new")?)).collect();
        // A master that isn't named has the value already.
        let named = |name: &str| told.iter().any(|entry| text(entry, "target") == name);
        let unnamed = model.masters.iter().zip(&old).filter(|(master, _)| !named(&master.name));
        new.extend(unnamed.filter_map(|(_, own)| own.get(at).copied()));
        let widest = if *lowest { new.into_iter().reduce(f64::min) } else { new.into_iter().reduce(f64::max) };
        values.push(Valued { from, to, then: widest.unwrap_or(to) });
    }
    let gone = changed.iter().filter(|entry| text(entry, "scope") == "instance");
    let exports = gone.map(|entry| (text(entry, "target"), text(entry, "field"), entry.get("old").and_then(as_number).unwrap_or_default()));
    Ok(Plan { values, exports: exports.collect() })
}
