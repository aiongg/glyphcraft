//! Nothing selected: the values of the master in use (card P1, [`Thing::Master`](super::Thing::Master)): its heights with
//! their overshoots, the slant, the stems, the zones and the number values. In Edit the head is the font, with the master
//! to choose under it; on the screen Masters it is the master, with its place on the axes.
//!
//! Between two drawings the numbers are calculated and off.

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, WordSet as _};
use egui::{Rect, Sense, Ui, pos2, vec2};
use glyphcraft_engine::font_changes::FontChange;
use glyphcraft_model::{Font, Master, MetricDef, StemDef, metric};
use serde_json::{Value, json};

use super::Of;
use super::location::{self, Placed};
use crate::app::carry::{moves_rows, row_in};
use crate::places::kit::panel::{
    Choice, HeadIcon, IconButton, Kind, List, MenuRow, Number, Row, Section, Text, context_menu, follow, list, one, row, what,
};
use crate::places::kit::{Icon, Way, lay_line, number};
use crate::places::shared::scripts;
use crate::places::tokens::{Look, font, part};
use crate::places::{PlaceCx, weights};

/// The form shows. Until then the place shows what it did before.
pub const READY: bool = true;

craft::ui::words! {
    /// The words of the values of a master.
    pub struct MasterWords {
        font: "glyphcraftMasterForm.font" = "Font";
        font_info: "glyphcraftMasterForm.fontInfo" = "Font Info…";
        master: "glyphcraftMasterForm.master" = "Master";
        show_masters: "glyphcraftMasterForm.showMasters" = "Show Masters";
        location: "glyphcraftMasterForm.location" = "Location";
        heights: "glyphcraftMasterForm.heights" = "Heights";
        height: "glyphcraftMasterForm.height" = "Height";
        overshoot: "glyphcraftMasterForm.overshoot" = "Overshoot";
        /// The name of the field for the overshoot of a height.
        overshoot_of: template "glyphcraftMasterForm.overshootOf" = "{name}: overshoot";
        ascender: "glyphcraftMasterForm.ascender" = "Ascender";
        cap_height: "glyphcraftMasterForm.capHeight" = "Cap height";
        x_height: "glyphcraftMasterForm.xHeight" = "x-height";
        baseline: "glyphcraftMasterForm.baseline" = "Baseline";
        descender: "glyphcraftMasterForm.descender" = "Descender";
        italic_angle: "glyphcraftMasterForm.italicAngle" = "Italic angle";
        slant_height: "glyphcraftMasterForm.slantHeight" = "Slant height";
        mid_height: "glyphcraftMasterForm.midHeight" = "Mid height";
        body_height: "glyphcraftMasterForm.bodyHeight" = "Body height";
        add_height: "glyphcraftMasterForm.addHeight" = "Add Height";
        recalculate: "glyphcraftMasterForm.recalculate" = "Recalculate Heights";
        other: "glyphcraftMasterForm.other" = "Other…";
        edit_height: "glyphcraftMasterForm.editHeight" = "Edit Height…";
        delete_height: "glyphcraftMasterForm.deleteHeight" = "Delete Height";
        /// Heights that hold for a part of the glyphs.
        some: "glyphcraftMasterForm.some" = "Heights of some glyphs";
        zones: "glyphcraftMasterForm.zones" = "Other zones";
        numbers: "glyphcraftMasterForm.numbers" = "Number values";
        add_number: "glyphcraftMasterForm.addNumber" = "Add Number";
        delete_number: "glyphcraftMasterForm.deleteNumber" = "Delete Number";
        rename: "glyphcraftMasterForm.rename" = "Rename…";
        name: "glyphcraftMasterForm.name" = "Name";
        /// The steps in the history.
        moved: "glyphcraftMasterForm.moved" = "Move Master";
        change_height: "glyphcraftMasterForm.changeHeight" = "Change Height";
        change_stem: "glyphcraftMasterForm.changeStem" = "Change Stem";
        change_number: "glyphcraftMasterForm.changeNumber" = "Change Number";
    }
}

craft::ui::words! {
    /// The words of the stems, which a hint shows too.
    pub struct StemWords {
        stems: "glyphcraftStemForm.stems" = "Stems";
        horizontal: "glyphcraftStemForm.horizontal" = "Horizontal";
        vertical: "glyphcraftStemForm.vertical" = "Vertical";
        recalculate: "glyphcraftStemForm.recalculate" = "Recalculate Stems";
        add: "glyphcraftStemForm.add" = "Add Stem";
        delete: "glyphcraftStemForm.delete" = "Delete Stem";
        glyphs: "glyphcraftStemForm.glyphs" = "Glyphs…";
    }
}

/// The kinds of height, as the format spells them, in the order of the menu.
const KINDS: [&str; 9] = [
    metric::ASCENDER,
    metric::CAP_HEIGHT,
    metric::X_HEIGHT,
    metric::BASELINE,
    metric::DESCENDER,
    metric::ITALIC_ANGLE,
    "slant height",
    "midHeight",
    "bodyHeight",
];
/// The row of that menu for one with a name or for some glyphs.
const OTHER: &str = "other";
/// The most an overshoot takes of the em, unless it is larger already: a height typed there is a slip.
const MOST_OVER: f64 = 0.1;
const STEEPEST: f64 = 89.0;
/// The widest stem the engine takes.
const WIDEST: f64 = 16_384.0;
/// Passes a name field stays after Enter, Escape or a press elsewhere: what was typed comes a pass later.
const LINGERS: u8 = 3;

/// The two signs on the canvas that stand for a font.
const SAMPLE: [char; 2] = ['A', 'a'];
/// The size of the letter that stands for a master.
const LETTER: f32 = 22.0;

/// What a stem is called: its name, else its direction.
pub(super) fn stem_name<'a>(def: &'a StemDef, words: &'a StemWords) -> &'a str {
    match (def.name.is_empty(), def.horizontal) {
        (false, _) => &def.name,
        (true, true) => words.horizontal.as_str(),
        (true, false) => words.vertical.as_str(),
    }
}

/// Measures the stems of the master again.
pub(super) fn recalculate_stems(master: &str) -> CommandRef {
    recalculate(master, &["verticalStems", "horizontalStems"])
}

fn recalculate(master: &str, fields: &[&str]) -> CommandRef {
    CommandRef::with_params("font.recalculateMeasurements", json!({ "masters": [master], "fields": fields }))
}

fn kind_name<'a>(kind: &'a str, words: &'a MasterWords) -> &'a str {
    match kind {
        metric::ASCENDER => words.ascender.as_str(),
        metric::CAP_HEIGHT => words.cap_height.as_str(),
        metric::X_HEIGHT => words.x_height.as_str(),
        metric::DESCENDER => words.descender.as_str(),
        metric::BASELINE => words.baseline.as_str(),
        metric::ITALIC_ANGLE => words.italic_angle.as_str(),
        "slant height" => words.slant_height.as_str(),
        "midHeight" => words.mid_height.as_str(),
        "bodyHeight" => words.body_height.as_str(),
        "" => words.height.as_str(),
        other => other,
    }
}

/// The master in use, or what a weight between the drawings is made of.
struct At {
    master: Option<String>,
    blend: Vec<(String, f64)>,
}

impl At {
    /// What `value` gives for the master, or for the calculated weight.
    fn value(&self, font: &Font, value: impl Fn(&Master) -> f64) -> Option<f64> {
        if let Some(id) = &self.master {
            return font.master(id).ok().map(value);
        }
        let parts: Vec<f64> = self.blend.iter().filter_map(|(id, part)| Some(value(font.master(id).ok()?) * part)).collect();
        (!parts.is_empty()).then(|| parts.iter().sum())
    }

    /// `id` for the master, with `extra`.
    fn set(&self, id: &str, extra: Value) -> CommandRef {
        let mut params = extra;
        if let Some(params) = params.as_object_mut() {
            params.insert("masters".into(), json!(self.master.iter().collect::<Vec<_>>()));
        }
        CommandRef::with_params(id, params)
    }
}

/// What gets another name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Named {
    Stem(usize),
    Number(usize),
}

/// What the form keeps from pass to pass.
#[derive(Default)]
pub struct Form {
    /// The name that is typed, and for how many passes more its field stays once that is over.
    renames: Option<(Named, Option<u8>)>,
}

/// The room of the words before `field`, a room [`row`] gave.
fn label(ui: &Ui, field: Rect) -> Rect {
    let (left, way) = (ui.max_rect().left(), Way::of(ui.max_rect()));
    let field = way.rect(field);
    way.rect(Rect::from_min_max(pos2(left, field.top()), pos2((field.left() - part::AFTER_WORDS).max(left), field.bottom())))
}

/// Two fields in the room of one, in the order one reads.
fn halves(room: Rect) -> [Rect; 2] {
    let wide = ((room.width() - part::M) / 2.0).max(0.0);
    let first = Rect::from_min_size(room.min, vec2(wide, room.height()));
    [first, first.translate(vec2(wide + part::M, 0.0))].map(|field| Way::of(room).rect(field))
}

/// A field and the icon after it, whose place is that of the slot of two fields.
fn with_slot(room: Rect) -> (Rect, Rect) {
    let middle = pos2(room.right() + part::OUT - part::slot() / 2.0, room.center().y);
    let slot = Rect::from_center_size(middle, vec2(part::slot(), part::slot()));
    let field = Rect::from_min_max(room.min, pos2(slot.left() - part::XS, room.bottom()));
    (Way::of(room).rect(field), Way::of(room).rect(slot))
}

impl Form {
    /// The field for a new name stays on its stem or number. It goes when that one is gone.
    pub fn carry(&mut self, change: &FontChange) {
        if !moves_rows(change) {
            return;
        }
        let (before, after) = (&change.before, &change.after);
        self.renames = self.renames.and_then(|(named, passes)| {
            let named = match named {
                Named::Stem(nth) => Named::Stem(row_in(change, &before.stems, &after.stems, nth)?),
                Named::Number(nth) => Named::Number(row_in(change, &before.numbers, &after.numbers, nth)?),
            };
            Some((named, passes))
        });
    }

    pub fn show(&mut self, ui: &mut Ui, of: &mut Of<'_>, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<MasterWords>();
        let words: &MasterWords = &words;
        let doc = std::rc::Rc::clone(&cx.view.doc);
        let font: &Font = &doc.font;
        if font.masters.is_empty() {
            return;
        }
        let weight = cx.view.weight().cloned();
        let at = At { master: weight.as_ref().and_then(|w| w.drawn.clone()), blend: weight.as_ref().map(|w| w.blend.clone()).unwrap_or_default() };
        if of.canvas.is_some() {
            in_edit(ui, cx, font, &at, words);
        } else {
            let name = at.master.as_ref().and_then(|id| font.master(id).ok()).map(|m| font.master_name(m).to_string());
            let name = name.or_else(|| weight.as_ref().map(|w| w.name.clone())).unwrap_or_default();
            location(ui, cx, font, &at, &name, words);
        }
        heights(ui, cx, font, &at, words);
        self.stems(ui, cx, font, &at, words);
        zones(ui, cx, font, &at, words);
        self.numbers(ui, cx, font, &at, words);
    }

    /// A field over the whole row for the name of `one`, while it gets another; `None` while it does not. Gives the name.
    fn rename(&mut self, ui: &mut Ui, what: Named, now: &str, words: &MasterWords) -> Option<Option<String>> {
        let (_, left) = self.renames.filter(|(named, _)| *named == what)?;
        let room = one(ui);
        let entered = Text::new(words.name.as_str(), Some(now)).show(ui, room);
        let over = ui.input(|i| {
            let elsewhere = i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|at| !room.contains(at));
            elsewhere || i.key_pressed(egui::Key::Enter) || i.key_pressed(egui::Key::Escape)
        });
        let left = match left {
            Some(left) => left.checked_sub(1).map(Some),
            None => Some(over.then_some(LINGERS)),
        };
        self.renames = left.filter(|_| entered.is_none()).map(|left| (what, left));
        ui.ctx().request_repaint();
        Some(entered.map(|name| name.trim().to_string()).filter(|name| !name.is_empty() && name != now))
    }

    fn stems(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, font: &Font, at: &At, words: &MasterWords) {
        let own = Env::of(ui).words::<StemWords>();
        let own: &StemWords = &own;
        let ways = vec![MenuRow::new("horizontal", own.horizontal.as_str()), MenuRow::new("vertical", own.vertical.as_str())];
        let section = Section::new("master.stems", own.stems.as_str())
            .icon(HeadIcon::new("refresh", Icon::Refresh, own.recalculate.as_str()).off(at.master.is_none()))
            .icon(HeadIcon::new("add", Icon::Plus, own.add.as_str()).rows(ways))
            .empty(font.stems.is_empty());
        let pressed = section.show(ui, cx, |ui, cx| {
            for (nth, def) in font.stems.iter().enumerate() {
                ui.push_id(("stem", nth), |ui| self.stem(ui, cx, (nth, def), (font, at), words, own));
            }
        });
        match (pressed, &at.master) {
            (Some("refresh"), Some(master)) => cx.edit(recalculate_stems(master)),
            (Some(way @ ("horizontal" | "vertical")), _) => cx.run("font.stems.add", json!({ "orientation": way })),
            _ => {}
        }
    }

    fn stem(
        &mut self,
        ui: &mut Ui,
        cx: &mut PlaceCx<'_>,
        (nth, def): (usize, &StemDef),
        (font, at): (&Font, &At),
        words: &MasterWords,
        own: &StemWords,
    ) {
        if let Some(entered) = self.rename(ui, Named::Stem(nth), &def.name, words) {
            if let Some(name) = entered {
                cx.run("font.stems.set", json!({ "stem": nth, "name": name }));
            }
            return;
        }
        let name = stem_name(def, own);
        let room = row(ui, name);
        let rows = [
            MenuRow::new("horizontal", own.horizontal.as_str()).on(def.horizontal),
            MenuRow::new("vertical", own.vertical.as_str()).on(!def.horizontal),
            MenuRow::Line,
            MenuRow::new("rename", words.rename.as_str()),
            MenuRow::new("glyphs", own.glyphs.as_str()),
        ];
        match on_words(ui, room, name, def.filter.as_deref(), &rows) {
            Some("rename") => self.renames = Some((Named::Stem(nth), None)),
            Some("glyphs") => cx.run("dialog.open", json!({ "dialog": "fontInfo.stemScope", "params": { "stem": nth } })),
            Some(way) if (way == "horizontal") != def.horizontal => cx.run("font.stems.set", json!({ "stem": nth, "orientation": way })),
            _ => {}
        }
        let (field, slot) = with_slot(room);
        let now = at.value(font, |m| m.stem_values.get(nth).copied().unwrap_or_default());
        if let Some(turn) = Number::new(name, now).range(0.0..=WIDEST).off(at.master.is_none()).show(ui, field) {
            follow(cx, MasterWords::english().change_stem.as_str(), turn, |v| at.set("font.master.setStem", json!({ "stem": nth, "value": v })));
        }
        if IconButton::new(Icon::Trash, own.delete.as_str()).show(ui, slot).clicked() {
            cx.run("font.stems.remove", json!({ "stem": nth }));
        }
    }

    fn numbers(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, font: &Font, at: &At, words: &MasterWords) {
        let section = Section::new("master.numbers", words.numbers.as_str())
            .icon(HeadIcon::new("add", Icon::Plus, words.add_number.as_str()))
            .empty(font.numbers.is_empty());
        let pressed = section.show(ui, cx, |ui, cx| {
            for (nth, def) in font.numbers.iter().enumerate() {
                ui.push_id(("number", nth), |ui| {
                    if let Some(entered) = self.rename(ui, Named::Number(nth), &def.name, words) {
                        if let Some(name) = entered {
                            cx.run("font.numbers.rename", json!({ "number": nth, "name": name }));
                        }
                        return;
                    }
                    let room = row(ui, &def.name);
                    if on_words(ui, room, &def.name, None, &[MenuRow::new("rename", words.rename.as_str())]).is_some() {
                        self.renames = Some((Named::Number(nth), None));
                    }
                    let (field, slot) = with_slot(room);
                    let now = at.value(font, |m| m.number_values.get(nth).copied().unwrap_or_default());
                    if let Some(turn) = Number::new(&def.name, now).decimals(3).off(at.master.is_none()).show(ui, field) {
                        follow(cx, MasterWords::english().change_number.as_str(), turn, |v| {
                            at.set("font.master.setNumber", json!({ "number": nth, "value": v }))
                        });
                    }
                    if IconButton::new(Icon::Trash, words.delete_number.as_str()).show(ui, slot).clicked() {
                        cx.run("font.numbers.remove", json!({ "number": nth }));
                    }
                });
            }
        });
        if pressed.is_some() {
            cx.run("font.numbers.add", json!({}));
        }
    }
}

/// The menu of a right click on the words before `room`; `tip` is what more there is to say of them.
fn on_words(ui: &mut Ui, room: Rect, name: &str, tip: Option<&str>, rows: &[MenuRow]) -> Option<&'static str> {
    let words = label(ui, room);
    let response = ui.interact(words, ui.scope_id().with("words"), Sense::click());
    let picked = context_menu(ui, &response, name, rows);
    if let Some(tip) = tip {
        let _ = response.on_hover_text(tip);
    }
    picked
}

/// The font, and the master to choose.
fn in_edit(ui: &mut Ui, cx: &mut PlaceCx<'_>, font: &Font, at: &At, words: &MasterWords) {
    let (view, ink) = (cx.view.clone(), cx.ink);
    let paint = |ui: &Ui, rect: Rect| {
        let letters: Vec<_> = SAMPLE.iter().filter_map(|c| view.doc.letter(*c)).map(|name| view.get(name)).collect();
        let wide: f64 = letters.iter().map(|letter| letter.width).sum();
        let scale = (rect.width() / (wide as f32).max(1.0)).min(rect.height() / view.em() as f32);
        let mut x = rect.center().x - wide as f32 * scale / 2.0;
        let base = rect.center().y + view.level(metric::CAP_HEIGHT, 0.7) as f32 * scale / 2.0;
        for letter in &letters {
            ink.letter(ui.painter(), letter, pos2(x, base), scale, Look::of(ui).ink);
            x += letter.width as f32 * scale;
        }
    };
    let info = HeadIcon::new("info", Icon::Gear, words.font_info.as_str()).key("Ctrl I");
    if what(ui, Kind::Paint(&paint), &font.family_name, words.font.as_str(), vec![info]).is_some() {
        cx.run("font.info", json!({}));
    }
    Section::bare(ui, "master.which", |ui| {
        let choices: Vec<Choice<String>> = font.masters.iter().map(|m| Choice::new(m.id.clone(), font.master_name(m))).collect();
        let (field, slot) = with_slot(row(ui, words.master.as_str()));
        if let Some(id) = List::new(words.master.as_str(), at.master.as_ref(), &choices).show(ui, field) {
            cx.move_to_master(&id);
        }
        if IconButton::new(Icon::Axis, words.show_masters.as_str()).show(ui, slot).clicked() {
            cx.go(weights::DEF.id, Value::Null);
        }
    });
}

/// The master called `name`, and its place on the axes.
fn location(ui: &mut Ui, cx: &mut PlaceCx<'_>, font: &Font, at: &At, name: &str, words: &MasterWords) {
    let letter = scripts::plain_letter(&cx.view.doc).map(|n| cx.view.get(&n));
    let (ink, em) = (cx.ink, cx.view.em() as f32);
    let paint = |ui: &Ui, rect: Rect| {
        let Some(letter) = &letter else { return };
        let scale = LETTER / em;
        let origin = pos2(rect.center().x - letter.width as f32 * scale / 2.0, rect.center().y + LETTER * 0.26);
        ink.letter(ui.painter(), letter, origin, scale, Look::of(ui).ink);
    };
    let _ = what(ui, Kind::Paint(&paint), name, words.master.as_str(), Vec::new());
    Section::new("master.location", words.location.as_str()).empty(font.axes.is_empty()).show(ui, cx, |ui, cx| {
        location::head(ui, font);
        for (nth, axis) in font.axes.iter().enumerate() {
            let now = at.value(font, |m| glyphcraft_model::axes::design_value(&m.location, nth));
            let placed = Placed { at: now, common: &[], range: None, off: at.master.is_none(), bad: false };
            let (master, tag) = (json!([{ "id": at.master }]), axis.tag.as_str());
            location::axis_row(ui, cx, font, (nth, axis), &placed, MasterWords::english().moved.as_str(), |v| {
                CommandRef::with_params("font.master.set", json!({ "masters": master, "axes": { tag: v } }))
            });
        }
    });
}

/// The heights and the slant, and after them those of some glyphs.
fn heights(ui: &mut Ui, cx: &mut PlaceCx<'_>, font: &Font, at: &At, words: &MasterWords) {
    let lacks = KINDS.iter().filter(|kind| !font.metrics.iter().any(|def| def.is_plain(kind)));
    let mut rows: Vec<MenuRow> = lacks.map(|kind| MenuRow::new(kind, kind_name(kind, words))).collect();
    if !rows.is_empty() {
        rows.push(MenuRow::Line);
    }
    rows.push(MenuRow::new(OTHER, words.other.as_str()));
    let section = Section::new("master.heights", words.heights.as_str())
        .icon(HeadIcon::new("refresh", Icon::Refresh, words.recalculate.as_str()).off(at.master.is_none()))
        .icon(HeadIcon::new("add", Icon::Plus, words.add_height.as_str()).rows(rows))
        .empty(font.metrics.is_empty());
    let pressed = section.show(ui, cx, |ui, cx| {
        let [height, over] = halves(row(ui, ""));
        for (room, name) in [(height, &words.height), (over, &words.overshoot)] {
            lay_line(ui, room.left_center(), name.as_str(), self::font(part::OVER_LIST), Look::of(ui).quiet, room.width());
        }
        let plain =
            |angle: bool| font.metrics.iter().enumerate().filter(move |(_, d)| d.filter.is_none() && (d.kind == metric::ITALIC_ANGLE) == angle);
        for (nth, def) in plain(false).chain(plain(true)) {
            ui.push_id(("height", nth), |ui| height_row(ui, cx, (nth, def), (font, at), words));
        }
    });
    match (pressed, &at.master) {
        (Some("refresh"), Some(master)) => {
            let fields = ["xHeight", "capHeight", "ascender", "descender", "xOvershoot", "capOvershoot", "baselineOvershoot"];
            cx.edit(recalculate(master, &fields));
        }
        (Some(OTHER), _) => cx.run("dialog.open", json!({ "dialog": "fontInfo.addMetric", "params": {} })),
        (Some(kind), _) if KINDS.contains(&kind) => cx.run("font.metrics.add", json!({ "category": kind })),
        _ => {}
    }
    if font.metrics.iter().any(|def| def.filter.is_some()) {
        Section::new("master.some", words.some.as_str()).shut().show(ui, cx, |ui, cx| {
            for (nth, def) in font.metrics.iter().enumerate().filter(|(_, def)| def.filter.is_some()) {
                ui.push_id(("height", nth), |ui| height_row(ui, cx, (nth, def), (font, at), words));
            }
        });
    }
}

/// One height: its position and its overshoot. The baseline stays at 0, and an angle has no overshoot.
fn height_row(ui: &mut Ui, cx: &mut PlaceCx<'_>, (nth, def): (usize, &MetricDef), (font, at): (&Font, &At), words: &MasterWords) {
    let name = def.name.as_deref().filter(|name| !name.is_empty()).unwrap_or_else(|| kind_name(&def.kind, words));
    let room = row(ui, name);
    let rows = [MenuRow::new("edit", words.edit_height.as_str()), MenuRow::new("delete", words.delete_height.as_str())];
    match on_words(ui, room, name, def.filter.as_deref(), &rows) {
        Some("edit") => cx.run("dialog.open", json!({ "dialog": "fontInfo.metricEditor", "params": { "metric": nth } })),
        Some("delete") => cx.run("font.metrics.remove", json!({ "metric": nth })),
        _ => {}
    }
    let [height, over] = halves(room);
    let of = |m: &Master| m.metric_values.get(nth).copied().unwrap_or_default();
    let off = at.master.is_none();
    let set = |key: &str, v: f64| at.set("font.master.setMetric", json!({ "metric": nth, key: v }));
    let angle = def.kind == metric::ITALIC_ANGLE;
    let field = Number::new(name, at.value(font, |m| of(m).pos));
    let field = if angle { field.unit("°").range(-STEEPEST..=STEEPEST) } else { field };
    if let Some(turn) = field.off(off || def.kind == metric::BASELINE).show(ui, height) {
        follow(cx, MasterWords::english().change_height.as_str(), turn, |v| set("position", v));
    }
    if angle {
        return;
    }
    let now = at.value(font, |m| of(m).over);
    let most = (cx.view.em() * MOST_OVER).round().max(now.unwrap_or_default().abs());
    let name = words.overshoot_of.fill(&[("name", name)]);
    if let Some(turn) = Number::new(name.as_str(), now).range(-most..=most).off(off).show(ui, over) {
        follow(cx, MasterWords::english().change_height.as_str(), turn, |v| set("zone", v));
    }
}

/// The zones that belong to no height. One can only read them.
fn zones(ui: &mut Ui, cx: &mut PlaceCx<'_>, font: &Font, at: &At, words: &MasterWords) {
    let zones = at.master.as_ref().and_then(|id| font.master(id).ok()).map(|m| m.zones.as_slice()).unwrap_or_default();
    if zones.is_empty() {
        return;
    }
    Section::new("master.zones", words.zones.as_str()).count(zones.len()).shut().show(ui, cx, |ui, _| {
        list(ui, |ui| {
            for (nth, zone) in zones.iter().enumerate() {
                let size = format!("{}{}", if zone.size > 0.0 { "+" } else { "" }, number(zone.size));
                let _ = Row::new(("zone", nth), &number(zone.pos)).quiet(&size).show(ui);
            }
        });
    });
}
