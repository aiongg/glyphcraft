//! The pages on the desk: their paragraphs, where each line stands on the paper, and what is drawn of them.
//!
//! A page is measured in points of the paper: sizes, columns and margins are those of the print. Only drawing knows how
//! large the paper shows, so a zoom sets nothing again, and [`printed`] gives the printer the same lines.

mod printed;

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::{Align2, Color32, Painter, Rect, Response, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use glyphcraft_engine::cmd::proof::MAX_PLACED_SHEETS;
use glyphcraft_engine::interp_cache::SessionInterpExt as _;
use glyphcraft_textlayout::WidthCache;
use glyphcraft_textlayout::preview::{FALLBACK_RAISE, Source};
use glyphcraft_textlayout::shaping::FeatureSetting;

use super::lacking::{self, Lacking};
use super::set::{self, Letter, Room, SetLine, Setting, sooner};
use super::{Made, MadeKey, Page, Paper, Proof, ProofWords, Wording, colors, language, pairs, styles, texts};
use crate::app::plain_text;
use crate::app::tongue::Tongue;
use crate::places::kit::text::say_on;
use crate::places::kit::{self, Way, lay_line, number};
use crate::places::shared::ink::Ink;
use crate::places::shared::pan;
use crate::places::shared::store::View;
use crate::places::shared::weights::Weight;
use crate::places::tokens::{Look, font, part, size};
use crate::places::{PlaceCx, Seen};

/// How large the headline of a text is beside the size one sets.
const HEAD: f32 = 2.4;
/// The sizes of a waterfall, in points.
const WATERFALL: [f32; 10] = [8.0, 9.0, 10.0, 12.0, 14.0, 18.0, 24.0, 36.0, 48.0, 72.0];
/// Most characters of a headline; a longer first paragraph is text. And those of a line of the waterfall and of a style.
const HEAD_MOST: usize = 120;
const LINE_MOST: usize = 200;
const STYLE_MOST: usize = 110;
/// Most characters on either side of a letter that open with it.
const NEAR: usize = 24;
/// Most paragraphs of a page, and most sheets of paper.
pub(super) const MAX_BLOCKS: usize = 400;
const MAX_SHEETS: usize = MAX_PLACED_SHEETS;
/// Most times a sample text is set again to fill the first sheet.
const ROUNDS: usize = 60;

/// The margin of the paper, and the gap between two columns, in points of the paper.
const MARGIN: f32 = 34.0;
const GAP: f32 = 19.0;
/// The room for the name over a paragraph and for the size or the letter beside one, and how large both are written; what
/// stands beside a line is no larger than the line is high.
const TITLE: f32 = 12.0;
const NOTE_ROOM: f32 = 24.0;
const NOTE: f32 = 7.0;
/// The gap after a paragraph, in ems of its size.
const AFTER: f32 = 0.7;
/// How far the baseline lies under the middle of its line, and how far a line reaches over and under it, in ems.
const MIDDLE: f32 = 0.3;
const OVER: f32 = 0.85;
const UNDER: f32 = 0.3;
/// The glyph table: the glyph as a part of its cell, and the height of the cell in ems of the glyph.
const CELL_GLYPH: f32 = 0.52;
const CELL_LINE: f32 = 1.6;
/// How far a line that does not wrap may go over the end of its room, in font units.
const SLACK: f64 = 1.0;

/// The room around the paper, and how large its points show where the window has room, in points of the window.
const DESK: f32 = 24.0;
const ACTUAL: f32 = 1.35;
/// The least size the paper shows at.
const LEAST: f32 = 0.2;
/// The height of a line of what there is to say over the page.
const NOTICE: f32 = 32.0;
/// The largest letters drawn in place of ones the font lacks, in points.
const STAND_IN: f32 = 120.0;

/// A paragraph.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Block {
    pub text: String,
    /// Points per em.
    pub size: f32,
    /// It goes over all columns.
    pub full: bool,
    pub wraps: bool,
    /// What stands beside it.
    pub note: String,
    /// What stands above it.
    pub title: String,
}

/// The paragraphs of `text` at `size`: an empty line begins a new one. A short first one is the headline.
pub fn blocks(text: &str, size: f32) -> Vec<Block> {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let parts = text.split("\n\n").map(|p| p.trim_matches('\n')).filter(|p| !p.trim().is_empty()).take(MAX_BLOCKS);
    let of = |(i, part): (usize, &str)| {
        let head = i == 0 && part.chars().count() <= HEAD_MOST;
        Block { text: part.to_string(), size: if head { HEAD * size } else { size }, full: head, wraps: true, ..Block::default() }
    };
    parts.enumerate().map(of).collect()
}

/// `line` in the sizes of the waterfall.
fn waterfall(line: &str) -> Vec<Block> {
    if line.is_empty() {
        return Vec::new();
    }
    let of = |size: &f32| Block { text: line.to_string(), size: *size, full: true, note: number(f64::from(*size)), ..Block::default() };
    WATERFALL.iter().map(of).collect()
}

/// Where a line stands: its sheet, and its left end and baseline from the corner of the sheet, in points of the paper.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    page: usize,
    x: f32,
    y: f32,
}

/// Where the next line goes: down a column, to the next one, to the next sheet.
struct Flow {
    columns: usize,
    /// How wide a column is, and all of them.
    wide: f32,
    whole: f32,
    bottom: f32,
    page: usize,
    column: usize,
    /// Where the columns begin on this sheet: under what goes over all of them.
    top: f32,
    y: f32,
    /// The lowest place a column reached.
    low: f32,
}

impl Flow {
    fn new([wide, high]: [f32; 2], columns: usize) -> Flow {
        let columns = columns.max(1);
        let whole = (wide - 2.0 * MARGIN).max(1.0);
        let one = ((whole - GAP * (columns - 1) as f32) / columns as f32).max(1.0);
        Flow { columns, wide: one, whole, bottom: high - MARGIN, page: 0, column: 0, top: MARGIN, y: MARGIN, low: MARGIN }
    }

    fn room(&self, full: bool) -> f32 {
        if full { self.whole } else { self.wide }
    }

    /// Takes `high` points where `need` points are free, and gives the upper left corner. What needs more than a sheet has
    /// one of its own.
    fn take(&mut self, need: f32, high: f32, full: bool) -> Spot {
        if full && self.column > 0 {
            (self.column, self.y) = (0, self.low);
        }
        while self.y + need > self.bottom && self.y > MARGIN {
            if full || self.column + 1 >= self.columns {
                (self.page, self.column) = (self.page + 1, 0);
                (self.top, self.y, self.low) = (MARGIN, MARGIN, MARGIN);
            } else {
                (self.column, self.y) = (self.column + 1, self.top);
            }
        }
        let spot = Spot { page: self.page, x: MARGIN + self.column as f32 * (self.wide + GAP), y: self.y };
        self.go(high, full);
        spot
    }

    fn go(&mut self, by: f32, full: bool) {
        self.y += by;
        self.low = self.low.max(self.y);
        if full {
            self.top = self.y;
        }
    }

    /// Sets the lines of a paragraph, as many as go up to the sheet `last`.
    fn piece(&mut self, block: &Block, (setting, nth): (usize, usize), lines: Rc<Vec<SetLine>>, title: &str, lead: f32, last: usize) -> Piece {
        let high = block.size * lead;
        let title = (!title.is_empty()).then(|| (title.to_string(), self.take(TITLE + high, TITLE, block.full)));
        let beside = if block.note.is_empty() { 0.0 } else { NOTE_ROOM };
        let mut spots = Vec::with_capacity(lines.len());
        for _ in lines.iter() {
            let spot = self.take(high, high, block.full);
            if spot.page > last {
                break;
            }
            spots.push(Spot { x: spot.x + beside, y: spot.y + high / 2.0 + MIDDLE * block.size, ..spot });
        }
        if block.wraps && self.y > MARGIN {
            self.go(AFTER * block.size, block.full);
        }
        let (note, note_size) = (block.note.clone(), NOTE.min(high));
        Piece { setting, block: Some(nth), size: block.size, lines, spots, note, note_size, title, cell: None }
    }
}

/// A paragraph on the paper.
pub struct Piece {
    pub setting: usize,
    /// The paragraph of [`Key::blocks`]; `None` for the glyph table.
    block: Option<usize>,
    pub size: f32,
    pub lines: Rc<Vec<SetLine>>,
    /// Where the lines stand, sheet after sheet. The last ones have no place where the paper ends.
    spots: Vec<Spot>,
    note: String,
    /// How large that is written, in points.
    note_size: f32,
    /// What stands above it, and the upper left corner of its room.
    title: Option<(String, Spot)>,
    /// The size of a cell of the glyph table: each line is a glyph in the middle of one.
    cell: Option<[f32; 2]>,
}

/// What a page was set from.
pub struct Key {
    pub doc: (u64, u64),
    pub page: Page,
    pub blocks: Rc<Vec<Block>>,
    pub settings: Vec<Setting>,
    /// The width and height of the paper, in points.
    pub paper: [f32; 2],
    pub columns: usize,
    /// From one baseline to the next, in ems.
    pub lead: f32,
    pub features: Vec<(String, bool)>,
    /// How many styles of the font do not show.
    pub left_out: usize,
    /// The text comes again until the first sheet is full.
    pub fills: bool,
}

impl Key {
    fn same(&self, other: &Key) -> bool {
        self.settings.len() == other.settings.len()
            && self.settings.iter().zip(&other.settings).all(|(a, b)| a.same(b))
            && self.left_out == other.left_out
            && self.lead == other.lead
            && self.fills == other.fills
            && self.same_lines(other)
    }

    /// Whether a paragraph has the lines it has in `other` where its setting is the same.
    fn same_lines(&self, other: &Key) -> bool {
        self.doc == other.doc
            && self.page == other.page
            && (Rc::ptr_eq(&self.blocks, &other.blocks) || self.blocks == other.blocks)
            && self.paper == other.paper
            && self.columns == other.columns
            && self.features == other.features
    }
}

/// A page, set.
pub struct Sheet {
    pub key: Key,
    pub pieces: Vec<Piece>,
    /// How many sheets of paper it takes.
    pages: usize,
}

impl Sheet {
    /// Sets the page. The settings that are as in `old` keep their lines: the preview fonts come one after the other, and
    /// each changes only the styles that are made of it.
    fn make(view: &View, key: Key, old: Option<Sheet>) -> Sheet {
        let pieces = if key.page == Page::Glyphs { cells(view, &key) } else { paragraphs(view, &key, old) };
        let last = pieces.iter().filter_map(|piece| piece.spots.last()).map(|spot| spot.page).max().unwrap_or(0);
        Sheet { key, pieces, pages: last + 1 }
    }

    /// What was pressed at `at`, to be found on a sheet that is set anew.
    fn pressed(&self, at: Mark) -> Option<Pressed> {
        let piece = self.pieces.get(at.piece)?;
        let letters = &piece.lines.get(at.line)?.letters;
        let letter = letters.get(at.letter)?;
        let of = match piece.block {
            Some(block) => Of::Text {
                setting: piece.setting,
                style: self.key.settings.get(piece.setting)?.weight.name.clone(),
                block,
                text: self.key.blocks.get(block)?.text.clone(),
                nth: self.pieces.iter().take(at.piece).filter(|p| p.setting == piece.setting && p.block == piece.block).count(),
                item: letter.item,
                part: letters.iter().take(at.letter).filter(|l| l.item == letter.item).count(),
            },
            None => Of::Table(letter.source.clone()),
        };
        Some(Pressed { doc: self.key.doc.0, page: self.key.page, of })
    }

    /// Where that stands on this sheet; `None` when it is not on it.
    fn mark_of(&self, pressed: &Pressed) -> Option<Mark> {
        if pressed.doc != self.key.doc.0 || pressed.page != self.key.page {
            return None;
        }
        let (piece, item, part) = match &pressed.of {
            Of::Table(glyph) => {
                let is_it = |line: &SetLine| line.letters.first().is_some_and(|letter| letter.source == *glyph);
                let line = self.pieces.first()?.lines.iter().position(is_it)?;
                return Some(Mark { piece: 0, line, letter: 0 });
            }
            Of::Text { setting, style, block, text, nth, item, part } => {
                // Alone it is the style one looks at, whichever that is.
                let setting = if self.key.settings.len() == 1 { 0 } else { again(&self.key.settings, *setting, |one| one.weight.name == *style)? };
                let block = again(&self.key.blocks, *block, |one| one.text == *text)?;
                let mut pieces = self.pieces.iter().enumerate().filter(|(_, p)| p.setting == setting && p.block == Some(block));
                (pieces.nth(*nth)?.0, *item, *part)
            }
        };
        self.pieces.get(piece)?.lines.iter().enumerate().find_map(|(line, set)| {
            let mut letters = set.letters.iter().enumerate().filter(|(_, letter)| letter.item == item);
            Some(Mark { piece, line, letter: letters.nth(part)?.0 })
        })
    }

    /// Whether the letter at `at` is a space between words, which leads nowhere.
    fn is_gap(&self, at: Mark) -> bool {
        let of = |piece: &Piece| {
            let letter = piece.lines.get(at.line)?.letters.get(at.letter)?;
            self.key.blocks.get(piece.block?)?.text.chars().nth(letter.item)
        };
        self.pieces.get(at.piece).and_then(of).is_some_and(char::is_whitespace)
    }

    /// The word the letter at `at` stands in, and its place there.
    fn word_at(&self, at: Mark) -> Option<(String, usize)> {
        let piece = self.pieces.get(at.piece)?;
        let letter = piece.lines.get(at.line)?.letters.get(at.letter)?;
        word_around(&self.key.blocks.get(piece.block?)?.text, letter.item)
    }
}

fn paragraphs(view: &View, key: &Key, old: Option<Sheet>) -> Vec<Piece> {
    let mut before: HashMap<(usize, usize), Rc<Vec<SetLine>>> = HashMap::new();
    if let Some(old) = old.filter(|old| old.key.same_lines(key)) {
        let same = |i: usize| old.key.settings.get(i).zip(key.settings.get(i)).is_some_and(|(a, b)| a.same(b));
        for piece in old.pieces.iter().filter(|piece| same(piece.setting)) {
            if let Some(block) = piece.block {
                before.insert((piece.setting, block), Rc::clone(&piece.lines));
            }
        }
    }
    let features: Vec<FeatureSetting> = settings_of(&key.features);
    let em = view.em();
    let columns = whole_columns(view, key, &features);
    let mut flow = Flow::new(key.paper, columns);
    let mut pieces = Vec::new();
    for (i, setting) in key.settings.iter().enumerate() {
        let cache = WidthCache::new();
        for (b, block) in key.blocks.iter().enumerate() {
            if flow.page >= MAX_SHEETS {
                return pieces;
            }
            let lines = before.remove(&(i, b)).unwrap_or_else(|| {
                let beside = if block.note.is_empty() { 0.0 } else { NOTE_ROOM };
                let width = f64::from((flow.room(block.full) - beside).max(1.0)) * em / f64::from(block.size.max(1.0));
                let mut lines = set::set(view, setting, &cache, &block.text, Room { width, wraps: block.wraps }, &features);
                if !block.wraps {
                    let text: Vec<char> = block.text.chars().collect();
                    lines.iter_mut().for_each(|line| cut(line, width, &text));
                }
                Rc::new(lines)
            });
            // Each style has its name above it.
            let title = if key.page == Page::Styles && b == 0 { &setting.weight.name } else { &block.title };
            pieces.push(flow.piece(block, (i, b), lines, title, key.lead, MAX_SHEETS - 1));
        }
    }
    if key.fills {
        fill(&mut flow, &mut pieces, key);
    }
    pieces
}

/// Sets the text under the headline again and again, until the first sheet is full.
fn fill(flow: &mut Flow, pieces: &mut Vec<Piece>, key: &Key) {
    let body: Vec<(usize, usize, Rc<Vec<SetLine>>)> = pieces
        .iter()
        .filter_map(|piece| Some((piece.setting, piece.block?, Rc::clone(&piece.lines))))
        .filter(|(_, nth, _)| key.blocks.get(*nth).is_some_and(|block| !block.full))
        .collect();
    for _ in 0..ROUNDS {
        for (setting, nth, lines) in &body {
            if flow.page > 0 {
                return;
            }
            let Some(block) = key.blocks.get(*nth) else { continue };
            pieces.push(flow.piece(block, (*setting, *nth), Rc::clone(lines), "", key.lead, 0));
        }
    }
}

/// The place of the thing at `at` in `list` where `same` tells it again: at its old place, else the first one.
fn again<T>(list: &[T], at: usize, same: impl Fn(&T) -> bool) -> Option<usize> {
    list.get(at).filter(|one| same(one)).map(|_| at).or_else(|| list.iter().position(same))
}

/// The columns of the page: fewer than one set where the first word of a line that does not wrap has no room in one.
fn whole_columns(view: &View, key: &Key, features: &[FeatureSetting]) -> usize {
    if key.columns < 2 {
        return key.columns;
    }
    let em = view.em();
    let endless = Room { width: 0.0, wraps: false };
    let mut need = 0.0_f64;
    for setting in &key.settings {
        let cache = WidthCache::new();
        for block in key.blocks.iter().filter(|block| !block.wraps && !block.full) {
            let beside = if block.note.is_empty() { 0.0 } else { f64::from(NOTE_ROOM) };
            let first: Vec<&str> = block.text.lines().filter_map(|line| line.split_whitespace().next()).collect();
            for line in set::set(view, setting, &cache, &first.join("\n"), endless, features) {
                let (from, to) = line.span();
                need = need.max(beside + (to - from) * f64::from(block.size) / em);
            }
        }
    }
    let fits = |columns: &usize| need <= f64::from(Flow::new(key.paper, *columns).wide);
    (2..=key.columns).rev().find(fits).unwrap_or(1)
}

/// Leaves out the words of a line that go over the end of its room; of the first word only the letters that do. `text` is
/// that of the paragraph.
fn cut(line: &mut SetLine, width: f64, text: &[char]) {
    let over = |letter: &Letter| letter.x <= -SLACK || letter.x + letter.advance >= width + SLACK;
    let gap = |item: usize| text.get(item).is_none_or(|c| c.is_whitespace());
    let Some(out) = line.letters.iter().filter(|letter| over(letter) && !gap(letter.item)).map(|letter| letter.item).min() else { return };
    let first = line.letters.iter().map(|letter| letter.item).min().unwrap_or(out);
    let word = (first..out).rev().take_while(|item| !gap(*item)).last().unwrap_or(out);
    if (first..word).any(|item| !gap(item)) {
        line.letters.retain(|letter| letter.item < word);
    } else {
        line.letters.retain(|letter| !over(letter));
    }
    let last = line.letters.iter().map(|letter| letter.item).max();
    let end = if last.is_some_and(|last| last < word) { word } else { last.map_or(first, |last| last.saturating_add(1)) };
    let kept: String = text.get(first..end).unwrap_or_default().iter().filter(|c| !c.is_control()).collect();
    line.text = kept.trim_end().to_string();
}

/// The glyph table: every glyph of the font in a cell, in the order of Glyphs.
fn cells(view: &View, key: &Key) -> Vec<Piece> {
    let entries = &view.doc.order.entries;
    if entries.is_empty() {
        return Vec::new();
    }
    let [wide, high] = key.paper;
    let across = key.columns.max(1);
    let cell = (wide - 2.0 * MARGIN).max(1.0) / across as f32;
    let size = cell * CELL_GLYPH;
    let line = size * CELL_LINE;
    let down = (((high - 2.0 * MARGIN) / line).floor() as usize).max(1);
    let (mut lines, mut spots) = (Vec::with_capacity(entries.len()), Vec::with_capacity(entries.len()));
    for (nth, entry) in entries.iter().take(MAX_SHEETS * across * down).enumerate() {
        let (row, column) = (nth / across, nth % across);
        let x = MARGIN + (column as f32 + 0.5) * cell;
        let y = MARGIN + ((row % down) as f32 + 0.5) * line + MIDDLE * size;
        spots.push(Spot { page: row / down, x, y });
        let letter = Letter { source: Source::Glyph(Arc::clone(&entry.name)), item: 0, x: 0.0, y: 0.0, advance: 0.0 };
        lines.push(SetLine { letters: vec![letter], text: view.doc.show(&entry.name) });
    }
    let lines = Rc::new(lines);
    vec![Piece { setting: 0, block: None, size, lines, spots, note: String::new(), note_size: NOTE, title: None, cell: Some([cell, line]) }]
}

/// The word around the character `at` of `text`, with a slash as Edit's texts write it, and the place of the character in it.
/// A script without spaces gives what stands near.
pub fn word_around(text: &str, at: usize) -> Option<(String, usize)> {
    let chars: Vec<char> = text.chars().collect();
    let within = |i: &usize| chars.get(*i).is_some_and(|c| !c.is_whitespace());
    if !within(&at) {
        return None;
    }
    let start = (0..at).rev().take(NEAR).take_while(within).last().unwrap_or(at);
    let end = (at..chars.len()).take(NEAR).take_while(within).last().unwrap_or(at);
    let mut word = String::new();
    for c in chars.get(start..=end)? {
        word.push(*c);
        if *c == '/' {
            word.push(' ');
        }
    }
    Some((word, at - start))
}

/// The switches as the shaper takes them.
pub fn settings_of(features: &[(String, bool)]) -> Vec<FeatureSetting> {
    features.iter().filter_map(|(t, on)| glyphcraft_textlayout::tag(t).map(|t| FeatureSetting::global(t, *on))).collect()
}

/// A letter one pressed: its paragraph and the character it stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mark {
    piece: usize,
    line: usize,
    letter: usize,
}

/// What a [`Mark`] is about, whichever lines the page is broken into.
struct Pressed {
    doc: u64,
    page: Page,
    of: Of,
}

enum Of {
    /// A glyph of the glyph table.
    Table(Source),
    /// The character `item` of the paragraph `text`, which stands on the page for the `nth` time in this style, and of the
    /// glyphs it became the one at `part`.
    Text { setting: usize, style: String, block: usize, text: String, nth: usize, item: usize, part: usize },
}

impl Proof {
    /// The paragraphs of the page that shows; none for the glyph table.
    pub(super) fn blocks(&mut self, cx: &PlaceCx<'_>) -> Rc<Vec<Block>> {
        let text = if self.page.reads() { self.text(cx) } else { String::new() };
        let words = self.words.drawn(cx);
        let doc = &cx.view.doc;
        let master = cx.view.weight().and_then(Weight::nearest).unwrap_or_default();
        let key = MadeKey {
            page: self.page,
            wording: self.wording,
            points: self.points(),
            text,
            // Only the pairs follow the kerning of the held style.
            kerning: (self.page == Page::Kerning).then(|| (doc.id, doc.revision, master.to_string())),
        };
        if let Some(made) = &self.made
            && made.key == key
            && Rc::ptr_eq(&made.words, &words)
        {
            return Rc::clone(&made.blocks);
        }
        let size = self.points() as f32;
        let phrase = texts::phrase(&key.text, !self.wording.is_ones_own());
        let set = |text: String, size: f32, full: bool| Block { text, size, full, wraps: true, ..Block::default() };
        let mut blocks = match self.page {
            Page::Text if self.wording == Wording::Letters => {
                let one = |(letter, line): (String, String)| Block { text: line, size, note: letter, ..Block::default() };
                texts::letters(cx, &mut self.words).into_iter().map(one).collect()
            }
            Page::Text => blocks(&key.text, size),
            Page::Sizes => waterfall(&texts::beginning(&phrase, LINE_MOST)),
            Page::Glyphs => Vec::new(),
            Page::Styles => vec![set(texts::beginning(&phrase, STYLE_MOST), size, true)],
            // Each pair has a line, and no line goes on in the next.
            Page::Kerning => vec![Block { text: pairs::text(doc, &words, master), size, ..Block::default() }],
            Page::Languages => {
                let one = |(id, text): (&str, &str)| Block { title: id.to_string(), ..set(text.to_string(), size, true) };
                texts::spoken(&words).into_iter().map(one).collect()
            }
        };
        blocks.retain(|block| !block.text.is_empty());
        let blocks = Rc::new(blocks);
        self.made = Some(Made { key, words, blocks: Rc::clone(&blocks) });
        blocks
    }

    /// Sets the page again if something it is made of changed.
    fn set(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>) {
        let (settings, left_out): (Vec<Setting>, usize) = if self.page == Page::Styles {
            let doc = Rc::clone(&cx.view.doc);
            let styles = self.styles.of(&doc, || cx.old_window().session.designspace().ok());
            (styles.list.iter().map(|style| self.shapers.at(cx, style)).collect(), styles.left_out)
        } else {
            let weight = cx.view.weight;
            (vec![self.shapers.of(cx, weight)], 0)
        };
        if let Some(wake) = settings.iter().fold(None, |a, s| sooner(a, s.wake)) {
            ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(wake.clamp(0.01, 5.0)));
        }
        let key = Key {
            doc: (cx.view.doc.id, cx.view.doc.revision),
            page: self.page,
            blocks: self.blocks(cx),
            settings,
            paper: self.format.points(),
            columns: self.columns(),
            lead: (self.lead / 100.0) as f32,
            features: self.features.iter().map(|(t, on)| (t.clone(), *on)).collect(),
            left_out,
            fills: self.page == Page::Text && matches!(self.wording, Wording::Sample | Wording::Capitals),
        };
        if !self.sheet.as_ref().is_some_and(|sheet| sheet.key.same(&key)) {
            let old = self.sheet.take();
            let pressed = old.as_ref().zip(self.mark).and_then(|(old, mark)| old.pressed(mark));
            let sheet = Sheet::make(&cx.view, key, old);
            self.mark = pressed.and_then(|pressed| sheet.mark_of(&pressed));
            self.sheet = Some(sheet);
        }
    }

    pub(super) fn paper(&mut self, ui: &mut Ui, canvas: &Response, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<ProofWords>();
        let t = Tongue::of(ui);
        let look = Look::of(ui);
        let room = ui.max_rect();
        ui.painter().rect_filled(room, 0.0, if look.dark { look.paper } else { look.line });
        self.set(ui, cx);
        let paper = self.paper.look();
        self.colors.begin(paper.ink, self.paper == Paper::Black, cx);
        let Some(sheet) = &self.sheet else { return };
        // Points of the window in one of the paper: all of its width shows unless one zooms in.
        let [wide, high] = sheet.key.paper;
        let fits = (room.width() - 2.0 * DESK) / wide;
        let px = fits.clamp(LEAST, ACTUAL) * self.zoom;
        let paper_size = vec2(wide, high) * px;
        let step = paper_size.y + DESK;
        let all = vec2((paper_size.x + 2.0 * DESK).max(room.width()), DESK + step * sheet.pages as f32);
        let pointer = canvas.hover_pos();
        let mut under = None;
        let mut lacking = Lacking::default();
        let slot = cx.slot;
        let ink = cx.ink;
        kit::bare_scroll(ui);
        egui::ScrollArea::both().id_salt(("proof", self.page.id())).auto_shrink([false, false]).show_viewport(ui, |ui, seen| {
            pan::pages(ui, cx);
            let corner = ui.max_rect().min;
            ui.set_width(all.x);
            ui.set_height(all.y);
            let left = corner.x + (all.x - paper_size.x) / 2.0;
            let first = ((seen.top() - DESK) / step).floor().max(0.0) as usize;
            let last = ((seen.bottom() / step).floor().max(0.0) as usize).min(sheet.pages.saturating_sub(1));
            let clip = ui.clip_rect();
            let shade = egui::Shadow { offset: [0, 2], blur: 14, spread: 0, color: look.shade };
            let mut sheets: Vec<(Rect, Painter)> = Vec::new();
            for page in first..=last {
                let rect = Rect::from_min_size(pos2(left, corner.y + DESK + page as f32 * step), paper_size);
                ui.painter().add(shade.as_shape(rect, 0.0));
                ui.painter().rect_filled(rect, 0.0, paper.ground);
                sheets.push((rect, ui.painter().with_clip_rect(rect.intersect(clip))));
            }
            let sheet_of = |spot: &Spot| spot.page.checked_sub(first).and_then(|nth| sheets.get(nth));
            let at = |rect: &Rect, spot: &Spot| rect.min + vec2(spot.x, spot.y) * px;
            if sheet.pieces.is_empty()
                && let Some((rect, painter)) = sheets.first()
            {
                say_on(painter, rect.center(), Align2::CENTER_CENTER, words.nothing.as_str(), font(size::TITLE), paper.note);
            }
            let small = font((NOTE * px).max(1.0));
            for (p, piece) in sheet.pieces.iter().enumerate() {
                let Some(setting) = sheet.key.settings.get(piece.setting) else { continue };
                if let Some((title, spot)) = &piece.title
                    && let Some((rect, painter)) = sheet_of(spot)
                {
                    let title = if sheet.key.page == Page::Languages { language(&words, title) } else { title.as_str() };
                    let middle = at(rect, spot) + vec2(0.0, TITLE / 2.0 * px);
                    say_on(painter, middle, Align2::LEFT_CENTER, title, small.clone(), paper.note);
                }
                let shows = piece.spots.partition_point(|spot| spot.page < first)..piece.spots.partition_point(|spot| spot.page <= last);
                self.colors.find(piece.lines.get(shows.clone()).unwrap_or_default(), &setting.weight, cx);
                let (view, weight) = (&cx.view, &setting.weight);
                let em = piece.size * px;
                let scale = em / view.em() as f32;
                for l in shows {
                    let (Some(spot), Some(line)) = (piece.spots.get(l), piece.lines.get(l)) else { continue };
                    let Some((rect, painter)) = sheet_of(spot) else { continue };
                    let start = at(rect, spot);
                    let area = if let Some([wide, high]) = piece.cell {
                        Rect::from_center_size(start - vec2(0.0, MIDDLE * em), vec2(wide, high) * px)
                    } else {
                        let (from, to) = line.span();
                        let end = (start.x + to as f32 * scale).min(rect.right());
                        Rect::from_min_max(pos2(start.x + from as f32 * scale, start.y - OVER * em), pos2(end, start.y + UNDER * em))
                    };
                    // A letter may reach far out of its line.
                    if !clip.intersects(area.expand(em)) {
                        continue;
                    }
                    if area.is_positive() {
                        // Hover only: a press goes on to the paper.
                        let response = ui.interact(area, slot.with(("proof line", p, l)), Sense::hover());
                        response.widget_info(|| WidgetInfo::labeled(Role::Label, true, line.text.as_str()));
                        // A cell of the glyph table: its glyph's name, which the picture does not tell.
                        if piece.cell.is_some()
                            && let Some(Source::Glyph(name)) = line.letters.first().map(|letter| &letter.source)
                        {
                            response.on_hover_text(&**name);
                        }
                    }
                    if piece.cell.is_some() {
                        painter.rect_stroke(area, 0.0, Stroke::new(1.0, paper.note.gamma_multiply(part::OFF)), StrokeKind::Middle);
                    }
                    if l == 0 && !piece.note.is_empty() {
                        let small = font((piece.note_size * px).max(1.0));
                        say_on(painter, start - vec2(NOTE_ROOM * px, 0.0), Align2::LEFT_BOTTOM, &piece.note, small, paper.note);
                    }
                    for (i, letter) in line.letters.iter().enumerate() {
                        let mut x = start.x + letter.x as f32 * scale;
                        let mut wide = letter.advance as f32 * scale;
                        if piece.cell.is_some()
                            && let Source::Glyph(name) = &letter.source
                        {
                            wide = view.letter_at(weight, name).width as f32 * scale;
                            x -= wide / 2.0;
                        }
                        let on = Mark { piece: p, line: l, letter: i };
                        let across = if piece.cell.is_some() { area.x_range() } else { (x..=x + wide).into() };
                        if pointer.is_some_and(|q| clip.contains(q) && area.y_range().contains(q.y) && across.contains(q.x))
                            && let Source::Glyph(name) = &letter.source
                            && !sheet.is_gap(on)
                        {
                            under = Some((on, piece.setting, name.clone()));
                        }
                        let held = self.mark == Some(on) || under.as_ref().is_some_and(|(u, ..)| *u == on);
                        let y = start.y - letter.y as f32 * scale;
                        let Some(art) = self.colors.of(letter, weight) else {
                            if let Source::Glyph(name) = &letter.source {
                                let drawn = view.letter_at(weight, name);
                                if let Some(why) = &drawn.lacks {
                                    lacking.add(&view.doc, name, why, &weight.name);
                                    lacking::sign(painter, (x, y), wide, em, if held { look.hold } else { look.warn });
                                    continue;
                                }
                            }
                            draw(painter, (view, weight), ink, letter, (x, y), scale, (if held { look.hold } else { paper.ink }, paper.note));
                            continue;
                        };
                        colors::draw(painter, art, (x, y), scale, paper.ink);
                        // A letter in color keeps it while it is held, with a line around.
                        if held && let Source::Glyph(name) = &letter.source {
                            ink.outline(painter, &view.letter_at(weight, name), pos2(x, y), scale, Stroke::new(1.5, look.hold));
                        }
                    }
                }
            }
            if sheet.key.left_out > 0
                && last + 1 == sheet.pages
                && let Some((rect, painter)) = sheets.last()
            {
                let more = words.styles_more.fill(&[("count", t.count(sheet.key.left_out).as_str())]);
                let foot = pos2(rect.left() + MARGIN * px, rect.bottom() - MARGIN / 2.0 * px);
                say_on(painter, foot, Align2::LEFT_CENTER, &more, small.clone(), paper.note);
            }
        });
        let error = sheet.key.settings.iter().find_map(|s| s.error.as_ref()).and_then(|error| error.lines().next());
        for (i, line) in error.map(|error| plain_text::refusal(&t, error, None)).into_iter().chain(lacking.says(&words)).enumerate() {
            // The page scrolls under it, and its bar beside it.
            let rect = Rect::from_min_size(room.left_top() + vec2(0.0, i as f32 * NOTICE), vec2(room.width() - 16.0, NOTICE));
            ui.painter().rect_filled(rect, 0.0, look.pane);
            let words = Way::of(rect).rect(rect.with_min_x(rect.left() + 16.0));
            lay_line(ui, words.left_center(), &line, font(size::SMALL), look.warn, words.width());
            let response = ui.interact(rect, slot.with(("proof notice", i)), Sense::hover());
            response.widget_info(|| WidgetInfo::labeled(Role::Label, true, line.as_str()));
            response.on_hover_text(line.as_str());
        }
        let Some((mark, setting, name)) = under else { return };
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        if canvas.clicked_by(egui::PointerButton::Primary) {
            let features = sheet.key.features.iter().map(|(tag, on)| if *on { tag.clone() } else { format!("-{tag}") }).collect();
            let place = sheet.key.settings.get(setting).map(|setting| styles::stand(&cx.view.doc, &setting.weight));
            let seen = Seen { word: sheet.word_at(mark), features, tool: self.to.tool(), place, ..Seen::letter(&name) };
            self.mark = Some(mark);
            cx.open_in_edit(seen);
        }
    }
}

/// Draws a letter with its origin at `(x, y)`; one the font lacks in the window's own face.
fn draw(
    painter: &Painter,
    (view, weight): (&View, &Weight),
    ink: &Ink,
    letter: &Letter,
    (x, y): (f32, f32),
    scale: f32,
    (colour, pale): (Color32, Color32),
) {
    match &letter.source {
        Source::Glyph(name) => ink.letter(painter, &view.letter_at(weight, name), pos2(x, y), scale, colour),
        Source::Fallback(c) => {
            let em = view.em() as f32 * scale;
            let at = pos2(x + letter.advance as f32 * scale / 2.0, y - FALLBACK_RAISE as f32 * em);
            say_on(painter, at, Align2::CENTER_CENTER, &c.to_string(), font((em * 0.8).clamp(4.0, STAND_IN)), pale);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_becomes_a_page_with_a_headline_and_text() {
        let sizes = |t: &str| blocks(t, 10.0).iter().map(|b| (b.size, b.full)).collect::<Vec<_>>();
        let (head, text) = ((10.0 * HEAD, true), (10.0, false));
        assert_eq!(sizes("Head\ntwo lines\n\nText\n\n\n\nMore"), [head, text, text]);
        assert_eq!(sizes("Head\r\n\r\nText"), [head, text]);
        assert_eq!(sizes(&format!("{}\n\nb", "long ".repeat(30))), [text; 2], "a long first paragraph is no headline");
        assert!(blocks(" \n\n\n", 10.0).is_empty());
    }

    /// A line without room for all of its words ends with a whole one; a first word that is too long ends where the room does.
    #[test]
    fn a_line_is_cut_between_its_words() {
        let text: Vec<char> = "ab cde".chars().collect();
        let line = |x: &dyn Fn(usize) -> f64| SetLine {
            letters: (0..text.len()).map(|item| Letter { source: Source::Fallback('x'), item, x: x(item), y: 0.0, advance: 10.0 }).collect(),
            text: "ab cde".to_string(),
        };
        for (width, says) in [(60.0, "ab cde"), (45.0, "ab"), (20.0, "ab"), (15.0, "a")] {
            let mut across = line(&|item| 10.0 * item as f64);
            cut(&mut across, width, &text);
            assert_eq!(across.text, says, "{width}");
            // From right to left it ends at the left.
            let mut back = line(&|item| width - 10.0 * (item + 1) as f64);
            cut(&mut back, width, &text);
            assert_eq!(back.text, says, "{width} from the right");
        }
    }

    /// Lines go down a column, to the next column and to the next sheet; what goes over all columns begins under them.
    #[test]
    fn lines_fill_the_columns_and_then_the_next_sheet() {
        let paper = [2.0 * MARGIN + 100.0 + GAP, 2.0 * MARGIN + 100.0];
        let mut flow = Flow::new(paper, 2);
        assert_eq!((flow.room(true), flow.room(false)), (100.0 + GAP, 50.0));
        let mut line = |high: f32, full: bool| {
            let Spot { page, x, y } = flow.take(high, high, full);
            (page, x - MARGIN, y - MARGIN)
        };
        let second = 50.0 + GAP;
        assert_eq!(line(20.0, true), (0, 0.0, 0.0));
        assert_eq!([line(40.0, false), line(40.0, false)], [(0, 0.0, 20.0), (0, 0.0, 60.0)]);
        assert_eq!(line(30.0, false), (0, second, 20.0), "the second column begins under the headline");
        assert_eq!([line(80.0, false), line(80.0, false)], [(1, 0.0, 0.0), (1, second, 0.0)]);
        assert_eq!(line(10.0, true), (1, 0.0, 80.0), "under the longer column");
        assert_eq!(line(500.0, true), (2, 0.0, 0.0), "one that is too high has a sheet of its own");
        assert_eq!(line(10.0, false), (3, 0.0, 0.0));
    }

    /// The pressed letter is found again where the page is set anew.
    #[test]
    fn a_pressed_letter_stays_the_one_that_is_marked() {
        type Span = (usize, usize);
        // The lines of each piece, by the paragraph it is of and the characters on each line.
        let sheet = |texts: &[&str], pieces: &[(usize, &[Span])]| {
            let letter = |item| Letter { source: Source::Fallback('x'), item, x: 0.0, y: 0.0, advance: 1.0 };
            let line = |items: &Span| SetLine { letters: (items.0..items.1).map(letter).collect(), text: String::new() };
            let piece = |(block, lines): &(usize, &[Span])| Piece {
                setting: 0,
                block: Some(*block),
                size: 10.0,
                lines: Rc::new(lines.iter().map(line).collect()),
                spots: Vec::new(),
                note: String::new(),
                note_size: NOTE,
                title: None,
                cell: None,
            };
            let block = |text: &&str| Block { text: text.to_string(), ..Block::default() };
            let key = Key {
                doc: (1, 1),
                page: Page::Text,
                blocks: Rc::new(texts.iter().map(block).collect()),
                settings: vec![Setting::default()],
                paper: [100.0, 100.0],
                columns: 1,
                lead: 1.0,
                features: Vec::new(),
                left_out: 0,
                fills: false,
            };
            Sheet { key, pieces: pieces.iter().map(piece).collect(), pages: 1 }
        };
        let mark = |piece, line, letter| Mark { piece, line, letter };
        // The second paragraph stands there twice, and its fifth character is pressed the second time.
        let old = sheet(&["head", "abcdef"], &[(0, &[(0, 4)]), (1, &[(0, 3), (3, 6)]), (1, &[(0, 3), (3, 6)])]);
        let pressed = old.pressed(mark(2, 1, 1)).unwrap();
        for (what, now, there) in [
            ("nothing changed", sheet(&["head", "abcdef"], &[(0, &[(0, 4)]), (1, &[(0, 3), (3, 6)]), (1, &[(0, 3), (3, 6)])]), Some(mark(2, 1, 1))),
            ("other line breaks", sheet(&["head", "abcdef"], &[(0, &[(0, 4)]), (1, &[(0, 5), (5, 6)]), (1, &[(0, 5), (5, 6)])]), Some(mark(2, 0, 4))),
            ("a paragraph less", sheet(&["abcdef"], &[(0, &[(0, 6)]), (0, &[(0, 6)])]), Some(mark(1, 0, 4))),
            ("it stands there once", sheet(&["head", "abcdef"], &[(0, &[(0, 4)]), (1, &[(0, 6)])]), None),
            ("another text", sheet(&["head", "abcdeg"], &[(0, &[(0, 4)]), (1, &[(0, 6)]), (1, &[(0, 6)])]), None),
            ("its line is cut before it", sheet(&["head", "abcdef"], &[(0, &[(0, 4)]), (1, &[(0, 4)]), (1, &[(0, 4)])]), None),
        ] {
            assert_eq!(now.mark_of(&pressed), there, "{what}");
        }
    }
}
