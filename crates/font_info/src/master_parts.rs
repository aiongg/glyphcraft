//! The page Masters under its numbers: heights, stems, line spacing and entries, each with its drawing.

use std::rc::Rc;

use egui::{Align, CursorIcon, Layout, Pos2, Rect, Sense, Ui, UiBuilder, pos2, vec2};
use glyphcraft_compile::info::GlobalMetrics;
use glyphcraft_kit::controls::{button, fresh, icon_button, words};
use glyphcraft_kit::engine::DocState;
use glyphcraft_kit::engine::model::Master;
use glyphcraft_kit::menu::{menu_button, menu_check, menu_line, menu_row};
use glyphcraft_kit::part::Live;
use glyphcraft_kit::scrub::{own_drag_begins, row_drag_given_up};
use glyphcraft_kit::{Ask, Cx, Label, Look, Now, Value, Way, fill, gap, json, ours, own, size, t, way};
use glyphcraft_widgets::Answer;
use glyphcraft_widgets::blocks::{Fit, Height, Placed, Spacing, height_lines, line_pair, stem_marks};
use glyphcraft_widgets::fields::{Line, Num};
use glyphcraft_widgets::finder::Choice;
use kurbo::Shape as _;

use crate::masters::{LOCATION, Masters, ONE_COLUMN};
use crate::page::{self, field_row};
use crate::parameters::{entry_line, name_width};
use crate::sheet::{Hand, Mark, Row, Sheet, as_number, tell};
use crate::square_part;

/// The lines a letter stands on, by the name the font has for them, in the order the menu offers them.
const LINES: &[(&str, &str)] = &[
    ("ascender", "Ascender"),
    ("cap height", "Cap Height"),
    ("x-height", "x-Height"),
    ("baseline", "Baseline"),
    ("descender", "Descender"),
    ("slant height", "Slant Height"),
    ("midHeight", "Mid Height"),
    ("bodyHeight", "Body Height"),
];

/// Which letters show a line.
const RULES: &[(&str, &str)] = &[
    ("", "All letters"),
    ("case == \"upper\"", "Uppercase"),
    ("case == \"lower\"", "Lowercase"),
    ("case == \"smallCaps\"", "Small capitals"),
    ("category == \"Number\"", "Figures"),
    ("category == \"Punctuation\"", "Punctuation"),
    ("category == \"Symbol\"", "Symbols"),
];

/// The sets of numbers for the space between lines of text, and in the last one between columns.
const SPACING: &[(&str, [&str; 4])] = &[
    ("Ascender", ["typoAscender", "hheaAscender", "winAscent", "vheaVertAscender"]),
    ("Descender", ["typoDescender", "hheaDescender", "winDescent", "vheaVertDescender"]),
    ("Line Gap", ["typoLineGap", "hheaLineGap", "", "vheaVertLineGap"]),
];

/// The columns of a line: its name, its height, its overshoot.
const NAME: f32 = 108.0;
const HEIGHT: f32 = 66.0;
const ZONE: f32 = 66.0;
const ROW: f32 = 28.0;
fn rows_wide() -> f32 {
    NAME + HEIGHT + ZONE + 2.0 * gap::s()
}
/// The least height of the drawing of the lines.
const DRAWING: f32 = 180.0;
/// The columns of a stem, and its drawing.
const STEM_NAME: f32 = 140.0;
const STEM_WIDTH: f32 = 66.0;
fn stem_rows_wide() -> f32 {
    size::control() + STEM_NAME + STEM_WIDTH + size::control() + 3.0 * gap::s()
}
pub const STEM_DRAWN: egui::Vec2 = egui::vec2(150.0, 112.0);

/// A rule across the page and the name of what follows, with `add` at the end.
pub fn part<'l>(ui: &mut Ui, title: impl Into<Label<'l>>, add: impl FnOnce(&mut Ui)) {
    ui.add_space(gap::s());
    let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(line.x_range(), line.center().y, Look::of(ui).rule());
    ui.add_space(gap::xs());
    page::heading(ui, title, add);
}

/// Shows `add` only while the pointer is in `row` or the keys are in it; it keeps its place and takes the keys either way.
fn when_in_hand(ui: &mut Ui, row: Rect, always: bool, add: impl FnOnce(&mut Ui)) {
    let shown = always || page::in_hand(ui, row);
    ui.scope(|ui| {
        if !shown {
            ui.set_opacity(0.0);
        }
        add(ui);
    });
}

/// The letters of a text in a master, each with where it starts, how wide they are and how far down and up they reach, in
/// font units. A font without any of them gives its first letter.
pub struct Set {
    pub glyphs: Vec<(String, f64)>,
    pub width: f64,
    pub reach: (f64, f64),
}

pub fn set(cx: &Cx<'_>, doc: &DocState, master: &str, text: &str) -> Set {
    let font = &doc.font;
    let mut names: Vec<&str> = text.chars().filter_map(|letter| Some(font.encoded_glyph(u32::from(letter))?.name.as_str())).collect();
    if names.is_empty() {
        names.extend(page::letter_for(cx, doc, master, "H"));
    }
    set_of(cx, doc, master, &names)
}

/// The glyphs `names` beside each other.
pub fn set_of(cx: &Cx<'_>, doc: &DocState, master: &str, names: &[&str]) -> Set {
    let font = &doc.font;
    let mut set = Set { glyphs: Vec::new(), width: 0.0, reach: (0.0, 0.0) };
    for &name in names {
        let Some(layer) = font.glyph(name).and_then(|glyph| glyph.layer(master)) else { continue };
        if let Some(outline) = cx.letters.outline(doc, name, master).filter(|outline| !outline.elements().is_empty()) {
            let bounds = outline.bounding_box();
            set.reach = (set.reach.0.min(bounds.y0), set.reach.1.max(bounds.y1));
        }
        set.glyphs.push((name.to_owned(), set.width));
        set.width += layer.width;
    }
    set
}

pub fn paint(painter: &egui::Painter, cx: &Cx<'_>, doc: &DocState, master: &str, set: &Set, at: Pos2, scale: f32, ink: egui::Color32) {
    for (name, x) in &set.glyphs {
        cx.letters.paint(painter, doc, name, master, at + vec2(*x as f32 * scale, 0.0), scale, ink);
    }
}

/// A drag of a line in the picture of the heights: all of it is one step of Undo.
pub struct LineDrag {
    /// The place of the line in the font's list.
    line: usize,
    /// The pointer's height at the press.
    from: f32,
    start: f64,
    now: f64,
    fit: Fit,
    /// The rows as they stood at the press: lines that pass each other keep their rows.
    order: Vec<usize>,
}

/// How near the pointer takes a line.
const GRIP: f32 = 4.0;

/// Goes on with the drag, and begins one where a line that can be typed is taken. `lines` are those of the picture, each
/// with its place in the list, its height if it can be dragged and its name.
fn drag_lines(page: &mut Masters, ui: &mut Ui, cx: &Cx<'_>, of: &Value, drawn: &Placed, lines: &[(usize, Option<f64>, Label<'_>)]) {
    let live = |live| cx.ask(Ask::Live(live));
    if let Some(mut drag) = page.line_drag.take() {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeVertical);
        // Esc keeps the window open and takes the line back.
        if row_drag_given_up(ui) {
            return live(Live::Cancel);
        }
        let (down, at) = ui.input(|input| (input.pointer.primary_down(), input.pointer.latest_pos()));
        if let Some(at) = at {
            let value = (drag.start + f64::from((drag.from - at.y) / drag.fit.scale.max(f32::EPSILON))).round();
            if value.is_finite() && value != drag.now {
                drag.now = value;
                let params = json!({"masters": of, "metric": drag.line, "position": value});
                live(Live::Preview("font.master.setMetric".to_owned(), params));
            }
        }
        if down {
            page.line_drag = Some(drag);
        } else {
            // A line that is back where it was changes nothing.
            live(if drag.now == drag.start { Live::Cancel } else { Live::Commit });
        }
        return;
    }
    for ((line, value, name), &y) in lines.iter().zip(&drawn.at) {
        let (line, Some(value)) = (*line, *value) else { continue };
        let room = Rect::from_x_y_ranges(drawn.across, y - GRIP..=y + GRIP);
        let response = ui.interact(room, ui.scope_id().with(("height", line)), Sense::click_and_drag());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, fill!("{name} line", name).shown()));
        let response = response.on_hover_and_drag_cursor(CursorIcon::ResizeVertical);
        let pressed = ui.input(|input| input.pointer.primary_pressed());
        if page.line_drag.is_none() && pressed && response.is_pointer_button_down_on() && fresh(ui) {
            let Some(from) = response.interact_pointer_pos() else { continue };
            own_drag_begins(ui.ctx());
            let order = lines.iter().map(|line| line.0).collect();
            page.line_drag = Some(LineDrag { line, from: from.y, start: value, now: value, fit: drawn.fit, order });
            live(Live::Begin(format!("Move {}", name.english())));
        }
    }
}

pub fn metrics(page: &mut Masters, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, answer: &Answer, of: &Value, first: &Master) {
    let (Some(doc), Some(font)) = (cx.doc(), cx.font()) else { return };
    let mut lines: Vec<(Row<'_>, f64, f64)> = Row::all(answer, "metrics")
        .into_iter()
        .filter(|line| !line.is("angle"))
        .map(|line| {
            let def = line.number("index").and_then(|at| font.metrics.iter().nth(at as usize));
            let value = def.and_then(|def| first.metric_values.on(def.id)).copied().unwrap_or_default();
            (line, value.pos, value.over)
        })
        .collect();
    // From the top of the letters down.
    lines.sort_by(|a, b| b.1.total_cmp(&a.1));
    if let Some(drag) = &page.line_drag {
        lines.sort_by_key(|line| drag.order.iter().position(|at| line.0.number("index") == Some(*at as f64)));
    }
    let count = lines.len();
    let mut add: Option<Value> = None;
    part(ui, "Metrics", |ui| {
        menu_button(ui, "plus", "Add a line", true, |ui| {
            for (kind, name) in LINES {
                if menu_row(ui, *name, true) {
                    add = Some(json!({"category": kind}));
                }
            }
            menu_line(ui);
            if menu_row(ui, "Own Line", true) {
                let free = (1..=count.saturating_add(1))
                    .map(|n| format!("Line {n}"))
                    .find(|name| Row::all(answer, "metrics").iter().all(|line| line.text("name") != name));
                add = Some(json!({"category": "", "name": free.unwrap_or_default()}));
            }
        });
    });
    if let Some(line) = add {
        hand.run(cx, "font.metrics.add", line);
    }
    let width = ui.available_width();
    let beside = width >= ONE_COLUMN;
    let from = ui.cursor().min;
    let way = Way::of(Rect::from_min_size(from, vec2(width, 0.0)));
    let mut drawn: Vec<Height> = Vec::new();
    let mut draggable = Vec::new();
    let rows = Rect::from_min_size(from, vec2(rows_wide().min(width), DRAWING));
    let mut side = ui.new_child(UiBuilder::new().id_salt("lines").max_rect(way.rect(rows)).layout(way::layout(Layout::top_down(Align::Min))));
    side.spacing_mut().item_spacing.y = gap::s();
    for &(line, position, zone) in &lines {
        let at = line.number("index").unwrap_or(0.0) as usize;
        let is_own = line.text("kind").is_empty();
        let label = line.label();
        let name = if is_own { own(label) } else { ours(label) };
        let row = page::next_row(&side, size::row(ROW));
        let taken = page.line_drag.as_ref().is_some_and(|drag| drag.line == at);
        let hot = taken || page.line_drag.is_none() && side.rect_contains_pointer(row);
        drawn.push(Height { at: position, zone, row: beside.then(|| row.top() + size::control() / 2.0), hot });
        // The baseline stays at 0, and masters that differ have no one line to move.
        let typed = line.text("kind") != "baseline";
        draggable.push((at, line.number("position").filter(|_| typed), name.clone()));
        side.push_id(at, |ui| {
            // The buttons at the end of the name take their own clicks.
            let pressed = if is_own { None } else { Some(0.0..NAME - 2.0 * size::control()) };
            page.sheet.markable_as(ui, &[Mark::line(at)], label, pressed, |_, ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap::s();
                    let (place, _) = ui.allocate_exact_size(vec2(NAME, size::control()), Sense::hover());
                    if is_own {
                        let mut inside = ui.new_child(UiBuilder::new().id_salt("own").max_rect(place));
                        if let Some(name) = Line::new("Name", Some(line.text("name"))).show(&mut inside, NAME) {
                            hand.run(cx, "font.metrics.set", json!({"metric": at, "name": name}));
                        }
                    } else {
                        words(ui, place, &name, Look::of(ui).text);
                    }
                    for (key, name, width) in [("position", "Height", HEIGHT), ("zone", "Overshoot", ZONE)] {
                        let still = key == "position" && line.text("kind") == "baseline";
                        if let Some(value) = Num::now(name, line.now(key)).enabled(!still).show(ui, width) {
                            hand.run(cx, "font.master.setMetric", json!({"masters": of, "metric": at, key: value}));
                        }
                    }
                    let tools =
                        Rect::from_min_size(pos2(place.right() - 2.0 * size::control(), place.top()), vec2(2.0 * size::control(), size::control()));
                    let tools = Way::of(place).rect(tools);
                    let mut inside = ui.new_child(UiBuilder::new().id_salt("tools").max_rect(tools).layout(way::from_end(Align::Center)));
                    inside.spacing_mut().item_spacing.x = 0.0;
                    let now = line.text("scope");
                    when_in_hand(&mut inside, row, false, |ui| {
                        if icon_button(ui, "minus", "Remove this line from all masters", true) {
                            hand.run(cx, "font.metrics.remove", json!({"metric": at}));
                        }
                    });
                    // A line that only some letters show keeps its sign.
                    when_in_hand(&mut inside, row, !now.is_empty(), |ui| {
                        let shown_by = RULES.iter().find(|(rule, _)| *rule == now).map_or_else(|| own(now), |(_, name)| Label::from(*name));
                        menu_button(ui, "filter", fill!("Shown in: {shown_by}", shown_by), true, |ui| {
                            for (rule, name) in RULES {
                                if menu_check(ui, *name, Some(*rule == now)) {
                                    hand.run(cx, "font.metrics.set", json!({"metric": at, "scope": rule}));
                                }
                            }
                            if RULES.iter().all(|(rule, _)| *rule != now) {
                                menu_check(ui, own(now), Some(true));
                            }
                        });
                    });
                });
            });
            tell(ui, line.sentences());
        });
    }
    let tall = side.min_rect().height();
    let word = set(cx, doc, &first.id, "Hxp");
    let place = if beside {
        way.rect(Rect::from_min_size(pos2(from.x + rows_wide(), from.y - gap::s()), vec2(width - rows_wide(), tall.max(DRAWING))))
    } else {
        Rect::from_min_size(pos2(from.x, from.y + tall + gap::s()), vec2(width, DRAWING))
    };
    let ink = Look::of(ui).ink;
    let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(place));
    let held = page.line_drag.as_ref().map(|drag| drag.fit);
    let word_in = |at, scale| paint(&painter, cx, doc, &first.id, &word, at, scale, ink);
    let shown = height_lines(ui, place, &drawn, word.reach, word.width, held, &word_in);
    drag_lines(page, ui, cx, of, &shown, &draggable);
    ui.allocate_rect(Rect::from_min_max(from, pos2(from.x + width, place.bottom().max(from.y + tall))), Sense::hover());
}

pub fn stems(page: &mut Masters, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, answer: &Answer, of: &Value, first: &Master) {
    let Some(doc) = cx.doc() else { return };
    let stems = Row::all(answer, "stems");
    let mut add = None;
    let mut propose = false;
    part(ui, "Stems", |ui| {
        menu_button(ui, "plus", "Add a stem", true, |ui| {
            for name in ["Vertical", "Horizontal"] {
                if menu_row(ui, name, true) {
                    add = Some(json!({"orientation": name.to_lowercase()}));
                }
            }
        });
        ui.add_space(gap::s());
        propose = button(ui, "Propose…");
    });
    let width = ui.available_width();
    let beside = width >= stem_rows_wide() + STEM_DRAWN.x;
    let from = ui.cursor().min;
    let way = Way::of(Rect::from_min_size(from, vec2(width, 0.0)));
    let rows = Rect::from_min_size(from, vec2(stem_rows_wide().min(width), STEM_DRAWN.y));
    let mut side = ui.new_child(UiBuilder::new().id_salt("stems").max_rect(way.rect(rows)).layout(way::layout(Layout::top_down(Align::Min))));
    side.spacing_mut().item_spacing.y = gap::s();
    for stem in &stems {
        let at = stem.number("index").unwrap_or(0.0) as usize;
        let row = page::next_row(&side, size::control());
        side.push_id(at, |ui| {
            page.sheet.markable_as(ui, &[Mark::stem(at)], stem.text("name"), None, |_, ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap::s();
                    let level = stem.is("horizontal");
                    let icon = if level { "stem-horizontal" } else { "stem-vertical" };
                    let tip = if level { "Horizontal" } else { "Vertical" };
                    menu_button(ui, icon, tip, true, |ui| {
                        for name in ["Vertical", "Horizontal"] {
                            if menu_check(ui, name, Some(name == tip)) {
                                hand.run(cx, "font.stems.set", json!({"stem": at, "orientation": name.to_lowercase()}));
                            }
                        }
                    });
                    if let Some(name) = Line::new("Name", Some(stem.text("name"))).gray("Name").show(ui, STEM_NAME) {
                        hand.run(cx, "font.stems.set", json!({"stem": at, "name": name}));
                    }
                    if let Some(width) = Num::now("Width", stem.now("value")).show(ui, STEM_WIDTH) {
                        hand.run(cx, "font.master.setStem", json!({"masters": of, "stem": at, "value": width}));
                    }
                    when_in_hand(ui, row, false, |ui| {
                        if icon_button(ui, "minus", "Remove this stem from all masters", true) {
                            hand.run(cx, "font.stems.remove", json!({"stem": at}));
                        }
                    });
                });
            });
        });
    }
    let tall = if stems.is_empty() { 0.0 } else { side.min_rect().height() };
    let letter = page::letter_for(cx, doc, &first.id, "H").and_then(|name| cx.letters.outline(doc, name, &first.id));
    let drawn = if letter.is_some() { STEM_DRAWN } else { vec2(STEM_DRAWN.x, 0.0) };
    let place = way.rect(if beside {
        Rect::from_min_size(pos2(from.x + width - drawn.x, from.y), drawn)
    } else {
        Rect::from_min_size(pos2(from.x, from.y + tall + gap::s()), drawn)
    });
    if let Some(outline) = letter {
        let measured = |level: bool| stems.iter().any(|stem| stem.is("horizontal") == level);
        stem_marks(ui, place.shrink(gap::xs()), &outline, measured(false), measured(true));
    }
    ui.allocate_rect(Rect::from_min_max(from, pos2(from.x + width, place.bottom().max(from.y + tall))), Sense::hover());

    if let Some(stem) = add {
        hand.run(cx, "font.stems.add", stem);
    }
    if propose {
        page.stems.open(ui);
    }
    if page.stems.is_open() {
        let report = page.proposed.get(ui, cx, "autohint.ps.reportStems", &json!({"master": first.id}));
        if let Some(key) = page.stems.show(ui, "Propose Stems", &proposals(report.as_deref())) {
            let Some((way, width)) = key.split_once(':') else { return };
            let Ok(width) = width.parse::<f64>() else { return };
            let name = if way == "vertical" { "Vertical" } else { "Horizontal" };
            let stem = json!({"name": format!("{name} {width}"), "orientation": way, "values": {first.id.clone(): width}});
            hand.run(cx, "font.stems.add", stem);
        }
    }
}

pub fn spacing(page: &mut Masters, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, answer: &Answer, of: &Value, first: &Master) {
    let Some(doc) = cx.doc() else { return };
    let entries = Row::all(answer, "params");
    let entry = |key: &str| entries.iter().find(|entry| entry.key() == key);
    if std::mem::take(&mut page.to_metrics) {
        ui.scroll_to_cursor(Some(egui::Align::Min));
    }
    part(ui, "Vertical Metrics", |ui| {
        if button(ui, "Sync…") {
            cx.open("23.4.5");
        }
    });
    let width = ui.available_width();
    let beside = width >= ONE_COLUMN;
    let from = ui.cursor().min;
    let rows = ui.with_layout(way::layout(Layout::top_down(Align::Min)), |ui| {
        ui.spacing_mut().item_spacing.y = gap::s();
        field_row(ui, "", size::SMALL, |ui| {
            for name in ["Typo", "Hhea", "Win", "Vhea"] {
                let (place, _) = ui.allocate_exact_size(vec2(STEM_WIDTH, size::SMALL), Sense::hover());
                words(ui, place, name, Look::of(ui).quiet);
            }
        });
        for (name, keys) in SPACING {
            let marks: Vec<Mark> = keys.iter().filter_map(|key| entry(key)).map(|entry| Mark::of(*entry)).collect();
            ui.push_id(name, |ui| {
                page.sheet.markable_as(ui, &marks, name, Some(0.0..NAME), |_, ui| {
                    field_row(ui, *name, size::control(), |ui| {
                        for key in keys {
                            // A column without a number here keeps its room.
                            if key.is_empty() {
                                ui.allocate_exact_size(vec2(STEM_WIDTH, size::control()), Sense::hover());
                                continue;
                            }
                            let now = entry(key);
                            let field = match now {
                                Some(entry) => Num::now(own(*key), Now::told(entry.value().and_then(as_number), &entry.0["range"])),
                                None => Num::auto(own(*key)),
                            };
                            if let Some(number) = field.entered(ui, STEM_WIDTH) {
                                set_spacing(cx, hand, of, key, now.is_some(), number);
                            }
                        }
                    });
                });
            });
        }
    });
    let kept = page.spacing.as_ref().filter(|(rows, master, _)| Rc::ptr_eq(rows, &answer.value) && *master == first.id);
    let found = match kept {
        Some((.., found)) => *found,
        None => {
            let metrics = GlobalMetrics::of_master(&doc.font, &first.id).ok();
            let found = metrics.map(|all| Spacing { above: all.typo_ascender, below: all.typo_descender, gap: all.typo_line_gap });
            page.spacing = Some((Rc::clone(&answer.value), first.id.clone(), found));
            found
        }
    };
    let Some(found) = found else { return };
    let lines = [set(cx, doc, &first.id, "Hxp"), set(cx, doc, &first.id, "Åqd")];
    let widest = lines.iter().map(|line| line.width).fold(0.0, f64::max);
    let ink = Look::of(ui).ink;
    let draw = |ui: &mut Ui| {
        let painter = ui.painter().clone();
        line_pair(ui, found, widest, &|at, start, scale| {
            if let Some(line) = lines.get(at) {
                paint(&painter, cx, doc, &first.id, line, start, scale, ink);
            }
        });
    };
    if beside {
        let place = Rect::from_min_max(pos2(from.x + width - 150.0, from.y), pos2(from.x + width, rows.response.rect.bottom() + 40.0));
        let place = Way::of(Rect::from_min_size(from, vec2(width, 0.0))).rect(place);
        draw(&mut ui.new_child(UiBuilder::new().id_salt("lines of text").max_rect(place)));
    } else {
        draw(ui);
    }
}

/// The entries of the master that have no place of their own, by the rows of the page Parameters.
pub fn parameters(sheet: &mut Sheet, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, answer: &Answer, first: &Master) {
    let square = |key: &str| cx.font().is_some_and(|font| square_part::takes(font, first, key));
    let has_a_place = |key: &str| key == LOCATION || SPACING.iter().any(|(_, keys)| keys.contains(&key)) || square(key);
    let mut add = false;
    part(ui, "Parameters", |ui| add = icon_button(ui, "plus", "Add a parameter", true));
    let own: Vec<Row<'_>> = Row::all(answer, "params").into_iter().filter(|entry| !has_a_place(entry.key())).collect();
    let wide = name_width(ui, own.iter().copied().map(Row::label));
    for entry in own {
        let name = size::control() + gap::s();
        sheet.markable_as(ui, &[Mark::of(entry)], entry.label(), Some(name..name + wide - 20.0), |sheet, ui| {
            entry_line(sheet, ui, cx, hand, answer, entry, wide);
        });
    }
    if add {
        sheet.add_entry(ui);
    }
}

/// One number of the three sets; an emptied one goes, and the app works it out.
fn set_spacing(cx: &Cx<'_>, hand: &Hand, of: &Value, key: &str, there: bool, number: Option<f64>) {
    let edit = number.map_or_else(|| json!({"kind": "remove"}), |number| json!({"kind": "value", "value": number}));
    if there || number.is_some() {
        hand.run(cx, "font.info.editRow", json!({"scope": "master", "targets": of, "row": {"kind": "param", "key": key}, "edit": edit}));
    }
}
/// The most frequent widths of the letters of a master.
fn proposals(report: Option<&Value>) -> Vec<Choice> {
    const MOST: usize = 12;
    let mut choices = Vec::new();
    for (way, name) in [("vertical", "Vertical"), ("horizontal", "Horizontal")] {
        let widths = report.and_then(|report| report.get(way)).and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
        for stem in widths.iter().take(MOST) {
            let (Some(width), Some(count)) = (stem.get("width").and_then(Value::as_f64), stem.get("count").and_then(Value::as_u64)) else { continue };
            let glyphs: Vec<&str> = stem.get("glyphs").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).take(24).collect();
            let (number, glyphs) = (usize::try_from(count).unwrap_or(usize::MAX), glyphs.join(", "));
            let what = glyphcraft_kit::count!(number, "{n} stem of this width, in {glyphs}.", "{n} stems of this width, in {glyphs}.", glyphs);
            choices.push(Choice {
                key: format!("{way}:{width}"),
                name: format!("{} {width}  ({count})", t(name)),
                also: name.to_owned(),
                what: what.shown().to_owned(),
            });
        }
    }
    choices
}
