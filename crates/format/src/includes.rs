//! What an agent kept to a folder may write: no include that the file at that place doesn't have already.
//!
//! Feature code is read later with the rights of whoever compiles it, and from which folder a font will look a path up then
//! can't be known when it is written. So no path is judged: such an agent adds no include at all. It is asked where the
//! bytes of a request's file are written, whatever the file is called and whichever command writes it.
//!
//! The includes of a file are those in the texts that its reader takes from it. Which of them is feature code isn't asked:
//! notes and names become code too, and a comment can be code later. So ordinary text with an `include( )` counts as well.

use std::cell::Cell;
use std::collections::{BTreeMap, HashSet};
use std::io::{self, Write};
use std::path::Path;

use glyphcraft_plist::{Value as Plist, openstep, xml};
use serde::de::{DeserializeSeed, Deserializer, MapAccess, SeqAccess, Visitor};

/// Endings of files that are never feature code: what such a file holds outside its texts is read by nobody, and one that
/// can't be read is refused. A file of any other name counts as feature code as well.
const STRUCTURED: [&str; 8] = ["glyphcraft", "glyphcraftproject", "glyphs", "glyph", "plist", "designspace", "glif", "json"];
/// Most different includes of one file.
const MAX_INCLUDES: usize = 10_000;
/// Most characters of an include, and of the name of its place, that a message shows.
const MAX_SHOWN: usize = 200;

/// Includes, each with the place where it stands.
pub type Includes = BTreeMap<String, String>;

fn refused(why: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, format!("automation path rejected: {why}"))
}

/// What an agent is told that adds `include(path)` in `place`.
pub fn refusal(path: &str, place: &str) -> String {
    let shown = |text: &str| text.chars().take(MAX_SHOWN).collect::<String>();
    format!(
        "an agent kept to a folder adds no include, not in a comment or other text either, and this is new: include({}) in {}. The person can add it, or the code itself can go into the font",
        shown(path),
        shown(place)
    )
}

/// May `bytes` be written to `path`? Always, without roots in force.
pub fn check(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if crate::access::current().is_none() {
        return Ok(());
    }
    let found = includes(path, bytes)?;
    if found.is_empty() {
        return Ok(());
    }
    let there = crate::access::unguarded(|| if path.is_file() { std::fs::read(path) } else { Ok(Vec::new()) });
    // One that can't be read has none.
    let there = there.and_then(|bytes| includes(path, &bytes)).unwrap_or_default();
    found.iter().find(|(include, _)| !there.contains_key(*include)).map_or(Ok(()), |(include, place)| Err(refused(refusal(include, place))))
}

/// The includes of the file `bytes`, which is or will be at `path`.
fn includes(path: &Path, bytes: &[u8]) -> io::Result<Includes> {
    let unread = |why: &dyn std::fmt::Display| refused(format!("the file can't be read, so what it includes isn't known: {why}"));
    let mut found = Includes::new();
    if glyphcraft_io_ufo::zip::is_zip(bytes) {
        for (entry, bytes) in glyphcraft_io_ufo::zip::read_archive(bytes).map_err(|e| unread(&e))? {
            add_file(Path::new(&entry), &bytes, &mut found)?;
        }
    } else if crate::gzip::is_gzip(bytes) {
        add_file(path, &crate::gzip::decompress(bytes).map_err(|e| unread(&e))?, &mut found)?;
    } else {
        add_file(path, bytes, &mut found)?;
    }
    Ok(found)
}

/// Adds the includes of a file that is not packed.
fn add_file(path: &Path, bytes: &[u8], found: &mut Includes) -> io::Result<()> {
    let text = String::from_utf8_lossy(bytes);
    let body = text.trim_start_matches('\u{feff}').trim_start();
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let structured = path.extension().is_some_and(|ending| STRUCTURED.iter().any(|one| ending.eq_ignore_ascii_case(one)));
    let mut added = Ok(());
    let read = strings(body, &mut |key, text| {
        if added.is_ok() {
            added = add_text(text, || format!("`{key}` of {name}"), found);
        }
    })?;
    added?;
    if !read && !body.is_empty() && (structured || crate::folder::is_native(body)) {
        return Err(refused("the file can't be read, so what it includes isn't known"));
    }
    if structured { Ok(()) } else { add_text(body, || name.to_string(), found) }
}

/// Adds the includes of a text that stands in `place`.
fn add_text(text: &str, place: impl Fn() -> String, found: &mut Includes) -> io::Result<()> {
    for path in glyphcraft_fea::included_paths(text).ok_or_else(|| refused("the includes of the file are too long"))? {
        found.entry(path).or_insert_with(&place);
    }
    if found.len() > MAX_INCLUDES { Err(refused("too many includes in one file")) } else { Ok(()) }
}

/// Hands every text in `body`, a property list in either syntax, another XML file or JSON, to `each`, as the readers of these
/// take it, after the name of what it is the value of. `false` when `body` is none of them.
fn strings(body: &str, each: &mut dyn FnMut(&str, &str)) -> io::Result<bool> {
    if body.starts_with('<') {
        let Ok(document) = xml::parse(body) else { return Ok(false) };
        let mut left = vec![(document.root.name().to_string(), &document.root)];
        while let Some((name, element)) = left.pop() {
            element.attrs().iter().for_each(|attribute| each(&attribute.name, &attribute.value));
            each(&name, &element.text());
            // In a property list the values of a dictionary follow their keys.
            let mut key = None;
            for child in element.elements() {
                if child.name() == "key" {
                    key = Some(child.text());
                }
                let called = match element.name() {
                    "array" => Some(name.clone()),
                    "dict" => key.clone(),
                    _ => None,
                };
                left.push((called.unwrap_or_else(|| child.name().to_string()), child));
            }
        }
        return Ok(true);
    }
    let twice = Cell::new(false);
    let mut json = serde_json::Deserializer::from_str(body);
    if let Ok(top) = (Texts { key: "", twice: &twice, each: &mut *each }).deserialize(&mut json)
        && json.end().is_ok()
    {
        if twice.get() {
            return Err(refused("an object in the file has the same key twice, and readers differ in which of them counts"));
        }
        top.hand_to("", each);
        return Ok(true);
    }
    let Ok(document) = openstep::parse(body) else { return Ok(false) };
    let mut left = vec![("", &document.root)];
    while let Some((name, value)) = left.pop() {
        match value {
            Plist::String(text) => each(name, text.as_str()),
            Plist::Array(array) => left.extend(array.items.iter().map(|item| (name, item))),
            Plist::Dict(dict) => {
                for (key, value) in &dict.entries {
                    each(key.as_str(), key.as_str());
                    left.push((key.as_str(), value));
                }
            }
            _ => {}
        }
    }
    Ok(true)
}

/// Reads a JSON value and hands on the strings in it, but for those that it may be up to what is around it to join.
struct Texts<'a> {
    /// What the value is the value of.
    key: &'a str,
    /// Set when an object has a key twice.
    twice: &'a Cell<bool>,
    each: &'a mut dyn FnMut(&str, &str),
}

enum Held {
    Nothing,
    Text(String),
    /// A list of nothing but strings.
    List(Vec<String>),
}

impl Held {
    fn hand_to(self, key: &str, each: &mut dyn FnMut(&str, &str)) {
        match self {
            Held::Nothing => {}
            Held::Text(text) => each(key, &text),
            Held::List(texts) => texts.iter().for_each(|text| each(key, text)),
        }
    }
}

impl<'de> DeserializeSeed<'de> for Texts<'_> {
    type Value = Held;
    fn deserialize<D: Deserializer<'de>>(self, from: D) -> Result<Held, D::Error> {
        from.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Texts<'_> {
    type Value = Held;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a JSON value")
    }
    fn visit_bool<E>(self, _: bool) -> Result<Held, E> {
        Ok(Held::Nothing)
    }
    fn visit_i64<E>(self, _: i64) -> Result<Held, E> {
        Ok(Held::Nothing)
    }
    fn visit_u64<E>(self, _: u64) -> Result<Held, E> {
        Ok(Held::Nothing)
    }
    fn visit_f64<E>(self, _: f64) -> Result<Held, E> {
        Ok(Held::Nothing)
    }
    fn visit_unit<E>(self) -> Result<Held, E> {
        Ok(Held::Nothing)
    }
    fn visit_str<E>(self, text: &str) -> Result<Held, E> {
        Ok(Held::Text(text.to_string()))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut items: A) -> Result<Held, A::Error> {
        let Texts { key, twice, each } = self;
        let mut texts = Some(Vec::new());
        while let Some(item) = items.next_element_seed(Texts { key, twice, each: &mut *each })? {
            match (item, &mut texts) {
                (Held::Text(text), Some(texts)) => texts.push(text),
                (item, _) => {
                    texts.take().map_or(Held::Nothing, Held::List).hand_to(key, each);
                    item.hand_to(key, each);
                }
            }
        }
        Ok(texts.map_or(Held::Nothing, Held::List))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut fields: A) -> Result<Held, A::Error> {
        let Texts { key: outer, twice, each } = self;
        let mut only = None;
        let mut seen = HashSet::new();
        while let Some(key) = fields.next_key::<String>()? {
            let value = fields.next_value_seed(Texts { key: &key, twice, each: &mut *each })?;
            match value {
                Held::List(lines) if seen.is_empty() && key == crate::folder::LINES => only = Some(lines),
                value => {
                    each(&key, &key);
                    value.hand_to(&key, each);
                }
            }
            if !seen.insert(key) {
                twice.set(true);
            }
        }
        // A text in lines, as the files of a font's folder have it.
        match only {
            Some(lines) if seen.len() == 1 => Ok(Held::Text(lines.join("\n"))),
            only => {
                only.map_or(Held::Nothing, Held::List).hand_to(outer, each);
                Ok(Held::Nothing)
            }
        }
    }
}

/// [`check`] for a file that is written piece by piece: everything goes on to `out`, then [`Checked::finish`] judges.
pub(crate) struct Checked<W> {
    out: W,
    /// What was written, where somebody has to judge it.
    bytes: Option<Vec<u8>>,
}

impl<W: Write> Checked<W> {
    pub(crate) fn new(out: W) -> Self {
        Checked { out, bytes: crate::access::current().map(|_| Vec::new()) }
    }

    pub(crate) fn finish(mut self, path: &Path) -> io::Result<()> {
        self.out.flush()?;
        self.bytes.map_or(Ok(()), |bytes| check(path, &bytes))
    }
}

impl<W: Write> Write for Checked<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let written = self.out.write(bytes)?;
        if let Some(all) = &mut self.bytes {
            all.extend_from_slice(bytes.get(..written).unwrap_or_default());
        }
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}
