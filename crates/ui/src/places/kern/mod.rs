//! Kern: you hold the gap between two letters. The pair stands between control letters or in a text of your own, with
//! the letters that share its value behind it and real words below.
//!
//! | Module | Holds |
//! |---|---|
//! | [`paper`] | the middle: the pair, its gap with the value, the words, every pair of both groups as a sheet |
//! | [`list`] | the left pane: which pairs, their order, how many one has looked at, the pairs |
//! | [`pane`] | the right pane: the closest and the farthest pair, who shares the value, the pairs with one of their own |
//! | [`values`] | what a pair's value is and the commands that change it |
//! | [`pairs`] | the lists of pairs |
//! | [`near`] | how near two letters come |
//! | [`seen`] | the marks of the pairs one looked at |
//! | [`words`] | words that hold a pair |
//! | [`reading`] | letters read from right to left: their order, forms, control letters and common pairs |
//! | [`groups`] | joining and leaving a group with every pair kept |
//! | [`group_page`] | the groups of the font as pictures, and the letters one picks to put together |
//!
//! A pair of letters read from right to left has its first letter at the right. In both directions the first letter
//! stands still and the second goes where the arrow or the pointer goes.

pub mod group_page;
pub mod groups;
pub mod list;
pub mod near;
pub mod pairs;
pub mod pane;
pub mod paper;
pub mod reading;
pub mod seen;
pub mod values;
pub mod words;

use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::{Key, Response, Ui};
use glyphcraft_engine::DocState;
use glyphcraft_model::Font;
use serde_json::{Value, json};

use self::group_page::GroupPage;
use self::near::{Kin, Near};
use self::pairs::Pairs;
use self::reading::{Reading, reads, to_left};
use self::seen::Seen;
use self::values::{Alone, Held, Pair};
use self::words::Found;
use super::kit::{self, Hint, Icon, number};
use super::shared::line::Side;
use super::shared::order::{Flow, Order};
use super::shared::pan::{self, Move, Pan, Sizes};
use super::shared::scripts::beside;
use super::shared::store::View;
use super::shared::words::PICKER;
use super::{Place, PlaceCx, PlaceDef, Press};

craft::ui::words! {
    /// The words of Kern.
    pub struct KernWords {
        /// The place's name in the bar.
        title: "glyphcraftKern.title" = "Kern";
        by_pair: "glyphcraftKern.byPair" = "Pairs";
        by_pair_tip: "glyphcraftKern.byPairTip" = "Pair by pair";
        own: "glyphcraftKern.own" = "My text";
        own_tip: "glyphcraftKern.ownTip" = "The gaps of a text of your own";
        by_group: "glyphcraftKern.byGroup" = "Groups";
        by_group_tip: "glyphcraftKern.byGroupTip" = "Which letters share their kerning";
        text: "glyphcraftKern.text" = "Text";
        size: "glyphcraftKern.size" = "Size of the letters";
        share: "glyphcraftKern.share" = "Show the letters that share this kerning";
        sheet: "glyphcraftKern.sheet" = "All pairs that share this kerning";
        swap: "glyphcraftKern.swap" = "The other way round";
        find: "glyphcraftKern.find" = "Type a pair or more";
        which: "glyphcraftKern.which" = "Which pairs";
        common: "glyphcraftKern.common" = "Common pairs";
        common_hebrew: "glyphcraftKern.commonHebrew" = "Common Hebrew pairs";
        common_arabic: "glyphcraftKern.commonArabic" = "Common Arabic pairs";
        all: "glyphcraftKern.all" = "Every pair in the font";
        looked: "glyphcraftKern.looked" = "{seen} of {count} looked at";
        more: "glyphcraftKern.more" = "Order, and this list";
        sort_list: "glyphcraftKern.sortList" = "In the order of the list";
        sort_unseen: "glyphcraftKern.sortUnseen" = "Not looked at yet";
        sort_tight: "glyphcraftKern.sortTight" = "Closest first";
        sort_uneven: "glyphcraftKern.sortUneven" = "Uneven across weights";
        first_values: "glyphcraftKern.firstValues" = "First values where there are none";
        auto: "glyphcraftKern.auto" = "Automatic kerning…";
        distance: "glyphcraftKern.distance" = "Kern to a distance…";
        remove: "glyphcraftKern.remove" = "Remove kerning…";
        /// `{count}` pairs got a value.
        valued: "glyphcraftKern.valued" = "First values for {count} pairs. Undo takes them back.";
        valued_none: "glyphcraftKern.valuedNone" = "Every pair of this list has its value";
        valued_not: "glyphcraftKern.valuedNot" = "There are no first values yet for letters read from right to left";
        no_pairs: "glyphcraftKern.noPairs" = "No pairs here";
        no_pairs_text: "glyphcraftKern.noPairsText" = "Type two letters above to kern them.";
        value: "glyphcraftKern.value" = "Kerning";
        /// `{pair}` is the pair, such as Vo.
        kern_of: "glyphcraftKern.kernOf" = "Kern {pair}";
        touch: "glyphcraftKern.touch" = "They touch";
        closest: "glyphcraftKern.closest" = "Closest";
        farthest: "glyphcraftKern.farthest" = "Farthest";
        apart: "glyphcraftKern.apart" = "{units} apart";
        touching: "glyphcraftKern.touching" = "touch";
        applies: "glyphcraftKern.applies" = "This kerning applies to";
        only: "glyphcraftKern.only" = "Only {letter}";
        only_tip: "glyphcraftKern.onlyTip" = "Kern only this letter, without the others";
        back: "glyphcraftKern.back" = "{letter} kerns with its group";
        alone: "glyphcraftKern.alone" = "only this one";
        own_values: "glyphcraftKern.ownValues" = "With a value of their own";
        /// `{count}` more letters share it.
        and_more: "glyphcraftKern.andMore" = "+{count}";
        sheet_title: "glyphcraftKern.sheetTitle" = "{count} pairs share this kerning";
        sheet_text: "glyphcraftKern.sheetText" = "Closest first. Red: they touch. A number: the pair has its own value.";
        right_sides: "glyphcraftKern.rightSides" = "Right sides";
        right_sides_tip: "glyphcraftKern.rightSidesTip" = "Groups for the letter at the left of a gap";
        left_sides: "glyphcraftKern.leftSides" = "Left sides";
        left_sides_tip: "glyphcraftKern.leftSidesTip" = "Groups for the letter at the right of a gap";
        /// `{letter}` is a letter of the pair.
        open_group: "glyphcraftKern.openGroup" = "Group of {letter}…";
        /// The undo step.
        groups: "glyphcraftKern.groups" = "Kerning groups";
        /// `{name}` is the name of the group.
        group: "glyphcraftKern.group" = "Group {name}";
        name: "glyphcraftKern.name" = "Name of the group";
        no_groups: "glyphcraftKern.noGroups" = "No groups on this side yet";
        no_groups_text: "glyphcraftKern.noGroupsText" = "Letters in one group share their kerning.";
        from_shapes: "glyphcraftKern.fromShapes" = "Make groups from the shapes";
        shaped: "glyphcraftKern.shaped" = "{count} new groups, {letters} letters placed. Undo takes them back.";
        shaped_none: "glyphcraftKern.shapedNone" = "No letters without a group look alike";
        picked: "glyphcraftKern.picked" = "Picked letters";
        pick: "glyphcraftKern.pick" = "Type letters to pick";
        pick_text: "glyphcraftKern.pickText" = "Press letters below, or type them. Accented letters go with their letter.";
        new_one: "glyphcraftKern.newOne" = "New group of this letter";
        new_group: "glyphcraftKern.newGroup" = "New group of these {count}";
        put_into: "glyphcraftKern.putInto" = "Put into group {name}";
        take_out: "glyphcraftKern.takeOut" = "Take out of the group";
        loose: "glyphcraftKern.loose" = "Without a group";
        /// Between a figure and a letter read from right to left.
        turns: "glyphcraftKern.turns" = "Not kerned: text turns around here";
        key_move: "glyphcraftKern.keyMove" = "closer, wider";
        /// The same keys where the second letter of the pair stands at the left.
        key_move_left: "glyphcraftKern.keyMoveLeft" = "wider, closer";
        key_next: "glyphcraftKern.keyNext" = "next pair";
        key_gap: "glyphcraftKern.keyGap" = "next gap";
        key_only: "glyphcraftKern.keyOnly" = "only this letter";
        key_none: "glyphcraftKern.keyNone" = "no kerning";
        key_type: "glyphcraftKern.keyType" = "type a pair";
        key_group: "glyphcraftKern.keyGroup" = "next group";
        key_side: "glyphcraftKern.keySide" = "right sides, left sides";
        key_back: "glyphcraftKern.keyBack" = "back to the pair";
        key_clean: "glyphcraftKern.keyClean" = "only letters";
    }
}

pub const DEF: PlaceDef = PlaceDef {
    id: "kern",
    title: |ui| Env::of(ui).words::<KernWords>().title.as_str().to_string(),
    key: Some(Key::K),
    group: Some("letters"),
    shows: |facts| facts.letters,
    make: || Box::new(Kern::default()),
};

/// How far one press moves, in units: plain, with Shift, with Alt.
const STEPS: [f64; 3] = [5.0, 20.0, 1.0];
/// How long after the last press a run of presses is one undo step, in seconds.
const RUN: f64 = 0.7;
/// Most pairs that get a first value at once.
const FIRST: usize = 2_000;
/// The sizes of the letters, in points per em.
const SIZES: std::ops::RangeInclusive<f32> = 160.0..=1600.0;
const SIZE: f32 = 300.0;

/// What the pairs come from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Pairs,
    /// The gaps of my text.
    Own,
    /// The groups of the font, in place of a pair.
    Groups,
}

/// A change under way: shown on the paper, not yet an undo step.
struct Change {
    pair: Pair,
    weight: usize,
    only: Alone,
    /// What it writes, with the values from before it.
    held: Vec<Held>,
    /// Units added so far.
    delta: f64,
    how: How,
}

enum How {
    /// The pointer has the gap.
    Drag,
    /// Arrow presses, the last one at `at` seconds.
    Presses { at: f64 },
}

/// The pairs that share the held one's kerning, and what they were worked out for.
struct KinKept {
    font: Arc<Font>,
    pair: Pair,
    alone: Alone,
    weight: usize,
    list: Rc<Vec<Kin>>,
}

/// My text as it stands on the paper, and what that was worked out for.
struct TextKept {
    own: String,
    order: Rc<Order>,
    reading: Rc<Reading>,
}

/// How many pairs of a list are looked at, and what that was counted for.
struct Progress {
    list: Rc<Vec<Pair>>,
    seen: u64,
    kerning: usize,
    count: usize,
}

/// The state of one instance of Kern.
pub struct Kern {
    pub mode: Mode,
    pub pair: Option<Pair>,
    /// The sides that kern alone from the next change on.
    only: Alone,
    /// My text, and which of its gaps is held, in the order one reads.
    pub own: String,
    pub at: usize,
    pub size: f32,
    /// The letters that share the value stand behind the pair.
    share: bool,
    sheet: bool,
    pan: Pan,
    clean: bool,
    pairs: Pairs,
    near: Near,
    seen: Seen,
    change: Option<Change>,
    /// The pointer took the gap at this place, at this many points per unit.
    drag: Option<(f32, f32)>,
    /// The value is being typed; `true` until its field has the keyboard.
    typing: Option<bool>,
    /// The field over the list wants the keyboard, and has it.
    ask_find: bool,
    finding: bool,
    /// So many pairs got a first value: to be said in the next pass.
    valued: Option<usize>,
    /// Bring the held pair into view in the list.
    reveal: bool,
    /// The letter last held here, to notice when it changes from outside.
    glyph: Option<Arc<str>>,
    kin: Option<KinKept>,
    text: Option<TextKept>,
    progress: Option<Progress>,
    words: Found,
    groups: GroupPage,
}

impl Default for Kern {
    fn default() -> Self {
        Kern {
            mode: Mode::Pairs,
            pair: None,
            only: Alone::default(),
            own: "Tomorrow AVAILABLE Type".into(),
            at: 0,
            size: SIZE,
            share: true,
            sheet: false,
            pan: Pan::default(),
            clean: false,
            pairs: Pairs::default(),
            near: Near::default(),
            seen: Seen::default(),
            change: None,
            drag: None,
            typing: None,
            ask_find: false,
            finding: false,
            valued: None,
            reveal: true,
            glyph: None,
            kin: None,
            text: None,
            progress: None,
            words: Found::default(),
            groups: GroupPage::default(),
        }
    }
}

/// `text` with `{name}` filled in.
fn fill(text: &str, name: &str, value: &str) -> String {
    text.replace(&format!("{{{name}}}"), value)
}

/// A value as the place writes it: with its sign.
fn signed(v: f64) -> String {
    let text = number(v);
    if v > 0.0 && text != "0" { format!("+{text}") } else { text }
}

/// The letter as it is called in words.
fn call(view: &View, name: &str) -> String {
    if view.doc.order.flow(name) == Flow::ToLeft { reading::called(&view.doc, name) } else { view.doc.show(name) }
}

/// The pair as it is called in words, in the order one reads.
fn show(view: &View, pair: &Pair) -> String {
    let (first, second) = if to_left(view, pair) { (&pair.1, &pair.0) } else { (&pair.0, &pair.1) };
    format!("{}{}", call(view, first), call(view, second))
}

/// The kerning of the pair at the weight of `view`. Between two drawings it has fractions nobody set.
fn value(view: &View, pair: &Pair) -> f64 {
    let value = view.kern(&pair.0, &pair.1);
    if view.weight().is_some_and(|w| w.drawn.is_some()) { value } else { value.round() }
}

impl Kern {
    /// Makes what is under way an undo step now, so that the next pass reads the font with it.
    fn finish(&mut self, cx: &mut PlaceCx<'_>) {
        cx.commit();
        self.settle();
    }

    /// Holds `pair`.
    fn hold(&mut self, pair: Pair, cx: &mut PlaceCx<'_>) {
        if self.pair.as_ref() != Some(&pair) {
            self.finish(cx);
            self.only = Alone::default();
            self.typing = None;
            self.reveal = true;
        }
        cx.hold(reading::leader(&cx.view.doc.clone(), &pair));
        self.glyph = Some(Arc::clone(&cx.focus.glyph));
        self.pair = Some(pair);
    }

    fn list(&mut self, cx: &PlaceCx<'_>) -> Rc<Vec<Pair>> {
        self.pairs.list(&cx.view, &self.near, &self.seen, self.change.is_some())
    }

    /// My text as it stands on the paper.
    fn reading(&mut self, view: &View) -> Rc<Reading> {
        let order = &view.doc.order;
        if let Some(kept) = &self.text
            && kept.own == self.own
            && Rc::ptr_eq(&kept.order, order)
        {
            return Rc::clone(&kept.reading);
        }
        let reading = Rc::new(Reading::of(view, &self.own));
        self.text = Some(TextKept { own: self.own.clone(), order: Rc::clone(order), reading: Rc::clone(&reading) });
        reading
    }

    /// Keeps the held pair in step with the font, my text and the letter the window holds.
    fn sync(&mut self, cx: &mut PlaceCx<'_>) {
        let font = Arc::clone(&cx.view.doc.font);
        self.seen.follow(&font);
        let there = |p: &Pair| font.glyph(&p.0).is_some() && font.glyph(&p.1).is_some();
        if self.pair.as_ref().is_some_and(|p| !there(p)) {
            self.pair = None;
        }
        if self.mode == Mode::Own {
            let text = self.reading(&cx.view);
            self.at = self.at.min(text.gaps.len().saturating_sub(1));
            if let Some(pair) = text.pair(self.at)
                && self.pair.as_ref() != Some(&pair)
            {
                self.hold(pair, cx);
            }
            self.glyph = Some(Arc::clone(&cx.focus.glyph));
            if self.pair.is_some() {
                return;
            }
        }
        let held = Arc::clone(&cx.focus.glyph);
        let has = self.pair.as_ref().is_some_and(|p| p.0 == held || p.1 == held);
        if self.pair.is_none() || (self.glyph.as_ref() != Some(&held) && !has) {
            self.choose(&held, cx);
        }
        self.glyph = Some(held);
    }

    /// Holds a pair for the letter `glyph`: the first of the list that has it. Without one, what is held stays, and the
    /// first of the list comes when nothing is.
    fn choose(&mut self, glyph: &Arc<str>, cx: &mut PlaceCx<'_>) {
        let list = self.list(cx);
        let kept = self.pair.clone();
        let pair = pairs::holding(&cx.view.doc, &list, glyph).or(kept).or_else(|| list.first().cloned()).or_else(|| {
            // A font with none of the common letters: the letter beside a round one, or beside itself.
            let doc = &cx.view.doc;
            doc.font.glyph(glyph)?;
            let [_, round] = beside(doc, glyph);
            Some(reading::pair(doc, Arc::clone(glyph), round.unwrap_or_else(|| Arc::clone(glyph))))
        });
        if let Some(pair) = pair {
            // The letter the window holds stays; the pair moves it only once one goes on to the next.
            self.only = Alone::default();
            self.typing = None;
            self.reveal = true;
            self.pair = Some(pair);
        }
    }

    /// The sides that kern alone: those with a value of their own in the font, and those chosen here.
    fn alone(&self, cx: &PlaceCx<'_>, pair: &Pair) -> Alone {
        values::alone(&cx.view, pair).or(self.only)
    }

    /// The held pair stands `delta` units off where it was when this drag or run of presses began.
    fn move_by(&mut self, delta: f64, how: How, cx: &mut PlaceCx<'_>, words: &KernWords) {
        let Some(pair) = self.pair.clone() else { return };
        let label = fill(words.kern_of.as_str(), "pair", &show(&cx.view, &pair));
        if !self.goes_on(&pair, cx.focus.weight, matches!(how, How::Drag)) {
            if self.change.take().is_some() {
                cx.commit();
            }
            let held = values::hold(&cx.view, &pair, self.only);
            if held.is_empty() {
                return;
            }
            cx.begin(&label);
            self.change = Some(Change { pair, weight: cx.focus.weight, only: self.only, held, delta: 0.0, how: How::Drag });
        }
        if let Some(change) = &mut self.change {
            change.delta = delta;
            change.how = how;
            cx.preview(values::change(&change.held, delta, &label));
        }
    }

    fn goes_on(&self, pair: &Pair, weight: usize, drag: bool) -> bool {
        let same = |c: &Change| c.pair == *pair && c.weight == weight && c.only == self.only && matches!(c.how, How::Drag) == drag;
        self.change.as_ref().is_some_and(same)
    }

    /// Gives the pair the value that was typed.
    fn enter(&mut self, text: &str, cx: &mut PlaceCx<'_>, words: &KernWords) {
        self.finish(cx);
        let Some(pair) = self.pair.clone() else { return };
        let text = text.trim().replace(['\u{2212}', '–'], "-");
        let typed = text.strip_prefix('+').unwrap_or(&text).parse::<f64>().ok().filter(|v| v.is_finite());
        let Some(to) = typed else { return };
        let label = fill(words.kern_of.as_str(), "pair", &show(&cx.view, &pair));
        let held = values::hold(&cx.view, &pair, self.only);
        let delta = to - value(&cx.view, &pair);
        if !held.is_empty() && delta.abs() > 1e-6 {
            cx.edit(values::change(&held, delta, &label));
        }
    }

    /// Takes the pair's kerning away.
    fn clear(&mut self, cx: &mut PlaceCx<'_>, words: &KernWords) {
        self.finish(cx);
        let Some(pair) = self.pair.clone() else { return };
        let label = fill(words.kern_of.as_str(), "pair", &show(&cx.view, &pair));
        if let Some(command) = values::clear(&values::hold(&cx.view, &pair, self.only), &label) {
            cx.edit(command);
        }
    }

    /// Kerns one letter alone from now on, or gives it back to its group.
    fn toggle_only(&mut self, side: Side, cx: &mut PlaceCx<'_>, words: &KernWords) {
        self.finish(cx);
        let Some(pair) = self.pair.clone() else { return };
        let grouped = cx.view.doc.kerning.as_ref().is_some_and(|index| values::group(index, &pair, side).is_some());
        if !grouped {
            return;
        }
        if values::alone(&cx.view, &pair).has(side) {
            let label = fill(words.back.as_str(), "letter", &call(&cx.view, values::letter(&pair, side)));
            if let Some(command) = values::back(&cx.view, &pair, side, &label) {
                cx.edit(command);
            }
            self.only.set(side, false);
        } else {
            self.only.set(side, !self.only.has(side));
        }
    }

    /// Goes `by` places on in the list, or in my text, and marks the pair one leaves as looked at.
    fn next(&mut self, by: isize, cx: &mut PlaceCx<'_>) {
        self.finish(cx);
        if let Some(pair) = &self.pair {
            self.seen.mark(&cx.view, pair);
        }
        if self.mode == Mode::Own {
            let last = self.reading(&cx.view).gaps.len().saturating_sub(1);
            self.at = self.at.saturating_add_signed(by).min(last);
            return;
        }
        let list = self.list(cx);
        let at = self.pair.as_ref().and_then(|p| pairs::place(&list, p));
        let to = at.map_or(0, |at| at.saturating_add_signed(by).min(list.len().saturating_sub(1)));
        if let Some(pair) = list.get(to) {
            self.hold(pair.clone(), cx);
        }
    }

    /// The pairs that share the held one's kerning, the closest first.
    fn kin(&mut self, cx: &PlaceCx<'_>, pair: &Pair) -> Rc<Vec<Kin>> {
        let alone = self.alone(cx, pair);
        let (font, weight) = (&cx.view.doc.font, cx.view.weight);
        if let Some(k) = &self.kin
            && Arc::ptr_eq(&k.font, font)
            && k.pair == *pair
            && k.alone == alone
            && k.weight == weight
        {
            return Rc::clone(&k.list);
        }
        let (list, whole) = near::kin(&self.near, &cx.view, pair, alone);
        let list = Rc::new(list);
        self.kin = whole.then(|| KinKept { font: Arc::clone(font), pair: pair.clone(), alone, weight, list: Rc::clone(&list) });
        list
    }

    /// The units a press moves by.
    fn step(press: Press) -> f64 {
        let [plain, shift, alt] = STEPS;
        if press.mods.shift {
            shift
        } else if press.mods.alt {
            alt
        } else {
            plain
        }
    }

    /// First values for the pairs of the list that have none, in every drawing of the row. The engine measures from the
    /// baseline up and by Latin letters, so pairs read from right to left get none.
    fn first_values(&mut self, cx: &mut PlaceCx<'_>, words: &KernWords) {
        self.finish(cx);
        let list = self.list(cx);
        let own = values::own_masters(&cx.view);
        let masters: Vec<String> = cx.view.doc.weights.iter().filter_map(|w| w.drawn.clone()).filter(|m| own.contains(m)).collect();
        // A value goes to the groups: given to the letters it would be one more exception.
        let mut pairs: Vec<(String, String)> = Vec::new();
        for pair in list.iter().filter(|p| !to_left(&cx.view, p) && values::missing(&cx.view, p, &masters)) {
            let widest = values::widest(&cx.view, pair);
            if !pairs.contains(&widest) && pairs.len() < FIRST {
                pairs.push(widest);
            }
        }
        if pairs.is_empty() && list.iter().any(|p| to_left(&cx.view, p)) {
            cx.say(words.valued_not.as_str());
        } else if pairs.is_empty() {
            self.valued = Some(0);
        } else {
            cx.ask("first values", "kerning.autoKern", json!({ "pairs": pairs, "masters": masters, "keepExisting": true }));
        }
    }
}

impl Place for Kern {
    fn options(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        self.sync(cx);
        let words = Env::of(ui).words::<KernWords>();
        let choices = [
            (Mode::Pairs, words.by_pair.as_str(), words.by_pair_tip.as_str()),
            (Mode::Own, words.own.as_str(), words.own_tip.as_str()),
            (Mode::Groups, words.by_group.as_str(), words.by_group_tip.as_str()),
        ];
        if let Some(mode) = kit::segments(ui, self.mode, &choices) {
            self.finish(cx);
            self.mode = mode;
            self.typing = None;
            self.sheet = false;
        }
        if self.mode == Mode::Groups {
            let sides = [
                (Side::Left, words.right_sides.as_str(), words.right_sides_tip.as_str()),
                (Side::Right, words.left_sides.as_str(), words.left_sides_tip.as_str()),
            ];
            if let Some(side) = kit::segments(ui, self.groups.side, &sides) {
                self.groups.show(side);
            }
            return;
        }
        ui.spacing_mut().item_spacing.x = 2.0;
        if kit::icon_button(ui, Icon::Share, words.share.as_str(), "G", Some(self.share), true).clicked() {
            self.share = !self.share;
        }
        if kit::icon_button(ui, Icon::Grid, words.sheet.as_str(), "A", Some(self.sheet), true).clicked() {
            self.finish(cx);
            self.sheet = !self.sheet;
        }
        if kit::icon_button(ui, Icon::Swap, words.swap.as_str(), "X", None, self.mode == Mode::Pairs).clicked() {
            self.swap(cx);
        }
        if self.mode == Mode::Own {
            ui.add_space(super::tokens::gap::M);
            let width = (ui.available_width() - 200.0 - PICKER).clamp(80.0, 320.0);
            let rect = egui::Rect::from_min_size(egui::pos2(ui.cursor().left(), ui.max_rect().center().y - 14.0), egui::vec2(width, 28.0));
            kit::find(ui, rect, cx.slot.with("kern text"), words.text.as_str(), &mut self.own, false);
            ui.allocate_space(egui::vec2(width, 28.0));
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let track = if ui.available_width() < 260.0 { 72.0 } else { 120.0 };
            kit::size_slider(ui, words.size.as_str(), &mut self.size, SIZES, track);
            ui.add_space(super::tokens::gap::M);
            if ui.available_width() >= PICKER {
                self.words.lists.picker(ui, cx);
            }
        });
    }

    fn left(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        self.queue(ui, cx);
    }

    fn middle(&mut self, ui: &mut Ui, canvas: &Response, cx: &mut PlaceCx<'_>) {
        self.sync(cx);
        let here = ui.ctx().memory(|m| m.focused()).is_none_or(|id| id == canvas.id);
        if let Some(count) = self.valued.take() {
            let words = Env::of(ui).words::<KernWords>();
            cx.say(if count == 0 { words.valued_none.as_str().to_string() } else { fill(words.valued.as_str(), "count", &count.to_string()) });
        }
        if let Some(proposal) = self.groups.shapes.take() {
            self.make_shapes(&proposal, cx, &Env::of(ui).words::<KernWords>());
        }
        self.clean = here && self.mode != Mode::Groups && cx.active && ui.input(|i| i.key_down(Key::Space)) && self.typing.is_none();
        if self.mode != Mode::Groups && !self.sheet {
            let sizes = Sizes { range: SIZES, usual: SIZE, actual: cx.view.em() as f32 };
            self.pan.read(ui, canvas, self.clean, &mut self.size, &sizes);
        }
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
        if self.mode == Mode::Groups {
            self.group_pane(ui, cx);
        } else {
            self.pane(ui, cx);
        }
    }

    fn weight_note(&self, view: &View, _: &PlaceCx<'_>) -> String {
        self.pair.as_ref().filter(|p| reads(view, p).is_some()).map_or_else(String::new, |p| signed(view.kern(&p.0, &p.1).round()))
    }

    fn weight_letters(&self, cx: &PlaceCx<'_>) -> Vec<Arc<str>> {
        self.pair.as_ref().map_or_else(|| vec![Arc::clone(&cx.focus.glyph)], |(l, r)| vec![Arc::clone(l), Arc::clone(r)])
    }

    fn weight_off(&self, view: &View, _: &PlaceCx<'_>) -> bool {
        self.pair.as_ref().is_some_and(|p| values::off(view, p))
    }

    fn keys(&self, ui: &Ui, cx: &PlaceCx<'_>) -> Vec<Hint> {
        let words = Env::of(ui).words::<KernWords>();
        if self.mode == Mode::Groups {
            return vec![
                Hint::new("← →", words.key_group.as_str()),
                Hint::new("Q E", words.key_side.as_str()),
                Hint::new("T", words.key_type.as_str()),
                Hint::new("Enter", words.key_back.as_str()),
            ];
        }
        let [_, shift, alt] = STEPS;
        let next = if self.mode == Mode::Own { &words.key_gap } else { &words.key_next };
        let left = self.pair.as_ref().is_some_and(|p| to_left(&cx.view, p));
        let moves = if left { &words.key_move_left } else { &words.key_move };
        let mut keys = vec![
            Hint::new("← →", moves.as_str()),
            Hint::new("↑ ↓", next.as_str()),
            Hint::new("Shift", number(shift)),
            Hint::new("Alt", number(alt)),
            Hint::new("Q E", words.key_only.as_str()),
            Hint::new("0", words.key_none.as_str()),
            Hint::new("T", words.key_type.as_str()),
            Hint::new("Space", words.key_clean.as_str()),
        ];
        if !self.sheet {
            keys.extend(pan::hints(ui, self.pan.moved()));
        }
        keys
    }

    fn key(&mut self, ui: &Ui, press: Press, cx: &mut PlaceCx<'_>) -> bool {
        if press.mods.command || press.mods.ctrl {
            return false;
        }
        if self.mode == Mode::Groups {
            return self.group_key(press, cx);
        }
        if !self.sheet && self.pan.key(press) {
            return true;
        }
        let words = Env::of(ui).words::<KernWords>();
        let closed = self.pair.as_ref().is_none_or(|p| reads(&cx.view, p).is_none());
        match press.key {
            Key::ArrowLeft | Key::ArrowRight => {
                if closed {
                    return true;
                }
                // The second letter goes where the arrow points.
                let left = self.pair.as_ref().is_some_and(|p| to_left(&cx.view, p));
                let way = if (press.key == Key::ArrowRight) != left { 1.0 } else { -1.0 };
                let run = match (&self.change, &self.pair) {
                    (Some(c), Some(pair)) if self.goes_on(pair, cx.focus.weight, false) => c.delta,
                    _ => 0.0,
                };
                let at = cx.now();
                self.move_by(run + way * Self::step(press), How::Presses { at }, cx, &words);
            }
            Key::ArrowUp | Key::ArrowDown => self.next(if press.key == Key::ArrowDown { 1 } else { -1 }, cx),
            Key::Escape if self.change.is_some() => {
                self.change = None;
                self.drag = None;
                cx.cancel();
            }
            Key::Escape if self.sheet => self.sheet = false,
            Key::Escape if !self.pairs.find.is_empty() => self.pairs.find.clear(),
            // What follows does something once, however long the key is held.
            Key::Q | Key::E | Key::Num0 | Key::G | Key::A | Key::X | Key::T | Key::Slash | Key::Enter if press.repeat => {}
            Key::Q if !closed => self.toggle_only(Side::Left, cx, &words),
            Key::E if !closed => self.toggle_only(Side::Right, cx, &words),
            Key::Num0 if !closed => self.clear(cx, &words),
            Key::Enter if !closed && !self.sheet => {
                self.finish(cx);
                self.typing = Some(true);
            }
            Key::G => self.share = !self.share,
            Key::A => {
                self.finish(cx);
                self.sheet = !self.sheet;
            }
            Key::X => self.swap(cx),
            Key::T | Key::Slash => self.ask_find = true,
            // Held down it shows only the letters; it does nothing by itself.
            Key::Space | Key::Q | Key::E | Key::Num0 | Key::Enter => {}
            _ => return false,
        }
        true
    }

    fn open(&mut self, at: &Value, cx: &mut PlaceCx<'_>) {
        self.typing = None;
        // The letters of the pair in the order one reads, as commands take them.
        let name = |i: usize| at.get("pair").and_then(|p| p.get(i)).and_then(Value::as_str).filter(|n| cx.view.doc.font.glyph(n).is_some());
        let pair = name(0).zip(name(1)).map(|(first, second)| reading::pair(&cx.view.doc, Arc::from(first), Arc::from(second)));
        if let Some(pair) = pair {
            self.mode = Mode::Pairs;
            self.hold(pair, cx);
        } else {
            self.sync(cx);
        }
    }

    fn clean(&self) -> bool {
        self.clean
    }

    fn view(&mut self, what: Move, _: &mut PlaceCx<'_>) -> bool {
        let pair = self.mode != Mode::Groups && !self.sheet;
        if pair {
            self.pan.ask(what);
        }
        pair
    }

    fn settle(&mut self) {
        self.change = None;
        self.drag = None;
    }

    fn answer(&mut self, tag: &'static str, out: &Result<Value, String>, cx: &mut PlaceCx<'_>) {
        let out = match out {
            Ok(out) => out,
            Err(why) => {
                cx.say(why.as_str());
                return;
            }
        };
        if tag == "shapes" {
            self.groups.shapes = Some(out.clone());
        }
        if tag == "first values" {
            let rows = out.get("pairs").and_then(Value::as_array);
            let set = rows.into_iter().flatten().filter(|row| row.get("result").and_then(Value::as_str) == Some("set"));
            let side = |row: &Value, key: &str| row.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
            let pairs: std::collections::HashSet<(String, String)> = set.map(|row| (side(row, "left"), side(row, "right"))).collect();
            self.valued = Some(pairs.len());
        }
    }

    fn save(&self) -> Value {
        let mode = match self.mode {
            Mode::Pairs => "pairs",
            Mode::Own => "own",
            Mode::Groups => "groups",
        };
        json!({ "words": self.words.lists.choice(), "mode": mode, "own": self.own, "size": self.size, "share": self.share, "seen": self.seen.write() })
    }

    fn restore(&mut self, state: &Value) {
        self.mode = match state.get("mode").and_then(Value::as_str) {
            Some("own") => Mode::Own,
            Some("groups") => Mode::Groups,
            _ => Mode::Pairs,
        };
        if let Some(list) = state.get("words").and_then(Value::as_str) {
            self.words.lists.choose(list);
        }
        if let Some(own) = state.get("own").and_then(Value::as_str) {
            self.own = own.chars().take(super::shared::doc::MAX_TEXT).collect();
        }
        if let Some(size) = state.get("size").and_then(Value::as_f64).filter(|s| s.is_finite()) {
            self.size = (size as f32).clamp(*SIZES.start(), *SIZES.end());
        }
        if let Some(share) = state.get("share").and_then(Value::as_bool) {
            self.share = share;
        }
        self.inherit(state);
    }

    fn notes(&mut self, doc: &DocState) -> Vec<(&'static str, Value)> {
        self.seen.note(doc).map(|note| (seen::NOTE, note)).into_iter().collect()
    }

    fn inherit(&mut self, state: &Value) {
        if let Some(seen) = state.get("seen").and_then(Value::as_str) {
            self.seen.read(seen);
        }
    }
}

impl Kern {
    /// The pair the other way round.
    fn swap(&mut self, cx: &mut PlaceCx<'_>) {
        if self.mode == Mode::Pairs
            && let Some((l, r)) = self.pair.clone()
        {
            self.hold((r, l), cx);
        }
    }
}

#[cfg(test)]
mod tests;
