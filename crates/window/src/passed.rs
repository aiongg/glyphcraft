//! The places on the axes from before each change of the masters or axes ([`Passed`]): Undo has the lines and sides back where
//! they stood.

use std::collections::BTreeMap;
use std::sync::Arc;

use glyphcraft_model::{Axes, Font, Master};

use crate::stand::Stand;
use crate::texts::{RowId, TextId};

/// Most states of the masters and axes whose places are kept.
const MAX_PASSED: usize = 100;

/// The masters and axes of a font. They say which state of the font is meant, and are never read for what they are now.
#[derive(Clone, Debug)]
pub(crate) struct Drawn {
    masters: Arc<Vec<Master>>,
    pub(crate) axes: Axes,
}

impl Drawn {
    fn of(font: &Font) -> Drawn {
        Drawn { masters: Arc::clone(&font.masters), axes: font.axes.clone() }
    }
}

/// Two are equal when they are one in memory, as they are again after Undo.
impl PartialEq for Drawn {
    fn eq(&self, other: &Drawn) -> bool {
        Arc::ptr_eq(&self.masters, &other.masters) && self.axes.shares(&other.axes)
    }
}

/// Where the lines of a text stand: the place of the text, and those that lines have of their own.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TextPlaces {
    pub at: Stand,
    pub rows: BTreeMap<RowId, Stand>,
}

/// Where everything stands. What somebody moved since has another key, and none of these counts for it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Places {
    /// By the text and how often it was moved.
    pub texts: BTreeMap<(TextId, u64), TextPlaces>,
    /// The places of the sides, by which one it is and the number of the going there.
    pub sides: BTreeMap<(bool, u64), Stand>,
}

/// The states of the masters and axes a font had, each with the places from while it had them.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Passed {
    now: Drawn,
    /// Those at the beginning of a change of the font that is still open.
    begun: Option<(Drawn, Places)>,
    left: Vec<(Drawn, Places)>,
}

/// How the places come along with a change of the font.
pub(crate) struct Way {
    known: Option<(Drawn, Places)>,
    before: Drawn,
    now: Drawn,
}

impl Way {
    pub(crate) fn known(&self) -> Option<&Places> {
        self.known.as_ref().map(|(_, places)| places)
    }

    /// Where something stands in `font`, which the masters and axes are now of. `noted`: its place among [`Way::known`].
    pub(crate) fn there(&self, font: &Font, noted: Option<&Stand>, at: &Stand) -> Stand {
        match noted.zip(self.known.as_ref()) {
            Some((noted, (of, _))) if *of == self.now => noted.clone(),
            Some((noted, (of, _))) => noted.carried(&of.axes, font),
            None => at.carried(&self.before.axes, font),
        }
    }
}

impl Passed {
    pub(crate) fn new(font: &Font) -> Passed {
        Passed { now: Drawn::of(font), begun: None, left: Vec::new() }
    }

    /// Whether `font` has other masters or axes than these places are of.
    pub(crate) fn differs(&self, font: &Font) -> bool {
        self.now != Drawn::of(font)
    }

    /// Whether [`Passed::go`] has nothing to do for `font`: no other masters or axes, and no change of them that ends.
    pub(crate) fn rests(&self, font: &Font, open: bool) -> bool {
        !self.differs(font) && (open || self.begun.is_none())
    }

    /// The font is `font`: how the places come along, `None` where its masters and axes are the same ones. `places`: where
    /// everything stands now.
    ///
    /// When the masters and axes are ones the font had before, as after Undo, what nobody moved since is where it was then. While
    /// a change of the font is `open`, the places are always worked out from those at its beginning, so that a master dragged
    /// past a line and back leaves it where it is.
    pub(crate) fn go(&mut self, font: &Font, open: bool, places: impl FnOnce() -> Places) -> Option<Way> {
        let now = Drawn::of(font);
        let before = std::mem::replace(&mut self.now, now.clone());
        let mut known = None;
        if before != now {
            if self.begun.is_none() {
                let places = places();
                if open {
                    self.begun = Some((before.clone(), places));
                } else {
                    known = self.left.iter().position(|(of, _)| *of == now).map(|at| self.left.remove(at));
                    self.leave(before.clone(), places);
                }
            }
            known = self.begun.clone().or(known);
        }
        if !open
            && let Some((of, places)) = self.begun.take()
            && of != now
        {
            self.leave(of, places);
        }
        (before != now).then_some(Way { known, before, now })
    }

    fn leave(&mut self, of: Drawn, places: Places) {
        self.left.retain(|(other, _)| *other != of);
        if self.left.len() >= MAX_PASSED {
            self.left.remove(0);
        }
        self.left.push((of, places));
    }
}
