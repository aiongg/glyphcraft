//! The keys that show and hide what one draws by: B a related glyph, W the styles, U the glyph as saved. Each does what the
//! eye of its rows in the background does, and puts them there the first time.

use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::Ui;

use super::behind::{self, Edge, Entry, Source};
use super::{Layers, PaneWords};
use crate::places::PlaceCx;

/// Most styles W puts behind, and most related glyphs looked at.
const STYLES: usize = 24;
const KIN: usize = 3;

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

/// Whether `entry` is the held glyph in a style, or as saved.
fn follows(entry: &Entry, saved: bool) -> bool {
    let from = if saved { entry.from == Source::Saved } else { matches!(entry.from, Source::Style(_)) };
    from && entry.letter.is_none()
}

impl Layers {
    /// The row of the related glyph: the first one of a glyph of `kin`.
    fn related(&self, kin: &[Arc<str>]) -> Option<usize> {
        self.behind.entries.iter().position(|e| e.from == Source::Here && e.letter.as_ref().is_some_and(|l| kin.contains(l)))
    }

    /// The key that switches the row at `at`, or nothing.
    pub(super) fn key_of(&self, at: usize, kin: &[Arc<str>]) -> &'static str {
        match self.behind.entries.get(at) {
            Some(entry) if follows(entry, false) => "W",
            Some(entry) if follows(entry, true) => "U",
            _ if self.related(kin) == Some(at) => "B",
            _ => "",
        }
    }

    /// Whether one of the rows at `rows` is to be seen.
    fn seen(&self, rows: &[usize]) -> bool {
        self.background && rows.iter().any(|at| self.behind.entries.get(*at).is_some_and(|e| e.on))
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

    /// Puts one more thing behind, in the color `tint`. `false` when the background is full, which the window says.
    fn put_behind(
        &mut self,
        ui: &Ui,
        cx: &mut PlaceCx<'_>,
        (from, letter, edge): (Source, Option<Arc<str>>, Edge),
        (tint, fill): (u8, bool),
    ) -> bool {
        if !self.behind.add(from, letter, edge) {
            cx.say(Env::of(ui).words::<PaneWords>().full.as_str());
            return false;
        }
        if let Some(entry) = self.behind.entries.last_mut() {
            (entry.tint, entry.fill) = (tint, fill);
        }
        self.background = true;
        true
    }

    /// B. `false` when the font has no related glyph.
    pub fn switch_related(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>) -> bool {
        let kin = kin(cx);
        if let Some(at) = self.related(&kin) {
            self.switch(&[at]);
            return true;
        }
        let Some(first) = kin.into_iter().next() else { return false };
        let edge = behind::first_edge(cx, &first);
        self.put_behind(ui, cx, (Source::Here, Some(first), edge), (0, true));
        true
    }

    /// W. `false` when the font has no other style.
    pub fn switch_styles(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>) -> bool {
        let rows: Vec<usize> = self.behind.entries.iter().enumerate().filter(|(_, e)| follows(e, false)).map(|(at, _)| at).collect();
        if !rows.is_empty() {
            self.switch(&rows);
            return true;
        }
        let names: Vec<Arc<str>> = cx.view.doc.weights.iter().take(STYLES).map(|w| w.name.as_str().into()).collect();
        if names.len() < 2 {
            return false;
        }
        // The one on the canvas has its row too, for when another one is there.
        for name in names {
            if !self.put_behind(ui, cx, (Source::Style(name), None, Edge::Left), (1, false)) {
                break;
            }
        }
        true
    }

    /// U. `false` when the glyph is as it was saved.
    pub fn switch_saved(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>) -> bool {
        let row = self.behind.entries.iter().position(|e| follows(e, true));
        if !row.is_some_and(|at| self.seen(&[at])) {
            let now = cx.view.doc.font.glyph(&cx.focus.glyph).cloned();
            let was = cx.saved_font().and_then(|saved| saved.glyph(&cx.focus.glyph).cloned());
            if !now.zip(was).is_some_and(|(now, was)| !Arc::ptr_eq(&now, &was)) {
                return false;
            }
        }
        match row {
            Some(at) => self.switch(&[at]),
            None => {
                self.put_behind(ui, cx, (Source::Saved, None, Edge::Left), (3, false));
            }
        }
        true
    }
}
