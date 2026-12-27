//! Where every letter of a tab stands: its place on the canvas, with kerning and with long lines wrapped. Made again when the
//! font, the lines or the width change.

use std::sync::Arc;

use glyphcraft_kit::engine::DocState;
use glyphcraft_kit::state::{Line, Mode, Tab, TabId};
use glyphcraft_kit::{Place, View};
use glyphcraft_spacing::kerning::KernIndex;
use glyphcraft_textlayout::layout::{KerningMode, Layout, Options, layout};
use glyphcraft_textlayout::text::{Item, Text};

/// The canvas beside and above the lines, in points.
pub const MARGIN: f64 = 40.0;
/// A line wraps at the edge of the window, but never before it is this many em long: a test word of a large line stays whole.
const LONG: f64 = 14.0;

/// A letter on the canvas.
#[derive(Clone, Debug, PartialEq)]
pub struct Letter {
    pub at: Place,
    pub glyph: String,
    /// Its origin, and its width.
    pub x: f64,
    pub baseline: f64,
    pub advance: f64,
    /// What kerning put between the letter before and this one.
    pub kern: f64,
}

/// One row on the canvas: a line of the tab, or a piece of one that wraps.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// The line of the tab.
    pub line: usize,
    pub master: String,
    /// Points for one unit of the font.
    pub scale: f64,
    pub baseline: f64,
    pub top: f64,
    pub bottom: f64,
    /// The first letter of the row in its line.
    pub first: usize,
    pub letters: Vec<Letter>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    pub rows: Vec<Row>,
}

impl Plan {
    pub fn letter(&self, at: Place) -> Option<(&Row, &Letter)> {
        self.rows.iter().filter(|row| row.line == at.line).find_map(|row| Some((row, row.letters.iter().find(|letter| letter.at == at)?)))
    }

    /// The row at the height `y`: the nearest one above or below the lines.
    pub fn row_at(&self, y: f64) -> Option<&Row> {
        self.rows.iter().find(|row| y < row.bottom).or_else(|| self.rows.last())
    }

    /// The letter under a point.
    pub fn letter_at(&self, x: f64, y: f64) -> Option<Place> {
        let row = self.row_at(y).filter(|row| y >= row.top)?;
        row.letters.iter().find(|letter| x >= letter.x && x < letter.x + letter.advance).map(|letter| letter.at)
    }

    /// The gap nearest to a point: before which letter of which line the cursor goes.
    pub fn gap_at(&self, x: f64, y: f64) -> Option<(usize, usize)> {
        let row = self.row_at(y)?;
        let passed = row.letters.iter().take_while(|letter| x > letter.x + letter.advance / 2.0).count();
        Some((row.line, row.first.saturating_add(passed)))
    }

    /// Where the cursor before the letter `at` of `line` stands: x, and its row.
    pub fn caret(&self, line: usize, at: usize) -> Option<(f64, &Row)> {
        let row = self.rows.iter().rfind(|row| row.line == line && row.first <= at)?;
        let before = at.saturating_sub(row.first);
        let x = match row.letters.get(before) {
            Some(letter) => letter.x,
            None => row.letters.last().map_or(MARGIN, |last| last.x + last.advance),
        };
        Some((x, row))
    }
}

/// What a plan was made from.
#[derive(PartialEq)]
struct Of {
    font: (u64, u64),
    tab: TabId,
    /// The line that is seen alone.
    only: Option<usize>,
    lines: Vec<Line>,
    width: u64,
    kerned: bool,
}

/// The plan of the tab seen last, and the kerning of its font.
#[derive(Default)]
pub struct Kept {
    of: Option<Of>,
    plan: Arc<Plan>,
    kerning: Option<((u64, u64), KernIndex)>,
}

impl Kept {
    pub fn of(&mut self, doc: &DocState, tab: &Tab, width: f64) -> Arc<Plan> {
        let font = (doc.id, doc.revision);
        let only = (tab.view() != View::AllLines).then(|| tab.line_now());
        let kerned = tab.mode != Mode::Spacing;
        let same = |of: &Of| {
            of.font == font && of.tab == tab.id && of.only == only && of.width == width.to_bits() && of.kerned == kerned && of.lines == tab.lines()
        };
        if self.of.as_ref().is_some_and(same) {
            return Arc::clone(&self.plan);
        }
        if self.kerning.as_ref().is_none_or(|(of, _)| *of != font) {
            self.kerning = Some((font, KernIndex::new(&doc.font)));
        }
        let index = self.kerning.as_ref().map(|(_, index)| index);
        self.plan = Arc::new(made(doc, tab.lines(), only, width, index.filter(|_| kerned)));
        self.of = Some(Of { font, tab: tab.id, only, lines: tab.lines().to_vec(), width: width.to_bits(), kerned });
        Arc::clone(&self.plan)
    }
}

fn made(doc: &DocState, lines: &[Line], only: Option<usize>, width: f64, index: Option<&KernIndex>) -> Plan {
    let mut rows = Vec::new();
    let mut top = MARGIN;
    for (at, line) in lines.iter().enumerate().filter(|(at, _)| only.is_none_or(|only| only == *at)) {
        let scale = line.size / f64::from(doc.font.units_per_em.max(1));
        let first = doc.font.masters.first().map(|master| master.id.as_str());
        let Some(master) = line.master.as_deref().filter(|id| doc.font.master(id).is_ok()).or(first) else { continue };
        // A line that is seen alone doesn't wrap.
        let room = only.is_none().then(|| (width - 2.0 * MARGIN).max(line.size * LONG) / scale);
        let laid = match laid_out(doc, line, master, room, index) {
            Ok(laid) => laid,
            Err(e) => {
                log::warn!("line {at}: {e}");
                continue;
            }
        };
        let height = laid.line_height * scale;
        for own in &laid.lines {
            let baseline = top + laid.ascender * scale;
            let letters = own.items.clone().filter_map(|item| {
                let placed = laid.placed.get(item)?;
                Some(Letter {
                    at: Place { line: at, letter: item },
                    glyph: line.letters.get(item)?.clone(),
                    x: MARGIN + placed.x * scale,
                    baseline,
                    advance: placed.advance * scale,
                    kern: placed.kern * scale,
                })
            });
            let letters = letters.collect();
            rows.push(Row { line: at, master: master.to_owned(), scale, baseline, top, bottom: top + height, first: own.items.start, letters });
            top += height;
        }
        top += line.size * 0.15;
    }
    Plan { rows }
}

fn laid_out(doc: &DocState, line: &Line, master: &str, room: Option<f64>, index: Option<&KernIndex>) -> Result<Layout, String> {
    let mut text = Text::new();
    text.insert(0, line.letters.iter().map(|name| Item::glyph(name)).collect()).map_err(|e| e.to_string())?;
    let whole = Options::default();
    let kerning = if index.is_some() { KerningMode::Kerning } else { KerningMode::None };
    let options = Options { kerning, line_width: room.unwrap_or(whole.line_width), single_line: room.is_none(), index, ..whole };
    layout(&doc.font, master, &text, &options).map_err(|e| e.to_string())
}
