//! The row over the strip of the axes while the masters of the held letter don't match: which styles can't be used, why, a button
//! that puts it right, one that opens Compatibility, and a small window for those who have never heard of it.
//!
//! It lies over the lowest part of the paper, so the view of the canvas does not move when it comes and goes; what
//! stands under a line there moves over it ([`super::Canvas`]). What it says comes from [`crate::places::shared::missing`].

use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Count, Env, WordSet as _, WordTemplate};
use egui::{Align, Align2, Layout, Rect, Response, Role, Sense, Stroke, Ui, WidgetInfo, pos2, vec2};
use glyphcraft_engine::interp::instance::is_drawn;
use glyphcraft_engine::interp_cache::SessionInterpExt as _;
use glyphcraft_model::Font;
use serde_json::json;

use super::Edit;
use crate::places::frame::said;
use crate::places::kit::panel::{Button, IconButton, popover};
use crate::places::kit::text::lay_in;
use crate::places::kit::way::{self, Way};
use crate::places::kit::{self, Icon, icon};
use crate::places::shared::cell;
use crate::places::shared::doc::Doc;
use crate::places::shared::missing::{Against, Cause, Kind, Told, styles_of};
use crate::places::shared::part_names::{MARKER, Part, PartWords};
use crate::places::shared::stand::Stand;
use crate::places::shared::weights::Weight;
use crate::places::tokens::{Look, bold, font, part, size};
use crate::places::{PlaceCx, weights};

/// Most styles, and most parts, that are named; of more there is the number.
const NAMED: usize = 3;
/// The least room of the cause; in less it is left out.
const LEAST: f32 = 40.0;
/// The width of the small window, the height of its pictures and the size of a letter there.
const WIDE: f32 = 320.0;
const HIGH: f32 = 84.0;
const LETTER: f32 = 44.0;
/// The letters its pictures show, the first one that matches.
const SHOWN: [&str; 6] = ["a", "n", "o", "e", "H", "O"];

craft::ui::words! {
    /// The words of the row over the axes while the masters of a glyph don't match, and of every other place that says it.
    pub struct MissingWords {
        one: template "glyphcraftMissing.one" = "{a} is unavailable";
        two: template "glyphcraftMissing.two" = "{a} and {b} are unavailable";
        three: template "glyphcraftMissing.three" = "{a}, {b} and {c} are unavailable";
        more: count "glyphcraftMissing.more" = "{n} instance is unavailable" | "{n} instances are unavailable";
        /// The styles can be calculated, but come out broken.
        bad_one: template "glyphcraftMissing.badOne" = "{a} is distorted";
        bad_two: template "glyphcraftMissing.badTwo" = "{a} and {b} are distorted";
        bad_three: template "glyphcraftMissing.badThree" = "{a}, {b} and {c} are distorted";
        bad_more: count "glyphcraftMissing.badMore" = "{n} instance is distorted" | "{n} instances are distorted";
        bad_between: "glyphcraftMissing.badBetween" = "Weights between are distorted";
        bad_style: template "glyphcraftMissing.badStyle" = "{style} is distorted: {cause}";
        /// The font has no styles between its masters.
        between: "glyphcraftMissing.between" = "Weights between can’t be calculated";
        /// Every style has a picture all the same.
        unmatched: "glyphcraftMissing.unmatched" = "Masters don’t match";
        /// One style, and why: the cause goes on in the sentence.
        style: template "glyphcraftMissing.style" = "{style} is unavailable: {cause}";
        smart: template "glyphcraftMissing.smart" = "{part} has no drawings for its properties in {master}";
        empty: template "glyphcraftMissing.empty" = "Nothing is drawn in {master} yet";
        drawn_rest: template "glyphcraftMissing.drawnRest" = "{master} is one drawing, the other masters are built from {parts}";
        drawn_one: template "glyphcraftMissing.drawnOne" = "{master} is one drawing, {other} is built from {parts}";
        made_rest: template "glyphcraftMissing.madeRest" = "{master} is built from {parts}, the other masters are one drawing";
        made_one: template "glyphcraftMissing.madeOne" = "{master} is built from {parts}, {other} is one drawing";
        parts_two: template "glyphcraftMissing.partsTwo" = "{a} and {b}";
        parts_three: template "glyphcraftMissing.partsThree" = "{a}, {b} and {c}";
        parts_more: count "glyphcraftMissing.partsMore" = "{n} part" | "{n} parts";
        /// `part` is "The accent ´ (acutecomb)" here, and `path` "The hole (path 2)".
        lacks: template "glyphcraftMissing.lacks" = "{part} is missing in {master}";
        extra: template "glyphcraftMissing.extra" = "{part} is in {master} only";
        /// `{n}` is the number in one master, `{m}` that in others.
        paths_rest: count "glyphcraftMissing.pathsRest" =
            "{master} has {n} shape (path), the other masters {m}" | "{master} has {n} shapes (paths), the other masters {m}";
        paths_one: count "glyphcraftMissing.pathsOne" = "{master} has {n} shape (path), {other} {m}" | "{master} has {n} shapes (paths), {other} {m}";
        order: template "glyphcraftMissing.order" = "The shapes (paths) have another order in {master}";
        order_than: template "glyphcraftMissing.orderThan" = "The shapes (paths) have another order in {master} than in {other}";
        nodes_rest: count "glyphcraftMissing.nodesRest" =
            "{path} has {n} node in {master}, {m} in the other masters" | "{path} has {n} nodes in {master}, {m} in the other masters";
        nodes_one: count "glyphcraftMissing.nodesOne" = "{path} has {n} node in {master}, {m} in {other}" | "{path} has {n} nodes in {master}, {m} in {other}";
        line_rest: template "glyphcraftMissing.lineRest" = "{path} has a line in {master}, the other masters have a curve";
        line_one: template "glyphcraftMissing.lineOne" = "{path} has a line in {master}, {other} has a curve";
        curve_rest: template "glyphcraftMissing.curveRest" = "{path} has a curve in {master}, the other masters have a line";
        curve_one: template "glyphcraftMissing.curveOne" = "{path} has a curve in {master}, {other} has a line";
        types: template "glyphcraftMissing.types" = "{path} has other kinds of nodes in {master}";
        types_than: template "glyphcraftMissing.typesThan" = "{path} has other kinds of nodes in {master} than in {other}";
        way: template "glyphcraftMissing.way" = "{path} runs the other way round in {master}";
        way_than: template "glyphcraftMissing.wayThan" = "{path} runs the other way round in {master} than in {other}";
        start: template "glyphcraftMissing.start" = "{path} begins at another node in {master}";
        start_than: template "glyphcraftMissing.startThan" = "{path} begins at another node in {master} than in {other}";
        differs: template "glyphcraftMissing.differs" = "{master} doesn’t match";
        differs_from: template "glyphcraftMissing.differsFrom" = "{master} and {other} don’t match";
        /// The cause lies in a glyph this one is made of.
        of_part: template "glyphcraftMissing.ofPart" = "In {glyph}: {cause}";
        repair_part: template "glyphcraftMissing.repairPart" = "{repair} in {glyph}";
        copy: template "glyphcraftMissing.copy" = "Copy from {other}";
        decompose: "glyphcraftMissing.decompose" = "Decompose in All Masters";
        /// In place of the name of a master: "Add Accent to Other Masters".
        others: "glyphcraftMissing.others" = "Other Masters";
        to_curve: "glyphcraftMissing.toCurve" = "Convert Line to Curve";
        fix_order: "glyphcraftMissing.fixOrder" = "Fix Order";
        fix_types: "glyphcraftMissing.fixTypes" = "Fix Nodes";
        fix_way: "glyphcraftMissing.fixWay" = "Fix Direction";
        fix_start: "glyphcraftMissing.fixStart" = "Fix Start Node";
        show: "glyphcraftMissing.show" = "Show";
        why: "glyphcraftMissing.why" = "Why Instances Are Unavailable";
        calculated: template "glyphcraftMissing.calculated" = "{a} and {b} are drawn. {c} is calculated from them.";
        calculated_between: template "glyphcraftMissing.calculatedBetween" = "{a} and {b} are drawn. The weights between are calculated from them.";
        same: "glyphcraftMissing.same" = "Both need the same paths, nodes and components, in the same order.";
    }
}

/// How a cause writes the characters of components.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Signs {
    /// As text.
    Written,
    /// As a marker ([`Part::marked`]), where the glyph itself is drawn.
    Marked,
}

fn begins_with_a_name(told: &Told) -> bool {
    told.cause.as_ref().is_some_and(Cause::begins_with_a_name)
}

/// `sentence` after the colon of `template`, the row `id`: with a small letter, but for the name of a master. Other
/// languages have their own rules for that, so a translated `template` is followed by the sentence as it is.
fn going_on(sentence: String, named: bool, template: &WordTemplate, id: &str) -> String {
    if MissingWords::word(id).is_none_or(|word| word.english != template.as_str()) {
        return sentence;
    }
    let mut letters = sentence.chars();
    match letters.next().filter(|_| !named) {
        Some(first) => first.to_lowercase().chain(letters).collect(),
        None => sentence,
    }
}

impl MissingWords {
    /// What can't be used, for the row and for every other place that says it.
    pub fn missing(&self, styles: &[String]) -> String {
        self.listed(styles, false)
    }

    /// What can't be used of the glyph: styles that are unavailable or distorted; empty where only a master lacks a drawing.
    pub fn styles(&self, told: &Told) -> String {
        if told.between || !told.styles.is_empty() { self.listed(&told.styles, told.distorts) } else { String::new() }
    }

    /// "Light and Medium are distorted".
    pub fn distorted(&self, styles: &[String]) -> String {
        self.listed(styles, true)
    }

    fn listed(&self, styles: &[String], distorts: bool) -> String {
        let (one, two, three, more, between) = if distorts {
            (&self.bad_one, &self.bad_two, &self.bad_three, &self.bad_more, self.bad_between.as_str())
        } else {
            (&self.one, &self.two, &self.three, &self.more, self.between.as_str())
        };
        match styles {
            [] => between.to_string(),
            all if all.len() > NAMED || all.iter().any(String::is_empty) => more.text(all.len() as u64, &all.len().to_string()),
            [a] => one.fill(&[("a", a.as_str())]),
            [a, b] => two.fill(&[("a", a.as_str()), ("b", b.as_str())]),
            [a, b, c, ..] => three.fill(&[("a", a.as_str()), ("b", b.as_str()), ("c", c.as_str())]),
        }
    }

    /// Why the masters don't match, as a sentence of its own; empty where nothing is known.
    pub fn why(&self, names: &PartWords, told: &Told, doc: &Doc) -> String {
        self.reason(names, told, doc, Signs::Written)
    }

    /// "Medium is unavailable: the accent ´ (acutecomb) is missing in ExtraBold".
    pub fn style(&self, names: &PartWords, style: &str, told: &Told, doc: &Doc) -> String {
        let (alone, with, id) = if told.distorts {
            (&self.bad_one, &self.bad_style, "glyphcraftMissing.badStyle")
        } else {
            (&self.one, &self.style, "glyphcraftMissing.style")
        };
        let cause = going_on(self.why(names, told, doc), told.about == told.glyph && begins_with_a_name(told), with, id);
        if cause.is_empty() { alone.fill(&[("a", style)]) } else { with.fill(&[("style", style), ("cause", cause.as_str())]) }
    }

    fn reason(&self, names: &PartWords, told: &Told, doc: &Doc, signs: Signs) -> String {
        let cause = told.cause.as_ref().map(|cause| self.cause(names, cause, signs)).unwrap_or_default();
        if told.about == told.glyph || cause.is_empty() {
            return cause;
        }
        let cause = going_on(cause, begins_with_a_name(told), &self.of_part, "glyphcraftMissing.ofPart");
        self.of_part.fill(&[("glyph", doc.show(&told.about).as_str()), ("cause", cause.as_str())])
    }

    /// `cause` as a sentence of its own.
    pub fn because(&self, names: &PartWords, cause: &Cause) -> String {
        self.cause(names, cause, Signs::Written)
    }

    fn cause(&self, names: &PartWords, cause: &Cause, signs: Signs) -> String {
        let called = |at: usize, part: &Part| if signs == Signs::Marked { part.marked(names, at) } else { part.text(names) };
        let (path, n, m) = (cause.outline.begin(names, cause.path), cause.count.to_string(), cause.others.to_string());
        let parts: Vec<String> = cause.parts.iter().take(NAMED).enumerate().map(|(at, part)| called(at, part)).collect();
        let parts = match parts.as_slice() {
            _ if cause.parts.len() > NAMED => self.parts_more.text(cause.parts.len() as u64, &cause.parts.len().to_string()),
            [a, b] => self.parts_two.fill(&[("a", a.as_str()), ("b", b.as_str())]),
            [a, b, c] => self.parts_three.fill(&[("a", a.as_str()), ("b", b.as_str()), ("c", c.as_str())]),
            all => all.first().cloned().unwrap_or_default(),
        };
        let smart = cause.parts.first().filter(|_| cause.kind == Kind::Smart);
        let part = cause.lacks.as_ref().or(cause.extra.as_ref()).or(smart).map(|part| part.begin(names, &called(0, part))).unwrap_or_default();
        let with = [
            ("master", cause.title.as_str()),
            ("other", cause.other.as_str()),
            ("path", path.as_str()),
            ("n", n.as_str()),
            ("m", m.as_str()),
            ("parts", parts.as_str()),
            ("part", part.as_str()),
        ];
        let (rest, either) = (cause.against == Against::Rest, cause.against == Against::Either);
        let counted = |words: &Count| WordTemplate::new(words.text(cause.count, &n)).fill(&with);
        let words = match cause.kind {
            Kind::Smart => &self.smart,
            Kind::Empty => &self.empty,
            Kind::Kinds => match (cause.made, rest) {
                (true, true) => &self.made_rest,
                (true, false) => &self.made_one,
                (false, true) => &self.drawn_rest,
                (false, false) => &self.drawn_one,
            },
            Kind::Components if cause.lacks.is_some() => &self.lacks,
            Kind::Components if cause.extra.is_some() => &self.extra,
            Kind::Paths => return counted(if rest { &self.paths_rest } else { &self.paths_one }),
            Kind::Nodes => return counted(if rest { &self.nodes_rest } else { &self.nodes_one }),
            Kind::Line if rest => &self.line_rest,
            Kind::Line => &self.line_one,
            Kind::Curve if rest => &self.curve_rest,
            Kind::Curve => &self.curve_one,
            Kind::Order if either => &self.order_than,
            Kind::Order => &self.order,
            Kind::Types if either => &self.types_than,
            Kind::Types => &self.types,
            Kind::Direction if either => &self.way_than,
            Kind::Direction => &self.way,
            Kind::Start if either => &self.start_than,
            Kind::Start => &self.start,
            Kind::Components | Kind::Other if either => &self.differs_from,
            Kind::Components | Kind::Other => &self.differs,
        };
        words.fill(&with)
    }

    /// The name of the button that repairs; `None` where somebody has to draw. It names the glyph it changes where that is
    /// not the one in hand: every glyph made of it changes too.
    pub fn repair(&self, names: &PartWords, told: &Told, doc: &Doc) -> Option<String> {
        let repair = self.repair_of(names, told.cause.as_ref()?)?;
        if told.about == told.glyph {
            return Some(repair);
        }
        Some(self.repair_part.fill(&[("repair", repair.as_str()), ("glyph", doc.show(&told.about).as_str())]))
    }

    /// What puts `cause` right is called; `None` where somebody has to draw.
    pub fn repair_of(&self, names: &PartWords, cause: &Cause) -> Option<String> {
        if cause.repair.is_empty() {
            return None;
        }
        Some(match cause.kind {
            Kind::Empty => self.copy.fill(&[("other", cause.other.as_str())]),
            Kind::Kinds => self.decompose.as_str().to_string(),
            Kind::Components => match (&cause.lacks, &cause.extra) {
                (Some(part), _) => part.add(names, &cause.title),
                (None, Some(part)) => part.add(names, if cause.against == Against::Rest { self.others.as_str() } else { &cause.other }),
                (None, None) => return None,
            },
            Kind::Line => self.to_curve.as_str().to_string(),
            Kind::Order => self.fix_order.as_str().to_string(),
            Kind::Types => self.fix_types.as_str().to_string(),
            Kind::Direction => self.fix_way.as_str().to_string(),
            Kind::Start => self.fix_start.as_str().to_string(),
            Kind::Smart | Kind::Paths | Kind::Nodes | Kind::Curve | Kind::Other => return None,
        })
    }
}

/// `response`, a letter whose masters don't match, says at the pointer which styles can't be calculated.
pub fn tell(ui: &Ui, response: Response, font: &Arc<Font>, glyph: &str) -> Response {
    if !response.hovered() {
        return response;
    }
    let words = Env::of(ui).words::<MissingWords>();
    match styles_of(ui.ctx(), font, glyph) {
        Some(styles) => response.on_hover_text(words.missing(&styles)),
        None => response.on_hover_text(words.unmatched.as_str()),
    }
}

enum Pressed {
    Repair,
    Show,
}

impl Edit {
    /// The row. `hidden` while Space shows the letters alone.
    pub(super) fn missing_row(&mut self, ui: &mut Ui, hidden: bool, cx: &mut PlaceCx<'_>) {
        let told = self.missing.follow(ui.ctx(), cx).filter(|_| !hidden);
        let covered = if told.is_some() { part::head() } else { 0.0 };
        if self.canvas.covered != covered {
            self.canvas.covered = covered;
            ui.ctx().request_repaint();
        }
        let Some(told) = told else { return };
        let (look, words, names) = (Look::of(ui), Env::of(ui).words::<MissingWords>(), Env::of(ui).words::<PartWords>());
        let paper = ui.max_rect();
        let row = Rect::from_min_max(pos2(paper.left(), (paper.bottom() - part::head()).max(paper.top())), paper.max);
        let missing = words.styles(&told);
        let cause = words.why(&names, &told, &cx.view.doc);
        let repair = words.repair(&names, &told, &cx.view.doc);

        // A press on it is not one on the canvas under it.
        self.canvas.labelled.push(row);
        said::keep_clear(ui.ctx(), row);
        let whole = [missing.as_str(), cause.as_str()].into_iter().filter(|text| !text.is_empty()).collect::<Vec<_>>().join(". ");
        let cover = ui.interact(row, cx.slot.with("missing"), Sense::click_and_drag());
        cover.widget_info(|| WidgetInfo::labeled(Role::Label, true, whole.as_str()));
        ui.painter().rect_filled(row, 0.0, look.soft);

        let mut pressed = None;
        let way = Way::of(row);
        let left = row.left() + part::SIDE + size::icon() + part::M;
        let right = kit::part(ui, row, (cx.slot, "missing row"), Layout::left_to_right(Align::Center), |ui| {
            let mut right = row.right() - part::M;
            let mut room = |wide: f32| {
                let wide = wide.min((right - left).max(0.0));
                let rect =
                    Rect::from_min_max(pos2(right - wide, row.center().y - part::slot() / 2.0), pos2(right, row.center().y + part::slot() / 2.0));
                right = rect.left() - part::M;
                way.rect(rect)
            };
            let info = IconButton::new(Icon::Info, words.why.as_str()).show(ui, room(part::slot()));
            popover(ui, &info, words.why.as_str(), WIDE, |ui| pictures(ui, &words, cx));
            let show = Button::new(words.show.as_str());
            let wide = show.width(ui);
            if show.show(ui, room(wide)).clicked() {
                pressed = Some(Pressed::Show);
            }
            if let Some(name) = &repair {
                let button = Button::new(name).main();
                let wide = button.width(ui);
                if button.show(ui, room(wide)).clicked() {
                    pressed = Some(Pressed::Repair);
                }
            }
            right
        });

        let sign = Rect::from_center_size(pos2(row.left() + part::SIDE + size::icon() / 2.0, row.center().y), vec2(size::icon(), size::icon()));
        icon::paint(ui.painter(), way.rect(sign), Icon::Warning, size::icon(), look.warn);
        // What can't be used is never cut for the cause.
        let first = lay_in(ui.painter(), &missing, bold(part::TEXT), look.text, (right - left).max(0.0));
        let mut cut = first.elided;
        let x = if missing.is_empty() { left } else { left + first.size().x + part::L };
        let at = way.rect(Align2::LEFT_CENTER.anchor_size(pos2(left, row.center().y), first.size())).min;
        ui.painter().galley(at, first, look.text);
        if !cause.is_empty() {
            let room = way.rect(Rect::from_min_max(pos2(x, row.top()), pos2(right.max(x), row.bottom())));
            let marked = words.reason(&names, &told, &cx.view.doc, Signs::Marked);
            cut |= room.width() < LEAST || write_cause(ui, room, &marked, &told, cx);
        }
        if cut {
            cover.on_hover_text(whole);
        }

        match pressed {
            Some(Pressed::Repair) => {
                // The name of the step is English.
                let label = MissingWords::english().repair(&PartWords::english(), &told, &cx.view.doc);
                if let (Some(cause), Some(label)) = (&told.cause, label) {
                    cx.edit(CommandRef::with_params("command.batch", json!({ "label": craft::i18n::strip_isolates(&label), "steps": cause.repair })));
                }
            }
            Some(Pressed::Show) => show(&told, cx),
            None => {}
        }
    }
}

/// Writes the cause `text` into `room` from where one begins to read, with the glyphs of its parts, twice as large, where it has
/// a marker ([`Part::marked`]). Gives whether it was cut.
fn write_cause(ui: &Ui, room: Rect, text: &str, told: &Told, cx: &PlaceCx<'_>) -> bool {
    let look = Look::of(ui);
    let face = || font(part::TEXT);
    let parts: Vec<&Part> = match &told.cause {
        Some(cause) if matches!(cause.kind, Kind::Kinds | Kind::Smart) => cause.parts.iter().collect(),
        Some(cause) => cause.lacks.iter().chain(&cause.extra).take(1).collect(),
        None => Vec::new(),
    };
    let of_marker = |c: char| u32::from(c).checked_sub(MARKER).and_then(|at| usize::try_from(at).ok()).and_then(|at| parts.get(at)).copied();
    // A cause without a translation stands beside its title, as other lines from the left do.
    if way::from_right() && !way::line_from_right(text) && !text.chars().any(|c| of_marker(c).is_some()) {
        return kit::write_line(ui, room.left_center(), text, face(), look.text, room.width());
    }
    let scale = 2.0 * part::TEXT / cx.view.em() as f32;
    let middle = room.center().y;
    // The pieces follow each other as the sentence is written, which without a translation is from the left.
    let way = if way::line_from_right(text) { Way::of(room) } else { Way::STILL };
    let mut x = room.left();
    let write = |x: &mut f32, text: &str| {
        let laid = lay_in(ui.painter(), text, face(), look.text, room.right() - *x);
        let at = way.rect(Align2::LEFT_CENTER.anchor_size(pos2(*x, middle), laid.size())).min;
        *x += laid.size().x;
        let cut = laid.elided;
        ui.painter().galley(at, laid, look.text);
        cut
    };
    let mut rest = text;
    while let Some((at, sign, part)) = rest.char_indices().find_map(|(at, c)| of_marker(c).map(|part| (at, c, part))) {
        let (before, after) = rest.split_at(at);
        if !before.is_empty() && write(&mut x, before) {
            return true;
        }
        rest = after.strip_prefix(sign).unwrap_or_default();
        let drawn = cx.view.get(&part.name);
        match drawn.bounds.filter(|_| cell::stands(&cx.view, &part.name)) {
            Some(bounds) => {
                let wide = bounds.width() as f32 * scale;
                if x + wide > room.right() {
                    write(&mut x, "\u{2026}");
                    return true;
                }
                let place = way.rect(Rect::from_min_max(pos2(x, room.top()), pos2(x + wide, room.bottom())));
                cell::fitted(ui.painter(), look, &cx.view, cx.ink, &part.name, (place, scale), look.text);
                x += wide;
            }
            // Not drawn at this weight: as text.
            None => {
                if write(&mut x, part.sign.as_deref().unwrap_or(&part.name)) {
                    return true;
                }
            }
        }
    }
    !rest.is_empty() && write(&mut x, rest)
}

/// Opens Compatibility with the glyph and the master the row names.
fn show(told: &Told, cx: &mut PlaceCx<'_>) {
    let mut at = json!({ "view": "masters", "glyph": &*told.about });
    let to = told.cause.as_ref().and_then(|cause| Stand::at_master(&cx.view.doc.font, &cause.master));
    if let Some(cause) = &told.cause {
        crate::places::put(&mut at, "master", cause.layer.as_str());
    }
    cx.go_at(weights::DEF.id, to, at);
}

/// Two masters and a weight between them, and what the masters need.
fn pictures(ui: &mut Ui, words: &MissingWords, cx: &mut PlaceCx<'_>) {
    let look = Look::of(ui);
    let all = std::rc::Rc::clone(&cx.view.doc.weights);
    let drawn: Vec<&Weight> = all.iter().filter(|weight| weight.drawn.is_some()).collect();
    let (Some(first), Some(last)) = (drawn.first().copied(), drawn.last().copied()) else { return };
    let between = all.iter().filter(|w| w.drawn.is_none() && w.along > first.along && w.along < last.along);
    let middle = between.min_by(|a, b| (a.along - 0.5).abs().total_cmp(&(b.along - 0.5).abs())).cloned();
    let half = || {
        let location: Vec<f64> = first.location.iter().zip(&last.location).map(|(a, b)| (a + b) / 2.0).collect();
        Weight { blend: cx.blend(&location), location, along: 0.5, ..Weight::default() }
    };
    let named = middle.is_some();
    let middle = middle.unwrap_or_else(half);
    // The glyph in hand can't be calculated: another one shows how it should be.
    let font_now = Arc::clone(&cx.view.doc.font);
    let matches = |cx: &mut PlaceCx<'_>, name: &str| {
        font_now.glyph(name).is_some_and(|g| font_now.masters.iter().all(|m| g.layer(&m.id).is_some_and(is_drawn)))
            && cx.old_window().session.glyph_compat(name).is_some_and(|compat| compat.ok)
    };
    let letter = SHOWN.into_iter().find(|name| matches(cx, name));

    let room = ui.allocate_space(vec2(ui.available_width(), HIGH)).1;
    // Light stands at the left in every language, as on the axis.
    let column = room.width() / 3.0;
    let base = room.top() + LETTER;
    for (i, weight) in [first, &middle, last].into_iter().enumerate() {
        let x = room.left() + column * (i as f32 + 0.5);
        let ink = if i == 1 { look.between } else { look.ink };
        if let Some(name) = letter {
            let shape = cx.view.letter_at(weight, name);
            let scale = LETTER / cx.view.em() as f32;
            cx.ink.letter(ui.painter(), &shape, pos2(x - shape.width as f32 * scale / 2.0, base), scale, ink);
        } else {
            // No letter of the font matches: a stem in three weights.
            let stem = Rect::from_min_max(pos2(x - 4.0 - 3.0 * i as f32, room.top() + 6.0), pos2(x + 4.0 + 3.0 * i as f32, base));
            ui.painter().rect_filled(stem, 0.0, ink);
        }
        kit::say(ui, pos2(x, room.bottom() - part::L), Align2::CENTER_CENTER, &weight.name, font(size::CAPTION), look.quiet);
    }
    for (at, by) in [(1.0, 1.0), (2.0, -1.0)] {
        let from = pos2(room.left() + column * at - by * part::M, base - LETTER * 0.3);
        ui.painter().arrow(from, vec2(by * 2.0 * part::M, 0.0), Stroke::new(1.5, look.icon));
    }
    let names = [("a", first.name.as_str()), ("b", last.name.as_str()), ("c", middle.name.as_str())];
    let told = if named { words.calculated.fill(&names) } else { words.calculated_between.fill(&names) };
    for text in [told.as_str(), words.same.as_str()] {
        ui.label(egui::RichText::new(text).font(font(size::TEXT)).color(look.text));
    }
}

#[cfg(test)]
mod tests;
