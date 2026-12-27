//! `matchLayers` for the commands that change attachments: each listed hint's counterpart is the
//! hint of the same kind on the same node or segment of every matching layer, in one undo step.
//! Where a layer holds several of a kind there, they pair up in hint order. A matching layer that
//! lacks a counterpart is left alone and listed in `skipped`. `everyMaster` of `command.batch`
//! ([`super::every_master`]) finds them the same way.

pub use glyphcraft_engine_base::cmd::attachment_match::*;

use std::collections::BTreeSet;

use glyphcraft_model::attach::attachment;
use glyphcraft_model::{Hint, Layer};
use serde_json::{Map, Value, json};

use super::node::Plan;
use super::*;
use crate::params::{Params, Targets};

/// Hint indices by kind.
pub(super) type Lists = [KindList];

/// A kind of attachment and the hints of that kind, by index.
pub type KindList = (Attached, Vec<usize>);

/// The hint of `there` at the place the hint `i` has in `here`: of several there, the same one in hint order.
fn counterpart(here: &[Option<Place>], there: &[Option<Place>], i: usize) -> Option<usize> {
    let place = here.get(i).copied().flatten()?;
    let nth = here.iter().take(i).filter(|p| **p == Some(place)).count();
    there.iter().enumerate().filter(|(_, p)| **p == Some(place)).nth(nth).map(|(at, _)| at)
}

/// The attachments among the hints `chosen` of `source`, by kind; PostScript and TrueType hints are none.
pub fn attached(source: &[Hint], chosen: &BTreeSet<usize>) -> Vec<KindList> {
    let of = |kind: Attached| {
        let list: Vec<usize> = chosen.iter().copied().filter(|&i| source.get(i).is_some_and(|h| kind.place(h).is_some())).collect();
        (kind, list)
    };
    Attached::ALL.map(of).into_iter().filter(|(_, list)| !list.is_empty()).collect()
}

/// The hints of `other` that correspond to the hints `lists` names in `source`, as far as it has them.
pub(super) fn present(source: &[Hint], lists: &Lists, other: &[Hint]) -> BTreeSet<usize> {
    let mut out = BTreeSet::new();
    for (kind, list) in lists {
        let here: Vec<Option<Place>> = source.iter().map(|h| kind.place(h)).collect();
        let there: Vec<Option<Place>> = other.iter().map(|h| kind.place(h)).collect();
        out.extend(list.iter().filter_map(|&i| counterpart(&here, &there, i)));
    }
    out
}

/// Whether `params` name attachments by their place in a layer's hint list.
pub fn names_attached(params: &Map<String, Value>) -> bool {
    Attached::ALL.iter().any(|kind| params.contains_key(kind.key()))
}

/// `params`, which name attachments of `source`, for the layer with the hints `other`; why not when it lacks one.
pub fn on_other(source: &[Hint], params: &Map<String, Value>, other: &[Hint]) -> std::result::Result<Map<String, Value>, String> {
    let mut out = params.clone();
    for kind in Attached::ALL {
        let Some(list) = params.get(kind.key()).and_then(Value::as_array) else { continue };
        let list: Vec<usize> = list.iter().filter_map(|i| usize::try_from(i.as_u64()?).ok()).collect();
        let found = counterparts(source, &[(kind, list)], other).map_err(|(kind, _)| format!("it has no {} there", kind.noun()))?;
        let found: Vec<usize> = found.into_iter().flat_map(|(_, list)| list).collect();
        out.insert(kind.key().into(), json!(found));
    }
    Ok(out)
}

/// The hints of `other` that correspond to the hints `lists` names in `source`; the first that has
/// none is the error.
fn counterparts(source: &[Hint], lists: &Lists, other: &[Hint]) -> std::result::Result<Vec<KindList>, (Attached, usize)> {
    let mut out = Vec::with_capacity(lists.len());
    for (kind, list) in lists {
        // Each hint is read once, however many are listed.
        let here: Vec<Option<Place>> = source.iter().map(|h| kind.place(h)).collect();
        let there: Vec<Option<Place>> = other.iter().map(|h| kind.place(h)).collect();
        let mut found = Vec::with_capacity(list.len());
        for &i in list {
            found.push(counterpart(&here, &there, i).ok_or((*kind, i))?);
        }
        out.push((*kind, found));
    }
    Ok(out)
}

/// Runs `edit` on the layer `t` names, with `lists`, and with `matchLayers` on every matching
/// layer, with the counterparts, as one undo step named `label`. Returns the layers matched and
/// skipped.
pub(super) fn edit_matched(
    s: &mut Session,
    p: &Params,
    t: &Targets,
    label: &str,
    lists: &Lists,
    edit: impl Fn(&mut Layer, &Lists) -> Result<()>,
) -> Result<Option<Plan>> {
    let font = s.font()?;
    let mut plan = Plan::of(font, p, t)?;
    let mut source = Vec::new();
    if let Some(plan) = &mut plan {
        source.clone_from(&t.resolve(font)?.layer.info.hints);
        plan.leave_out(font, |layer| {
            let (kind, i) = counterparts(&source, lists, &layer.info.hints).err()?;
            Some(format!("it has no {} where hint {i} of the edited layer sits", kind.noun()))
        });
    }
    s.edit(label, |font| {
        t.edit_layer(font, |l| edit(l, lists))?;
        if let Some(plan) = &plan {
            plan.apply_targets(font, p, t, |font, at| {
                at.edit_layer(font, |l| {
                    let there = counterparts(&source, lists, &l.info.hints)
                        .map_err(|(kind, i)| p.bad(format!("it has no {} where hint {i} of the edited layer sits", kind.noun())))?;
                    edit(l, &there)
                })
            })?;
        }
        Ok(())
    })?;
    Ok(plan)
}
