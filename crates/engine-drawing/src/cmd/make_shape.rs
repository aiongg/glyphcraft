//! Making a shared shape of what is drawn: `cornerComponent.fromSelection` and `capComponent.fromSelection`. The nodes of a
//! drawing become a corner or cap glyph, the outline gets its plain corner or flat end back, and the shape hangs there.
//!
//! - **The glyph looks the same afterwards**, and the command proves it: each layer is fitted as it was and as it would be, and
//!   where the two are more than [`CLOSE`] apart anywhere, or a curve comes out as one of another kind, the command refuses and
//!   nothing changes.
//! - The layers that take part are those of [`taking_part`]: every master and intermediate layer built like the edited one. The
//!   shape is drawn anew in each master. An intermediate layer takes the shape of its master, as the fitting reads it.
//! - Corners and ends of the glyph with the same drawing, moved, mirrored or turned half round, get the shape in the same step.
//!   One that would look different is left as it is and listed. A cap is not mirrored: the fitting would put its second node on
//!   the wrong side.
//! - Without a name, a shape of the font that draws the same is used, the nearest one of several, and no glyph is made.
//! - `glyph.shapeFromSelection` says beforehand which of the commands a selection is for ([`drawn_as`]) and what it would do.
//! - [`super::drawn_shape`] has the geometry.

pub use glyphcraft_engine_base::cmd::make_shape::*;

use std::collections::{BTreeMap, BTreeSet};

use glyphcraft_geom::{Piece, Point};
use glyphcraft_hinting::{RemapMode, RemapReport, remap_layer};
use glyphcraft_interp::labels::layer_title;
use glyphcraft_model::attach::{self, CAP_PREFIX, CapHint};
use glyphcraft_model::corner::CornerHint;
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::super_smooth::resolved_shapes;
use glyphcraft_model::{
    Anchor, Font, Glyph, Layer, LayerSide, MAX_GLYPHS, MAX_LAYER_HINTS, MAX_NAME_LEN, MAX_OUTLINE_ELEMENTS, Path, Shape, insertion_index,
};
use glyphcraft_pathops::matcher::{MAX_PATTERN_NODES, MatchOptions, match_outline_where};
use glyphcraft_pathops::{Contour, contours_from_bez, correct_direction};
use serde_json::{Value, json};

use super::corner::{CORNER_PREFIX, alignment, drawn_for_right, file_index, level_edge_leaves};
use super::detect::contour;
use super::drawn_shape::{Compared, Drawn, Kind, Run, ahead, without};
use super::node::Differs;
use super::shape_places::{FIT_WORK, mirrored, spend, taking_part};
use super::*;
use crate::EngineError;
use crate::params::{Params, TargetKind, Targets};

/// The query that says what a drawing would become.
const ASK: &str = "glyph.shapeFromSelection";
/// Work units each step of a call may spend (reading the glyph, looking for a shape that is there, making one, linking), in the
/// measure of [`super::shape_places::MAX_PLACES_WORK`].
const MAX_MAKE_WORK: usize = 1_000_000_000;

/// How exactly a distance is measured, on the safe side.
const MEASURED: f64 = 1e-3;
/// Most equal drawings of a glyph that are linked in one step.
const MAX_EQUAL: usize = 256;
/// An equal corner whose level edge has less room than this for the end of the shape is left as it is.
const LEAST_ROOM: f64 = 4.0;
const NO_NUMBER: &str = "a coordinate is not a number";
const TOO_MANY: &str = "the glyph has too many points to try the shape on";
const TOO_SHORT: &str = "the level edge is too short for the shape";

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "cornerComponent.fromSelection",
            "Make Corner Component",
            [],
            None,
            "{glyph: name, layer?: id (a master layer), points: [[shape, node]], name?: string (starts with _corner.)} make a corner glyph of what is drawn at a corner, such as half a serif. `points` are the nodes of the drawing, from the one where it leaves the outline to the one where it comes back; the outline beside them has to be straight and to meet in a corner, and the path has to run in the right direction. The drawing moves into the corner glyph, the outline gets its plain corner, and the corner glyph hangs there. It is drawn as for the left foot of a stem and mirrored where it was drawn for a right one. Most drawings with quadratic curves cannot be mirrored: they are made of a left foot, and right ones are not linked. This happens in every master and intermediate layer that is built like the layer, as one undo step, and the glyph looks the same: where any layer would come out more than 1 unit different, or with a curve of another kind, the command is refused with that layer and nothing changes. So it is where one of the layers lists a path from a handle on and the others do not, or where a node of the drawing moves on a curve between the masters. Corners of the glyph with the same drawing, mirrored ones too, get the corner glyph as well (`linked` counts them); `notLinked` lists those that stay as they are, with the reason: they would look different, are locked, share a node with the selected one, or make no corner in a layer. Without `name` a corner glyph that draws the same already is used (`created` false); else the new one is _corner. and the glyph's name, with .001, .002… while that is taken. With `name` a new one is always made; a name that is taken is an error. Hints on the outline stay on their nodes. On nodes of the drawing a PostScript hint keeps its place as a number, and TrueType instructions and shapes go → {name, created: bool, glyph, layer, corners: [hint indices, the selected place first], linked: count, notLinked: [{nodes: [[shape, first], [shape, last]], reason}], layers: [ids changed], skipped: [{layer, why, reason}], selection: {glyph, layer, corners}}",
            has_doc,
            corner_from_selection
        )
        .targets(&[TargetKind::Layer, TargetKind::Points]),
        cmd!(
            "capComponent.fromSelection",
            "Make Cap Component",
            [],
            None,
            "{glyph: name, layer?: id (a master layer), points: [[shape, node]], name?: string (starts with _cap.)} make a cap glyph of what is drawn at the end of a stroke, such as a whole foot or a round end. `points` are the nodes of the drawing, from the one where it leaves the one side of the stroke to the one where it comes back to the other; the two sides have to run alike, and the path in the right direction. The drawing moves into the cap glyph, the stroke gets a flat end with one node on each side, and the cap glyph hangs there with Fit on. This happens in every master and intermediate layer that is built like the layer, as one undo step, and the glyph looks the same: where any layer would come out more than 1 unit different, or with a curve of another kind, the command is refused with that layer and nothing changes. So it is where one of the layers lists a path from a handle on and the others do not, or where a node of the drawing moves on a curve between the masters. Ends of the glyph with the same drawing, also turned half round, get the cap glyph as well (`linked` counts them); a mirrored one does not, since a cap cannot be mirrored. `notLinked` lists those that stay as they are, with the reason: they would look different, are locked, share a node with the selected one, or make no end in a layer. Without `name` a cap glyph that draws the same already is used (`created` false); else the new one is _cap. and the glyph's name, with .001, .002… while that is taken. With `name` a new one is always made; a name that is taken is an error. Hints on the outline stay on their nodes. On nodes of the drawing a PostScript hint keeps its place as a number, and TrueType instructions and shapes go → {name, created: bool, glyph, layer, caps: [hint indices, the selected place first], linked: count, notLinked: [{nodes: [[shape, first], [shape, last]], reason}], layers: [ids changed], skipped: [{layer, why, reason}], selection: {glyph, layer, caps}}",
            has_doc,
            cap_from_selection
        )
        .targets(&[TargetKind::Layer, TargetKind::Points]),
        cmd!(
            query "glyph.shapeFromSelection",
            "Shape from Selection",
            [],
            None,
            "{glyph: name, layer?: id (a master layer), points?: [[shape, node]], shapes?: [indices]} what a drawing can be made of and what that gives, without a change to the font. Nodes across the end of a stroke, between two sides that run alike, make a stroke end; other nodes make a corner shape; `shapes`, or all the nodes of one or more paths, make a component. An error with the reason where that command would refuse → {command: the id of the command that makes it, params: what to run it with, kind: corner|cap|component, name: the glyph it gets, created: bool (false: a glyph that draws the same is used), linked: how many equal drawings of the glyph get it too, notLinked, skipped: as in the reply of that command}. For nodes of one path the answer also has `choices`: these fields for component, cap and corner in this order, or {kind, why} where one is refused; a component is then cut off the outline by a straight line between the two ends",
            has_doc,
            shape_from_selection
        ),
    ]
}

/// Why a shape is not hung.
#[derive(Debug)]
enum Stop {
    /// It does not work out on a layer, by its title.
    Unfit { layer: String, why: String },
    /// The work is spent.
    Spent,
    /// The call was cancelled.
    Ended(EngineError),
}

/// `why`, after the layer it is about where it is about one.
fn named(layer: &str, why: String) -> String {
    if layer.is_empty() { why } else { format!("{layer}: {why}") }
}

type Tried<T> = std::result::Result<T, Stop>;

/// One layer that takes part.
struct Part<'f> {
    layer: &'f Layer,
    title: String,
    /// Its paths that hold a drawing, by their shape index.
    drawn: BTreeMap<usize, Drawn<'f>>,
    /// The plain nodes of each run of [`Making::runs`].
    hosts: Vec<Vec<Point>>,
    /// The layer as it is drawn now, corners and attachments fitted in.
    before: Vec<Shape>,
}

impl Part<'_> {
    fn unfit(&self, why: impl Into<String>) -> Stop {
        Stop::Unfit { layer: self.title.clone(), why: why.into() }
    }

    /// The plain nodes of run `k`, on whole units if `whole`.
    fn hosts(&self, k: usize, whole: bool) -> Option<Vec<Point>> {
        // Rounded as the fitting rounds.
        let round = |v: f64| (v + 0.5).floor();
        Some(self.hosts.get(k)?.iter().map(|p| if whole { Point::new(round(p.x), round(p.y)) } else { *p }).collect())
    }

    /// The ways to place the plain nodes of `runs`, `first` tried first: on whole units, or where the lines meet exactly. A
    /// corner between slanted lines comes out closer the one way or the other.
    fn ways(&self, runs: &[usize], first: bool) -> Vec<bool> {
        let whole = |k: &usize| self.hosts.get(*k).is_some_and(|h| h.iter().all(|p| p.x.fract() == 0.0 && p.y.fract() == 0.0));
        if runs.iter().all(whole) { vec![true] } else { vec![first, !first] }
    }
}

/// A layer with the shape on it.
struct Hung {
    layer: Layer,
    /// The position of the first new hint.
    first: usize,
    report: RemapReport,
    /// How far it is from the layer as it was.
    off: f64,
}

struct Making<'f> {
    font: &'f Font,
    glyph: &'f Glyph,
    kind: Kind,
    /// The layer the selection is on comes first.
    parts: Vec<Part<'f>>,
    /// The selected drawing, then those equal to it.
    runs: Vec<Run>,
    not_linked: Vec<(Run, String)>,
    work: usize,
}

/// A shape that the font has.
struct Known {
    name: String,
    /// As in [`Made`].
    whole: Vec<bool>,
}

/// A new shape in a copy of the font.
struct Made {
    font: Font,
    /// How the plain nodes of the selected drawing are placed on each layer ([`Part::ways`]).
    whole: Vec<bool>,
}

impl<'f> Making<'f> {
    fn of(font: &'f Font, glyph: &'f Glyph, kind: Kind, layers: &[&'f Layer], run: Run) -> Tried<Making<'f>> {
        let mut out = Making { font, glyph, kind, parts: Vec::new(), runs: vec![run], not_linked: Vec::new(), work: MAX_MAKE_WORK };
        for layer in layers {
            let part = Part { layer, title: layer_title(font, layer), drawn: BTreeMap::new(), hosts: Vec::new(), before: Vec::new() };
            out.pay(attach::fitting_cost(font, layer).saturating_mul(FIT_WORK))?;
            let before = match attach::fit_layer(font, layer) {
                Ok(Some(fit)) => fit.shapes,
                Ok(None) => resolved_shapes(&layer.shapes).into_owned(),
                Err(e) => return Err(part.unfit(e.to_string())),
            };
            out.parts.push(Part { before, ..part });
        }
        let failed: Vec<(usize, String)> = (0..out.parts.len()).filter_map(|at| Some((at, out.seat(at, &run).err()?))).collect();
        if let Some((at, why)) = failed.first() {
            // A master is named only where not all of them have the problem.
            if failed.len() == out.parts.len() && failed.iter().all(|(_, other)| other == why) {
                return Err(Stop::Unfit { layer: String::new(), why: why.clone() });
            }
            return Err(out.parts.get(*at).map_or(Stop::Spent, |part| part.unfit(why.as_str())));
        }
        if kind == Kind::Corner {
            out.runs = vec![Run { leaves: out.leaves(&run), ..run }];
        }
        for part in &out.parts {
            if runs_wrong(font, part.layer, run.shape, &mut out.work).ok_or(Stop::Spent)? {
                return Err(part.unfit("the path runs in the wrong direction: Correct Path Direction turns it round"));
            }
        }
        out.find_equal()?;
        Ok(out)
    }

    fn pay(&mut self, units: usize) -> Tried<()> {
        match self.work.checked_sub(units).filter(|left| *left > 0) {
            Some(left) => {
                self.work = left;
                Ok(())
            }
            None => {
                self.work = 0;
                Err(Stop::Spent)
            }
        }
    }

    /// Finds the plain nodes of `run` on layer `at`, which come after those of the runs before it.
    fn seat(&mut self, at: usize, run: &Run) -> std::result::Result<(), String> {
        let kind = self.kind;
        let part = self.parts.get_mut(at).ok_or(NO_NUMBER)?;
        let Some(Shape::Path(path)) = part.layer.shapes.get(run.shape) else { return Err("the drawing is on no path there".into()) };
        if path.info.locked {
            return Err("the path is locked".into());
        }
        if run.nodes(path.nodes.len()).filter_map(|n| path.nodes.get(n)).any(|n| n.locked) {
            return Err("a node of the drawing is locked".into());
        }
        if run.nodes(path.nodes.len()).filter_map(|n| path.nodes.get(n)).any(|n| !n.info.hoi.is_empty()) {
            return Err("a node of the drawing moves on a curve between the masters, which a shape cannot take along".into());
        }
        let drawn = part.drawn.entry(run.shape).or_insert_with(|| Drawn::of(path));
        part.hosts.push(drawn.plain(run, kind)?);
        Ok(())
    }

    /// `run`, which was seated last on every layer, with the node that divides its level edge close to the corner, where every
    /// layer has one there; else as it is.
    fn take_divider(&mut self, run: Run) -> Run {
        let Some(longer) = self.with_divider(&run) else { return run };
        let seated = self.parts.first().map_or(0, |p| p.hosts.len());
        let fits = (0..self.parts.len()).all(|at| self.seat(at, &longer).is_ok());
        for part in &mut self.parts {
            if !fits {
                part.hosts.truncate(seated);
            } else if let Some(hosts) = part.hosts.pop()
                && let Some(last) = part.hosts.last_mut()
            {
                *last = hosts;
            }
        }
        if fits { longer } else { run }
    }

    fn with_divider(&self, run: &Run) -> Option<Run> {
        let mut found = None;
        for part in &self.parts {
            let hosts = part.hosts.last()?;
            let drawn = part.drawn.get(&run.shape)?;
            let longer = drawn.with_divider(run, *hosts.first()?)?;
            let len = drawn.path.nodes.len();
            if found.is_some_and(|f| f != longer) || self.runs.iter().any(|other| other.first != run.first && other.meets(&longer, len)) {
                return None;
            }
            // A hint on that node would go with it.
            if !part.layer.info.hints.is_empty() && self.unhinted(part, &longer, hosts)? > self.unhinted(part, run, hosts)? {
                return None;
            }
            found = Some(longer);
        }
        found
    }

    /// How many hints of the layer lose or change their node when `run` makes way for `hosts`.
    fn unhinted(&self, part: &Part<'_>, run: &Run, hosts: &[Point]) -> Option<usize> {
        let (layer, _) = without(part.layer, &[*run], &[hosts.to_vec()])?;
        let mut report = RemapReport::default();
        remap_layer(part.layer, &layer, &self.glyph.name, RemapMode::Edit, &mut report);
        Some(report.removed.len().saturating_add(report.unlinked).saturating_add(report.moved))
    }

    /// Whether the level edge of the plain corner that takes the place of `run` begins there.
    fn leaves(&self, run: &Run) -> bool {
        let found = self.parts.first().and_then(|part| {
            let (layer, first) = without(part.layer, &[*run], &[part.hosts(0, false)?])?;
            let Some(Shape::Path(path)) = layer.shapes.get(run.shape) else { return None };
            level_edge_leaves(&path.segments(), *first.first()?)
        });
        found.unwrap_or(true)
    }

    /// Adds the runs of the edited layer that are drawn like the selected one and have a plain corner or end on every layer.
    fn find_equal(&mut self) -> Tried<()> {
        let Some(&short) = self.runs.first() else { return Ok(()) };
        // Looked for as it was selected: an equal corner may have no node on its level edge.
        let own = if self.kind == Kind::Corner { self.take_divider(short) } else { short };
        self.runs = vec![own];
        let Some(part) = self.parts.first() else { return Ok(()) };
        let mut paths = Vec::new();
        let mut target: Vec<Contour> = Vec::new();
        for (i, shape) in part.layer.shapes.iter().enumerate() {
            if let Shape::Path(path) = shape {
                paths.push(i);
                target.push(contour(path));
            }
        }
        let lengths: Vec<usize> = target.iter().map(|c| c.nodes.len()).collect();
        let Some(Shape::Path(path)) = part.layer.shapes.get(own.shape) else { return Ok(()) };
        if short.count > MAX_PATTERN_NODES {
            return Ok(());
        }
        let nodes = short.nodes(path.nodes.len()).filter_map(|n| path.nodes.get(n).cloned()).collect();
        let pattern = [contour(&Path::new(false, nodes))];
        let options = MatchOptions { tolerance: CLOSE, flips: true, max_matches: MAX_EQUAL, ..MatchOptions::default() };
        let kind = self.kind;
        // Drawn like the selected one, and one of its nodes goes with that.
        let mut shared: Vec<Run> = Vec::new();
        let run_of = |m: &glyphcraft_pathops::matcher::Match| {
            let run = m.runs.first()?;
            let mirrored = m.transform.determinant() < 0.0;
            let len = *lengths.get(run.contour)?;
            let found = Run { shape: *paths.get(run.contour)?, first: run.start, count: run.len, leaves: own.leaves != mirrored };
            // The selected one is found too, and once more where it is equal to its own mirror image.
            let itself = (found.shape, found.first, found.count) == (short.shape, short.first, short.count);
            (!itself && !(mirrored && kind == Kind::Cap)).then(|| (found, found.meets(&own, len)))
        };
        let mut work = self.work;
        let found = match_outline_where(&pattern, &target, &options, &mut work, &mut |m| match run_of(m) {
            Some((run, true)) => {
                // It may be found mirrored as well.
                if !shared.iter().any(|other| (other.shape, other.first) == (run.shape, run.first)) {
                    shared.push(run);
                }
                false
            }
            Some((_, false)) => true,
            None => false,
        });
        self.work = work;
        if work == 0 {
            return Err(Stop::Spent);
        }
        for run in shared {
            self.leave(run, "it shares a node with the selected drawing".into());
        }
        'runs: for (run, _) in found.iter().filter_map(run_of) {
            for at in 0..self.parts.len() {
                self.pay(run.count)?;
                if let Err(why) = self.seat(at, &run) {
                    let title = self.parts.get(at).map_or_else(String::new, |p| p.title.clone());
                    self.leave(run, format!("{title}: {why}"));
                    let known = self.runs.len();
                    self.parts.iter_mut().for_each(|p| p.hosts.truncate(known));
                    continue 'runs;
                }
            }
            let run = if kind == Kind::Corner { self.take_divider(run) } else { run };
            self.runs.push(run);
        }
        Ok(())
    }

    fn leave(&mut self, run: Run, why: String) {
        self.not_linked.push((run, why));
    }

    /// How much room the level edge of run `k` has on layer `at` beyond the drawing, also where an equal drawing on that edge
    /// becomes a plain corner.
    fn room(&self, at: usize, k: usize) -> Option<f64> {
        let part = self.parts.get(at)?;
        let run = self.runs.get(k)?;
        let host = *part.hosts.get(k)?.first()?;
        let drawn = part.drawn.get(&run.shape)?;
        let next = drawn.next(run)?;
        let mut room = drawn.room(run, host, drawn.path.nodes.get(next)?.point())?;
        let len = drawn.path.nodes.len();
        for (other, hosts) in self.runs.iter().zip(&part.hosts) {
            if other.shape == run.shape && other.nodes(len).any(|n| n == next) {
                room = room.min(drawn.room(run, host, *hosts.first()?)?);
            }
        }
        Some(room)
    }

    /// Whether the shape gets a node ahead of its corner in every master, because the drawing ends before it in one.
    fn falls_short(&self) -> bool {
        let short = |part: &Part<'_>| {
            let run = self.runs.first()?;
            part.drawn.get(&run.shape)?.falls_short(run, *part.hosts.first()?.first()?)
        };
        self.kind == Kind::Corner && self.parts.iter().any(|part| short(part).unwrap_or(false))
    }

    /// Leaves out the equal corners whose level edge is too short for the end of the shape.
    fn drop_crowded(&mut self) {
        for k in (1..self.runs.len()).rev() {
            let tight = (0..self.parts.len()).find(|&at| self.room(at, k).is_none_or(|room| room < LEAST_ROOM));
            if let Some(part) = tight.and_then(|at| self.parts.get(at)) {
                let why = format!("{}: {TOO_SHORT}", part.title);
                let run = self.runs.remove(k);
                self.parts.iter_mut().filter(|p| k < p.hosts.len()).for_each(|p| {
                    p.hosts.remove(k);
                });
                self.leave(run, why);
            }
        }
    }

    /// Layer `at` with the glyph `name` of `font` on the plain nodes of the runs `picks`. `whole` says how those are placed,
    /// for the selected run and for the others; `made`: the shape was made by this command, as for a left foot.
    fn hang(&mut self, font: &Font, at: usize, name: &str, picks: &[usize], whole: (bool, bool), made: bool) -> Tried<Hung> {
        crate::work::check().map_err(Stop::Ended)?;
        let nodes = self.parts.get(at).map_or(0, |p| p.drawn.values().fold(p.layer.shapes.len(), |n, d| n.saturating_add(d.path.nodes.len())));
        self.pay(nodes.saturating_add(1))?;
        let part = self.parts.get(at).ok_or(Stop::Spent)?;
        let runs: Vec<Run> = picks.iter().filter_map(|k| self.runs.get(*k).copied()).collect();
        let hosts: Vec<Vec<Point>> = picks.iter().filter_map(|&k| part.hosts(k, if k == 0 { whole.0 } else { whole.1 })).collect();
        let (mut layer, nodes) = without(part.layer, &runs, &hosts).ok_or_else(|| part.unfit("two of the drawings share a node"))?;
        let mut report = RemapReport::default();
        if let Some(moved) = remap_layer(part.layer, &layer, &self.glyph.name, RemapMode::Edit, &mut report) {
            layer = moved;
        }
        let first = layer.info.hints.len();
        if first.saturating_add(runs.len()) > MAX_LAYER_HINTS {
            return Err(part.unfit("the layer has no room for more hints"));
        }
        let for_right = !made && self.kind == Kind::Corner && drawn_for_right(font, name, &layer.master);
        for (run, &node) in runs.iter().zip(&nodes) {
            let Some(Shape::Path(path)) = layer.shapes.get(run.shape) else { return Err(part.unfit("the drawing is on no path there")) };
            let node = file_index(path.closed, path.nodes.len(), node);
            let hint = match self.kind {
                Kind::Corner => {
                    let mut hint = CornerHint { alignment: alignment(run.leaves), ..CornerHint::new(name, run.shape, node) };
                    if mirrored(for_right, run.leaves).map_err(|why| part.unfit(why.reason()))? {
                        hint.scale.x = -1.0;
                    }
                    hint.to_hint()
                }
                Kind::Cap => CapHint::fitted(name, run.shape, node).to_hint(),
            };
            layer.info.hints.push(hint);
        }
        self.pay(attach::fitting_cost(font, &layer).saturating_mul(FIT_WORK))?;
        let part = self.parts.get(at).ok_or(Stop::Spent)?;
        let fit = attach::fit_layer(font, &layer).map_err(|e| part.unfit(e.to_string()))?;
        if let Some(f) = fit.iter().flat_map(|fit| &fit.failed).find(|f| f.hint >= first) {
            return Err(part.unfit(f.message.clone()));
        }
        let unchanged = resolved_shapes(&layer.shapes);
        let after = fit.as_ref().map_or(&*unchanged, |fit| &fit.shapes);
        if doubled(after) > doubled(&part.before) {
            return Err(part.unfit("the shape would end on the next node of the outline"));
        }
        let mut work = self.work;
        let compared = Compared::of(&part.before, after, &mut work);
        let off = compared.as_ref().and_then(|c| c.off(&mut work));
        let limit = CLOSE + MEASURED;
        let same = if off.is_some_and(|off| off <= limit) { compared.and_then(|c| c.same_curves(limit, &mut work)) } else { Some(true) };
        let out = match off.zip(same) {
            None if work == 0 => Err(Stop::Spent),
            None => Err(part.unfit(NO_NUMBER)),
            Some((off, _)) if off > limit => Err(part.unfit(format!("the outline would come out {off:.1} units different"))),
            Some((_, false)) => {
                Err(part.unfit("a curve would come out as one of another kind: most shapes with quadratic curves cannot be mirrored"))
            }
            Some((off, true)) => Ok(Hung { layer, first, report, off }),
        };
        self.work = work;
        out
    }

    /// [`Making::hang`] with the first way to place the plain nodes that works out; the reason is that of the first.
    fn hang_some_way(&mut self, font: &Font, at: usize, name: &str, picks: &[usize], own: Option<bool>, made: bool) -> Tried<(Hung, bool)> {
        let ways = self.parts.get(at).map(|p| p.ways(picks, own.unwrap_or(true))).unwrap_or_default();
        let mut failed = None;
        for way in ways {
            match self.hang(font, at, name, picks, (own.unwrap_or(way), way), made) {
                Ok(hung) => return Ok((hung, own.unwrap_or(way))),
                Err(why @ Stop::Unfit { .. }) => failed = failed.or(Some(why)),
                Err(stop) => return Err(stop),
            }
        }
        Err(failed.unwrap_or(Stop::Spent))
    }

    /// The shape of the font that draws the selected run on every layer, the nearest one of several. Once the work is spent, the
    /// best one so far.
    fn known(&mut self) -> Tried<Option<Known>> {
        let prefix = prefix(self.kind);
        let mut best: Option<(f64, Known)> = None;
        let font = self.font;
        self.work = MAX_MAKE_WORK;
        'shapes: for glyph in font.glyphs.iter().filter(|g| g.name.starts_with(prefix) && g.name.len() > prefix.len()) {
            let mut off = 0.0f64;
            let mut whole = Vec::new();
            for at in 0..self.parts.len() {
                match self.hang_some_way(font, at, &glyph.name, &[0], None, false) {
                    Ok((hung, way)) => {
                        off = off.max(hung.off);
                        whole.push(way);
                    }
                    Err(Stop::Unfit { .. }) => continue 'shapes,
                    Err(Stop::Spent) => break 'shapes,
                    Err(ended) => return Err(ended),
                }
            }
            if best.as_ref().is_none_or(|(least, _)| off < *least) {
                best = Some((off, Known { name: glyph.name.clone(), whole }));
            }
        }
        Ok(best.map(|(_, known)| known))
    }

    /// The font with the selected run as the new glyph `name`, drawn in every master that takes part.
    fn made(&mut self, name: &str, data: &GlyphData) -> Result<Tried<Made>> {
        self.work = MAX_MAKE_WORK;
        let short = self.falls_short();
        if short {
            self.drop_crowded();
        }
        let mut font = self.font.clone();
        let index = insertion_index(&font, data, &Glyph::new(name));
        let width = |master: &str| self.glyph.layer(master).or_else(|| self.parts.first().map(|p| p.layer)).map_or(0.0, |l| l.width);
        let layers: Vec<Layer> = font.masters.iter().map(|m| Layer::new(m.id.as_str(), width(&m.id))).collect();
        font.add_glyph_at(index, name, Vec::new(), 0.0)?;
        {
            let mut glyph = font.glyph_mut(name)?;
            glyph.layers = layers;
            // Its name starts with an underscore (`components.underscoreNameNotExported`).
            glyph.export = false;
        }
        let mut whole = vec![true; self.parts.len()];
        let is_master = |making: &Self, at: usize| making.parts.get(at).is_some_and(|p| p.layer.is_master_layer());
        for at in (0..self.parts.len()).filter(|&at| is_master(self, at)).collect::<Vec<_>>() {
            let ways = self.parts.get(at).map(|p| p.ways(&[0], true)).unwrap_or_default();
            let mut failed = None;
            let mut done = false;
            for way in ways {
                let (path, anchors) = match self.drawing(at, short, way) {
                    Ok(drawing) => drawing,
                    Err(why) => {
                        failed = failed.or_else(|| self.parts.get(at).map(|p| p.unfit(why)));
                        continue;
                    }
                };
                let master = self.parts.get(at).map_or("", |p| p.layer.master.as_str());
                if let Some(layer) = font.glyph_mut(name)?.layer_mut(master) {
                    (layer.shapes, layer.anchors) = (vec![Shape::Path(path)], anchors);
                }
                match self.hang(&font, at, name, &[0], (way, way), true) {
                    Ok(_) => {
                        done = true;
                        if let Some(slot) = whole.get_mut(at) {
                            *slot = way;
                        }
                        break;
                    }
                    Err(why @ Stop::Unfit { .. }) => failed = failed.or(Some(why)),
                    Err(stop) => return Ok(Err(stop)),
                }
            }
            if !done {
                return Ok(Err(failed.unwrap_or(Stop::Spent)));
            }
        }
        for at in (0..self.parts.len()).filter(|&at| !is_master(self, at)).collect::<Vec<_>>() {
            match self.hang_some_way(&font, at, name, &[0], None, true) {
                Ok((_, way)) => {
                    if let Some(slot) = whole.get_mut(at) {
                        *slot = way;
                    }
                }
                Err(why) => return Ok(Err(why)),
            }
        }
        Ok(Ok(Made { font, whole }))
    }

    /// The selected run of layer `at` as the drawing of the shape in the master of that layer.
    fn drawing(&self, at: usize, short: bool, whole: bool) -> std::result::Result<(Path, Vec<Anchor>), &'static str> {
        let (Some(part), Some(run)) = (self.parts.get(at), self.runs.first()) else { return Err(NO_NUMBER) };
        let mut least = None;
        if short {
            let beside = (0..self.parts.len()).filter(|&i| self.parts.get(i).is_some_and(|p| p.layer.master == part.layer.master));
            for (at, k) in beside.flat_map(|at| (0..self.runs.len()).map(move |k| (at, k))) {
                least = Some(least.unwrap_or(f64::INFINITY).min(self.room(at, k).ok_or(NO_NUMBER)?));
            }
        }
        if least.is_some_and(|room| room <= 0.0) {
            return Err(TOO_SHORT);
        }
        let hosts = part.hosts(0, whole).ok_or(NO_NUMBER)?;
        part.drawn.get(&run.shape).and_then(|drawn| drawn.stored(run, self.kind, &hosts, least.map(ahead))).ok_or(NO_NUMBER)
    }

    /// Every layer with the shape on the runs `picks`.
    fn everywhere(&mut self, font: &Font, name: &str, picks: &[usize], whole: &[bool], made: bool) -> Tried<Vec<Hung>> {
        (0..self.parts.len()).map(|at| Ok(self.hang_some_way(font, at, name, picks, whole.get(at).copied(), made)?.0)).collect()
    }

    /// Every layer with the shape on the selected run and on all equal ones that keep their look, and how many those are. Once
    /// the work is spent, the rest stays as it is.
    fn linked(&mut self, font: &Font, name: &str, whole: &[bool], made: bool) -> Tried<(Vec<Hung>, usize)> {
        let all: Vec<usize> = (0..self.runs.len()).collect();
        self.work = MAX_MAKE_WORK;
        match self.everywhere(font, name, &all, whole, made) {
            Ok(done) => return Ok((done, all.len() - 1)),
            Err(Stop::Unfit { .. } | Stop::Spent) if all.len() > 1 => {}
            Err(stop) => return Err(stop),
        }
        self.work = MAX_MAKE_WORK;
        let mut picks = vec![0];
        let mut done = self.everywhere(font, name, &picks, whole, made)?;
        let mut spent = false;
        for k in all.into_iter().skip(1) {
            let tried = if spent {
                Err(Stop::Spent)
            } else {
                picks.push(k);
                self.everywhere(font, name, &picks, whole, made)
            };
            let why = match tried {
                Ok(more) => {
                    done = more;
                    continue;
                }
                Err(Stop::Unfit { layer, why }) => named(&layer, why),
                Err(Stop::Spent) => TOO_MANY.to_string(),
                Err(ended) => return Err(ended),
            };
            if !spent {
                picks.pop();
            }
            spent = self.work == 0;
            if let Some(&run) = self.runs.get(k) {
                self.leave(run, why);
            }
        }
        Ok((done, picks.len() - 1))
    }
}

/// Whether the path `shape` of a layer runs clockwise where it is filled, or the other way where it is a hole, also one in a
/// component. An outward corner of such a path would be stored as an inward one is, and its shape would fit inward corners
/// only. False when a component cannot be drawn, since the path may be a hole in it, and when the components draw more
/// than [`MAX_OUTLINE_ELEMENTS`]. `None` when `work` is spent.
fn runs_wrong(font: &Font, layer: &Layer, shape: usize, work: &mut usize) -> Option<bool> {
    let (mut shapes, mut contours): (Vec<usize>, Vec<Contour>) = (Vec::new(), Vec::new());
    let mut room = MAX_OUTLINE_ELEMENTS;
    for (i, s) in layer.shapes.iter().enumerate() {
        let drawn = match s {
            Shape::Path(p) => {
                spend(work, p.nodes.len().saturating_add(1)).then_some(())?;
                vec![contour(p)]
            }
            Shape::Component(c) => {
                let (outline, cost) = font.component_outline_counted(c, &layer.master);
                spend(work, cost.saturating_add(1)).then_some(())?;
                let Ok(outline) = outline else { return Some(false) };
                let Some(left) = room.checked_sub(outline.elements().len()) else { return Some(false) };
                room = left;
                contours_from_bez(&outline)
            }
            Shape::Image(_) | Shape::Raw(_) => continue,
        };
        shapes.resize(shapes.len().saturating_add(drawn.len()), i);
        contours.extend(drawn);
    }
    let turn = |contour: &Contour| -> f64 {
        let points = contour.nodes.iter().map(|n| n.point.to_vec2());
        points.clone().zip(points.cycle().skip(1)).map(|(a, b)| a.cross(b)).sum()
    };
    let turned = || {
        let at = shapes.iter().position(|i| *i == shape)?;
        let right = correct_direction(&contours).ok()?;
        let after = right.contours.get(right.order.iter().position(|from| *from == at)?)?;
        Some(turn(contours.get(at)?) * turn(after) < 0.0)
    };
    Some(turned().unwrap_or(false))
}

/// How many lines have no length.
fn doubled(shapes: &[Shape]) -> usize {
    let paths = shapes.iter().filter_map(|s| if let Shape::Path(p) = s { Some(p) } else { None });
    paths.flat_map(|p| p.segments()).filter(|s| matches!(s.pieces.as_slice(), [Piece::Line(line)] if line.p0 == line.p1)).count()
}

fn prefix(kind: Kind) -> &'static str {
    match kind {
        Kind::Corner => CORNER_PREFIX,
        Kind::Cap => CAP_PREFIX,
    }
}

/// The name for the shape made in `glyph`: the prefix and the glyph's name, with `.001`, `.002`… while that is taken.
fn free_name(font: &Font, kind: Kind, glyph: &str) -> Option<String> {
    let base = format!("{}{glyph}", prefix(kind));
    std::iter::once(base.clone())
        .chain((1..=MAX_GLYPHS).map(|n| format!("{base}.{n:03}")))
        .find(|name| font.glyph(name).is_none())
        .filter(|name| name.len() <= MAX_NAME_LEN)
}

/// The name a caller gives the new shape.
fn wanted_name(p: &Params, font: &Font, kind: Kind) -> Result<Option<String>> {
    let Some(name) = p.opt_str("name")? else { return Ok(None) };
    let prefix = prefix(kind);
    if name.len() <= prefix.len() || !name.starts_with(prefix) {
        return Err(p.bad(format!("`name`: `{name}` has to start with {prefix} and go on after it")));
    }
    if name.len() > MAX_NAME_LEN {
        return Err(p.bad(format!("`name` is longer than {MAX_NAME_LEN} bytes")));
    }
    if font.glyph(name).is_some() {
        return Err(p.bad(format!("`name`: there is already a glyph `{name}`")));
    }
    Ok(Some(name.to_string()))
}

fn corner_from_selection(s: &mut Session, v: &Value) -> Result<Value> {
    make(s, &Params::new("cornerComponent.fromSelection", v)?, Kind::Corner, "Make Corner Component")
}

/// What the drawing on `points` of `layer` can be made: the shape its nodes make, or a component of whole paths, by their
/// shape indices. The error is the reason why it is neither.
pub fn drawn_as(layer: &Layer, points: &BTreeSet<(usize, usize)>, shapes: &BTreeSet<usize>) -> std::result::Result<Drawing, &'static str> {
    let mut picked: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
    for &(shape, node) in points {
        picked.entry(shape).or_default().insert(node);
    }
    let whole = |(shape, nodes): (&usize, &BTreeSet<usize>)| match layer.shapes.get(*shape) {
        // A path of handles alone, as TrueType has them, is whole with all of them.
        Some(Shape::Path(path)) => {
            let handles = !path.nodes.iter().any(|n| n.on_curve());
            path.nodes.iter().enumerate().all(|(i, n)| nodes.contains(&i) || !(handles || n.on_curve()))
        }
        _ => false,
    };
    if picked.iter().all(whole) {
        let all: BTreeSet<usize> = picked.into_keys().chain(shapes.iter().copied()).collect();
        return if all.is_empty() { Err("select a drawing first") } else { Ok(Drawing::Component(all)) };
    }
    let mut paths = picked.into_iter();
    let (Some((shape, nodes)), None, true) = (paths.next(), paths.next(), shapes.is_empty()) else {
        return Err("select nodes of one path, or whole paths");
    };
    let Some(Shape::Path(path)) = layer.shapes.get(shape) else { return Err("select nodes of one path, or whole paths") };
    let run = Run::of(path, shape, &nodes)?;
    Ok(match Drawn::of(path).kind(&run)? {
        Kind::Corner => Drawing::Corner,
        Kind::Cap => Drawing::Cap,
    })
}

/// See [`drawn_as`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Drawing {
    Corner,
    Cap,
    Component(BTreeSet<usize>),
}

impl Drawing {
    /// The command that makes it.
    pub fn command(&self) -> &'static str {
        match self {
            Drawing::Corner => "cornerComponent.fromSelection",
            Drawing::Cap => "capComponent.fromSelection",
            Drawing::Component(_) => "glyph.componentFromSelection",
        }
    }
}

fn shape_from_selection(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new(ASK, v)?;
    let mut t = Targets::parse(&p)?;
    let data = s.glyph_data()?;
    let font = s.font()?;
    let r = t.resolve(font)?;
    if t.side != LayerSide::Foreground {
        return Err(p.bad("works on the foreground of a layer"));
    }
    if !(t.segments.is_empty() && t.anchors.is_empty() && t.guides.is_empty() && t.annotations.is_empty()) {
        return Err(p.bad("takes `points` and `shapes` only"));
    }
    let drawing = drawn_as(r.layer, &t.points.iter().copied().collect(), &t.shapes.iter().copied().collect()).map_err(|why| p.bad(why))?;
    t.layer = Some(r.layer.id.clone());
    let component = |t: &Targets| {
        let params = t.to_json();
        let mut told = super::make_component::trial(font, &data, t, &params)?;
        if let Some(o) = told.as_object_mut() {
            o.extend([("command".into(), json!("glyph.componentFromSelection")), ("params".into(), params), ("kind".into(), json!("component"))]);
        }
        Ok::<Value, crate::EngineError>(told)
    };
    if let Drawing::Component(shapes) = &drawing {
        t.points = Vec::new();
        t.shapes = shapes.iter().copied().collect();
        return component(&t);
    }
    let shape = |kind: Kind| {
        let (drawing, word) = match kind {
            Kind::Corner => (Drawing::Corner, "corner"),
            Kind::Cap => (Drawing::Cap, "cap"),
        };
        let made = plan(&p, &t, font, &data, kind)?;
        Ok::<Value, crate::EngineError>(json!({
            "command": drawing.command(), "params": t.to_json(), "kind": word, "name": made.name, "created": made.made.is_some(),
            "linked": made.linked, "notLinked": made.not_linked, "skipped": made.skipped,
        }))
    };
    // Nodes of one path: a component cut off by a straight line, or the shape that the fitting hangs on the outline.
    let made = [("component", component(&t)), ("cap", shape(Kind::Cap)), ("corner", shape(Kind::Corner))];
    let own = if drawing == Drawing::Cap { 1 } else { 2 };
    let first = made.iter().enumerate().filter(|(_, (_, made))| made.is_ok()).map(|(i, _)| i).min_by_key(|&i| (i != 0, i != own));
    let choices: Vec<Value> = made
        .iter()
        .map(|(word, made)| match made {
            Ok(told) => told.clone(),
            Err(crate::EngineError::BadParams { message, .. }) => json!({"kind": word, "why": message}),
            Err(e) => json!({"kind": word, "why": e.to_string()}),
        })
        .collect();
    // What the drawing is, as the nodes show it, stays the answer; the choice is in `choices`.
    let shown = made.iter().enumerate().find(|(i, (_, made))| *i == own && made.is_ok()).map(|(i, _)| i).or(first);
    let Some(mut answer) = shown.and_then(|i| choices.get(i).cloned()) else {
        let [_, cap, corner] = made;
        return if drawing == Drawing::Cap { cap.1 } else { corner.1 };
    };
    if let Some(o) = answer.as_object_mut() {
        o.insert("choices".into(), Value::Array(choices));
    }
    Ok(answer)
}

fn cap_from_selection(s: &mut Session, v: &Value) -> Result<Value> {
    make(s, &Params::new("capComponent.fromSelection", v)?, Kind::Cap, "Make Cap Component")
}

/// Refuses targets that are no nodes of the foreground. They are looked at before they are resolved, so that the reason names
/// the list and not what it points at.
fn only_nodes(p: &Params, t: &Targets) -> Result<()> {
    let others = !(t.segments.is_empty() && t.shapes.is_empty() && t.anchors.is_empty() && t.guides.is_empty() && t.annotations.is_empty());
    if t.side != LayerSide::Foreground || others {
        return Err(p.bad("takes nodes of the foreground as `points` and no other target list"));
    }
    Ok(())
}

/// The run of nodes that `t` names on the edited layer.
fn selected(p: &Params, t: &Targets, layer: &Layer) -> Result<Run> {
    let Some(&(shape, _)) = t.points.first() else { return Err(p.bad("give the nodes of the drawing as `points`")) };
    if t.points.iter().any(|(other, _)| *other != shape) {
        return Err(p.bad("the nodes have to be on one path"));
    }
    let Some(Shape::Path(path)) = layer.shapes.get(shape) else { return Err(p.bad(format!("shape {shape} is not a path"))) };
    let chosen: BTreeSet<usize> = t.points.iter().map(|(_, node)| *node).collect();
    Run::of(path, shape, &chosen).map_err(|why| p.bad(why))
}

/// What a command makes of a drawing, before it is in the font.
struct Plan {
    glyph: String,
    layer: String,
    name: String,
    /// The font with the new shape; `None` when the font has one that draws the same.
    made: Option<Font>,
    done: Vec<Hung>,
    linked: usize,
    not_linked: Vec<Value>,
    skipped: Vec<Value>,
}

fn plan(p: &Params, t: &Targets, font: &Font, data: &GlyphData, kind: Kind) -> Result<Plan> {
    only_nodes(p, t)?;
    let wanted = wanted_name(p, font, kind)?;
    let r = t.resolve(font)?;
    crate::check_unlocked(r.glyph)?;
    let (glyph, own) = (r.glyph, r.layer);
    if !own.is_master_layer() {
        return Err(p.bad(format!("layer `{}` is not a master layer", own.id)));
    }
    // The fitting reads a shape as it is drawn: what hangs on it does not show.
    if [CORNER_PREFIX, CAP_PREFIX, attach::SEGMENT_PREFIX, attach::BRUSH_PREFIX].iter().any(|prefix| glyph.name.starts_with(prefix)) {
        return Err(p.bad(format!("`{}` is a shape itself and can hold none", glyph.name)));
    }
    let run = selected(p, t, own)?;
    let (layers, skipped) = taking_part(font, glyph, own);
    // Such a layer blends with the others and would no longer: the shape changes where their paths begin and can add a node.
    if let Some(turned) = skipped.iter().find(|s| s.get("why").and_then(Value::as_str) == Some(Differs::Start.word())) {
        return Err(p.bad(turned.get("reason").and_then(Value::as_str).unwrap_or_default()));
    }
    let stopped = |stop: Stop| match stop {
        Stop::Spent => p.bad(TOO_MANY),
        Stop::Unfit { layer, why } => p.bad(named(&layer, why)),
        Stop::Ended(e) => e,
    };
    let mut making = Making::of(font, glyph, kind, &layers, run).map_err(stopped)?;
    let known = if wanted.is_none() { making.known().map_err(stopped)? } else { None };
    let (name, made, done, linked) = match known {
        Some(Known { name, whole }) => {
            let (done, linked) = making.linked(font, &name, &whole, false).map_err(stopped)?;
            (name, None, done, linked)
        }
        None => {
            let name = wanted
                .or_else(|| free_name(font, kind, &glyph.name))
                .ok_or_else(|| p.bad("no name of the right length is free for the shape: give `name`"))?;
            let made = making.made(&name, data)?.map_err(stopped)?;
            let (done, linked) = making.linked(&made.font, &name, &made.whole, true).map_err(stopped)?;
            (name, Some(made.font), done, linked)
        }
    };
    let not_linked = making
        .not_linked
        .iter()
        .map(|(run, why)| {
            let len = making
                .parts
                .first()
                .and_then(|p| p.layer.shapes.get(run.shape))
                .map_or(0, |s| if let Shape::Path(p) = s { p.nodes.len() } else { 0 });
            json!({"nodes": [[run.shape, run.first], [run.shape, run.last(len)]], "reason": why})
        })
        .collect();
    Ok(Plan { glyph: glyph.name.clone(), layer: own.id.clone(), name, made, done, linked, not_linked, skipped })
}

fn make(s: &mut Session, p: &Params, kind: Kind, label: &str) -> Result<Value> {
    let mut t = Targets::parse(p)?;
    let data = s.glyph_data()?;
    let Plan { glyph, layer: own, name, made, done, linked, not_linked, skipped } = plan(p, &t, s.font()?, &data, kind)?;
    let created = made.is_some();
    let list = match kind {
        Kind::Corner => "corners",
        Kind::Cap => "caps",
    };
    let hints: Vec<usize> = done.first().map(|hung| (hung.first..hung.layer.info.hints.len()).collect()).unwrap_or_default();
    let ids: Vec<String> = done.iter().map(|hung| hung.layer.id.clone()).collect();
    s.edit_told(label, |font, told| {
        if let Some(shape) = made.as_ref().and_then(|made| Some((made.glyphs.iter().position(|g| g.name == name)?, made.glyph(&name)?))) {
            font.add_glyph_at(shape.0, &name, Vec::new(), 0.0)?;
            *font.glyph_mut(&name)? = Glyph::clone(shape.1);
        }
        let mut target = font.glyph_mut(&glyph)?;
        for hung in done {
            told.hints_kept(&glyph, &hung.layer.id, hung.report);
            if let Some(slot) = target.layers.iter_mut().find(|l| l.id == hung.layer.id) {
                *slot = hung.layer;
            }
        }
        Ok(())
    })?;
    t.layer = Some(own.clone());
    t.points = Vec::new();
    // The part that took the place of the drawing, not the equal ones: what comes next is about this one.
    let mut selection = t.to_json();
    if let Some(o) = selection.as_object_mut() {
        o.insert(list.into(), json!(hints.first().into_iter().collect::<Vec<_>>()));
    }
    Ok(json!({
        "name": name, "created": created, "glyph": glyph, "layer": own, list: hints, "linked": linked, "notLinked": not_linked,
        "layers": ids, "skipped": skipped, "selection": selection,
    }))
}
