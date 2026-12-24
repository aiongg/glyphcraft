//! Space: you hold one side of a letter. It stands between control letters, in a text of your own or at the margin of a
//! text, with real words below.
//!
//! | Module | Holds |
//! |---|---|
//! | [`paper`] | the middle: the letters, the sides one can grab, the numbers under them, the words |
//! | [`pane`] | the right pane: both sides with their number, the letters that share them, the ones that follow |
//! | [`links`] | which side follows which, and the commands that change a side with its followers |
//! | [`alike`] | letters whose side looks the same and does not follow yet |

pub mod alike;
pub mod links;
pub mod pane;
pub mod paper;

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::{Key, Response, Ui};
use glyphcraft_model::Font;
use serde_json::{Value, json};

use self::links::{Entered, Link, Links};
use super::kit::{self, Hint, number};
use super::shared::letters::Letters;
use super::shared::line::Side;
use super::shared::mine::{CHOICE, Shelf, Texts};
use super::shared::store::View;
use super::shared::words::{PICKER, Words, typed};
use super::tokens::{gap, size};
use super::{Place, PlaceCx, PlaceDef, Press};

craft::ui::words! {
    /// The words of Space.
    pub struct SpaceWords {
        /// The place's name in the bar.
        title: "glyphcraftSpace.title" = "Space";
        control: "glyphcraftSpace.control" = "Control letters";
        control_tip: "glyphcraftSpace.controlTip" = "Between control letters";
        own: "glyphcraftSpace.own" = "My text";
        own_tip: "glyphcraftSpace.ownTip" = "In a text of your own";
        margin: "glyphcraftSpace.margin" = "Margin";
        margin_tip: "glyphcraftSpace.marginTip" = "At the edge of a text";
        text: "glyphcraftSpace.text" = "Text";
        size: "glyphcraftSpace.size" = "Size of the letters";
        left: "glyphcraftSpace.left" = "Left side";
        right: "glyphcraftSpace.right" = "Right side";
        width: "glyphcraftSpace.width" = "Width";
        side_tip: "glyphcraftSpace.sideTip" = "= n";
        /// `{letter}` is the letter they follow.
        let_one: "glyphcraftSpace.letOne" = "Let {other} follow {letter}";
        let_many: "glyphcraftSpace.letMany" = "Let these {count} follow {letter}";
        family: "glyphcraftSpace.family" = "Follow this letter";
        add: "glyphcraftSpace.add" = "More letters that follow this side";
        add_field: "glyphcraftSpace.addField" = "Letters that follow";
        release: "glyphcraftSpace.release" = "No longer follow";
        space_of: "glyphcraftSpace.spaceOf" = "Space of {letter}";
        followed: "glyphcraftSpace.followed" = "Follow {letter}";
        released: "glyphcraftSpace.released" = "{letter} on its own";
        unknown: "glyphcraftSpace.unknown" = "No such letter in this font";
        loops: "glyphcraftSpace.loops" = "That letter follows this one already";
        made_of: "glyphcraftSpace.madeOf" = "{letter} takes its space from {base}";
        key_move: "glyphcraftSpace.keyMove" = "move this side";
        key_other: "glyphcraftSpace.keyOther" = "other side";
        key_next: "glyphcraftSpace.keyNext" = "next letter";
        key_follow: "glyphcraftSpace.keyFollow" = "follow a letter";
        key_clean: "glyphcraftSpace.keyClean" = "only letters";
        key_draw: "glyphcraftSpace.keyDraw" = "draw";
        key_kern: "glyphcraftSpace.keyKern" = "kern";
    }
}

pub const DEF: PlaceDef = PlaceDef {
    id: "space",
    title: |ui| Env::of(ui).words::<SpaceWords>().title.as_str().to_string(),
    key: Some(Key::S),
    group: Some("letters"),
    shows: true,
    make: || Box::new(Space::default()),
};

/// How far one press moves a side, in thousandths of the em: plain, with Shift, with Alt.
const STEPS: [f64; 3] = [1.0, 5.0, 0.5];
/// How long after the last press a run of presses is one undo step.
const RUN: f64 = 0.7;
/// The sizes of the letters, in points per em.
const SIZES: std::ops::RangeInclusive<f32> = 160.0..=1600.0;

/// The key of my text among the texts a font keeps.
const OWN: &str = "own";

/// What the letter stands in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Text {
    #[default]
    Control,
    Own,
    Margin,
}

/// A change under way: shown on the paper, not yet an undo step.
struct Change {
    glyph: Arc<str>,
    weight: usize,
    side: Side,
    /// Units added to the side so far.
    delta: f64,
    /// What followed what when it began: `delta` counts from there.
    links: Rc<Links>,
    how: How,
}

enum How {
    /// The pointer has the side.
    Drag,
    /// Arrow presses, the last one at `at` seconds.
    Presses { at: f64 },
}

/// A number on the paper one types into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Typing {
    Side(Side),
    Width,
}

/// The state of one instance of Space.
pub struct Space {
    pub text: Text,
    /// My text on this computer once I typed one, the texts the font keeps, and which letter of the one that shows is
    /// held.
    pub own: Option<String>,
    texts: Texts,
    pub at: usize,
    pub size: f32,
    pub side: Side,
    clean: bool,
    letters: Letters,
    change: Option<Change>,
    /// The pointer took a side at this place, at this many points per unit.
    drag: Option<(f32, f32)>,
    /// The number on the paper that is being typed; `true` until the field has the keyboard.
    typing: Option<(Typing, bool)>,
    /// The side whose field for more followers is open.
    adding: Option<(Side, bool)>,
    /// A side's field in the pane that wants the keyboard.
    ask: Option<Side>,
    links: Option<(Arc<Font>, Rc<Links>)>,
    alike: Alike,
    /// The list the words below come from.
    words: Words,
}

/// The letters that look like one letter on one side.
type Likes = Rc<Vec<Arc<str>>>;

/// The letters that look alike, kept while nothing but a drag happens.
#[derive(Default)]
struct Alike {
    revision: u64,
    weight: usize,
    kept: HashMap<(Arc<str>, Side), Likes>,
}

impl Default for Space {
    fn default() -> Self {
        Space {
            text: Text::Control,
            own: None,
            texts: Texts::new("space.texts", super::shared::doc::MAX_TEXT),
            at: 0,
            size: 300.0,
            side: Side::Left,
            clean: false,
            letters: Letters::default(),
            change: None,
            drag: None,
            words: Words::default(),
            typing: None,
            adding: None,
            ask: None,
            links: None,
            alike: Alike::default(),
        }
    }
}

/// `text` with `{name}` filled in.
fn fill(text: &str, name: &str, value: &str) -> String {
    text.replace(&format!("{{{name}}}"), value)
}

/// A step in units: at least one.
fn units(part: f64, em: f64) -> f64 {
    (part * em / 1000.0).round().max(1.0)
}

fn both_sides(view: &View, name: &str) -> String {
    let letter = view.get(name);
    format!("{}  {}", number(letter.left()), number(letter.right()))
}

fn side_of(letter: &super::shared::store::Drawn, side: Side) -> f64 {
    if side == Side::Left { letter.left() } else { letter.right() }
}

impl Space {
    /// My text: the font's own, else this computer's, else a word the font has.
    fn my_text(&mut self, cx: &PlaceCx<'_>) -> String {
        self.texts.get(&cx.view.doc.font, OWN).or_else(|| self.own.clone()).unwrap_or_else(|| self.words.first(cx))
    }

    fn links(&mut self, cx: &PlaceCx<'_>) -> Rc<Links> {
        let font = &cx.view.doc.font;
        match &self.links {
            Some((seen, links)) if Arc::ptr_eq(seen, font) => Rc::clone(links),
            _ => {
                let links = Rc::new(Links::read(font));
                self.links = Some((Arc::clone(font), Rc::clone(&links)));
                links
            }
        }
    }

    fn alike(&mut self, cx: &PlaceCx<'_>, links: &Links, side: Side) -> Rc<Vec<Arc<str>>> {
        let now = (cx.view.doc.revision, cx.focus.weight);
        // While a side moves its shape stays.
        if self.change.is_none() && (self.alike.revision, self.alike.weight) != now {
            self.alike = Alike { revision: now.0, weight: now.1, kept: HashMap::new() };
        }
        let name = Arc::clone(&cx.focus.glyph);
        Rc::clone(self.alike.kept.entry((Arc::clone(&name), side)).or_insert_with(|| Rc::new(alike::alike(&cx.view, links, &name, side))))
    }

    /// The change the held side is under now, begun when there is none. The first letter of `how` decides whether an
    /// earlier one goes on.
    fn move_side(&mut self, delta: f64, how: How, cx: &mut PlaceCx<'_>, words: &SpaceWords) {
        let glyph = Arc::clone(&cx.focus.glyph);
        let weight = cx.focus.weight;
        let goes_on = self
            .change
            .as_ref()
            .is_some_and(|c| c.glyph == glyph && c.weight == weight && c.side == self.side && matches!(c.how, How::Drag) == matches!(how, How::Drag));
        if !goes_on && self.change.take().is_some() {
            cx.commit();
        }
        let label = fill(words.space_of.as_str(), "letter", &cx.view.doc.show(&glyph));
        let links = match &self.change {
            Some(change) if goes_on => Rc::clone(&change.links),
            _ => self.links(cx),
        };
        let Some(at) = cx.view.weight().cloned() else { return };
        if !goes_on {
            self.texts.rest(cx);
            cx.begin(&label);
        }
        cx.preview(links::shift(&cx.view.doc.font, &links, &at, &glyph, self.side, delta, &label));
        self.change = Some(Change { glyph, weight, side: self.side, delta, links, how });
    }

    /// Makes what is under way an undo step now, so that the next pass reads the font with it.
    fn finish(&mut self, cx: &mut PlaceCx<'_>) {
        cx.commit();
        self.settle();
    }

    /// The units a press moves by.
    fn step(cx: &PlaceCx<'_>, press: Press) -> f64 {
        let [plain, shift, alt] = STEPS;
        let part = if press.mods.shift {
            shift
        } else if press.mods.alt {
            alt
        } else {
            plain
        };
        units(part, cx.view.em())
    }

    /// What was typed for a side: a number moves it, a letter is followed.
    fn enter(&mut self, side: Side, text: &str, cx: &mut PlaceCx<'_>, words: &SpaceWords) {
        self.finish(cx);
        self.side = side;
        let doc = Rc::clone(&cx.view.doc);
        let letter = |n: &str| {
            let one = n.chars().next().filter(|_| n.chars().count() == 1).and_then(|c| doc.letter(c)).cloned();
            one.or_else(|| doc.font.glyph(n).map(|g| g.name.as_str().into()))
        };
        let name = Arc::clone(&cx.focus.glyph);
        let links = self.links(cx);
        let label = fill(words.space_of.as_str(), "letter", &doc.show(&name));
        match links::read(text, side, letter) {
            None => cx.say(words.unknown.as_str()),
            Some(Entered::Value(value)) => {
                let delta = value - side_of(&cx.view.get(&name), side);
                let link = links.of(&name, side).is_some();
                let Some(weight) = cx.view.weight().cloned() else { return };
                let parts = links::shift_parts(&doc.font, &links, &weight, &name, side, delta, &label);
                if let Some(command) = parts.filter(|_| delta.abs() > 1e-6) {
                    cx.edit(command);
                } else if link {
                    // A number takes the side off what it followed.
                    let edge = (Arc::clone(&name), side);
                    let release = links::release(&doc.font, &[edge], |n, m, s| self.now(cx, n, m, s), &label);
                    let free = Links::default();
                    let mut all = release;
                    let moved = links::shift(&doc.font, &free, &weight, &name, side, delta, &label);
                    join(&mut all, &moved);
                    cx.edit(all);
                } else if delta.abs() > 1e-6 {
                    cx.edit(links::shift(&doc.font, &links, &weight, &name, side, delta, &label));
                }
            }
            Some(Entered::Follow(to, extra)) => {
                let me = (Arc::clone(&name), side);
                if to == me || links.following(&name, side).contains(&to) {
                    cx.say(words.loops.as_str());
                    return;
                }
                cx.edit(links::follow(&doc.font, &links, &[(me, extra)], &to, &label));
            }
        }
    }

    /// The room of a side at a master.
    fn now(&self, cx: &PlaceCx<'_>, name: &str, master: &str, side: Side) -> Option<f64> {
        let font = &cx.view.doc.font;
        let glyph = font.glyph(name)?;
        let layer = glyph.layer(master)?;
        glyphcraft_spacing::glyph_metric(font, glyph, layer, links::field(side)).ok().flatten()
    }

    /// Lets `names` follow the held side. A small difference goes; a large one stays as part of what they follow.
    fn follow(&mut self, names: &[Arc<str>], side: Side, cx: &mut PlaceCx<'_>, words: &SpaceWords) {
        self.finish(cx);
        let links = self.links(cx);
        let root = links.root(&cx.focus.glyph, side);
        let own = side_of(&cx.view.get(&root.0), root.1);
        let kin = links.kin(&cx.focus.glyph, side);
        let sides: Vec<_> = names
            .iter()
            .map(|n| (Arc::clone(n), side))
            .filter(|e| !kin.contains(e))
            .map(|e| {
                let off = (side_of(&cx.view.get(&e.0), side) - own).round();
                (e, if off.abs() > cx.view.em() * 0.012 { off } else { 0.0 })
            })
            .collect();
        if sides.is_empty() {
            return;
        }
        let label = fill(words.followed.as_str(), "letter", &cx.view.doc.show(&root.0));
        cx.edit(links::follow(&cx.view.doc.font, &links, &sides, &root, &label));
    }

    fn release(&mut self, edge: links::Edge, cx: &mut PlaceCx<'_>, words: &SpaceWords) {
        self.finish(cx);
        let label = fill(words.released.as_str(), "letter", &cx.view.doc.show(&edge.0));
        let font = Arc::clone(&cx.view.doc.font);
        let command = links::release(&font, &[edge], |n, m, s| self.now(cx, n, m, s), &label);
        cx.edit(command);
    }

    /// How a side reads in its field: its number, or what it follows.
    fn reads(cx: &PlaceCx<'_>, links: &Links, name: &str, side: Side) -> String {
        match links.of(name, side) {
            None => number(side_of(&cx.view.get(name), side)),
            Some(link) => formula(cx, link, side),
        }
    }
}

/// `= n + 10`, `= o right`.
fn formula(cx: &PlaceCx<'_>, link: &Link, side: Side) -> String {
    if link.scaled {
        return link.key.clone();
    }
    let mut out = format!("= {}", cx.view.doc.show(&link.to.0));
    if link.to.1 != side {
        out.push_str(if link.to.1 == Side::Left { " left" } else { " right" });
    }
    if link.extra != 0.0 {
        out.push_str(if link.extra > 0.0 { " + " } else { " \u{2212} " });
        out.push_str(&number(link.extra.abs()));
    }
    out
}

/// Adds the steps of the batch `more` to `batch`.
fn join(batch: &mut craft::ui::runtime::commands::CommandRef, more: &craft::ui::runtime::commands::CommandRef) {
    if let (Some(Value::Array(steps)), Some(Value::Array(add))) = (batch.params.get_mut("steps"), more.params.get("steps")) {
        steps.extend(add.iter().cloned());
    }
}

impl Place for Space {
    fn options(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<SpaceWords>();
        let choices = [
            (Text::Control, words.control.as_str(), words.control_tip.as_str()),
            (Text::Own, words.own.as_str(), words.own_tip.as_str()),
            (Text::Margin, words.margin.as_str(), words.margin_tip.as_str()),
        ];
        if let Some(text) = kit::segments(ui, self.text, &choices) {
            self.finish(cx);
            self.text = text;
            self.typing = None;
        }
        if self.text == Text::Own {
            let width = (ui.available_width() - 200.0 - PICKER - CHOICE).clamp(80.0, 320.0);
            let rect = egui::Rect::from_center_size(ui.max_rect().center(), egui::vec2(0.0, size::control()));
            let rect = egui::Rect::from_min_size(egui::pos2(ui.cursor().left(), rect.top()), egui::vec2(width, size::control()));
            let font = Arc::clone(&cx.view.doc.font);
            let before = self.my_text(cx);
            let mut own = before.clone();
            let field = kit::find(ui, rect, cx.slot.with("own text"), words.text.as_str(), &mut own, false);
            ui.allocate_space(egui::vec2(width, size::control()));
            if own == before {
                if !field.has_focus {
                    self.texts.rest(cx);
                }
            } else if self.texts.shelf(&font, OWN) == Shelf::Font {
                if self.change.is_some() {
                    self.finish(cx);
                }
                // The same text on this computer goes along.
                if self.own.as_ref() == Some(&before) {
                    self.own = Some(own.clone());
                }
                self.texts.typed(cx, OWN, &own, words.own.as_str());
            } else {
                self.own = Some(own.clone());
            }
            let mine = self.own.is_some();
            if let Some(own) = self.texts.choice(ui, cx, OWN, &own, mine) {
                let first = self.words.first(cx);
                self.own = Some(own).filter(|own| *own != first);
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let track = if ui.available_width() < 260.0 { 72.0 } else { 120.0 };
            kit::size_slider(ui, words.size.as_str(), &mut self.size, SIZES, track);
            ui.add_space(gap::M);
            // Beside another place there may be no room for it.
            if ui.available_width() >= PICKER {
                self.words.picker(ui, cx);
            }
        });
    }

    fn left(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let held = Arc::clone(&cx.focus.glyph);
        if let Some(name) = self.letters.show(ui, &cx.view, cx.ink, &held, Some(&both_sides)) {
            self.finish(cx);
            cx.hold(&name);
        }
    }

    fn middle(&mut self, ui: &mut Ui, canvas: &Response, cx: &mut PlaceCx<'_>) {
        let here = ui.ctx().memory(|m| m.focused()).is_none_or(|id| id == canvas.id);
        self.clean = here && cx.active && ui.input(|i| i.key_down(Key::Space)) && self.typing.is_none();
        self.paper(ui, canvas, cx);
        // A run of presses ends by itself.
        if let Some(Change { how: How::Presses { at }, .. }) = &self.change {
            let left = at + RUN - ui.input(|i| i.time);
            if left <= 0.0 {
                self.finish(cx);
            } else {
                ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(left + 0.01));
            }
        }
    }

    fn right(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        self.pane(ui, cx);
    }

    fn weight_note(&self, view: &View, cx: &PlaceCx<'_>) -> String {
        // Between two drawings the sides have fractions nobody set.
        let letter = view.get(&cx.focus.glyph);
        format!("{}  {}", number(letter.left().round()), number(letter.right().round()))
    }

    fn keys(&self, ui: &Ui, cx: &PlaceCx<'_>) -> Vec<Hint> {
        let words = Env::of(ui).words::<SpaceWords>();
        let step = |by: usize| number(STEPS.get(by).map_or(1.0, |part| units(*part, cx.view.em())));
        vec![
            Hint::new("← →", words.key_move.as_str()),
            Hint::new("Tab", words.key_other.as_str()),
            Hint::new("↑ ↓", words.key_next.as_str()),
            Hint::new("=", words.key_follow.as_str()),
            Hint::new("Shift", step(1)),
            Hint::new("Alt", step(2)),
            Hint::new("Space", words.key_clean.as_str()),
            Hint::new("D", words.key_draw.as_str()),
            Hint::new("K", words.key_kern.as_str()),
        ]
    }

    fn key(&mut self, ui: &Ui, press: Press, cx: &mut PlaceCx<'_>) -> bool {
        if press.mods.command || press.mods.ctrl {
            return false;
        }
        let words = Env::of(ui).words::<SpaceWords>();
        match press.key {
            Key::ArrowLeft | Key::ArrowRight => {
                let way = if press.key == Key::ArrowRight { 1.0 } else { -1.0 };
                let sign = if self.side == Side::Left { -1.0 } else { 1.0 };
                let run = match &self.change {
                    Some(c)
                        if matches!(c.how, How::Presses { .. })
                            && c.side == self.side
                            && c.glyph == cx.focus.glyph
                            && c.weight == cx.focus.weight =>
                    {
                        c.delta
                    }
                    _ => 0.0,
                };
                let at = cx.now();
                self.move_side(run + way * sign * Self::step(cx, press), How::Presses { at }, cx, &words);
            }
            Key::ArrowUp | Key::ArrowDown => {
                let by = if press.key == Key::ArrowDown { 1 } else { -1 };
                let order = Rc::clone(&cx.view.doc.order);
                if let Some(next) = self.letters.next(&order, &cx.focus.glyph, by) {
                    self.finish(cx);
                    cx.hold(&next);
                }
            }
            Key::Tab => {
                self.finish(cx);
                self.side = self.side.other();
            }
            Key::Equals => self.ask = Some(self.side),
            Key::Slash => self.letters.focus_find = true,
            // Held down it shows only the letters; it does nothing by itself.
            Key::Space => {}
            Key::Escape if self.change.is_some() => {
                self.change = None;
                cx.cancel();
            }
            _ => return false,
        }
        true
    }

    fn open(&mut self, at: &Value, _: &mut PlaceCx<'_>) {
        match at.get("side").and_then(Value::as_str) {
            Some("left") => self.side = Side::Left,
            Some("right") => self.side = Side::Right,
            _ => {}
        }
        self.typing = None;
    }

    fn clean(&self) -> bool {
        self.clean
    }

    fn settle(&mut self) {
        self.change = None;
        self.drag = None;
        self.texts.settle();
    }

    fn save(&self) -> Value {
        let text = match self.text {
            Text::Control => "control",
            Text::Own => "own",
            Text::Margin => "margin",
        };
        json!({ "text": text, "size": self.size, "words": self.words.choice() })
    }

    fn restore(&mut self, state: &Value) {
        self.text = match state.get("text").and_then(Value::as_str) {
            Some("own") => Text::Own,
            Some("margin") => Text::Margin,
            _ => Text::Control,
        };
        if let Some(list) = state.get("words").and_then(Value::as_str) {
            self.words.choose(list);
        }
        if let Some(size) = state.get("size").and_then(Value::as_f64).filter(|s| s.is_finite()) {
            self.size = (size as f32).clamp(*SIZES.start(), *SIZES.end());
        }
    }

    fn work(&self) -> Vec<(&'static str, Value)> {
        vec![("space.own", json!(self.own))]
    }

    fn take_work(&mut self, part: &str, value: &Value) {
        if let Some(own) = typed(Some(value)).filter(|_| part == "space.own") {
            self.own = own;
        }
    }
}

#[cfg(test)]
mod tests;
