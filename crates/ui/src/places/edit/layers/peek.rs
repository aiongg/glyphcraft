//! What one draws by, shown and hidden together: B a similar glyph, W the styles one added, U the glyph as saved. A key, a row
//! in the menu of the panel and a command ([`Peek`]) ask for the same ([`Layers::want`]), which does what the eye of the rows in
//! the background does. The first time B and U add their row, and W opens the list of the styles one can add.

use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use egui::{Key, Ui};
use glyphcraft_engine::DocState;
use serde_json::json;

use super::behind::{self, Edge, Entry, Source, file_name};
use super::{Layers, PaneWords};
use crate::places::PlaceCx;
use crate::places::edit::frame::panels;

/// Most related glyphs looked at.
const KIN: usize = 3;

/// What one draws by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Peek {
    Similar,
    Styles,
    Saved,
}

impl Peek {
    pub const ALL: [Peek; 3] = [Peek::Similar, Peek::Styles, Peek::Saved];

    /// The command that shows and hides it.
    pub const fn command(self) -> &'static str {
        match self {
            Peek::Similar => "places.showSimilarGlyph",
            Peek::Styles => "places.showStyles",
            Peek::Saved => "places.showLastSaved",
        }
    }

    /// The name of the command, in the menu and in Search.
    pub const fn label(self) -> &'static str {
        match self {
            Peek::Similar => "Show Similar Glyph",
            Peek::Styles => "Show Styles in Background",
            Peek::Saved => "Show Last Saved",
        }
    }

    /// The key that does the same while a drawing tool is in the hand.
    pub const fn letter(self) -> &'static str {
        match self {
            Peek::Similar => "B",
            Peek::Styles => "W",
            Peek::Saved => "U",
        }
    }

    pub fn of_command(id: &str) -> Option<Peek> {
        Peek::ALL.into_iter().find(|peek| peek.command() == id)
    }

    pub fn of_key(key: Key) -> Option<Peek> {
        Peek::ALL.into_iter().find(|peek| peek.letter() == key.name())
    }
}

/// Whether the glyph `name` of `doc` is another one than when the font was saved. A font that was never saved has none to
/// compare.
pub fn differs_from_saved(doc: &DocState, name: &str) -> bool {
    let glyphs = doc.path.as_ref().and_then(|_| doc.font.glyph(name).zip(doc.saved.glyph(name)));
    glyphs.is_some_and(|(now, was)| !Arc::ptr_eq(now, was))
}

/// Letters by the strokes they share.
const RELATED: [&str; 14] =
    ["nhmur", "oecdbpq", "iljft", "vwyx", "agsz", "HIEFLTNM", "OCGQDU", "BPRKJ", "VAWYXZ", "S", "0689", "1475", "23", "\u{e6}\u{f8}\u{153}"];

/// Letters with strokes like those of `c`, `c` left out.
fn related(c: char) -> impl Iterator<Item = char> {
    RELATED.iter().find(|row| row.contains(c)).into_iter().flat_map(|row| row.chars()).filter(move |o| *o != c)
}

/// The glyphs whose strokes are like those of the held one.
pub(super) fn kin(cx: &PlaceCx<'_>) -> Vec<Arc<str>> {
    let doc = &cx.view.doc;
    let entry = doc.order.entry(&cx.focus.glyph);
    // An accented letter is judged by its letter.
    let base = entry.and_then(|e| doc.order.entry(&e.base)).or(entry);
    let Some(c) = base.and_then(|e| e.code).and_then(char::from_u32) else { return Vec::new() };
    related(c).filter_map(|c| doc.letter(c)).filter(|n| cx.view.get(n).width > 0.0).take(KIN).cloned().collect()
}

/// Whether `entry` is the held glyph in a style.
fn is_style(entry: &Entry) -> bool {
    matches!(entry.from, Source::Style(_)) && entry.letter.is_none()
}

/// Whether `entry` is the held glyph as saved.
fn is_saved(entry: &Entry) -> bool {
    entry.from == Source::Saved && entry.letter.is_none()
}

impl Layers {
    /// Shows or hides `peek` in the next pass of Edit.
    pub fn want(&mut self, peek: Peek) {
        self.wanted.push(peek);
    }

    /// The rows `peek` shows and hides. Of similar glyphs that is the first one of a glyph of `kin`.
    fn rows_of(&self, peek: Peek, kin: &[Arc<str>]) -> Vec<usize> {
        let similar = |e: &Entry| e.from == Source::Here && e.letter.as_ref().is_some_and(|l| kin.contains(l));
        let entries = &self.behind.entries;
        let all = |is: fn(&Entry) -> bool| entries.iter().enumerate().filter(|(_, e)| is(e)).map(|(at, _)| at).collect::<Vec<_>>();
        match peek {
            Peek::Similar => entries.iter().position(similar).into_iter().collect(),
            Peek::Styles => all(is_style),
            Peek::Saved => all(is_saved),
        }
    }

    /// The key that switches the row at `at`, or nothing.
    pub(super) fn key_of(&self, at: usize, kin: &[Arc<str>]) -> &'static str {
        Peek::ALL.into_iter().find(|peek| self.rows_of(*peek, kin).contains(&at)).map_or("", Peek::letter)
    }

    /// Whether one of the rows at `rows` is to be seen.
    fn seen(&self, rows: &[usize]) -> bool {
        self.background && rows.iter().any(|at| self.behind.entries.get(*at).is_some_and(|e| e.on))
    }

    /// What the menu of the panel says of each [`Peek::ALL`]: whether it shows, and whether there is nothing to choose.
    pub(super) fn peeks(&self, cx: &mut PlaceCx<'_>) -> [(bool, bool); 3] {
        let kin = kin(cx);
        let held = Arc::clone(&cx.focus.glyph);
        let differs = cx.old_window().session.active().is_some_and(|doc| differs_from_saved(doc, &held));
        Peek::ALL.map(|peek| (self.seen(&self.rows_of(peek, &kin)), peek == Peek::Saved && !differs))
    }

    /// Hides the rows at `rows` when one of them is to be seen, else shows them.
    fn switch(&mut self, rows: &[usize]) {
        let on = !self.seen(rows);
        for at in rows {
            if let Some(entry) = self.behind.entries.get_mut(*at) {
                entry.on = on;
            }
        }
        self.background |= on;
    }

    /// Puts one more thing behind, in the color `tint`. When the background is full, the window says so.
    pub(super) fn put_behind(
        &mut self,
        ui: &Ui,
        cx: &mut PlaceCx<'_>,
        (from, letter, edge): (Source, Option<Arc<str>>, Edge),
        (tint, fill): (u8, bool),
    ) {
        if !self.behind.add(from, letter, edge) {
            cx.say(Env::of(ui).words::<PaneWords>().full.as_str());
            return;
        }
        if let Some(entry) = self.behind.entries.last_mut() {
            (entry.tint, entry.fill) = (tint, fill);
        }
        self.background = true;
    }

    /// Puts the held glyph of the font file at `path` behind in the next pass of Edit.
    pub fn choose_font(&mut self, path: &std::path::Path) {
        self.chosen = Some(path.to_string_lossy().into());
    }

    pub(super) fn put_chosen(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>) {
        let Some(path) = self.chosen.take() else { return };
        if self.behind.file(&path).is_none() {
            let name = file_name(&path);
            cx.say(format!("{name} {}", Env::of(ui).words::<PaneWords>().unreadable.as_str()));
            return;
        }
        let edge = behind::first_edge(cx, &cx.focus.glyph.clone());
        if self.behind.add(Source::File(path), None, edge) {
            self.background = true;
        } else {
            cx.say(Env::of(ui).words::<PaneWords>().full.as_str());
        }
    }

    /// Shows and hides what was asked for since the last pass, or says why there is nothing to show.
    pub(super) fn show_wanted(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>) {
        for peek in std::mem::take(&mut self.wanted) {
            self.show_or_hide(ui, cx, peek);
        }
    }

    fn show_or_hide(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>, peek: Peek) {
        let words = Env::of(ui).words::<PaneWords>();
        let kin = kin(cx);
        let rows = self.rows_of(peek, &kin);
        let held = Arc::clone(&cx.focus.glyph);
        let differs = cx.old_window().session.active().is_some_and(|doc| differs_from_saved(doc, &held));
        if peek == Peek::Saved && !differs && !self.seen(&rows) {
            cx.say(words.same_as_saved.as_str());
            return;
        }
        if !rows.is_empty() {
            self.switch(&rows);
            return;
        }
        // The list is in the panel, which an Edit at the second side has not, and off where the glyph has no drawing.
        let master = cx.view.weight().and_then(|w| w.drawn.clone()).filter(|_| !cx.second);
        let lists = master.is_some_and(|m| cx.view.doc.font.glyph(&held).is_some_and(|g| g.layer(&m).is_some()));
        match peek {
            Peek::Similar => match kin.into_iter().next() {
                Some(first) => {
                    let edge = behind::first_edge(cx, &first);
                    self.put_behind(ui, cx, (Source::Here, Some(first), edge), (0, true));
                }
                None => cx.say(words.no_related.as_str()),
            },
            Peek::Styles if cx.view.doc.weights.len() < 2 => cx.say(words.no_styles.as_str()),
            Peek::Styles if !lists => cx.say(words.no_style_behind.as_str()),
            Peek::Styles => {
                self.lists_styles = true;
                cx.fire(CommandRef::with_params("window.togglePanel", json!({ "panel": panels::LAYERS.id(), "show": true })));
                ui.ctx().request_repaint();
            }
            Peek::Saved => self.put_behind(ui, cx, (Source::Saved, None, Edge::Left), (3, false)),
        }
    }
}
