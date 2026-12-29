//! What Han characters are made of: the components of Taiwan's CNS11643 list, how each looks, and the components of
//! every character of the list (`data/han-parts.bin`, made by `cargo run -p glyphcraft-han-data -- han-parts`; Open Government Data License,
//! `data/LICENSE-CNS11643.txt`). The file also holds the pictures of the 38 strokes of Unicode, from Jigmo (CC0).

use std::collections::HashMap;
use std::sync::OnceLock;

use crate::code_point_name;

static DATA: &[u8] = include_bytes!("../data/han-parts.bin");

/// The first bytes of the unpacked file, with the version of its layout.
const MAGIC: &[u8] = b"HANP\x02";
/// The largest unpacked file that is read.
const MAX_BYTES: usize = 8 << 20;
/// The most components and characters of a list, and points of one picture.
const MAX_PARTS: usize = 4_000;
const MAX_CHARACTERS: usize = 200_000;
const MAX_POINTS: usize = 4_000;

/// The sides of its box a form of a character stands at, as the ending of its name.
pub const PLACES: &[&str] = &["left", "right", "top", "bottom"];

/// The side of the square the points of a picture stand in.
pub const PICTURE: f32 = 255.0;

/// The Chinese names of the strokes of Unicode, from U+31C0 on. Each character stands for one letter of the stroke's
/// name in Unicode (HZG: 橫折鉤).
const STROKE_NAMES: [&str; 38] = [
    "提",
    "彎鉤",
    "斜鉤",
    "扁斜鉤",
    "豎彎",
    "橫折折",
    "橫折鉤",
    "橫撇",
    "橫折彎鉤",
    "豎折彎鉤",
    "橫折提",
    "橫折折撇",
    "橫撇彎鉤",
    "橫折彎",
    "橫折折折",
    "捺",
    "橫",
    "豎",
    "撇",
    "豎撇",
    "點",
    "橫折",
    "橫鉤",
    "豎折",
    "豎彎左",
    "豎提",
    "豎鉤",
    "撇點",
    "撇折",
    "提捺",
    "豎折折",
    "豎彎鉤",
    "橫斜彎鉤",
    "橫折折折鉤",
    "撇鉤",
    "圈",
    "橫斜鉤",
    "豎折撇",
];

/// The Chinese name of a stroke.
pub fn stroke_name(code_point: u32) -> Option<&'static str> {
    STROKE_NAMES.get(usize::try_from(code_point.checked_sub(0x31C0)?).ok()?).copied()
}

/// The first stroke of Unicode and their number.
pub const FIRST_STROKE: u32 = 0x31C0;
pub const STROKES: usize = 38;

/// A picture: closed outlines in the square [`PICTURE`] long, y down.
pub type Picture = Vec<Vec<[u8; 2]>>;

/// The picture of a stroke of Unicode.
pub fn stroke_picture(code_point: u32) -> Option<&'static Picture> {
    let at = usize::try_from(code_point.checked_sub(FIRST_STROKE)?).ok()?;
    // Most code points are no stroke: the data stays unread for them.
    (at < STROKES).then(|| parts().strokes.get(at))?.filter(|picture| !picture.is_empty())
}

/// What a component is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A character or stroke of its own.
    Character(u32),
    /// The form a character takes at a place: the character, and the place in [`PLACES`].
    Form(u32, u8),
    /// Neither: known by its number in the list alone.
    Part,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Component {
    /// Its number in the list.
    pub number: u16,
    pub kind: Kind,
    /// The closed outlines of its picture, x to the right and y down, in a square of side [`PICTURE`].
    pub picture: Vec<Vec<[u8; 2]>>,
}

impl Component {
    /// The name of its glyph. It stays the same for good.
    pub fn name(&self) -> String {
        match self.kind {
            Kind::Character(code) => code_point_name(code),
            Kind::Form(code, place) => format!("{}.{}", code_point_name(code), PLACES.get(usize::from(place)).unwrap_or(&"form")),
            Kind::Part => format!("_part.cns{}", self.number),
        }
    }

    /// The code point of its glyph; `None` for a component that is no character.
    pub fn code_point(&self) -> Option<u32> {
        match self.kind {
            Kind::Character(code) => Some(code),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Character {
    pub code: u32,
    /// It is in the first plane of the list: the common characters, over which the components are counted and ordered.
    pub common: bool,
    /// Places in [`Parts::components`].
    pub parts: Vec<u16>,
}

#[derive(Debug, Default)]
pub struct Parts {
    /// Those of the common characters first, in the order in which each next one makes the most characters possible.
    pub components: Vec<Component>,
    /// How many of `components` the common characters use.
    pub used: usize,
    pub characters: Vec<Character>,
    /// The pictures of the strokes, from [`FIRST_STROKE`] on.
    pub strokes: Vec<Picture>,
    /// For each component, how many common characters it is in.
    pub uses: Vec<u32>,
    by_name: HashMap<String, usize>,
    by_code: HashMap<u32, usize>,
}

impl Parts {
    pub fn new(components: Vec<Component>, used: usize, characters: Vec<Character>, strokes: Vec<Picture>) -> Parts {
        let mut uses = vec![0u32; components.len()];
        for character in characters.iter().filter(|c| c.common) {
            for (at, part) in character.parts.iter().enumerate() {
                // Counted once where a character has it twice.
                if character.parts.iter().take(at).all(|other| other != part)
                    && let Some(count) = uses.get_mut(usize::from(*part))
                {
                    *count = count.saturating_add(1);
                }
            }
        }
        let by_name = components.iter().enumerate().map(|(at, part)| (part.name(), at)).collect();
        let by_code = components.iter().enumerate().filter_map(|(at, part)| Some((part.code_point()?, at))).collect();
        Parts { used: used.min(components.len()), components, characters, strokes, uses, by_name, by_code }
    }

    /// The place of the component whose glyph has this name.
    pub fn named(&self, name: &str) -> Option<usize> {
        self.by_name.get(name).copied()
    }

    /// The place of the component that a glyph of this name or code point is.
    pub fn of(&self, name: &str, code_point: Option<u32>) -> Option<usize> {
        self.named(name).or_else(|| code_point.and_then(|code| self.by_code.get(&code).copied()))
    }

    /// How many characters the list counts over.
    pub fn common(&self) -> usize {
        self.characters.iter().filter(|c| c.common).count()
    }

    /// How many common characters are made of drawn components alone.
    pub fn enough_for(&self, drawn: impl Fn(usize) -> bool) -> usize {
        let drawn: Vec<bool> = (0..self.components.len()).map(drawn).collect();
        let has = |part: &u16| drawn.get(usize::from(*part)) == Some(&true);
        self.characters.iter().filter(|c| c.common && c.parts.iter().all(has)).count()
    }
}

/// The built-in list. It is empty when the data can't be read.
pub fn parts() -> &'static Parts {
    static PARTS: OnceLock<Parts> = OnceLock::new();
    PARTS.get_or_init(|| read(DATA).unwrap_or_default())
}

/// Whether the name is that of a form at a place, which is not exported.
pub fn is_form(name: &str) -> bool {
    // Most names have no such ending: the data stays unread for them.
    let ending = name.rsplit_once('.').is_some_and(|(_, end)| PLACES.contains(&end));
    ending && parts().named(name).and_then(|at| parts().components.get(at)).is_some_and(|c| matches!(c.kind, Kind::Form(..)))
}

struct Bytes<'a>(&'a [u8]);

impl Bytes<'_> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (head, rest) = self.0.split_first_chunk::<N>()?;
        self.0 = rest;
        Some(*head)
    }

    fn u8(&mut self) -> Option<u8> {
        self.take::<1>().map(|[b]| b)
    }

    fn u16(&mut self) -> Option<u16> {
        self.take().map(u16::from_le_bytes)
    }

    fn u32(&mut self) -> Option<u32> {
        self.take().map(u32::from_le_bytes)
    }

    fn count(&mut self, most: usize) -> Option<usize> {
        usize::try_from(self.u32()?).ok().filter(|n| *n <= most)
    }

    fn picture(&mut self) -> Option<Picture> {
        let mut picture = Vec::new();
        let mut points = 0usize;
        for _ in 0..self.u8()? {
            let length = usize::from(self.u16()?);
            points = points.saturating_add(length);
            if points > MAX_POINTS {
                return None;
            }
            picture.push((0..length).map(|_| self.take::<2>()).collect::<Option<Vec<_>>>()?);
        }
        Some(picture)
    }
}

/// Reads a file [`write`] made; `None` when it is damaged.
pub fn read(data: &[u8]) -> Option<Parts> {
    let raw = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(data, MAX_BYTES).ok()?;
    let mut bytes = Bytes(raw.strip_prefix(MAGIC)?);
    let count = bytes.count(MAX_PARTS)?;
    let used = bytes.count(count)?;
    let mut components = Vec::with_capacity(count);
    for _ in 0..count {
        let number = bytes.u16()?;
        let (tag, code, place) = (bytes.u8()?, bytes.u32()?, bytes.u8()?);
        let kind = match tag {
            0 => Kind::Character(code),
            1 => Kind::Form(code, place),
            _ => Kind::Part,
        };
        let picture = bytes.picture()?;
        components.push(Component { number, kind, picture });
    }
    let characters = bytes.count(MAX_CHARACTERS)?;
    let characters = (0..characters)
        .map(|_| {
            let (code, common) = (bytes.u32()?, bytes.u8()? != 0);
            let parts = (0..bytes.u8()?).map(|_| bytes.u16().filter(|p| usize::from(*p) < count)).collect::<Option<Vec<_>>>()?;
            Some(Character { code, common, parts })
        })
        .collect::<Option<Vec<_>>>()?;
    let strokes = (0..STROKES).map(|_| bytes.picture()).collect::<Option<Vec<_>>>()?;
    bytes.0.is_empty().then(|| Parts::new(components, used, characters, strokes))
}

#[cfg(any(test, feature = "build"))]
fn put(out: &mut Vec<u8>, picture: &[Vec<[u8; 2]>]) {
    out.push(u8::try_from(picture.len()).unwrap_or(u8::MAX));
    for outline in picture.iter().take(usize::from(u8::MAX)) {
        out.extend(u16::try_from(outline.len()).unwrap_or(u16::MAX).to_le_bytes());
        out.extend(outline.iter().take(usize::from(u16::MAX)).flatten());
    }
}

/// The file [`read`] reads.
#[cfg(any(test, feature = "build"))]
pub fn write(components: &[Component], used: usize, characters: &[Character], strokes: &[Picture]) -> Vec<u8> {
    let mut out = MAGIC.to_vec();
    let long = |n: usize| u32::try_from(n).unwrap_or(u32::MAX).to_le_bytes();
    out.extend(long(components.len()));
    out.extend(long(used));
    for part in components {
        out.extend(part.number.to_le_bytes());
        let (tag, code, place) = match part.kind {
            Kind::Character(code) => (0, code, 0),
            Kind::Form(code, place) => (1, code, place),
            Kind::Part => (2, 0, 0),
        };
        out.push(tag);
        out.extend(code.to_le_bytes());
        out.push(place);
        put(&mut out, &part.picture);
    }
    out.extend(long(characters.len()));
    for character in characters {
        out.extend(character.code.to_le_bytes());
        out.push(u8::from(character.common));
        out.push(u8::try_from(character.parts.len()).unwrap_or(u8::MAX));
        out.extend(character.parts.iter().take(usize::from(u8::MAX)).flat_map(|p| p.to_le_bytes()));
    }
    let none = Picture::new();
    for at in 0..STROKES {
        put(&mut out, strokes.get(at).unwrap_or(&none));
    }
    miniz_oxide::deflate::compress_to_vec_zlib(&out, 9)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    /// The counts of the list as published, and of the order the components stand in.
    #[test]
    fn the_list_reads_back_and_a_damaged_one_is_empty() {
        let list = read(DATA).unwrap();
        assert_eq!((list.used, list.common()), (494, 5414));
        assert_eq!(list.enough_for(|at| at < 200), 3265);
        assert_eq!(list.enough_for(|at| at < 494), 5414);
        assert!(list.strokes.len() == STROKES && list.strokes.iter().all(|picture| !picture.is_empty()));
        for damaged in [&DATA[..DATA.len() / 2], &[], b"nothing"] {
            assert!(read(damaged).is_none());
        }
        let mut cut = write(&list.components, list.used, &list.characters, &list.strokes);
        cut.truncate(cut.len() - 3);
        assert!(read(&cut).is_none());
    }
}
