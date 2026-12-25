//! Which glyphs have a finding, by the last look of Checks at a whole font, for the set With issues in Glyphs. Every
//! panel Checks leaves here what it found. Nothing looks again by itself: [`Noted::ask`] is for the press on the set.

use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use egui::Context;
use glyphcraft_engine::Session;
use glyphcraft_engine::font_changes::FontChange;

use super::found::{self, Found, Kind, Scope};
use crate::app::GlyphCraftApp;
use crate::app::carry::{NO_GLYPH, Names};
use crate::places::release::work::{Checked, Desk};

/// Most fonts whose findings are kept, the one looked at longest ago first to go.
const MAX_FONTS: usize = 8;

/// Most renames a look under way takes along; after more it is given up.
const MAX_SINCE: usize = 64;

/// A font at a revision, with what stands for the files its feature code includes.
type At = (u64, u64, u64);

struct Of {
    at: At,
    /// The files were looked at as well.
    files: bool,
    names: Rc<HashSet<Arc<str>>>,
}

#[derive(Default)]
pub struct Noted {
    /// The one noted last at the end.
    fonts: Vec<Of>,
    /// The look [`Noted::ask`] began, and the font it is of.
    look: Checked<At, Result<Found, String>>,
    wanted: Option<At>,
    /// The changes of names that came while it ran: its answer may still have the old ones.
    since: Vec<FontChange>,
}

/// The glyphs with a fault that is not ignored, as the dot of the panel counts them; a pair counts for both.
fn named<'a>(kinds: impl Iterator<Item = &'a Arc<Kind>>) -> HashSet<Arc<str>> {
    let letters = kinds.filter(|kind| kind.fault()).flat_map(|kind| kind.letters.iter().filter(|letter| !letter.ignored));
    letters.flat_map(|letter| std::iter::once(&letter.name).chain(&letter.second)).map(Arc::clone).collect()
}

impl Noted {
    /// What was found in the font `doc`, which may be of an earlier revision; `None` before the first look.
    pub fn of(&self, doc: u64) -> Option<&Rc<HashSet<Arc<str>>>> {
        self.fonts.iter().find(|one| one.at.0 == doc).map(|one| &one.names)
    }

    /// Whether a look is under way for the font `doc`.
    pub fn looking(&self, doc: u64) -> bool {
        self.wanted.is_some_and(|at| at.0 == doc)
    }

    /// Keeps what a look at the whole font `at` found; `files`: what a look at its files found is among the `kinds`. A look
    /// at an earlier revision, or one without the files where they are known, changes nothing.
    pub fn keep<'a>(&mut self, at: At, files: bool, kinds: impl Iterator<Item = &'a Arc<Kind>>) -> bool {
        let place = self.fonts.iter().position(|one| one.at.0 == at.0);
        if let Some(had) = place.and_then(|i| self.fonts.get(i))
            && (had.at.1 > at.1 || (had.at == at && had.files >= files))
        {
            return false;
        }
        if let Some(i) = place {
            self.fonts.remove(i);
        } else if self.fonts.len() >= MAX_FONTS {
            self.fonts.remove(0);
        }
        self.fonts.push(Of { at, files, names: Rc::new(named(kinds)) });
        true
    }

    /// Looks at the whole font `at` unless something is known of it. A large font is looked at when asked, as in Checks; a
    /// smaller one also when what is known is of an earlier revision.
    pub fn ask(&mut self, at: At, large: bool) {
        let known = self.fonts.iter().find(|one| one.at.0 == at.0);
        let enough = known.is_some_and(|one| large || one.at == at);
        if !enough && !self.looking(at.0) {
            self.give_up();
            self.wanted = Some(at);
        }
    }

    /// Drives the look that was asked for. Called in every pass of the window.
    pub fn poll(&mut self, app: &GlyphCraftApp, ctx: &Context) {
        let Some(at) = self.wanted else { return };
        // A look copies the font in front, and not while something is dragged.
        let front = app.session.active().map(|doc| doc.id);
        if front != Some(at.0) {
            self.give_up();
            return;
        }
        if app.session.interaction().is_some() && self.look.progress().is_none() {
            return;
        }
        self.look.keep_in(app, ctx, &at, "checks", |session: &mut Session, desk: &Desk| found::look(session, desk, &Scope::Source, None));
        if !self.look.fresh(&at) {
            return;
        }
        let kinds = self.look.last().and_then(|answer| answer.as_ref().ok()).map(|found| found.kinds.clone());
        let since = std::mem::take(&mut self.since);
        self.give_up();
        if let Some(kinds) = kinds
            && self.keep(at, false, kinds.iter())
        {
            for change in &since {
                self.follow(change);
            }
        }
        ctx.request_repaint();
    }

    fn give_up(&mut self) {
        self.look = Checked::default();
        self.wanted = None;
        self.since.clear();
    }

    /// Takes renamed glyphs along. A removed one stays: the set shows only what the font has, and an Undo brings it back.
    pub fn carry(&mut self, change: &FontChange) {
        if !self.follow(change) || !self.looking(change.document) {
            return;
        }
        if self.since.len() < MAX_SINCE {
            self.since.push(change.clone());
        } else {
            self.give_up();
        }
    }

    /// Whether `change` gave or took names, which what is kept of its font then has.
    fn follow(&mut self, change: &FontChange) -> bool {
        let Some(names) = Names::of(change).filter(|names| !names.same_glyphs()) else { return false };
        if let Some(one) = self.fonts.iter_mut().find(|one| one.at.0 == change.document) {
            let carried = one.names.iter().map(|name| {
                let mut name = Arc::clone(name);
                names.shared(&mut name);
                name
            });
            one.names = Rc::new(carried.filter(|name| &**name != NO_GLYPH).collect());
        }
        true
    }
}
