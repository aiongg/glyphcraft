//! How thick the strokes of a drawing are, and what each of its edges gains when thick and thin strokes get a thickness of
//! their own ([`Strokes`]), for Change Weight.
//!
//! A stroke is measured from one edge straight across the ink to the edge that faces it. Such a rib counts where the ink is
//! about as wide the other way too: across the end of a bar it runs along the bar, and says nothing.
//!
//! | Edge | Its thickness |
//! |---|---|
//! | A straight edge | The middle one of its ribs, the same at both ends, so that it keeps its direction. Straight edges that go on in one another, and upright or level ones on one coordinate that are nearly alike, share one |
//! | A curve | At each end the rib nearest to it. At a smooth node a straight edge decides, else the two curves meet halfway |
//! | A curve at the end of a stroke | There at most as much as the short edge is long that ends the stroke |
//! | An edge that nothing faces: the end of a stroke or of a serif, a stem where an arch comes out of it | Between those of the edges before and after it, by the way along the outline; straight ones in a row share one |
//! | A path without any rib | The smaller side of its box, at most the thick stroke |

use std::collections::BTreeMap;

use glyphcraft_geom::{Line, Point, Vec2};

use crate::PathOpError;
use crate::contour::{Contour, Ring, dist_to_segment};
use crate::weight::{Gain, SMOOTH_DEGREES, Track, spend};

/// Thick and Thin this close, as a part of Thick, are one: strokes up to there change by the share of the thick ones.
const ALIKE: f64 = 0.06;
/// The least and the most a stroke is asked to be, in font units.
pub const THICKNESS: (f64, f64) = (1.0, 2_000.0);
/// How squarely two edges face each other at least.
const FACING: f64 = 0.88;
/// The part of half a rib that the ink around its middle is wide at least, every way.
const CLEAR: f64 = 0.5;
/// The longest rib, in parts of the thickest stroke that is named.
const REACH: f64 = 2.2;
/// The same where no stroke is named, in parts of the em.
const REACH_OF_EM: f64 = 0.3;
/// The shortest rib, in font units.
const SHORTEST: f64 = 2.0;
/// How far beside an edge the ink is looked at, in font units.
const BESIDE: f64 = 0.5;
/// Edges behind the first that are looked at when that one lies in the ink of another path.
const FURTHER: usize = 4;
/// Where a segment is measured.
const SPOTS: [f64; 9] = [0.03, 0.12, 0.24, 0.37, 0.5, 0.63, 0.76, 0.88, 0.97];
/// The part of a curve from either end whose ribs tell the thickness there.
const END: f64 = 0.38;
/// Upright or level edges on one coordinate share a thickness when theirs differ by less than this part.
const SAME: f64 = 0.1;
/// Straight edges that turn by less than this at a node are one, in degrees.
const GOES_ON_DEGREES: f64 = 1.5;
/// How far the outline turns at least at both corners of a stroke's end, in degrees.
const END_DEGREES: f64 = 45.0;
/// How often the edges of a ring are brought together.
const ROUNDS: usize = 4;
/// An edge runs level when its direction has at least this much of the level one.
const LEVEL: f64 = 0.9;

/// How thick the thick and the thin strokes are, and how thick they are to be.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Strokes {
    /// Now, and wanted.
    pub thick: (f64, f64),
    pub thin: (f64, f64),
}

impl Strokes {
    pub(crate) fn check(&self) -> Result<(), PathOpError> {
        let named = [("thick strokes", self.thick), ("thin strokes", self.thin)];
        for (name, v) in named.into_iter().flat_map(|(name, (now, wanted))| [(name, now), (name, wanted)]) {
            if !(v.is_finite() && (THICKNESS.0..=THICKNESS.1).contains(&v)) {
                return Err(PathOpError::Invalid(format!("the {name} must be from {} to {} units thick, got {v}", THICKNESS.0, THICKNESS.1)));
            }
        }
        Ok(())
    }

    /// Whether thick and thin strokes are as good as one, and change by the same share.
    pub fn alike(&self) -> bool {
        (self.thick.0 - self.thin.0).abs() <= ALIKE * self.thick.0
    }

    /// How thick a stroke becomes that is `now` thick: in proportion up to the thin strokes, on the straight line between
    /// the two from there to the thick ones, and what is thicker still, as a dot, gains as many units as the thick ones.
    pub fn becomes(&self, now: f64) -> f64 {
        if self.alike() {
            let (thick, wanted) = self.thick;
            return if now > thick { now + wanted - thick } else { now * wanted / thick };
        }
        let ((low, low_to), (high, high_to)) = if self.thin.0 < self.thick.0 { (self.thin, self.thick) } else { (self.thick, self.thin) };
        if now <= low {
            now * low_to / low
        } else if now >= high {
            now + high_to - high
        } else {
            low_to + (now - low) * (high_to - low_to) / (high - low)
        }
    }

    fn half(&self, now: f64) -> f64 {
        (self.becomes(now) - now) / 2.0
    }
}

// ── Ribs ────────────────────────────────────────────────────────────────────────────────────────

/// The outlines of a whole drawing as lines.
struct Ink {
    lines: Vec<(usize, Line)>,
    /// For each ring: 1 where the ink lies left of its direction, else -1, and whether it goes round a hole.
    rings: Vec<(f64, bool)>,
}

#[derive(Clone, Copy, Debug)]
struct Rib {
    at: f64,
    width: f64,
    /// The length of the outline it stands for.
    weight: f64,
    /// Whether both its ends lie on the outside of the drawing.
    shows: bool,
    /// The direction of the edge.
    run: Vec2,
}

impl Ink {
    fn new(whole: &[Option<Ring>], ink_left: &[bool]) -> Self {
        let (mut lines, mut rings) = (Vec::new(), Vec::with_capacity(whole.len()));
        for (i, ring) in whole.iter().enumerate() {
            let side = if ink_left.get(i).copied().unwrap_or(true) { 1.0 } else { -1.0 };
            let Some(ring) = ring else {
                rings.push((side, false));
                continue;
            };
            let track = Track::new(ring);
            rings.push((side, track.area() * side < 0.0));
            lines.extend(track.lines().into_iter().map(|(_, l)| (i, l)));
        }
        Self { lines, rings }
    }

    /// Whether the lines of `other` can be the far side of a stroke of `ring`. Two paths that lie over each other are two
    /// strokes.
    fn counts(&self, ring: usize, other: usize) -> bool {
        let hollow = |i: usize| self.rings.get(i).is_some_and(|r| r.1);
        ring == other || hollow(ring) || hollow(other)
    }

    fn inked(&self, p: Point) -> bool {
        let turn = |(_, l): &(usize, Line)| {
            if (l.p0.y <= p.y) == (l.p1.y <= p.y) || l.p0.x + (p.y - l.p0.y) / (l.p1.y - l.p0.y) * (l.p1.x - l.p0.x) <= p.x {
                0
            } else if l.p1.y > l.p0.y {
                1
            } else {
                -1
            }
        };
        self.lines.iter().map(turn).sum::<i32>() != 0
    }

    /// The width of the stroke whose edge runs in the direction `tangent` at `p`, and whether both sides show.
    fn across(&self, ring: usize, p: Point, tangent: Vec2, reach: f64) -> Option<(f64, bool)> {
        let side = self.rings.get(ring)?.0;
        let (run, inward) = (tangent * side, Vec2::new(-tangent.y, tangent.x) * side);
        let mut hits: Vec<f64> = Vec::new();
        for (other, l) in &self.lines {
            let (a, b) = (inward.cross(l.p0 - p), inward.cross(l.p1 - p));
            if (a <= 0.0) == (b <= 0.0) || !self.counts(ring, *other) {
                continue;
            }
            let e = (l.p1 - l.p0) * self.rings.get(*other)?.0;
            let far = (l.p0.lerp(l.p1, a / (a - b)) - p).dot(inward);
            if e.dot(run) <= -FACING * e.hypot() && far >= SHORTEST && far <= reach {
                hits.push(far);
            }
        }
        hits.sort_by(f64::total_cmp);
        let first = *hits.first()?;
        // Under the ink of another path the stroke may go on, as when one was drawn in two halves.
        let ends = |far: f64| !self.inked(p + inward * (far + BESIDE));
        let through = |far: f64| [0.25, 0.5, 0.75].into_iter().all(|k| self.inked(p + inward * (first + (far - first) * k)));
        let shown = hits.into_iter().take(FURTHER).find(|far| ends(*far)).filter(|far| *far == first || through(*far));
        let width = shown.unwrap_or(first);
        let (middle, least) = (p + inward * (width / 2.0), CLEAR * width / 2.0);
        if self.lines.iter().any(|(other, l)| self.counts(ring, *other) && dist_to_segment(middle, l.p0, l.p1) < least) {
            return None;
        }
        Some((width, shown.is_some() && !self.inked(p - inward * BESIDE)))
    }

    /// The ribs of segment `j` of `track`, which is ring number `ring` here; those that show, if any do.
    fn ribs(&self, ring: usize, track: &Track<'_>, j: usize, reach: f64) -> Vec<Rib> {
        let weight = track.length(j) / SPOTS.len() as f64;
        let rib = |at: f64| {
            let (p, run) = track.on_lines(j, at)?;
            let (width, shows) = self.across(ring, p, run, reach)?;
            Some(Rib { at, width, weight, shows, run })
        };
        let mut out: Vec<Rib> = SPOTS.into_iter().filter_map(rib).collect();
        if out.iter().any(|r| r.shows) {
            out.retain(|r| r.shows);
        }
        out
    }

    /// What the ribs of one segment cost of the work.
    fn cost(&self) -> usize {
        SPOTS.len() * (self.lines.len() / 4 + 1)
    }
}

/// The middle one of `values`, each counted as much as its weight.
pub fn middle(values: impl IntoIterator<Item = (f64, f64)>) -> Option<f64> {
    let mut values: Vec<(f64, f64)> = values.into_iter().filter(|(v, w)| v.is_finite() && *w > 0.0).collect();
    values.sort_by(|a, b| a.0.total_cmp(&b.0));
    let half = values.iter().map(|v| v.1).sum::<f64>() / 2.0;
    let mut sum = 0.0;
    values
        .into_iter()
        .find(|v| {
            sum += v.1;
            sum >= half
        })
        .map(|v| v.0)
}

/// A place of a stroke, as [`measured`] gives it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Measured {
    pub width: f64,
    /// The length of the outline it stands for.
    pub length: f64,
    /// The direction of the stroke, a unit vector.
    pub run: Vec2,
    pub straight: bool,
}

/// How thick the strokes of the closed `contours` are, all along them. `em`: the units per em. Ends early when `work` runs
/// out.
pub fn measured(contours: &[Contour], em: f64, work: &mut usize) -> Result<Vec<Measured>, PathOpError> {
    let (rings, ink_left) = crate::stem_filters::sided(contours, work)?;
    let ink = Ink::new(&rings, &ink_left);
    let mut out = Vec::new();
    for (c, ring) in rings.iter().enumerate() {
        let Some(track) = ring.as_ref().map(Track::new) else { continue };
        for j in 0..track.ring.len() {
            if !spend(work, ink.cost()) {
                return Ok(out);
            }
            let ribs = ink.ribs(c, &track, j, REACH_OF_EM * em);
            let straight = track.straight(j);
            out.extend(ribs.into_iter().map(|r| Measured { width: r.width, length: r.weight, run: r.run, straight }));
        }
    }
    Ok(out)
}

// ── Edges ───────────────────────────────────────────────────────────────────────────────────────

/// One value for the start and one for the end of each segment of a ring, in the order of the outline, where they are known.
struct Along {
    values: Vec<Option<f64>>,
    /// How far along the outline each lies.
    places: Vec<f64>,
    length: f64,
}

impl Along {
    fn new(track: &Track<'_>) -> Self {
        let n = track.ring.len();
        let (mut places, mut length) = (Vec::with_capacity(2 * n), 0.0);
        for j in 0..n {
            places.push(length);
            length += track.length(j);
            places.push(length);
        }
        Self { values: vec![None; 2 * n], places, length }
    }

    fn get(&self, j: usize, end: bool) -> Option<f64> {
        self.values.get(2 * j + usize::from(end)).copied().flatten()
    }

    fn set(&mut self, j: usize, end: bool, value: Option<f64>) {
        if let Some(slot) = self.values.get_mut(2 * j + usize::from(end)) {
            *slot = value;
        }
    }

    fn set_both(&mut self, j: usize, value: Option<f64>) {
        self.set(j, false, value);
        self.set(j, true, value);
    }

    /// Gives each unknown value what lies between the known ones before and after it, by the way along the outline. Nothing
    /// changes where none is known.
    fn fill(&mut self) {
        let known: Vec<(f64, f64)> = self.values.iter().zip(&self.places).filter_map(|(v, at)| Some((*at, (*v)?))).collect();
        let (Some(first), Some(last)) = (known.first().copied(), known.last().copied()) else { return };
        let mut next = 0;
        for (value, at) in self.values.iter_mut().zip(&self.places) {
            if value.is_some() {
                next += 1;
                continue;
            }
            let after = known.get(next).copied().unwrap_or((first.0 + self.length, first.1));
            let before = next.checked_sub(1).and_then(|i| known.get(i)).copied().unwrap_or((last.0 - self.length, last.1));
            let (from, to) = ((at - before.0).max(0.0), (after.0 - at).max(0.0));
            *value = Some(if from + to > 1e-9 { (before.1 * to + after.1 * from) / (from + to) } else { (before.1 + after.1) / 2.0 });
        }
    }
}

/// For each segment, its length where it is a straight edge that ends a stroke: nothing faces it, and the ink has a corner
/// at both its ends.
fn stroke_ends(track: &Track<'_>, ribs: &[Vec<Rib>], outward: f64, reach: f64) -> Vec<Option<f64>> {
    let is_corner = |j: usize| track.turn(j, outward).is_some_and(|turn| turn >= END_DEGREES);
    let length = |j: usize| {
        let ends = track.straight(j) && ribs.get(j).is_some_and(Vec::is_empty) && is_corner(j) && track.ring.prev(j).is_some_and(is_corner);
        ends.then(|| track.length(j)).filter(|length| (SHORTEST..=reach).contains(length))
    };
    (0..track.ring.len()).map(length).collect()
}

/// `widths` of the straight edges, with those of the edges that nothing faces but that go on smoothly from one with a width: the
/// side of a stem above the arch or the flag that comes out on the other side.
fn gone_on(track: &Track<'_>, widths: &[Option<f64>]) -> Vec<Option<f64>> {
    let of = |j: Option<usize>| j.and_then(|j| widths.get(j)).copied().flatten();
    let before = |j: usize| of(track.ring.prev(j).filter(|i| track.meets_smoothly(*i)));
    let after = |j: usize| of(track.ring.next(j).filter(|_| track.meets_smoothly(j)));
    let one = |j: usize| of(Some(j)).or_else(|| if track.straight(j) { before(j).or_else(|| after(j)) } else { None });
    (0..track.ring.len()).map(one).collect()
}

/// Gives straight edges in a row that nothing faces, as the slanted and the level one at the top of a stem, one thickness: a
/// short one between two that went different ways would turn round.
fn alike_where_nothing_faces(track: &Track<'_>, widths: &[Option<f64>], along: &mut Along) {
    let n = track.ring.len();
    let alone = |j: usize| track.straight(j) && widths.get(j).copied().flatten().is_none();
    for start in (0..n).filter(|j| alone(*j) && !track.ring.prev(*j).is_some_and(alone)) {
        let next = |j: &usize| track.ring.next(*j).filter(|j| alone(*j));
        let row: Vec<usize> = std::iter::successors(Some(start), next).take(n).collect();
        let (mut sum, mut length) = (0.0, 0.0);
        for j in &row {
            if let (Some(a), Some(b)) = (along.get(*j, false), along.get(*j, true)) {
                sum += (a + b) / 2.0 * track.length(*j);
                length += track.length(*j);
            }
        }
        if length > 0.0 {
            row.into_iter().for_each(|j| along.set_both(j, Some(sum / length)));
        }
    }
}

/// The thickness at both ends of each segment of a ring, from the `ribs` of its segments; `None` without any.
/// `outward`: 1 where the ink lies left of the ring's direction, else -1. `reach`: the longest rib.
fn thickness(track: &Track<'_>, ribs: &[Vec<Rib>], widths: &[Option<f64>], outward: f64, reach: f64) -> Option<Along> {
    let n = track.ring.len();
    let widths = &gone_on(track, widths);
    let ends = stroke_ends(track, ribs, outward, reach);
    let end = |j: Option<usize>| j.and_then(|j| ends.get(j)).copied().flatten();
    let mut along = Along::new(track);
    for (j, list) in ribs.iter().enumerate() {
        if track.straight(j) {
            along.set_both(j, widths.get(j).copied().flatten());
            continue;
        }
        let near = |end: f64| list.iter().filter(|r| (r.at - end).abs() <= END).min_by(|a, b| (a.at - end).abs().total_cmp(&(b.at - end).abs()));
        // Beside the end of a stroke the nearest rib may lie far inside, where the stroke is thicker, or there is none.
        let at_most = |width: Option<f64>, end: Option<f64>| width.zip(end).map(|(a, b)| a.min(b)).or(width).or(end);
        along.set(j, false, at_most(near(0.0).map(|r| r.width), end(track.ring.prev(j))));
        along.set(j, true, at_most(near(1.0).map(|r| r.width), end(track.ring.next(j))));
    }
    if along.values.iter().all(Option::is_none) {
        return None;
    }
    let meet = |along: &mut Along| {
        for j in (0..n).filter(|j| track.meets_smoothly(*j)) {
            let Some(next) = track.ring.next(j) else { continue };
            let one = match (along.get(j, true), along.get(next, false)) {
                (Some(a), Some(b)) => match (track.straight(j), track.straight(next)) {
                    (true, false) => a,
                    (false, true) => b,
                    _ => (a + b) / 2.0,
                },
                (Some(one), None) | (None, Some(one)) => one,
                (None, None) => continue,
            };
            along.set(j, true, Some(one));
            along.set(next, false, Some(one));
        }
    };
    meet(&mut along);
    along.fill();
    alike_where_nothing_faces(track, widths, &mut along);
    for _ in 0..ROUNDS {
        for j in (0..n).filter(|j| track.straight(*j)) {
            if let (Some(a), Some(b)) = (along.get(j, false), along.get(j, true)) {
                along.set_both(j, Some((a + b) / 2.0));
            }
        }
        meet(&mut along);
    }
    // The straight edges have the last word.
    for j in (0..n).filter(|j| track.straight(*j)) {
        if let (Some(a), Some(b)) = (along.get(j, false), along.get(j, true)) {
            along.set_both(j, Some((a + b) / 2.0));
        }
    }
    Some(along)
}

/// The thickness of each straight segment of each ring that has ribs.
fn of_lines(tracks: &[Option<Track<'_>>], ribs: &[Vec<Vec<Rib>>]) -> Vec<Vec<Option<f64>>> {
    let mut out: Vec<Vec<Option<f64>>> = Vec::with_capacity(tracks.len());
    let mut on_line: BTreeMap<(bool, i64, bool), Vec<(usize, usize, f64, f64)>> = BTreeMap::new();
    for (c, (track, ribs)) in tracks.iter().zip(ribs).enumerate() {
        let Some(track) = track else {
            out.push(Vec::new());
            continue;
        };
        let n = track.ring.len();
        let mut widths = vec![None; n];
        let goes_on = |j: usize| {
            track.straight(j) && track.ring.next(j).is_some_and(|k| track.straight(k)) && track.angle(j).is_some_and(|a| a < GOES_ON_DEGREES)
        };
        // Each run of straight edges that are one, from where it begins; a ring that is one all round has no beginning.
        for start in (0..n).filter(|j| track.straight(*j) && !track.ring.prev(*j).is_some_and(goes_on)) {
            let (mut run, mut j) = (vec![start], start);
            while goes_on(j)
                && run.len() < n
                && let Some(next) = track.ring.next(j)
            {
                run.push(next);
                j = next;
            }
            let one = middle(run.iter().filter_map(|j| ribs.get(*j)).flatten().map(|r| (r.width, r.weight)));
            for j in run {
                if let Some(slot) = widths.get_mut(j) {
                    *slot = one;
                }
                let (a, b) = track.ends(j);
                let (e, Some(width)) = (b - a, one) else { continue };
                let at = |v: f64| (v * 100.0).round() as i64;
                if e.x.abs() < 1e-9 && e.y != 0.0 {
                    on_line.entry((true, at(b.x), e.y > 0.0)).or_default().push((c, j, width, e.y.abs()));
                } else if e.y.abs() < 1e-9 && e.x != 0.0 {
                    on_line.entry((false, at(b.y), e.x > 0.0)).or_default().push((c, j, width, e.x.abs()));
                }
            }
        }
        out.push(widths);
    }
    for line in on_line.values().filter(|line| line.len() > 1) {
        let Some(one) = middle(line.iter().map(|(.., width, length)| (*width, *length))) else { continue };
        for (c, j, width, _) in line {
            if (width - one).abs() < SAME * one
                && let Some(slot) = out.get_mut(*c).and_then(|widths| widths.get_mut(*j))
            {
                *slot = Some(one);
            }
        }
    }
    out
}

/// What each edge of `rings` gains, half of what its stroke gains. `whole` are the outlines of the whole drawing, `own` of
/// which are those of `rings`, with the side of the ink of each. `None` when `work` ran out.
pub(crate) fn gains(rings: &[Option<Ring>], whole: &[Option<Ring>], ink_left: &[bool], strokes: &Strokes, work: &mut usize) -> Option<Gain> {
    let ink = Ink::new(whole, ink_left);
    let reach = REACH * strokes.thick.0.max(strokes.thin.0);
    let tracks: Vec<Option<Track<'_>>> = rings.iter().map(|r| r.as_ref().map(Track::new)).collect();
    let mut ribs: Vec<Vec<Vec<Rib>>> = Vec::with_capacity(tracks.len());
    for (c, track) in tracks.iter().enumerate() {
        let mut list = Vec::new();
        for j in 0..track.as_ref().map_or(0, |t| t.ring.len()) {
            if !spend(work, ink.cost()) {
                return None;
            }
            list.push(track.as_ref().map(|t| ink.ribs(c, t, j, reach)).unwrap_or_default());
        }
        ribs.push(list);
    }
    let widths = of_lines(&tracks, &ribs);
    let (mut each, mut thick, mut level) = (Vec::with_capacity(tracks.len()), Vec::with_capacity(tracks.len()), Vec::with_capacity(tracks.len()));
    for (c, ((track, ribs), widths)) in tracks.iter().zip(&ribs).zip(&widths).enumerate() {
        let Some(track) = track else {
            each.push(Vec::new());
            thick.push(Vec::new());
            level.push(Vec::new());
            continue;
        };
        let n = track.ring.len();
        let alone = || {
            let small = track.ring.bounds().map_or(strokes.thick.0, |b| b.width().min(b.height()));
            small.min(strokes.thick.0)
        };
        let outward = if ink_left.get(c).copied().unwrap_or(true) { 1.0 } else { -1.0 };
        let along = thickness(track, ribs, widths, outward, reach);
        let width = |j: usize, end: bool| along.as_ref().and_then(|a| a.get(j, end)).unwrap_or_else(alone);
        let own: Vec<[f64; 2]> = (0..n).map(|j| [width(j, false), width(j, true)]).collect();
        let halves: Vec<[f64; 2]> = own.iter().map(|ends| ends.map(|now| strokes.half(now))).collect();
        thick.push(own);
        level.push(levels(track, &halves));
        each.push(halves);
    }
    Some(Gain::Each { each, widths: thick, level })
}

/// For each node, half of what the level strokes gain between which it lies along the outline.
fn levels(track: &Track<'_>, halves: &[[f64; 2]]) -> Vec<f64> {
    let n = track.ring.len();
    let mut along = Along::new(track);
    let is_level = |t: Option<Vec2>| t.is_some_and(|t| t.x.abs() >= LEVEL);
    for (j, [start, end]) in halves.iter().enumerate() {
        let from = track.ring.prev(j).and_then(|i| track.ring.tangent_out(i));
        along.set(j, false, Some(*start).filter(|_| is_level(from)));
        along.set(j, true, Some(*end).filter(|_| is_level(track.ring.tangent_in(j))));
    }
    // A corner between a level edge and another one has the height of the level one.
    for j in 0..n {
        let Some(next) = track.ring.next(j) else { continue };
        let one = along.get(j, true).or(along.get(next, false));
        if along.get(j, true).is_none() {
            along.set(j, true, one);
        }
        if along.get(next, false).is_none() {
            along.set(next, false, one);
        }
    }
    along.fill();
    let own = |j: usize| {
        let sides = [(track.ring.tangent_in(j), Some(j), 1), (track.ring.tangent_out(j), track.ring.next(j), 0)];
        let up = sides.into_iter().filter_map(|(t, k, end)| Some(t?.x.abs() * halves.get(k?)?.get(end)?));
        up.sum::<f64>() / 2.0
    };
    (0..n)
        .map(|j| {
            let sides = (along.get(j, true), track.ring.next(j).and_then(|k| along.get(k, false)));
            match sides {
                (Some(a), Some(b)) => {
                    // The more level of the two holds the height.
                    let flat = |t: Option<Vec2>| t.map_or(1.0, |t| t.y.abs());
                    if flat(track.ring.tangent_in(j)) <= flat(track.ring.tangent_out(j)) { a } else { b }
                }
                (Some(one), None) | (None, Some(one)) => one,
                (None, None) => own(j),
            }
        })
        .collect()
}

const _: () = assert!(GOES_ON_DEGREES < SMOOTH_DEGREES);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stroke_becomes_what_its_thickness_says() {
        let strokes = Strokes { thick: (156.0, 280.0), thin: (96.0, 118.0) };
        // The numbers named; the bowl of a U; the bar of an A, under the thin strokes; a dot, which
        // gains what the thick ones gain.
        for (now, wanted) in [(156.0, 280.0), (96.0, 118.0), (122.0, 188.2), (91.0, 111.9), (200.0, 324.0), (0.0, 0.0)] {
            assert!((strokes.becomes(now) - wanted).abs() < 0.05, "{now}: {}", strokes.becomes(now));
        }
        // As good as one: the share of the thick ones, whatever is named for the thin ones; a dot as above.
        let alike = Strokes { thick: (100.0, 160.0), thin: (95.0, 100.0) };
        assert!((alike.becomes(95.0) - 152.0).abs() < 1e-9 && (alike.becomes(20.0) - 32.0).abs() < 1e-9);
        assert!((alike.becomes(130.0) - 190.0).abs() < 1e-9);
    }
}
