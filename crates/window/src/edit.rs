//! What Edit has on one side: its texts, the letter and the line in use, and what waits for the texts to be shaped ([`Edit`]).

use std::ops::Range;
use std::sync::Arc;

use glyphcraft_model::Font;
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_textlayout::Item;

use crate::names::Names;
use crate::part::{Part, PartAt};
use crate::stand::Stand;
use crate::texts::{Look, Note, Offer, RowId, Spot, Stack, Text, TextId, With, followed};

/// A letter that comes once the texts are shaped, for then alone it can be told which letters they have. There is one at a time,
/// and whatever the person does next ends it.
#[derive(Clone, Debug, PartialEq)]
pub enum Waits {
    /// A letter that another place showed in a word: the word is offered and the letter held in it.
    Word {
        glyph: Arc<str>,
        word: String,
        item: usize,
        features: Vec<String>,
        /// Where it was seen on the axes; `None`: anywhere.
        at: Option<Stand>,
    },
    /// The letter the linked side went to: it is held where a line has it.
    Letter(Arc<str>),
    /// A copy that is to open in its letter, which was brought for it ([`EditAct::OpenPart`]).
    Part(PartAt),
}

impl Waits {
    fn glyph(&self) -> &Arc<str> {
        match self {
            Waits::Word { glyph, .. } | Waits::Letter(glyph) | Waits::Part(PartAt { host: glyph, .. }) => glyph,
        }
    }

    /// The same by the names that glyphs have now; `None` where one of them is gone.
    fn renamed(self, names: &Names<'_>) -> Option<Waits> {
        Some(match self {
            Waits::Word { glyph, word, item, features, at } => Waits::Word { glyph: names.follow(glyph)?, word, item, features, at },
            Waits::Letter(glyph) => Waits::Letter(names.follow(glyph)?),
            Waits::Part(wanted) => Waits::Part(PartAt { host: names.follow(wanted.host)?, base: names.follow(wanted.base)?, ..wanted }),
        })
    }
}

/// The frame of Crop Picture, while it is being placed on the picture behind a letter.
#[derive(Clone, Debug, PartialEq)]
pub struct Crop {
    pub glyph: Arc<str>,
    pub layer: String,
    /// The file of the picture the frame stands on, as the layer stores it.
    pub path: String,
    /// `[x, y, width, height]` in the picture's pixels, from its bottom left.
    pub rect: [f64; 4],
}

/// What a person, or the window for one, does in Edit.
#[derive(Clone, Debug)]
pub enum EditAct {
    /// Items in the place of a range of a text.
    Write {
        text: TextId,
        range: Range<usize>,
        items: Vec<Item>,
    },
    /// The same as a step of its own, and each line break among the items begins a text of its own.
    WriteLines {
        text: TextId,
        range: Range<usize>,
        items: Vec<Item>,
    },
    /// Typing stopped: what is typed next is a step of its own.
    Rest,
    Caret {
        text: TextId,
        anchor: usize,
        cursor: usize,
    },
    Look {
        text: TextId,
        look: Look,
    },
    Measure {
        text: TextId,
        size: f32,
        lead: f32,
    },
    /// The size or the line spacing was let go of: the next one is a step of its own.
    Measured,
    /// A text of the person's, at a place from the top or as the last one. An offered text is theirs from then on.
    Add {
        text: Text,
        at: Option<usize>,
    },
    Twice(TextId),
    Remove(TextId),
    Shift {
        text: TextId,
        by: isize,
    },
    Split(TextId),
    Join(TextId),
    Offer(Offer),
    Keep,
    Close,
    /// The empty texts go; while one types, that with the caret stays.
    Sweep,
    /// The texts of one size get another, which nobody asked for.
    Fit {
        from: f32,
        to: f32,
    },
    /// A line goes to a place on the axes. `visit`: as in [`crate::Action::Go`].
    Move {
        text: TextId,
        row: RowId,
        to: Stand,
        visit: Option<u64>,
    },
    /// It is on its way there, until one of the next two.
    Drag {
        text: TextId,
        row: RowId,
        to: Stand,
        visit: Option<u64>,
    },
    EndDrag,
    CancelDrag,
    /// Undo or, with `redo`, Redo, where that is the turn of the texts ([`Stack::is_next`]).
    /// `alone`: one letter shows without the others, so that the letter that changed is held.
    Step {
        redo: bool,
        alone: bool,
    },
    /// Holds a letter. `letter`: what the layout has there.
    Hold {
        spot: Spot,
        letter: Option<Arc<str>>,
    },
    /// Works in a line without holding a letter of it.
    WorkIn(TextId),
    /// Selects a line as a whole.
    Choose(TextId),
    LetGo,
    Deselect,
    /// The tool that is on types, or no longer: what one has in hand is the caret. The window tells it in every pass.
    Types(bool),
    /// The texts are shaped: this is what stands where the held letter was looked for. Nobody asked for it, so what waits
    /// goes on waiting.
    LaidOut {
        held: Option<Spot>,
        letter: Option<Arc<str>>,
    },
    Wait(Waits),
    StopWaiting,
    /// What waits is set aside for what the window does by itself, which would end it, and goes on waiting afterwards. Meanwhile a
    /// letter of the linked side that is set aside counts as one that waits: nothing goes over there.
    SetAside,
    WaitAgain,
    /// The original of a copy in the held letter, or in what is open in that, opens where the copy stands, or alone. Nothing opens where
    /// neither has such a copy that opens inside the letter at the weight of the line.
    OpenPart(PartAt),
    /// What is open closes, and the glyph over it is edited again.
    ClosePart,
    /// All that is open inside the held letter closes.
    LeavePart,
    /// The offered text is for this letter: it opens as itself, whatever the features of the font make of it.
    ForLetter(Arc<str>),
    /// The text that was offered for a letter is shaped. `plain`: the font made something else of the letter, so the text shows
    /// its letters as they are.
    ForLetterShaped {
        plain: bool,
    },
    /// A side noted its texts in the font.
    Noted(Note),
    /// The frame of Crop Picture is there or goes elsewhere; `None`: it is gone.
    Crop(Option<Crop>),
}

impl EditAct {
    /// Whether the window does it by itself, beside what the person does: a drag that runs and what waits go on.
    fn is_aside(&self) -> bool {
        use EditAct::*;
        matches!(
            self,
            Rest | Measured
                | Fit { .. }
                | Types(_)
                | LaidOut { .. }
                | Wait(_)
                | SetAside
                | WaitAgain
                | ForLetter(_)
                | ForLetterShaped { .. }
                | Noted(_)
                | Crop(_)
        )
    }
}

/// The letter and the line in use.
#[derive(Clone, Debug, Default, PartialEq)]
struct Hand {
    held: Option<Spot>,
    /// The letter that was held last.
    was: Option<Spot>,
    /// The text of the letter one let go of: it stays the one in use, until a click beside all of them.
    last: Option<TextId>,
    /// The line that is selected as a whole.
    chosen: Option<TextId>,
    /// The line that was in use last, and its place among the lines from the top.
    used: Option<(TextId, usize)>,
    /// The row that was in use last.
    row: Option<RowId>,
    /// The held letter, else the one that was held last.
    letter: Option<Arc<str>>,
    /// What is open inside the held letter.
    part: Option<Part>,
    /// What one has in hand is the caret.
    types: bool,
    /// A text is offered, and this was held before it was.
    before: Option<Option<Spot>>,
}

/// What Edit has on one side of the window in one font.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Edit {
    texts: Stack,
    hand: Hand,
    waits: Option<Waits>,
    /// What waited, while it is set aside ([`EditAct::SetAside`]).
    aside: Option<Waits>,
    /// The offered text is for this letter, and is not shaped yet ([`EditAct::ForLetter`]).
    offered_for: Option<(TextId, Arc<str>)>,
    crop: Option<Crop>,
}

impl Edit {
    /// Edit with the texts of a font that is opened. The line in use is the first one. `asked`: the letter the side showed.
    pub(crate) fn new(texts: Stack, asked: &str, font: &Font) -> Edit {
        let mut edit = Edit { texts, ..Edit::default() };
        let named = |item: &Item| if let Item::Glyph { name, .. } = item { Some(Arc::clone(name)) } else { None };
        let there: Vec<Arc<str>> = edit.text().into_iter().flat_map(|text| text.items.items()).filter_map(named).collect();
        let mut has = there.iter().filter(|name| font.glyph(name).is_some());
        edit.hand.letter = there.iter().find(|name| &***name == asked && font.glyph(name).is_some()).or_else(|| has.next()).cloned();
        edit.note_use();
        edit
    }

    pub fn texts(&self) -> &Stack {
        &self.texts
    }

    pub fn held(&self) -> Option<Spot> {
        self.hand.held
    }

    /// The letter that was held last.
    pub fn was(&self) -> Option<Spot> {
        self.hand.was
    }

    /// The held letter, else the one that was held last.
    pub fn letter(&self) -> Option<&Arc<str>> {
        self.hand.letter.as_ref()
    }

    pub fn crop(&self) -> Option<&Crop> {
        self.crop.as_ref()
    }

    /// What is open inside the held letter.
    pub fn part(&self) -> Option<&Part> {
        self.hand.part.as_ref()
    }

    /// The glyph one works on: what is open inside the held letter, else the letter.
    pub fn glyph(&self) -> Option<&Arc<str>> {
        self.part().and_then(Part::glyph).or_else(|| self.letter())
    }

    pub fn types(&self) -> bool {
        self.hand.types
    }

    pub fn waits(&self) -> Option<&Waits> {
        self.waits.as_ref()
    }

    /// The offered text that is for one letter, until it is shaped.
    pub fn offered_for(&self) -> Option<(TextId, &Arc<str>)> {
        self.offered_for.as_ref().map(|(text, glyph)| (*text, glyph))
    }

    /// The line in use: that of the letter one holds or let go of last. `None` after a click beside all lines.
    pub fn in_use(&self) -> Option<TextId> {
        self.hand.held.map(|spot| spot.text).or(self.hand.last).filter(|id| self.texts.get(*id).is_some())
    }

    /// The text one works in: the one in use, else the one that was last, or that now stands in its place, else the first one.
    pub fn text(&self) -> Option<&Text> {
        let last = || self.hand.used.and_then(|(id, at)| self.texts.get(id).or_else(|| self.texts.texts().take(at + 1).last()));
        self.in_use().and_then(|id| self.texts.get(id)).or_else(last).or_else(|| self.texts.texts().next())
    }

    /// The row of a text that counts for it: that of the held letter, else of the caret while one types, else the one used last.
    pub fn row_in(&self, text: &Text) -> usize {
        let held = self.hand.held.filter(|spot| spot.text == text.id).map(|spot| text.row_of(spot.item));
        let caret = || self.hand.types.then(|| text.row_of(text.items.cursor()));
        held.or_else(caret).or_else(|| text.row_with(self.hand.row?)).unwrap_or(0)
    }

    /// The line and row whose place on the axes is that of the side, also while no line is in use: then it is the one that was
    /// in use last.
    pub fn line_in_use(&self) -> Option<(TextId, RowId)> {
        let text = self.text()?;
        Some((text.id, text.row_id(self.row_in(text))?))
    }

    /// Where that line stands.
    pub fn stand(&self) -> Option<&Stand> {
        let text = self.text()?;
        Some(text.at_of(self.row_in(text)))
    }

    /// The line that is selected as a whole.
    pub fn whole_line(&self) -> Option<TextId> {
        self.hand.chosen.filter(|id| self.hand.held.is_none() && self.in_use() == Some(*id))
    }

    fn strip_id(&self) -> Option<TextId> {
        self.texts.strip().map(|offer| offer.text.id)
    }

    fn item_at(&self, spot: Spot) -> Option<&Item> {
        self.texts.get(spot.text)?.items.items().get(spot.item)
    }

    /// Whether the linked side goes over to the letter of this one, which `act` made of `before`: where it is another letter, and
    /// where one was picked, though it be the same again. A letter that came from there does not go back, and while one from there
    /// waits nothing does: what the person does ends the wait, so the rest is what the window corrects.
    pub(crate) fn leads(&self, before: &Edit, act: &EditAct) -> bool {
        let picked = match act {
            EditAct::Hold { spot, .. } => self.can_hold(*spot),
            // Each offered text has a new number, so what is held in it was picked with it.
            EditAct::Offer(_) => self.hand.held.is_some_and(|held| Some(held.text) == self.strip_id()),
            _ => false,
        };
        let waits = [&self.waits, &self.aside].into_iter().any(|waits| matches!(waits, Some(Waits::Letter(_))));
        let answers = matches!((&before.waits, &self.hand.letter), (Some(Waits::Letter(asked)), Some(now)) if asked == now);
        !waits && !answers && (picked || self.hand.letter != before.hand.letter)
    }

    fn can_hold(&self, spot: Spot) -> bool {
        self.texts.get(spot.text).is_some_and(|text| spot.item <= text.items.len())
    }

    /// The linked side went over to the letter `name`.
    pub(crate) fn lead(&mut self, name: &Arc<str>) {
        // Of several letters that came during a wait the last one counts. The press that opened a word or a copy chose its letter too.
        if self.waits.as_ref().is_some_and(|waits| !matches!(waits, Waits::Letter(_)) && waits.glyph() == name) {
            return;
        }
        let there = self.hand.held.is_some() && self.hand.letter.as_ref() == Some(name);
        self.waits = (!there).then(|| Waits::Letter(Arc::clone(name)));
    }

    /// `data`: the glyph data of the font, for how a copy opens in its letter.
    pub(crate) fn act(&mut self, act: &EditAct, with: &mut With<'_>, data: Option<&GlyphData>) {
        let goes_on = matches!(act, EditAct::Drag { text, row, .. } if self.texts.dragged() == Some((*text, *row)));
        // The window sends these in every pass, and mostly they have nothing to do.
        let idle = match act {
            EditAct::Sweep => !self.texts.litter(self.stays()),
            EditAct::EndDrag => self.texts.dragged().is_none(),
            _ => false,
        };
        if !act.is_aside() && !goes_on && !idle {
            if !matches!(act, EditAct::CancelDrag) {
                self.end_drag(with);
            }
            if !matches!(act, EditAct::Sweep) {
                self.waits = None;
            }
        }
        let before = self.hand.held.and_then(|spot| self.item_at(spot)).cloned();
        let inside = (self.hand.held, self.hand.letter.clone());
        self.run(act, with, data);
        self.keep_held();
        let now = self.hand.held.and_then(|spot| self.item_at(spot));
        if !matches!(act, EditAct::Hold { .. } | EditAct::LaidOut { .. })
            && now != before.as_ref()
            && let Some(Item::Glyph { name, .. }) = now
        {
            let name = Arc::clone(name);
            self.show_letter(Some(&name), with.font);
        }
        self.keep_part(act, &inside, with.font, data);
        self.note_use();
    }

    /// What is open stays while its letter is held, also where the texts change around that or the line goes elsewhere. It closes with
    /// any other letter, though it be the same one at another place.
    fn keep_part(&mut self, act: &EditAct, (spot, letter): &(Option<Spot>, Option<Arc<str>>), font: &Font, data: Option<&GlyphData>) {
        use EditAct::*;
        if self.hand.part.is_none() {
            return;
        }
        let picks = matches!(act, Hold { .. } | Offer(_) | Keep | Close | Add { .. } | Twice(_) | Remove(_) | WorkIn(_));
        if self.hand.held.is_none() || self.hand.letter != *letter || (picks && self.hand.held != *spot) {
            self.hand.part = None;
        }
        self.tend_part(font, data);
    }

    /// The master the line in use stands at; `None` between two of them.
    fn master(&self, font: &Font) -> Option<String> {
        self.stand()?.clone().settled(font).master().map(str::to_string)
    }

    /// Of what is open the levels stay that the font still has where the line stands now. Between two drawings all of them do.
    fn tend_part(&mut self, font: &Font, data: Option<&GlyphData>) {
        self.hand.part = self.hand.part.take().and_then(|part| part.known(font));
        if self.hand.part.is_none() {
            return;
        }
        let (Some(master), Some(letter)) = (self.master(font), self.hand.letter.clone()) else { return };
        if font.glyph(&letter).is_some() {
            self.hand.part = self.hand.part.take().and_then(|part| part.tended(font, &letter, &master, data));
        }
    }

    fn opened(&self, wanted: &PartAt, font: &Font, data: Option<&GlyphData>) -> Option<Part> {
        let (Some(_), Some(master), Some(letter)) = (self.hand.held, self.master(font), &self.hand.letter) else { return None };
        Part::opened(self.hand.part.as_ref(), wanted, font, letter, &master, data)
    }

    /// Whether [`EditAct::OpenPart`] would open the copy: it is in the held letter, or in what is open in that, and opens inside it by
    /// the glyph data of the font.
    pub fn can_open(&self, wanted: &PartAt, font: &Font, data: Option<&GlyphData>) -> bool {
        self.opened(wanted, font, data).is_some()
    }

    fn run(&mut self, act: &EditAct, with: &mut With<'_>, data: Option<&GlyphData>) {
        match act {
            EditAct::Write { text, range, items } => {
                self.write(*text, range.clone(), items.clone(), with);
            }
            EditAct::WriteLines { text, range, items } => {
                self.texts.rest();
                if self.write(*text, range.clone(), items.clone(), with) && items.contains(&Item::LineBreak) {
                    let end = self.texts.get(*text).map_or(range.start, |text| text.items.cursor());
                    if let Some(last) = self.texts.part(with, *text, range.start..end.max(range.start)) {
                        self.work_in(last);
                    }
                }
                self.texts.rest();
            }
            EditAct::Rest => self.texts.rest(),
            EditAct::Caret { text, anchor, cursor } => self.texts.caret(with, *text, *anchor, *cursor),
            EditAct::Look { text, look } => self.texts.look(with, *text, look),
            EditAct::Measure { text, size, lead } => {
                if self.adopt(*text, with) {
                    // The step that made it the person's has it.
                    self.texts.look(with, *text, &Look::Size(*size, *lead));
                } else {
                    self.texts.measure(with, *text, *size, *lead);
                }
            }
            EditAct::Measured => self.texts.measured(),
            EditAct::Add { text, at } => {
                self.keep(with);
                if let Some(new) = self.texts.add(with, text, *at) {
                    self.work_in(new);
                }
            }
            EditAct::Twice(text) => {
                self.adopt(*text, with);
                if let Some(new) = self.texts.twice(with, *text) {
                    self.work_in(new);
                }
            }
            EditAct::Remove(text) if self.strip_id() == Some(*text) => self.close(with),
            EditAct::Remove(text) => {
                if let Some(next) = self.texts.remove(with, *text) {
                    self.work_in(next);
                }
            }
            EditAct::Shift { text, by } => self.texts.shift(with, *text, *by),
            EditAct::Split(text) => {
                if let Some(new) = self.texts.split(with, *text) {
                    self.work_in(new);
                }
            }
            EditAct::Join(text) => {
                if let Some((over, _)) = self.texts.join(with, *text) {
                    self.work_in(over);
                }
            }
            EditAct::Offer(offer) => {
                if self.texts.strip().is_none() {
                    self.hand.before = Some(self.hand.held);
                }
                if let Some(spot) = self.texts.offer(with, offer) {
                    self.hold(spot);
                }
            }
            EditAct::Keep => self.keep(with),
            EditAct::Close => self.close(with),
            EditAct::Sweep => self.sweep(with),
            EditAct::Fit { from, to } => self.texts.fit(with, *from, *to),
            EditAct::Move { text, row, to, .. } if self.has(*text, *row) => {
                self.work_in(*text);
                if let Some(row) = self.texts.move_to(with, *text, *row, to.clone()) {
                    self.go_on_in(*text, row, with);
                }
            }
            EditAct::Drag { text, row, to, .. } if self.has(*text, *row) => {
                self.work_in(*text);
                self.texts.drag_to(with, *text, *row, to.clone());
            }
            // The line is gone by now.
            EditAct::Move { .. } | EditAct::Drag { .. } => {}
            EditAct::EndDrag => {}
            EditAct::CancelDrag => self.texts.cancel_drag(),
            EditAct::Step { redo, alone } => self.step(*redo, *alone, with),
            EditAct::Hold { spot, letter } => {
                if self.can_hold(*spot) {
                    self.hold(*spot);
                    self.show_letter(letter.as_ref(), with.font);
                }
            }
            EditAct::WorkIn(text) => self.work_in(*text),
            EditAct::Choose(text) => {
                if self.texts.get(*text).is_some() {
                    self.let_go();
                    self.work_in(*text);
                    self.hand.chosen = Some(*text);
                }
            }
            EditAct::LetGo => self.let_go(),
            EditAct::Deselect => (self.hand.held, self.hand.last, self.hand.chosen) = (None, None, None),
            EditAct::Types(on) => self.hand.types = *on,
            EditAct::LaidOut { held, letter } => {
                if let Some(spot) = held.filter(|spot| self.item_at(*spot).is_some()) {
                    self.hold(spot);
                }
                self.show_letter(letter.as_ref(), with.font);
            }
            EditAct::Wait(waits) => self.waits = Some(waits.clone()),
            EditAct::StopWaiting => {}
            EditAct::SetAside => {
                let now = self.waits.take();
                self.aside = self.aside.take().or(now);
            }
            EditAct::WaitAgain => {
                if let Some(waits) = self.aside.take() {
                    self.waits = Some(waits);
                }
            }
            EditAct::OpenPart(wanted) => {
                if let Some(part) = self.opened(wanted, with.font, data) {
                    self.hand.part = Some(part);
                }
            }
            EditAct::ClosePart => self.hand.part = self.hand.part.take().and_then(Part::closed),
            EditAct::LeavePart => self.hand.part = None,
            EditAct::ForLetter(glyph) => self.offered_for = self.strip_id().map(|id| (id, Arc::clone(glyph))),
            EditAct::ForLetterShaped { plain } => {
                if let Some((text, _)) = self.offered_for.take().filter(|_| *plain) {
                    self.texts.look(with, text, &Look::Plain(true));
                }
            }
            EditAct::Noted(note) => self.texts.follow_record(with.font, note),
            EditAct::Crop(crop) => self.crop = crop.clone(),
        }
    }

    /// The number asked for the going that `act` is; `None` for one that takes no line of these anywhere.
    pub(crate) fn goes(&self, act: &EditAct) -> Option<Option<u64>> {
        match act {
            EditAct::Move { text, row, visit, .. } | EditAct::Drag { text, row, visit, .. } if self.has(*text, *row) => Some(*visit),
            _ => None,
        }
    }

    fn has(&self, text: TextId, row: RowId) -> bool {
        self.texts.get(text).is_some_and(|text| text.row_with(row).is_some())
    }

    fn write(&mut self, text: TextId, range: Range<usize>, items: Vec<Item>, with: &mut With<'_>) -> bool {
        self.texts.write(with, text, range, items)
    }

    /// The letter of the side is `name`, unless the font has no such letter: a text can name one that is gone.
    fn show_letter(&mut self, name: Option<&Arc<str>>, font: &Font) {
        if let Some(name) = name.filter(|name| font.glyph(name).is_some()) {
            self.hand.letter = Some(Arc::clone(name));
        }
    }

    fn hold(&mut self, spot: Spot) {
        (self.hand.held, self.hand.was, self.hand.chosen) = (Some(spot), Some(spot), None);
    }

    fn let_go(&mut self) {
        self.hand.last = self.hand.held.take().map(|spot| spot.text).or(self.hand.last);
        self.hand.chosen = None;
    }

    fn work_in(&mut self, id: TextId) {
        if self.in_use() != Some(id) && self.texts.get(id).is_some() {
            (self.hand.held, self.hand.last) = (None, Some(id));
        }
    }

    /// The person changes something about a line: an offered one is theirs from then on. Whether it was offered.
    fn adopt(&mut self, id: TextId, with: &mut With<'_>) -> bool {
        let offered = self.strip_id() == Some(id);
        if offered {
            self.keep(with);
        }
        self.work_in(id);
        offered
    }

    fn keep(&mut self, with: &mut With<'_>) {
        self.texts.keep(with);
    }

    /// The offered text goes. The letter from before is held again, unless one of the texts is held by now.
    fn close(&mut self, with: &mut With<'_>) {
        let before = self.hand.before;
        if self.texts.close(with).is_some() && self.hand.held.is_none_or(|spot| self.item_at(spot).is_none()) {
            self.hand.held = before.flatten().filter(|spot| self.item_at(*spot).is_some()).or_else(|| self.first_letter());
            self.hand.was = self.hand.held.or(self.hand.was);
        }
    }

    /// The text that stays though it is empty: that with the caret, while one types.
    fn stays(&self) -> Option<TextId> {
        self.in_use().filter(|_| self.hand.types)
    }

    /// An empty line goes when one leaves it.
    fn sweep(&mut self, with: &mut With<'_>) {
        let stays = self.stays();
        // Of an empty line one was in, the end of the one over it is held.
        let empty = |id: &TextId| Some(*id) != stays && self.texts.get(*id).is_some_and(|text| text.items.is_empty());
        let left = self.hand.held.map(|spot| spot.text).filter(empty);
        let over = left.and_then(|id| self.texts.beside(id, -1)).filter(|text| !text.items.is_empty());
        let over = over.map(|text| Spot { text: text.id, item: text.items.len().saturating_sub(1), nth: 0 });
        self.texts.sweep(with, stays);
        if let Some(spot) = over {
            self.hold(spot);
        }
    }

    fn end_drag(&mut self, with: &mut With<'_>) {
        if let Some((id, row)) = self.texts.end_drag(with) {
            self.go_on_in(id, row, with);
        }
    }

    /// The font changes: what was dragged was a value in the font as it was.
    pub(crate) fn settle(&mut self) {
        if let Some((_, row)) = self.texts.settle_drag() {
            self.hand.row = Some(row);
            self.note_use();
        }
    }

    /// The row `row` of a line stands where one went: what was held, or the caret, goes over to it from another row of the line,
    /// as far from its beginning.
    fn go_on_in(&mut self, id: TextId, row: RowId, with: &mut With<'_>) {
        self.hand.row = Some(row);
        let Some(text) = self.texts.get(id) else { return };
        let (Some(there), rows) = (text.row_with(row), text.rows()) else { return };
        let Some(to) = rows.get(there).cloned() else { return };
        let over = |item: usize| rows.get(text.row_of(item)).filter(|from| **from != to).map(|from| to.start + item.saturating_sub(from.start));
        let held = self.hand.held.filter(|spot| spot.text == id).and_then(|spot| Some((spot, over(spot.item)?)));
        let caret = if self.hand.types { over(text.items.cursor()) } else { None };
        if let Some((spot, item)) = held {
            self.hand.held = Some(Spot { item: item.min(to.end.saturating_sub(1)).max(to.start), ..spot });
        }
        if let Some(caret) = caret.map(|caret| caret.min(to.end)) {
            self.texts.caret(with, id, caret, caret);
        }
    }

    /// Takes a step of the texts back or does it again. The held letter stays the same one, unless one that shows `alone` would hide
    /// what the step changed.
    fn step(&mut self, redo: bool, alone: bool, with: &mut With<'_>) {
        let written = alone.then(|| self.texts.letters_in_order());
        let before = self.hand.held.and_then(|spot| Some((spot, self.texts.get(spot.text)?.items.items().to_vec())));
        let all = before.as_ref().map(|_| self.texts.letters_in_order());
        let used = self.in_use().and_then(|id| self.texts.texts().position(|text| text.id == id));
        let done = if redo { self.texts.redo(with) } else { self.texts.undo(with) };
        if !done {
            return;
        }
        if let Some(spot) = written.and_then(|before| self.texts.changed_since(&before)) {
            self.hold(spot);
            return;
        }
        // A line that was broken in two or joined: the letters are the same ones in the same order, in other lines.
        if let Some((spot, all)) = self.hand.held.zip(all) {
            let now = self.texts.letters_in_order();
            let same = all.len() == now.len() && all.iter().zip(&now).all(|(a, b)| a.2 == b.2);
            let at = all.iter().position(|(text, item, _)| (*text, *item) == (spot.text, spot.item)).filter(|_| same);
            if let Some((text, item, _)) = at.and_then(|at| now.get(at)) {
                self.hand.held = Some(Spot { text: *text, item: *item, nth: spot.nth });
                return;
            }
        }
        // The held letter is known by its place in the text, which the step may have moved.
        if let Some((spot, before)) = before
            && let Some(text) = self.texts.get(spot.text)
        {
            self.hand.held = Some(Spot { item: followed(&before, text.items.items(), spot.item), ..spot });
        }
        // The line one worked in went with the step: the one over it is in use.
        if let Some(at) = used.filter(|_| self.hand.held.is_none() && self.in_use().is_none()) {
            let next = self.texts.texts().nth(at.saturating_sub(1)).map(|text| text.id);
            if let Some(next) = next {
                self.work_in(next);
            }
        }
    }

    /// The first letter from the top.
    fn first_letter(&self) -> Option<Spot> {
        self.texts.texts().find_map(|text| {
            let item = text.items.items().iter().position(|item| *item != Item::LineBreak)?;
            Some(Spot { text: text.id, item, nth: 0 })
        })
    }

    /// Whatever became of the texts, the hand names what is there: of a text that is gone the first letter from the top is
    /// held, and of a letter that is gone the nearest one, or the end of the text while one types.
    fn keep_held(&mut self) {
        let hand = &self.hand;
        let there = |id: &TextId| self.texts.get(*id).is_some();
        let held = match hand.held {
            Some(spot) => match self.texts.get(spot.text) {
                None => self.first_letter(),
                Some(text) if spot.item < text.items.len() => Some(spot),
                Some(text) if hand.types || text.items.is_empty() => Some(Spot { item: text.items.len(), nth: 0, ..spot }),
                Some(text) => {
                    let last = text.items.items().iter().rposition(|item| *item != Item::LineBreak);
                    Some(Spot { item: last.unwrap_or(0), nth: 0, ..spot })
                }
            },
            None => None,
        };
        let spot = |spot: &Spot| self.texts.get(spot.text).is_some_and(|text| spot.item <= text.items.len());
        let was = hand.was.filter(spot);
        let (last, chosen) = (hand.last.filter(there), hand.chosen.filter(there));
        let before = hand.before.filter(|_| self.texts.strip().is_some()).map(|held| held.filter(spot));
        (self.hand.held, self.hand.was, self.hand.last, self.hand.chosen, self.hand.before) = (held, was, last, chosen, before);
        let strip = self.strip_id();
        self.offered_for = self.offered_for.take().filter(|(text, _)| Some(*text) == strip);
    }

    /// Remembers the line in use, for when none is. A line that is gone gives way to the one in its place.
    fn note_use(&mut self) {
        if let Some((id, row)) = self.line_in_use() {
            self.hand.row = Some(row);
            self.hand.used = self.texts.texts().position(|text| text.id == id).map(|at| (id, at));
        }
    }

    pub(crate) fn texts_mut(&mut self) -> &mut Stack {
        &mut self.texts
    }

    pub(crate) fn rename(&mut self, names: &Names<'_>) {
        self.texts.rename(names);
        for waits in [&mut self.waits, &mut self.aside] {
            *waits = waits.take().and_then(|waits| waits.renamed(names));
        }
        self.hand.part = self.hand.part.take().and_then(|part| part.renamed(names));
        self.hand.letter = self.hand.letter.take().and_then(|letter| names.follow(letter));
        self.offered_for = self.offered_for.take().and_then(|(text, glyph)| Some((text, names.follow(glyph)?)));
        self.crop = self.crop.take().and_then(|crop| Some(Crop { glyph: names.follow(crop.glyph)?, ..crop }));
    }

    /// The font is `font`: the letter of the side and what waits are ones it has.
    pub(crate) fn drop_gone(&mut self, font: &Font, data: Option<&GlyphData>) {
        let has = |name: &Arc<str>| font.glyph(name).is_some();
        self.hand.letter = self.hand.letter.take().filter(has);
        if self.hand.letter.is_none() {
            self.hand.part = None;
        }
        self.tend_part(font, data);
        for waits in [&mut self.waits, &mut self.aside] {
            *waits = waits.take().filter(|waits| has(waits.glyph()));
        }
        self.offered_for = self.offered_for.take().filter(|(_, glyph)| has(glyph));
        self.crop = self.crop.take().filter(|crop| has(&crop.glyph));
    }
}
