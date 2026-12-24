//! Line spacing: how much room a line takes above and below its baseline, the room between lines, and where Windows
//! cuts letters off.
//!
//! A font states its lines three times, for three kinds of programs. The page shows one set and writes it to all of
//! them, in every weight, so that text keeps its lines from program to program.

use std::sync::Arc;

use craft::behavior::kurbo::Shape as _;
use craft::ui::runtime::env::Env;
use egui::{Align2, Rect, Ui, pos2, vec2};
use glyphcraft_engine::Session;
use glyphcraft_engine::cmd::stroke::shown_outline;
use glyphcraft_model::plist::Value as Plist;
use glyphcraft_model::{Font, Master, Metrics, metric};
use serde_json::{Value, json};

use super::parts::{self, Fields, Stand};
use super::work::{Checked, Desk};
use crate::places::PlaceCx;
use crate::places::kit::{self, Chip, number, say};
use crate::places::shared::line::{Line, Stage};
use crate::places::tokens::{Look, bold, font, gap, size};

craft::ui::words! {
    /// The words of the page Line spacing.
    pub struct LinesWords {
        title: "glyphcraftReleaseLines.title" = "Line spacing";
        above: "glyphcraftReleaseLines.above" = "Above";
        below: "glyphcraftReleaseLines.below" = "Below";
        extra: "glyphcraftReleaseLines.extra" = "Between lines";
        total: template "glyphcraftReleaseLines.total" = "{n} × size";
        wrong: "glyphcraftReleaseLines.wrong" = "0 to 16000";
        cut: "glyphcraftReleaseLines.cut" = "Where Windows cuts";
        top: "glyphcraftReleaseLines.top" = "Highest";
        bottom: "glyphcraftReleaseLines.bottom" = "Lowest";
        reach: template "glyphcraftReleaseLines.reach" = "Letters: {low} to {high}";
        measuring: "glyphcraftReleaseLines.measuring" = "Measuring…";
        cut_off: "glyphcraftReleaseLines.cutOff" = "Cut off";
        make_room: "glyphcraftReleaseLines.makeRoom" = "Make room for every letter";
        differ: "glyphcraftReleaseLines.differ" = "Weights differ";
        uneven: "glyphcraftReleaseLines.uneven" = "Mac and Windows differ";
        same: "glyphcraftReleaseLines.same" = "Same lines everywhere";
        own: "glyphcraftReleaseLines.own" = "Own lines in some styles";
        step: "glyphcraftReleaseLines.step" = "Line Spacing";
        state: template "glyphcraftReleaseLines.state" = "{n} × size";
        state_differ: "glyphcraftReleaseLines.stateDiffer" = "Not the same";
        state_cut: template "glyphcraftReleaseLines.stateCut" = "Letters cut off: {n}";
    }
}

/// The parameters that hold the lines.
const KEYS: [&str; 8] = ["typoAscender", "typoDescender", "typoLineGap", "hheaAscender", "hheaDescender", "hheaLineGap", "winAscent", "winDescent"];
/// The most a field takes.
const MOST: f64 = 16_000.0;
/// Most letters shown as cut off.
const SHOWN: usize = 24;
/// What the picture shows, as far as the font has the letters.
const SAMPLE: &str = "HÅgjpÉxÄqy";
const PICTURE: f32 = 220.0;

/// The lines of a weight, as distances from the baseline.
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

/// How the weights stand to each other.
struct State {
    lines: Lines,
    /// The weights have the same lines.
    alike: bool,
    /// Programs get the same lines.
    even: bool,
}

fn state(font: &Font) -> Option<State> {
    let all: Vec<(Lines, bool)> = font.masters.iter().map(|m| Lines::of(font, m)).collect();
    let (lines, _) = *all.first()?;
    Some(State { lines, alike: all.iter().all(|(l, _)| *l == lines), even: all.iter().all(|(_, even)| *even) })
}

/// How far the exported letters reach in any weight, the furthest first: up, and down as a distance.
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

    /// The letters beyond the lines, with how far they are; one that is too high and too low counts once.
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

/// What the letters reach, by the font and its revision.
pub type Measured = Checked<(u64, u64), Reach>;

/// How the lines stand, and the words for it.
pub fn stand(cx: &PlaceCx<'_>, reach: Option<&Reach>, words: &LinesWords) -> (String, Stand) {
    let Some(now) = state(&cx.view.doc.font) else { return (String::new(), Stand::Unknown) };
    if !now.alike || !now.even {
        return (words.state_differ.as_str().to_string(), Stand::Open);
    }
    let cut = reach.map_or(0, |r| r.cut(&now.lines).len());
    if cut > 0 {
        return (words.state_cut.fill(&[("n", cut.to_string().as_str())]), Stand::Open);
    }
    let times = words.state.fill(&[("n", times(cx, &now.lines).as_str())]);
    (times, if reach.is_some() { Stand::Done } else { Stand::Unknown })
}

/// How many times the size of the letters a line is.
fn times(cx: &PlaceCx<'_>, lines: &Lines) -> String {
    format!("{:.2}", lines.total() / cx.view.em())
}

/// Writes `lines` to every weight, for every kind of program, as one undo step.
fn set(cx: &mut PlaceCx<'_>, lines: &Lines, words: &LinesWords) {
    let targets: Vec<String> = cx.view.doc.font.masters.iter().map(|m| m.id.clone()).collect();
    let one = |scope: Value| json!({ "command": "font.customParameters.set", "params": scope });
    let mut steps: Vec<Value> = KEYS
        .iter()
        .zip(lines.values())
        .map(|(name, value)| one(json!({ "scope": "master", "targets": targets, "name": name, "value": value.round() as i64, "addMissing": true })))
        .collect();
    // Without it Windows programs take the lines where letters are cut.
    steps.push(one(json!({ "scope": "font", "name": "Use Typo Metrics", "value": true, "addMissing": true })));
    cx.run("command.batch", json!({ "label": words.step.as_str(), "steps": steps }));
}

/// A typed distance.
fn distance(text: &str) -> Option<f64> {
    let n: f64 = text.trim().replace('\u{2212}', "-").replace(',', ".").parse().ok()?;
    (0.0..=MOST).contains(&n).then(|| n.round())
}

/// The field Search leads to.
const FIRST: &str = "hheaAscender";

pub fn page(ui: &mut Ui, cx: &mut PlaceCx<'_>, measured: &mut Measured, fields: &mut Fields) {
    let words = Env::of(ui).words::<LinesWords>();
    let key = (cx.view.doc.id, cx.view.doc.revision);
    measured.keep(cx, ui.ctx(), &key, "release lines", Reach::measure);
    let doc = std::rc::Rc::clone(&cx.view.doc);
    let Some(now) = state(&doc.font) else { return };
    parts::page(ui, words.title.as_str(), |ui| {
        let look = Look::of(ui);
        let mut lines = now.lines;
        let mut write = false;
        ui.add_space(gap::M);
        picture(ui, cx, &lines);
        ui.add_space(gap::M);
        write |= numbers(
            ui,
            cx,
            fields,
            &mut [
                (FIRST, words.above.as_str(), &mut lines.above),
                ("hheaDescender", words.below.as_str(), &mut lines.below),
                ("hheaLineGap", words.extra.as_str(), &mut lines.extra),
            ],
            &words,
        );
        ui.add_space(gap::S);
        parts::note(ui, words.total.fill(&[("n", times(cx, &now.lines).as_str())]).as_str());
        for (wrong, why) in [(!now.alike, &words.differ), (!now.even, &words.uneven)] {
            if wrong {
                ui.add_space(gap::S);
                parts::lines(ui, why.as_str(), font(size::TEXT), look.warn);
            }
        }
        if !now.alike || !now.even {
            ui.add_space(gap::S);
            write |= kit::button(ui, words.same.as_str(), false, true).clicked();
        }
        if doc.font.instances.iter().any(|i| KEYS.iter().any(|k| i.params.get(k).is_some())) {
            ui.add_space(gap::S);
            parts::note(ui, words.own.as_str());
        }

        parts::head(ui, words.cut.as_str());
        let cut = &mut [("winAscent", words.top.as_str(), &mut lines.top), ("winDescent", words.bottom.as_str(), &mut lines.bottom)];
        write |= numbers(ui, cx, fields, cut, &words);
        ui.add_space(gap::S);
        let Some(reach) = measured.last() else {
            parts::note(ui, words.measuring.as_str());
            if write {
                set(cx, &lines, &words);
            }
            return;
        };
        let (high, low) = (number(reach.high().ceil()), number(-reach.low().ceil()));
        parts::note(ui, words.reach.fill(&[("low", low.as_str()), ("high", high.as_str())]).as_str());
        let cut = reach.cut(&now.lines);
        if !cut.is_empty() {
            ui.add_space(gap::M);
            parts::lines(ui, words.cut_off.as_str(), font(size::TEXT), look.warn);
            ui.add_space(gap::XS);
            let chips: Vec<Chip> = cut
                .iter()
                .take(SHOWN)
                .map(|(name, by)| Chip { name: Arc::clone(name), under: number(by.ceil()), off: true, tip: name.to_string(), ..Chip::default() })
                .collect();
            if let Some(name) = kit::chips(ui, "release.cut", &cx.view, cx.ink, &chips, 40.0, |_| ()) {
                cx.go(crate::places::draw::DEF.id, json!({ "glyph": &*name }));
            }
            ui.add_space(gap::S);
            if kit::button(ui, words.make_room.as_str(), false, true).clicked() {
                lines.top = lines.top.max(reach.high().ceil());
                lines.bottom = lines.bottom.max(reach.low().ceil());
                write = true;
            }
        }
        if write {
            set(cx, &lines, &words);
        }
    });
}

/// Fields for distances beside each other, each with its key, its name and its value. Returns whether one was entered.
fn numbers(ui: &mut Ui, cx: &PlaceCx<'_>, fields: &mut Fields, list: &mut [(&str, &str, &mut f64)], words: &LinesWords) -> bool {
    const WIDE: f32 = 132.0;
    let look = Look::of(ui);
    let across = (((ui.available_width() + gap::L) / (WIDE + gap::L)) as usize).max(1);
    let mut entered = false;
    for part in list.chunks_mut(across) {
        let row = ui.allocate_space(vec2(ui.available_width(), 20.0 + size::control() + gap::XS)).1;
        for (nth, (key, name, value)) in part.iter_mut().enumerate() {
            let x = row.left() + nth as f32 * (WIDE + gap::L);
            say(ui, pos2(x, row.top() + 8.0), Align2::LEFT_CENTER, name, font(size::TEXT), look.text);
            let rect = Rect::from_min_size(pos2(x, row.top() + 20.0), vec2(WIDE, size::control()));
            let text = number(**value);
            let take = fields.reach(ui, key, rect);
            let typed = kit::typed(ui, rect, cx.slot.with((cx.place, "line", *key)), name, &text, "", take);
            if take && typed.has_focus {
                fields.found();
            }
            match typed.entered.as_deref().map(distance) {
                Some(Some(n)) => {
                    **value = n;
                    entered = true;
                }
                Some(None) => fields.refuse(key, words.wrong.as_str()),
                None => {}
            }
        }
        for (key, ..) in part.iter() {
            fields.fault(ui, key);
        }
    }
    entered
}

/// Two lines of text as programs set them, with the room of each behind it and the lines where Windows cuts.
fn picture(ui: &mut Ui, cx: &PlaceCx<'_>, lines: &Lines) {
    let look = Look::of(ui);
    let rect = ui.allocate_space(vec2(ui.available_width(), PICTURE)).1;
    let tall = 2.0 * (lines.above + lines.below) + lines.extra;
    if tall < 1.0 || !tall.is_finite() {
        return;
    }
    let scale = rect.height() / tall as f32;
    let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(rect));
    let line = Line::of(&cx.view, &cx.view.doc.letters(SAMPLE));
    for nth in 0..2 {
        let baseline = rect.top() + (lines.above as f32 + nth as f32 * lines.total() as f32) * scale;
        let stage = Stage { origin: pos2(rect.left() + gap::M, baseline), scale };
        let across = |y: f64| stage.point(0.0, y).y;
        let room = Rect::from_min_max(pos2(rect.left(), across(lines.above)), pos2(rect.right(), across(-lines.below)));
        painter.rect_filled(room, 0.0, look.side_rest);
        painter.hline(rect.x_range(), baseline, egui::Stroke::new(1.0, look.hair));
        for y in [lines.top, -lines.bottom] {
            painter.extend(egui::Shape::dashed_line(
                &[pos2(rect.left(), across(y)), pos2(rect.right(), across(y))],
                egui::Stroke::new(1.0, look.pale),
                4.0,
                4.0,
            ));
        }
        stage.draw(&painter, cx.ink, &line, |_| look.ink);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_beyond_the_lines_are_cut_once_each() {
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

    #[test]
    fn a_distance_is_a_plain_number() {
        assert_eq!(["950", " 12,6 ", "-5", "x", "99999"].map(distance), [Some(950.0), Some(13.0), None, None, None]);
    }
}
