//! Property lists that remember how they were written (L0, standalone).
//!
//! GlyphCraft reads and writes two property-list syntaxes: the OpenStep text form that the primary
//! reference's source format uses ([`openstep`]), and XML, as UFO and designspace files use it
//! ([`xmlplist`], on the lossless XML tree in [`xml`]). Both readers keep enough of the original
//! text that writing an unchanged document gives back the same bytes:
//!
//! - **Order.** Dictionaries keep their entries in file order.
//! - **Spelling.** Each format has a canonical way to write a string, a number or a data blob.
//!   A scalar whose source text differs from that (a needlessly quoted string, `1.0` for one, an
//!   escape where a literal character would do) keeps its source text as its *spelling*, and the
//!   writer uses it. A value built in code has no spelling and is written canonically. Counting
//!   spellings is how the corpus tests measure how close the canonical rules are to the reference.
//! - **Layout.** Each dictionary and array records whether it was written over several lines or
//!   on one.
//!
//! Equality ignores spelling and layout: two values are equal when they mean the same.
//!
//! A spelling belongs to the syntax it was read from: a value read from XML carries XML spellings,
//! which the OpenStep writer must not be given (and the other way round). Converting a value to
//! the other syntax starts with [`Value::without_spellings`].
//!
//! All input is untrusted: parsing returns an error for anything malformed, never panics, and is
//! bounded by [`MAX_INPUT`] and [`MAX_DEPTH`].
#![forbid(unsafe_code)]

pub mod openstep;
pub mod xml;
pub mod xmlplist;

#[cfg(test)]
mod hostile_tests;

use std::collections::HashMap;
use std::fmt;

/// Largest input accepted, in bytes.
pub const MAX_INPUT: usize = 512 << 20;
/// Deepest nesting of dictionaries and arrays accepted.
pub const MAX_DEPTH: usize = 256;

/// A property-list value.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Dict(Dict),
    Array(Array),
    String(Str),
    Number(Number),
    Data(Data),
    /// XML only; the OpenStep writer writes `1` or `0`.
    Bool(bool),
    /// An XML `<date>`, kept as its text (`2026-10-08T12:00:00Z`).
    Date(Str),
}

/// How a dictionary or array was written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Layout {
    /// The opening bracket is followed by a line break; one element per line.
    #[default]
    Multiline,
    /// Everything on one line, as in a coordinate pair.
    Compact,
}

/// A dictionary in file order. Keys may repeat in malformed input; lookups return the first.
///
/// [`get`](Self::get) and [`insert`](Self::insert) search the entries. Code that asks for many keys
/// of a dictionary that may be large takes a [`lookup`](Self::lookup) first, and changes many
/// entries with [`extend`](Extend::extend), [`retain`](Self::retain) and
/// [`insert_all`](Self::insert_all), which pass over the entries once.
#[derive(Clone, Debug, Default)]
pub struct Dict {
    pub entries: Vec<(Str, Value)>,
    pub layout: Layout,
    pub spacing: Spacing,
}

/// The whitespace of an XML container that was neither laid out canonically nor compact: the
/// text before each child element and before the end tag. Empty for everything else. It only
/// applies while the container has the number of children it was read with.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Spacing(Option<Box<[Box<str>]>>);

impl Spacing {
    pub fn new(gaps: Vec<String>) -> Self {
        Self(Some(gaps.into_iter().map(String::into_boxed_str).collect()))
    }

    /// The gaps, when there is one for each of `children` child elements and one before the end.
    pub fn gaps(&self, children: usize) -> Option<&[Box<str>]> {
        self.0.as_deref().filter(|g| g.len() == children + 1)
    }

    /// Drops the gaps before children `at` and `at + 1` of a container of `children`.
    fn remove_pair(&mut self, at: usize, children: usize) {
        if let Some(g) = self.0.as_mut().filter(|g| g.len() == children + 1) {
            let mut v = g.to_vec();
            if at + 1 < v.len() {
                v.drain(at..at + 2);
            }
            *g = v.into_boxed_slice();
        }
    }

    /// Adds gaps for two children inserted at `at`: the white space of the neighbouring pair,
    /// without the comments in it.
    fn insert_pair(&mut self, at: usize, children: usize) {
        if let Some(g) = self.0.as_mut().filter(|g| g.len() == children + 1) {
            let mut v = g.to_vec();
            if children == 0 {
                // The one gap is everything inside the tags. Its comments go before the children.
                if let Some(all) = v.pop() {
                    let indent = all.split('<').next().unwrap_or_default();
                    let end = all.rfind('>').map_or(0, |i| i + 1);
                    let (comments, tail) = (all.get(..end).unwrap_or_default(), all.get(end..).unwrap_or_default());
                    v = vec![format!("{comments}{indent}").into(), indent.into(), tail.into()];
                }
                *g = v.into_boxed_slice();
                return;
            }
            let src = if at + 1 < children { at } else { at.saturating_sub(2) };
            let pair: Vec<Box<str>> = v.get(src..src + 2).map(|p| p.iter().map(|gap| white_space(gap).into()).collect()).unwrap_or_default();
            if pair.len() == 2 && at <= v.len() {
                for (k, gap) in pair.into_iter().enumerate() {
                    v.insert(at + k, gap);
                }
                *g = v.into_boxed_slice();
            }
        }
    }

    /// Drops the gaps of the entries `kept` says `false` for, in a dictionary of `kept.len()`.
    fn retain_pairs(&mut self, kept: &[bool]) {
        if let Some(g) = self.0.as_mut().filter(|g| g.len() == kept.len() * 2 + 1) {
            let all = std::mem::take(g).into_vec();
            *g = all.into_iter().enumerate().filter(|(i, _)| kept.get(i / 2).copied().unwrap_or(true)).map(|(_, gap)| gap).collect();
        }
    }

    /// [`insert_pair`](Self::insert_pair) for a new entry before each entry `places` names (in
    /// ascending order, `entries` for the end) of a dictionary of `entries`, at least one.
    fn insert_pairs(&mut self, places: &[usize], entries: usize) {
        let Some(g) = self.0.as_mut().filter(|g| g.len() == entries * 2 + 1) else { return };
        let mut v: Vec<Box<str>> = Vec::with_capacity(g.len() + places.len() * 2);
        let mut places = places.iter().copied().peekable();
        // The last chunk is the gap before the end; entries there are laid out as the last one.
        for (i, own) in g.chunks(2).enumerate() {
            let like = i.min(entries.saturating_sub(1)) * 2;
            while places.next_if(|at| *at <= i).is_some() {
                v.extend(g.get(like..like + 2).unwrap_or_default().iter().map(|gap| Box::<str>::from(white_space(gap))));
            }
            v.extend(own.iter().cloned());
        }
        *g = v.into_boxed_slice();
    }
}

/// The white space a gap ends with; of one that ends with markup, what it starts with.
fn white_space(gap: &str) -> &str {
    match gap.rfind('>') {
        Some(i) => match gap.get(i + 1..) {
            Some(rest) if !rest.is_empty() => rest,
            _ => gap.split('<').next().unwrap_or_default(),
        },
        None => gap,
    }
}

impl Dict {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.entries.iter().find(|(k, _)| k.as_str() == key).map(|(_, v)| v)
    }

    pub fn get_mut(&mut self, key: &str) -> Option<&mut Value> {
        self.entries.iter_mut().find(|(k, _)| k.as_str() == key).map(|(_, v)| v)
    }

    /// Replaces the value of an existing key in place, or appends the entry.
    pub fn insert(&mut self, key: impl Into<Str>, value: Value) {
        let key = key.into();
        match self.get_mut(key.as_str()) {
            Some(slot) => *slot = value,
            None => self.insert_at(self.entries.len(), key, value),
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Removes the entry at `i`, keeping kept whitespace ([`Spacing`]) aligned with the rest.
    pub fn remove_at(&mut self, i: usize) -> Option<(Str, Value)> {
        if i >= self.entries.len() {
            return None;
        }
        self.spacing.remove_pair(i * 2, self.entries.len() * 2);
        Some(self.entries.remove(i))
    }

    /// Inserts an entry at `i` (at most the length), giving it the whitespace of its neighbour
    /// when the dictionary keeps whitespace.
    pub fn insert_at(&mut self, i: usize, key: impl Into<Str>, value: Value) {
        let i = i.min(self.entries.len());
        self.spacing.insert_pair(i * 2, self.entries.len() * 2);
        self.entries.insert(i, (key.into(), value));
    }

    /// The values by key; the first of a key that repeats.
    pub fn lookup(&self) -> HashMap<&str, &Value> {
        let mut out = HashMap::with_capacity(self.entries.len());
        for (k, v) in &self.entries {
            out.entry(k.as_str()).or_insert(v);
        }
        out
    }

    /// [`remove_at`](Self::remove_at) for every entry `keep` says `false` for.
    pub fn retain(&mut self, mut keep: impl FnMut(&str, &Value) -> bool) {
        let kept: Vec<bool> = self.entries.iter().map(|(k, v)| keep(k.as_str(), v)).collect();
        if kept.iter().all(|k| *k) {
            return;
        }
        self.spacing.retain_pairs(&kept);
        let mut kept = kept.into_iter();
        self.entries.retain(|_| kept.next().unwrap_or(true));
    }

    /// [`insert_at`](Self::insert_at) for many entries: each goes before the entry that is at its
    /// place now, those of one place in the given order.
    pub fn insert_all(&mut self, mut new: Vec<(usize, Str, Value)>) {
        new.sort_by_key(|(at, ..)| *at);
        if self.entries.is_empty() {
            // The first entry takes over the white space and comments inside the tags.
            let mut rest = new.into_iter();
            let Some((_, k, v)) = rest.next() else { return };
            self.insert_at(0, k, v);
            new = rest.map(|(_, k, v)| (1, k, v)).collect();
        }
        if new.is_empty() {
            return;
        }
        let len = self.entries.len();
        let places: Vec<usize> = new.iter().map(|(at, ..)| (*at).min(len)).collect();
        self.spacing.insert_pairs(&places, len);
        let mut out = Vec::with_capacity(len + new.len());
        let mut new = new.into_iter().peekable();
        for (i, entry) in std::mem::take(&mut self.entries).into_iter().enumerate() {
            while let Some((_, k, v)) = new.next_if(|(at, ..)| *at <= i) {
                out.push((k, v));
            }
            out.push(entry);
        }
        out.extend(new.map(|(_, k, v)| (k, v)));
        self.entries = out;
    }
}

/// [`Dict::insert`] of each entry in turn.
impl Extend<(Str, Value)> for Dict {
    fn extend<I: IntoIterator<Item = (Str, Value)>>(&mut self, entries: I) {
        let len = self.entries.len();
        let mut places: HashMap<String, usize> = HashMap::with_capacity(len);
        for (i, (k, _)) in self.entries.iter().enumerate() {
            places.entry(k.as_str().to_string()).or_insert(i);
        }
        let mut new: Vec<(usize, Str, Value)> = Vec::new();
        for (k, v) in entries {
            let Some(at) = places.get(k.as_str()).copied() else {
                places.insert(k.as_str().to_string(), len + new.len());
                new.push((len, k, v));
                continue;
            };
            let slot = match at.checked_sub(len) {
                None => self.entries.get_mut(at).map(|(_, old)| old),
                Some(at) => new.get_mut(at).map(|(_, _, old)| old),
            };
            if let Some(old) = slot {
                *old = v;
            }
        }
        self.insert_all(new);
    }
}

/// The entries in their order; of a key that repeats, the first place and the last value, as
/// [`Dict::insert`] of each in turn gives them.
impl FromIterator<(Str, Value)> for Dict {
    fn from_iter<I: IntoIterator<Item = (Str, Value)>>(entries: I) -> Self {
        let mut d = Dict::new();
        d.extend(entries);
        d
    }
}

impl PartialEq for Dict {
    fn eq(&self, other: &Self) -> bool {
        self.entries == other.entries
    }
}

/// An array.
#[derive(Clone, Debug, Default)]
pub struct Array {
    pub items: Vec<Value>,
    pub layout: Layout,
    pub spacing: Spacing,
}

impl PartialEq for Array {
    fn eq(&self, other: &Self) -> bool {
        self.items == other.items
    }
}

/// A string, with its source spelling when that was not the canonical one.
#[derive(Clone, Debug, Default)]
pub struct Str {
    text: String,
    spelling: Option<Box<str>>,
}

impl Str {
    pub fn new(text: impl Into<String>) -> Self {
        Self { text: text.into(), spelling: None }
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// The source text, including any quotes, when it differs from the canonical spelling.
    pub fn spelling(&self) -> Option<&str> {
        self.spelling.as_deref()
    }

    pub(crate) fn with_spelling(text: String, spelling: Option<Box<str>>) -> Self {
        Self { text, spelling }
    }

    /// `text` written with its line breaks as they are, where the dialect would escape them
    /// (format version 2). Text with a carriage return is spelled canonically: a raw one would
    /// not survive a file with CRLF line ends.
    pub fn with_raw_line_breaks(text: &str) -> Self {
        let raw = text.contains('\n') && !text.contains('\r');
        Self { text: text.to_string(), spelling: raw.then(|| crate::openstep::canonical_string(text).into()) }
    }

    /// A dictionary key that reads as a number, spelled without quotes, as the reference app
    /// writes the number keys of an `Axis Mappings` map; `None` for any other text.
    pub fn number_key(text: &str) -> Option<Self> {
        crate::openstep::is_number_like(text).then(|| Self { text: text.to_string(), spelling: Some(text.into()) })
    }
}

impl PartialEq for Str {
    fn eq(&self, other: &Self) -> bool {
        self.text == other.text
    }
}

impl From<&str> for Str {
    fn from(s: &str) -> Self {
        Str::new(s)
    }
}

impl From<String> for Str {
    fn from(s: String) -> Self {
        Str::new(s)
    }
}

/// A number: an integer when the source had no decimal point and it fits, otherwise a float.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Num {
    Int(i64),
    Float(f64),
}

impl Num {
    pub fn as_f64(self) -> f64 {
        match self {
            // Precision loss beyond 2^53 is accepted: font values are far smaller.
            #[allow(clippy::cast_precision_loss)]
            Num::Int(i) => i as f64,
            Num::Float(f) => f,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Number {
    value: Num,
    spelling: Option<Box<str>>,
}

impl Number {
    pub fn int(i: i64) -> Self {
        Self { value: Num::Int(i), spelling: None }
    }

    /// `None` when `f` is not finite: property lists cannot hold infinities or NaN.
    pub fn float(f: f64) -> Option<Self> {
        f.is_finite().then_some(Self { value: Num::Float(f), spelling: None })
    }

    pub fn value(&self) -> Num {
        self.value
    }

    pub fn spelling(&self) -> Option<&str> {
        self.spelling.as_deref()
    }

    pub(crate) fn with_spelling(value: Num, spelling: Option<Box<str>>) -> Self {
        Self { value, spelling }
    }
}

impl PartialEq for Number {
    fn eq(&self, other: &Self) -> bool {
        self.value.as_f64() == other.value.as_f64()
    }
}

/// Binary data, with its source spelling when that was not the canonical one.
#[derive(Clone, Debug, Default)]
pub struct Data {
    bytes: Vec<u8>,
    spelling: Option<Box<str>>,
}

impl Data {
    pub fn new(bytes: Vec<u8>) -> Self {
        Self { bytes, spelling: None }
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn spelling(&self) -> Option<&str> {
        self.spelling.as_deref()
    }

    pub(crate) fn with_spelling(bytes: Vec<u8>, spelling: Option<Box<str>>) -> Self {
        Self { bytes, spelling }
    }
}

impl PartialEq for Data {
    fn eq(&self, other: &Self) -> bool {
        self.bytes == other.bytes
    }
}

impl Value {
    pub fn as_dict(&self) -> Option<&Dict> {
        match self {
            Value::Dict(d) => Some(d),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&Array> {
        match self {
            Value::Array(a) => Some(a),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::String(s) => Some(s.as_str()),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }

    /// The same value with every source spelling dropped and layouts kept: what to hand a writer
    /// of the other syntax.
    pub fn without_spellings(&self) -> Value {
        // Depth is bounded by MAX_DEPTH for parsed values; built values are the caller's.
        match self {
            Value::Dict(d) => Value::Dict(Dict {
                entries: d.entries.iter().map(|(k, v)| (Str::new(k.as_str()), v.without_spellings())).collect(),
                layout: d.layout,
                spacing: d.spacing.clone(),
            }),
            Value::Array(a) => {
                Value::Array(Array { items: a.items.iter().map(Value::without_spellings).collect(), layout: a.layout, spacing: a.spacing.clone() })
            }
            Value::String(s) => Value::String(Str::new(s.as_str())),
            Value::Number(n) => Value::Number(Number { value: n.value, spelling: None }),
            Value::Data(d) => Value::Data(Data::new(d.bytes.clone())),
            Value::Bool(b) => Value::Bool(*b),
            Value::Date(s) => Value::Date(Str::new(s.as_str())),
        }
    }

    pub fn as_num(&self) -> Option<Num> {
        match self {
            Value::Number(n) => Some(n.value()),
            _ => None,
        }
    }

    /// Calls `f` on this value and every value inside it, depth first.
    pub fn visit<'a>(&'a self, f: &mut impl FnMut(&'a Value)) {
        // Depth is bounded by MAX_DEPTH for parsed values; built values are the caller's.
        f(self);
        match self {
            Value::Dict(d) => d.entries.iter().for_each(|(_, v)| v.visit(f)),
            Value::Array(a) => a.items.iter().for_each(|v| v.visit(f)),
            _ => {}
        }
    }

    /// The source spellings inside this value (dictionary keys included), at most `limit` of them,
    /// in document order. For finding which canonical rule a file breaks.
    pub fn spellings(&self, limit: usize) -> Vec<&str> {
        let mut out: Vec<&str> = Vec::new();
        self.visit(&mut |v| {
            let found: Vec<&str> = match v {
                Value::String(s) | Value::Date(s) => s.spelling().into_iter().collect(),
                Value::Number(x) => x.spelling().into_iter().collect(),
                Value::Data(d) => d.spelling().into_iter().collect(),
                Value::Dict(d) => d.entries.iter().filter_map(|(k, _)| k.spelling()).collect(),
                Value::Array(_) | Value::Bool(_) => Vec::new(),
            };
            for s in found {
                if out.len() < limit {
                    out.push(s);
                }
            }
        });
        out
    }

    /// How many scalars inside this value (dictionary keys included) carry a source spelling.
    pub fn spelling_count(&self) -> usize {
        let mut n = 0;
        self.visit(&mut |v| match v {
            Value::String(s) | Value::Date(s) => n += usize::from(s.spelling.is_some()),
            Value::Number(x) => n += usize::from(x.spelling.is_some()),
            Value::Data(d) => n += usize::from(d.spelling.is_some()),
            Value::Dict(d) => n += d.entries.iter().filter(|(k, _)| k.spelling.is_some()).count(),
            Value::Array(_) | Value::Bool(_) => {}
        });
        n
    }
}

/// A parse error, with its position in the input (1-based line and column, in characters).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error {
    pub line: usize,
    pub column: usize,
    pub message: String,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}, column {}: {}", self.line, self.column, self.message)
    }
}

impl std::error::Error for Error {}

impl Error {
    pub(crate) fn at(text: &str, pos: usize, message: impl Into<String>) -> Self {
        let before = text.get(..pos).unwrap_or(text);
        let line = before.bytes().filter(|b| *b == b'\n').count() + 1;
        let column = before.rsplit('\n').next().map_or(0, |l| l.chars().count()) + 1;
        Self { line, column, message: message.into() }
    }
}
