//! The usual places of the parts of a letter that is built: a letter and a mark that have no anchors for each other get
//! those of Set Anchors ([`crate::default_anchors`]), so that the mark stands where it was drawn.
//!
//! Contract:
//! - A letter of the font made of the same two parts says where the mark goes, also against anchors that would put it
//!   elsewhere: [`as_in_other_letters`] puts it there. Fonts that were opened hold most of their marks this way. The letter
//!   being built is asked only where no anchor holds the mark. A letter that has the mark on the other side is not asked:
//!   one dot may be drawn for the letters with a dot above and for those with a dot below, and the mark's name, or else its
//!   drawing, says which is meant. Nor does a letter say anything about a mark that follows another one of its side.
//! - A mark without an attaching anchor that the font places in other letters gets none, whatever is built first. Its place
//!   comes from the other marks on the letter: two marks stand as far apart on one letter as on the next. Where that says
//!   nothing, it stands as far from the usual place of the anchor as in the letters that have it. An anchor the letter has
//!   does not count, since the font did not put this mark on it.
//! - [`ready_parts`] runs before a letter is built. Where the font says nothing of a mark, the mark gets its default
//!   anchors when it has none to attach by, and the letter gets the ones it lacks when the mark attaches by one of them.
//!   Anchors that are there stay as they are; a locked glyph and a letter without a drawing are left alone. A mark without
//!   a drawing gets those of its empty layer, so that it counts as a mark and takes no room beside its letter.
//! - Nothing is given where that would move a part of another letter which a person or the font placed.
//! - [`drawn_now`] and [`follow_drawings`] run after a command. A part of a built letter that had no drawing gets its
//!   default anchors with the first closed outline or component. While it has these and no others, they follow each shape
//!   that is added, so the second dot of a dieresis moves them to the middle of both. So do those a new mark has from the
//!   start, whether or not a letter is built with it.
//! - Both act on master layers only. A layer whose drawing cannot be read, such as one with a part the font lacks, is left
//!   as it is: no command and no letter fails for want of an anchor.

use std::cell::OnceCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_geom::{Point, Rect, Shape as _};
use glyphcraft_glyphdata::{Category, GlyphData};
use glyphcraft_model::{Alignment, Anchor, Component, Font, Glyph, Layer, Shape};

use crate::compose::{category_of, is_mark};
use crate::default_anchors::{PLACED, default_anchor_names, default_anchors, font_anchors, usual_place};
use crate::forms;
use crate::metrics::changed_glyphs;
use crate::own_names::OwnNames;
use crate::propagate::{effective_anchors_with, upright_anchors};
use crate::{AnchorCache, ComponentIndex, ComponentsError, MAX_LAYER_COMPONENTS, align};

/// How many letters built with a mark are asked where it sits.
const MAX_ASKED: usize = 64;
/// How many answers are enough where each should be the same.
const ENOUGH: usize = 9;
/// How far a letter may have a mark from where the anchors put it and still agree with them: files round.
const AGREES: f64 = 1.0;

/// How many closed outlines and components `layer` has.
fn whole_shapes(layer: &Layer) -> usize {
    let whole = |s: &&Shape| match s {
        Shape::Path(p) => p.closed,
        Shape::Component(_) => true,
        _ => false,
    };
    layer.shapes.iter().filter(whole).count()
}

/// The name of the anchor `name`, one of a mark, attaches to.
fn target(name: &str) -> Option<&str> {
    name.strip_prefix('_').filter(|n| !n.is_empty())
}

/// The names of the anchors of `glyph` in `master`, those of its parts among them but not the ones a turned part has at its
/// side.
fn names(font: &Font, data: &GlyphData, glyph: &str, master: &str) -> Vec<String> {
    upright_anchors(font, Some(data), glyph, master).map(|all| all.into_iter().map(|a| a.name).collect()).unwrap_or_default()
}

/// The anchor a mark should attach by, one of `usual`, when those it has from its parts, `names`, are all of another kind
/// or it has none: a dot above right made of the dot above has only the place of that one. `None` when it has the right
/// one, or one the font has its own name for.
pub fn attaches_otherwise<'u>(names: &[String], usual: &'u [String]) -> Option<&'u String> {
    let fits = |n: &String| target(n).is_some() && (usual.contains(n) || !PLACED.contains(&n.as_str()));
    usual.iter().find(|n| target(n).is_some()).filter(|_| !names.iter().any(fits))
}

/// Whether a mark has nothing to attach by on `layer`: no attaching anchor of its own, and none of the kind it should have
/// from its parts.
fn mark_lacks(font: &Font, data: &GlyphData, glyph: &str, layer: &Layer, usual: &[String]) -> bool {
    !layer.anchors.iter().any(|a| target(&a.name).is_some()) && attaches_otherwise(&names(font, data, glyph, &layer.master), usual).is_some()
}

/// Adds `part` to `list` once.
fn note<'p>(list: &mut Vec<&'p str>, part: &'p str) {
    if !list.contains(&part) {
        list.push(part);
    }
}

/// Gives the parts of the letter `name`, which is about to be built from `parts` in `font`, the default anchors they need
/// to meet; see the module doc. Returns the glyphs that got some.
pub fn ready_parts(font: &mut Font, data: &GlyphData, name: &str, parts: &[String]) -> Result<Vec<String>, ComponentsError> {
    let (next, given) = with_default_anchors(font, data, &lacking_parts(&Pairs::of(font), data, name, parts))?;
    if given.is_empty() || moves_placed_parts(font, data, &next, &given, name) {
        return Ok(Vec::new());
    }
    *font = next;
    Ok(given)
}

/// Those of `parts`, of which the letter `name` is about to be built in the font of `pairs`, that need default anchors to meet; see the module doc.
/// Whether they can get them, [`with_default_anchors`] says.
pub fn lacking_parts(pairs: &Pairs, data: &GlyphData, name: &str, parts: &[String]) -> Vec<String> {
    let font = pairs.font;
    let mut lacking: Vec<&str> = Vec::new();
    let marks: Vec<bool> = parts.iter().enumerate().map(|(i, p)| i > 0 && is_mark(font, data, p)).collect();
    if !marks.contains(&true) {
        return Vec::new();
    }
    let plans = plans(pairs, data, name, parts, &marks);
    for master in font.masters.iter() {
        // The letter the next mark stands on, and the anchors it and its marks offer.
        let (mut base, mut offered): (&str, Vec<String>) = ("", Vec::new());
        for ((part, mark), plan) in parts.iter().zip(&marks).zip(&plans) {
            let mut own = names(font, data, part, &master.id);
            if !mark {
                (base, offered) = (part.as_str(), own);
                continue;
            }
            if !matches!(plan, Plan::Anchors) {
                own.extend(default_anchor_names(font, data, part));
                offered.extend(own.into_iter().filter(|n| target(n).is_none()));
                continue;
            }
            let usual = default_anchor_names(font, data, part);
            if font.glyph(part).and_then(|g| g.layer(&master.id)).is_some_and(|l| mark_lacks(font, data, part, l, &usual)) {
                note(&mut lacking, part);
                own = usual;
            }
            let meets = |on: &[String]| own.iter().filter_map(|n| target(n)).any(|at| on.iter().any(|o| o == at));
            if !meets(&offered) {
                let given = default_anchor_names(font, data, base);
                if meets(&given) {
                    note(&mut lacking, base);
                    offered.extend(given);
                }
            }
            offered.extend(own.into_iter().filter(|n| target(n).is_none()));
        }
    }
    lacking.into_iter().map(str::to_string).collect()
}

/// `font` with the default anchors on each of `parts` that is not locked, and which of them got some: a mark on every
/// master, another glyph on those where it is drawn.
pub fn with_default_anchors(font: &Font, data: &GlyphData, parts: &[String]) -> Result<(Font, Vec<String>), ComponentsError> {
    let mut next = font.clone();
    let mut given: Vec<String> = Vec::new();
    for part in parts {
        let Some(glyph) = font.glyph(part).filter(|g| !g.info.locked) else { continue };
        let mut some = false;
        let mark = is_mark(font, data, part);
        for layer in glyph.layers.iter().filter(|l| l.is_master_layer() && (mark || whole_shapes(l) > 0)) {
            let Ok(anchors) = default_anchors(font, data, part, &layer.id) else { continue };
            if let Some(l) = next.glyph_mut(part)?.layer_mut(&layer.id).filter(|_| !anchors.is_empty()) {
                l.anchors.extend(anchors);
                some = true;
            }
        }
        if some {
            given.push(part.clone());
        }
    }
    Ok((next, given))
}

/// Where a mark stands from its letter, by master id.
type Said = HashMap<String, Point>;

/// The two components of `layer`, when it holds just `base` and `mark`, neither turned nor scaled: the index of the mark
/// and where it stands from the base.
fn pair(layer: &Layer, base: &str, mark: &str) -> Option<(usize, Point)> {
    let [Shape::Component(a), Shape::Component(b)] = layer.shapes.as_slice() else { return None };
    let (at, base, mark) = if a.glyph == base && b.glyph == mark {
        (1, a, b)
    } else if a.glyph == mark && b.glyph == base {
        (0, b, a)
    } else {
        return None;
    };
    let ([1.0, 0.0, 0.0, 1.0, base_x, base_y], [1.0, 0.0, 0.0, 1.0, x, y]) = (base.affine().as_coeffs(), mark.affine().as_coeffs()) else {
        return None;
    };
    Some((at, Point::new(x - base_x, y - base_y)))
}

/// The box of the component `at` of `layer`, where it stands; `None` without a drawing.
fn drawn_box(font: &Font, layer: &Layer, at: usize) -> Option<Rect> {
    let Some(Shape::Component(c)) = layer.shapes.get(at) else { return None };
    let outline = font.outline(&c.glyph, &layer.master).ok()?;
    if outline.elements().is_empty() {
        return None;
    }
    Some(c.affine().transform_rect_bbox(outline.bounding_box()))
}

/// The side of a letter the mark `mark` belongs to, as the anchor it attaches to: by its name, else above for one drawn
/// above the baseline and below for one drawn under it.
pub fn side_of(font: &Font, data: &GlyphData, mark: &str) -> Option<String> {
    if let Some(side) = default_anchor_names(font, data, mark).iter().find_map(|n| target(n)) {
        return Some(side.to_string());
    }
    let outline = font.outline(mark, &font.masters.first()?.id).ok().filter(|o| !o.elements().is_empty())?;
    let drawn = outline.bounding_box();
    let side = if drawn.y0 >= 0.0 {
        "top"
    } else if drawn.y1 <= 0.0 {
        "bottom"
    } else {
        return None;
    };
    Some(side.to_string())
}

/// Whether the mark `at` of `layer`, which holds a letter and a mark ([`pair`]), stands on the side `side` of the letter:
/// its middle above that of the letter for `top` and its like, below it for `bottom`. Other sides are not told apart.
fn on_side(font: &Font, layer: &Layer, at: usize, side: &str) -> bool {
    let middle = |i: usize| drawn_box(font, layer, i).map(|b| (b.y0 + b.y1) / 2.0);
    let (Some(mark), Some(letter)) = (middle(at), middle(usize::from(at == 0))) else { return true };
    match side {
        "top" | "topright" | "topleft" => mark > letter,
        "bottom" => mark < letter,
        _ => true,
    }
}

/// Whether the middle of the drawing of the component `at` of `layer` lies over the advance of a component before it.
fn over_an_earlier(font: &Font, layer: &Layer, at: usize) -> bool {
    let Some(drawn) = drawn_box(font, layer, at) else { return false };
    let middle = (drawn.x0 + drawn.x1) / 2.0;
    layer.shapes.iter().take(at).any(|s| {
        let Shape::Component(before) = s else { return false };
        let [.., x, _] = before.affine().as_coeffs();
        let width = font.glyph(&before.glyph).and_then(|g| g.layer(&layer.master)).map_or(0.0, |l| l.width);
        middle > x && middle < x + width
    })
}

/// Whether the mark `at` of `layer` is drawn where it goes on a letter before it: its middle lies over or under the drawing of
/// the letter, not beside or in it, and it stands as high as its default anchor would put it. A mark drawn for letters of
/// another height does not. Turned and scaled parts are not judged.
fn drawn_in_place(font: &Font, data: &GlyphData, layer: &Layer, at: usize) -> bool {
    let upright = |i: usize| match layer.shapes.get(i) {
        Some(Shape::Component(c)) => match c.affine().as_coeffs() {
            [1.0, 0.0, 0.0, 1.0, _, y] => Some((c.glyph.as_str(), y)),
            _ => None,
        },
        _ => None,
    };
    let (Some((mark, mark_y)), Some(drawn)) = (upright(at), drawn_box(font, layer, at)) else { return false };
    let Some(side) = side_of(font, data, mark) else { return false };
    let Some((_, own)) = usual_place(font, data, mark, &layer.master, &format!("_{side}")) else { return false };
    let (x, y) = ((drawn.x0 + drawn.x1) / 2.0, (drawn.y0 + drawn.y1) / 2.0);
    (0..at).any(|i| {
        let Some((letter, letter_y)) = upright(i).filter(|(name, _)| !is_mark(font, data, name)) else { return false };
        let Some(under) = drawn_box(font, layer, i) else { return false };
        let Some((_, on)) = usual_place(font, data, letter, &layer.master, &side) else { return false };
        let beyond = y > under.y1 || y < under.y0;
        x > under.x0 && x < under.x1 && beyond && (letter_y + on - mark_y - own).abs() <= AGREES
    })
}

/// Whether the component `at` of `layer` stands where a person or the font put it, no anchor holding it: one alignment
/// leaves alone, a mark without a place that was moved from the baseline, or one that lies over its letter although it
/// only follows the advance. One that alignment put beside its letter for want of an anchor was placed by nobody. A mark
/// without an anchor at the origin may lie where adding it put it: it counts as placed when it is drawn above or below its
/// letter there at the height it has over it ([`drawn_in_place`]), as in an opened font whose accents are drawn in their place.
pub fn placed(font: &Font, glyph: &Glyph, layer: &Layer, at: usize, cache: &mut AnchorCache) -> bool {
    placed_among(font, glyph, layer, &[at], cache).contains(&at)
}

/// Those of the components `shapes` of `layer` that are [`placed`]. The layer is laid out once for all of them.
pub fn placed_among(font: &Font, glyph: &Glyph, layer: &Layer, shapes: &[usize], cache: &mut AnchorCache) -> Vec<usize> {
    let mut out = placed_for_any_drawing(font, glyph, layer, shapes, cache);
    let released = align::released_components(font, cache.data(), glyph, layer);
    let more = shapes.iter().copied().filter(|at| !out.contains(at) && released.contains(at) && drawn_in_place(font, cache.data(), layer, *at));
    let more: Vec<usize> = more.collect();
    out.extend(more);
    out
}

/// Those of the components `shapes` of `layer` that are [`placed`] whatever they draw, so that another form of a mark goes in
/// the same place. A mark at the origin is not among them: its own drawing is all that says it belongs there.
pub fn placed_for_any_drawing(font: &Font, glyph: &Glyph, layer: &Layer, shapes: &[usize], cache: &mut AnchorCache) -> Vec<usize> {
    let aligned: HashSet<usize> = align::aligned_components(font, cache.data(), glyph, layer).into_iter().map(|(at, _)| at).collect();
    let released = align::released_components(font, cache.data(), glyph, layer);
    if !shapes.iter().any(|at| aligned.contains(at) || released.contains(at)) {
        return shapes.to_vec();
    }
    // A mark that alignment lets go stands where it was added until somebody moves it.
    let is_let_go = |at: usize| {
        let Some(Shape::Component(c)) = layer.shapes.get(at).filter(|_| released.contains(&at)) else { return false };
        category_of(font, cache.data(), &c.glyph) == Some(Category::Mark)
    };
    let let_go: HashSet<usize> = shapes.iter().copied().filter(|at| is_let_go(*at)).collect();
    let now = align::layer_alignment(font, glyph, layer, cache).unwrap_or_default();
    let (unattached, attached): (HashSet<usize>, HashSet<usize>) =
        (now.unattached.into_iter().collect(), now.attachments.iter().map(|a| a.shape).collect());
    let off_the_baseline = |at: usize| {
        let Some(Shape::Component(c)) = layer.shapes.get(at) else { return false };
        let [.., y] = c.affine().as_coeffs();
        y != 0.0
    };
    let off_the_left_edge = |at: usize| {
        let Some(Shape::Component(c)) = layer.shapes.get(at) else { return false };
        let [.., x, _] = c.affine().as_coeffs();
        x != 0.0
    };
    let is_placed = |at: &usize| {
        if let_go.contains(at) {
            off_the_baseline(*at) || (off_the_left_edge(*at) && over_an_earlier(font, layer, *at))
        } else if !aligned.contains(at) {
            true
        } else if unattached.contains(at) {
            off_the_baseline(*at)
        } else {
            !attached.contains(at) && over_an_earlier(font, layer, *at)
        }
    };
    shapes.iter().copied().filter(is_placed).collect()
}

/// Where `glyph` has the mark `mark` from `base`, if it is made of the two alone and places the mark on the side `side` in
/// every master.
fn said_in(font: &Font, glyph: &Glyph, base: &str, mark: &str, side: Option<&str>, cache: &mut AnchorCache) -> Option<Said> {
    let in_master = |id: &String| {
        let layer = glyph.layer(id)?;
        let (at, place) = pair(layer, base, mark)?;
        let there = side.is_none_or(|side| on_side(font, layer, at, side)) && placed(font, glyph, layer, at, cache);
        there.then(|| (id.clone(), place))
    };
    font.masters.iter().map(|m| &m.id).map(in_master).collect()
}

/// The middle of `points`, each coordinate by itself.
fn middle(points: &[Point]) -> Option<Point> {
    let of = |coordinate: fn(&Point) -> f64| {
        let mut all: Vec<f64> = points.iter().map(coordinate).filter(|v| v.is_finite()).collect();
        all.sort_by(f64::total_cmp);
        all.get(all.len() / 2).copied()
    };
    Some(Point::new(of(|p| p.x)?.round(), of(|p| p.y)?.round()))
}

/// Glyphs by the names of the two components they are made of, in both orders.
type ByParts<'f> = BTreeMap<(&'f str, &'f str), Vec<&'f Glyph>>;

/// The glyphs of a font that are made of two components. Finding them takes a walk through the font, made once when they
/// are first asked for: a command that builds many letters in one font keeps them for all of these.
pub struct Pairs<'f> {
    pub(crate) font: &'f Font,
    found: OnceCell<ByParts<'f>>,
}

impl<'f> Pairs<'f> {
    pub fn of(font: &'f Font) -> Self {
        Self { font, found: OnceCell::new() }
    }

    fn all(&self) -> &ByParts<'f> {
        self.found.get_or_init(|| {
            let mut pairs: ByParts<'f> = BTreeMap::new();
            let first = self.font.masters.first().map_or("", |m| m.id.as_str());
            for glyph in self.font.glyphs.iter() {
                if let Some([Shape::Component(a), Shape::Component(b)]) = glyph.layer(first).map(|l| l.shapes.as_slice()) {
                    pairs.entry((a.glyph.as_str(), b.glyph.as_str())).or_default().push(glyph.as_ref());
                    pairs.entry((b.glyph.as_str(), a.glyph.as_str())).or_default().push(glyph.as_ref());
                }
            }
            pairs
        })
    }
}

/// The letters of a font made of two components but the one that is being built, and where they have their marks.
struct Letters<'f> {
    font: &'f Font,
    data: &'f GlyphData,
    pairs: &'f ByParts<'f>,
    /// The letter that is being built.
    name: &'f str,
    said: HashMap<(&'f str, &'f str), Option<Said>>,
    sides: HashMap<&'f str, Option<String>>,
    cache: AnchorCache,
}

impl<'f> Letters<'f> {
    fn new(pairs: &'f Pairs<'_>, data: &'f GlyphData, name: &'f str) -> Self {
        Self { font: pairs.font, data, pairs: pairs.all(), name, said: HashMap::new(), sides: HashMap::new(), cache: AnchorCache::new(data) }
    }

    /// What the letters have beside `part`, in the order of the names.
    fn beside(&self, part: &'f str) -> impl Iterator<Item = &'f str> + use<'f> {
        let (pairs, name) = (self.pairs, self.name);
        let of_part = pairs.range((part, "")..).take_while(move |((a, _), _)| *a == part);
        of_part.filter(move |(_, letters)| letters.iter().any(|g| g.name != name)).map(|((_, b), _)| *b)
    }

    fn side(&mut self, mark: &'f str) -> Option<String> {
        let (font, data) = (self.font, self.data);
        self.sides.entry(mark).or_insert_with(|| side_of(font, data, mark)).clone()
    }

    /// Where the font has `mark` on `base`, from the first letter that says it.
    fn said(&mut self, base: &'f str, mark: &'f str) -> Option<Said> {
        if let Some(known) = self.said.get(&(base, mark)) {
            return known.clone();
        }
        let side = self.side(mark);
        let letters = self.pairs.get(&(base, mark)).map(Vec::as_slice).unwrap_or_default();
        let (font, name, cache) = (self.font, self.name, &mut self.cache);
        let found =
            letters.iter().filter(|g| g.name != name).take(MAX_ASKED).find_map(|glyph| said_in(font, glyph, base, mark, side.as_deref(), cache));
        self.said.insert((base, mark), found.clone());
        found
    }

    /// The letters that `mark` stands on, without marks made of marks.
    fn under(&self, mark: &'f str) -> Vec<&'f str> {
        self.beside(mark).filter(|base| !is_mark(self.font, self.data, base)).take(MAX_ASKED).collect()
    }

    /// Where `mark` goes on `base` by the other marks of its side there: as far from each as on a letter that has both.
    fn by_other_marks(&mut self, base: &'f str, mark: &'f str) -> Option<Said> {
        let side = Some(self.side(mark)?);
        let others = self.beside(base).filter(|other| *other != mark);
        let others: Vec<&'f str> = others.filter(|other| is_mark(self.font, self.data, other)).take(MAX_ASKED).collect();
        let under = self.under(mark);
        let mut found: Vec<Said> = Vec::new();
        for other in others {
            if self.side(other) != side {
                continue;
            }
            let Some(here) = self.said(base, other) else { continue };
            for on in under.iter().copied().filter(|on| *on != base) {
                let (Some(own), Some(others)) = (self.said(on, mark), self.said(on, other)) else { continue };
                let place = |(master, at): (&String, &Point)| {
                    let (own, other) = (own.get(master)?, others.get(master)?);
                    Some((master.clone(), Point::new(at.x + own.x - other.x, at.y + own.y - other.y)))
                };
                found.extend(here.iter().map(place).collect::<Option<Said>>());
                if found.len() >= ENOUGH {
                    return self.middles(&found);
                }
            }
        }
        self.middles(&found)
    }

    /// Where on `mark` an anchor for `side` would be, going by the letters built with it: each has it on the usual place
    /// of its base.
    fn attaching(&mut self, mark: &'f str, side: &str) -> Option<Said> {
        let mut found: Vec<Said> = Vec::new();
        for base in self.under(mark) {
            let Some(said) = self.said(base, mark) else { continue };
            let place = |(master, at): (&String, &Point)| {
                let (x, y) = usual_place(self.font, self.data, base, master, side)?;
                Some((master.clone(), Point::new(x - at.x, y - at.y)))
            };
            found.extend(said.iter().map(place).collect::<Option<Said>>());
        }
        self.middles(&found)
    }

    /// The [`middle`] of `all` in each master.
    fn middles(&self, all: &[Said]) -> Option<Said> {
        let of = |id: &String| {
            let points: Vec<Point> = all.iter().filter_map(|said| said.get(id).copied()).collect();
            middle(&points).map(|p| (id.clone(), p))
        };
        self.font.masters.iter().map(|m| of(&m.id)).collect()
    }
}

/// How a mark of a new letter gets its place.
enum Plan {
    /// By the anchors of the parts, which may have to be given first; also for a part that is no mark.
    Anchors,
    /// So far from its letter.
    At(Said),
    /// With this point of it on the usual place for a side, that of the letter or of the last mark there.
    On(String, Said),
}

/// Whether the anchors of `base` and `mark` put the mark where `said` has it. Also when they do not meet on the base itself.
fn agrees(font: &Font, data: &GlyphData, base: &str, mark: &str, said: &Said) -> bool {
    said.iter().all(|(master, at)| {
        let of = |glyph: &str| upright_anchors(font, Some(data), glyph, master).unwrap_or_default();
        let (on, own) = (of(base), of(mark));
        let held = own.iter().find_map(|a| on.iter().find(|o| target(&a.name) == Some(o.name.as_str())).map(|o| (o.x - a.x, o.y - a.y)));
        held.is_none_or(|(x, y)| (x - at.x).abs() <= AGREES && (y - at.y).abs() <= AGREES)
    })
}

/// How each of `parts` of the letter `name` gets its place; see the module doc.
fn plans(pairs: &Pairs, data: &GlyphData, name: &str, parts: &[String], marks: &[bool]) -> Vec<Plan> {
    let font = pairs.font;
    let mut letters = Letters::new(pairs, data, name);
    let mut out: Vec<Plan> = Vec::with_capacity(parts.len());
    // The letter the next mark stands on, the sides that are taken, and the anchors on offer in each master.
    let mut base = "";
    let mut taken: Vec<Option<String>> = Vec::new();
    let mut offered: Vec<Vec<String>> = Vec::new();
    for (part, mark) in parts.iter().zip(marks) {
        let own: Vec<Vec<String>> = font.masters.iter().map(|m| names(font, data, part, &m.id)).collect();
        if !mark {
            (base, taken, offered) = (part.as_str(), Vec::new(), own);
            out.push(Plan::Anchors);
            continue;
        }
        let usual = default_anchor_names(font, data, part);
        let meets = |(own, on): (&Vec<String>, &Vec<String>)| own.iter().filter_map(|n| target(n)).any(|at| on.iter().any(|o| o == at));
        let held = own.iter().zip(&offered).all(meets);
        let lacks = own.iter().any(|own| !own.iter().any(|n| target(n).is_some()) || attaches_otherwise(own, &usual).is_some());
        let side = letters.side(part);
        let first = taken.is_empty() || (side.is_some() && !taken.iter().any(|t| t.is_none() || *t == side));
        let said = if first { letters.said(base, part) } else { None };
        out.push(match said {
            Some(said) if !held || !agrees(font, data, base, part, &said) => Plan::At(said),
            _ if held => Plan::Anchors,
            _ => {
                let itself = font.glyph(name).filter(|_| first);
                let mut at = itself.and_then(|g| said_in(font, g, base, part, side.as_deref(), &mut AnchorCache::new(data))).map(Plan::At);
                if at.is_none() && first && lacks {
                    at = letters.by_other_marks(base, part).map(Plan::At);
                }
                if at.is_none()
                    && lacks
                    && let Some(side) = &side
                {
                    at = letters.attaching(part, side).map(|own| Plan::On(side.clone(), own));
                }
                at.unwrap_or(Plan::Anchors)
            }
        });
        taken.push(side);
        for (on, own) in offered.iter_mut().zip(own) {
            on.extend(own.into_iter().filter(|n| target(n).is_none()));
        }
    }
    out
}

/// Which of `parts` of the letter `name` are marks that stand where the other letters of the font say, not on an anchor
/// ([`plans`]): there [`crate::compose::composite_glyph`] puts them in every master.
pub fn said_marks(pairs: &Pairs, data: &GlyphData, name: &str, parts: &[String]) -> Vec<bool> {
    let font = pairs.font;
    let marks: Vec<bool> = parts.iter().enumerate().map(|(i, p)| i > 0 && is_mark(font, data, p)).collect();
    if !marks.contains(&true) {
        return marks;
    }
    let mut base = "";
    let mut out = Vec::with_capacity(parts.len());
    for ((part, mark), plan) in parts.iter().zip(&marks).zip(plans(pairs, data, name, parts, &marks)) {
        if !mark {
            base = part.as_str();
        }
        out.push(match plan {
            Plan::Anchors => false,
            Plan::At(_) => true,
            Plan::On(side, _) => font.masters.iter().all(|m| usual_place(font, data, base, &m.id, &side).is_some()),
        });
    }
    out
}

/// `glyph`, just built from `parts` and aligned, with the marks where the other letters of the font have them ([`plans`]). Where
/// alignment would move them again, the layer keeps its components in place, as the letters of an opened font do.
pub(crate) fn as_in_other_letters(
    pairs: &Pairs,
    data: &GlyphData,
    mut glyph: Glyph,
    parts: &[String],
    marks: &[bool],
) -> Result<Glyph, ComponentsError> {
    let font = pairs.font;
    if !marks.contains(&true) {
        return Ok(glyph);
    }
    let plans = plans(pairs, data, &glyph.name, parts, marks);
    if plans.iter().all(|plan| matches!(plan, Plan::Anchors)) {
        return Ok(glyph);
    }
    let mut cache = AnchorCache::new(data);
    for master in font.masters.iter() {
        let Some(built) = glyph.layer(&master.id).filter(|l| l.shapes.len() == parts.len()).cloned() else { continue };
        // The bases alone, since a mark without an attaching anchor counts as one more base.
        let mut bases = built.clone();
        bases.shapes = built.shapes.iter().zip(marks).filter(|(_, mark)| !**mark).map(|(s, _)| s.clone()).collect();
        let bases = align::align_layer_cached(font, &glyph, &bases, &mut cache)?.unwrap_or(bases);
        let mut stand = bases.shapes.iter();
        let mut shapes = Vec::with_capacity(parts.len());
        let mut base = Point::ZERO;
        let mut offered: HashMap<String, Point> = HashMap::new();
        // The parts since the last base, it among them, and where they stand.
        let mut below: Vec<(&str, Point)> = Vec::new();
        for ((part, mark), plan) in parts.iter().zip(marks).zip(&plans) {
            let has = upright_anchors(font, Some(data), part, &master.id).unwrap_or_default();
            let mut anchors: Vec<(String, Point)> = has.into_iter().map(|a| (a.name, Point::new(a.x, a.y))).collect();
            if !matches!(plan, Plan::Anchors) {
                // What the next mark of its side stands on.
                let usual = default_anchors(font, data, part, &master.id).unwrap_or_default();
                let lacks = |a: &Anchor| target(&a.name).is_none() && !anchors.iter().any(|(name, _)| *name == a.name);
                let more: Vec<(String, Point)> = usual.into_iter().filter(lacks).map(|a| (a.name, Point::new(a.x, a.y))).collect();
                anchors.extend(more);
            }
            let at = if *mark {
                let held = || anchors.iter().find_map(|(name, a)| offered.get(target(name)?).map(|on| Point::new(on.x - a.x, on.y - a.y)));
                let at = match plan {
                    Plan::At(said) => said.get(&master.id).map(|from| Point::new(base.x + from.x, base.y + from.y)),
                    Plan::On(side, own) => own.get(&master.id).and_then(|own| {
                        let on = usual_spot(font, data, &below, side, &master.id)?;
                        Some(Point::new(on.x - own.x, on.y - own.y))
                    }),
                    Plan::Anchors => held(),
                };
                let at = at.unwrap_or(base);
                below.push((part.as_str(), at));
                shapes.push(Shape::Component(Component::new(part.as_str(), at.x, at.y)));
                at
            } else {
                let Some(Shape::Component(c)) = stand.next() else { continue };
                let [.., x, y] = c.affine().as_coeffs();
                base = Point::new(x, y);
                offered.clear();
                below = vec![(part.as_str(), base)];
                shapes.push(Shape::Component(c.clone()));
                base
            };
            for (name, a) in anchors.into_iter().filter(|(name, _)| target(name).is_none()) {
                offered.insert(name, Point::new(at.x + a.x, at.y + a.y));
            }
        }
        let mut layer = Layer { shapes, ..bases };
        if align::align_layer_cached(font, &glyph, &layer, &mut cache)?.is_some() {
            for s in &mut layer.shapes {
                if let Shape::Component(c) = s {
                    c.info.alignment = Alignment::Disabled;
                }
            }
        }
        if let Some(slot) = glyph.layer_mut(&master.id) {
            *slot = layer;
        }
    }
    Ok(glyph)
}

/// Where the next mark of the side `side` goes over `below`, a letter and the marks it has: on the last mark of that side,
/// else on the usual place of the letter.
fn usual_spot(font: &Font, data: &GlyphData, below: &[(&str, Point)], side: &str, master: &str) -> Option<Point> {
    let (letter, marks) = below.split_first()?;
    let last = marks.iter().rfind(|(mark, _)| side_of(font, data, mark).as_deref() == Some(side));
    let (on, at) = last.unwrap_or(letter);
    let own = last.and_then(|(mark, _)| {
        let all = upright_anchors(font, Some(data), mark, master).ok()?;
        all.iter().find(|a| a.name == side).map(|a| (a.x, a.y))
    });
    let (x, y) = own.or_else(|| usual_place(font, data, on, master, side))?;
    Some(Point::new(at.x + x, at.y + y))
}

/// Whether a letter other than `name` that uses one of `given` has a part which a person or the font placed ([`placed`]),
/// and which stands elsewhere in `next` than in `font`. A letter that hangs together by an anchor at the side of a turned
/// part of `given` counts too: it was made that way.
pub fn moves_placed_parts(font: &Font, data: &GlyphData, next: &Font, given: &[String], name: &str) -> bool {
    let at_side = |glyph: &&String| {
        font.masters.iter().any(|m| {
            let all = effective_anchors_with(font, Some(data), glyph, &m.id).map_or(0, |all| all.len());
            all > names(font, data, glyph, &m.id).len()
        })
    };
    let turned: Vec<&String> = given.iter().filter(at_side).collect();
    let users = ComponentIndex::new(font).dependents(given.iter().map(String::as_str));
    let (mut before, mut after) = (AnchorCache::new(data), AnchorCache::new(data));
    // What a gap between two letters does is no move: it stays.
    let mut gaps = align::Before::new(font);
    users.iter().filter(|user| *user != name).filter_map(|user| font.glyph(user)).any(|glyph| {
        glyph.layers.iter().filter(|l| l.shapes.len() <= MAX_LAYER_COMPONENTS).any(|layer| {
            let Ok(Some(new)) = align::align_layer_after(&mut gaps, next, glyph, layer, &mut after) else { return false };
            let moved = |i: &usize| layer.shapes.get(*i) != new.shapes.get(*i);
            let stated =
                align::align_layer_after(&mut gaps, font, glyph, layer, &mut before).ok().flatten().is_some_and(|l| l.shapes != layer.shapes);
            let sideways = layer.shapes.iter().any(|s| matches!(s, Shape::Component(c) if turned.contains(&&c.glyph)));
            (0..layer.shapes.len()).filter(moved).any(|i| placed(font, glyph, layer, i, &mut before))
                || ((stated || sideways) && layer.shapes != new.shapes)
        })
    })
}

/// A master layer that got a shape: the glyph and the id of the layer.
pub type Drawn = (String, String);

/// The master layers of `new` that hold more whole shapes than in `old`: those whose anchors are the same as there, and those
/// of a glyph with a suffix, which may be a form of a mark ([`crate::forms`]). This is quick and gives nothing for most
/// commands; [`follow_drawings`] looks closer.
pub fn drawn_now(old: &Font, new: &Font) -> Vec<Drawn> {
    if std::ptr::eq(old.glyphs.as_arcs(), new.glyphs.as_arcs()) || !Arc::ptr_eq(&old.masters, &new.masters) {
        return Vec::new();
    }
    let mut out = Vec::new();
    for name in changed_glyphs(old, new) {
        let Some(now) = new.glyph(&name) else { continue };
        let form = name.contains('.');
        for layer in now.layers.iter().filter(|l| l.is_master_layer()) {
            let before = old.glyph(&name).and_then(|was| was.layer(&layer.id));
            let shapes = |l: &Layer| if form { l.shapes.len() } else { whole_shapes(l) };
            if (form && shapes(layer) > before.map_or(0, shapes)) || before.is_some_and(|before| begins(now, before, layer)) {
                out.push((name.clone(), layer.id.clone()));
            }
        }
    }
    out
}

/// Whether `layer` of `glyph` may need the default anchors for what was drawn on it since `before`.
fn begins(glyph: &Glyph, before: &Layer, layer: &Layer) -> bool {
    let first = whole_shapes(before) == 0;
    !glyph.info.locked && whole_shapes(layer) > whole_shapes(before) && before.anchors == layer.anchors && (first || !layer.anchors.is_empty())
}

/// `new` with the default anchors on those of `drawn` ([`drawn_now`]) that had just the default ones of the drawing they had
/// in `old`, or that are parts of a built letter and had no drawing and no anchors; and with the forms of marks that were
/// drawn first on the letters they are for ([`crate::forms`]). `None` when nothing changes.
pub fn follow_drawings(old: &Font, new: &Font, data: &GlyphData, drawn: &[Drawn]) -> Option<Font> {
    let used = parts_of_built(new, &drawn.iter().map(|(glyph, _)| glyph.as_str()).collect());
    let mut own: Option<OwnNames> = None;
    let mut next: Option<Font> = None;
    for (name, id) in drawn {
        let Some(glyph) = new.glyph(name) else { continue };
        let (Some(before), Some(layer)) = (old.glyph(name).and_then(|g| g.layer(id)), glyph.layer(id)) else { continue };
        let part = used.contains(name.as_str());
        if !begins(glyph, before, layer) || !(part || (!layer.anchors.is_empty() && is_mark(new, data, name))) {
            continue;
        }
        let mut by = OwnNames::default();
        if layer.anchors.is_empty() {
            let usual = default_anchor_names(new, data, name);
            let mark = usual.iter().any(|n| target(n).is_some());
            // A part made of parts may have what it needs from them.
            let has = if mark { !mark_lacks(new, data, name, layer, &usual) } else { !names(new, data, name, id).is_empty() };
            if has {
                continue;
            }
        } else {
            let given = |by: &OwnNames| {
                given_by(old, data, by, name, id)
                    || fresh(old, data, by, name, id).is_some_and(|usual| same_places(&layer.anchors, &usual, off_by(old)))
            };
            if !given(&by) {
                by = own.get_or_insert_with(|| OwnNames::of(old, data)).clone();
                if by.is_plain() || !given(&by) {
                    continue;
                }
            }
        }
        let Some(anchors) = fresh(new, data, &by, name, id).filter(|a| !a.is_empty() && !same_places(&layer.anchors, a, 1.0)) else { continue };
        if let Ok(mut glyph) = next.get_or_insert_with(|| new.clone()).glyph_mut(name)
            && let Some(l) = glyph.layer_mut(id)
        {
            l.anchors = anchors;
        }
    }
    let forms = forms::first_drawn(old, new, data, drawn.iter().map(|(glyph, _)| glyph.as_str()));
    if !forms.is_empty() {
        let mut taken = next.clone().unwrap_or_else(|| new.clone());
        if forms::take(&mut taken, data, &forms) {
            next = Some(taken);
        }
    }
    next
}

/// Whether a layer has nothing whole drawn and just the anchors it got while it was empty, by the default names
/// ([`ready_parts`]) or by those the font uses ([`crate::default_anchors::font_anchors`]): the names and the heights are the
/// same, and none is moved sideways from the others. Its width may have changed since, which moves the places of all of them
/// alike, and an outline may be begun.
pub fn given_empty(font: &Font, data: &GlyphData, glyph: &str, layer: &str) -> bool {
    given_by(font, data, &OwnNames::default(), glyph, layer) || {
        let own = OwnNames::of(font, data);
        !own.is_plain() && given_by(font, data, &own, glyph, layer)
    }
}

/// How far an anchor that a command gave may stand from its default place: it is rounded to the grid of the font.
fn off_by(font: &Font) -> f64 {
    let s = &font.info.settings;
    glyphcraft_geom::grid_step(s.grid_length.unwrap_or(1.0), s.grid_sub_division.unwrap_or(1.0)).max(1.0)
}

/// [`given_empty`] by the names `own`.
fn given_by(font: &Font, data: &GlyphData, own: &OwnNames, glyph: &str, layer: &str) -> bool {
    let Some(now) = font.glyph(glyph).and_then(|g| g.layer(layer)).filter(|l| whole_shapes(l) == 0) else { return false };
    let Some(bare) = bared(font, glyph, layer, true) else { return false };
    let usual = font_anchors(&bare, data, own, glyph, layer).unwrap_or_default();
    let step = off_by(font);
    let at: HashMap<&str, (f64, f64)> = usual.iter().map(|a| (a.name.as_str(), (a.x, a.y))).collect();
    let mut aside: Option<f64> = None;
    let in_place = |a: &Anchor| {
        let Some((x, y)) = at.get(a.name.as_str()) else { return false };
        let off = a.x - x;
        (y - a.y).abs() < step && (off - *aside.get_or_insert(off)).abs() < step
    };
    now.anchors.len() == usual.len() && now.anchors.iter().all(in_place)
}

/// `font` with a layer that has no anchors, and with `empty` no shapes either.
fn bared(font: &Font, glyph: &str, layer: &str, empty: bool) -> Option<Font> {
    let mut bare = font.clone();
    if let Some(l) = bare.glyph_mut(glyph).ok()?.layer_mut(layer) {
        l.anchors.clear();
        if empty {
            l.shapes.clear();
        }
    }
    Some(bare)
}

/// The default anchors of a layer as if it had none; `None` where its drawing cannot be read.
fn fresh(font: &Font, data: &GlyphData, own: &OwnNames, glyph: &str, layer: &str) -> Option<Vec<Anchor>> {
    font_anchors(&bared(font, glyph, layer, false)?, data, own, glyph, layer).ok()
}

/// The same names at the same places, less than `step` apart, in whatever order.
fn same_places(a: &[Anchor], b: &[Anchor], step: f64) -> bool {
    let at: HashMap<&str, (f64, f64)> = a.iter().map(|a| (a.name.as_str(), (a.x, a.y))).collect();
    let same = |b: &Anchor| at.get(b.name.as_str()).is_some_and(|(x, y)| (x - b.x).abs() < step && (y - b.y).abs() < step);
    a.len() == b.len() && b.iter().all(same)
}

/// Those of `names` that a glyph of several parts uses.
fn parts_of_built<'n>(font: &Font, names: &HashSet<&'n str>) -> HashSet<&'n str> {
    let mut out = HashSet::new();
    let built = |g: &&Arc<Glyph>| g.layers.iter().any(|l| l.shapes.len() > 1);
    for glyph in font.glyphs.iter().filter(built) {
        for shape in glyph.layers.iter().filter(|l| l.shapes.len() > 1).flat_map(|l| &l.shapes) {
            if let Shape::Component(c) = shape
                && let Some(name) = names.get(c.glyph.as_str())
            {
                out.insert(*name);
            }
        }
    }
    out
}
