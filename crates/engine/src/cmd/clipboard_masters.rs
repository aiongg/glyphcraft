//! Copied parts as every master draws them: `everyMaster` of `edit.copy` and `edit.cut`, and `edit.paste` as a step of a
//! `command.batch` with `everyMaster`.
//!
//! - A copy holds, beside the parts of the layer in hand, the same ones of every other layer that blends with it and is built
//!   the same: shapes and nodes by their place in the list, anchors by their name. It also names the masters of the font, by
//!   id and place on the axes, and says which layer is which ([`FragmentMasters`]).
//! - A paste gives each layer its own ([`Each`]) when the font has the same masters: the copy knows each of them, by its id
//!   and its place on the same axes. Ids alone don't say so, since fonts that have nothing to do with each other all begin at
//!   `m01`. The layer in hand gets its own as well, which is another than the copied one when the paste is made in another
//!   master.
//! - Those that take it are the layers that match the one in hand before the paste, as for every step that names parts by
//!   their place ([`super::every_master`]). What each gets does not depend on what the one in hand gets: a master may get
//!   something back that the one in hand never had.
//! - A copy names the masters also when it holds nothing of theirs: when no other layer was built the same, when they are too
//!   much, or when a cut was kept to the layer in hand. So a paste can tell that it has nothing for a master.
//! - A layer for which the copy has nothing, because the glyph was empty or built differently there or has a layer at a place
//!   where the copied one had none, is left alone and named, in the glyph that the copy is from in any case. In another glyph a
//!   paste with `fillOthers`, which the window sends with Edit All Masters on, gives it the same shapes as the layer in hand, and
//!   of its anchors those that the layer lacks: an anchor it has stays. The reply says so where that adds something.
//! - Another glyph is one of another name, or one in another document while the document copied from is open too. Once that is
//!   closed the name alone counts, since a font that is opened again is another document. So a glyph that was renamed since the
//!   copy counts as another one. A copy that does not name its glyph counts as one from the same.
//! - A document is known by its number only in the session that gave it ([`SessionMark`]). For a copy from another run of the app,
//!   and for text that doesn't name its session, the name of the glyph alone counts too.
//! - The layer in hand gets the parts as they were copied when the copy has no entry for it. When the entry is empty, as of a
//!   master that lacked the copied anchor, it gets nothing. With `fillOthers`, in another glyph, it then gets what every filled
//!   layer gets: of the copied anchors those that it lacks.
//! - A copy from a font with other masters, or one that doesn't name the masters, as `edit.copy` makes it without `everyMaster`,
//!   does not go by this rule: the paste adds to the layer it names, and `matchAdded` can carry that to the others.
//! - What is neither moved nor scaled goes back to the very coordinates it was copied from, also beside the grid.
//! - A layer that can't take its shapes where the paste puts them, as when they lie out of range there, is left alone and named.
//! - What hangs on the copied nodes of a layer goes along with them: corner, cap and segment components, brushes, PostScript hints
//!   and TrueType instructions ([`super::clipboard_hints`]).
//! - An anchor that a master lacked beside other parts is lacking there after the paste too.
//! - The parts of more than [`MAX_FRAGMENT_LAYERS`] other layers, or more than [`MAX_OTHER_PARTS`] nodes, shapes, anchors and hints in
//!   them, are not copied. A cut that would go to all of them then stays on the layer in hand, so that nothing is taken away
//!   that a paste could not give back. A glyph copied whole holds all its layers, and its drawing is taken from all of them, up
//!   to 1,024 that match ([`Most::READ`]).

use std::collections::HashSet;
use std::hash::{BuildHasher as _, Hasher as _, RandomState};

use glyphcraft_interp::labels::layer_title;
use glyphcraft_io_svg::clipboard::{
    Fragment, FragmentLayer, FragmentMaster, FragmentMasters, FragmentPlace, FragmentShape, MAX_FRAGMENT_LAYERS, MAX_FRAGMENT_MASTERS,
};
use glyphcraft_model::{Anchor, AxisRule, Font, Glyph, Hint, Layer, LayerSide, Master};

use super::every_master::{blends_with, takers};
use super::node::differs_from;
use crate::Session;
use crate::params::Targets;

/// Most nodes, shapes, anchors and hints a copy holds of the layers beside the one in hand, which are about 2.5 MB of text.
pub(super) const MAX_OTHER_PARTS: usize = 50_000;
/// Most other layers that are taken from a glyph that was copied whole.
const MAX_READ_LAYERS: usize = 1024;
/// How far two places on an axis may be from each other to count as the same, in design units.
const SAME_PLACE: f64 = 1e-6;
/// Why a copy holds nothing of the other layers when their parts make it too long.
pub(super) const TOO_MUCH: &str = "there is too much to copy it from all masters at once";
const LOST: &str = "its master is not in the font";

/// What a copy holds beside the parts of the layer it is made of.
#[derive(Default)]
pub(super) struct Others {
    /// The masters of the font, and what their layers have. `None` for a layer that has no others: in a font with one master, on a
    /// background, in a kept version.
    pub masters: Option<FragmentMasters>,
    /// Why the copy can't hold the parts of the other layers.
    pub alone: Option<String>,
}

/// Tells the copies of one session from those of another, since each numbers its documents from 1.
pub(crate) struct SessionMark(Option<String>);

impl Default for SessionMark {
    /// A new one. In the browser there is none, and a copy goes by the name of its glyph: without the system's random source
    /// the keys of a `RandomState` may be the same in every run.
    fn default() -> Self {
        let random = || format!("{:016x}", RandomState::new().build_hasher().finish());
        Self((!cfg!(target_arch = "wasm32")).then(random))
    }
}

/// The document that a copy is from, as the text of the copy names it.
#[derive(Clone, Debug, Default)]
pub(super) struct CopiedFrom {
    pub document: Option<u64>,
    pub session: Option<String>,
}

impl CopiedFrom {
    /// The active document of `s`.
    pub fn active(s: &Session) -> crate::Result<Self> {
        Ok(Self { document: Some(s.doc()?.id), session: s.mark.0.clone() })
    }

    /// Whether it is the active document of `s`. In the browser, where sessions have no mark, that is not known.
    pub fn is_active(&self, s: &Session) -> bool {
        self.session.is_some() && self.session == s.mark.0 && self.document.is_some() && self.document == s.active().map(|doc| doc.id)
    }
}

/// Most masters and other layers, and parts in these, that are taken.
#[derive(Clone, Copy)]
pub(super) struct Most {
    masters: usize,
    layers: usize,
    parts: usize,
}

impl Most {
    /// For a copy, which becomes text.
    pub const COPIED: Self = Self { masters: MAX_FRAGMENT_MASTERS, layers: MAX_FRAGMENT_LAYERS, parts: MAX_OTHER_PARTS };
    /// For a glyph read from text, which is in memory already: the limits it was read with hold it, and one for its layers.
    pub const READ: Self = Self { masters: usize::MAX, layers: MAX_READ_LAYERS, parts: usize::MAX };
}

/// What the other layers of `glyph` that match `layer` have of the things `t` names, of which `own` are those of `layer`.
/// `copied` names the document that `font` is in, where it is known.
pub(super) fn others((font, copied): (&Font, CopiedFrom), glyph: &Glyph, layer: &Layer, (t, own): (&Targets, &Fragment), most: Most) -> Others {
    let source = t.side == LayerSide::Foreground && layer.is_source_layer() && font.masters.len() > 1;
    if !source || (own.shapes.is_empty() && own.anchors.is_empty()) {
        return Others::default();
    }
    let alone = |why: String| Others { masters: None, alone: Some(why) };
    if font.masters.len() > most.masters {
        return alone(format!("more than {} masters are too many to copy at once", most.masters));
    }
    let Some(from) = place_of(font, layer) else { return alone(LOST.into()) };
    let (layers, alone) = match drawn_there(font, (glyph, layer), t, own, most) {
        Ok(layers) => (layers, None),
        Err(why) => (Vec::new(), Some(why)),
    };
    let master = |master: &Master| FragmentMaster { id: master.id.clone(), location: location_of(font, master) };
    let masters = FragmentMasters {
        glyph: Some(glyph.name.clone()),
        document: copied.document,
        session: copied.session,
        axes: font.axes.iter().map(|axis| axis.tag.clone()).collect(),
        masters: font.masters.iter().map(master).collect(),
        from,
        layers,
    };
    Others { masters: Some(masters), alone }
}

/// The parts of the layers that match `layer`, for [`others`]. An error says why a copy can't hold them.
fn drawn_there(font: &Font, (glyph, layer): (&Glyph, &Layer), t: &Targets, own: &Fragment, most: Most) -> Result<Vec<FragmentLayer>, String> {
    let differs = differs_from(layer, true);
    let matching: Vec<&Layer> = blends_with(glyph, layer).filter(|other| differs(other).is_none()).collect();
    if matching.len() > most.layers {
        return Err(format!("more than {} other masters are too many to copy at once", most.layers));
    }
    let names: HashSet<&str> = own.anchors.iter().map(|anchor| anchor.name.as_str()).collect();
    let mut layers = Vec::with_capacity(matching.len());
    let mut count = 0usize;
    for other in matching {
        let parts = other.parts(LayerSide::Foreground);
        let super::clipboard::Picked { shapes, hints, .. } = super::clipboard::picked(other, LayerSide::Foreground, t, super::common::grid(font));
        let anchors: Vec<Anchor> = parts.anchors.iter().filter(|anchor| names.contains(anchor.name.as_str())).cloned().collect();
        count = count.saturating_add(size(&shapes)).saturating_add(anchors.len()).saturating_add(hints.len());
        if count > most.parts {
            return Err(TOO_MUCH.into());
        }
        let copied = FragmentLayer { place: place_of(font, other).ok_or_else(|| LOST.to_string())?, shapes, anchors, hints };
        if !alike(&copied.shapes, &own.shapes) || !copied.is_sound() {
            return Err(format!("{} can't be copied with it", layer_title(font, other)));
        }
        layers.push(copied);
    }
    Ok(layers)
}

fn size(shapes: &[FragmentShape]) -> usize {
    let nodes = |shape: &FragmentShape| match shape {
        FragmentShape::Path(path) => path.nodes.len().saturating_add(1),
        FragmentShape::Component(_) => 1,
    };
    shapes.iter().map(nodes).fold(0, usize::saturating_add)
}

/// Where `master` stands on each axis.
fn location_of(font: &Font, master: &Master) -> Vec<f64> {
    (0..font.axes.len()).map(|axis| master.location.design(&font.axes, axis)).collect()
}

/// Where `layer` stands among the layers of its glyph; `None` when the font has no such master.
fn place_of(font: &Font, layer: &Layer) -> Option<FragmentPlace> {
    let mut place = place_at(font, &layer.master)?;
    place.layer = layer.id.clone();
    let finite = |value: Option<f64>| value.filter(|value| value.is_finite());
    for (at, own) in place.location.iter_mut().zip(&*layer.info.attrs.coordinates.in_order(&font.axes)) {
        *at = finite(*own).unwrap_or(*at);
    }
    place.axis_rules =
        layer.info.attrs.axis_rules.in_order(&font.axes).iter().map(|rule| AxisRule { min: finite(rule.min), max: finite(rule.max) }).collect();
    Some(place)
}

/// The place of the layer that `master` has or would have in a glyph.
fn place_at(font: &Font, master: &str) -> Option<FragmentPlace> {
    let found = font.masters.iter().find(|m| m.id == master)?;
    Some(FragmentPlace { layer: master.to_string(), master: master.to_string(), location: location_of(font, found), axis_rules: Vec::new() })
}

fn same_location(a: &[f64], b: &[f64]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() <= SAME_PLACE)
}

/// Whether `masters` are those of `font`: each one of the font is among them, at the same place on the same axes.
fn same_masters(font: &Font, masters: &FragmentMasters) -> bool {
    font.axes.iter().map(|axis| axis.tag.as_str()).eq(masters.axes.iter().map(String::as_str))
        && font.masters.iter().all(|master| {
            let here = location_of(font, master);
            masters.masters.iter().any(|m| m.id == master.id && same_location(&m.location, &here))
        })
}

/// Whether two lists of shapes are built the same.
fn alike(a: &[FragmentShape], b: &[FragmentShape]) -> bool {
    let same = |(a, b): (&FragmentShape, &FragmentShape)| match (a, b) {
        (FragmentShape::Path(a), FragmentShape::Path(b)) => {
            a.closed == b.closed && a.nodes.len() == b.nodes.len() && a.nodes.iter().zip(&b.nodes).all(|(a, b)| a.kind == b.kind)
        }
        (FragmentShape::Component(a), FragmentShape::Component(b)) => a.glyph == b.glyph,
        _ => false,
    };
    a.len() == b.len() && a.iter().zip(b).all(same)
}

/// The shapes and anchors that one layer gets, and what hangs on the shapes.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Drawn {
    pub shapes: Vec<FragmentShape>,
    pub anchors: Vec<Anchor>,
    pub hints: Vec<Hint>,
}

impl Drawn {
    fn is_empty(&self) -> bool {
        self.shapes.is_empty() && self.anchors.is_empty()
    }
}

/// What a layer beside the one in hand gets.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Gets {
    /// What the copy has for it. Nothing when all that was copied is an anchor that this master lacked, or one that it keeps.
    Own(Drawn),
    /// The same shapes as the layer in hand, since the copy has nothing for it, and of its anchors those with these names, which
    /// the layer lacks.
    Same(HashSet<String>),
    /// The copy has nothing for it.
    Nothing,
}

/// A layer that matches the one in hand, or a master without a layer where there is nothing yet.
pub(super) struct Taker {
    pub layer: String,
    pub gets: Gets,
}

/// The documents that are open, by their ids.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Open {
    /// The mark of the session whose documents they are.
    session: Option<String>,
    /// The one a paste goes into.
    here: Option<u64>,
    all: Vec<u64>,
}

impl Open {
    pub fn of(s: &Session) -> Open {
        Open { session: s.mark.0.clone(), here: s.active().map(|doc| doc.id), all: s.documents().iter().map(|doc| doc.id).collect() }
    }

    /// Whether the document that `masters` were copied from is open, and not the one a paste goes into.
    fn has_beside(&self, masters: &FragmentMasters) -> bool {
        let known = self.session.is_some() && self.session == masters.session;
        known && masters.document.is_some_and(|from| self.here != Some(from) && self.all.contains(&from))
    }
}

/// The layer that a paste is made on.
pub(super) struct Hand<'a> {
    pub open: &'a Open,
    pub glyph: &'a str,
    pub layer: &'a str,
    /// The other layers keep the anchors they have, as in a paste of a glyph that was copied whole. For the layer in hand the paste
    /// sees to that itself.
    pub keeps_anchors: bool,
}

impl Hand<'_> {
    /// Whether `masters` are of a copy from another glyph.
    fn is_elsewhere(&self, masters: &FragmentMasters) -> bool {
        masters.glyph.as_deref().is_some_and(|from| from != self.glyph || self.open.has_beside(masters))
    }
}

/// What each layer gets in a paste that gives every master its own.
pub(super) struct Each {
    /// For the layer in hand; `None` when it gets the parts as they were copied.
    pub own: Option<Drawn>,
    /// The names of the anchors that the layer in hand keeps when it is filled as the others are.
    pub keeps: HashSet<String>,
    pub others: Vec<Taker>,
}

impl Each {
    /// For a paste of `fragment` into the foreground of `hand`, a layer of `font`; `None` when it does not go by this rule. With
    /// `fill`, in another glyph than the copied one, a layer for which the copy has nothing gets the same as the one in hand, but
    /// keeps the anchors it has. So does the one in hand when its entry in the copy is empty.
    pub fn of(font: &Font, fragment: &Fragment, hand: &Hand, fill: bool) -> Option<Each> {
        let masters = fragment.masters.as_ref().filter(|masters| font.masters.len() > 1 && same_masters(font, masters))?;
        let glyph = font.glyph(hand.glyph)?;
        let place = |id: &str| match glyph.layers.iter().find(|l| l.id == id) {
            Some(layer) => place_of(font, layer),
            None => place_at(font, id),
        };
        let layer = glyph.layers.iter().find(|l| l.id == hand.layer).filter(|l| l.is_source_layer())?;
        let fill = fill && hand.is_elsewhere(masters);
        let drawn = |at: &FragmentPlace| drawn_at(fragment, masters, at).filter(|drawn| !(fill && drawn.is_empty()));
        let of_hand = drawn_at(fragment, masters, &place_of(font, layer)?);
        let filled = fill && of_hand.as_ref().is_some_and(Drawn::is_empty);
        let keeps = layer.anchors.iter().filter(|_| filled).map(|anchor| anchor.name.clone()).collect();
        let own = of_hand.filter(|_| !filled);
        let (shapes, anchors) = own.as_ref().map_or((&fragment.shapes, &fragment.anchors), |own| (&own.shapes, &own.anchors));
        let names = |id: &str| -> HashSet<&str> {
            let there = glyph.layers.iter().find(|l| l.id == id).map(|l| l.anchors.as_slice()).unwrap_or_default();
            there.iter().map(|anchor| anchor.name.as_str()).collect()
        };
        let lacks = |id: &str| -> HashSet<String> {
            let there = names(id);
            anchors.iter().filter(|anchor| !there.contains(anchor.name.as_str())).map(|anchor| anchor.name.clone()).collect()
        };
        let same = |id: &str| {
            let lacks = lacks(id);
            if shapes.is_empty() && lacks.is_empty() { Gets::Own(Drawn::default()) } else { Gets::Same(lacks) }
        };
        let taker = |id: String| {
            let gets = match place(&id).and_then(|at| drawn(&at)) {
                Some(mut drawn) => {
                    if hand.keeps_anchors {
                        let there = names(&id);
                        drawn.anchors.retain(|anchor| !there.contains(anchor.name.as_str()));
                    }
                    Gets::Own(drawn)
                }
                None if fill => same(&id),
                None => Gets::Nothing,
            };
            Taker { layer: id, gets }
        };
        let others = takers(font, hand.glyph, hand.layer).into_iter().map(taker).collect();
        Some(Each { own, keeps, others })
    }

    /// Whether a layer beside the one in hand gets something.
    pub fn gives_others(&self) -> bool {
        self.others.iter().any(|taker| match &taker.gets {
            Gets::Own(drawn) => !drawn.is_empty(),
            Gets::Same(_) => true,
            Gets::Nothing => false,
        })
    }
}

/// What the copy has for the layer that stands at `at`. A master's is found by the master. Any other is one at the same place, if
/// there are several the same one, else one of the same master.
fn drawn_at(fragment: &Fragment, masters: &FragmentMasters, at: &FragmentPlace) -> Option<Drawn> {
    let of_master = at.layer == at.master;
    let end = |a: Option<f64>, b: Option<f64>| match (a, b) {
        (Some(a), Some(b)) => (a - b).abs() <= SAME_PLACE,
        (a, b) => a.is_none() && b.is_none(),
    };
    let rules = |a: &[AxisRule], b: &[AxisRule]| a.len() == b.len() && a.iter().zip(b).all(|(a, b)| end(a.min, b.min) && end(a.max, b.max));
    let stands = |place: &FragmentPlace| {
        let same = if of_master { place.layer == at.layer } else { place.layer != place.master };
        same && same_location(&place.location, &at.location) && rules(&place.axis_rules, &at.axis_rules)
    };
    let copied = std::iter::once((&masters.from, &fragment.shapes, (&fragment.anchors, &fragment.hints)));
    let all = copied.chain(masters.layers.iter().map(|layer| (&layer.place, &layer.shapes, (&layer.anchors, &layer.hints))));
    // Text from outside may say anything: what is not built as the rest would put the masters out of step.
    let found = all.filter(|(place, shapes, _)| stands(place) && alike(shapes, &fragment.shapes));
    let (_, shapes, (anchors, hints)) = found.min_by_key(|(place, ..)| (place.layer != at.layer, place.master != at.master))?;
    Some(Drawn { shapes: shapes.clone(), anchors: anchors.clone(), hints: hints.clone() })
}

#[cfg(test)]
#[path = "clipboard_masters_tests.rs"]
mod tests;
