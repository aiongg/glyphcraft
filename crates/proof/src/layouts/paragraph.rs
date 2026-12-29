//! The text sheet's paragraphs: runs of text, each with its own size, features and language,
//! shaped ([`crate::shape`]) and broken into lines at the line-break opportunities of UAX #14
//! (`glyphcraft_textlayout::linebreak`), then set as outlines.
//!
//! Breaking works on words (the text between two opportunities, trailing spaces included),
//! measured by shaping each alone. A word wider than the line breaks at every position that is
//! not inside a character cluster. Each line is then shaped whole, one piece per run, so
//! ligatures, kerning, marks and bidirectional order are those of the line, not of the words.
//! A piece the shaper refuses is set by `cmap` with the font's pair kerning. Lines are left
//! aligned and a line is as tall as its largest run.

use glyphcraft_textlayout::linebreak::{self, Break};

use super::Display;
use super::spot::{Glyphs, MAX_TEXT_GLYPHS, draw_glyph};
use crate::font::{self, Face};
use crate::kern::Kerning;
use crate::page::{self, Document, Item};
use crate::shape::Shaper;
use crate::{MAX_RUN_FONTS, MAX_RUNS, MAX_SET_FONTS, ProofError, ProofOptions, TextRun};

/// Line height in ems of the line's tallest run's ascender-to-descender height.
const LINE_SPACING: f64 = 1.15;
/// Between two columns, in points, and the most columns of a run.
const BETWEEN: f64 = 14.0;
const MAX_COLUMNS: usize = 6;

/// A glyph of a shaped piece: id, advance and offsets in font units.
struct Glyph {
    gid: u32,
    advance: f64,
    dx: f64,
    dy: f64,
}

struct Word {
    run: usize,
    text: String,
    /// Points across without the trailing spaces, and with them.
    fit: f64,
    full: f64,
}

/// One font of the sheet with what sets text in it: the proof's font first, then each font of
/// [`ProofOptions::run_fonts`].
struct Set<'a, 'f> {
    /// The number the font's glyphs carry in [`Document::glyphs`].
    id: usize,
    face: &'a Face<'f>,
    shaper: Shaper,
    kerning: Kerning<'f>,
}

fn make_set<'a, 'f>(id: usize, face: &'a Face<'f>, shaper: Shaper, palt: bool) -> Set<'a, 'f> {
    let kerning = if palt { Kerning::with_palt(&face.font) } else { Kerning::new(&face.font) };
    Set { id, face, shaper, kerning: kerning.scaled(face.scale[0]) }
}

struct Ctx<'a, 'f> {
    sets: Vec<Set<'a, 'f>>,
    glyphs: Glyphs,
    runs: Vec<TextRun>,
    sizes: Vec<f64>,
}

impl<'a, 'f> Ctx<'a, 'f> {
    /// The position in `sets` of the font of run `run`.
    fn set_of(&self, run: usize) -> usize {
        self.runs.get(run).and_then(|r| r.font).map_or(0, |n| n.saturating_add(1))
    }

    /// The face of the font of run `run`.
    fn face(&self, run: usize) -> Option<&'a Face<'f>> {
        self.sets.get(self.set_of(run)).map(|s| s.face)
    }

    fn scale(&self, run: usize) -> f64 {
        self.sizes.get(run).copied().unwrap_or(1.0) / self.face(run).map_or(1.0, |f| f.upem)
    }

    /// The glyphs of `text` of run `run`, shaped, or by `cmap` when the shaper refuses.
    fn shape(&mut self, doc: &mut Document, run: usize, text: &str) -> Result<Vec<Glyph>, ProofError> {
        let style = self.runs.get(run);
        let Some(set) = self.sets.get_mut(style.and_then(|r| r.font).map_or(0, |n| n.saturating_add(1))) else {
            return Err(ProofError::BadOptions("a run names a font the proof does not have".into()));
        };
        let shaped = set.shaper.line_with(text, style.map_or(&[], |r| r.features.as_slice()), style.and_then(|r| r.language.as_deref()));
        if let Some(list) = shaped {
            return Ok(list.into_iter().map(|p| Glyph { gid: p.gid, advance: p.advance, dx: p.dx, dy: p.dy }).collect());
        }
        let mut out: Vec<Glyph> = Vec::new();
        for ch in text.chars() {
            let gid = set.face.glyph_for(ch).unwrap_or(0);
            let index = self.glyphs.get_in(set.id, set.face, doc, gid)?;
            if let Some(last) = out.last_mut() {
                last.advance += set.kerning.pair(last.gid, gid);
            }
            out.push(Glyph { gid, advance: doc.glyphs.get(index).map_or(0.0, |g| g.outline.advance), dx: 0.0, dy: 0.0 });
        }
        Ok(out)
    }

    /// The ascent and height of a line of `words`; an empty line is one of run `run`.
    fn measure(&self, run: usize, words: &[Word]) -> (f64, f64) {
        let used: Vec<usize> = if words.is_empty() { vec![run] } else { words.iter().map(|w| w.run).collect() };
        let ascent = used.iter().map(|r| self.face(*r).map_or(0.0, |f| f.ascender) * self.scale(*r)).fold(0.0, f64::max);
        let descent = used.iter().map(|r| -self.face(*r).map_or(0.0, |f| f.descender) * self.scale(*r)).fold(0.0, f64::max);
        (ascent, (ascent + descent) * LINE_SPACING)
    }

    fn width(&mut self, doc: &mut Document, run: usize, text: &str) -> Result<f64, ProofError> {
        let units: f64 = self.shape(doc, run, text)?.iter().map(|g| g.advance.max(0.0)).sum();
        Ok(units * self.scale(run))
    }

    fn word(&mut self, doc: &mut Document, run: usize, text: String) -> Result<Word, ProofError> {
        let full = self.width(doc, run, &text)?;
        let trimmed = text.trim_end();
        let fit = if trimmed.len() == text.len() { full } else { self.width(doc, run, trimmed)? };
        Ok(Word { run, text, fit, full })
    }

    /// Splits `text` of `run` after each position where `allowed` accepts the break.
    fn words(&mut self, doc: &mut Document, run: usize, text: &str, fine: bool, out: &mut Vec<Word>) -> Result<(), ProofError> {
        let chars: Vec<char> = text.chars().collect();
        let breaks = linebreak::opportunities(chars.iter().copied());
        let mut current = String::new();
        for (ch, brk) in chars.iter().zip(&breaks) {
            current.push(*ch);
            let end = match brk {
                Break::Allowed | Break::Mandatory => true,
                Break::Prohibited => fine,
                Break::Never => false,
            };
            if end {
                out.push(self.word(doc, run, std::mem::take(&mut current))?);
            }
        }
        if !current.is_empty() {
            out.push(self.word(doc, run, current)?);
        }
        Ok(())
    }
}

/// The text sheet for `text`, or for the options' runs when there are any.
pub(crate) fn sheet(face: &Face<'_>, doc: &mut Document, options: &ProofOptions, d: &Display, text: &str, size: f64) -> Result<(), ProofError> {
    let runs: Vec<TextRun> =
        if options.runs.is_empty() { vec![TextRun { text: text.to_string(), ..TextRun::default() }] } else { options.runs.clone() };
    if runs.len() > MAX_RUNS {
        return Err(ProofError::BadOptions(format!("the text sheet takes at most {MAX_RUNS} runs")));
    }
    let total = runs.iter().fold(0usize, |n, r| n.saturating_add(r.text.chars().count()));
    if total > MAX_TEXT_GLYPHS {
        return Err(ProofError::BadOptions(format!("the text sets more than {MAX_TEXT_GLYPHS} glyphs")));
    }
    if options.run_fonts.len() > MAX_RUN_FONTS {
        return Err(ProofError::BadOptions(format!("the runs of a text sheet use at most {MAX_RUN_FONTS} fonts of their own")));
    }
    if let Some(n) = runs.iter().filter_map(|r| r.font).find(|n| *n >= options.run_fonts.len()) {
        return Err(ProofError::BadOptions(format!("a run names font {n} but the proof has {} run fonts", options.run_fonts.len())));
    }
    let sizes = runs.iter().map(|r| r.size.unwrap_or(size)).collect::<Vec<f64>>();
    let [x0, y0, w, h] = page::content(options.page_size);
    let largest = w.min(h);
    if let Some(bad) = sizes.iter().find(|s| !s.is_finite() || **s < page::MIN_SIZE || **s > largest) {
        return Err(ProofError::BadOptions(format!("size {bad} must be from {} to {largest} points on this page", page::MIN_SIZE)));
    }
    // The fonts of the runs, each at its default location, stretched as the proof's font is.
    let loaded = options.run_fonts.iter().map(|bytes| font::load(bytes, 0)).collect::<Result<Vec<_>, _>>()?;
    let fonts = loaded.iter().map(|l| font::font_ref(&l.sfnt)).collect::<Result<Vec<_>, _>>()?;
    let locations = fonts.iter().map(|f| font::location(f, &[])).collect::<Result<Vec<_>, _>>()?;
    let mut run_faces: Vec<Face<'_>> = Vec::with_capacity(fonts.len());
    for (f, location) in fonts.into_iter().zip(&locations) {
        let mut own = Face::new(f, location)?;
        if let Some(scale) = options.scale {
            own.scale = scale;
        }
        run_faces.push(own);
    }
    let mut sets = vec![make_set(0, face, Shaper::new(face, options, options.palt_in_kern), options.palt_in_kern)];
    for (n, own) in run_faces.iter().enumerate() {
        // Past the numbers a compare sheet gives the fonts of its set, so no glyph is taken for another.
        sets.push(make_set(MAX_SET_FONTS.saturating_add(n), own, Shaper::at(own, &[], options, options.palt_in_kern), options.palt_in_kern));
    }
    let mut ctx = Ctx { sets, glyphs: Glyphs::new(doc), runs, sizes };

    // The runs that flow together, and each run with columns of its own.
    let mut blocks: Vec<(usize, std::ops::Range<usize>)> = Vec::new();
    for run in 0..ctx.runs.len() {
        let columns = ctx.runs.get(run).map_or(1, |r| r.columns.clamp(1, MAX_COLUMNS));
        match blocks.last_mut() {
            Some((1, range)) if columns == 1 => range.end = run + 1,
            _ => blocks.push((columns, run..run + 1)),
        }
    }
    let spaced = blocks.iter().any(|(columns, _)| *columns > 1);

    let bottom = y0 + h;
    let mut items: Vec<Item> = Vec::new();
    let mut top = y0;
    let mut any = false;
    for (n, (columns, range)) in blocks.into_iter().enumerate() {
        let across = ((w - BETWEEN * (columns as f64 - 1.0)) / columns as f64).max(1.0);
        // Paragraphs: the words of every run, cut at each line feed.
        let mut paragraphs: Vec<Vec<Word>> = vec![Vec::new()];
        let first = range.start;
        for run in range {
            let source = ctx.runs.get(run).map(|r| r.text.clone()).unwrap_or_default();
            for (n, part) in source.split('\n').enumerate() {
                if n > 0 {
                    paragraphs.push(Vec::new());
                }
                let clean: String = part.chars().filter(|c| !c.is_control()).collect();
                let mut words = Vec::new();
                ctx.words(doc, run, &clean, false, &mut words)?;
                if let Some(last) = paragraphs.last_mut() {
                    last.extend(words);
                }
            }
        }
        if paragraphs.iter().all(Vec::is_empty) {
            continue;
        }
        any = true;

        // Lines: words in a row while they fit; an over-wide word is cut at every position allowed.
        let mut lines: Vec<Vec<Word>> = Vec::new();
        for para in paragraphs {
            let mut line: Vec<Word> = Vec::new();
            let mut used = 0.0;
            let mut queue: std::collections::VecDeque<Word> = para.into();
            while let Some(word) = queue.pop_front() {
                if used + word.fit > across && !line.is_empty() {
                    lines.push(std::mem::take(&mut line));
                    used = 0.0;
                }
                if word.fit > across {
                    let mut pieces = Vec::new();
                    ctx.words(doc, word.run, &word.text, true, &mut pieces)?;
                    if pieces.len() > 1 {
                        for p in pieces.into_iter().rev() {
                            queue.push_front(p);
                        }
                        continue;
                    }
                }
                used += word.full;
                line.push(word);
            }
            lines.push(line);
        }

        if spaced && n > 0 && top > y0 {
            top += ctx.measure(first, &[]).1 * 0.6;
        }
        let mut at = 0usize;
        while at < lines.len() {
            // One column: line after line. More: as many rows as the columns need, or as the page has room for.
            let mut rows = 1;
            let height = ctx.measure(first, lines.get(at).map_or(&[][..], Vec::as_slice)).1;
            if columns > 1 {
                let needed = (lines.len() - at).div_ceil(columns);
                let room = ((bottom - top) / height.max(0.01)).max(0.0) as usize;
                rows = needed.min(room);
            }
            if (top + height > bottom || rows == 0) && top > y0 {
                page::new_page(doc, options.page_size)?.items = std::mem::take(&mut items);
                top = y0;
                continue;
            }
            let rows = rows.max(1);
            let mut low = top;
            for column in 0..columns {
                let mut line_top = top;
                for line in lines.iter().skip(at + column * rows).take(rows) {
                    let (ascent, height) = ctx.measure(first, line);
                    // The line's runs in order: consecutive words of one run are shaped together.
                    let mut pieces: Vec<(usize, String)> = Vec::new();
                    for word in line {
                        match pieces.last_mut() {
                            Some((run, text)) if *run == word.run => text.push_str(&word.text),
                            _ => pieces.push((word.run, word.text.clone())),
                        }
                    }
                    let baseline = line_top + ascent;
                    let mut pen = x0 + column as f64 * (across + BETWEEN);
                    for (run, piece) in pieces {
                        let scale = ctx.scale(run);
                        let Some(set) = ctx.sets.get(ctx.set_of(run)) else { continue };
                        let (id, own) = (set.id, set.face);
                        for g in ctx.shape(doc, run, &piece)? {
                            let index = ctx.glyphs.get_in(id, own, doc, g.gid)?;
                            draw_glyph(own, doc, d, index, [pen + g.dx * scale, baseline - g.dy * scale], scale, &mut items);
                            pen += g.advance * scale;
                        }
                    }
                    line_top += height;
                }
                low = low.max(line_top);
            }
            top = low;
            at += rows * columns;
        }
    }
    if !any {
        return Err(ProofError::BadOptions("there is no text to set".into()));
    }
    if !items.is_empty() {
        page::new_page(doc, options.page_size)?.items = items;
    }
    Ok(())
}
