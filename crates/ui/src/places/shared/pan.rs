//! Moving and zooming the letters on the paper by hand, the same in every place that shows them large.
//!
//! A place works out where its letters usually stand. [`Pan::read`] takes the wheel, the trackpad and a drag with Space, the
//! hand or the middle button, [`Pan::go`] the commands of the View menu, and [`Pan::place`] says where the letters stand after
//! them. All that hangs on the [`Stage`] follows: numbers, bands, handles and what a press hits.
//!
//! Edit has an eye of its own (`edit::eye`), and the canvas of the family under its drawing tools.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::RangeInclusive;

use craft::ui::runtime::keys;
use egui::{Context, CursorIcon, Key, Modifiers, Order, PointerButton, Pos2, Rect, Response, Ui, Vec2, pos2, vec2};

use super::line::Stage;
use crate::places::{PlaceCx, Press};

/// At least so much of the letters stays on the paper, in points.
const KEEP: f32 = 48.0;
/// The part of a list that Page Up and Page Down go on by.
const PAGE: f32 = 0.9;

/// What a view command asks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Move {
    In,
    Out,
    /// The usual view.
    Back,
    /// All there is.
    All,
    /// One font unit in a point.
    Actual,
    /// A view given in numbers, for the letter open on the canvas of Edit.
    To(Aim),
}

/// A view in numbers: places are points of the edited letter in its font units, `y` up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Aim {
    /// So many points for a font unit, with `center` in the middle of the paper when it is given.
    Zoom { zoom: f64, center: Option<[f64; 2]> },
    /// The rectangle `[x, y, width, height]` fills the paper.
    Rect([f64; 4]),
    /// What is given of the place stands in the middle of the paper; then all moves by so many points, right and down.
    Scroll { x: Option<f64>, y: Option<f64>, by: [f64; 2] },
}

/// Why a place did not carry out a view command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Off {
    /// It has no view for this command.
    NoView,
    /// The command is about a letter or a line, and none is there.
    NoLetter,
    /// The command is about another letter than the one that is open.
    OtherLetter,
    /// Something lies over the whole canvas.
    Covered,
    /// So many commands wait already for a letter that is on its way.
    Full(usize),
}

impl std::fmt::Display for Off {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Off::NoView => f.write_str("Edit does not show"),
            Off::NoLetter => f.write_str("no glyph is open on the canvas of Edit"),
            Off::OtherLetter => f.write_str("Edit did not open the glyph this is about"),
            Off::Covered => f.write_str("the large view of the kerning groups covers the canvas of Edit"),
            Off::Full(many) => write!(f, "{many} view commands wait already for the glyph that is being opened"),
        }
    }
}

impl Aim {
    /// Whether it names a place in the letter.
    pub fn names_place(self) -> bool {
        !matches!(self, Aim::Zoom { center: None, .. } | Aim::Scroll { x: None, y: None, .. })
    }

    /// Whether nothing of the view before is left in it.
    pub fn is_whole(self) -> bool {
        matches!(self, Aim::Zoom { center: Some(_), .. } | Aim::Rect(_))
    }
}

impl Move {
    /// Whether it names a place in the letter that is open.
    pub fn names_place(self) -> bool {
        matches!(self, Move::To(aim) if aim.names_place())
    }

    /// The factor of one step in or out; `None` for the others.
    pub fn factor(self) -> Option<f32> {
        let step = crate::shell::view::ZOOM_STEP as f32;
        match self {
            Move::In => Some(step),
            Move::Out => Some(1.0 / step),
            Move::Back | Move::All | Move::Actual | Move::To(_) => None,
        }
    }
}

/// The sizes of the letters in a place, as its slider has them.
pub struct Sizes {
    pub range: RangeInclusive<f32>,
    /// The size at which a font unit takes a point.
    pub actual: f32,
}

/// The letters as they usually stand.
pub struct Scene {
    pub stage: Stage,
    /// The size `stage` was made for.
    pub size: f32,
    /// A place on the line that stands still while the view stays, in font units.
    pub mark: f64,
    /// The letters on the paper, and the held one ([`key`]).
    pub text: u64,
    pub held: u64,
    /// From where to where all of it reaches, and the held letter, in font units along the line.
    pub all: (f64, f64),
    pub letter: (f64, f64),
    /// How far it reaches over and under the baseline.
    pub high: f64,
    pub low: f64,
}

/// Tells one thing from another in a [`Scene`].
pub fn key(of: impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    of.hash(&mut hasher);
    hasher.finish()
}

/// What was on the paper in the last pass.
#[derive(Clone, Copy)]
struct Shown {
    text: u64,
    held: u64,
    size: f32,
    scale: f32,
    /// Where the mark usually stands.
    mark: Pos2,
}

/// A drag that moves the view.
#[derive(Clone, Copy)]
struct Drag {
    button: PointerButton,
    from: Pos2,
    off: Vec2,
}

/// What a command of the View menu goes by: letters in cells as they last stood on the paper.
#[derive(Clone, Copy)]
struct Seen {
    /// The point a zoom keeps in place: under the pointer, or the middle of the paper.
    at: Pos2,
    /// That point from the middle of its cell.
    kept: Vec2,
    /// [`Sizes::actual`].
    actual: f32,
}

/// The view of one place.
#[derive(Default)]
pub struct Pan {
    /// How far the letters stand from their usual place, in points.
    off: Vec2,
    /// The person moved or zoomed the view, and it stays as it is.
    moved: bool,
    /// The hand tool is on.
    hand: bool,
    drag: Option<Drag>,
    /// Space was held as the button went down.
    armed: bool,
    /// Presses are for the view in this pass, not for the letters.
    busy: bool,
    /// The scroll under way began with Alt, and zooms to its end.
    alt: bool,
    seen: Option<Seen>,
    /// The point a zoom of this pass keeps in place.
    at: Option<Pos2>,
    shown: Option<Shown>,
}

/// The pointer over the bare paper `rect`: no menu, dialog or panel lies between.
fn over(ui: &Ui, rect: Rect) -> Option<Pos2> {
    let at = ui.input(|i| i.pointer.latest_pos()).filter(|p| rect.contains(*p))?;
    let modal = crate::dialogs::windows::modal_open(ui.ctx());
    let covered = ui.ctx().layer_id_at(at).is_some_and(|l| l.order != Order::Background);
    (!modal && !covered).then_some(at)
}

/// How much a pinch over the paper, or the wheel with Cmd or Ctrl, zooms in this pass.
pub fn pinch(ui: &Ui, rect: Rect) -> Option<f32> {
    over(ui, rect)?;
    let by = ui.input(|i| i.zoom_delta());
    (by != 1.0 && by.is_finite() && by > 0.0).then_some(by)
}

/// Whether Space is down. egui's own list of the keys that are down lacks one that the canvas of the drawing tools took.
pub fn space(ctx: &Context) -> bool {
    keys::key_down(ctx, craft::keymap::Key::Space)
}

/// Page Up and Page Down scroll the list `ui` stands in, while no field has the keyboard.
pub fn pages(ui: &Ui, cx: &PlaceCx<'_>) {
    let paper = cx.slot.with("canvas");
    let elsewhere = crate::dialogs::windows::modal_open(ui.ctx()) || ui.ctx().memory(|m| m.focused().is_some_and(|id| id != paper));
    if !cx.active || elsewhere {
        return;
    }
    let by = ui.input(|i| i.num_presses(Key::PageUp) as f32 - i.num_presses(Key::PageDown) as f32);
    if by != 0.0 {
        ui.scroll_with_delta(vec2(0.0, by * ui.clip_rect().height() * PAGE));
    }
}

/// `off` changed as little as needed for `KEEP` points of `from..to`, moved by it, to stay inside `low..high`.
fn keep(off: f32, (from, to): (f32, f32), (low, high): (f32, f32)) -> f32 {
    let (least, most) = (low + KEEP - to, high - KEEP - from);
    if least <= most { off.clamp(least, most) } else { off }
}

/// Whether some of `from..to` shows inside `low..high`.
fn shows((from, to): (f32, f32), (low, high): (f32, f32)) -> bool {
    to.min(high) - from.max(low) >= KEEP.min(to - from)
}

impl Pan {
    /// The person moved or zoomed the view.
    pub fn moved(&self) -> bool {
        self.moved
    }

    /// Presses and drags are for the view: the place leaves its letters alone.
    pub fn busy(&self) -> bool {
        self.busy
    }

    /// Carries out a command of the View menu for letters in cells ([`Pan::place_cells`]), at once: about the pointer, or the
    /// middle of the paper without it. A zoom changes `size`. One to the actual size does nothing before the letters stood on
    /// the paper.
    pub fn go(&mut self, what: Move, size: &mut f32, range: &RangeInclusive<f32>, usual: f32) {
        let by = match what {
            Move::Back | Move::All => {
                self.back();
                *size = usual;
                return;
            }
            Move::Actual => self.seen.map(|seen| seen.actual / *size),
            Move::In | Move::Out => what.factor(),
            // Only Edit has a letter open that the numbers are of.
            Move::To(_) => None,
        };
        let Some(by) = by.filter(|by| by.is_finite() && *by > 0.0) else { return };
        let (was, off) = (*size, self.off);
        self.zoom(size, by, range);
        if *size != was && was > 0.0 {
            let kept = self.seen.map_or(Vec2::ZERO, |seen| seen.kept);
            self.off = kept + (off - kept) * (*size / was);
            // A drag under way goes on from there.
            if let Some(drag) = &mut self.drag {
                drag.off += self.off - off;
            }
        }
    }

    /// Makes `size` so many times as large, within `range`. A size that is outside already goes no further out.
    fn zoom(&mut self, size: &mut f32, by: f32, range: &RangeInclusive<f32>) {
        self.take(size);
        *size = (*size * by).clamp(range.start().min(*size), range.end().max(*size));
    }

    /// Other letters come up, in the usual view.
    pub fn begin(&mut self) {
        self.back();
        self.seen = None;
    }

    /// H takes the hand up and puts it down, Escape puts it down. `true` when the key was for the hand.
    pub fn key(&mut self, press: Press) -> bool {
        if press.mods != Modifiers::NONE {
            return false;
        }
        match press.key {
            Key::H => {
                if !press.repeat {
                    self.hand = !self.hand;
                }
                true
            }
            Key::Escape if self.hand => {
                self.hand = false;
                true
            }
            _ => false,
        }
    }

    /// Goes back to the usual view.
    pub fn back(&mut self) {
        self.off = Vec2::ZERO;
        self.moved = false;
        self.at = None;
        self.shown = None;
    }

    /// From now on the view is the person's. It begins at the size that shows, which a place may have made smaller
    /// than its slider says.
    fn take(&mut self, size: &mut f32) {
        if !self.moved {
            self.moved = true;
            if let Some(shown) = self.shown.filter(|s| s.size.is_finite() && s.size > 0.0) {
                *size = shown.size;
            }
        }
    }

    /// Reads what the person does to the view in this pass, before the place lays its letters out. `space` says that
    /// Space is held and is the place's. A zoom changes `size`.
    pub fn read(&mut self, ui: &Ui, canvas: &Response, space: bool, size: &mut f32, sizes: &Sizes) {
        self.at = None;
        let here = over(ui, canvas.rect);
        let speed = ui.ctx().options(|o| o.input_options.scroll_zoom_speed);
        let (scroll, zoom, alt) = ui.input(|i| (i.smooth_scroll_delta(), i.zoom_delta(), i.modifiers.alt));
        let (pointer, origin, pressed, down) =
            ui.input(|i| (i.pointer.latest_pos(), i.pointer.press_origin(), i.pointer.primary_pressed(), i.pointer.any_down()));

        // A drag is the view's by what was held as it began; Space may go up before the button does.
        self.armed |= pressed && space && here.is_some();
        let hand = space || self.hand || self.armed;
        for button in [PointerButton::Middle, PointerButton::Primary] {
            if self.drag.is_none()
                && (button == PointerButton::Middle || hand)
                && canvas.drag_started_by(button)
                && let Some(from) = origin
            {
                self.take(size);
                self.drag = Some(Drag { button, from, off: self.off });
            }
        }
        if let (Some(drag), Some(to)) = (self.drag, pointer)
            && (canvas.dragged_by(drag.button) || canvas.drag_stopped_by(drag.button))
        {
            self.off = drag.off + (to - drag.from);
        }
        self.busy = hand || self.drag.is_some();
        if self.drag.is_some() {
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        } else if hand && here.is_some() {
            ui.ctx().set_cursor_icon(CursorIcon::Grab);
        }
        if !down {
            self.drag = None;
            self.armed = false;
        }

        // A scroll that began with Alt goes on zooming while it runs out, as egui has it for Cmd and Ctrl.
        self.alt = scroll != Vec2::ZERO && (self.alt || alt);
        let mut by = None;
        if let Some(at) = here {
            if zoom != 1.0 {
                by = Some((at, zoom));
            } else if self.alt {
                by = Some((at, (speed * (scroll.x + scroll.y)).exp()));
            } else if scroll != Vec2::ZERO {
                self.take(size);
                self.off += scroll;
            }
        }
        if let Some((at, by)) = by.filter(|(_, by)| by.is_finite() && *by > 0.0) {
            let was = *size;
            self.zoom(size, by, &sizes.range);
            if *size != was {
                self.at = Some(at);
            }
        }
        // Without the pointer on the paper the letters grow where they stand.
        self.seen = Some(Seen { at: here.unwrap_or(canvas.rect.center()), kept: Vec2::ZERO, actual: sizes.actual });
    }

    /// Where the letters of `scene` stand on `paper`. A view the person moved stays: through edits, another weight and
    /// another size. Another letter stands as far from its usual place as the one before, unless it would be out of
    /// sight there.
    pub fn place(&mut self, paper: Rect, scene: &Scene) -> Stage {
        let Stage { origin, scale } = scene.stage;
        let mark = scene.stage.point(scene.mark, 0.0);
        if !self.moved {
            self.off = Vec2::ZERO;
        } else if let Some(was) = self.shown.filter(|s| s.text == scene.text && s.scale > 0.0) {
            // The mark stays where it is; at another size it goes away from the point that is kept.
            let now = was.mark + self.off;
            let kept = self.at.unwrap_or(pos2(paper.center().x, now.y));
            self.off = kept + (now - kept) * (scale / was.scale) - mark;
        }
        let across = |(from, to): (f64, f64)| {
            let (from, to) = (scene.stage.x(from), scene.stage.x(to));
            (from.min(to), from.max(to))
        };
        let up = (scene.stage.point(0.0, scene.high).y, scene.stage.point(0.0, scene.low).y);
        let (wide, tall) = ((paper.left(), paper.right()), (paper.top(), paper.bottom()));
        if self.shown.is_some_and(|s| s.held != scene.held) {
            let letter = across(scene.letter);
            let seen = shows((letter.0 + self.off.x, letter.1 + self.off.x), wide) && shows((up.0 + self.off.y, up.1 + self.off.y), tall);
            if !seen {
                self.off = Vec2::ZERO;
            }
        }
        if self.moved {
            self.off = vec2(keep(self.off.x, across(scene.all), wide), keep(self.off.y, up, tall));
        }
        if !self.off.is_finite() {
            self.off = Vec2::ZERO;
        }
        self.follow();
        self.shown = Some(Shown { text: scene.text, held: scene.held, size: scene.size, scale, mark });
        Stage { origin: origin + self.off, scale }
    }

    /// A drag goes on from where a zoom left the view.
    fn follow(&mut self) {
        if let (Some(at), Some(drag)) = (self.at, self.drag.as_mut()) {
            (drag.from, drag.off) = (at, self.off);
        }
    }

    /// For letters in cells beside each other, which all move and zoom alike: takes the zoom from `was` to `zoom`, about
    /// the pointer's place in its cell. `middle` gives the middle of the cell at a point; `room` is a cell and `all` what
    /// stands in it at the usual size, both from its middle.
    pub fn place_cells(&mut self, (was, zoom): (f32, f32), room: Rect, all: Rect, middle: impl Fn(Pos2) -> Option<Pos2>) {
        if let Some(seen) = &mut self.seen {
            seen.kept = middle(seen.at).map_or(Vec2::ZERO, |middle| seen.at - middle);
        }
        if !self.moved {
            self.off = Vec2::ZERO;
            return;
        }
        if was > 0.0 && zoom != was {
            let kept = self.at.and_then(|at| Some(at - middle(at)?)).unwrap_or(Vec2::ZERO);
            self.off = kept + (self.off - kept) * (zoom / was);
        }
        let along = |low: f32, high: f32| (low * zoom, high * zoom);
        self.off.x = keep(self.off.x, along(all.left(), all.right()), (room.left(), room.right()));
        self.off.y = keep(self.off.y, along(all.top(), all.bottom()), (room.top(), room.bottom()));
        if !self.off.is_finite() {
            self.off = Vec2::ZERO;
        }
        self.follow();
    }

    /// Where the letter of a cell stands that is usually at `stage`, `middle` being the middle of the cell.
    pub fn in_cell(&self, stage: Stage, middle: Pos2, zoom: f32) -> Stage {
        if self.moved { Stage { origin: middle + (stage.origin - middle) * zoom + self.off, scale: stage.scale * zoom } } else { stage }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAPER: Rect = Rect { min: pos2(0.0, 0.0), max: pos2(800.0, 600.0) };

    /// A letter 500 units wide, in the middle of the paper as the places have it.
    fn scene(letter: &str, size: f32, width: f64) -> Scene {
        let scale = size / 1000.0;
        let stage = Stage { origin: pos2(400.0 - width as f32 * scale / 2.0, 300.0), scale };
        Scene { stage, size, mark: 0.0, text: key(letter), held: key(letter), all: (0.0, width), letter: (0.0, width), high: 740.0, low: -260.0 }
    }

    fn moved(off: Vec2) -> Pan {
        let mut pan = Pan::default();
        let _ = pan.place(PAPER, &scene("n", 300.0, 500.0));
        (pan.moved, pan.off) = (true, off);
        pan
    }

    #[test]
    fn a_zoom_keeps_the_point_under_the_pointer() {
        let mut pan = moved(vec2(60.0, -30.0));
        let before = pan.place(PAPER, &scene("n", 300.0, 500.0));
        let at = pos2(500.0, 200.0);
        pan.at = Some(at);
        let after = pan.place(PAPER, &scene("n", 900.0, 500.0));
        assert_eq!(after.scale, 0.9);
        let there = |s: &Stage| ((at - s.origin) / s.scale).round();
        assert_eq!(there(&before), there(&after));
    }

    #[test]
    fn an_edit_leaves_the_view_where_it_is() {
        let mut pan = moved(vec2(60.0, -30.0));
        let before = pan.place(PAPER, &scene("n", 300.0, 500.0));
        let after = pan.place(PAPER, &scene("n", 300.0, 540.0));
        assert!((before.origin - after.origin).length() < 0.01, "{before:?} {after:?}");
    }

    #[test]
    fn some_of_the_letters_stays_on_the_paper_and_another_letter_out_of_sight_comes_back() {
        let mut pan = moved(vec2(9_000.0, 9_000.0));
        let far = pan.place(PAPER, &scene("n", 300.0, 500.0));
        assert_eq!(far.origin.x, 800.0 - KEEP);
        assert!((far.point(0.0, 740.0).y - (600.0 - KEEP)).abs() < 0.01);
        pan.off = vec2(-9_000.0, 0.0);
        let next = pan.place(PAPER, &scene("o", 300.0, 500.0));
        assert_eq!(next.origin, scene("o", 300.0, 500.0).stage.origin);
        pan.off = vec2(100.0, 0.0);
        let near = pan.place(PAPER, &scene("h", 300.0, 500.0));
        assert_eq!(near.origin.x, scene("h", 300.0, 500.0).stage.origin.x + 100.0);
    }

    #[test]
    fn letters_in_cells_zoom_about_the_pointer_in_its_cell() {
        let (mut pan, middle) = (moved(vec2(10.0, 0.0)), pos2(200.0, 300.0));
        let (room, all) = (Rect::from_center_size(Pos2::ZERO, vec2(400.0, 600.0)), Rect::from_center_size(Pos2::ZERO, vec2(200.0, 300.0)));
        let usual = Stage { origin: pos2(120.0, 400.0), scale: 0.4 };
        let (before, at) = (pan.in_cell(usual, middle, 1.0), pos2(260.0, 250.0));
        pan.at = Some(at);
        pan.place_cells((1.0, 2.0), room, all, |_| Some(middle));
        let after = pan.in_cell(usual, middle, 2.0);
        let there = |s: &Stage| ((at - s.origin) / s.scale).round();
        assert_eq!((there(&before), after.scale), (there(&after), 0.8));
    }

    /// Of two commands in one pass the second goes on from the first, also while the view is dragged.
    #[test]
    fn a_command_zooms_at_once_about_the_point_the_last_pass_had() {
        let (mut pan, middle, at) = (moved(vec2(10.0, 0.0)), pos2(200.0, 300.0), pos2(260.0, 250.0));
        let (room, all) = (Rect::from_center_size(Pos2::ZERO, vec2(400.0, 600.0)), Rect::from_center_size(Pos2::ZERO, vec2(200.0, 300.0)));
        let usual = Stage { origin: pos2(120.0, 400.0), scale: 0.4 };
        let (mut size, range) = (1.0, 0.25..=20.0);
        pan.go(Move::Actual, &mut size, &range, 1.0);
        assert_eq!(size, 1.0, "nothing was measured yet");
        pan.seen = Some(Seen { at, kept: Vec2::ZERO, actual: 2.5 });
        pan.place_cells((1.0, 1.0), room, all, |_| Some(middle));
        pan.drag = Some(Drag { button: PointerButton::Primary, from: at, off: pan.off });
        let there = |s: &Stage| ((at - s.origin) / s.scale).round();
        let before = there(&pan.in_cell(usual, middle, 1.0));
        for (what, then) in [(Move::In, Move::In.factor().unwrap()), (Move::Actual, 2.5)] {
            pan.go(what, &mut size, &range, 1.0);
            assert!((size - then).abs() < 0.001, "{what:?}: {size}");
            assert_eq!(there(&pan.in_cell(usual, middle, size)), before, "{what:?}");
            assert_eq!(pan.drag.map(|drag| drag.off), Some(pan.off), "{what:?}");
        }
        pan.go(Move::Back, &mut size, &range, 1.0);
        assert_eq!((size, pan.moved, pan.off), (1.0, false, Vec2::ZERO));
    }
}
