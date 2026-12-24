//! The list of letters in a left pane: a field to find one, the sets, and the letters in sections.
//!
//! The rows are laid out once per change of the list's width, set, search or glyphs; drawing touches only the rows in
//! view, so a font of tens of thousands of letters scrolls like a small one.

use std::rc::Rc;
use std::sync::Arc;

use craft::ui::contract::Entry as Choice;
use craft::ui::runtime::env::Env;
use egui::{Align, Align2, Layout, Rect, Role, Sense, Ui, WidgetInfo, pos2, vec2};
use glyphcraft_model::ColorLabel;

use super::cell::{self, Cell};
use super::doc::Doc;
use super::ink::Ink;
use super::order::{Kind, Order};
use super::store::View;
use crate::places::kit::panel::{Number, Slider, Turn};
use crate::places::kit::{self, say};
use crate::places::tokens::{Look, bold, font, gap, part, size};

craft::ui::words! {
    /// The words of the list of letters.
    pub struct LetterWords {
        find: "glyphcraftLetters.find" = "Find glyph";
        sets: "glyphcraftLetters.sets" = "Which glyphs";
        all: "glyphcraftLetters.all" = "All glyphs";
        found: "glyphcraftLetters.found" = "Found";
        built: "glyphcraftLetters.built" = "Built with {letter}";
        beside: "glyphcraftLetters.beside" = "On the same base glyph";
        nothing: "glyphcraftLetters.nothing" = "Nothing found";
        empty: "glyphcraftLetters.empty" = "No glyphs";
        upper: "glyphcraftLetters.upper" = "Capitals";
        lower: "glyphcraftLetters.lower" = "Lowercase";
        letter: "glyphcraftLetters.letter" = "Letters";
        figure: "glyphcraftLetters.figure" = "Figures";
        punctuation: "glyphcraftLetters.punctuation" = "Punctuation";
        symbol: "glyphcraftLetters.symbol" = "Symbols";
        blank: "glyphcraftLetters.blank" = "Spaces";
        upper_accented: "glyphcraftLetters.upperAccented" = "Accented capitals";
        lower_accented: "glyphcraftLetters.lowerAccented" = "Accented lowercase";
        alternate: "glyphcraftLetters.alternate" = "Alternates";
        mark: "glyphcraftLetters.mark" = "Marks";
        other: "glyphcraftLetters.other" = "Others";
        to_check: "glyphcraftLetters.toCheck" = "To check";
        redraw: "glyphcraftLetters.redraw" = "To redraw";
        done: "glyphcraftLetters.done" = "Done";
        no_mark: "glyphcraftLetters.noMark" = "No mark";
        glyph_size: "glyphcraftLetters.glyphSize" = "Glyph size";
        reset_size: "glyphcraftLetters.resetSize" = "Reset Size";
    }
}

impl LetterWords {
    pub fn kind(&self, kind: Kind) -> &str {
        match kind {
            Kind::Upper => self.upper.as_str(),
            Kind::Lower => self.lower.as_str(),
            Kind::Letter => self.letter.as_str(),
            Kind::Figure => self.figure.as_str(),
            Kind::Punctuation => self.punctuation.as_str(),
            Kind::Symbol => self.symbol.as_str(),
            Kind::Blank => self.blank.as_str(),
            Kind::UpperAccented => self.upper_accented.as_str(),
            Kind::LowerAccented => self.lower_accented.as_str(),
            Kind::Alternate => self.alternate.as_str(),
            Kind::Mark => self.mark.as_str(),
            Kind::Other => self.other.as_str(),
        }
    }

    /// What the search for `text` finds, each part under its title. Without anything there is one, empty.
    pub fn finds(&self, doc: &Doc, text: &str, limit: usize) -> Vec<(String, Vec<usize>)> {
        let found = doc.order.find(text, limit);
        let title = if found.letters.is_empty() { &self.nothing } else { &self.found };
        let of = found.of.and_then(|at| doc.order.entries.get(at)).map(|e| doc.show(&e.name)).unwrap_or_default();
        let more = [(self.built.as_str().replace("{letter}", &of), found.built), (self.beside.as_str().to_string(), found.beside)];
        let mut out = vec![(title.as_str().to_string(), found.letters)];
        out.extend(more.into_iter().filter(|(_, list)| !list.is_empty()));
        out
    }

    pub fn mark(&self, mark: usize) -> &str {
        match mark {
            0 => self.to_check.as_str(),
            1 => self.redraw.as_str(),
            _ => self.done.as_str(),
        }
    }
}

/// The colour labels the three marks are kept as, in the order of [`Look::marks`]: what `glyph.setColorLabel` takes.
pub const MARK_LABELS: [&str; 3] = ["orange", "red", "darkGreen"];

/// Which of the three marks a glyph's colour label reads as.
pub fn mark_of(label: Option<&ColorLabel>) -> Option<usize> {
    match label? {
        ColorLabel::Index(0) => Some(1),
        ColorLabel::Index(1..=3) => Some(0),
        ColorLabel::Index(4 | 5) => Some(2),
        _ => None,
    }
}

/// Which letters the list shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Set {
    #[default]
    All,
    Kind(Kind),
    Mark(usize),
}

/// The size a letter is drawn at, the caption under it, a section's title.
const LETTER: f32 = 48.0;
const CAPTION: f32 = 15.0;
const HEAD: f32 = 28.0;
const SIDE: f32 = 10.0;
/// Most letters a search shows.
const FOUND: usize = 500;
/// The sizes of the letters in the panel Glyphs, in points to the em, the one it has at first and the common ones.
const SIZES: std::ops::RangeInclusive<f32> = 14.0..=96.0;
const USUAL: f32 = 28.0;
const COMMON: [f64; 5] = [20.0, 28.0, 36.0, 48.0, 72.0];

struct Place {
    /// The place in the order.
    entry: usize,
    x: f32,
    width: f32,
}

enum Row {
    Head { y: f32, title: String, count: usize },
    Letters { y: f32, cells: Vec<Place> },
}

impl Row {
    fn y(&self) -> f32 {
        match self {
            Row::Head { y, .. } | Row::Letters { y, .. } => *y,
        }
    }
}

/// What the rows were laid out for.
#[derive(Clone, PartialEq)]
struct Laid {
    order: usize,
    width: u32,
    set: Set,
    find: String,
    /// The marks follow the font.
    revision: u64,
    captions: bool,
    size: u32,
}

/// The list's state: one per place that shows it.
#[derive(Default)]
pub struct Letters {
    pub set: Set,
    pub find: String,
    rows: Vec<Row>,
    height: f32,
    laid: Option<Laid>,
    /// Bring the held letter into view in the next pass.
    reveal: Option<Arc<str>>,
    /// The letter last held here, to notice when it changes from outside.
    held: Option<Arc<str>>,
    /// The field wants the keyboard.
    pub focus_find: bool,
    /// The size of the letters in points to the em, where it can be changed ([`Letters::panel`]).
    points: Option<f32>,
    /// How far down the list is scrolled.
    offset: f32,
    /// The letter that keeps its height through a change of size: its place in the order, and how far below the top of
    /// what one sees its row stands.
    anchor: Option<(usize, f32)>,
}

/// What the list draws under a letter.
pub type Caption<'a> = &'a dyn Fn(&View, &str) -> String;

impl Letters {
    /// Draws the list in what is left of `ui`; returns the letter that was pressed, or the first one found when
    /// Enter was. Without `caption` the letters
    /// stand closer and have nothing under them.
    pub fn show(&mut self, ui: &mut Ui, view: &View, ink: &Ink, held: &Arc<str>, caption: Option<Caption<'_>>) -> Option<Arc<str>> {
        let words = Env::of(ui).words::<LetterWords>();
        let width = ui.available_width();
        let top = ui.cursor().min;
        let id = ui.scope_id();
        let field = Rect::from_min_size(top + vec2(gap::M, gap::M), vec2(width - 2.0 * gap::M, 30.0));
        let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
        let typed = kit::find(ui, field, id.with("find"), words.find.as_str(), &mut self.find, self.focus_find);
        self.focus_find &= !typed.has_focus;
        // Enter takes the best of what was found.
        let first = if enter && typed.has_focus { view.doc.order.search(&self.find, 1).first().copied() } else { None };
        let first = first.and_then(|at| view.doc.order.entries.get(at)).map(|entry| Arc::clone(&entry.name));
        ui.allocate_space(vec2(width, gap::M + 30.0 + gap::S));
        crate::places::inset(ui, gap::S, |ui| self.sets(ui, view, &words));
        ui.add_space(6.0);
        let rule = ui.cursor().top();
        ui.painter().hline(ui.max_rect().x_range(), rule, Look::of(ui).rule());
        ui.add_space(1.0);
        self.lay_out(view, width, &words, caption.is_some());
        if self.held.as_ref() != Some(held) {
            self.held = Some(Arc::clone(held));
            self.reveal.get_or_insert_with(|| Arc::clone(held));
        }
        self.rows(ui, view, ink, held, caption).or(first)
    }

    /// [`Letters::show`] over a bottom row with the size of the letters.
    pub fn panel(&mut self, ui: &mut Ui, view: &View, ink: &Ink, held: &Arc<str>, caption: Option<Caption<'_>>) -> Option<Arc<str>> {
        let words = Env::of(ui).words::<LetterWords>();
        let points = *self.points.get_or_insert(USUAL);
        let all = ui.available_rect_before_wrap();
        let line = (all.bottom() - part::foot()).max(all.top());
        let above = Rect::from_min_max(all.min, pos2(all.right(), line));
        let picked = kit::part(ui, above, "list", Layout::top_down(Align::Min), |ui| self.show(ui, view, ink, held, caption));
        let look = Look::of(ui);
        ui.painter().hline(all.x_range(), line + 0.5, look.rule());
        let under = Rect::from_min_max(pos2(all.left() + part::SIDE, line + 1.0), pos2(all.right() - part::SIDE, all.bottom()));
        let under = Rect::from_center_size(under.center(), vec2(under.width(), part::field()));
        let number = Number::new(words.glyph_size.as_str(), Some(f64::from(points)))
            .range(f64::from(*SIZES.start())..=f64::from(*SIZES.end()))
            .decimals(0)
            .common(&COMMON);
        let turn = Slider::new(number).usual(f64::from(USUAL), words.reset_size.as_str()).show_in(ui, under);
        if let Some(Turn::To(to) | Turn::Done(to) | Turn::Put(to)) = turn {
            self.resize(view, held, to as f32);
        }
        ui.allocate_rect(all, Sense::hover());
        picked
    }

    fn letter(&self) -> f32 {
        self.points.unwrap_or(LETTER)
    }

    /// A new size for the letters; the one at `held` keeps its height while it is in view.
    fn resize(&mut self, view: &View, held: &str, to: f32) {
        if self.points.is_none() || !to.is_finite() {
            return;
        }
        let y = self.row_of(&view.doc.order, held);
        if let Some((at, y)) = view.doc.order.at.get(held).copied().zip(y)
            && y >= self.offset
        {
            self.anchor = Some((at, y - self.offset));
        }
        self.points = Some(to.clamp(*SIZES.start(), *SIZES.end()));
    }

    /// The letters the list shows, the first `most` of them.
    pub fn listed(&self, order: &Order, most: usize) -> Vec<Arc<str>> {
        let cells = self.rows.iter().flat_map(|row| match row {
            Row::Letters { cells, .. } => cells.as_slice(),
            Row::Head { .. } => &[],
        });
        cells.take(most).filter_map(|c| order.entries.get(c.entry)).map(|e| Arc::clone(&e.name)).collect()
    }

    /// The height of a row of letters, and that of the letter in it.
    fn step(&self, captions: bool) -> (f32, f32) {
        let tall = match self.points {
            Some(points) => (points * 1.5).round(),
            None => LETTER,
        };
        (tall + if captions { CAPTION } else { 0.0 } + 2.0, tall)
    }

    fn sets(&mut self, ui: &mut Ui, view: &View, words: &LetterWords) {
        let order = &view.doc.order;
        let mut choices = vec![Choice::new(Set::All, words.all.as_str().to_string())];
        choices.extend(order.sections.iter().map(|(kind, range)| Choice::new(Set::Kind(*kind), format!("{}  {}", words.kind(*kind), range.len()))));
        choices.extend((0..MARK_LABELS.len()).map(|m| Choice::new(Set::Mark(m), words.mark(m).to_string())));
        if let Some(set) = kit::pick(ui, words.sets.as_str(), &self.set, &choices, ui.available_width()) {
            self.set = set;
            self.reveal = self.held.clone();
        }
    }

    /// The letters shown, by section.
    fn shown(&self, view: &View, words: &LetterWords) -> Vec<(String, Vec<usize>)> {
        let order: &Order = &view.doc.order;
        if !self.find.trim().is_empty() {
            return words.finds(&view.doc, &self.find, FOUND);
        }
        match self.set {
            Set::All => order.sections.iter().map(|(k, r)| (words.kind(*k).to_string(), r.clone().collect())).collect(),
            Set::Kind(kind) => {
                order.sections.iter().filter(|(k, _)| *k == kind).map(|(k, r)| (words.kind(*k).to_string(), r.clone().collect())).collect()
            }
            Set::Mark(mark) => {
                let has = |name: &str| view.doc.font.glyph(name).is_some_and(|g| mark_of(g.info.color.as_ref()) == Some(mark));
                let list: Vec<usize> = order.entries.iter().enumerate().filter(|(_, e)| has(&e.name)).map(|(i, _)| i).collect();
                let title = if list.is_empty() { words.empty.as_str() } else { words.mark(mark) };
                vec![(title.to_string(), list)]
            }
        }
    }

    fn lay_out(&mut self, view: &View, width: f32, words: &LetterWords, captions: bool) {
        let marked = matches!(self.set, Set::Mark(_));
        let laid = Laid {
            order: Rc::as_ptr(&view.doc.order) as usize,
            width: width.to_bits(),
            set: self.set,
            find: self.find.clone(),
            revision: if marked { view.doc.revision } else { 0 },
            captions,
            size: self.letter().to_bits(),
        };
        if self.laid.as_ref() == Some(&laid) {
            return;
        }
        self.laid = Some(laid);
        self.rows.clear();
        let room = (width - 2.0 * SIDE).max(self.letter());
        // Whole points where the size changes, so that letters do not tremble.
        let column = match self.points {
            Some(points) => (points * 1.5).round().min(room.floor()),
            None => room / (room / (LETTER * 0.94)).floor().max(1.0),
        };
        let scale = self.scale(view);
        // The advance as drawn at the weight the font starts from: reading it costs no outline, and the rows stay
        // where they are when the weight changes.
        let start = view.doc.weights.get(view.doc.start).and_then(|w| w.drawn.clone());
        let advance = |entry: usize| -> f32 {
            let glyph = view.doc.order.entries.get(entry).and_then(|e| view.doc.font.glyph(&e.name));
            let layer = glyph.and_then(|g| start.as_deref().and_then(|m| g.layer(m)).or(g.layers.first()));
            layer.map_or(0.0, |l| l.width as f32 * scale)
        };
        let (step, _) = self.step(captions);
        let mut y = 2.0;
        for (title, list) in self.shown(view, words) {
            self.rows.push(Row::Head { y, title, count: list.len() });
            y += HEAD;
            let mut cells: Vec<Place> = Vec::new();
            let mut x = 0.0;
            for entry in list {
                // A wide letter takes the room of two.
                let wide = if advance(entry) > column * 0.98 { (column * 2.0).min(room) } else { column };
                if x + wide > room + 1.0 && !cells.is_empty() {
                    self.rows.push(Row::Letters { y, cells: std::mem::take(&mut cells) });
                    y += step;
                    x = 0.0;
                }
                cells.push(Place { entry, x: SIDE + x, width: wide });
                x += wide;
            }
            if !cells.is_empty() {
                self.rows.push(Row::Letters { y, cells });
                y += step;
            }
            y += gap::S;
        }
        self.height = y + 20.0;
        if self.anchor.is_none() {
            self.reveal = self.reveal.take().or_else(|| self.held.clone());
        }
    }

    fn scale(&self, view: &View) -> f32 {
        match self.points {
            Some(points) => points / (view.em() as f32).max(1.0),
            None => LETTER / (view.em() as f32 * 1.14),
        }
    }

    fn row_of(&self, order: &Order, name: &str) -> Option<f32> {
        let at = *order.at.get(name)?;
        self.rows.iter().find_map(|row| match row {
            Row::Letters { y, cells } if cells.iter().any(|c| c.entry == at) => Some(*y),
            _ => None,
        })
    }

    fn rows(&mut self, ui: &mut Ui, view: &View, ink: &Ink, held: &Arc<str>, caption: Option<Caption<'_>>) -> Option<Arc<str>> {
        let look = Look::of(ui);
        let order = Rc::clone(&view.doc.order);
        let (step, tall) = self.step(caption.is_some());
        let letter = self.letter();
        let target = self.reveal.take().and_then(|name| self.row_of(&order, &name));
        let scale = self.scale(view);
        let mut picked = None;
        let mut area = egui::ScrollArea::vertical().id_salt("letters").auto_shrink([false, false]);
        let kept = self.anchor.take().and_then(|(at, below)| {
            let name = &order.entries.get(at)?.name;
            Some((self.row_of(&order, name)? - below).max(0.0))
        });
        if let Some(offset) = kept {
            area = area.vertical_scroll_offset(offset);
        }
        // The wheel with Cmd or Ctrl, or two fingers: the letter under the pointer keeps its height, else the held one.
        let whole = ui.available_rect_before_wrap();
        let mut zoom = None;
        if self.points.is_some() && ui.rect_contains_pointer(whole) {
            let (by, pointer) = ui.input(|i| (i.zoom_delta(), i.pointer.latest_pos()));
            if by != 1.0 && by.is_finite() {
                let down = pointer.map_or(0.0, |p| p.y - whole.top() + self.offset);
                let across = pointer.map_or(0.0, |p| p.x - whole.left());
                let under = self.rows.iter().find_map(|row| match row {
                    Row::Letters { y, cells } if *y <= down && down < *y + step => {
                        let cell = cells.iter().find(|c| c.x + c.width >= across).or_else(|| cells.last())?;
                        Some((cell.entry, *y - self.offset))
                    }
                    _ => None,
                });
                zoom = Some((by, under));
                ui.ctx().request_repaint();
            }
        }
        area.show_viewport(ui, |ui, seen| {
            let origin = ui.max_rect().min.round();
            self.offset = seen.top();
            ui.set_height(self.height);
            if let Some(y) = target
                && (y < seen.top() + HEAD || y + step > seen.bottom())
            {
                let rect = Rect::from_min_size(origin + vec2(0.0, y), vec2(1.0, step));
                ui.scroll_to_rect_animation(rect, Some(egui::Align::Center), egui::style::ScrollAnimation::none());
            }
            let first = self.rows.partition_point(|r| r.y() + step.max(HEAD) < seen.top());
            for row in self.rows.iter().skip(first) {
                if row.y() > seen.bottom() {
                    break;
                }
                match row {
                    Row::Head { y, title, count } => {
                        let at = origin + vec2(SIDE, y + HEAD / 2.0);
                        let head = say(ui, at, Align2::LEFT_CENTER, title, bold(size::SMALL), look.text);
                        say(ui, pos2(head.right() + gap::S, at.y), Align2::LEFT_CENTER, &count.to_string(), font(size::SMALL), look.quiet);
                    }
                    Row::Letters { y, cells } => {
                        for place in cells {
                            let Some(entry) = order.entries.get(place.entry) else { continue };
                            let rect = Rect::from_min_size(origin + vec2(place.x, *y), vec2(place.width, step));
                            let on = entry.name == *held;
                            let response = ui.interact(rect, ui.scope_id().with(place.entry), Sense::click());
                            response.widget_info(|| WidgetInfo::selected(Role::Button, true, on, &*entry.name));
                            if on || response.hovered() {
                                ui.painter().rect_filled(rect.shrink2(vec2(1.0, 0.5)), look.radius_chip, if on { look.soft } else { look.hover });
                            }
                            let room = Rect::from_min_size(rect.min, vec2(rect.width(), tall)).shrink(2.0);
                            let base = if tall == letter { letter * 0.7 } else { letter * 1.1 };
                            let at = Cell { room, base: rect.top() + base, scale };
                            cell::letter(ui.painter(), look, view, ink, &entry.name, at, look.ink);
                            let mark = view.doc.font.glyph(&entry.name).and_then(|g| mark_of(g.info.color.as_ref())).and_then(|m| look.marks.get(m));
                            if let Some(caption) = caption {
                                let words = caption(view, &entry.name);
                                let shift = if mark.is_some() { 5.0 } else { 0.0 };
                                let at = pos2(rect.center().x + shift, rect.top() + tall + 9.0);
                                let text = say(ui, at, Align2::CENTER_CENTER, &words, font(size::CAPTION), if on { look.hold } else { look.quiet });
                                if let Some(mark) = mark {
                                    ui.painter().circle_filled(pos2(text.left() - 7.0, at.y), 3.0, *mark);
                                }
                            } else if let Some(mark) = mark {
                                ui.painter().circle_filled(pos2(rect.right() - 8.0, rect.top() + 8.0), 3.0, *mark);
                            }
                            if response.clicked() {
                                picked = Some(Arc::clone(&entry.name));
                            }
                        }
                    }
                }
            }
        });
        if let Some((by, under)) = zoom {
            let to = self.letter() * by;
            match under {
                Some((at, below)) if self.points.is_some() => {
                    self.anchor = Some((at, below));
                    self.points = Some(to.clamp(*SIZES.start(), *SIZES.end()));
                }
                _ => self.resize(view, held, to),
            }
        }
        // One's own press needs no scrolling.
        if picked.is_some() {
            self.held.clone_from(&picked);
        }
        picked
    }

    /// The letter `by` places on from `held` among those the list shows, staying inside its section.
    pub fn next(&self, order: &Order, held: &str, by: isize) -> Option<Arc<str>> {
        let at = *order.at.get(held)?;
        let kind = order.entries.get(at)?.kind;
        let list: Vec<usize> = self
            .rows
            .iter()
            .flat_map(|r| match r {
                Row::Letters { cells, .. } => cells.iter().map(|c| c.entry).collect(),
                Row::Head { .. } => Vec::new(),
            })
            .filter(|e| order.entries.get(*e).is_some_and(|e| e.kind == kind))
            .collect();
        // A held letter the list does not show goes by the font's own order.
        let list = if list.contains(&at) { list } else { order.sections.iter().find(|(k, _)| *k == kind)?.1.clone().collect() };
        let i = list.iter().position(|e| *e == at)?;
        let to = i.saturating_add_signed(by).min(list.len().saturating_sub(1));
        list.get(to).and_then(|e| order.entries.get(*e)).map(|e| Arc::clone(&e.name))
    }
}
