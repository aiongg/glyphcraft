//! The strokes of the letter at one height: how thick they are, whether they fit the font, and making them so.

use std::sync::Arc;

use craft::behavior::kurbo::{BezPath, PathEl, Point, Shape as _};
use craft::ui::runtime::env::Env;
use egui::{Align2, Color32, Stroke, Ui, pos2};
use glyphcraft_model::Font;
use serde_json::{Value, json};

use super::numbers::{Edited, Label, Typing};
use super::{Draw, DrawWords};
use crate::canvas::camera::Camera;
use crate::places::PlaceCx;
use crate::places::kit::number;
use crate::places::shared::scripts::straight;
use crate::places::tokens::Look;

/// The height the strokes are measured at, as a part of the letter's height.
const AT: f64 = 0.42;
/// A stretch wider than this part of the em is a bar or a whole letter, not a stem.
const WIDEST: f64 = 0.3;
/// How far a line may lie beside its curve, in font units, and the most lines of an outline that is measured.
const TOLERANCE: f64 = 0.5;
const MAX_LINES: usize = 50_000;
/// A stem fits the font when it differs by less than this part of the em, and is a slip up to the second one.
const SAME: f64 = 0.001_25;
const SLIP: f64 = 0.007;
/// Stems narrower than this many points have no number on them.
const LEAST: f32 = 5.0;
/// A letter whose em is lower than this on the screen has no numbers on its stems: they would hide it.
const LETTER: f32 = 220.0;
/// Two stems whose middles are closer than this have their numbers to the left and the right of the point between them.
const NEAR: f32 = 84.0;
/// The widths the engine is asked for, in units.
const THINNEST: f64 = 5.0;
const MAX_WIDTH: f64 = 2000.0;

/// A filled stretch of the line, from its left to its right edge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stem {
    pub from: f64,
    pub to: f64,
}

impl Stem {
    pub fn width(&self) -> f64 {
        self.to - self.from
    }
}

/// The strokes of a letter at the height `y`, from left to right.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cut {
    pub y: f64,
    pub stems: Vec<Stem>,
}

/// Cuts `outline` through its upright strokes. Shapes that overlap count as one.
pub fn cut(outline: &BezPath, em: f64) -> Cut {
    if outline.elements().is_empty() {
        return Cut::default();
    }
    let bounds = outline.bounding_box();
    if !bounds.is_finite() {
        return Cut::default();
    }
    // A letter with a tail is cut above the baseline, where its stems are.
    let foot = if bounds.y1 > 0.0 { bounds.y0.max(0.0) } else { bounds.y0 };
    let y = foot + (bounds.y1 - foot) * AT;
    let mut crossings: Vec<(f64, i32)> = Vec::new();
    let mut cross = |a: Point, b: Point| {
        let turn = if a.y <= y && b.y > y {
            1
        } else if b.y <= y && a.y > y {
            -1
        } else {
            return;
        };
        crossings.push((a.x + (y - a.y) / (b.y - a.y) * (b.x - a.x), turn));
    };
    let (mut first, mut last, mut count) = (Point::ZERO, Point::ZERO, 0usize);
    glyphcraft_geom::flatten(outline, TOLERANCE, |el| {
        count += 1;
        if count > MAX_LINES {
            return;
        }
        match el {
            PathEl::MoveTo(p) => {
                first = p;
                last = p;
            }
            PathEl::LineTo(p) => {
                cross(last, p);
                last = p;
            }
            PathEl::ClosePath => {
                cross(last, first);
                last = first;
            }
            _ => {}
        }
    });
    if count > MAX_LINES {
        return Cut::default();
    }
    crossings.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (mut winding, mut from) = (0, 0.0);
    let mut stems = Vec::new();
    for (x, turn) in crossings {
        let before = winding;
        winding += turn;
        if before == 0 {
            from = x;
        } else if winding == 0 && x - from > 0.5 && x - from < em * WIDEST {
            stems.push(Stem { from, to: x });
        }
    }
    Cut { y, stems }
}

/// Which stem of the engine's measurements `stem` is. Only stems with points of their own on both edges count.
fn of_engine(reply: &Value, stem: Stem) -> Option<usize> {
    let middle = (stem.from + stem.to) / 2.0;
    let near = |one: &Value| {
        let upright = one.get("direction").and_then(Value::as_str) == Some("vertical");
        let free = one.get("editable").and_then(Value::as_bool) == Some(true);
        if !(upright && free) {
            return None;
        }
        let points = ["first", "second"].iter().filter_map(|edge| one.get(*edge)?.as_array()).flatten();
        let xs: Vec<f64> = points.filter_map(|p| p.as_array()?.first()?.as_f64()).collect();
        if xs.is_empty() {
            return None;
        }
        let off = (xs.iter().sum::<f64>() / xs.len() as f64 - middle).abs();
        let index = one.get("index").and_then(Value::as_u64).and_then(|i| usize::try_from(i).ok())?;
        (off <= stem.width().max(THINNEST)).then_some((off, index))
    };
    let stems = reply.get("stems").and_then(Value::as_array)?;
    stems.iter().filter_map(near).min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, index)| index)
}

/// The engine's measurements of a letter, and the font, the letter and the layer they were taken in.
pub struct Measured {
    font: Arc<Font>,
    glyph: Arc<str>,
    layer: String,
    reply: Value,
}

/// The widest stem the engine is asked for in a font of `em` units.
fn widest(em: f64) -> f64 {
    (em * WIDEST * 1.2).clamp(THINNEST, MAX_WIDTH)
}

impl Draw {
    /// Which stem of the engine's `stem` is; `None` when its edges have no points of their own to move.
    fn movable(&mut self, cx: &mut PlaceCx<'_>, edited: &Edited, stem: Stem) -> Option<usize> {
        let held = Arc::clone(&cx.focus.glyph);
        let font = Arc::clone(&cx.view.doc.font);
        let known = self.measured.as_ref().is_some_and(|m| Arc::ptr_eq(&m.font, &font) && m.glyph == held && m.layer == edited.layer);
        if !known {
            let asked = json!({
                "glyph": &*held, "layer": edited.layer, "counters": false, "corners": false,
                "minWidth": THINNEST, "maxWidth": widest(cx.view.em()),
            });
            let reply = cx.query("autometer.measure", &asked).unwrap_or_default();
            self.measured = Some(Measured { font, glyph: held, layer: edited.layer.clone(), reply });
        }
        self.measured.as_ref().and_then(|m| of_engine(&m.reply, stem))
    }

    /// The thickness the held letter should have.
    fn main_stem(&self, cx: &PlaceCx<'_>) -> Option<f64> {
        let by = straight(&cx.view.doc, &cx.focus.glyph)?;
        self.thick.of(&cx.view.get(&by), cx.view.em())
    }

    /// The first and the last stem of the letter with their thickness.
    pub(super) fn stems(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, edited: &Edited, camera: &Camera, free: bool) {
        let look = Look::of(ui);
        let words = Env::of(ui).words::<DrawWords>();
        let em = cx.view.em();
        let cut = &edited.cut;
        let high = camera.to_screen(Point::ZERO).y - camera.to_screen(Point::new(0.0, em)).y;
        if !high.is_finite() || high < LETTER {
            return;
        }
        let main = self.main_stem(cx);
        let shown = [cut.stems.first(), cut.stems.last().filter(|_| cut.stems.len() > 1)];
        let middle = |stem: &Stem| camera.to_screen(Point::new((stem.from + stem.to) / 2.0, cut.y)).x;
        let between = match shown.map(|stem| stem.map(middle)) {
            [Some(a), Some(b)] if b - a < NEAR => Some((a + b) / 2.0),
            _ => None,
        };
        for (i, stem) in shown.into_iter().enumerate() {
            let Some(stem) = stem.copied() else { continue };
            let (a, b) = (camera.to_screen(Point::new(stem.from, cut.y)), camera.to_screen(Point::new(stem.to, cut.y)));
            if !(a.is_finite() && b.is_finite()) || (b.x - a.x) < LEAST {
                continue;
            }
            let width = stem.width();
            let off = main.map(|m| (width - m).abs());
            let colour: Color32 = match off {
                Some(off) if off <= em * SAME => look.good,
                Some(off) if off <= em * SLIP => look.warn,
                _ => look.quiet,
            };
            let line = Stroke::new(1.5, colour);
            let painter = ui.painter().clone();
            painter.line_segment([a, b], line);
            for end in [a, b] {
                painter.vline(end.x, end.y - 4.0..=end.y + 4.0, line);
            }
            let (x, anchor) = match between {
                Some(x) if i == 0 => (x - 2.0, Align2::RIGHT_CENTER),
                Some(x) => (x + 2.0, Align2::LEFT_CENTER),
                None => ((a.x + b.x) / 2.0, Align2::CENTER_CENTER),
            };
            let name = if i == 0 { words.first_stem.as_str() } else { words.last_stem.as_str() };
            let label = Label { what: Typing::Stem(i), at: pos2(x, a.y - 17.0), anchor, text: number(width), name, colour, strong: true };
            if let Some(text) = self.on_paper(ui, cx, &label, free) {
                match super::pane::value(&text) {
                    Some(to) if to >= 1.0 => self.set_stem(cx, edited, stem, to, &words),
                    _ => cx.say(words.no_number.as_str()),
                }
            }
            if let Some(main) = main.filter(|_| colour == look.warn && free)
                && self.movable(cx, edited, stem).is_some()
            {
                let text = words.make.as_str().replace("{width}", &number(main));
                let at = pos2(x, a.y + 16.0);
                let make = Label { what: Typing::Make(i), at, anchor, text, name, colour: look.warn, strong: false };
                if self.press_paper(ui, cx, &make) {
                    self.set_stem(cx, edited, stem, main, &words);
                }
            }
        }
        let row = [Typing::Stem(0), Typing::Stem(1)];
        self.after_tab(ui, row.get(..shown.iter().flatten().count()).unwrap_or_default());
    }

    /// Gives a stem another width: both of its edges move.
    fn set_stem(&mut self, cx: &mut PlaceCx<'_>, edited: &Edited, stem: Stem, width: f64, words: &DrawWords) {
        let by = width - stem.width();
        if by.abs() < 1e-6 {
            return;
        }
        let held = Arc::clone(&cx.focus.glyph);
        let most = widest(cx.view.em());
        let Some(index) = self.movable(cx, edited, stem) else {
            cx.say(words.no_stem.as_str());
            return;
        };
        let by = by.clamp(-MAX_WIDTH, MAX_WIDTH);
        cx.run(
            "autometer.setStemWidth",
            json!({ "glyph": &*held, "layer": edited.layer, "stem": index, "by": by, "minWidth": THINNEST, "maxWidth": most }),
        );
    }
}
