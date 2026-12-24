//! The panes of Compare: what the font is compared with at the left, the letter that is held at the right.

use std::collections::HashSet;
use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::{Align2, ScrollArea, Ui, Vec2, pos2, vec2};
use serde_json::Value;

use super::found::{Kind, Letter};
use super::grid::Both;
use super::other::With;
use super::{Compare, CompareWords, DISK, VERSIONS};
use crate::places::kit::{self, Chip, Icon, number, say};
use crate::places::release::parts::{line, main_button, note};
use crate::places::tokens::{Look, bold, font, gap, size};
use crate::places::{PlaceCx, Seen, inset};

/// The picture of the held letter: its room, and the largest size of the letter in it.
const PICTURE: f32 = 220.0;
const LARGE: f32 = 150.0;
/// The size of the letters that come along or follow, and how many are shown.
const CHIP: f32 = 26.0;
const CHIPS: usize = 21;
/// Most anchors that are listed.
const ANCHORS: usize = 16;

/// What a font one compares with is called.
pub(super) fn name_of(with: &With, filed: bool, words: &CompareWords) -> String {
    match with {
        With::Saved if filed => words.last_saved.as_str().to_string(),
        With::Saved => words.at_start.as_str().to_string(),
        With::Version { id, at, .. } => i64::try_from(*at).ok().and_then(crate::app::clock::local_minute_at).unwrap_or_else(|| id.clone()),
        With::File(path) => path.file_name().map_or_else(|| path.to_string_lossy(), |n| n.to_string_lossy()).into_owned(),
    }
}

fn small_title(ui: &mut Ui, text: &str) {
    let look = Look::of(ui);
    let rect = ui.allocate_space(vec2(ui.available_width(), size::line(26.0))).1;
    say(ui, rect.left_center(), Align2::LEFT_CENTER, text, bold(size::TEXT), look.text);
}

impl Compare {
    /// The left pane: this font at another time, and other fonts.
    pub(super) fn sources(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<CompareWords>();
        let filed = self.kept.as_ref().is_some_and(|k| k.filed);
        let mut before = vec![With::Saved];
        before.extend(self.kept.iter().flat_map(|k| &k.list).cloned());
        let keeps = cx.old_window().session.settings().get_bool(VERSIONS).unwrap_or(false);
        let (mut chosen, mut turn, mut choose) = (None, false, false);
        ScrollArea::vertical().id_salt("sources").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            ui.add_space(gap::M);
            inset(ui, gap::S, |ui| {
                inset(ui, gap::S, |ui| small_title(ui, words.with.as_str()));
                let mut row = |ui: &mut Ui, i: usize, with: &With| {
                    let on = self.with.as_ref() == Some(with);
                    let pressed = ui.push_id(("source", i), |ui| kit::row(ui, None, &name_of(with, filed, &words), "", on).clicked()).inner;
                    if pressed {
                        chosen = Some(with.clone());
                    }
                };
                for (i, with) in before.iter().enumerate() {
                    row(ui, i, with);
                }
                if DISK && filed {
                    if before.len() < 2 && !keeps {
                        ui.add_space(gap::XS);
                        inset(ui, gap::S, |ui| note(ui, words.no_versions.as_str()));
                        ui.add_space(gap::XS);
                    }
                    turn = kit::switch(ui, words.keep.as_str(), keeps);
                }
                if DISK {
                    ui.add_space(gap::L);
                    inset(ui, gap::S, |ui| small_title(ui, words.others.as_str()));
                    for (i, path) in self.files.iter().enumerate() {
                        row(ui, before.len() + i, &With::File(path.clone()));
                    }
                    choose = kit::row(ui, Some(Icon::Plus), words.choose.as_str(), "", false).clicked();
                }
                ui.add_space(gap::M);
            });
        });
        if let Some(with) = chosen {
            self.choose(with);
        }
        if choose {
            self.pick_file(ui, cx);
        }
        if turn {
            let set = cx.old_window().session.settings_mut().set(VERSIONS, Value::Bool(!keeps));
            if let Err(error) = set {
                cx.say(error.to_string());
            }
        }
    }

    /// The right pane of the letters.
    pub(super) fn about_letter(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<CompareWords>();
        let plan = self.plan(cx);
        let drawn = Compare::drawn_here(cx);
        let (then_name, now_name) = self.sides(&words);
        let Some((answer, letter)) = self.held_letter() else {
            ui.add_space(gap::L);
            inset(ui, gap::L, |ui| note(ui, words.none_held.as_str()));
            return;
        };
        let look = Look::of(ui);
        let kin = answer.of.with.kin();
        let there = cx.view.weight().and_then(|w| answer.other.weight(w, &answer.found.masters));
        let both = Both::of(answer, there.as_ref(), &cx.view, letter);
        let (mut take, mut only, mut open) = (false, None, false);
        let mut picked: Option<Arc<str>> = None;

        // The letter, large.
        let rect = ui.allocate_space(vec2(ui.available_width(), PICTURE)).1;
        ui.painter().rect_filled(rect, 0.0, look.paper);
        let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(rect));
        let em = cx.view.em() as f32;
        let wide = [&both.then, &both.now].into_iter().flatten().map(|l| l.width).fold(1.0, f64::max) as f32;
        let room = if self.way_now() == super::Way::Beside { rect.width() / 2.0 } else { rect.width() };
        let scale = (LARGE / em).min((room - gap::XL).max(1.0) / wide);
        self.draw_both(&painter, look, cx, &both, (rect, rect.center().y + 0.36 * scale * em, scale), true);
        ui.painter().hline(rect.x_range(), rect.bottom(), look.rule());

        inset(ui, gap::L, |ui| {
            ui.add_space(gap::M);
            let rect = ui.allocate_space(vec2(ui.available_width(), size::control())).1;
            let name = say(ui, rect.left_center(), Align2::LEFT_CENTER, &letter.name, bold(size::TITLE), look.text);
            let shown = cx.view.doc.show(&letter.name);
            if letter.here && *shown != *letter.name {
                say(ui, pos2(name.right() + gap::S, rect.center().y), Align2::LEFT_CENTER, &shown, font(size::TEXT), look.quiet);
            }
            let locked = plan.as_ref().is_some_and(|p| !p.locked.is_empty());
            if locked {
                note(ui, words.locked.as_str());
            } else if letter.there.is_some() {
                ui.add_space(gap::XS);
                let title = match (letter.here, kin) {
                    (true, true) => words.go_back.as_str(),
                    (true, false) => words.take_shape.as_str(),
                    (false, true) => words.bring_back.as_str(),
                    (false, false) => words.take_letter.as_str(),
                };
                take = main_button(ui, title, true).on_hover_text("T").clicked();
                // At one drawing alone, when the letter differs there and elsewhere.
                if let Some((id, name)) = &drawn
                    && letter.here
                    && letter.masters.len() > 1
                    && letter.masters.contains(id)
                {
                    ui.add_space(gap::S);
                    let text = words.only.fill(&[("weight", name.as_str())]);
                    if kit::button(ui, &text, true, true).clicked() {
                        only = Some(id.clone());
                    }
                }
            }
        });

        if letter.here && letter.there.is_some() {
            cx.section(ui, "differs", words.differs.as_str(), None, false, |ui, cx| {
                for text in told(letter, &words) {
                    note(ui, text);
                }
                let font = &cx.view.doc.font;
                if !letter.masters.is_empty() && letter.masters.len() < answer.found.masters.len() {
                    let names: Vec<&str> = font.masters.iter().filter(|m| letter.masters.contains(&m.id)).map(|m| font.master_name(m)).collect();
                    note(ui, &words.differs_at.fill(&[("weights", names.join(", ").as_str())]));
                }
                if let Some(name) = letter.there.as_deref().filter(|n| *n != &*letter.name) {
                    note(ui, &words.called.fill(&[("name", name)]));
                }
                for (name, text) in anchors(self, cx, letter) {
                    line(ui, &name, &text);
                }
            });
        }

        if let Some(plan) = &plan {
            let view = cx.view.clone();
            if !plan.along.is_empty() {
                cx.section(ui, "along", words.along.as_str(), Some(plan.along.len()), false, |ui, cx| {
                    note(ui, words.along_note.as_str());
                    ui.add_space(gap::XS);
                    // Letters the font lacks have no picture here: they are named.
                    let along: HashSet<&str> = plan.along.iter().map(String::as_str).collect();
                    let of = || answer.found.letters.iter().filter(|l| l.there.as_deref().is_some_and(|there| along.contains(there)));
                    let list = chips(of().filter(|l| l.here).map(|l| Arc::clone(&l.name)));
                    picked = kit::chips(ui, "along", &view, cx.ink, &list, CHIP, |_| {});
                    let gone: Vec<&str> = of().filter(|l| !l.here).take(CHIPS).map(|l| &*l.name).collect();
                    if !gone.is_empty() {
                        note(ui, &gone.join(" "));
                    }
                });
            }
            if !plan.follow.is_empty() {
                cx.section(ui, "follow", words.follow.as_str(), Some(plan.follow.len()), false, |ui, cx| {
                    let list = chips(plan.follow.iter().map(|n| Arc::from(n.as_str())));
                    let more = plan.follow.len().saturating_sub(CHIPS);
                    let one = kit::chips(ui, "follow", &view, cx.ink, &list, CHIP, |ui| {
                        if more > 0 {
                            let rect = ui.allocate_space(vec2(36.0, CHIP)).1;
                            say(ui, rect.center(), Align2::CENTER_CENTER, &format!("+{more}"), font(size::SMALL), look.quiet);
                        }
                    });
                    picked = picked.take().or(one);
                });
            }
        }

        cx.section(ui, "measures", words.measures.as_str(), None, false, |ui, cx| {
            let em = cx.view.em();
            let rows = [
                (words.width.as_str(), both.then.as_ref().map(|l| l.width), both.now.as_ref().map(|l| l.width)),
                (words.left.as_str(), both.then.as_ref().map(|l| l.left()), both.now.as_ref().map(|l| l.left())),
                (words.right.as_str(), both.then.as_ref().map(|l| l.right()), both.now.as_ref().map(|l| l.right())),
                (words.thick.as_str(), both.then.as_ref().and_then(|l| self.stems.of(l, em)), both.now.as_ref().and_then(|l| self.stems.of(l, em))),
            ];
            row(ui, "", then_name, now_name, false);
            for (title, then, now) in rows {
                let show = |v: Option<f64>| v.map_or("–".to_string(), |v| number(v.round()));
                let (then, now) = (show(then), show(now));
                row(ui, title, &then, &now, then != now);
            }
            if letter.here {
                ui.add_space(gap::M);
                open = kit::button(ui, words.in_edit.as_str(), true, true).clicked();
            }
        });

        if take || only.is_some() {
            self.take_letter(only, cx);
        }
        if open {
            self.open_in_edit(cx);
        }
        if let Some(name) = picked {
            cx.hold(&name);
            self.reveal = true;
        }
    }

    /// Opens the held letter in Edit.
    pub(super) fn open_in_edit(&self, cx: &mut PlaceCx<'_>) {
        if let Some((true, name)) = &self.at {
            cx.open_in_edit(Seen::letter(name));
        }
    }
}

/// The first letters of a list, small enough to stand in a row.
fn chips(names: impl Iterator<Item = Arc<str>>) -> Vec<Chip> {
    names.take(CHIPS).map(|name| Chip { tip: name.to_string(), name, ..Chip::default() }).collect()
}

/// A row of the measures: its name, the value then and now. `off` says that they differ.
fn row(ui: &mut Ui, title: &str, then: &str, now: &str, off: bool) {
    let look = Look::of(ui);
    let rect = ui.allocate_space(vec2(ui.available_width(), size::line(24.0))).1;
    let y = rect.center().y;
    let column = (rect.width() * 0.32).min(84.0);
    kit::lay_line(ui, pos2(rect.left(), y), title, font(size::TEXT), look.quiet, rect.width() - 2.0 * column);
    say(ui, pos2(rect.right() - column, y), Align2::RIGHT_CENTER, then, font(size::TEXT), if title.is_empty() { look.quiet } else { look.text });
    let face = if off { bold(size::TEXT) } else { font(size::TEXT) };
    say(ui, pos2(rect.right(), y), Align2::RIGHT_CENTER, now, face, if title.is_empty() { look.quiet } else { look.text });
}

/// In what a letter differs, in words.
fn told<'w>(letter: &Letter, words: &'w CompareWords) -> Vec<&'w str> {
    let what = letter.what;
    let all = [
        (what.drawn, words.is_drawn.as_str()),
        (what.moved, words.is_moved.as_str()),
        (what.space, words.is_space.as_str()),
        (what.parts, words.is_parts.as_str()),
        (what.anchors, words.is_anchors.as_str()),
        (what.codes, words.is_codes.as_str()),
    ];
    all.into_iter().filter(|(on, _)| *on).map(|(_, text)| text).collect()
}

/// The anchors that differ at the drawing one holds, each with its places then and now.
fn anchors(compare: &Compare, cx: &PlaceCx<'_>, letter: &Letter) -> Vec<(String, String)> {
    let Some(answer) = compare.answer.as_ref().filter(|_| letter.what.anchors && letter.kind != Kind::Parts) else { return Vec::new() };
    let Some(here) = cx.view.weight().and_then(|w| w.drawn.clone()) else { return Vec::new() };
    let there = answer.found.masters.iter().find(|(a, _)| *a == here).map(|(_, b)| b);
    let now = cx.view.doc.font.glyph(&letter.name).and_then(|g| g.layer(&here));
    let then = letter.there.as_deref().and_then(|n| answer.other.doc.font.glyph(n)).zip(there).and_then(|(g, m)| g.layer(m));
    let (Some(now), Some(then)) = (now, then) else { return Vec::new() };
    let mut names: Vec<&str> = then.anchors.iter().map(|a| a.name.as_str()).collect();
    names.extend(now.anchors.iter().map(|a| a.name.as_str()).filter(|n| !then.anchors.iter().any(|a| a.name == **n)));
    let place = |list: &[glyphcraft_model::Anchor], name: &str| list.iter().find(|a| a.name == name).map(|a| (a.x, a.y));
    let show = |at: Option<(f64, f64)>| at.map_or("–".to_string(), |(x, y)| format!("{}, {}", number(x.round()), number(y.round())));
    let pairs = names.into_iter().map(|n| (n, place(&then.anchors, n), place(&now.anchors, n)));
    pairs.filter(|(_, a, b)| a != b).take(ANCHORS).map(|(n, a, b)| (n.to_string(), format!("{} \u{2192} {}", show(a), show(b)))).collect()
}
