//! What a person did with a page of a scan in Trace Pages, kept with the record of the page ([`crate::ScanPage`]) so that the page
//! opens again as it was left. What reading the scan finds again is not in it.
//!
//! - Places are shares of the width and the height of the scan, from the top left, y down: a file with more pixels still fits.
//! - The letters go by the scan, what the person typed and what they repaired alone, so that they are not in it.
//! - Before that they were named by comparing them with fonts. A page from then has a `script`, and each of its lines has all
//!   letters of more than one character in `joined`, and a text in `read` if nobody typed one. It stays as it is until somebody works
//!   on the page again.
//! - A repair says which pieces of ink it was made on, so that no text typed later moves it. One from before has only a place in its
//!   letter; it gets them when somebody works on the page again.
//! - Numbers of outlines are units of the font.
//!
//! Text that is damaged or beyond the limits does not keep a font from opening: it is read as [`PageWork::damaged`], which the
//! reader of the file takes out and tells of ([`crate::Font::take_damaged_work`]).

use std::sync::Arc;

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::value::RawValue;

use crate::{MAX_COORDINATE, MAX_NAME_LEN, MAX_OUTLINE_ELEMENTS, Shape};

/// Most lines of one page, and most names, changes, examples and drawings of each list.
pub const MAX_PAGE_ITEMS: usize = 100_000;
/// Most bytes of all its texts and names.
pub const MAX_PAGE_TEXT: usize = 4 << 20;
/// Most pieces of ink of a letter that a repair was made on.
pub const MAX_PIECES: usize = 64;
/// How far outside of the scan, in its widths and heights, a place may be: a side can be drawn over the edge.
const BESIDE: f64 = 1.0;
/// Places are kept to this part of the page.
const PLACES: f64 = 1e6;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PageWork {
    pub kind: Writing,
    /// The script of the letters, in small letters; only for a page whose letters were named by comparing them with fonts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script: Option<String>,
    /// The checksum of the file when it was read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sum: Option<String>,
    /// Degrees, counterclockwise; like the next three only when it was set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub angle: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub invert: Option<bool>,
    /// From 0 to 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub threshold: Option<f64>,
    /// A share of the width of the scan.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub smallest_dot: Option<f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<LineWork>,
    /// In the order they were made: a later one can need an earlier one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changes: Vec<LetterChange>,
    /// By name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub letters: Vec<Chosen>,
    #[serde(default, skip_serializing_if = "OutlineWork::is_empty")]
    pub outlines: OutlineWork,
    /// The text could not be read, and this stands for it.
    #[serde(skip)]
    pub damaged: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Writing {
    #[default]
    Print,
    Handwriting,
}

/// A line of text, by a place in it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LineWork {
    pub x: f64,
    pub y: f64,
    /// What the person typed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub typed: Option<String>,
    /// How a line that nobody typed was named; only on a page with a `script`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read: Option<String>,
    /// The letters of more than one character, such as ligatures: the first character and the last, among those of the text from
    /// left to right, without spaces. In the file counted from 1, as `5-6 12-14`, so that a line of the page stays one line there.
    /// A character by itself is one whose letter is found anew. `None` when all are.
    #[serde(default, skip_serializing_if = "Option::is_none", with = "ranges")]
    pub joined: Option<Vec<[u32; 2]>>,
}

impl LineWork {
    /// What the line says.
    pub fn text(&self) -> Option<&str> {
        self.typed.as_deref().or(self.read.as_deref())
    }
}

mod ranges {
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    pub fn serialize<S: Serializer>(ranges: &Option<Vec<[u32; 2]>>, s: S) -> Result<S::Ok, S::Error> {
        let words: Vec<String> =
            ranges.iter().flatten().map(|[first, last]| format!("{}-{}", first.saturating_add(1), last.saturating_add(1))).collect();
        s.serialize_str(&words.join(" "))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Vec<[u32; 2]>>, D::Error> {
        let text = String::deserialize(d)?;
        let number = |word: &str| word.parse::<u32>().ok()?.checked_sub(1);
        let range = |word: &str| word.split_once('-').and_then(|(first, last)| Some([number(first)?, number(last)?]));
        text.split_whitespace().map(|word| range(word).ok_or_else(|| D::Error::custom("no range of characters"))).collect::<Result<_, _>>().map(Some)
    }
}

/// A repair of a letter, by a place in it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LetterChange {
    pub x: f64,
    pub y: f64,
    pub change: ChangeKind,
    /// Where it was split, where its side was moved to, or the corner of a new box across from `x` and `y`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_x: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_y: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The ink it was made on; `None` for one from before that was kept. In the file one text, the box of each piece by its middle, its
    /// width and its height: `0.25 0.1 0.01 0.02, 0.27 0.1 0.01 0.02 | 0.3 0.1 0.01 0.02`.
    #[serde(default, skip_serializing_if = "Option::is_none", with = "pieces")]
    pub ink: Option<Pieces>,
}

/// Boxes around pieces of ink: the middle across and down, the width and the height.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pieces {
    /// Those of the letter; of a new box those in it that belonged to no letter. None when its letter was not found.
    pub own: Vec<[f64; 4]>,
    /// Those of the letter it was joined with, or the piece beside a side that was moved; in the file after a `|`.
    pub beside: Vec<[f64; 4]>,
}

mod pieces {
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    use super::{MAX_PIECES, Pieces};

    pub fn serialize<S: Serializer>(pieces: &Option<Pieces>, s: S) -> Result<S::Ok, S::Error> {
        let list = |boxes: &[[f64; 4]]| boxes.iter().map(|[x, y, w, h]| format!("{x} {y} {w} {h}")).collect::<Vec<_>>().join(", ");
        let text = pieces.as_ref().map_or_else(String::new, |pieces| match pieces.beside.as_slice() {
            [] => list(&pieces.own),
            beside => format!("{} | {}", list(&pieces.own), list(beside)),
        });
        s.serialize_str(&text)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Pieces>, D::Error> {
        let text = String::deserialize(d)?;
        let one = |text: &str| -> Option<[f64; 4]> {
            let numbers: Vec<f64> = text.split_whitespace().take(5).map(|word| word.parse().ok()).collect::<Option<_>>()?;
            numbers.try_into().ok()
        };
        let list = |text: &str| -> Option<Vec<[f64; 4]>> {
            if text.trim().is_empty() {
                return Some(Vec::new());
            }
            text.split(',').take(MAX_PIECES + 1).map(one).collect()
        };
        let (own, beside) = text.split_once('|').unwrap_or((&text, ""));
        let pieces = list(own).zip(list(beside)).map(|(own, beside)| Pieces { own, beside });
        pieces.map(Some).ok_or_else(|| D::Error::custom("no boxes of ink"))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ChangeKind {
    Split,
    JoinNext,
    LeaveOut,
    Left,
    Right,
    Top,
    Bottom,
    Name,
    /// A box for ink that was in none.
    Add,
}

/// What was chosen of a letter.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Chosen {
    pub name: String,
    pub average: bool,
    /// Those on this page, in the order of the glyphs they become.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub examples: Vec<At>,
    /// Where each of them stands among the examples of all pages that were read together, from 1; empty when they are the first ones.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub nth: Vec<u32>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct At {
    pub x: f64,
    pub y: f64,
}

/// What was set for the outlines.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutlineWork {
    /// Of every drawing without numbers of its own.
    #[serde(default, skip_serializing_if = "OutlineNumbers::is_empty")]
    pub all: OutlineNumbers,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub own: Vec<OwnOutline>,
    /// Without it that of the master.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x_height: Option<f64>,
    /// The drawings of a letter do not take turns.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub not_in_turn: bool,
}

impl OutlineWork {
    pub fn is_empty(&self) -> bool {
        *self == OutlineWork::default()
    }
}

/// Only what is not as at the start.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutlineNumbers {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tolerance: Option<f64>,
    /// Degrees.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub corners: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upright: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<f64>,
    /// Percent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tidy: Option<f64>,
}

impl OutlineNumbers {
    pub fn is_empty(&self) -> bool {
        *self == OutlineNumbers::default()
    }
}

/// One drawing with numbers of its own, or changed by hand.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnOutline {
    pub name: String,
    /// The example; without it the average.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub example: Option<At>,
    /// All of its numbers that are not as at the start, whatever those of the others are; `None` goes by the others.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub numbers: Option<OutlineNumbers>,
    /// As it was drawn by hand, for letters of the height `x_height`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shapes: Vec<Shape>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x_height: Option<f64>,
}

/// A place in pixels of a scan as the share of it that is kept.
pub fn share(at: f64, size: f64) -> f64 {
    let share = (at / size * PLACES).round() / PLACES;
    if share.is_finite() { share + 0.0 } else { 0.0 }
}

impl Chosen {
    /// The examples, each with its place among those of all pages.
    pub fn in_order(&self) -> impl Iterator<Item = (u32, At)> + '_ {
        self.examples.iter().zip(1..).enumerate().map(|(i, (at, place))| (self.nth.get(i).copied().unwrap_or(place), *at))
    }
}

impl PageWork {
    /// Whether it is within the limits.
    pub fn check(&self) -> Result<(), String> {
        let place = |x: f64, y: f64| [x, y].iter().all(|v| (-BESIDE..=1.0 + BESIDE).contains(v));
        let number = |v: Option<f64>| v.is_none_or(|v| v.abs() <= MAX_COORDINATE);
        let named = |name: &str| !name.is_empty() && name.len() <= MAX_NAME_LEN;
        let counts = [self.lines.len(), self.changes.len(), self.letters.len(), self.outlines.own.len()];
        let examples: usize = self.letters.iter().map(|one| one.examples.len()).sum();
        let joined: usize = self.lines.iter().flat_map(|one| &one.joined).map(Vec::len).sum();
        let pieces = || self.changes.iter().filter_map(|one| one.ink.as_ref()).flat_map(|ink| [&ink.own, &ink.beside]);
        if pieces().any(|boxes| boxes.len() > MAX_PIECES) {
            return Err(format!("a change has more than {MAX_PIECES} pieces of ink"));
        }
        let boxes = pieces().map(Vec::len).sum();
        if counts.into_iter().chain([examples, joined, boxes]).any(|count| count > MAX_PAGE_ITEMS) {
            return Err(format!("it has more than {MAX_PAGE_ITEMS} lines, changes, letters or examples"));
        }
        let of_lines = self.lines.iter().flat_map(|line| [&line.typed, &line.read]).flatten();
        let names = self.changes.iter().filter_map(|one| one.name.as_ref()).chain(self.letters.iter().map(|one| &one.name));
        let texts = of_lines.chain(names).chain(self.outlines.own.iter().map(|one| &one.name)).chain(&self.script);
        if texts.fold(0usize, |sum, text| sum.saturating_add(text.len())) > MAX_PAGE_TEXT {
            return Err(format!("its texts are longer than {MAX_PAGE_TEXT} bytes"));
        }
        if [&self.script, &self.sum].into_iter().flatten().any(|text| !named(text)) {
            return Err("its script or its checksum is empty or too long".into());
        }
        let shares = [self.threshold, self.smallest_dot];
        if self.angle.is_some_and(|angle| !(angle.abs() <= 180.0)) || shares.iter().flatten().any(|v| !(0.0..=1.0).contains(v)) {
            return Err("its angle, threshold or smallest dot is out of range".into());
        }
        if self.lines.iter().flat_map(|one| &one.joined).flatten().any(|[first, last]| first > last || *last as usize > MAX_PAGE_TEXT) {
            return Err("a letter of several characters is out of range".into());
        }
        if self.letters.iter().any(|one| !one.nth.is_empty() && one.nth.len() != one.examples.len()) {
            return Err("the order of the examples of a letter does not go with them".into());
        }
        let to = |one: &LetterChange| place(one.to_x.unwrap_or_default(), one.to_y.unwrap_or_default());
        let places = self.lines.iter().all(|one| place(one.x, one.y))
            && self.changes.iter().all(|one| place(one.x, one.y) && to(one) && one.name.as_deref().is_none_or(named))
            && self.letters.iter().all(|one| named(&one.name) && one.examples.iter().all(|at| place(at.x, at.y)));
        if !places {
            return Err("a place is not on the page, or a letter has no name".into());
        }
        let on_page = |&[x, y, w, h]: &[f64; 4]| w > 0.0 && h > 0.0 && place(x - w / 2.0, y - h / 2.0) && place(x + w / 2.0, y + h / 2.0);
        if !pieces().flatten().all(on_page) {
            return Err("the ink of a change is not on the page".into());
        }
        let mut nodes = 0usize;
        for one in &self.outlines.own {
            if !named(&one.name) || one.example.is_some_and(|at| !place(at.x, at.y)) || !number(one.x_height) {
                return Err("an outline has no name or no place".into());
            }
            for shape in &one.shapes {
                let Shape::Path(path) = shape else { return Err("an outline drawn by hand is not made of paths".into()) };
                nodes = nodes.saturating_add(path.nodes.len());
                if nodes > MAX_OUTLINE_ELEMENTS || path.nodes.iter().any(|node| !(crate::in_range(node.x) && crate::in_range(node.y))) {
                    return Err("an outline drawn by hand is too long or out of range".into());
                }
            }
        }
        let all = self.outlines.own.iter().filter_map(|one| one.numbers).chain([self.outlines.all]);
        let mut numbers = all.flat_map(|n| [n.tolerance, n.corners, n.offset, n.upright, n.level, n.tidy]).chain([self.outlines.x_height]);
        if !numbers.all(number) {
            return Err("a number of an outline is out of range".into());
        }
        Ok(())
    }
}

/// Reads what is there, whatever it is: what is no work within the limits is [`PageWork::damaged`]. The text is taken as it stands first,
/// since a number too large or a nesting too deep would end the reading of the whole font.
pub fn lenient<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Arc<PageWork>>, D::Error> {
    let text = Box::<RawValue>::deserialize(d)?;
    let work = serde_json::from_str::<PageWork>(text.get()).ok().filter(|work| work.check().is_ok());
    Ok(Some(Arc::new(work.unwrap_or_else(|| PageWork { damaged: true, ..PageWork::default() }))))
}

/// Reads the label of a set ([`crate::ScanPage::set`]); what is none within the limits is left out.
pub fn lenient_set<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    let text = Box::<RawValue>::deserialize(d)?;
    Ok(serde_json::from_str::<String>(text.get()).ok().filter(|set| !set.is_empty() && set.len() <= MAX_NAME_LEN))
}
