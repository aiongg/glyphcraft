//! The pairs of a `kern` feature written in code, taken into the kerning (23.4.8).
//!
//! The export adds the kerning after the rules of the code, so a pair that is in both gets both values. A rule is therefore
//! taken only when the font kerns the same afterwards; any other stays where it is and is named with the reason.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use glyphcraft_features::is_right_to_left;
use glyphcraft_model::{Font, KernWrite, Snippet, side_group};
use glyphcraft_spacing::kerning::{Direction, GroupSide, Position, Side, check_group_name, facing, group_exists};
use glyphcraft_spacing::metrics_source;
use serde_json::{Value, json};

use super::*;
use crate::EngineError;
use crate::params::Params;

/// Most tokens of all the code read.
const MAX_TOKENS: usize = 500_000;
/// Most pairs of glyphs the rules and the kerning may stand for together.
const MAX_GLYPH_PAIRS: usize = 3_000_000;
/// Most glyphs of one class.
const MAX_CLASS: usize = 10_000;
/// How deep a class names classes, and a lookup stands in a lookup.
const MAX_DEPTH: usize = 8;
/// Most kept rules listed.
const MAX_LISTED: usize = 500;
const MARKER: &str = "# Automatic Code";

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "kerning.pairsInCode",
            "Kerning in the Feature Code",
            [],
            None,
            "{} what kerning.takeFromCode would do, without changing anything → {taken: rules, pairs: stored pairs, groups: [{side, name, glyphs}], kept: [{rule, reason}], keptCount}",
            has_doc,
            pairs_in_code
        ),
        cmd!(
            "kerning.takeFromCode",
            "Take into Kerning",
            [],
            None,
            "{} take the pair rules of the kern feature in the code into the left-to-right kerning of every master with kerning of its own, in one undo step. A class of several glyphs becomes the kerning group with those glyphs, made when there is none. A value `$name` is the master's number of that name. A rule the kerning cannot say, one that would change what the font kerns, or one of a lookup that is used in another place too stays in the code → {taken, pairs, groups: [{side, name, glyphs}], kept: [{rule, reason}], keptCount}",
            has_doc,
            take_from_code
        ),
    ]
}

// ── Reading the code ────────────────────────────────────────────────────────────────────────────

#[derive(Clone)]
struct Token {
    range: Range<usize>,
}

/// The words and signs of `code`, without comments.
fn tokens(code: &str) -> Vec<Token> {
    let mut out = Vec::new();
    let mut chars = code.char_indices().peekable();
    while let Some((start, c)) = chars.next() {
        if c.is_whitespace() {
            continue;
        }
        if c == '#' {
            while chars.next_if(|(_, c)| *c != '\n' && *c != '\r').is_some() {}
            continue;
        }
        let mut end = start + c.len_utf8();
        if c == '"' {
            for (at, c) in chars.by_ref() {
                end = at + c.len_utf8();
                if c == '"' {
                    break;
                }
            }
        } else if !is_sign(c) {
            while let Some((at, c)) = chars.next_if(|(_, c)| !c.is_whitespace() && !is_sign(*c) && *c != '#' && *c != '"') {
                end = at + c.len_utf8();
            }
        }
        out.push(Token { range: start..end });
        if out.len() > MAX_TOKENS {
            break;
        }
    }
    out
}

fn is_sign(c: char) -> bool {
    matches!(c, ';' | '[' | ']' | '(' | ')' | '<' | '>' | '{' | '}' | '=' | '\'' | ',')
}

/// Where code stands: the list of the snippets and the place in it.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Place {
    Feature(usize),
    Prefix(usize),
}

impl Place {
    fn snippet<'f>(self, font: &'f Font) -> Option<&'f Snippet> {
        match self {
            Place::Feature(i) => font.features.features.get(i),
            Place::Prefix(i) => font.features.prefixes.get(i),
        }
    }
}

/// A side of a rule: the glyphs by their places in the font, and the name of the class when it has one.
#[derive(Clone)]
struct Written {
    glyphs: Vec<usize>,
    class: Option<String>,
}

struct Rule {
    place: Place,
    range: Range<usize>,
    /// Rules of one lookup: the first that fits a pair wins. Those of two add up.
    lookup: usize,
    /// The place in the lookup among the parts that `subtable` makes.
    part: usize,
    /// It is written with a class and without `enum`, so it stands in a table of classes ([`hides`]).
    is_class: bool,
    /// `None` for a rule whose glyphs cannot be told.
    sides: Option<(Written, Written)>,
    /// Master id and value.
    values: Vec<(String, f64)>,
    kept: Option<&'static str>,
}

/// A lookup block, to take out when nothing is left in it.
struct Block {
    place: Place,
    range: Range<usize>,
    name: String,
    /// Statements besides `subtable`, `lookupflag` and `script` that stay.
    other: bool,
    rules: Vec<usize>,
}

/// A `kern` feature: a snippet of its own, or a block in a prefix.
struct Kern {
    place: Place,
    /// The whole block with its opening and closing, for one in a prefix.
    block: Option<Range<usize>>,
    /// The body.
    body: Range<usize>,
    /// Where the generated kerning goes, in the body.
    marker_at: usize,
    other: bool,
    rules: Vec<usize>,
    blocks: Vec<Block>,
}

struct Reader<'f> {
    font: &'f Font,
    masters: Vec<String>,
    classes: HashMap<String, String>,
    rules: Vec<Rule>,
    lookups: usize,
}

impl Reader<'_> {
    /// The glyphs of the class written by `words`, classes within it too.
    fn members(&self, words: &[&str], depth: usize, out: &mut Vec<usize>) -> Option<()> {
        for word in words {
            if let Some(name) = word.strip_prefix('@') {
                if depth >= MAX_DEPTH {
                    return None;
                }
                let code = self.classes.get(name)?;
                let inner: Vec<&str> = tokens(code).into_iter().filter_map(|t| code.get(t.range)).filter(|w| *w != ";").collect();
                self.members(&inner, depth + 1, out)?;
            } else {
                out.push(self.font.glyphs.position(word.strip_prefix('\\').unwrap_or(word))?);
            }
            if out.len() > MAX_CLASS {
                return None;
            }
        }
        Some(())
    }

    /// One side from the front of `words`, and the words after it.
    fn side<'w>(&self, words: &'w [&'w str]) -> Option<(Written, &'w [&'w str])> {
        let (first, rest) = words.split_first()?;
        let (mut glyphs, class, rest) = if *first == "[" {
            let end = rest.iter().position(|w| *w == "]")?;
            let mut glyphs = Vec::new();
            self.members(rest.get(..end)?, 0, &mut glyphs)?;
            (glyphs, None, rest.get(end + 1..)?)
        } else {
            let mut glyphs = Vec::new();
            self.members(std::slice::from_ref(first), 0, &mut glyphs)?;
            (glyphs, first.strip_prefix('@').map(str::to_string), rest)
        };
        let mut seen = HashSet::new();
        glyphs.retain(|g| seen.insert(*g));
        (!glyphs.is_empty()).then_some((Written { glyphs, class }, rest))
    }

    fn number(&self, word: &str, master: &str) -> Option<f64> {
        let (sign, word) = match word.strip_prefix('-') {
            Some(rest) => (-1.0, rest),
            None => (1.0, word),
        };
        let value: f64 = match word.strip_prefix('$') {
            Some(name) => {
                let def = self.font.numbers.iter().find(|n| n.name == name)?;
                *self.font.masters.iter().find(|m| m.id == master)?.number_values.on(def.id)?
            }
            None => f64::from(word.parse::<i32>().ok()?),
        };
        let value = sign * value;
        (value.is_finite() && value.abs() <= 32_767.0).then(|| value.round())
    }

    /// The value at the end of a rule, per master: a number, or a value record that only moves what follows.
    fn values(&self, words: &[&str]) -> Option<Vec<(String, f64)>> {
        let word = match words {
            [word] => *word,
            ["<", a, b, c, d, ">"] if [a, b, d].iter().all(|w| **w == "0") => *c,
            _ => return None,
        };
        self.masters.iter().map(|m| Some((m.clone(), self.number(word, m)?))).collect()
    }

    /// A `pos` statement: `words` after the keyword.
    fn pair(&mut self, place: Place, range: Range<usize>, lookup: usize, words: &[&str], out: &mut Vec<usize>, language: bool, flags: bool) {
        // A rule with a context is a lookup of another kind, which the kerning leaves alone.
        if words.contains(&"'") {
            return;
        }
        let first = self.side(words);
        let second = first.as_ref().and_then(|(_, rest)| self.side(rest));
        let (sides, values, mut kept) = match (first, second) {
            (Some((first, _)), Some((second, rest))) => {
                let values = self.values(rest);
                let kept = values.is_none().then_some("the value is not one the kerning can hold");
                (Some((first, second)), values.unwrap_or_default(), kept)
            }
            _ => (None, Vec::new(), Some("its glyphs or classes are not all known")),
        };
        if let Some((first, second)) = &sides {
            let rtl = |g: &usize| self.font.glyphs.as_arcs().get(*g).is_some_and(|g| g.unicodes.iter().any(|c| is_right_to_left(*c)));
            if first.glyphs.iter().chain(&second.glyphs).any(rtl) {
                kept = Some("right to left");
            }
        }
        if language {
            kept = Some("it is for one script or language");
        } else if flags {
            kept = Some("its lookup skips glyphs");
        }
        out.push(self.rules.len());
        self.rules.push(Rule { place, range, lookup, part: 0, is_class: false, sides, values, kept });
    }

    /// The statements of `code` from the token `at` up to the `}` that closes them, into `kern`. Gives the token of that `}`.
    fn body(&mut self, code: &str, all: &[Token], mut at: usize, kern: &mut Kern, block: Option<usize>, depth: usize) -> usize {
        let word = |i: usize| all.get(i).and_then(|t| code.get(t.range.clone())).unwrap_or_default();
        self.lookups += 1;
        let mut lookup = self.lookups;
        let mut part = 0usize;
        let (mut language, mut flags) = (false, false);
        while at < all.len() {
            if word(at) == "}" {
                return at;
            }
            let start = at;
            if word(at) == "lookup" && word(at + 2) == "{" && depth < MAX_DEPTH {
                let index = kern.blocks.len();
                kern.blocks.push(Block { place: kern.place, range: 0..0, name: word(at + 1).to_string(), other: false, rules: Vec::new() });
                let close = self.body(code, all, at + 3, kern, Some(index), depth + 1);
                let mut end = close;
                while end < all.len() && word(end) != ";" {
                    end += 1;
                }
                let range = all.get(start).map_or(0, |t| t.range.start)..all.get(end).map_or(code.len(), |t| t.range.end);
                if let Some(b) = kern.blocks.get_mut(index) {
                    b.range = range;
                }
                // Rules after a lookup block are another lookup.
                self.lookups += 1;
                lookup = self.lookups;
                at = end + 1;
                continue;
            }
            let mut nested = 0usize;
            while at < all.len() {
                match word(at) {
                    "{" => nested += 1,
                    "}" if nested == 0 => break,
                    "}" => nested -= 1,
                    ";" if nested == 0 => break,
                    _ => {}
                }
                at += 1;
            }
            let words: Vec<&str> = (start..at).map(word).collect();
            let range = all.get(start).map_or(0, |t| t.range.start)..all.get(at).map_or(code.len(), |t| t.range.end);
            if word(at) == ";" {
                at += 1;
            }
            let rest = match words.first().copied() {
                Some("pos" | "position") => words.get(1..),
                Some("enum" | "enumerate") if matches!(words.get(1).copied(), Some("pos" | "position")) => words.get(2..),
                _ => None,
            };
            let other = match (words.first().copied(), rest) {
                (_, Some(rest)) => {
                    let mut own = Vec::new();
                    self.pair(kern.place, range.clone(), lookup, rest, &mut own, language, flags);
                    let is_class = words.first().is_some_and(|w| w.starts_with("pos")) && rest.iter().any(|w| w.starts_with(['[', '@']));
                    for &i in &own {
                        if let Some(rule) = self.rules.get_mut(i) {
                            (rule.part, rule.is_class) = (part, is_class);
                        }
                    }
                    let none = own.is_empty();
                    match block.and_then(|b| kern.blocks.get_mut(b)) {
                        Some(b) => b.rules.extend(own),
                        None => kern.rules.extend(own),
                    }
                    none
                }
                (None, _) => false,
                (Some("subtable"), _) => {
                    part += 1;
                    false
                }
                (Some("script" | "language"), _) => {
                    if !language && block.is_none() {
                        kern.marker_at = kern.marker_at.min(range.start);
                    }
                    language = !matches!(words.get(1).copied(), Some("DFLT" | "dflt"));
                    false
                }
                (Some("lookupflag"), _) => {
                    flags = !matches!(words.get(1..), Some(["0" | "IgnoreMarks"]));
                    false
                }
                _ => true,
            };
            match block.and_then(|b| kern.blocks.get_mut(b)) {
                Some(b) => b.other |= other,
                None => kern.other |= other,
            }
        }
        at
    }

    /// The kern features of the font's code.
    fn kerns(&mut self) -> Vec<Kern> {
        let font = self.font;
        let mut out = Vec::new();
        for (i, snippet) in font.features.features.iter().enumerate() {
            if snippet.name != "kern" || snippet.disabled || snippet.automatic {
                continue;
            }
            let code = snippet.code.as_str();
            let mut kern = new_kern(Place::Feature(i), None, 0..code.len());
            let all = tokens(code);
            self.body(code, &all, 0, &mut kern, None, 0);
            out.push(kern);
        }
        for (i, snippet) in font.features.prefixes.iter().enumerate() {
            if snippet.disabled || snippet.automatic {
                continue;
            }
            let code = snippet.code.as_str();
            let all = tokens(code);
            let word = |i: usize| all.get(i).and_then(|t| code.get(t.range.clone())).unwrap_or_default();
            let mut at = 0;
            while at < all.len() {
                if word(at) == "feature" && word(at + 1) == "kern" && word(at + 2) == "{" {
                    let open = all.get(at + 2).map_or(code.len(), |t| t.range.end);
                    let mut kern = new_kern(Place::Prefix(i), None, open..code.len());
                    let close = self.body(code, &all, at + 3, &mut kern, None, 0);
                    let mut end = close;
                    while end < all.len() && word(end) != ";" {
                        end += 1;
                    }
                    kern.body.end = all.get(close).map_or(code.len(), |t| t.range.start);
                    kern.marker_at = kern.marker_at.min(kern.body.end);
                    kern.block = Some(all.get(at).map_or(0, |t| t.range.start)..all.get(end).map_or(code.len(), |t| t.range.end));
                    out.push(kern);
                    at = end;
                }
                at += 1;
            }
        }
        out
    }
}

fn new_kern(place: Place, block: Option<Range<usize>>, body: Range<usize>) -> Kern {
    let marker_at = body.end;
    Kern { place, block, body, marker_at, other: false, rules: Vec::new(), blocks: Vec::new() }
}

// ── What can be taken ───────────────────────────────────────────────────────────────────────────

/// A group the taking makes: on which side of which glyphs, and its name.
struct NewGroup {
    side: GroupSide,
    name: String,
    glyphs: Vec<usize>,
}

/// The stored side each written one becomes.
struct Groups<'f> {
    font: &'f Font,
    made: Vec<NewGroup>,
}

impl Groups<'_> {
    fn side(&mut self, written: &Written, position: Position) -> Option<Side> {
        let glyphs = self.font.glyphs.as_arcs();
        if let [only] = written.glyphs.as_slice()
            && written.class.is_none()
        {
            return glyphs.get(*only).map(|g| Side::Glyph(g.name.clone()));
        }
        let side = facing(Direction::Ltr, position);
        let set: BTreeSet<usize> = written.glyphs.iter().copied().collect();
        if let Some(made) = self.made.iter().find(|m| m.side == side && m.glyphs.iter().any(|g| set.contains(g))) {
            return (made.glyphs.iter().copied().collect::<BTreeSet<_>>() == set).then(|| Side::Group(made.name.clone()));
        }
        let first = glyphs.get(*written.glyphs.first()?)?;
        if let Some(name) = side.of(&first.kern_groups) {
            let members: BTreeSet<usize> = glyphs.iter().enumerate().filter(|(_, g)| side.of(&g.kern_groups) == Some(name)).map(|(i, _)| i).collect();
            return (members == set).then(|| Side::Group(name.to_string()));
        }
        if set.iter().any(|&g| glyphs.get(g).is_none_or(|g| side.of(&g.kern_groups).is_some())) {
            return None;
        }
        // A new group has the class's name, without the prefix imports give it, or else its first glyph's.
        let class = written.class.as_deref().map(|c| side_group(&format!("@{c}")).unwrap_or(c).to_string());
        let free = |name: &String| {
            check_group_name(name).is_ok() && !group_exists(self.font, side, name) && !self.made.iter().any(|m| m.side == side && &m.name == name)
        };
        let name = class.filter(free).or_else(|| Some(first.name.clone()).filter(free))?;
        self.made.push(NewGroup { side, name: name.clone(), glyphs: written.glyphs.clone() });
        Some(Side::Group(name))
    }
}

/// Glyph-glyph before glyph-group before group-glyph before group-group: the order in which the kerning looks for a pair.
fn rank(first: &Side, second: &Side) -> u8 {
    u8::from(first.is_group()) * 2 + u8::from(second.is_group())
}

/// The code of `font` that can use a lookup by its name: of the snippets, and in the parameters that add or replace some.
fn code_with_lookups(font: &Font) -> Vec<String> {
    let mut out: Vec<String> = font.features.prefixes.iter().chain(&font.features.features).map(|s| s.code.clone()).collect();
    let params = std::iter::once(&font.info.params).chain(font.masters.iter().map(|m| &m.params)).chain(font.instances.iter().map(|i| &i.params));
    for param in params.flat_map(|p| &p.0) {
        param.value.visit(&mut |v| out.extend(v.as_str().map(str::to_string)));
    }
    out.retain(|code| code.contains("lookup"));
    out
}

/// The names of the lookups that a feature or a rule uses besides the place that defines them: `lookup K;`, `A' lookup K`.
fn used_lookups(font: &Font) -> HashSet<String> {
    let mut out = HashSet::new();
    for code in code_with_lookups(font) {
        let words: Vec<&str> = tokens(&code).into_iter().filter_map(|t| code.get(t.range)).collect();
        for (i, word) in words.iter().enumerate() {
            if *word == "lookup"
                && let Some(name) = words.get(i + 1)
                && !matches!(words.get(i + 2).copied(), Some("{" | "useExtension"))
            {
                out.insert((*name).to_string());
            }
        }
    }
    out
}

/// One table of classes of a lookup: the classes on one side.
#[derive(Default)]
struct Classes<'r> {
    sets: HashSet<BTreeSet<&'r usize>>,
    glyphs: HashSet<usize>,
}

impl<'r> Classes<'r> {
    /// A glyph is in one class of a side.
    fn has_room(&self, set: &BTreeSet<&'r usize>) -> bool {
        self.sets.contains(set) || !set.iter().any(|g| self.glyphs.contains(*g))
    }

    fn add(&mut self, set: BTreeSet<&'r usize>) {
        self.glyphs.extend(set.iter().map(|g| **g));
        self.sets.insert(set);
    }
}

/// Whether the class rules `list` of one lookup, in the order of the code, hide one of them for a pair that no rule before
/// it kerns. Class rules go into one table as long as its classes don't overlap, and `subtable` starts another. A table
/// ends the lookup for each first glyph it has, with whatever follows it, so a later table no longer reaches that glyph.
/// The kerning has no such end. `at_pair` are the rules by pair, of which those that `stands` picks count.
fn hides(
    list: &[usize],
    rules: &[Rule],
    at_pair: &HashMap<(usize, usize), Vec<usize>>,
    stands: &dyn Fn(usize) -> bool,
    spent: &mut dyn FnMut(usize) -> Result<()>,
) -> Result<bool> {
    let mut ended: HashSet<usize> = HashSet::new();
    let (mut firsts, mut seconds) = (Classes::default(), Classes::default());
    let mut table = None;
    for &i in list {
        let Some(rule) = rules.get(i) else { continue };
        let Some((first, second)) = &rule.sides else { continue };
        let (a, b): (BTreeSet<&usize>, BTreeSet<&usize>) = (first.glyphs.iter().collect(), second.glyphs.iter().collect());
        spent(a.len().saturating_add(b.len()))?;
        // Values of zero can have a table of their own.
        let kind = Some((rule.part, rule.values.iter().all(|(_, v)| *v == 0.0)));
        if table != kind || !firsts.has_room(&a) || !seconds.has_room(&b) {
            ended.extend(std::mem::take(&mut firsts).glyphs);
            seconds = Classes::default();
            table = kind;
        }
        for &&x in a.iter().filter(|g| ended.contains(**g)) {
            for &&y in &b {
                spent(1)?;
                let is_kerned = |r: &usize| {
                    *r != i && stands(*r) && rules.get(*r).is_some_and(|other| other.lookup == rule.lookup && (*r < i || !other.is_class))
                };
                if !at_pair.get(&(x, y)).into_iter().flatten().any(is_kerned) {
                    return Ok(true);
                }
            }
        }
        firsts.add(a);
        seconds.add(b);
    }
    Ok(false)
}

struct Plan {
    kerns: Vec<Kern>,
    rules: Vec<Rule>,
    /// What each rule that goes is stored as; a rule said again by an earlier one goes without a pair.
    gone: Vec<bool>,
    pairs: Vec<(Side, Side, Vec<(String, f64)>)>,
    groups: Vec<NewGroup>,
}

fn plan(p: &Params, font: &Font) -> Result<Plan> {
    let masters: Vec<String> =
        font.masters.iter().filter(|m| metrics_source(font, &m.id).is_none_or(|s| s.id == m.id)).map(|m| m.id.clone()).collect();
    let mut classes: HashMap<String, String> =
        font.features.classes.iter().filter(|c| !c.disabled).map(|c| (c.name.clone(), c.code.clone())).collect();
    // Classes the code defines itself, `@name = [a b];`.
    for snippet in font.features.prefixes.iter().chain(&font.features.features).filter(|s| !s.disabled) {
        let code = snippet.code.as_str();
        let all = tokens(code);
        let words: Vec<&str> = all.iter().filter_map(|t| code.get(t.range.clone())).collect();
        for (i, window) in words.windows(3).enumerate() {
            if let [name, "=", "["] = window
                && let Some(name) = name.strip_prefix('@')
                && let Some(rest) = words.get(i + 3..)
                && let Some(end) = rest.iter().take(MAX_CLASS).position(|w| *w == "]")
            {
                classes.insert(name.to_string(), rest.get(..end).unwrap_or_default().join(" "));
            }
        }
    }
    let mut reader = Reader { font, masters, classes, rules: Vec::new(), lookups: 0 };
    let kerns = reader.kerns();
    let mut rules = reader.rules;
    let used_elsewhere = used_lookups(font);
    for kern in &kerns {
        for block in kern.blocks.iter().filter(|b| used_elsewhere.contains(&b.name)) {
            let inside = |r: &&mut Rule| r.place == block.place && block.range.start <= r.range.start && r.range.end <= block.range.end;
            for rule in rules.iter_mut().filter(inside) {
                rule.kept.get_or_insert("its lookup is used in another place too");
            }
        }
    }

    let mut groups = Groups { font, made: Vec::new() };
    let stored: Vec<Option<(Side, Side)>> = rules
        .iter_mut()
        .map(|rule| {
            let (first, second) = rule.sides.as_ref()?;
            if rule.kept.is_some() {
                return None;
            }
            let found = groups.side(first, Position::First).zip(groups.side(second, Position::Second));
            if found.is_none() {
                rule.kept = Some("a class in it is not a kerning group and cannot become one");
            }
            found
        })
        .collect();

    // Every pair of glyphs a rule stands for, so that rules and kerning that meet are seen.
    let mut budget = MAX_GLYPH_PAIRS;
    let mut spent = |n: usize| {
        budget = budget.checked_sub(n).ok_or_else(|| p.bad("the kern rules stand for too many pairs of glyphs to compare"))?;
        Ok::<(), EngineError>(())
    };
    let mut at_pair: HashMap<(usize, usize), Vec<usize>> = HashMap::new();
    for (i, rule) in rules.iter().enumerate() {
        let Some((first, second)) = &rule.sides else { continue };
        spent(first.glyphs.len().saturating_mul(second.glyphs.len()))?;
        for &a in &first.glyphs {
            for &b in &second.glyphs {
                at_pair.entry((a, b)).or_default().push(i);
            }
        }
    }

    // Kerning there already is: a rule that meets it stays, unless both are the very same pair, which add up.
    let members = |side: &Side, position: Position| -> Vec<usize> {
        match side {
            Side::Glyph(name) => font.glyphs.position(name).into_iter().collect(),
            Side::Group(name) => {
                let facing = facing(Direction::Ltr, position);
                let glyphs = font.glyphs.as_arcs().iter().enumerate();
                glyphs.filter(|(_, g)| facing.of(&g.kern_groups) == Some(name.as_str())).map(|(i, _)| i).collect()
            }
        }
    };
    let mut before: HashMap<(&str, Side, Side), f64> = HashMap::new();
    let mut by_group: HashMap<(Position, String), Vec<usize>> = HashMap::new();
    for master in &font.kerning.ltr.0 {
        for first in &master.firsts {
            for (second, value) in &first.seconds {
                let (a, b) = (Side::from_stored(&first.first), Side::from_stored(second));
                let mut of = |side: &Side, position| match side {
                    Side::Group(name) => by_group.entry((position, name.clone())).or_insert_with(|| members(side, position)).clone(),
                    Side::Glyph(_) => members(side, position),
                };
                let (firsts, seconds) = (of(&a, Position::First), of(&b, Position::Second));
                spent(firsts.len().saturating_mul(seconds.len()))?;
                for &x in &firsts {
                    for &y in &seconds {
                        for &i in at_pair.get(&(x, y)).into_iter().flatten() {
                            if stored.get(i).and_then(Option::as_ref).is_some_and(|(f, s)| (f, s) != (&a, &b))
                                && let Some(rule) = rules.get_mut(i)
                            {
                                rule.kept.get_or_insert("the kerning already has pairs for these glyphs");
                            }
                        }
                    }
                }
                before.insert((master.master.as_str(), a, b), *value);
            }
        }
    }

    // A rule that stays and a rule that goes would both apply to a pair they share, so that rule stays too.
    let unknown: HashSet<usize> = rules.iter().filter(|r| r.kept.is_some() && r.sides.is_none()).map(|r| r.lookup).collect();
    for rule in rules.iter_mut().filter(|r| unknown.contains(&r.lookup)) {
        rule.kept.get_or_insert("its lookup has a rule whose glyphs are not known");
    }
    const HIDDEN: &str = "its lookup leaves some of its glyphs without kerning, which the kerning cannot say";
    let mut of_lookup: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (i, rule) in rules.iter().enumerate().filter(|(_, r)| r.is_class) {
        of_lookup.entry(rule.lookup).or_default().push(i);
    }
    for list in of_lookup.values() {
        if hides(list, &rules, &at_pair, &|_| true, &mut spent)? {
            for &i in list {
                if let Some(rule) = rules.get_mut(i) {
                    rule.kept.get_or_insert(HIDDEN);
                }
            }
        }
    }
    let mut todo: Vec<usize> = rules.iter().enumerate().filter(|(_, r)| r.kept.is_some()).map(|(i, _)| i).collect();
    // Two rules that go: the same pair again is fine, and a narrow rule before a wide one in one lookup.
    for found in at_pair.values() {
        for (n, &i) in found.iter().enumerate() {
            for &j in found.get(..n).unwrap_or_default() {
                spent(1)?;
                let (Some(Some(a)), Some(Some(b))) = (stored.get(j), stored.get(i)) else { continue };
                let same_lookup = rules.get(i).map(|r| r.lookup) == rules.get(j).map(|r| r.lookup);
                if a == b || (same_lookup && rank(&a.0, &a.1) < rank(&b.0, &b.1)) {
                    continue;
                }
                for k in [i, j] {
                    if let Some(rule) = rules.get_mut(k)
                        && rule.kept.is_none()
                    {
                        rule.kept = Some("another rule covers some of the same glyphs");
                        todo.push(k);
                    }
                }
            }
        }
    }
    while !todo.is_empty() {
        while let Some(k) = todo.pop() {
            let Some((first, second)) = rules.get(k).and_then(|r| r.sides.clone()) else { continue };
            for &a in &first.glyphs {
                for &b in &second.glyphs {
                    for &i in at_pair.get(&(a, b)).into_iter().flatten() {
                        spent(1)?;
                        if let Some(rule) = rules.get_mut(i)
                            && rule.kept.is_none()
                        {
                            rule.kept = Some("a rule that stays covers some of the same glyphs");
                            todo.push(i);
                        }
                    }
                }
            }
        }
        // Without the rules that go, those that stay can come into other tables, and hide each other there.
        for list in of_lookup.values() {
            let stays = |i: usize| rules.get(i).is_some_and(|r| r.kept.is_some());
            let left: Vec<usize> = list.iter().copied().filter(|&i| stays(i)).collect();
            if left.is_empty() || left.len() == list.len() || !hides(&left, &rules, &at_pair, &stays, &mut spent)? {
                continue;
            }
            for &i in list {
                if let Some(rule) = rules.get_mut(i)
                    && rule.kept.is_none()
                {
                    rule.kept = Some(HIDDEN);
                    todo.push(i);
                }
            }
        }
    }

    // The pairs: of one lookup the first rule counts, those of several add up.
    let mut gone = vec![false; rules.len()];
    let mut pairs: Vec<(Side, Side, Vec<(String, f64)>)> = Vec::new();
    let mut place: HashMap<(Side, Side), (usize, HashSet<usize>)> = HashMap::new();
    for (i, rule) in rules.iter().enumerate() {
        let (None, Some(Some((first, second)))) = (rule.kept, stored.get(i)) else { continue };
        if let Some(g) = gone.get_mut(i) {
            *g = true;
        }
        match place.get_mut(&(first.clone(), second.clone())) {
            Some((at, lookups)) => {
                if lookups.insert(rule.lookup)
                    && let Some((_, _, values)) = pairs.get_mut(*at)
                {
                    for (value, (_, more)) in values.iter_mut().zip(&rule.values) {
                        value.1 += more;
                    }
                }
            }
            None => {
                place.insert((first.clone(), second.clone()), (pairs.len(), HashSet::from([rule.lookup])));
                pairs.push((first.clone(), second.clone(), rule.values.clone()));
            }
        }
    }
    for (first, second, values) in &mut pairs {
        for (master, value) in values {
            *value += before.get(&(master.as_str(), first.clone(), second.clone())).copied().unwrap_or(0.0);
            *value = value.clamp(-32_767.0, 32_767.0);
        }
    }
    let mut used = groups.made;
    used.retain(|g| {
        let position = if g.side == facing(Direction::Ltr, Position::First) { Position::First } else { Position::Second };
        pairs.iter().any(|(a, b, _)| matches!(if position == Position::First { a } else { b }, Side::Group(n) if *n == g.name))
    });
    Ok(Plan { kerns, rules, gone, pairs, groups: used })
}

// ── The code without what was taken ─────────────────────────────────────────────────────────────

/// `code` without the ranges of `cut`, lines they leave blank dropped, and with `insert` put in. The ranges don't overlap.
fn cut_out(code: &str, cut: &[Range<usize>], insert: Option<usize>) -> String {
    let mut marks: Vec<(usize, usize, bool)> = cut.iter().map(|r| (r.start, r.end, false)).collect();
    marks.extend(insert.map(|at| (at, at, true)));
    marks.sort_unstable();
    let mut out = String::with_capacity(code.len());
    let mut at = 0;
    for (start, end, marker) in marks {
        out.push_str(code.get(at..start).unwrap_or_default());
        at = at.max(end);
        if marker {
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
            out.push_str(MARKER);
            out.push('\n');
            continue;
        }
        // The line the cut leaves empty goes with it.
        let line = out.rfind('\n').map_or(0, |n| n + 1);
        let after = code.get(at..).unwrap_or_default();
        let rest = after.find('\n').map_or(after.len(), |n| n + 1);
        if out.get(line..).is_some_and(|s| s.trim().is_empty()) && after.get(..rest).is_some_and(|s| s.trim().is_empty()) {
            out.truncate(line);
            at = at.saturating_add(rest);
        }
    }
    out.push_str(code.get(at..).unwrap_or_default());
    out
}

/// The new code of every snippet that changes; `None` for one that goes.
fn rewritten(font: &Font, plan: &Plan) -> Vec<(Place, Option<String>)> {
    let goes = |rules: &[usize]| rules.iter().all(|&i| plan.gone.get(i) == Some(&true));
    let mut places: Vec<Place> = Vec::new();
    for kern in &plan.kerns {
        if !places.contains(&kern.place) {
            places.push(kern.place);
        }
    }
    let mut out = Vec::new();
    for place in places {
        let Some(snippet) = place.snippet(font) else { continue };
        let mut cut: Vec<Range<usize>> = Vec::new();
        let mut insert = None;
        let mut emptied = false;
        for kern in plan.kerns.iter().filter(|k| k.place == place) {
            let all: Vec<usize> = kern.rules.iter().chain(kern.blocks.iter().flat_map(|b| &b.rules)).copied().collect();
            if !all.iter().any(|&i| plan.gone.get(i) == Some(&true)) {
                continue;
            }
            let block_goes = |b: &Block| b.place == place && !b.other && !b.rules.is_empty() && goes(&b.rules);
            let left = kern.other || !goes(&all) || kern.blocks.iter().any(|b| !block_goes(b));
            match (&kern.block, left) {
                (Some(block), false) => cut.push(block.clone()),
                (None, false) => emptied = true,
                (_, true) => {
                    let mut inside: Vec<Range<usize>> = Vec::new();
                    inside.extend(kern.blocks.iter().filter(|b| block_goes(b)).map(|b| b.range.clone()));
                    for &i in &all {
                        let Some(rule) = plan.rules.get(i).filter(|_| plan.gone.get(i) == Some(&true)) else { continue };
                        if !inside.iter().any(|r| r.start <= rule.range.start && rule.range.end <= r.end) {
                            inside.push(rule.range.clone());
                        }
                    }
                    cut.extend(inside);
                    // What stays is hand-written kerning: the mark says where the kerning is added to it.
                    let body = snippet.code.get(kern.body.clone()).unwrap_or_default();
                    if !body.lines().any(|l| l.trim() == MARKER) {
                        insert = Some(kern.marker_at);
                    }
                }
            }
        }
        if emptied {
            out.push((place, None));
        } else if !cut.is_empty() {
            let code = cut_out(&snippet.code, &cut, insert);
            out.push((place, (!code.trim().is_empty()).then_some(code)));
        }
    }
    out
}

// ── The commands ────────────────────────────────────────────────────────────────────────────────

fn report(font: &Font, plan: &Plan) -> Value {
    let taken = plan.gone.iter().filter(|g| **g).count();
    let kept: Vec<Value> = plan
        .rules
        .iter()
        .filter_map(|r| {
            let text = r.place.snippet(font)?.code.get(r.range.clone())?;
            Some(json!({ "rule": text.chars().take(200).collect::<String>(), "reason": r.kept? }))
        })
        .collect();
    let name = |i: &usize| font.glyphs.as_arcs().get(*i).map(|g| g.name.clone());
    let groups: Vec<Value> = plan
        .groups
        .iter()
        .map(|g| json!({ "side": g.side.name(), "name": g.name, "glyphs": g.glyphs.iter().filter_map(name).collect::<Vec<_>>() }))
        .collect();
    let count = kept.len();
    let listed: Vec<Value> = kept.into_iter().take(MAX_LISTED).collect();
    json!({ "taken": taken, "pairs": plan.pairs.len(), "groups": groups, "kept": listed, "keptCount": count })
}

fn pairs_in_code(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("kerning.pairsInCode", v)?;
    let font = s.font()?;
    Ok(report(font, &plan(&p, font)?))
}

fn take_from_code(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("kerning.takeFromCode", v)?;
    let font = s.font()?;
    let plan = plan(&p, font)?;
    let out = report(font, &plan);
    if plan.pairs.is_empty() {
        return Ok(out);
    }
    let code = rewritten(font, &plan);
    s.edit("Take into Kerning", |font| {
        for group in &plan.groups {
            for &i in &group.glyphs {
                let Some(mut g) = font.glyphs.get_mut_at(i) else { continue };
                let slot = match group.side {
                    GroupSide::Left => &mut g.kern_groups.left,
                    GroupSide::Right => &mut g.kern_groups.right,
                    GroupSide::Top => &mut g.kern_groups.top,
                    GroupSide::Bottom => &mut g.kern_groups.bottom,
                };
                *slot = Some(group.name.clone());
            }
        }
        let stored: Vec<(String, String, &[(String, f64)])> = plan
            .pairs
            .iter()
            .map(|(a, b, values)| (a.stored(Direction::Ltr, Position::First), b.stored(Direction::Ltr, Position::Second), values.as_slice()))
            .collect();
        let writes = stored
            .iter()
            .flat_map(|(first, second, values)| values.iter().map(move |(master, value)| KernWrite { master, first, second, value: Some(*value) }));
        Arc::make_mut(&mut font.kerning).ltr.apply(writes);
        let features = Arc::make_mut(&mut font.features);
        let mut drop_features = Vec::new();
        let mut drop_prefixes = Vec::new();
        for (place, new) in &code {
            let (list, i, drops) = match place {
                Place::Feature(i) => (&mut features.features, *i, &mut drop_features),
                Place::Prefix(i) => (&mut features.prefixes, *i, &mut drop_prefixes),
            };
            match (new, list.get_mut(i)) {
                (Some(new), Some(snippet)) => snippet.code.clone_from(new),
                (None, Some(_)) => drops.push(i),
                (_, None) => {}
            }
        }
        for (list, mut drops) in [(&mut features.features, drop_features), (&mut features.prefixes, drop_prefixes)] {
            drops.sort_unstable_by(|a, b| b.cmp(a));
            for i in drops {
                if i < list.len() {
                    list.remove(i);
                }
            }
        }
        Ok(())
    })?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::cut_out;

    #[test]
    fn a_cut_takes_the_line_it_empties() {
        let code = "pos A V -10;\n  pos V A -20; # why\nsub a by b;\n";
        assert_eq!(cut_out(code, &[0..12, 15..27], None), "   # why\nsub a by b;\n");
    }
}
