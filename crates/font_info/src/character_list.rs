//! 22.1.7: the character list of a CID-keyed font in its row of the parameters, of the font or of a style, and under the
//! font's the hint values by script.

use std::rc::Rc;

use craft::ui::contract::{Bind, Props as _, ShowContainer as _};
use craft::ui::popover::Popover;
use egui::{Align2, FontId, Pos2, Rect, ScrollArea, Sense, Ui, pos2, vec2};
use glyphcraft_kit::controls::{button, icon_button, longer, pick, words, words_in};
use glyphcraft_kit::engine::model::cid::{NO_ROS, Ros};
use glyphcraft_kit::menu::{menu_button, menu_check, menu_line, menu_row, menu_valued, menu_words};
use glyphcraft_kit::state::ListOf;
use glyphcraft_kit::{Cx, FilePick, Front, Label, Look, Value, Way, all_own, count, gap, json, ours, own, size, t, way};
use glyphcraft_widgets::Asked;
use glyphcraft_widgets::blocks::{Height, grouped, height_lines, stem_marks};
use glyphcraft_widgets::fields::{Num, SEVERAL};

use crate::master_parts::{STEM_DRAWN, Set, paint, set, set_of};
use crate::page;
use crate::parameters::{bare_line, line};
use crate::sheet::{Hand, Row, tell};
use crate::values::EDIT;

const LIST: &str = "font.characterList";
const SET: &str = "font.characterList.set";
const SET_VALUES: &str = "font.scriptHintValues.set";
const IDENTITY: &str = "Adobe-Identity-0"; // brand-ok: the name in the font file
/// The menu of the lists, and that of the numbers.
const MENU: f32 = 178.0;
const LEAST_MENU: f32 = 84.0;
const NUMBER: f32 = 60.0;
/// The columns of a group: its name after a space, its glyphs, its zones and stems.
const INDENT: f32 = 20.0;
const GROUP: f32 = 64.0;
const COUNT: f32 = 56.0;
/// The fields of a zone and a stem.
const HEIGHT: f32 = 62.0;
const ZONE: f32 = 52.0;
const FIELDS: f32 = HEIGHT + ZONE;
const WIDTH: f32 = 380.0;
const TALL: f32 = 440.0;
const DRAWING: f32 = 150.0;

/// Whom a list is for.
fn language(list: &str) -> &'static str {
    match list {
        "Japan1" => "Japanese",
        "GB1" => "Chinese, simplified",
        "CNS1" => "Chinese, traditional",
        "Korea1" => "Korean, old",
        "KR" => "Korean",
        "Manga1" => "Japanese, comics",
        _ => "",
    }
}

fn items<'a>(of: &'a Value, key: &str) -> &'a [Value] {
    of.get(key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default()
}

fn text<'a>(of: &'a Value, key: &str) -> &'a str {
    of.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn is(of: &Value, key: &str) -> bool {
    of.get(key).and_then(Value::as_bool) == Some(true)
}

fn numbers(of: &Value, key: &str) -> Vec<f64> {
    items(of, key).iter().filter_map(Value::as_f64).collect()
}

fn zones(of: &Value) -> Vec<[f64; 2]> {
    items(of, "zones").iter().filter_map(|zone| Some([zone.get(0)?.as_f64()?, zone.get(1)?.as_f64()?])).collect()
}

/// The room of the button at the end of a row.
fn edit_wide(ui: &Ui) -> f32 {
    EDIT + longer(ui, &["Show".into(), "Edit…".into()])
}

/// Letters a group is shown with.
fn letters(group: &str) -> &'static str {
    match group {
        "Han" => "永国",
        "Kana" => "あア",
        "Hangul" => "한글",
        "Latin" => "Hxp",
        _ => "",
    }
}

#[derive(Default)]
pub struct CharacterList {
    told: Asked,
    groups: Asked,
    /// The group whose values are open, and where its button is.
    open: Option<(String, Pos2)>,
    /// The values of the open group in the master chosen there.
    values: Asked,
    master: Option<String>,
}

impl CharacterList {
    pub fn close(&mut self) {
        self.open = None;
    }

    /// The value of the row; `false` where a list has no meaning, such as on a master.
    pub fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, about: &Rc<Value>, entry: Row<'_>) -> bool {
        let targets = items(about, "targets").to_vec();
        let style = match text(about, "scope") {
            "font" => None,
            "instance" => match targets.first().and_then(Value::as_u64).and_then(|at| usize::try_from(at).ok()) {
                Some(at) => Some(at),
                None => return false,
            },
            _ => return false,
        };
        let params = style.map_or_else(|| json!({}), |at| json!({"instance": at}));
        let answer = self.told.get(ui, cx, LIST, &params);
        let empty = Value::Null;
        let told = answer.as_ref().map_or(&empty, |answer| &*answer.value);
        // Until the engine has answered for a value just chosen, the row shows the value alone.
        let stated = entry.value().and_then(Value::as_str);
        let ros = stated.and_then(Ros::parse);
        let current = entry.is("enabled") && stated.is_some() && ros.as_ref().map(Ros::text).as_deref() == told.get("ros").and_then(Value::as_str);
        let is_own = current && is(told, "own");
        let list = ros.as_ref().map(|ros| ros.ordering.as_str());
        let choose = |ros: &str| {
            let mut params = json!({"list": ros});
            to_styles(&mut params, &targets);
            hand.run(cx, SET, params);
        };
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap::s();
            let have = told.get("have").and_then(Value::as_u64).zip(told.get("of").and_then(Value::as_u64)).filter(|_| current);
            let count = have.map(|(have, of)| format!("{}/{}", grouped(have), grouped(of))).unwrap_or_default();
            let font = FontId::proportional(size::WORDS);
            let wide = ui.painter().layout_no_wrap(count.clone(), font.clone(), Look::of(ui).quiet).size().x.ceil();
            let edit = edit_wide(ui);
            let rest = edit + wide + NUMBER + 3.0 * gap::s();
            let room = ui.max_rect();
            let shown: Label<'_> = match (stated, list) {
                (_, Some("Identity")) => "Identity".into(),
                (_, Some(list)) => own(list),
                (Some(NO_ROS), _) => "None".into(),
                (Some(other), _) => own(other),
                (None, _) => SEVERAL.into(),
            };
            menu_words(ui, "Character List", shown, (ui.available_width() - rest).clamp(LEAST_MENU, MENU), |ui| {
                if menu_check(ui, "None", Some(stated == Some(NO_ROS))) {
                    choose(NO_ROS);
                }
                menu_line(ui);
                if menu_check(ui, "Identity", Some(list == Some("Identity"))) {
                    choose(IDENTITY);
                }
                menu_line(ui);
                for one in items(told, "lists") {
                    let name = text(one, "list");
                    if menu_valued(ui, own(name), !is_own && list == Some(name), language(name)) {
                        choose(text(one, "ros"));
                    }
                }
                menu_line(ui);
                let file =
                    if is_own { menu_valued(ui, "CMap File…", true, own(list.unwrap_or_default())) } else { menu_row(ui, "CMap File…", true) };
                if file {
                    let (hand, targets) = (hand.clone(), targets.clone());
                    let pick = FilePick { saves: false, title: t("CMap File").to_owned(), kinds: Vec::new(), name: None };
                    cx.pick_files(pick, move |cx, paths| {
                        let Some(path) = paths.first() else { return };
                        let mut params = json!({"file": path.to_string_lossy()});
                        to_styles(&mut params, &targets);
                        hand.run(cx, SET, params);
                    });
                }
            });
            let known = items(told, "lists").iter().find(|one| !is_own && Some(text(one, "list")) == list);
            let newest = known.and_then(|one| one.get("newest")?.as_u64()).filter(|newest| *newest > 0);
            if let (Some(ros), Some(newest)) = (&ros, newest) {
                let all: Vec<String> = (0..=newest).rev().map(|number| number.to_string()).collect();
                let now = all.iter().position(|number| *number == ros.supplement.to_string()).unwrap_or(0);
                if let Some(number) = pick(ui, "Number of the List", now, &all_own(&all), NUMBER).and_then(|at| all.get(at)) {
                    choose(&format!("{}-{}-{number}", ros.registry, ros.ordering));
                }
            }
            if let Some((have, of)) = have {
                let end = room.right() - edit - gap::s();
                let middle = ui.min_rect().center().y;
                let place = Rect::from_min_max(pos2(end - wide, middle - size::control() / 2.0), pos2(end, middle + size::control() / 2.0));
                words_in(ui, Way::of(room).rect(place), own(&count), font, Look::of(ui).quiet, Align2::RIGHT_CENTER);
                if have < of {
                    ui.add_space((ui.available_width() - edit).max(0.0));
                    if button(ui, "Show") {
                        let of = style.map_or(ListOf::Font, ListOf::Style);
                        cx.desk(move |_, stand| {
                            stand.overview.show_all();
                            stand.overview.search.clear();
                            stand.overview.off_list = Some(of);
                            stand.front = Front::Glyphs;
                        });
                    }
                }
            }
        });
        tell(ui, told.get("problem").and_then(Value::as_str).filter(|_| current).into_iter());
        true
    }

    /// The rows *Hint Values* and its groups, while the font has a list. `name` is the width of the column of the names.
    pub fn hint_values(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, name: f32) {
        let Some(told) = self.told.get(ui, cx, LIST, &json!({})) else { return };
        if told.value.get("list").is_none_or(Value::is_null) {
            return;
        }
        let by_script = is(&told.value, "byScript");
        let head = |ui: &mut Ui| {
            ui.allocate_exact_size(vec2(size::ICON, size::control()), Sense::hover());
            let (place, _) = ui.allocate_exact_size(vec2(name, size::control()), Sense::hover());
            words(ui, place, "Hint Values", Look::of(ui).text);
            if let Some(way) = pick(ui, "Hint Values", usize::from(by_script), &["One for All", "By Script"], MENU) {
                hand.run(cx, SET_VALUES, json!({"byScript": way == 1}));
            }
        };
        if !by_script {
            self.open = None;
            return line(ui, size::control(), head);
        }
        bare_line(ui, size::control(), head);
        let Some(answer) = self.groups.get(ui, cx, LIST, &json!({"groups": true})) else { return };
        for group in items(&answer.value, "groups") {
            let of = text(group, "group");
            ui.push_id(("hint values", of), |ui| {
                line(ui, size::control(), |ui| {
                    ui.allocate_exact_size(vec2(size::ICON, size::control()), Sense::hover());
                    ui.allocate_exact_size(vec2(name, size::control()), Sense::hover());
                    ui.add_space(INDENT);
                    let quiet = Look::of(ui).quiet;
                    let (place, _) = ui.allocate_exact_size(vec2(GROUP, size::control()), Sense::hover());
                    words(ui, place, ours(of), Look::of(ui).text);
                    let (place, _) = ui.allocate_exact_size(vec2(COUNT, size::control()), Sense::hover());
                    let count = grouped(group.get("glyphs").and_then(Value::as_u64).unwrap_or(0));
                    // The ones of the numbers stand under each other in every language.
                    way::as_it_is(|| words_in(ui, place, own(&count), FontId::proportional(size::WORDS), quiet, Align2::RIGHT_CENTER));
                    ui.add_space(gap::l());
                    // The button stands over the one of the row with the list, which has − after it.
                    let wide = (ui.available_width() - edit_wide(ui) - size::control() - 2.0 * gap::s()).max(1.0);
                    let (place, _) = ui.allocate_exact_size(vec2(wide, size::control()), Sense::hover());
                    let stems = items(group, "horizontalStems").len() + items(group, "verticalStems").len();
                    let (zones, stems) = (count!(items(group, "zones").len(), "{n} zone", "{n} zones"), count!(stems, "{n} stem", "{n} stems"));
                    words(ui, place, own(format!("{zones}, {stems}")), quiet);
                    if button(ui, "Edit…") {
                        // Under the button, so that it stays in sight.
                        let row = ui.min_rect();
                        self.open = Some((of.to_owned(), pos2(ui.input(|input| input.pointer.latest_pos()).unwrap_or(row.center()).x, row.bottom())));
                    }
                });
            });
        }
        let Some((group, at)) = self.open.clone() else { return };
        let mut stays = true;
        let popover = Popover::new(ours(&group).shown().to_owned(), Bind::bound(&mut stays)).at_point(at).id_salt("hint values of a group");
        let _ = popover.show(ui, |ui, _| {
            ui.set_width(WIDTH);
            ScrollArea::vertical().max_height(TALL).show(ui, |ui| {
                ui.set_width(WIDTH);
                self.group_values(ui, cx, hand, &group);
            });
        });
        if !stays {
            self.open = None;
        }
    }

    /// The zones and the stems of a group in one master, as the page Masters has those of the font.
    fn group_values(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, group: &str) {
        let Some(doc) = cx.doc() else { return };
        let masters = &doc.font.masters;
        let at = self.master.as_ref().and_then(|id| masters.iter().position(|master| master.id == *id)).unwrap_or(0);
        if masters.len() > 1 {
            let names: Vec<String> = masters.iter().map(|master| master.name.clone()).collect();
            if let Some(master) = pick(ui, "Master", at, &all_own(&names), MENU).and_then(|at| masters.get(at)) {
                self.master = Some(master.id.clone());
            }
        }
        let Some(master) = masters.get(at).map(|master| master.id.as_str()) else { return };
        let Some(answer) = self.values.get(ui, cx, LIST, &json!({"groups": true, "master": master})) else { return };
        // The answer may still be that for the master before.
        if text(&answer.asked, "master") != master {
            return;
        }
        let Some(values) = items(&answer.value, "groups").iter().find(|one| text(one, "group") == group) else { return };
        let change = |what: &[(&str, Value)]| {
            let mut params = json!({"master": master, "group": group});
            if let Some(params) = params.as_object_mut() {
                params.extend(what.iter().map(|(key, value)| ((*key).to_owned(), value.clone())));
            }
            hand.run(cx, SET_VALUES, params);
        };
        let known: String = letters(group).chars().filter(|letter| doc.font.encoded_glyph(u32::from(*letter)).is_some()).collect();
        let word = if known.is_empty() { set_of(cx, doc, master, &[text(values, "first")]) } else { set(cx, doc, master, &known) };
        ui.spacing_mut().item_spacing.y = gap::s();
        zone_rows(ui, &zones(values), is(values, "edited"), &change, word.reach, word.width, &|painter, at, scale, ink| {
            paint(painter, cx, doc, master, &word, at, scale, ink);
        });
        ui.add_space(gap::s());
        let first = first_of(&word).unwrap_or_else(|| text(values, "first"));
        let outline = cx.letters.outline(doc, first, master);
        let [across, up] = [numbers(values, "horizontalStems"), numbers(values, "verticalStems")];
        stem_rows(ui, &across, &up, &change);
        if let Some(outline) = outline.filter(|outline| !outline.elements().is_empty()) {
            let room = Rect::from_min_size(ui.max_rect().min, vec2(WIDTH, 0.0));
            let place = Rect::from_min_size(pos2(room.right() - STEM_DRAWN.x, ui.min_rect().bottom() - STEM_DRAWN.y), STEM_DRAWN);
            let place = Way::of(room).rect(place);
            stem_marks(ui, place.shrink(gap::xs()), &outline, !up.is_empty(), !across.is_empty());
        }
    }
}

fn to_styles(params: &mut Value, targets: &[Value]) {
    if let Some(params) = params.as_object_mut().filter(|_| !targets.is_empty()) {
        params.insert("instances".to_owned(), json!(targets));
    }
}

fn first_of(word: &Set) -> Option<&str> {
    word.glyphs.first().map(|(name, _)| name.as_str())
}

type Draw<'a> = &'a dyn Fn(&egui::Painter, Pos2, f32, egui::Color32);

/// The zones from the top down, each with its height and its overshoot, beside letters of the group. The heading has the
/// button that takes back what was `edited` in the group.
fn zone_rows(ui: &mut Ui, zones: &[[f64; 2]], edited: bool, change: &dyn Fn(&[(&str, Value)]), reach: (f64, f64), width: f64, draw: Draw<'_>) {
    let mut all = zones.to_vec();
    let (mut changed, mut again) = (false, false);
    page::heading(ui, "Zones", |ui| {
        if icon_button(ui, "plus", "Add a zone", true) {
            all.push([0.0, -10.0]);
            changed = true;
        }
        if edited {
            ui.add_space(gap::s());
            again = button(ui, "Measure Again");
        }
    });
    let mut order: Vec<usize> = (0..zones.len()).collect();
    let height = |at: &usize| zones.get(*at).map_or(0.0, |zone| zone[0]);
    order.sort_by(|a, b| height(b).total_cmp(&height(a)));
    let from = ui.cursor().min;
    let (mut gone, mut drawn) = (None, Vec::new());
    for at in order {
        let Some(zone) = all.get_mut(at) else { continue };
        let [position, overshoot] = zone;
        let row = page::next_row(ui, size::control());
        drawn.push(Height { at: *position, zone: *overshoot, row: Some(row.center().y), hot: ui.rect_contains_pointer(row) });
        ui.push_id(("zone", at), |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap::s();
                for (name, number, width) in [("Height", position, HEIGHT), ("Overshoot", overshoot, ZONE)] {
                    if let Some(new) = Num::new(name, *number).show(ui, width) {
                        (*number, changed) = (new, true);
                    }
                }
                if icon_button(ui, "minus", "Remove", true) {
                    gone = Some(at);
                }
            });
        });
    }
    let left = FIELDS + size::control() + 3.0 * gap::s();
    let low = ui.cursor().top().max(from.y + DRAWING);
    let room = Rect::from_min_size(from, vec2(WIDTH, 0.0));
    let place = Way::of(room).rect(Rect::from_min_max(pos2(from.x + left, from.y), pos2(room.right(), low)));
    let ink = Look::of(ui).ink;
    let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(place));
    height_lines(ui, place, &drawn, reach, width, None, &|at, scale| draw(&painter, at, scale, ink));
    ui.add_space((low - ui.cursor().top()).max(0.0));
    if let Some(at) = gone.filter(|at| *at < all.len()) {
        all.remove(at);
        changed = true;
    }
    if again {
        change(&[("measured", json!(true))]);
    } else if changed {
        change(&[("zones", json!(all))]);
    }
}

/// The widths of the stems, the horizontal ones first; the first of a direction is its usual one.
fn stem_rows(ui: &mut Ui, across: &[f64], up: &[f64], change: &dyn Fn(&[(&str, Value)])) {
    let (mut all, mut changed) = ([across.to_vec(), up.to_vec()], false);
    page::heading(ui, "Stems", |ui| {
        menu_button(ui, "plus", "Add a stem", true, |ui| {
            for (way, name) in [(1, "Vertical"), (0, "Horizontal")] {
                if let (true, Some(widths)) = (menu_row(ui, name, true), all.get_mut(way)) {
                    widths.push(widths.last().copied().unwrap_or(80.0));
                    changed = true;
                }
            }
        });
    });
    let from = ui.cursor().top();
    let (mut gone, mut turned) = (None, None);
    for (way, widths) in all.iter_mut().enumerate() {
        let (icon, tip) = if way == 0 { ("stem-horizontal", "Horizontal") } else { ("stem-vertical", "Vertical") };
        for (at, width) in widths.iter_mut().enumerate() {
            ui.push_id(("stem", way, at), |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap::s();
                    menu_button(ui, icon, tip, true, |ui| {
                        for name in ["Vertical", "Horizontal"] {
                            if menu_check(ui, name, Some(name == tip)) && name != tip {
                                turned = Some((way, at));
                            }
                        }
                    });
                    if let Some(new) = Num::new("Width", *width).show(ui, HEIGHT) {
                        (*width, changed) = (new, true);
                    }
                    if icon_button(ui, "minus", "Remove", true) {
                        gone = Some((way, at));
                    }
                });
            });
        }
    }
    ui.add_space((from + STEM_DRAWN.y - ui.cursor().top()).max(0.0));
    if let Some((way, at)) = gone.or(turned) {
        let moved = all.get_mut(way).filter(|widths| at < widths.len()).map(|widths| widths.remove(at));
        if let (None, Some(width), Some(other)) = (gone, moved, all.get_mut(1 - way.min(1))) {
            other.push(width);
        }
        changed = true;
    }
    if changed {
        let [across, up] = all;
        change(&[("horizontalStems", json!(across)), ("verticalStems", json!(up))]);
    }
}
