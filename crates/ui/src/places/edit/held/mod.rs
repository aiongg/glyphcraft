//! What is held on the canvas, in Properties: a point, a handle, a corner, a line, a part or a mark place, with what one
//! can change about it.
//!
//! | Module | Holds |
//! |---|---|
//! | [`point`] | corner or smooth, line or curve, start, join, open; X, Y, W, H; handles; mirror and turn |
//! | [`corner`] | sharp, round, ink trap, open, loop, with a size that can be dragged |
//! | [`attach`] | the font's own corners, caps, segments and brushes |
//! | [`line`] | thickness, height, position, join and ends of a path drawn as a line |
//! | [`part`] | scale, slant, angle, following, lock and the properties of a part |
//! | [`mark`] | the name and the place of a mark place |
//!
//! What a thing *is* goes to every weight, because weights whose drawings differ in it no longer blend. *Numbers* are those
//! of the held weight, unless the switch for every weight is on (`shell::every_weight`): then the other weights change with
//! it, or a line says that they do not. Corner or smooth does not hinder blending: it goes to every weight while points move there too.

mod attach;
mod corner;
mod line;
mod mark;
mod part;
mod point;
#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::rc::Rc;

use craft::ui::contract::Entry;
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use egui::{Align, Align2, Layout, Rect, Response, Sense, Stroke, Ui, WidgetInfo, pos2, vec2};
use glyphcraft_model::{Font, Glyph, Layer, LayerSide, Path, Shape};
use glyphcraft_tools::{Item, Selection};
use serde_json::{Map, Value, json};

use self::point::Points;
use crate::app::GlyphCraftApp;
use crate::app::models::palette::InfoBoxModel;
use crate::panels::{info_box_guide, info_box_hoi, info_box_image, info_box_ps_hint, info_box_tt};
use crate::places::PlaceCx;
use crate::places::edit::drawing::pane::{back_to_paper, one_weight, value};
use crate::places::edit::drawing::{Draw, DrawWords};
use crate::places::kit::controls::focus_ring;
use crate::places::kit::{self, Icon, icon, number, press_on, say};
use crate::places::tokens::{Look, font, gap, size};

craft::ui::words! {
    /// The words of what is held.
    pub struct HeldWords {
        corner: "glyphcraftHeld.corner" = "Corner point";
        smooth: "glyphcraftHeld.smooth" = "Smooth point";
        to_line: "glyphcraftHeld.toLine" = "Straight line";
        to_curve: "glyphcraftHeld.toCurve" = "Curve";
        start: "glyphcraftHeld.start" = "Start point";
        join_ends: "glyphcraftHeld.joinEnds" = "Join ends";
        open: "glyphcraftHeld.open" = "Open here";
        handles: "glyphcraftHeld.handles" = "{count} handles";
        measured_from: "glyphcraftHeld.measuredFrom" = "Measured from";
        together: "glyphcraftHeld.together" = "Width with height";
        distance: "glyphcraftHeld.distance" = "Distance";
        /// Captions before the length and the angle of a handle: at the two ends of a curve, and on the two sides of a point.
        at_start: "glyphcraftHeld.atStart" = "Start";
        at_end: "glyphcraftHeld.atEnd" = "End";
        before: "glyphcraftHeld.before" = "Before";
        after: "glyphcraftHeld.after" = "After";
        /// The names of those two fields; `{which}` is one of the captions.
        handle_length: "glyphcraftHeld.handleLength" = "{which}: handle length";
        handle_angle: "glyphcraftHeld.handleAngle" = "{which}: handle angle";
        /// The kinds of corners.
        sharp: "glyphcraftHeld.sharp" = "Sharp corner";
        round: "glyphcraftHeld.round" = "Round corner";
        trap: "glyphcraftHeld.trap" = "Ink trap";
        open_corner: "glyphcraftHeld.openCorner" = "Open corner";
        loop_corner: "glyphcraftHeld.loopCorner" = "Loop corner";
        corner_size: "glyphcraftHeld.cornerSize" = "Corner size";
        /// The section with the font's own corners, caps, segments and brushes.
        font_parts: "glyphcraftHeld.fontParts" = "Corners and ends";
        own_corner: "glyphcraftHeld.ownCorner" = "Corner";
        own_cap: "glyphcraftHeld.ownCap" = "Cap";
        own_segment: "glyphcraftHeld.ownSegment" = "Segment";
        own_brush: "glyphcraftHeld.ownBrush" = "Brush";
        none: "glyphcraftHeld.none" = "None";
        turns_with: "glyphcraftHeld.turnsWith" = "Turns with";
        next_side: "glyphcraftHeld.nextSide" = "Next side";
        both_sides: "glyphcraftHeld.bothSides" = "Both sides";
        side_before: "glyphcraftHeld.sideBefore" = "Side before";
        no_side: "glyphcraftHeld.noSide" = "No side";
        fit: "glyphcraftHeld.fit" = "Fit to width";
        /// A path drawn as a line.
        height: "glyphcraftHeld.height" = "Height";
        place: "glyphcraftHeld.place" = "Position";
        place_percent: "glyphcraftHeld.placePercent" = "Position %";
        left: "glyphcraftHeld.left" = "Left";
        center: "glyphcraftHeld.center" = "Center";
        right: "glyphcraftHeld.right" = "Right";
        other: "glyphcraftHeld.other" = "Other";
        join: "glyphcraftHeld.join" = "Join";
        miter: "glyphcraftHeld.miter" = "Pointed";
        bevel: "glyphcraftHeld.bevel" = "Cut";
        round_join: "glyphcraftHeld.roundJoin" = "Round";
        round_full: "glyphcraftHeld.roundFull" = "Fully round";
        line_start: "glyphcraftHeld.lineStart" = "Start";
        line_end: "glyphcraftHeld.lineEnd" = "End";
        round_inset: "glyphcraftHeld.roundInset" = "Round, inside";
        straight_cut: "glyphcraftHeld.straightCut" = "Level";
        cut_along: "glyphcraftHeld.cutAlong" = "Level with";
        automatic: "glyphcraftHeld.automatic" = "Automatic";
        filled: "glyphcraftHeld.filled" = "Filled";
        left_width: "glyphcraftHeld.leftWidth" = "Left of point";
        right_width: "glyphcraftHeld.rightWidth" = "Right of point";
        even_width: "glyphcraftHeld.evenWidth" = "Same as line";
        /// A part.
        for_you: "glyphcraftHeld.forYou" = "Placed for you. Press to move it by hand.";
        by_hand: "glyphcraftHeld.byHand" = "Placed by hand. Press to have it placed for you.";
        /// Of several parts, or in several weights: `{names}` are the weights that differ from the rest.
        some_for_you: "glyphcraftHeld.someForYou" = "Some of them are placed for you. Press to have all placed for you.";
        by_hand_in: "glyphcraftHeld.byHandIn" = "Placed by hand in {names}, for you in the others. Press to have it placed for you in all.";
        for_you_in: "glyphcraftHeld.forYouIn" = "Placed for you in {names}, by hand in the others. Press to have it placed for you in all.";
        /// The steps in the history.
        place_by_hand: "glyphcraftHeld.placeByHand" = "Place by hand";
        place_for_you: "glyphcraftHeld.placeForYou" = "Place automatically";
        lock: "glyphcraftHeld.lock" = "Lock";
        reset: "glyphcraftHeld.reset" = "Reset";
        scale_across: "glyphcraftHeld.scaleAcross" = "Width %";
        scale_down: "glyphcraftHeld.scaleDown" = "Height %";
        slant: "glyphcraftHeld.slant" = "Slant";
        angle: "glyphcraftHeld.angle" = "Angle";
        hangs_on: "glyphcraftHeld.hangsOn" = "Hangs on";
        flatten: "glyphcraftHeld.flatten" = "Flatten";
        drawn_from: "glyphcraftHeld.drawnFrom" = "Drawn from";
        smart_value: "glyphcraftHeld.smartValue" = "Change {name}";
        /// A mark place.
        name: "glyphcraftHeld.name" = "Name";
        usual_names: "glyphcraftHeld.usualNames" = "Usual names";
        rename: "glyphcraftHeld.rename" = "Rename mark place";
        guide_more: "glyphcraftHeld.guideMore" = "More of the guide";
        more: "glyphcraftHeld.more" = "More";
    }
}

/// What a field shows while the things held differ.
const MIXED: &str = "–";
/// The room between two fields of a row, where a sign fits, and that of the name of a field in it.
const BETWEEN: f32 = 18.0;
const NAME: f32 = 15.0;
/// The widest a field or a choice at the end of a row gets, and the most it takes of the row.
const FIELD: f32 = 104.0;
const PART: f32 = 0.55;
/// The width of a button of a row of signs: narrower than one of the options row, so that a row holds four at 168 points.
const SIGN: f32 = 28.0;

/// What the section keeps from pass to pass.
#[derive(Default)]
pub struct Held {
    cut: Option<corner::Cut>,
    /// The corner made earlier whose size is changing, as it was, and the size it has now.
    resized: Option<(corner::Earlier, f64)>,
    sizes: corner::Sizes,
    kin: Option<attach::Kin>,
    /// The field for a position between left, center and right is open.
    percent: bool,
    /// The mark place that is getting another name, and the name: it is held again once the font has it.
    renamed: Option<(String, String)>,
}

/// What is held, and where.
struct Here<'a> {
    font: &'a Font,
    glyph: &'a Glyph,
    layer: &'a Layer,
    side: LayerSide,
    selection: &'a Selection,
    info: &'a InfoBoxModel,
    words: &'a HeldWords,
    draw: &'a DrawWords,
}

impl<'a> Here<'a> {
    fn path(&self, shape: usize) -> Option<&'a Path> {
        self.layer.parts(self.side).path(shape)
    }

    /// `extra` with the address of the layer `layer`.
    fn on(&self, layer: &str, extra: &Value) -> Value {
        let mut params = Map::new();
        params.insert("glyph".into(), json!(self.glyph.name));
        params.insert("layer".into(), json!(layer));
        if self.side == LayerSide::Background {
            params.insert("side".into(), json!("background"));
        }
        if let Value::Object(extra) = extra {
            params.extend(extra.clone());
        }
        Value::Object(params)
    }

    /// `extra` with the address of the drawing that shows.
    fn own(&self, extra: &Value) -> Value {
        self.on(&self.layer.id, extra)
    }

    /// Whether a change of what a thing is goes to every weight: a sketch, a version or a color layer stands for itself.
    fn every(&self) -> bool {
        self.layer.is_master_layer() && self.side == LayerSide::Foreground
    }

    /// The drawing that shows, and with [`Here::every`] those of the other weights that `fits` takes.
    fn drawings(&self, fits: impl Fn(&Layer) -> bool) -> Vec<&'a Layer> {
        let mut out = vec![self.layer];
        if self.every() {
            let glyph = self.glyph;
            let others = self.font.masters.iter().filter_map(|m| glyph.layer(&m.id)).filter(|l| l.id != self.layer.id);
            out.extend(others.filter(|l| fits(l)));
        }
        out
    }

    /// `drawings` in which every one of `shapes` has the points it has here.
    fn alike(&self, shapes: &BTreeSet<usize>) -> Vec<&'a Layer> {
        let same = |a: &Path, b: &Path| {
            a.closed == b.closed && a.nodes.len() == b.nodes.len() && a.nodes.iter().zip(&b.nodes).all(|(a, b)| a.kind == b.kind)
        };
        self.drawings(|layer| shapes.iter().all(|i| layer.path(*i).zip(self.layer.path(*i)).is_some_and(|(a, b)| same(a, b))))
    }

    /// `id` with `extra` on each of `layers`, as one undo step called `label`.
    fn each(&self, label: &str, layers: &[&Layer], id: &str, extra: &Value) -> CommandRef {
        batch(label, layers.iter().map(|layer| step(id, self.on(&layer.id, extra))).collect())
    }
}

fn step(command: &str, params: Value) -> Value {
    json!({ "command": command, "params": params })
}

fn batch(label: &str, steps: Vec<Value>) -> CommandRef {
    CommandRef::with_params("command.batch", json!({ "label": label, "steps": steps }))
}

/// A field for a number in `rect`; `None` as `now` says that the things held differ. Returns the number that was entered.
fn entered(ui: &mut Ui, cx: &mut PlaceCx<'_>, rect: Rect, name: &str, now: Option<f64>, unit: &str, here: &Here<'_>) -> Option<f64> {
    let text = now.map(|n| format!("{}{unit}", number(n))).unwrap_or_default();
    let mixed = if now.is_none() { MIXED } else { "" };
    let id = cx.slot.with(("held", ui.scope_id(), name));
    let typed = kit::typed_number(ui, rect, id, name, &text, mixed, false);
    back_to_paper(ui, cx, &typed);
    let text = typed.entered?;
    let text = text.trim();
    let entered = value(text.strip_suffix(unit).unwrap_or(text));
    if entered.is_none() {
        cx.say(here.draw.no_number.as_str());
    }
    entered
}

/// [`entered`] with a short name before the field.
fn cell(ui: &mut Ui, cx: &mut PlaceCx<'_>, rect: Rect, name: &str, now: Option<f64>, here: &Here<'_>) -> Option<f64> {
    say(ui, rect.left_center(), Align2::LEFT_CENTER, name, font(size::SMALL), Look::of(ui).quiet);
    entered(ui, cx, Rect::from_min_max(pos2(rect.left() + NAME, rect.top()), rect.max), name, now, "", here)
}

/// A short name and a number one can only read, in `rect`.
fn read(ui: &Ui, rect: Rect, name: &str, now: Option<f64>) {
    let look = Look::of(ui);
    say(ui, rect.left_center(), Align2::LEFT_CENTER, name, font(size::SMALL), look.quiet);
    let text = now.map_or_else(|| MIXED.to_string(), number);
    say(ui, pos2(rect.left() + NAME + gap::S, rect.center().y), Align2::LEFT_CENTER, &text, font(size::TEXT), look.quiet);
}

/// A row for two fields, and the room between them.
fn cells(ui: &mut Ui) -> ([Rect; 2], Rect) {
    let row = ui.allocate_space(vec2(ui.available_width(), size::control())).1;
    let half = ((row.width() - BETWEEN) / 2.0).max(0.0);
    let left = Rect::from_min_size(row.min, vec2(half, row.height()));
    let right = Rect::from_min_size(pos2(row.right() - half, row.top()), left.size());
    ([left, right], Rect::from_min_max(left.right_top(), right.left_bottom()))
}

/// A row with its name at the start. Returns the room at its end, for what is there.
fn row(ui: &mut Ui, name: &str) -> Rect {
    let row = ui.allocate_space(vec2(ui.available_width(), size::control())).1;
    ui.add_space(gap::XS);
    let wide = FIELD.min(row.width() * PART);
    kit::lay_line(ui, row.left_center(), name, font(size::TEXT), Look::of(ui).text, row.width() - wide - gap::XS);
    Rect::from_min_max(pos2(row.right() - wide, row.top()), row.max)
}

/// A row with a number. Returns the one that was entered.
fn number_row(ui: &mut Ui, cx: &mut PlaceCx<'_>, name: &str, now: Option<f64>, unit: &str, here: &Here<'_>) -> Option<f64> {
    let room = row(ui, name);
    entered(ui, cx, room, name, now, unit, here)
}

/// A row with a choice; `None` as `now` says that the things held differ. Returns what was picked, when it is another one.
fn choice<T: craft::behavior::Value>(ui: &mut Ui, name: &str, now: Option<&T>, choices: Vec<(T, String)>) -> Option<T> {
    let room = row(ui, name);
    let mut entries: Vec<Entry<Option<T>>> = Vec::with_capacity(choices.len() + 1);
    if now.is_none() {
        entries.push(Entry::new(None, MIXED.to_string()));
    }
    entries.extend(choices.into_iter().map(|(value, words)| Entry::new(Some(value), words)));
    let shown = now.cloned();
    let picked =
        kit::part(ui, room, ("choice", name), Layout::left_to_right(Align::Center), |ui| kit::pick(ui, name, &shown, &entries, room.width()));
    picked.flatten().filter(|picked| Some(picked) != now)
}

/// A button of a row of signs. `on` is `None` for one that does something, and whether it is on for a state.
fn sign(ui: &mut Ui, icon: Icon, name: &str, on: Option<bool>, enabled: bool) -> bool {
    sign_of(ui, icon, name, (on, false), enabled)
}

/// [`sign`] for something it does, with a hint that says more than its name.
pub(in crate::places) fn sign_told(ui: &mut Ui, icon: Icon, name: &str, tip: &str, enabled: bool) -> bool {
    drawn_sign(ui, icon, (name, tip), (None, false), enabled)
}

/// [`sign`]; `half` for a state that is on for some of what it says.
fn sign_of(ui: &mut Ui, icon: Icon, name: &str, state: (Option<bool>, bool), enabled: bool) -> bool {
    drawn_sign(ui, icon, (name, name), state, enabled)
}

fn drawn_sign(ui: &mut Ui, icon: Icon, (name, tip): (&str, &str), (on, half): (Option<bool>, bool), enabled: bool) -> bool {
    let rect = ui.allocate_space(vec2(SIGN, size::control())).1;
    let id = ui.scope_id().with(("sign", name));
    let look = Look::of(ui);
    let lit = on == Some(true);
    let response = match on {
        Some(on) => press_on(ui, rect, id, name, enabled, on),
        None => kit::press(ui, rect, id, name, enabled),
    };
    if lit || (enabled && response.hovered()) {
        ui.painter().rect_filled(rect, look.radius, if lit { look.soft } else { look.hover });
    }
    if half {
        ui.painter().rect_filled(Rect::from_min_max(rect.center_top(), rect.max), look.radius, look.soft);
    }
    focus_ring(ui, &response, rect, look);
    let colour = if lit || half { look.hold } else { look.icon };
    icon::paint(ui.painter(), rect, icon, size::icon(), if enabled || lit { colour } else { colour.gamma_multiply(0.35) });
    response.on_hover_text(tip).clicked() && enabled
}

/// Signs beside each other, in as many rows as they need.
pub(in crate::places) fn signs<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 2.0);
        add(ui)
    })
    .inner
}

/// What dragging a slider gave.
#[derive(Default)]
struct Slid {
    to: Option<f64>,
    /// The button went up: the change is whole.
    done: bool,
}

/// A slider in `rect`.
fn slide(ui: &Ui, rect: Rect, name: &str, now: f64, (low, high): (f64, f64)) -> Slid {
    let look = Look::of(ui);
    let response: Response = ui.interact(rect, ui.scope_id().with(("slide", name)), Sense::click_and_drag());
    let (from, to) = (f64::from(rect.left()) + 7.0, f64::from(rect.right()) - 7.0);
    let mut out = Slid { to: None, done: response.drag_stopped() || response.clicked() };
    let mut shown = now;
    if let Some(at) = response.interact_pointer_pos()
        && (response.dragged() || response.clicked())
        && to > from
    {
        shown = low + (high - low) * ((f64::from(at.x) - from) / (to - from)).clamp(0.0, 1.0);
        out.to = Some(shown).filter(|to| to.is_finite() && *to != now);
    }
    response.widget_info(|| WidgetInfo::slider(true, shown, name));
    let part = if high > low { ((shown - low) / (high - low)).clamp(0.0, 1.0) } else { 0.0 };
    ui.painter().rect_filled(Rect::from_center_size(rect.center(), vec2(rect.width(), 3.0)), 2.0, look.track);
    let edge = if response.hovered() || response.dragged() { look.hold } else { look.quiet };
    ui.painter().circle(pos2((from + (to - from) * part) as f32, rect.center().y), 7.0, look.paper, Stroke::new(1.5, edge));
    let _ = response.on_hover_text(name);
    out
}

/// A row with a slider and a field beside it: the slider gives steps of `step`, the field any number.
fn slider_row(ui: &mut Ui, cx: &mut PlaceCx<'_>, name: &str, now: Option<f64>, range: (f64, f64), step: f64, here: &Here<'_>) -> Slid {
    let row = ui.allocate_space(vec2(ui.available_width(), size::control())).1;
    let wide = (FIELD / 2.0).min(row.width() * PART);
    let track = Rect::from_min_max(row.min, pos2(row.right() - wide - gap::S, row.bottom()));
    let mut out = slide(ui, track, name, now.unwrap_or(range.0), range);
    if step > 0.0 {
        out.to = out.to.map(|to| (to / step).round() * step).filter(|to| Some(*to) != now);
    }
    let field = Rect::from_min_max(pos2(row.right() - wide, row.top()), row.max);
    if let Some(to) = entered(ui, cx, field, name, now, "", here) {
        out = Slid { to: Some(to), done: true };
    }
    out
}

impl Held {
    /// Nothing one can take back is open any more.
    pub fn settle(&mut self) {
        self.cut = None;
        self.resized = None;
    }

    /// The sections of what is held in `layer` of `glyph`.
    pub fn show(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, glyph: &Glyph, layer: &Layer) {
        let (words, draw) = (Env::of(ui).words::<HeldWords>(), Env::of(ui).words::<DrawWords>());
        let doc = Rc::clone(&cx.view.doc);
        let side = if cx.old_window().view.edit_background { LayerSide::Background } else { LayerSide::Foreground };
        if let Some((_, name)) = self.renamed.take_if(|(_, name)| layer.parts(side).anchor(name).is_some()) {
            cx.old_window().tools.selection = Selection::from_items([Item::Anchor(name)]);
        }
        let selection = cx.old_window().tools.selection.clone();
        // Something else is held by now.
        self.renamed.take_if(|(was, _)| !selection.is_empty() && !selection.anchors.contains(was));
        let info = InfoBoxModel::clone(&cx.old_window().models.palette.info_box);
        let here = Here { font: &doc.font, glyph, layer, side, selection: &selection, info: &info, words: &words, draw: &draw };
        if let Some(guide) = &info.guide
            && selection.len() == 1
            && !selection.guides.is_empty()
        {
            Draw::guide(ui, cx, guide, &draw);
            cx.folded_section(ui, "guideMore", words.guide_more.as_str(), |ui, cx| {
                airy(ui);
                let GlyphCraftApp { sent, .. } = cx.old_window();
                info_box_guide::view(ui, guide, sent);
            });
            return;
        }
        self.follow(ui, cx, &here);
        let points = Points::of(&here);
        self.thing(ui, cx, &here, &points);
        if self.cut.is_none() {
            self.attached(ui, cx, &here, &points);
            self.line(ui, cx, &here, &points);
            self.part(ui, cx, &here);
        }
        mark::context(ui, cx);
        old(ui, cx, &here);
    }
}

/// What only the box of the window with panels can say and set: a placed picture, hints, how a point moves between
/// weights.
fn old(ui: &mut Ui, cx: &mut PlaceCx<'_>, here: &Here<'_>) {
    let info = here.info;
    // A point that moves straight between the weights has nothing to say; its tool bends the way.
    let bent = info.hoi.as_ref().filter(|b| b.kind != "linear");
    if info.image.is_none() && info.ps_hint.is_none() && info.tt.is_none() && bent.is_none() {
        return;
    }
    cx.section(ui, "heldMore", here.words.more.as_str(), None, false, |ui, cx| {
        if info.image.is_some() || info.ps_hint.is_some() {
            one_weight(ui, cx, "image.setTransform", |w| &w.alone);
        }
        airy(ui);
        let GlyphCraftApp { sent, .. } = cx.old_window();
        if let Some(b) = &info.tt {
            info_box_tt::view(ui, b, sent);
        }
        if let Some(b) = &info.image {
            info_box_image::view(ui, b, sent);
        }
        if let Some(b) = &info.ps_hint {
            info_box_ps_hint::view(ui, b, sent);
        }
        if let Some(b) = bent {
            info_box_hoi::view(ui, b, None, sent);
        }
    });
}

/// craft's controls stand apart, which a pane of a place leaves to its rows.
fn airy(ui: &mut Ui) {
    ui.spacing_mut().item_spacing = vec2(gap::S, gap::S);
}

/// The paths among the shapes `shapes` of `layer`.
fn paths(layer: &Layer, shapes: &[usize]) -> bool {
    shapes.iter().all(|i| matches!(layer.shapes.get(*i), Some(Shape::Path(_))))
}
