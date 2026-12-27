//! 23.2.7 Same Change in Other Glyphs: every glyph that has the changed component in the same place, as it will look, to
//! tick.

mod change;
mod others;

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use egui::{Align2, FontId, Label, Rect, RichText, Sense, UiBuilder, pos2, vec2};
use glyphcraft_geom::Shape as _;
use glyphcraft_kit::controls::{check, fresh, words_in};
use glyphcraft_kit::engine::{BaseSession, EngineError};
use glyphcraft_kit::letters::fill;
use glyphcraft_kit::{Cx, Look, Part, Room, Ui, gap, json, plain, size};
use glyphcraft_widgets::changed_component::{ChangedComponent, changed_component};
use glyphcraft_widgets::{Beside, form};

use change::{Change, alike};
use others::{Other, others};

/// The least width of a glyph in the list, and the height of its picture.
const CELL: f32 = 128.0;
const PICTURE: f32 = 108.0;

#[derive(Default)]
pub struct SameChange {
    worked: Beside<Vec<Other>>,
    /// What is seen, the font and the state of it that was worked out.
    seen: Option<(u64, u64, Rc<Result<Vec<Other>, String>>)>,
    /// The glyphs whose box was clicked: it differs from how it starts, which is ticked unless the glyph is reviewed.
    turned: BTreeSet<String>,
    /// ⌥ is held.
    every_master: bool,
    frame: Frame,
}

/// What the pictures show, in units of the font: the same for all of them, so that the letters stand on one line and have
/// one size.
#[derive(Clone, Copy, Default)]
struct Frame {
    width: f32,
    top: f32,
    bottom: f32,
}

impl Frame {
    fn of(all: &[Other], em: f32) -> Frame {
        let mut frame = Frame { width: em * 0.5, top: em * 0.5, bottom: 0.0 };
        for other in all {
            let rect = other.then.bounding_box().union(other.was.bounding_box());
            frame.width = frame.width.max(other.width as f32);
            frame.top = frame.top.max(rect.y1 as f32);
            frame.bottom = frame.bottom.min(rect.y0 as f32);
        }
        // One very large glyph doesn't make the others tiny.
        Frame { width: frame.width.min(em * 2.0), top: frame.top.min(em * 2.0), bottom: frame.bottom.max(-em) }
    }

    /// Points for one unit.
    fn scale(self, room: Rect) -> f32 {
        (room.height() / (self.top - self.bottom).max(1.0)).min(room.width() / self.width.max(1.0))
    }
}

impl SameChange {
    /// The glyphs that are shown, when they are those of the font as it is.
    fn shown(&self, cx: &Cx<'_>) -> Option<&[Other]> {
        let doc = cx.doc()?;
        let (.., worked) = self.seen.as_ref().filter(|(font, revision, _)| (*font, *revision) == (doc.id, doc.revision))?;
        worked.as_ref().as_deref().ok()
    }

    fn is_ticked(&self, other: &Other) -> bool {
        other.problem.is_none() && other.reviewed == self.turned.contains(&other.name)
    }

    /// The box for all, and how many are ticked.
    fn head(&mut self, ui: &mut Ui, all: &[Other]) {
        let can = all.iter().filter(|other| other.problem.is_none()).count();
        let ticked = all.iter().filter(|other| self.is_ticked(other)).count();
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::CONTROL), Sense::hover());
        let (left, right) = rect.split_left_right_at_x(rect.center().x);
        let mut left = ui.new_child(UiBuilder::new().max_rect(left).id_salt("all"));
        if check(&mut left, "All", can > 0 && ticked == can).is_some() && fresh(ui) {
            let on = ticked != can;
            self.turned = all.iter().filter(|other| other.reviewed == on).map(|other| other.name.clone()).collect();
        }
        let count = format!("{ticked} of {}", all.len());
        words_in(ui, right, &count, FontId::proportional(size::SMALL), Look::of(ui).quiet, Align2::RIGHT_CENTER);
    }

    /// One glyph with the change, and in gray behind it where the component was. `true` when it was clicked.
    fn cell(&self, ui: &mut Ui, other: &Other, rect: Rect) -> bool {
        let look = Look::of(ui);
        let ticked = self.is_ticked(other);
        let sense = if other.problem.is_some() { Sense::hover() } else { Sense::click() };
        let response = ui.interact(rect, ui.scope_id().with(&other.name), sense);
        let inner = rect.shrink(2.0);
        if ticked {
            ui.painter().rect_filled(inner, size::RADIUS, look.soft);
        } else if response.hovered() {
            ui.painter().rect_filled(inner, size::RADIUS, look.hover);
        }
        let (picture, foot) = inner.split_top_bottom_at_y(inner.bottom() - size::CONTROL);
        let scale = self.frame.scale(picture.shrink(gap::S));
        let at = pos2(picture.center().x - other.width as f32 * scale / 2.0, picture.bottom() - gap::S + self.frame.bottom * scale);
        let painter = ui.painter().with_clip_rect(picture.intersect(ui.clip_rect()));
        fill(&painter, &other.was, at, scale, look.pale);
        fill(&painter, &other.then, at, scale, if other.problem.is_some() { look.quiet } else { look.ink });
        let foot = foot.shrink2(vec2(gap::XS, 0.0));
        let clicked = if let Some(problem) = &other.problem {
            let words = format!("{}: {problem}", other.name);
            words_in(ui, foot, &words, FontId::proportional(size::SMALL), look.quiet, Align2::LEFT_CENTER);
            false
        } else {
            let mut own = ui.new_child(UiBuilder::new().max_rect(foot).id_salt(&other.name));
            own.set_clip_rect(foot.intersect(ui.clip_rect()));
            check(&mut own, &other.name, ticked).is_some()
        };
        let clicked = response.clicked() || clicked;
        response.on_hover_ui(|ui| {
            let character = other.character.filter(|c| !c.is_control() && !c.is_whitespace()).map(|c| format!("  {c}")).unwrap_or_default();
            let problem = other.problem.as_ref().map(|problem| format!(": {problem}")).unwrap_or_default();
            let reviewed = if other.reviewed { ", reviewed" } else { "" };
            ui.label(format!("{}{character}{reviewed}{problem}", other.name));
        });
        clicked
    }

    fn list(&mut self, ui: &mut Ui, all: &[Other]) {
        ui.spacing_mut().item_spacing.y = 0.0;
        let columns = ((ui.available_width() / CELL).floor() as usize).max(1);
        let rows = all.len().div_ceil(columns);
        let mut clicked = None;
        let (list, height) = form::listing(ui, PICTURE + size::CONTROL + 4.0, rows);
        list.show_rows(ui, height, rows, |ui, shown| {
            for row in shown {
                let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
                let wide = line.width() / columns as f32;
                for (column, other) in all.iter().skip(row.saturating_mul(columns)).take(columns).enumerate() {
                    let rect = Rect::from_min_size(pos2(line.left() + column as f32 * wide, line.top()), vec2(wide, height));
                    if self.cell(ui, other, rect) {
                        clicked = Some(&other.name);
                    }
                }
            }
        });
        if let Some(name) = clicked.filter(|_| fresh(ui)) {
            if !self.turned.remove(name) {
                self.turned.insert(name.clone());
            }
            ui.ctx().request_repaint();
        }
    }
}

fn say(ui: &mut Ui, words: String) {
    let color = Look::of(ui).text;
    ui.add(Label::new(RichText::new(words).color(color)).wrap());
}

impl Part for SameChange {
    fn room(&self) -> Room {
        Room::Size([560.0, 420.0])
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let alt = ui.input(|input| input.modifiers.alt) && cx.font().is_some_and(|font| font.masters.len() > 1);
        if self.every_master != alt {
            self.every_master = alt;
            // The buttons were asked for before.
            ui.ctx().request_repaint();
        }
        let Some((doc, source)) = cx.doc().zip(changed_component(cx)) else {
            self.seen = None;
            say(ui, "The component has not been changed.".to_owned());
            return;
        };
        let (base, about) = (source.base.clone(), format!("{} {} {}", source.glyph, source.master, source.at));
        if let Some(worked) = self.worked.get(ui, cx, &about, move |session| others(session, &source)) {
            if let Ok(all) = worked.as_ref() {
                self.frame = Frame::of(all, f32::from(doc.font.units_per_em));
            }
            self.seen = Some((doc.id, doc.revision, worked));
        }
        let Some((.., worked)) = self.seen.as_ref() else { return };
        let worked = Rc::clone(worked);
        match worked.as_ref() {
            Err(problem) => form::warn(ui, problem),
            Ok(all) if all.is_empty() => say(ui, format!("No other glyph has {base} in the same place.")),
            Ok(all) => {
                self.head(ui, all);
                ui.add_space(gap::XS);
                self.list(ui, all);
            }
        }
    }

    fn label(&self, button: &str, _: &Cx<'_>) -> Option<String> {
        (button == "Change" && self.every_master).then(|| "Change All Masters".to_owned())
    }

    fn ready(&self, button: &str, cx: &Cx<'_>) -> bool {
        button != "Change" || self.shown(cx).is_some_and(|all| all.iter().any(|other| self.is_ticked(other)))
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        if button != "Change" {
            return true;
        }
        let Some((source, all)) = changed_component(cx).zip(self.shown(cx)) else { return false };
        let ticked: Vec<(String, usize)> = all.iter().filter(|other| self.is_ticked(other)).map(|other| (other.name.clone(), other.at)).collect();
        if ticked.is_empty() {
            return false;
        }
        let every_master = self.every_master;
        cx.work(move |session, _, _| {
            let done = session.one_step("Same Change in Other Glyphs", |session| make(session, &source, &ticked, every_master));
            done.err().map(|e| plain(&e))
        });
        true
    }
}

/// Makes the change in these glyphs. In every master: the one that was made there in the first glyph, else the one of the
/// master one sees, which the first glyph gets there too. The glyphs are then to review; the first one was changed by hand.
fn make(session: &mut BaseSession, source: &ChangedComponent, glyphs: &[(String, usize)], every_master: bool) -> Result<(), EngineError> {
    let data = session.glyph_data()?;
    let font = session.font()?;
    let Some(change) = Change::in_master(source, font, &data, &source.master) else { return Ok(()) };
    let mut jobs: Vec<(String, String, usize, Change)> =
        glyphs.iter().map(|(name, at)| (name.clone(), source.master.clone(), *at, change.clone())).collect();
    if every_master {
        let others = font.masters.iter().filter(|master| master.id != source.master);
        let own: BTreeMap<&str, Option<Change>> =
            others.map(|master| (master.id.as_str(), Change::in_master(source, font, &data, &master.id))).collect();
        for (master, own) in &own {
            let first = own.is_none().then_some((&source.glyph, source.at));
            for (name, at) in glyphs.iter().map(|(name, at)| (name, *at)).chain(first) {
                let Some(at) = font.glyph(name).and_then(|glyph| alike(glyph.layer(master)?, &source.base, at)) else { continue };
                jobs.push((name.clone(), (*master).to_owned(), at, own.as_ref().unwrap_or(&change).clone()));
            }
        }
    }
    let mut changed = BTreeSet::new();
    for (name, master, at, change) in jobs {
        // What can't be changed was gray in the list. In another master it stays as it is.
        if change.make(session, &data, &name, &master, at).is_ok() && name != source.glyph {
            changed.insert(name);
        }
    }
    if !changed.is_empty() {
        session.execute("glyph.setReview", &json!({ "glyphs": changed, "review": "toReview" }))?;
    }
    Ok(())
}
