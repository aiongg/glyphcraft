//! The large view of a group over the canvas (cards K4 and K10): a bar with its name, its part Members, Overlay or Pairs,
//! and a bottom row that adds, moves and takes out glyphs. The list of the groups is that of the panel Kerning beside it;
//! where that panel does not show the groups, the view has the list where one begins to read.

use craft::ui::runtime::env::Env;
use egui::{Align, Layout, Rect, Sense, Ui, pos2, vec2};
use serde_json::json;

use super::super::super::Canvas;
use super::super::super::frame::panels::PAIRS;
use super::super::Kern;
use super::super::panel::Tab;
use super::{GroupWords, Page, Part, SIZE, SIZES, count, overlay, pairs};
use crate::places::PlaceCx;
use crate::places::kit::panel::{self, Button, IconButton, Number, Segment, Slider, Text, Turn};
use crate::places::kit::text::lay_in;
use crate::places::kit::{self, Icon, Way, say};
use crate::places::properties::p28_groups::{Both, Pick};
use crate::places::shared::line::Side;
use crate::places::shared::pan;
use crate::places::tokens::{Look, bold, font, part};

/// The height of the bar; the widths of the field of the name and of the slider with its field.
const BAR: f32 = 40.0;
const NAME: f32 = 96.0;
const SLIDER: f32 = 172.0;
/// Below this width the view has no room for a list of its own.
const LEAST: f32 = 2.0 * part::LEAST;
/// The sizes behind the field of the slider.
const COMMON: [f64; 6] = [36.0, 48.0, 56.0, 72.0, 96.0, 144.0];

impl Kern {
    /// The glyphs `factor` times as large; without one as large as at first.
    pub fn zoom_large(&mut self, factor: Option<f32>) {
        self.group.size = factor.map_or(SIZE, |factor| within(self.group.size * f64::from(factor)));
    }

    /// Draws the view over the whole room of `ui`.
    pub fn large_view(&mut self, ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<GroupWords>();
        let all = self.group.settle(ui, cx);
        let look = Look::of(ui);
        let whole = ui.max_rect();
        // Nothing under the view takes a press or the wheel.
        let ground = ui.interact(whole, cx.slot.with("kerning groups large"), Sense::click_and_drag());
        ui.painter().rect_filled(whole, 0.0, look.paper);
        let beside = self.tab == Tab::Groups && cx.old_window().view.panel_in_front(PAIRS);
        let mut act = None;
        let mut view = whole;
        if !beside && whole.width() >= LEAST {
            let list = Rect::from_min_size(whole.min, vec2(part::LEAST, whole.height()));
            view.min.x = list.right() + 1.0;
            let way = Way::of(whole);
            ui.painter().rect_filled(way.rect(list), 0.0, look.pane);
            ui.painter().vline(way.x(list.right() + 0.5), whole.y_range(), egui::Stroke::new(1.0, look.split));
            view = way.rect(view);
            act = self.group_list(ui, way.rect(list), 0.0, &all, cx, &words);
        }
        let bar = Rect::from_min_size(view.min, vec2(view.width(), BAR.min(view.height())));
        let foot = Rect::from_min_max(pos2(view.left(), (view.bottom() - part::foot()).max(bar.bottom())), view.max);
        for (room, line) in [(bar, bar.bottom() - 0.5), (foot, foot.top() + 0.5)] {
            ui.painter().rect_filled(room, 0.0, look.pane);
            ui.painter().hline(room.x_range(), line, look.rule());
        }
        let page = &mut self.group;
        if page.shown().is_none() {
            page.part = Part::Members;
        }
        let closes = part_of(ui, bar, "kerning groups bar", |ui| page.bar(ui, &all, cx, &words));
        let middle = Rect::from_min_max(pos2(view.left(), bar.bottom()), pos2(view.right(), foot.top()));
        if let Some(by) = pan::pinch(ui, middle) {
            page.size = within(page.size * f64::from(by));
        }
        let more = part_of(ui, middle, "kerning groups middle", |ui| match page.part {
            Part::Members => {
                page.grid(ui, &all, cx, &words);
                None
            }
            Part::Overlay => overlay::show(page, ui, &all, cx, &words),
            Part::Pairs => pairs::show(page, ui, &all, cx, &words),
        });
        part_of(ui, foot, "kerning groups foot", |ui| page.below(ui, &all, cx, &words));
        if ground.clicked() {
            page.glyphs.clear();
        }
        if let Some(act) = act.or(more) {
            self.act_on_group(act, ui, canvas, cx);
        }
        if closes {
            self.close_large();
        }
    }
}

/// `size` between the least and the largest one.
fn within(size: f64) -> f64 {
    size.max(*SIZES.start()).min(*SIZES.end())
}

fn part_of<R>(ui: &mut Ui, rect: Rect, name: &'static str, add: impl FnOnce(&mut Ui) -> R) -> R {
    kit::part(ui, rect, name, Layout::top_down(Align::Min), add)
}

impl Page {
    /// The bar. `true` when the view is to close.
    fn bar(&mut self, ui: &mut Ui, all: &Both, cx: &mut PlaceCx<'_>, words: &GroupWords) -> bool {
        let look = Look::of(ui);
        let line = ui.max_rect().shrink2(vec2(part::M, 0.0));
        let way = Way::of(line);
        let at = |left: f32, wide: f32, high: f32| Rect::from_min_size(pos2(left, line.center().y - high / 2.0), vec2(wide, high));
        let close = at(line.right() - part::icon(), part::icon(), part::icon());
        let closes = IconButton::new(Icon::Close, words.close_large.as_str()).key("Esc").show(ui, way.rect(close)).clicked();
        let mut right = close.left() - part::M;
        if self.part == Part::Members {
            // The button that resets it stands out over its end.
            let slider = at(right - part::OUT - SLIDER, SLIDER, part::field());
            right = slider.left() - part::L;
            let number = Number::new(words.glyph_size.as_str(), Some(self.size)).range(SIZES).decimals(0).common(&COMMON);
            match Slider::new(number).usual(SIZE, words.reset.as_str()).log().show_in(ui, way.rect(slider)) {
                Some(Turn::Begin) => self.sized = self.size,
                Some(Turn::Back) => self.size = self.sized,
                Some(Turn::To(size) | Turn::Done(size) | Turn::Put(size)) => self.size = size,
                None => {}
            }
        }
        let group = self.shown().map(str::to_string);
        let parts = [(Part::Members, &words.members), (Part::Overlay, &words.overlay), (Part::Pairs, &words.pairs)];
        let widest = parts.iter().map(|(_, words)| Button::new(words.as_str()).width(ui)).fold(0.0, f32::max);
        let segments = at((right - 3.0 * widest).max(line.left()), 3.0 * widest, part::field());
        let segments = Rect::from_min_max(segments.min, pos2(right.max(segments.left()), segments.bottom()));
        let choices = parts.map(|(part, words)| Segment::words(part, words.as_str()).off(group.is_none() && part != Part::Members));
        if let Some(part) = panel::segments(ui, way.rect(segments), Some(self.part), &choices) {
            self.part = part;
        }

        let room = segments.left() - part::L - line.left();
        let many = self.names(all, &cx.view.clone()).len();
        let left = match &group {
            Some(name) => {
                let field = at(line.left(), NAME.min(room.max(0.0)), part::field());
                let naming = std::mem::take(&mut self.naming);
                let entered = ui
                    .push_id(("group name", name), |ui| {
                        Text::new(words.group_name.as_str(), Some(name.as_str())).take(naming).show(ui, way.rect(field))
                    })
                    .inner;
                if let Some(to) = entered.map(|to| to.trim().to_string()).filter(|to| !to.is_empty() && to != name) {
                    self.rename(all, name, &to, cx);
                }
                field.right() + part::M
            }
            None => {
                let name = lay_in(ui.painter(), words.no_group.as_str(), bold(part::TEXT), look.text, room.max(0.0));
                let start = line.left() + part::XS;
                let end = start + name.size().x;
                let at = way.rect(Rect::from_min_size(pos2(start, line.center().y - name.size().y / 2.0), name.size())).min;
                ui.painter().galley(at, name, look.text);
                end + part::M
            }
        };
        let wide = (segments.left() - part::M - left).max(0.0);
        let from = way.rect(Rect::from_min_size(pos2(left, line.center().y), vec2(wide, 0.0))).min;
        kit::lay_line(ui, from, &count(&cx.app.tongue, words, many), font(part::TEXT), look.quiet, wide);
        closes
    }

    /// Gives the group `from` the name `to`, on every glyph and in every pair.
    fn rename(&mut self, all: &Both, from: &str, to: &str, cx: &mut PlaceCx<'_>) {
        // The command names the column of the pair whose glyphs have the group on this side.
        let column = if self.side == Side::Left { "right" } else { "left" };
        let lead = self.group(all).and_then(|group| group.lead().cloned());
        cx.run("kerning.renameGroup", json!({ "side": column, "from": from, "to": to, "scope": "font" }));
        if let Some(lead) = lead {
            self.want_after(&lead, cx);
        }
    }

    /// The bottom row.
    fn below(&mut self, ui: &mut Ui, all: &Both, cx: &mut PlaceCx<'_>, words: &GroupWords) {
        let look = Look::of(ui);
        let (line, side) = (ui.max_rect(), part::slot());
        let way = Way::of(line);
        let square = |x: f32| Rect::from_min_size(pos2(x, line.center().y - side / 2.0), vec2(side, side));
        let grouped = self.shown().is_some();
        let adds = IconButton::new(Icon::Plus, words.add_glyph.as_str()).off(!grouped).show(ui, way.rect(square(line.left() + part::S)));
        self.add(ui, &adds, all, cx, words);

        let none = self.glyphs.is_empty();
        let trash = square(line.right() - part::S - side);
        let removes = IconButton::new(Icon::Trash, words.remove.as_str()).key("Del").off(none || !grouped).show(ui, way.rect(trash)).clicked();
        let button = Button::new(words.move_to.as_str()).off(none);
        let wide = button.width(ui);
        let at = Rect::from_min_size(pos2(trash.left() - part::XS - wide, line.center().y - part::field() / 2.0), vec2(wide, part::field()));
        let opener = button.show(ui, way.rect(at));
        if !none {
            let selected = self.glyphs.clone();
            let glyphs = self.along(&cx.view, &selected).glyphs;
            let now = self.shown().and_then(|name| all.of(self.side).groups.iter().position(|group| group.name == name));
            let to = self.groups.choose(ui, &opener, words.move_to.as_str(), cx, (glyphs.as_slice(), self.side, Some(now)));
            let stays = |to: &Pick| matches!((to, self.shown()), (Pick::Into(name), Some(shown)) if name == shown);
            if let Some(to) = to.filter(|to| !stays(to)) {
                self.put_selected(&to, cx);
            }
        }
        let mut right = at.left() - part::L;
        if !none {
            let text = words.selected.text(self.glyphs.len() as u64, &cx.app.tongue.count(self.glyphs.len()));
            let (end, anchor) = (way.pos(pos2(right, line.center().y)), way.anchor(egui::Align2::RIGHT_CENTER));
            right = way.rect(say(ui, end, anchor, &text, font(part::TEXT), look.quiet)).left() - part::L;
        }
        let left = square(line.left() + part::S).right() + part::M;
        ui.painter().vline(way.x(left), egui::Rangef::new(line.center().y - 9.0, line.center().y + 9.0), look.rule());
        let check = Rect::from_min_max(
            pos2(left + part::L, line.center().y - part::check() / 2.0),
            pos2(right.max(left + part::L), line.center().y + part::check() / 2.0),
        );
        part_of(ui, way.rect(check), "kerning groups accents", |ui| {
            if let Some(on) = panel::check(ui, words.with_accents.as_str(), Some(self.accents), false) {
                self.accents = on;
            }
        });
        if removes {
            self.put_selected(&Pick::Out, cx);
        }
    }
}
