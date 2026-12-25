//! The sections Used in and Similar glyphs of one glyph: strips of glyphs one goes to, and the same glyphs in the grid.

use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::env::{Env, WordSet as _};
use egui::Ui;
use glyphcraft_model::Font;

use super::{GlyphFormWords, Way};
use crate::places::PlaceCx;
use crate::places::edit::space::alike::alike;
use crate::places::edit::space::links::Links;
use crate::places::glyphs::menu::{Like, like, users_of};
use crate::places::kit::Icon;
use crate::places::kit::panel::{Choice, HeadIcon, List, Section, Strip, StripPick, one};
use crate::places::shared::line::Side;
use crate::places::shared::store::WeightKey;

/// In what glyphs are similar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Same {
    #[default]
    Left,
    Right,
    Width,
    Components,
    Alternates,
}

impl Same {
    const ALL: [Same; 5] = [Same::Left, Same::Right, Same::Width, Same::Components, Same::Alternates];

    fn name(self, words: &GlyphFormWords) -> &str {
        match self {
            Same::Left => words.same_left.as_str(),
            Same::Right => words.same_right.as_str(),
            Same::Width => words.same_width.as_str(),
            Same::Components => words.same_components.as_str(),
            Same::Alternates => words.alternates.as_str(),
        }
    }

    /// The glyphs similar to `name`, without it.
    fn of(self, cx: &PlaceCx<'_>, name: &Arc<str>) -> Vec<Arc<str>> {
        let side = |side| alike(&cx.view.at(cx.view.doc.start), &Links::default(), name, side);
        let mut all = match self {
            Same::Left => side(Side::Left),
            Same::Right => side(Side::Right),
            Same::Width => like(cx, name, Like::Width),
            Same::Components => like(cx, name, Like::Part),
            Same::Alternates => like(cx, name, Like::Alternates),
        };
        all.retain(|one| one != name);
        all
    }
}

type Names = Rc<Vec<Arc<str>>>;
/// The similar glyphs, with the font, the glyph and the choice they were read for.
type Similar = (Arc<Font>, Arc<str>, (Same, WeightKey), Names);

/// What the sections keep from pass to pass.
#[derive(Default)]
pub(crate) struct Kin {
    same: Same,
    users: Option<(Arc<Font>, Arc<str>, Names)>,
    similar: Option<Similar>,
    /// All of them show, of this glyph: those built from it, the similar ones.
    whole: [Option<Arc<str>>; 2],
}

impl Kin {
    /// The strip of `names`, which are those of `glyph` in the section `nth`. Gives the glyph that was pressed.
    fn strip(&mut self, ui: &mut Ui, cx: &PlaceCx<'_>, glyph: &Arc<str>, nth: usize, names: &[Arc<str>]) -> Option<Way> {
        let whole = self.whole.get_mut(nth)?;
        let strip = Strip::new(("kin", nth), names);
        let strip = if whole.as_ref() == Some(glyph) { strip.wrap() } else { strip };
        match strip.show(ui, &cx.view, cx.ink)? {
            StripPick::Glyph(name) => Some(Way::To(name)),
            StripPick::More => {
                *whole = Some(Arc::clone(glyph));
                None
            }
        }
    }

    /// The glyphs built from `name`; nothing shows without any.
    pub fn used(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, name: &Arc<str>) -> Option<Way> {
        let doc = Rc::clone(&cx.view.doc);
        let kept = self.users.as_ref().filter(|(font, of, _)| of == name && (Arc::ptr_eq(font, &doc.font) || cx.changing()));
        let users = match kept {
            Some((.., users)) => Rc::clone(users),
            None => {
                let users = Rc::new(users_of(&doc.font, &[&**name]));
                self.users = Some((Arc::clone(&doc.font), Arc::clone(name), Rc::clone(&users)));
                users
            }
        };
        if users.is_empty() {
            return None;
        }
        let mut way = None;
        let words = Env::of(ui).words::<GlyphFormWords>();
        let icon = HeadIcon::new("grid", Icon::Grid, words.in_grid.as_str());
        let pressed = Section::new("glyph.used", words.used_in.as_str()).count(users.len()).icon(icon).show(ui, cx, |ui, cx| {
            way = self.strip(ui, cx, name, 0, &users);
        });
        if pressed.is_some() { Some(Way::users(&doc, name)) } else { way }
    }

    /// The glyphs similar to `name` in what the list says.
    pub fn similar(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, name: &Arc<str>) -> Option<Way> {
        let mut way = None;
        let words = Env::of(ui).words::<GlyphFormWords>();
        let icon = HeadIcon::new("grid", Icon::Grid, words.in_grid.as_str());
        let pressed = Section::new("glyph.similar", words.similar.as_str()).icon(icon).show(ui, cx, |ui, cx| {
            let choices = Same::ALL.map(|same| Choice::new(same, same.name(&words)));
            let rect = one(ui);
            if let Some(same) = List::new(words.similar_in.as_str(), Some(&self.same), &choices).show(ui, rect) {
                self.same = same;
            }
            let names = self.names(cx, name);
            way = self.strip(ui, cx, name, 1, &names);
        });
        if pressed.is_none() {
            return way;
        }
        let title = format!("{}: {}", self.same.name(&GlyphFormWords::english()), cx.view.doc.show(name));
        let names = self.names(cx, name);
        (!names.is_empty()).then(|| Way::Grid(title, std::iter::once(name).chain(names.iter()).cloned().collect()))
    }

    fn names(&mut self, cx: &PlaceCx<'_>, name: &Arc<str>) -> Names {
        let font = &cx.view.doc.font;
        let what = (self.same, cx.view.key());
        if let Some((of, glyph, now, names)) = &self.similar
            && glyph == name
            && *now == what
            && (Arc::ptr_eq(of, font) || cx.changing())
        {
            return Rc::clone(names);
        }
        let names = Rc::new(self.same.of(cx, name));
        self.similar = Some((Arc::clone(font), Arc::clone(name), what, Rc::clone(&names)));
        names
    }
}
