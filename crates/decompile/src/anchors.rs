//! Mark attachment read back into anchors when a compiled font is opened
//! (`open.reconstructsFeatures`, `open.alignsCompositeMetrics`).
//!
//! The GPOS lookups of the `mark`, `mkmk`, `abvm`, `blwm` and `curs` features are read:
//! mark-to-base, mark-to-ligature, mark-to-mark and cursive attachment, extension lookups read
//! through. Each mark class becomes an anchor name, and every glyph gets the anchors the class
//! gives it:
//!
//! - a base `top`, the marks of the class `_top`;
//! - a mark other marks attach to (mark-to-mark) `top` beside its own `_top`;
//! - ligature component N `top_N`; trailing components with no anchor get `_N`, so the
//!   ligature keeps its component count;
//! - cursive attachment `entry` and `exit`.
//!
//! Compiled fonts keep no class names. A class whose marks already carry a name from an earlier
//! lookup (the same glyph at the same position) takes that name, so a mark-to-mark class meets
//! the mark-to-base class of the same marks; only when both have the same marks at the same
//! positions, since the mark writer attaches every mark of a name to every glyph with that anchor.
//! Any other class is `top` when the mean height of its
//! attachment points is at least half the x-height, `bottom` below that, and `m1`, `m2`… once
//! that name is taken.
//!
//! A lookup is given back as anchors only when the mark writer regenerates the same attachment
//! from them: the lookup flags are ones the writer uses too (none for mark-to-base and
//! mark-to-ligature; none, or a mark filtering set holding exactly the lookup's glyphs, for
//! mark-to-mark; ignore marks for cursive), each glyph has one role (base, ligature or mark)
//! across the lookups, each glyph has one position per anchor name, no glyph is in two classes of
//! one lookup, every class of one anchor name has the same marks (the writer attaches all marks of
//! a name to all its bases), a cursive lookup has the direction of its glyphs' code points, and no
//! language of a script positions marks with other lookups than the rest of the script. A base that `GDEF` classes
//! as a ligature, and that no mark-to-ligature lookup names, is read as a ligature of one component (`top_1`), since
//! the writer puts marks on such a glyph no other way.
//!
//! What the writer makes also has to win where the lookup won ([`Found::regenerated`]): when two lookups place one
//! mark on one glyph, the later one counts, and the writer's lookups are in the order of their names, at the place of
//! the first one left out. And a glyph is a mark to the writer only with an anchor `_name` of its own, so a
//! mark-to-mark lookup on glyphs whose own attachment stays feature code stays with it.
//!
//! [`crate::fea`] leaves those lookups out of the feature code when no
//! other feature and no contextual rule uses them, and [`apply`] writes the anchors of exactly
//! the lookups left out, so nothing is positioned twice. Every other lookup stays feature code,
//! with a warning naming it.
//!
//! Glyphs the mark writer would class otherwise than the lookups do get a category override:
//! marks `Mark`/`Nonspacing` (`Spacing Combining` where they have an advance), ligatures the subcategory `Ligature`. The font's Propagate Anchors
//! parameter is turned off, so export uses exactly the anchors read.
//!
//! `GDEF` comes back too ([`read_gdef`], [`apply_gdef`]): ligature carets by position become
//! `caret_1`, `caret_2`… anchors on the ligature and a glyph class that the glyph data's
//! category does not give sets a category override (mark `Mark`/`Nonspacing`, ligature the
//! subcategory `Ligature`). When the mark writer's classes from the categories and anchors equal
//! the font's, the `GlyphClassDef` statement leaves the feature code; when the carets and classes
//! are all given back and nothing else is in it, the whole `table GDEF` block does.
//!
//! In a variable font an anchor whose coordinates carry a variation index gets, on each master
//! and intermediate layer, its default position plus the delta of `GDEF`'s item variation store
//! at the layer's location, rounded as OpenType rounds; a ligature caret does the same.
//!
//! Input is untrusted: at most [`MAX_ANCHOR_RULES`] anchor records (and as many `GDEF` class and
//! caret entries) are read; the lookups past the cap stay feature code, with a warning.
//! So do the lookups that would put more than [`MAX_PLACED_ANCHORS`] anchors on the font's layers.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_features::marks::{cursive_left_to_right, is_below_mark};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::plist::Value;
use glyphcraft_model::{Anchor, Axis, Layer, Master, glyph_props};
use skrifa::MetadataProvider;
use skrifa::prelude::{LocationRef, Size};
use skrifa::raw::tables::gdef::CaretValue;
use skrifa::raw::tables::gpos::{AnchorTable, Gpos, MarkArray, PositionLookup, PositionSubtables};
use skrifa::raw::tables::layout::{CoverageTable, DeviceOrVariationIndex};
use skrifa::raw::tables::variations::{DeltaSetIndex, ItemVariationStore};
use skrifa::raw::types::{F2Dot14, GlyphId16, Tag};
use skrifa::raw::{FontRef, ReadError, TableProvider};

use crate::Decompiled;
use crate::color::LayerGlyphs;
use crate::peaks::DeltaWork;

/// Most anchor records (marks, attachment points, cursive records) read from one font.
pub const MAX_ANCHOR_RULES: usize = 1_000_000;
/// Most steps spent on comparing the lookups with each other; past them all mark attachment stays feature code.
const MAX_COMPARED: usize = 10_000_000;
/// Most anchors written to the layers of one font.
const MAX_PLACED_ANCHORS: usize = 10_000_000;
/// The features whose lookups the mark writer generates.
pub(crate) const MARK_FEATURES: [[u8; 4]; 5] = [*b"mark", *b"mkmk", *b"abvm", *b"blwm", *b"curs"];
/// The parameter that stops anchors passing from components to composites.
const PROPAGATE_ANCHORS: &str = "Propagate Anchors";
/// Most lookups named in a warning.
const MAX_LISTED: usize = 10;

const RIGHT_TO_LEFT: u16 = 0x0001;
const IGNORE_MARKS: u16 = 0x0008;
const USE_MARK_FILTERING_SET: u16 = 0x0010;

/// An anchor position in font units.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Pos {
    pub x: i16,
    pub y: i16,
    /// The variation index (outer, inner) of each coordinate that varies.
    pub dx: Option<(u16, u16)>,
    pub dy: Option<(u16, u16)>,
}

/// What a glyph is to the mark writer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Role {
    Base,
    Ligature,
    Mark,
}

impl Role {
    fn word(self) -> &'static str {
        match self {
            Role::Base => "base",
            Role::Ligature => "ligature",
            Role::Mark => "mark",
        }
    }
}

/// A lookup the anchors give back.
pub(crate) struct Given {
    pub index: u16,
    /// Glyph id, anchor name and position.
    pub anchors: Vec<(u16, String, Pos)>,
    pub roles: Vec<(u16, Role)>,
    /// The anchor name of each mark class, in the order of the subtables; `None` for one that positions nothing.
    names: Vec<Option<String>>,
}

/// A mark class of a lookup, given back or not.
struct Placing {
    lookup: u16,
    /// Its marks attach to marks.
    on_marks: bool,
    name: Option<String>,
}

/// The mark attachment lookups of a font.
#[derive(Default)]
pub(crate) struct Found<'a> {
    /// The lookups anchors can give back, in lookup order.
    pub lookups: Vec<Given>,
    /// The lookups that stay feature code, with the reason.
    pub kept: Vec<(u16, String)>,
    /// Anchors read from a contour point or with device tables: only their x and y are kept.
    pub approximate: usize,
    /// `GDEF`'s item variation store, which the variation indices point into.
    pub store: Option<ItemVariationStore<'a>>,
    placings: Vec<Placing>,
    /// Pairs of `placings` that place one mark on one glyph differently, or one mark on a letter and on a mark: the
    /// later lookup counts. The one of the earlier lookup is first. `None` when finding them took too much work.
    rivals: Option<Vec<(usize, usize)>>,
    /// The mark features that use each lookup, as bits in the order of [`MARK_FEATURES`].
    tags: HashMap<u16, u8>,
}

/// Where the lookups the mark writer makes come to stand among those that stay code.
struct Order<'f> {
    given: &'f HashSet<u16>,
    ahead: &'f HashSet<u16>,
    tags: &'f HashMap<u16, u8>,
    /// For each mark feature, its first lookup given back and its first that stays code.
    first: [(Option<u16>, Option<u16>); 5],
}

impl<'f> Order<'f> {
    fn new(given: &'f HashSet<u16>, ahead: &'f HashSet<u16>, tags: &'f HashMap<u16, u8>) -> Self {
        let mut first = [(None, None); 5];
        for (index, bits) in tags {
            for (bit, (of_given, of_kept)) in first.iter_mut().enumerate() {
                if bits & (1 << bit) != 0 {
                    let slot: &mut Option<u16> = if given.contains(index) { of_given } else { of_kept };
                    *slot = Some(slot.map_or(*index, |other| other.min(*index)));
                }
            }
        }
        Order { given, ahead, tags, first }
    }

    fn bits(&self, lookup: u16) -> u8 {
        self.tags.get(&lookup).copied().unwrap_or(0)
    }

    /// Where the writer's lookups go in the features of `lookup`: at their first lookup given back. A feature begins
    /// with its first lookup in the code, though, wherever other features are.
    fn place(&self, lookup: u16, within: bool) -> u16 {
        let bits = self.bits(lookup);
        let of = self.first.iter().enumerate().filter(|(bit, _)| bits & (1 << bit) != 0);
        let places = of.filter_map(|(_, (given, kept))| given.map(|given| if within { given } else { given.max(kept.unwrap_or(0)) }));
        places.min().unwrap_or(lookup)
    }

    /// The lookup that has to stay code for the later of `a` and `b` (`a` is the earlier one) to be later again.
    fn turned(&self, a: &Placing, b: &Placing) -> Option<u16> {
        let within = self.bits(a.lookup) & self.bits(b.lookup) != 0;
        match (self.given.contains(&a.lookup), self.given.contains(&b.lookup)) {
            (false, false) => None,
            (true, false) => (self.ahead.contains(&b.lookup) || !within && self.place(a.lookup, false) > b.lookup).then_some(a.lookup),
            (false, true) => (a.lookup >= self.place(b.lookup, within)).then_some(b.lookup),
            (true, true) => {
                let (Some(first), Some(second)) = (&a.name, &b.name) else { return None };
                if a.on_marks == b.on_marks && first == second {
                    return None;
                }
                // The writer's `blwm` comes after its `abvm`, whatever the names.
                let by_name = (a.on_marks, first) < (b.on_marks, second) && (is_below_mark(second) || !is_below_mark(first));
                let by_place = within || self.place(a.lookup, false) <= self.place(b.lookup, false);
                (!by_name || !by_place).then_some(b.lookup)
            }
        }
    }
}

impl Found<'_> {
    /// Whether lookup `index` puts marks on glyphs.
    pub fn places_marks(&self, index: u16) -> bool {
        self.placings.iter().any(|p| p.lookup == index)
    }

    /// The lookups of `usable` whose attachment the mark writer makes again from their anchors, with the same result
    /// where another lookup places the same mark. `ahead` are lookups the code has before its features, and so before
    /// everything the writer makes.
    pub fn regenerated(&self, usable: HashSet<u16>, ahead: &HashSet<u16>) -> HashSet<u16> {
        let mut given = usable;
        let Some(rivals) = &self.rivals else { return HashSet::new() };
        let mut work = MAX_COMPARED;
        loop {
            let before = given.len();
            let in_use = || self.lookups.iter().filter(|l| given.contains(&l.index));
            let anchors: usize = in_use().map(|l| l.anchors.len()).fold(0, usize::saturating_add);
            let Some(left) = work.checked_sub(anchors.saturating_add(rivals.len()).saturating_add(1)) else { return HashSet::new() };
            work = left;
            let marks: HashSet<u16> = in_use().flat_map(|l| &l.anchors).filter(|(_, name, _)| !attaching(name)).map(|(g, ..)| *g).collect();
            let on_marks: HashSet<u16> = self.placings.iter().filter(|p| p.on_marks).map(|p| p.lookup).collect();
            let mut leaves: HashSet<u16> = in_use()
                .filter(|l| on_marks.contains(&l.index) && l.anchors.iter().any(|(g, name, _)| attaching(name) && !marks.contains(g)))
                .map(|l| l.index)
                .collect();
            let order = Order::new(&given, ahead, &self.tags);
            leaves.extend(rivals.iter().filter_map(|(a, b)| order.turned(self.placings.get(*a)?, self.placings.get(*b)?)));
            given.retain(|index| !leaves.contains(index));
            if given.len() == before {
                return given;
            }
        }
    }

    /// The lookups anchors can give back.
    pub fn candidates(&self) -> HashSet<u16> {
        self.lookups.iter().map(|l| l.index).collect()
    }

    /// Keeps as feature code the lookups whose anchors would take the layers of `d` past
    /// [`MAX_PLACED_ANCHORS`]: every master and intermediate layer gets its own copy.
    pub fn limit_to_layers(&mut self, d: &Decompiled) {
        let glyphs = d.font.glyphs.as_arcs();
        let mut placed = 0usize;
        let mut fitting = Vec::with_capacity(self.lookups.len());
        for l in std::mem::take(&mut self.lookups) {
            let copies = l.anchors.iter().map(|(g, ..)| glyphs.get(usize::from(*g)).map_or(0, |g| g.layers.len())).fold(0, usize::saturating_add);
            if placed.saturating_add(copies) > MAX_PLACED_ANCHORS {
                self.kept.push((l.index, format!("the font's layers would hold more than {MAX_PLACED_ANCHORS} anchors")));
            } else {
                placed = placed.saturating_add(copies);
                fitting.push(l);
            }
        }
        self.lookups = fitting;
    }
}

/// Why a lookup stays feature code.
enum Stop {
    /// [`MAX_ANCHOR_RULES`] records were read.
    Capped,
    Kept(String),
}

fn unreadable(e: ReadError) -> Stop {
    Stop::Kept(format!("it cannot be read ({e})"))
}

/// The variation index of an anchor coordinate's device offset, and whether a device table (one
/// that adjusts for pixel sizes, which anchors cannot hold) or an unreadable one was left out.
fn variation(d: Option<Result<DeviceOrVariationIndex<'_>, ReadError>>) -> (Option<(u16, u16)>, bool) {
    match d {
        None => (None, false),
        Some(Ok(DeviceOrVariationIndex::VariationIndex(v))) => (Some((v.delta_set_outer_index(), v.delta_set_inner_index())), false),
        Some(_) => (None, true),
    }
}

/// One mark class of one subtable.
#[derive(Default)]
struct Class {
    marks: Vec<(u16, Pos)>,
    /// Glyph, ligature component (1-based; 0 for a base or a mark that marks attach to) and
    /// attachment point.
    bases: Vec<(u16, usize, Pos)>,
}

/// A lookup as read.
enum Parsed {
    Marks {
        role: Role,
        subtables: Vec<Vec<Class>>,
        /// Each ligature's component count.
        components: Vec<(u16, usize)>,
        /// The glyphs of the mark filtering set, when the lookup uses one.
        filter: Option<HashSet<u16>>,
    },
    /// Glyph, entry and exit.
    Cursive(Vec<(u16, Option<Pos>, Option<Pos>)>),
}

/// An anchor coordinate at a layer's location: its default plus the delta of its variation index,
/// rounded as OpenType rounds. `unvaried` counts the ones whose delta could not be worked out, or
/// not with the work `deltas` has left.
fn placed(
    base: i16,
    index: Option<(u16, u16)>,
    store: Option<&ItemVariationStore<'_>>,
    coords: Option<&[F2Dot14]>,
    deltas: &mut DeltaWork,
    unvaried: &mut usize,
) -> f64 {
    let Some((outer, inner)) = index else { return f64::from(base) };
    let delta = match (store, coords) {
        (Some(store), Some(coords)) => deltas.delta(store, DeltaSetIndex { outer, inner }, coords),
        _ => None,
    };
    match delta {
        Some(delta) if delta.is_finite() => (f64::from(base) + delta + 0.5).floor(),
        _ => {
            *unvaried += 1;
            f64::from(base)
        }
    }
}

struct Reader<'a> {
    font: &'a FontRef<'a>,
    glyph_count: usize,
    steps: usize,
    approximate: usize,
    /// The encoded glyphs, and those with a code point that joins left to right, read for the first
    /// cursive lookup.
    encoded: Option<(HashSet<u32>, HashSet<u32>)>,
}

impl Reader<'_> {
    fn spend(&mut self, n: usize) -> Result<(), Stop> {
        if self.steps < n {
            self.steps = 0;
            return Err(Stop::Capped);
        }
        self.steps -= n;
        Ok(())
    }

    fn glyph(&self, g: GlyphId16) -> Result<u16, Stop> {
        let g = g.to_u16();
        if usize::from(g) < self.glyph_count { Ok(g) } else { Err(Stop::Kept(format!("it names glyph id {g}, past the font's glyphs"))) }
    }

    fn anchor(&mut self, a: Result<AnchorTable<'_>, ReadError>) -> Result<Pos, Stop> {
        self.spend(1)?;
        let a = a.map_err(unreadable)?;
        let mut pos = Pos { x: a.x_coordinate(), y: a.y_coordinate(), dx: None, dy: None };
        match &a {
            AnchorTable::Format1(_) => {}
            AnchorTable::Format2(_) => self.approximate += 1,
            AnchorTable::Format3(f) => {
                let (dx, x_lost) = variation(f.x_device());
                let (dy, y_lost) = variation(f.y_device());
                (pos.dx, pos.dy) = (dx, dy);
                if x_lost || y_lost {
                    self.approximate += 1;
                }
            }
        }
        Ok(pos)
    }

    fn coverage(&mut self, cov: Result<CoverageTable<'_>, ReadError>) -> Result<Vec<u16>, Stop> {
        // Lookups and subtables may share one place in the font, so an empty one is charged too.
        self.spend(1)?;
        let cov = cov.map_err(unreadable)?;
        let mut out = Vec::new();
        for g in cov.iter() {
            self.spend(1)?;
            out.push(self.glyph(g)?);
        }
        Ok(out)
    }

    /// The classes of one subtable with their marks.
    fn marks(&mut self, cov: Result<CoverageTable<'_>, ReadError>, array: Result<MarkArray<'_>, ReadError>, count: u16) -> Result<Vec<Class>, Stop> {
        let marks = self.coverage(cov)?;
        let array = array.map_err(unreadable)?;
        let data = array.offset_data();
        self.spend(usize::from(count))?;
        let mut classes: Vec<Class> = (0..count).map(|_| Class::default()).collect();
        for (g, rec) in marks.into_iter().zip(array.mark_records()) {
            let pos = self.anchor(rec.mark_anchor(data))?;
            let class =
                classes.get_mut(usize::from(rec.mark_class())).ok_or_else(|| Stop::Kept("a mark names a class the subtable does not have".into()))?;
            class.marks.push((g, pos));
        }
        Ok(classes)
    }

    /// The glyphs of mark filtering set `index` in `GDEF`.
    fn filter_set(&mut self, index: u16) -> Result<HashSet<u16>, Stop> {
        let missing = || Stop::Kept(format!("its mark filtering set {index} is not in GDEF"));
        let gdef = self.font.gdef().map_err(|_| missing())?;
        let sets = gdef.mark_glyph_sets_def().ok_or_else(missing)?.map_err(unreadable)?;
        let cov = sets.coverages().get(usize::from(index)).map_err(unreadable)?;
        Ok(self.coverage(Ok(cov))?.into_iter().collect())
    }

    /// The attachment of a lookup, and why anchors can't give it back when that is known from its flags.
    fn lookup(&mut self, lookup: &PositionLookup<'_>) -> Result<(Parsed, Option<String>), Stop> {
        let flag = lookup.lookup_flag().to_bits();
        let subtables = lookup.subtables().map_err(unreadable)?;
        let refused = |of_the_writer: bool| (!of_the_writer).then(|| format!("its lookup flag {flag:#06x} is not one the mark writer uses"));
        match subtables {
            PositionSubtables::MarkToBase(list) => {
                let mut subtables = Vec::new();
                for st in list.iter() {
                    let st = st.map_err(unreadable)?;
                    let mut classes = self.marks(st.mark_coverage(), st.mark_array(), st.mark_class_count())?;
                    let bases = self.coverage(st.base_coverage())?;
                    let array = st.base_array().map_err(unreadable)?;
                    let data = array.offset_data();
                    for (g, rec) in bases.into_iter().zip(array.base_records().iter()) {
                        self.spend(classes.len())?;
                        let anchors = rec.map_err(unreadable)?.base_anchors(data);
                        for (c, class) in classes.iter_mut().enumerate() {
                            if let Some(a) = anchors.get(c) {
                                class.bases.push((g, 0, self.anchor(a)?));
                            }
                        }
                    }
                    subtables.push(classes);
                }
                Ok((Parsed::Marks { role: Role::Base, subtables, components: Vec::new(), filter: None }, refused(flag & !RIGHT_TO_LEFT == 0)))
            }
            PositionSubtables::MarkToMark(list) => {
                let filter = match lookup.mark_filtering_set().filter(|_| flag & USE_MARK_FILTERING_SET != 0) {
                    Some(index) => Some(self.filter_set(index)?),
                    None => None,
                };
                let mut subtables = Vec::new();
                for st in list.iter() {
                    let st = st.map_err(unreadable)?;
                    let mut classes = self.marks(st.mark1_coverage(), st.mark1_array(), st.mark_class_count())?;
                    let bases = self.coverage(st.mark2_coverage())?;
                    let array = st.mark2_array().map_err(unreadable)?;
                    let data = array.offset_data();
                    for (g, rec) in bases.into_iter().zip(array.mark2_records().iter()) {
                        self.spend(classes.len())?;
                        let anchors = rec.map_err(unreadable)?.mark2_anchors(data);
                        for (c, class) in classes.iter_mut().enumerate() {
                            if let Some(a) = anchors.get(c) {
                                class.bases.push((g, 0, self.anchor(a)?));
                            }
                        }
                    }
                    subtables.push(classes);
                }
                let of_the_writer = flag & !(RIGHT_TO_LEFT | USE_MARK_FILTERING_SET) == 0;
                Ok((Parsed::Marks { role: Role::Mark, subtables, components: Vec::new(), filter }, refused(of_the_writer)))
            }
            PositionSubtables::MarkToLig(list) => {
                let mut subtables = Vec::new();
                let mut components = Vec::new();
                for st in list.iter() {
                    let st = st.map_err(unreadable)?;
                    let mut classes = self.marks(st.mark_coverage(), st.mark_array(), st.mark_class_count())?;
                    let ligatures = self.coverage(st.ligature_coverage())?;
                    let array = st.ligature_array().map_err(unreadable)?;
                    for (g, attach) in ligatures.into_iter().zip(array.ligature_attaches().iter()) {
                        let attach = attach.map_err(unreadable)?;
                        let data = attach.offset_data();
                        let mut count = 0usize;
                        for rec in attach.component_records().iter() {
                            self.spend(classes.len().saturating_add(1))?;
                            count += 1;
                            let anchors = rec.map_err(unreadable)?.ligature_anchors(data);
                            for (c, class) in classes.iter_mut().enumerate() {
                                if let Some(a) = anchors.get(c) {
                                    class.bases.push((g, count, self.anchor(a)?));
                                }
                            }
                        }
                        components.push((g, count));
                    }
                    subtables.push(classes);
                }
                Ok((Parsed::Marks { role: Role::Ligature, subtables, components, filter: None }, refused(flag & !RIGHT_TO_LEFT == 0)))
            }
            PositionSubtables::Cursive(list) => {
                if let Some(reason) = refused(flag & IGNORE_MARKS != 0 && flag & !(RIGHT_TO_LEFT | IGNORE_MARKS) == 0) {
                    return Err(Stop::Kept(reason));
                }
                let mut records = Vec::new();
                for st in list.iter() {
                    let st = st.map_err(unreadable)?;
                    let glyphs = self.coverage(st.coverage())?;
                    let data = st.offset_data();
                    for (g, rec) in glyphs.into_iter().zip(st.entry_exit_record()) {
                        let entry = match rec.entry_anchor(data) {
                            Some(a) => Some(self.anchor(a)?),
                            None => None,
                        };
                        let exit = match rec.exit_anchor(data) {
                            Some(a) => Some(self.anchor(a)?),
                            None => None,
                        };
                        records.push((g, entry, exit));
                    }
                }
                // The mark writer attaches the glyphs of a left-to-right script left to right and all
                // others, those without a code point among them, right to left.
                let font = self.font;
                let (encoded, left_to_right) = self.encoded.get_or_insert_with(|| {
                    let (mut encoded, mut left_to_right) = (HashSet::new(), HashSet::new());
                    for (cp, g) in font.charmap().mappings() {
                        encoded.insert(g.to_u32());
                        if cursive_left_to_right(cp) {
                            left_to_right.insert(g.to_u32());
                        }
                    }
                    (encoded, left_to_right)
                });
                let is_ltr = flag & RIGHT_TO_LEFT == 0;
                if let Some((g, ..)) = records.iter().find(|(g, ..)| left_to_right.contains(&u32::from(*g)) != is_ltr) {
                    let why = if !encoded.contains(&u32::from(*g)) {
                        "which has no code point, left to right"
                    } else if is_ltr {
                        "whose script is not written so, left to right"
                    } else {
                        "whose script is not written so, right to left"
                    };
                    return Err(Stop::Kept(format!("it attaches glyph id {g}, {why}")));
                }
                Ok((Parsed::Cursive(records), None))
            }
            PositionSubtables::EmptyExtension => Err(Stop::Kept("it is an extension lookup without subtables".into())),
            _ => Err(Stop::Kept("it is not an attachment lookup".into())),
        }
    }
}

/// The names and anchors given so far, across lookups.
#[derive(Default)]
struct Names {
    /// The class name for each set of marks with their positions ([`members`]).
    marks: HashMap<Vec<(u16, Pos)>, String>,
    /// Every mark of a class with a name.
    named: HashSet<(u16, Pos)>,
    used: HashSet<String>,
    /// The last `m<N>` number given.
    last: usize,
    anchors: HashMap<(u16, String), Pos>,
    roles: HashMap<u16, Role>,
}

impl Names {
    /// A name for a class no earlier class shares marks with.
    fn fresh(class: &Class, x_height: f64, used: impl Fn(&str) -> bool, last: &mut usize) -> String {
        let ys: Vec<f64> = if class.bases.is_empty() {
            class.marks.iter().map(|(_, p)| f64::from(p.y)).collect()
        } else {
            class.bases.iter().map(|(_, _, p)| f64::from(p.y)).collect()
        };
        let mean = if ys.is_empty() { 0.0 } else { ys.iter().sum::<f64>() / ys.len() as f64 };
        let word = if mean * 2.0 >= x_height { "top" } else { "bottom" };
        if !used(word) {
            return word.to_string();
        }
        loop {
            *last += 1;
            let name = format!("m{last}");
            if !used(&name) {
                return name;
            }
        }
    }

    /// The anchors lookup `index` gives, checked against the lookups given before it; they are
    /// recorded only when nothing conflicts.
    fn give(&mut self, index: u16, parsed: Parsed, x_height: f64) -> Result<Given, Stop> {
        let mut anchors: Vec<(u16, String, Pos)> = Vec::new();
        let mut roles: Vec<(u16, Role)> = Vec::new();
        let mut new_used: HashSet<String> = HashSet::new();
        let mut new_named: HashSet<(u16, Pos)> = HashSet::new();
        let mut last = self.last;
        let mut new_marks: HashMap<Vec<(u16, Pos)>, String> = HashMap::new();
        let mut names: Vec<Option<String>> = Vec::new();
        match parsed {
            Parsed::Marks { role, subtables, components, filter } => {
                let mut class_of: HashMap<u16, (String, Pos)> = HashMap::new();
                let mut anchored: HashMap<u16, usize> = HashMap::new();
                let mut glyphs: HashSet<u16> = HashSet::new();
                for class in subtables.iter().flatten() {
                    glyphs.extend(class.marks.iter().map(|(g, _)| *g));
                    glyphs.extend(class.bases.iter().map(|(g, _, _)| *g));
                    // A class nothing attaches to positions nothing.
                    if class.marks.is_empty() || class.bases.is_empty() {
                        names.push(None);
                        continue;
                    }
                    let members = members(class);
                    let shared = self.marks.get(&members).or_else(|| new_marks.get(&members)).cloned();
                    // The mark writer attaches every mark of a name to every base of the name.
                    if shared.is_none() && members.iter().any(|m| self.named.contains(m) || new_named.contains(m)) {
                        return Err(Stop::Kept(
                            "one of its mark classes shares only some marks with another class, whose marks one anchor name would add".into(),
                        ));
                    }
                    let name = shared.unwrap_or_else(|| Self::fresh(class, x_height, |n| self.used.contains(n) || new_used.contains(n), &mut last));
                    names.push(Some(name.clone()));
                    new_used.insert(name.clone());
                    new_named.extend(members.iter().copied());
                    new_marks.insert(members, name.clone());
                    for (g, p) in &class.marks {
                        if let Some((other, q)) = class_of.get(g)
                            && (other != &name || q != p)
                        {
                            return Err(Stop::Kept(format!("glyph id {g} is in two mark classes")));
                        }
                        class_of.insert(*g, (name.clone(), *p));
                        anchors.push((*g, format!("_{name}"), *p));
                        roles.push((*g, Role::Mark));
                    }
                    for (g, k, p) in &class.bases {
                        if *k == 0 {
                            anchors.push((*g, name.clone(), *p));
                        } else {
                            anchors.push((*g, format!("{name}_{k}"), *p));
                            let most = anchored.entry(*g).or_default();
                            *most = (*most).max(*k);
                        }
                        // A base read as a ligature has a component.
                        roles.push((*g, if *k > 0 { Role::Ligature } else { role }));
                    }
                }
                // The mark writer builds a mark-to-mark lookup's filtering set from its glyphs.
                if let Some(set) = filter
                    && set != glyphs
                {
                    return Err(Stop::Kept("its mark filtering set holds other glyphs than the lookup's".into()));
                }
                // Trailing components without anchors keep the ligature's component count.
                for (g, count) in components {
                    let Some(most) = anchored.get(&g).copied() else { continue };
                    for k in most.saturating_add(1)..=count {
                        anchors.push((g, format!("_{k}"), Pos { x: 0, y: 0, dx: None, dy: None }));
                    }
                }
            }
            Parsed::Cursive(records) => {
                for (g, entry, exit) in records {
                    anchors.extend(entry.map(|p| (g, "entry".to_string(), p)));
                    anchors.extend(exit.map(|p| (g, "exit".to_string(), p)));
                }
            }
        }

        // One role per glyph and one position per anchor, within the lookup and across lookups. The
        // list holds every anchor of the lookup, also those an earlier one gave: only the lookups
        // the feature code leaves out are written, and the earlier one may not be among them.
        let mut own_roles: HashMap<u16, Role> = HashMap::new();
        for (g, role) in &roles {
            let before = own_roles.get(g).or_else(|| self.roles.get(g));
            if let Some(other) = before
                && other != role
            {
                return Err(Stop::Kept(format!("glyph id {g} would be a {} and a {}", other.word(), role.word())));
            }
            own_roles.insert(*g, *role);
        }
        let mut own: HashMap<(u16, String), Pos> = HashMap::new();
        let mut unique = Vec::with_capacity(anchors.len());
        for (g, name, p) in anchors {
            let key = (g, name);
            if own.get(&key).or_else(|| self.anchors.get(&key)).is_some_and(|q| *q != p) {
                return Err(Stop::Kept(format!("glyph id {g} has two positions for anchor {}", key.1)));
            }
            if own.insert(key.clone(), p).is_none() {
                unique.push((key.0, key.1, p));
            }
        }
        self.marks.extend(new_marks);
        self.named.extend(new_named);
        self.used.extend(new_used);
        self.last = last;
        self.anchors.extend(own);
        self.roles.extend(own_roles);
        Ok(Given { index, anchors: unique, roles: own_roles_list(&roles), names })
    }
}

/// The marks of `class` with their positions, each once, in glyph order.
fn members(class: &Class) -> Vec<(u16, Pos)> {
    let mut out = class.marks.clone();
    out.sort_unstable_by_key(|(g, p)| (*g, p.x, p.y, p.dx, p.dy));
    out.dedup();
    out
}

/// Each glyph's role once, in first-seen order.
fn own_roles_list(roles: &[(u16, Role)]) -> Vec<(u16, Role)> {
    let mut seen = HashSet::new();
    roles.iter().filter(|(g, _)| seen.insert(*g)).copied().collect()
}

/// The lookups the mark features use, each with the features as bits in the order of [`MARK_FEATURES`].
fn mark_lookups(gpos: &Gpos) -> BTreeMap<u16, u8> {
    let mut out = BTreeMap::new();
    let Ok(features) = gpos.feature_list() else { return out };
    let mut read = 0usize;
    for rec in features.feature_records() {
        let Some(bit) = MARK_FEATURES.iter().position(|t| Tag::new(t) == rec.feature_tag()) else { continue };
        let Ok(feature) = rec.feature(features.offset_data()) else { continue };
        for index in feature.lookup_list_indices() {
            *out.entry(index.get()).or_insert(0) |= 1 << bit;
        }
        // A hostile feature list repeats records.
        read = read.saturating_add(feature.lookup_list_indices().len()).saturating_add(1);
        if read > MAX_ANCHOR_RULES {
            break;
        }
    }
    out
}

/// The glyphs `GDEF` classes as ligatures.
fn gdef_ligatures(font: &FontRef) -> HashSet<u16> {
    let Some(Ok(classes)) = font.gdef().ok().and_then(|gdef| gdef.glyph_class_def()) else { return HashSet::new() };
    classes.iter().take(MAX_ANCHOR_RULES).filter(|(_, class)| *class == LIGATURE_CLASS).map(|(g, _)| g.to_u16()).collect()
}

/// Reads the bases among `ligatures` as ligatures of one component, unless a mark-to-ligature lookup names them.
/// Returns whether a base that is a ligature is left.
fn as_ligatures(parsed: &mut Parsed, ligatures: &HashSet<u16>, by_component: &HashSet<u16>) -> bool {
    let Parsed::Marks { role: Role::Base, subtables, components, .. } = parsed else { return false };
    let mut left = false;
    let mut read = BTreeMap::new();
    for (g, k, _) in subtables.iter_mut().flatten().flat_map(|class| &mut class.bases).filter(|(g, ..)| ligatures.contains(g)) {
        if by_component.contains(g) {
            left = true;
        } else {
            *k = 1;
            read.insert(*g, 1);
        }
    }
    components.extend(read);
    left
}

/// Whether two classes put a mark on a glyph in one place: `marks` are the mark's own points in each, `on` the glyph's.
fn same_place(marks: &(Pos, Pos), on: &(Pos, Pos)) -> bool {
    let fixed = |p: &Pos| p.dx.is_none() && p.dy.is_none();
    if [&marks.0, &marks.1, &on.0, &on.1].into_iter().all(fixed) {
        let apart = |(a, b): &(Pos, Pos)| (i32::from(a.x) - i32::from(b.x), i32::from(a.y) - i32::from(b.y));
        apart(marks) == apart(on)
    } else {
        marks.0 == marks.1 && on.0 == on.1
    }
}

/// The pairs of `classes` (lookup, whether on marks, class) of which the later lookup counts; see [`Found::rivals`].
fn rivals(classes: &[(u16, bool, &Class)]) -> Option<Vec<(usize, usize)>> {
    let mut work = MAX_COMPARED;
    let mut spend = |n: usize| {
        work = work.checked_sub(n.saturating_add(1))?;
        Some(())
    };
    let mut by_mark: HashMap<u16, Vec<(usize, Pos)>> = HashMap::new();
    let mut by_base: HashMap<(bool, u16, usize), Vec<(usize, Pos)>> = HashMap::new();
    for (at, (_, on_marks, class)) in classes.iter().enumerate() {
        for (g, p) in &class.marks {
            by_mark.entry(*g).or_default().push((at, *p));
        }
        for (g, k, p) in &class.bases {
            by_base.entry((*on_marks, *g, *k)).or_default().push((at, *p));
        }
    }
    let of = |at: usize| classes.get(at).map(|(lookup, on_marks, class)| (*lookup, *on_marks, class.bases.is_empty()));
    let mut out: HashSet<(usize, usize)> = HashSet::new();
    // The points of the marks two classes share.
    let mut shared: HashMap<(usize, usize), HashSet<(Pos, Pos)>> = HashMap::new();
    for list in by_mark.values() {
        spend(list.len().saturating_mul(list.len()))?;
        for (i, (a, p)) in list.iter().enumerate() {
            for (b, q) in list.iter().skip(i + 1) {
                let (Some(first), Some(second)) = (of(*a), of(*b)) else { continue };
                if first.0 == second.0 || first.2 || second.2 {
                    continue;
                }
                if first.1 == second.1 {
                    shared.entry((*a, *b)).or_default().insert((*p, *q));
                } else {
                    out.insert((*a, *b));
                }
            }
        }
    }
    for list in by_base.values() {
        spend(list.len().saturating_mul(list.len()))?;
        for (i, (a, p)) in list.iter().enumerate() {
            for (b, q) in list.iter().skip(i + 1) {
                if out.contains(&(*a, *b)) {
                    continue;
                }
                let Some(marks) = shared.get(&(*a, *b)) else { continue };
                spend(marks.len())?;
                if marks.iter().any(|m| !same_place(m, &(*p, *q))) {
                    out.insert((*a, *b));
                }
            }
        }
    }
    let mut out: Vec<(usize, usize)> = out.into_iter().collect();
    out.sort_unstable();
    Some(out)
}

/// The mark feature lookups that some language systems of a script use and others of the same
/// script do not. Language systems without any mark feature are passed over, and so are
/// differences between scripts: a lookup of one script's glyphs has nothing to attach in the
/// text of another. `None` when the lists cannot be read or are too long to go through.
fn language_specific(gpos: &Gpos) -> Option<HashSet<u16>> {
    let mut steps = MAX_ANCHOR_RULES;
    let mut spend = |n: usize| {
        steps = steps.checked_sub(n.saturating_add(1))?;
        Some(())
    };
    let features = gpos.feature_list().ok()?;
    let mut lookups_of: HashMap<u16, Vec<u16>> = HashMap::new();
    for (i, rec) in features.feature_records().iter().enumerate() {
        if !MARK_FEATURES.iter().any(|t| Tag::new(t) == rec.feature_tag()) {
            continue;
        }
        let Ok(feature) = rec.feature(features.offset_data()) else { continue };
        let ids = feature.lookup_list_indices();
        spend(ids.len())?;
        lookups_of.insert(u16::try_from(i).ok()?, ids.iter().map(|l| l.get()).collect());
    }
    let scripts = gpos.script_list().ok()?;
    let mut out = HashSet::new();
    for record in scripts.script_records() {
        let script = record.script(scripts.offset_data()).ok()?;
        let default = script.default_lang_sys().transpose().ok()?;
        let mut systems: Vec<HashSet<u16>> = Vec::new();
        let others = script.lang_sys_records().iter().map(|l| l.lang_sys(script.offset_data()));
        for system in default.map(Ok).into_iter().chain(others) {
            let system = system.ok()?;
            let mut used: HashSet<u16> = HashSet::new();
            spend(system.feature_indices().len())?;
            for index in system.feature_indices().iter().map(|i| i.get()).chain([system.required_feature_index()]) {
                if let Some(ids) = lookups_of.get(&index) {
                    spend(ids.len())?;
                    used.extend(ids);
                }
            }
            if !used.is_empty() {
                systems.push(used);
            }
        }
        let Some(first) = systems.first() else { continue };
        for other in systems.iter().skip(1) {
            spend(first.len())?;
            out.extend(first.symmetric_difference(other));
        }
    }
    Some(out)
}

/// Reads the mark attachment lookups of `font`, whose glyphs number `glyph_count`.
pub(crate) fn read<'a>(font: &FontRef<'a>, glyph_count: usize) -> Found<'a> {
    read_capped(font, glyph_count, MAX_ANCHOR_RULES)
}

/// [`read`], reading at most `limit` anchor records.
fn read_capped<'a>(font: &FontRef<'a>, glyph_count: usize, limit: usize) -> Found<'a> {
    let Ok(gpos) = font.gpos() else { return Found::default() };
    let tags = mark_lookups(&gpos);
    if tags.is_empty() {
        return Found::default();
    }
    let Ok(list) = gpos.lookup_list() else { return Found::default() };
    let by_language = language_specific(&gpos);
    let upem = font.head().map(|h| f64::from(h.units_per_em())).unwrap_or(1000.0);
    let x_height = font.metrics(Size::unscaled(), LocationRef::default()).x_height.map_or(upem / 2.0, f64::from);
    let mut reader = Reader { font, glyph_count, steps: limit, approximate: 0, encoded: None };
    let mut read: Vec<(u16, Result<(Parsed, Option<String>), String>)> = Vec::new();
    let mut rest = tags.keys();
    let mut capped = None;
    for &index in rest.by_ref() {
        let parsed = match list.lookups().get(usize::from(index)) {
            Ok(lookup) => reader.lookup(&lookup),
            Err(e) => Err(unreadable(e)),
        };
        let language = match &by_language {
            Some(some) if !some.contains(&index) => None,
            Some(_) => Some("only some languages of a script use it"),
            None => Some("the font's language systems cannot be read"),
        };
        match parsed {
            Ok((parsed, flags)) => read.push((index, Ok((parsed, language.map(str::to_owned).or(flags))))),
            Err(Stop::Kept(reason)) => read.push((index, Err(language.map_or(reason, str::to_owned)))),
            Err(Stop::Capped) => {
                capped = Some(index);
                break;
            }
        }
    }
    let by_component: HashSet<u16> = read
        .iter()
        .filter_map(|(_, parsed)| match parsed {
            Ok((Parsed::Marks { role: Role::Ligature, components, .. }, _)) => Some(components.iter().map(|(g, _)| *g)),
            _ => None,
        })
        .flatten()
        .collect();
    let ligatures = gdef_ligatures(font);
    for (_, parsed) in &mut read {
        if let Ok((parsed, refused)) = parsed
            && as_ligatures(parsed, &ligatures, &by_component)
        {
            refused.get_or_insert_with(|| "it puts marks on a ligature as on one letter, and another lookup on its parts".into());
        }
    }
    let mut found = Found::default();
    let mut classes: Vec<(u16, bool, &Class)> = Vec::new();
    for (index, parsed) in &read {
        let Ok((Parsed::Marks { role, subtables, .. }, _)) = parsed else { continue };
        for class in subtables.iter().flatten() {
            classes.push((*index, *role == Role::Mark, class));
            found.placings.push(Placing { lookup: *index, on_marks: *role == Role::Mark, name: None });
        }
    }
    found.rivals = rivals(&classes);
    let mut names = Names::default();
    let mut placings = found.placings.iter_mut();
    for (index, parsed) in read {
        let (parsed, refused) = match parsed {
            Ok(parsed) => parsed,
            Err(reason) => {
                found.kept.push((index, reason));
                continue;
            }
        };
        let count = match &parsed {
            Parsed::Marks { subtables, .. } => subtables.iter().map(Vec::len).sum(),
            Parsed::Cursive(_) => 0,
        };
        let own: Vec<&mut Placing> = placings.by_ref().take(count).collect();
        match refused.map_or_else(|| names.give(index, parsed, x_height), |reason| Err(Stop::Kept(reason))) {
            Ok(given) => {
                for (placing, name) in own.into_iter().zip(&given.names) {
                    placing.name.clone_from(name);
                }
                found.lookups.push(given);
            }
            Err(Stop::Kept(reason)) => found.kept.push((index, reason)),
            Err(Stop::Capped) => {}
        }
    }
    let past = capped.into_iter().chain(rest.copied());
    found.kept.extend(past.map(|index| (index, format!("the font has more than {limit} anchor records"))));
    found.tags = tags.into_iter().collect();
    found.approximate = reader.approximate;
    if found.lookups.iter().flat_map(|l| &l.anchors).any(|(_, _, p)| p.dx.is_some() || p.dy.is_some()) {
        found.store = font.gdef().ok().and_then(|g| g.item_var_store()).and_then(Result::ok);
    }
    found
}

/// Writes the anchors of the lookups in `dropped` (the ones the feature code left out) on every
/// master and intermediate layer, gives the glyphs the classes those lookups need, and warns
/// about the lookups that stay feature code.
pub(crate) fn apply(found: &Found, dropped: &HashSet<u16>, d: &mut Decompiled) {
    let mut kept: Vec<String> = found.kept.iter().map(|(i, reason)| format!("lookup {i} ({reason})")).collect();
    kept.extend(found.lookups.iter().filter(|l| !dropped.contains(&l.index)).map(|l| {
        format!("lookup {} (another feature or a contextual rule uses it, or the place of a mark depends on it and on a lookup that stays)", l.index)
    }));
    if !kept.is_empty() {
        let more = kept.len().saturating_sub(MAX_LISTED);
        let more = if more > 0 { format!(" and {more} more") } else { String::new() };
        let shown: Vec<&str> = kept.iter().take(MAX_LISTED).map(String::as_str).collect();
        d.warnings.push(format!("mark attachment that stays feature code instead of anchors: GPOS {}{more}", shown.join("; ")));
    }
    if found.approximate > 0 {
        d.warnings.push(format!(
            "{} {anchors}",
            found.approximate,
            anchors = glyphcraft_model::noun(
                found.approximate,
                "anchor placed on a contour point or adjusted by device tables was read as its x and y only",
                "anchors placed on a contour point or adjusted by device tables were read as their x and y only"
            )
        ));
    }

    let mut per_glyph: BTreeMap<u16, Vec<(&str, Pos)>> = BTreeMap::new();
    let mut listed: HashSet<(u16, &str)> = HashSet::new();
    let mut roles: HashMap<u16, Role> = HashMap::new();
    for l in found.lookups.iter().filter(|l| dropped.contains(&l.index)) {
        for (g, name, p) in &l.anchors {
            let list = per_glyph.entry(*g).or_default();
            if listed.insert((*g, name.as_str())) {
                list.push((name.as_str(), *p));
            }
        }
        roles.extend(l.roles.iter().copied());
    }
    if per_glyph.is_empty() {
        return;
    }
    let data = GlyphData::new().ok();
    let (axes, masters) = (d.font.axes.clone(), Arc::clone(&d.font.masters));
    let mut unvaried = 0usize;
    let mut deltas = DeltaWork::default();
    let mut between = 0usize;
    let mut budget = MAX_PLACED_ANCHORS;
    for (gid, list) in per_glyph {
        let Some(mut g) = d.font.glyphs.get_mut_at(usize::from(gid)) else { continue };
        if let Some(store) = &found.store {
            let placed = g.layers.iter().filter(|l| l.is_master_layer() || !l.info.attrs.coordinates.is_empty());
            let locations: Vec<Vec<F2Dot14>> = placed.filter_map(|l| normalized(&axes, &masters, l)).collect();
            for (outer, inner) in list.iter().flat_map(|(_, p)| [p.dx, p.dy]).flatten() {
                let index = DeltaSetIndex { outer, inner };
                let Some(left) = budget.checked_sub(crate::peaks::work(store, index).saturating_mul(locations.len())) else { break };
                budget = left;
                between += usize::from(!crate::peaks::between(store, index, locations.iter().map(Vec::as_slice)).is_empty());
            }
        }
        for layer in g.layers.iter_mut().filter(|l| l.is_master_layer() || !l.info.attrs.coordinates.is_empty()) {
            let coords = normalized(&axes, &masters, layer);
            for (name, p) in &list {
                let (store, coords) = (found.store.as_ref(), coords.as_deref());
                let (x, y) =
                    (placed(p.x, p.dx, store, coords, &mut deltas, &mut unvaried), placed(p.y, p.dy, store, coords, &mut deltas, &mut unvaried));
                layer.anchors.push(Anchor::new(*name, x, y));
            }
        }
        let (Some(data), Some(role)) = (&data, roles.get(&gid)) else { continue };
        let props = glyph_props(&g, data, false);
        let (category, sub) = (props.category.as_deref(), props.sub_category.as_deref());
        match role {
            Role::Mark if !(category == Some("Mark") && matches!(sub, Some("Nonspacing" | "Spacing Combining"))) => {
                g.info.category = Some("Mark".into());
                g.info.sub_category = Some("Nonspacing".into());
            }
            // The writer puts marks on a base only when it is neither.
            Role::Base if preliminary(category, sub).is_some() => {
                g.info.category = Some("Letter".into());
                g.info.sub_category = Some("Other".into());
            }
            Role::Ligature if sub != Some("Ligature") => {
                if category.is_none() || category == Some("Mark") {
                    g.info.category = Some("Letter".into());
                }
                g.info.sub_category = Some("Ligature".into());
            }
            _ => {}
        }
    }
    Arc::make_mut(&mut d.font.info).params.set(PROPAGATE_ANCHORS, Value::Bool(false));
    if between > 0 {
        d.warnings.push(format!(
            "{between} {coordinates}",
            coordinates = glyphcraft_model::noun(
                between,
                "anchor coordinate that also changes between the glyph's layers was read at the layers only",
                "anchor coordinates that also change between the glyph's layers were read at the layers only"
            )
        ));
    }
    if unvaried > 0 && !axes.is_empty() {
        d.warnings.push(format!(
            "{unvaried} {coordinates}",
            coordinates = glyphcraft_model::noun(
                unvaried,
                "anchor coordinate that varies could not be worked out at a master and keeps the default position",
                "anchor coordinates that vary could not be worked out at a master and keep the default position"
            )
        ));
    }
}

/// A layer's location as normalized coordinates (after `avar`): its own coordinates for an
/// intermediate layer, else its master's. Design coordinates lay the axis range over the
/// normalized ones (minimum −1, default 0, maximum 1), as [`crate::variable`] opens them. `None`
/// for a font without axes.
pub(crate) fn normalized(axes: &[Axis], masters: &[Master], layer: &Layer) -> Option<Vec<F2Dot14>> {
    if axes.is_empty() {
        return None;
    }
    let master = masters.iter().find(|m| m.id == layer.master)?;
    let own = &layer.info.attrs.coordinates;
    let coords = axes
        .iter()
        .enumerate()
        .map(|(i, axis)| {
            let Some(r) = &axis.range else { return F2Dot14::ZERO };
            let design = own.at_place(axes, i).or_else(|| master.location.in_order(axes).get(i).copied()).unwrap_or(r.default);
            let span = if design < r.default { r.default - r.minimum } else { r.maximum - r.default };
            let n = if span > 0.0 && span.is_finite() { (design - r.default) / span } else { 0.0 };
            F2Dot14::from_f64(if n.is_finite() { n.clamp(-1.0, 1.0) } else { 0.0 })
        })
        .collect();
    Some(coords)
}

/// The `GDEF` glyph classes, as numbers: 1 base, 2 ligature, 3 mark, 4 component.
const BASE_CLASS: u16 = 1;
const LIGATURE_CLASS: u16 = 2;
const MARK_CLASS: u16 = 3;

/// A caret's position and the variation index (outer, inner) of one that varies.
type Caret = (i16, Option<(u16, u16)>);

/// What `GDEF` holds that the document can keep.
#[derive(Default)]
pub(crate) struct GdefFound<'a> {
    /// Each classed glyph's class; `None` without a class definition or when it could not be read.
    classes: Option<HashMap<u16, u16>>,
    has_classes: bool,
    /// Each ligature's carets by position, with the variation index of one that varies.
    carets: Vec<(u16, Vec<Caret>)>,
    /// The item variation store the carets' variation indices point into.
    store: Option<ItemVariationStore<'a>>,
    /// The caret list exists and every caret could be read as a position.
    carets_complete: bool,
    has_carets: bool,
    /// The attachment point list has points: feature code keeps them.
    attach: bool,
    /// Carets with device tables, read as their position.
    approximate: usize,
}

/// What [`apply_gdef`] gave back, so the feature code can leave it out.
pub(crate) struct GdefGiven {
    /// The mark writer's classes equal the font's.
    pub classes: bool,
    /// Everything in the `table GDEF` block is given back.
    pub all: bool,
}

/// Reads the glyph classes, carets and attachment points of `font`'s `GDEF`.
pub(crate) fn read_gdef<'a>(font: &FontRef<'a>, glyph_count: usize) -> Option<GdefFound<'a>> {
    let gdef = font.gdef().ok()?;
    let mut steps = MAX_ANCHOR_RULES;
    let mut out = GdefFound::default();
    if let Some(cd) = gdef.glyph_class_def() {
        out.has_classes = true;
        out.classes = cd.ok().and_then(|cd| {
            let mut classes = HashMap::new();
            for (g, class) in cd.iter() {
                steps = steps.checked_sub(1)?;
                if usize::from(g.to_u16()) < glyph_count && class != 0 {
                    classes.insert(g.to_u16(), class);
                }
            }
            Some(classes)
        });
    }
    if let Some(list) = gdef.lig_caret_list() {
        out.has_carets = true;
        out.carets_complete = (|| {
            let list = list.ok()?;
            let cov = list.coverage().ok()?;
            for (g, lig) in cov.iter().zip(list.lig_glyphs().iter()) {
                let lig = lig.ok()?;
                let mut carets = Vec::new();
                for caret in lig.caret_values().iter() {
                    steps = steps.checked_sub(1)?;
                    match caret.ok()? {
                        CaretValue::Format1(c) => carets.push((c.coordinate(), None)),
                        CaretValue::Format2(_) => return None,
                        CaretValue::Format3(c) => {
                            let (index, lost) = variation(Some(c.device()));
                            out.approximate += usize::from(lost);
                            carets.push((c.coordinate(), index));
                        }
                    }
                }
                if usize::from(g.to_u16()) >= glyph_count {
                    return None;
                }
                if !carets.is_empty() {
                    out.carets.push((g.to_u16(), carets));
                }
            }
            Some(())
        })()
        .is_some();
        if !out.carets_complete {
            out.carets.clear();
            out.approximate = 0;
        }
    }
    if out.carets.iter().flat_map(|(_, list)| list).any(|(_, index)| index.is_some()) {
        out.store = gdef.item_var_store().and_then(Result::ok);
    }
    if let Some(Ok(list)) = gdef.attach_list() {
        out.attach = list.attach_points().iter().any(|p| !matches!(p, Ok(p) if p.point_indices().is_empty()));
    }
    Some(out)
}

/// Whether the mark writer counts anchor `name` as attaching: every anchor but a mark's `_name`
/// (a ligature component marker `_2` counts).
fn attaching(name: &str) -> bool {
    match name.strip_prefix('_') {
        Some(rest) => !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()),
        None => true,
    }
}

/// The class the mark writer gives a glyph with this category and subcategory before its
/// anchors are looked at: mark and ligature only.
fn preliminary(category: Option<&str>, sub: Option<&str>) -> Option<u16> {
    match (category, sub) {
        (Some("Mark"), Some("Nonspacing" | "Spacing Combining")) => Some(MARK_CLASS),
        (_, Some("Ligature")) => Some(LIGATURE_CLASS),
        _ => None,
    }
}

/// Writes the carets as anchors, gives glyphs the categories their `GDEF` class needs, and
/// works out whether the mark writer's classes equal the font's. Runs after [`apply`], whose
/// anchors count. `leaving` are glyphs open removes, whose classes say nothing.
pub(crate) fn apply_gdef(gdef: &GdefFound, leaving: &LayerGlyphs, d: &mut Decompiled) -> GdefGiven {
    if gdef.approximate > 0 {
        d.warnings.push(format!(
            "{} {carets}",
            gdef.approximate,
            carets = glyphcraft_model::noun(
                gdef.approximate,
                "ligature caret adjusted by device tables was read as its position only",
                "ligature carets adjusted by device tables were read as their position only"
            )
        ));
    }
    let copies =
        gdef.carets.iter().map(|(g, list)| list.len().saturating_mul(d.font.glyphs.as_arcs().get(usize::from(*g)).map_or(0, |g| g.layers.len())));
    let carets_fit = copies.fold(0, usize::saturating_add) <= MAX_PLACED_ANCHORS;
    if !carets_fit {
        d.warnings.push(format!("the ligature carets stay feature code: the font's layers would hold more than {MAX_PLACED_ANCHORS} of them"));
    }
    let mut wrote = false;
    let mut deltas = DeltaWork::default();
    let mut unvaried = 0usize;
    let (axes, masters) = (d.font.axes.clone(), Arc::clone(&d.font.masters));
    for (gid, carets) in gdef.carets.iter().filter(|_| carets_fit) {
        let Some(mut g) = d.font.glyphs.get_mut_at(usize::from(*gid)) else { continue };
        let mut sorted = carets.clone();
        sorted.sort_unstable();
        for layer in g.layers.iter_mut().filter(|l| l.is_master_layer() || !l.info.attrs.coordinates.is_empty()) {
            let coords = normalized(&axes, &masters, layer);
            let present: HashSet<String> = layer.anchors.iter().map(|a| &a.name).filter(|n| n.starts_with("caret_")).cloned().collect();
            for (i, (x, index)) in sorted.iter().enumerate() {
                let name = format!("caret_{}", i + 1);
                if !present.contains(&name) {
                    let x = placed(*x, *index, gdef.store.as_ref(), coords.as_deref(), &mut deltas, &mut unvaried);
                    layer.anchors.push(Anchor::new(name, x, 0.0));
                }
            }
        }
        wrote = true;
    }
    if unvaried > 0 && !axes.is_empty() {
        d.warnings.push(format!(
            "{unvaried} {carets}",
            carets = glyphcraft_model::noun(
                unvaried,
                "ligature caret that varies could not be worked out at a master and keeps the default position",
                "ligature carets that vary could not be worked out at a master and keep the default position"
            )
        ));
    }
    if wrote {
        Arc::make_mut(&mut d.font.info).params.set(PROPAGATE_ANCHORS, Value::Bool(false));
    }

    let mut classes_given = false;
    if let (Some(classes), Ok(data)) = (&gdef.classes, GlyphData::new()) {
        classes_given = true;
        let mut overrides: Vec<(usize, Option<&str>, &str)> = Vec::new();
        for (i, g) in d.font.glyphs.as_arcs().iter().enumerate() {
            if u16::try_from(i).is_ok_and(|id| leaving.contains_key(&id)) {
                continue;
            }
            let class = u16::try_from(i).ok().and_then(|id| classes.get(&id)).copied().unwrap_or(0);
            let props = glyph_props(g, &data, false);
            let (category, sub) = (props.category.as_deref(), props.sub_category.as_deref());
            let mut first = preliminary(category, sub);
            if class == MARK_CLASS && first != Some(MARK_CLASS) {
                overrides.push((i, Some("Mark"), "Nonspacing"));
                first = Some(MARK_CLASS);
            } else if class == LIGATURE_CLASS && first != Some(LIGATURE_CLASS) {
                let category = (category.is_none() || category == Some("Mark")).then_some("Letter");
                overrides.push((i, category, "Ligature"));
                first = Some(LIGATURE_CLASS);
            }
            let anchored = g.layers.iter().find(|l| l.is_master_layer()).is_some_and(|l| l.anchors.iter().any(|a| attaching(&a.name)));
            let computed = match first {
                Some(MARK_CLASS) => MARK_CLASS,
                Some(_) if anchored => LIGATURE_CLASS,
                None if anchored => BASE_CLASS,
                _ => 0,
            };
            classes_given &= computed == class;
        }
        for (i, category, sub) in overrides {
            let Some(mut g) = d.font.glyphs.get_mut_at(i) else { continue };
            if let Some(category) = category {
                g.info.category = Some(category.into());
            }
            g.info.sub_category = Some(sub.into());
        }
    }
    let classes_kept = gdef.has_classes && !classes_given;
    let carets_kept = gdef.has_carets && !(gdef.carets_complete && carets_fit);
    GdefGiven { classes: classes_given, all: !classes_kept && !carets_kept && !gdef.attach }
}

/// Export sets the advance of a nonspacing mark to 0. A mark that has an advance in the font, as many vowel signs of Indian
/// scripts have, becomes a spacing one and keeps it.
pub(crate) fn keep_mark_widths(font: &mut glyphcraft_model::Font) {
    let Ok(data) = GlyphData::new() else { return };
    let wide = |g: &glyphcraft_model::Glyph| g.layers.iter().any(|l| l.is_master_layer() && l.width != 0.0);
    let marks: Vec<usize> = font
        .glyphs
        .iter()
        .enumerate()
        .filter(|(_, g)| wide(g))
        .filter(|(_, g)| {
            let props = glyph_props(g, &data, false);
            props.category.as_deref() == Some("Mark") && props.sub_category.as_deref() == Some("Nonspacing")
        })
        .map(|(at, _)| at)
        .collect();
    for at in marks {
        if let Some(mut g) = font.glyphs.get_mut_at(at) {
            g.info.sub_category = Some("Spacing Combining".into());
        }
    }
}

#[cfg(test)]
#[path = "anchors_tests.rs"]
pub(crate) mod tests;
