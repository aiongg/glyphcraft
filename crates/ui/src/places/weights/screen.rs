//! The middle of the screen: the map with a large sample beside it, a field for the text, and the text in every master or
//! style, one row each.

use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::{Align, Align2, Layout, Rect, ScrollArea, Stroke, Ui, Vec2, pos2, vec2};

use super::lists::{Listed, Listing, MastersWords, Pick, Tab};
use super::map;
use super::{Weights, WeightsWords, fill};
use crate::places::PlaceCx;
use crate::places::kit::panel::Text;
use crate::places::kit::{self, Icon, number, press_on, say};
use crate::places::shared::line::{Line, Placed, Stage};
use crate::places::shared::pan;
use crate::places::shared::weights::Weight;
use crate::places::tokens::{Look, font, part, size};

/// The letters of the large sample, where the font has them, and their size.
const SAMPLE: &str = "ag";
const SAMPLE_SIZE: f32 = 190.0;
/// A row of the text, the room before its name, that of the name, and the size of the text.
const ROW: f32 = 58.0;
const SIDE: f32 = 20.0;
const NAMES: f32 = 136.0;
const TEXT_SIZE: f32 = 38.0;
/// How far under the middle of its row a baseline lies, as a part of the size.
const BASE: f32 = 0.26;

/// `names` set in a line at a place that need not stand in the row of weights.
pub(super) fn line_at(cx: &PlaceCx<'_>, weight: &Weight, names: &[Arc<str>]) -> Line {
    let mut line = Line::default();
    for name in names {
        let kern = line.letters.last().map_or(0.0, |before: &Placed| cx.view.kern_at(weight, &before.name, name));
        let letter = cx.view.letter_at(weight, name);
        let x = line.width + kern;
        line.width = x + letter.width;
        line.letters.push(Placed { name: Arc::clone(name), letter, x, kern });
    }
    line
}

impl Weights {
    pub(super) fn screen(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let paper = ui.max_rect();
        let words = Env::of(ui).words::<MastersWords>();
        self.check_proposal(cx);
        let listing = self.lists.read(cx);
        let mut picked: Option<(Pick, bool)> = None;
        kit::part(ui, paper, "masters", Layout::top_down(Align::Min), |ui| {
            kit::bare_scroll(ui);
            ScrollArea::vertical().id_salt("masters").auto_shrink([false, false]).show(ui, |ui| {
                pan::pages(ui, cx);
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                let on_map = self.head(ui, cx, &listing, &words);
                self.text_field(ui, cx, &words);
                picked = self.text_rows(ui, cx, &listing, &words).or(on_map.map(|pick| (pick, false)));
            });
        });
        let Some((pick, open)) = picked else { return };
        self.finish(cx);
        self.lists.pick(cx, &pick, &listing);
        if open {
            let seen = self.as_seen(cx);
            cx.open_in_edit(seen);
        }
    }

    /// The map, and the letters at the place one looks at.
    fn head(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, listing: &Listing, words: &MastersWords) -> Option<Pick> {
        let look = Look::of(ui);
        let all = ui.allocate_space(vec2(ui.available_width(), map::HIGH + 1.0)).1;
        ui.painter().hline(all.x_range(), all.bottom() - 0.5, Stroke::new(1.0, look.split));
        let wide = if cx.view.doc.font.axes.is_empty() { 0.0 } else { map::WIDE.min(all.width() * 0.55) };
        let on_map = Rect::from_min_size(all.min, vec2(wide, map::HIGH));

        let doc = Rc::clone(&cx.view.doc);
        let mut names = doc.letters(SAMPLE);
        if names.is_empty() {
            names = self.word(cx).into_iter().take(SAMPLE.len()).collect();
        }
        let line = Line::of(&cx.view, &names);
        let room = Rect::from_min_max(pos2(on_map.right() + part::L, all.top()), pos2(all.right() - part::L, all.bottom() - 1.0));
        let (em, long) = (cx.view.em() as f32, line.width as f32);
        if long > 0.0 && room.is_positive() {
            let scale = (SAMPLE_SIZE / em).min(room.width() / long);
            let origin = pos2(room.center().x - long * scale / 2.0, room.center().y + em * scale * BASE);
            let clip = ui.painter().with_clip_rect(ui.clip_rect().intersect(room));
            Stage { origin, scale }.draw(&clip, cx.ink, &line, |_| look.ink);
        }
        if wide > 0.0 { self.map.show(ui, cx, on_map, listing, words) } else { None }
    }

    fn text_field(&mut self, ui: &mut Ui, cx: &PlaceCx<'_>, words: &MastersWords) {
        let look = Look::of(ui);
        let band = ui.allocate_space(vec2(ui.available_width(), part::field() + 2.0 * part::M + 1.0)).1;
        ui.painter().rect_filled(band, 0.0, look.pane);
        ui.painter().hline(band.x_range(), band.bottom() - 0.5, Stroke::new(1.0, look.line));
        let rect = Rect::from_min_size(band.min + vec2(part::L, part::M), vec2(band.width() - 2.0 * part::L, part::field()));
        let mut text = self.shown_word(cx);
        let name = words.sample_text.as_str();
        let field = |ui: &mut Ui| Text::new(name, None).placeholder(name).icon(Icon::Type).live(ui, rect, &mut text);
        let typed = ui.push_id("masters.text", field).inner;
        if typed.entered.is_some() {
            self.text = Some(text);
        }
        // A field that is left empty goes back to a text of the font's own letters.
        if !typed.has_focus && self.text.as_deref().is_some_and(|text| text.trim().is_empty()) {
            self.text = None;
        }
    }

    /// The text in every master, or in every style while another list is in front. Gives the row that was pressed, and
    /// whether twice.
    fn text_rows(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, listing: &Listing, words: &MastersWords) -> Option<(Pick, bool)> {
        let look = Look::of(ui);
        let (rows, name): (&[Listed], &str) = match self.lists.tab {
            Tab::Masters => (&listing.masters, words.master_row.as_str()),
            Tab::Axes if listing.styles.is_empty() => (&listing.masters, words.master_row.as_str()),
            Tab::Styles | Tab::Axes => (&listing.styles, words.style_row.as_str()),
        };
        let names = self.word(cx);
        let selected = self.lists.picked();
        let follow = std::mem::take(&mut self.lists.follow);
        let scale = TEXT_SIZE / cx.view.em() as f32;
        let mut picked = None;
        for (nth, row) in rows.iter().enumerate() {
            let rect = ui.allocate_space(vec2(ui.available_width(), ROW + 1.0)).1;
            let on = selected.as_ref() == Some(&row.pick);
            if on && follow {
                ui.scroll_to_rect(rect, None);
            }
            if !ui.is_rect_visible(rect) {
                continue;
            }
            let response = press_on(ui, rect, ui.scope_id().with(("masters.row", nth)), &fill(name, "name", &row.weight.name), true, on);
            if on || response.hovered() {
                ui.painter().rect_filled(rect, 0.0, if on { look.soft } else { look.band });
            }
            ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, look.hair));
            let y = rect.center().y;
            let left = rect.left() + SIDE;
            let proposed = self.proposed_at(ui, cx, row);
            let middle = if proposed.is_some() { y - part::M } else { y };
            kit::lay_line(ui, pos2(left, middle), &row.weight.name, font(part::TEXT), look.quiet, NAMES - part::L);
            if let Some((note, _)) = &proposed {
                kit::lay_line(ui, pos2(left, y + part::M), note, font(size::SMALL), look.hold, NAMES - part::L);
            }
            let line = line_at(cx, proposed.as_ref().map_or(&row.weight, |(_, weight)| weight), &names);
            let room = Rect::from_min_max(pos2(left + NAMES, rect.top()), rect.max);
            let clip = ui.painter().with_clip_rect(ui.clip_rect().intersect(room));
            Stage { origin: pos2(room.left(), y + TEXT_SIZE * BASE), scale }.draw(&clip, cx.ink, &line, |_| look.ink);
            if response.clicked() || response.double_clicked() {
                picked = Some((row.pick.clone(), response.double_clicked()));
            }
        }
        if rows.is_empty() {
            let rect = ui.allocate_space(vec2(ui.available_width(), ROW)).1;
            say(ui, rect.center(), Align2::CENTER_CENTER, words.no_styles.as_str(), font(part::TEXT), look.quiet);
        }
        picked
    }

    /// Where a style goes once the places that are proposed for its stem are taken (`steps.rs`): what its row says, and the
    /// weight there.
    fn proposed_at(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>, row: &Listed) -> Option<(String, Weight)> {
        let Pick::Style(index) = row.pick else { return None };
        self.proposal.as_ref()?;
        let family = self.family(cx);
        let style = family.styles.iter().find(|style| style.instance == Some(index))?;
        let to = self.proposed(&family, style)?;
        let now = self.stem_at(cx, &style.weight).map_or_else(|| "–".to_string(), |v| number(v.round()));
        let words = Env::of(ui).words::<WeightsWords>();
        let note = fill(&fill(words.stem_goes.as_str(), "now", &now), "then", &number(to.stem.round()));
        Some((note, Self::moved(cx, &family, style, to.to)))
    }
}
