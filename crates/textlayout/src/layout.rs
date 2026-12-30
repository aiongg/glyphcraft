//! Placing the items of a text: advances, kerning, lines and wrapping, the writing direction,
//! and hit testing.

use crate::upright::{self, Orientation};
use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::sync::Arc;

use glyphcraft_model::plist::Value;
use glyphcraft_model::{Font, Glyph, Layer, Master, metric};
use glyphcraft_spacing::kerning::{Contextual, Direction, KernError, KernIndex, Table};
use glyphcraft_spacing::metrics_source;

use crate::bidi::{self, Embedding};
use crate::cursive::{self, Ends, Meeting};
use crate::linebreak::{self, Break};
use crate::measure::{self, Measure};
use crate::shape::{Kern, On, PreviewShaper, Shaping, shape_items};
use crate::text::{Item, Text};

/// The master parameter that sets the distance between lines.
pub const LINE_HEIGHT_PARAM: &str = "EditView Line Height";
/// Lines wrap at this width unless the caller gives another.
pub const DEFAULT_LINE_WIDTH: f64 = 10_000.0;
/// Allowed line widths and line heights, in font units.
pub const LENGTH_RANGE: std::ops::RangeInclusive<f64> = 1.0..=1_000_000.0;
/// Allowed advances for a missing glyph.
pub const MISSING_ADVANCE_RANGE: std::ops::RangeInclusive<f64> = 0.0..=65_535.0;

/// How the layout applies kerning. Kerning and locked kerning lay text out the same way; they
/// differ in which shortcuts are live.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum KerningMode {
    None,
    #[default]
    Kerning,
    Locked,
}

impl KerningMode {
    pub const ALL: [KerningMode; 3] = [KerningMode::None, KerningMode::Kerning, KerningMode::Locked];

    pub fn name(self) -> &'static str {
        match self {
            KerningMode::None => "none",
            KerningMode::Kerning => "kerning",
            KerningMode::Locked => "locked",
        }
    }

    pub fn from_name(name: &str) -> Option<KerningMode> {
        KerningMode::ALL.into_iter().find(|m| m.name() == name)
    }

    /// Whether the layout applies kerning in this mode.
    pub fn shows_kerning(self) -> bool {
        self != KerningMode::None
    }
}

/// What [`layout`] does.
#[derive(Clone, Copy)]
pub struct Options<'a> {
    pub direction: Direction,
    pub kerning: KerningMode,
    /// The length at which lines wrap (columns, in vertical text).
    pub line_width: f64,
    /// The distance between lines (columns); `None` for [`line_height`].
    pub line_height: Option<f64>,
    /// One line without wrapping; line breaks take no room (the preview line).
    pub single_line: bool,
    /// The advance of a missing character or glyph; `None` for half the em.
    pub missing_advance: Option<f64>,
    /// The kerning index of this font revision; `None` builds one when kerning is shown.
    pub index: Option<&'a KernIndex>,
    /// Glyphs shown in another layer than their layer of the master: glyph name → layer id. The
    /// width and vertical metrics come from that layer, and its master decides the kerning as
    /// [`kerning_master`] says; a layer the glyph lacks is ignored.
    pub layers: Option<&'a BTreeMap<String, String>>,
    /// Items shown in another master than the text's: the index of the item → master id. It counts for whatever glyph the
    /// features make of the item, and before [`Options::layers`] and the item's own layer.
    pub masters: Option<&'a BTreeMap<usize, String>>,
    /// With `shaping`: the items the features don't join to the one before them.
    pub apart: Option<&'a BTreeSet<usize>>,
    /// Horizontal text only: order runs of the other direction by the Unicode Bidirectional
    /// Algorithm ([`crate::bidi`]), so a left-to-right word in right-to-left text keeps its
    /// letters in order. Off, every item follows `direction`.
    pub bidi: bool,
    /// With `bidi`: ranges of items with their own base direction.
    pub embeddings: &'a [Embedding],
    /// Edit View: the substitutions of the compiled preview font, applied before the items are
    /// placed ([`crate::shape`]). With `bidi`, each run is shaped in its own direction.
    pub shaping: Option<Shaping<'a>>,
    /// With `shaping` and `masters`: the shaper of a master, whose kerning in the font's code counts between two items that are
    /// both shown in it. `None` takes that of `shaping` everywhere.
    pub shapers: Option<&'a dyn Fn(&str) -> Option<&'a PreviewShaper>>,
    /// Edit View: attach each glyph's `entry` anchor to the `exit` anchor of the glyph before it in
    /// the same run, as the exported font does ([`crate::cursive`]). Not in vertical text.
    pub cursive: bool,
    /// Text Preview: lines break at the opportunities of the Unicode Line Breaking Algorithm
    /// ([`crate::linebreak`]), and a word wider than the line breaks between two clusters. Off,
    /// they break after the last space of the line, else before the glyph that overflows.
    pub break_opportunities: bool,
    /// Text Preview: the items are measured through the full preview font ([`crate::measure`])
    /// before lines break, so kerning and substitutions decide where a line ends. Measured items
    /// do not kern from the document's kerning, which the compiled font holds.
    pub measure: Option<Measure<'a>>,
    /// Vertical text only: columns as a page sets them. A letter of a script written across lies on its side and takes its
    /// width, spacing and kerning of the line ([`Layout::lies`]); an upright one takes its `.vert` glyph where the features
    /// give it no form for columns. Off, every item stands upright.
    pub page_columns: bool,
}

impl Default for Options<'_> {
    fn default() -> Self {
        Options {
            direction: Direction::Ltr,
            kerning: KerningMode::Kerning,
            line_width: DEFAULT_LINE_WIDTH,
            line_height: None,
            single_line: false,
            missing_advance: None,
            index: None,
            layers: None,
            masters: None,
            apart: None,
            bidi: false,
            embeddings: &[],
            shaping: None,
            shapers: None,
            cursive: false,
            break_opportunities: false,
            measure: None,
            page_columns: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum LayoutError {
    #[error("the font has no master `{0}`")]
    UnknownMaster(String),
    #[error("`{name}` must be a finite number in {range}, not {value}")]
    BadOption { name: &'static str, value: f64, range: String },
    #[error(transparent)]
    Kern(#[from] KernError),
}

/// One item as laid out. Coordinates are font units with y up; the first line's baseline (the
/// first column's centre, in vertical text) is at 0, and lines follow downwards (columns
/// leftwards).
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    /// The glyph drawn: a placeholder's resolved glyph; `None` for a line break, a missing
    /// character, a glyph the font lacks and a placeholder without a current glyph.
    pub glyph: Option<Arc<str>>,
    /// The glyph's origin.
    pub x: f64,
    pub y: f64,
    /// The advance along the line: the width, or the vertical width in vertical text.
    pub advance: f64,
    /// The distance along the line from its start to the start of this item's advance.
    pub offset: f64,
    /// The kerning applied between the previous item and this one; with [`Placed::cursive`], that of
    /// the glyph it is attached to and this one.
    pub kern: f64,
    /// The kerning is that of a context ([`glyphcraft_model::KernPattern`]), which counts here in place of the pair's.
    pub contextual: bool,
    pub line: usize,
    /// Shaping made this item several glyphs: the ones after [`Placed::glyph`], each with its
    /// origin.
    pub extra: Vec<(Arc<str>, f64, f64)>,
    /// The glyph is attached to the one before it by cursive attachment.
    pub cursive: bool,
    /// What cursive attachment moved this item along the line by, from where it stands by the
    /// advances; the kerning comes on top.
    pub joined: f64,
    /// The part of [`Placed::advance`] that the active features added to the width; zero in a line shaped whole ([`crate::shape_line`]).
    pub spacing: f64,
}

/// One line (column) of a layout.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    /// Its items, a closing line break included.
    pub items: Range<usize>,
    /// The baseline's y; in vertical text the column centre's x.
    pub baseline: f64,
    /// The length of its content along the line.
    pub length: f64,
}

/// A laid-out text: one [`Placed`] per item, in text order, and its lines.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub placed: Vec<Placed>,
    pub lines: Vec<Line>,
    pub direction: Direction,
    pub line_height: f64,
    /// The master's ascender: lines reach from it down by one line height.
    pub ascender: f64,
    /// Why some of the text could not be shaped (it is laid out by code point there).
    pub shaping_error: Option<String>,
    /// With [`Options::bidi`]: the UAX #9 level of every item, each line's trailing blanks reset
    /// to the paragraph's; `None` when every item runs in the layout's direction.
    pub levels: Option<Vec<u8>>,
    /// With [`Options::page_columns`]: whether each item lies on its side; else empty.
    pub lies: Vec<bool>,
    breaks: Vec<bool>,
}

impl Layout {
    /// The line (column) under a point: the first one before the text, the last one past it.
    pub fn line_at(&self, x: f64, y: f64) -> usize {
        let lh = self.line_height;
        let band = match self.direction {
            Direction::Ltr | Direction::Rtl => (self.ascender - y) / lh,
            Direction::Vertical => (0.5 * lh - x) / lh,
        };
        let last = self.lines.len().saturating_sub(1);
        if band.is_finite() && band > 0.0 { (band.floor() as usize).min(last) } else { 0 }
    }

    /// The cursor index nearest to a point: the line (column) under it, then the item boundary
    /// nearest along that line. The end of a wrapped line is the start of the next one, so the
    /// item at the index can stand on the line after [`Layout::line_at`]'s.
    pub fn hit(&self, x: f64, y: f64) -> usize {
        let along = match self.direction {
            Direction::Ltr => x,
            Direction::Rtl => -x,
            Direction::Vertical => -y,
        };
        let Some(line) = self.lines.get(self.line_at(x, y)) else { return 0 };
        if self.levels.is_some() {
            return self.hit_mixed(line, along);
        }
        for i in line.items.clone() {
            let (Some(p), Some(is_break)) = (self.placed.get(i), self.breaks.get(i)) else { break };
            if *is_break || along < p.offset + p.advance / 2.0 {
                return i;
            }
        }
        line.items.end
    }

    /// The direction item `i` reads in: its run's, which without [`Layout::levels`] is the
    /// layout's.
    pub fn run_direction(&self, i: usize) -> Direction {
        bidi::direction_at(self.direction, self.levels.as_ref().and_then(|l| l.get(i).copied()))
    }

    /// Whether two neighbouring items stand in one run, so that kerning applies between them:
    /// always without [`Layout::levels`], else when their levels are the same.
    pub fn same_run(&self, a: usize, b: usize) -> bool {
        self.levels.as_ref().is_none_or(|l| l.get(a) == l.get(b))
    }

    /// The items of line `line` as they stand from left to right (top to bottom in vertical text).
    pub fn visual_items(&self, line: usize) -> Vec<usize> {
        let Some(range) = self.lines.get(line).map(|l| l.items.clone()) else { return Vec::new() };
        let rtl = self.direction == Direction::Rtl;
        match &self.levels {
            Some(levels) => bidi::visual_order(range, levels, rtl),
            None if rtl => range.rev().collect(),
            None => range.collect(),
        }
    }

    /// Whether item `i` reads along the layout's direction (always, without bidi levels).
    pub(crate) fn follows_direction(&self, i: usize) -> bool {
        self.run_direction(i) == self.direction
    }

    /// The edge of item `i` along its line where a character typed before it stands: its start
    /// edge when it reads along the layout's direction, else its far edge.
    fn leading_edge(&self, i: usize) -> Option<f64> {
        let p = self.placed.get(i)?;
        Some(if self.follows_direction(i) { p.offset } else { p.offset + p.advance })
    }

    /// [`Layout::hit`] on a line with runs of both directions: the item nearest to `along` (the
    /// distance from the line's start edge in the layout's direction), then its nearer edge,
    /// which is the cursor before the item on its leading side and after it on its trailing side.
    /// A line break is never the target; a line without other items gives the cursor before it.
    fn hit_mixed(&self, line: &Line, along: f64) -> usize {
        let mut best: Option<(f64, f64, usize)> = None;
        for i in line.items.clone() {
            let (Some(p), Some(is_break)) = (self.placed.get(i), self.breaks.get(i)) else { break };
            if *is_break {
                continue;
            }
            let (lo, hi) = (p.offset, p.offset + p.advance);
            let distance = if along < lo {
                lo - along
            } else if along > hi {
                along - hi
            } else {
                0.0
            };
            if best.is_none_or(|(d, l, _)| distance < d || (distance == d && lo > l)) {
                best = Some((distance, lo, i));
            }
        }
        let Some((_, _, i)) = best else { return line.items.start };
        // Past either end of the line the cursor goes to the line's logical start or end (before
        // its closing line break), whichever run stands at that side.
        let content = line.items.clone().filter(|i| self.breaks.get(*i) == Some(&false)).filter_map(|i| self.placed.get(i));
        let (low, high) = content.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| (lo.min(p.offset), hi.max(p.offset + p.advance)));
        if along < low {
            return line.items.start;
        }
        if along > high {
            let closes = line.items.end.checked_sub(1).is_some_and(|l| self.breaks.get(l) == Some(&true));
            return line.items.end - usize::from(closes);
        }
        let Some(p) = self.placed.get(i) else { return line.items.end };
        let nearer_start = along < p.offset + p.advance / 2.0;
        if nearer_start == self.follows_direction(i) { i } else { i + 1 }
    }

    /// The cursor index one arrow key away, in logical order: forward is toward the end of the
    /// text, whatever the direction of the run the cursor stands in. The ends stay put.
    pub fn step(&self, index: usize, forward: bool) -> usize {
        let n = self.placed.len();
        if forward { index.saturating_add(1).min(n) } else { index.saturating_sub(1).min(n) }
    }

    /// Where the cursor at `index` stands: on the baseline (horizontal text) or on the column
    /// centre at the top of the next advance (vertical text). `index` is clamped to the text.
    pub fn caret(&self, index: usize) -> (f64, f64) {
        let (line, along) = match self.placed.get(index) {
            Some(p) => (p.line, self.leading_edge(index).filter(|_| self.levels.is_some()).unwrap_or(p.offset)),
            None => {
                let line = self.lines.len().saturating_sub(1);
                // With mixed runs the end of the text stands at the far end of its line in the
                // layout's direction, whichever run is there.
                let far = self.levels.is_some().then(|| {
                    let last = self.lines.last().map_or(0..0, |l| l.items.clone());
                    last.filter_map(|i| self.placed.get(i)).map(|p| p.offset + p.advance).fold(0.0, f64::max)
                });
                let along = far.unwrap_or_else(|| self.lines.last().map_or(0.0, |l| l.length));
                (line, along)
            }
        };
        let base = self.lines.get(line).map_or(0.0, |l| l.baseline);
        match self.direction {
            Direction::Ltr => (along, base),
            Direction::Rtl => (-along, base),
            Direction::Vertical => (base, -along),
        }
    }
}

/// The distance between lines in a master: its `EditView Line Height` parameter, else its
/// ascender minus its descender plus a tenth of the em.
pub fn line_height(font: &Font, master: &Master) -> f64 {
    let upm = f64::from(font.units_per_em);
    let param = master.params.get(LINE_HEIGHT_PARAM).and_then(|v| match v {
        Value::Number(n) => Some(n.value().as_f64()),
        Value::String(s) => s.as_str().trim().parse::<f64>().ok(),
        _ => None,
    });
    let computed = font.metric_pos(master, metric::ASCENDER, upm * 0.8) - font.metric_pos(master, metric::DESCENDER, -upm * 0.2) + upm * 0.1;
    [param, Some(computed)].into_iter().flatten().find(|h| LENGTH_RANGE.contains(h)).unwrap_or(upm * 1.1)
}

fn check(name: &'static str, value: f64, range: &std::ops::RangeInclusive<f64>) -> Result<f64, LayoutError> {
    if range.contains(&value) {
        Ok(value)
    } else {
        Err(LayoutError::BadOption { name, value, range: format!("{} to {}", range.start(), range.end()) })
    }
}

/// A glyph after the first of an item, with its own [`Metrics`].
struct ExtraGlyph {
    name: Arc<str>,
    advance: f64,
    width: f64,
    top: f64,
    moved: (f64, f64),
    /// The part of `advance` and `moved` that attached letters keep.
    kern: Kern,
    room: bool,
    on: Option<On>,
}

/// What one item contributes before line breaking.
struct Metrics {
    glyph: Option<Arc<str>>,
    /// The kerning id of the item's first glyph (its left side) and of its last glyph (its right
    /// side); they differ only when shaping made the item several glyphs.
    kern_id: Option<usize>,
    kern_last: Option<usize>,
    /// The masters, as indexes, that the first and the last glyph are shown in.
    master: usize,
    master_last: usize,
    /// The glyphs after the first, when shaping made the item several glyphs.
    extra: Vec<ExtraGlyph>,
    /// What features added to the advances, and moved the first glyph by.
    spacing: f64,
    moved: (f64, f64),
    /// The part of the first glyph's advance and of `moved` that attached letters keep: kerning after cursive attachment.
    kern: Kern,
    /// Of a shaped first glyph: whether it takes room, and the glyph the compiled font puts it on.
    room: bool,
    on: Option<On>,
    /// The compiled font shows a mark as the first glyph, on a letter or on none.
    mark: bool,
    /// Shaping merged the item's glyph into an earlier item's.
    merged: bool,
    /// The cursive anchors of the first glyph, whose `entry` counts, and of the last one, whose
    /// `exit` does; `None` where nothing is attached.
    ends: Option<(Arc<Ends>, Arc<Ends>)>,
    advance: f64,
    width: f64,
    /// From the glyph's origin up to the top of its vertical advance box.
    top: f64,
    lies: bool,
    is_break: bool,
    is_space: bool,
}

impl Metrics {
    /// The advance of the first glyph.
    fn first_advance(&self) -> f64 {
        self.advance - self.extra.iter().map(|e| e.advance).sum::<f64>()
    }

    /// The last glyph after the first that is no mark on another.
    fn last(&self) -> Option<&ExtraGlyph> {
        self.extra.iter().rfind(|e| e.on.is_none())
    }

    /// The advance of the last glyph.
    fn last_advance(&self) -> f64 {
        self.last().map_or(self.first_advance(), |e| e.advance)
    }

    /// What features moved the last glyph by.
    fn last_moved(&self) -> (f64, f64) {
        self.last().map_or(self.moved, |e| e.moved)
    }

    fn last_kern(&self) -> Kern {
        self.last().map_or(self.kern, |e| e.kern)
    }
}

fn finite_or_zero(v: f64) -> f64 {
    if v.is_finite() { v } else { 0.0 }
}

/// Moves the marks on no letter between item `i` and the one it kerns with by the kerning: a compiled font takes it from the
/// advance of the letter before them.
fn kern_marks_before(items: &[Metrics], placed: &mut [Placed], i: usize, by: f64) {
    for (m, p) in items.iter().zip(placed).take(i).rev() {
        let after = m.extra.iter().zip(&mut p.extra).rev().take_while(|(e, _)| !e.room);
        after.filter(|(e, _)| e.on.is_none()).for_each(|(_, (_, x, _))| *x += by);
        if m.extra.iter().any(|e| e.room) || !(m.merged || m.mark) {
            return;
        }
        if m.mark && m.on.is_none() {
            p.x += by;
        }
    }
}

/// Puts the marks on the glyphs the compiled font has them on, where those stand now.
fn put_on(items: &[Metrics], placed: &mut [Placed]) {
    // Where the glyphs with room stand, in the order of the text.
    let mut under: Vec<(f64, f64)> = Vec::new();
    for (m, p) in items.iter().zip(placed) {
        let first = (m.room, m.on, &mut p.x, &mut p.y);
        let more = m.extra.iter().zip(&mut p.extra).map(|(e, (_, x, y))| (e.room, e.on, x, y));
        for (room, on, x, y) in std::iter::once(first).chain(more) {
            match on {
                Some(on) => {
                    let base = under.len().checked_sub(on.back.saturating_add(1)).and_then(|at| under.get(at));
                    if let Some((base_x, base_y)) = base {
                        (*x, *y) = (base_x + on.x, base_y + on.y);
                    }
                }
                None if room => under.push((*x, *y)),
                None => {}
            }
        }
    }
}

/// The layer item `item` of `text` shows `glyph` in when it is picked: the item's own ([`Text::layer_of`]), else the one
/// `layers` names for the glyph. A layer the glyph lacks is ignored.
fn picked_layer<'f>(glyph: &'f Glyph, text: &Text, item: usize, layers: Option<&BTreeMap<String, String>>) -> Option<&'f Layer> {
    let find = |id: &str| glyph.layers.iter().find(|l| l.id == id);
    let own = text.layer_of(item, &glyph.name).and_then(find);
    own.or_else(|| layers.and_then(|l| l.get(&*glyph.name)).and_then(|id| find(id)))
}

/// The index of the master a picked layer belongs to, else `home`.
fn layer_home(font: &Font, layer: Option<&Layer>, home: usize) -> usize {
    layer.and_then(|l| font.masters.iter().position(|m| m.id == l.master)).unwrap_or(home)
}

/// The master item `item` of `text` shows its glyph in, when the text is laid out in `master` with [`Options::layers`]
/// `layers`. `None` when the font lacks `master`.
pub fn item_master<'f>(font: &'f Font, master: &str, text: &Text, layers: Option<&BTreeMap<String, String>>, item: usize) -> Option<&'f Master> {
    let home = font.masters.iter().position(|m| m.id == master)?;
    let name = match text.items().get(item) {
        Some(Item::Glyph { name, .. }) => Some(&**name),
        Some(Item::Placeholder) => text.current_glyph(),
        Some(Item::Missing(_) | Item::LineBreak) | None => None,
    };
    let shown = name.and_then(|n| font.glyph(n)).map_or(home, |g| layer_home(font, picked_layer(g, text, item, layers), home));
    font.masters.get(shown)
}

/// The master whose kerning [`layout()`] applies between the neighbouring items `first` and `second` of `text` (logical
/// order): the [`item_master`] of both when it is the same, else `master`. `None` when the font lacks `master`.
pub fn kerning_master<'f>(
    font: &'f Font,
    master: &str,
    text: &Text,
    layers: Option<&BTreeMap<String, String>>,
    first: usize,
    second: usize,
) -> Option<&'f Master> {
    let of = |item| item_master(font, master, text, layers, item);
    match (of(first), of(second)) {
        (Some(a), Some(b)) if a.id == b.id => Some(a),
        _ => font.masters.iter().find(|m| m.id == master),
    }
}

/// The kerning context that applies between the neighbouring items `first` and `second` of `text` (logical order) in
/// `master`, as [`layout()`] applies it to text of one `direction` without substitutions and marks.
pub fn contextual_kerning<'i>(
    index: &'i KernIndex,
    direction: Direction,
    master: &str,
    text: &Text,
    first: usize,
    second: usize,
) -> Option<Contextual<'i>> {
    let glyph = |item: Option<usize>| text.item_glyph(item?).and_then(|name| index.glyph_id(name));
    index.table(direction, master).ok()?.contextual(
        glyph(Some(first))?,
        glyph(Some(second))?,
        &|n| glyph(first.checked_sub(n.saturating_add(1))),
        &|n| glyph(second.checked_add(n.saturating_add(1))),
    )
}

/// Lays `text` out in `master`. Widths and vertical metrics come from an item's own layer
/// ([`Text::layer_of`]), else the layer `options.layers` picks for a glyph, else from the master whose metrics `master` shows (linked
/// metrics); placeholders show the text's current glyph.
pub fn layout(font: &Font, master: &str, text: &Text, options: &Options<'_>) -> Result<Layout, LayoutError> {
    let drawn = font.masters.iter().find(|m| m.id == master).ok_or_else(|| LayoutError::UnknownMaster(master.to_string()))?;
    let source = metrics_source(font, master).unwrap_or(drawn);
    let upm = f64::from(font.units_per_em);
    let width_limit = check("lineWidth", options.line_width, &LENGTH_RANGE)?;
    let lh = match options.line_height {
        Some(h) => check("lineHeight", h, &LENGTH_RANGE)?,
        None => line_height(font, drawn),
    };
    let missing = check("missingAdvance", options.missing_advance.unwrap_or(upm * 0.5), &MISSING_ADVANCE_RANGE)?;
    let direction = options.direction;
    let (asc, desc) = font.column_em(source);

    let built;
    let index = match (options.kerning.shows_kerning(), options.index) {
        (false, _) => None,
        (true, Some(index)) => Some(index),
        (true, None) => {
            built = KernIndex::new(font);
            Some(&built)
        }
    };
    let home = font.masters.iter().position(|m| m.id == master).unwrap_or(0);
    let table: Option<Table<'_>> = index.map(|i| i.table(direction, master)).transpose()?;
    let mut levels = (options.bidi && direction != Direction::Vertical)
        .then(|| {
            let chars: Vec<char> = text.items().iter().map(|item| bidi::char_of(font, item, text.current_glyph())).collect();
            bidi::levels(text.items(), &chars, direction == Direction::Rtl, options.embeddings)
        })
        .flatten();
    // A run of the other direction kerns from that direction's table.
    let columns = options.page_columns && direction == Direction::Vertical;
    // A letter that lies on its side in a column kerns as in a line.
    let opposite = if direction == Direction::Ltr { Direction::Rtl } else { Direction::Ltr };
    let other: Option<Table<'_>> = match index {
        Some(i) if levels.is_some() || columns => Some(i.table(opposite, master)?),
        _ => None,
    };
    let stands: Vec<Orientation> = if columns {
        text.items().iter().map(|item| upright::orientation(bidi::char_of(font, item, text.current_glyph()))).collect()
    } else {
        Vec::new()
    };
    // The items whose run is shaped as a line and turned.
    let turned: Vec<bool> = stands.iter().map(|stands| *stands == Orientation::Sideways).collect();

    let current = text.current_glyph().and_then(|n| font.glyph(n).map(|g| (Arc::<str>::from(n), g)));
    let reader = (options.cursive && direction != Direction::Vertical).then(|| cursive::Reader::new(font));
    let metrics_of = |name: Arc<str>, glyph: &Glyph, item: usize| {
        // In a column: the glyph's form for columns where the features gave none, and whether it lies on its side.
        let typed = columns
            && match text.items().get(item) {
                Some(Item::Glyph { name: typed, .. }) => **typed == *name,
                Some(Item::Placeholder) => current.as_ref().is_some_and(|(current, _)| *current == name),
                _ => false,
            };
        let form = typed.then(|| format!("{name}.vert")).and_then(|form| font.glyph(&form).map(|glyph| (Arc::<str>::from(form), &**glyph)));
        let (name, glyph) = form.unwrap_or((name, glyph));
        let lies = !name.ends_with(".vert")
            && match stands.get(item) {
                Some(Orientation::Sideways) => true,
                Some(Orientation::TurnsWithout) => typed,
                Some(Orientation::Upright) | None => false,
            };
        let own = options.masters.and_then(|masters| masters.get(&item)).and_then(|id| font.masters.iter().position(|m| m.id == *id));
        let (picked, home) = match own.and_then(|own| font.masters.get(own)) {
            Some(master) => {
                let source = metrics_source(font, &master.id).unwrap_or(master);
                (glyph.layer(&source.id).or_else(|| glyph.layer(&master.id)), own.unwrap_or(home))
            }
            None => {
                let picked = picked_layer(glyph, text, item, options.layers);
                (picked, layer_home(font, picked, home))
            }
        };
        let layer = picked.or_else(|| glyph.layer(&source.id)).or_else(|| glyph.layer(master));
        // Without a layer, the one that the first thing drawn there gets.
        let missing = || font.masters.get(home).and_then(|own| glyphcraft_components::undrawn::stand_in(font, None, glyph, &own.id));
        let width = finite_or_zero(layer.map(|l| l.width).or_else(|| missing().map(|l| l.width)).unwrap_or(0.0));
        let vo = finite_or_zero(layer.and_then(|l| l.info.vert_origin).unwrap_or(0.0));
        let vw = finite_or_zero(layer.and_then(|l| l.info.vert_width).unwrap_or(asc - desc));
        let advance = if direction == Direction::Vertical && !lies { vw } else { width };
        let kern_id = index.and_then(|i| i.glyph_id(&name));
        let is_space = glyph.unicodes.first().is_some_and(|u| char::from_u32(*u).is_some_and(char::is_whitespace));
        let ends = reader.as_ref().map(|r| r.ends(glyph, layer)).map(|e| (Arc::clone(&e), e));
        Metrics {
            glyph: Some(name),
            kern_id,
            kern_last: kern_id,
            master: home,
            master_last: home,
            extra: Vec::new(),
            spacing: 0.0,
            moved: (0.0, 0.0),
            kern: Kern::default(),
            room: false,
            mark: false,
            on: None,
            merged: false,
            ends,
            advance,
            width,
            top: if lies { 0.0 } else { asc - vo },
            lies,
            is_break: false,
            is_space,
        }
    };
    let blank = |is_break: bool, advance: f64, is_space: bool| Metrics {
        glyph: None,
        kern_id: None,
        kern_last: None,
        master: home,
        master_last: home,
        extra: Vec::new(),
        spacing: 0.0,
        moved: (0.0, 0.0),
        kern: Kern::default(),
        room: false,
        mark: false,
        on: None,
        merged: false,
        ends: None,
        advance,
        width: advance,
        top: 0.0,
        lies: false,
        is_break,
        is_space,
    };
    // In a column, a character the font lacks that stands upright takes the height of a letter.
    let lacking = |at: usize| if columns && stands.get(at) != Some(&Orientation::Sideways) { asc - desc } else { missing };
    let mut items: Vec<Metrics> = text
        .items()
        .iter()
        .enumerate()
        .map(|(at, item)| match item {
            Item::Glyph { name, typed } => match font.glyph(name) {
                Some(g) => {
                    let mut m = metrics_of(name.clone(), g, at);
                    m.is_space |= typed.is_some_and(char::is_whitespace);
                    m
                }
                None => blank(false, lacking(at), false),
            },
            Item::Placeholder => match &current {
                Some((name, g)) => metrics_of(name.clone(), g, at),
                None => blank(false, lacking(at), false),
            },
            // The carriage return of a `\r\n` in Text Preview.
            Item::Missing('\r') => blank(false, 0.0, true),
            Item::Missing(c) => blank(false, lacking(at), c.is_whitespace()),
            Item::LineBreak => blank(true, 0.0, false),
        })
        .collect();

    // Shaping: an item shows the glyphs the preview font's substitutions give it.
    let mut shaping_error = None;
    if let Some(shaping) = options.shaping.as_ref() {
        let kerned = options.kerning.shows_kerning();
        let shaped = shape_items(font, text, (direction, levels.as_deref(), &turned), options.apart, shaping, kerned);
        // As the pairs of the table: two neighbours in one master kern in that, any others in the text's.
        let mut in_own: BTreeMap<&str, Arc<_>> = BTreeMap::new();
        if let (Some(masters), Some(shapers), true) = (options.masters, options.shapers, kerned) {
            for id in masters.values().map(String::as_str) {
                if !in_own.contains_key(id)
                    && let Some(shaper) = shapers(id).filter(|own| !std::ptr::eq(*own, shaping.shaper))
                {
                    in_own.insert(
                        id,
                        shape_items(font, text, (direction, levels.as_deref(), &turned), options.apart, &Shaping { shaper, ..*shaping }, kerned),
                    );
                }
            }
        }
        let own_kern = |at: usize, k: usize, glyph: &str| -> Option<Kern> {
            let masters = options.masters.filter(|_| !in_own.is_empty())?;
            let id = masters.get(&at).filter(|id| masters.get(&at.saturating_add(1)) == Some(*id))?;
            let own = in_own.get(id.as_str())?.0.get(at)?.as_ref()?.get(k)?;
            (*own.name == *glyph).then_some(own.kern)
        };
        shaping_error.clone_from(&shaped.1);
        for (at, (m, glyphs)) in items.iter_mut().zip(&shaped.0).enumerate() {
            let Some(glyphs) = glyphs else { continue };
            let mut found = glyphs.iter().enumerate().filter_map(|(k, shaped)| {
                let m = metrics_of(shaped.name.clone(), font.glyph(&shaped.name)?, at);
                // A mark on a letter takes no room.
                let kern = own_kern(at, k, &shaped.name).unwrap_or(shaped.kern);
                let added = shaped.spacing + kern.spacing;
                let (advance, spacing) = if shaped.on.is_some() { (0.0, 0.0) } else { (m.advance + added, added) };
                let moved = (shaped.moved.0 + kern.moved.0, shaped.moved.1 + kern.moved.1);
                let kern = if kern.after_joining { kern } else { Kern::default() };
                Some(Metrics { advance, spacing, moved, kern, room: shaped.room, mark: !shaped.room, on: shaped.on, ..m })
            });
            let Some(mut first) = found.next() else {
                *m = Metrics { merged: true, ..blank(false, 0.0, false) };
                continue;
            };
            first.is_space = m.is_space;
            for more in found {
                first.advance += more.advance;
                first.spacing += more.spacing;
                // The next letter kerns with the letter and joins it, not a mark after it.
                if !more.mark && more.on.is_none() {
                    first.kern_last = more.kern_id;
                    first.master_last = more.master_last;
                    if let (Some((_, last)), Some((_, of))) = (&mut first.ends, more.ends) {
                        *last = of;
                    }
                }
                if let Some(name) = more.glyph {
                    let Metrics { advance, width, top, moved, kern, room, on, .. } = more;
                    first.extra.push(ExtraGlyph { name, advance, width, top, moved, kern, room, on });
                }
            }
            *m = first;
        }
    }
    // Text Preview: break opportunities, and the items measured by shaping.
    let opportunities: Option<Vec<Break>> =
        (options.break_opportunities || options.measure.is_some()).then(|| linebreak::item_opportunities(text.items()));
    let mut measured: Vec<bool> = Vec::new();
    let mut joined: Vec<bool> = Vec::new();
    if let (Some(m), Some(breaks)) = (options.measure.as_ref(), opportunities.as_deref()) {
        let shaped = measure::measure(font, master, text.items(), levels.as_deref(), direction, breaks, m);
        if shaping_error.is_none() {
            shaping_error = shaped.error;
        }
        for (item, advance) in items.iter_mut().zip(&shaped.advances) {
            if let Some(a) = advance {
                item.advance = finite_or_zero(f64::from(*a));
                // In vertical text the width only centres the glyph in its column.
                if direction != Direction::Vertical {
                    item.width = item.advance;
                }
            }
        }
        measured = shaped.advances.iter().map(Option::is_some).collect();
        joined = shaped.joined;
    }
    // The nearest item before each one that is not merged into another and no mark: kerning and cursive attachment reach
    // across a ligature's merged components and across marks, those the font puts on no letter among them.
    let mut before: Vec<Option<usize>> = Vec::with_capacity(items.len());
    let mut last = None;
    for (i, m) in items.iter().enumerate() {
        before.push(last);
        if !m.merged && !m.mark && m.on.is_none() {
            last = Some(i);
        }
    }
    // Items shown in another master than the text's kern among themselves in that master.
    let mut tables: BTreeMap<usize, [Option<Table<'_>>; 2]> = BTreeMap::from([(home, [table, other])]);
    for m in &items {
        if let (Some(index), Entry::Vacant(free), Some(master)) = (index, tables.entry(m.master), font.masters.get(m.master)) {
            let of = |d: Direction| index.table(d, &master.id).ok();
            free.insert([of(direction), other.and_then(|_| of(opposite))]);
        }
    }

    // The cursive attachment of item `i`: the item it is attached to, the nearest one before it that is no mark, in the
    // same run, and where the two meet. Shaped widths hold the compiled attachment already.
    let attachment = |i: usize, levels: Option<&[u8]>| -> Option<(usize, Meeting<'_>)> {
        let item = items.get(i)?;
        let (entry, _) = item.ends.as_ref()?;
        if measured.get(i).copied().unwrap_or(false) {
            return None;
        }
        let level = |k: usize| levels.and_then(|l| l.get(k).copied());
        let mut p = before.get(i).copied().flatten()?;
        loop {
            if level(p) != level(i) {
                return None;
            }
            let (_, exit) = items.get(p)?.ends.as_ref()?;
            if !exit.mark {
                let run_ltr = bidi::direction_at(direction, level(i)) == Direction::Ltr;
                return cursive::meet(exit, entry, run_ltr).map(|met| (p, met));
            }
            p = before.get(p).copied().flatten()?;
        }
    };
    // The glyphs a kerning context is looked for in: every glyph of the text in order but marks, which the kerning skips,
    // `None` where a line ends or a glyph is missing, each with its item, and the places of each item's first and last
    // glyph. A wrapped line reaches on into the next one.
    let mut letters: Vec<(Option<usize>, usize)> = Vec::new();
    let mut place: Vec<Option<(usize, usize)>> = Vec::new();
    if index.is_some_and(KernIndex::has_contexts) {
        for (at, m) in items.iter().enumerate() {
            let first = letters.len();
            if !m.merged && !m.mark {
                letters.push((m.kern_id, at));
                letters.extend(m.extra.iter().filter(|e| e.room).map(|e| (index.and_then(|i| i.glyph_id(&e.name)), at)));
            }
            place.push((!m.mark).then(|| (first, letters.len().saturating_sub(1))));
        }
    }
    // Kerning between item `i` and the one before it, when both are glyphs (and, with bidi, at
    // the same level: two such items stand side by side in the same run), and whether a context
    // gave it. An attached item kerns with the one it is attached to.
    let kern = |i: usize, levels: Option<&[u8]>| -> (f64, bool) {
        const NONE: (f64, bool) = (0.0, false);
        if items.get(i).is_some_and(|m| m.on.is_some()) {
            return NONE;
        }
        let attached = attachment(i, levels).map(|(p, _)| p);
        let Some(p) = attached.or(if options.shaping.is_some() { before.get(i).copied().flatten() } else { i.checked_sub(1) }) else { return NONE };
        // The shaped widths hold the compiled kerning already.
        if measured.get(i).copied().unwrap_or(false) && measured.get(p).copied().unwrap_or(false) {
            return NONE;
        }
        let (Some(first), Some(second)) = (items.get(p), items.get(i)) else { return NONE };
        let shown = if first.master_last == second.master { second.master } else { home };
        let Some([table, other]) = tables.get(&shown).copied() else { return NONE };
        let table = match levels {
            None => table,
            Some(levels) => {
                let level = levels.get(i);
                if levels.get(p) != level {
                    None
                } else if level.is_some_and(|l| (l % 2 == 1) == (direction == Direction::Rtl)) {
                    table
                } else {
                    other
                }
            }
        };
        // Between an upright letter and one on its side no pair applies.
        let table = match (first.lies, second.lies) {
            (false, false) => table,
            (true, true) => other,
            _ => None,
        };
        match (table, first.kern_last, second.kern_id) {
            (Some(t), Some(a), Some(b)) => {
                // Letters of another run are shaped apart from these.
                let level = |item: usize| levels.and_then(|levels| levels.get(item));
                let from = |at: Option<usize>| letters.get(at?).filter(|(_, item)| level(*item) == level(i)).and_then(|(id, _)| *id);
                let context = match (place.get(p).copied().flatten(), place.get(i).copied().flatten()) {
                    (Some((_, left)), Some((right, _))) => {
                        t.contextual(a, b, &|n| from(left.checked_sub(n.saturating_add(1))), &|n| from(right.checked_add(n.saturating_add(1))))
                    }
                    _ => None,
                };
                match context {
                    Some(c) => (finite_or_zero(c.value), true),
                    None => (t.lookup(a, b).map_or(0.0, |applied| finite_or_zero(applied.value)), false),
                }
            }
            _ => NONE,
        }
    };
    let kerns: Vec<(f64, bool)> = (0..items.len()).map(|i| kern(i, levels.as_deref())).collect();
    // The shift along the run that puts item `i`'s entry anchor on the exit anchor it is attached to, both as drawn, on a
    // line that begins with item `start` and has the kerning `used`.
    let shift = |i: usize, start: usize, levels: Option<&[u8]>, used: &[(f64, bool)]| -> f64 {
        let Some((p, met)) = attachment(i, levels).filter(|(p, _)| *p >= start) else { return 0.0 };
        let (Some(first), Some(second)) = (items.get(p), items.get(i)) else { return 0.0 };
        // What lies between the two: marks, and the merged parts of a ligature.
        let between: f64 = (p + 1..i).map(|k| items.get(k).map_or(0.0, |m| m.advance) + used.get(k).map_or(0.0, |u| u.0)).sum();
        // Where the two would meet without the kerning that comes after.
        let (before, after) = (first.last_kern(), second.kern);
        let (exit, entry) = (met.exit.0 + first.last_moved().0 - before.moved.0, met.entry.0 + second.moved.0 - after.moved.0);
        let (first, second) = (first.last_advance() - before.spacing, second.first_advance() - after.spacing);
        let ltr = bidi::direction_at(direction, levels.and_then(|l| l.get(i).copied())) == Direction::Ltr;
        finite_or_zero(if ltr { exit - entry - first - between } else { entry - exit - second - between })
    };

    // Lines: greedy. A line breaks after the last space of a line that overflows, else before the
    // glyph that overflows; with break opportunities, at the last opportunity, else before the
    // cluster that overflows. A line keeps at least one item (one cluster), and a space may hang
    // past the width.
    let n = items.len();
    let wrap = !options.single_line;
    let breaks = opportunities.as_deref();
    // Whether item `i` belongs to the cluster of the item before it.
    let continues = |i: usize| i.checked_sub(1).and_then(|p| breaks?.get(p)) == Some(&Break::Never) || joined.get(i).copied().unwrap_or(false);
    let mut offsets = vec![0.0; n];
    let mut used = vec![(0.0, false); n];
    let mut shifts = vec![0.0f64; n];
    let mut line_of = vec![0usize; n];
    let mut lines: Vec<(Range<usize>, f64)> = Vec::new();
    let (mut i, mut start, mut pen, mut last_space) = (0usize, 0usize, 0.0f64, None::<usize>);
    // With break opportunities: where the line may last end, and where the cluster of the last
    // item placed begins.
    let (mut last_opportunity, mut cluster) = (None::<usize>, 0usize);
    while let Some(m) = items.get(i) {
        if m.is_break && wrap {
            if let (Some(o), Some(l)) = (offsets.get_mut(i), line_of.get_mut(i)) {
                *o = pen;
                *l = lines.len();
            }
            lines.push((start..i + 1, pen));
            (start, pen, last_space, last_opportunity) = (i + 1, 0.0, None, None);
            i += 1;
            continue;
        }
        let kern = if i == start { (0.0, false) } else { kerns.get(i).copied().unwrap_or((0.0, false)) };
        let moved = if i == start { 0.0 } else { shift(i, start, levels.as_deref(), &used) };
        let k = kern.0 + moved;
        let end = pen + k + m.advance;
        if wrap && end > width_limit && i > start && !m.is_space {
            let b = match breaks {
                None => last_space.map_or(i, |s| s + 1),
                Some(_) => last_opportunity.unwrap_or(if continues(i) { cluster } else { i }),
            };
            if b > start {
                let length = b.checked_sub(1).and_then(|p| Some(offsets.get(p)? + items.get(p)?.advance)).unwrap_or(pen);
                lines.push((start..b, length));
                (start, pen, last_space, last_opportunity) = (b, 0.0, None, None);
                i = b;
                continue;
            }
        }
        if let (Some(o), Some(u), Some(s), Some(l)) = (offsets.get_mut(i), used.get_mut(i), shifts.get_mut(i), line_of.get_mut(i)) {
            *o = pen + k;
            *u = kern;
            *s = moved;
            *l = lines.len();
        }
        pen = end;
        if m.is_space {
            last_space = Some(i);
        }
        if i == start || !continues(i) {
            cluster = i;
        }
        match breaks.and_then(|b| b.get(i)) {
            Some(Break::Allowed) => last_opportunity = Some(i + 1),
            // A hard break other than a line break item (U+2028, a vertical tab).
            Some(Break::Mandatory) if wrap => {
                lines.push((start..i + 1, pen));
                (start, pen, last_space, last_opportunity) = (i + 1, 0.0, None, None);
            }
            _ => {}
        }
        i += 1;
    }
    lines.push((start..n, pen));

    // With bidi, each line's trailing blanks take the paragraph's level, which only the line
    // breaks above decide; their kerns are looked up again from those levels, so every kern
    // stands between two glyphs of the same run. Then the items move to their visual order, a
    // kern between the two glyphs it was looked up for (side by side, in either order), and the
    // line's length is the sum of its advances and kerns as placed.
    if let Some(levels) = levels.as_mut() {
        let rtl = direction == Direction::Rtl;
        let blank: Vec<bool> = items.iter().map(|m| m.is_space || m.is_break).collect();
        for (range, length) in &mut lines {
            let trailing = bidi::reset_trailing(range.clone(), levels, &blank, rtl);
            for i in trailing.max(range.start + 1)..range.end {
                if let Some(u) = used.get_mut(i) {
                    *u = kern(i, Some(levels));
                }
                let moved = shift(i, range.start, Some(levels), &used);
                if let Some(s) = shifts.get_mut(i) {
                    *s = moved;
                }
            }
            let order = bidi::visual_order(range.clone(), levels, rtl);
            let mut along = 0.0;
            let mut prev: Option<usize> = None;
            for &i in &order {
                let gap_before = |k: usize| used.get(k).map_or(0.0, |u| u.0) + shifts.get(k).copied().unwrap_or(0.0);
                let gap = match prev {
                    Some(a) if a + 1 == i => gap_before(i),
                    Some(a) if i + 1 == a => gap_before(a),
                    _ => 0.0,
                };
                along += gap;
                if let Some(o) = offsets.get_mut(i) {
                    *o = along;
                }
                along += items.get(i).map_or(0.0, |m| m.advance);
                prev = Some(i);
            }
            *length = along;
            if rtl {
                for &i in &order {
                    let advance = items.get(i).map_or(0.0, |m| m.advance);
                    if let Some(o) = offsets.get_mut(i) {
                        *o = along - *o - advance;
                    }
                }
            }
        }
    }

    // `+ 0.0` keeps the first line at 0 rather than −0.
    let base = |line: usize| -(line as f64 * lh) + 0.0;
    // Attached glyphs stand as high as their anchors ask, chain by chain. The glyph on the baseline is
    // the one a shaper leaves there: each lookup in turn hangs one glyph of a pair on the other, with
    // all that was hung on it before.
    let mut heights = vec![0.0f64; n];
    let mut attached = vec![false; n];
    let mut hung: Vec<(cursive::Lookup<'_>, usize, usize)> = Vec::new();
    for i in 0..n {
        let line = line_of.get(i).and_then(|l| lines.get(*l)).map_or(0, |(r, _)| r.start);
        let Some((p, met)) = attachment(i, levels.as_deref()).filter(|(p, _)| *p >= line) else { continue };
        let from = heights.get(p).copied().unwrap_or(0.0);
        if let (Some(h), Some(a)) = (heights.get_mut(i), attached.get_mut(i)) {
            *h = finite_or_zero(from + met.exit.1 - met.entry.1);
            *a = true;
        }
        let (stands, hangs) = if met.ends_on_baseline() { (i, p) } else { (p, i) };
        hung.push((met.lookup, stands, hangs));
    }
    hung.sort_by_key(|(lookup, ..)| *lookup);
    let mut stands_on: Vec<usize> = (0..n).collect();
    for (_, stands, hangs) in hung {
        let (stands, hangs) = (cursive::root(&mut stands_on, stands), cursive::root(&mut stands_on, hangs));
        if let Some(on) = stands_on.get_mut(hangs) {
            *on = stands;
        }
    }
    // A feature that moved a glyph up or down moves the chain it carries, not a glyph that hangs.
    let rises: Vec<f64> = (0..n)
        .map(|i| {
            let root = cursive::root(&mut stands_on, i);
            let moved = |k: usize| items.get(k).map_or(0.0, |m| m.moved.1 - m.kern.moved.1);
            let drawn = |k: usize| heights.get(k).copied().unwrap_or(0.0) - moved(k);
            if root == i { 0.0 } else { finite_or_zero(drawn(i) - drawn(root)) }
        })
        .collect();
    let mut placed: Vec<Placed> = items
        .iter()
        .zip(offsets.iter().zip(used.iter()).zip(line_of.iter()))
        .zip(rises.iter().zip(attached.iter()).zip(shifts.iter()))
        .enumerate()
        .map(|(i, ((m, ((offset, (kern, contextual)), line)), ((rise, cursive), joined)))| {
            let (x, y) = match direction {
                Direction::Ltr => (*offset, base(*line) + rise),
                Direction::Rtl => (-offset - m.advance, base(*line) + rise),
                Direction::Vertical => (base(*line) - m.width / 2.0, -offset - m.top),
            };
            // The first glyph of several stands at the start of the item's advance as the item
            // reads: on the right in a right-to-left run, at the top in vertical text.
            let reads = bidi::direction_at(direction, levels.as_ref().and_then(|l| l.get(i).copied()));
            let first_advance = m.first_advance();
            let (x, y) = match reads {
                Direction::Rtl if !m.extra.is_empty() => (x + m.advance - first_advance, y),
                _ => (x, y),
            };
            let mut along = first_advance;
            let extra = m
                .extra
                .iter()
                .map(|e| {
                    let at = match reads {
                        Direction::Ltr => (x + along, y),
                        Direction::Rtl => (x - along + first_advance - e.advance, y),
                        // Each glyph is centred in the column and hangs from its own top.
                        Direction::Vertical => (base(*line) - e.width / 2.0, -offset - along - e.top),
                    };
                    along += e.advance;
                    (e.name.clone(), at.0 + e.moved.0, at.1 + e.moved.1)
                })
                .collect();
            let (x, y) = (x + m.moved.0, y + m.moved.1);
            Placed {
                glyph: m.glyph.clone(),
                x,
                y,
                advance: m.advance,
                offset: *offset,
                kern: *kern,
                contextual: *contextual,
                line: *line,
                extra,
                cursive: *cursive,
                joined: *joined,
                spacing: m.spacing,
            }
        })
        .collect();
    if direction != Direction::Vertical {
        for (i, (by, _)) in used.iter().enumerate().filter(|(_, (by, _))| *by != 0.0) {
            let rtl = bidi::direction_at(direction, levels.as_ref().and_then(|l| l.get(i).copied())) == Direction::Rtl;
            kern_marks_before(&items, &mut placed, i, if rtl { -by } else { *by });
        }
    }
    put_on(&items, &mut placed);
    let lines = lines.into_iter().enumerate().map(|(l, (items, length))| Line { items, baseline: base(l), length }).collect();
    let ascender = font.metric_pos(drawn, metric::ASCENDER, upm * 0.8);
    let breaks = items.iter().map(|m| m.is_break && wrap).collect();
    let lies = if columns { items.iter().map(|m| m.lies).collect() } else { Vec::new() };
    Ok(Layout { placed, lines, direction, line_height: lh, ascender, shaping_error, levels, lies, breaks })
}
