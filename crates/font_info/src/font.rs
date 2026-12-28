//! 22.1.1 Font: the family name, who made the font, its version, date and units.

use egui::{Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use glyphcraft_kit::controls::{button, icon_button, words};
use glyphcraft_kit::menu::{menu_button, menu_row};
use glyphcraft_kit::message::sign;
use glyphcraft_kit::{Cx, Look, Value, gap, json, size};
use glyphcraft_widgets::fields::{Line, Num};
use glyphcraft_widgets::{Answer, Asked};

use crate::entries::{FAMILY_NAMES, NAMES};
use crate::page::{self, NAME, field_row};
use crate::sheet::{Hand, Mark, Row, Sheet, batch, caution, main_text, tell};

/// The room at the right of the names, for the other languages and for −.
const SLOT: f32 = 40.0;
const MINUS: f32 = size::CONTROL;
const FAMILY: f32 = 48.0;
/// The em of the family name in the font itself, in points.
const LARGE: f32 = 32.0;
/// Under this width the content is one column.
const TWO_COLUMNS: f32 = 600.0;

/// Names that stand in a row with their web address.
const PAIRS: &[(&str, &str)] = &[("designers", "designerURL"), ("manufacturers", "manufacturerURL"), ("licenses", "licenseURL")];

pub struct Font {
    sheet: Sheet,
    settings: Asked,
    /// The family name is being typed; `true` once its field has had the keys.
    family: Option<bool>,
    /// For how many frames that field has been without the keys.
    left: u8,
    /// The names whose other languages are shown.
    spoken: Vec<String>,
}

impl Font {
    pub fn new() -> Font {
        Font { sheet: Sheet::new("font").without_focus(), settings: Asked::default(), family: None, left: 0, spoken: Vec::new() }
    }

    pub fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand) {
        let Some(answer) = self.sheet.answer(ui, cx, None) else { return };
        let settings = self.settings.get(ui, cx, "font.settings.get", &json!({}));
        ui.spacing_mut().item_spacing.y = gap::S;
        self.family(ui, cx, hand, &answer);
        ui.add_space(gap::XS);
        self.names(ui, cx, hand, &answer);
        ui.add_space(gap::XS);
        let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
        ui.painter().hline(line.x_range(), line.center().y, Look::of(ui).rule());
        ui.add_space(gap::XS);
        if ui.available_width() < TWO_COLUMNS {
            version(ui, cx, hand, &answer);
            size_of(ui, cx, hand, &answer, settings.as_deref());
        } else {
            ui.columns(2, |columns| {
                if let [left, right] = columns {
                    version(left, cx, hand, &answer);
                    size_of(right, cx, hand, &answer, settings.as_deref());
                }
            });
        }
        // The search behind a globe or the +, and Copy and Paste.
        let _ = self.sheet.finder(ui, cx, hand, &answer.asked, &[]);
    }

    /// The family name, large in the font itself; a click or Return makes it a field.
    fn family(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, answer: &Answer) {
        let Some(field) = Row::find(answer, "general", "familyName") else { return };
        let text = main_text(field).unwrap_or_default();
        let more = Row::find(answer, "general", FAMILY_NAMES);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap::S;
            let width = (ui.available_width() - SLOT - MINUS - gap::S).max(1.0);
            let (place, _) = ui.allocate_exact_size(vec2(width, FAMILY), Sense::hover());
            if let Some(had) = self.family {
                let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(place.shrink2(vec2(0.0, (FAMILY - size::CONTROL) / 2.0))));
                self.sheet.name_line(&mut inside, cx, hand, answer, field, width, 1, None);
                // A frame later, so that the field has given what was typed.
                let focused = ui.memory(|memory| memory.focused()).and_then(|id| ui.ctx().read_response(id));
                if focused.is_some_and(|field| place.contains(field.rect.center())) {
                    (self.family, self.left) = (Some(true), 0);
                } else if had {
                    self.left = self.left.saturating_add(1);
                    ui.ctx().request_repaint();
                    if self.left > 1 {
                        self.family = None;
                    }
                }
            } else {
                let response = ui.interact(place, ui.scope_id().with("family"), Sense::click());
                response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Family Name: {text}")));
                let look = Look::of(ui);
                ui.painter().rect_filled(place, size::RADIUS, look.paper);
                let edge = if response.has_focus() { Stroke::new(2.0, look.hold) } else { Stroke::new(1.0, look.edge) };
                ui.painter().rect_stroke(place, size::RADIUS, edge, StrokeKind::Inside);
                if text.is_empty() {
                    words(ui, place.shrink2(vec2(gap::M, 0.0)), "Family Name", look.quiet);
                } else {
                    drawn_name(ui, cx, place.shrink2(vec2(gap::M, 0.0)), &text);
                }
                if response.on_hover_cursor(egui::CursorIcon::Text).clicked() {
                    (self.family, self.left) = (Some(false), 0);
                    self.sheet.focus("familyName");
                }
            }
            if let Some(more) = more {
                let shown = page::in_hand(ui, place.with_max_x(place.right() + SLOT + gap::S));
                self.globe(ui, answer, more, &text, shown);
            }
        });
        tell(ui, field.sentences());
        if let Some(more) = more.filter(|_| self.spoken.iter().any(|key| key == FAMILY_NAMES)) {
            self.sheet.language_rows(ui, cx, hand, &answer.asked, more);
        }
    }

    /// The globe of a name: with the number of its other languages, which it shows, or under the pointer to add the first.
    fn globe(&mut self, ui: &mut Ui, answer: &Answer, more: Row<'_>, text: &str, shown: bool) {
        let count = more.languages().iter().filter(|(tag, _)| *tag != "dflt").count();
        let (place, _) = ui.allocate_exact_size(vec2(SLOT, size::CONTROL), Sense::hover());
        if count == 0 && !shown {
            return;
        }
        let response = ui.interact(place, ui.scope_id().with(("globe", more.key())), Sense::click());
        let tip = if count == 0 { "Add a language" } else { "Other languages" };
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{tip}: {}", more.label())));
        let look = Look::of(ui);
        if response.hovered() || response.has_focus() {
            ui.painter().rect_filled(place, size::RADIUS, look.hover);
        }
        let ink = if count == 0 { look.quiet } else { look.hold };
        let at = pos2(place.left() + gap::XS + size::ICON / 2.0, place.center().y);
        glyphcraft_kit::icons::paint(ui.painter(), at, "language", size::ICON, ink);
        if count > 0 {
            words(ui, place.with_min_x(at.x + size::ICON / 2.0 + 2.0), &count.to_string(), ink);
        }
        if response.on_hover_text(tip).clicked() {
            let open = self.spoken.iter().position(|key| key == more.key());
            match (count, open) {
                (0, _) => {
                    self.spoken.push(more.key().to_owned());
                    self.sheet.add_language(ui, &answer.asked, more, text.to_owned());
                }
                (_, Some(at)) => {
                    self.spoken.remove(at);
                }
                (_, None) => self.spoken.push(more.key().to_owned()),
            }
        }
    }

    /// The rows of the names the font has, and the + for the others.
    fn names(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, answer: &Answer) {
        let field = |key: &str| Row::find(answer, "general", key);
        for &key in NAMES {
            if PAIRS.iter().any(|(_, url)| *url == key) {
                // Its row is drawn with the name; alone, at the place of the name.
                continue;
            }
            let url = PAIRS.iter().find(|(name, _)| *name == key).and_then(|(_, url)| field(url));
            match (field(key), url) {
                (Some(name), url) => self.name_row(ui, cx, hand, answer, name, url),
                (None, Some(url)) => self.name_row(ui, cx, hand, answer, url, None),
                (None, None) => {}
            }
        }
        for name in Row::all(answer, "general").into_iter().filter(|row| is_rare(row.key())) {
            self.name_row(ui, cx, hand, answer, name, None);
        }
        ui.horizontal(|ui| {
            if icon_button(ui, "plus", "Add a name", true) {
                self.sheet.add_name(ui);
            }
        });
    }

    fn name_row(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, answer: &Answer, name: Row<'_>, url: Option<Row<'_>>) {
        let text = main_text(name);
        let room = (ui.available_width() - NAME - SLOT - MINUS - 2.0 * gap::S).max(80.0);
        let is_address = name.key().ends_with("URL");
        let width = match name.key() {
            "vendorID" => 70.0,
            _ if url.is_some() => (room - gap::S) / 2.0,
            _ => room,
        };
        let long = |text: &str| {
            text.contains('\n')
                || ui.painter().layout_no_wrap(text.to_owned(), egui::FontId::proportional(size::WORDS), egui::Color32::BLACK).size().x
                    > width - 2.0 * gap::M
        };
        let lines = match name.key() {
            "descriptions" | "sampleTexts" => 2,
            "copyrights" | "licenses" | "trademarks" if text.as_deref().is_some_and(long) => 2,
            _ => 1,
        };
        let height = Line::new("", None).lines(lines).height();
        let marks: Vec<Mark> = [Some(name), url].into_iter().flatten().map(Mark::of).collect();
        let shown = page::in_hand(ui, page::next_row(ui, height));
        let mut remove: Vec<Row<'_>> = Vec::new();
        ui.push_id(name.key(), |ui| {
            self.sheet.markable_as(ui, &marks, name.label(), Some(0.0..NAME - gap::S), |sheet, ui| {
                field_row(ui, name.label(), height, |ui| {
                    sheet.name_line(ui, cx, hand, answer, name, width, lines, is_address.then_some("link"));
                    if let Some(url) = url {
                        sheet.name_line(ui, cx, hand, answer, url, width, 1, Some("link"));
                    }
                });
            });
            // The fields come first; what stands after them is placed on their line.
            let top = ui.min_rect().bottom() - height;
            let left = ui.min_rect().left() + NAME + room + gap::S;
            let place = egui::Rect::from_min_size(pos2(left, top), vec2(SLOT + MINUS + gap::S, size::CONTROL));
            let mut end =
                ui.new_child(egui::UiBuilder::new().id_salt("end").max_rect(place).layout(egui::Layout::left_to_right(egui::Align::Center)));
            end.spacing_mut().item_spacing.x = gap::S;
            if name.editor_kind() == "languages" {
                self.globe(&mut end, answer, name, text.as_deref().unwrap_or_default(), shown);
            } else {
                end.allocate_exact_size(vec2(SLOT, size::CONTROL), Sense::hover());
            }
            let removable: Vec<Row<'_>> = [Some(name), url].into_iter().flatten().filter(|row| row.is("removable")).collect();
            match removable.as_slice() {
                _ if !shown => {}
                [] => {}
                [only] => {
                    if icon_button(&mut end, "minus", "Remove", true) {
                        remove.push(*only);
                    }
                }
                both => {
                    menu_button(&mut end, "minus", "Remove", true, |ui| {
                        for &row in both {
                            if menu_row(ui, row.label(), true) {
                                remove = vec![row];
                            }
                        }
                        if menu_row(ui, "Both", true) {
                            remove = both.to_vec();
                        }
                    });
                }
            }
        });
        remove_names(cx, hand, answer, &remove);
        for row in [Some(name), url].into_iter().flatten() {
            let text = main_text(row);
            tell(ui, row.sentences().chain(text.as_deref().and_then(|text| caution(row.key(), text))));
        }
        if self.spoken.iter().any(|key| key == name.key()) {
            self.sheet.language_rows(ui, cx, hand, &answer.asked, name);
        }
    }
}

fn remove_names(cx: &Cx<'_>, hand: &Hand, answer: &Answer, rows: &[Row<'_>]) {
    if rows.is_empty() {
        return;
    }
    let steps: Vec<(&'static str, Value)> = rows
        .iter()
        .map(|row| {
            let of = json!({"kind": "field", "key": row.key(), "occurrence": row.occurrence()});
            ("font.info.editRow", crate::sheet::with(&answer.asked, &[("row", of), ("edit", json!({"kind": "remove"}))]))
        })
        .collect();
    hand.work(cx, move |session| batch(session, "Remove", steps));
}

fn drawn_name(ui: &Ui, cx: &Cx<'_>, place: egui::Rect, name: &str) {
    let drawn = cx.doc().and_then(|doc| {
        let master = page::main_master(&doc.font)?.id.as_str();
        Some((doc, master, page::Word::set(&doc.font, master, name)))
    });
    let Some((doc, master, word)) = drawn.filter(|(_, _, word)| word.width > 0.0) else {
        words(ui, place, name, Look::of(ui).text);
        return;
    };
    let scale = (LARGE / f32::from(doc.font.units_per_em.max(1))).min(place.width() / word.width as f32);
    let painter = ui.painter().with_clip_rect(ui.painter().clip_rect().intersect(place));
    word.paint(&painter, cx, doc, master, pos2(place.left(), place.center().y + LARGE * 0.3), scale, Look::of(ui).text);
}

fn number(answer: &Answer, key: &str) -> f64 {
    Row::find(answer, "general", key).and_then(Row::value).and_then(Value::as_f64).unwrap_or(0.0)
}

fn set(cx: &Cx<'_>, hand: &Hand, key: &str, value: Value) {
    hand.run(cx, "font.info.set", json!({"scope": "font", "values": {key: value}}));
}

fn version(ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, answer: &Answer) {
    let field = |key: &str| Row::find(answer, "general", key);
    let fixed = field("versionString").and_then(Row::value).and_then(Value::as_str).is_some_and(|text| !text.is_empty() && !text.contains('%'));
    field_row(ui, "Version", size::CONTROL, |ui| {
        if let Some(major) = Num::new("Version, before the point", number(answer, "versionMajor")).show(ui, 44.0) {
            set(cx, hand, "versionMajor", json!(major.round() as i64));
        }
        let (place, _) = ui.allocate_exact_size(vec2(4.0, size::CONTROL), Sense::hover());
        words(ui, place, ".", Look::of(ui).text);
        if let Some(minor) = Num::new("Version, after the point", number(answer, "versionMinor")).digits(3).show(ui, 54.0) {
            set(cx, hand, "versionMinor", json!(minor.round() as i64));
        }
        let (both, _) = ui.allocate_exact_size(vec2(size::CONTROL, size::CONTROL), Sense::hover());
        let (upper, lower) = both.split_top_bottom_at_y(both.center().y);
        for (place, icon, tip, delta) in [(upper, "chevron-up", "Raise by one", 1), (lower, "chevron-down", "Lower by one", -1)] {
            if delta > 0 || number(answer, "versionMinor") > 0.0 {
                let response = ui.interact(place, ui.scope_id().with(tip), Sense::click());
                response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
                let look = Look::of(ui);
                if response.hovered() || response.has_focus() {
                    ui.painter().rect_filled(place, size::RADIUS, look.hover);
                }
                glyphcraft_kit::icons::paint(ui.painter(), place.center(), icon, size::ICON, look.icon);
                if response.on_hover_text(tip).clicked() {
                    hand.run(cx, "font.info.stepVersion", json!({"delta": delta}));
                }
            }
        }
        if fixed {
            sign(ui, "Apps show the Version String above. It doesn’t follow this number.");
        }
    });
    field_row(ui, "Created", size::CONTROL, |ui| {
        let stored = field("date").and_then(Row::value).and_then(Value::as_str).unwrap_or_default();
        if let Some(text) = Line::new("Creation Date", Some(&short_date(stored))).gray("No date").tip("In UTC").show(ui, 150.0) {
            match long_date(&text) {
                Some(date) => hand.run(cx, "font.info.updateDate", json!({"date": date})),
                None => set(cx, hand, "date", json!("")),
            }
        }
        if icon_button(ui, "refresh", "Now", true) {
            hand.run(cx, "font.info.updateDate", json!({}));
        }
    });
}

fn size_of(ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, answer: &Answer, settings: Option<&Value>) {
    field_row(ui, "Units per Em", size::CONTROL, |ui| {
        if let Some(units) = Num::new("Units per Em", number(answer, "unitsPerEm")).show(ui, 70.0) {
            set(cx, hand, "unitsPerEm", json!(units.round() as i64));
        }
        if button(ui, "Scale…") {
            cx.open("23.4.4");
        }
    });
    tell(ui, Row::find(answer, "general", "unitsPerEm").into_iter().flat_map(Row::sentences));
    field_row(ui, "Grid", size::CONTROL, |ui| {
        let grid = settings.and_then(|all| all.get("gridSpacing")).and_then(Value::as_f64);
        if let Some(grid) = Num::new("Grid", grid.unwrap_or(1.0)).enabled(grid.is_some()).show(ui, 70.0) {
            hand.run(cx, "font.settings.set", json!({"gridSpacing": grid}));
        }
        if grid == Some(0.0) {
            let (place, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::CONTROL), Sense::hover());
            words(ui, place, "No rounding", Look::of(ui).quiet);
        }
    });
    field_row(ui, "Arrow Keys", size::CONTROL, |ui| {
        let (held, wide) = if cfg!(target_os = "macos") { (["⇧", "⌘"], size::ICON) } else { (["Shift", "Ctrl"], 30.0) };
        let keys = [("keyboardIncrementShift", 10.0), ("keyboardIncrementCmd", 100.0)];
        for (held, (key, usual)) in held.into_iter().zip(keys) {
            let (place, _) = ui.allocate_exact_size(vec2(wide, size::CONTROL), Sense::hover());
            words(ui, place, held, Look::of(ui).quiet);
            let step = settings.and_then(|all| all.get(key)).and_then(Value::as_f64);
            if let Some(step) = Num::new(&format!("Arrow key step with {held}"), step.unwrap_or(usual)).enabled(step.is_some()).show(ui, 54.0) {
                hand.run(cx, "font.settings.set", json!({key: step}));
            }
        }
    });
}

/// Whether a name stands after the usual rows: it is none of those with a place of their own.
fn is_rare(key: &str) -> bool {
    const OWN: &[&str] = &["familyName", FAMILY_NAMES, "unitsPerEm", "versionMajor", "versionMinor", "date"];
    !OWN.contains(&key) && !NAMES.contains(&key)
}

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// `2026-12-27 10:00:00 +0000`, as the font has it, as `27 Dec 2026, 10:00`; anything else as it is.
fn short_date(stored: &str) -> String {
    let read = || {
        let mut parts = stored.split_whitespace();
        let (day, time) = (parts.next()?, parts.next()?);
        if !matches!(parts.next(), None | Some("+0000")) {
            return None;
        }
        let mut of = day.split('-');
        let (year, month, day) = (of.next()?, of.next()?.parse::<usize>().ok()?, of.next()?.parse::<u8>().ok()?);
        let month = MONTHS.get(month.checked_sub(1)?)?;
        Some(format!("{day} {month} {year}, {}", time.get(..5)?))
    };
    read().unwrap_or_else(|| stored.to_owned())
}

/// What was typed, as the engine takes it; `None` for an empty field.
fn long_date(shown: &str) -> Option<String> {
    let text = shown.trim().trim_end_matches("UTC").trim();
    let mut parts = text.split_whitespace();
    let first = parts.next()?;
    let written = |month: &str| MONTHS.iter().position(|name| name.eq_ignore_ascii_case(month.trim_end_matches(',')));
    let second = parts.next();
    if let (Ok(day), Some(month)) = (first.parse::<u8>(), second.and_then(written))
        && let Some(year) = parts.next().map(|year| year.trim_end_matches(','))
    {
        let time = parts.next().unwrap_or("00:00");
        return Some(format!("{year}-{:02}-{day:02}T{time:0>5}:00Z", month.saturating_add(1)));
    }
    Some(match (second, parts.next()) {
        (None, _) => format!("{first}T00:00:00Z"),
        (Some(time), None) if time.len() == 5 => format!("{first}T{time}:00Z"),
        _ => text.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::{long_date, short_date};

    #[test]
    fn a_date_that_is_shown_is_read_back() {
        let shown = short_date("2020-03-06 09:24:00 +0000");
        assert_eq!(shown, "6 Mar 2020, 09:24");
        assert_eq!(long_date(&shown).as_deref(), Some("2020-03-06T09:24:00Z"));
        assert_eq!(long_date("16 mar 2020").as_deref(), Some("2020-03-16T00:00:00Z"));
        assert_eq!(long_date("2020-03-16 10:24").as_deref(), Some("2020-03-16T10:24:00Z"));
        assert_eq!(long_date(" "), None);
    }
}
