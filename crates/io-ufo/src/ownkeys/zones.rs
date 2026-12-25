//! What another tool changed of a master's alignment zones.
//!
//! A UFO holds one list of zones and does not say which of them are overshoots: its reader gives a
//! metric the first zone at its position, where ours may give it another. So the zones are compared
//! as whole lists, overshoots and others together and equal ones counted, and the master then has
//! exactly the file's, whichever metrics were moved or removed.
//!
//! Lists the reader keeps as written give the font no zones. Ours can be written as such lists (a zone
//! at -10 of size 10 beside one at 0 of size -16 is not in the order the reader expects), so what the
//! files say of our zones is worked out from the zones, not read back.
//!
//! A list the user set ([`glyphcraft_model::Param::states_hint_list`]), on the master or the font, stands
//! in the files in place of what the zones say. While the files still have it, the zones are as we stored
//! them; when another tool changed either list of blue values, the master has the file's lists and nothing
//! else.

use std::sync::Arc;

use glyphcraft_model::{AlignmentZone, Font, Master, MetricDef, MetricId, Param, blue_values, metric};

use crate::design::{self, BLUES, OTHER_BLUES, STEMS_H, STEMS_V};
use crate::{fontinfo, valid};

/// The zone as a UFO that holds it gives it back.
fn as_read(z: AlignmentZone) -> AlignmentZone {
    let (blues, other) = blue_values(&[z]);
    design::zones_of(&blues, &other).and_then(|z| z.first().copied()).unwrap_or(z)
}

/// The zones a UFO made of `zones` holds, as it gives them back: those the format has room for.
fn in_file(zones: &[AlignmentZone]) -> Vec<AlignmentZone> {
    let (blues, other) = blue_values(zones);
    design::zones_of(design::first(&blues, valid::MAX_BLUES), design::first(&other, valid::MAX_OTHER_BLUES)).unwrap_or_default()
}

/// Takes one `z` out of `zones`; whether there was any.
fn take(zones: &mut Vec<AlignmentZone>, z: AlignmentZone) -> bool {
    let at = zones.iter().position(|o| *o == z);
    if let Some(at) = at {
        zones.remove(at);
    }
    at.is_some()
}

/// `zones` without one of its items for each equal one of `less`.
fn without(mut zones: Vec<AlignmentZone>, less: &[AlignmentZone]) -> Vec<AlignmentZone> {
    for z in less {
        take(&mut zones, *z);
    }
    zones
}

/// The two lists one list of zones makes.
pub(super) const BLUE_LISTS: [&str; 2] = [BLUES, OTHER_BLUES];
/// The lists of stem widths.
pub(super) const STEM_LISTS: [&str; 2] = [STEMS_H, STEMS_V];

/// Whether the user set one of `lists` on `m`, or on the font for a master without one of its own, so
/// that the files have it and not what the zones or stems of `m` say.
pub(super) fn sets_list(font: &Font, m: &Master, lists: &[&str]) -> bool {
    let states = |p: &Param| p.states_hint_list() && lists.contains(&p.name.as_str());
    m.params.0.iter().any(states) || font.info.params.0.iter().any(|p| states(p) && !has_own(m, &p.name))
}

/// Whether `m` has a parameter `name` that is on, which takes the place of the font's.
fn has_own(m: &Master, name: &str) -> bool {
    m.params.0.iter().any(|p| !p.disabled && p.name == name)
}

/// Moves the `lists` the font states to its `masters` without one of their own, which changes no file:
/// another tool gave one of them other lists.
pub(super) fn give_to_masters(font: &mut Font, masters: &[usize], lists: &[&str]) {
    let stated = |p: &Param| p.states_hint_list() && lists.contains(&p.name.as_str());
    if !font.info.params.0.iter().any(stated) {
        return;
    }
    let mut moved: Vec<Param> = Vec::new();
    Arc::make_mut(&mut font.info).params.0.retain(|p| {
        let goes = stated(p);
        // The first of a name is the one in use.
        if goes && !moved.iter().any(|m| m.name == p.name) {
            moved.push(p.clone());
        }
        !goes
    });
    let all = Arc::make_mut(&mut font.masters);
    for i in masters {
        let Some(m) = all.get_mut(*i) else { continue };
        let missing: Vec<Param> = moved.iter().filter(|p| !has_own(m, &p.name)).cloned().collect();
        m.params.0.extend(missing);
    }
}

/// Another tool's edit of a master's zones, worked out before the master changes.
pub(super) struct Edit {
    /// The zones the master has after it, overshoots included, as a UFO gives them back.
    wanted: Vec<AlignmentZone>,
    /// Those the tool added.
    added: Vec<AlignmentZone>,
    /// Whether it took any out.
    removed: bool,
    /// Whether the file's lists replace one the user set.
    pub(super) replaces_lists: bool,
    /// The kinds of the metrics whose positions it changed.
    pub(super) moved: Vec<String>,
}

impl Edit {
    /// The edit of master `m` of `ours`, which is master `f` of the font read from the files, `file`,
    /// and master `b` of what the files say of ours, `base`. `params` are the names of the parameters the
    /// tool changed.
    pub(super) fn new((ours, m): (&Font, &Master), (base, b): (&Font, &Master), (file, f): (&Font, &Master), params: &[String]) -> Self {
        let blues = |name: &str| name == BLUES || name == OTHER_BLUES;
        if sets_list(ours, m, &BLUE_LISTS) {
            let lists = |font: &Font, m: &Master| blue_values(&font.alignment_zones(m));
            let edited = params.iter().any(|n| blues(n)) || lists(base, b) != lists(file, f);
            let of = if edited { file.alignment_zones(f) } else { ours.alignment_zones(m).into_iter().map(as_read).collect() };
            let added = if edited { of.clone() } else { Vec::new() };
            return Self { wanted: of, added, removed: edited, replaces_lists: edited, moved: Vec::new() };
        }
        let was = in_file(&ours.alignment_zones(m));
        let raw = f.params.0.iter().any(|p| blues(&p.name) && fontinfo::is_raw(p));
        // The master gets the lists as parameters, in place of all its zones, those the file had no
        // room for too: one left would replace the lists.
        let as_lists = raw && params.iter().any(|n| blues(n));
        let now = if !raw {
            file.alignment_zones(f)
        } else if as_lists {
            Vec::new()
        } else {
            was.clone()
        };
        let added = without(now.clone(), &was);
        let gone = without(was, &now);
        let mut wanted = if as_lists { Vec::new() } else { without(ours.alignment_zones(m).into_iter().map(as_read).collect(), &gone) };
        wanted.extend(added.iter().copied());
        Self { wanted, added, removed: !gone.is_empty(), replaces_lists: false, moved: Vec::new() }
    }

    /// Whether the tool added a zone of this position and size.
    pub(super) fn adds(&self, pos: f64, size: f64) -> bool {
        self.added.contains(&AlignmentZone { pos, size })
    }

    pub(super) fn is_empty(&self) -> bool {
        !self.removed && self.added.is_empty() && self.moved.is_empty()
    }

    /// Gives `m`, whose metrics `defs` are in their new places, the zones it is to have. An
    /// overshoot and a zone that are still wanted stay what they are; those of metrics that did not
    /// move come first. A metric that moved or lost its overshoot, or that the tool gave one, then has
    /// the one the file (`f` of `file`) shows for it. What is left becomes other zones.
    pub(super) fn settle(mut self, defs: &[MetricDef], m: &mut Master, (file, f): (&Font, &Master)) {
        // The files hold the plain metric of each kind.
        let plain = |kind: &str| defs.iter().find(|d| d.is_plain(kind)).map(|d| d.id);
        let moved: Vec<MetricId> = self.moved.iter().filter_map(|k| plain(k)).collect();
        let mut lost: Vec<MetricId> = Vec::new();
        for of_moved in [false, true] {
            for d in defs {
                let Some(v) = m.metric_values.on_mut(d.id) else { continue };
                if d.kind == metric::ITALIC_ANGLE || v.over == 0.0 || moved.contains(&d.id) != of_moved {
                    continue;
                }
                if !take(&mut self.wanted, as_read(AlignmentZone { pos: v.pos, size: v.over })) {
                    v.over = 0.0;
                    lost.push(d.id);
                }
            }
        }
        for (d, now) in file.metrics.with(&f.metric_values) {
            if d.kind == metric::ITALIC_ANGLE || now.over == 0.0 {
                continue;
            }
            let Some(own) = plain(&d.kind) else { continue };
            if !(moved.contains(&own) || lost.contains(&own) || self.adds(now.pos, now.over)) {
                continue;
            }
            if let Some(v) = m.metric_values.on_mut(own)
                && v.over == 0.0
                && v.pos == now.pos
                && take(&mut self.wanted, AlignmentZone { pos: now.pos, size: now.over })
            {
                v.over = now.over;
            }
        }
        m.zones.retain(|z| take(&mut self.wanted, as_read(*z)));
        m.zones.append(&mut self.wanted);
    }
}
