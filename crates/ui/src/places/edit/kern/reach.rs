//! How many letters the value of the held pair goes to: on each side the letters of the group that have no value of their
//! own beside the other letter.

use std::rc::Rc;
use std::sync::Arc;

use glyphcraft_model::Font;

use super::{Kern, Target};
use crate::places::kern::values::{self, Pair};
use crate::places::shared::line::Side;

/// The letters of one side of the pair.
#[derive(Clone, Debug, Default)]
pub struct Members {
    /// The letter of the pair first, then its group in the order of the list, each with whether it has a value of its own.
    pub all: Vec<(Arc<str>, bool)>,
    /// How many take the value of the group, the letter of the pair among them.
    pub linked: usize,
}

impl Members {
    /// Whether there are other letters the one of the pair could move with.
    pub fn shared(&self) -> bool {
        self.all.len() > 1
    }
}

/// Both sides, counted once for the pair and the font.
pub struct Reach {
    font: Arc<Font>,
    weight: usize,
    pair: Pair,
    left: Members,
    right: Members,
}

impl Reach {
    fn of(t: &Target) -> Reach {
        let side = |side: Side| {
            let own = |name: &Arc<str>| values::alone(&t.view, &with(&t.pair, side, name)).has(side);
            let all: Vec<(Arc<str>, bool)> = values::members(&t.view, &t.pair, side).into_iter().map(|n| (Arc::clone(&n), own(&n))).collect();
            // The letter of the pair counts as linked here: the sign of one on its own has no count.
            let linked = 1 + all.iter().skip(1).filter(|(_, own)| !own).count();
            Members { all, linked }
        };
        let (left, right) = (side(Side::Left), side(Side::Right));
        Reach { font: Arc::clone(&t.view.doc.font), weight: t.view.weight, pair: t.pair.clone(), left, right }
    }

    pub fn at(&self, side: Side) -> &Members {
        if side == Side::Left { &self.left } else { &self.right }
    }

    /// Whether it was counted for the pair at that weight.
    pub(super) fn is_of(&self, t: &Target) -> bool {
        self.weight == t.view.weight && self.pair == t.pair
    }

    /// The letters that move with the one of the pair on a side.
    pub fn along(&self, side: Side) -> impl Iterator<Item = &Arc<str>> {
        self.at(side).all.iter().skip(1).filter(|(_, own)| !own).map(|(name, _)| name)
    }
}

/// `pair` with `name` for its letter on one side.
pub fn with(pair: &Pair, side: Side, name: &Arc<str>) -> Pair {
    if side == Side::Left { (Arc::clone(name), Arc::clone(&pair.1)) } else { (Arc::clone(&pair.0), Arc::clone(name)) }
}

impl Kern {
    /// The letters the held pair is kerned with. A drag changes the font in every pass and no letter but the held ones, so
    /// it goes on with what was counted before it.
    pub(super) fn reach(&mut self, t: &Target) -> Rc<Reach> {
        let same = |r: &&Rc<Reach>| r.weight == t.view.weight && r.pair == t.pair && (Arc::ptr_eq(&r.font, &t.view.doc.font) || self.changing());
        if let Some(reach) = self.reach.as_ref().filter(same) {
            return Rc::clone(reach);
        }
        let reach = Rc::new(Reach::of(t));
        self.reach = Some(Rc::clone(&reach));
        reach
    }
}
