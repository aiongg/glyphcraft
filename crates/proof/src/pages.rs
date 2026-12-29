//! Pages the caller laid out (layout `placed` of `font.proof`): letters of any number of fonts in black or in their
//! colors, labels in the printer's font, and frames, written as one PDF ([`write_pages`]).
//!
//! Places are in points from the top left with y growing downwards; outlines are in font units with y up. Each letter
//! is marked with its name (`/Glyph`), and one that stands more than once is written once.

use crate::color::ColorDrawing;
use crate::page::{Anchor, Document, GlyphStyle, Ink, Item, Page, ShownGlyph};
use crate::pdf::{LetterColors, MAX_FILE_BYTES};
use crate::vector::{MAX_VECTOR_GLYPHS, MAX_VECTOR_MARKS, MAX_VECTOR_SEGMENTS, Segment, VECTOR_PAGE_SIDE, outline};
use crate::{MAX_PAGES, ProofError};

/// A letter the pages place.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlacedLetter {
    pub name: String,
    pub segments: Vec<Segment>,
    /// Whether it may draw something in color instead of its black outline ([`write_pages`]).
    pub color: bool,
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
    /// A font the labels are drawn with, as [`crate::ProofOptions::label_font`].
    pub label_font: Option<Vec<u8>>,
    pub title: String,
    /// The line at the foot of each page, as [`crate::ProofOptions::foot`].
    pub foot: Option<String>,
    /// `[width, height]` in points, each within [`VECTOR_PAGE_SIDE`].
    pub size: [f64; 2],
    pub letters: Vec<PlacedLetter>,
    pub pages: Vec<Vec<PageMark>>,
}

/// Whether the font of the labels has every character of `text`.
pub fn label_prints(text: &str) -> bool {
    text.chars().all(crate::pdf::in_label_font)
}

/// Writes `pages` as one PDF file. `drawing` gives what a letter with [`PlacedLetter::color`] draws, by its place in
/// [`PlacedPages::letters`] and with about so many pixels per font unit when it is a picture; `None` draws it black. It is
/// asked once for each such letter on the pages, in their order, after everything that `pages` holds was checked, and
/// each drawing is dropped before the next is made.
pub fn write_pages(pages: &PlacedPages, drawing: &mut dyn FnMut(usize, f64) -> Option<ColorDrawing>) -> Result<Vec<u8>, ProofError> {
    write_up_to(pages, drawing, MAX_FILE_BYTES)
}

/// [`write_pages`] for a file that may grow to `most` bytes before its last letter.
fn write_up_to(pages: &PlacedPages, drawing: &mut dyn FnMut(usize, f64) -> Option<ColorDrawing>, most: usize) -> Result<Vec<u8>, ProofError> {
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
    let mut document = Document {
        title: pages.title.clone(),
        pages: Vec::with_capacity(pages.pages.len()),
        glyphs,
        embedded: None,
        art: Vec::new(),
        label_font: pages.label_font.clone(),
    };
    for page in &pages.pages {
        let items = page.iter().map(|mark| item(mark, pages.letters.len())).collect::<Result<Vec<Item>, ProofError>>()?;
        let mut page = Page { width, height, items };
        if let Some(text) = &pages.foot {
            crate::page::foot(&mut page, text.clone(), document.pages.len() + 1);
        }
        document.pages.push(page);
    }
    let letters = LetterColors { has: pages.letters.iter().map(|letter| letter.color).collect(), drawing };
    crate::pdf::write_with(&document, None, None, None, Some(letters), most)
}

/// Writes the marks of page `page` as one SVG file, cropped to what is drawn: the letters as paths in points, in the fills
/// that `drawing` gives for a letter in color and black otherwise (also where the color is a picture). No foot line and no
/// labels: the file is artwork.
pub fn write_page_svg(pages: &PlacedPages, page: usize, drawing: &mut dyn FnMut(usize, f64) -> Option<ColorDrawing>) -> Result<String, ProofError> {
    let marks = pages.pages.get(page).ok_or_else(|| ProofError::BadOptions("there is no such page".into()))?;
    let mut bounds = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    let mut body = String::new();
    let mut segments_left = MAX_VECTOR_SEGMENTS;
    for mark in marks {
        let PageMark::Letter { letter, at: [x, y], scale } = mark else { continue };
        let Some(found) = pages.letters.get(*letter) else { return Err(ProofError::BadOptions(format!("there is no letter {letter}"))) };
        let mut path = |segments: &[Segment], fill: &str| {
            segments_left = segments_left
                .checked_sub(segments.len())
                .ok_or_else(|| ProofError::BadOptions(format!("the outlines have more than {MAX_VECTOR_SEGMENTS} segments")))?;
            let mut data = String::new();
            let mut point = |data: &mut String, [px, py]: [f64; 2]| {
                let (px, py) = (x + px * scale, y - py * scale);
                if px.is_finite() && py.is_finite() {
                    bounds = [bounds[0].min(px), bounds[1].min(py), bounds[2].max(px), bounds[3].max(py)];
                }
                data.push_str(&format!("{} {} ", short(px), short(py)));
            };
            for segment in segments {
                match segment {
                    Segment::Move(to) => {
                        data.push('M');
                        point(&mut data, *to);
                    }
                    Segment::Line(to) => {
                        data.push('L');
                        point(&mut data, *to);
                    }
                    Segment::Quad(by, to) => {
                        data.push('Q');
                        point(&mut data, *by);
                        point(&mut data, *to);
                    }
                    Segment::Cubic(first, second, to) => {
                        data.push('C');
                        point(&mut data, *first);
                        point(&mut data, *second);
                        point(&mut data, *to);
                    }
                    Segment::Close => data.push('Z'),
                }
            }
            if !data.is_empty() {
                body.push_str(&format!("<path fill=\"{fill}\" d=\"{}\"/>\n", data.trim_end()));
            }
            Ok::<(), ProofError>(())
        };
        match found.color.then(|| drawing(*letter, *scale)).flatten() {
            Some(ColorDrawing::Fills(fills)) => {
                for one in &fills {
                    let [r, g, b] = one.color.map(|part| (part.clamp(0.0, 1.0) * 255.0).round() as u8);
                    path(&one.segments, &format!("#{r:02x}{g:02x}{b:02x}"))?;
                }
            }
            _ => path(&found.segments, "#000000")?,
        }
    }
    let [left, top, right, bottom] = if bounds[0] <= bounds[2] { bounds } else { [0.0, 0.0, 1.0, 1.0] };
    let (width, height) = (short(right - left), short(bottom - top));
    Ok(format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}pt\" height=\"{height}pt\" viewBox=\"{} {} {width} {height}\">\n{body}</svg>\n",
        short(left),
        short(top),
    ))
}

/// A number with at most three decimals.
fn short(value: f64) -> f64 {
    let rounded = (value * 1000.0).round() / 1000.0;
    if rounded == 0.0 { 0.0 } else { rounded }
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
    use crate::color::{ColorFill, ColorPicture};

    #[test]
    fn letters_labels_and_frames_stand_where_they_are_placed() {
        let square = vec![Segment::Move([0.0, 0.0]), Segment::Line([500.0, 0.0]), Segment::Line([500.0, 700.0]), Segment::Close];
        let green = ColorDrawing::Fills(vec![ColorFill { segments: square.clone(), color: [0.0, 0.5, 0.0] }]);
        let letter = |name: &str, color: bool| PlacedLetter { name: name.into(), segments: square.clone(), color };
        let page = vec![
            PageMark::Letter { letter: 0, at: [20.0, 30.0], scale: 0.01 },
            PageMark::Letter { letter: 1, at: [40.0, 30.0], scale: 0.02 },
            PageMark::Label { text: "Bold".into(), at: [20.0, 50.0], size: 7.0, middle: false },
            PageMark::Frame([10.0, 10.0, 30.0, 40.0]),
        ];
        let mut pages = PlacedPages {
            label_font: None,
            title: "Page".into(),
            foot: None,
            size: [200.0, 100.0],
            letters: vec![letter("A", false), letter("B", true)],
            pages: vec![page, Vec::new()],
        };
        let mut asked = Vec::new();
        let mut color = |letter: usize, pixels: f64| {
            asked.push((letter, pixels));
            Some(green.clone())
        };
        let pdf = String::from_utf8_lossy(&write_pages(&pages, &mut color).unwrap()).into_owned();
        assert_eq!(asked, [(1, 0.02 * 300.0 / 72.0)], "300 pixels per inch at the size the letter has");
        assert!(pdf.contains("/Count 2"));
        for there in ["0.01 0 0 0.01 20 70 cm", "0.02 0 0 0.02 40 70 cm", "(Bold)", "10 50 30 40 re", "0 0.5 0 rg"] {
            assert!(pdf.contains(there), "{there}");
        }
        pages.pages[0].push(PageMark::Letter { letter: 2, at: [0.0, 0.0], scale: 1.0 });
        assert!(write_pages(&pages, &mut |_, _| None).is_err(), "a letter that is not there");
        assert!(label_prints("Bold · Width 75…") && !label_prints("太"));
    }

    /// A picture whose pixels hardly compress.
    fn noise(seed: usize) -> ColorDrawing {
        let mut state = u32::try_from(seed).unwrap().wrapping_add(1);
        let mut next = || {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 24) as u8
        };
        let pixels = (0..64 * 64 * 4).map(|_| next()).collect();
        ColorDrawing::Picture(ColorPicture { width: 64, height: 64, pixels, place: [500.0, 0.0, 0.0, 500.0, 0.0, 0.0] })
    }

    #[test]
    fn pictures_are_made_one_by_one_until_the_file_is_full() {
        let letters = (0..100).map(|n| PlacedLetter { name: format!("g{n}"), segments: Vec::new(), color: true }).collect();
        // The first letter stands twice and is drawn once, for its larger size.
        let twice = PageMark::Letter { letter: 0, at: [50.0, 50.0], scale: 0.04 };
        let marks = (0..100).map(|letter| PageMark::Letter { letter, at: [20.0, 30.0], scale: 0.02 }).chain([twice]).collect();
        let mut pages = PlacedPages { label_font: None, title: "Pictures".into(), foot: None, size: [200.0, 100.0], letters, pages: vec![marks] };
        let mut asked = Vec::new();
        let pdf = write_pages(&pages, &mut |letter, pixels| {
            asked.push((letter, pixels));
            Some(noise(letter))
        });
        assert!(pdf.unwrap().len() > 100 * 64 * 64);
        assert_eq!(asked.iter().map(|(letter, _)| *letter).collect::<Vec<_>>(), (0..100).collect::<Vec<_>>());
        assert_eq!([asked[0].1, asked[1].1], [0.04 * 300.0 / 72.0, 0.02 * 300.0 / 72.0]);

        // One picture is about 16 KB.
        let mut made = 0;
        let mut count = |letter: usize, _: f64| {
            made += 1;
            Some(noise(letter))
        };
        let refused = write_up_to(&pages, &mut count, 200_000).unwrap_err().to_string();
        assert!(refused.contains("print fewer glyphs"), "{refused}");
        assert!((5..30).contains(&made), "{made} pictures were made");

        // Too many letters are refused before a picture is made.
        pages.letters = vec![PlacedLetter { color: true, ..PlacedLetter::default() }; MAX_VECTOR_GLYPHS + 1];
        let refused = write_pages(&pages, &mut |_, _| panic!("a picture was made")).unwrap_err().to_string();
        assert!(refused.contains("different letters"), "{refused}");
    }
}
