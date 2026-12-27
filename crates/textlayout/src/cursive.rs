//! Cursive attachment from live anchors (rows `text.shaping`, `features.previewScope`): a glyph's
//! `entry` anchor is placed on the `exit` anchor of the glyph before it, so anchor edits show at
//! once, without compiling the features. The rules are those of the generated `curs` feature
//! (`glyphcraft_features::marks`) as shapers apply it:
//!
//! - `entry.x` joins `exit.x` only; of several pairs two glyphs have, the last by name counts.
//! - Glyphs of a left-to-right script join each other, and so do all others; a suffix ending in
//!   `.LTR` or `.RTL` stands for the script. Left to right the first glyph of a chain stands on the
//!   baseline, right to left the last one.
//! - A mark between two glyphs doesn't part them.
//! - The kerning of the two glyphs is added to the join.
//! - A composite has the anchors its components pass on.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use glyphcraft_components::propagate::effective_anchors_with;
use glyphcraft_glyphdata::{Category, GlyphData, SubCategory};
use glyphcraft_model::{Component, Font, Glyph, Layer, Shape};

/// The anchor a glyph's instroke starts at.
pub const ENTRY: &str = "entry";
/// The anchor a glyph's outstroke ends at.
pub const EXIT: &str = "exit";

/// Most layers looked at to find out whether the components of one pass on a cursive anchor; past
/// it they are taken to.
const MAX_LAYERS: usize = 256;

pub(crate) type Point = (f64, f64);
/// A lookup's place among the font's: by suffix, left to right before right to left.
pub(crate) type Lookup<'a> = (&'a str, bool);

/// The cursive anchors of a glyph's layer by suffix (empty, or from the dot), and how it takes part.
#[derive(Debug, Default)]
pub(crate) struct Ends {
    entry: BTreeMap<String, Point>,
    exit: BTreeMap<String, Point>,
    /// Whether the glyph's script runs left to right; `None` when nothing says so, and the run decides.
    ltr: Option<bool>,
    /// Joins reach across the glyph.
    pub(crate) mark: bool,
}

/// Where two glyphs meet, each point in its own glyph's coordinates.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Meeting<'a> {
    pub(crate) exit: Point,
    pub(crate) entry: Point,
    pub(crate) lookup: Lookup<'a>,
}

impl Meeting<'_> {
    /// The later of the two glyphs stands on the baseline, not the earlier.
    pub(crate) fn ends_on_baseline(&self) -> bool {
        self.lookup.1
    }
}

/// How the glyph of `before` and the glyph of `after` next to it join in a run.
pub(crate) fn meet<'a>(before: &'a Ends, after: &'a Ends, run_ltr: bool) -> Option<Meeting<'a>> {
    if after.mark {
        return None;
    }
    before.exit.iter().rev().find_map(|(suffix, exit)| {
        let entry = after.entry.get(suffix)?;
        let rtl = if suffix.ends_with(".LTR") {
            false
        } else if suffix.ends_with(".RTL") {
            true
        } else {
            let [a, b] = [before, after].map(|ends| ends.ltr.unwrap_or(run_ltr));
            if a != b {
                return None;
            }
            !a
        };
        Some(Meeting { exit: *exit, entry: *entry, lookup: (suffix, rtl) })
    })
}

/// Reads the [`Ends`] of the glyphs of a text, each layer once.
pub(crate) struct Reader<'f> {
    font: &'f Font,
    data: Option<GlyphData>,
    read: RefCell<HashMap<(String, String), Arc<Ends>>>,
}

impl<'f> Reader<'f> {
    pub(crate) fn new(font: &'f Font) -> Self {
        Self { font, data: GlyphData::new().ok(), read: RefCell::default() }
    }

    pub(crate) fn ends(&self, glyph: &Glyph, layer: Option<&Layer>) -> Arc<Ends> {
        let key = (glyph.name.to_string(), layer.map(|l| l.id.to_string()).unwrap_or_default());
        if let Some(kept) = self.read.borrow().get(&key) {
            return Arc::clone(kept);
        }
        let made = Arc::new(self.read(glyph, layer));
        self.read.borrow_mut().insert(key, Arc::clone(&made));
        made
    }

    fn read(&self, glyph: &Glyph, layer: Option<&Layer>) -> Ends {
        let mut ends = Ends { mark: self.is_mark(glyph), ..Ends::default() };
        let Some(layer) = layer else { return ends };
        let passed = (components(layer).next().is_some() && self.passes_on(layer))
            .then(|| effective_anchors_with(self.font, self.data.as_ref(), &glyph.name, &layer.id).ok())
            .flatten();
        match &passed {
            Some(anchors) => anchors.iter().for_each(|a| ends.take(&a.name, (a.x, a.y))),
            None => layer.anchors.iter().for_each(|a| ends.take(&a.name, (a.x, a.y))),
        }
        if !ends.entry.is_empty() || !ends.exit.is_empty() {
            ends.ltr = self.left_to_right(glyph);
        }
        ends
    }

    /// Whether `layer` or a layer its components show has a cursive anchor.
    fn passes_on(&self, layer: &Layer) -> bool {
        let mut open = vec![layer];
        let mut seen = 0usize;
        while let Some(layer) = open.pop() {
            seen += 1;
            if seen > MAX_LAYERS || layer.anchors.iter().any(|a| a.name.starts_with(ENTRY) || a.name.starts_with(EXIT)) {
                return true;
            }
            let bases = components(layer).filter_map(|c| self.font.glyph(&c.glyph));
            // Every layer of a base: which one a component shows depends on more than its master.
            open.extend(bases.flat_map(|g| g.layers.iter()).take(MAX_LAYERS));
        }
        false
    }

    /// The glyph class the export gives marks: joins skip them.
    fn is_mark(&self, glyph: &Glyph) -> bool {
        let info = &glyph.info;
        let known =
            (info.category.is_none() || info.sub_category.is_none()).then(|| self.data.as_ref().map(|d| d.lookup(&glyph.name, &glyph.unicodes)));
        let known = known.flatten();
        let category = match info.category.as_deref() {
            Some(stated) => stated == "Mark",
            None => known.as_ref().and_then(|k| k.category.as_ref()).is_some_and(|c| c.value == Category::Mark),
        };
        category
            && match info.sub_category.as_deref() {
                Some(stated) => matches!(stated, "Nonspacing" | "Spacing Combining"),
                None => known
                    .as_ref()
                    .and_then(|k| k.sub_category.as_ref())
                    .is_some_and(|s| matches!(s.value, SubCategory::Nonspacing | SubCategory::SpacingCombining)),
            }
    }

    /// Whether the glyph belongs to a left-to-right script: by its code points, else by what its name says (`a.swsh`), as
    /// the feature code reaches it from the letter it replaces.
    fn left_to_right(&self, glyph: &Glyph) -> Option<bool> {
        let data = self.data.as_ref()?;
        if glyph.unicodes.is_empty() {
            return data.lookup(&glyph.name, &[]).script.map(|s| !data.is_rtl_script(&s.value));
        }
        Some(glyph.unicodes.iter().any(|cp| {
            let scripted = data.unicode_script(*cp).is_some_and(|s| !matches!(s, "Common" | "Inherited" | "Unknown"));
            scripted && !data.bidi_class(*cp).is_rtl()
        }))
    }
}

fn components(layer: &Layer) -> impl Iterator<Item = &Component> {
    layer.shapes.iter().filter_map(|s| if let Shape::Component(c) = s { Some(c) } else { None })
}

impl Ends {
    /// A name given twice keeps its last place.
    fn take(&mut self, name: &str, (x, y): Point) {
        if !(x.is_finite() && y.is_finite()) {
            return;
        }
        let suffix = |plain: &str| name.strip_prefix(plain).filter(|rest| rest.is_empty() || rest.starts_with('.')).map(str::to_string);
        if let Some(suffix) = suffix(ENTRY) {
            self.entry.insert(suffix, (x, y));
        } else if let Some(suffix) = suffix(EXIT) {
            self.exit.insert(suffix, (x, y));
        }
    }
}

/// The item at the end of the way from `i` over the items that stand on others, shortening the way.
pub(crate) fn root(stands_on: &mut [usize], mut i: usize) -> usize {
    while let Some(on) = stands_on.get(i).copied().filter(|on| *on != i) {
        let next = stands_on.get(on).copied().unwrap_or(on);
        if let Some(way) = stands_on.get_mut(i) {
            *way = next;
        }
        i = next;
    }
    i
}
