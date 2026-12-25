//! Thousands of random actions, on ids that are there and on some that are gone, with the font changing in between. After each, what
//! holds in every state is looked at.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::sync::Arc;

use glyphcraft_components::placed::At;
use glyphcraft_model::{Component, Font, Glyph, LayerSide, NodeId, Shape};
use glyphcraft_textlayout::Text as Typed;
use glyphcraft_tools::{Item as Piece, Selection};

use crate::edit::{EditAct, Waits};
use crate::part::{MAX_DEPTH, PartAt};
use crate::stand::Stand;
use crate::tabs::{Tab, TabAct, Target};
use crate::testing::{Window, alone, at, font, letters, paths, with_glyphs};
use crate::texts::{Look, MAX_LETTERS, MAX_TEXTS, Offer, Own, Spot, Text};
use crate::{Action, DocId, Facts, Layout, Shown, State, reduce};

const NAMES: [&str; 5] = ["A", "B", "C", "D", "E"];
const DOCS: [DocId; 2] = [1, 2];
type Renames = Vec<(String, String)>;

/// Numbers that look random and are the same in every run (splitmix64).
struct Dice(u64);

impl Dice {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) % n.max(1) as u64) as usize
    }

    fn flip(&mut self) -> bool {
        self.below(2) == 0
    }

    fn of<T: Clone>(&mut self, list: &[T]) -> Option<T> {
        list.get(self.below(list.len())).cloned()
    }

    fn range(&mut self, len: usize) -> Range<usize> {
        let (a, b) = (self.below(len + 1), self.below(len + 1));
        a.min(b)..a.max(b)
    }

    fn name(&mut self) -> String {
        NAMES[self.below(NAMES.len())].into()
    }

    fn typed(&mut self) -> String {
        (0..self.below(5)).map(|_| if self.below(4) == 0 { "\n" } else { NAMES[self.below(NAMES.len())] }).collect()
    }

    fn stand(&mut self, font: &Font) -> Stand {
        let master = self.of(&font.masters).filter(|_| self.flip());
        let anywhere: Vec<f64> = font.axes.iter().map(|_| 50.0 + 50.0 * self.below(20) as f64).collect();
        master.and_then(|master| Stand::at_master(font, &master.id)).unwrap_or_else(|| at(&anywhere))
    }

    fn text(&mut self, font: &Font) -> Text {
        let own: Vec<Own> = (0..self.below(4)).map(|_| Own::new(self.flip().then(|| self.stand(font)), None)).collect();
        Text::new(letters(&self.typed()), self.stand(font), 80.0).with_own(own)
    }
}

/// The font of a document with its history, as an engine has it.
struct Document {
    font: Arc<Font>,
    step: u64,
    /// The fonts Undo and Redo go to, each with the names on the way there.
    done: Vec<(Arc<Font>, Renames)>,
    undone: Vec<(Arc<Font>, Renames)>,
    /// The font an open change began from.
    begun: Option<Arc<Font>>,
}

struct Run {
    state: State,
    layout: Layout,
    docs: [Document; 2],
    dice: Dice,
    steps: u64,
    /// The nodes that were selected in each tab by whoever did last, and where.
    chosen: BTreeMap<u64, (Target, BTreeSet<NodeId>)>,
    /// What happened, for a test that fails.
    told: Vec<String>,
}

/// A font with some of the letters, layers, masters and axes.
fn some_font(dice: &mut Dice) -> Font {
    let tags = [&["wght", "opsz"][..], &["opsz", "wght"], &["wght"], &[]][dice.below(4)];
    let places: Vec<Vec<f64>> = (0..1 + dice.below(3)).map(|_| tags.iter().map(|_| 100.0 * (1 + dice.below(9)) as f64).collect()).collect();
    let font = font(tags, &places.iter().map(Vec::as_slice).collect::<Vec<_>>());
    let others: [&[(&str, &str)]; 3] = [&[], &[("x1", "m0")], &[("x1", "m0"), ("x2", "m1")]];
    let mut glyphs = Vec::new();
    for name in NAMES {
        if dice.below(4) != 0 {
            glyphs.push((name, others[dice.below(3)]));
        }
    }
    let font = with_glyphs(&font, &glyphs);
    // Some letters have copies of others.
    let mut new = font.clone();
    new.glyphs.retain(|_| false);
    for glyph in font.glyphs.iter() {
        let mut glyph = Glyph::clone(glyph);
        let copies: Vec<Shape> = (0..dice.below(3)).map(|_| Shape::Component(Component::new(dice.name(), 10.0, 0.0))).collect();
        glyph.layers.iter_mut().for_each(|layer| layer.shapes.extend(copies.iter().cloned()));
        // Some layers have one of two paths or both, with fewer nodes or all.
        let paths = paths();
        for layer in &mut glyph.layers {
            for _ in 0..dice.below(3) {
                let mut path = paths[dice.below(2)].clone();
                if layer.shapes.iter().any(|shape| shape.id() == path.id()) {
                    continue;
                }
                if let (Shape::Path(path), true) = (&mut path, dice.flip()) {
                    path.nodes.remove(dice.below(4));
                }
                layer.shapes.push(path);
            }
        }
        new.glyphs.push(glyph);
    }
    new
}

fn swap(font: &Font, one: &str, other: &str) -> Font {
    let mut new = font.clone();
    new.glyphs.retain(|_| false);
    for glyph in font.glyphs.iter() {
        let mut glyph = Glyph::clone(glyph);
        if glyph.name == one {
            glyph.name = other.into();
        } else if glyph.name == other {
            glyph.name = one.into();
        }
        new.glyphs.push(glyph);
    }
    new
}

fn turned(renames: &Renames) -> Renames {
    renames.iter().map(|(from, to)| (to.clone(), from.clone())).collect()
}

impl Run {
    fn new(seed: u64) -> Run {
        let mut dice = Dice(seed);
        let docs = DOCS.map(|_| Document { font: Arc::new(some_font(&mut dice)), step: 0, done: Vec::new(), undone: Vec::new(), begun: None });
        let mut run = Run { state: State::default(), layout: alone(Shown::Edit), docs, dice, steps: 0, chosen: BTreeMap::new(), told: Vec::new() };
        for (nth, doc) in DOCS.into_iter().enumerate() {
            run.act(nth, Action::Opened { doc, first: run.docs[nth].first() });
        }
        run.give_texts();
        run
    }

    /// Carries an action out, and looks at what has to hold between the state before and the one after.
    fn act(&mut self, nth: usize, action: Action) {
        let doc = &self.docs[nth];
        let facts = Facts { layout: self.layout, font: Some(&*doc.font), data: None, font_step: doc.step };
        self.told.push(format!("{action:?}").chars().filter(|c| !c.is_whitespace()).take(300).collect());
        let Some(new) = reduce(&self.state, &action, &facts) else { return };
        assert!(new.next_id() >= self.state.next_id(), "{self}");
        let (before, now) = (ids(&self.state), ids(&new));
        assert!(now.difference(&before).all(|id| *id < new.next_id()), "{self}: a number nobody gave");
        self.state = new;
    }

    /// A side that shows Edit in a font for the first time gets its texts.
    fn give_texts(&mut self) {
        for (nth, doc) in DOCS.into_iter().enumerate() {
            for second in [false, true] {
                let desk = self.state.doc(doc).unwrap().desk(second);
                if self.layout.shown(second) == Some(Shown::Edit) && desk.edit().is_none() {
                    let font = Arc::clone(&self.docs[nth].font);
                    let texts = (0..1 + self.dice.below(3)).map(|_| self.dice.text(&font)).collect();
                    let given = self.dice.flip();
                    self.act(nth, Action::Texts { doc, second, texts, own: None, given });
                }
            }
        }
    }

    fn arrange(&mut self) {
        let dice = &mut self.dice;
        let mut shown = || if dice.flip() { Shown::Edit } else { Shown::Screen };
        let (first, other) = (shown(), shown());
        let new = Layout { first, second: dice.flip().then_some(other), linked: dice.flip() };
        let old = std::mem::replace(&mut self.layout, new);
        if old.second == Some(Shown::Edit) && new.second.is_none() {
            self.act(0, Action::EditGoesOver);
        }
        let (second_is_new, links) = (old.second.is_none() && new.second.is_some(), new.linked && !old.linked);
        self.act(0, Action::Arranged { second_is_new, links, refused: Vec::new() });
        self.give_texts();
    }

    fn edit(&mut self, nth: usize, second: bool) {
        let (doc, font) = (DOCS[nth], Arc::clone(&self.docs[nth].font));
        let Some(edit) = self.state.doc(doc).unwrap().desk(second).edit().cloned() else { return };
        let dice = &mut self.dice;
        let texts: Vec<&Text> = edit.texts().texts().collect();
        let Some(text) = dice.of(&texts) else { return };
        // Now and then one that is gone, or never was.
        let id = if dice.below(12) == 0 { dice.below(60) as u64 } else { text.id };
        let (len, row) = (text.items.len(), text.row_id(dice.below(text.places().count())).unwrap());
        let visit = dice.flip().then(|| self.state.next_id() + dice.below(3) as u64);
        let before = (edit.letter().cloned(), edit.waits().cloned(), self.state.doc(doc).unwrap().desk(!second).glyph().clone());
        let act = match dice.below(33) {
            0..=3 => EditAct::Write { text: id, range: dice.range(len), items: letters(&dice.typed()) },
            4 | 5 => EditAct::WriteLines { text: id, range: dice.range(len), items: letters(&dice.typed()) },
            6 => EditAct::Rest,
            7 => EditAct::Caret { text: id, anchor: dice.below(len + 3), cursor: dice.below(len + 3) },
            8 => {
                let instead = Look::Instead(dice.range(len), letters(&dice.typed()));
                let looks = [Look::Heights(dice.flip()), Look::Direction(Some(dice.flip())), instead];
                EditAct::Look { text: id, look: looks[dice.below(3)].clone() }
            }
            9 => EditAct::Measure { text: id, size: 20.0 * dice.below(9) as f32, lead: 1.5 },
            10 => EditAct::Add { text: dice.text(&font), at: dice.flip().then(|| dice.below(5)) },
            11 => EditAct::Twice(id),
            12 => EditAct::Remove(id),
            13 => EditAct::Shift { text: id, by: dice.below(5) as isize - 2 },
            14 => EditAct::Split(id),
            15 => EditAct::Join(id),
            16 => EditAct::Offer(Offer { by: "test", name: "A".into(), text: dice.text(&font), hold: dice.flip().then(|| dice.below(4)) }),
            17 => [EditAct::Keep, EditAct::Close, EditAct::Sweep][dice.below(3)].clone(),
            18 => EditAct::Move { text: id, row, to: dice.stand(&font), visit },
            19 | 20 => EditAct::Drag { text: id, row, to: dice.stand(&font), visit },
            21 => [EditAct::EndDrag, EditAct::CancelDrag, EditAct::Measured][dice.below(3)].clone(),
            22 | 23 => EditAct::Step { redo: dice.below(3) == 0, alone: dice.below(3) == 0 },
            24 => {
                let spot = Spot { text: id, item: dice.below(len + 2), nth: dice.below(2) };
                EditAct::Hold { spot, letter: text.items.item_glyph(spot.item).map(Arc::from) }
            }
            25 => [EditAct::WorkIn(id), EditAct::Choose(id), EditAct::LetGo, EditAct::Deselect, EditAct::Types(dice.flip())][dice.below(5)].clone(),
            26 => [EditAct::ForLetter(dice.name().into()), EditAct::ForLetterShaped { plain: dice.flip() }][dice.below(2)].clone(),
            27 | 28 => {
                let held = dice.flip().then(|| Spot { text: id, item: dice.below(len + 2), nth: 0 });
                EditAct::LaidOut { held, letter: dice.flip().then(|| dice.name().into()) }
            }
            29..=31 => {
                // Often the letter that is held, or what is open in it, which is where a copy can be.
                let host: Arc<str> = edit.glyph().filter(|_| dice.below(4) != 0).cloned().unwrap_or_else(|| dice.name().into());
                let wanted = PartAt { host, layer: "m0".into(), at: At::Shape(dice.below(2)), base: dice.name().into() };
                [EditAct::OpenPart(wanted.clone()), EditAct::OpenPart(wanted), EditAct::ClosePart, EditAct::LeavePart][dice.below(4)].clone()
            }
            _ => {
                let (glyph, at) = (dice.name().into(), dice.flip().then(|| dice.stand(&font)));
                let word = Waits::Word { glyph, word: "AB".into(), item: dice.below(3), features: Vec::new(), at };
                [EditAct::Wait(word), EditAct::Wait(Waits::Letter(dice.name().into())), EditAct::StopWaiting][dice.below(3)].clone()
            }
        };
        self.act(nth, Action::Edit { doc, second, act });
        if self.layout.edits(second) && self.layout.linked && self.layout.second.is_some() {
            self.led(nth, second, before);
        }
    }

    /// After something was done in Edit the linked side shows its letter or waits for it. It stays as it is while a letter from there waits in
    /// Edit, as that comes, and where Edit has the same letter as before.
    fn led(&self, nth: usize, second: bool, before: (Option<Arc<str>>, Option<Waits>, Arc<str>)) {
        let (letter, waits, shown) = before;
        let doc = self.state.doc(DOCS[nth]).unwrap();
        let (edit, other) = (doc.desk(second).edit().unwrap(), doc.desk(!second));
        let waits_still = matches!(edit.waits(), Some(Waits::Letter(_)));
        let comes = matches!((&waits, edit.letter()), (Some(Waits::Letter(asked)), Some(now)) if asked == now);
        if waits_still || comes {
            assert_eq!(*other.glyph(), shown, "{self}: a letter went back");
        } else if edit.letter() != letter.as_ref() {
            let waiting = other
                .edit()
                .and_then(|edit| edit.waits())
                .and_then(|waits| if let Waits::Word { glyph, .. } | Waits::Letter(glyph) = waits { Some(glyph) } else { None });
            let waiting = waiting.filter(|_| self.layout.edits(!second));
            assert!(Some(other.glyph()) == edit.letter() || waiting == edit.letter(), "{self}: the linked side shows another letter");
        }
    }

    fn tab(&mut self, nth: usize) {
        let (doc, font) = (DOCS[nth], Arc::clone(&self.docs[nth].font));
        let dice = &mut self.dice;
        let ids: Vec<u64> = self.state.doc(doc).unwrap().tabs().tabs().iter().map(|tab| tab.id()).chain([0]).collect();
        let id = dice.of(&ids).unwrap();
        let mut typed = Typed::new();
        typed.replace(0..0, letters(&dice.typed())).unwrap();
        typed.set_cursor(dice.below(4));
        let layer = ["m0", "m1", "x1", "x2"][dice.below(4)].to_string();
        let act = match dice.below(13) {
            0 | 1 => TabAct::New { text: typed, shows: dice.below(4) != 0 },
            2 => TabAct::Show(dice.flip().then_some(id)),
            3 => TabAct::Close(id),
            4 => TabAct::Reopen,
            5 => TabAct::Glyph(dice.name()),
            6 => TabAct::Text { text: typed, goes: dice.flip() },
            7 => TabAct::Master(dice.of(&font.masters).unwrap().id),
            8 => TabAct::Layers(vec![(dice.name(), dice.flip().then_some(layer))]),
            9 => TabAct::ItemLayers(vec![(dice.below(4), dice.flip().then_some(layer))]),
            10 => TabAct::Side(if dice.flip() { LayerSide::Background } else { LayerSide::Foreground }),
            11 => TabAct::Rows(vec![layer]),
            _ if dice.flip() => TabAct::Cells { selected: vec![dice.name(), dice.name()], anchor: Some(dice.name()) },
            _ => {
                let nodes: Vec<Piece> = (0..dice.below(4)).map(|_| Piece::Point(dice.below(4), dice.below(4))).collect();
                TabAct::Select {
                    tab: dice.flip().then_some(id),
                    selection: Selection::from_items(nodes),
                    focus: dice.flip().then(|| vec![dice.below(4)]),
                    image: dice.flip(),
                    ahead: dice.below(4) == 0,
                }
            }
        };
        let selects = if let TabAct::Select { tab, .. } = &act { Some(*tab) } else { None };
        self.act(nth, Action::Tabs { doc, act });
        // With another drawing nothing is selected.
        let tabs = self.tabs(nth);
        let elsewhere = |id: &u64, target: &Target| tabs.iter().any(|tab| tab.id() == *id && tab.selected.target() != Some(target));
        self.chosen.retain(|id, (target, _)| !elsewhere(id, target));
        if let Some(tab) = selects {
            let tabs = self.state.doc(doc).unwrap().tabs();
            let tab = tab.map_or(Some(tabs.live()), |id| tabs.get(id)).cloned();
            tab.into_iter().for_each(|tab| self.note_chosen(nth, &tab));
        }
    }

    /// The tabs of a font, also those that were closed.
    fn tabs(&self, nth: usize) -> Vec<Tab> {
        let tabs = self.state.doc(DOCS[nth]).unwrap().tabs();
        tabs.tabs().iter().chain(tabs.closed().iter().map(|(_, tab)| tab)).cloned().collect()
    }

    /// What is selected in `tab` now is what somebody chose.
    fn note_chosen(&mut self, nth: usize, tab: &Tab) {
        self.chosen.remove(&tab.id());
        if let Some(target) = tab.selected.target().filter(|_| tab.id() != 0 && !tab.selected.is_ahead()) {
            let nodes = nodes(&self.docs[nth].font, target);
            let ids = tab.selected.selection.points.iter().filter_map(|place| nodes.get(place).copied()).collect();
            self.chosen.insert(tab.id(), (target.clone(), ids));
        }
    }

    /// After a change the nodes that were chosen in the drawing of a tab are selected there, where the font has them, and no others.
    fn selected_after(&mut self, nth: usize, renames: &Renames, ahead: &[u64]) {
        for tab in self.tabs(nth) {
            if ahead.contains(&tab.id()) {
                self.note_chosen(nth, &tab);
                continue;
            }
            let Some((target, chosen)) = self.chosen.get_mut(&tab.id()) else { continue };
            if let Some((_, to)) = renames.iter().find(|(from, _)| *from == target.glyph) {
                target.glyph.clone_from(to);
            }
            if tab.selected.target() != Some(&*target) {
                self.chosen.remove(&tab.id());
                assert!(tab.selected.selection.is_empty() && tab.selected.focus.is_none() && !tab.selected.image, "{self}");
                continue;
            }
            let nodes = nodes(&self.docs[nth].font, target);
            let there: BTreeSet<(usize, usize)> = nodes.iter().filter(|(_, id)| chosen.contains(id)).map(|(place, _)| *place).collect();
            assert_eq!(tab.selected.selection.points, there, "{self}: other nodes are selected");
        }
    }

    fn tell(&mut self, nth: usize, before: Arc<Font>, after: Arc<Font>, renames: Renames, open: bool) {
        self.docs[nth].font = Arc::clone(&after);
        let first = self.docs[nth].first();
        let ahead: Vec<u64> = self.tabs(nth).iter().filter(|tab| tab.selected.is_ahead()).map(Tab::id).collect();
        let kept = if open { Vec::new() } else { renames.clone() };
        self.act(nth, Action::Changed { doc: DOCS[nth], change: crate::Change { before, after, renames, open, first } });
        self.selected_after(nth, &kept, &ahead);
    }

    /// A command, one step of an open change, or Undo or Redo.
    fn change(&mut self, nth: usize) {
        let dice = &mut self.dice;
        let doc = &mut self.docs[nth];
        let now = Arc::clone(&doc.font);
        if let Some(begun) = doc.begun.clone() {
            match dice.below(4) {
                0 => {
                    doc.begun = None;
                    self.tell(nth, Arc::clone(&begun), begun, Vec::new(), false);
                }
                1 => {
                    (doc.begun, doc.undone) = (None, Vec::new());
                    doc.done.push((Arc::clone(&begun), Vec::new()));
                    self.steps += 1;
                    doc.step = self.steps;
                    self.tell(nth, begun, now, Vec::new(), false);
                }
                _ => {
                    let after = Arc::new(some_font(dice));
                    self.tell(nth, begun, after, Vec::new(), true);
                }
            }
            return;
        }
        let way = dice.below(6);
        match way {
            0 | 1 => {
                let (from, to) = if way == 0 { (&mut doc.done, &mut doc.undone) } else { (&mut doc.undone, &mut doc.done) };
                if let Some((font, renames)) = from.pop() {
                    to.push((Arc::clone(&now), turned(&renames)));
                    self.tell(nth, now, font, renames, false);
                }
            }
            2 => {
                doc.begun = Some(Arc::clone(&now));
                let after = Arc::new(some_font(dice));
                self.tell(nth, now, after, Vec::new(), true);
            }
            _ => {
                let (one, other) = (dice.name(), dice.name());
                let renames: Renames = if dice.flip() && one != other {
                    let has = |name: &String| now.glyph(name).is_some();
                    [(&one, &other), (&other, &one)].into_iter().filter(|(from, _)| has(from)).map(|(from, to)| (from.clone(), to.clone())).collect()
                } else {
                    Vec::new()
                };
                let after = Arc::new(if renames.is_empty() { some_font(dice) } else { swap(&now, &one, &other) });
                self.steps += 1;
                (doc.step, doc.undone) = (self.steps, Vec::new());
                doc.done.push((Arc::clone(&now), turned(&renames)));
                self.tell(nth, now, after, renames, false);
            }
        }
    }

    /// A change and at once Undo, or a change that is shown and withdrawn, moves nothing.
    fn there_and_back(&mut self, nth: usize) {
        if self.docs[nth].begun.is_some() {
            return;
        }
        // What is being dragged is moved by the change.
        for second in [false, true] {
            self.act(nth, Action::Edit { doc: DOCS[nth], second, act: EditAct::EndDrag });
        }
        let (now, after) = (Arc::clone(&self.docs[nth].font), Arc::new(some_font(&mut self.dice)));
        let before = self.places(nth);
        let shown = self.dice.flip();
        self.tell(nth, Arc::clone(&now), Arc::clone(&after), Vec::new(), shown);
        if shown {
            self.tell(nth, Arc::clone(&now), now, Vec::new(), false);
        } else {
            self.tell(nth, after, now, Vec::new(), false);
        }
        assert_eq!(self.places(nth), before, "{self}: a place did not come back");
    }

    fn places(&self, nth: usize) -> Vec<(Stand, u64, Vec<Stand>)> {
        let doc = self.state.doc(DOCS[nth]).unwrap();
        let texts = |second| doc.desk(second).edit().into_iter().flat_map(|edit| edit.texts().texts());
        [false, true]
            .map(|second| (doc.desk(second).at().clone(), doc.desk(second).visit(), texts(second).flat_map(Text::places).cloned().collect()))
            .to_vec()
    }

    /// What holds in every state.
    fn check(&self) {
        for (nth, doc) in self.docs.iter().enumerate() {
            let state = self.state.doc(DOCS[nth]).unwrap();
            let settled = doc.begun.is_none() && !doc.font.glyphs.is_empty();
            for second in [false, true] {
                let desk = state.desk(second);
                assert!(!settled || doc.font.glyph(desk.glyph()).is_some(), "{self}: a side shows {}, which is gone", desk.glyph());
                assert_eq!(desk.at().values().len(), doc.font.axes.len(), "{self}");
                let owner = self.layout.owner(second);
                if self.layout.shown(second).is_some() {
                    assert_eq!(
                        (desk.at(), desk.visit()),
                        (state.desk(owner).at(), state.desk(owner).visit()),
                        "{self}: a linked side stands elsewhere"
                    );
                }
                assert!(desk.edit().is_none() || self.layout.shown(second).is_some(), "{self}: a side that is gone has texts");
                let Some(edit) = desk.edit() else { continue };
                if self.layout.shown(second) == Some(Shown::Edit) {
                    assert_eq!(Some(desk.at()), edit.stand(), "{self}: a side does not stand as its line does");
                    assert!(edit.glyph().is_none_or(|glyph| glyph == desk.glyph()) && !desk.picked(), "{self}");
                }
                if let Some(part) = edit.part() {
                    let there = |name: &Arc<str>| !settled || doc.font.glyph(name).is_some();
                    assert!(edit.held().is_some() && (1..=MAX_DEPTH).contains(&part.steps().len()), "{self}: open in nothing");
                    assert!(part.steps().iter().all(|step| there(&step.base)), "{self}: what is open is gone");
                }
                let stack = edit.texts();
                let (texts, mine) = (stack.texts().count(), stack.mine());
                assert!(texts > 0 && mine.len() <= MAX_TEXTS && mine.iter().map(|text| text.items.len()).sum::<usize>() <= MAX_LETTERS, "{self}");
                let rows: Vec<u64> = stack.texts().flat_map(|text| (0..text.rows().len()).map(|row| text.row_id(row).unwrap())).collect();
                let names: Vec<u64> = stack.texts().map(|text| text.id).chain(rows).collect();
                assert_eq!(names.iter().collect::<BTreeSet<_>>().len(), names.len(), "{self}: two texts or rows have one number: {names:?}");
                assert!(!names.contains(&0), "{self}: a text or row has no number");
                for text in stack.texts() {
                    assert_eq!(text.places().count(), text.rows().len(), "{self}");
                    assert!(text.places().all(|at| at.clone().fitted(&doc.font) == *at), "{self}: a line stands where the font has nothing");
                }
                for spot in edit.held().into_iter().chain(edit.was()) {
                    assert!(stack.get(spot.text).is_some_and(|text| spot.item <= text.items.len()), "{self}: {spot:?} is held");
                }
                assert!(edit.text().is_some() && edit.line_in_use().is_some(), "{self}: no line is in use");
                assert!(stack.dragged().is_none_or(|(id, row)| stack.get(id).is_some_and(|text| text.row_with(row).is_some())), "{self}");
            }
            let tabs = state.tabs();
            assert!(tabs.active().is_none_or(|id| tabs.get(id).is_some() && tabs.live().id() == id), "{self}");
            if settled {
                for tab in tabs.tabs().iter().chain([tabs.live()]) {
                    assert_eq!(tab.selected.target(), tab.target(&doc.font).as_ref(), "{self}: a selection of another drawing");
                }
                assert!(tabs.selected().iter().chain(tabs.anchor().map(String::from).as_ref()).all(|name| doc.font.glyph(name).is_some()), "{self}");
            }
        }
    }
}

impl std::fmt::Display for Run {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let from = self.told.len().saturating_sub(6);
        writeln!(f, "after {} actions, the last: {:#?}", self.told.len(), &self.told[from..])
    }
}

/// The nodes of the paths of a drawing by their place there.
fn nodes(font: &Font, target: &Target) -> BTreeMap<(usize, usize), NodeId> {
    let layer = font.glyph(&target.glyph).and_then(|glyph| glyph.layers.iter().find(|layer| layer.id == target.layer));
    let shapes = layer.map_or(&[][..], |layer| layer.parts(target.side).shapes).iter().enumerate();
    let nodes = shapes.filter_map(|(at, shape)| if let Shape::Path(path) = shape { Some((at, path)) } else { None });
    nodes.flat_map(|(at, path)| path.nodes.iter().enumerate().map(move |(nth, node)| ((at, nth), node.id))).collect()
}

/// The numbers of the texts, rows and tabs, and of the goings.
fn ids(state: &State) -> BTreeSet<u64> {
    let mut ids = BTreeSet::new();
    for doc in DOCS.iter().filter_map(|doc| state.doc(*doc)) {
        ids.extend(doc.tabs().tabs().iter().map(|tab| tab.id()));
        for desk in [false, true].map(|second| doc.desk(second)) {
            ids.insert(desk.visit());
            for text in desk.edit().into_iter().flat_map(|edit| edit.texts().texts()) {
                ids.insert(text.id);
                ids.extend((0..text.rows().len()).filter_map(|row| text.row_id(row)));
            }
        }
    }
    ids
}

impl Document {
    fn first(&self) -> Arc<str> {
        self.font.glyphs.first().map_or("", |glyph| &glyph.name).into()
    }
}

#[test]
fn whatever_is_done_the_state_names_what_is_there() {
    for seed in 0..300 {
        let mut run = Run::new(seed);
        run.check();
        for _ in 0..80 {
            let (nth, second) = (run.dice.below(2), run.dice.flip());
            let font = Arc::clone(&run.docs[nth].font);
            match run.dice.below(20) {
                0 => run.arrange(),
                1 => {
                    let (to, visit) = (run.dice.stand(&font), run.dice.flip().then(|| run.state.next_id()));
                    run.act(nth, Action::Go { doc: DOCS[nth], second, to, visit });
                }
                2 => {
                    let (glyph, one) = (run.dice.name().into(), run.dice.flip());
                    run.act(nth, Action::Glyph { doc: DOCS[nth], second, glyph, one, passes: true });
                }
                3 | 4 => run.change(nth),
                5 => run.there_and_back(nth),
                6..=9 => run.tab(nth),
                _ => run.edit(nth, second),
            }
            run.check();
        }
    }
}

/// An action that changes nothing leaves no state behind, so that who compares two states sees what happened.
#[test]
fn an_action_that_changes_nothing_gives_no_state() {
    let font = Arc::new(some_font(&mut Dice(3)));
    let mut window = Window::new(&font);
    window.texts(vec![Text::new(letters("AB"), Stand::home(&font), 80.0)]);
    let text = window.text(0);
    let acts = [
        EditAct::Rest,
        EditAct::LetGo,
        EditAct::EndDrag,
        EditAct::Sweep,
        EditAct::Step { redo: false, alone: false },
        EditAct::Shift { text, by: 1 },
        EditAct::Write { text, range: 1..1, items: Vec::new() },
        EditAct::Look { text, look: Look::Heights(true) },
        EditAct::Remove(0),
        EditAct::Close,
    ];
    for act in acts {
        assert!(!window.edit(act.clone()), "{act:?}");
    }
    assert!(!window.tab(TabAct::Close(0)) && !window.tab(TabAct::Reopen));
}
