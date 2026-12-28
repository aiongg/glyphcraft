//! 22.2.4 Compare Fonts and 22.2.5 Compare Family.

use std::cell::RefCell;
use std::rc::Rc;

use egui::{Align, FontId, Layout, ScrollArea, Sense, Ui, pos2, vec2};
use glyphcraft_kit::controls::{button, pick, words, words_in};
use glyphcraft_kit::{Cx, Look, Part, Room, Value, gap, json, plain, size};
use glyphcraft_widgets::blocks::segments;
use glyphcraft_widgets::{Asked, asked, form};

/// The open fonts with their masters.
#[derive(Default)]
struct Open {
    title: String,
    masters: Vec<(String, String)>,
}

/// The kinds of difference, each with the engine's name.
const KINDS: [(&str, &str); 5] = [("All", ""), ("Font Info", "fontInfo"), ("Masters", "masterMetrics"), ("Glyphs", "glyph"), ("Kerning", "kerning")];

/// The room of Use Left and Use Right at the end of a row.
const BUTTONS: f32 = 180.0;

#[derive(Default)]
pub struct CompareFonts {
    open: Rc<RefCell<Vec<Open>>>,
    /// The font and revision the list of fonts is of.
    of: Option<(u64, u64)>,
    /// Font and master, left and right; `None` until one is chosen.
    sides: [Option<(usize, usize)>; 2],
    kind: usize,
    rows: Asked,
    words: Rc<RefCell<String>>,
}

impl Part for CompareFonts {
    fn room(&self) -> Room {
        Room::Size([760.0, 600.0])
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(doc) = cx.doc() else { return };
        if self.of != Some((doc.id, doc.revision)) {
            self.of = Some((doc.id, doc.revision));
            let open = Rc::clone(&self.open);
            cx.work(move |session, _, _| {
                *open.borrow_mut() = session
                    .documents()
                    .iter()
                    .map(|doc| Open {
                        title: doc.title.clone(),
                        masters: doc.font.masters.iter().map(|master| (master.id.to_string(), master.name.to_string())).collect(),
                    })
                    .collect();
                asked::settings_changed();
                None
            });
        }
        let asked = {
            let open = self.open.borrow();
            if open.is_empty() {
                return;
            }
            // Two fonts are compared with each other; one font, its first master with its second.
            let first = [(0, 0), if open.len() > 1 { (1, 0) } else { (0, 1) }];
            let titles: Vec<String> = open.iter().map(|one| one.title.clone()).collect();
            let mut asked = json!({});
            for (at, (side, key)) in [("Left", "left"), ("Right", "right")].into_iter().enumerate() {
                let (mut font, mut master) = self.sides.get(at).copied().flatten().or_else(|| first.get(at).copied()).unwrap_or_default();
                font = font.min(open.len().saturating_sub(1));
                let Some(one) = open.get(font) else { return };
                master = master.min(one.masters.len().saturating_sub(1));
                let names: Vec<String> = one.masters.iter().map(|master| master.1.clone()).collect();
                form::row(ui, side, |ui| {
                    ui.push_id(key, |ui| {
                        if let Some(chosen) = pick(ui, "Font", font, &titles, 260.0) {
                            self.sides[at.min(1)] = Some((chosen, 0));
                        }
                        if let Some(chosen) = pick(ui, "Master", master, &names, 220.0) {
                            self.sides[at.min(1)] = Some((font, chosen));
                        }
                    });
                });
                if let Some(map) = asked.as_object_mut() {
                    map.insert(key.to_owned(), json!({ "document": font, "master": one.masters.get(master).map(|master| &master.0) }));
                }
            }
            asked
        };
        ui.add_space(gap::S);
        let said = self.words.borrow().clone();
        if !said.is_empty() {
            ui.add(egui::Label::new(egui::RichText::new(said).size(size::WORDS).color(Look::of(ui).warn)).wrap());
        }
        // All differences are asked for, so that each kind can be counted.
        let answer = self.rows.get(ui, cx, "compareFonts.diff", &asked);
        let all: Vec<&Value> = answer.as_ref().and_then(|answer| answer.get("rows")?.as_array()).into_iter().flatten().collect();
        let of_kind = |row: &Value, kind: &str| kind.is_empty() || row.get("category").and_then(Value::as_str) == Some(kind);
        let more = if answer.as_ref().and_then(|answer| answer.get("truncated")?.as_bool()) == Some(true) { "+" } else { "" };
        let names: Vec<String> = KINDS
            .iter()
            .map(|(name, kind)| match &answer {
                Some(_) => format!("{name} {}{more}", all.iter().filter(|row| of_kind(row, kind)).count()),
                None => (*name).to_owned(),
            })
            .collect();
        form::row(ui, "Differences", |ui| {
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            let width = ui.available_width().min(600.0);
            if let Some(at) = segments(ui, "Differences", self.kind, &names, width) {
                self.kind = at;
            }
        });
        ui.add_space(gap::S);
        if answer.is_none() {
            return;
        }
        let kind = KINDS.get(self.kind).map_or("", |kind| kind.1);
        let rows: Vec<&Value> = all.iter().copied().filter(|row| of_kind(row, kind)).collect();
        let look = Look::of(ui);
        if rows.is_empty() {
            ui.label(egui::RichText::new("None.").size(size::WORDS).color(look.quiet));
        }
        let mut used = None;
        ScrollArea::vertical().id_salt("differences").auto_shrink(false).show_rows(ui, size::CONTROL, rows.len(), |ui, seen| {
            for row in rows.iter().take(seen.end).skip(seen.start) {
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::CONTROL), Sense::hover());
                let under = ui.rect_contains_pointer(rect);
                if under {
                    ui.painter().rect_filled(rect, size::RADIUS, look.hover);
                }
                // The names, then the two values in all the room beside the buttons.
                let names = rect.width() * 0.28;
                let values = (rect.width() - names - BUTTONS).max(0.0);
                let part = |from: f32, width: f32| {
                    egui::Rect::from_min_size(pos2(rect.left() + from, rect.top()), vec2((width - gap::S).max(0.0), rect.height()))
                };
                words(ui, part(0.0, names), &label_of(row.get("label").and_then(Value::as_str).unwrap_or_default()), look.text);
                // What differs in a glyph says more than its two summaries.
                let differences = row.get("differences").map(said_of);
                if let Some(differences) = differences.filter(|words| !words.is_empty()) {
                    words(ui, part(names, values), &differences, look.quiet);
                } else {
                    words(ui, part(names, values / 2.0), &row.get("left").map_or_else(|| "–".to_owned(), said_of), look.quiet);
                    words(ui, part(names + values / 2.0, values / 2.0), &row.get("right").map_or_else(|| "–".to_owned(), said_of), look.quiet);
                }
                if under {
                    let place = egui::Rect::from_min_max(pos2(rect.right() - BUTTONS, rect.top()), rect.max);
                    let id = row.get("key").and_then(Value::as_str).unwrap_or_default();
                    let mut buttons =
                        ui.new_child(egui::UiBuilder::new().max_rect(place).layout(Layout::right_to_left(Align::Center)).id_salt(("use", id)));
                    if button(&mut buttons, "Use Right") {
                        used = Some(("compareFonts.useRight", (*row).clone()));
                    }
                    if button(&mut buttons, "Use Left") {
                        used = Some(("compareFonts.useLeft", (*row).clone()));
                    }
                }
            }
        });
        if let Some((command, row)) = used {
            let mut asked = asked;
            if let Some(map) = asked.as_object_mut() {
                map.insert("row".to_owned(), row);
            }
            let words = Rc::clone(&self.words);
            cx.work(move |session, _, _| {
                let reply = session.execute(command, &asked);
                *words.borrow_mut() = reply.err().map(|e| plain(&e)).unwrap_or_default();
                asked::settings_changed();
                None
            });
        }
    }
}

/// The values of one glyph across the open fonts, each with the engine's name.
const VALUES: [(&str, &str); 5] = [
    ("Components", "componentNames"),
    ("Anchors", "anchors"),
    ("Left Group", "leftKerningGroup"),
    ("Right Group", "rightKerningGroup"),
    ("Glyphs", "glyphs"),
];
const SHOW: [&str; 3] = ["Differences", "All", "Missing"];

#[derive(Default)]
pub struct CompareFamily {
    value: usize,
    show: usize,
    rows: Asked,
}

impl Part for CompareFamily {
    fn room(&self) -> Room {
        Room::Size([760.0, 600.0])
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        if cx.doc().is_none() {
            return;
        }
        ui.horizontal(|ui| {
            let names: Vec<String> = VALUES.iter().map(|value| value.0.to_owned()).collect();
            if let Some(at) = pick(ui, "Value", self.value, &names, 180.0) {
                self.value = at;
            }
            if let Some(at) = segments(ui, "Show", self.show, &SHOW, 300.0) {
                self.show = at;
            }
        });
        ui.add_space(gap::S);
        let attribute = VALUES.get(self.value).map_or("componentNames", |value| value.1);
        let filter = if self.show == 2 { "missingInOne" } else { "all" };
        let Some(answer) = self.rows.get(ui, cx, "compareFamily.report", &json!({ "attribute": attribute, "filter": filter })) else { return };
        let columns: Vec<&Value> = answer.get("columns").and_then(Value::as_array).into_iter().flatten().collect();
        let rows: Vec<&Value> = answer
            .get("rows")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|row| self.show != 0 || row.get("same").and_then(Value::as_bool) != Some(true))
            .collect();
        let look = Look::of(ui);
        if columns.len() < 2 {
            ui.label(egui::RichText::new("Open a second font of the family to compare.").size(size::WORDS).color(look.quiet));
        }
        let cells = columns.len().saturating_add(1) as f32;
        let part = |rect: egui::Rect, at: usize| {
            let wide = rect.width() / cells;
            egui::Rect::from_min_size(pos2(rect.left() + wide * at as f32, rect.top()), vec2(wide - gap::S, rect.height()))
        };
        let (head, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::CONTROL), Sense::hover());
        words(ui, part(head, 0), "Glyph", look.quiet);
        for (at, column) in columns.iter().enumerate() {
            words(ui, part(head, at.saturating_add(1)), column.get("title").and_then(Value::as_str).unwrap_or_default(), look.quiet);
        }
        if rows.is_empty() {
            words_in(
                ui,
                ui.available_rect_before_wrap().with_max_y(head.bottom() + size::CONTROL * 2.0),
                "None.",
                FontId::proportional(size::WORDS),
                look.quiet,
                egui::Align2::LEFT_CENTER,
            );
            return;
        }
        ScrollArea::vertical().id_salt("family").auto_shrink(false).show_rows(ui, size::CONTROL, rows.len(), |ui, seen| {
            for row in rows.iter().take(seen.end).skip(seen.start) {
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::CONTROL), Sense::hover());
                if ui.rect_contains_pointer(rect) {
                    ui.painter().rect_filled(rect, size::RADIUS, look.hover);
                }
                words(ui, part(rect, 0), row.get("glyph").and_then(Value::as_str).unwrap_or_default(), look.text);
                for (at, cell) in row.get("cells").and_then(Value::as_array).into_iter().flatten().enumerate() {
                    words(ui, part(rect, at.saturating_add(1)), &said_of(cell), look.text);
                }
            }
        });
    }
}

/// The name of a Font Info field as Font Info has it; a key of a font table is written out as words.
fn label_of(label: &str) -> String {
    let name = match label {
        "copyrights" => "Copyright",
        "designers" => "Designer",
        "designerURL" => "Designer URL",
        "licenses" => "License",
        "licenseURL" => "License URL",
        "manufacturers" => "Manufacturer",
        "manufacturerURL" => "Manufacturer URL",
        "trademarks" => "Trademark",
        "vendorID" => "Vendor ID",
        other => other,
    };
    match name.strip_prefix("openType") {
        Some(rest) => spaced(rest),
        None => name.to_owned(),
    }
}

/// `HheaCaretOffset` as `Hhea Caret Offset`: a space before a capital that starts a word.
fn spaced(key: &str) -> String {
    let mut out = String::new();
    let mut letters = key.chars().peekable();
    let mut before: Option<char> = None;
    while let Some(letter) = letters.next() {
        let starts =
            letter.is_uppercase() && before.is_some_and(|before| !before.is_uppercase() || letters.peek().is_some_and(|next| next.is_lowercase()));
        if starts {
            out.push(' ');
        }
        out.push(letter);
        before = Some(letter);
    }
    out
}

/// A value of a reply as it is read: a list with commas, nothing as a dash.
fn said_of(value: &Value) -> String {
    match value {
        Value::Null => "–".to_owned(),
        Value::String(words) => words.clone(),
        Value::Array(all) => all.iter().take(40).map(said_of).collect::<Vec<_>>().join(", "),
        Value::Object(map) if map.get("missing").and_then(Value::as_bool) == Some(true) => "missing".to_owned(),
        // A text of Font Info: one for all languages, or one per language.
        Value::Object(map) if map.contains_key("single") => map.get("single").map_or_else(|| "–".to_owned(), said_of),
        Value::Object(map) if map.contains_key("localized") => {
            let first = map.get("localized").and_then(Value::as_array).and_then(|all| all.first());
            first.and_then(|one| one.get("value")).map_or_else(|| "–".to_owned(), said_of)
        }
        // A custom parameter; its name is the label of the row.
        Value::Object(map) if map.contains_key("name") && map.contains_key("value") => map.get("value").map_or_else(|| "–".to_owned(), said_of),
        Value::Bool(on) => if *on { "Yes" } else { "No" }.to_owned(),
        // Never the data as it is stored: what it holds, one after the other.
        Value::Object(map) => map.values().take(40).map(said_of).collect::<Vec<_>>().join(", "),
        other => other.to_string(),
    }
}
