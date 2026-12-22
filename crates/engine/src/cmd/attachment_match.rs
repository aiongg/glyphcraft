//! `matchLayers` for the commands that change attachments: each listed hint's counterpart is the
//! hint of the same kind on the same node or segment of every matching layer, in one undo step.
//! Where a layer holds several of a kind there, they pair up in hint order. A matching layer that
//! lacks a counterpart is left alone and listed in `skipped`.

use glyphcraft_model::attach::{Attachment, attachment};
use glyphcraft_model::corner::{CornerTarget, corner_hint};
use glyphcraft_model::{Hint, Layer};

use super::node::Plan;
use super::*;
use crate::params::{Params, Targets};

/// The kinds of attachment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Attached {
    Corner,
    Cap,
    Segment,
    Brush,
}

/// Where a hint sits, the same on every compatible layer.
#[derive(Clone, Copy, PartialEq)]
enum Place {
    Corner(CornerTarget),
    Node(usize, usize),
}

impl Attached {
    fn noun(self) -> &'static str {
        match self {
            Attached::Corner => "corner",
            Attached::Cap => "cap",
            Attached::Segment => "segment component",
            Attached::Brush => "brush",
        }
    }

    /// The place of `hint`; `None` when it is not a readable hint of this kind.
    fn place(self, hint: &Hint) -> Option<Place> {
        if self == Attached::Corner {
            return corner_hint(hint).ok().flatten().map(|c| Place::Corner(c.target));
        }
        match (self, attachment(hint).ok().flatten()?) {
            (Attached::Cap, Attachment::Cap(c)) => Some(Place::Node(c.shape, c.node)),
            (Attached::Segment, Attachment::Segment(s)) | (Attached::Brush, Attachment::Brush(s)) => Some(Place::Node(s.shape, s.node)),
            _ => None,
        }
    }
}

/// Hint indices by kind.
pub(super) type Lists = [KindList];

/// A kind of attachment and the hints of that kind, by index.
type KindList = (Attached, Vec<usize>);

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
            let place = here.get(i).copied().flatten().ok_or((*kind, i))?;
            let nth = here.iter().take(i).filter(|p| **p == Some(place)).count();
            let at = there.iter().enumerate().filter(|(_, p)| **p == Some(place)).nth(nth).ok_or((*kind, i))?;
            found.push(at.0);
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
