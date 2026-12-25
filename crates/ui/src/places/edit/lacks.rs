//! Characters of a text that the font lacks. Each stands in the text as a pale sign with a button under it that adds the
//! letter; a line that lacks several has one more behind its end for all of them. Properties of the letter has the same
//! button (`places::properties::p25_missing`). Nothing is added without a press.
//!
//! A press adds what Enter in Glyphs adds ([`Known::plan_of`]).

use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::{Align2, CursorIcon, Id, Rect, Response, Role, Sense, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use glyphcraft_textlayout::strings::is_ignorable;
use serde_json::Value;

use super::lay::{Letter, Line};
use super::{Canvas, letter_area};
use crate::app::tongue::Tongue;
use crate::places::PlaceCx;
use crate::places::glyphs::data::{Known, Wish};
use crate::places::glyphs::{Glyphs, GlyphsWords};
use crate::places::kit::{self, Icon, icon};
use crate::places::shared::cell;
use crate::places::shared::doc::Doc;
use crate::places::tokens::{Look, font, gap, size};

/// The question that adds the letters ([`crate::places::Place::answer`]).
pub const TAG: &str = "lacks";
/// The button under a sign: its radius, and from how many points per em on it is there.
const RADIUS: f32 = 8.0;
const FROM: f64 = 30.0;
/// Most buttons in one pass, and most characters added at once.
const BUTTONS: usize = 200;
const MOST: usize = 1_000;
/// How many passes a press waits at most for the rules of the font to say which joined forms there are.
const PASSES: u32 = 60;

craft::ui::words! {
    /// The words about characters of a text that the font lacks.
    pub struct LacksWords {
        /// A button; {letter} is the character.
        add: template "glyphcraftEditLacks.add" = "Add {letter}";
        add_all: count "glyphcraftEditLacks.addAll" = "Add All {n} Glyphs" | "Add All {n} Glyphs";
    }
}

/// What a press waits for.
struct Adding {
    known: Known,
    characters: Vec<char>,
    passes: u32,
}

#[derive(Default)]
pub struct Lacks {
    adding: Option<Adding>,
    /// The words of the notice, for the answer that comes between two passes.
    words: Option<Arc<GlyphsWords>>,
}

impl Lacks {
    /// Another font is in front: what was pressed for the one before is not added to it.
    pub fn another_font(&mut self) {
        self.adding = None;
    }
}

/// The character `letter` stands for, when the font lacks it and it can be added.
fn lacking(doc: &Doc, letter: &Letter) -> Option<char> {
    letter.missing.filter(|c| !c.is_control() && !is_ignorable(*c) && *c != char::REPLACEMENT_CHARACTER && doc.letter(*c).is_none())
}

/// The characters `lines` lack, each once.
fn lacking_in<'a>(doc: &Doc, lines: impl IntoIterator<Item = &'a Line>) -> Vec<char> {
    let mut all = Vec::new();
    for c in lines.into_iter().flat_map(|line| &line.letters).filter_map(|letter| lacking(doc, letter)) {
        if all.len() < MOST && !all.contains(&c) {
            all.push(c);
        }
    }
    all
}

/// A button on the canvas. It takes the whole press, a drag too, so that the tool gets none of it.
fn button(ui: &Ui, rect: Rect, id: Id, name: &str) -> Response {
    let response = ui.interact(rect, id, Sense::click_and_drag());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
    response.on_hover_cursor(CursorIcon::PointingHand)
}

impl Lacks {
    fn want(&mut self, characters: Vec<char>, ui: &Ui) {
        if self.adding.is_none() && !characters.is_empty() {
            self.adding = Some(Adding { known: Known::default(), characters, passes: 0 });
            ui.ctx().request_repaint();
        }
    }

    /// Adds what was pressed, once the forms the font has are known.
    pub fn pass(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>) {
        // Also for what Properties adds.
        self.words = Some(Env::of(ui).words::<GlyphsWords>());
        let Some(adding) = &mut self.adding else { return };
        adding.known.refresh(cx, Some(&[]), None);
        adding.passes += 1;
        if adding.known.is_asking() && adding.passes < PASSES {
            ui.ctx().request_repaint();
            return;
        }
        let Some(Adding { mut known, characters, .. }) = self.adding.take() else { return };
        let mut wishes: Vec<Rc<Wish>> = Vec::new();
        for c in characters.into_iter().filter(|c| cx.view.doc.letter(*c).is_none()) {
            wishes.extend(known.wish(cx, u32::from(c)));
        }
        Glyphs::add_wishes(&known.plan_of(cx, wishes), TAG, cx);
    }

    pub fn answer(&self, out: &Result<Value, String>, cx: &mut PlaceCx<'_>) {
        if let (Ok(reply), Some(words)) = (out, &self.words) {
            Glyphs::tell_added(words, reply, cx);
        }
    }

    /// The buttons on the canvas.
    pub fn signs(&mut self, ui: &Ui, canvas: &Canvas, cx: &PlaceCx<'_>) {
        let (words, look) = (Env::of(ui).words::<LacksWords>(), Look::of(ui));
        let doc = &cx.view.doc;
        let desk = canvas.desk().shrink(gap::M);
        if !desk.is_positive() {
            return;
        }
        let mut wanted = Vec::new();
        let mut free = BUTTONS;
        let seen = canvas.laid.seen(&canvas.eye);
        for (l, line) in canvas.laid.lines.iter().enumerate().skip(seen.start).take(seen.len()).filter(|(_, line)| canvas.points(line) >= FROM) {
            let all = lacking_in(doc, [line]);
            if all.is_empty() {
                continue;
            }
            for (i, letter) in line.letters.iter().enumerate() {
                let Some(c) = lacking(doc, letter) else { continue };
                let area = letter_area(line, letter);
                let foot = canvas.eye.to_screen(((area.x0 + area.x1) / 2.0, area.y1).into());
                let rect = Rect::from_center_size(pos2(foot.x, foot.y + RADIUS), vec2(2.0 * RADIUS, 2.0 * RADIUS));
                if free == 0 || !canvas.desk().contains_rect(rect) {
                    continue;
                }
                free -= 1;
                let name = words.add.fill(&[("letter", cell::called(canvas.sign_of(c), c).as_str())]);
                let response = button(ui, rect, cx.slot.with(("lacks", l, i)), &name);
                let active = response.hovered();
                ui.painter().circle(rect.center(), RADIUS, look.paper, look.control_edge(active));
                icon::paint(ui.painter(), rect, Icon::Plus, size::icon().min(1.4 * RADIUS), if active { look.hold } else { look.text });
                if response.on_hover_text(name).clicked() {
                    wanted = vec![c];
                }
            }
            if all.len() < 2 {
                continue;
            }
            // Behind the end of the line, a row under the other buttons.
            let name = words.add_all.text(all.len() as u64, &Tongue::of(ui).count(all.len()));
            let wide = kit::lay(ui.painter(), &name, font(size::TEXT), look.text).size().x + 2.0 * gap::M;
            let end = line.letters.iter().map(|letter| letter_area(line, letter).x1).fold(line.left, f64::max);
            let at = canvas.eye.to_screen((end, line.bottom).into());
            let room = vec2(wide, size::control());
            let x = at.x.min(desk.right() - room.x).max(desk.left());
            let y = (at.y + 2.0 * RADIUS + gap::XS).min(desk.bottom() - room.y).max(desk.top());
            let rect = Rect::from_min_size(pos2(x, y), room);
            let response = button(ui, rect, cx.slot.with(("lacks all", l)), &name);
            let active = response.hovered();
            ui.painter().rect(rect, look.radius, look.paper, look.control_edge(active), StrokeKind::Inside);
            kit::say(ui, rect.center(), Align2::CENTER_CENTER, &name, font(size::TEXT), if active { look.hold } else { look.text });
            if response.clicked() {
                wanted = all;
            }
        }
        self.want(wanted, ui);
    }
}
