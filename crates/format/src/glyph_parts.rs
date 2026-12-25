//! The glyphs of a native file read and written one by one, on several threads.
//!
//! A font of 65,535 glyphs is a gigabyte of JSON, and many times that as one tree. Here only the glyphs a thread works
//! on are trees, and the text goes on as soon as a run of glyphs is done. The file is the same, byte for byte, as
//! [`layout::write`] makes of the whole tree; only a folded key that cannot go back to its place ([`unknown::to_value`])
//! keeps no other glyph's keys folded.

use std::borrow::Cow;
use std::fmt;
use std::ops::Range;
use std::sync::Arc;

use glyphcraft_geom::parallel::{Failure, map};
use glyphcraft_model::{Font, Glyph, GlyphTable, Layer, MAX_GLYPHS, Shape};
use serde::de::{DeserializeOwned, Error as _, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};
use serde_json::Value;
use serde_json::value::RawValue;

use crate::{FormatError, layout, unknown};

/// The font's field that holds the glyphs.
const GLYPHS: &str = "glyphs";
/// The most glyphs one job takes.
const CHUNK: usize = 128;
/// A job takes no further glyph once it has this many nodes ([`weight`]): a node takes some 600 bytes as a tree.
const JOB_NODES: usize = 1 << 14;
/// The jobs whose text is held at once: at most this many, and no further one past this many nodes.
const RUN_JOBS: usize = 128;
const RUN_NODES: usize = 1 << 18;
/// The depth of a glyph in the file: in the list `glyphs` of the object `font`.
const DEPTH: usize = 3;
/// Fewest bytes a node takes in the file: its line without what is optional.
const NODE_BYTES: usize = 54;

fn encode(e: serde_json::Error) -> FormatError {
    FormatError::Encode(e.to_string())
}

fn stopped(failure: Failure<FormatError>) -> FormatError {
    match failure {
        Failure::Failed(e) => e,
        Failure::Cancelled => FormatError::Encode("the work was stopped".into()),
        Failure::Panicked { message, .. } => FormatError::Encode(message),
    }
}

/// The nodes of a glyph, its backgrounds' included.
fn nodes(glyph: &Glyph) -> usize {
    let of = |shapes: &[Shape]| shapes.iter().map(|s| if let Shape::Path(p) = s { p.nodes.len() } else { 0 }).sum::<usize>();
    glyph.layers.iter().map(|l| of(&l.shapes) + l.info.background.as_ref().map_or(0, |b| of(&b.shapes))).sum()
}

/// What a glyph counts for in a job: its nodes, and some for the layers and what else is in them.
fn weight(glyph: &Glyph) -> usize {
    let of = |l: &Layer| 16usize.saturating_add(l.shapes.len()).saturating_add(l.info.hints.len()).saturating_add(l.anchors.len());
    glyph.layers.iter().map(of).fold(nodes(glyph).saturating_add(4), usize::saturating_add)
}

/// Fewest bytes the text of `font` has, which is the file before compression.
pub fn least_size(font: &Font) -> usize {
    font.glyphs.iter().map(|g| nodes(g).saturating_mul(NODE_BYTES)).fold(0, usize::saturating_add)
}

/// `weights` cut into runs in their order: a run ends at `count` items, or with the item that brings it to `most`.
fn runs(weights: impl IntoIterator<Item = usize>, count: usize, most: usize) -> Vec<(Range<usize>, usize)> {
    let mut out = Vec::new();
    let (mut start, mut sum, mut end) = (0, 0usize, 0);
    for (i, weight) in weights.into_iter().enumerate() {
        sum = sum.saturating_add(weight);
        end = i + 1;
        if end - start >= count || sum >= most {
            out.push((start..end, sum));
            (start, sum) = (end, 0);
        }
    }
    if end > start {
        out.push((start..end, sum));
    }
    out
}

/// The font without its glyphs, as a tree.
pub fn rest(font: &Font) -> Result<Value, FormatError> {
    let mut rest = font.clone();
    rest.glyphs = GlyphTable::default();
    unknown::to_value(&rest, |f| f.check().is_ok()).map_err(encode)
}

/// The text of `glyphs`, each on lines of its own, without what goes between two runs.
fn text(font: &Font, glyphs: &[Arc<Glyph>]) -> Result<String, FormatError> {
    let mut out = String::new();
    for (i, g) in glyphs.iter().enumerate() {
        let v = unknown::to_value(&**g, |g| font.check_glyph(g).is_ok()).map_err(encode)?;
        if i > 0 {
            out.push_str(",\n");
        }
        layout::indent(&mut out, DEPTH);
        layout::write(&mut out, &v, DEPTH);
    }
    Ok(out)
}

/// Writes `font` as the value of the key `font`, piece by piece, to `out`. `rest` is what [`rest`] gave.
pub fn write(font: &Font, rest: &Value, out: &mut dyn FnMut(&str) -> Result<(), FormatError>) -> Result<(), FormatError> {
    let no_glyphs = || FormatError::Encode("the font has no list of glyphs".into());
    let fields = rest.as_object().filter(|fields| fields.contains_key(GLYPHS)).ok_or_else(no_glyphs)?;
    let mut piece = String::from("{\n");
    for (i, (key, value)) in fields.iter().enumerate() {
        layout::indent(&mut piece, 2);
        layout::key(&mut piece, key);
        if key == GLYPHS && !font.glyphs.is_empty() {
            piece.push_str("[\n");
            out(&piece)?;
            piece.clear();
            glyphs(font, out)?;
            piece.push('\n');
            layout::indent(&mut piece, 2);
            piece.push(']');
        } else {
            layout::write(&mut piece, value, 2);
        }
        piece.push_str(if i + 1 < fields.len() { ",\n" } else { "\n" });
    }
    layout::indent(&mut piece, 1);
    piece.push('}');
    out(&piece)
}

fn glyphs(font: &Font, out: &mut dyn FnMut(&str) -> Result<(), FormatError>) -> Result<(), FormatError> {
    let all = font.glyphs.as_arcs();
    let jobs = runs(all.iter().map(|g| weight(g)), CHUNK, JOB_NODES);
    let mut first = true;
    for (run, _) in runs(jobs.iter().map(|(_, weight)| *weight), RUN_JOBS, RUN_NODES) {
        let jobs = jobs.get(run).unwrap_or_default();
        let done = map(jobs, || (), |(), _, (range, _)| text(font, all.get(range.clone()).unwrap_or_default())).map_err(stopped)?;
        for text in done {
            if !std::mem::take(&mut first) {
                out(",\n")?;
            }
            out(&text)?;
        }
    }
    Ok(())
}

/// `font` without the keys of a newer build it holds, and their number.
pub fn without_unknown(font: &Font) -> Result<(Font, usize), FormatError> {
    let mut rest = font.clone();
    rest.glyphs = GlyphTable::default();
    let (mut out, mut dropped) = unknown::without(&rest).map_err(encode)?.unwrap_or((rest, 0));
    let bare = map(font.glyphs.as_arcs(), || (), |(), _, g| unknown::without(&**g).map_err(encode)).map_err(stopped)?;
    let glyphs = font.glyphs.iter().zip(bare).map(|(g, bare)| match bare {
        Some((bare, n)) => {
            dropped += n;
            Arc::new(bare)
        }
        None => Arc::clone(g),
    });
    out.glyphs = GlyphTable::from_glyphs(glyphs.collect());
    // Not part of the JSON.
    out.source.compressed = font.source.compressed;
    Ok((out, dropped))
}

/// Fields of the font that can be very large (`files` holds images), and are optional. Past [`LARGE`] bytes one is read by
/// itself, so that the tree that keeps unknown keys beside it stays small.
const LARGE_FIELDS: [&str; 4] = ["files", "kerning", "features", "bitmap_strikes"];
const LARGE: usize = 1 << 20;

/// Reads a field of [`LARGE_FIELDS`] into `font`; false when it does not read, or has a key this build does not know:
/// that one belongs in an object around it.
fn read_large(font: &mut Font, key: &str, json: &str) -> bool {
    fn item<T: DeserializeOwned>(json: &str) -> Option<T> {
        let mut skipped = false;
        let mut d = serde_json::Deserializer::from_str(json);
        let item = serde_ignored::deserialize(&mut d, |_| skipped = true).ok()?;
        (!skipped).then_some(item)
    }
    fn into<T: DeserializeOwned>(field: &mut T, json: &str) -> bool {
        item(json).map(|read| *field = read).is_some()
    }
    match key {
        "files" => into(&mut font.files, json),
        "kerning" => into(&mut font.kerning, json),
        "features" => into(&mut font.features, json),
        "bitmap_strikes" => into(&mut font.bitmap_strikes, json),
        _ => false,
    }
}

/// The font's JSON, split: the object without its glyphs, and each glyph's own text.
struct Split<'a> {
    rest: String,
    glyphs: Vec<&'a RawValue>,
    /// The fields of [`LARGE_FIELDS`] that are not in `rest`.
    large: Vec<(&'static str, &'a RawValue)>,
}

impl Split<'_> {
    /// Puts `key` back into `rest`.
    fn put_back(&mut self, key: &str, value: &RawValue) {
        self.rest.truncate(self.rest.len().saturating_sub(1));
        self.rest.push(',');
        layout::key(&mut self.rest, key);
        self.rest.push_str(value.get());
        self.rest.push('}');
    }
}

/// The glyphs' texts; more than a font can have are refused as they are counted.
struct Glyphs<'a>(Vec<&'a RawValue>);

impl<'de: 'a, 'a> Deserialize<'de> for Glyphs<'a> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Items;
        impl<'de> Visitor<'de> for Items {
            type Value = Glyphs<'de>;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a list of glyphs")
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Glyphs<'de>, A::Error> {
                let mut out = Vec::new();
                while out.len() < MAX_GLYPHS {
                    let Some(glyph) = seq.next_element::<&'de RawValue>()? else { return Ok(Glyphs(out)) };
                    out.push(glyph);
                }
                match seq.next_element::<IgnoredAny>()? {
                    Some(_) => Err(A::Error::custom("too many glyphs")),
                    None => Ok(Glyphs(out)),
                }
            }
        }
        d.deserialize_seq(Items)
    }
}

impl<'de: 'a, 'a> Deserialize<'de> for Split<'a> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Fields;
        impl<'de> Visitor<'de> for Fields {
            type Value = Split<'de>;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a font")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Split<'de>, A::Error> {
                let mut rest = String::from("{\"glyphs\":[]");
                let mut glyphs = None;
                let mut large: Vec<(&'static str, &'de RawValue)> = Vec::new();
                let mut seen: Vec<&'static str> = Vec::new();
                while let Some(key) = map.next_key::<Cow<'de, str>>()? {
                    if key == GLYPHS {
                        if glyphs.is_some() {
                            return Err(A::Error::duplicate_field(GLYPHS));
                        }
                        glyphs = Some(map.next_value::<Glyphs<'de>>()?.0);
                    } else {
                        let value: &'de RawValue = map.next_value()?;
                        if let Some(field) = LARGE_FIELDS.into_iter().find(|field| *field == key) {
                            if seen.contains(&field) {
                                return Err(A::Error::duplicate_field(field));
                            }
                            seen.push(field);
                            if value.get().len() > LARGE {
                                large.push((field, value));
                                continue;
                            }
                        }
                        rest.push(',');
                        rest.push_str(&Value::String(key.into_owned()).to_string());
                        rest.push(':');
                        rest.push_str(value.get());
                    }
                }
                rest.push('}');
                Ok(Split { rest, glyphs: glyphs.ok_or_else(|| A::Error::missing_field(GLYPHS))?, large })
            }
        }
        d.deserialize_map(Fields)
    }
}

/// The font `json` holds, with the keys this build does not know folded into it, and a line for each kind of key that
/// has no place; `None` when it does not read: reading it whole ([`unknown::parse`]) then says why.
pub fn read(json: &str) -> Option<(Font, Vec<String>)> {
    let mut split: Split<'_> = serde_json::from_str(json).ok()?;
    let mut large = Font::new("");
    let mut apart = Vec::new();
    for (field, value) in std::mem::take(&mut split.large) {
        if read_large(&mut large, field, value.get()) { apart.push(field) } else { split.put_back(field, value) }
    }
    let budget = unknown::Budget::new();
    let rest = unknown::parse::<Font>(&split.rest, &budget).ok()?;
    let read = map(&split.glyphs, || (), |(), _, raw| unknown::parse::<Glyph>(raw.get(), &budget).map_err(|_| ())).ok()?;
    let (mut font, mut lost) = (rest.item, rest.lost);
    for field in apart {
        match field {
            "files" => font.files = std::mem::take(&mut large.files),
            "kerning" => font.kerning = std::mem::take(&mut large.kerning),
            "features" => font.features = std::mem::take(&mut large.features),
            _ => font.bitmap_strikes = std::mem::take(&mut large.bitmap_strikes),
        }
    }
    let mut glyphs = Vec::with_capacity(read.len());
    for one in read {
        glyphs.push(Arc::new(one.item));
        lost.extend(one.lost.into_iter().map(|key| format!("{GLYPHS}.*.{key}")));
    }
    font.glyphs = GlyphTable::from_glyphs(glyphs);
    Some((font, unknown::lost_lines(lost)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_end_at_the_count_and_at_the_weight() {
        let cut = |weights: &[usize]| runs(weights.iter().copied(), 3, 10).into_iter().map(|(r, w)| (r.len(), w)).collect::<Vec<_>>();
        assert_eq!(cut(&[]), []);
        assert_eq!(cut(&[1, 1, 1, 1]), [(3, 3), (1, 1)]);
        assert_eq!(cut(&[4, 7, 50, 1]), [(2, 11), (1, 50), (1, 1)]);
    }
}
