//! The Bitmap Glyph Editor's gestures and keys without a window: [`BitmapDriver`] takes presses,
//! drags, releases and keys in strike pixels and says what to run ([`DriverAction`]). The stroke
//! tools are [`BitmapStroke`]s ending as `bitmap.setPixels`; the Select tool (`[[tool]]
//! bitmapSelect`) picks a rectangle and runs `bitmap.editRegion` on it.
//!
//! | Select tool input | Does |
//! |---|---|
//! | drag from outside the selection | selects the rectangle from the press to the pointer |
//! | click outside the selection | drops the selection |
//! | drag from inside the selection | moves its pixels; with Alt held at the press, copies them |
//! | arrow keys | move its pixels by 1, by 10 with Shift |
//! | Delete, Backspace | clears it |
//! | Escape | gives up a drag, else drops the selection |

use glyphcraft_model::strike::{MAX_STRIKE_BITMAP_SIDE, StrikeGlyph, max_level};
use serde_json::{Value, json};

use crate::bitmap::{BitmapStroke, BitmapTool, MAX_PIXEL_COORDINATE, StrokeStart, pixel_at};
use crate::event::{Key, Modifiers};

/// Pixels an arrow key moves a selection by with Shift held.
const BIG_NUDGE: i32 = 10;

/// A tool of the Bitmap Glyph Editor that edits pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DriverTool {
    Draw(BitmapTool),
    Select,
}

impl Default for DriverTool {
    fn default() -> Self {
        DriverTool::Draw(BitmapTool::default())
    }
}

impl DriverTool {
    /// Every tool, Select first.
    pub fn all() -> impl Iterator<Item = DriverTool> {
        std::iter::once(DriverTool::Select).chain(BitmapTool::ALL.into_iter().map(DriverTool::Draw))
    }

    /// The word for the tool.
    pub fn word(self) -> &'static str {
        match self {
            DriverTool::Draw(tool) => tool.word(),
            DriverTool::Select => "select",
        }
    }

    pub fn from_word(word: &str) -> Option<DriverTool> {
        DriverTool::all().find(|t| t.word() == word)
    }

    /// The tool's inventory id.
    pub fn id(self) -> &'static str {
        match self {
            DriverTool::Draw(tool) => tool.id(),
            DriverTool::Select => "bitmapSelect",
        }
    }

    /// The tool's name in its inventory row.
    pub fn label(self) -> &'static str {
        match self {
            DriverTool::Select => "Bitmap Select",
            DriverTool::Draw(BitmapTool::Pencil) => "Bitmap Pencil",
            DriverTool::Draw(BitmapTool::Line) => "Bitmap Line",
            DriverTool::Draw(BitmapTool::Shift) => "Bitmap Shift",
            DriverTool::Draw(BitmapTool::Rectangle) => "Bitmap Rectangle",
            DriverTool::Draw(BitmapTool::FilledRectangle) => "Bitmap Filled Rectangle",
            DriverTool::Draw(BitmapTool::Ellipse) => "Bitmap Ellipse",
            DriverTool::Draw(BitmapTool::FilledEllipse) => "Bitmap Filled Ellipse",
        }
    }
}

/// The glyph's bitmap in the strike being edited, as the font has it when the input arrives.
#[derive(Clone, Copy, Debug)]
pub struct BitmapScene<'a> {
    pub glyph: &'a str,
    pub ppem: u16,
    pub depth: u8,
    pub bitmap: Option<&'a StrikeGlyph>,
}

impl BitmapScene<'_> {
    fn strike(&self) -> Value {
        json!({"ppem": self.ppem, "depth": self.depth})
    }

    /// The level of the pixel `(x, y)` from the glyph origin; 0 outside the bitmap.
    fn level_at(&self, (x, y): (i32, i32)) -> u8 {
        let Some(b) = self.bitmap else { return 0 };
        let column = i64::from(x) - i64::from(b.left);
        // Rows count from the top.
        let row = i64::from(b.bottom) + i64::from(b.height) - 1 - i64::from(y);
        match (u16::try_from(column), u16::try_from(row)) {
            (Ok(c), Ok(r)) => b.pixel(self.depth, c, r),
            _ => 0,
        }
    }
}

/// A selected rectangle of pixels: bottom-left corner from the glyph origin, and size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PixelRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl PixelRect {
    /// The rectangle with `a` and `b` as corner pixels, at most a bitmap's side from `a`.
    fn between(a: (i32, i32), b: (i32, i32)) -> PixelRect {
        let reach = i32::from(MAX_STRIKE_BITMAP_SIDE) - 1;
        let side = |a: i32, b: i32| {
            let b = b.clamp(a.saturating_sub(reach), a.saturating_add(reach));
            (a.min(b), a.max(b).saturating_sub(a.min(b)).saturating_add(1))
        };
        let ((x, width), (y, height)) = (side(a.0, b.0), side(a.1, b.1));
        PixelRect { x, y, width, height }
    }

    pub fn contains(&self, (x, y): (i32, i32)) -> bool {
        x >= self.x && x < self.x.saturating_add(self.width) && y >= self.y && y < self.y.saturating_add(self.height)
    }

    fn moved(&self, dx: i32, dy: i32) -> PixelRect {
        let to = |v: i32, d: i32| v.saturating_add(d).clamp(-MAX_PIXEL_COORDINATE, MAX_PIXEL_COORDINATE);
        PixelRect { x: to(self.x, dx), y: to(self.y, dy), ..*self }
    }

    fn json(&self) -> Value {
        json!({"x": self.x, "y": self.y, "width": self.width, "height": self.height})
    }
}

/// What the caller does with an input. A preview is `Session::begin` (when no interaction of this
/// gesture runs) and `Session::preview`.
#[derive(Clone, Debug, PartialEq)]
pub enum DriverAction {
    None,
    Preview {
        label: &'static str,
        command: &'static str,
        params: Value,
    },
    /// Keep what was last previewed.
    Commit,
    /// Drop the interaction: the bitmap is as it was before the gesture.
    Cancel,
    /// One edit of its own.
    Run {
        command: &'static str,
        params: Value,
    },
}

#[derive(Clone, Debug)]
enum Gesture {
    Stroke { stroke: BitmapStroke, glyph: String, strike: Value, previewed: bool },
    Selecting { from: (i32, i32), to: (i32, i32) },
    Moving { from: (i32, i32), to: (i32, i32), rect: PixelRect, copy: bool, glyph: String, strike: Value, previewed: bool },
}

/// The Bitmap Glyph Editor's state between inputs: the tool, the drawing level, the selection and
/// the gesture under way.
#[derive(Clone, Debug, Default)]
pub struct BitmapDriver {
    tool: DriverTool,
    /// The shade to draw with; `None` draws the strike's darkest.
    level: Option<u8>,
    /// The selection and the glyph, size and depth it was made on.
    selection: Option<(PixelRect, String, u16, u8)>,
    /// The selection before the last action that moved it, for [`BitmapDriver::refused`].
    previous: Option<(PixelRect, String, u16, u8)>,
    gesture: Option<Gesture>,
}

impl BitmapDriver {
    pub fn tool(&self) -> DriverTool {
        self.tool
    }

    /// Picks a tool, giving up the gesture and the selection when it is another one.
    pub fn set_tool(&mut self, tool: DriverTool) -> DriverAction {
        if tool == self.tool {
            return DriverAction::None;
        }
        let action = self.cancel();
        self.tool = tool;
        self.selection = None;
        action
    }

    pub fn set_level(&mut self, level: u8) {
        self.level = Some(level);
    }

    /// The level the tools draw with at `depth` bits a pixel.
    pub fn draw_level(&self, depth: u8) -> u8 {
        self.level.map_or(max_level(depth), |l| l.min(max_level(depth)))
    }

    /// The selection, if it was made on this glyph and strike.
    pub fn selection(&self, scene: &BitmapScene) -> Option<PixelRect> {
        let (rect, glyph, ppem, depth) = self.selection.as_ref()?;
        (glyph == scene.glyph && (*ppem, *depth) == (scene.ppem, scene.depth)).then_some(*rect)
    }

    fn select(&mut self, scene: &BitmapScene, rect: Option<PixelRect>) {
        self.previous = self.selection.take();
        self.selection = rect.map(|r| (r, scene.glyph.to_string(), scene.ppem, scene.depth));
    }

    /// The engine refused the last action: drops the gesture and puts the selection back. The
    /// caller drops its own interaction.
    pub fn refused(&mut self) {
        self.gesture = None;
        self.selection = self.previous.take();
    }

    /// The primary button went down at `at`, in strike pixels from the glyph origin. A press
    /// during a gesture does nothing.
    pub fn press(&mut self, scene: &BitmapScene, at: [f64; 2], mods: Modifiers) -> DriverAction {
        if self.gesture.is_some() {
            return DriverAction::None;
        }
        self.previous = self.selection.clone();
        let Some(pixel) = pixel_at(at[0], at[1]) else { return DriverAction::None };
        let has_pixels = scene.bitmap.is_some_and(|b| b.width > 0 && b.height > 0);
        match self.tool {
            DriverTool::Select => {
                self.gesture = Some(match self.selection(scene) {
                    Some(rect) if rect.contains(pixel) && has_pixels => Gesture::Moving {
                        from: pixel,
                        to: pixel,
                        rect,
                        copy: mods.alt,
                        glyph: scene.glyph.to_string(),
                        strike: scene.strike(),
                        previewed: false,
                    },
                    _ => Gesture::Selecting { from: pixel, to: pixel },
                });
                DriverAction::None
            }
            DriverTool::Draw(tool) => {
                let under = scene.level_at(pixel);
                // Alt picks the level under the pointer in a grey strike.
                if mods.alt && scene.depth > 1 {
                    self.level = Some(under.min(max_level(scene.depth)));
                    return DriverAction::None;
                }
                if tool == BitmapTool::Shift && !has_pixels {
                    return DriverAction::None;
                }
                let origin = scene.bitmap.map_or((0, 0), |b| (b.left, b.bottom));
                let start = StrokeStart { level_under: under, draw_level: self.draw_level(scene.depth), origin };
                let stroke = BitmapStroke::begin(tool, pixel, start);
                let (glyph, strike) = (scene.glyph.to_string(), scene.strike());
                let params = stroke.params(&glyph, strike.clone());
                let previewed = params.is_some();
                self.gesture = Some(Gesture::Stroke { stroke, glyph, strike, previewed });
                match params {
                    Some(params) => DriverAction::Preview { label: tool.undo_label(), command: "bitmap.setPixels", params },
                    None => DriverAction::None,
                }
            }
        }
    }

    /// The pointer moved with the button down.
    pub fn drag(&mut self, at: [f64; 2]) -> DriverAction {
        let Some(pixel) = pixel_at(at[0], at[1]) else { return DriverAction::None };
        match &mut self.gesture {
            None => DriverAction::None,
            Some(Gesture::Selecting { to, .. }) => {
                *to = pixel;
                DriverAction::None
            }
            Some(Gesture::Stroke { stroke, glyph, strike, previewed }) => {
                let before = stroke.params(glyph, strike.clone());
                stroke.extend(pixel);
                let after = stroke.params(glyph, strike.clone());
                if after == before {
                    return DriverAction::None;
                }
                *previewed = true;
                // A shift back to where it started previews the bitmap as it was.
                let params = after.unwrap_or_else(|| {
                    let (x, y) = stroke.origin();
                    json!({"glyph": glyph, "strike": strike, "origin": [x, y]})
                });
                DriverAction::Preview { label: stroke.tool().undo_label(), command: "bitmap.setPixels", params }
            }
            Some(Gesture::Moving { from, to, rect, copy, glyph, strike, previewed }) => {
                if *to == pixel {
                    return DriverAction::None;
                }
                *to = pixel;
                *previewed = true;
                let (op, label) = if *copy { ("copy", "Copy Pixels") } else { ("move", "Move Pixels") };
                let params = json!({
                    "glyph": glyph, "strike": strike, "rect": rect.json(), "op": op,
                    "dx": pixel.0.saturating_sub(from.0), "dy": pixel.1.saturating_sub(from.1),
                });
                DriverAction::Preview { label, command: "bitmap.editRegion", params }
            }
        }
    }

    /// The button came up at `at`: the actions to take, in order.
    pub fn release(&mut self, scene: &BitmapScene, at: [f64; 2]) -> Vec<DriverAction> {
        let last = self.drag(at);
        let mut actions = if last == DriverAction::None { Vec::new() } else { vec![last] };
        match self.gesture.take() {
            None => {}
            Some(Gesture::Selecting { from, to }) => {
                // A click without a drag drops the selection.
                self.select(scene, (from != to).then(|| PixelRect::between(from, to)));
            }
            Some(Gesture::Stroke { stroke, glyph, strike, previewed }) => {
                if stroke.params(&glyph, strike).is_some() {
                    actions.push(DriverAction::Commit);
                } else if previewed {
                    actions.push(DriverAction::Cancel);
                }
            }
            Some(Gesture::Moving { from, to, rect, previewed, .. }) => {
                if from != to {
                    self.select(scene, Some(rect.moved(to.0.saturating_sub(from.0), to.1.saturating_sub(from.1))));
                    actions.push(DriverAction::Commit);
                } else if previewed {
                    actions.push(DriverAction::Cancel);
                }
            }
        }
        actions
    }

    /// Gives up the gesture (Escape, a lost pointer).
    pub fn cancel(&mut self) -> DriverAction {
        match self.gesture.take() {
            Some(Gesture::Stroke { previewed: true, .. } | Gesture::Moving { previewed: true, .. }) => DriverAction::Cancel,
            _ => DriverAction::None,
        }
    }

    /// A key in the editor.
    pub fn key(&mut self, scene: &BitmapScene, key: Key, mods: Modifiers) -> DriverAction {
        if key == Key::Escape {
            if self.gesture.is_some() {
                return self.cancel();
            }
            self.selection = None;
            return DriverAction::None;
        }
        if self.gesture.is_some() || mods.cmd || mods.ctrl || mods.alt || scene.bitmap.is_none() {
            return DriverAction::None;
        }
        let Some(rect) = self.selection(scene) else { return DriverAction::None };
        let step = if mods.shift { BIG_NUDGE } else { 1 };
        let (dx, dy) = match key {
            Key::Left => (-step, 0),
            Key::Right => (step, 0),
            Key::Up => (0, step),
            Key::Down => (0, -step),
            Key::Delete | Key::Backspace => {
                self.previous = self.selection.clone();
                let params = json!({"glyph": scene.glyph, "strike": scene.strike(), "rect": rect.json(), "op": "clear"});
                return DriverAction::Run { command: "bitmap.editRegion", params };
            }
            _ => return DriverAction::None,
        };
        self.select(scene, Some(rect.moved(dx, dy)));
        let params = json!({"glyph": scene.glyph, "strike": scene.strike(), "rect": rect.json(), "op": "move", "dx": dx, "dy": dy});
        DriverAction::Run { command: "bitmap.editRegion", params }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
mod tests {
    use super::*;

    /// A 2 × 2 black bitmap at the origin of a grey strike.
    fn block() -> StrikeGlyph {
        let mut g = StrikeGlyph::empty("A", 8);
        (g.width, g.height, g.data) = (2, 2, vec![0xFF, 0xFF]);
        g
    }

    fn scene(bitmap: &StrikeGlyph) -> BitmapScene<'_> {
        BitmapScene { glyph: "A", ppem: 12, depth: 4, bitmap: Some(bitmap) }
    }

    #[test]
    fn a_selection_is_dragged_copied_nudged_and_cleared() {
        let g = block();
        let s = scene(&g);
        let mut d = BitmapDriver::default();
        d.set_tool(DriverTool::Select);
        assert_eq!(d.press(&s, [1.5, 1.5], Modifiers::NONE), DriverAction::None);
        assert!(d.release(&s, [0.5, 0.5]).is_empty());
        assert_eq!(d.selection(&s), Some(PixelRect { x: 0, y: 0, width: 2, height: 2 }));

        d.press(&s, [0.5, 0.5], Modifiers::ALT);
        let DriverAction::Preview { params, label, .. } = d.drag([3.5, 1.5]) else { panic!("no preview") };
        assert_eq!((label, params["op"].clone(), params["dx"].clone(), params["dy"].clone()), ("Copy Pixels", json!("copy"), json!(3), json!(1)));
        assert_eq!(d.release(&s, [3.5, 1.5]), vec![DriverAction::Commit]);
        assert_eq!(d.selection(&s).unwrap().x, 3);

        let DriverAction::Run { params, .. } = d.key(&s, Key::Down, Modifiers::SHIFT) else { panic!("no nudge") };
        assert_eq!((params["dx"].clone(), params["dy"].clone()), (json!(0), json!(-10)));
        assert_eq!(d.selection(&s).unwrap().y, -9);
        d.refused();
        assert_eq!(d.selection(&s).unwrap().y, 1, "a refused nudge leaves the selection");

        let DriverAction::Run { params, .. } = d.key(&s, Key::Delete, Modifiers::NONE) else { panic!("no clear") };
        assert_eq!(params["op"], json!("clear"));
        // Another glyph does not see the selection.
        assert_eq!(d.key(&BitmapScene { glyph: "B", ..s }, Key::Left, Modifiers::NONE), DriverAction::None);
        d.key(&s, Key::Escape, Modifiers::NONE);
        assert_eq!(d.selection(&s), None);
    }

    #[test]
    fn a_drag_that_comes_back_or_is_given_up_keeps_nothing() {
        let g = block();
        let s = scene(&g);
        let mut d = BitmapDriver::default();
        d.set_tool(DriverTool::Draw(BitmapTool::Shift));
        d.press(&s, [0.5, 0.5], Modifiers::NONE);
        assert!(matches!(d.drag([2.5, 0.5]), DriverAction::Preview { .. }));
        assert_eq!(d.release(&s, [0.5, 0.5]).last(), Some(&DriverAction::Cancel));
        d.press(&s, [0.5, 0.5], Modifiers::NONE);
        d.drag([2.5, 0.5]);
        assert_eq!(d.key(&s, Key::Escape, Modifiers::NONE), DriverAction::Cancel);
        assert!(d.release(&s, [2.5, 0.5]).is_empty());
    }

    #[test]
    fn alt_picks_a_grey_level_and_the_pencil_draws_with_it() {
        let mut g = block();
        g.data = vec![0x50, 0x00];
        let s = scene(&g);
        let mut d = BitmapDriver::default();
        assert_eq!(d.press(&s, [0.5, 1.5], Modifiers::ALT), DriverAction::None);
        assert_eq!(d.draw_level(4), 5);
        let DriverAction::Preview { params, .. } = d.press(&s, [1.5, 0.5], Modifiers::NONE) else { panic!("no preview") };
        assert_eq!(params["pixels"], json!([{"x": 1, "y": 0, "value": 5}]));
        assert_eq!(d.release(&s, [1.5, 0.5]), vec![DriverAction::Commit]);
    }
}
