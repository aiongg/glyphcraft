//! Where a shared shape, a corner component or a cap, fits in many glyphs: the ends of the stems at one height
//! (`glyph.shapePlaces`). `glyph.addShape` ([`super::add_shape`]) works through the same [`Planner`], so it does what the
//! query lists.
//!
//! - The ends are looked for on every master that takes part, at that master's own height
//!   ([`glyphcraft_pathops::stem_ends`]). A place counts when one master has it, so a stem that stands a little off the line
//!   in another one is not lost. Its nodes must make a corner in all of them, else there is no place, and the reply names
//!   the layer that lacks it.
//! - What is drawn at a corner counts as one drawing where it has the same nodes in every layer ([`Spot::unlike`]).
//! - The layers that take part are the first master that is drawn and the layers that blend with it and are built the same.
//!   The others are listed in `skipped`.
//! - A corner shape is drawn for the left foot of a stem. The right foot and the left head are its mirror image, and the
//!   shape is mirrored there. The alignment goes by the corner alone: the shape turns with the level edge, so a serif stands
//!   flat under a leaning stem.
//! - Components are ink: a stem that a component's arm joins has no free corner there. Only the glyph's own nodes take a shape,
//!   and each corner is tested for ink on every layer that takes part.
//! - A place is free when the shape was hung and fitted there on every layer. The command leaves the hints of the same
//!   try ([`Planner::hung`]).
//! - A shape drawn for the right foot goes only where it need not be mirrored ([`mirrored`]).
//! - On a path that runs clockwise around the ink no scale puts a shape right: such a corner is no place.

use std::cell::LazyCell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_geom::{Point, Vec2};
use glyphcraft_interp::labels::layer_title;
use glyphcraft_model::attach::{self, Attachment, CapHint};
use glyphcraft_model::corner::{self, CornerAlignment, CornerHint, CornerTarget};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::shown_metrics::{SHOULDER_HEIGHT, shown_metrics};
use glyphcraft_model::{Font, Glyph, Hint, Layer, MAX_LAYER_HINTS, Master, Shape, glyph_props, metric};
use glyphcraft_pathops::stem_ends::{EndCorner, EndOptions, Fill, NoEnd, Seat, begins_on_stem, seat, stem_ends};
use glyphcraft_pathops::{Contour, PathOpError};
use serde_json::{Value, json};

use super::corner::{CORNER_PREFIX, file_index};
use super::detect::contour;
use super::drawn_shape::Run;
use super::every_master::blends_with;
use super::node::differs;
use super::stem_filters::with_parts;
use super::*;
use crate::params::Params;

/// Work units one run may spend; past it the query stops and says so, and the command refuses. The command fits what it hangs
/// once more, which is not counted: the search has paid for the same fit.
pub const MAX_PLACES_WORK: usize = 4_000_000_000;
/// Work units one glyph may take. One that needs more is listed as too complex, and the others are looked at all the same.
/// A component is paid for once it is drawn, so that a single one can take more than this.
pub const MAX_GLYPH_WORK: usize = 40_000_000;
/// How far from its line, or from the zone between the line and its overshoot, a stem may end, as a share of the em.
pub const HEIGHT_TOLERANCE: f64 = 0.01;
/// What the fitting takes for each unit of [`attach::fitting_cost`], in work units.
pub(super) const FIT_WORK: usize = 20;
/// How much shorter than the shape a side of the stem may be, in font units.
const SHORT_SLACK: f64 = 1.0;

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        query "glyph.shapePlaces",
        "Find Places for Shape",
        [],
        None,
        "{shape: name, height: \"baseline\" | \"xHeight\" | \"capHeight\" | \"ascender\" | \"descender\", side?: \"left\" | \"right\" | \"both\" (default both; corner shapes only), glyphs?: [names] (default: every glyph that has paths of its own and whose name does not start with _), layer?: master id (default: every master), source?: name} finds where the corner glyph (_corner.) or cap glyph (_cap.) `shape` fits: the ends of straight stems at that height, in every master, with the nodes at their corners. Baseline and descender mean the lower ends of stems, the others the upper ones; an end counts within 1 percent of the em around the line and its overshoot. A corner shape goes onto one corner, a cap onto both corners of an end with nothing beside it. `group` says what `glyph.addShape` makes of the glyph: included (a place is free or has the shape, and the glyph is a letter, or of the category and case of `source` when that is given), otherGlyphs (the same in a glyph of another kind), otherShape (another shape sits at each place), ownDrawing (a serif or a cut corner is drawn at each place) or notPossible, with `why` and `reason`. `state` of a place: free, has, otherShape, ownDrawing or no. A place counts when one master has it, and is `no` when its nodes make no corner in another one, which `layer` then names. `mirrored`: a corner shape is mirrored there. `add` counts the places that are free. `skipped`: layers that are left alone, being built differently from the glyph's first drawn master (`why`: empty, start, shapes) or an alternate for a part of the range (`why`: alternate). `why` is unfitted where the shape cannot be fitted, or would push out another one that hangs on the layer; `detail` says more. `drawings` gives the first and the last node of what is drawn at each corner of an ownDrawing place, in the direction of the path; `unlike` is there too where a layer has the drawing begin at another node, and names that layer: such a drawing cannot give way. A run past the work limit ends early: `stopped` is the glyph it stopped at → {shape, height, glyphs: [{glyph, group, why?, reason?, add: count, places: [{nodes: [[shape, node]], side: \"left\" | \"right\" | \"both\", mirrored: bool, state, why?, reason?, detail?, layer?, drawings?: [{first: [shape, node], last: [shape, node]}], unlike?: layer id, width: number, layers: [{layer, at: [[x, y]]}]}], skipped: [{layer, why, reason}]}], stopped: name | null}",
        has_doc,
        shape_places
    )]
}

// ── What is looked for ──────────────────────────────────────────────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Corner,
    Cap,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Height {
    Baseline,
    X,
    Cap,
    Ascender,
    Descender,
}

impl Height {
    fn head(self) -> bool {
        !matches!(self, Height::Baseline | Height::Descender)
    }

    /// The kinds of metric lines it stands for.
    fn lines(self) -> &'static [&'static str] {
        match self {
            Height::Baseline => &[metric::BASELINE],
            Height::X => &[metric::X_HEIGHT, SHOULDER_HEIGHT],
            Height::Cap => &[metric::CAP_HEIGHT],
            Height::Ascender => &[metric::ASCENDER],
            Height::Descender => &[metric::DESCENDER],
        }
    }
}

/// The parameters the query and the command share.
pub(super) struct Wanted<'a> {
    pub shape: &'a str,
    pub kind: Kind,
    height: Height,
    left: bool,
    right: bool,
    /// The one master that takes part; else all of them.
    layer: Option<&'a str>,
    source: Option<&'a str>,
}

impl<'a> Wanted<'a> {
    pub fn parse(p: &Params<'a>, font: &Font) -> Result<Wanted<'a>> {
        let shape = p.str("shape")?;
        let kind = if attach::is_cap_name(shape) {
            Kind::Cap
        } else if shape.len() > CORNER_PREFIX.len() && shape.starts_with(CORNER_PREFIX) {
            Kind::Corner
        } else {
            return Err(p.bad(format!("`shape`: `{shape}` is neither a corner glyph ({CORNER_PREFIX}) nor a cap glyph ({})", attach::CAP_PREFIX)));
        };
        if font.glyph(shape).is_none() {
            return Err(p.bad(format!("`shape`: there is no glyph `{shape}`")));
        }
        let height = match p.str("height")? {
            "baseline" => Height::Baseline,
            "xHeight" => Height::X,
            "capHeight" => Height::Cap,
            "ascender" => Height::Ascender,
            "descender" => Height::Descender,
            other => return Err(p.bad(format!("`height` must be baseline, xHeight, capHeight, ascender or descender, got \"{other}\""))),
        };
        let (left, right) = match p.opt_str("side")? {
            Some("left" | "right") if kind == Kind::Cap => return Err(p.bad("`side`: a cap takes both corners of a stem end")),
            None | Some("both") => (true, true),
            Some("left") => (true, false),
            Some("right") => (false, true),
            Some(other) => return Err(p.bad(format!("`side` must be left, right or both, got \"{other}\""))),
        };
        let layer = p.opt_str("layer")?;
        if let Some(id) = layer.filter(|id| !font.masters.iter().any(|m| m.id == **id)) {
            return Err(p.bad(format!("`layer`: there is no master `{id}`")));
        }
        let source = p.opt_str("source")?;
        if let Some(name) = source.filter(|name| font.glyph(name).is_none()) {
            return Err(p.bad(format!("`source`: there is no glyph `{name}`")));
        }
        Ok(Wanted { shape, kind, height, left, right, layer, source })
    }
}

// ── What is found ───────────────────────────────────────────────────────────────────────────────

/// Why a glyph or a place takes no shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Why {
    /// Nothing of its own is drawn.
    Empty,
    /// It is made of other glyphs.
    Parts,
    /// It is the shape.
    Itself,
    NoHeight,
    End(NoEnd),
    /// It has open paths only.
    Open,
    TooComplex,
    /// Its drawing cannot be read.
    Damaged,
    /// The stem has an end, but no corner on the side asked for; for a cap, a crossbar begins there.
    Side,
    /// A node lies between the two corners a cap needs.
    Between,
    /// Those two are on different paths.
    TwoPaths,
    Short,
    NoShape,
    /// The shape is drawn for the right foot, and the corner is the mirror image of one.
    RightOnly,
    Unfitted,
    Full,
    /// A drawing cannot give way: another layer would no longer match this one.
    Unmatched,
    /// Or it has other nodes on one of the layers.
    Unlike,
    /// Or the side of the stem is a curve there.
    Bent,
    /// Or one of its nodes is locked.
    LockedNode,
    LockedPath,
    LockedGlyph,
}

impl Why {
    pub fn word(self) -> &'static str {
        match self {
            Why::Empty => "empty",
            Why::Damaged => "damaged",
            Why::Open => "open",
            Why::Parts | Why::End(NoEnd::Part) => "parts",
            Why::Itself => "itself",
            Why::NoHeight => "noHeight",
            Why::TooComplex => "tooComplex",
            Why::End(NoEnd::Nothing) => "nothing",
            Why::End(NoEnd::NoStem) => "noStem",
            Why::End(NoEnd::Round) => "round",
            Why::End(NoEnd::Slanted) => "slanted",
            Why::End(NoEnd::Joined) => "joined",
            Why::End(NoEnd::Overlap) => "overlap",
            Why::End(NoEnd::Direction) => "direction",
            Why::Side => "side",
            Why::Between => "between",
            Why::TwoPaths => "twoPaths",
            Why::Short => "short",
            Why::NoShape => "noShape",
            Why::RightOnly => "rightOnly",
            Why::Unfitted => "unfitted",
            Why::Full => "full",
            Why::Unmatched => "unmatched",
            Why::Unlike => "unlike",
            Why::Bent => "bent",
            Why::LockedNode => "lockedNode",
            Why::LockedPath => "lockedPath",
            Why::LockedGlyph => "locked",
        }
    }

    pub fn reason(self) -> &'static str {
        match self {
            Why::Empty => "Nothing is drawn in it",
            Why::Damaged => "The drawing cannot be read",
            Why::Open => "Its paths are open",
            Why::Parts | Why::End(NoEnd::Part) => "It follows its parts",
            Why::Itself => "It is the shape itself",
            Why::NoHeight => "The font has no line of this height",
            Why::TooComplex => "The drawing has too many points to search",
            Why::End(NoEnd::Nothing) => "Nothing ends at this height",
            Why::End(NoEnd::NoStem) => "No straight stem ends there",
            Why::End(NoEnd::Round) => "The end is round",
            Why::End(NoEnd::Slanted) => "The end is cut at an angle",
            Why::End(NoEnd::Joined) => "The stem joins another stroke there",
            Why::End(NoEnd::Overlap) => "The corner has no point of its own: two paths cross there",
            Why::End(NoEnd::Direction) => "The path runs in the wrong direction",
            Why::Side => "The stem goes on into a crossbar on that side",
            Why::Between => "A point lies between the two corners",
            Why::TwoPaths => "The two corners are on different paths",
            Why::Short => "The stem end is too short for the shape",
            Why::NoShape => "The shape is not drawn in this master",
            Why::RightOnly => "The shape is drawn for the other side and cannot be mirrored",
            Why::Unfitted => "The shape cannot be fitted there",
            Why::Full => "The layer has no room for more hints",
            Why::Unmatched => "What is drawn there stays, or another layer would no longer match this one",
            Why::Unlike => "What is drawn there stays: it does not begin at the same point in every layer",
            Why::Bent => "What is drawn there stays: the side of the stem is not straight",
            Why::LockedNode => "What is drawn there stays: one of its points is locked",
            Why::LockedPath => "The path is locked",
            Why::LockedGlyph => "The glyph is locked",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum State {
    Free,
    /// The shape is there in every layer that takes part.
    Has,
    OtherShape,
    OwnDrawing,
    /// With the id of the layer that is the cause, where it is one.
    No(Why, Option<String>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Group {
    Included,
    OtherGlyphs,
    OtherShape,
    OwnDrawing,
    NotPossible(Why),
}

impl Group {
    fn word(self) -> &'static str {
        match self {
            Group::Included => "included",
            Group::OtherGlyphs => "otherGlyphs",
            Group::OtherShape => "otherShape",
            Group::OwnDrawing => "ownDrawing",
            Group::NotPossible(_) => "notPossible",
        }
    }
}

/// One place for the shape: a corner, or both corners of an end for a cap.
pub(super) struct Place {
    /// The path, by its shape index.
    pub path: usize,
    /// How many nodes the path has.
    pub len: usize,
    /// The nodes in the model's order; for a cap the first one in path order comes first.
    pub nodes: Vec<usize>,
    /// The nodes of the drawing at each of them, from the one side of the corner to the other; `None` at a plain corner.
    pub drawn: Vec<Option<Run>>,
    /// The layer on which the drawing has other nodes ([`Spot::unlike`]).
    pub unlike: Option<String>,
    side: &'static str,
    /// The level edge begins at the node of the corner.
    leaves: bool,
    pub mirrored: bool,
    pub state: State,
    /// What the fitting said, for a place that is [`Why::Unfitted`].
    pub detail: Option<String>,
    width: f64,
    /// Where the corners lie, in each layer that takes part.
    pub seats: Vec<(String, Vec<Point>)>,
    /// The other corner of the same stem end: its path and node.
    partner: Option<(usize, usize)>,
    /// The layers where the level edge has no room for a shape on this corner and one on the partner, and whether a corner
    /// shape sits on the partner there.
    crowded: Vec<(String, bool)>,
}

/// What a glyph has for the shape.
pub(super) struct Found {
    pub group: Group,
    pub places: Vec<Place>,
    /// The ids of the layers that take part.
    pub layers: Vec<String>,
    pub skipped: Vec<Value>,
}

impl Found {
    fn none(why: Why) -> Found {
        Found { group: Group::NotPossible(why), places: Vec::new(), layers: Vec::new(), skipped: Vec::new() }
    }

    fn to_json(&self, glyph: &str) -> Value {
        let mut out = json!({
            "glyph": glyph,
            "group": self.group.word(),
            "add": self.places.iter().filter(|p| p.state == State::Free).count(),
            "places": self.places.iter().map(Place::to_json).collect::<Vec<_>>(),
            "skipped": self.skipped,
        });
        if let (Group::NotPossible(why), Some(o)) = (self.group, out.as_object_mut()) {
            o.insert("why".into(), json!(why.word()));
            o.insert("reason".into(), json!(why.reason()));
        }
        out
    }
}

impl Place {
    fn to_json(&self) -> Value {
        let state = match &self.state {
            State::Free => "free",
            State::Has => "has",
            State::OtherShape => "otherShape",
            State::OwnDrawing => "ownDrawing",
            State::No(..) => "no",
        };
        let at = |points: &[Point]| points.iter().map(|p| json!([p.x, p.y])).collect::<Vec<_>>();
        let mut out = json!({
            "nodes": self.nodes.iter().map(|n| json!([self.path, n])).collect::<Vec<_>>(),
            "side": self.side,
            "mirrored": self.mirrored,
            "state": state,
            "width": self.width,
            "layers": self.seats.iter().map(|(id, points)| json!({"layer": id, "at": at(points)})).collect::<Vec<_>>(),
        });
        if let (State::OwnDrawing, Some(o)) = (&self.state, out.as_object_mut()) {
            let ends = |run: &Run| json!({"first": [run.shape, run.first], "last": [run.shape, run.last(self.len)]});
            o.insert("drawings".into(), json!(self.drawn.iter().flatten().map(ends).collect::<Vec<_>>()));
            if let Some(layer) = &self.unlike {
                o.insert("unlike".into(), json!(layer));
            }
        }
        if let (State::No(why, layer), Some(o)) = (&self.state, out.as_object_mut()) {
            o.insert("why".into(), json!(why.word()));
            o.insert("reason".into(), json!(why.reason()));
            if let Some(layer) = layer {
                o.insert("layer".into(), json!(layer));
            }
            if let Some(detail) = &self.detail {
                o.insert("detail".into(), json!(detail));
            }
        }
        out
    }

    /// Whether the command hangs the shape here.
    pub fn takes(&self, replace: bool) -> bool {
        self.state == State::Free || (replace && self.state == State::OtherShape)
    }

    /// The entry for a place of `glyph` that is left as it is; `None` where the shape hangs or is hung.
    pub fn left(&self, glyph: &str, replace: bool) -> Option<Value> {
        if self.takes(replace) || self.state == State::Has {
            return None;
        }
        let (why, reason) = match &self.state {
            State::OtherShape => ("otherShape", "Another shape sits there"),
            State::OwnDrawing if replace => ("ownDrawing", "It has a drawing of its own there, which cannot give way"),
            State::OwnDrawing => ("ownDrawing", "It has a drawing of its own there"),
            State::No(why, _) => (why.word(), why.reason()),
            State::Free | State::Has => return None,
        };
        let mut out = self.to_json();
        let o = out.as_object_mut()?;
        o.retain(|key, _| ["nodes", "side", "layer", "detail"].contains(&key.as_str()));
        o.insert("glyph".into(), json!(glyph));
        o.insert("why".into(), json!(why));
        o.insert("reason".into(), json!(reason));
        Some(out)
    }

    /// Puts the shape here among the hints of the layer of `master`, unless it is there. With `replace`, others give way.
    /// Returns the index of the new hint.
    fn hang(&self, planner: &Planner<'_>, master: &str, hints: &mut Vec<Hint>, replace: bool) -> Option<usize> {
        let held = Held::of(hints, self, planner.wanted.shape, planner.wanted.kind);
        if held.same || (!held.others.is_empty() && !replace) {
            return None;
        }
        let mut at = 0usize;
        hints.retain(|_| {
            at += 1;
            !held.others.contains(&(at - 1))
        });
        hints.push(self.hint(planner, master)?);
        hints.len().checked_sub(1)
    }

    fn hint(&self, planner: &Planner<'_>, master: &str) -> Option<Hint> {
        let node = file_index(true, self.len, *self.nodes.first()?);
        let used = planner.uses.get(master).copied();
        let name = planner.wanted.shape;
        Some(match planner.wanted.kind {
            Kind::Corner => {
                let scale = used.map_or(Vec2::new(1.0, 1.0), |u| u.scale);
                let for_right = planner.sizes.get(master).copied().flatten().is_some_and(|s| s.for_right);
                let scale = Vec2::new(if mirrored(for_right, self.leaves).ok()? { -scale.x } else { scale.x }, scale.y);
                // Never the source's: turned by both strokes or by none, the shape points elsewhere at other corners.
                CornerHint { scale, alignment: alignment(self.leaves), ..CornerHint::new(name, self.path, node) }.to_hint()
            }
            Kind::Cap => {
                let cap = CapHint::new(name, self.path, node);
                match used {
                    Some(u) => {
                        // Unaligned, a cap from a foot would stand upside down at a head.
                        let alignment = match u.alignment {
                            CornerAlignment::Unaligned | CornerAlignment::Unused => CornerAlignment::Both,
                            turned => turned,
                        };
                        CapHint { scale: u.scale, alignment, fit: u.fit, ..cap }.to_hint()
                    }
                    None => CapHint { alignment: CornerAlignment::Both, fit: true, ..cap }.to_hint(),
                }
            }
        })
    }
}

/// The layers of `glyph` that take a shape together with its layer `own`, which comes first: those that blend with it and are
/// built the same. The others are listed, each with the reason.
pub(super) fn taking_part<'g>(font: &Font, glyph: &'g Glyph, own: &'g Layer) -> (Vec<&'g Layer>, Vec<Value>) {
    let mut take = vec![own];
    let mut skipped = Vec::new();
    for layer in blends_with(glyph, own) {
        match differs(layer, own, true) {
            None => take.push(layer),
            Some(why) => {
                skipped.push(json!({"layer": layer.id, "why": why.word(), "reason": format!("{}: {}", layer_title(font, layer), why.reason())}));
            }
        }
    }
    for master in font.masters.iter().filter(|m| glyph.layer(&m.id).is_none()) {
        let reason = format!("{}: {}", font.master_label(master), "it is empty");
        skipped.push(json!({"layer": master.id, "why": "empty", "reason": reason}));
    }
    for layer in glyph.layers.iter().filter(|l| l.is_source_layer() && l.info.attrs.axis_rules != own.info.attrs.axis_rules) {
        let reason = format!("{}: it is an alternate for a part of the range", layer_title(font, layer));
        skipped.push(json!({"layer": layer.id, "why": "alternate", "reason": reason}));
    }
    (take, skipped)
}

/// The alignment of a shape at a corner whose level edge begins there (`leaves`) or ends there: it turns with that edge.
pub(super) fn alignment(leaves: bool) -> CornerAlignment {
    if leaves { CornerAlignment::Left } else { CornerAlignment::Right }
}

/// Whether a corner shape is mirrored at such a corner. One drawn for the right foot (`for_right`) stands only where it need
/// not be: the fitting, like that of the reference compilers, takes the start of a corner's path for its end on the stem, and
/// would cut the stem at the wrong place.
pub(super) fn mirrored(for_right: bool, leaves: bool) -> std::result::Result<bool, Why> {
    match (for_right, leaves) {
        (true, true) => Err(Why::RightOnly),
        (true, false) => Ok(false),
        (false, leaves) => Ok(!leaves),
    }
}

/// Whether the corner glyph `name` is drawn for the right foot of a stem: its path begins on the level edge and ends on the
/// stem. Where its ends stand equally high, the model's own rule for a path that faces right decides.
pub(super) fn drawn_for_right(font: &Font, name: &str, master: &str) -> bool {
    size_of(font, name, master).is_some_and(|s| s.for_right)
}

/// How a corner glyph is drawn in one master, about its origin.
#[derive(Clone, Copy)]
struct Size {
    /// How far it reaches along the stem and along the level edge.
    side: f64,
    edge: f64,
    for_right: bool,
}

fn size_of(font: &Font, name: &str, master: &str) -> Option<Size> {
    let layer = font.glyph(name)?.layer(master)?;
    let path = layer.shapes.iter().find_map(|s| if let Shape::Path(p) = s { Some(p) } else { None })?;
    let origin = layer.anchors.iter().find(|a| a.name == "origin").map_or(Point::ZERO, |a| Point::new(a.x, a.y));
    let (first, second, last) = (path.nodes.first()?, path.nodes.get(1)?, path.nodes.last()?);
    let (start, end) = (first.point() - origin, last.point() - origin);
    let (high, low) = (start.y.abs(), end.y.abs());
    let for_right = if high == low { second.x > first.x } else { high < low };
    let (stem, level) = if for_right { (end, start) } else { (start, end) };
    Some(Size { side: stem.y.abs(), edge: level.x.abs(), for_right })
}

/// How the source glyph uses the shape in one master.
#[derive(Clone, Copy)]
struct Use {
    /// Without the sign that mirrors it.
    scale: Vec2,
    alignment: CornerAlignment,
    fit: bool,
}

/// What hangs at a place on one layer.
struct Held {
    same: bool,
    /// The hints of other corners and caps there.
    others: Vec<usize>,
}

impl Held {
    fn of(hints: &[Hint], place: &Place, shape: &str, kind: Kind) -> Held {
        let index = |n: usize| file_index(true, place.len, n);
        let nodes: Vec<usize> = place.nodes.iter().copied().map(index).collect();
        let mut out = Held { same: false, others: Vec::new() };
        for (i, hint) in hints.iter().enumerate() {
            let (name, hits, whole) = if let Ok(Some(c)) = corner::corner_hint(hint) {
                let CornerTarget::Node { shape, node } = c.target else { continue };
                (c.name, shape == place.path && nodes.contains(&node), kind == Kind::Corner)
            } else if let Ok(Some(c)) = attach::cap_hint(hint) {
                let next = c.node.checked_add(1).and_then(|n| n.checked_rem(place.len));
                let hits = c.shape == place.path && (nodes.contains(&c.node) || next.is_some_and(|n| nodes.contains(&n)));
                (c.name, hits, kind == Kind::Cap && nodes.first() == Some(&c.node))
            } else {
                continue;
            };
            if hits && whole && name == shape {
                out.same = true;
            } else if hits {
                out.others.push(i);
            }
        }
        out
    }
}

/// A place whose hint cannot stay on a layer, and why.
type Fault = (usize, Why, Option<String>);

/// What [`Planner::failing`] finds on one layer.
#[derive(Default)]
struct Failing {
    /// The places that fail or push an old hint out by themselves.
    alone: Vec<Fault>,
    /// All of them, where the layer does not hold them together.
    together: Vec<Fault>,
}

impl Failing {
    /// The layer does not hold the new hints of `places`: a single one is to blame alone.
    fn all(&mut self, places: &[usize], why: Why, detail: Option<String>) {
        let list = if places.len() == 1 { &mut self.alone } else { &mut self.together };
        list.extend(places.iter().map(|&i| (i, why, detail.clone())));
    }
}

/// The positions of the hints of a layer that do not fit as it is, found when first asked for.
type Unfit<'a> = LazyCell<HashSet<usize>, Box<dyn FnOnce() -> HashSet<usize> + 'a>>;

// ── The search ──────────────────────────────────────────────────────────────────────────────────

/// The closed paths of a layer, each with its shape index.
struct Drawing<'f> {
    layer: &'f Layer,
    contours: Vec<Contour>,
    paths: Vec<usize>,
    /// The contours and, after them, what the components draw that touch them; `None` without such a component.
    whole: Option<Vec<Contour>>,
    /// The ink of all of it, or why it cannot be read.
    fill: std::result::Result<Fill, Why>,
}

impl<'f> Drawing<'f> {
    /// `None` once the budget is spent, and where the components draw too much.
    fn of(font: &Font, layer: &'f Layer, work: &mut usize) -> Option<Drawing<'f>> {
        let (mut contours, mut paths) = (Vec::new(), Vec::new());
        for (i, shape) in layer.shapes.iter().enumerate() {
            if let Shape::Path(path) = shape
                && path.closed
                && !path.nodes.is_empty()
            {
                contours.push(contour(path));
                paths.push(i);
            }
        }
        let nodes = |list: &[Contour]| list.iter().fold(1usize, |n, c| n.saturating_add(c.nodes.len()));
        if !spend(work, nodes(&contours)) {
            return None;
        }
        let composed = !contours.is_empty() && layer.shapes.iter().any(|s| matches!(s, Shape::Component(_)));
        let whole = if composed { with_parts(font, layer, &contours, work).ok()? } else { None };
        let drawn = whole.as_deref().unwrap_or(&contours);
        if !spend(work, nodes(drawn)) {
            return None;
        }
        let fill = Fill::of(drawn).map_err(|e| unread(&e));
        Some(Drawing { layer, contours, paths, whole, fill })
    }
}

/// Why a drawing that the path operations refuse takes no shape.
fn unread(e: &PathOpError) -> Why {
    match e {
        PathOpError::TooManyNodes(_) | PathOpError::TooManySegments(_) | PathOpError::TooManyContours(_) => Why::TooComplex,
        _ => Why::Damaged,
    }
}

/// The corners of a place as the search gives them.
struct Spot {
    /// For a cap the corner where the level edge begins, then the other one.
    corners: Vec<EndCorner>,
    left: bool,
    /// The other corner of the same end.
    partner: Option<EndCorner>,
    width: f64,
    /// Where the drawing begins at each of the corners, on each master that has the end ([`EndCorner::drawn`]).
    seen: Vec<(String, Vec<Option<usize>>)>,
}

impl Spot {
    fn new(master: &str, corners: Vec<EndCorner>, left: bool, partner: Option<EndCorner>, width: f64) -> Spot {
        let seen = vec![(master.to_string(), corners.iter().map(|c| c.drawn).collect())];
        Spot { corners, left, partner, width, seen }
    }

    /// The first layer of `drawings` on which what is drawn at the corners has other nodes than on the one it was found on: the
    /// end there says so, or, where the layer has none, the side of the stem does.
    fn unlike(&self, drawings: &[Drawing<'_>], em: f64) -> Option<String> {
        let own: Vec<Option<usize>> = self.corners.iter().map(|c| c.drawn).collect();
        let alike = |drawing: &Drawing<'_>| {
            let mut seen = self.seen.iter().filter(|(id, _)| *id == drawing.layer.id).peekable();
            if seen.peek().is_some() {
                return seen.all(|(_, drawn)| *drawn == own);
            }
            let mut drawn = self.corners.iter().filter(|c| c.drawn.is_some());
            drawn.all(|c| drawing.contours.get(c.contour).is_some_and(|contour| begins_on_stem(contour, c, em)))
        };
        drawings.iter().find(|d| !alike(d)).map(|d| d.layer.id.clone())
    }
}

pub(super) struct Planner<'f> {
    pub font: &'f Font,
    data: Arc<GlyphData>,
    pub wanted: Wanted<'f>,
    /// Category and case of the source glyph.
    like: Option<(Option<String>, Option<String>)>,
    /// How the source glyph uses the shape, by master.
    uses: HashMap<String, Use>,
    sizes: HashMap<String, Option<Size>>,
    /// What is left of [`MAX_PLACES_WORK`]; 0 when the run has to end.
    pub work: usize,
}

/// Takes `units` off `work`; false once it is spent, which is then 0.
pub(super) fn spend(work: &mut usize, units: usize) -> bool {
    let left = work.checked_sub(units).filter(|left| *left > 0);
    *work = left.unwrap_or(0);
    left.is_some()
}

impl<'f> Planner<'f> {
    pub fn new(font: &'f Font, data: Arc<GlyphData>, wanted: Wanted<'f>) -> Planner<'f> {
        let source = wanted.source.and_then(|name| font.glyph(name));
        let mut uses = HashMap::new();
        for layer in source.iter().flat_map(|g| g.layers.iter()).filter(|l| l.is_master_layer()) {
            if let Some(used) = layer.info.hints.iter().find_map(|h| use_of(h, &wanted)) {
                uses.insert(layer.master.clone(), used);
            }
        }
        let mut out = Planner { font, data, wanted, like: None, uses, sizes: HashMap::new(), work: MAX_PLACES_WORK };
        out.like = source.map(|g| out.sort_of(g));
        for master in font.masters.iter() {
            out.sizes.insert(master.id.clone(), size_of(font, out.wanted.shape, &master.id));
        }
        out
    }

    /// Category and case.
    fn sort_of(&self, glyph: &Glyph) -> (Option<String>, Option<String>) {
        let props = glyph_props(glyph, &self.data, false);
        (props.category.value, props.case.value)
    }

    /// What `glyph` has for the shape. `None` for a glyph that is not listed unless it was named: one without paths of its
    /// own. With the work used up ([`Planner::work`] is 0) the answer does not count.
    pub fn look(&mut self, glyph: &Glyph, named: bool) -> Option<Found> {
        let own_paths = |l: &Layer| l.shapes.iter().any(|s| matches!(s, Shape::Path(p) if !p.nodes.is_empty()));
        let master = |id: &str| glyph.layers.iter().find(|l| l.is_master_layer() && l.id == id);
        let ids: Vec<&str> = match self.wanted.layer {
            Some(id) => vec![id],
            None => self.font.masters.iter().map(|m| m.id.as_str()).collect(),
        };
        let Some(own) = ids.iter().filter_map(|id| master(id)).find(|l| own_paths(l)) else {
            let parts = ids.iter().filter_map(|id| master(id)).any(|l| l.shapes.iter().any(|s| matches!(s, Shape::Component(_))));
            return named.then(|| Found::none(if parts { Why::Parts } else { Why::Empty }));
        };
        if glyph.name == self.wanted.shape {
            return Some(Found::none(Why::Itself));
        }
        if glyph.info.locked {
            return Some(Found::none(Why::LockedGlyph));
        }
        let granted = self.work.min(MAX_GLYPH_WORK);
        let mut work = granted;
        let found = self.look_at(glyph, own, &mut work);
        if work == 0 && self.work > MAX_GLYPH_WORK {
            self.work -= granted;
            return Some(Found::none(Why::TooComplex));
        }
        self.work = self.work.saturating_sub(granted - work);
        Some(found)
    }

    fn look_at(&self, glyph: &Glyph, own: &Layer, work: &mut usize) -> Found {
        let (layers, skipped) = self.layers(glyph, own);
        let ids: Vec<String> = layers.iter().map(|l| l.id.clone()).collect();
        let drawings: Option<Vec<Drawing<'_>>> = layers.iter().map(|l| Drawing::of(self.font, l, work)).collect();
        let Some(drawings) = drawings else { return Found::none(Why::TooComplex) };
        let (mut spots, missed) = self.spots(glyph, &drawings, work);
        let across = |spot: &Spot| {
            let corner = spot.corners.first()?;
            let node = drawings.first()?.contours.get(corner.contour)?.nodes.get(corner.node)?;
            Some(node.point.x)
        };
        spots.sort_by(|a, b| across(a).unwrap_or(0.0).total_cmp(&across(b).unwrap_or(0.0)));
        let mut places = Vec::new();
        for spot in &spots {
            let Some(place) = self.place(spot, &drawings, work) else { break };
            places.push(place);
        }
        share_edges(&mut places);
        self.try_on(&layers, &mut places, work);
        let is = |wanted: State| places.iter().any(|p| p.state == wanted);
        let group = if is(State::Free) || is(State::Has) {
            if self.is_like(glyph) { Group::Included } else { Group::OtherGlyphs }
        } else if is(State::OtherShape) {
            Group::OtherShape
        } else if is(State::OwnDrawing) {
            Group::OwnDrawing
        } else {
            let of_places = places.iter().filter_map(|p| if let State::No(why, _) = p.state { Some(why) } else { None }).max();
            let why = of_places.or(missed).unwrap_or(Why::End(NoEnd::Nothing));
            // A stroke of its own over a letter that is a part: the stems are the letter's.
            let parts = own.shapes.iter().any(|s| matches!(s, Shape::Component(_)));
            Group::NotPossible(if parts && why == Why::End(NoEnd::Nothing) { Why::Parts } else { why })
        };
        Found { group, places, layers: ids, skipped }
    }

    /// `layer` with the shape at the places of `places` that take it, first the free ones and then those where another one gives
    /// way, and the places that got a hint: the last hints, in this order.
    pub fn hung(&self, layer: &Layer, places: &[Place], replace: bool) -> (Layer, Vec<usize>) {
        let mut out = layer.clone();
        let taken = |gives_way: bool| places.iter().enumerate().filter(move |(_, p)| p.takes(replace) && p.takes(false) != gives_way);
        let new = taken(false).chain(taken(true));
        let new = new.filter_map(|(i, p)| p.hang(self, &layer.master, &mut out.info.hints, replace).map(|_| i)).collect();
        (out, new)
    }

    /// What fails on `tried`, which is `layer` with new hints from `first` on: the new ones, counted from there, and `None` for
    /// the layer as a whole or for an old one that fitted without them. A cap that takes the edge of a segment component or a
    /// brush fails too: the fitting would lay that one along the last edge of the cap.
    pub fn unfitted(&self, layer: &Layer, tried: &Layer, first: usize) -> Vec<(Option<usize>, String)> {
        self.unfitted_beside(layer, tried, first, &LazyCell::new(Box::new(|| self.unfit(layer))))
    }

    /// The positions of the hints of `layer` that do not fit as it is.
    fn unfit(&self, layer: &Layer) -> HashSet<usize> {
        let fit = attach::fit_layer(self.font, layer).ok().flatten();
        fit.iter().flat_map(|fit| &fit.failed).map(|f| f.hint).collect()
    }

    /// [`Planner::unfitted`] with what [`Planner::unfit`] says of `layer`, which is only asked for where an old hint is looked at.
    fn unfitted_beside(&self, layer: &Layer, tried: &Layer, first: usize, unfit: &Unfit<'_>) -> Vec<(Option<usize>, String)> {
        let failed = match attach::fit_layer(self.font, tried) {
            Err(e) => return vec![(None, e.to_string())],
            Ok(fit) => fit.map(|fit| fit.failed).unwrap_or_default(),
        };
        // The positions on `tried` of the old ones that do not fit without the new ones either. The old ones are those of
        // `layer`, in their order, without those that gave way.
        let failing: LazyCell<HashSet<usize>, _> = LazyCell::new(|| {
            let mut before = layer.info.hints.iter().enumerate();
            let old = tried.info.hints.iter().take(first).enumerate();
            old.filter(|(_, hint)| before.find(|(_, h)| h == hint).is_some_and(|(i, _)| unfit.contains(&i))).map(|(i, _)| i).collect()
        });
        let (old, new) = tried.info.hints.split_at_checked(first).unwrap_or((&tried.info.hints, &[]));
        let along: Vec<(usize, Attachment)> = old
            .iter()
            .enumerate()
            .filter_map(|(i, h)| Some((i, attach::attachment(h).ok()??)))
            .filter(|(_, a)| !matches!(a, Attachment::Cap(_)) && self.font.glyph(a.name()).is_some())
            .collect();
        let mut out = Vec::new();
        for (i, cap) in new.iter().enumerate().filter_map(|(i, h)| Some((i, attach::cap_hint(h).ok()??))) {
            let Some(Shape::Path(path)) = layer.shapes.get(cap.shape) else { continue };
            let second = cap.node.checked_add(1).and_then(|n| n.checked_rem(path.nodes.len()));
            let on_edge = |a: &Attachment| second.is_some_and(|node| a.origin() == (cap.shape, node));
            if let Some((_, a)) = along.iter().find(|(old, a)| on_edge(a) && !failing.contains(old)) {
                out.push((Some(i), format!("it would push out the {} `{}`, which lies on the same edge", a.noun(), a.name())));
            }
        }
        for f in failed {
            if let Some(new) = f.hint.checked_sub(first) {
                out.push((Some(new), f.message));
                continue;
            }
            if !failing.contains(&f.hint) {
                out.push((None, format!("it would push out the {} `{}`: {}", f.kind, f.glyph, f.message)));
            }
        }
        out
    }

    /// The places whose new hint cannot stay on `layer` when the shape is hung at all of `places` that take it: with `replace`
    /// those where another one gives way, beside the free ones, which have it already. An old hint that is pushed out counts
    /// against the places that push it out alone. `None` once the budget is spent.
    fn failing(&self, layer: &Layer, places: &[Place], replace: bool, work: &mut usize) -> Option<Failing> {
        let with_free = replace.then(|| self.hung(layer, places, false).0);
        let layer = with_free.as_ref().unwrap_or(layer);
        let (tried, new) = self.hung(layer, places, replace);
        let mut out = Failing::default();
        if new.is_empty() {
            return Some(out);
        }
        if tried.info.hints.len() > MAX_LAYER_HINTS {
            out.all(&new, Why::Full, None);
            return Some(out);
        }
        // The layer without the new hints is fitted once at most, where an old hint is looked at.
        let mut pay = |layer: &Layer| spend(work, attach::fitting_cost(self.font, layer).saturating_mul(FIT_WORK));
        if !pay(layer) || !pay(&tried) {
            return None;
        }
        let unfit: Unfit<'_> = LazyCell::new(Box::new(|| self.unfit(layer)));
        let mut pushed = None;
        for (hint, message) in self.unfitted_beside(layer, &tried, tried.info.hints.len().saturating_sub(new.len()), &unfit) {
            match hint {
                Some(hint) => out.alone.extend(new.get(hint).map(|&i| (i, Why::Unfitted, Some(message)))),
                None => pushed = pushed.or(Some(message)),
            }
        }
        let Some(pushed) = pushed else { return Some(out) };
        out.all(&new, Why::Unfitted, Some(pushed));
        for &i in new.iter().filter(|_| new.len() > 1) {
            let (tried, one) = self.hung(layer, places.get(i..)?.get(..1)?, replace);
            if !pay(&tried) {
                return None;
            }
            let failed = self.unfitted_beside(layer, &tried, tried.info.hints.len().saturating_sub(one.len()), &unfit);
            out.alone.extend(failed.into_iter().find(|(hint, _)| hint.is_none()).map(|(_, message)| (i, Why::Unfitted, Some(message))));
        }
        Some(out)
    }

    /// Hangs the shape at the free places, then also where another one gives way, and marks each place where that fails, until
    /// all that are left can be hung together or the budget is spent.
    fn try_on(&self, layers: &[&Layer], places: &mut [Place], work: &mut usize) {
        for (replace, judged) in [(false, State::Free), (true, State::OtherShape)] {
            while places.iter().any(|p| p.state == judged) {
                let (mut alone, mut together) = (Vec::new(), Vec::new());
                for layer in layers {
                    let Some(found) = self.failing(layer, places, replace, work) else { return };
                    let here = |(i, why, detail)| (i, why, layer.id.as_str(), detail);
                    alone.extend(found.alone.into_iter().map(here));
                    together.extend(found.together.into_iter().map(here));
                }
                // Without the places that fail alone, on whatever layer, the others may fit.
                let failed = if alone.is_empty() { together } else { alone };
                let mut marked = false;
                for (i, why, layer, detail) in failed {
                    if let Some(place) = places.get_mut(i).filter(|p| p.state == judged) {
                        place.state = State::No(why, Some(layer.to_string()));
                        place.detail = detail;
                        marked = true;
                    }
                }
                if !marked {
                    break;
                }
            }
        }
    }

    /// Whether the glyph is of the kind of the source; without one, whether it is a letter.
    fn is_like(&self, glyph: &Glyph) -> bool {
        let sort = self.sort_of(glyph);
        match &self.like {
            Some(like) => *like == sort,
            None => sort.0.as_deref() == Some("Letter"),
        }
    }

    /// The layers that take part, `own` first, and the entries of the others.
    fn layers<'g>(&self, glyph: &'g Glyph, own: &'g Layer) -> (Vec<&'g Layer>, Vec<Value>) {
        if self.wanted.layer.is_some() { (vec![own], Vec::new()) } else { taking_part(self.font, glyph, own) }
    }

    /// Between which heights a stem of `glyph` ends in `master`; `None` when the font has no such line.
    fn band(&self, glyph: &Glyph, master: &Master) -> Option<(f64, f64)> {
        let lines = shown_metrics(self.font, master, glyph, Some(&self.data));
        let kinds = self.wanted.height.lines();
        let line = lines.iter().find(|m| m.is_plain() && kinds.contains(&m.kind.as_str())).map(|m| (m.y, m.over));
        // A font without a baseline line has it at 0.
        let (y, over) = line.or((self.wanted.height == Height::Baseline).then_some((0.0, 0.0)))?;
        let off = f64::from(self.font.units_per_em.max(1)) * HEIGHT_TOLERANCE;
        Some((y + over.min(0.0) - off, y + over.max(0.0) + off))
    }

    /// The places that one of the masters has, and why there are none.
    fn spots(&self, glyph: &Glyph, drawings: &[Drawing<'_>], work: &mut usize) -> (Vec<Spot>, Option<Why>) {
        let mut spots: Vec<Spot> = Vec::new();
        let mut missed = None;
        for drawing in drawings.iter().filter(|d| d.layer.is_master_layer()) {
            let Some(master) = self.font.masters.iter().find(|m| m.id == drawing.layer.master) else { continue };
            let Some((low, high)) = self.band(glyph, master) else {
                missed = missed.max(Some(Why::NoHeight));
                continue;
            };
            if drawing.contours.is_empty() {
                missed = missed.max(Some(Why::Open));
                continue;
            }
            let contours = drawing.whole.as_deref().unwrap_or(&drawing.contours);
            if !spend(work, contours.iter().fold(1, |n, c| n.saturating_add(c.nodes.len()))) {
                break;
            }
            let em = f64::from(self.font.units_per_em.max(1));
            let options = EndOptions { low, high, head: self.wanted.height.head(), em, own: drawing.contours.len() };
            let ends = match stem_ends(contours, &options, work) {
                Ok(ends) => ends,
                Err(e) => {
                    missed = missed.max(Some(unread(&e)));
                    continue;
                }
            };
            if *work == 0 {
                break;
            }
            missed = missed.max(ends.missed.iter().max().map(|why| Why::End(*why)));
            for end in &ends.ends {
                let mut found = Vec::new();
                match (self.wanted.kind, end.left, end.right) {
                    (Kind::Cap, Some(a), Some(b)) if end.whole && a.contour != b.contour => missed = missed.max(Some(Why::TwoPaths)),
                    (Kind::Cap, Some(a), Some(b)) if end.whole => {
                        let corners = if a.leaves { vec![a, b] } else { vec![b, a] };
                        found.push(Spot::new(&drawing.layer.id, corners, true, None, end.width));
                    }
                    (Kind::Cap, ..) => {}
                    (Kind::Corner, a, b) => {
                        let one = |own: Option<EndCorner>, other: Option<EndCorner>, left: bool| {
                            own.map(|c| Spot::new(&drawing.layer.id, vec![c], left, other.filter(|_| end.whole), end.width))
                        };
                        found.extend(one(a, b, true).filter(|_| self.wanted.left));
                        found.extend(one(b, a, false).filter(|_| self.wanted.right));
                    }
                }
                if found.is_empty() {
                    missed = missed.max(Some(end.lacks.map_or(Why::Side, Why::End)));
                }
                for spot in found {
                    let place = |s: &Spot| s.corners.iter().map(|c| (c.contour, c.node, c.leaves)).collect::<Vec<_>>();
                    match spots.iter_mut().find(|s| place(s) == place(&spot)) {
                        Some(known) => {
                            known.seen.extend(spot.seen);
                            // One that is drawn in one master only is no plain corner.
                            if known.corners.iter().all(|c| c.drawn.is_none()) {
                                known.corners = spot.corners;
                            }
                            known.partner = known.partner.or(spot.partner);
                        }
                        None => spots.push(spot),
                    }
                }
            }
        }
        (spots, missed)
    }

    /// The place at `spot`; `None` once the budget is spent.
    fn place(&self, spot: &Spot, drawings: &[Drawing<'_>], work: &mut usize) -> Option<Place> {
        let (first, own) = (spot.corners.first()?, drawings.first()?);
        let path = *own.paths.get(first.contour)?;
        let len = own.contours.get(first.contour)?.nodes.len();
        let for_right = self.sizes.get(&own.layer.master).copied().flatten().is_some_and(|s| s.for_right);
        let mut place = Place {
            path,
            len,
            nodes: spot.corners.iter().map(|c| c.node).collect(),
            drawn: spot.corners.iter().map(|c| drawing_at(c, path, len)).collect(),
            unlike: None,
            side: match self.wanted.kind {
                Kind::Cap => "both",
                Kind::Corner if spot.left => "left",
                Kind::Corner => "right",
            },
            leaves: first.leaves,
            mirrored: self.wanted.kind == Kind::Corner && mirrored(for_right, first.leaves).unwrap_or(true),
            state: State::Free,
            detail: None,
            width: spot.width,
            seats: Vec::new(),
            partner: spot.partner.and_then(|p| Some((*own.paths.get(p.contour)?, p.node))),
            crowded: Vec::new(),
        };
        let mut problem = None;
        for drawing in drawings {
            if !spend(work, len.saturating_mul(spot.corners.len()).saturating_add(drawing.layer.info.hints.len())) {
                return None;
            }
            match self.seats(spot, drawing, work)? {
                Ok(seated) => {
                    let id = || drawing.layer.id.clone();
                    place.seats.push((id(), seated.at));
                    place.crowded.extend(seated.crowded.map(|held| (id(), held)));
                }
                Err(why) => problem = problem.or(Some((why, drawing.layer.id.clone()))),
            }
        }
        let held: Vec<Held> = drawings.iter().map(|d| Held::of(&d.layer.info.hints, &place, self.wanted.shape, self.wanted.kind)).collect();
        place.state = if held.iter().all(|h| h.same) {
            State::Has
        } else if let Some((why, layer)) = problem {
            State::No(why, Some(layer))
        } else if spot.corners.iter().any(|c| c.drawn.is_some()) {
            State::OwnDrawing
        } else if held.iter().any(|h| !h.same && !h.others.is_empty()) {
            State::OtherShape
        } else {
            State::Free
        };
        if place.state == State::OwnDrawing {
            if !spend(work, len.saturating_mul(spot.corners.len()).saturating_mul(drawings.len())) {
                return None;
            }
            place.unlike = spot.unlike(drawings, f64::from(self.font.units_per_em.max(1)));
        }
        Some(place)
    }

    /// Where the corners of `spot` lie on one layer, or why the shape does not fit there, each corner looked at as if the
    /// shape came to no other. `None` once the budget is spent.
    fn seats(&self, spot: &Spot, drawing: &Drawing<'_>, work: &mut usize) -> Option<std::result::Result<Seated, Why>> {
        let head = self.wanted.height.head();
        let mut seats: Vec<Seat> = Vec::new();
        for corner in &spot.corners {
            let seat = match corner_seat(drawing, corner, head) {
                Ok(seat) => seat,
                Err(why) => return Some(Err(why)),
            };
            if corner.drawn.is_none() {
                match &drawing.fill {
                    Err(why) => return Some(Err(*why)),
                    Ok(fill) if !fill.is_open(&seat, head, work)? => return Some(Err(Why::End(NoEnd::Joined))),
                    Ok(_) => {}
                }
            }
            seats.push(seat);
        }
        Some(self.room(spot, drawing, &seats))
    }

    /// Whether the shape has room on the corners of `spot`, which lie at `seats` on this layer.
    fn room(&self, spot: &Spot, drawing: &Drawing<'_>, seats: &[Seat]) -> std::result::Result<Seated, Why> {
        let mut out = Seated { at: seats.iter().map(|s| s.at).collect(), crowded: None };
        let size = self.sizes.get(&drawing.layer.master).copied().flatten().ok_or(Why::NoShape)?;
        let plain = spot.corners.iter().all(|c| c.drawn.is_none());
        match (self.wanted.kind, seats, spot.corners.as_slice()) {
            (Kind::Cap, [first, _], [_, second]) if plain && first.next != second.node => return Err(Why::Between),
            (Kind::Corner, [own], [corner]) => {
                mirrored(size.for_right, corner.leaves)?;
                if !plain {
                    return Ok(out);
                }
                let scale = self.uses.get(&drawing.layer.master).map_or(Vec2::new(1.0, 1.0), |u| u.scale);
                let edge = size.edge * scale.x;
                if own.side + SHORT_SLACK < size.side * scale.y || own.edge + SHORT_SLACK < edge {
                    return Err(Why::Short);
                }
                // The shapes on both corners share the level edge.
                let partner = spot.partner.filter(|p| p.contour == corner.contour && own.next == p.node);
                if own.edge + SHORT_SLACK < edge * 2.0 {
                    out.crowded = partner.map(|p| holds_corner(drawing, p.contour, p.node));
                }
            }
            _ => {}
        }
        Ok(out)
    }
}

/// How the corners of a place lie on one layer.
struct Seated {
    at: Vec<Point>,
    /// The level edge is too short for a shape on the other corner of the end as well: whether a corner shape sits there.
    crowded: Option<bool>,
}

/// The nodes of the drawing at a corner of path `shape`, which has `len` nodes.
fn drawing_at(corner: &EndCorner, shape: usize, len: usize) -> Option<Run> {
    let side = corner.drawn?;
    let (first, last) = if corner.leaves { (side, corner.node) } else { (corner.node, side) };
    let count = last.checked_add(len)?.checked_sub(first)?.checked_rem(len)?.checked_add(1)?;
    Some(Run { shape, first, count, leaves: corner.leaves })
}

fn corner_seat(drawing: &Drawing<'_>, corner: &EndCorner, head: bool) -> std::result::Result<Seat, Why> {
    let contour = drawing.contours.get(corner.contour).ok_or(Why::End(NoEnd::NoStem))?;
    let locked = drawing.paths.get(corner.contour).and_then(|i| drawing.layer.shapes.get(*i));
    if matches!(locked, Some(Shape::Path(path)) if path.info.locked) {
        return Err(Why::LockedPath);
    }
    seat(contour, corner, head).map_err(Why::End)
}

/// Refuses the places whose level edge is too short for the shape and for the one that the other corner of the end has or gets.
/// A corner that gets none takes no room.
fn share_edges(places: &mut [Place]) {
    let gets = |p: &&Place| matches!(p.state, State::Free | State::Has | State::OtherShape);
    let taking: Vec<(usize, usize)> = places.iter().filter(gets).filter_map(|p| Some((p.path, *p.nodes.first()?))).collect();
    for place in places.iter_mut().filter(|p| matches!(p.state, State::Free | State::OtherShape)) {
        let shared = place.partner.is_some_and(|p| taking.contains(&p));
        if let Some((layer, _)) = place.crowded.iter().find(|(_, held)| *held || shared) {
            place.state = State::No(Why::Short, Some(layer.clone()));
        }
    }
}

/// Whether a corner shape sits on node `node` of the contour.
fn holds_corner(drawing: &Drawing<'_>, contour: usize, node: usize) -> bool {
    let (Some(&path), Some(len)) = (drawing.paths.get(contour), drawing.contours.get(contour).map(|c| c.nodes.len())) else { return false };
    let target = CornerTarget::Node { shape: path, node: file_index(true, len, node) };
    drawing.layer.info.hints.iter().any(|h| corner::corner_hint(h).ok().flatten().is_some_and(|c| c.target == target))
}

/// How `hint` uses the shape; `None` for another one, and for a scale that is no size.
fn use_of(hint: &Hint, wanted: &Wanted<'_>) -> Option<Use> {
    let (name, scale, alignment, fit) = match wanted.kind {
        Kind::Corner => corner::corner_hint(hint).ok().flatten().map(|c| (c.name, c.scale, c.alignment, false))?,
        Kind::Cap => attach::cap_hint(hint).ok().flatten().map(|c| (c.name, c.scale, c.alignment, c.fit))?,
    };
    let scale = if wanted.kind == Kind::Corner { Vec2::new(scale.x.abs(), scale.y.abs()) } else { scale };
    (name == wanted.shape && scale.x != 0.0 && scale.y != 0.0).then_some(Use { scale, alignment, fit })
}

fn shape_places(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("glyph.shapePlaces", v)?;
    let font = s.font()?;
    let wanted = Wanted::parse(&p, font)?;
    let named = p.opt_glyphs("glyphs", font)?;
    let mut planner = Planner::new(font, s.glyph_data()?, wanted);
    let names: Vec<&str> = match &named {
        Some(list) => list.iter().map(String::as_str).collect(),
        None => font.glyphs.iter().map(|g| g.name.as_str()).filter(|name| !name.starts_with('_')).collect(),
    };
    let mut glyphs = Vec::new();
    let mut stopped = None;
    crate::work::plan(names.len());
    for name in names {
        crate::work::check()?;
        crate::work::advance(1, name);
        let Some(glyph) = font.glyph(name) else { continue };
        let Some(found) = planner.look(glyph, named.is_some()) else { continue };
        if planner.work == 0 {
            stopped = Some(name);
            break;
        }
        glyphs.push(found.to_json(name));
    }
    Ok(json!({"shape": planner.wanted.shape, "height": p.str("height")?, "glyphs": glyphs, "stopped": stopped}))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use glyphcraft_model::Path;

    use super::*;

    /// A glyph that takes more work than one may have is said to, and the next one is looked at; the end of the run's budget is
    /// told apart.
    #[test]
    fn a_budget_that_runs_out_is_said() {
        let mut font = Font::new("Work");
        font.add_glyph("_corner.one", Vec::new(), 0.0).unwrap();
        font.glyph_mut("I").unwrap().layer_mut("m01").unwrap().shapes.push(Shape::Path(Path::rect(0.0, 0.0, 80.0, 700.0)));
        let v = json!({"shape": "_corner.one", "height": "baseline"});
        let p = Params::new("glyph.shapePlaces", &v).unwrap();
        let data = crate::glyph_data::builtin().unwrap();
        let mut planner = Planner::new(&font, data, Wanted::parse(&p, &font).unwrap());
        let glyph = font.glyph("I").unwrap();
        let full = planner.look(glyph, true).unwrap();
        let spent = MAX_PLACES_WORK - planner.work;
        assert!(spent > 0 && spent < 100_000, "{spent}");
        // The shape is empty, which the place says.
        assert_eq!(full.group, Group::NotPossible(Why::NoShape));
        // Combs of 600 nodes, far apart: each is joined on its own, and seven are too much.
        for k in 0..7 {
            let left = f64::from(k) * 100_000.0;
            let mut nodes: Vec<(f64, f64)> = (0..298).map(|i| (left + f64::from(i) * 20.0, if i % 4 < 2 { 0.0 } else { 300.0 })).collect();
            nodes.extend((0..302).rev().map(|i| (left + f64::from(i) * 20.0, if i % 4 < 2 { 700.0 } else { 600.0 })));
            let nodes = nodes.into_iter().map(|(x, y)| glyphcraft_model::Node::new(x, y, glyphcraft_model::NodeKind::Line)).collect();
            font.glyph_mut("H").unwrap().layer_mut("m01").unwrap().shapes.push(Shape::Path(Path::new(true, nodes)));
        }
        let mut planner = Planner::new(&font, crate::glyph_data::builtin().unwrap(), Wanted::parse(&p, &font).unwrap());
        assert_eq!(planner.look(font.glyph("H").unwrap(), true).unwrap().group, Group::NotPossible(Why::TooComplex));
        assert!(planner.work > 0);
        let glyph = font.glyph("I").unwrap();
        assert_eq!(planner.look(glyph, true).unwrap().group, Group::NotPossible(Why::NoShape));
        planner.work = spent / 2;
        let _ = planner.look(glyph, true);
        assert_eq!(planner.work, 0);
    }

    /// A shape with many nodes costs more to try on than one with few.
    #[test]
    fn the_size_of_the_shape_is_paid_for() {
        let spent = |steps: u32| {
            let mut font = Font::new("Work");
            font.add_glyph("_corner.one", Vec::new(), 0.0).unwrap();
            let mut points = vec![(0.0, 30.0)];
            points.extend((0..steps).map(|i| (-30.0, 30.0 - 30.0 * f64::from(i) / f64::from(steps))));
            points.extend([(-30.0, 0.0), (15.0, 0.0)]);
            let nodes = points.into_iter().map(|(x, y)| glyphcraft_model::Node::new(x, y, glyphcraft_model::NodeKind::Line)).collect();
            font.glyph_mut("_corner.one").unwrap().layer_mut("m01").unwrap().shapes.push(Shape::Path(Path::new(false, nodes)));
            font.glyph_mut("I").unwrap().layer_mut("m01").unwrap().shapes.push(Shape::Path(Path::rect(0.0, 0.0, 80.0, 700.0)));
            let v = json!({"shape": "_corner.one", "height": "baseline"});
            let p = Params::new("glyph.shapePlaces", &v).unwrap();
            let mut planner = Planner::new(&font, crate::glyph_data::builtin().unwrap(), Wanted::parse(&p, &font).unwrap());
            assert_eq!(planner.look(font.glyph("I").unwrap(), true).unwrap().places.len(), 2);
            MAX_PLACES_WORK - planner.work
        };
        let (small, large) = (spent(1), spent(10_000));
        assert!(large >= small + 10_000 * FIT_WORK, "{small}, {large}");
    }
}
