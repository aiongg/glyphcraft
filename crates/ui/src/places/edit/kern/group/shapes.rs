//! Groups from Shapes (card K7): the groups the engine finds by the shapes of the sides, of which one takes what one likes.
//! It makes those of both sides at once, and shows one side at a time. Nothing changes before they are made.

use std::collections::HashSet;
use std::sync::Arc;

use craft::ui::runtime::env::{Env, WordSet as _};
use egui::{Align, Layout, Rect, ScrollArea, Ui, UiBuilder, pos2, vec2};
use serde_json::{Value, json};

use super::super::Kern;
use super::super::groups::{Families, along, from_shapes};
use super::super::reading::has_own_shape;
use super::{GroupWords, Open, Page, by_letter, count};
use crate::app::plain_text;
use crate::dialogs::windows;
use crate::places::PlaceCx;
use crate::places::glyphs::dialog;
use crate::places::kit::panel::{self, Button, DialogPress, Number, Section, Segment, Slider, Strip, StripPick, Turn};
use crate::places::kit::{self, Way, say};
use crate::places::properties::p28_groups::{ALIKE, Both, Group, group_side, picture};
use crate::places::shared::ink::Ink;
use crate::places::shared::line::Side;
use crate::places::shared::order::Entry;
use crate::places::shared::store::View;
use crate::places::tokens::{Look, font, part};

/// The tag of the reply of the engine.
pub(super) const TAG: &str = "kern.groups.shapes";
/// How deep from the outermost point the shapes are compared, in parts of the x-height: past the serifs.
pub(super) const DEPTH: f64 = glyphcraft_engine::cmd::GROUP_DEPTH_SHARE;
/// Most letters groups are made of from their shapes.
const MEASURED: usize = 2_000;
/// The least and the largest difference one can allow, in parts of the em.
const ALLOWED: [f64; 2] = [0.001, 0.03];
/// The letters groups go by, the first of them first.
const LEADS: &str = "HOAVWYTUSJZXKnovwyuaistfrgjxzc";

/// The size of the dialog inside, the width of its left part, and what stays free around it in the window.
const WIDE: f32 = 880.0;
const HIGH: f32 = 440.0;
const HOW: f32 = 232.0;
const AROUND: [f32; 2] = [48.0, 160.0];
/// The least height of a group, the widths of its first glyph and of the number of its glyphs, and the size of that glyph.
const ROW: f32 = 56.0;
const LEAD: f32 = 44.0;
const COUNT: f32 = 44.0;
const LETTER: f32 = 34.0;
/// The room down for the glyphs of a group, of which they take what they need.
const DEEP: f32 = 100_000.0;
/// Most glyphs of a group that show.
const SHOWN: usize = 1_000;

craft::ui::words! {
    /// The words of Groups from Shapes.
    pub struct ShapeGroupsWords {
        allowed: "glyphcraftShapeKernGroups.allowed" = "Allowed difference";
        only: "glyphcraftShapeKernGroups.only" = "Only glyphs without group";
        /// The check of a group.
        create: "glyphcraftShapeKernGroups.create" = "Create Group";
        create_all: count "glyphcraftShapeKernGroups.createAll" = "Create {n} Group" | "Create {n} Groups";
        none: "glyphcraftShapeKernGroups.none" = "No Similar Shapes";
    }
}

/// What the engine was asked for: the allowed difference, and whether only for glyphs without a group.
type Wanted = (f64, bool);

/// A group that is offered: the glyph it goes by, and all of its glyphs, that one first.
struct Offered {
    lead: Arc<str>,
    glyphs: Vec<Arc<str>>,
}

/// What is offered for one side of the glyphs.
#[derive(Default)]
struct Half {
    /// The letters that were compared, and those that are alike.
    compared: Vec<Arc<str>>,
    alike: Vec<Vec<Arc<str>>>,
    offered: Vec<Offered>,
    /// The groups, by the glyph they go by, and the glyphs that are left out.
    off: HashSet<Arc<str>>,
    out: HashSet<Arc<str>>,
    /// How high each group was drawn, for the width of the list.
    heights: (f32, Vec<f32>),
}

/// The state of the dialog.
pub(super) struct Shaping {
    /// The side that shows.
    side: Side,
    left: Half,
    right: Half,
    /// The allowed difference in units, as the slider shows it now, and before it was dragged.
    most: f64,
    slides: f64,
    slid: f64,
    accents: bool,
    only: bool,
    families: Families,
    /// What the last answer is for, or the one that is still to come.
    asked: Option<Wanted>,
    waits: bool,
    refused: Option<String>,
}

/// Groups from Shapes was asked for.
pub(in super::super) fn ask(kern: &mut Kern, cx: &mut PlaceCx<'_>) {
    kern.finish(cx);
    let most = usual(&cx.view);
    let mut shaping = Box::new(Shaping {
        side: kern.group.side,
        left: Half::default(),
        right: Half::default(),
        most,
        slides: most,
        slid: most,
        accents: true,
        only: false,
        families: Families::read(&cx.view.doc),
        asked: None,
        waits: false,
        refused: None,
    });
    shaping.look_up(cx);
    kern.group.dialog = Some(Open::Shapes(shaping));
}

/// The allowed difference by default, in units.
fn usual(view: &View) -> f64 {
    let most = view.em() * ALIKE;
    (most / step(view)).round() * step(view)
}

fn step(view: &View) -> f64 {
    if view.em() >= 500.0 { 1.0 } else { 0.1 }
}

/// Whether the glyph `name` has no group on `side`.
fn is_free(view: &View, side: Side, name: &str) -> bool {
    view.doc.font.glyph(name).is_some_and(|glyph| group_side(side).of(&glyph.kern_groups).is_none())
}

impl Shaping {
    /// Asks the engine which sides are alike, once for every change of what is wanted. While it works the last one counts.
    fn look_up(&mut self, cx: &mut PlaceCx<'_>) {
        let wanted = (self.most, self.only);
        if self.waits || self.asked == Some(wanted) {
            return;
        }
        self.asked = Some(wanted);
        let (view, only) = (cx.view.clone(), self.only);
        let free = |side: Side, name: &str| !only || is_free(&view, side, name);
        let takes_part = |entry: &&Entry| has_own_shape(&view.doc, entry) && (free(Side::Left, &entry.name) || free(Side::Right, &entry.name));
        let letters: Vec<Arc<str>> = view.doc.order.entries.iter().filter(takes_part).map(|entry| Arc::clone(&entry.name)).take(MEASURED).collect();
        for (side, half) in [(Side::Left, &mut self.left), (Side::Right, &mut self.right)] {
            half.compared = letters.iter().filter(|name| free(side, name)).cloned().collect();
        }
        if letters.is_empty() {
            self.left.alike.clear();
            self.right.alike.clear();
            self.offer(&view);
            return;
        }
        let glyphs: Vec<&str> = letters.iter().map(|name| &**name).collect();
        let params = json!({
            "side": "both", "maxDifference": self.most, "glyphs": glyphs, "replaceExisting": !only, "apply": false,
        });
        cx.ask(TAG, "kerning.buildGroups", params);
        self.waits = true;
    }

    pub(super) fn answered(&mut self, out: &Result<Value, String>, view: &View) {
        self.waits = false;
        self.refused = out.as_ref().err().cloned();
        let glyphs = |group: &Value| -> Vec<Arc<str>> {
            let names = group.get("glyphs").and_then(Value::as_array).into_iter().flatten();
            names.filter_map(Value::as_str).map(Arc::from).collect()
        };
        for (side, half) in [(Side::Left, &mut self.left), (Side::Right, &mut self.right)] {
            let list = out.as_ref().ok().and_then(|reply| reply.get("groups")?.get(group_side(side).name())?.as_array());
            half.alike = list.into_iter().flatten().map(glyphs).collect();
        }
        self.offer(view);
    }

    fn offer(&mut self, view: &View) {
        let along = self.accents.then_some(&self.families);
        self.left.offer(view, Side::Left, along, self.only);
        self.right.offer(view, Side::Right, along, self.only);
    }

    /// What is offered for the side that shows.
    fn shown(&self) -> &Half {
        match self.side {
            Side::Left => &self.left,
            Side::Right => &self.right,
        }
    }

    fn shown_mut(&mut self) -> &mut Half {
        match self.side {
            Side::Left => &mut self.left,
            Side::Right => &mut self.right,
        }
    }
}

impl Half {
    /// Works out the groups that are offered: the letters that are alike, and a letter that is like no other one for its
    /// accented forms. Those are in `families`, `None` when they do not go along. With `only` they are the ones without a
    /// group.
    fn offer(&mut self, view: &View, side: Side, families: Option<&Families>, only: bool) {
        let order = &view.doc.order;
        let of = group_side(side);
        let place = |name: &Arc<str>| {
            let c = order.entry(name).and_then(|entry| entry.code).and_then(char::from_u32);
            let leads = c.and_then(|c| LEADS.chars().position(|lead| lead == c)).unwrap_or(usize::MAX);
            (leads, order.at.get(name).copied().unwrap_or(usize::MAX))
        };
        let grouped: HashSet<Arc<str>> = self.alike.iter().flatten().cloned().collect();
        let alone = self.compared.iter().filter(|name| !grouped.contains(*name)).map(|name| vec![Arc::clone(name)]);
        // A form that is a letter of its own goes with those it is like.
        let mut seen: HashSet<Arc<str>> = self.compared.iter().cloned().collect();
        let mut offered = Vec::new();
        for letters in self.alike.iter().cloned().chain(alone) {
            let Some(lead) = letters.iter().min_by_key(|name| place(name)).cloned() else { continue };
            let mut glyphs = letters;
            if let Some(families) = families {
                let forms = along(view, families, of, &glyphs);
                glyphs.extend(forms.into_iter().filter(|form| (!only || is_free(view, side, form)) && seen.insert(Arc::clone(form))));
            }
            if glyphs.len() < 2 {
                continue;
            }
            // The one a group goes by is the first of its members.
            glyphs.sort_by_key(|name| *name != lead);
            let glyphs = by_letter(view, &Group { name: String::new(), members: glyphs });
            offered.push(Offered { lead, glyphs });
        }
        offered.sort_by_cached_key(|one| place(&one.lead));
        self.offered = offered;
        self.heights.1.clear();
    }

    /// How many of `glyphs` are taken.
    fn taken(&self, glyphs: &[Arc<str>]) -> usize {
        glyphs.iter().filter(|name| !self.out.contains(*name)).count()
    }

    /// The groups that are to be made.
    fn chosen(&self) -> Vec<Vec<Arc<str>>> {
        let on = self.offered.iter().filter(|one| !self.off.contains(&one.lead));
        let taken = on.map(|one| one.glyphs.iter().filter(|name| !self.out.contains(*name)).cloned().collect::<Vec<_>>());
        taken.filter(|glyphs| !glyphs.is_empty()).collect()
    }
}

/// What the hand did in a pass.
#[derive(Default)]
struct Done {
    side: Option<Side>,
    most: Option<Turn<f64>>,
    accents: Option<bool>,
    only: Option<bool>,
    group: Option<Arc<str>>,
    glyph: Option<Arc<str>>,
    heights: (f32, Vec<f32>),
    press: Option<DialogPress>,
}

/// Shows the dialog. `None` once it is closed.
pub(super) fn show(page: &mut Page, ui: &mut Ui, mut state: Box<Shaping>, cx: &mut PlaceCx<'_>, words: &GroupWords) -> Option<Box<Shaping>> {
    state.look_up(cx);
    let own = Env::of(ui).words::<ShapeGroupsWords>();
    let (view, ink, all) = (cx.view.clone(), cx.ink, page.groups.all(cx));
    let chosen = [(Side::Left, state.left.chosen()), (Side::Right, state.right.chosen())];
    let groups: usize = chosen.iter().map(|(_, sets)| sets.len()).sum();
    // A glyph that goes into a group on both sides counts once.
    let glyphs = chosen.iter().flat_map(|(_, sets)| sets).flatten().collect::<HashSet<_>>().len();
    let t = &cx.app.tongue;
    let main = own.create_all.text(groups as u64, &t.count(groups));
    let beside = match state.refused.as_deref() {
        Some(why) => plain_text::refusal(t, why, Some(&view.doc.font)),
        None => count(t, words, glyphs),
    };
    let off = groups == 0 || state.waits;
    let window = ui.ctx().content_rect().size() - vec2(AROUND[0], AROUND[1]);
    let (wide, most_high) = (WIDE.min(window.x).max(part::LEAST), HIGH.min(window.y).max(HIGH / 2.0));
    let (done, closed) = dialog::show(ui, "kern.groups.shapes", words.shaped.as_str(), wide, |ui| {
        let mut done = Done::default();
        let high = if windows::is_apart(ui) { HIGH } else { most_high };
        let high = panel::dialog_room(ui).map_or(high, |room| high.min(room));
        let whole = ui.allocate_space(vec2(ui.available_width(), high)).1;
        let look = Look::of(ui);
        ui.painter().hline(whole.x_range(), whole.top() + 0.5, look.rule());
        let over = Rect::from_min_max(whole.min + vec2(0.0, 1.0), whole.max);
        let how = Rect::from_min_max(over.min, pos2(over.left() + HOW.min(over.width() / 2.0), over.bottom()));
        let list = Rect::from_min_max(pos2(how.right() + 1.0, over.top()), over.max);
        let way = Way::of(whole);
        ui.painter().vline(way.x(how.right() + 0.5), over.y_range(), look.rule());
        let [how, list] = [how, list].map(|at| way.rect(at));
        ui.painter().rect_filled(list, 0.0, look.paper);
        kit::part(ui, how, "shapes how", Layout::top_down(Align::Min), |ui| state.how(ui, &view, words, &own, &mut done));
        kit::part(ui, list, "shapes list", Layout::top_down(Align::Min), |ui| state.list(ui, (&view, ink), &all, (words, &own), &mut done));
        let foot = ui.cursor().top();
        done.press = panel::dialog_foot(ui, None, Button::new(words.cancel.as_str()), Button::new(&main).off(off));
        dialog::beside_buttons(ui, foot, &beside);
        done
    });
    let done = done.unwrap_or_default();
    if closed || done.press == Some(DialogPress::Cancel) {
        return None;
    }
    if done.press == Some(DialogPress::Main) && !off {
        page.side = state.side;
        let shown = chosen.iter().find(|(side, _)| *side == state.side);
        if let Some(first) = shown.and_then(|(_, sets)| sets.first()?.first()) {
            page.want_after(first, cx);
        }
        let sides = chosen.each_ref().map(|(side, sets)| (group_side(*side), sets.as_slice()));
        if let Some(change) = from_shapes(&view, &sides, GroupWords::english().shaped.as_str()) {
            change.make(cx);
        }
        return None;
    }
    state.take(done, &view);
    Some(state)
}

impl Shaping {
    /// Changes what the hand changed.
    fn take(&mut self, done: Done, view: &View) {
        let half = self.shown_mut();
        half.heights = done.heights;
        if let Some(lead) = done.group {
            toggle(&mut half.off, lead);
        }
        if let Some(glyph) = done.glyph {
            toggle(&mut half.out, glyph);
        }
        self.side = done.side.unwrap_or(self.side);
        let before = self.most;
        match done.most {
            Some(Turn::Begin) => self.slid = self.slides,
            Some(Turn::Back) => self.slides = self.slid,
            Some(Turn::To(most)) => self.slides = most,
            Some(Turn::Done(most) | Turn::Put(most)) => (self.slides, self.most) = (most, most),
            None => {}
        }
        if before != self.most {
            for half in [&mut self.left, &mut self.right] {
                half.off.clear();
                half.out.clear();
            }
        }
        self.only = done.only.unwrap_or(self.only);
        if let Some(accents) = done.accents {
            self.accents = accents;
            self.offer(view);
        }
    }

    /// The left part: the side, the allowed difference and which glyphs take part.
    fn how(&self, ui: &mut Ui, view: &View, words: &GroupWords, own: &ShapeGroupsWords, done: &mut Done) {
        ui.add_space(part::M);
        Section::bare(ui, "kern.groups.how", |ui| {
            let rect = panel::one(ui);
            let sides = [Segment::words(Side::Left, words.left_side.as_str()), Segment::words(Side::Right, words.right_side.as_str())];
            done.side = kit::way::as_it_is(|| panel::segments(ui, rect, Some(self.side), &sides));
            panel::over_list(ui, own.allowed.as_str(), "");
            let [least, largest] = ALLOWED.map(|share| (share * view.em() / step(view)).round() * step(view));
            let number = Number::new(own.allowed.as_str(), Some(self.slides)).range(least..=largest).step(step(view)).decimals(1);
            done.most = Slider::new(number).usual(usual(view), words.reset.as_str()).show(ui);
            done.accents = panel::switch(ui, words.with_accents.as_str(), Some(self.accents), false);
            done.only = panel::switch(ui, own.only.as_str(), Some(self.only), false);
        });
    }

    /// The groups that are offered.
    fn list(&self, ui: &mut Ui, (view, ink): (&View, &Ink), all: &Both, (words, own): (&GroupWords, &ShapeGroupsWords), done: &mut Done) {
        let (look, half) = (Look::of(ui), self.shown());
        if half.offered.is_empty() {
            if !self.waits {
                let at = ui.max_rect().min + vec2(part::DIALOG_SIDE, part::DIALOG_SIDE);
                let way = Way::of(ui.max_rect());
                say(ui, way.pos(at), way.anchor(egui::Align2::LEFT_TOP), own.none.as_str(), font(part::TEXT), look.quiet);
            }
            return;
        }
        let there = all.of(self.side);
        let told = |name: &str| match there.of(name).and_then(|nth| there.groups.get(nth)) {
            Some(group) => format!("{name}, {}", super::super::fill(words.in_group.as_str(), "group", &group.name)),
            None => name.to_string(),
        };
        let out = |name: &str| half.out.contains(name);
        kit::bare_scroll(ui);
        let scroll = ScrollArea::vertical().id_salt(("shapes", self.side == Side::Left)).auto_shrink([false, false]);
        done.heights = scroll
            .show_viewport(ui, |ui, seen| {
                let room = ui.max_rect();
                let known = if (half.heights.0 - room.width()).abs() < 0.5 { half.heights.1.as_slice() } else { &[] };
                let mut heights = Vec::with_capacity(half.offered.len());
                let mut top = 0.0;
                for (nth, one) in half.offered.iter().enumerate() {
                    let known = known.get(nth).copied();
                    if let Some(high) = known.filter(|high| top + high < seen.top() || top > seen.bottom()) {
                        heights.push(high);
                        top += high;
                        continue;
                    }
                    let row = Rect::from_min_size(room.min + vec2(0.0, top), vec2(room.width(), known.unwrap_or(ROW)));
                    let on = !half.off.contains(&one.lead);
                    let (way, left) = (Way::of(row), row.left() + part::DIALOG_SIDE);
                    let check = Rect::from_min_size(pos2(left, row.center().y - part::check() / 2.0), vec2(part::check(), part::check()));
                    let check = way.rect(check);
                    if ui.push_id(("group", &one.lead), |ui| panel::check_at(ui, check, own.create.as_str(), Some(on), false)).inner.is_some() {
                        done.group = Some(Arc::clone(&one.lead));
                    }
                    let lead = Rect::from_min_size(pos2(left + part::check() + part::M, row.top()), vec2(LEAD, row.height()));
                    picture(ui, view, ink, &one.lead, (way.rect(lead), LETTER));

                    let from = pos2(lead.right() + part::L, row.top() + part::S);
                    let strip = vec2((row.right() - COUNT - part::L - from.x).max(2.0 * part::STRIP_LEAST), DEEP);
                    let strip = Rect::from_min_size(from, strip);
                    let down = kit::way::layout(Layout::top_down(Align::Min));
                    let builder = UiBuilder::new().max_rect(way.rect(strip)).layout(down).id_salt(("glyphs", &one.lead));
                    let mut child = ui.new_child(builder);
                    if !on {
                        child.multiply_opacity(part::OFF);
                    }
                    let pick = Strip::new("offered", &one.glyphs).wrap().most(SHOWN).out(&out).told(&told).show(&mut child, view, ink);
                    if let Some(StripPick::Glyph(name)) = pick.filter(|_| on) {
                        done.glyph = Some(name);
                    }
                    let high = (child.min_rect().height() + 2.0 * part::S).max(ROW);
                    let end = way.pos(pos2(row.right() - part::L, row.center().y));
                    say(ui, end, way.anchor(egui::Align2::RIGHT_CENTER), &half.taken(&one.glyphs).to_string(), font(part::TEXT), look.quiet);
                    ui.painter().hline(room.x_range(), room.top() + top + high - 0.5, look.rule());
                    if known.is_none_or(|known| (known - high).abs() > 0.5) {
                        ui.ctx().request_repaint();
                    }
                    heights.push(high);
                    top += high;
                }
                ui.allocate_space(vec2(room.width(), top));
                (room.width(), heights)
            })
            .inner;
    }
}

fn toggle(set: &mut HashSet<Arc<str>>, name: Arc<str>) {
    if !set.remove(&name) {
        set.insert(name);
    }
}
