//! Part of `cmd::metric_defs`: what more than one area uses of it.

use std::collections::{BTreeMap, BTreeSet};

use glyphcraft_hinting::settings::{TTF_STEMS, TTF_ZONES, derived_tt_stems, derived_tt_zones, main_master};
use glyphcraft_hinting::tt::has_tt_instructions;
use glyphcraft_hinting::{StemRef, TtInstruction, TtKind, ZoneRef, set_tt_instructions, tt_instructions};
use glyphcraft_model::plist::Value as Plist;
use glyphcraft_model::{AlignmentZone, Font, Hint, Layer, Master, MetricDef, MetricId, StemId, metric};

use super::*;
use crate::EngineError;
use crate::params::Params;

/// The italic angle, in degrees clockwise.
const ITALIC_RANGE: std::ops::RangeInclusive<f64> = -89.0..=89.0;

/// Why `position` (and `zone`, when given) cannot be a value of a metric of category `kind`.
pub fn misfit(kind: &str, position: f64, zone: Option<f64>) -> Option<String> {
    match kind {
        metric::ITALIC_ANGLE if !ITALIC_RANGE.contains(&position) => Some(format!("the italic angle must be from -89 to 89 degrees, got {position}")),
        metric::ITALIC_ANGLE if zone.is_some() => Some("the italic angle has no zone".into()),
        metric::BASELINE if position != 0.0 => Some(format!("the baseline is always at 0, got {position}")),
        _ => None,
    }
}

// ── TrueType instructions ───────────────────────────────────────────────────────────────────────

/// Where a zone of [`HintLists`] comes from.
#[derive(Clone, Copy, PartialEq)]
pub enum ZoneSource {
    /// A metric with a zone.
    Metric(MetricId),
    /// One of the master's own zones, by index.
    Own(usize),
}

/// The TT zones and stems of the main master where it takes them from the font's metrics and
/// stems (`derived_tt_zones`, `derived_tt_stems`). TrueType instructions name them by their place
/// in these lists, so an edit that adds or removes an entry, or makes another master the main one,
/// re-points the instructions.
pub struct HintLists {
    /// The main master's id.
    main: String,
    /// The names of its zones and stems, listed by itself or not, when a master of the font lists
    /// its own; empty otherwise.
    names: [Vec<String>; 2],
    /// `None` when the master lists its zones itself (TTFZones).
    zones: Option<Vec<ZoneSource>>,
    /// The stems the font defines; `None` when the master lists its stems itself (TTFStems).
    stems: Option<Vec<StemId>>,
}

impl HintLists {
    /// The lists as `font` has them: read before the edit.
    pub fn of(font: &Font) -> Self {
        let main = main_master(font);
        let Some(m) = font.masters.iter().find(|m| m.id == main) else {
            return Self { main, names: Default::default(), zones: None, stems: None };
        };
        let zones = m.params.get(TTF_ZONES).is_none().then(|| {
            let zone = |d: &MetricDef| d.kind != metric::ITALIC_ANGLE && m.metric_values.on(d.id).is_some_and(|v| v.over != 0.0);
            let metrics = font.metrics.iter().filter(|d| zone(d)).map(|d| ZoneSource::Metric(d.id));
            metrics.chain((0..m.zones.len()).map(ZoneSource::Own)).collect()
        });
        let names = [TTF_ZONES, TTF_STEMS]
            .map(|key| if font.masters.iter().any(|m| m.params.get(key).is_some()) { list_names(font, m, key) } else { Vec::new() });
        Self { names, zones, stems: m.params.get(TTF_STEMS).is_none().then(|| font.stems.iter().map(|d| d.id).collect()), main }
    }

    /// [`HintLists::follow`] for an edit that only may have made another master the main one.
    pub fn follow_main(&self, p: &Params, font: &mut Font) -> Result<()> {
        if main_master(font) == self.main { Ok(()) } else { self.follow(p, font) }
    }

    /// Re-points the instructions of every layer after an edit of `font`. Those of a removed definition
    /// turn to Auto. The lists of two main masters are matched as the masters of a font are: metric for metric,
    /// and by name when one of them lists its own (`glyphcraft_hinting::settings::laid_out`).
    pub fn follow(&self, p: &Params, font: &mut Font) -> Result<()> {
        let now = Self::of(font);
        // The master that lists its own may be gone, so the names are read whether one is left or not.
        let by_name = |list: usize, key: &str| -> Vec<Option<usize>> {
            let main = font.masters.iter().find(|m| m.id == now.main && self.main != now.main);
            let (Some(was), Some(main)) = (self.names.get(list), main) else { return Vec::new() };
            let new = list_names(font, main, key);
            was.iter().map(|name| new.iter().position(|n| n == name && !n.is_empty())).collect()
        };
        let zones: Vec<Option<usize>> = match (&self.zones, &now.zones) {
            (Some(was), Some(now)) => places(was, now),
            _ => by_name(0, TTF_ZONES),
        };
        let stems: Vec<Option<usize>> = match (&self.stems, &now.stems) {
            (Some(was), Some(now)) => places(was, now),
            _ => by_name(1, TTF_STEMS),
        };
        if zones.iter().enumerate().chain(stems.iter().enumerate()).all(|(i, to)| *to == Some(i)) {
            return Ok(());
        }
        // An index past the list named nothing before either, and stays.
        let to = |list: &[Option<usize>], i: usize| list.get(i).copied().filter(|to| *to != Some(i));
        change_references(Some(p.command()), font, |_, named| match named {
            Named::Zone(zone) => {
                let ZoneRef::Index(i) = zone else { return false };
                let Some(to) = to(&zones, *i) else { return false };
                *zone = to.map_or(ZoneRef::Auto, ZoneRef::Index);
                true
            }
            Named::Stem(stem) => {
                let StemRef::Index(i) = stem else { return false };
                let Some(to) = to(&stems, *i) else { return false };
                *stem = to.map_or(StemRef::Auto, StemRef::Index);
                true
            }
        })?;
        Ok(())
    }
}

/// What a TrueType instruction names of the main master's lists.
enum Named<'a> {
    Zone(&'a mut ZoneRef),
    Stem(&'a mut StemRef),
}

/// Runs `change` on the zone or stem of every instruction of `font`, with the glyph's name; it says whether it changed it.
/// Instructions that cannot be read are left alone. Those that cannot be written are an error of `command`, or without one left alone too.
/// Returns the glyph's name and the hints of each layer left alone.
fn change_references(command: Option<&str>, font: &mut Font, mut change: impl FnMut(&str, Named<'_>) -> bool) -> Result<Vec<(String, Vec<Hint>)>> {
    let mut left = Vec::new();
    for at in 0..font.glyphs.len() {
        crate::work::check()?;
        let Some(glyph) = font.glyphs.as_arcs().get(at) else { continue };
        let mut changes: Vec<(usize, Vec<TtInstruction>)> = Vec::new();
        for (l, layer) in glyph.layers.iter().enumerate() {
            if layer.info.hints.is_empty() {
                continue;
            }
            let Ok(read) = tt_instructions(layer) else {
                if has_tt_instructions(layer) {
                    left.push((glyph.name.clone(), layer.info.hints.clone()));
                }
                continue;
            };
            let mut list: Vec<TtInstruction> = read.into_iter().map(|(_, t)| t).collect();
            let mut changed = false;
            for t in &mut list {
                changed |= match &mut t.kind {
                    TtKind::Snap { zone } => change(&glyph.name, Named::Zone(zone)),
                    TtKind::Stem { stem, .. } => change(&glyph.name, Named::Stem(stem)),
                    _ => false,
                };
            }
            if changed {
                changes.push((l, list));
            }
        }
        if changes.is_empty() {
            continue;
        }
        let Some(mut glyph) = font.glyphs.get_mut_at(at) else { continue };
        let name = glyph.name.clone();
        for (l, list) in changes {
            if let Some(layer) = glyph.layers.get_mut(l) {
                match (set_tt_instructions(layer, &list), command) {
                    (Ok(()), _) => {}
                    (Err(e), Some(command)) => {
                        return Err(EngineError::BadParams { command: command.into(), message: format!("glyph `{name}`: {e}") });
                    }
                    (Err(_), None) => left.push((name.clone(), layer.info.hints.clone())),
                }
            }
        }
    }
    Ok(left)
}

/// Whether the instructions of two layers are the same but for the zones and stems they name.
pub fn same_but_references(one: &Layer, other: &Layer) -> bool {
    let without = |layer: &Layer| -> Option<Vec<Hint>> {
        let mut list: Vec<TtInstruction> = tt_instructions(layer).ok()?.into_iter().map(|(_, t)| t).collect();
        for t in &mut list {
            match &mut t.kind {
                TtKind::Snap { zone } => *zone = ZoneRef::Auto,
                TtKind::Stem { stem, .. } => *stem = StemRef::Auto,
                _ => {}
            }
        }
        let mut layer = layer.clone();
        set_tt_instructions(&mut layer, &list).ok()?;
        Some(layer.info.hints.clone())
    };
    without(one).is_some_and(|hints| Some(hints) == without(other))
}

/// A list of zones or stems: the definitions of its entries, where the font's make it, and their names.
#[derive(Clone)]
pub struct NamedList<T> {
    ids: Option<Vec<T>>,
    names: Vec<String>,
}

impl<T: PartialEq> NamedList<T> {
    fn len(&self) -> usize {
        self.ids.as_ref().map_or(self.names.len(), Vec::len)
    }

    /// Where each entry stands in `to`: that of the same definition, which `same` finds, or, where a master of either font lists its own,
    /// the one of the same name. The names of derived lists are no help between two of them: those of unnamed stems are made from their
    /// places.
    fn places(&self, to: &Self, same: fn(&[T], &[T]) -> Vec<Option<usize>>) -> Vec<Option<usize>> {
        if let (Some(was), Some(now)) = (&self.ids, &to.ids) {
            return same(was, now);
        }
        let once = |list: &[String], name: &str| !name.is_empty() && list.iter().filter(|other| *other == name).count() == 1;
        let place = |(i, name): (usize, &String)| {
            if once(&self.names, name) && once(&to.names, name) {
                return to.names.iter().position(|other| other == name);
            }
            // Nothing tells several with one name apart, or those without, but their places, and these only while none came or went.
            (self.names.len() == to.names.len() && to.names.get(i) == Some(name)).then_some(i)
        };
        self.names.iter().enumerate().map(place).collect()
    }
}

/// A zone of a derived list, as it can be found in the list of another font.
#[derive(Clone, Copy, PartialEq)]
pub enum ZoneKey {
    Metric(MetricId),
    Own(AlignmentZone),
}

/// Where each zone of `was` stands in `now`. One of a master's own is the one at the same position with the same size, or, where both
/// masters have as many, the one in its turn that `was` does not have: it was edited there.
fn zone_places(was: &[ZoneKey], now: &[ZoneKey]) -> Vec<Option<usize>> {
    let place = |(i, zone): (usize, &ZoneKey)| if now.get(i) == Some(zone) { Some(i) } else { now.iter().position(|other| other == zone) };
    let mut found: Vec<Option<usize>> = was.iter().enumerate().map(place).collect();
    let own =
        |list: &[ZoneKey]| -> Vec<usize> { list.iter().enumerate().filter(|(_, zone)| matches!(zone, ZoneKey::Own(_))).map(|(i, _)| i).collect() };
    let (before, after) = (own(was), own(now));
    if before.len() == after.len() {
        for (i, to) in before.into_iter().zip(after) {
            if let Some(place) = found.get_mut(i)
                && place.is_none()
                && now.get(to).is_some_and(|zone| !was.contains(zone))
            {
                *place = Some(to);
            }
        }
    }
    found
}

/// The two lists that the TrueType instructions of a font name by place, for fonts whose glyphs come together ([`JoinedReferences`]).
#[derive(Clone)]
pub struct ReferenceLists {
    zones: NamedList<ZoneKey>,
    stems: NamedList<StemId>,
}

impl ReferenceLists {
    pub fn of(font: &Font) -> Self {
        let HintLists { main, zones, stems, .. } = HintLists::of(font);
        let main = font.masters.iter().find(|m| m.id == main);
        let names = |key: &str| main.map(|m| list_names(font, m, key)).unwrap_or_default();
        let key = |zone: ZoneSource| match zone {
            ZoneSource::Metric(id) => ZoneKey::Metric(id),
            ZoneSource::Own(i) => ZoneKey::Own(main.and_then(|m| m.zones.get(i)).copied().unwrap_or_default()),
        };
        let zones = zones.map(|zones| zones.into_iter().map(key).collect());
        Self { zones: NamedList { ids: zones, names: names(TTF_ZONES) }, stems: NamedList { ids: stems, names: names(TTF_STEMS) } }
    }
}

/// Gives the layers of `font` the instructions of the file where they store the same hints as there: a comparison by what is stored does
/// not list such a layer, though the file can mean another zone or stem by the same number. `font` is `stored` with its instructions
/// pointed at other lists, and `counterpart` returns the file's layer for one of `stored` (by the index of its glyph), as it is stored
/// and as it was pointed at those lists. A locked glyph takes only what leaves it as it is stored.
pub fn take_unlisted<'f>(font: &mut Font, stored: &Font, counterpart: impl Fn(usize, &Layer) -> Option<(&'f Layer, &'f Layer)>) -> Result<()> {
    for at in 0..stored.glyphs.len() {
        crate::work::check()?;
        let Some((was, now)) = stored.glyphs.as_arcs().get(at).zip(font.glyphs.as_arcs().get(at)) else { continue };
        let mut changes: Vec<(usize, Vec<Hint>)> = Vec::new();
        for (l, (layer, now)) in was.layers.iter().zip(&now.layers).enumerate() {
            if layer.info.hints.is_empty() {
                continue;
            }
            let Some((theirs, pointed)) = counterpart(at, layer) else { continue };
            let pointed = &pointed.info.hints;
            let held = was.info.locked && *pointed != layer.info.hints;
            if held || theirs.info.hints != layer.info.hints || now.info.hints == *pointed {
                continue;
            }
            let mut hints = layer.info.hints.clone();
            hints.iter_mut().zip(pointed).for_each(|(hint, by)| hint.say(by.clone()));
            changes.push((l, hints));
        }
        if changes.is_empty() {
            continue;
        }
        let Some(mut glyph) = font.glyphs.get_mut_at(at) else { continue };
        for (l, hints) in changes {
            if let Some(layer) = glyph.layers.get_mut(l) {
                layer.info.hints = hints;
            }
        }
    }
    Ok(())
}

/// The first of the places that stand for a zone or stem the joined font does not have, until [`JoinedReferences::finish`].
/// Hinting refuses lists far shorter than this.
const NO_PLACE: usize = 1 << 24;

/// The zones and stems that instructions name, where a font takes glyphs from another one: each font's instructions count by its own
/// lists, and the result has one. Both are pointed at the lists of the result before the glyphs come together, so that it does not
/// matter which side an instruction is from. Fonts that are pointed at the same lists by one of these can also be compared: what those
/// lists do not have gets one place, whichever of the fonts names it.
#[derive(Default)]
pub struct JoinedReferences {
    /// What the places from [`NO_PLACE`] on stand for: "zone" or "stem", and the name; `None` for a number that named nothing.
    missing: Vec<(&'static str, Option<String>)>,
    /// Whether an instruction has such a place.
    used: bool,
    /// The glyph's name and the hints of each layer whose instructions could not be pointed at other lists.
    left: Vec<(String, Vec<Hint>)>,
    /// The lists of the fonts so far, with the places their zones and stems got.
    seen: Vec<(ReferenceLists, [Vec<usize>; 2])>,
}

impl JoinedReferences {
    /// Points the instructions of the glyphs of `font`, which count by the lists `from`, at the lists `to`. Whether that can have
    /// changed any.
    pub fn point(&mut self, font: &mut Font, from: &ReferenceLists, to: &ReferenceLists) -> Result<bool> {
        let mut zones = from.zones.places(&to.zones, zone_places);
        let mut stems = from.stems.places(&to.stems, places);
        for (lists, [of_zones, of_stems]) in &self.seen {
            fill_in(&mut zones, &from.zones.places(&lists.zones, zone_places), of_zones);
            fill_in(&mut stems, &from.stems.places(&lists.stems, places), of_stems);
        }
        let zones = self.targets("zone", zones, &from.zones.names);
        let stems = self.targets("stem", stems, &from.stems.names);
        self.seen.push((from.clone(), [zones.0.clone(), stems.0.clone()]));
        let stays = |(targets, _): &(Vec<usize>, usize), was: usize, now: usize| now <= was && targets.iter().enumerate().all(|(i, to)| *to == i);
        if stays(&zones, from.zones.len(), to.zones.len()) && stays(&stems, from.stems.len(), to.stems.len()) {
            return Ok(false);
        }
        // An index past the list named nothing. It stays, unless there is an entry at that place now.
        let target = |(targets, nothing): &(Vec<usize>, usize), now: usize, i: usize| {
            targets.get(i).copied().unwrap_or(if i < now || i >= NO_PLACE { *nothing } else { i })
        };
        let used = &mut self.used;
        let mut repoint = |place: &mut usize, to: usize| {
            *used |= to >= NO_PLACE;
            std::mem::replace(place, to) != to
        };
        let left = change_references(None, font, |_, named| match named {
            Named::Zone(ZoneRef::Index(i)) => {
                let to = target(&zones, to.zones.len(), *i);
                repoint(i, to)
            }
            Named::Stem(StemRef::Index(i)) => {
                let to = target(&stems, to.stems.len(), *i);
                repoint(i, to)
            }
            _ => false,
        })?;
        self.left.extend(left);
        Ok(true)
    }

    /// The places of the entries of a list, called `names`, with one that stands for its entry where there is none, and the place for what
    /// named nothing.
    fn targets(&mut self, kind: &'static str, places: Vec<Option<usize>>, names: &[String]) -> (Vec<usize>, usize) {
        let missing = &mut self.missing;
        let mut new = |name: Option<String>| {
            missing.push((kind, name));
            NO_PLACE.saturating_add(missing.len()).saturating_sub(1)
        };
        let to = |(i, to): (usize, Option<usize>)| to.unwrap_or_else(|| new(Some(names.get(i).cloned().unwrap_or_default())));
        let targets = places.into_iter().enumerate().map(to).collect();
        let nothing = missing.iter().position(|(of, name)| *of == kind && name.is_none());
        let nothing = nothing.unwrap_or_else(|| {
            missing.push((kind, None));
            missing.len().saturating_sub(1)
        });
        (targets, NO_PLACE.saturating_add(nothing))
    }

    /// Sets the instructions of `font`, the result, that name a zone or stem it does not have to Auto, and returns what to tell the user.
    /// Those of `file`, the font it took glyphs from, change alike, so that the two can still be compared.
    pub fn finish(self, font: &mut Font, file: &mut Font) -> Result<Vec<String>> {
        if !self.used && self.left.is_empty() {
            return Ok(Vec::new());
        }
        let mut glyphs: BTreeMap<(&'static str, Option<&str>), BTreeSet<String>> = BTreeMap::new();
        let mut to_auto = |glyph: &str, named: Named<'_>, told: bool| {
            let i = match &named {
                Named::Zone(ZoneRef::Index(i)) | Named::Stem(StemRef::Index(i)) => *i,
                _ => return false,
            };
            let Some((kind, name)) = i.checked_sub(NO_PLACE).and_then(|nth| self.missing.get(nth)) else { return false };
            if told {
                glyphs.entry((*kind, name.as_deref())).or_default().insert(glyph.to_string());
            }
            match named {
                Named::Zone(zone) => *zone = ZoneRef::Auto,
                Named::Stem(stem) => *stem = StemRef::Auto,
            }
            true
        };
        change_references(None, font, |glyph, named| to_auto(glyph, named, true))?;
        change_references(None, file, |glyph, named| to_auto(glyph, named, false))?;
        let say = |((kind, name), glyphs): (&(&'static str, Option<&str>), &BTreeSet<String>)| {
            let which = match name {
                None => format!("a {kind} by a number that stood for none"),
                Some("") => format!("a {kind} without a name, which the font does not have now"),
                Some(name) => format!("the {kind} `{name}`, which the font does not have now"),
            };
            format!("the TrueType instructions of {} name {which}: they are set to Auto", first_and_more(glyphs.iter().map(String::as_str)))
        };
        let mut told: Vec<String> = glyphs.iter().map(say).collect();
        let stays = |(name, hints): &&(String, Vec<Hint>)| font.glyph(name).is_some_and(|g| g.layers.iter().any(|l| l.info.hints == *hints));
        let left: BTreeSet<&str> = self.left.iter().filter(stays).map(|(name, _)| name.as_str()).collect();
        if !left.is_empty() {
            let of = first_and_more(left.into_iter());
            told.push(format!("the TrueType instructions of {of} cannot be read and stay as they are: they can name other zones and stems now"));
        }
        Ok(told)
    }
}

/// Most zones or stems [`list_names`] names; hinting refuses longer lists.
const MAX_LIST_NAMES: usize = 1_024;

/// The names of master `m`'s TTFZones or TTFStems (`key`), or of the zones or stems it has without.
fn list_names(font: &Font, m: &Master, key: &str) -> Vec<String> {
    match m.params.get(key) {
        Some(list) => {
            let name = |entry: &Plist| match entry {
                Plist::Dict(d) => d.get("name").and_then(Plist::as_str).unwrap_or_default().to_string(),
                _ => String::new(),
            };
            list.as_array().map(|a| a.items.iter().take(MAX_LIST_NAMES).map(name).collect()).unwrap_or_default()
        }
        None if font.metrics.len().saturating_add(m.zones.len()).max(font.stems.len()) > MAX_LIST_NAMES => Vec::new(),
        None if key == TTF_ZONES => derived_tt_zones(font, m).into_iter().map(|z| z.name).collect(),
        None => derived_tt_stems(font, m).into_iter().map(|s| s.name).collect(),
    }
}

/// Gives the entries of a list that have no place the one that `places`, theirs in another list, got (`targets`).
fn fill_in(found: &mut [Option<usize>], places: &[Option<usize>], targets: &[usize]) {
    for (found, place) in found.iter_mut().zip(places) {
        *found = found.or_else(|| targets.get((*place)?).copied());
    }
}

/// "`A`", "`A` and 2 more glyphs".
pub fn first_and_more<'a>(mut glyphs: impl ExactSizeIterator<Item = &'a str>) -> String {
    let first = glyphs.next().unwrap_or_default();
    match glyphs.len() {
        0 => format!("`{first}`"),
        1 => format!("`{first}` and 1 more glyph"),
        n => format!("`{first}` and {n} more glyphs"),
    }
}

/// Where each entry of `was` stands in `now`.
fn places<T: PartialEq>(was: &[T], now: &[T]) -> Vec<Option<usize>> {
    was.iter().map(|one| now.iter().position(|other| other == one)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use glyphcraft_model::AlignmentZone;
    use glyphcraft_model::MetricId;
    use glyphcraft_model::StemId;

    #[test]
    fn a_zone_of_a_master_is_found_by_what_it_is_and_an_edited_one_in_its_turn() {
        let own = |pos: f64, size: f64| ZoneKey::Own(AlignmentZone { pos, size });
        let metric = ZoneKey::Metric(MetricId::default());
        let was = [metric, own(-16.0, -10.0), own(500.0, 10.0)];
        assert_eq!(zone_places(&was, &[own(-200.0, -10.0), own(-16.0, -10.0), own(500.0, 10.0)]), [None, Some(1), Some(2)]);
        assert_eq!(zone_places(&was, &[own(500.0, 10.0), own(-16.0, -10.0)]), [None, Some(1), Some(0)]);
        assert_eq!(zone_places(&was, &[metric, own(-18.0, -10.0), own(500.0, 10.0)]), [Some(0), Some(1), Some(2)]);
        assert_eq!(zone_places(&was, &[metric, own(500.0, 10.0), own(700.0, 10.0)]), [Some(0), None, Some(1)]);
        let twice = [own(500.0, 10.0), own(500.0, 10.0)];
        assert_eq!(zone_places(&twice, &twice), [Some(0), Some(1)]);
    }

    #[test]
    fn entries_without_a_name_of_their_own_go_by_place_only_while_none_came_or_went() {
        let list = |names: &[&str]| NamedList::<StemId> { ids: None, names: names.iter().map(|name| name.to_string()).collect() };
        let was = list(&["", "thin", "bar", "bar"]);
        assert_eq!(was.places(&list(&["", "bar", "thin", "bar"]), places), [Some(0), Some(2), None, Some(3)]);
        assert_eq!(was.places(&list(&["", "", "thin", "bar", "bar"]), places), [None, Some(2), None, None]);
    }
}
