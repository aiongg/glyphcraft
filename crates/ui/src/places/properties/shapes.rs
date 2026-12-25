//! The section "Corner shape" of a node: a serif, a spur or a ball from a `_corner.` glyph that hangs on it, and the cap of
//! a stroke when that is what is selected on the canvas. The list behind + has the font's own shapes and a few to begin
//! with; one of those comes into the font as a glyph of its own, which one can draw anew.

use craft::behavior::kurbo::{BezPath, PathEl, Rect as Box2, Shape as _};
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, WordSet as _};
use egui::{Rect, Shape, Stroke, Ui, pos2};
use glyphcraft_model::attach::CAP_PREFIX;
use glyphcraft_model::{Font, Hint, Layer, LayerSide, Node, NodeKind, Path};
use serde_json::{Map, Value, json};

use super::hand::{Hand, batch, step};
use super::nodes::{NodeWords, Nodes, everywhere, is_end, is_still, matched};
use super::{Of, Thing};
use crate::app::models::components;
use crate::app::tongue::Tongue;
use crate::places::PlaceCx;
use crate::places::doors::{self, Rows};
use crate::places::kit::Icon;
use crate::places::kit::panel::{
    Button, Choice, HeadIcon, List, MenuRow, Number, Row, RowTurn, Section, Turn, follow, list, long_list, pair, row, switch,
};
use crate::places::make;
use crate::places::tokens::{Look, part};

/// How the names of corner glyphs begin.
pub(super) const PREFIX: &str = "_corner.";
/// Most glyphs that are listed, and the rows one sees of them.
const MOST: usize = 500;
const SEEN: f32 = 7.0;
/// The width of the picture of a shape in its row, and the room over and under it.
const PICTURE: f32 = 26.0;
const AIR: f32 = 4.0;
/// How closely a curve is followed in a picture, in font units.
const FLAT: f64 = 4.0;
/// The largest scale, in percent.
const LARGEST: f64 = 10_000.0;

/// A shape to begin with, for an em of 1000: the left foot of a stem whose side is at 0, from the stem down to the baseline.
struct Ready {
    glyph: &'static str,
    name: fn(&NodeWords) -> &str,
    nodes: &'static [(f64, f64, Dot)],
}

#[derive(Clone, Copy)]
enum Dot {
    Line,
    Off,
    Curve,
    Smooth,
}

use Dot::{Curve, Line, Off, Smooth};

static READY: [Ready; 5] = [
    Ready {
        glyph: "_corner.slabSerif",
        name: |w| w.slab.as_str(),
        nodes: &[(0.0, 60.0, Line), (-90.0, 60.0, Line), (-90.0, 0.0, Line), (20.0, 0.0, Line)],
    },
    Ready {
        glyph: "_corner.bracketedSerif",
        name: |w| w.bracketed.as_str(),
        nodes: &[(0.0, 150.0, Line), (0.0, 84.0, Off), (-34.0, 46.0, Off), (-100.0, 40.0, Curve), (-100.0, 0.0, Line), (20.0, 0.0, Line)],
    },
    Ready {
        glyph: "_corner.wedgeSerif",
        name: |w| w.wedge.as_str(),
        nodes: &[(0.0, 130.0, Line), (-90.0, 24.0, Line), (-90.0, 0.0, Line), (20.0, 0.0, Line)],
    },
    Ready { glyph: "_corner.spur", name: |w| w.spur.as_str(), nodes: &[(0.0, 90.0, Line), (-46.0, 0.0, Line), (20.0, 0.0, Line)] },
    Ready {
        glyph: "_corner.ball",
        name: |w| w.ball.as_str(),
        nodes: &[
            (0.0, 190.0, Line),
            (-14.0, 172.0, Off),
            (-34.0, 164.0, Off),
            (-54.0, 164.0, Smooth),
            (-100.0, 164.0, Off),
            (-132.0, 128.0, Off),
            (-132.0, 82.0, Smooth),
            (-132.0, 34.0, Off),
            (-96.0, 0.0, Off),
            (-48.0, 0.0, Smooth),
            (20.0, 0.0, Line),
        ],
    },
];

impl Ready {
    fn path(&self) -> Path {
        let node = |&(x, y, dot): &(f64, f64, Dot)| {
            let kind = match dot {
                Line => NodeKind::Line,
                Off => NodeKind::OffCurve,
                Curve | Smooth => NodeKind::Curve,
            };
            Node { smooth: matches!(dot, Smooth), ..Node::new(x, y, kind) }
        };
        Path::new(false, self.nodes.iter().map(node).collect())
    }

    /// The nodes as `path.addPath` takes them.
    fn drawn(&self, em: f64) -> Value {
        let one = |&(x, y, dot): &(f64, f64, Dot)| {
            let kind = match dot {
                Line => "line",
                Off => "offcurve",
                Curve | Smooth => "curve",
            };
            let part = em / 1000.0;
            json!({ "x": x * part, "y": y * part, "type": kind, "smooth": matches!(dot, Smooth) })
        };
        json!(self.nodes.iter().map(one).collect::<Vec<_>>())
    }
}

/// The two kinds of shape that hang at a node.
struct Sort {
    prefix: &'static str,
    /// The parameters that list the ones that hang, and that name the glyph.
    list: &'static str,
    glyph: &'static str,
    set: &'static str,
    scale: &'static str,
    align: &'static str,
}

static CORNER: Sort = Sort {
    prefix: PREFIX,
    list: "corners",
    glyph: "corner",
    set: "cornerComponent.setGlyph",
    scale: "cornerComponent.setScale",
    align: "cornerComponent.setAlignment",
};
static CAP: Sort = Sort {
    prefix: CAP_PREFIX,
    list: "caps",
    glyph: "cap",
    set: "capComponent.setGlyph",
    scale: "capComponent.setScale",
    align: "capComponent.setAlignment",
};

/// What hangs at the node, of one kind.
struct Hung {
    sort: &'static Sort,
    hints: Vec<usize>,
    name: Option<String>,
    exists: bool,
    scale: [Option<f64>; 2],
    mode: Option<String>,
    /// Only a cap has it.
    fit: Option<bool>,
}

fn hung(hand: &Hand) -> Vec<Hung> {
    let Some(layer) = hand.layer().filter(|_| hand.side == LayerSide::Foreground) else { return Vec::new() };
    let mut out = Vec::new();
    if let Some(b) = components::corner_box(hand.font(), &hand.glyph, layer, &hand.selection) {
        out.push(Hung { sort: &CORNER, hints: b.corners, name: b.name, exists: b.exists, scale: b.scale, mode: b.mode, fit: None });
    }
    if let Some(b) = components::cap_box(hand.font(), &hand.glyph, layer, &hand.selection) {
        out.push(Hung { sort: &CAP, hints: b.caps, name: b.name, exists: b.exists, scale: b.scale, mode: b.mode, fit: Some(b.fit == Some(true)) });
    }
    out
}

/// Whether two hints are the same thing on two drawings: their kind, their glyph and their place.
fn same(a: &Hint, b: &Hint) -> bool {
    let key = |hint: &'_ Hint, key: &str| hint.value.as_dict().and_then(|d| d.get(key)).cloned();
    ["type", "name", "origin"].iter().all(|k| key(a, k) == key(b, k))
}

/// The hints of `layer` that are those of the drawing that shows listed in `hints`.
fn there(hand: &Hand, layer: &Layer, hints: &[usize]) -> Vec<usize> {
    let Some(own) = hand.layer() else { return Vec::new() };
    if own.id == layer.id {
        return hints.to_vec();
    }
    let found = hints.iter().filter_map(|i| own.info.hints.get(*i));
    found.filter_map(|hint| layer.info.hints.iter().position(|other| same(hint, other))).collect()
}

/// Paints the line of `path` as large as `room` takes it.
fn picture(ui: &Ui, room: Rect, path: Option<&BezPath>) {
    let Some(path) = path else { return };
    let area: Box2 = path.bounding_box();
    if !(area.is_finite() && area.width() + area.height() > 0.0) {
        return;
    }
    let room = room.shrink2(egui::vec2(1.0, AIR));
    let fits = (room.width() / area.width().max(1.0) as f32).min(room.height() / area.height().max(1.0) as f32);
    let middle = area.center();
    let mut points = Vec::new();
    glyphcraft_geom::flatten(path, FLAT, |el| {
        if let PathEl::MoveTo(p) | PathEl::LineTo(p) = el {
            points.push(pos2(room.center().x + (p.x - middle.x) as f32 * fits, room.center().y - (p.y - middle.y) as f32 * fits));
        }
    });
    ui.painter().add(Shape::line(points, Stroke::new(1.5, Look::of(ui).ink)));
}

/// The first path of the glyph `name`.
fn outline(font: &Font, name: &str) -> Option<BezPath> {
    let glyph = font.glyph(name)?;
    let master = &font.default_master().ok()?.id;
    glyph.layer(master)?.path(0)?.to_bez().ok()
}

/// What the section keeps from pass to pass.
#[derive(Default)]
pub(super) struct Shapes {
    /// The list behind + is open.
    adding: bool,
}

/// The rows behind the three dots of the panel, as they stood when it was drawn.
#[derive(Default)]
pub(super) struct Dots {
    pub rows: Vec<MenuRow>,
}

/// The rows for a drawing that can become a part, and for the parts that are selected, by themselves or with the nodes they
/// hang on.
pub(super) fn rows(of: &Of<'_>, cx: &mut PlaceCx<'_>, ui: &Ui) -> Dots {
    let drawn = matches!(of.thing, Thing::Corner | Thing::Smooth | Thing::EveryMaster | Thing::Nodes | Thing::Path | Thing::OpenPath | Thing::Paths);
    let Some(hand) = drawn.then(|| Hand::of(of.canvas.as_deref(), cx)).flatten() else { return Dots::default() };
    let Some(layer) = hand.layer().filter(|_| hand.side == LayerSide::Foreground) else { return Dots::default() };
    let (app, t) = (cx.old_window(), Tongue::of(ui));
    let make = make::Row::held(app, &hand.glyph, layer, &hand.selection).map(|row| row.show(app, &t));
    let parts = Rows::held(app, &hand.glyph, layer, &hand.selection).map(|rows| rows.show(&t));
    Dots { rows: make.into_iter().chain(parts.into_iter().flatten()).collect() }
}

/// One of [`rows`] was picked.
pub(super) fn picked(id: &str, of: &Of<'_>, cx: &mut PlaceCx<'_>) {
    let Some(hand) = Hand::of(of.canvas.as_deref(), cx) else { return };
    let Some(layer) = hand.layer() else { return };
    match id {
        doors::ADD | doors::REPLACE => cx.run(id, hand.own(&doors::held(layer, &hand.selection))),
        make::MAKE => {
            let made = make::Row::held(cx.old_window(), &hand.glyph, layer, &hand.selection).and_then(|row| row.command());
            if let Some(command) = made {
                cx.edit(command);
            }
        }
        _ => {}
    }
}

/// What the shapes that `hand` holds are called.
pub(super) fn title(ui: &Ui, hand: &Hand) -> String {
    let words = Env::of(ui).words::<NodeWords>();
    title_of(&hung(hand), &words).to_owned()
}

fn title_of<'w>(hung: &[Hung], words: &'w NodeWords) -> &'w str {
    let caps = !hung.is_empty() && hung.iter().all(|one| one.sort.list == CAP.list);
    if caps { words.stroke_end.as_str() } else { words.shape.as_str() }
}

impl Shapes {
    /// The section of the node `at`, or of the shape that is selected where there is none. `off` while a corner is being
    /// made.
    pub(super) fn show(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, hand: &Hand, (at, off): (Option<(usize, usize)>, bool), nodes: &mut Nodes) {
        let words = Env::of(ui).words::<NodeWords>();
        let hung = hung(hand);
        let still = off || at.is_some_and(|at| is_still(hand, at));
        // A corner needs a segment on both sides.
        let takes = at.filter(|at| hand.side == LayerSide::Foreground && hand.path(at.0).is_some_and(|path| !is_end(path, at.1)));
        if still || takes.is_none() {
            self.adding = false;
        }
        let mut section = Section::new("node.shapes", title_of(&hung, &words))
            .icon(HeadIcon::new("add", Icon::Plus, words.add_shape.as_str()).on(self.adding).off(still || takes.is_none()));
        if !hung.is_empty() {
            section = section.icon(HeadIcon::new("delete", Icon::Trash, words.delete_shape.as_str()).off(still));
        }
        let (mut picked, mut ran, mut apart) = (None, false, false);
        let pressed = section.empty(hung.is_empty() && !self.adding).show(ui, cx, |ui, cx| {
            if self.adding {
                picked = choices(ui, hand.font(), &words);
            }
            for one in &hung {
                ran |= ui.push_id(one.sort.list, |ui| values(ui, cx, hand, one, still, &words)).inner;
            }
            if hung.iter().any(|one| one.sort.list == CORNER.list) {
                let room = crate::places::kit::panel::one(ui);
                apart = Button::new(words.decompose_shape.as_str()).icon(Icon::Decompose).off(still).show(ui, room).clicked();
            }
        });
        // What changes a shape selects it.
        if let Some(at) = at.filter(|_| ran && !hand.selection.points.is_empty()) {
            nodes.keep(hand, at);
        }
        if apart {
            // Every master that matches, so that they stay alike.
            let layers = matched(hand);
            let steps = layers.iter().filter_map(|layer| {
                let corners: Vec<usize> =
                    hung.iter().filter(|one| one.sort.list == CORNER.list).flat_map(|one| there(hand, layer, &one.hints)).collect();
                (!corners.is_empty()).then(|| step("cornerComponent.decompose", hand.on(&layer.id, &json!({ "corners": corners }))))
            });
            cx.edit(batch(NodeWords::english().decompose_shape.as_str(), steps.collect()));
        }
        if let (Some((name, ready)), Some(at)) = (picked, takes) {
            self.adding = false;
            nodes.keep(hand, at);
            put(cx, hand, at, hung.iter().find(|one| one.sort.list == CORNER.list), (&name, ready));
        }
        match pressed {
            Some("add") => self.adding = !self.adding,
            Some("delete") => {
                if let Some(at) = at {
                    nodes.keep(hand, at);
                }
                let layers = matched(hand);
                let steps = layers.iter().flat_map(|layer| {
                    let hints: Vec<usize> = hung.iter().flat_map(|one| there(hand, layer, &one.hints)).collect();
                    (!hints.is_empty()).then(|| step("edit.delete", hand.on(&layer.id, &json!({ "hints": hints }))))
                });
                cx.edit(batch(NodeWords::english().delete_shape.as_str(), steps.collect()));
            }
            _ => {}
        }
    }
}

/// The name of a shape in the lists: one to begin with keeps its words once the font has it.
fn called<'a>(glyph: &'a str, prefix: &str, words: &'a NodeWords) -> &'a str {
    let ready = READY.iter().find(|ready| ready.glyph == glyph).map(|ready| (ready.name)(words));
    ready.unwrap_or_else(|| glyph.strip_prefix(prefix).unwrap_or(glyph))
}

/// The list behind +: the font's shapes, then the ones to begin with that it lacks. Gives the one that was pressed.
fn choices(ui: &mut Ui, font: &Font, words: &NodeWords) -> Option<(String, Option<&'static Ready>)> {
    let own = font.glyphs.iter().filter(|g| g.name.len() > PREFIX.len() && g.name.starts_with(PREFIX)).take(MOST);
    let mut all: Vec<(&str, &str, Option<&'static Ready>)> = own.map(|g| (g.name.as_str(), called(&g.name, PREFIX, words), None)).collect();
    all.extend(READY.iter().filter(|ready| font.glyph(ready.glyph).is_none()).map(|ready| (ready.glyph, (ready.name)(words), Some(ready))));
    let mut picked = None;
    long_list(ui, "node.shapes.all", SEEN * part::row(), all.len(), |ui, nth| {
        let Some((glyph, name, ready)) = all.get(nth) else { return };
        let path = ready.map_or_else(|| outline(font, glyph), |ready| ready.path().to_bez().ok());
        let paint = |ui: &Ui, room: Rect| picture(ui, room, path.as_ref());
        if let (_, Some(RowTurn::Press(_))) = Row::new(*glyph, name).paint(PICTURE, &paint).show(ui) {
            picked = Some((glyph.to_string(), *ready));
        }
    });
    picked
}

/// Hangs the shape `name` on the node `at` in every master that matches, in place of the one that hangs there; a new one is
/// mirrored where the corner is a mirrored one. One to begin with is drawn into the font first, in the same step.
fn put(cx: &mut PlaceCx<'_>, hand: &Hand, at: (usize, usize), now: Option<&Hung>, (name, ready): (&str, Option<&'static Ready>)) {
    let (id, extra) = match now {
        Some(now) => (CORNER.set, json!({ "corners": now.hints, "corner": name })),
        None => ("cornerComponent.add", json!({ "points": [[at.0, at.1]], "corner": name, "mirrored": "auto" })),
    };
    let params = everywhere(hand, extra);
    let Some(ready) = ready else {
        cx.run(id, params);
        return;
    };
    let font = hand.font();
    let drawn = ready.drawn(f64::from(font.units_per_em.max(1)));
    let mut steps = vec![step("glyph.newGlyph", json!({ "name": name }))];
    let paths = font.masters.iter().map(|m| step("path.addPath", json!({ "glyph": name, "layer": m.id, "closed": false, "nodes": drawn })));
    steps.extend(paths);
    steps.push(step(id, params));
    cx.edit(batch(NodeWords::english().add_shape.as_str(), steps));
}

/// The row of a shape that hangs, and how it sits. Returns whether a command runs.
fn values(ui: &mut Ui, cx: &mut PlaceCx<'_>, hand: &Hand, hung: &Hung, still: bool, words: &NodeWords) -> bool {
    let mut ran = false;
    let of = |extra: Value| {
        let mut all = Map::new();
        all.insert(hung.sort.list.into(), json!(hung.hints));
        if let Value::Object(extra) = extra {
            all.extend(extra);
        }
        Value::Object(all)
    };
    let glyph = hung.name.as_deref().unwrap_or_default();
    let path = outline(hand.font(), glyph);
    let paint = |ui: &Ui, room: Rect| picture(ui, room, path.as_ref());
    let icons = vec![
        HeadIcon::new("flip", Icon::MirrorAcross, words.flip.as_str()).off(still),
        HeadIcon::new("open", Icon::OpenGlyph, words.edit_shape.as_str()).off(!hung.exists),
    ];
    let name = called(glyph, hung.sort.prefix, words);
    let turn = list(ui, |ui| Row::new(hung.sort.glyph, name).paint(PICTURE, &paint).icons(icons).on(true).show(ui)).1;
    match turn {
        Some(RowTurn::Icon("flip")) => {
            ran = true;
            cx.run(hung.sort.scale, everywhere(hand, of(json!({ "flip": "horizontal" }))));
        }
        Some(RowTurn::Icon("open") | RowTurn::Open) if hung.exists => {
            if let Some(hint) = hung.hints.first() {
                cx.run("cornerComponent.editGlyph", hand.own(&json!({ "corner": hint })));
            }
        }
        _ => {}
    }
    let ([left, right], _) = pair(ui);
    let [across, up] = hung.scale;
    let fitted = hung.fit == Some(true);
    let english = NodeWords::english();
    let fields = [
        (left, (&words.scale_across, &english.scale_across), "W", "scaleX", across, still || fitted),
        (right, (&words.scale_up, &english.scale_up), "H", "scaleY", up, still),
    ];
    for (rect, (name, label), letter, key, now, off) in fields {
        let number = Number::new(name.as_str(), now).letter(letter).unit("%").range(-LARGEST..=LARGEST).off(off);
        if let Some(turn) = number.show(ui, rect) {
            ran |= matches!(turn, Turn::Put(_));
            follow(cx, label.as_str(), turn, |to| {
                // A shape without a width has no way back: the command refuses 0.
                let to = if to == 0.0 { 1.0 } else { to };
                CommandRef::with_params(hung.sort.scale, hand.own(&of(json!({ key: to }))))
            });
        }
    }
    let rect = row(ui, words.turns_with.as_str());
    let ways = [("left", &words.next_side), ("both", &words.both_sides), ("right", &words.side_before), ("none", &words.no_side)];
    let ways = ways.map(|(mode, words)| Choice::new(mode.to_string(), words.as_str()));
    if let Some(mode) = List::new(words.turns_with.as_str(), hung.mode.as_ref(), &ways).off(still).show(ui, rect) {
        ran = true;
        cx.run(hung.sort.align, everywhere(hand, of(json!({ "mode": mode }))));
    }
    if let Some(fit) = hung.fit
        && let Some(to) = switch(ui, words.fit.as_str(), Some(fit), still)
    {
        ran = true;
        cx.run("capComponent.setFit", everywhere(hand, of(json!({ "fit": to }))));
    }
    ran
}
