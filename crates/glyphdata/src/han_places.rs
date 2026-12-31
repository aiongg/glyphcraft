//! Where the components of Han characters stand (`data/han-places.bin`, made by `cargo run -p glyphcraft-han-data -- han-places`): the
//! structure from BabelStone's `IDS.TXT` (free for every use), the boxes measured on the outlines of Jigmo (CC0), and
//! the components from Taiwan's CNS11643 list ([`crate::han_parts`]).

use std::collections::HashMap;
use std::sync::OnceLock;

static DATA: &[u8] = include_bytes!("../data/han-places.bin");

/// The first bytes of the unpacked file, with the version of its layout.
const MAGIC: &[u8] = b"HANB\x01";
/// The largest unpacked file that is read.
const MAX_BYTES: usize = 8 << 20;
const MAX_CHARACTERS: usize = 200_000;
/// The most components of one character.
pub const MAX_COMPONENTS: usize = 64;

/// A box as left, bottom, right, top, in thousandths of the em, y up.
pub type Frame = [f32; 4];

/// The range one byte of a box covers, in thousandths of the em.
const LOW: f32 = -200.0;
const SPAN: f32 = 1200.0;

fn byte(v: f32) -> u8 {
    ((v - LOW) / SPAN * 255.0).round().clamp(0.0, 255.0) as u8
}

fn value(b: u8) -> f32 {
    f32::from(b) / 255.0 * SPAN + LOW
}

/// One component of a character.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    /// The number of the component in Taiwan's list.
    pub number: u16,
    /// The side it stands at, as a place in [`crate::han_parts::PLACES`].
    pub side: Option<u8>,
    pub frame: Frame,
}

#[derive(Debug, Default)]
pub struct Places {
    /// The box the largest characters of the measured font fill.
    pub face: Frame,
    characters: HashMap<u32, Vec<Placed>>,
}

impl Places {
    /// The components of the character, in the order of the list; `None` where they are not known.
    pub fn of(&self, code: u32) -> Option<&[Placed]> {
        self.characters.get(&code).map(Vec::as_slice)
    }

    /// Where the components `numbers` usually stand at `side`: the middle of all their boxes there, in the characters that
    /// have one of them.
    pub fn usual(&self, numbers: &[u16], side: u8) -> Option<Frame> {
        let there = |p: &&Placed| p.side == Some(side) && numbers.contains(&p.number);
        let all: Vec<Frame> = self.characters.values().flatten().filter(there).map(|p| p.frame).collect();
        let mut out = [0.0; 4];
        for (i, to) in out.iter_mut().enumerate() {
            let mut values: Vec<f32> = all.iter().filter_map(|frame| frame.get(i).copied()).collect();
            values.sort_by(f32::total_cmp);
            *to = *values.get(values.len() / 2)?;
        }
        Some(out)
    }

    pub fn len(&self) -> usize {
        self.characters.len()
    }

    pub fn is_empty(&self) -> bool {
        self.characters.is_empty()
    }
}

/// The built-in data. It is empty when it can't be read.
pub fn places() -> &'static Places {
    static PLACES: OnceLock<Places> = OnceLock::new();
    PLACES.get_or_init(|| read(DATA).unwrap_or_default())
}

/// Whether a drawing in the glyph of this name and code point stays through Create Composite: that of a Chinese
/// character, or of a component that is no character.
pub fn is_kept(name: &str, code_point: Option<u32>) -> bool {
    let code = code_point.or_else(|| crate::parse_code_point_name(name));
    let ideograph = code
        .is_some_and(|c| matches!(c, 0x2E80..=0x2FDF | 0x31C0..=0x31EF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x3FFFF));
    ideograph || name.starts_with("_part.cns") || crate::han_parts::is_form(name)
}

struct Bytes<'a>(&'a [u8]);

impl Bytes<'_> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (head, rest) = self.0.split_first_chunk::<N>()?;
        self.0 = rest;
        Some(*head)
    }

    fn frame(&mut self) -> Option<Frame> {
        self.take::<4>().map(|b| b.map(value))
    }
}

/// Reads a file [`write`] made; `None` when it is damaged.
pub fn read(data: &[u8]) -> Option<Places> {
    let raw = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(data, MAX_BYTES).ok()?;
    let mut bytes = Bytes(raw.strip_prefix(MAGIC)?);
    let face = bytes.frame()?;
    if !(face[2] > face[0] && face[3] > face[1]) {
        return None;
    }
    let count = usize::try_from(u32::from_le_bytes(bytes.take()?)).ok().filter(|n| *n <= MAX_CHARACTERS)?;
    let mut characters = HashMap::with_capacity(count);
    for _ in 0..count {
        let code = u32::from_le_bytes(bytes.take()?);
        let [n] = bytes.take()?;
        if n == 0 || usize::from(n) > MAX_COMPONENTS {
            return None;
        }
        let parts = (0..n)
            .map(|_| {
                let packed = u16::from_le_bytes(bytes.take()?);
                let side = u8::try_from(packed >> 13).ok().and_then(|s| s.checked_sub(1));
                let frame = bytes.frame()?;
                (frame[2] >= frame[0] && frame[3] >= frame[1]).then_some(Placed { number: packed & 0x1FFF, side, frame })
            })
            .collect::<Option<Vec<_>>>()?;
        characters.insert(code, parts);
    }
    bytes.0.is_empty().then_some(Places { face, characters })
}

/// The file [`read`] reads.
#[cfg(any(test, feature = "build"))]
pub fn write(face: Frame, characters: &[(u32, Vec<Placed>)]) -> Vec<u8> {
    let mut out = MAGIC.to_vec();
    out.extend(face.map(byte));
    out.extend(u32::try_from(characters.len()).unwrap_or(u32::MAX).to_le_bytes());
    for (code, parts) in characters {
        let parts = parts.get(..parts.len().min(MAX_COMPONENTS)).unwrap_or_default();
        out.extend(code.to_le_bytes());
        out.push(u8::try_from(parts.len()).unwrap_or(u8::MAX));
        for part in parts {
            let side = part.side.map_or(0, |s| u16::from(s).saturating_add(1));
            out.extend((part.number & 0x1FFF | side << 13).to_le_bytes());
            out.extend(part.frame.map(byte));
        }
    }
    miniz_oxide::deflate::compress_to_vec_zlib(&out, 9)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn the_data_reads_back_and_a_damaged_one_is_empty() {
        let data = read(DATA).unwrap();
        let grove = data.of(0x6797).unwrap();
        assert_eq!(grove.len(), 2);
        assert!(grove[0].frame[2] <= grove[1].frame[2] && grove[0].side == Some(0));
        for damaged in [&DATA[..DATA.len() / 2], &[], b"nothing"] {
            assert!(read(damaged).is_none());
        }
        let cut = write(data.face, &[(0x6797, grove.to_vec())]);
        assert!(read(&cut[..cut.len() - 3]).is_none() && read(&cut).is_some());
    }
}
