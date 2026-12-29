//! The glyphs behind the letters of a rule: a name, a class, a list with ranges, or a `$[…]` token.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use glyphcraft_model::Features;

use super::{EntryRules, Item};
use crate::glyph_refs::{Expanded, Kind, MAX_RANGE_NAMES, Mention, expand, member, text, tokenize};
use crate::source_map::EntryRef;

/// Most glyphs all sets of one [`Sets`] hold together.
pub const MAX_NAMES: usize = 2_000_000;
/// Deepest nesting of classes.
const MAX_DEPTH: usize = 64;

/// The glyphs of a letter or set, in the order they are written; a glyph written twice is there twice.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GlyphSet {
    pub names: Arc<Vec<String>>,
    /// Every part of the set could be read. Not so for an unknown class, a glyph number (`\12`), a
    /// token without a value, or a set past the limits.
    pub complete: bool,
}

/// One part of a letter or set, as it is written: a glyph, a class, a `$[…]` token. A range is given as its glyphs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    /// What a rule takes for it: a glyph's name, `@Class` or `$[…]`.
    pub text: String,
    /// The class, without its `@`.
    pub class: Option<String>,
    pub glyphs: Arc<Vec<String>>,
    pub complete: bool,
    /// Glyphs that are added to the font can join it.
    pub live: bool,
}

/// A place in the assembled code: classes, prefixes, features; the entry's index; the byte.
type At = (u8, usize, usize);

struct Definition<'a> {
    at: At,
    /// The members, as written.
    body: &'a str,
    mark: bool,
    /// Update writes it.
    automatic: bool,
}

/// The classes of a font's code, read as rules ask for them.
pub struct Sets<'a> {
    known: &'a dyn Fn(&str) -> bool,
    token: &'a dyn Fn(&str) -> Option<Vec<String>>,
    definitions: Vec<Definition<'a>>,
    by_name: HashMap<&'a str, Vec<usize>>,
    /// The sets read so far, by the index of their (first) definition.
    done: HashMap<usize, GlyphSet>,
    names: usize,
    ranges: usize,
}

fn group_order(entry: EntryRef) -> u8 {
    match entry.kind {
        crate::EntryKind::Class => 0,
        crate::EntryKind::Prefix => 1,
        crate::EntryKind::Feature => 2,
    }
}

impl<'a> Sets<'a> {
    /// The classes of `features`, of which `read` holds what was read of prefixes and features.
    /// Those of disabled entries are left out, as the compiler does. `known` says whether the font
    /// has a glyph; `token` gives the glyphs of a `$[…]` token.
    pub fn new(
        features: &'a Features,
        read: &'a [(EntryRef, EntryRules)],
        known: &'a dyn Fn(&str) -> bool,
        token: &'a dyn Fn(&str) -> Option<Vec<String>>,
    ) -> Self {
        let mut out =
            Self { known, token, definitions: Vec::new(), by_name: HashMap::new(), done: HashMap::new(), names: MAX_NAMES, ranges: MAX_RANGE_NAMES };
        for (index, class) in features.classes.iter().enumerate().filter(|(_, c)| !c.disabled) {
            out.define(
                class.name.trim_start_matches('@'),
                Definition { at: (0, index, 0), body: &class.code, mark: false, automatic: class.automatic },
            );
        }
        for (entry, rules) in read {
            let group = match entry.kind {
                crate::EntryKind::Class => &features.classes,
                crate::EntryKind::Prefix => &features.prefixes,
                crate::EntryKind::Feature => &features.features,
            };
            let Some(snippet) = group.get(entry.index).filter(|s| !s.disabled) else { continue };
            for class in &rules.classes {
                let body = snippet.code.get(class.body.clone()).unwrap_or_default();
                let at = (group_order(*entry), entry.index, class.body.start);
                out.define(&class.name, Definition { at, body, mark: class.mark, automatic: snippet.automatic });
            }
        }
        out
    }

    fn define(&mut self, name: &'a str, definition: Definition<'a>) {
        self.by_name.entry(name).or_default().push(self.definitions.len());
        self.definitions.push(definition);
    }

    /// The glyphs of `item`, a letter of a rule in `code`, the code of `entry`.
    pub fn item(&mut self, entry: EntryRef, code: &str, item: &Item) -> GlyphSet {
        let at = (group_order(entry), entry.index, item.span.start);
        match &item.class {
            Some(name) => self.class(name, at, 0),
            None => self.written(code, item.span.clone(), at),
        }
    }

    /// Gives the next question the whole room of [`MAX_NAMES`] again.
    pub fn renew(&mut self) {
        (self.names, self.ranges) = (MAX_NAMES, MAX_RANGE_NAMES);
        self.done.clear();
    }

    /// The glyphs of the class `name` as it stands at the end of the code.
    pub fn named(&mut self, name: &str) -> GlyphSet {
        self.class(name, (u8::MAX, 0, 0), 0)
    }

    /// The glyphs of a `$[…]` token.
    pub fn of_token(&self, token: &str) -> Option<Vec<String>> {
        (self.token)(token)
    }

    /// The glyphs of `text`, a letter or set that is not in the code yet.
    pub fn of_text(&mut self, text: &str) -> GlyphSet {
        self.members(text, (u8::MAX, 0, 0), 0)
    }

    /// The first part of `text` whose glyphs can become more when glyphs are added to the font: a class that Update writes,
    /// a `$[…]` token, or a class with one of them in it.
    pub fn live_part(&self, text: &str) -> Option<String> {
        let mut seen: HashSet<String> = HashSet::new();
        tokenize(text).iter().map(|t| self::text(text, t)).find(|word| self.is_live(word, &mut seen)).map(str::to_string)
    }

    fn is_live(&self, word: &str, seen: &mut HashSet<String>) -> bool {
        let mut waiting = vec![word.to_string()];
        while let Some(word) = waiting.pop() {
            if word.starts_with("$[") {
                return true;
            }
            let Some(name) = word.strip_prefix('@') else { continue };
            if !seen.insert(name.to_string()) {
                continue;
            }
            for d in self.by_name.get(name).into_iter().flatten().filter_map(|i| self.definitions.get(*i)) {
                if d.automatic {
                    return true;
                }
                let toks = tokenize(d.body);
                waiting.extend(toks.iter().filter(|t| matches!(t.kind, Kind::Class | Kind::Token)).map(|t| text(d.body, t).to_string()));
            }
        }
        false
    }

    /// The parts of `item` in the order they are written.
    pub fn parts(&mut self, entry: EntryRef, code: &str, item: &Item) -> Vec<Member> {
        let at = (group_order(entry), entry.index, item.span.start);
        let written = code.get(item.span.clone()).unwrap_or_default();
        let toks = tokenize(written);
        let mut out: Vec<Member> = Vec::new();
        let mut i = 0usize;
        while let Some(t) = toks.get(i) {
            let word = text(written, t);
            let mut taken = 1;
            match t.kind {
                Kind::Word => {
                    taken = member(written, &toks, i, self.known, &mut Vec::new()).max(1);
                    let end = toks.get(i.saturating_add(taken).saturating_sub(1)).map_or(t.end, |t| t.end);
                    let set = self.members(written.get(t.start..end).unwrap_or_default(), at, 0);
                    if set.names.is_empty() {
                        out.push(Member { text: word.to_string(), class: None, glyphs: set.names, complete: false, live: false });
                    } else {
                        out.extend(set.names.iter().map(|name| Member {
                            text: name.clone(),
                            class: None,
                            glyphs: Arc::new(vec![name.clone()]),
                            complete: set.complete,
                            live: false,
                        }));
                    }
                }
                Kind::Class => {
                    let name = word.trim_start_matches('@').to_string();
                    let GlyphSet { names: glyphs, complete } = self.class(&name, at, 0);
                    let live = self.live_part(word).is_some();
                    out.push(Member { text: word.to_string(), class: Some(name), glyphs, complete, live });
                }
                Kind::Token => {
                    let glyphs = (self.token)(word);
                    let complete = glyphs.is_some();
                    out.push(Member { text: word.to_string(), class: None, glyphs: Arc::new(glyphs.unwrap_or_default()), complete, live: true });
                }
                Kind::Str | Kind::Punct(_) => {}
            }
            i = i.saturating_add(taken);
        }
        out
    }

    fn written(&mut self, code: &str, span: Range<usize>, at: At) -> GlyphSet {
        self.members(code.get(span).unwrap_or_default(), at, 0)
    }

    /// The class `name` as it stands at `at`: its last definition before that place, or its first
    /// one behind it.
    fn class(&mut self, name: &str, at: At, depth: usize) -> GlyphSet {
        let Some(all) = self.by_name.get(name).filter(|_| depth < MAX_DEPTH) else { return GlyphSet::default() };
        let is_mark = |i: &usize| self.definitions.get(*i).is_some_and(|d| d.mark);
        let ids: Vec<usize> = if all.first().is_some_and(is_mark) {
            all.iter().copied().filter(is_mark).collect()
        } else {
            let before = all.iter().rev().find(|i| self.definitions.get(**i).is_some_and(|d| d.at <= at));
            before.or(all.first()).copied().into_iter().collect()
        };
        let Some(&key) = ids.first() else { return GlyphSet::default() };
        if let Some(done) = self.done.get(&key) {
            return done.clone();
        }
        // A class that names itself reads as one without members there.
        self.done.insert(key, GlyphSet::default());
        let mut names = Vec::new();
        let mut complete = true;
        for id in ids {
            let Some((body, place)) = self.definitions.get(id).map(|d| (d.body, d.at)) else { continue };
            let part = self.members(body, place, depth + 1);
            complete &= part.complete;
            names.extend(part.names.iter().cloned());
        }
        let set = GlyphSet { names: Arc::new(names), complete };
        self.done.insert(key, set.clone());
        set
    }

    /// The members written in `code`, with or without brackets.
    fn members(&mut self, code: &str, at: At, depth: usize) -> GlyphSet {
        let toks = tokenize(code);
        let mut names: Vec<String> = Vec::new();
        let mut complete = true;
        let mut i = 0usize;
        while let Some(t) = toks.get(i) {
            let mut taken = 1;
            let mut more: Vec<String> = Vec::new();
            match t.kind {
                Kind::Word => {
                    let mut found = Vec::new();
                    taken = member(code, &toks, i, self.known, &mut found).max(1);
                    complete &= !found.is_empty();
                    for mention in found {
                        match mention {
                            Mention::Name { name, .. } => more.push(name),
                            Mention::Range { first, last, .. } => match expand(&first, &last, &mut self.ranges) {
                                Expanded::Names(range) => more.extend(range),
                                Expanded::NoRange | Expanded::OverBudget => complete = false,
                            },
                        }
                    }
                }
                Kind::Class => {
                    let set = self.class(text(code, t).trim_start_matches('@'), at, depth);
                    complete &= set.complete;
                    if set.names.len() <= self.names {
                        more.extend(set.names.iter().cloned());
                    } else {
                        complete = false;
                    }
                }
                Kind::Token => match (self.token)(text(code, t)) {
                    Some(glyphs) => more = glyphs,
                    None => complete = false,
                },
                Kind::Str => complete = false,
                Kind::Punct(_) => {}
            }
            match self.names.checked_sub(more.len()) {
                Some(left) => {
                    self.names = left;
                    names.append(&mut more);
                }
                None => {
                    self.names = 0;
                    complete = false;
                }
            }
            i += taken;
        }
        GlyphSet { names: Arc::new(names), complete }
    }
}
