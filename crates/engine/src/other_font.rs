//! Another font beside the document's: reading it, which letters and drawings of the two go together and in what they
//! differ, and taking letters and kerning pairs over from it (`document.takeFrom`, and Compare in the window).
//!
//! Letters go by their name, and those left over by their character. Two drawings are the same when every point lies
//! at the same place; one that only stands elsewhere is moved, not drawn anew. A compiled font has other points for the
//! same shape, so there the black is compared.
//!
//! A letter is taken as it looks there: its parts that differ or are gone come along, and parts that do not stand where
//! automatic alignment would put them stay where they are ([`crate::stated_placement`]). The letters built from a taken
//! one follow after the command, as after every other. One that looks as it does there already, and that following would
//! move away from it, is held in place: taking a letter makes no new difference.
//!
//! A letter the document lacks brings more than its drawings: the layers beside them that have a part in the font come too, on the axes
//! of the document ([`Matched::beside`]).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, Weak};

use glyphcraft_compile::drawing::shown_outline;
use glyphcraft_components::align::{AlignMode, aligned_components};
use glyphcraft_geom::{BezPath, Shape as _};
use glyphcraft_hinting::Renumbered;
use glyphcraft_interp::places::Places;
use glyphcraft_model::alternates::in_plain_form;
use glyphcraft_model::attach::used_glyph;
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::plist::{Str, Value as PlistValue};
use glyphcraft_model::{Axis, Font, Glyph, Hint, KernGroups, KernWrite, Layer, LayerAttrs, Master, Shape, SourceFormat};
use glyphcraft_spacing::kerning::{Direction, GroupSide, Position, Side, facing, members};

use crate::cmd::layers::{MAX_LAYERS, new_layer_id};
use crate::cmd::merged_layers::{drop_tags, leave_out_crowded, say_on, tags_left};
use crate::interp_cache::parts_of;
use crate::io::Stamp;
use crate::stated_placement::{Copies, ROUNDING};
use crate::{EngineError, Result, Session, image_carry};

/// How far two values lie apart that count as one, in units: between sources, and with a compiled font, which rounds.
pub const EXACT: f64 = 1e-3;
const ROUNDED: f64 = 0.75;
/// The part of the black in which the same letter may differ between a source and a compiled font.
const SHARE: f64 = 0.01;
/// How many letters of a compiled font have their black compared point by point; the rest go by size and area.
pub const BLACK: usize = 4_000;
/// Most letters a plan follows from part to part.
const MAX_PARTS: usize = 100_000;

// ── Reading ─────────────────────────────────────────────────────────────────────────────────────

/// A font read from a file to be held against the document.
#[derive(Clone, Debug)]
pub struct OtherFont {
    pub path: PathBuf,
    pub font: Arc<Font>,
    /// The units per em the file has, when the font was brought to other ones.
    pub scaled: Option<u16>,
    /// The files as they were read; `None` when they cannot be told from later ones.
    stamp: Option<Stamp>,
}

/// `font` with `units_per_em`, and the ones it had when they were others.
pub fn at_units_per_em(font: Arc<Font>, units_per_em: u16) -> Result<(Arc<Font>, Option<u16>)> {
    let had = font.units_per_em;
    if had == units_per_em {
        return Ok((font, None));
    }
    let (scaled, _) = glyphcraft_fontinfo::scale::scale_font_reporting(&font, units_per_em)
        .map_err(|e| EngineError::Io(format!("the other font cannot be brought to {units_per_em} units per em: {e}")))?;
    Ok((Arc::new(scaled), Some(had)))
}

impl OtherFont {
    /// Reads the font at `path`, a source or a compiled font, and brings it to `units_per_em`.
    pub fn read(path: &Path, units_per_em: u16) -> Result<OtherFont> {
        let before = crate::io::stamp(path);
        let (font, _) = crate::io::open(path, None)?;
        // A file that changed while it was read cannot be told apart from a later one.
        let stamp = crate::io::document_stamp(path, &font, font.source.format).filter(|_| before == crate::io::stamp(path));
        let (font, scaled) = at_units_per_em(Arc::new(font), units_per_em)?;
        Ok(OtherFont { path: path.to_path_buf(), font, scaled, stamp })
    }
}

/// The font lent last ([`Session::lend_font`]).
#[derive(Default)]
struct Lent(Option<LentFont>);

struct LentFont {
    path: PathBuf,
    scaled: Option<u16>,
    stamp: Stamp,
    font: Weak<Font>,
}

impl Session {
    /// Tells the session of a font a window read on a thread of its own and still holds: a command that reads the same
    /// file takes this one as long as the file has not changed since.
    pub fn lend_font(&mut self, other: &OtherFont) {
        let Some(stamp) = other.stamp.clone() else { return };
        let lent = LentFont { path: other.path.clone(), scaled: other.scaled, stamp, font: Arc::downgrade(&other.font) };
        self.slot_mut::<Lent>().0 = Some(lent);
    }

    /// The font at `path` with `units_per_em`: the one lent, else read now.
    pub(crate) fn other_font(&self, path: &Path, units_per_em: u16) -> Result<OtherFont> {
        let lent = self.slot::<Lent>().and_then(|l| l.0.as_ref()).filter(|l| l.path == path);
        if let Some((lent, font)) = lent.and_then(|l| Some((l, l.font.upgrade()?)))
            && font.units_per_em == units_per_em
            && crate::io::document_stamp(path, &font, font.source.format).as_ref() == Some(&lent.stamp)
        {
            return Ok(OtherFont { path: path.to_path_buf(), font, scaled: lent.scaled, stamp: Some(lent.stamp.clone()) });
        }
        OtherFont::read(path, units_per_em)
    }
}

// ── What goes together ──────────────────────────────────────────────────────────────────────────

/// In what a letter differs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct What {
    /// Its own drawing has other points or parts.
    pub drawn: bool,
    /// The same drawing stands higher or lower.
    pub moved: bool,
    /// The room beside it, and with it the width.
    pub space: bool,
    pub anchors: bool,
    /// Only a letter it is made of differs.
    pub parts: bool,
    /// Its name, or the characters it stands for.
    pub codes: bool,
}

impl What {
    fn or(self, other: What) -> What {
        What {
            drawn: self.drawn || other.drawn,
            moved: self.moved || other.moved,
            space: self.space || other.space,
            anchors: self.anchors || other.anchors,
            parts: self.parts || other.parts,
            codes: self.codes || other.codes,
        }
    }

    /// Whether what is built from the letter differs with it.
    fn matters(self) -> bool {
        self.drawn || self.moved || self.space || self.anchors
    }
}

/// The drawings both fonts have, in the order of the font: by place and name, by a single name, by place, by name; a drawing alone goes
/// with a single one, and with nothing in common the ones both fonts start from do. The id here, the id there.
pub fn masters(now: &Font, then: &Font) -> Vec<(String, String)> {
    let found = masters_in_common(now, then, false);
    if found.is_empty()
        && let (Ok(a), Ok(b)) = (now.default_master(), then.default_master())
    {
        return vec![(a.id.clone(), b.id.clone())];
    }
    found
}

/// The masters both fonts have, each once, in the order of `now`: by place and name, by a name each font has once, by place, by
/// name: two fonts need not measure their places alike. The id here, the id there. An id says something only when both are one document, where it comes first: fonts that have nothing to do with each
/// other all begin at `m01`.
pub(crate) fn masters_in_common(now: &Font, then: &Font, one_document: bool) -> Vec<(String, String)> {
    let axes_alike = !now.axes.is_empty() && now.axes.len() == then.axes.len() && now.axes.iter().zip(then.axes.iter()).all(|(a, b)| a.tag == b.tag);
    let place = |a: &Master, b: &Master| {
        axes_alike && (0..now.axes.len()).all(|i| (a.location.design(&now.axes, i) - b.location.design(&then.axes, i)).abs() < EXACT)
    };
    let name = |a: &Master, b: &Master| now.master_name(a).eq_ignore_ascii_case(then.master_name(b));
    let mut used: HashSet<&str> = HashSet::new();
    let mut found: HashMap<&str, &str> = HashMap::new();
    let once = |a: &Master, b: &Master| {
        name(a, b) && now.masters.iter().filter(|x| name(x, b)).count() == 1 && then.masters.iter().filter(|x| name(a, x)).count() == 1
    };
    for pass in usize::from(!one_document)..5 {
        for a in now.masters.iter() {
            if found.contains_key(a.id.as_str()) {
                continue;
            }
            let fits = |b: &Master| match pass {
                0 => a.id == b.id,
                1 => place(a, b) && name(a, b),
                2 => once(a, b),
                3 => place(a, b),
                _ => name(a, b),
            };
            let b = then.masters.iter().find(|b| !used.contains(b.id.as_str()) && fits(b));
            if let Some(b) = b {
                used.insert(b.id.as_str());
                found.insert(a.id.as_str(), b.id.as_str());
            }
        }
    }
    now.masters.iter().filter_map(|a| found.get(a.id.as_str()).map(|b| (a.id.clone(), (*b).to_string()))).collect()
}

/// The names of the parts of `glyph`, in any drawing: its components, and the corners, caps, segments and brushes on its outlines.
pub fn parts(glyph: &Glyph) -> impl Iterator<Item = &str> {
    glyph.layers.iter().filter(|l| l.is_master_layer()).flat_map(parts_of)
}

/// A layer beside the drawings of a letter that comes with it from a font that is no other state of the document.
struct Beside<'g> {
    /// The master of the document it goes to.
    master: String,
    layer: &'g Layer,
    /// Its id in the document.
    id: String,
    /// What it is, on the axes of the document.
    attrs: LayerAttrs,
}

/// What [`Matched::beside`] finds.
#[derive(Default)]
struct Besides<'g> {
    layers: Vec<Beside<'g>>,
    /// An intermediate or alternate layer stays behind.
    behind: bool,
    /// With the masters there are more than [`MAX_LAYERS`]: these are the first of them.
    full: bool,
}

/// The document's font and another one, with the letters and drawings that go together.
pub struct Matched<'f> {
    pub now: &'f Font,
    pub then: &'f Font,
    /// The drawings both have ([`masters`]).
    pub masters: Vec<(String, String)>,
    /// The letters both have: here and there.
    pub both: Vec<(&'f Arc<Glyph>, &'f Arc<Glyph>)>,
    pub new: Vec<&'f Arc<Glyph>>,
    pub gone: Vec<&'f Arc<Glyph>>,
    /// The name here of a letter that has another name there, by the name there.
    pub renamed: HashMap<&'f str, &'f str>,
    /// One of them is compiled: it keeps neither the points nor the names of anchors and groups.
    pub loose: bool,
    /// How far two values lie apart that count as one.
    pub near: f64,
    /// For each axis of the font the place of the one it goes together with there: it has its tag, and the drawings both have stand at
    /// the same place on it.
    axes: Vec<Option<usize>>,
    /// The layers some component there is drawn from, by their letter and id. Read once it is asked for.
    drawn_from: OnceLock<HashSet<(&'f str, &'f str)>>,
}

impl<'f> Matched<'f> {
    pub fn of(now: &'f Font, then: &'f Font) -> Matched<'f> {
        let compiled = |f: &Font| f.source.format == SourceFormat::Binary;
        let loose = compiled(now) != compiled(then);
        let masters = masters(now, then);
        let mut out = Matched {
            now,
            then,
            axes: axes_together(now, then, &masters),
            drawn_from: OnceLock::new(),
            masters,
            both: Vec::with_capacity(now.glyphs.len()),
            new: Vec::new(),
            gone: Vec::new(),
            renamed: HashMap::new(),
            loose,
            near: if loose { ROUNDED } else { EXACT },
        };
        let mut left: HashMap<u32, &'f Arc<Glyph>> = HashMap::new();
        for glyph in then.glyphs.iter().filter(|g| now.glyph(&g.name).is_none()) {
            for code in &glyph.unicodes {
                left.entry(*code).or_insert(glyph);
            }
        }
        let mut taken: HashSet<&str> = HashSet::new();
        for glyph in now.glyphs.iter() {
            if let Some(there) = then.glyph(&glyph.name) {
                out.both.push((glyph, there));
                continue;
            }
            let by_code = glyph.unicodes.iter().find_map(|c| left.get(c).copied()).filter(|g| !taken.contains(g.name.as_str()));
            match by_code {
                Some(there) => {
                    taken.insert(there.name.as_str());
                    out.renamed.insert(there.name.as_str(), glyph.name.as_str());
                    out.both.push((glyph, there));
                }
                None => out.new.push(glyph),
            }
        }
        out.gone = then.glyphs.iter().filter(|g| now.glyph(&g.name).is_none() && !taken.contains(g.name.as_str())).collect();
        out
    }

    /// What the font calls the letter the other one calls `there`.
    pub fn name_here<'a>(&'a self, there: &'a str) -> &'a str {
        self.renamed.get(there).copied().unwrap_or(there)
    }

    /// The font's own letter for the one the other font calls `there`.
    fn here(&self, there: &str) -> Option<&'f Arc<Glyph>> {
        self.now.glyph(self.name_here(there))
    }

    /// In what the letter `a` differs from `b` of the other font by itself, and at which drawings. `black` counts down
    /// the letters whose black is compared closely.
    pub fn what(&self, data: &GlyphData, a: &Arc<Glyph>, b: &Arc<Glyph>, black: &mut usize) -> (What, Vec<String>) {
        let mut all = What { codes: a.name != b.name || !same_codes(&a.unicodes, &b.unicodes), ..What::default() };
        let mut at = Vec::new();
        if Arc::ptr_eq(a, b) {
            return (all, at);
        }
        for (here, there) in &self.masters {
            let what = match (a.layer(here), b.layer(there)) {
                (Some(x), Some(y)) => {
                    let mut by = shift(&x.shapes, &y.shapes, &self.renamed, self.near);
                    if by.is_none() && self.loose {
                        let (p, q) = (shown_outline(self.now, a, here).unwrap_or_default(), shown_outline(self.then, b, there).unwrap_or_default());
                        let closely = *black > 0;
                        *black = black.saturating_sub(1);
                        by = same_black(&p, &q, closely).then_some((0.0, 0.0));
                    }
                    let mut off = by.unwrap_or_default();
                    let mut what = What {
                        drawn: by.is_none(),
                        moved: off.1.abs() > self.near,
                        space: off.0.abs() > self.near || (x.width - y.width).abs() > self.near,
                        ..What::default()
                    };
                    if (what.drawn || what.moved || what.space) && self.rounded(data, (a, x), (b, y)) {
                        (what, off) = (What::default(), (0.0, 0.0));
                    }
                    What { anchors: !self.loose && anchors_differ(x, y, off), ..what }
                }
                (None, None) => What::default(),
                _ => What { drawn: true, ..What::default() },
            };
            if what != What::default() {
                at.push(here.clone());
                all = all.or(what);
            }
        }
        (all, at)
    }

    /// Whether the layers `x` here and `y` there, each with its glyph, differ by no more than rounding, where automatic
    /// alignment places everything on both. A file states whole units and alignment works them out: taking `y` would give
    /// `x` again. A height that is the designer's has to be the same on both.
    fn rounded(&self, data: &GlyphData, (a, x): (&Glyph, &Layer), (b, y): (&Glyph, &Layer)) -> bool {
        let follows = |font: &Font, glyph: &Glyph, layer: &Layer| {
            let aligned = aligned_components(font, data, glyph, layer);
            let height = |i: &usize| match layer.shapes.get(*i) {
                Some(Shape::Component(c)) => {
                    let [.., y] = c.affine().as_coeffs();
                    y
                }
                _ => 0.0,
            };
            let free: Vec<f64> = aligned.iter().filter(|(_, mode)| *mode == AlignMode::Horizontal).map(|(i, _)| height(i)).collect();
            (!layer.shapes.is_empty() && aligned.len() == layer.shapes.len()).then_some(free)
        };
        let by = ROUNDING - EXACT;
        (x.width - y.width).abs() <= by
            && shift(&x.shapes, &y.shapes, &self.renamed, by).is_some_and(|(dx, dy)| dx.abs() <= by && dy.abs() <= by)
            && follows(self.now, a, x)
                .zip(follows(self.then, b, y))
                .is_some_and(|(here, there)| here.len() == there.len() && here.iter().zip(&there).all(|(p, q)| (p - q).abs() <= self.near))
    }
}

/// How far the drawing `a` stands from the same drawing `b`; `None` when they are not the same.
fn shift(a: &[Shape], b: &[Shape], renamed: &HashMap<&str, &str>, near: f64) -> Option<(f64, f64)> {
    if a.len() != b.len() {
        return None;
    }
    let mut by: Option<(f64, f64)> = None;
    let mut fits = |x: f64, y: f64| {
        let (dx, dy) = *by.get_or_insert((x, y));
        (dx - x).abs() <= near && (dy - y).abs() <= near
    };
    for (x, y) in a.iter().zip(b) {
        let same = match (x, y) {
            (Shape::Path(x), Shape::Path(y)) => {
                x.closed == y.closed
                    && x.nodes.len() == y.nodes.len()
                    && x.from_start().zip(y.from_start()).all(|(p, q)| p.kind == q.kind && fits(p.x - q.x, p.y - q.y))
            }
            (Shape::Component(x), Shape::Component(y)) => {
                let name = renamed.get(y.glyph.as_str()).copied().unwrap_or(y.glyph.as_str());
                let [a, b, c, d, e, f] = x.affine().as_coeffs();
                let [k, l, m, n, o, p] = y.affine().as_coeffs();
                let turned = [(a, k), (b, l), (c, m), (d, n)].iter().any(|(v, w)| (v - w).abs() > 1e-4);
                x.glyph == name && !turned && x.info.smart_values == y.info.smart_values && fits(e - o, f - p)
            }
            (x, y) => x == y && fits(0.0, 0.0),
        };
        if !same {
            return None;
        }
    }
    Some(by.unwrap_or_default())
}

/// Whether the anchors differ, with the drawing `dx`, `dy` away from the other one.
fn anchors_differ(a: &Layer, b: &Layer, (dx, dy): (f64, f64)) -> bool {
    a.anchors.len() != b.anchors.len()
        || a.anchors.iter().any(|x| {
            let there = b.anchors.iter().find(|y| y.name == x.name);
            there.is_none_or(|y| (x.x - y.x - dx).abs() > EXACT || (x.y - y.y - dy).abs() > EXACT)
        })
}

/// Whether two outlines make the same black, though their points differ. `closely` compares it all over.
pub fn same_black(a: &BezPath, b: &BezPath, closely: bool) -> bool {
    if a.elements().is_empty() || b.elements().is_empty() {
        return a.elements().is_empty() == b.elements().is_empty();
    }
    let (x, y) = (a.bounding_box(), b.bounding_box());
    if !(x.is_finite() && y.is_finite()) {
        return false;
    }
    let far = [x.x0 - y.x0, x.y0 - y.y0, x.x1 - y.x1, x.y1 - y.y1].into_iter().any(|d| d.abs() > 2.0 * ROUNDED);
    if far {
        return false;
    }
    if closely && let Ok(off) = glyphcraft_pathops::coverage_difference(std::slice::from_ref(a), std::slice::from_ref(b)) {
        return off.within(1.0, SHARE);
    }
    let (p, q) = (a.area().abs(), b.area().abs());
    (p - q).abs() <= SHARE * p.max(q).max(1.0)
}

fn same_codes(a: &[u32], b: &[u32]) -> bool {
    a.len() == b.len() && a.iter().all(|c| b.contains(c))
}

// ── Letters ─────────────────────────────────────────────────────────────────────────────────────

/// Which of the letters that a letter is made of come along with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Parts {
    Leave,
    /// Those the font lacks. One it has stays as the font draws it.
    Missing,
    /// Those the font lacks, and those that differ: the letter looks as it does there.
    Differing,
}

/// The place in the axes of `then` of each axis of `now` that goes together with one ([`Matched::axes`]).
fn axes_together(now: &Font, then: &Font, masters: &[(String, String)]) -> Vec<Option<usize>> {
    let pairs = || masters.iter().filter_map(|(here, there)| Some((now.master(here).ok()?, then.master(there).ok()?)));
    let of = |(i, axis): (usize, &Axis)| {
        let there = then.axes.iter().position(|other| other.tag == axis.tag)?;
        let same = |(a, b): (&Master, &Master)| (a.location.design(&now.axes, i) - b.location.design(&then.axes, there)).abs() < EXACT;
        pairs().all(same).then_some(there)
    };
    now.axes.iter().enumerate().map(of).collect()
}

/// What is taken when letters of the other font are.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    /// The letters, by their names there.
    pub letters: Vec<String>,
    /// The parts that come along, by their names there.
    pub along: Vec<String>,
    /// For each part that comes along a letter that is made of it. By their names there.
    pub needed_by: HashMap<String, String>,
    /// The letters of the font that change too, because they are built from one that is taken.
    pub follow: Vec<String>,
    /// Letters built from one that is taken that look as they do there already, and that following would change: they are
    /// held in place. By their names there.
    pub held: Vec<String>,
    /// The letters asked for that are locked in the font and stay as they are, by their names here.
    pub locked: Vec<String>,
    /// The same of the parts that would come along.
    pub locked_parts: Vec<String>,
}

impl Matched<'_> {
    /// What comes along when the letters the other font calls `chosen` are taken, with those of the letters they are made of
    /// that `with` names, at the drawing `only` of the font or at all of them. `kin` says that both are the same font at different
    /// times: then the layers beside the drawings come too. A name the other font lacks is passed over.
    pub fn plan<'n>(&self, data: &GlyphData, chosen: impl IntoIterator<Item = &'n str>, with: Parts, only: Option<&str>, kin: bool) -> Plan {
        let mut out = Plan::default();
        let mut black = BLACK;
        // Whether a letter that is taken gets the layers beside its drawings too, as `take` does it.
        let layered = |added: bool| added || (kin && only.is_none());
        let plain = plain(self.then, kin);
        // By the names there: the letters met, and those whose parts are looked at, with whether their other layers come.
        // By the names here: what changes.
        let mut met: HashSet<&str> = HashSet::new();
        let mut names: Vec<(&str, bool)> = Vec::new();
        let mut changed: HashSet<&str> = HashSet::new();
        for name in chosen {
            let Some(old) = self.then.glyph(name).filter(|g| met.insert(g.name.as_str())) else { continue };
            let here = self.here(&old.name);
            if let Some(here) = here {
                if here.info.locked {
                    out.locked.push(here.name.clone());
                    continue;
                }
                if self.what(data, here, old, &mut black).0.matters() {
                    changed.insert(&here.name);
                }
            }
            out.letters.push(old.name.clone());
            names.push((old.name.as_str(), layered(here.is_none())));
        }
        // Every part of them, also of those that are the same themselves.
        let mut at = 0;
        while let Some((name, others)) = names.get(at).copied().filter(|_| with != Parts::Leave) {
            at += 1;
            let Some(glyph) = self.then.glyph(name).filter(|_| names.len() < MAX_PARTS) else { continue };
            // The layers of a letter that is added are those of the plain form.
            let glyph = plain.as_ref().filter(|_| others).and_then(|font| font.glyph(name)).unwrap_or(glyph);
            for part in self.parts_taken(glyph, others, kin) {
                let Some(old) = self.then.glyph(part).filter(|g| met.insert(g.name.as_str())) else { continue };
                let Some(here) = self.here(&old.name) else {
                    names.push((old.name.as_str(), layered(true)));
                    out.along.push(old.name.clone());
                    out.needed_by.insert(old.name.clone(), name.to_string());
                    continue;
                };
                if with == Parts::Missing {
                    continue;
                }
                let differs = self.what(data, here, old, &mut black).0.matters();
                names.push((old.name.as_str(), differs && !here.info.locked && layered(false)));
                if !differs {
                    continue;
                }
                if here.info.locked {
                    out.locked_parts.push(here.name.clone());
                } else {
                    out.along.push(old.name.clone());
                    out.needed_by.insert(old.name.clone(), name.to_string());
                    changed.insert(&here.name);
                }
            }
        }
        if !changed.is_empty() {
            out.follow = followers(self.now, &changed);
            out.held = self.held(data, &out, only, &mut black);
            let held: HashSet<&str> = out.held.iter().map(|there| self.name_here(there)).collect();
            out.follow.retain(|name| !held.contains(name.as_str()));
        }
        out
    }

    /// [`Plan::held`] of a plan with its letters and those that follow, at the drawing `only` or at all of them.
    fn held(&self, data: &GlyphData, plan: &Plan, only: Option<&str>, black: &mut usize) -> Vec<String> {
        // A compiled font says nothing of alignment.
        if self.loose || plan.follow.is_empty() {
            return Vec::new();
        }
        let follow: HashSet<&str> = plan.follow.iter().map(String::as_str).collect();
        // Those hold what they need by themselves.
        let taken: HashSet<&str> = plan.letters.iter().map(String::as_str).collect();
        let mut copies = Copies::new(self.then, self.now, data);
        let mut out = Vec::new();
        for (here, old) in self.both.iter().filter(|(here, old)| follow.contains(here.name.as_str()) && !taken.contains(old.name.as_str())) {
            let what = self.what(data, here, old, black).0;
            if here.info.locked || what.drawn || what.moved || what.space {
                continue;
            }
            let mut masters = self.masters.iter().filter(|(here, _)| only.is_none_or(|o| o == here));
            if masters.any(|(_, there)| old.layer(there).is_some_and(|layer| copies.holds(&old.name, layer))) {
                out.push(old.name.clone());
            }
        }
        out
    }

    /// The parts of `glyph` of the other font: those of its drawings, and with `others` those of the layers beside them
    /// that come with it.
    fn parts_taken<'g>(&self, glyph: &'g Glyph, others: bool, kin: bool) -> Vec<&'g str> {
        let drawings = glyph.layers.iter().filter(|l| l.is_master_layer()).flat_map(parts_of);
        if !others {
            return drawings.collect();
        }
        if !kin {
            return drawings.chain(self.beside(glyph).layers.into_iter().flat_map(|one| parts_of(one.layer))).collect();
        }
        let comes = |l: &&Layer| l.is_master_layer() || self.masters.iter().any(|(_, there)| *there == l.master);
        glyph.layers.iter().filter(comes).flat_map(parts_of).collect()
    }

    /// The master there whose drawing of `old`, a letter the font lacks, the master `here` gets, and whether the two go together. One that
    /// goes with none, or with one that has no drawing of it, gets the drawing of the master that font starts from, else the first one there
    /// is.
    fn source<'g>(&self, old: &'g Glyph, here: &str) -> Option<(&'g str, bool)> {
        let of = |id: &str| old.layer(id).map(|layer| layer.id.as_str());
        let own = self.masters.iter().find(|(a, _)| a == here).and_then(|(_, there)| of(there));
        own.map(|id| (id, true)).or_else(|| self.then.masters.iter().find_map(|master| of(&master.id)).map(|id| (id, false)))
    }

    /// The layers beside the drawings of `old`, a letter the font lacks, that come with it from a font that is no other state of this one.
    ///
    /// - The poles of a smart glyph, color layers and bitmaps go with the drawing of their master, to every master that gets it. A color of a
    ///   palette keeps its number.
    /// - An intermediate layer comes where its master has one that goes with it, an alternate one wherever the drawing goes, both only when
    ///   the axes they are about go together.
    /// - A kept version and a layer to draw on have no part in the font and stay behind, but for one that a component is drawn from.
    fn beside<'g>(&self, old: &'g Glyph) -> Besides<'g> {
        let others = || old.layers.iter().filter(|l| !l.is_master_layer());
        let mut out = Besides::default();
        if others().next().is_none() {
            return out;
        }
        let mut taken: HashSet<String> = self.now.masters.iter().map(|m| m.id.clone()).chain(old.layers.iter().map(|l| l.id.clone())).collect();
        for here in self.now.masters.iter() {
            let Some((there, goes_with)) = self.source(old, &here.id) else { continue };
            for layer in others().filter(|l| l.master == there) {
                if layer.is_backup_layer() && !self.drawn_from().contains(&(old.name.as_str(), layer.id.as_str())) {
                    continue;
                }
                let mut attrs = layer.info.attrs.clone();
                if is_bound(layer) && ((!goes_with && !attrs.coordinates.is_empty()) || !self.say_here(&mut attrs, there)) {
                    continue;
                }
                // Fonts that have nothing to do with each other name their masters alike, so a layer there can have the id of a master here.
                let keeps = goes_with && !self.now.masters.iter().any(|m| m.id == layer.id);
                let id = if keeps { Some(layer.id.clone()) } else { new_layer_id(&format!("{}|{}", layer.id, here.id), |id| taken.contains(id)) };
                let Some(id) = id else { continue };
                if self.now.masters.len().saturating_add(out.layers.len()) >= MAX_LAYERS {
                    out.full = true;
                    return out;
                }
                taken.insert(id.clone());
                out.layers.push(Beside { master: here.id.clone(), layer, id, attrs });
            }
        }
        let came: HashSet<&str> = out.layers.iter().map(|one| one.layer.id.as_str()).collect();
        out.behind = others().any(|l| is_bound(l) && !came.contains(l.id.as_str()));
        out
    }

    /// Where the master `there` stands on the axes of the other font.
    fn place_there(&self, there: &str) -> Vec<f64> {
        self.then.master(there).map(|m| m.location.in_order(&self.then.axes).into_owned()).unwrap_or_default()
    }

    /// Says on the axes of the font what `attrs`, of a layer of the master `there`, say of a place on those of the other one. `false` where
    /// these do not go together.
    fn say_here(&self, attrs: &mut LayerAttrs, there: &str) -> bool {
        say_on(attrs, (&*self.then.axes, self.place_there(there).as_slice()), &self.now.axes, &self.axes)
    }

    fn drawn_from(&self) -> &HashSet<(&str, &str)> {
        self.drawn_from.get_or_init(|| {
            let shapes = self.then.glyphs.iter().flat_map(|g| &g.layers).flat_map(|l| &l.shapes);
            let from = shapes.filter_map(|s| if let Shape::Component(c) = s { Some((c.glyph.as_str(), c.info.master_id.as_deref()?)) } else { None });
            from.collect()
        })
    }

    /// The letters of `plan` the font lacks.
    pub(crate) fn added(&self, plan: &Plan) -> Vec<String> {
        plan.along.iter().chain(&plan.letters).filter(|n| self.here(n).is_none()).cloned().collect()
    }

    /// Takes the letters of `plan` over into `font`, the font [`Matched::now`] on its way to change, whose numbers the axes of
    /// [`Matched::then`] have: at the drawing `only`
    /// of it, or at all of them. `kin` says that both are the same font at different times, so that everything else a
    /// letter holds comes back with it. An error says which letter would get more than [`MAX_LAYERS`]; `font` is half changed then.
    pub(crate) fn take(&self, font: &mut Font, data: &GlyphData, plan: &Plan, only: Option<&str>, kin: bool) -> std::result::Result<Taken, String> {
        let keyed = image_carry::keyed(self.then);
        let from = keyed.as_ref().unwrap_or(self.then);
        let plain = plain(from, kin);
        let copies = Copies::new(self.then, self.now, data);
        let (plain, places) = (plain.as_ref().unwrap_or(from), Places::of(font));
        let tags = if kin { Vec::new() } else { tags_left(&self.then.axes, &self.now.axes, &self.axes) };
        let mut taking = Taking { matched: self, from, plain, kin, copies, places, tags, beside: HashMap::new(), out: Taken::default() };
        let mut codes: HashSet<u32> = font.glyphs.iter().flat_map(|g| g.unicodes.iter().copied()).collect();
        // Parts first: a letter that is added needs what it is made of.
        for name in plan.along.iter().chain(&plan.letters) {
            let Some(old) = from.glyph(name) else { continue };
            let Some(here) = self.here(name) else {
                taking.add(font, old, &mut codes)?;
                continue;
            };
            let Ok(mut glyph) = font.glyph_mut(&here.name) else { continue };
            for (here, there) in self.masters.iter().filter(|(here, _)| only.is_none_or(|o| o == here)) {
                taking.put(&mut glyph, old, here, there);
            }
            if kin && only.is_none() {
                glyph.info.metrics_keys = old.info.metrics_keys.clone();
                glyph.info.tidy();
                // The other layers of a drawing that font did not have yet stay.
                glyph.layers.retain(|l| l.is_master_layer() || !self.masters.iter().any(|(here, _)| *here == l.master));
                taking.put_others(&mut glyph, old);
            }
        }
        for name in &plan.held {
            let (Some(old), Some(here)) = (self.then.glyph(name), self.here(name)) else { continue };
            let Ok(mut glyph) = font.glyph_mut(&here.name) else { continue };
            for (here, there) in self.masters.iter().filter(|(here, _)| only.is_none_or(|o| o == here)) {
                if let (Some(layer), Some(mine)) = (old.layer(there), glyph.layer_mut(here)) {
                    taking.copies.hold(&old.name, layer, mine);
                }
            }
        }
        if keyed.is_some() {
            image_carry::settle(font, &self.then.files);
        }
        Ok(taking.out)
    }
}

/// `font` with each master layer holding the main design, where it is not so and the font is no other state of the document: a letter that
/// is added may have to do without its alternate layers.
fn plain(font: &Font, kin: bool) -> Option<Font> {
    if kin { None } else { in_plain_form(font) }
}

/// Whether `layer` says something of a place on the axes: it is an intermediate or an alternate one.
fn is_bound(layer: &Layer) -> bool {
    !layer.info.attrs.coordinates.is_empty() || !layer.info.attrs.axis_rules.is_empty()
}

/// What came of taking letters over.
#[derive(Default)]
pub(crate) struct Taken {
    /// The layers that came whole, with their hints and guides.
    pub done: Renumbered,
    /// The letters with a layer that came where another source of the letter stands by now: that layer is left out of interpolation.
    pub crowded: Vec<String>,
    /// The letters that were added without all their intermediate and alternate layers.
    pub behind: Vec<String>,
    /// The letters with a component that was drawn from a layer there which the font lacks: it follows the layer it is on now.
    pub unpinned: Vec<String>,
    /// The letters that lost the location of a component or the curve of a node, on an axis that does not go together with one there.
    pub off_axis: Vec<String>,
}

/// Adds `name` to `names`, to which the letters come one after the other.
fn note(names: &mut Vec<String>, name: &str) {
    if names.last().is_none_or(|last| last != name) {
        names.push(name.to_string());
    }
}

/// The letters built from one of `names`, at any depth, without those themselves, in the order of the font.
fn followers(font: &Font, names: &HashSet<&str>) -> Vec<String> {
    let mut users: HashMap<&str, Vec<&str>> = HashMap::new();
    for glyph in font.glyphs.iter() {
        for part in parts(glyph) {
            users.entry(part).or_default().push(&glyph.name);
        }
    }
    let mut seen: HashSet<&str> = names.iter().copied().collect();
    let mut next: Vec<&str> = names.iter().copied().collect();
    while let Some(name) = next.pop() {
        for user in users.get(name).into_iter().flatten() {
            if seen.insert(user) {
                next.push(user);
            }
        }
    }
    font.glyphs.iter().filter(|g| seen.contains(g.name.as_str()) && !names.contains(g.name.as_str())).map(|g| g.name.clone()).collect()
}

/// The layers beside the drawings of a letter that come: by the id there, the master and the id here.
type Come = HashMap<String, Vec<(String, String)>>;

/// Letters on their way from the other font.
struct Taking<'m, 'f> {
    matched: &'m Matched<'f>,
    /// The other font, with its images named so that they can go to another document.
    from: &'m Font,
    /// The same font for the letters that are added ([`plain`]).
    plain: &'m Font,
    kin: bool,
    copies: Copies,
    /// Where the masters of the document stand.
    places: Places,
    /// The axes on which a component location or a curve does not mean the same here ([`tags_left`]); none when both are one font.
    tags: Vec<(&'f str, Option<usize>)>,
    /// What [`Matched::beside`] gives for the letters that components are drawn from, by their names there.
    beside: HashMap<String, Come>,
    out: Taken,
}

impl Taking<'_, '_> {
    fn master_here(&self, there: &str) -> Option<&str> {
        self.matched.masters.iter().find(|(_, b)| b == there).map(|(a, _)| a.as_str())
    }

    /// `layer` of the letter `old` as the font holds it under `id`: parts that alignment would move stay in place, and
    /// parts and drawings are called as the font calls them. What cannot be said in the font goes, and `out` names the letter.
    fn layer(&mut self, old: &Glyph, layer: &Layer, id: &str, master: &str) -> Layer {
        let mut out = layer.clone();
        // This goes by the names there.
        self.copies.place(&old.name, [layer], &mut out);
        if out.id != id {
            // The numbers of its nodes are those of another layer.
            out.forget_ids();
        }
        (out.id, out.master) = (id.to_string(), master.to_string());
        let mut unpinned = false;
        for shape in &mut out.shapes {
            unpinned |= self.rename(shape, master);
        }
        if self.renames(&out.info.hints) {
            self.rename_used(&mut out.info.hints);
        }
        if out.info.background.is_some()
            && let Some(background) = &mut out.info.background
        {
            for shape in &mut background.shapes {
                unpinned |= self.rename(shape, master);
            }
            self.rename_used(&mut background.hints);
        }
        let off_axis = !self.tags.is_empty() && drop_tags(&mut out, &self.tags, &self.matched.place_there(&layer.master));
        let name = self.matched.name_here(&old.name);
        if unpinned {
            note(&mut self.out.unpinned, name);
        }
        if off_axis {
            note(&mut self.out.off_axis, name);
        }
        out
    }

    fn renames(&self, hints: &[Hint]) -> bool {
        hints.iter().filter_map(used_glyph).any(|(_, name)| self.matched.renamed.contains_key(name))
    }

    /// Calls the corners, caps, segments and brushes of `hints` as the font calls them.
    fn rename_used(&self, hints: &mut [Hint]) {
        for hint in hints {
            let Some(name) = used_glyph(hint).and_then(|(_, name)| self.matched.renamed.get(name).copied()) else { continue };
            if let PlistValue::Dict(entries) = &mut hint.value {
                entries.insert("name", PlistValue::String(Str::new(name)));
            }
        }
    }

    /// The id in the font of the layer `pinned` of the letter `base` there, for a component on the master `master`; `None` when the font does
    /// not get it. A letter the font has keeps its layers, so there only the drawings of the masters go together. The drawing of a master of
    /// one that is added can come to several masters, or to another one than the master goes with, and so can the layers beside it.
    fn pinned_here(&mut self, base: &Glyph, pinned: &Layer, master: &str) -> Option<String> {
        let matched = self.matched;
        let added = matched.here(&base.name).is_none();
        if pinned.is_master_layer() {
            let gets = |here: &str| matched.source(base, here).is_some_and(|(there, _)| there == pinned.id);
            let masters = std::iter::once(master).chain(matched.now.masters.iter().map(|m| m.id.as_str()));
            let drawn = || masters.filter(|_| added).find(|here| gets(here));
            return self.master_here(&pinned.id).or_else(drawn).map(str::to_string);
        }
        if !added {
            return None;
        }
        let come = self.beside.entry(base.name.clone()).or_insert_with(|| {
            let mut come = Come::new();
            for one in matched.beside(base).layers {
                come.entry(one.layer.id.clone()).or_default().push((one.master, one.id));
            }
            come
        });
        let here = come.get(&pinned.id)?;
        here.iter().find(|(on, _)| on == master).or_else(|| here.first()).map(|(_, id)| id.clone())
    }

    /// Calls the letter the component `shape` is made of as the font calls it, and the layer it is drawn from. It stands on the master
    /// `master` of the font. Whether it was drawn from a layer that the font does not get: it follows the layer it is on then.
    fn rename(&mut self, shape: &mut Shape, master: &str) -> bool {
        let Shape::Component(part) = shape else { return false };
        let there = part.glyph.clone();
        if let Some(name) = self.matched.renamed.get(part.glyph.as_str()) {
            part.glyph = (*name).to_string();
        }
        let Some(pinned) = part.info.master_id.clone() else { return false };
        if self.kin {
            if let Some(here) = self.master_here(&pinned).filter(|here| *here != pinned) {
                part.info.master_id = Some(here.to_string());
            }
            return false;
        }
        // One that names no layer of its letter follows the layer it is on there too.
        let plain = self.plain;
        let layer = plain.glyph(&there).and_then(|base| Some((base, part.pinned_layer(base)?)));
        let here = layer.and_then(|(base, layer)| self.pinned_here(base, layer, master));
        let lost = layer.is_some() && here.is_none();
        part.info.master_id = here;
        part.info.tidy();
        lost
    }

    /// Puts the drawing `there` of `old` in the place of the drawing `here` of `glyph`.
    fn put(&mut self, glyph: &mut Glyph, old: &Glyph, here: &str, there: &str) {
        let Some(layer) = old.layer(there) else { return };
        let layer = self.layer(old, layer, here, here);
        self.out.done.put_back(&glyph.name, here);
        match glyph.layer_mut(here) {
            Some(mine) => *mine = layer,
            None => glyph.layers.push(layer),
        }
    }

    /// Adds the layers of `old` that are no drawing of a master itself. One that comes back where another source of
    /// `glyph` stands, as a master added since, takes no part in interpolation.
    fn put_others(&mut self, glyph: &mut Glyph, old: &Glyph) {
        for layer in old.layers.iter().filter(|l| !l.is_master_layer()) {
            let Some(master) = self.master_here(&layer.master).map(str::to_string) else { continue };
            let layer = self.layer(old, layer, &layer.id, &master);
            self.out.done.put_back(&glyph.name, &layer.id);
            glyph.layers.push(layer);
        }
        self.leave_out_crowded(glyph);
    }

    /// Leaves the intermediate layers of `glyph` that stand where another source of it does out of interpolation.
    fn leave_out_crowded(&mut self, glyph: &mut Glyph) {
        // The layers under the other masters were there before.
        let back = |l: &Layer| self.matched.masters.iter().any(|(here, _)| *here == l.master);
        if leave_out_crowded(&self.places, &mut glyph.layers, back) {
            self.out.crowded.push(glyph.name.clone());
        }
    }

    /// Adds the layers of [`Matched::beside`] to `glyph`, the letter `old` on its way into the font.
    fn put_beside(&mut self, glyph: &mut Glyph, old: &Glyph) -> std::result::Result<(), String> {
        let beside = self.matched.beside(old);
        if beside.full {
            return Err(format!("glyph `{}` would have more than {MAX_LAYERS} layers", glyph.name));
        }
        for one in beside.layers {
            let mut layer = self.layer(old, one.layer, &one.id, &one.master);
            if layer.info.attrs != one.attrs {
                layer.info.attrs = one.attrs;
            }
            self.out.done.put_back(&glyph.name, &one.id);
            glyph.layers.push(layer);
        }
        if beside.behind {
            self.out.behind.push(glyph.name.clone());
        }
        self.leave_out_crowded(glyph);
        Ok(())
    }

    /// Adds a letter the font lacks, after the letter it followed. A drawing the other font does not have gets the one of
    /// [`Matched::source`], so that the letter is there at every weight. `codes` are the characters the font has letters for.
    fn add(&mut self, font: &mut Font, old: &Glyph, codes: &mut HashSet<u32>) -> std::result::Result<(), String> {
        if font.glyph(&old.name).is_some() {
            return Ok(());
        }
        let mut glyph = Glyph { layers: Vec::new(), ..old.clone() };
        let old = self.plain.glyph(&old.name).map_or(old, |plain| &**plain);
        for master in font.masters.iter() {
            // In another state of the font a letter can have had no drawing at a master.
            let own = self.matched.masters.iter().find(|(here, _)| self.kin && *here == master.id);
            let there = own.map(|(_, there)| there.as_str()).or_else(|| self.matched.source(old, &master.id).map(|(there, _)| there));
            match there {
                Some(there) => self.put(&mut glyph, old, &master.id, there),
                None => glyph.layers.push(Layer::new(master.id.as_str(), 0.0)),
            }
            if !self.kin
                && let Some(layer) = glyph.layer_mut(&master.id)
                && is_bound(layer)
            {
                let mut attrs = layer.info.attrs.clone();
                if !there.is_some_and(|there| self.matched.say_here(&mut attrs, there)) {
                    attrs.coordinates.clear();
                    attrs.axis_rules.clear();
                }
                layer.info.attrs = attrs;
            }
        }
        if self.kin {
            self.put_others(&mut glyph, old);
        } else {
            glyph.file_name = None;
            self.put_beside(&mut glyph, old)?;
        }
        glyph.unicodes.retain(|c| codes.insert(*c));
        let before = self.from.glyphs.position(&old.name).and_then(|i| {
            let earlier = self.from.glyphs.as_arcs().get(..i)?;
            earlier.iter().rev().find_map(|g| font.glyphs.position(self.matched.name_here(&g.name)))
        });
        match before {
            Some(i) => font.glyphs.insert(i + 1, glyph),
            None => font.glyphs.push(glyph),
        }
        Ok(())
    }
}

// ── Kerning ─────────────────────────────────────────────────────────────────────────────────────

/// A pair, its letters by their names in the document.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct KernPair {
    pub direction: Direction,
    pub first: Side,
    pub second: Side,
}

/// What taking pairs writes into the font.
#[derive(Default)]
pub(crate) struct PairWrites {
    values: Vec<PairWrite>,
    /// The letters that get a group back.
    groups: Vec<(String, GroupSide, String)>,
    /// How many of the pairs change.
    pub changed: usize,
}

struct PairWrite {
    direction: Direction,
    master: String,
    first: String,
    second: String,
    value: Option<f64>,
}

/// What both fonts hold of a pair at a drawing.
#[derive(Default)]
struct Stored<'f> {
    /// The spelling here, and the value.
    now: Option<(&'f str, &'f str, f64)>,
    then: Option<f64>,
}

/// The letters that get the group `group` back on their `side` with a pair that names it: the ones that had it in
/// `then`, when none has it in `now`. `here` tells what `now` calls a letter of `then`.
pub fn regrouped(now: &Font, then: &Font, side: GroupSide, group: &str, here: impl Fn(&str) -> String) -> Vec<String> {
    if !members(now, side, group).is_empty() {
        return Vec::new();
    }
    let free = |n: &String| now.glyph(n).is_some_and(|g| !g.info.locked && side.of(&g.kern_groups).is_none());
    members(then, side, group).into_iter().map(here).filter(free).collect()
}

/// The letters among `sides` that `font` lacks: a pair gets no value without them.
pub fn lacking<'s>(font: &Font, sides: [&'s Side; 2]) -> impl Iterator<Item = &'s str> {
    sides.into_iter().filter_map(move |side| match side {
        Side::Glyph(name) if font.glyph(name).is_none() => Some(name.as_str()),
        _ => None,
    })
}

/// Whether the font spells its kerning groups as a UFO does.
fn spelled_as_ufo(font: &Font) -> bool {
    let mut pairs = Direction::ALL.into_iter().flat_map(|d| &d.table(&font.kerning).0).flat_map(|m| &m.firsts);
    let ufo = |side: &str| side.starts_with("public.kern");
    pairs.any(|f| ufo(&f.first) || f.seconds.iter().any(|(second, _)| ufo(second)))
}

/// How the font stores `side` of a pair it does not have yet.
fn spelled(side: &Side, direction: Direction, position: Position, ufo: bool) -> String {
    match (side, direction, position) {
        (Side::Group(group), Direction::Ltr | Direction::Rtl, Position::First) if ufo => format!("public.kern1.{group}"),
        (Side::Group(group), Direction::Ltr | Direction::Rtl, Position::Second) if ufo => format!("public.kern2.{group}"),
        _ => side.stored(direction, position),
    }
}

fn group_slot(groups: &mut KernGroups, side: GroupSide) -> &mut Option<String> {
    match side {
        GroupSide::Left => &mut groups.left,
        GroupSide::Right => &mut groups.right,
        GroupSide::Top => &mut groups.top,
        GroupSide::Bottom => &mut groups.bottom,
    }
}

impl<'f> Matched<'f> {
    /// What both fonts hold of `pairs`, by the place of the pair and of the drawing in [`Matched::masters`].
    fn stored(&self, pairs: &[KernPair]) -> HashMap<(usize, usize), Stored<'f>> {
        let at: HashMap<&KernPair, usize> = pairs.iter().enumerate().rev().map(|(i, p)| (p, i)).collect();
        let firsts: HashSet<(Direction, &Side)> = pairs.iter().map(|p| (p.direction, &p.first)).collect();
        let mut out: HashMap<(usize, usize), Stored<'f>> = HashMap::new();
        let (now, then): (&'f Font, &'f Font) = (self.now, self.then);
        let here = |raw: &str| match Side::from_stored(raw) {
            Side::Glyph(name) => Side::Glyph(self.name_here(&name).to_string()),
            group => group,
        };
        for direction in Direction::ALL {
            for (m, (mine, theirs)) in self.masters.iter().enumerate() {
                for entry in direction.table(&now.kerning).0.iter().filter(|e| e.master == *mine).flat_map(|e| &e.firsts) {
                    let first = Side::from_stored(&entry.first);
                    if !firsts.contains(&(direction, &first)) {
                        continue;
                    }
                    for (second, value) in &entry.seconds {
                        let pair = KernPair { direction, first: first.clone(), second: Side::from_stored(second) };
                        if let Some(i) = at.get(&pair) {
                            out.entry((*i, m)).or_default().now.get_or_insert((entry.first.as_str(), second.as_str(), *value));
                        }
                    }
                }
                for entry in direction.table(&then.kerning).0.iter().filter(|e| e.master == *theirs).flat_map(|e| &e.firsts) {
                    let first = here(&entry.first);
                    if !firsts.contains(&(direction, &first)) {
                        continue;
                    }
                    for (second, value) in &entry.seconds {
                        let pair = KernPair { direction, first: first.clone(), second: here(second) };
                        if let Some(i) = at.get(&pair) {
                            out.entry((*i, m)).or_default().then.get_or_insert(*value);
                        }
                    }
                }
            }
        }
        out
    }

    /// What it takes for `pairs`, each named once, to have the values they have there, at the drawing `only` or wherever
    /// they differ. A pair neither font has is refused, and a value for a letter that is neither in the font nor among
    /// `added` ([`lacking`]).
    pub(crate) fn pairs(&self, pairs: &[KernPair], only: Option<&str>, added: &[String]) -> std::result::Result<PairWrites, String> {
        let mut out = PairWrites::default();
        if pairs.is_empty() {
            return Ok(out);
        }
        let ufo = spelled_as_ufo(self.now);
        let mut stored = self.stored(pairs);
        let mut grouped: HashSet<(GroupSide, &str)> = HashSet::new();
        for (i, pair) in pairs.iter().enumerate() {
            let named = || format!("{} pair {} {}", pair.direction.name(), pair.first.command(), pair.second.command());
            let (mut any, mut there, mut differs, mut stores) = (false, false, false, false);
            for (m, (here, _)) in self.masters.iter().enumerate().filter(|(_, (here, _))| only.is_none_or(|o| o == here)) {
                let Some(held) = stored.remove(&(i, m)) else { continue };
                any = true;
                there |= held.then.is_some();
                if let (Some((_, _, now)), Some(then)) = (held.now, held.then)
                    && (now - then).abs() <= self.near
                {
                    continue;
                }
                differs = true;
                stores |= held.then.is_some();
                let (first, second) = match held.now {
                    Some((first, second, _)) => (first.to_string(), second.to_string()),
                    None => {
                        let side = |side: &Side, position: Position| spelled(side, pair.direction, position, ufo);
                        (side(&pair.first, Position::First), side(&pair.second, Position::Second))
                    }
                };
                out.values.push(PairWrite { direction: pair.direction, master: here.clone(), first, second, value: held.then });
            }
            if !any {
                return Err(format!("neither font has the {}", named()));
            }
            if stores && let Some(name) = lacking(self.now, [&pair.first, &pair.second]).find(|n| !added.iter().any(|a| a == n)) {
                return Err(format!("the font has no glyph `{name}` for the {}: take the glyph too", named()));
            }
            if there {
                for (side, position) in [(&pair.first, Position::First), (&pair.second, Position::Second)] {
                    let Side::Group(group) = side else { continue };
                    let side = facing(pair.direction, position);
                    if !grouped.insert((side, group.as_str())) {
                        continue;
                    }
                    let back = regrouped(self.now, self.then, side, group, |n| self.name_here(n).to_string());
                    differs |= !back.is_empty();
                    out.groups.extend(back.into_iter().map(|name| (name, side, group.clone())));
                }
            }
            out.changed += usize::from(differs);
        }
        Ok(out)
    }
}

impl PairWrites {
    pub(crate) fn write(&self, font: &mut Font) {
        for (name, side, group) in &self.groups {
            if let Ok(mut glyph) = font.glyph_mut(name) {
                *group_slot(&mut glyph.kern_groups, *side) = Some(group.clone());
            }
        }
        if self.values.is_empty() {
            return;
        }
        let kerning = Arc::make_mut(&mut font.kerning);
        for direction in Direction::ALL {
            let here = self.values.iter().filter(|w| w.direction == direction);
            direction.table_mut(kerning).apply(here.map(|w| KernWrite { master: &w.master, first: &w.first, second: &w.second, value: w.value }));
        }
    }
}
