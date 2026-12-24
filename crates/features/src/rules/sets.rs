//! The glyphs behind the letters of a rule: a name, a class, a list with ranges, or a `$[…]` token.

use std::collections::HashMap;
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

/// A place in the assembled code: classes, prefixes, features; the entry's index; the byte.
type At = (u8, usize, usize);

struct Definition<'a> {
    at: At,
    /// The members, as written.
    body: &'a str,
    mark: bool,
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
            out.define(class.name.trim_start_matches('@'), Definition { at: (0, index, 0), body: &class.code, mark: false });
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
                out.define(&class.name, Definition { at: (group_order(*entry), entry.index, class.body.start), body, mark: class.mark });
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
