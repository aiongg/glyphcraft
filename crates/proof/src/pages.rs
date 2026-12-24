//! Pages the caller laid out (layout `placed` of `font.proof`): letters of any number of fonts in black or in their
//! colors, labels in the printer's font, and frames, written as one PDF ([`write_pages`]).
//!
//! Places are in points from the top left with y growing downwards; outlines are in font units with y up. Each letter
//! is marked with its name (`/Glyph`), and one that stands more than once is written once.

use crate::color::ColorDrawing;
use crate::page::{Anchor, Document, GlyphStyle, Ink, Item, Page, ShownGlyph};
use crate::vector::{MAX_VECTOR_GLYPHS, MAX_VECTOR_MARKS, MAX_VECTOR_SEGMENTS, Segment, VECTOR_PAGE_SIDE, outline};
use crate::{MAX_PAGES, ProofError};

/// A letter the pages place.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlacedLetter {
    pub name: String,
    pub segments: Vec<Segment>,
    /// What it draws instead of its black outline.
    pub color: Option<ColorDrawing>,
}

/// One thing on a page.
#[derive(Clone, Debug, PartialEq)]
pub enum PageMark {
    /// Letter `letter` of [`PlacedPages::letters`] with its origin at `at`, `scale` points per font unit.
    Letter { letter: usize, at: [f64; 2], scale: f64 },
    /// `text` in gray with its baseline at `at`: from there on, or with `at` in its middle.
    Label { text: String, at: [f64; 2], size: f64, middle: bool },
    /// The gray lines around `[x, y, width, height]`.
    Frame([f64; 4]),
}

/// The pages.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlacedPages {
    pub title: String,
    /// `[width, height]` in points, each within [`VECTOR_PAGE_SIDE`].
    pub size: [f64; 2],
    pub letters: Vec<PlacedLetter>,
    pub pages: Vec<Vec<PageMark>>,
}

/// Whether the font of the labels has every character of `text`.
pub fn label_prints(text: &str) -> bool {
    text.chars().all(crate::pdf::in_label_font)
}

/// Writes `pages` as one PDF file.
pub fn write_pages(pages: &PlacedPages) -> Result<Vec<u8>, ProofError> {
    let bad = ProofError::BadOptions;
    let [width, height] = pages.size;
    if !(VECTOR_PAGE_SIDE.contains(&width) && VECTOR_PAGE_SIDE.contains(&height)) {
        return Err(bad(format!("page sides must be from {} to {} points", VECTOR_PAGE_SIDE.start(), VECTOR_PAGE_SIDE.end())));
    }
    if pages.pages.is_empty() || pages.pages.len() > MAX_PAGES {
        return Err(bad(format!("a proof has from 1 to {MAX_PAGES} pages")));
    }
    if pages.letters.len() > MAX_VECTOR_GLYPHS {
        return Err(bad(format!("the pages use more than {MAX_VECTOR_GLYPHS} different letters")));
    }
    if pages.pages.iter().fold(0usize, |n, page| n.saturating_add(page.len())) > MAX_VECTOR_MARKS {
        return Err(bad(format!("the pages place more than {MAX_VECTOR_MARKS} letters, labels and frames")));
    }
    if pages.letters.iter().fold(0usize, |n, letter| n.saturating_add(letter.segments.len())) > MAX_VECTOR_SEGMENTS {
        return Err(bad(format!("the outlines have more than {MAX_VECTOR_SEGMENTS} segments")));
    }
    let mut glyphs = Vec::with_capacity(pages.letters.len());
    for (index, letter) in pages.letters.iter().enumerate() {
        let gid = u32::try_from(index).map_err(|_| bad("too many letters".into()))?;
        glyphs.push(ShownGlyph { font: 0, gid, name: letter.name.clone(), unicode: None, outline: outline(&letter.segments) });
    }
    let mut document = Document { title: pages.title.clone(), pages: Vec::with_capacity(pages.pages.len()), glyphs, embedded: None, art: Vec::new() };
    for page in &pages.pages {
        let items = page.iter().map(|mark| item(mark, pages.letters.len())).collect::<Result<Vec<Item>, ProofError>>()?;
        document.pages.push(Page { width, height, items });
    }
    let colors: Vec<Option<&ColorDrawing>> = pages.letters.iter().map(|letter| letter.color.as_ref()).collect();
    crate::pdf::write_with(&document, None, None, None, &colors)
}

fn item(mark: &PageMark, letters: usize) -> Result<Item, ProofError> {
    let numbers = |list: &[f64]| {
        if list.iter().all(|v| v.is_finite()) { Ok(()) } else { Err(ProofError::BadOptions("a place on a page is not a finite number".into())) }
    };
    Ok(match mark {
        PageMark::Letter { letter, at: [x, y], scale } => {
            numbers(&[*x, *y, *scale])?;
            if *letter >= letters || *scale <= 0.0 {
                return Err(ProofError::BadOptions(format!("letter {letter} cannot be placed at the scale {scale}")));
            }
            Item::Glyph { glyph: *letter, x: *x, y: *y, scale: *scale, style: GlyphStyle::Filled, primary: true }
        }
        PageMark::Label { text, at: [x, y], size, middle } => {
            numbers(&[*x, *y, *size])?;
            let left = if *middle { crate::helvetica::width(text, *size) / 2.0 } else { 0.0 };
            Item::Label { x: x - left, y: *y, size: *size, text: text.clone(), anchor: Anchor::Start, ink: Ink::Faint }
        }
        PageMark::Frame([x, y, w, h]) => {
            numbers(&[*x, *y, *w, *h])?;
            Item::Rect { x: *x, y: *y, w: *w, h: *h, ink: Ink::Guide }
        }
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

    use super::*;
    use crate::color::ColorFill;

    #[test]
    fn letters_labels_and_frames_stand_where_they_are_placed() {
        let square = vec![Segment::Move([0.0, 0.0]), Segment::Line([500.0, 0.0]), Segment::Line([500.0, 700.0]), Segment::Close];
        let green = ColorDrawing::Fills(vec![ColorFill { segments: square.clone(), color: [0.0, 0.5, 0.0] }]);
        let letter = |name: &str, color: Option<ColorDrawing>| PlacedLetter { name: name.into(), segments: square.clone(), color };
        let page = vec![
            PageMark::Letter { letter: 0, at: [20.0, 30.0], scale: 0.01 },
            PageMark::Letter { letter: 1, at: [40.0, 30.0], scale: 0.02 },
            PageMark::Label { text: "Bold".into(), at: [20.0, 50.0], size: 7.0, middle: false },
            PageMark::Frame([10.0, 10.0, 30.0, 40.0]),
        ];
        let mut pages = PlacedPages {
            title: "Page".into(),
            size: [200.0, 100.0],
            letters: vec![letter("A", None), letter("B", Some(green))],
            pages: vec![page, Vec::new()],
        };
        let pdf = String::from_utf8_lossy(&write_pages(&pages).unwrap()).into_owned();
        assert!(pdf.contains("/Count 2"));
        for there in ["0.01 0 0 0.01 20 70 cm", "0.02 0 0 0.02 40 70 cm", "(Bold)", "10 50 30 40 re", "0 0.5 0 rg"] {
            assert!(pdf.contains(there), "{there}");
        }
        pages.pages[0].push(PageMark::Letter { letter: 2, at: [0.0, 0.0], scale: 1.0 });
        assert!(write_pages(&pages).is_err(), "a letter that is not there");
        assert!(label_prints("Bold · Width 75…") && !label_prints("太"));
    }
}
