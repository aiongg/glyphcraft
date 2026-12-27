//! 23.4.5 Sync Vertical Metrics: the line spacing all masters would get, beside what they have now.

use egui::{ScrollArea, Sense, Ui, vec2};
use glyphcraft_compile::info::GlobalMetrics;
use glyphcraft_kit::controls::{check, words};
use glyphcraft_kit::engine::model::Font;
use glyphcraft_kit::engine::{BaseSession, Session};
use glyphcraft_kit::{Cx, Look, Part, Value, gap, json, size};
use glyphcraft_widgets::Beside;
use glyphcraft_widgets::form::row;

use crate::sheet::as_number;

const TYPO: &str = "Use Typo Metrics";
const COLUMN: f32 = 110.0;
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

/// One entry: the lowest and highest value the masters have now, and the one they would get.
struct Line {
    from: f64,
    to: f64,
    new: f64,
}

struct Plan {
    lines: Vec<Line>,
    /// What single exports say themselves, which goes.
    exports: Vec<String>,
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
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let plan = self.plan.get(ui, cx, "", work_out);
        self.values = None;
        match plan.as_deref() {
            Some(Ok(plan)) => {
                self.values = Some(plan.lines.iter().map(|line| line.new).collect());
                table(ui, Some(plan), &mut self.typo);
            }
            Some(Err(e)) => cell(ui, ui.available_width(), e, Look::of(ui).bad),
            None => table(ui, None, &mut self.typo),
        }
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        if button != "Sync" {
            return true;
        }
        let Some(values) = self.values.clone() else { return false };
        let typo = self.typo;
        cx.work(move |session, _, _| {
            let step = session.one_step("Sync Vertical Metrics", |session| {
                let masters: Vec<String> = session.font()?.masters.iter().map(|master| master.id.clone()).collect();
                for ((key, ..), value) in ENTRIES.iter().zip(&values) {
                    set(session, &json!({"scope": "master", "targets": masters}), key, &json!(value))?;
                }
                // Takes the values of single exports away.
                session.execute("font.info.syncFamilyValues", &json!({"values": ["verticalMetrics"]}))?;
                set(session, &json!({"scope": "font"}), TYPO, &json!(typo))
            });
            step.err().map(|e| glyphcraft_kit::plain(&e))
        });
        true
    }
}

fn cell(ui: &mut Ui, width: f32, text: &str, color: egui::Color32) {
    let (place, _) = ui.allocate_exact_size(vec2(width, size::CONTROL), Sense::hover());
    words(ui, place, text, color);
}

/// The entries with their values, or with a word in their place while these are calculated.
fn table(ui: &mut Ui, plan: Option<&Plan>, typo: &mut bool) {
    let look = Look::of(ui);
    ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        row(ui, "", |ui| {
            cell(ui, COLUMN, "Old", look.quiet);
            cell(ui, COLUMN, "New", look.quiet);
        });
        for (at, (_, name, _)) in ENTRIES.iter().enumerate() {
            row(ui, name, |ui| match plan {
                Some(plan) => {
                    let Some(line) = plan.lines.get(at) else { return };
                    let same = line.from == line.new && line.to == line.new;
                    let old = if line.from == line.to { line.from.to_string() } else { format!("{} to {}", line.from, line.to) };
                    cell(ui, COLUMN, &old, look.quiet);
                    cell(ui, COLUMN, &line.new.to_string(), if same { look.quiet } else { look.text });
                }
                None if at == 0 => cell(ui, 2.0 * COLUMN, "Calculating…", look.quiet),
                None => cell(ui, COLUMN, "", look.quiet),
            });
        }
        ui.add_space(gap::S);
        row(ui, "", |ui| {
            if let Some(on) = check(ui, TYPO, *typo) {
                *typo = on;
            }
        });
        if let Some(plan) = plan.filter(|plan| !plan.exports.is_empty()) {
            ui.add_space(gap::S);
            cell(ui, ui.available_width(), "Removed from single exports:", look.quiet);
            plan.exports.iter().for_each(|line| cell(ui, ui.available_width(), line, look.text));
        }
    });
}

fn set(session: &mut BaseSession, about: &Value, key: &str, value: &Value) -> glyphcraft_kit::engine::Result<()> {
    let mut params = about.clone();
    if let Some(params) = params.as_object_mut() {
        params.insert("row".to_owned(), json!({"kind": "param", "key": key}));
        params.insert("edit".to_owned(), json!({"kind": "value", "value": value}));
    }
    session.execute("font.info.editRow", &params).map(|_| ())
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
    let mut lines = Vec::new();
    for (at, (key, _, lowest)) in ENTRIES.iter().enumerate() {
        let have: Vec<f64> = old.iter().filter_map(|values| values.get(at).copied()).collect();
        let (from, to) = have.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(from, to), value| (from.min(*value), to.max(*value)));
        let told: Vec<&&Value> = changed.iter().filter(|entry| text(entry, "scope") == "master" && text(entry, "field") == *key).collect();
        let mut new: Vec<f64> = told.iter().filter_map(|entry| as_number(entry.get("new")?)).collect();
        // A master that isn't named has the value already.
        let named = |name: &str| told.iter().any(|entry| text(entry, "target") == name);
        let unnamed = model.masters.iter().zip(&old).filter(|(master, _)| !named(&master.name));
        new.extend(unnamed.filter_map(|(_, values)| values.get(at).copied()));
        let widest = if *lowest { new.into_iter().reduce(f64::min) } else { new.into_iter().reduce(f64::max) };
        lines.push(Line { from, to, new: widest.unwrap_or(to) });
    }
    let gone = changed.iter().filter(|entry| text(entry, "scope") == "instance");
    let exports = gone.map(|entry| {
        let name = text(entry, "field");
        let label = ENTRIES.iter().find(|(key, ..)| *key == name).map_or(name.as_str(), |(_, label, _)| label);
        format!("{}: {label} {}", text(entry, "target"), entry.get("old").and_then(as_number).unwrap_or_default())
    });
    Ok(Plan { lines, exports: exports.collect() })
}
