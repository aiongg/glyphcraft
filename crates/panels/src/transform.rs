//! 20.1.9 Transform: change the selection by exact numbers. With nothing selected the whole letter is changed, in the
//! Glyphs view every selected glyph. A selected picture is changed alone, in the open drawing; it has no slant and no strokes.
//!
//! Each number says how the drawing differs from how it was when it was selected ([`Run`]), and every change is worked out
//! from there, as one step of Undo.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use egui::{Align, Layout, Rect, ScrollArea, Sense, Stroke, StrokeKind, vec2};
use glyphcraft_kit::controls::{check, fresh, icon_button, icon_toggle};
use glyphcraft_kit::engine::cmd::match_masters::compatible;
use glyphcraft_kit::engine::cmd::transform::{Measured, MetricPoint, stroke_facts};
use glyphcraft_kit::engine::model::{Anchor, Font, Glyph, Shape};
use glyphcraft_kit::engine::view_state::TransformSettings;
use glyphcraft_kit::menu::{menu_icon_words, menu_line, menu_method, menu_valued, menu_words};
use glyphcraft_kit::{Cx, Front, Label, Look, Part, Tool, Ui, Value, fill, gap, json, own, plain, sentence, size, t, told, way};

use glyphcraft_engine_core::field_text::parse_number;
use glyphcraft_tools::image::ImageGeom;
use glyphcraft_widgets::fields::{Num, not_zero, trimmed};

use crate::head::from_left;
use crate::target::{Target, side, with};

/// The square around the nine points and the side of what they lie in; a point and the chosen one.
const NINE: f32 = 58.0;
const APART: f32 = 22.0;
const POINT: f32 = 3.6;
const CHOSEN: f32 = 5.5;
/// The room at both sides, the width of a lock and the room beside it.
const EDGE: f32 = 12.0;
const LOCK: f32 = 18.0;
const BESIDE: f32 = 2.0;
/// The narrowest column of two beside each other.
const COLUMN: f32 = 76.0;
/// The narrowest menu of centers that still has the button for another click beside it.
const MENU: f32 = 140.0;
/// The narrowest menu of centers.
const FIELD: f32 = 36.0;
/// The most states a run keeps for Undo.
const KNOWN: usize = 100;
/// The most glyphs looked through for serifs.
const LOOKED: usize = 32;

/// The numbers, in the order of the rows.
const ACROSS: usize = 0;
const UP: usize = 1;
const SLANT: usize = 2;
const RISE: usize = 3;
const TURN: usize = 4;
const WIDE: usize = 5;
const HIGH: usize = 6;
const UPRIGHT: usize = 7;
const LEVEL: usize = 8;
const LENGTH: usize = 9;
const THICKNESS: usize = 10;
const COUNT: usize = 11;
type Values = [f64; COUNT];
/// What they say of a drawing as it is.
const REST: Values = [0.0, 0.0, 0.0, 0.0, 0.0, 100.0, 100.0, 100.0, 100.0, 100.0, 100.0];
/// The icon, the name and the unit of each number.
const FIELDS: [(&str, &str, &str); COUNT] = [
    ("arrows-across", "Move Right", ""),
    ("arrows-down", "Move Up", ""),
    ("slant-right", "Slant Right", "°"),
    ("slant-up", "Slant Up", "°"),
    ("rotate-cw", "Rotate Right", "°"),
    ("size-x", "Width", "\u{2009}%"),
    ("size-y", "Height", "\u{2009}%"),
    ("stem-vertical", "Upright Strokes", "\u{2009}%"),
    ("stem-horizontal", "Level Strokes", "\u{2009}%"),
    ("serif-x", "Serif Length", "\u{2009}%"),
    ("serif-y", "Serif Thickness", "\u{2009}%"),
];

/// How the strokes go with a change of size.
#[derive(Clone, Default, PartialEq)]
enum Method {
    #[default]
    Scale,
    Medial,
    /// Blended with the master of this id.
    With(String),
}

/// The changes made since a selection was taken in hand.
struct Run {
    /// The font, the glyphs and what else a number depends on.
    of: String,
    glyphs: Vec<String>,
    /// A revision at which the glyphs were as they were then.
    base: u64,
    /// The glyphs as they were then and as each change left them, with the numbers and whether a size or a stroke was among
    /// them. Undo comes back to one of these; glyphs that are like none begin a new run.
    known: Vec<(Drawings, Values, bool)>,
    /// The strokes and serifs of the first drawing as it was then.
    facts: Measured,
    serifs: bool,
}

/// Glyphs as they are at one time.
type Drawings = Vec<Option<Arc<Glyph>>>;

fn drawings(font: &Font, glyphs: &[String]) -> Drawings {
    glyphs.iter().map(|name| font.glyph(name).cloned()).collect()
}

impl Run {
    /// Which of the known states the glyphs of `font` are in.
    fn state(&self, font: &Font) -> Option<usize> {
        let like = |known: &Drawings| {
            self.glyphs.iter().zip(known).all(|(name, known)| match (font.glyph(name), known) {
                (Some(now), Some(known)) => Arc::ptr_eq(now, known) || now.layers == known.layers,
                (now, known) => now.is_none() && known.is_none(),
            })
        };
        self.known.iter().rposition(|(known, ..)| like(known))
    }
}

const POINTS: [(&str, &str); 9] = [
    ("topLeft", "Top Left"),
    ("top", "Top"),
    ("topRight", "Top Right"),
    ("left", "Left"),
    ("center", "Center"),
    ("right", "Right"),
    ("bottomLeft", "Bottom Left"),
    ("bottom", "Bottom"),
    ("bottomRight", "Bottom Right"),
];

/// The heights of the font that can stay in place, from the top.
const HEIGHTS: [(MetricPoint, &str); 7] = [
    (MetricPoint::Ascender, "Ascender"),
    (MetricPoint::CapHeight, "Cap Height"),
    (MetricPoint::XHeight, "x-Height"),
    (MetricPoint::HalfCapHeight, "Half Cap Height"),
    (MetricPoint::HalfXHeight, "Half x-Height"),
    (MetricPoint::Baseline, "Baseline"),
    (MetricPoint::Descender, "Descender"),
];
const SELECTION: &str = "Selection";
const CLICKED_NAME: &str = "Clicked Point";
const CLICKED: &str = "reference";
/// The tool whose click in the letter sets the center.
const PLACES: Tool = Tool::Rotate;

/// While the center is to be clicked in the letter.
struct Placing {
    /// The tool that comes back then.
    before: Tool,
    /// The point there was.
    old: Option<[f64; 2]>,
    /// The tool that places it is in hand.
    held: bool,
}

/// What was asked of a number.
enum Asked {
    Entered(f64),
    /// A click on its icon.
    Again,
}

/// What a row of the menu of centers stands for.
#[derive(Clone, Copy)]
enum Center {
    Selection,
    Clicked,
    Height(MetricPoint),
}

#[derive(Default)]
pub struct Transform {
    /// Whether a change is made in all masters.
    all: bool,
    /// Whether the center was chosen here; until then the Glyphs view goes about the baseline.
    chosen: bool,
    /// Whether a scale in the Glyphs view changes the advance widths as well.
    wider: bool,
    method: Method,
    /// The shares of strokes and serifs, kept for the next letter.
    shares: Option<[f64; 4]>,
    /// Whether the lock of the strokes is open, and that of the serifs closed.
    turned: Cell<[bool; 2]>,
    /// The picture whose width and height were let go of each other: selected, a picture keeps its proportions.
    stretched: RefCell<Option<String>>,
    /// The number entered last in each field, which a click on its icon does once more.
    last: [Option<f64>; COUNT],
    run: Rc<RefCell<Option<Run>>>,
    /// The session's values for this panel, as they were after the last frame.
    settings: Rc<RefCell<TransformSettings>>,
    placing: Option<Placing>,
}

/// Whether nothing but components is selected in the open letter.
fn only_components(cx: &Cx<'_>, target: &Target<'_>) -> bool {
    let (Target::Letter { layer, chosen: true, .. }, Some(tab)) = (target, cx.tab()) else { return false };
    let shapes = &tab.selection.shapes;
    !shapes.is_empty()
        && tab.selection.len() == shapes.len()
        && shapes.iter().all(|shape| matches!(layer.shapes.get(*shape), Some(Shape::Component(_))))
}

impl Part for Transform {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        self.all = glyphcraft_kit::all_masters(ui.ctx());
        let target = Target::of(cx);
        let on = target.is_some();
        let settings = self.settings.borrow().clone();
        // Letters seen side by side stand on the baseline, and stay there.
        let origin = match target {
            Some(Target::Glyphs { .. }) if !self.chosen => json!({"mode": "metrics", "metric": "baseline"}),
            _ => settings.origin_param(),
        };
        self.placed(cx, settings.point);
        if !cx.stand.picture {
            self.stretched.take();
        }
        ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(1.0, gap::s());
            let wide = (ui.available_width() - 2.0 * EDGE).max(0.0);
            ui.add_space(EDGE - gap::s());
            line(ui, NINE, |ui| {
                self.nine_points(ui, cx, &origin);
                ui.add_space(EDGE);
                ui.with_layout(way::layout(Layout::top_down(Align::Min)), |ui| {
                    ui.set_width((wide - NINE - EDGE).max(FIELD));
                    self.above(ui, cx, &origin, settings.point, on);
                });
            });
            line(ui, 1.0 + gap::s(), |ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(wide, 1.0), Sense::hover());
                ui.painter().rect_filled(rect, 0.0, Look::of(ui).edge);
            });
            self.rows(ui, cx, settings.scale_locked, &origin, target.as_ref(), wide);
            ui.add_space(EDGE);
        });
        // ⌥ is held for this panel while the pointer is in it, or while a drag that began in it goes on.
        let room = ui.max_rect();
        let held = ui.input(|input| {
            let from = if input.pointer.primary_down() { input.pointer.press_origin() } else { input.pointer.hover_pos() };
            input.modifiers.alt && from.is_some_and(|at| room.contains(at))
        });
        if self.all || held {
            glyphcraft_kit::show_every_master(ui.ctx());
        }
        // Read after what was asked above, so a value entered now is seen in the next frame.
        let (seen, ctx) = (Rc::clone(&self.settings), ui.ctx().clone());
        cx.work(move |session, _, _| {
            let now = &session.tool_state().palette.transform;
            if *seen.borrow() != *now {
                seen.borrow_mut().clone_from(now);
                ctx.request_repaint();
            }
            None
        });
    }
}

impl Transform {
    /// Whether what is done now changes all masters: the button, or ⌥. A picture belongs to one drawing.
    fn every(&self, ui: &Ui, target: &Target<'_>) -> bool {
        !matches!(target, Target::Picture { .. }) && (self.all || ui.input(|input| input.modifiers.alt))
    }

    /// Runs a command of the engine on the target, about the chosen center.
    fn turn(&self, ui: &Ui, cx: &Cx<'_>, target: Option<&Target<'_>>, origin: &Value, command: &'static str, more: Value) {
        let Some(target) = target else { return };
        let more = if self.every(ui, target) { with(more, json!({"matchLayers": true})) } else { more };
        // An aligned component stays on its anchor.
        let more = with(more, json!({"origin": origin, "keepAlignment": only_components(cx, target)}));
        cx.run(command, with(target.params(cx), more));
    }

    /// Beside the nine points: the menu of what stays in place, the two flips and the button for all masters.
    fn above(&mut self, ui: &mut Ui, cx: &Cx<'_>, origin: &Value, point: Option<[f64; 2]>, on: bool) {
        ui.spacing_mut().item_spacing = vec2(gap::xs(), gap::xs());
        let clickable = cx.tab().is_some_and(|tab| tab.open_letter().is_some());
        let again = clickable && (self.placing.is_some() || origin["mode"] == CLICKED);
        let beside = ui.available_width() >= MENU + size::control();
        ui.horizontal(|ui| {
            self.center_menu(ui, cx, origin, point, again && beside);
            if again && beside {
                self.again(ui, cx, point);
            }
        });
        ui.horizontal(|ui| {
            let target = Target::of(cx);
            let flips = [
                ("flip-horizontal", "Flip Horizontally", "transform.mirrorHorizontal"),
                ("flip-vertical", "Flip Vertically", "transform.mirrorVertical"),
            ];
            for (icon, name, command) in from_left(flips) {
                if icon_button(ui, icon, name, on) {
                    self.turn(ui, cx, target.as_ref(), origin, command, json!({}));
                }
            }
            ui.with_layout(way::from_end(Align::Center), |ui| {
                if icon_toggle(ui, "weights", "All Masters", self.all) {
                    self.all = !self.all;
                    glyphcraft_kit::set_all_masters(ui.ctx(), self.all);
                }
                if again && !beside {
                    self.again(ui, cx, point);
                }
            });
        });
    }

    /// Move, slant and rotate; a thin line; size, how the strokes go with it, strokes and serifs.
    fn rows(&mut self, ui: &mut Ui, cx: &Cx<'_>, locked: bool, origin: &Value, target: Option<&Target<'_>>, wide: f32) {
        let (values, facts, serifs) = self.seen(ui, cx, origin, target);
        let on = target.is_some();
        let two = wide >= 2.0 * COLUMN + LOCK + 2.0 * BESIDE;
        let column = if two { (wide - LOCK - 2.0 * BESIDE) / 2.0 } else { wide };
        let mut asked = None;
        // Blending a master with itself means nothing: in the one that was chosen, the other of two takes its place.
        if let (Method::With(id), Some(here)) = (&self.method, cx.master())
            && id == here
        {
            let mut others = cx.font().into_iter().flat_map(|font| font.masters.iter()).filter(|master| master.id != here);
            self.method = match (others.next(), others.next()) {
                (Some(other), None) => Method::With(other.id.clone()),
                _ => Method::Scale,
            };
        }
        let picture = match target {
            Some(Target::Picture { glyph, master, .. }) => Some(format!("{glyph} {master} {}", side(cx))),
            _ => None,
        };
        let medial = self.method == Method::Medial;
        let kept = self.method != Method::Scale && picture.is_none();
        let [strokes_apart, serifs_joined] = self.turned.get();
        let locked = if picture.is_some() { *self.stretched.borrow() != picture } else { locked };
        let linked = [locked, !strokes_apart, serifs_joined];
        // A row of one or two numbers, with a lock between them where they can go together.
        let mut row = |this: &Self, ui: &mut Ui, one: usize, other: Option<usize>, lock: Option<usize>| {
            let fields = [Some(one), other];
            let mut field = |ui: &mut Ui, at: usize| {
                let gray = match at {
                    SLANT | RISE | UPRIGHT..=THICKNESS if picture.is_some() => Some("Not for a picture"),
                    UPRIGHT | LEVEL if !kept => Some("Scale Strokes: the strokes go with the size"),
                    LENGTH | THICKNESS if !serifs => Some("No serifs"),
                    LENGTH | THICKNESS if !kept => Some("Scale Strokes: the serifs go with the size"),
                    LENGTH | THICKNESS if !medial => Some("With another master the serifs go as the two drawings have them"),
                    _ => None,
                };
                // Under Scale Strokes the four show what happens to them.
                let shown = match at {
                    UPRIGHT | LENGTH if !kept => values[WIDE].abs(),
                    LEVEL | THICKNESS if !kept => values[HIGH].abs(),
                    _ => values[at],
                };
                if let Some(new) = this.number(ui, cx, at, shown, column, on && gray.is_none(), gray, &facts) {
                    asked = Some((at, new, values[at]));
                }
            };
            if two {
                // Across stands left of up, as x and y do everywhere.
                let [first, last] = if other.is_some() { from_left(fields) } else { fields };
                line(ui, size::control(), |ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    if let Some(at) = first {
                        field(ui, at);
                    }
                    ui.add_space(BESIDE);
                    match lock {
                        Some(pair) => this.lock(ui, cx, pair, linked, on, picture.as_deref()),
                        None => ui.add_space(LOCK),
                    }
                    ui.add_space(BESIDE);
                    if let Some(at) = last {
                        field(ui, at);
                    }
                });
            } else {
                for at in fields.into_iter().flatten() {
                    line(ui, size::control(), |ui| field(ui, at));
                }
            }
        };
        row(self, ui, ACROSS, Some(UP), None);
        row(self, ui, SLANT, Some(RISE), None);
        row(self, ui, TURN, None, None);
        line(ui, 1.0 + gap::s(), |ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(wide, 1.0), Sense::hover());
            ui.painter().rect_filled(rect, 0.0, Look::of(ui).edge);
        });
        row(self, ui, WIDE, Some(HIGH), Some(0));
        if matches!(target, Some(Target::Glyphs { .. })) {
            line(ui, size::control(), |ui| {
                if let Some(wider) = check(ui, "Width too", self.wider) {
                    self.wider = wider;
                }
            });
        }
        let mut picked = None;
        line(ui, size::control(), |ui| picked = self.method_menu(ui, cx, target, wide, picture.is_none()));
        row(self, ui, UPRIGHT, Some(LEVEL), Some(1));
        row(self, ui, LENGTH, Some(THICKNESS), Some(2));

        let Some(target) = target else { return };
        let scaled = self.run.borrow().as_ref().zip(cx.font()).and_then(|(run, font)| run.known.get(run.state(font)?).map(|(.., scaled)| *scaled));
        let scaled = scaled.unwrap_or(false);
        if let Some(method) = picked.filter(|method| *method != self.method) {
            self.method = method;
            if scaled {
                self.apply(ui, cx, target, origin, values, true);
            }
        }
        if let Some((at, new, before)) = asked {
            let mut next = values;
            let new = match new {
                Asked::Entered(new) => {
                    self.last[at] = Some(new);
                    new
                }
                Asked::Again => {
                    let Some(last) = self.last[at] else { return };
                    if at >= WIDE { before * last / 100.0 } else { before + last }
                }
            };
            next[at] = new;
            let pair = match at {
                WIDE | HIGH => linked[0].then_some(if at == WIDE { HIGH } else { WIDE }),
                UPRIGHT | LEVEL => linked[1].then_some(if at == UPRIGHT { LEVEL } else { UPRIGHT }),
                LENGTH | THICKNESS => linked[2].then_some(if at == LENGTH { THICKNESS } else { LENGTH }),
                _ => None,
            };
            if let Some(pair) = pair {
                next[pair] = new;
            }
            if at >= UPRIGHT {
                self.shares = Some([next[UPRIGHT], next[LEVEL], next[LENGTH], next[THICKNESS]]);
            }
            self.apply(ui, cx, target, origin, next, scaled || at >= WIDE);
        }
    }

    /// The numbers to show, with the strokes and serifs they are shares of. A new run begins when the selection is another
    /// one, or the font was changed by something else.
    fn seen(&mut self, ui: &Ui, cx: &Cx<'_>, origin: &Value, target: Option<&Target<'_>>) -> (Values, Measured, bool) {
        let [upright, level, length, thickness] = self.shares.unwrap_or([100.0; 4]);
        let mut rest = REST;
        (rest[UPRIGHT], rest[LEVEL], rest[LENGTH], rest[THICKNESS]) = (upright, level, length, thickness);
        let (Some(doc), Some(target)) = (cx.doc(), target) else {
            *self.run.borrow_mut() = None;
            return (rest, Measured::default(), false);
        };
        let selection = cx.tab().map(|tab| {
            let s = &tab.selection;
            format!("{:?}{:?}{:?}{:?}{:?}", s.points, s.shapes, s.anchors, s.guides, s.annotations)
        });
        let of = format!("{}{}{selection:?}{origin}{}{}", doc.id, target.params(cx), self.all, side(cx));
        let font = &doc.font;
        let mut run = self.run.borrow_mut();
        if let Some(run) = run.as_mut().filter(|run| run.of == of) {
            if let Some(at) = run.state(font)
                && let Some((_, values, scaled)) = run.known.get(at)
            {
                let (values, scaled) = (*values, *scaled);
                if at == 0 {
                    run.base = doc.revision;
                }
                // Until a size or a stroke is changed, the shares are those the next change takes, so Undo brings
                // back the ones of that time.
                if !scaled {
                    self.shares = Some([values[UPRIGHT], values[LEVEL], values[LENGTH], values[THICKNESS]]);
                }
                return (values, run.facts, run.serifs);
            }
            // A drag shows its own number; the run it is part of goes on.
            if ui.input(|input| input.pointer.primary_down())
                && let Some((_, values, _)) = run.known.last()
            {
                return (*values, run.facts, run.serifs);
            }
        }
        let (glyphs, master): (Vec<String>, &str) = match target {
            Target::Letter { glyph, master, .. } | Target::Picture { glyph, master, .. } => (vec![(*glyph).to_owned()], master),
            Target::Glyphs { glyphs, master } => (glyphs.iter().cloned().collect(), master),
        };
        let looked = if matches!(target, Target::Picture { .. }) { 0 } else { LOOKED };
        let mut facts = glyphs.iter().take(looked).map(|glyph| stroke_facts(font, glyph, master, cx.side()));
        let first = facts.next().unwrap_or_default();
        let serifs = first.serif.is_some() || facts.any(|facts| facts.serif.is_some());
        let known = vec![(drawings(font, &glyphs), rest, false)];
        *run = Some(Run { of, glyphs, base: doc.revision, known, facts: first, serifs });
        (rest, first, serifs)
    }

    /// One number. Gives what was asked of it.
    #[allow(clippy::too_many_arguments)]
    fn number(&self, ui: &mut Ui, cx: &Cx<'_>, at: usize, shown: f64, width: f32, on: bool, gray: Option<&str>, facts: &Measured) -> Option<Asked> {
        let &(icon, name, unit) = FIELDS.get(at)?;
        let base = match at {
            UPRIGHT => facts.upright,
            LEVEL => facts.level,
            LENGTH => facts.serif.map(|serif| serif.0),
            THICKNESS => facts.serif.map(|serif| serif.1),
            _ => None,
        }
        .filter(|base| *base > 0.0);
        let mut tip = t(name).to_owned();
        if let Some(base) = base {
            let numbers = format!("{} → {}", trimmed(base, 0), trimmed(base * shown / 100.0, 0));
            tip = fill!("{name}: {numbers}", name = Label::from(name), numbers).shown().to_owned();
        }
        if let Some(gray) = gray {
            tip = format!("{}. {}", t(name), told(gray));
        } else if let Some(last) = self.last.get(at).copied().flatten() {
            tip = format!("{tip}\n{}", fill!("Again: {number}", number = format!("{}{unit}", trimmed(last, 2))));
        }
        let again = Cell::new(false);
        let mut field = Num::new(name, shown).icon(icon).decimals(2).tip(own(&tip)).enabled(on).again(&again);
        if !unit.is_empty() {
            field = field.unit(unit);
        }
        if at >= UPRIGHT {
            field = field.between(1.0, 1000.0);
        }
        // `144 u` is a thickness in units.
        if let Some(base) = base {
            field = field.words(move |typed| {
                let typed = typed.trim();
                match typed.strip_suffix('u') {
                    Some(units) => parse_number(units.trim()).ok().map(|units| units / base * 100.0),
                    None => parse_number(typed.trim_end_matches('%').trim()).ok(),
                }
            });
        }
        let entered = field.show(ui, width);
        let entered = if at == WIDE || at == HIGH || at >= UPRIGHT { not_zero(cx, name, entered) } else { entered };
        match entered {
            Some(new) => Some(Asked::Entered(new)),
            None => (again.get() && on).then_some(Asked::Again),
        }
    }

    /// Puts the drawings back as they were when the run began, and changes them by `values`.
    fn apply(&self, ui: &Ui, cx: &Cx<'_>, target: &Target<'_>, origin: &Value, values: Values, scaled: bool) {
        let Some(base) = self.run.borrow().as_ref().map(|run| run.base) else { return };
        let every = self.every(ui, target);
        // An aligned component stays on its anchor.
        let shared = json!({"origin": origin, "keepAlignment": only_components(cx, target), "matchLayers": every});
        let named = with(target.params(cx), shared);
        let glyphs: Vec<String> = match target {
            Target::Letter { glyph, .. } | Target::Picture { glyph, .. } => vec![(*glyph).to_owned()],
            Target::Glyphs { glyphs, .. } => glyphs.iter().cloned().collect(),
        };
        let mut ops: Vec<(&'static str, Value)> = Vec::new();
        let sized = values[WIDE] != 100.0 || values[HIGH] != 100.0;
        let picture = matches!(target, Target::Picture { .. });
        let strokes = match &self.method {
            _ if picture => None,
            Method::Scale => None,
            Method::Medial => Some(json!({"method": "medialAxis", "upright": values[UPRIGHT] / 100.0, "level": values[LEVEL] / 100.0,
                "serifLength": values[LENGTH] / 100.0, "serifThickness": values[THICKNESS] / 100.0})),
            Method::With(id) => Some(json!({"method": "master", "master": id, "upright": values[UPRIGHT] / 100.0, "level": values[LEVEL] / 100.0})),
        };
        let thinner = match self.method {
            _ if picture => false,
            Method::Scale => false,
            Method::Medial => values[UPRIGHT..].iter().any(|share| *share != 100.0),
            Method::With(_) => values[UPRIGHT] != 100.0 || values[LEVEL] != 100.0,
        };
        if scaled && (sized || thinner) {
            let whole = matches!(target, Target::Glyphs { .. });
            let mut params = with(named.clone(), json!({"x": values[WIDE], "y": values[HIGH], "width": whole && self.wider}));
            if let Some(strokes) = strokes {
                params = with(params, json!({"strokes": strokes}));
            }
            // A turned picture is sized along its own sides: across them it would lean.
            let turned = self.turned_picture(target).filter(|_| values[WIDE] != values[HIGH]);
            let turn = |command| turned.map(|angle| (command, with(named.clone(), json!({"angle": angle}))));
            ops.extend(turn("transform.rotateClockwise"));
            ops.push(("transform.scale", params));
            ops.extend(turn("transform.rotateCounterclockwise"));
        }
        for (at, command) in [(SLANT, "transform.slantRight"), (RISE, "transform.slantUp"), (TURN, "transform.rotateClockwise")] {
            if values[at] != 0.0 {
                ops.push((command, with(named.clone(), json!({"angle": values[at]}))));
            }
        }
        let shift = (values[ACROSS] != 0.0 || values[UP] != 0.0).then(|| moves(cx, target, every, values[ACROSS], values[UP]));
        ops.extend(shift.into_iter().flatten().map(|params| ("selection.move", params)));
        let run = Rc::clone(&self.run);
        cx.work(move |session, _, _| {
            let done = session.one_step("Transform", |session| {
                session.execute("transform.restart", &json!({"from": base, "glyphs": glyphs}))?;
                let mut said = None;
                // All of them go about the point the first one went about.
                let mut about: Option<Value> = None;
                for (command, params) in &ops {
                    let params = match &about {
                        Some(point) if *command != "selection.move" => with(params.clone(), json!({"origin": point})),
                        _ => params.clone(),
                    };
                    let reply = session.execute(command, &params)?;
                    if !every {
                        about = about.or_else(|| reply.get("origin").cloned());
                    }
                    said = said.or_else(|| left_out(&reply));
                }
                Ok(said)
            });
            match done {
                Ok(said) => {
                    if let (Some(run), Ok(doc)) = (run.borrow_mut().as_mut(), session.doc()) {
                        let now = drawings(&doc.font, &run.glyphs);
                        // The first is the glyphs as they were, which stays.
                        match run.state(&doc.font) {
                            Some(0) => {}
                            Some(at) => {
                                run.known.remove(at);
                                run.known.push((now, values, scaled));
                            }
                            None => run.known.push((now, values, scaled)),
                        }
                        if run.known.len() > KNOWN {
                            run.known.remove(1);
                        }
                    }
                    said
                }
                Err(error) => Some(plain(&error)),
            }
        });
    }

    /// How far the picture was turned when the run began, if that was not straight.
    fn turned_picture(&self, target: &Target<'_>) -> Option<f64> {
        let Target::Picture { master, side, .. } = target else { return None };
        let run = self.run.borrow();
        let (glyphs, ..) = run.as_ref()?.known.first()?;
        let layer = glyphs.first()?.as_ref()?.layers.iter().find(|layer| layer.id == *master)?;
        ImageGeom::new(layer.image_on(*side)?, None).angle().filter(|angle| *angle != 0.0)
    }

    /// The menu of how the strokes go with the size. Gives the row picked.
    fn method_menu(&self, ui: &mut Ui, cx: &Cx<'_>, target: Option<&Target<'_>>, wide: f32, on: bool) -> Option<Method> {
        let here = cx.master();
        let others: Vec<_> = cx.font().map(|font| font.masters.iter().filter(|m| Some(m.id.as_str()) != here).collect()).unwrap_or_default();
        let (icon, words): (&str, Label<'_>) = match &self.method {
            _ if !on => ("scale-up", "Scale Strokes".into()),
            Method::Scale => ("scale-up", "Scale Strokes".into()),
            Method::Medial => ("medial-axis", "Medial Axis".into()),
            Method::With(id) => {
                let master = cx.font().and_then(|font| font.masters.iter().find(|m| m.id == *id));
                ("weights-behind", master.map_or_else(|| "With Another Master".into(), |master| fill!("With {name}", name = master.name)))
            }
        };
        let picked = Cell::new(None);
        let rows = Cell::new(0);
        menu_icon_words(ui, "Strokes", icon, words, wide, on, |ui| {
            rows.set(rows.get() + 1);
            if menu_method(ui, "scale-up", "Scale Strokes", self.method == Method::Scale, None) {
                picked.set(Some(0));
            }
            if menu_method(ui, "medial-axis", "Medial Axis", self.method == Method::Medial, None) {
                picked.set(Some(1));
            }
            for (at, master) in others.iter().enumerate() {
                let why = unmatched(cx, target, &master.id);
                let on = self.method == Method::With(master.id.clone());
                if menu_method(ui, "weights-behind", fill!("With {name}", name = master.name), on, why.as_deref()) {
                    picked.set(Some(at + 2));
                }
            }
        });
        match picked.get()? {
            0 => Some(Method::Scale),
            1 => Some(Method::Medial),
            at => others.get(at - 2).map(|master| Method::With(master.id.clone())),
        }
    }

    /// The narrow button between two numbers that can go together: 0 the sizes, 1 the strokes, 2 the serifs. A `picture` has
    /// only the sizes, and a state of its own.
    fn lock(&self, ui: &mut Ui, cx: &Cx<'_>, pair: usize, linked: [bool; 3], on: bool, picture: Option<&str>) {
        let on = on && (pair == 0 || picture.is_none());
        let locked = linked.get(pair).copied().unwrap_or(false);
        let tip = if locked { "Unlink" } else { "Link" };
        let (icon, name) = (if locked { "link" } else { "link-broken" }, ["Size", "Strokes", "Serifs"].get(pair).copied().unwrap_or(""));
        let (rect, response) = ui.allocate_exact_size(vec2(LOCK, size::control()), if on { Sense::click() } else { Sense::hover() });
        response.widget_info(|| {
            let words = fill!("{name}: {text}", name = Label::from(tip), text = Label::from(name));
            egui::WidgetInfo::labeled(egui::Role::Button, on, words.shown())
        });
        let look = Look::of(ui);
        if on && response.hovered() {
            ui.painter().rect_filled(rect, size::RADIUS, look.hover);
        }
        glyphcraft_kit::icons::paint(ui.painter(), rect.center(), icon, size::ICON, if on { look.icon } else { look.edge });
        if on && response.clicked() && fresh(ui) {
            match pair {
                0 if picture.is_some() => *self.stretched.borrow_mut() = picture.filter(|_| locked).map(str::to_owned),
                0 => cx.run("transform.setScaleLock", json!({"locked": !locked})),
                _ => {
                    let mut turned = self.turned.get();
                    if let Some(turned) = turned.get_mut(pair - 1) {
                        *turned = !*turned;
                    }
                    self.turned.set(turned);
                }
            }
        }
        response.on_hover_text(t(tip));
    }

    /// The nine points of the selection's box. The one that stays in place is filled; all are pale while something else
    /// does.
    fn nine_points(&mut self, ui: &mut Ui, cx: &Cx<'_>, origin: &Value) {
        let (square, _) = ui.allocate_exact_size(vec2(NINE, NINE), Sense::hover());
        let look = Look::of(ui);
        let used = origin["mode"] == "box" && self.placing.is_none();
        let pale = |colour: egui::Color32| if used { colour } else { colour.gamma_multiply(0.35) };
        let frame = Rect::from_center_size(square.center(), vec2(2.0 * APART, 2.0 * APART));
        ui.painter().rect_stroke(frame, 0.0, Stroke::new(1.0, pale(look.quiet)), StrokeKind::Middle);
        let chosen = origin["boxPoint"].as_str().filter(|_| used);
        for (at, (point, name)) in POINTS.iter().enumerate() {
            let middle = square.center() + vec2((at % 3) as f32 - 1.0, (at / 3) as f32 - 1.0) * APART;
            let response = ui.interact(Rect::from_center_size(middle, vec2(APART, APART)), ui.scope_id().with(point), Sense::click());
            let on = chosen == Some(*point);
            response.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, t(name)));
            let colour = if on || response.hovered() { look.text } else { pale(look.quiet) };
            ui.painter().circle_filled(middle, if on { CHOSEN } else { POINT }, colour);
            if response.clicked() && fresh(ui) {
                self.placing = None;
                self.chosen = true;
                cx.run("transform.setOrigin", json!({"mode": "box", "boxPoint": point}));
            }
            response.on_hover_text(t(name));
        }
    }

    /// Once the center is clicked, the tool one had before comes back; picking another tool gives the click up.
    fn placed(&mut self, cx: &Cx<'_>, point: Option<[f64; 2]>) {
        let Some(placing) = &mut self.placing else { return };
        if cx.tool() == PLACES {
            placing.held = true;
            if point != placing.old {
                let before = placing.before;
                self.placing = None;
                cx.desk(move |_, stand| stand.tool = before);
            }
        } else if placing.held {
            self.placing = None;
        }
    }

    /// The button that lets one click another point.
    fn again(&mut self, ui: &mut Ui, cx: &Cx<'_>, point: Option<[f64; 2]>) {
        if icon_toggle(ui, "origin-point", "Click Another Point", self.placing.is_some()) {
            self.place(cx, point);
        }
    }

    /// The menu of what stays in place, with the heights of the master and their values; `room` leaves room for a button
    /// beside it.
    fn center_menu(&mut self, ui: &mut Ui, cx: &Cx<'_>, origin: &Value, point: Option<[f64; 2]>, room: bool) {
        let clickable = cx.tab().is_some_and(|tab| tab.open_letter().is_some());
        let mode = if self.placing.is_some() { CLICKED } else { origin["mode"].as_str().unwrap_or("box") };
        let height = MetricPoint::parse(origin["metric"].as_str().unwrap_or("")).filter(|_| mode == "metrics");
        let shown = match height {
            Some(height) => HEIGHTS.iter().find(|(h, _)| *h == height).map_or(SELECTION, |(_, name)| *name),
            None if mode == CLICKED => CLICKED_NAME,
            None => SELECTION,
        };
        let width = ui.available_width() - if room { size::control() + gap::xs() } else { 0.0 };
        let master = cx.font().zip(cx.master()).and_then(|(font, id)| Some((font, font.masters.iter().find(|m| m.id == id)?)));
        let picked = Cell::new(None);
        menu_words(ui, "Center", shown, width.max(FIELD), |ui| {
            let selection = mode != CLICKED && height.is_none();
            if menu_valued(ui, SELECTION, selection, "") {
                picked.set(Some(Center::Selection));
            }
            // Without a letter to click in, only a point clicked before can be the center.
            if (point.is_some() || clickable) && menu_valued(ui, CLICKED_NAME, mode == CLICKED, "") {
                picked.set(Some(Center::Clicked));
            }
            menu_line(ui);
            for (metric, name) in HEIGHTS {
                let value = master.map(|(font, master)| trimmed(metric.height(font, master), 1).replace('-', "−")).unwrap_or_default();
                if menu_valued(ui, name, height == Some(metric), own(value)) {
                    picked.set(Some(Center::Height(metric)));
                }
            }
        });
        self.chosen |= picked.get().is_some();
        match picked.get() {
            Some(Center::Selection) => {
                self.placing = None;
                cx.run("transform.setOrigin", json!({"mode": "box"}));
            }
            Some(Center::Height(metric)) => {
                self.placing = None;
                cx.run("transform.setOrigin", json!({"mode": "metrics", "metric": metric.name()}));
            }
            Some(Center::Clicked) if point.is_some() => cx.run("transform.setOrigin", json!({"mode": CLICKED})),
            Some(Center::Clicked) => self.place(cx, point),
            None => {}
        }
    }

    /// The next click in the letter is the center: a click with the Rotate tool, which is in hand until then.
    fn place(&mut self, cx: &Cx<'_>, old: Option<[f64; 2]>) {
        cx.say("Click the center in the letter");
        let now = cx.tool();
        // These two set the center with a click already.
        if matches!(now, Tool::Rotate | Tool::Scale) {
            return;
        }
        let before = if now == Tool::Text { Tool::Select } else { now };
        self.placing = Some(Placing { before, old, held: false });
        cx.desk(move |desk, stand| {
            stand.tool = PLACES;
            if now == Tool::Text
                && let Front::Tab(id) = stand.front
                && let Some(tab) = desk.tab_mut(id)
            {
                tab.leave_text();
            }
        });
    }
}

/// A row `height` high, in from the edge.
fn line(ui: &mut Ui, height: f32, add: impl FnOnce(&mut Ui)) {
    ui.allocate_ui_with_layout(vec2(ui.available_width(), height), way::from_start(Align::Center), |ui| {
        ui.set_min_height(height);
        ui.add_space(EDGE);
        add(ui);
    });
}

/// What `selection.move` is given to move the selection, the whole letter or every selected glyph.
fn moves(cx: &Cx<'_>, target: &Target<'_>, every: bool, dx: f64, dy: f64) -> Vec<Value> {
    match target {
        Target::Letter { layer, chosen, .. } => {
            let mut params = with(target.params(cx), json!({"dx": dx, "dy": dy, "matchLayers": every}));
            if !chosen {
                let parts = layer.parts(cx.side());
                params = with(params, everything(parts.shapes, parts.anchors));
            }
            vec![params]
        }
        Target::Picture { .. } => vec![with(target.params(cx), json!({"dx": dx, "dy": dy}))],
        // Whole glyphs need not match: with all masters each of their drawings is moved by itself.
        Target::Glyphs { glyphs, master } => glyphs
            .iter()
            .filter_map(|name| Some((name, cx.font()?.glyph(name)?)))
            .flat_map(|(name, glyph)| {
                let taken = glyph.layers.iter().filter(move |layer| if every { layer.is_source_layer() } else { layer.id == *master });
                taken.filter(|layer| !(layer.shapes.is_empty() && layer.anchors.is_empty())).map(move |layer| {
                    let all = everything(&layer.shapes, &layer.anchors);
                    with(json!({"glyph": name, "layer": layer.id, "dx": dx, "dy": dy}), all)
                })
            })
            .collect(),
    }
}

/// What a reply says a change of size left as it was, or changed less than asked.
fn left_out(reply: &Value) -> Option<String> {
    let first = |key: &str| reply.get(key).and_then(Value::as_array).and_then(|list| Some((list.first()?, list.len())));
    let name = |one: &Value| one.get("glyph").and_then(Value::as_str).unwrap_or("").to_owned();
    let why = |one: &Value| sentence(one.get("reason").and_then(Value::as_str).unwrap_or(""));
    if let Some((one, count)) = first("skipped") {
        let (name, why, more) = (name(one), why(one), count.saturating_sub(1));
        return Some(match more {
            0 => format!("Left as it is: {name}. {why}"),
            _ => format!("Left as it is: {name} and {more} more. {why}"),
        });
    }
    if let Some((one, count)) = first("narrow") {
        let (name, why, more) = (name(one), why(one), count.saturating_sub(1));
        return Some(match more {
            0 => format!("The width stays: {name}. {why}"),
            _ => format!("The width stays: {name} and {more} more. {why}"),
        });
    }
    let (one, count) = first("thinned")?;
    let share = trimmed(one.get("share").and_then(Value::as_f64).unwrap_or(0.0) * 100.0, 0);
    let (name, more) = (name(one), count.saturating_sub(1));
    Some(match more {
        0 => format!("Strokes changed less than asked, or the outline would bend or cross itself: {name} got {share} %"),
        _ => format!("Strokes changed less than asked, or the outline would bend or cross itself: {name} got {share} % and {more} more"),
    })
}

/// Why none of the drawings can be blended with the master `other`.
fn unmatched(cx: &Cx<'_>, target: Option<&Target<'_>>, other: &str) -> Option<String> {
    let (font, target) = (cx.font()?, target?);
    let (glyphs, master): (Vec<&str>, &str) = match target {
        Target::Letter { glyph, master, .. } | Target::Picture { glyph, master, .. } => (vec![glyph], master),
        Target::Glyphs { glyphs, master } => (glyphs.iter().map(String::as_str).collect(), master),
    };
    let matches = |name: &&str| {
        let Some(glyph) = font.glyph(name) else { return false };
        glyph.layer(master).zip(glyph.layer(other)).is_some_and(|(a, b)| compatible(a, b))
    };
    if glyphs.iter().any(matches) {
        return None;
    }
    let what = match glyphs.as_slice() {
        [one] => format!("The drawing of {one} does not match"),
        _ => "None of the drawings matches".to_owned(),
    };
    Some(what)
}

/// Every shape and anchor of a drawing, as `selection.move` names them.
fn everything(shapes: &[Shape], anchors: &[Anchor]) -> Value {
    let shapes: Vec<usize> = (0..shapes.len()).collect();
    let anchors: Vec<&str> = anchors.iter().map(|anchor| anchor.name.as_str()).collect();
    json!({"shapes": shapes, "anchors": anchors})
}
