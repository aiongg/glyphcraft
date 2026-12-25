//! The styles of one style-linked family: a regular, its bold and its italics share name ID 1, which an
//! export builds from each style's name, checkboxes and Link Style ([`style_family`]).
//!
//! When a style gets another name, the styles that an export puts into one family stay in one
//! ([`StyleLinks::follow`]). What counts is what the export reads, before and after, not what a field says:
//! a Link Style `Regular` is none to it, and a style without one is linked by its name.
//!
//! - The family is called after its regular. A new name of the regular is the family's new name; where
//!   another regular of the old name stays, the family stays with that one.
//! - A renamed bold or italic stays in its family. One that is in a family alone takes the family its new
//!   name gives.
//! - What the edit itself says about a style (Bold, Italic, Link Style) stands.
//! - A stated style-linked family goes with a new family name when it is the one that Link Style or the name says, or
//!   the one of a style that goes along.
//! - A merge that takes everything gives the styles as the other font has them ([`StyleLinks::follow_merge`]).
//! - A family name that is empty or the one of a new font is never stored as a stated family. Where Link
//!   Style is not enough then, the style leaves the family, with a warning.
//! - A style is written only where the export would read another family, in the field that needs the least
//!   ([`linked_to`]).
//!
//! A removed style leaves no Link Style to it behind ([`StyleLinks::release`]). There a Link Style stands for
//! the static styles of the linked style's own family that have the name, else for those of other families,
//! else for those that have it but for letter case.
//!
//! A copy of a linked style is a style of its own ([`unlink_copy`], [`own_families`]).

use std::collections::BTreeMap;
use std::sync::Arc;

use glyphcraft_compile::info::{DEFAULT_LANGUAGES, StyleFamily, linked_family, names_only, style_family};
use glyphcraft_fontinfo::made_names::follow_style_names;
use glyphcraft_fontinfo::target::instance_name;
use glyphcraft_fontinfo::warnings::family_of;
use glyphcraft_model::master_lists::{FAMILY_NAMES, default_text};
use glyphcraft_model::plist::{Str, Value as PlistValue};
use glyphcraft_model::{Family, Font, Instance, PropertyValue, SourceFormat, is_ufo_family, stated_name};
use serde_json::{Value, json};

use super::instances::is_static;
use super::made_names;

/// The Link Style of a style whose base's name says nothing else. An export reads it as none.
const REGULAR: &str = "Regular";
/// The field of an export entry that states its style-linked family, over its Link Style.
const FAMILY_FIELD: &str = "styleMapFamilyNames";
/// The parameter of the same meaning.
const FAMILY_PARAM: &str = "styleMapFamilyName";
/// The family name of a new font, and of a project without a font.
const PLACEHOLDER: &str = "Untitled";

/// The styles of a font as they are before an edit.
pub(super) struct StyleLinks {
    before: Font,
    /// The places in `before` of the entries the edit adds.
    added: Vec<usize>,
}

fn name_of(inst: &Instance) -> String {
    instance_name(inst).trim().to_string()
}

fn families(font: &Font) -> Vec<Option<StyleFamily>> {
    (0..font.instances.len()).map(|i| style_family(font, i)).collect()
}

fn at(list: &[Option<StyleFamily>], i: usize) -> Option<&StyleFamily> {
    list.get(i).and_then(Option::as_ref)
}

/// Whether the entry has a style-linked family of its own field or parameter.
fn states_family(inst: &Instance) -> bool {
    inst.properties.get(FAMILY_FIELD).is_some() || inst.params.get(FAMILY_PARAM).is_some()
}

/// The style-linked family of the Link Style of `inst`, or of its name when it has none.
fn family_by_link(inst: &Instance, now: &StyleFamily) -> String {
    match inst.link_style.as_deref() {
        None => now.by_name.clone(),
        Some(REGULAR) => now.family.clone(),
        Some(link) => linked_family(&now.family, link),
    }
}

/// Whether the style-linked family `inst` states is the one of its Link Style or its name: it then goes where
/// these go.
fn states_linked_family(inst: &Instance, now: &StyleFamily) -> bool {
    states_family(inst) && now.linked == family_by_link(inst, now)
}

fn is_called_bold(name: &str) -> bool {
    name.split_whitespace().any(|word| word == "Bold")
}

/// Makes `copy`, a new copy of a style, a style of its own when a field links the original to another one, by Link
/// Style or a stated style-linked family: that family would have two bolds else.
pub(super) fn unlink_copy(copy: &mut Instance) {
    if !is_static(copy) || (copy.link_style.is_none() && !states_family(copy)) {
        return;
    }
    copy.link_style = None;
    clear_family(copy);
    copy.is_bold &= is_called_bold(&name_of(copy));
}

/// Gives each new copy at `copies` a style-linked family of its own where the font or its master states the one that the
/// original's Link Style or name gives. `before` has the originals in the places of the copies.
pub(super) fn own_families(before: &Font, font: &mut Font, copies: &[usize]) {
    let (old, mut read) = (names_only(before), names_only(font));
    for &i in copies {
        let (Some(original), Some(copy)) = (old.instances.get(i), font.instances.get(i)) else { continue };
        let (Some(was), Some(now)) = (style_family(&old, i), style_family(&read, i)) else { continue };
        if now.linked == now.by_name || now.linked != family_by_link(original, &was) || is_unnamed(&now.family) {
            continue;
        }
        let (mut by_field, mut by_param) = (copy.clone(), copy.clone());
        by_field.properties.set(FAMILY_FIELD, &now.by_name, true);
        by_param.params.set(FAMILY_PARAM, PlistValue::String(Str::new(&now.by_name)));
        for new in [by_field, by_param] {
            if let Some(place) = Arc::make_mut(&mut read.instances).get_mut(i) {
                (place.properties, place.params) = (new.properties.clone(), new.params.clone());
            }
            if style_family(&read, i).is_some_and(|f| f.linked == now.by_name)
                && let Some(copy) = Arc::make_mut(&mut font.instances).get_mut(i)
            {
                *copy = new;
                break;
            }
        }
    }
}

/// Takes the stated style-linked family out; its texts for single languages stay.
fn clear_family(inst: &mut Instance) {
    let empty = match inst.properties.0.iter_mut().find(|p| p.key == FAMILY_FIELD).map(|p| &mut p.value) {
        Some(PropertyValue::Localized(values)) => {
            values.retain(|l| !DEFAULT_LANGUAGES.contains(&l.language.as_str()));
            values.is_empty()
        }
        Some(PropertyValue::Single(_)) => true,
        None => false,
    };
    if empty {
        inst.properties.remove(FAMILY_FIELD);
    }
    inst.params.0.retain(|p| p.disabled || p.name != FAMILY_PARAM);
}

/// Whether the font has no family name of its own yet.
fn is_unnamed(family: &str) -> bool {
    matches!(family.trim(), "" | PLACEHOLDER)
}

/// The entry `i` of `read` ([`names_only`]) with the smallest change after which an export reads the
/// style-linked family `to`: a Link Style, else the family itself. `read` holds the result afterwards.
/// `false` where nothing does it: the entry as it is, or without a family name with a Link Style alone.
fn linked_to(read: &mut Font, i: usize, to: &str) -> Option<(Instance, bool)> {
    let entry = read.instances.get(i)?.clone();
    let now = style_family(read, i)?;
    let ufo = is_ufo_family(read.source.format);
    let along = states_linked_family(&entry, &now);
    let unnamed = is_unnamed(&now.family);
    let words = if to == now.family { Some("") } else { to.strip_prefix(now.family.as_str()).and_then(|rest| rest.strip_prefix(' ')) };
    let link = words.map(|w| if w.is_empty() { REGULAR } else { w });
    let with_link = |of: &Instance, link: &str| Instance { link_style: Some(link.to_string()), ..of.clone() };

    let mut plain = entry.clone();
    if along || unnamed {
        clear_family(&mut plain);
    }
    let mut tries = vec![plain.clone()];
    tries.extend(link.map(|link| with_link(&plain, link)));
    if ufo && words == Some("") {
        // The family alone.
        tries.push(with_link(&plain, ""));
    }
    if !unnamed {
        // No Link Style says it: in a `.glyphs` source, that a style is the bold of Regular when its name has
        // more words than Bold.
        let mut stated = match link {
            Some(link) if along || !states_family(&entry) => with_link(&entry, link),
            _ => entry.clone(),
        };
        if ufo || entry.params.get(FAMILY_PARAM).is_some() {
            let mut by_param = stated.clone();
            by_param.params.set(FAMILY_PARAM, PlistValue::String(Str::new(to)));
            tries.push(by_param);
        }
        stated.properties.set(FAMILY_FIELD, to, true);
        tries.push(stated);
    }

    let mut put = |inst: &Instance| {
        if let Some(place) = Arc::make_mut(&mut read.instances).get_mut(i) {
            place.clone_from(inst);
        }
        style_family(read, i).is_some_and(|f| f.linked == to)
    };
    for inst in tries {
        if put(&inst) {
            return Some((inst, true));
        }
    }
    let last = match link {
        Some(link) if unnamed => with_link(&plain, link),
        _ => entry,
    };
    put(&last);
    Some((last, false))
}

/// Links each entry of `changes` to the style-linked family beside it. Returns a warning for each that could
/// not be.
fn write(font: &mut Font, read: &mut Font, changes: BTreeMap<usize, String>) -> Vec<String> {
    let mut warnings = Vec::new();
    for (i, to) in changes {
        let Some((found, kept)) = linked_to(read, i, &to) else { continue };
        if !kept {
            let why = if style_family(read, i).is_some_and(|f| is_unnamed(&f.family)) {
                "Link Style cannot say it for this name, and the font has no family name yet"
            } else {
                "another setting states its family"
            };
            warnings.push(format!("`{}` no longer exports in one style-linked family with the instances it was linked to: {why}", name_of(&found)));
        }
        if let Some(inst) = Arc::make_mut(&mut font.instances).get_mut(i) {
            inst.link_style = found.link_style;
            inst.properties = found.properties;
            inst.params = found.params;
        }
    }
    warnings
}

/// `out`, the answer of a command, with `warnings` added when there are any.
pub(super) fn with_warnings(mut out: Value, warnings: Vec<String>) -> Value {
    if !warnings.is_empty()
        && let Some(answer) = out.as_object_mut()
        && let Some(list) = answer.entry("warnings").or_insert_with(|| json!([])).as_array_mut()
    {
        list.extend(warnings.into_iter().map(Value::from));
    }
    out
}

/// A `.glyphs` file of version 4 holds the font's family name as the text of `familyNames` for all languages, and an instance's
/// name as that of its `styleNames`. So an edit that gives one another such text there names the family or the instance, unless it
/// gives it another name as well. `before` has the instances at the places they have in `font`.
fn follow_name_properties(before: &Font, font: &mut Font) {
    let is_glyphs = matches!(font.source.format, SourceFormat::Glyphs | SourceFormat::GlyphsPackage);
    if !is_glyphs || font.source.glyphs_version.is_none_or(|version| version < 4) {
        return;
    }
    let stated = |font: &Font| font.info.properties.get(FAMILY_NAMES).and_then(default_text).map(|name| stated_name(name).to_string());
    if let Some(name) =
        stated(font).filter(|name| !name.is_empty() && font.family_name == before.family_name && Some(name) != stated(before).as_ref())
    {
        font.family_name = name;
    }
    if before.instances.len() != font.instances.len() {
        return;
    }
    fn style(i: &Instance) -> Option<&str> {
        i.properties.get("styleNames").and_then(default_text)
    }
    for at in 0..font.instances.len() {
        let (Some(old), Some(now)) = (before.instances.get(at), font.instances.get(at)) else { continue };
        let name = style(now).filter(|name| now.name == old.name && Some(*name) != style(old)).map(str::to_string);
        // A name under the key of the older versions, which the file has all the same, is the old one.
        let kept = (name.is_some() || now.name != old.name) && now.extra.get(Family::Glyphs, "name").is_some();
        if (name.is_some() || kept)
            && let Some(entry) = Arc::make_mut(&mut font.instances).get_mut(at)
        {
            entry.extra.remove(Family::Glyphs, "name");
            if let Some(name) = name {
                entry.name = name;
            }
        }
    }
}

/// Whether the field or parameter `key` names a style or its family in an export, over the entry's name and
/// the font's family name.
pub(super) fn is_name(key: &str) -> bool {
    matches!(key, "styleNames" | "familyNames" | "familyName")
}

impl StyleLinks {
    pub(super) fn of(font: &Font) -> Self {
        StyleLinks { before: names_only(font), added: Vec::new() }
    }

    /// The styles as they were, at the places of the list `now` has after the edit: `from` gives for each entry the
    /// one it was, none for one that was added. An added one had no family.
    pub(super) fn in_order(mut self, from: &[Option<usize>], now: &Font) -> Self {
        let old = std::mem::take(&mut self.before.instances);
        let as_it_was = |(from, new): (&Option<usize>, &Instance)| from.and_then(|i| old.get(i)).unwrap_or(new).clone();
        self.before.instances = Arc::new(from.iter().zip(names_only(now).instances.iter()).map(as_it_was).collect());
        self.added = from.iter().enumerate().filter(|(_, from)| from.is_none()).map(|(i, _)| i).collect();
        self
    }

    /// The families the styles had, under the family name of `now`, the edited font: each style-linked family with the
    /// styles it had, those included that state it.
    fn under_the_name_of(&self, now: &Font) -> Vec<Option<StyleFamily>> {
        let had = families(&self.before);
        let mut out = had.clone();
        if now.family_name != self.before.family_name || now.info != self.before.info {
            let named = Font { family_name: now.family_name.clone(), info: now.info.clone(), ..self.before.clone() };
            out = families(&named);
            // The new name of each style-linked family, by the ones it had, as the styles give it that do not merely state it.
            let mut renamed: BTreeMap<(&str, &str), String> = BTreeMap::new();
            let mut stating: Vec<usize> = Vec::new();
            for (i, inst) in self.before.instances.iter().enumerate() {
                let (Some(old), Some(Some(new))) = (at(&had, i), out.get_mut(i)) else { continue };
                if states_family(inst) && !states_linked_family(inst, old) {
                    stating.push(i);
                    continue;
                }
                if states_family(inst) {
                    new.linked = family_by_link(inst, new);
                }
                renamed.entry((old.family.as_str(), old.linked.as_str())).or_insert_with(|| new.linked.clone());
            }
            for i in stating {
                if let (Some(old), Some(Some(new))) = (at(&had, i), out.get_mut(i))
                    && old.family != new.family
                    && let Some(linked) = renamed.get(&(old.family.as_str(), old.linked.as_str()))
                {
                    new.linked.clone_from(linked);
                }
            }
        }
        for &i in &self.added {
            if let Some(place) = out.get_mut(i) {
                *place = None;
            }
        }
        out
    }

    /// After an edit that left the entries where they were (or [`Self::in_order`]): the styles of each
    /// style-linked family are one family again, under the new name of its regular or of the font. `said` are the
    /// entries whose Link Style the edit gave, the same one or another. Returns a warning for each style that
    /// could not stay in its family.
    #[must_use]
    pub(super) fn follow(&self, font: &mut Font, said: &[usize]) -> Vec<String> {
        self.follow_merge(font, said, None)
    }

    /// [`Self::follow`] after a merge. `all_of` is the other font when everything of it was taken: where the
    /// styles have the families they have there, each stays as it came.
    ///
    /// The stated names that are made from a style name or the family name go with a new one ([`made_names::follow`]), but
    /// not where everything of the other font was taken.
    #[must_use]
    pub(super) fn follow_merge(&self, font: &mut Font, said: &[usize], all_of: Option<&Font>) -> Vec<String> {
        follow_name_properties(&self.before, font);
        if all_of.is_none() {
            follow_style_names(&self.before, font);
        }
        let mut warnings = self.link(font, said, all_of);
        if all_of.is_none() {
            warnings.extend(made_names::follow(&self.before, font));
        }
        warnings
    }

    /// Keeps the styles of each style-linked family in one, for [`Self::follow_merge`].
    fn link(&self, font: &mut Font, said: &[usize], all_of: Option<&Font>) -> Vec<String> {
        let mut read = names_only(font);
        let same = read.instances == self.before.instances && read.info == self.before.info && read.family_name == self.before.family_name;
        if same || read.instances.len() != self.before.instances.len() {
            return Vec::new();
        }
        let now = families(&read);
        if let Some(other) = all_of {
            let mut there = names_only(other);
            there.source.format = read.source.format;
            if families(&there) == now {
                return Vec::new();
            }
        }
        let was = self.under_the_name_of(&read);
        let stated = |inst: &Instance| {
            let family = (inst.properties.get(FAMILY_FIELD).cloned(), inst.params.get(FAMILY_PARAM).cloned());
            (inst.is_bold, inst.is_italic, inst.link_style.clone(), family)
        };
        let mut changes: BTreeMap<usize, String> = BTreeMap::new();
        // The entries the edit placed itself, or moved to another family.
        let mut placed: Vec<bool> = Vec::with_capacity(was.len());
        for (i, (old, new)) in self.before.instances.iter().zip(read.instances.iter()).enumerate() {
            let given = said.contains(&i) || stated(old) != stated(new);
            let (Some(was), Some(now)) = (at(&was, i), at(&now, i)) else {
                placed.push(true);
                continue;
            };
            placed.push(given || was.family != now.family);
            if given || !states_family(old) {
                continue;
            }
            if was.family == now.family {
                if was.linked != now.linked {
                    changes.insert(i, was.linked.clone());
                }
            } else if states_linked_family(old, was) {
                changes.insert(i, family_by_link(new, now));
            }
        }
        let is_placed = |i: usize| placed.get(i).copied().unwrap_or(true);

        let mut groups: BTreeMap<(&str, &str), Vec<usize>> = BTreeMap::new();
        for (i, place) in was.iter().enumerate() {
            if let Some(place) = place {
                groups.entry((place.family.as_str(), place.linked.as_str())).or_default().push(i);
            }
        }
        for ((family, linked), members) in groups {
            // The styles the family is called after: its regulars, else a style of that very name.
            let called = |regular: bool| -> Vec<usize> {
                let is = |f: &StyleFamily| f.as_regular == linked && (f.regular || !regular);
                members.iter().copied().filter(|i| at(&was, *i).is_some_and(is)).collect()
            };
            let mut bases = called(true);
            if bases.is_empty() {
                bases = called(false);
            }
            let renamed = |i: &usize| at(&now, *i).is_some_and(|f| f.family == family && f.as_regular != linked);
            let moved = !bases.is_empty() && bases.iter().all(renamed);
            let to = match bases.first().filter(|_| moved) {
                Some(&base) => at(&now, base).map(|f| if is_placed(base) { f.linked.clone() } else { f.by_name.clone() }),
                None if bases.is_empty() && members.len() < 2 => None,
                None => Some(linked.to_string()),
            };
            let Some(to) = to else { continue };
            for i in members {
                let stays = is_placed(i) || (!moved && bases.contains(&i));
                if !stays && at(&now, i).is_some_and(|f| f.linked != to) {
                    changes.insert(i, to.clone());
                }
            }
        }
        write(font, &mut read, changes)
    }

    /// After the edit gave `inst`, the entry `i`, its Link Style: a style-linked family it states only for the
    /// one it had goes.
    pub(super) fn relinked(&self, inst: &mut Instance, i: usize) {
        let Some(old) = self.before.instances.get(i).filter(|old| old.link_style != inst.link_style && states_family(old)) else { return };
        if style_family(&self.before, i).is_some_and(|f| states_linked_family(old, &f)) {
            clear_family(inst);
        }
    }

    /// The entries the Link Style of the entry `from` stands for; none without one.
    fn bases(&self, from: &Instance) -> Vec<usize> {
        let font = &self.before;
        let Some(link) = from.link_style.as_deref().map(str::trim).filter(|l| !l.is_empty()) else { return Vec::new() };
        let family = family_of(font, from);
        let holders = |same: &dyn Fn(&str) -> bool| -> Vec<usize> {
            let all = || font.instances.iter().enumerate().filter(|(_, i)| is_static(i) && same(&name_of(i)));
            let near: Vec<usize> = all().filter(|(_, other)| family_of(font, other) == family).map(|(i, _)| i).collect();
            if near.is_empty() { all().map(|(i, _)| i).collect() } else { near }
        };
        let exact = holders(&|n| n == link);
        if exact.is_empty() { holders(&|n| n.eq_ignore_ascii_case(link)) } else { exact }
    }

    /// Before the entries `gone` are taken out: clears the Link Style of each style that stays and is linked to them
    /// alone. It is then no bold of another style either, unless its own name calls it Bold. Returns the names of the
    /// styles.
    pub(super) fn release(&self, font: &mut Font, gone: &[usize]) -> Vec<String> {
        let lost = |(i, inst): &(usize, &Instance)| {
            let bases = if is_static(inst) && !gone.contains(i) { self.bases(inst) } else { Vec::new() };
            !bases.is_empty() && bases.iter().all(|i| gone.contains(i))
        };
        let linked: Vec<usize> = self.before.instances.iter().enumerate().filter(lost).map(|(i, _)| i).collect();
        if linked.is_empty() {
            return Vec::new();
        }
        let instances = Arc::make_mut(&mut font.instances);
        let mut out = Vec::with_capacity(linked.len());
        for i in linked {
            let Some(inst) = instances.get_mut(i) else { continue };
            let name = name_of(inst);
            inst.link_style = None;
            self.relinked(inst, i);
            inst.is_bold &= is_called_bold(&name);
            out.push(name);
        }
        out
    }
}
