//! The glyphs of each file when a font has more of them than one font file holds.
//!
//! Characters are divided, not glyphs: every block of characters is in one file, so every character is in exactly one. Planes 2
//! and 3 get a file each and the rest the first one, which is a complete font by itself. Where a plane doesn't fit, its next
//! block goes to another file. A file has the glyphs of its characters and what those need: the glyphs they are drawn with,
//! their alternates, and what the features make of them. Such a glyph can be in several files, without a character where its
//! character belongs to another file.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_features::EntryKind;
use glyphcraft_features::rules::sets::Sets;
use glyphcraft_features::rules::{Item, Rule, RuleKind, read_all};
use glyphcraft_features::tokens::{TokenValue, evaluate};
use glyphcraft_model::glyphdata::{GlyphData, block_of};
use glyphcraft_model::{Font, Glyph, Shape, Target, side_group};
use glyphcraft_spacing::kerning::{Direction, Position, facing};

use crate::export_params::{Elsewhere, rename_pairs, switched_on};
use crate::lost_kerning::shown;
use crate::order::NOTDEF;

/// Most files a font is split into.
pub const MAX_FILES: usize = 64;
/// Most replacements of the feature code that are followed, each letter of a class counted.
const MAX_REPLACEMENTS: usize = 4_000_000;
/// The glyph every first file gets when the font has none.
const SPACE: &str = "space";

/// A font's glyphs in several files.
#[derive(Clone, Debug, Default)]
pub struct Split {
    pub files: Vec<File>,
    /// How many rules of the features need glyphs that are in no file together.
    pub rules_apart: usize,
    /// The kerning pairs, and the contexts of contextual kerning, that do.
    pub pairs_apart: Vec<(String, String)>,
    place: HashMap<String, usize>,
    /// The places of the glyphs that only Export Glyphs of a parameter list exports.
    switched: HashSet<usize>,
}

#[derive(Clone, Debug, Default)]
pub struct File {
    /// Its place in the files that were asked for.
    pub chosen: Option<usize>,
    /// The places in the font of the exported glyphs it holds, in order.
    pub glyphs: Vec<usize>,
    /// How many glyphs the file has, with `.notdef`, and with the space the export adds to a first file without one.
    pub count: usize,
    /// In the order of their characters.
    pub blocks: Vec<Block>,
    /// How many characters it has of each script, by the glyph data's ids, the most first.
    pub scripts: Vec<(String, usize)>,
    /// What the family name gets behind it; empty for the first file.
    pub suffix: String,
}

#[derive(Clone, Debug, Default)]
pub struct Block {
    pub name: String,
    pub characters: usize,
    /// The other files that have room for it.
    pub fits: Vec<usize>,
}

impl Split {
    /// The file that has the character `code`.
    pub fn file_of(&self, code: u32) -> Option<usize> {
        self.place.get(&block_name(code)).copied()
    }

    /// The file whose font gives the glyph at `place` of `font` its characters: that of the first, or the first that has the
    /// glyph when it has none.
    fn home(&self, place: usize, glyph: &Glyph) -> Option<usize> {
        match glyph.unicodes.first() {
            Some(code) => self.file_of(*code),
            None => self.files.iter().position(|file| file.glyphs.binary_search(&place).is_ok()),
        }
    }

    /// The names of the glyphs of `font` that no file exports.
    pub fn never_exported<'f>(&self, font: &'f Font) -> HashSet<&'f str> {
        let hidden = font.glyphs.iter().enumerate().filter(|(at, glyph)| !glyph.export && !self.switched.contains(at));
        hidden.map(|(_, glyph)| glyph.name.as_str()).collect()
    }
}

/// The block of `code`. Characters outside all blocks count as one of their plane.
fn block_name(code: u32) -> String {
    block_of(code).map_or_else(|| format!("Plane {}", code >> 16), |block| block.name.to_string())
}

/// The files of one kind: the plane of the supplementary Chinese characters, else 0.
fn group_of(code: u32) -> u32 {
    match code >> 16 {
        plane @ 2..=3 => plane,
        _ => 0,
    }
}

/// What the glyphs of a font bring with them.
#[derive(Default)]
struct Needs {
    exported: Vec<bool>,
    notdef: Option<usize>,
    /// By glyph: those needed wherever it is.
    direct: Vec<Vec<usize>>,
    /// By glyph: the one that replaces it where the rule can apply.
    conditional: HashMap<usize, Vec<(usize, usize)>>,
    rules: Vec<Joint>,
    /// By glyph: the sets it is in. By set: the rules that need a glyph of it.
    sets_of: HashMap<usize, Vec<usize>>,
    rules_of: Vec<Vec<usize>>,
    /// The sets that could not be read: they stop no rule.
    unknown: BTreeSet<usize>,
    set_ids: HashMap<Vec<usize>, usize>,
}

/// A rule that needs a glyph of each of several sets.
struct Joint {
    sets: Vec<usize>,
    /// What it puts in when it has them.
    makes: Vec<usize>,
    /// The letters it replaces one by one.
    pairs: Vec<(usize, usize)>,
}

/// The glyphs of one file while it is put together.
struct Held {
    held: Vec<bool>,
    met: Vec<bool>,
    /// By rule: how many of its sets have no glyph here.
    missing: Vec<usize>,
    count: usize,
}

/// What one step added to a [`Held`], to take it back.
struct Added {
    glyphs: Vec<usize>,
    sets: Vec<usize>,
    count: usize,
}

fn flag(list: &[bool], at: usize) -> bool {
    list.get(at).copied().unwrap_or(false)
}

fn set(list: &mut [bool], at: usize, to: bool) {
    if let Some(one) = list.get_mut(at) {
        *one = to;
    }
}

impl Needs {
    fn of(font: &Font, data: &GlyphData, switched: &HashSet<usize>) -> Self {
        let count = font.glyphs.len();
        let mut out = Needs {
            exported: font.glyphs.iter().enumerate().map(|(at, glyph)| glyph.export || switched.contains(&at)).collect(),
            notdef: font.glyphs.position(NOTDEF),
            direct: vec![Vec::new(); count],
            ..Needs::default()
        };
        for (at, glyph) in font.glyphs.iter().enumerate() {
            let mut parts = BTreeSet::new();
            for shape in glyph.layers.iter().filter(|layer| !layer.is_backup_layer()).flat_map(|layer| &layer.shapes) {
                if let Shape::Component(part) = shape {
                    parts.extend(font.glyphs.position(&part.glyph));
                }
            }
            for part in parts {
                out.leads_to(at, part);
            }
            if flag(&out.exported, at) {
                out.named_for(font, at, &glyph.name);
            }
        }
        // Rename Glyphs swaps the drawings of two names, so one is no good without the other.
        let lists = font.masters.iter().map(|master| &master.params).chain(font.instances.iter().map(|instance| &instance.params));
        for (old, new) in std::iter::once(&font.info.params).chain(lists).flat_map(rename_pairs) {
            if let Some((old, new)) = font.glyphs.position(&old).zip(font.glyphs.position(&new)) {
                out.leads_to(old, new);
                out.leads_to(new, old);
            }
        }
        out.of_features(font, data);
        out
    }

    fn leads_to(&mut self, from: usize, to: usize) {
        if let Some(list) = self.direct.get_mut(from)
            && from != to
        {
            list.push(to);
        }
    }

    fn exported_at(&self, font: &Font, name: &str) -> Option<usize> {
        font.glyphs.position(name).filter(|at| flag(&self.exported, *at))
    }

    /// `a.alt` belongs to `a`, and `f_i` to `f` with `i`.
    fn named_for(&mut self, font: &Font, at: usize, name: &str) {
        let mut base = name;
        while let Some((shorter, _)) = base.rsplit_once('.').filter(|(shorter, _)| !shorter.is_empty()) {
            base = shorter;
            if let Some(from) = self.exported_at(font, base) {
                self.leads_to(from, at);
                return;
            }
        }
        if !base.contains('_') || base.starts_with('_') {
            return;
        }
        let parts: Option<Vec<usize>> = base.split('_').map(|part| self.exported_at(font, part)).collect();
        if let Some(parts) = parts {
            let sets = parts.into_iter().map(|part| self.set_id(vec![part], true)).collect();
            self.joint(Joint { sets, makes: vec![at], pairs: Vec::new() });
        }
    }

    fn set_id(&mut self, mut glyphs: Vec<usize>, whole: bool) -> usize {
        glyphs.sort_unstable();
        glyphs.dedup();
        let next = self.rules_of.len();
        if !whole {
            self.rules_of.push(Vec::new());
            self.unknown.insert(next);
            return next;
        }
        if let Some(id) = self.set_ids.get(&glyphs) {
            return *id;
        }
        self.rules_of.push(Vec::new());
        for glyph in &glyphs {
            self.sets_of.entry(*glyph).or_default().push(next);
        }
        self.set_ids.insert(glyphs, next);
        next
    }

    fn joint(&mut self, mut rule: Joint) {
        rule.sets.sort_unstable();
        rule.sets.dedup();
        let at = self.rules.len();
        for id in &rule.sets {
            if let Some(rules) = self.rules_of.get_mut(*id) {
                rules.push(at);
            }
        }
        for (from, to) in &rule.pairs {
            self.conditional.entry(*from).or_default().push((at, *to));
        }
        self.rules.push(rule);
    }

    fn of_features(&mut self, font: &Font, data: &GlyphData) {
        let features = &*font.features;
        let known = |name: &str| font.glyphs.position(name).is_some();
        let values = font.default_master().ok().and_then(|master| crate::token_values(font, data, &master.id).ok());
        let token = |text: &str| match evaluate(text, values.as_ref()?) {
            Ok(TokenValue::Glyphs(glyphs)) => Some(glyphs),
            _ => None,
        };
        let read = read_all(features);
        let mut sets = Sets::new(features, &read, &known, &token);
        let mut room = MAX_REPLACEMENTS;
        for (entry, rules) in &read {
            let group = if entry.kind == EntryKind::Prefix { &features.prefixes } else { &features.features };
            let Some(snippet) = group.get(entry.index).filter(|snippet| !snippet.disabled) else { continue };
            for rule in rules.rules.iter().filter(|rule| !rule.is_off()) {
                if self.of_rule(font, rule, &snippet.code, &mut sets, &mut room).is_none() {
                    return;
                }
            }
        }
    }

    /// `None` when there is no more room.
    fn of_rule(&mut self, font: &Font, rule: &Rule, code: &str, sets: &mut Sets<'_>, room: &mut usize) -> Option<()> {
        let kind = if rule.kind == RuleKind::Contextual { rule.change } else { Some(rule.kind) };
        let Some(kind @ (RuleKind::Single | RuleKind::Ligature | RuleKind::Multiple | RuleKind::Alternates)) = kind else { return Some(()) };
        let mut names = |items: &[Item]| items.iter().map(|item| sets.item(rule.entry, code, item)).collect::<Vec<_>>();
        let beside: Vec<_> = names(&rule.pattern.before).into_iter().chain(names(&rule.pattern.after)).collect();
        let (input, results) = (names(&rule.pattern.input), names(&rule.results));
        let mut take = |count: usize| -> Option<()> {
            *room = room.checked_sub(count)?;
            Some(())
        };
        let (mut makes, mut pairs) = (Vec::new(), Vec::new());
        let mut needed = beside;
        match (input.as_slice(), kind) {
            ([from], RuleKind::Single | RuleKind::Multiple | RuleKind::Alternates) => {
                for result in &results {
                    let each = if kind == RuleKind::Alternates { result.names.len() } else { 1 };
                    take(from.names.len().checked_mul(each)?)?;
                    for (at, name) in from.names.iter().enumerate() {
                        let Some(from) = self.exported_at(font, name) else { continue };
                        let whole = kind == RuleKind::Alternates;
                        let at = if result.names.len() == 1 { 0 } else { at };
                        let to = result.names.iter().enumerate().filter(|(i, _)| whole || *i == at);
                        pairs.extend(to.filter_map(|(_, to)| Some((from, self.exported_at(font, to)?))));
                    }
                }
            }
            _ => {
                let results = results.iter().flat_map(|result| result.names.iter());
                makes.extend(results.filter_map(|name| self.exported_at(font, name)));
                needed.extend(input);
            }
        }
        if makes.is_empty() && pairs.is_empty() {
            return Some(());
        }
        if needed.is_empty() {
            for (from, to) in pairs {
                self.leads_to(from, to);
            }
            return Some(());
        }
        let mut ids = Vec::with_capacity(needed.len());
        for letter in needed {
            take(letter.names.len())?;
            let glyphs: Vec<usize> = letter.names.iter().filter_map(|name| self.exported_at(font, name)).collect();
            ids.push(self.set_id(glyphs, letter.complete));
        }
        self.joint(Joint { sets: ids, makes, pairs });
        Some(())
    }

    fn empty(&self) -> Held {
        let met = (0..self.rules_of.len()).map(|id| self.unknown.contains(&id)).collect::<Vec<_>>();
        let missing = self.rules.iter().map(|rule| rule.sets.iter().filter(|id| !flag(&met, **id)).count()).collect();
        let mut out = Held { held: vec![false; self.exported.len()], met, missing, count: 1 };
        if let Some(notdef) = self.notdef {
            self.add(&mut out, &[notdef]);
        }
        out
    }

    /// Adds `glyphs` and all they need to `file`.
    fn add(&self, file: &mut Held, glyphs: &[usize]) -> Added {
        let mut added = Added { glyphs: Vec::new(), sets: Vec::new(), count: file.count };
        let mut open = glyphs.to_vec();
        while let Some(glyph) = open.pop() {
            if glyph >= file.held.len() || flag(&file.held, glyph) {
                continue;
            }
            set(&mut file.held, glyph, true);
            added.glyphs.push(glyph);
            // `.notdef` is counted from the start.
            if flag(&self.exported, glyph) && self.notdef != Some(glyph) {
                file.count = file.count.saturating_add(1);
            }
            open.extend(self.direct.get(glyph).into_iter().flatten());
            for (rule, to) in self.conditional.get(&glyph).into_iter().flatten() {
                if file.missing.get(*rule) == Some(&0) {
                    open.push(*to);
                }
            }
            for id in self.sets_of.get(&glyph).into_iter().flatten() {
                if flag(&file.met, *id) {
                    continue;
                }
                set(&mut file.met, *id, true);
                added.sets.push(*id);
                for at in self.rules_of.get(*id).into_iter().flatten() {
                    let Some((missing, rule)) = file.missing.get_mut(*at).zip(self.rules.get(*at)) else { continue };
                    *missing = missing.saturating_sub(1);
                    if *missing == 0 {
                        open.extend(&rule.makes);
                        open.extend(rule.pairs.iter().filter(|(from, _)| flag(&file.held, *from)).map(|(_, to)| *to));
                    }
                }
            }
        }
        added
    }

    fn take_back(&self, file: &mut Held, added: Added) {
        for glyph in added.glyphs {
            set(&mut file.held, glyph, false);
        }
        for id in added.sets {
            set(&mut file.met, id, false);
            for at in self.rules_of.get(id).into_iter().flatten() {
                if let Some(missing) = file.missing.get_mut(*at) {
                    *missing = missing.saturating_add(1);
                }
            }
        }
        file.count = added.count;
    }

    /// Adds `glyphs` with all they need when `limit` allows it.
    fn add_within(&self, file: &mut Held, glyphs: &[usize], limit: usize) -> bool {
        let added = self.add(file, glyphs);
        if file.count <= limit {
            return true;
        }
        self.take_back(file, added);
        false
    }
}

/// A block of the font's characters while the files are put together.
struct Chars {
    name: String,
    group: u32,
    codes: BTreeSet<u32>,
    glyphs: Vec<usize>,
}

/// How many glyphs a file with all exported glyphs of `font` has: with `.notdef`, and with the space it gets when there is none.
/// Those that Export Glyphs of a parameter list switches on are among them.
pub fn count(font: &Font) -> usize {
    count_with(font, &switched_on(font))
}

fn count_with(font: &Font, switched: &HashSet<usize>) -> usize {
    let exported = font.glyphs.iter().enumerate().filter(|(at, glyph)| (glyph.export || switched.contains(at)) && glyph.name != NOTDEF).count();
    exported.saturating_add(1).saturating_add(usize::from(lacks_space(font)))
}

/// Whether the font of `target` has at most `limit` glyphs, its Keep Glyphs and Remove Glyphs read. `false` when it can't be told.
pub fn fits(font: &Font, target: &Target, limit: usize) -> bool {
    let Ok(resolved) = crate::drawing::resolve(font, target) else { return false };
    let Ok((_, resolved)) = crate::export_params::exported_set(font, resolved, &crate::Options::default()) else { return false };
    let exported = resolved.glyphs.iter().filter(|glyph| glyph.export && glyph.name != NOTDEF).count();
    exported.saturating_add(1) <= limit
}

fn lacks_space(font: &Font) -> bool {
    font.glyph(SPACE).is_none() && !font.glyphs.iter().any(|glyph| glyph.unicodes.contains(&0x20))
}

/// The files of `font` when it has more than `limit` glyphs, else `None`. `wanted` names the blocks of each file as somebody
/// chose them; blocks it doesn't name go where they go by themselves. A file can be larger than `limit` only when its blocks
/// were chosen so, or when one block is.
pub fn split(font: &Font, data: &GlyphData, wanted: &[Vec<String>], limit: usize) -> Option<Split> {
    let switched = switched_on(font);
    if count_with(font, &switched) <= limit {
        return None;
    }
    let needs = Needs::of(font, data, &switched);
    let mut by_name: HashMap<String, usize> = HashMap::new();
    let mut blocks: Vec<Chars> = Vec::new();
    let mut coded: Vec<(u32, usize)> = Vec::new();
    for (at, glyph) in font.glyphs.iter().enumerate().filter(|(at, _)| flag(&needs.exported, *at)) {
        coded.extend(glyph.unicodes.iter().map(|code| (*code, at)));
    }
    coded.sort_unstable();
    for (code, glyph) in coded {
        let name = block_name(code);
        let at = *by_name.entry(name.clone()).or_insert_with(|| {
            blocks.push(Chars { name, group: group_of(code), codes: BTreeSet::new(), glyphs: Vec::new() });
            blocks.len().saturating_sub(1)
        });
        if let Some(block) = blocks.get_mut(at) {
            block.codes.insert(code);
            block.glyphs.push(glyph);
        }
    }

    let spaceless = lacks_space(font);
    let new_file = |place: usize| {
        let mut file = needs.empty();
        file.count = file.count.saturating_add(usize::from(place == 0 && spaceless));
        file
    };
    let wanted = wanted.get(..MAX_FILES).unwrap_or(wanted);
    let mut files: Vec<(Held, BTreeSet<u32>, Option<usize>)> = (0..wanted.len()).map(|at| (new_file(at), BTreeSet::new(), Some(at))).collect();
    let mut place: HashMap<String, usize> = HashMap::new();
    for (at, names) in wanted.iter().enumerate() {
        for name in names {
            let Some(block) = by_name.get(name).and_then(|i| blocks.get(*i)).filter(|block| !place.contains_key(&block.name)) else { continue };
            let Some((file, groups, _)) = files.get_mut(at) else { continue };
            needs.add(file, &block.glyphs);
            groups.insert(block.group);
            place.insert(block.name.clone(), at);
        }
    }
    // Planes 2 and 3 come after the rest, whose last planes have the highest numbers.
    let mut open: Vec<&Chars> = blocks.iter().filter(|block| !place.contains_key(&block.name)).collect();
    open.sort_by_key(|block| block.group);
    for block in open {
        let found = files.iter_mut().position(|(file, groups, _)| groups.contains(&block.group) && needs.add_within(file, &block.glyphs, limit));
        let at = match found {
            Some(at) => at,
            None => {
                if files.len() < MAX_FILES {
                    files.push((new_file(files.len()), BTreeSet::new(), None));
                }
                let at = files.len().saturating_sub(1);
                let (file, groups, _) = files.get_mut(at)?;
                needs.add(file, &block.glyphs);
                groups.insert(block.group);
                at
            }
        };
        place.insert(block.name.clone(), at);
    }
    // Glyphs without a character that nothing asks for, such as ligatures of letters in different files.
    for glyph in (0..needs.exported.len()).filter(|at| flag(&needs.exported, *at)) {
        if files.iter().any(|(file, ..)| flag(&file.held, glyph)) {
            continue;
        }
        if !files.iter_mut().any(|(file, ..)| needs.add_within(file, &[glyph], limit)) {
            if files.len() < MAX_FILES {
                files.push((new_file(files.len()), BTreeSet::new(), None));
            }
            let (file, ..) = files.last_mut()?;
            needs.add(file, &[glyph]);
        }
    }

    // A file that was asked for and got nothing is not written.
    let used: Vec<bool> = files
        .iter()
        .enumerate()
        .map(|(at, (file, ..))| {
            let glyphs = file.held.iter().enumerate().filter(|(glyph, held)| **held && flag(&needs.exported, *glyph) && needs.notdef != Some(*glyph));
            glyphs.count() > 0 || place.values().any(|own| *own == at)
        })
        .collect();
    let moved: Vec<usize> = (0..files.len()).map(|at| used.iter().take(at).filter(|used| **used).count()).collect();
    place.values_mut().for_each(|at| *at = moved.get(*at).copied().unwrap_or_default());
    let mut files: Vec<(Held, Option<usize>)> =
        files.into_iter().zip(&used).filter(|(_, used)| **used).map(|((file, _, chosen), _)| (file, chosen)).collect();

    let rules_apart = (0..needs.rules.len())
        .filter(|at| {
            let possible = needs.rules.get(*at).is_some_and(|rule| rule.sets.iter().all(|id| needs.can_be_met(*id)));
            possible && !files.iter().any(|(file, _)| file.missing.get(*at) == Some(&0))
        })
        .count();
    let pairs_apart = pairs_apart(font, &needs.exported, &files.iter().map(|(file, _)| &file.held).collect::<Vec<_>>());

    let mut out = Split { rules_apart, pairs_apart, place, switched, ..Split::default() };
    let mut taken = HashSet::new();
    for at in 0..files.len() {
        let own: Vec<&Chars> = blocks.iter().filter(|block| out.place.get(&block.name) == Some(&at)).collect();
        let suffix = if at == 0 { String::new() } else { suffix(&own, at, &mut taken) };
        let mut scripts: BTreeMap<&str, usize> = BTreeMap::new();
        // Characters for private use and those Unicode doesn't have are in no script.
        let known = own.iter().flat_map(|block| &block.codes).filter(|code| data.is_assigned(**code) && !is_private(**code));
        for script in known.filter_map(|code| data.script_for_code_point(*code)) {
            let count = scripts.entry(script).or_default();
            *count = count.saturating_add(1);
        }
        let mut scripts: Vec<(String, usize)> = scripts.into_iter().map(|(script, count)| (script.to_string(), count)).collect();
        scripts.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
        let blocks = own.iter().map(|block| Block { name: block.name.clone(), characters: block.codes.len(), fits: Vec::new() }).collect();
        let Some((file, chosen)) = files.get(at) else { continue };
        let glyphs = (0..file.held.len()).filter(|glyph| flag(&file.held, *glyph) && flag(&needs.exported, *glyph)).collect();
        out.files.push(File { chosen: *chosen, glyphs, count: file.count, blocks, scripts, suffix });
    }
    for (at, (target, _)) in files.iter_mut().enumerate() {
        for block in &blocks {
            let Some(own) = out.place.get(&block.name).copied().filter(|own| *own != at) else { continue };
            let added = needs.add(target, &block.glyphs);
            let fits = target.count <= limit;
            needs.take_back(target, added);
            let listed = out.files.get_mut(own).and_then(|file| file.blocks.iter_mut().find(|listed| listed.name == block.name));
            if let Some(listed) = listed.filter(|_| fits) {
                listed.fits.push(at);
            }
        }
    }
    Some(out)
}

impl Needs {
    /// Whether an exported glyph is in the set `id`.
    fn can_be_met(&self, id: usize) -> bool {
        self.unknown.contains(&id) || self.set_ids.get(&Vec::new()) != Some(&id)
    }
}

fn is_private(code: u32) -> bool {
    matches!(code, 0xE000..=0xF8FF | 0xF_0000..)
}

/// What the family name of file `at` gets: `Ext B` by the first extension of the Chinese characters in it, else the name of its
/// largest block.
fn suffix(blocks: &[&Chars], at: usize, taken: &mut HashSet<String>) -> String {
    let extension = blocks.iter().find_map(|block| block.name.strip_prefix("CJK Unified Ideographs Extension "));
    let largest = blocks.iter().max_by_key(|block| block.codes.len());
    let base = match (extension, largest) {
        (Some(letter), _) => format!("Ext {letter}"),
        (None, Some(block)) => block.name.clone(),
        (None, None) => at.saturating_add(1).to_string(),
    };
    let mut name = base.clone();
    let mut next = 2usize;
    while !taken.insert(name.clone()) {
        name = format!("{base} {next}");
        next = next.saturating_add(1);
    }
    name
}

/// The files that hold something, as bits.
fn files_with(held: &[&Vec<bool>], glyph: usize) -> u64 {
    held.iter().take(MAX_FILES).enumerate().filter(|(_, held)| flag(held, glyph)).fold(0, |bits, (at, _)| bits | 1 << at)
}

/// The kerning pairs of `font` that have both sides in the files, but in none of them together, and the contexts of which the
/// same is true, each under its first glyph.
fn pairs_apart(font: &Font, exported: &[bool], held: &[&Vec<bool>]) -> Vec<(String, String)> {
    let mut out: BTreeSet<(String, String)> = BTreeSet::new();
    let of_glyph = |name: &str| font.glyphs.position(name).filter(|at| flag(exported, *at)).map_or(0, |at| files_with(held, at));
    for direction in Direction::ALL {
        let table = direction.table(&font.kerning);
        if table.is_empty() {
            continue;
        }
        let groups = |position: Position| {
            let mut out: HashMap<&str, u64> = HashMap::new();
            for (at, glyph) in font.glyphs.iter().enumerate().filter(|(at, _)| flag(exported, *at)) {
                if let Some(group) = facing(direction, position).of(&glyph.kern_groups) {
                    *out.entry(group).or_default() |= files_with(held, at);
                }
            }
            out
        };
        let (firsts, seconds) = (groups(Position::First), groups(Position::Second));
        let side = |side: &str, groups: &HashMap<&str, u64>| {
            side_group(side).map_or_else(|| of_glyph(side), |group| groups.get(group).copied().unwrap_or(0))
        };
        for pairs in table.0.iter().flat_map(|master| &master.firsts) {
            let first = side(&pairs.first, &firsts);
            for (second, _) in &pairs.seconds {
                let second_files = side(second, &seconds);
                if first != 0 && second_files != 0 && first & second_files == 0 {
                    let first = shown(&pairs.first);
                    out.insert((first.clone(), format!("{first} {}", shown(second))));
                }
            }
        }
    }
    for (_, pattern) in font.kerning.applied_contexts() {
        let files: Vec<u64> = pattern.glyphs().map(of_glyph).collect();
        if files.iter().all(|files| *files != 0) && files.iter().fold(u64::MAX, |all, files| all & files) == 0 {
            out.insert((pattern.glyphs().next().unwrap_or_default().to_string(), pattern.to_string()));
        }
    }
    out.into_iter().collect()
}

/// The font of file `at` of `split`, its names as they were. The glyphs of the other files stay in it by name, without drawings
/// and not exported, so that the feature code can name them.
pub fn font_of(font: &Font, split: &Split, at: usize) -> Font {
    let mut out = font.clone();
    let Some(file) = split.files.get(at) else { return out };
    let mut own = file.glyphs.iter().copied().peekable();
    let mut glyphs = Vec::with_capacity(font.glyphs.len());
    for (place, glyph) in font.glyphs.iter().enumerate() {
        let here = own.next_if_eq(&place).is_some();
        let switched = split.switched.contains(&place);
        let home = here && split.home(place, glyph) == Some(at);
        if (!glyph.export && !switched) || (home && glyph.unicodes.iter().all(|code| split.file_of(*code) == Some(at))) {
            glyphs.push(glyph.clone());
        } else if here || switched {
            let mut glyph = (**glyph).clone();
            glyph.unicodes.retain(|code| here && split.file_of(*code) == Some(at));
            if !home {
                if here { Elsewhere::Characters } else { Elsewhere::Whole }.note(&mut glyph);
            }
            glyphs.push(Arc::new(glyph));
        } else {
            let mut name_only = Glyph {
                name: glyph.name.clone(),
                unicodes: Vec::new(),
                export: false,
                kern_groups: Default::default(),
                info: Default::default(),
                layers: font.masters.iter().map(|master| glyphcraft_model::Layer::new(master.id.to_string(), 0.0)).collect(),
                file_name: None,
                extra: Default::default(),
            };
            if let Some(production) = &glyph.info.production {
                name_only.info.production = Some(production.clone());
            }
            Elsewhere::Whole.note(&mut name_only);
            glyphs.push(Arc::new(name_only));
        }
    }
    out.glyphs = glyphcraft_model::GlyphTable::from_glyphs(glyphs);
    without_lost_kerning(&mut out, font, split);
    out
}

/// Takes the pairs out of `out`, one file of `split`, whose glyphs are in other files.
fn without_lost_kerning(out: &mut Font, font: &Font, split: &Split) {
    if out.kerning.is_empty() {
        return;
    }
    let mut kerning = (*out.kerning).clone();
    let is_here = |glyph: &Glyph| Elsewhere::of(glyph) != Some(Elsewhere::Whole);
    let gone = |name: &str| out.glyph(name).is_some_and(|glyph| !is_here(glyph));
    for direction in Direction::ALL {
        let groups = |of: &Font, position: Position| -> HashSet<String> {
            let side = facing(direction, position);
            let exported = of.glyphs.iter().enumerate().filter(|(at, glyph)| (glyph.export || split.switched.contains(at)) && is_here(glyph));
            exported.filter_map(|(_, glyph)| side.of(&glyph.kern_groups)).map(str::to_string).collect()
        };
        let lost = |position: Position| -> HashSet<String> {
            let left = groups(out, position);
            groups(font, position).into_iter().filter(|group| !left.contains(group)).collect()
        };
        let (firsts, seconds) = (lost(Position::First), lost(Position::Second));
        let is_lost = |side: &str, groups: &HashSet<String>| side_group(side).map_or_else(|| gone(side), |group| groups.contains(group));
        let table = match direction {
            Direction::Ltr => &mut kerning.ltr,
            Direction::Rtl => &mut kerning.rtl,
            Direction::Vertical => &mut kerning.vertical,
        };
        for master in &mut table.0 {
            master.firsts.retain_mut(|pairs| {
                if is_lost(&pairs.first, &firsts) {
                    return false;
                }
                pairs.seconds.retain(|(second, _)| !is_lost(second, &seconds));
                !pairs.seconds.is_empty()
            });
        }
    }
    kerning.context.retain(|context| glyphcraft_model::KernPattern::parse(&context.context).is_none_or(|pattern| !pattern.glyphs().any(gone)));
    out.kerning = Arc::new(kerning);
}

#[cfg(test)]
#[path = "split_tests.rs"]
mod split_tests;
