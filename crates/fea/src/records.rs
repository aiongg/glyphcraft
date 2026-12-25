//! The language systems that code gives a record in `GSUB` or `GPOS`, and those that have none left when
//! rules go from its text.
//!
//! fea-rs 1.0.0 makes the record of a script and language when a feature has a lookup of the table for them
//! (`compile/features.rs`). Text of a language without a record is shaped with that of the script's
//! default language, and of a script without one with that of the default script, so it would get features
//! that it does not get in the full font. A rule that does nothing keeps the record. (A font whose tables
//! are cut keeps it without one, see `cut.rs`.)
//!
//! What a file included in a block, or `# Automatic Code`, adds is not known here. A rule may then be
//! written that is not needed.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::Tag;
use crate::joins::Place;

/// The tables, as bits.
const SUBSTITUTES: u8 = 1;
const POSITIONS: u8 = 2;

/// Most `languagesystem` statements times feature blocks; with more nothing is worked out.
const MAX_SYSTEMS: usize = 1 << 22;

const DEFAULT_SCRIPT: Tag = Tag::new(b"DFLT");
const LATIN: Tag = Tag::new(b"latn");
const DEFAULT_LANGUAGE: Tag = Tag::new(b"dflt");

/// A script and a language.
type System = (Tag, Tag);

/// The rules of a feature block for one language system, up to its next `script` or `language`.
struct Section {
    block: usize,
    /// `None` before the first of these statements: the rules are for the systems the code lists.
    system: Option<System>,
    excludes_default: bool,
    /// Its first rule or lookup, where no lookup is open yet.
    first: Option<Place>,
    /// The tables its lookups are of, in the full font and in the smaller one.
    full: u8,
    kept: u8,
}

enum What {
    Rule {
        table: u8,
        kept: bool,
    },
    /// `lookup NAME;`, by the number of the block.
    Call(usize),
}

/// A rule or call, with the section and the lookup block it is in.
struct Part {
    what: What,
    section: Option<usize>,
    lookup: Option<usize>,
}

/// A record that would go.
pub(crate) struct Lost {
    /// The feature block that made it.
    pub(crate) block: usize,
    /// Where a rule that does nothing keeps it.
    pub(crate) place: Place,
    pub(crate) positioning: bool,
}

#[derive(Default)]
pub(crate) struct Records {
    declared: BTreeSet<System>,
    sections: Vec<Section>,
    parts: Vec<Part>,
    lookups: HashMap<String, usize>,
    /// The feature block being read, and the script in force in it.
    feature: Option<usize>,
    script: Option<Tag>,
}

impl Records {
    /// `languagesystem SCRIPT LANGUAGE;`
    pub(crate) fn declare(&mut self, script: &str, language: &str) {
        self.declared.extend(crate::dialect::tag(script).zip(crate::dialect::tag(language)));
    }

    /// A block outside every other begins; `feature` is its number when it is one with rules.
    pub(crate) fn begin(&mut self, feature: Option<usize>) {
        (self.feature, self.script) = (feature, None);
        self.section(None, false);
    }

    /// `script TAG;` or `language TAG …;`
    pub(crate) fn system(&mut self, tag: &str, is_script: bool, excludes_default: bool) {
        let Some(tag) = crate::dialect::tag(tag) else { return };
        if is_script {
            self.script = Some(tag);
            self.section(Some((tag, DEFAULT_LANGUAGE)), false);
        } else {
            self.section(Some((self.script.unwrap_or(DEFAULT_SCRIPT), tag)), excludes_default);
        }
    }

    fn section(&mut self, system: Option<System>, excludes_default: bool) {
        if let Some(block) = self.feature {
            self.sections.push(Section { block, system, excludes_default, first: None, full: 0, kept: 0 });
        }
    }

    /// A rule, a call or a lookup block begins at `place`.
    pub(crate) fn at(&mut self, place: Place) {
        if let Some(section) = self.sections.last_mut().filter(|_| self.feature.is_some()) {
            section.first.get_or_insert(place);
        }
    }

    fn part(&mut self, what: What, lookup: Option<usize>) {
        let section = self.feature.and_then(|_| self.sections.len().checked_sub(1));
        self.parts.push(Part { what, section, lookup });
    }

    /// A rule at `place`, in the lookup block `lookup` when it is in one.
    pub(crate) fn rule(&mut self, positioning: bool, place: Place, lookup: Option<usize>) {
        self.at(place);
        self.part(What::Rule { table: if positioning { POSITIONS } else { SUBSTITUTES }, kept: true }, lookup);
    }

    /// The last rule goes.
    pub(crate) fn leaves(&mut self) {
        if let Some(Part { what: What::Rule { kept, .. }, .. }) = self.parts.last_mut() {
            *kept = false;
        }
    }

    /// The lookup block `block` is called `name` from here on.
    pub(crate) fn define(&mut self, name: &str, block: usize) {
        self.lookups.insert(name.to_string(), block);
    }

    /// `lookup NAME;` at `place`.
    pub(crate) fn call(&mut self, name: &str, place: Place, lookup: Option<usize>) {
        if let Some(block) = self.lookups.get(name).copied() {
            self.at(place);
            self.part(What::Call(block), lookup);
        }
    }

    /// The records that go though text would then find another one, which has features. `gone` tells the
    /// blocks that go, and `remade` those that are written anew: such a block may lose a record's last rule
    /// then, so none is relied on to keep one, and none is chosen for it.
    pub(crate) fn lost(self, gone: impl Fn(usize) -> bool, remade: impl Fn(usize) -> bool) -> Vec<Lost> {
        let Self { mut declared, mut sections, parts, .. } = self;
        if declared.is_empty() {
            declared.insert((DEFAULT_SCRIPT, DEFAULT_LANGUAGE));
        }
        // What each lookup block is of; a call stands behind the block.
        let mut lookups: HashMap<usize, (u8, u8)> = HashMap::new();
        for Part { what, section, lookup } in parts {
            let (full, kept) = match what {
                What::Rule { table, kept } => (table, if kept { table } else { 0 }),
                What::Call(block) => lookups.get(&block).copied().unwrap_or_default(),
            };
            let kept = if lookup.is_some_and(&gone) { 0 } else { kept };
            if let Some(block) = lookup {
                let tables = lookups.entry(block).or_default();
                *tables = (tables.0 | full, tables.1 | kept);
            }
            if let Some(section) = section.and_then(|at| sections.get_mut(at)) {
                section.full |= full;
                section.kept |= if gone(section.block) { 0 } else { kept };
            }
        }

        let same = |a: &Section, b: &Section| a.block == b.block;
        if sections.chunk_by(same).count().saturating_mul(declared.len()) > MAX_SYSTEMS {
            return Vec::new();
        }
        let mut out = Vec::new();
        for table in [SUBSTITUTES, POSITIONS] {
            // `held` by what stays, and `any` by blocks written anew too.
            let (mut lost, mut held, mut any) = (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
            for feature in sections.chunk_by(same) {
                lost.extend(registered(&declared, feature, table, |s| s.full).into_keys());
                let kept = registered(&declared, feature, table, |s| s.kept);
                any.extend(kept.keys().copied());
                if !feature.first().is_some_and(|s| remade(s.block)) {
                    held.extend(kept.into_keys());
                }
            }
            let scripts: BTreeSet<Tag> = any.iter().map(|(script, _)| *script).collect();
            lost.retain(|&(script, language)| {
                let another = if scripts.contains(&script) {
                    language != DEFAULT_LANGUAGE && any.contains(&(script, DEFAULT_LANGUAGE))
                } else {
                    scripts.contains(&DEFAULT_SCRIPT) || scripts.contains(&LATIN)
                };
                another && !held.contains(&(script, language))
            });
            for feature in sections.chunk_by_mut(same) {
                if lost.is_empty() {
                    break;
                }
                if feature.first().is_some_and(|s| remade(s.block)) {
                    continue;
                }
                let mut keeps = false;
                for (system, from) in registered(&declared, feature, table, |s| s.full) {
                    let Some(section) = feature.get_mut(from).filter(|s| lost.contains(&system) && s.kept & table == 0) else { continue };
                    if let Some(place) = section.first {
                        section.kept |= table;
                        keeps = true;
                        out.push(Lost { block: section.block, place, positioning: table == POSITIONS });
                    }
                }
                if keeps {
                    for system in registered(&declared, feature, table, |s| s.kept).keys() {
                        lost.remove(system);
                    }
                }
            }
        }
        out
    }
}

/// The systems for which a feature block has a lookup of `table`, each with the section that has it, as
/// fea-rs's `ActiveFeature` gives lookups to systems. `tables` tells what a section has.
fn registered(declared: &BTreeSet<System>, sections: &[Section], table: u8, tables: impl Fn(&Section) -> u8) -> BTreeMap<System, usize> {
    let mut defaults: Option<usize> = None;
    // A script with rules of either table for its default language.
    let mut scripts: BTreeMap<Tag, Option<usize>> = BTreeMap::new();
    let mut systems: BTreeMap<System, Option<usize>> = BTreeMap::new();
    for (at, section) in sections.iter().enumerate() {
        let tables = tables(section);
        let here = (tables & table != 0).then_some(at);
        match section.system {
            None => defaults = defaults.or(here),
            Some((script, DEFAULT_LANGUAGE)) => {
                if tables != 0 {
                    let known = scripts.entry(script).or_default();
                    *known = known.or(here);
                }
            }
            Some(system) => {
                let of_script = scripts.get(&system.0).copied();
                let listed = declared.contains(&system) || of_script.is_some() && declared.contains(&(system.0, DEFAULT_LANGUAGE));
                let taken = defaults.filter(|_| listed).or(of_script.flatten()).filter(|_| !section.excludes_default);
                let known = systems.entry(system).or_insert(taken);
                *known = known.or(here);
            }
        }
    }
    for (script, own) in scripts {
        let system = (script, DEFAULT_LANGUAGE);
        systems.insert(system, own.or(defaults.filter(|_| declared.contains(&system))));
    }
    for system in declared {
        systems.entry(*system).or_insert(defaults);
    }
    systems.into_iter().filter_map(|(system, from)| Some((system, from?))).collect()
}
