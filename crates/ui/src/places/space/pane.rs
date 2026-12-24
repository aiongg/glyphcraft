//! The right pane of Space.

use std::sync::Arc;

use craft::ui::contract::Entry as Choice;
use craft::ui::runtime::env::Env;
use craft::ui::runtime::focus::{self, FocusTarget};
use egui::{Align2, Rect, Ui, pos2, vec2};
use serde_json::{Value, json};

use super::{Space, SpaceWords, fill, side_of};
use crate::places::kit::{self, Chip, Icon, icon, number, press, say};
use crate::places::shared::letters::{LetterWords, MARK_LABELS, mark_of};
use crate::places::shared::line::Side;
use crate::places::tokens::{Look, bold, font, gap, size};
use crate::places::{Place as _, PlaceCx, inset};

/// Most letters shown beside a side: the ones that are linked, the ones that look alike, the accented ones.
const LINKED: usize = 24;
const LOOSE: usize = 8;
const FAMILY: usize = 21;
const LETTER: f32 = 34.0;

impl Space {
    pub(super) fn pane(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<SpaceWords>();
        ui.add_space(gap::M + 2.0);
        self.name(ui, cx);
        for side in [Side::Left, Side::Right] {
            inset(ui, gap::L, |ui| {
                ui.add_space(gap::L);
                self.one_side(ui, cx, side, &words);
            });
        }
        let family = cx.view.doc.order.family.get(&cx.focus.glyph).cloned().unwrap_or_default();
        if !family.is_empty() {
            let mut picked = None;
            cx.section(ui, "family", words.family.as_str(), Some(family.len()), false, |ui, cx| {
                let list: Vec<Chip> = family.iter().take(FAMILY).map(|n| Chip { name: Arc::clone(n), ..Chip::default() }).collect();
                picked = kit::chips(ui, "family", &cx.view, cx.ink, &list, 32.0, |_| ());
            });
            if let Some(name) = picked {
                self.settle(cx);
                cx.hold(&name);
            }
        }
    }

    /// The letter, its code and its mark.
    fn name(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let look = Look::of(ui);
        let marks = Env::of(ui).words::<LetterWords>();
        let held = Arc::clone(&cx.focus.glyph);
        let entry = cx.view.doc.order.entry(&held).cloned();
        let now = cx.view.doc.font.glyph(&held).and_then(|g| mark_of(g.info.color.as_ref()));
        let mut set = None;
        inset(ui, gap::L, |ui| {
            let rect = ui.allocate_space(vec2(ui.available_width(), 24.0)).1;
            let dots = Rect::from_min_max(pos2(rect.right() - 80.0, rect.top()), rect.max);
            let code = entry.and_then(|e| e.code).map(|c| format!("U+{c:04X}")).unwrap_or_default();
            let code_wide = kit::lay(ui.painter(), &code, font(size::SMALL), look.quiet).size().x;
            let room = dots.left() - rect.left() - code_wide - 2.0 * gap::S;
            let galley = kit::text::lay_in(ui.painter(), &cx.view.doc.show(&held), bold(size::TITLE), look.text, room);
            let end = rect.left() + galley.size().x + gap::S;
            ui.painter().galley(Align2::LEFT_CENTER.anchor_size(rect.left_center(), galley.size()).min, galley, look.text);
            say(ui, pos2(end, rect.center().y), Align2::LEFT_CENTER, &code, font(size::SMALL), look.quiet);
            kit::part(ui, dots, "marks", egui::Layout::left_to_right(egui::Align::Center), |ui| {
                if kit::dot(ui, marks.no_mark.as_str(), None, now.is_none()) {
                    set = Some(Value::Null);
                }
                for (i, (colour, label)) in look.marks.iter().zip(MARK_LABELS).enumerate() {
                    if kit::dot(ui, marks.mark(i), Some(*colour), now == Some(i)) {
                        set = Some(json!(label));
                    }
                }
            });
        });
        if let Some(color) = set {
            self.settle(cx);
            cx.run("glyph.setColorLabel", json!({ "glyphs": [&*held], "color": color }));
        }
    }

    fn one_side(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, side: Side, words: &SpaceWords) {
        let look = Look::of(ui);
        let held = Arc::clone(&cx.focus.glyph);
        let links = self.links(cx);
        let title = if side == Side::Left { words.left.as_str() } else { words.right.as_str() };
        // The title and the side's number, which also takes "= n".
        let row = ui.allocate_space(vec2(ui.available_width(), 28.0)).1;
        let on = self.side == side;
        let head = Rect::from_min_max(row.min, pos2(row.right() - 110.0, row.bottom()));
        if press(ui, head, cx.slot.with(("side", title)), title, true).clicked() {
            self.settle(cx);
            self.side = side;
        }
        say(ui, row.left_center(), Align2::LEFT_CENTER, title, bold(size::TEXT), if on { look.hold } else { look.text });
        let field = Rect::from_min_max(pos2(row.right() - 104.0, row.top()), row.max);
        let text = Self::reads(cx, &links, &held, side);
        let typed = kit::typed(ui, field, cx.slot.with(("field", title)), title, &text, words.side_tip.as_str());
        if self.ask == Some(side)
            && let Some(id) = typed.id
        {
            self.ask = None;
            let _ = focus::request(ui.ctx(), FocusTarget::Id(id));
        }
        if let Some(text) = typed.entered {
            self.enter(side, &text, cx, words);
        }
        ui.add_space(gap::S - 1.0);

        // Linked letters stand together on the pane; the ones that only look alike have an edge.
        let own = side_of(&cx.view.get(&held), side);
        let kin = links.kin(&held, side);
        let mut list: Vec<Chip> = kin
            .iter()
            .take(LINKED)
            .map(|(name, s)| {
                let link = links.of(name, *s);
                let extra = link.map_or(0.0, |l| l.extra);
                let more =
                    if extra == 0.0 { String::new() } else { format!(" ({}{})", if extra > 0.0 { "+" } else { "\u{2212}" }, number(extra.abs())) };
                Chip {
                    name: Arc::clone(name),
                    under: format!("{}{more}", number(side_of(&cx.view.get(name), *s))),
                    held: *name == held && *s == side,
                    tip: link.map_or_else(|| name.to_string(), |l| format!("{name}: {}", super::formula(cx, l, *s))),
                    ..Chip::default()
                }
            })
            .collect();
        let free = self.alike(cx, &links, side);
        let free: Vec<Arc<str>> = free.iter().take(LOOSE).cloned().collect();
        list.extend(free.iter().map(|name| {
            let value = side_of(&cx.view.get(name), side);
            Chip { name: Arc::clone(name), under: number(value), loose: true, off: (value - own).abs() > cx.view.em() / 1000.0, ..Chip::default() }
        }));
        let mut add = false;
        let picked = kit::chips(ui, title, &cx.view, cx.ink, &list, LETTER, |ui| {
            let rect = ui.allocate_space(vec2(28.0, LETTER + 17.0)).1;
            let response = press(ui, rect, ui.scope_id().with(("add", title)), words.add.as_str(), true);
            if response.hovered() {
                ui.painter().rect_filled(rect, size::RADIUS_CHIP, look.hover);
            }
            icon::paint(ui.painter(), rect, Icon::Plus, size::ICON_SMALL, look.quiet);
            add = response.on_hover_text(words.add.as_str()).clicked();
        });
        if add {
            self.adding = if self.adding.is_some_and(|(s, _)| s == side) { None } else { Some((side, true)) };
        }
        if let Some((_, fresh)) = self.adding.filter(|(s, _)| *s == side) {
            ui.add_space(gap::S);
            let rect = ui.allocate_space(vec2(ui.available_width(), 28.0)).1;
            let typed = kit::typed(ui, rect, cx.slot.with(("adding", title)), words.add_field.as_str(), "", words.add_field.as_str());
            if fresh && let Some(id) = typed.id {
                let _ = focus::request(ui.ctx(), FocusTarget::Id(id));
                self.adding = Some((side, false));
            }
            if let Some(text) = typed.entered {
                self.adding = None;
                let names = cx.view.doc.letters(&text);
                if names.is_empty() {
                    cx.say(words.unknown.as_str());
                } else {
                    self.follow(&names, side, cx, words);
                }
            }
        }
        if let Some(name) = picked {
            self.settle(cx);
            self.side = side;
            cx.hold(&name);
        }
        let root = cx.view.doc.show(&links.root(&held, side).0);
        if let Some(one) = free.first() {
            ui.add_space(gap::S + 2.0);
            let text = if free.len() == 1 {
                fill(&fill(words.let_one.as_str(), "other", &cx.view.doc.show(one)), "letter", &root)
            } else {
                fill(&fill(words.let_many.as_str(), "count", &free.len().to_string()), "letter", &root)
            };
            let pressed = ui.push_id(title, |ui| kit::button(ui, &text, true, true).clicked()).inner;
            if pressed {
                self.follow(&free, side, cx, words);
            }
            ui.add_space(gap::XS);
        }
        // A letter that follows can be let go here.
        let behind: Vec<_> = if links.of(&held, side).is_some() { vec![(Arc::clone(&held), side)] } else { links.following(&held, side) };
        if !behind.is_empty() {
            let choices: Vec<Choice<usize>> = behind
                .iter()
                .take(LINKED)
                .enumerate()
                .map(|(i, (name, _))| Choice::new(i, format!("{}  {}", words.release.as_str(), cx.view.doc.show(name))))
                .collect();
            let rect = ui.allocate_space(vec2(ui.available_width(), 24.0)).1;
            let response = press(ui, rect, ui.scope_id().with(("release", title)), words.release.as_str(), true);
            let colour = if response.hovered() { look.hold } else { look.quiet };
            say(ui, rect.left_center(), Align2::LEFT_CENTER, words.release.as_str(), font(size::SMALL), colour);
            if behind.len() == 1 {
                if response.clicked()
                    && let Some(edge) = behind.first()
                {
                    self.release(edge.clone(), cx, words);
                }
            } else {
                let picked = craft::ui::menu::Menu::new(words.release.as_str().to_string())
                    .opened_by(&response, craft::ui::contract::Trigger::Click)
                    .pick(ui, &choices)
                    .picked;
                if let Some(edge) = picked.and_then(|i| behind.get(i)) {
                    self.release(edge.clone(), cx, words);
                }
            }
        }
    }
}
