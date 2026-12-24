//! The page Heights: the heights with their overshoot, the slant, the usual stems and the zones, of the held weight or of
//! every weight of the row.
//!
//! | Control | Runs |
//! |---|---|
//! | a height, an overshoot, the slant | `font.master.setMetric` |
//! | the menu on a height's name | the dialog for its kind, name and letters, `font.metrics.remove` |
//! | Add height | `font.metrics.add`, or the dialog for one with a name or for some letters |
//! | a stem's name, its width | `font.stems.set`, `font.master.setStem` |
//! | the menu on a stem's sign | `font.stems.set`, `font.master.setStem`, the dialog for its letters, `font.stems.remove` |
//! | the plus, the stems of the held letter | `font.stems.add`, `font.master.setStem` |
//! | Recalculate | `font.recalculateMeasurements` |

use std::collections::HashMap;
use std::rc::Rc;

use craft::ui::contract::{Entry, Props as _, Trigger};
use craft::ui::menu::Menu;
use craft::ui::runtime::env::Env;
use egui::{Align, Color32, Id, Rect, Role, Sense, Ui, WidgetInfo, pos2, vec2};
use glyphcraft_engine::stem_width::{self, Strokes};
use glyphcraft_model::{Font, Master, MetricDef, MetricValue, StemDef, metric};
use serde_json::{Map, Value, json};

use crate::places::kit::{self, Icon, number};
use crate::places::shared::weights::Weight;
use crate::places::tokens::{Look, bold, font, gap, size};
use crate::places::{PlaceCx, inset};

craft::ui::words! {
    /// The words of the page Heights.
    pub struct HeightsWords {
        numbers_of: "glyphcraftHeights.numbersOf" = "Numbers of";
        this_weight: "glyphcraftHeights.thisWeight" = "This weight";
        every_weight: "glyphcraftHeights.everyWeight" = "Every weight";
        /// Leads from a calculated weight to the nearest drawing.
        go_to: template "glyphcraftHeights.goTo" = "Go to {name}";
        height: "glyphcraftHeights.height" = "Height";
        overshoot: "glyphcraftHeights.overshoot" = "Overshoot";
        /// What a screen reader calls the fields and the menu of a height.
        height_of: template "glyphcraftHeights.heightOf" = "Height: {name}";
        overshoot_of: template "glyphcraftHeights.overshootOf" = "Overshoot: {name}";
        more_of: template "glyphcraftHeights.moreOf" = "More: {name}";
        ascender: "glyphcraftHeights.ascender" = "ascender";
        cap_height: "glyphcraftHeights.capHeight" = "cap height";
        slant_height: "glyphcraftHeights.slantHeight" = "slant height";
        x_height: "glyphcraftHeights.xHeight" = "x-height";
        mid_height: "glyphcraftHeights.midHeight" = "mid height";
        body_height: "glyphcraftHeights.bodyHeight" = "body height";
        descender: "glyphcraftHeights.descender" = "descender";
        baseline: "glyphcraftHeights.baseline" = "baseline";
        slant: "glyphcraftHeights.slant" = "slant";
        some_letters: "glyphcraftHeights.someLetters" = "Some letters";
        add_height: "glyphcraftHeights.addHeight" = "Add height";
        other: "glyphcraftHeights.other" = "Other…";
        edit: "glyphcraftHeights.edit" = "Edit…";
        remove: "glyphcraftHeights.remove" = "Remove";
        stems: "glyphcraftHeights.stems" = "Stems";
        stem: "glyphcraftHeights.stem" = "Stem";
        stem_name: template "glyphcraftHeights.stemName" = "Stem name: {name}";
        stem_width: template "glyphcraftHeights.stemWidth" = "Stem width: {name}";
        stem_more: template "glyphcraftHeights.stemMore" = "Stem: {name}";
        vertical: "glyphcraftHeights.vertical" = "Vertical";
        horizontal: "glyphcraftHeights.horizontal" = "Horizontal";
        letters: "glyphcraftHeights.letters" = "Letters…";
        add_stem: "glyphcraftHeights.addStem" = "Add stem";
        new_stem: "glyphcraftHeights.newStem" = "New stem";
        zones: "glyphcraftHeights.zones" = "Other zones";
        zone: "glyphcraftHeights.zone" = "Zone";
        /// Measures the heights, overshoots and stems again in the letters.
        recalculate: "glyphcraftHeights.recalculate" = "Recalculate";
        no_number: "glyphcraftHeights.noNumber" = "Not a number";
        /// Under the field of an overshoot nobody means: most likely the height was typed there.
        over_most: template "glyphcraftHeights.overMost" = "An overshoot is at most {most}";
        /// The undo step that writes the stem of each drawing.
        take_stems: "glyphcraftHeights.takeStems" = "Measured Stems";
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
/// How many passes a height that was asked for is looked for: a new one is there once its command ran.
const PASSES: u8 = 30;
/// Most letters whose stems are kept.
const MAX_KEPT: usize = 2_000;
/// The most an overshoot takes of the em.
const MOST_OVER: f64 = 0.1;
/// The least room for a name beside two fields; with less it stands above them.
const NAME: f32 = 84.0;
/// The room of the sign of a stem, and the most a held letter takes.
const SIGN: f32 = 24.0;
const LETTER: f32 = 56.0;

/// The width of the strokes of a letter: those that run up and down, and those that run left and right.
type Widths = [Option<f64>; 2];

/// What the page keeps.
#[derive(Default)]
pub struct Heights {
    /// The height whose field is to take the keyboard, and for how many passes more.
    asked: Option<(String, u8)>,
    /// The numbers are those of every weight of the row.
    every: bool,
    /// The height whose overshoot was refused, by the id of its line.
    refused: Option<Id>,
    /// The strokes of letters, by [`crate::places::shared::store::Drawn::id`].
    measured: HashMap<u64, Widths>,
}

/// What a menu on a height or a stem does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    Take,
    Turn,
    Edit,
    Remove,
}

/// The drawings the numbers are of.
struct Of {
    /// The masters a typed number goes to; none at a calculated weight.
    drawn: Vec<String>,
    /// What the held weight is made of.
    blend: Vec<(String, f64)>,
}

/// A number of one drawing or of several.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Shown {
    One(f64),
    /// The least and the most, where they differ.
    Mixed(f64, f64),
}

impl Shown {
    fn of(values: impl Iterator<Item = f64>) -> Option<Shown> {
        let (low, high) = values.fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), v| (low.min(v), high.max(v)));
        if low > high {
            None
        } else if low == high {
            Some(Shown::One(low))
        } else {
            Some(Shown::Mixed(low, high))
        }
    }

    fn text(self, unit: &str) -> String {
        match self {
            Shown::One(v) => format!("{}{unit}", number(v)),
            Shown::Mixed(low, high) => format!("{}–{}{unit}", number(low), number(high)),
        }
    }
}

impl Of {
    /// What `value` gives for the drawings, or for the calculated weight between them.
    fn show(&self, font: &Font, value: impl Fn(&Master) -> f64) -> Option<Shown> {
        if !self.drawn.is_empty() {
            return Shown::of(self.drawn.iter().filter_map(|id| font.master(id).ok()).map(value));
        }
        let parts: Vec<f64> = self.blend.iter().filter_map(|(id, part)| Some(value(font.master(id).ok()?) * part)).collect();
        (!parts.is_empty()).then(|| Shown::One(parts.iter().sum()))
    }

    fn calculated(&self) -> bool {
        self.drawn.is_empty()
    }
}

/// A place for a number: a field, or a quiet number where it cannot be changed.
struct Cell<'a> {
    rect: Rect,
    id: Id,
    name: &'a str,
    shown: Option<Shown>,
    unit: &'a str,
    fixed: bool,
    /// It is to take the keyboard.
    take: bool,
}

/// What a [`Cell`] gave.
#[derive(Default)]
struct Entered {
    number: Option<f64>,
    has_focus: bool,
}

impl Cell<'_> {
    fn show(self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &HeightsWords) -> Entered {
        let text = self.shown.map(|shown| shown.text(self.unit)).unwrap_or_default();
        if self.fixed {
            quiet(ui, self.rect, self.id, self.name, &text);
            return Entered::default();
        }
        let mixed = matches!(self.shown, Some(Shown::Mixed(..)));
        let (now, range) = if mixed { ("", text.as_str()) } else { (text.as_str(), "") };
        let typed = kit::typed_number(ui, self.rect, self.id, self.name, now, range, self.take);
        if mixed {
            // The field may be too narrow for the range.
            let response = ui.interact(self.rect, self.id.with("range"), Sense::hover());
            response.widget_info(|| WidgetInfo::labeled(Role::Label, true, range));
            response.on_hover_text(range);
        }
        let number = typed.entered.and_then(|text| {
            let number = number_in(&text);
            if number.is_none() {
                cx.say(words.no_number.as_str());
            }
            number
        });
        Entered { number, has_focus: typed.has_focus }
    }
}

/// A quiet number called `name`.
fn quiet(ui: &Ui, rect: Rect, id: Id, name: &str, text: &str) {
    let look = Look::of(ui);
    kit::lay_line(ui, pos2(rect.left() + gap::S, rect.center().y), text, font(size::TEXT), look.quiet, rect.width() - gap::S);
    let label = format!("{name}: {text}");
    ui.interact(rect, id, Sense::hover()).widget_info(|| WidgetInfo::labeled(Role::Label, true, &label));
}

/// Quiet words over the width of `rect`, whole in the tooltip.
fn caption(ui: &Ui, rect: Rect, id: Id, text: &str) {
    say_under(ui, rect, id, text, Look::of(ui).quiet);
}

/// [`caption`] in `color`.
fn say_under(ui: &Ui, rect: Rect, id: Id, text: &str, color: Color32) {
    kit::lay_line(ui, rect.left_center(), text, font(size::SMALL), color, rect.width());
    let response = ui.interact(rect, id, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
    response.on_hover_text(text);
}

/// The number somebody typed.
fn number_in(text: &str) -> Option<f64> {
    let plain = text.trim().trim_end_matches('°').trim().replace('\u{2212}', "-").replace(',', ".");
    plain.parse().ok().filter(|v: &f64| v.is_finite())
}

/// Words that open a menu of what can be done, with either button of the mouse or the keyboard.
fn named(ui: &mut Ui, rect: Rect, id: Id, words: &str, name: &str, choices: &[Entry<Act>]) -> Option<Act> {
    let look = Look::of(ui);
    let response = kit::press(ui, rect, id, name, true);
    if response.hovered() {
        ui.painter().rect_filled(rect.expand2(vec2(gap::XS, 0.0)), look.radius, look.hover);
    }
    kit::controls::focus_ring(ui, &response, rect, look);
    kit::lay_line(ui, rect.left_center(), words, font(size::TEXT), look.text, rect.width());
    kit::picked(Menu::new(name.to_string()).id_salt(id).opened_by(&response, Trigger::Press).pick(ui, choices).picked, ui)
}

/// Where the name and the two numbers of a height stand.
struct Columns {
    field: f32,
    /// The name stands above the numbers.
    stacked: bool,
}

impl Columns {
    fn of(ui: &Ui) -> Columns {
        let field = field_width(ui);
        Columns { field, stacked: ui.available_width() < NAME + 2.0 * (field + gap::XS) }
    }

    /// The two halves or columns of `row`.
    fn fields(&self, row: Rect) -> [Rect; 2] {
        let wide = if self.stacked { (row.width() - gap::XS) / 2.0 } else { self.field };
        let right = Rect::from_min_max(pos2(row.right() - wide, row.top()), row.max);
        [right.translate(vec2(-wide - gap::XS, 0.0)), right]
    }

    fn head(&self, ui: &mut Ui, words: &HeightsWords) {
        let row = ui.allocate_space(vec2(ui.available_width(), size::line(20.0))).1;
        for (rect, text) in self.fields(row).into_iter().zip([words.height.as_str(), words.overshoot.as_str()]) {
            kit::lay_line(ui, rect.left_center(), text, font(size::CAPTION), Look::of(ui).quiet, rect.width());
        }
    }

    /// Lays out a height: its name and its two numbers.
    fn row(&self, ui: &mut Ui) -> (Rect, [Rect; 2]) {
        let wide = ui.available_width();
        let above = self.stacked.then(|| ui.allocate_space(vec2(wide, size::line(24.0))).1);
        let row = ui.allocate_space(vec2(wide, size::control())).1;
        ui.add_space(gap::XS);
        let fields = self.fields(row);
        let beside = Rect::from_min_max(row.min, pos2(row.right() - 2.0 * (self.field + gap::XS), row.bottom()));
        (above.unwrap_or(beside), fields)
    }
}

/// Room for a number of four digits with its sign.
fn field_width(ui: &Ui) -> f32 {
    (kit::lay(ui.painter(), "\u{2212}1000", font(size::TEXT), Look::of(ui).text).size().x + 2.0 * gap::S + gap::XS).max(56.0)
}

/// What a kind of height is called.
fn kind_name<'a>(kind: &'a str, words: &'a HeightsWords) -> &'a str {
    match kind {
        metric::ASCENDER => words.ascender.as_str(),
        metric::CAP_HEIGHT => words.cap_height.as_str(),
        metric::X_HEIGHT => words.x_height.as_str(),
        metric::DESCENDER => words.descender.as_str(),
        metric::BASELINE => words.baseline.as_str(),
        metric::ITALIC_ANGLE => words.slant.as_str(),
        "slant height" => words.slant_height.as_str(),
        "midHeight" => words.mid_height.as_str(),
        "bodyHeight" => words.body_height.as_str(),
        "" => words.height.as_str(),
        other => other,
    }
}

fn metric_name<'a>(def: &'a MetricDef, words: &'a HeightsWords) -> &'a str {
    def.name.as_deref().filter(|name| !name.is_empty()).unwrap_or_else(|| kind_name(&def.kind, words))
}

/// The value a master has for a height; one it lacks is 0.
fn value(master: &Master, at: usize) -> MetricValue {
    master.metric_values.get(at).copied().unwrap_or_default()
}

/// The place of the height the canvas calls `name`: one for all letters before one for some.
fn place_of(font: &Font, name: &str) -> Option<usize> {
    let named = font.metrics.iter().enumerate().filter(|(_, def)| def.name.as_deref().unwrap_or(&def.kind) == name);
    named.min_by_key(|(_, def)| def.filter.is_some()).map(|(at, _)| at)
}

/// The sign of a stem: which way it is measured.
fn sign(horizontal: bool) -> &'static str {
    if horizontal { "↕" } else { "↔" }
}

/// The stem of the font a measured `width` belongs to: one that has no width yet, else the nearest of its direction.
fn stem_for(font: &Font, master: &str, horizontal: bool, width: f64) -> Option<usize> {
    let values = font.master(master).map(|m| m.stem_values.as_slice()).unwrap_or_default();
    let far = |at: usize| match values.get(at).copied().unwrap_or_default() {
        0.0 => -1.0,
        now => (now - width).abs(),
    };
    let stems = font.stems.iter().enumerate().filter(|(_, def)| def.horizontal == horizontal && def.filter.is_none());
    stems.min_by(|a, b| far(a.0).total_cmp(&far(b.0))).map(|(at, _)| at)
}

impl Heights {
    /// The field of the height `name` takes the keyboard when the page shows next.
    pub fn ask(&mut self, name: &str) {
        self.asked = Some((name.to_string(), PASSES));
    }

    pub fn show(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<HeightsWords>();
        let words: &HeightsWords = &words;
        let doc = Rc::clone(&cx.view.doc);
        let font: &Font = &doc.font;
        let asked = self.asked.as_ref().and_then(|(name, _)| place_of(font, name));
        let of = inset(ui, gap::L, |ui| {
            let of = self.head(ui, cx, words);
            let columns = Columns::of(ui);
            columns.head(ui, words);
            let plain =
                |angle: bool| font.metrics.iter().enumerate().filter(move |(_, d)| d.filter.is_none() && (d.kind == metric::ITALIC_ANGLE) == angle);
            for (at, def) in plain(false).chain(plain(true)) {
                self.metric(ui, cx, (at, def), &of, &columns, asked, words);
            }
            ui.add_space(gap::XS);
            self.add_height(ui, cx, font, words);
            of
        });
        if font.metrics.iter().any(|def| def.filter.is_some()) {
            cx.folded_section(ui, "heightsSome", words.some_letters.as_str(), |ui, cx| {
                let columns = Columns::of(ui);
                for (at, def) in font.metrics.iter().enumerate().filter(|(_, def)| def.filter.is_some()) {
                    self.metric(ui, cx, (at, def), &of, &columns, asked, words);
                }
            });
        }
        cx.section(ui, "heightsStems", words.stems.as_str(), None, false, |ui, cx| self.stems(ui, cx, font, &of, words));
        let zones = || of.drawn.iter().filter_map(|id| font.master(id).ok()).filter(|master| !master.zones.is_empty());
        if zones().next().is_some() {
            cx.folded_section(ui, "heightsZones", words.zones.as_str(), |ui, cx| {
                for (m, master) in zones().enumerate() {
                    if of.drawn.len() > 1 {
                        let row = ui.allocate_space(vec2(ui.available_width(), size::line(20.0))).1;
                        caption(ui, row, cx.slot.with(("heights zones", m)), font.master_name(master));
                    }
                    for (i, zone) in master.zones.iter().enumerate() {
                        let row = ui.allocate_space(vec2(ui.available_width(), size::line(20.0))).1;
                        let text = format!("{}  {}{}", number(zone.pos), if zone.size > 0.0 { "+" } else { "" }, number(zone.size));
                        quiet(ui, row, cx.slot.with(("heights zone", m, i)), words.zone.as_str(), &text);
                    }
                }
            });
        }
        if !of.calculated() {
            ui.add_space(gap::S);
            inset(ui, gap::S, |ui| {
                if kit::row(ui, None, words.recalculate.as_str(), "", false).clicked() {
                    cx.run("font.recalculateMeasurements", json!({ "masters": of.drawn }));
                }
            });
        }
        if let Some((name, passes)) = self.asked.take()
            && let Some(passes) = passes.checked_sub(1)
        {
            self.asked = Some((name, passes));
            ui.ctx().request_repaint();
        }
    }

    pub fn settle(&mut self) {}

    /// Whose numbers these are: the held weight or every one of the row, and from a calculated weight the way to the
    /// nearest drawing.
    fn head(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &HeightsWords) -> Of {
        let doc = Rc::clone(&cx.view.doc);
        let weight = cx.view.weight();
        let mut row: Vec<String> = Vec::new();
        for id in doc.weights.iter().filter_map(|w| w.drawn.as_ref()) {
            if !row.contains(id) {
                row.push(id.clone());
            }
        }
        let held = weight.map(|w| w.name.as_str()).filter(|name| !name.is_empty()).unwrap_or(words.this_weight.as_str());
        let look = Look::of(ui);
        if row.len() > 1 {
            let choices = [(false, held, words.this_weight.as_str()), (true, words.every_weight.as_str(), "")];
            let wide = |text: &str| kit::lay(ui.painter(), text, font(size::TEXT), look.text).size().x + 2.0 * gap::M;
            let picked = if wide(held) + wide(words.every_weight.as_str()) + 4.0 <= ui.available_width() {
                kit::segments(ui, self.every, &choices)
            } else {
                let entries = choices.map(|(every, text, _)| Entry::new(every, text.to_string()));
                kit::pick(ui, words.numbers_of.as_str(), &self.every, &entries, ui.available_width())
            };
            self.every = picked.unwrap_or(self.every);
        } else {
            let line = ui.allocate_space(vec2(ui.available_width(), size::line(20.0))).1;
            kit::lay_line(ui, line.left_center(), held, bold(size::TEXT), look.text, line.width());
        }
        ui.add_space(gap::S);
        let drawn = if self.every && row.len() > 1 { row } else { weight.and_then(|w| w.drawn.clone()).into_iter().collect() };
        let of = Of { drawn, blend: weight.map(|w| w.blend.clone()).unwrap_or_default() };
        let nearest = weight.and_then(Weight::nearest).filter(|_| of.calculated()).map(str::to_string);
        if let Some(master) = nearest.and_then(|id| doc.font.master(&id).ok()) {
            let text = words.go_to.fill(&[("name", doc.font.master_name(master))]);
            if kit::row(ui, Some(Icon::Lock), text.as_str(), "", false).clicked() {
                cx.hold_drawing(&master.id);
            }
            ui.add_space(gap::S);
        }
        of
    }

    /// One height: its name with the menu, its position and its overshoot.
    #[allow(clippy::too_many_arguments)]
    fn metric(
        &mut self,
        ui: &mut Ui,
        cx: &mut PlaceCx<'_>,
        (at, def): (usize, &MetricDef),
        of: &Of,
        columns: &Columns,
        asked: Option<usize>,
        words: &HeightsWords,
    ) {
        let doc = Rc::clone(&cx.view.doc);
        let (angle, baseline) = (def.kind == metric::ITALIC_ANGLE, def.kind == metric::BASELINE);
        let name = metric_name(def, words);
        // The number typed for one weight must not go to another.
        let id = cx.slot.with(("heights", cx.focus.weight, self.every, at));
        let (label, [position, over]) = columns.row(ui);
        let take = asked == Some(at);
        if take {
            ui.scroll_to_rect(label.union(over), Some(Align::Center));
        }
        let choices = [Entry::new(Act::Edit, words.edit.as_str().to_string()), Entry::new(Act::Remove, words.remove.as_str().to_string())];
        match named(ui, label, id.with("name"), name, words.more_of.fill(&[("name", name)]).as_str(), &choices) {
            Some(Act::Edit) => cx.run("dialog.open", json!({ "dialog": "fontInfo.metricEditor", "params": { "metric": at } })),
            Some(Act::Remove) => cx.run("font.metrics.remove", json!({ "metric": at })),
            _ => {}
        }
        let mut focused = false;
        let most = (cx.view.em() * MOST_OVER).round();
        let refused = &mut self.refused;
        let mut set = |ui: &mut Ui, cx: &mut PlaceCx<'_>, key: &str, cell: Cell<'_>| {
            let entered = cell.show(ui, cx, words);
            focused |= entered.has_focus;
            if let Some(v) = entered.number {
                let far = key == "zone" && v.abs() > most;
                *refused = far.then_some(id);
                if far {
                    return;
                }
                cx.run("font.master.setMetric", json!({ "masters": of.drawn, "metric": at, key: v }));
            }
        };
        // The baseline stays at 0, and what it can have is an overshoot.
        let cell = Cell {
            rect: position,
            id: id.with("position"),
            name: &words.height_of.fill(&[("name", name)]),
            shown: of.show(&doc.font, |m| value(m, at).pos),
            unit: if angle { "°" } else { "" },
            fixed: baseline || of.calculated(),
            take: take && !baseline,
        };
        set(ui, cx, "position", cell);
        if !angle {
            let cell = Cell {
                rect: over,
                id: id.with("overshoot"),
                name: &words.overshoot_of.fill(&[("name", name)]),
                shown: of.show(&doc.font, |m| value(m, at).over),
                unit: "",
                fixed: of.calculated(),
                take: take && baseline,
            };
            set(ui, cx, "zone", cell);
        }
        if take && focused {
            self.asked = None;
        }
        if self.refused == Some(id) {
            let line = ui.allocate_space(vec2(ui.available_width(), size::line(20.0))).1;
            let text = words.over_most.fill(&[("most", &number(most))]);
            say_under(ui, line, id.with("refused"), text.as_str(), Look::of(ui).warn);
        }
        if let Some(filter) = &def.filter {
            let line = ui.allocate_space(vec2(ui.available_width(), size::line(20.0))).1;
            caption(ui, line, id.with("letters"), filter);
        }
    }

    /// The menu with the kinds of height the font lacks.
    fn add_height(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, font: &Font, words: &HeightsWords) {
        let button = kit::button(ui, words.add_height.as_str(), true, true);
        let lacks = KINDS.iter().enumerate().filter(|(_, kind)| !font.metrics.iter().any(|def| def.is_plain(kind)));
        let mut choices: Vec<Entry<usize>> = lacks.map(|(i, kind)| Entry::new(i, kind_name(kind, words).to_string())).collect();
        if !choices.is_empty() {
            choices.push(Entry::separator());
        }
        choices.push(Entry::new(KINDS.len(), words.other.as_str().to_string()));
        let picked = kit::picked(Menu::new(words.add_height.as_str().to_string()).opened_by(&button, Trigger::Click).pick(ui, &choices).picked, ui);
        let Some(picked) = picked else { return };
        match KINDS.get(picked) {
            Some(kind) => {
                cx.run("font.metrics.add", json!({ "category": kind }));
                self.ask(kind);
            }
            None => cx.run("dialog.open", json!({ "dialog": "fontInfo.addMetric", "params": {} })),
        }
    }

    /// The usual stems, and those of the held letter.
    fn stems(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, font: &Font, of: &Of, words: &HeightsWords) {
        let measured = self.measure(cx, of);
        for (at, def) in font.stems.iter().enumerate() {
            self.stem(ui, cx, (at, def), of, &measured, words);
        }
        ui.add_space(gap::XS);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(gap::XS, gap::XS);
            let plus = kit::icon_button(ui, Icon::Plus, words.add_stem.as_str(), "", None, true);
            let choices = [(false, &words.vertical), (true, &words.horizontal)]
                .map(|(horizontal, text)| Entry::new(horizontal, format!("{} {}", sign(horizontal), text.as_str())));
            let picked = kit::picked(Menu::new(words.add_stem.as_str().to_string()).opened_by(&plus, Trigger::Click).pick(ui, &choices).picked, ui);
            if let Some(horizontal) = picked {
                cx.run("font.stems.add", json!({ "orientation": orientation(horizontal) }));
            }
            if !measured.iter().any(|(_, widths)| widths.iter().any(Option::is_some)) {
                return;
            }
            let look = Look::of(ui);
            let letter = cx.view.doc.show(&cx.focus.glyph);
            let wide = kit::lay(ui.painter(), &letter, font_of_letter(), look.ink).size().x.min(LETTER);
            let rect = ui.allocate_space(vec2(wide + gap::XS, size::control())).1;
            kit::lay_line(ui, rect.left_center(), &letter, font_of_letter(), look.ink, wide + 1.0);
            for horizontal in [false, true] {
                let widths = of_direction(&measured, horizontal);
                let Some(((master, width), shown)) = widths.first().zip(Shown::of(widths.iter().map(|(_, w)| *w))) else { continue };
                let into = stem_for(font, master, horizontal, *width);
                let goes = into.and_then(|at| font.stems.get(at)).map_or(words.new_stem.as_str(), |def| stem_name(def, words));
                let text = format!("{} {}", sign(horizontal), shown.text(""));
                if kit::button(ui, &text, false, true).on_hover_text(goes).clicked() {
                    take(cx, into, horizontal, &widths, words);
                }
            }
        });
    }

    /// One stem: its direction with the menu, its name and its width.
    fn stem(
        &mut self,
        ui: &mut Ui,
        cx: &mut PlaceCx<'_>,
        (at, def): (usize, &StemDef),
        of: &Of,
        measured: &[(String, Widths)],
        words: &HeightsWords,
    ) {
        let doc = Rc::clone(&cx.view.doc);
        let id = cx.slot.with(("heights stem", cx.focus.weight, self.every, at));
        let name = stem_name(def, words);
        let row = ui.allocate_space(vec2(ui.available_width(), size::control())).1;
        ui.add_space(gap::XS);
        let mark = Rect::from_min_size(row.min, vec2(SIGN, row.height()));
        let width = Rect::from_min_max(pos2(row.right() - field_width(ui), row.top()), row.max);
        let called = Rect::from_min_max(pos2(mark.right() + gap::XS, row.top()), pos2(width.left() - gap::XS, row.bottom()));
        let widths = of_direction(measured, def.horizontal);
        let mut choices: Vec<Entry<Act>> = Vec::new();
        if let Some(shown) = Shown::of(widths.iter().map(|(_, w)| *w)) {
            choices.push(Entry::new(Act::Take, format!("{}: {}", doc.show(&cx.focus.glyph), shown.text(""))));
        }
        let turned = if def.horizontal { &words.vertical } else { &words.horizontal };
        choices.push(Entry::new(Act::Turn, format!("{} {}", sign(!def.horizontal), turned.as_str())));
        choices.push(Entry::new(Act::Edit, words.letters.as_str().to_string()));
        choices.push(Entry::new(Act::Remove, words.remove.as_str().to_string()));
        match named(ui, mark, id.with("sign"), sign(def.horizontal), words.stem_more.fill(&[("name", name)]).as_str(), &choices) {
            Some(Act::Take) => take(cx, Some(at), def.horizontal, &widths, words),
            Some(Act::Turn) => cx.run("font.stems.set", json!({ "stem": at, "orientation": orientation(!def.horizontal) })),
            Some(Act::Edit) => cx.run("dialog.open", json!({ "dialog": "fontInfo.stemScope", "params": { "stem": at } })),
            Some(Act::Remove) => cx.run("font.stems.remove", json!({ "stem": at })),
            None => {}
        }
        let typed = kit::typed(ui, called, id.with("name"), words.stem_name.fill(&[("name", name)]).as_str(), &def.name, words.stem.as_str(), false);
        if let Some(text) = typed.entered.as_deref().map(str::trim).filter(|text| !text.is_empty() && *text != def.name) {
            cx.run("font.stems.set", json!({ "stem": at, "name": text }));
        }
        let cell = Cell {
            rect: width,
            id: id.with("width"),
            name: &words.stem_width.fill(&[("name", name)]),
            shown: of.show(&doc.font, |m| m.stem_values.get(at).copied().unwrap_or_default()),
            unit: "",
            fixed: of.calculated(),
            take: false,
        };
        if let Some(v) = cell.show(ui, cx, words).number {
            cx.run("font.master.setStem", json!({ "masters": of.drawn, "stem": at, "value": v }));
        }
        if let Some(filter) = &def.filter {
            let line = ui.allocate_space(vec2(ui.available_width(), size::line(20.0))).1;
            caption(ui, line, id.with("letters"), filter);
        }
    }

    /// How thick the held letter is in each of the drawings, in whole units.
    fn measure(&mut self, cx: &PlaceCx<'_>, of: &Of) -> Vec<(String, Widths)> {
        if self.measured.len() > MAX_KEPT {
            self.measured.clear();
        }
        let (view, em) = (&cx.view, cx.view.em());
        let mut out = Vec::new();
        for id in &of.drawn {
            let Some(weight) = view.doc.weights.iter().find(|w| w.drawn.as_ref() == Some(id)) else { continue };
            let letter = view.letter_at(weight, &cx.focus.glyph);
            let widths = self.measured.entry(letter.id).or_insert_with(|| {
                [Strokes::Upright, Strokes::Lying]
                    .map(|strokes| stem_width::width(&letter.outline, em, strokes).map(f64::round).filter(|width| *width > 0.0))
            });
            out.push((id.clone(), *widths));
        }
        out
    }
}

/// The face the held letter is named in.
fn font_of_letter() -> egui::FontId {
    font(size::TITLE)
}

fn stem_name<'a>(def: &'a StemDef, words: &'a HeightsWords) -> &'a str {
    if def.name.is_empty() { words.stem.as_str() } else { &def.name }
}

fn orientation(horizontal: bool) -> &'static str {
    if horizontal { "horizontal" } else { "vertical" }
}

/// The measured widths of one direction, by the master they were measured in.
fn of_direction(measured: &[(String, Widths)], horizontal: bool) -> Vec<(String, f64)> {
    let of = |[upright, lying]: Widths| if horizontal { lying } else { upright };
    measured.iter().filter_map(|(id, widths)| Some((id.clone(), of(*widths)?))).collect()
}

/// Gives each drawing the width measured in it, for the stem `into` or for a new one, as one undo step.
fn take(cx: &mut PlaceCx<'_>, into: Option<usize>, horizontal: bool, widths: &[(String, f64)], words: &HeightsWords) {
    let Some(at) = into else {
        let values: Map<String, Value> = widths.iter().map(|(id, width)| (id.clone(), json!(width))).collect();
        cx.run("font.stems.add", json!({ "orientation": orientation(horizontal), "values": values }));
        return;
    };
    let set = |(id, width): &(String, f64)| json!({ "masters": [id], "stem": at, "value": width });
    match widths {
        [] => {}
        [one] => cx.run("font.master.setStem", set(one)),
        many => {
            let steps: Vec<Value> = many.iter().map(|one| json!({ "command": "font.master.setStem", "params": set(one) })).collect();
            cx.run("command.batch", json!({ "label": words.take_stems.as_str(), "steps": steps }));
        }
    }
}
