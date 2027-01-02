//! What an agent kept to a folder may write: no include that the file at that place doesn't have already.
//!
//! Feature code is read later with the rights of whoever compiles it, and from which folder a font will look a path up then
//! can't be known when it is written. So no path is judged: such an agent adds no include at all. It is asked where the
//! bytes of a request's file are written, whatever the file is called and whichever command writes it.
//!
//! The includes of a file are those in the texts that its reader takes from it.

use std::collections::BTreeSet;
use std::io::{self, Write};
use std::path::Path;

use glyphcraft_plist::{Value as Plist, openstep, xml};
use serde::de::{DeserializeSeed, Deserializer, MapAccess, SeqAccess, Visitor};

/// The custom parameters whose value is a name, `;` and feature code.
pub const CODE_PARAMS: [&str; 6] = ["Add Class", "Add Prefix", "Add Feature", "Replace Class", "Replace Prefix", "Replace Feature"];
/// Endings of files that are never feature code: what such a file holds outside its texts is read by nobody, and one that
/// can't be read is refused. A file of any other name counts as feature code as well.
const STRUCTURED: [&str; 8] = ["glyphcraft", "glyphcraftproject", "glyphs", "glyph", "plist", "designspace", "glif", "json"];
/// Most different includes of one file.
const MAX_INCLUDES: usize = 10_000;
/// Most characters of an include that a message shows.
const MAX_SHOWN: usize = 200;

fn refused(why: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, format!("automation path rejected: {why}"))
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
    let Some(new) = found.difference(&there).next() else { return Ok(()) };
    let shown: String = new.chars().take(MAX_SHOWN).collect();
    Err(refused(format!(
        "an agent kept to a folder adds no include, and the file there has no include({shown}): the person can add it, or the code itself can go into the font"
    )))
}

/// The includes of the file `bytes`, which is or will be at `path`.
fn includes(path: &Path, bytes: &[u8]) -> io::Result<BTreeSet<String>> {
    let unread = |why: &dyn std::fmt::Display| refused(format!("the file can't be read, so what it includes isn't known: {why}"));
    let mut found = BTreeSet::new();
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
fn add_file(path: &Path, bytes: &[u8], found: &mut BTreeSet<String>) -> io::Result<()> {
    let text = String::from_utf8_lossy(bytes);
    let body = text.trim_start_matches('\u{feff}').trim_start();
    let structured = path.extension().is_some_and(|ending| STRUCTURED.iter().any(|one| ending.eq_ignore_ascii_case(one)));
    let (mut code, mut params) = (Vec::new(), false);
    let read = strings(body, &mut |text| {
        params |= CODE_PARAMS.iter().any(|name| text.ends_with(name));
        // As `included_paths` begins.
        if text.contains("include") || text.contains("$[") {
            code.push(text.to_string());
        }
    });
    if read.is_none() && !body.is_empty() && (structured || crate::folder::is_native(body)) {
        return Err(refused("the file can't be read, so what it includes isn't known"));
    }
    for text in &code {
        add_code(text, found)?;
        // A quote or a `#` in the name hides nothing of the code.
        if let Some((_, code)) = text.split_once(';').filter(|_| params) {
            add_code(code, found)?;
        }
    }
    if structured { Ok(()) } else { add_code(&text, found) }
}

/// Adds the includes of a piece of feature code.
fn add_code(code: &str, found: &mut BTreeSet<String>) -> io::Result<()> {
    let paths = glyphcraft_fea::included_paths(code).ok_or_else(|| refused("the includes of the file are too long"))?;
    found.extend(paths.into_iter().map(str::to_string));
    if found.len() > MAX_INCLUDES { Err(refused("too many includes in one file")) } else { Ok(()) }
}

/// Hands every text in `body`, a property list in either syntax, another XML file or JSON, to `each`, as the readers of these
/// take it. `None` when it is none of them.
fn strings(body: &str, each: &mut dyn FnMut(&str)) -> Option<()> {
    if body.starts_with('<') {
        let document = xml::parse(body).ok()?;
        let mut left = vec![&document.root];
        while let Some(element) = left.pop() {
            element.attrs().iter().for_each(|attribute| each(&attribute.value));
            each(&element.text());
            left.extend(element.elements());
        }
        return Some(());
    }
    let mut json = serde_json::Deserializer::from_str(body);
    if let Ok(top) = Texts(&mut *each).deserialize(&mut json)
        && json.end().is_ok()
    {
        top.hand_to(each);
        return Some(());
    }
    let document = openstep::parse(body).ok()?;
    let mut left = vec![&document.root];
    while let Some(value) = left.pop() {
        match value {
            Plist::String(text) => each(text.as_str()),
            Plist::Array(array) => left.extend(&array.items),
            Plist::Dict(dict) => {
                for (key, value) in &dict.entries {
                    each(key.as_str());
                    left.push(value);
                }
            }
            _ => {}
        }
    }
    Some(())
}

/// Reads a JSON value and hands on the strings in it, but for those that it may be up to what is around it to join.
struct Texts<'a>(&'a mut dyn FnMut(&str));

enum Held {
    Nothing,
    Text(String),
    /// A list of nothing but strings.
    List(Vec<String>),
}

impl Held {
    fn hand_to(self, each: &mut dyn FnMut(&str)) {
        match self {
            Held::Nothing => {}
            Held::Text(text) => each(&text),
            Held::List(texts) => texts.iter().for_each(|text| each(text)),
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
        let mut texts = Some(Vec::new());
        while let Some(item) = items.next_element_seed(Texts(self.0))? {
            match (item, &mut texts) {
                (Held::Text(text), Some(texts)) => texts.push(text),
                (item, _) => {
                    texts.take().map_or(Held::Nothing, Held::List).hand_to(self.0);
                    item.hand_to(self.0);
                }
            }
        }
        Ok(texts.map_or(Held::Nothing, Held::List))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut fields: A) -> Result<Held, A::Error> {
        let mut only = None;
        let mut count = 0_usize;
        while let Some(key) = fields.next_key::<String>()? {
            let value = fields.next_value_seed(Texts(self.0))?;
            count = count.saturating_add(1);
            match value {
                Held::List(lines) if count == 1 && key == crate::folder::LINES => only = Some(lines),
                value => {
                    (self.0)(&key);
                    value.hand_to(self.0);
                }
            }
        }
        // A text in lines, as the files of a font's folder have it.
        match only {
            Some(lines) if count == 1 => Ok(Held::Text(lines.join("\n"))),
            only => {
                only.map_or(Held::Nothing, Held::List).hand_to(self.0);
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
