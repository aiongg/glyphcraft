//! File › Import › Metrics… and 23.5.11: what to take from a text file with spacing and kerning, or an AFM.

use glyphcraft_kit::controls::{check, pick};
use glyphcraft_kit::state::Question;
use glyphcraft_kit::{Cx, FilePick, Part, Room, RowDef, RowState, Ui, Value, json, plain, size};
use glyphcraft_widgets::form;

const COMMAND: &str = "file.importMetrics";
const DIALOG: &str = "23.5.11";
/// The ways of 14.1.8, each with its name in the command.
const FROM: [(&str, &str); 4] =
    [("Left and Width", "lsbAndWidth"), ("Right and Width", "rsbAndWidth"), ("Both Sides", "bothSidebearings"), ("Width, Centered", "widthCentered")];
/// The most names listed one by one.
const NAMED: usize = 4;

pub const ROW: RowDef = RowDef::new("file.import.metrics", choose).when(|cx| if cx.font().is_some() { RowState::ON } else { RowState::OFF });

fn choose(cx: &Cx<'_>) {
    let kinds = vec![("Spacing and kerning".to_owned(), vec!["txt", "afm"])];
    cx.pick_files(FilePick { title: "Import Metrics".to_owned(), kinds, ..FilePick::default() }, |cx, files| {
        let Some(file) = files.into_iter().next() else { return };
        let names: Vec<String> = match cx.tab() {
            Some(_) => cx.letter().map(str::to_owned).into_iter().collect(),
            None => cx.stand.picked.iter().cloned().collect(),
        };
        let params = json!({ "file": file, "master": cx.master() });
        cx.desk(move |_, stand| stand.question = Some(Question { command: COMMAND, params, names }));
        cx.open(DIALOG);
    });
}

pub struct Metrics {
    spacing: bool,
    kerning: bool,
    groups: bool,
    from: usize,
    only: bool,
}

impl Default for Metrics {
    fn default() -> Metrics {
        Metrics { spacing: true, kerning: true, groups: true, from: 0, only: false }
    }
}

fn question<'a>(cx: &Cx<'a>) -> Option<&'a Question> {
    cx.stand.question.as_ref().filter(|question| question.command == COMMAND)
}

/// Whether the file can hold kerning groups.
fn has_groups(question: &Question) -> bool {
    let file = question.params.get("file").and_then(Value::as_str).unwrap_or_default();
    !std::path::Path::new(file).extension().is_some_and(|end| end.eq_ignore_ascii_case("afm"))
}

fn tick(ui: &mut Ui, label: &str, on: &mut bool, enabled: bool) {
    ui.add_enabled_ui(enabled, |ui| {
        if let Some(now) = check(ui, label, *on && enabled) {
            *on = now;
        }
    });
}

impl Part for Metrics {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(question) = question(cx) else { return };
        let groups = has_groups(question);
        form::row(ui, "What", |ui| tick(ui, "Spacing", &mut self.spacing, true));
        form::row(ui, "", |ui| tick(ui, "Kerning", &mut self.kerning, true));
        form::row(ui, "", |ui| tick(ui, "Groups", &mut self.groups, groups));
        if !groups {
            form::note(ui, "An AFM has no kerning groups.", glyphcraft_kit::Look::of(ui).quiet);
        }
        form::row(ui, "Spacing from", |ui| {
            let width = ui.available_width().min(180.0);
            ui.add_enabled_ui(self.spacing, |ui| {
                if let Some(now) = pick(ui, "Spacing from", self.from, &FROM.map(|(name, _)| name.to_owned()), width) {
                    self.from = now;
                }
            });
        });
        let few = match question.names.len() {
            0 => "Selected Glyphs".to_owned(),
            1 => "Selected Glyphs (1)".to_owned(),
            count => format!("Selected Glyphs ({count})"),
        };
        form::row(ui, "", |ui| tick(ui, &few, &mut self.only, !question.names.is_empty()));
        ui.add_space(size::CONTROL / 4.0);
        form::note(ui, "Kerning replaces all pairs of this master. One Undo takes everything back.", glyphcraft_kit::Look::of(ui).quiet);
    }

    fn room(&self) -> Room {
        Room::Wide(400.0)
    }

    fn ready(&self, button: &str, cx: &Cx<'_>) -> bool {
        button != "Import" || self.spacing || self.kerning || (self.groups && question(cx).is_some_and(has_groups))
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        if let Some(question) = question(cx).filter(|_| button == "Import") {
            let mut params = question.params.clone();
            let from = FROM.get(self.from).map(|(_, name)| *name);
            if let Some(map) = params.as_object_mut() {
                map.insert("importKerning".to_owned(), json!(self.kerning));
                map.insert("importKerningGroups".to_owned(), json!(self.groups && has_groups(question)));
                map.insert("importMetrics".to_owned(), if self.spacing { json!(from) } else { json!(false) });
                if self.only {
                    map.insert("glyphs".to_owned(), json!(question.names));
                }
            }
            cx.work(move |session, _, _| match session.execute(COMMAND, &params) {
                Ok(reply) => Some(told(&reply)),
                Err(e) => Some(plain(&e)),
            });
        }
        cx.desk(|_, stand| stand.question = None);
        true
    }
}

/// What came in, and what was left out.
fn told(reply: &Value) -> String {
    let part = |of: &str, key: &str| reply.get(of).and_then(|part| part.get(key));
    let count = |value: Option<&Value>| value.and_then(|value| value.as_u64().or_else(|| u64::try_from(value.as_array()?.len()).ok()));
    let many = |count: u64, one: &str| if count == 1 { format!("1 {one}") } else { format!("{count} {one}s") };
    let mut came = Vec::new();
    came.extend(count(part("metrics", "glyphs")).map(|n| format!("spacing of {}", many(n, "glyph"))));
    came.extend(count(part("kerning", "pairs")).map(|n| many(n, "kerning pair")));
    came.extend(count(part("groups", "glyphs")).map(|n| format!("groups of {}", many(n, "glyph"))));
    let mut words = if came.is_empty() { "Nothing was imported".to_owned() } else { format!("Imported: {}", came.join(", ")) };
    let list = |values: Vec<&str>| {
        let more = values.len().saturating_sub(NAMED);
        let named: Vec<&str> = values.into_iter().take(NAMED).collect();
        if more > 0 { format!("{} and {more} more", named.join(", ")) } else { named.join(", ") }
    };
    let names =
        |of: &str, key: &str| -> Vec<&str> { part(of, key).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect() };
    let mut lacking = names("metrics", "unknownGlyphs");
    for other in names("kerning", "unknownGlyphs").into_iter().chain(names("groups", "unknownGlyphs")) {
        if !lacking.contains(&other) {
            lacking.push(other);
        }
    }
    if !lacking.is_empty() {
        words.push_str(&format!("; not in this font: {}", list(lacking)));
    }
    let skipped: Vec<&str> =
        part("metrics", "skipped").and_then(Value::as_array).into_iter().flatten().filter_map(|skipped| skipped.get("glyph")?.as_str()).collect();
    if !skipped.is_empty() {
        words.push_str(&format!("; left as they were: {}", list(skipped)));
    }
    let loose = names("metrics", "unaligned");
    if !loose.is_empty() {
        words.push_str(&format!("; no longer placed automatically: {}", list(loose)));
    }
    words
}
