//! The page as `file.print` takes it: every line, label and cell where it stands on the paper, so the print has the lines
//! and columns of the screen. The color of the paper stays on the screen.

use craft::ui::runtime::env::WordSet as _;
use glyphcraft_engine::cmd::proof::{MAX_PLACED, label_prints};
use glyphcraft_textlayout::preview::{FALLBACK_RAISE, Source};
use serde_json::{Value, json};

use super::super::{Proof, ProofWords, language};
use super::{MARGIN, MIDDLE, NOTE, NOTE_ROOM, Page, Piece, STAND_IN, Sheet, Spot, TITLE};
use crate::places::shared::store::View;
use crate::places::shared::weights::Weight;

/// How far the baseline of a label lies under its middle, and over its lower end, in ems.
const LABEL_MIDDLE: f32 = 0.35;
const LABEL_LOW: f32 = 0.2;
/// Most characters of a label.
const LABEL_MOST: usize = 200;

/// A page for the printer.
pub struct Printed {
    /// The parameter `placed`.
    pub placed: Value,
    /// All of the page is in it.
    pub whole: bool,
    /// The characters that neither the font nor the one of the labels has.
    pub missing: String,
}

/// One sheet of paper as it fills.
#[derive(Clone, Default)]
struct Filled {
    lines: Vec<Value>,
    labels: Vec<Value>,
    boxes: Vec<Value>,
}

struct Printer<'a> {
    view: &'a View,
    sheets: Vec<Filled>,
    /// The styles in use, by the setting of each.
    styles: Vec<Value>,
    known: Vec<(usize, usize)>,
    /// How many glyphs, labels and cells still fit.
    left: usize,
    missing: String,
}

impl Proof {
    /// The page that shows; `None` for an empty one.
    pub(in super::super) fn printed(&self, view: &View, words: &ProofWords) -> Option<Printed> {
        let sheet = self.sheet.as_ref().filter(|sheet| !sheet.pieces.is_empty())?;
        let sheets = vec![Filled::default(); sheet.pages];
        let mut printer = Printer { view, sheets, styles: Vec::new(), known: Vec::new(), left: MAX_PLACED, missing: String::new() };
        let whole = printer.fill(sheet, words).is_some();
        let sheets: Vec<Value> = printer.sheets.into_iter().map(|of| json!({ "lines": of.lines, "labels": of.labels, "boxes": of.boxes })).collect();
        Some(Printed { placed: json!({ "styles": printer.styles, "sheets": sheets }), whole, missing: printer.missing })
    }
}

/// A place on a sheet with the precision that shows.
fn at(x: f32, y: f32) -> Value {
    let round = |v: f32| (f64::from(v) * 1_000.0).round() / 1_000.0;
    json!([round(x), round(y)])
}

/// Font units with the precision that shows.
fn units(v: f64) -> f64 {
    if v.is_finite() { (v * 100.0).round() / 100.0 } else { 0.0 }
}

impl Printer<'_> {
    /// Puts the page on the sheets; `None` when they do not take all of it.
    fn fill(&mut self, sheet: &Sheet, words: &ProofWords) -> Option<()> {
        // A word of ours that the font of the labels lacks letters for is printed in English.
        let english = ProofWords::english();
        for piece in &sheet.pieces {
            let weight = &sheet.key.settings.get(piece.setting)?.weight;
            if let Some((title, spot)) = &piece.title {
                let title = if sheet.key.page == Page::Languages {
                    Some(language(words, title)).filter(|name| label_prints(name)).unwrap_or_else(|| language(&english, title))
                } else {
                    title.as_str()
                };
                self.label((title, (piece.setting, weight)), Spot { y: spot.y + TITLE / 2.0 + LABEL_MIDDLE * NOTE, ..*spot }, NOTE)?;
            }
            if let (false, Some(spot)) = (piece.note.is_empty(), piece.spots.first()) {
                let beside = Spot { x: spot.x - NOTE_ROOM, y: spot.y - LABEL_LOW * piece.note_size, ..*spot };
                self.label((&piece.note, (piece.setting, weight)), beside, piece.note_size)?;
            }
            self.lines(piece, weight)?;
        }
        if sheet.key.left_out > 0 {
            let count = sheet.key.left_out.to_string();
            let more = |words: &ProofWords| words.styles_more.fill(&[("count", count.as_str())]);
            let more = Some(more(words)).filter(|more| label_prints(more)).unwrap_or_else(|| more(&english));
            let [_, high] = sheet.key.paper;
            let foot = high - MARGIN / 2.0 + LABEL_MIDDLE * NOTE;
            let weight = &sheet.key.settings.first()?.weight;
            self.label((&more, (0, weight)), Spot { page: sheet.pages.saturating_sub(1), x: MARGIN, y: foot }, NOTE)?;
        }
        Some(())
    }

    fn take(&mut self, count: usize) -> Option<()> {
        self.left = self.left.checked_sub(count)?;
        Some(())
    }

    /// The place of a setting's weight among the styles.
    fn style(&mut self, setting: usize, weight: &Weight) -> usize {
        if let Some((_, style)) = self.known.iter().find(|(known, _)| *known == setting) {
            return *style;
        }
        let nth = self.styles.len();
        self.styles.push(match &weight.drawn {
            Some(master) => json!({ "master": master }),
            None => json!({ "location": weight.location }),
        });
        self.known.push((setting, nth));
        nth
    }

    fn lines(&mut self, piece: &Piece, weight: &Weight) -> Option<()> {
        let scale = piece.size / self.view.em() as f32;
        for (line, spot) in piece.lines.iter().zip(&piece.spots) {
            self.take(line.letters.len() + usize::from(piece.cell.is_some()))?;
            let (mut glyphs, mut offsets, mut raised) = (Vec::new(), Vec::new(), Vec::new());
            for letter in &line.letters {
                match &letter.source {
                    Source::Glyph(name) => {
                        glyphs.push(&**name);
                        offsets.push(units(letter.x));
                        raised.push(units(letter.y));
                    }
                    Source::Fallback(c) if c.is_whitespace() => {}
                    // In the font of the labels, as the window shows it in its own.
                    Source::Fallback(c) if label_prints(c.encode_utf8(&mut [0; 4])) => {
                        let size = (piece.size * 0.8).clamp(1.0, STAND_IN);
                        let x = spot.x + (letter.x + letter.advance / 2.0) as f32 * scale;
                        let y = spot.y - FALLBACK_RAISE as f32 * piece.size + LABEL_MIDDLE * size;
                        let label = json!({ "text": c.to_string(), "size": size, "at": at(x, y), "middle": true });
                        self.sheets.get_mut(spot.page)?.labels.push(label);
                    }
                    Source::Fallback(c) => self.lack(*c),
                }
            }
            let style = if glyphs.is_empty() { 0 } else { self.style(piece.setting, weight) };
            let sheet = self.sheets.get_mut(spot.page)?;
            if let Some([wide, high]) = piece.cell {
                let y = spot.y - MIDDLE * piece.size;
                sheet.boxes.push(json!([spot.x - wide / 2.0, y - high / 2.0, wide, high]));
            }
            if glyphs.is_empty() {
                continue;
            }
            let mut line = json!({ "style": style, "size": piece.size, "at": at(spot.x, spot.y), "glyphs": glyphs, "offsets": offsets });
            if let Some(line) = line.as_object_mut() {
                if raised.iter().any(|y| *y != 0.0) {
                    line.insert("raised".into(), json!(raised));
                }
                // A cell has its glyph in the middle.
                if piece.cell.is_some() {
                    line.insert("middle".into(), json!(true));
                }
            }
            sheet.lines.push(line);
        }
        Some(())
    }

    /// Writes `text` from `spot` on, `size` points large: as a label, or where the font of the labels lacks a letter of it, in
    /// the font itself.
    fn label(&mut self, (text, (setting, weight)): (&str, (usize, &Weight)), spot: Spot, size: f32) -> Option<()> {
        let text: String = text.chars().take(LABEL_MOST).collect();
        self.take(text.chars().count().max(1))?;
        if label_prints(&text) {
            self.sheets.get_mut(spot.page)?.labels.push(json!({ "text": text, "size": size, "at": at(spot.x, spot.y) }));
            return Some(());
        }
        let doc = &self.view.doc;
        let master = weight.nearest().unwrap_or_default();
        let (mut glyphs, mut offsets, mut x) = (Vec::new(), Vec::new(), 0.0);
        let mut lacks = Vec::new();
        for c in text.chars() {
            let Some(name) = doc.letter(c) else {
                lacks.push(c);
                continue;
            };
            glyphs.push(&**name);
            offsets.push(units(x));
            x += doc.font.glyph(name).and_then(|glyph| glyph.layer(master)).map_or(0.0, |layer| layer.width);
        }
        lacks.into_iter().for_each(|c| self.lack(c));
        if !glyphs.is_empty() {
            let style = self.style(setting, weight);
            let line = json!({ "style": style, "size": size, "at": at(spot.x, spot.y), "glyphs": glyphs, "offsets": offsets });
            self.sheets.get_mut(spot.page)?.lines.push(line);
        }
        Some(())
    }

    fn lack(&mut self, c: char) {
        if !c.is_whitespace() && !c.is_control() && !self.missing.contains(c) {
            self.missing.push(c);
        }
    }
}
