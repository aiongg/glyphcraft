//! 20.1.11 Dimensions: reference letters of the font in lines, each stroke that is measured cut through with a dark bar
//! and a line to its number. A click on a number types its target; a right click on a number or a letter has the rest.
//! Sizes and order are in [`arrangement`].

mod arrangement;
mod layout;

use std::collections::HashMap;

use craft::behavior::{Codec, NumberCodec};
use egui::{Align, Align2, Color32, Key, Pos2, Rect, ScrollArea, Sense, Shape, Stroke, vec2};
use glyphcraft_kit::controls::{Face, Typed, field_in_place, font_as, icon_button, words_in};
use glyphcraft_kit::engine::DocState;
use glyphcraft_kit::engine::model::{Font, Glyph};
use glyphcraft_kit::letters::flatten;
use glyphcraft_kit::menu::{context_menu, menu_line, menu_row};
use glyphcraft_kit::scrub::row_drag_given_up;
use glyphcraft_kit::{Cx, Fit, Front, Label, Look, Part, Place, Tool, Ui, Value, fill, gap, json, own, size, t, way};
use glyphcraft_widgets::NameButton;
use glyphcraft_widgets::asked::{Answer, Asked, settings_changed};
use kurbo::{Affine, Shape as _};

use arrangement as a;
use layout::{Cell, Cut, Letter, Number, Of, layout, place, text};

/// The setting that shows the targets.
const TARGETS: &str = "appearance.dimensionTargets";

#[derive(Default)]
pub struct Dimensions {
    /// The letters of the open glyph's script, and those of the script before when it has none.
    list: Asked,
    before: Asked,
    /// The cuts in other masters, for letters the master doesn't draw.
    others: HashMap<String, Asked>,
    setting: Asked,
    script: String,
    /// The ends of each cut where it was last measured, by master, glyph and cut.
    seen: HashMap<(String, String, u32), [(f64, f64); 2]>,
    /// The letter, or the cut of a letter, that *−* removes.
    chosen: Option<(String, Option<u32>)>,
    typing: Option<Typing>,
    /// The letter that is dragged to another place.
    held: Option<String>,
    adding: NameButton,
}

struct Typing {
    glyph: String,
    cut: u32,
    words: String,
    before: String,
}

/// What the person did with a letter or a number.
enum Did {
    Choose(String, Option<u32>),
    Drag(String),
    Type(String, u32),
    Open(String),
    Move(String, u32),
    Fill(Option<(String, u32)>),
    Delete(String, u32),
    Remove(String),
}

/// The script a font shows by its letters.
fn guess(font: &Font) -> &'static str {
    a::SCRIPTS.iter().find(|(c, _)| font.encoded_glyph(u32::from(*c)).is_some()).map_or("latin", |(_, script)| script)
}

fn draws(cx: &Cx<'_>, doc: &DocState, glyph: &str, layer: &str) -> bool {
    cx.letters.outline(doc, glyph, layer).is_some_and(|path| !path.elements().is_empty())
}

/// The master nearest to `master` in the designspace that draws `glyph`.
fn nearest(cx: &Cx<'_>, doc: &DocState, glyph: &Glyph, master: &str) -> Option<String> {
    let font = &doc.font;
    let here = font.masters.iter().find(|m| m.id == master)?;
    let away = |there: &glyphcraft_kit::engine::model::Master| {
        (0..font.axes.len()).map(|at| (there.location.design(&font.axes, at) - here.location.design(&font.axes, at)).abs()).sum::<f64>()
    };
    let others = font.masters.iter().filter(|m| m.id != master && draws(cx, doc, &glyph.name, &m.id));
    others.min_by(|x, y| away(x).total_cmp(&away(y))).map(|m| m.id.clone())
}

fn list<'v>(value: &'v Value, key: &str) -> &'v [Value] {
    value.get(key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default()
}

fn ends(cut: &Value) -> Option<[(f64, f64); 2]> {
    let point = |key: &str| Some((cut.get(key)?.get(0)?.as_f64()?, cut.get(key)?.get(1)?.as_f64()?));
    Some([point("from")?, point("to")?])
}

/// The ends of a cut in the answer for another master.
fn there(answer: &Value, glyph: &str, id: u32) -> Option<[(f64, f64); 2]> {
    let glyph = list(answer, "glyphs").iter().find(|g| g["glyph"] == glyph)?;
    let cut = list(glyph, "cuts").iter().find(|c| c["id"] == id && c.get("thickness").is_some())?;
    ends(cut)
}

impl Dimensions {
    /// The reference glyphs as they are listed for the open letter.
    fn asked(&mut self, ui: &Ui, cx: &Cx<'_>, font: &Font, master: &str) -> Option<Answer> {
        let remembered = if self.script.is_empty() { guess(font).to_owned() } else { self.script.clone() };
        let open = cx.letter();
        let params = match open {
            Some(glyph) => json!({ "master": master, "glyph": glyph }),
            None => json!({ "master": master, "script": remembered }),
        };
        let answer = self.list.get(ui, cx, "dimensions.getCuts", &params)?;
        // A digit or a sign of a script without reference letters leaves those there were.
        if open.is_some() && list(&answer, "glyphs").is_empty() && answer["stored"] == false && answer["script"] != remembered.as_str() {
            return self.before.get(ui, cx, "dimensions.getCuts", &json!({ "master": master, "script": remembered }));
        }
        Some(answer)
    }

    fn letters(&mut self, ui: &Ui, cx: &Cx<'_>, doc: &DocState, master: &str, answer: &Value) -> Vec<Letter> {
        let mut letters = Vec::new();
        for entry in list(answer, "glyphs") {
            let Some(glyph) = entry["glyph"].as_str().and_then(|name| doc.font.glyph(name)) else { continue };
            let name = glyph.name.to_string();
            let drawn = draws(cx, doc, &name, master);
            let cuts = list(entry, "cuts");
            let lost = !drawn || cuts.iter().any(|cut| cut.get("thickness").is_none() && cut.get("from").is_none());
            let near = lost.then(|| nearest(cx, doc, glyph, master)).flatten();
            let other = near.as_deref().and_then(|near| {
                let params = json!({ "master": near, "script": answer["script"] });
                self.others.entry(near.to_owned()).or_default().get(ui, cx, "dimensions.getCuts", &params)
            });
            let cuts = (cuts.iter())
                .filter_map(|cut| {
                    let id = u32::try_from(cut["id"].as_u64()?).ok()?;
                    let thickness = cut.get("thickness").and_then(Value::as_f64).filter(|_| drawn);
                    let key = (master.to_owned(), name.clone(), id);
                    let elsewhere = || other.as_ref().and_then(|other| there(other, &name, id));
                    let ends = if thickness.is_some() {
                        let ends = ends(cut);
                        if let Some(ends) = ends {
                            self.seen.insert(key, ends);
                        }
                        ends
                    } else if drawn {
                        ends(cut).or_else(|| self.seen.get(&key).copied()).or_else(elsewhere)
                    } else {
                        elsewhere().or_else(|| ends(cut))
                    };
                    Some(Cut { id, ends, thickness, target: cut.get("target").and_then(Value::as_f64) })
                })
                .collect();
            let layer = near.filter(|_| !drawn).unwrap_or_else(|| master.to_owned());
            let bounds = match cx.letters.outline(doc, &name, &layer).filter(|path| !path.elements().is_empty()) {
                Some(path) => {
                    let b = path.bounding_box();
                    [b.x0, b.y0, b.x1, b.y1]
                }
                None => {
                    let width = glyph.layer(&layer).map_or(0.0, |layer| layer.width);
                    [0.0, 0.0, width, f64::from(doc.font.units_per_em) / 2.0]
                }
            };
            letters.push(Letter { glyph: name, cuts, layer, drawn, bounds });
        }
        letters
    }

    /// Enters what was typed, if anything changed.
    fn enter(&mut self, cx: &Cx<'_>, master: &str) {
        let Some(typed) = self.typing.take() else { return };
        let words = typed.words.trim().replace(',', ".").replace('−', "-");
        if words == typed.before {
            return;
        }
        let value = match reckoned(&words) {
            Some(value) => json!(value),
            _ if words.is_empty() => Value::Null,
            _ => return cx.say("A target is a number"),
        };
        cx.run("dimensions.setTarget", json!({ "glyph": typed.glyph, "cut": typed.cut, "value": value, "master": master, "script": self.script }));
    }

    fn carry_out(&mut self, cx: &Cx<'_>, did: Did, master: &str, cells: &[Cell], targets: bool) {
        match did {
            Did::Choose(glyph, cut) => {
                self.enter(cx, master);
                self.chosen = Some((glyph, cut));
            }
            Did::Drag(glyph) => {
                self.enter(cx, master);
                self.held = Some(glyph);
            }
            Did::Type(glyph, cut) => {
                self.enter(cx, master);
                self.type_in(cells, &glyph, cut);
                show_targets(cx, targets, true);
            }
            Did::Open(glyph) => open(cx, glyph),
            Did::Move(glyph, cut) => {
                open(cx, glyph.clone());
                cx.desk(move |_, stand| {
                    stand.tool = Tool::Measure;
                    stand.dimensions.moving = Some((glyph, cut));
                });
            }
            Did::Fill(one) => {
                let mut params = json!({ "master": master, "script": self.script });
                if let (Some((glyph, cut)), Some(params)) = (one, params.as_object_mut()) {
                    params.insert("glyph".to_owned(), glyph.into());
                    params.insert("cut".to_owned(), cut.into());
                }
                cx.run("dimensions.fillTargets", params);
                show_targets(cx, targets, true);
            }
            Did::Delete(glyph, cut) => {
                cx.run("dimensions.deleteCut", json!({ "glyph": glyph, "cut": cut, "script": self.script }));
                self.chosen = None;
            }
            Did::Remove(glyph) => {
                cx.run("dimensions.removeGlyph", json!({ "glyph": glyph, "script": self.script }));
                self.chosen = None;
            }
        }
    }

    /// Shows where the held letter would go, and puts it there when the pointer lets go.
    fn drag(&mut self, ui: &Ui, cx: &Cx<'_>, answer: &Value, cells: &[Cell], shift: egui::Vec2, from_right: bool) {
        if self.held.is_none() {
            return;
        }
        let (released, down, at) = ui.input(|input| (input.pointer.primary_released(), input.pointer.primary_down(), input.pointer.latest_pos()));
        if row_drag_given_up(ui) || (!released && !down) {
            self.held = None;
            return;
        }
        let seen = ui.clip_rect();
        let landing = at.filter(|at| seen.x_range().contains(at.x)).and_then(|at| lands(cells, at - shift, from_right));
        if !released {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            // The list goes on where the pointer is held at its edge.
            if let Some(at) = at {
                let by = if at.y < seen.top() + a::NUMBER_LINE {
                    6.0
                } else if at.y > seen.bottom() - a::NUMBER_LINE {
                    -6.0
                } else {
                    0.0
                };
                if by != 0.0 {
                    ui.scroll_with_delta(vec2(0.0, by));
                    ui.ctx().request_repaint();
                }
            }
            if let Some(landing) = &landing {
                let room = landing.line.translate(shift);
                ui.painter().vline(room.center().x, room.y_range(), Stroke::new(2.0, Look::of(ui).hold));
            }
            return;
        }
        if !glyphcraft_kit::controls::fresh(ui) {
            return;
        }
        let (Some(held), Some(landing)) = (self.held.take(), landing) else { return };
        let names: Vec<&str> = list(answer, "glyphs").iter().filter_map(|entry| entry["glyph"].as_str()).collect();
        let Some(from) = names.iter().position(|name| *name == held) else { return };
        let before = cells.get(landing.gap).and_then(|cell| names.iter().position(|name| *name == cell.letter.glyph)).unwrap_or(names.len());
        // The place is counted with the letter taken out.
        let to = if before > from { before - 1 } else { before };
        if to != from {
            cx.run("dimensions.moveGlyph", json!({ "glyph": held, "index": to, "script": self.script }));
        }
    }

    fn type_in(&mut self, cells: &[Cell], glyph: &str, cut: u32) {
        let number = cells.iter().filter(|cell| cell.letter.glyph == glyph).flat_map(|cell| &cell.numbers).find(|number| number.cut.id == cut);
        let before = number.and_then(|number| number.cut.target).map(|target| glyphcraft_widgets::fields::trimmed(target, 2)).unwrap_or_default();
        self.chosen = Some((glyph.to_owned(), Some(cut)));
        self.typing = Some(Typing { glyph: glyph.to_owned(), cut, words: before.clone(), before });
    }

    /// The field below the number whose target is typed.
    fn field(&mut self, ui: &mut Ui, cx: &Cx<'_>, master: &str, cells: &[Cell], shift: egui::Vec2) {
        let Some(typed) = &mut self.typing else { return };
        let order: Vec<(&str, &Number)> = cells.iter().flat_map(|cell| cell.numbers.iter().map(|n| (cell.letter.glyph.as_str(), n))).collect();
        let Some(at) = order.iter().position(|(glyph, number)| *glyph == typed.glyph && number.cut.id == typed.cut) else {
            self.typing = None;
            return;
        };
        let Some((_, number)) = order.get(at) else { return };
        let [wide, high] = a::FIELD;
        let room = Rect::from_center_size(number.at + shift + vec2(0.0, a::NUMBER_LINE + 1.0), vec2(wide, high));
        let name = fill!("Target of {glyph} {cut}", glyph = typed.glyph, cut = typed.cut);
        // The arrow keys step the number, by ten with ⇧, as in every number field.
        let (up, down, far) = ui.input(|input| (input.num_presses(Key::ArrowUp), input.num_presses(Key::ArrowDown), input.modifiers.shift));
        if up != down && glyphcraft_kit::controls::fresh(ui) {
            let now = if typed.words.trim().is_empty() { Some(0.0) } else { reckoned(&typed.words.replace(',', ".").replace('−', "-")) };
            if let Some(now) = now {
                let by = if far { 10.0 } else { 1.0 };
                typed.words = glyphcraft_widgets::fields::trimmed(now + (up as f64 - down as f64) * by, 2);
            }
        }
        let Some(ended) = field_in_place(ui, room, name, &mut typed.words) else { return };
        let next = match ended {
            Typed::Next => Some(at + 1),
            Typed::Previous => at.checked_sub(1),
            _ => None,
        };
        if ended == Typed::Left {
            self.typing = None;
            return;
        }
        self.enter(cx, master);
        if let Some((glyph, number)) = next.and_then(|next| order.get(next)) {
            self.type_in(cells, glyph, number.cut.id);
        }
    }

    fn foot(&mut self, ui: &mut Ui, cx: &Cx<'_>, targets: bool) {
        let look = Look::of(ui);
        ui.painter().hline(ui.max_rect().x_range(), ui.cursor().top(), Stroke::new(1.0, look.line));
        ui.add_space(gap::s());
        ui.horizontal(|ui| {
            let font = egui::FontId::proportional(size::SMALL);
            let wide = ui.painter().layout_no_wrap(t("Target").to_owned(), font.clone(), look.text).size().x + 2.0 * gap::m();
            let (room, response) = ui.allocate_exact_size(vec2(wide, size::control()), Sense::click());
            response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, targets, t("Target")));
            if targets || response.hovered() {
                ui.painter().rect_filled(room, size::RADIUS, if targets { look.chosen } else { look.hover });
            }
            words_in(ui, room, "Target", font, if targets { look.hold } else { look.quiet }, Align2::CENTER_CENTER);
            if response.clicked() {
                show_targets(cx, targets, !targets);
            }
            ui.with_layout(way::from_end(Align::Center), |ui| {
                if icon_button(ui, "minus", "Remove", self.chosen.is_some())
                    && let Some((glyph, cut)) = self.chosen.take()
                {
                    match cut {
                        Some(cut) => cx.run("dimensions.deleteCut", json!({ "glyph": glyph, "cut": cut, "script": self.script })),
                        None => cx.run("dimensions.removeGlyph", json!({ "glyph": glyph, "script": self.script })),
                    }
                }
                if let Some(glyph) = self.adding.show_as(ui, cx, "plus", "Add Letter", true) {
                    cx.run("dimensions.addGlyph", json!({ "glyph": glyph, "script": self.script }));
                }
            });
        });
    }
}

/// The number that `words` stand for: a number or a sum such as `70+5`.
fn reckoned(words: &str) -> Option<f64> {
    NumberCodec::default().parse(words.trim(), &None).ok().flatten().filter(|value| value.is_finite())
}

fn show_targets(cx: &Cx<'_>, now: bool, on: bool) {
    if now != on {
        cx.run("settings.set", json!({ "id": TARGETS, "value": on }));
        settings_changed();
    }
}

/// The name of the master shown, at the top of the panel.
fn heading(ui: &mut Ui, name: &str) {
    let look = Look::of(ui);
    let (room, response) = ui.allocate_exact_size(vec2(ui.available_width(), size::control()), Sense::hover());
    let font = font_as(ui, Face::Bold, size::WORDS);
    words_in(ui, room.shrink2(vec2(a::PAD, 0.0)), own(name), font, look.text, Align2::LEFT_CENTER);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, name));
}

/// Opens a glyph: where the tab in front has it, else in a tab of its own. No line of text changes.
pub(crate) fn open(cx: &Cx<'_>, glyph: String) {
    let here = cx.tab().and_then(|tab| {
        let places = tab.lines().iter().enumerate().flat_map(|(line, words)| (0..words.letters.len()).map(move |letter| Place { line, letter }));
        { places }.find(|place| tab.letter(*place) == Some(glyph.as_str()))
    });
    match here {
        Some(place) => cx.change_tab(move |tab| tab.open_at(place)),
        None => {
            let master = cx.master().map(str::to_owned);
            cx.desk(move |desk, stand| {
                let before = desk.tabs().len();
                let Some(id) = desk.open(&[glyph]) else { return };
                stand.front = Front::Tab(id);
                // A new tab shows the letter large, in the master it was looked at in.
                if desk.tabs().len() > before
                    && let Some(tab) = desk.tab_mut(id)
                {
                    if let Some(line) = tab.line_mut(0) {
                        line.master = master;
                    }
                    tab.fit = Some(Fit::Letter);
                }
            });
        }
    }
}

/// Where a letter that is held would go: before the cell `gap`, marked by `line`.
struct Landing {
    gap: usize,
    line: Rect,
}

/// The place in the lines of letters that is nearest to the pointer.
fn lands(cells: &[Cell], at: Pos2, from_right: bool) -> Option<Landing> {
    // The letters of a line share their baseline.
    let low = |cell: &Cell| cells.iter().filter(|other| other.origin.y == cell.origin.y).map(|other| other.room.bottom()).fold(f32::MIN, f32::max);
    let baseline = cells.iter().find(|cell| at.y <= low(cell)).or_else(|| cells.last())?.origin.y;
    let line: Vec<(usize, &Cell)> = cells.iter().enumerate().filter(|(_, cell)| cell.origin.y == baseline).collect();
    let past = |cell: &Cell| if from_right { at.x > cell.room.center().x } else { at.x < cell.room.center().x };
    let (gap, cell, before) = match line.iter().find(|(_, cell)| past(cell)) {
        Some(&(index, cell)) => (index, cell, true),
        None => line.last().map(|&(index, cell)| (index + 1, cell, false))?,
    };
    let x = if before != from_right { cell.room.left() - 3.0 } else { cell.room.right() + 3.0 };
    Some(Landing { gap, line: Rect::from_x_y_ranges(x..=x, cell.room.y_range()) })
}

/// The letter of a cell, its cuts and numbers, moved by `shift`.
fn paint(ui: &Ui, cx: &Cx<'_>, doc: &DocState, cell: &Cell, shift: egui::Vec2, ground: Option<Color32>, targets: bool, chosen: Option<u32>) {
    let (painter, look) = (ui.painter(), Look::of(ui));
    let room = cell.room.translate(shift);
    if let Some(ground) = ground {
        painter.rect_filled(room, 6.0, ground);
    }
    let origin = cell.origin + shift;
    if cell.letter.drawn {
        let ink = look.pale.gamma_multiply(if ground.is_some() { 0.85 } else { 0.65 });
        cx.letters.paint(painter, doc, &cell.letter.glyph, &cell.letter.layer, origin, cell.scale, ink);
    } else if let Some(path) = cx.letters.outline(doc, &cell.letter.glyph, &cell.letter.layer) {
        let scale = f64::from(cell.scale);
        let affine = Affine::new([scale, 0.0, 0.0, -scale, f64::from(origin.x), f64::from(origin.y)]);
        for contour in flatten(&path, affine) {
            painter.line(contour, Stroke::new(1.0, look.pale));
        }
    }
    let bold = font_as(ui, Face::Bold, a::NUMBER);
    let plain = egui::FontId::proportional(a::NUMBER);
    let em = cell.scale * f32::from(doc.font.units_per_em);
    let bar = if em >= a::LARGE_BAR.0 { a::LARGE_BAR.1 } else { a::BAR };
    for number in &cell.numbers {
        let on = chosen == Some(number.cut.id);
        let ink = if on { look.hand } else { look.text };
        let line = Stroke::new(0.9, if on { look.hand } else { look.quiet });
        let lead: Vec<Pos2> = number.lead.iter().map(|at| *at + shift).collect();
        let gone = cell.letter.drawn && number.cut.thickness.is_none();
        if gone {
            painter.extend(Shape::dashed_line(&lead, line, 2.0, 2.5));
        } else {
            painter.line(lead.clone(), line);
        }
        if let Some(mid) = lead.first() {
            if gone {
                painter.circle(*mid, 3.2, look.pane, Stroke::new(1.1, look.quiet));
            } else if !cell.letter.drawn {
                painter.circle_filled(*mid, 1.7, look.quiet);
            } else if let Some([from, to]) = number.cut.ends {
                painter.line_segment([place(cell, from) + shift, place(cell, to) + shift], Stroke::new(bar, ink));
            }
        }
        let at = number.at + shift;
        match number.cut.thickness {
            Some(value) => _ = painter.text(at, Align2::CENTER_CENTER, text(value), bold.clone(), ink),
            None => _ = painter.text(at, Align2::CENTER_CENTER, "–", egui::FontId::proportional(16.0), look.quiet),
        }
        if targets {
            let [wide, high] = a::TARGET;
            let field = Rect::from_center_size(at + vec2(0.0, a::NUMBER_LINE + 1.0), vec2(wide, high));
            painter.rect(field, size::RADIUS, look.paper, Stroke::new(1.0, look.edge), egui::StrokeKind::Inside);
            // A target is met when it reads like the measured number.
            let met = |target| number.cut.thickness.is_some_and(|measured| text(measured) == text(target));
            let (words, color) = (number.cut.target)
                .map_or_else(|| ("–".to_owned(), look.quiet), |target| (text(target), if met(target) { look.text } else { look.bad }));
            painter.text(field.center(), Align2::CENTER_CENTER, words, plain.clone(), color);
        }
    }
}

/// The clicks on a cell, and its menu: that of the cut in hand, else that of the letter.
fn clicks(ui: &mut Ui, cell: &Cell, shift: egui::Vec2, targets: bool, chosen: Option<u32>) -> Option<Did> {
    let mut did = None;
    let glyph = &cell.letter.glyph;
    let letter = ui.interact(cell.room.translate(shift), ui.scope_id().with(("letter", glyph)), Sense::click_and_drag());
    letter.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, fill!("Letter {glyph}", glyph).shown()));
    if letter.drag_started_by(egui::PointerButton::Primary) {
        did = Some(Did::Drag(glyph.clone()));
    } else if letter.double_clicked() {
        did = Some(Did::Open(glyph.clone()));
    } else if letter.clicked() || letter.secondary_clicked() {
        did = Some(Did::Choose(glyph.clone(), None));
    }
    for number in &cell.numbers {
        let id = number.cut.id;
        let high = a::NUMBER_LINE * if targets { 2.0 } else { 1.0 };
        let across = if targets { a::TARGET[0] } else { 26.0 };
        let room = Rect::from_min_size(number.at + shift - vec2(across / 2.0, a::NUMBER_LINE / 2.0), vec2(across, high + 2.0));
        let response = ui.interact(room, ui.scope_id().with(("cut", glyph, id)), Sense::click());
        let words = number.cut.thickness.map_or_else(|| "–".to_owned(), text);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, fill!("Dimension {words} of {glyph}", words, glyph).shown()));
        if response.clicked() {
            did = Some(Did::Type(glyph.clone(), id));
        } else if response.secondary_clicked() {
            did = Some(Did::Choose(glyph.clone(), Some(id)));
        }
    }
    let letter = if cell.numbers.is_empty() {
        letter.on_hover_text(t("No number yet: measure a stroke with the tool Measure, then press + beside the number"))
    } else {
        letter
    };
    // One menu for the letter and its numbers: a right click on a number is inside the letter's room.
    let number = chosen.and_then(|id| cell.numbers.iter().find(|number| number.cut.id == id));
    context_menu(ui, &letter, "Dimensions Letter", |ui| {
        if menu_row(ui, fill!("Open {glyph}", glyph), true) {
            did = Some(Did::Open(glyph.clone()));
        }
        if let Some(number) = number {
            let id = number.cut.id;
            if menu_row(ui, "Move Measurement", cell.letter.drawn) {
                did = Some(Did::Move(glyph.clone(), id));
            }
            menu_line(ui);
            if menu_row(ui, "Set Target…", true) {
                did = Some(Did::Type(glyph.clone(), id));
            }
            let measured = number.cut.thickness;
            let label = measured.map_or_else(|| Label::from("Use as Target"), |value| fill!("Use {value} as Target", value = text(value)));
            if menu_row(ui, label, measured.is_some()) {
                did = Some(Did::Fill(Some((glyph.clone(), id))));
            }
        } else {
            menu_line(ui);
        }
        if menu_row(ui, "Use All as Targets", true) {
            did = Some(Did::Fill(None));
        }
        menu_line(ui);
        if let Some(number) = number
            && menu_row(ui, "Delete Measurement", true)
        {
            did = Some(Did::Delete(glyph.clone(), number.cut.id));
        }
        if menu_row(ui, fill!("Remove {glyph}", glyph), true) {
            did = Some(Did::Remove(glyph.clone()));
        }
    });
    did
}

impl Part for Dimensions {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let (Some(doc), Some(master)) = (cx.doc(), cx.master()) else { return };
        let Some(answer) = self.asked(ui, cx, &doc.font, master) else { return };
        if let Some(script) = answer["script"].as_str()
            && !list(&answer, "glyphs").is_empty()
        {
            script.clone_into(&mut self.script);
        }
        if cx.stand.dimensions.script != self.script {
            let script = self.script.clone();
            cx.desk(move |_, stand| stand.dimensions.script = script);
        }
        let setting = self.setting.get_of_app(ui, cx, "settings.get", &json!({ "id": TARGETS }));
        let targets = setting.is_some_and(|setting| setting["value"] == true);
        let letters = self.letters(ui, cx, doc, master, &answer);
        // The same letters in the other masters, for the room each takes.
        let mut others = Vec::new();
        for other in doc.font.masters.iter().filter(|other| other.id != master) {
            let params = json!({ "master": other.id, "script": answer["script"] });
            let there = self.others.entry(other.id.to_string()).or_default().get(ui, cx, "dimensions.getCuts", &params);
            if let Some(there) = there {
                others.push(self.letters(ui, cx, doc, &other.id, &there));
            }
        }
        if let Ok(shown) = doc.font.master(master) {
            heading(ui, &shown.name);
        }
        let foot = size::control() + gap::s() + ui.spacing().item_spacing.y * 2.0;
        let opened = cx.tab().and_then(|tab| tab.open_letter());
        let mut did = None;
        ScrollArea::vertical().max_height((ui.available_height() - foot).max(a::EM)).auto_shrink([false, true]).show(ui, |ui| {
            let of = Of {
                width: ui.available_width(),
                units_per_em: f64::from(doc.font.units_per_em),
                targets,
                from_right: a::FROM_RIGHT.contains(&self.script.as_str()),
                typing: self.typing.as_ref().map(|typed| (typed.glyph.clone(), typed.cut)),
            };
            let layout = layout(&letters, &others, &of);
            let (room, _) = ui.allocate_exact_size(vec2(of.width, layout.height), Sense::hover());
            let shift = room.min.to_vec2();
            let look = Look::of(ui);
            let seen = ui.clip_rect();
            for cell in layout.cells.iter().filter(|cell| seen.intersects(cell.room.translate(shift))) {
                let glyph = cell.letter.glyph.as_str();
                let chosen = self.chosen.as_ref().filter(|(name, _)| name == glyph);
                let ground = if opened == Some(glyph) { Some(look.chosen) } else { chosen.filter(|c| c.1.is_none()).map(|_| look.hover) };
                paint(ui, cx, doc, cell, shift, ground, targets, chosen.and_then(|c| c.1));
                did = clicks(ui, cell, shift, targets, chosen.and_then(|c| c.1)).or(did.take());
            }
            if let Some(did) = did.take() {
                self.carry_out(cx, did, master, &layout.cells, targets);
            }
            self.field(ui, cx, master, &layout.cells, shift);
            self.drag(ui, cx, &answer, &layout.cells, shift, of.from_right);
        });
        self.foot(ui, cx, targets);
    }
}
