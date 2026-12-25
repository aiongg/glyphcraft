//! The page Line spacing (card I4): how much room a line takes above and below its baseline, the gap between lines, and
//! where Windows cuts glyphs off.
//!
//! A font states its lines three times, for three kinds of programs. The page shows one set and writes it to all of
//! them, in every master, so that text keeps its lines from program to program.

use std::sync::Arc;

use craft::behavior::kurbo::Shape as _;
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, WordSet as _};
use egui::{Rect, Ui, pos2, vec2};
use glyphcraft_engine::Session;
use glyphcraft_engine::cmd::stroke::{outward, shown_outline};
use glyphcraft_model::plist::Value as Plist;
use glyphcraft_model::{Font, Master, Metrics, metric};
use serde_json::{Value, json};

use super::fields::{self, Fields};
use crate::places::kit::panel::{self, Button, HeadIcon, Number, Section, Strip, StripPick};
use crate::places::kit::{self, Icon, Way};
use crate::places::release::work::{Checked, Desk};
use crate::places::shared::line::{Line, Stage};
use crate::places::tokens::{Look, font as face, part};
use crate::places::{PlaceCx, Seen};

craft::ui::words! {
    /// The words of the page Line spacing.
    pub struct LinesWords {
        height: "glyphcraftInfoLines.height" = "Line height";
        above: "glyphcraftInfoLines.above" = "Ascender";
        below: "glyphcraftInfoLines.below" = "Descender";
        extra: "glyphcraftInfoLines.extra" = "Line gap";
        wrong: "glyphcraftInfoLines.wrong" = "A number";
        clipping: "glyphcraftInfoLines.clipping" = "Clipping in Windows";
        top: "glyphcraftInfoLines.top" = "Top";
        bottom: "glyphcraftInfoLines.bottom" = "Bottom";
        fit: "glyphcraftInfoLines.fit" = "Fit to Glyphs";
        cut: "glyphcraftInfoLines.cut" = "Cut-off glyphs";
        differ: "glyphcraftInfoLines.differ" = "Masters differ";
        uneven: "glyphcraftInfoLines.uneven" = "Mac and Windows differ";
        same: "glyphcraftInfoLines.same" = "Use Same Values";
        own: "glyphcraftInfoLines.own" = "Own values in some instances";
        step: "glyphcraftInfoLines.step" = "Line Spacing";
        open_cut: template "glyphcraftInfoLines.openCut" = "Cut-off glyphs: {n}";
    }
}

/// The parameters that hold the lines.
const KEYS: [&str; 8] = ["typoAscender", "typoDescender", "typoLineGap", "hheaAscender", "hheaDescender", "hheaLineGap", "winAscent", "winDescent"];
/// The most a field takes.
const MOST: f64 = 16_000.0;
/// Most glyphs shown as cut off.
const SHOWN: usize = 24;
/// What the picture shows, as far as the font has the letters, its height, and the room over and under the two lines.
const SAMPLE: &str = "ÅgfÇq Ấy";
const PICTURE: f32 = 170.0;
const ROOM: f32 = 18.0;
/// The width of the fields.
const FIELD: f32 = 90.0;

/// The lines of a master, as distances from the baseline.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Lines {
    above: f64,
    below: f64,
    extra: f64,
    top: f64,
    bottom: f64,
}

fn param(font: &Font, master: &Master, name: &str) -> Option<f64> {
    let value = master.params.get(name).or_else(|| font.info.params.get(name))?;
    let n = match value {
        Plist::Number(n) => n.value().as_f64(),
        Plist::String(s) => s.as_str().trim().parse::<f64>().ok()?,
        _ => return None,
    };
    n.is_finite().then_some(n)
}

impl Lines {
    /// The lines `master` is exported with, and whether every kind of program gets the same: its parameters, else the
    /// font's, else what the compiler makes of its heights.
    fn of(font: &Font, master: &Master) -> (Lines, bool) {
        let plain = Metrics::defaults(font.source.format, font.units_per_em);
        let ascender = font.metric_pos(master, metric::ASCENDER, plain.ascender);
        let descender = font.metric_pos(master, metric::DESCENDER, plain.descender);
        let get = |name: &str| param(font, master, name);
        let gap = get("typoLineGap").unwrap_or_else(|| (f64::from(font.units_per_em) * 1.2 + descender - ascender).max(0.0));
        let above = get("hheaAscender").unwrap_or(ascender + gap);
        let below = -get("hheaDescender").unwrap_or(descender);
        let extra = get("hheaLineGap").unwrap_or(0.0);
        let top = get("winAscent").unwrap_or(ascender + gap);
        let bottom = get("winDescent").map_or(descender.abs(), f64::abs);
        let typo = get("typoAscender").unwrap_or(ascender) - get("typoDescender").unwrap_or(descender) + gap;
        let round = |v: f64| if v.is_finite() { v.round() } else { 0.0 };
        let lines = Lines { above: round(above), below: round(below), extra: round(extra), top: round(top), bottom: round(bottom) };
        (lines, (typo - (above + below + extra)).abs() < 1.5)
    }

    fn total(&self) -> f64 {
        self.above + self.below + self.extra
    }

    /// The values of [`KEYS`].
    fn values(&self) -> [f64; 8] {
        [self.above, -self.below, self.extra, self.above, -self.below, self.extra, self.top, self.bottom]
    }
}

/// How far the exported glyphs reach in any master, the furthest first: up, and down as a distance.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reach {
    up: Vec<(Arc<str>, f64)>,
    down: Vec<(Arc<str>, f64)>,
}

impl Reach {
    fn measure(session: &mut Session, desk: &Desk) -> Reach {
        let Ok(font) = session.font() else { return Reach::default() };
        let mut out = Reach::default();
        for glyph in font.glyphs.iter().filter(|g| g.export) {
            if desk.stopped() {
                break;
            }
            let (mut up, mut down) = (f64::NEG_INFINITY, f64::NEG_INFINITY);
            for master in font.masters.iter() {
                let outline = shown_outline(font, glyph, &master.id).unwrap_or_default();
                if outline.elements().is_empty() {
                    continue;
                }
                let bounds = outline.bounding_box();
                if bounds.is_finite() {
                    up = up.max(bounds.y1);
                    down = down.max(-bounds.y0);
                }
            }
            if up.is_finite() && down.is_finite() {
                let name: Arc<str> = glyph.name.as_str().into();
                out.up.push((Arc::clone(&name), up));
                out.down.push((name, down));
            }
        }
        for list in [&mut out.up, &mut out.down] {
            list.sort_by(|a, b| b.1.total_cmp(&a.1));
        }
        out
    }

    fn high(&self) -> f64 {
        self.up.first().map_or(0.0, |l| l.1)
    }

    fn low(&self) -> f64 {
        self.down.first().map_or(0.0, |l| l.1)
    }

    /// The glyphs beyond the lines, with how far they are; one that is too high and too low counts once.
    fn cut(&self, lines: &Lines) -> Vec<(Arc<str>, f64)> {
        // A part of a unit is not seen, and the compiler rounds it away.
        let beyond = |list: &[(Arc<str>, f64)], line: f64| -> Vec<(Arc<str>, f64)> {
            list.iter().take_while(|l| l.1 >= line + 1.0).map(|(name, at)| (Arc::clone(name), at - line)).collect()
        };
        let mut out = beyond(&self.up, lines.top);
        let high: std::collections::HashSet<Arc<str>> = out.iter().map(|l| Arc::clone(&l.0)).collect();
        out.extend(beyond(&self.down, lines.bottom).into_iter().filter(|l| !high.contains(&l.0)));
        out
    }
}

/// What the glyphs reach, by the font and its revision.
pub type Measured = Checked<(u64, u64), Reach>;

/// What is open with the lines, in a few words.
pub fn open(cx: &PlaceCx<'_>, reach: Option<&Reach>, words: &LinesWords) -> Option<String> {
    let font = &cx.view.doc.font;
    let all = masters(font);
    if let Some(words) = unlike(&all, words) {
        return Some(words.to_string());
    }
    let cut = reach.zip(all.first()).map_or(0, |(reach, (lines, _))| reach.cut(lines).len());
    (cut > 0).then(|| words.open_cut.fill(&[("n", cx.app.tongue.count(cut).as_str())]))
}

/// The lines of every master, and whether its programs get the same.
fn masters(font: &Font) -> Vec<(Lines, bool)> {
    font.masters.iter().map(|master| Lines::of(font, master)).collect()
}

/// What differs: the lines of the masters, or those of the programs.
fn unlike<'a>(all: &[(Lines, bool)], words: &'a LinesWords) -> Option<&'a str> {
    let first = all.first().map(|(lines, _)| *lines);
    if all.iter().any(|(lines, _)| Some(*lines) != first) {
        Some(words.differ.as_str())
    } else if all.iter().any(|(_, even)| !even) {
        Some(words.uneven.as_str())
    } else {
        None
    }
}

/// The command that makes `change` to the lines of every master and states them for every kind of program, as one step.
fn change(font: &Font, change: impl Fn(&mut Lines)) -> CommandRef {
    let mut groups: Vec<(Lines, Vec<&str>)> = Vec::new();
    for master in font.masters.iter() {
        let (mut lines, _) = Lines::of(font, master);
        change(&mut lines);
        match groups.iter_mut().find(|(other, _)| *other == lines) {
            Some((_, ids)) => ids.push(master.id.as_str()),
            None => groups.push((lines, vec![master.id.as_str()])),
        }
    }
    let one = |params: Value| json!({ "command": "font.customParameters.set", "params": params });
    let mut steps: Vec<Value> = Vec::new();
    for (lines, ids) in &groups {
        let value = |(name, value): (&str, f64)| {
            one(json!({ "scope": "master", "targets": ids, "name": name, "value": value.round() as i64, "addMissing": true }))
        };
        steps.extend(KEYS.into_iter().zip(lines.values()).map(value));
    }
    // Without it Windows programs take the lines where glyphs are cut.
    steps.push(one(json!({ "scope": "font", "name": "Use Typo Metrics", "value": true, "addMissing": true })));
    CommandRef::with_params("command.batch", json!({ "label": LinesWords::english().step.as_str(), "steps": steps }))
}

/// A value of the lines that has a field: the parameter it is found by, from where to where it goes, and how it is read and
/// written.
struct Part {
    key: &'static str,
    range: (f64, f64),
    get: fn(&Lines) -> f64,
    put: fn(&mut Lines, f64),
}

const ABOVE: Part = Part { key: "hheaAscender", range: (0.0, MOST), get: |lines| lines.above, put: |lines, to| lines.above = to };
/// Fonts state it as a height, which is negative under the baseline.
const BELOW: Part = Part { key: "hheaDescender", range: (-MOST, MOST), get: |lines| -lines.below, put: |lines, to| lines.below = to.abs() };
const EXTRA: Part = Part { key: "hheaLineGap", range: (0.0, MOST), get: |lines| lines.extra, put: |lines, to| lines.extra = to };
const TOP: Part = Part { key: "winAscent", range: (0.0, MOST), get: |lines| lines.top, put: |lines, to| lines.top = to };
const BOTTOM: Part = Part { key: "winDescent", range: (0.0, MOST), get: |lines| lines.bottom, put: |lines, to| lines.bottom = to };

/// What a refusal of Fit to Glyphs stands under.
const FIT: &str = "fitLines";

/// A row with the value `of` of the lines `all` the masters have; no number where they differ.
fn value_row(
    ui: &mut Ui,
    cx: &mut PlaceCx<'_>,
    fields: &mut Fields,
    (font, all): (&Font, &[(Lines, bool)]),
    of: &Part,
    name: &str,
    words: &LinesWords,
) {
    let row = panel::one(ui);
    let rect = Rect::from_min_max(pos2((row.right() - FIELD).max(row.center().x), row.top()), row.max);
    let (way, wide) = (Way::of(row), rect.left() - row.left() - part::M);
    let before = way.rect(Rect::from_min_max(row.min, pos2(row.left() + wide, row.bottom())));
    kit::lay_line(ui, before.left_center(), name, face(part::TEXT), Look::of(ui).quiet, wide);
    let first = all.first().map(|(lines, _)| (of.get)(lines));
    let now = first.filter(|first| all.iter().all(|(lines, _)| (of.get)(lines) == *first));
    let number = Number::new(name, now).range(of.range.0..=of.range.1).decimals(0);
    if let Some(turn) = fields.number(ui, of.key, number, way.rect(rect), words.wrong.as_str()) {
        fields.turn(cx, of.key, LinesWords::english().step.as_str(), turn, |to| change(font, |lines| (of.put)(lines, to)));
    }
    fields.fault(ui, of.key);
}

pub fn page(ui: &mut Ui, cx: &mut PlaceCx<'_>, measured: &mut Measured, fields: &mut Fields) {
    let words = Env::of(ui).words::<LinesWords>();
    let key = (cx.view.doc.id, cx.view.doc.revision);
    measured.keep(cx, ui.ctx(), &key, "font info lines", Reach::measure);
    let doc = std::rc::Rc::clone(&cx.view.doc);
    let all = masters(&doc.font);
    let Some((first, _)) = all.first().copied() else { return };
    picture(ui, cx, &first);
    if let Some(unlike) = unlike(&all, &words)
        && panel::banner(ui, Icon::Warning, unlike, vec![HeadIcon::new("same", Icon::Fix, words.same.as_str())]).is_some()
    {
        let command = change(&doc.font, |lines| *lines = first);
        fields.run(cx, ABOVE.key, &command.id, command.params);
    }
    if doc.font.instances.iter().any(|style| KEYS.iter().any(|key| style.params.get(key).is_some())) {
        panel::banner(ui, Icon::Info, words.own.as_str(), Vec::new());
    }
    fields.unfold(cx, "info.lines", &[ABOVE.key, BELOW.key, EXTRA.key]);
    Section::new("info.lines", words.height.as_str()).show(ui, cx, |ui, cx| {
        for (of, name) in [(&ABOVE, &words.above), (&BELOW, &words.below), (&EXTRA, &words.extra)] {
            value_row(ui, cx, fields, (&doc.font, &all), of, name.as_str(), &words);
        }
    });
    let reach = measured.last().filter(|_| measured.fresh(&key));
    fields.unfold(cx, "info.clipping", &[TOP.key, BOTTOM.key]);
    Section::new("info.clipping", words.clipping.as_str()).show(ui, cx, |ui, cx| {
        for (of, name) in [(&TOP, &words.top), (&BOTTOM, &words.bottom)] {
            value_row(ui, cx, fields, (&doc.font, &all), of, name.as_str(), &words);
        }
        let fit = reach.map(|reach| (outward(reach.high()).max(0.0), outward(reach.low()).max(0.0)));
        let fits = fit.is_none_or(|(top, bottom)| all.iter().all(|(lines, _)| lines.top == top && lines.bottom == bottom));
        if fields::button(ui, Button::new(words.fit.as_str()).off(fits)).clicked()
            && let Some((top, bottom)) = fit
        {
            let command = change(&doc.font, |lines| (lines.top, lines.bottom) = (top, bottom));
            fields.run(cx, FIT, &command.id, command.params);
        }
        fields.fault(ui, FIT);
    });
    // The letters of the last measurement stay while the next one runs, dimmed and not to be pressed.
    let fresh = measured.fresh(&key);
    let cut: Vec<Arc<str>> = measured.last().map(|reach| reach.cut(&first)).unwrap_or_default().into_iter().map(|(name, _)| name).collect();
    if !cut.is_empty() {
        Section::new("info.cut", words.cut.as_str()).count(cut.len()).show(ui, cx, |ui, cx| {
            if !fresh {
                ui.disable();
            }
            let strip = Strip::new("info.cut", &cut).wrap().most(SHOWN);
            if let Some(StripPick::Glyph(name)) = strip.show(ui, &cx.view, cx.ink) {
                cx.open_in_edit(Seen::letter(&name));
            }
        });
    }
}

/// Two lines of text as programs set them, with the room of each behind it.
fn picture(ui: &mut Ui, cx: &PlaceCx<'_>, lines: &Lines) {
    let look = Look::of(ui);
    let rect = ui.allocate_space(vec2(ui.available_width(), PICTURE)).1;
    let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(rect));
    painter.rect_filled(rect, 0.0, look.paper);
    painter.hline(rect.x_range(), rect.bottom() - 0.5, look.rule());
    let tall = lines.above + lines.below + lines.total();
    if tall < 1.0 || !tall.is_finite() {
        return;
    }
    let scale = (PICTURE - 2.0 * ROOM) / tall as f32;
    let high = (lines.above + lines.below) as f32 * scale;
    let top = |nth: usize| rect.top() + ROOM + nth as f32 * lines.total() as f32 * scale;
    for (nth, ground) in [look.soft, look.hair].into_iter().enumerate() {
        painter.rect_filled(Rect::from_min_size(pos2(rect.left(), top(nth)), vec2(rect.width(), high)), 0.0, ground);
    }
    let line = Line::of(&cx.view, &cx.view.doc.letters(SAMPLE));
    for nth in 0..2 {
        let origin = pos2(rect.left() + part::DIALOG_SIDE, top(nth) + lines.above as f32 * scale);
        Stage { origin, scale }.draw(&painter, look, cx.ink, &line, look.ink);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glyphs_beyond_the_lines_are_cut_once_each() {
        let letter = |name: &str, at: f64| (Arc::<str>::from(name), at);
        let reach =
            Reach { up: vec![letter("Aring", 990.0), letter("j", 900.4), letter("n", 500.0)], down: vec![letter("j", 260.0), letter("Aring", 0.0)] };
        let cut = |top: f64, bottom: f64| -> Vec<String> {
            let lines = Lines { above: 0.0, below: 0.0, extra: 0.0, top, bottom };
            reach.cut(&lines).iter().map(|(name, by)| format!("{name} {by}")).collect()
        };
        assert_eq!(cut(990.0, 260.0), [] as [&str; 0]);
        assert_eq!(cut(900.0, 200.0), ["Aring 90", "j 60"], "a part of a unit is no matter");
        assert_eq!(cut(890.0, 200.0).len(), 2);
    }
}
