//! A window without a window, for the tests: fonts, a [`State`], and the one way to change it.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_model::{Axis, Font, Glyph, Layer, Master, PerAxis};
use glyphcraft_textlayout::Item;

use crate::edit::{Edit, EditAct};
use crate::stand::Stand;
use crate::tabs::TabAct;
use crate::texts::{RowId, Stack, Text, TextId};
use crate::{Action, Change, Desk, DocId, Facts, Layout, Shown, State, reduce};

pub(crate) const DOC: DocId = 7;

/// A font with these axes and a master at each of `places`, called `m0`, `m1` …; it starts from the first.
pub(crate) fn font(tags: &[&str], places: &[&[f64]]) -> Arc<Font> {
    let mut font = Font::new("Window");
    font.axes = tags.iter().map(|tag| Axis { name: (*tag).into(), tag: (*tag).into(), ..Axis::default() }).collect();
    let one = font.masters.first().unwrap().clone();
    let masters = places.iter().enumerate().map(|(i, at)| Master { id: format!("m{i}"), location: PerAxis::as_read(at.to_vec()), ..one.clone() });
    font.masters = Arc::new(masters.collect());
    Arc::new(font)
}

/// `font` with these glyphs only, each with a layer for every master and the others that are named: `(id, master)`.
pub(crate) fn with_glyphs(font: &Font, glyphs: &[(&str, &[(&str, &str)])]) -> Font {
    let mut new = font.clone();
    new.glyphs.retain(|_| false);
    for (name, others) in glyphs {
        let mut glyph = Glyph::new(*name);
        glyph.layers = font.masters.iter().map(|master| Layer::new(&master.id, 500.0)).collect();
        glyph.layers.extend(others.iter().map(|(id, master)| Layer { id: (*id).into(), ..Layer::new(*master, 500.0) }));
        new.glyphs.push(glyph);
    }
    new
}

pub(crate) fn letters(names: &str) -> Vec<Item> {
    names.chars().map(|c| if c == '\n' { Item::LineBreak } else { Item::glyph(&c.to_string()) }).collect()
}

/// A place that names no master.
pub(crate) fn at(values: &[f64]) -> Stand {
    Stand::new(values.to_vec(), None)
}

pub(crate) fn alone(first: Shown) -> Layout {
    Layout { first, second: None, linked: false }
}

/// A window over one font.
pub(crate) struct Window {
    pub state: State,
    pub layout: Layout,
    pub font: Arc<Font>,
    /// The number of the font's newest undo step.
    pub step: u64,
}

impl Window {
    /// The font has just been opened in Edit, which has no texts yet.
    pub fn new(font: &Arc<Font>) -> Window {
        let mut window = Window { state: State::default(), layout: alone(Shown::Edit), font: Arc::clone(font), step: 0 };
        let first = font.glyphs.first().map_or("", |glyph| &glyph.name);
        window.act(&Action::Opened { doc: DOC, first: first.into() });
        window
    }

    /// Whether the action changed anything.
    pub fn act(&mut self, action: &Action) -> bool {
        let facts = Facts { layout: self.layout, font: Some(&*self.font), font_step: self.step };
        let new = reduce(&self.state, action, &facts);
        let changed = new.is_some();
        self.state = new.unwrap_or_else(|| self.state.clone());
        changed
    }

    pub fn edit(&mut self, act: EditAct) -> bool {
        self.act(&Action::Edit { doc: DOC, second: false, act })
    }

    pub fn tab(&mut self, act: TabAct) -> bool {
        self.act(&Action::Tabs { doc: DOC, act })
    }

    /// Edit shows these texts.
    pub fn texts(&mut self, texts: Vec<Text>) {
        self.act(&Action::Texts { doc: DOC, second: false, texts, own: None, given: false });
    }

    /// The font is another one: a change that is told from `before`.
    pub fn tell(&mut self, before: &Arc<Font>, after: &Arc<Font>, renames: &[(&str, &str)], open: bool) -> bool {
        let renames = renames.iter().map(|(from, to)| ((*from).to_string(), (*to).to_string())).collect();
        let first = after.glyphs.first().map_or("", |glyph| &glyph.name).into();
        self.font = Arc::clone(after);
        self.act(&Action::Changed { doc: DOC, change: Change { before: Arc::clone(before), after: Arc::clone(after), renames, open, first } })
    }

    /// The masters or axes are other ones, and no letter is.
    pub fn moves(&mut self, after: &Arc<Font>, open: bool) {
        let before = Arc::clone(&self.font);
        self.tell(&before, after, &[], open);
    }

    pub fn desk(&self, second: bool) -> &Desk {
        self.state.doc(DOC).unwrap().desk(second)
    }

    pub fn canvas(&self) -> &Edit {
        self.desk(false).edit().unwrap()
    }

    pub fn stack(&self) -> &Stack {
        self.canvas().texts()
    }

    /// The text of the person's at `nth` from the top.
    pub fn text(&self, nth: usize) -> TextId {
        self.stack().mine()[nth].id
    }

    pub fn row(&self, text: TextId, row: usize) -> RowId {
        self.stack().get(text).unwrap().row_id(row).unwrap()
    }

    /// Where the rows of a text stand.
    pub fn places(&self, text: TextId) -> Vec<Vec<f64>> {
        self.stack().get(text).unwrap().places().map(|at| at.values().to_vec()).collect()
    }
}
