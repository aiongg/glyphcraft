//! The glyphs of a native file read and written one by one, on several threads.
//!
//! A font of 65,535 glyphs is half a gigabyte of JSON, and many times that as one tree. Here only the
//! glyphs a thread works on are trees. The file is the same, byte for byte, as [`layout::write`] makes of
//! the whole tree, and what is read is what [`unknown`] reads. A font or file with keys of a newer build
//! needs the whole tree, and so does the message about a file that does not read: both functions then
//! give `None`.

use std::borrow::Cow;
use std::fmt;
use std::sync::Arc;

use glyphcraft_geom::parallel::{Failure, map};
use glyphcraft_model::{Font, Glyph, GlyphTable};
use serde::de::{Error as _, MapAccess, Visitor};
use serde::{Deserialize, Deserializer};
use serde_json::Value;
use serde_json::value::RawValue;

use crate::{layout, unknown};

/// The font's field that holds the glyphs.
const GLYPHS: &str = "glyphs";
/// The glyphs one job takes.
const CHUNK: usize = 128;
/// The depth of a glyph in the file: in the list `glyphs` of the object `font`.
const DEPTH: usize = 3;

fn stopped<E>(failure: Failure<E>, error: impl Fn(String) -> E) -> E {
    match failure {
        Failure::Failed(e) => e,
        Failure::Cancelled => error("the work was stopped".into()),
        Failure::Panicked { message, .. } => error(message),
    }
}

/// The font without its glyphs as a tree, and the glyphs' text in runs of [`CHUNK`].
pub fn write(font: &Font) -> Result<Option<(Value, Vec<String>)>, serde_json::Error> {
    let mut rest = font.clone();
    rest.glyphs = GlyphTable::default();
    let Some(value) = unknown::to_value_as_is(&rest)? else { return Ok(None) };
    let chunks: Vec<&[Arc<Glyph>]> = font.glyphs.chunks(CHUNK).collect();
    let done = map(
        &chunks,
        || (),
        |(), _, glyphs| {
            let mut out = String::new();
            for (i, g) in glyphs.iter().enumerate() {
                let Some(v) = unknown::to_value_as_is(&**g)? else { return Ok(None) };
                if i > 0 {
                    out.push_str(",\n");
                }
                layout::indent(&mut out, DEPTH);
                layout::write(&mut out, &v, DEPTH);
            }
            Ok(Some(out))
        },
    );
    let done: Vec<Option<String>> = done.map_err(|f| stopped(f, <serde_json::Error as serde::ser::Error>::custom::<String>))?;
    Ok(done.into_iter().collect::<Option<Vec<String>>>().map(|glyphs| (value, glyphs)))
}

/// Writes what [`write`] gave, as the value of the key `font`.
pub fn lay_out(out: &mut String, font: &Value, glyphs: Vec<String>) {
    let Value::Object(fields) = font else { return layout::write(out, font, 1) };
    out.reserve(glyphs.iter().map(|g| g.len() + 2).sum());
    let mut glyphs = Some(glyphs).filter(|g| !g.is_empty());
    out.push_str("{\n");
    for (i, (key, value)) in fields.iter().enumerate() {
        layout::indent(out, 2);
        layout::key(out, key);
        match (key.as_str(), &mut glyphs) {
            (GLYPHS, slot @ Some(_)) => {
                out.push_str("[\n");
                for (n, text) in slot.take().into_iter().flatten().enumerate() {
                    if n > 0 {
                        out.push_str(",\n");
                    }
                    out.push_str(&text);
                }
                out.push('\n');
                layout::indent(out, 2);
                out.push(']');
            }
            _ => layout::write(out, value, 2),
        }
        out.push_str(if i + 1 < fields.len() { ",\n" } else { "\n" });
    }
    layout::indent(out, 1);
    out.push('}');
}

/// The font's JSON, split: the object without its glyphs, and each glyph's own text.
struct Split<'a> {
    rest: String,
    glyphs: Vec<&'a RawValue>,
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
                while let Some(key) = map.next_key::<Cow<'de, str>>()? {
                    if key == GLYPHS {
                        if glyphs.is_some() {
                            return Err(A::Error::duplicate_field(GLYPHS));
                        }
                        glyphs = Some(map.next_value::<Vec<&'de RawValue>>()?);
                    } else {
                        let value: &'de RawValue = map.next_value()?;
                        rest.push(',');
                        rest.push_str(&Value::String(key.into_owned()).to_string());
                        rest.push(':');
                        rest.push_str(value.get());
                    }
                }
                rest.push('}');
                Ok(Split { rest, glyphs: glyphs.ok_or_else(|| A::Error::missing_field(GLYPHS))? })
            }
        }
        d.deserialize_map(Fields)
    }
}

/// `json` as a `T` when it reads without a skipped key.
fn whole<T: serde::de::DeserializeOwned>(json: &str) -> Option<T> {
    let mut skipped = false;
    let mut d = serde_json::Deserializer::from_str(json);
    let read = serde_ignored::deserialize(&mut d, |_| skipped = true).ok()?;
    d.end().ok()?;
    (!skipped).then_some(read)
}

/// The font `json` holds; `None` when it does not read or has a key this build does not know.
pub fn read(json: &str) -> Option<Font> {
    let split: Split<'_> = serde_json::from_str(json).ok()?;
    let mut font: Font = whole(&split.rest)?;
    let glyphs = map(&split.glyphs, || (), |(), _, raw| whole::<Arc<Glyph>>(raw.get()).ok_or(())).ok()?;
    font.glyphs = GlyphTable::from_glyphs(glyphs);
    Some(font)
}
