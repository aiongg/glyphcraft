//! Feature code in a variable font that holds only a part of its design ([`crate::Part`]).
//!
//! The code is written for the design, so its variable values and condition sets name places the font does not have. Values:
//! [`Info::native`], read in the design and taken over the font's own axes. Condition sets, here, before the compile:
//! - A condition that reaches past the font's range is cut to it. One that then holds in the whole font is left out; a set
//!   without conditions left gets the full range of one axis.
//! - A set that holds nowhere in the font is written with its limits the wrong way round. The compiler takes that, so what its
//!   `variation` blocks define for other code stays, and [`drop_never`] takes the records out. A block that defines nothing goes
//!   whole, lookups included.
//! - Of two sets that differ as written and are the same in the font, the one used first holds: a shaper takes the first record
//!   whose conditions hold.
//! - A set past the design's own range stays as written, for the compiler to refuse.
//!
//! The sets of [`crate::CompileRequest::overlaid`] are made for the font and stay.
//!
//! fontTools' instancer (`varLib/instancer/featureVars.py`, MIT) does the same with the records of a finished font.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use write_fonts_052::tables::layout::{ConditionSet, FeatureVariations};

use crate::Tag;
use crate::lift::{Kind, Place, Tok, anonymous_block, first_include_places, include_places, next_token, word};
use crate::provider::condition_key;
use crate::resolve::{Loaded, byte_order_mark};
use crate::variations::{Info, Kept};

/// A condition: its axis and its limits in user values.
type Condition = (Tag, f64, f64);

/// A `conditionset` block.
struct Set {
    file: String,
    name: String,
    /// Between its braces.
    body: Range<usize>,
    /// `None` when a statement is no condition.
    conditions: Option<Vec<Condition>>,
}

/// A `variation` block.
struct Block {
    file: String,
    set: String,
    /// With its last semicolon.
    whole: Range<usize>,
    defines: bool,
}

/// What a set comes to in the font.
#[derive(Clone, PartialEq)]
enum Cut {
    AsWritten,
    Never,
    To(Vec<Condition>),
}

/// A replacement in a file.
pub(crate) type Replacement = (Range<usize>, String);

/// Whether feature code defines something that code elsewhere can name: a lookup, a class, a mark class, an anchor, a value
/// record or a location. An included file may.
pub fn defines(code: &str) -> bool {
    let bytes = code.as_bytes();
    let mut pos = 0;
    let mut before: [Option<Tok>; 2] = [None; 2];
    while let Some(tok) = next_token(bytes, pos) {
        pos = tok.end.max(pos.saturating_add(1));
        let text = word(code, tok);
        if matches!(text, "markClass" | "anchorDef" | "valueRecordDef" | "locationDef" | "include") {
            return true;
        }
        let last = before[1].map_or("", |t| word(code, t));
        let lookup = before[0].is_some_and(|t| word(code, t) == "lookup") || last == "useExtension";
        if (tok.is(b'=') && last.starts_with('@')) || (tok.is(b'{') && lookup) {
            return true;
        }
        before = [before[1], Some(tok)];
    }
    false
}

/// The conditions of a set in an order of their own, to compare it with others.
type Key = Vec<(Tag, u64, u64)>;

fn key(conditions: &[Condition]) -> Key {
    // Adding zero makes one zero of the two.
    let mut out: Key = conditions.iter().map(|(tag, low, high)| (*tag, (low + 0.0).to_bits(), (high + 0.0).to_bits())).collect();
    out.sort_unstable();
    out
}

/// The rewrites of the condition sets and `variation` blocks of `files`, by file and in order.
pub(crate) fn cut_sets(root: &str, files: &Loaded, info: &Info, overlaid: &[crate::ConditionBlock]) -> HashMap<String, Vec<Replacement>> {
    let (mut sets, mut blocks) = (Vec::new(), Vec::new());
    for (file, text) in files.iter().filter(|(_, text)| text.contains("conditionset") || text.contains("variation")) {
        read(file, text, &mut sets, &mut blocks);
    }
    let mut edits: HashMap<String, Vec<Replacement>> = HashMap::new();
    let Some((axis, lowest, highest)) = info.ranged_axis() else { return edits };
    let ours: HashSet<Key> = overlaid.iter().flat_map(|block| &block.regions).map(|region| key(region)).collect();
    let keys: Vec<Option<Key>> = sets.iter().map(|set| set.conditions.as_deref().map(key).filter(|key| !ours.contains(key))).collect();
    let mut cuts: Vec<Cut> = sets
        .iter()
        .zip(&keys)
        .map(|(set, key)| match &set.conditions {
            Some(conditions) if key.is_some() => cut(conditions, info, (axis, lowest, highest)),
            _ => Cut::AsWritten,
        })
        .collect();

    // A file can be included several times; its first and its last place count.
    let (first, last) = (first_include_places(root, files), include_places(root, files));
    let places = |file: &str, at: usize| {
        [&first, &last].map(|places| {
            let mut place = places.get(file).cloned().unwrap_or_default();
            place.push(at);
            place
        })
    };
    // A block takes the last definition of its set ahead of it.
    let mut definitions: HashMap<&str, Vec<(Place, usize)>> = HashMap::new();
    for (i, set) in sets.iter().enumerate() {
        let known = definitions.entry(set.name.as_str()).or_default();
        known.extend(places(&set.file, set.body.start).map(|place| (place, i)));
    }
    for known in definitions.values_mut() {
        known.sort_unstable();
    }
    let ahead = |name: &str, place: &Place| {
        let known = definitions.get(name)?;
        known.partition_point(|(at, _)| at < place).checked_sub(1).and_then(|i| known.get(i)).map(|(_, set)| *set)
    };
    // The blocks in the order of their first use, each with its set at both places.
    let mut uses: Vec<(Place, [Option<usize>; 2], &Block)> = Vec::with_capacity(blocks.len());
    for block in &blocks {
        let at = places(&block.file, block.whole.start);
        let taken = [0, 1].map(|n| at.get(n).and_then(|place| ahead(&block.set, place)));
        let [place, _] = at;
        uses.push((place, taken, block));
    }
    uses.sort_by(|a, b| a.0.cmp(&b.0));

    let mut met: HashMap<Key, &Key> = HashMap::new();
    let mut seen: HashSet<usize> = HashSet::new();
    for i in uses.iter().flat_map(|(_, taken, _)| taken).flatten() {
        let Some((written, cut)) = keys.get(*i).and_then(Option::as_ref).zip(cuts.get_mut(*i)) else { continue };
        if !seen.insert(*i) {
            continue;
        }
        let here = match &*cut {
            Cut::AsWritten => written.clone(),
            Cut::Never => continue,
            Cut::To(conditions) => key(conditions),
        };
        if *met.entry(here).or_insert(written) != written {
            *cut = Cut::Never;
        }
    }

    for (set, cut) in sets.iter().zip(&cuts) {
        let conditions = match cut {
            Cut::AsWritten => continue,
            Cut::Never => vec![(axis, highest, lowest)],
            Cut::To(conditions) => conditions.clone(),
        };
        let text: String = conditions.iter().map(|(tag, low, high)| format!(" {} {low} {high};", tag.to_string().trim_end())).collect();
        edits.entry(set.file.clone()).or_default().push((set.body.clone(), text + " "));
    }
    for (_, taken, block) in uses.iter().filter(|(_, _, block)| !block.defines) {
        let never = taken.iter().all(|set| set.and_then(|i| cuts.get(i)).is_some_and(|cut| *cut == Cut::Never));
        let Some(text) = files.get(&block.file).and_then(|text| text.get(block.whole.clone())).filter(|_| never) else { continue };
        edits.entry(block.file.clone()).or_default().push((block.whole.clone(), crate::lift::blank(text)));
    }
    for edits in edits.values_mut() {
        edits.sort_by_key(|(range, _)| range.start);
    }
    edits
}

/// What a set of `conditions` comes to; `full` is an axis of the font with its range.
fn cut(conditions: &[Condition], info: &Info, full: Condition) -> Cut {
    let mut out: Vec<Condition> = Vec::with_capacity(conditions.len());
    let mut never = false;
    for (tag, low, high) in conditions {
        match info.kept(*tag, *low, *high) {
            Kept::Unknown => return Cut::AsWritten,
            Kept::Nowhere => never = true,
            Kept::Everywhere => {}
            Kept::Between(low, high) => out.push((*tag, low, high)),
        }
    }
    if never {
        return Cut::Never;
    }
    if out.is_empty() && !conditions.is_empty() {
        out.push(full);
    }
    if out == conditions { Cut::AsWritten } else { Cut::To(out) }
}

/// Adds the `conditionset` and `variation` blocks of one file. A block that is not closed ends the file; the compiler
/// refuses it.
fn read(file: &str, text: &str, sets: &mut Vec<Set>, blocks: &mut Vec<Block>) {
    let bytes = text.as_bytes();
    let mut pos = byte_order_mark(text);
    // The statement so far, up to its first brace.
    let mut head: Vec<Tok> = Vec::new();
    while let Some(tok) = next_token(bytes, pos) {
        pos = tok.end.max(pos.saturating_add(1));
        if tok.is(b';') {
            head.clear();
            continue;
        }
        // An include statement needs no semicolon.
        if word(text, tok) == "include" && next_token(bytes, tok.end).is_some_and(|t| t.is(b'(')) {
            let Some(len) = bytes.get(tok.end..).and_then(|rest| rest.iter().position(|b| *b == b')')) else { return };
            pos = tok.end.saturating_add(len).saturating_add(1);
            head.clear();
            continue;
        }
        if !tok.is(b'{') {
            // The longest head read is that of a `variation` block.
            if head.len() < 4 {
                head.push(tok);
            }
            continue;
        }
        let names: Vec<&str> = head.iter().map(|t| word(text, *t)).collect();
        let start = head.first().map_or(tok.start, |t| t.start);
        head.clear();
        if let ["anon" | "anonymous", ..] = names.as_slice()
            && let Some(span) = anonymous_block(text, start)
        {
            pos = span.end.max(pos);
            continue;
        }
        let Some(close) = closing(bytes, pos) else { return };
        let body = pos..close;
        // The block's name again and its semicolon.
        let mut end = close.saturating_add(1);
        end = next_token(bytes, end).filter(|t| t.kind == Kind::Word).map_or(end, |t| t.end);
        end = next_token(bytes, end).filter(|t| t.is(b';')).map_or(end, |t| t.end);
        match names.as_slice() {
            ["conditionset", name] => {
                let conditions = conditions(text.get(body.clone()).unwrap_or(""));
                sets.push(Set { file: file.to_string(), name: name.to_string(), body, conditions });
            }
            ["variation", _, name] if *name != "NULL" => {
                let defines = defines(text.get(body).unwrap_or(""));
                blocks.push(Block { file: file.to_string(), set: name.to_string(), whole: start..end, defines });
            }
            _ => {}
        }
        pos = end;
    }
}

/// Where the brace opened before `pos` is closed.
fn closing(bytes: &[u8], mut pos: usize) -> Option<usize> {
    let mut depth = 1usize;
    while let Some(tok) = next_token(bytes, pos) {
        pos = tok.end.max(pos.saturating_add(1));
        if tok.is(b'{') {
            depth = depth.saturating_add(1);
        } else if tok.is(b'}') {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                return Some(tok.start);
            }
        }
    }
    None
}

/// The conditions of a set's body, `wght 600 900;` each.
fn conditions(body: &str) -> Option<Vec<Condition>> {
    let bytes = body.as_bytes();
    let (mut out, mut words, mut pos) = (Vec::new(), Vec::new(), 0);
    while let Some(tok) = next_token(bytes, pos) {
        pos = tok.end.max(pos.saturating_add(1));
        if tok.kind == Kind::Word {
            words.push(word(body, tok));
            continue;
        }
        let [tag, low, high] = words.as_slice() else { return None };
        let number = |v: &str| v.parse::<f64>().ok().filter(|v| v.is_finite());
        let condition = (crate::lift::axis_tag(tag)?, number(low)?, number(high)?);
        if !tok.is(b';') || out.len() >= crate::MAX_AXES {
            return None;
        }
        out.push(condition);
        words.clear();
    }
    words.is_empty().then_some(out)
}

/// Takes the records that can never hold out of a table's feature variations; `true` when none is left.
pub(crate) fn drop_never(variations: &mut FeatureVariations) -> bool {
    let never = |set: &ConditionSet| condition_key(set).iter().any(|(_, low, high)| low > high);
    variations.feature_variation_records.retain(|record| !record.condition_set.as_ref().is_some_and(|set| never(set)));
    variations.feature_variation_records.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_byte_order_mark_does_not_hide_the_first_block() {
        let (mut sets, mut blocks) = (Vec::new(), Vec::new());
        read("a.fea", "\u{feff}conditionset heavy { wght 500 900; } heavy;", &mut sets, &mut blocks);
        read("b.fea", "\u{feff}variation rvrn heavy { sub a by b; } rvrn;", &mut sets, &mut blocks);
        assert_eq!(sets.first().and_then(|set| set.conditions.clone()), Some(vec![(Tag::new(b"wght"), 500.0, 900.0)]));
        assert_eq!(blocks.first().map(|block| block.set.as_str()), Some("heavy"));
    }
}
