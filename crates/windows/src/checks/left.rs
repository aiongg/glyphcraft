//! The left of the window Checks: what is checked, the four counts that are switches, and a row for each kind of problem.

use egui::{Align, Align2, Color32, FontId, Key, Layout, Rect, Role, ScrollArea, Sense, Stroke, StrokeKind, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use glyphcraft_kit::controls::{button_if, fresh, icon_button, pick, words_in};
use glyphcraft_kit::menu::{context_menu, menu_row};
use glyphcraft_kit::{Look, all_unsorted, gap, icons, size, unsorted};
use glyphcraft_widgets::blocks::{Tabs, ring_part, stop};

use super::found::{ERROR, Kind, Missed, WARNING};
use super::{Deed, IGNORED, RANGES};

pub const WIDTH: f32 = 292.0;
/// The height of a switch, of a row, and of the foot.
const CHIP: f32 = 26.0;
const ROW: f32 = 30.0;
/// A check that did not run: its name over the reason.
const MISSED: f32 = 40.0;
const FOOT: f32 = 46.0;
const SIGN: f32 = size::ICON;

pub struct Left<'a> {
    pub range: usize,
    pub selected_only: bool,
    /// Whether a glyph is selected.
    pub can_select: bool,
    /// How much of the run is done, while there is one.
    pub running: Option<f32>,
    /// The font changed since the run.
    pub stale: bool,
    /// Errors, warnings, hints and what is ignored; `None` before the first run is done.
    pub counts: Option<[usize; 4]>,
    pub on: [bool; 4],
    pub kinds: &'a [&'a Kind],
    /// The checks that did not run.
    pub missed: &'a [Missed],
    pub chosen: Option<&'a str>,
    /// Whether Repair All has something to do.
    pub repairs: bool,
    pub saves: bool,
}

/// The ground of what is chosen: gray on gray.
pub fn ground(look: &Look) -> Color32 {
    look.ink.gamma_multiply(0.12)
}

/// The sign of a severity and its color.
pub fn sign(severity: u8, look: &Look) -> (&'static str, Color32) {
    match severity {
        ERROR => ("warning", look.bad),
        WARNING => ("warning", look.warn),
        _ => ("info", look.quiet),
    }
}

/// The ring around what Tab went to.
pub fn ring(ui: &Ui, rect: Rect) {
    ui.painter().rect_stroke(rect, size::RADIUS, Stroke::new(2.0, Look::of(ui).hold), StrokeKind::Inside);
}

impl Left<'_> {
    pub fn show(self, ui: &mut Ui, rect: Rect, deeds: &mut Vec<Deed>) {
        let look = Look::of(ui);
        ui.painter().rect_filled(rect, 0.0, look.band);
        ui.painter().vline(rect.right() - 0.5, rect.y_range(), look.rule());

        let top = Rect::from_min_size(rect.min + vec2(gap::m(), gap::m()), vec2(rect.width() - 2.0 * gap::m(), size::control()));
        let mut row = ui.new_child(UiBuilder::new().max_rect(top).id_salt("top").layout(Layout::left_to_right(Align::Center)));
        row.spacing_mut().item_spacing.x = gap::s();
        self.top(&mut row, deeds);

        let chips = Rect::from_min_size(top.left_bottom() + vec2(0.0, gap::s()), vec2(top.width(), size::row(CHIP)));
        self.chips(ui, chips, deeds);

        let (high, low) = (chips.bottom() + 10.0, rect.bottom() - size::row(FOOT));
        ui.painter().hline(rect.x_range(), high, look.rule());
        ui.painter().hline(rect.x_range(), low, look.rule());
        let rows = Rect::from_min_max(pos2(rect.left(), high + 1.0), pos2(rect.right() - 1.0, low.max(high + 1.0)));
        self.rows(ui, rows, deeds);

        let foot = Rect::from_min_max(pos2(top.left(), low), pos2(top.right(), rect.bottom()));
        let mut foot = ui.new_child(UiBuilder::new().max_rect(foot).id_salt("foot").layout(Layout::left_to_right(Align::Center)));
        if !self.kinds.is_empty() && button_if(&mut foot, "Repair All…", self.repairs) {
            deeds.push(Deed::RepairAll);
        }
        foot.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if icon_button(ui, "export", "Save Report…", self.saves) {
                deeds.push(Deed::Save);
            }
        });
    }

    fn top(&self, ui: &mut Ui, deeds: &mut Vec<Deed>) {
        let names: Vec<String> = RANGES.iter().map(|one| one.0.to_owned()).collect();
        // What the two switches and the icon leave of the row.
        let switches = 2.0 * (size::ICON + 2.0 * gap::s()) + 4.0;
        let width = ui.available_width() - switches - size::control() - 2.0 * gap::s();
        if let Some(at) = pick(ui, "Range", self.range, &all_unsorted(&names), width) {
            deeds.push(Deed::Range(at));
        }
        let off: &[usize] = if self.can_select { &[] } else { &[1] };
        let glyphs = Tabs::new("Glyphs", &["All Glyphs", "Selected Glyphs"], usize::from(self.selected_only));
        if let Some(at) = glyphs.icons(&["glyphs-all", "glyphs-selected"]).off(off).show(ui) {
            deeds.push(Deed::SelectedOnly(at == 1));
        }
        match self.running {
            Some(part) => {
                if progress(ui, part) {
                    deeds.push(Deed::Stop);
                }
            }
            None => {
                let tip = if self.stale { "Check Again: The font changed" } else { "Check Again" };
                let place = Rect::from_min_size(ui.cursor().min, vec2(size::control(), size::control()));
                if icon_button(ui, "refresh", tip, true) {
                    deeds.push(Deed::Again);
                }
                if self.stale {
                    let look = Look::of(ui);
                    let at = pos2(place.right() - 4.0, ui.max_rect().center().y - 7.0);
                    ui.painter().circle(at, 3.5, look.unsaved, Stroke::new(1.0, look.band));
                }
            }
        }
    }

    fn chips(&self, ui: &mut Ui, rect: Rect, deeds: &mut Vec<Deed>) {
        let look = Look::of(ui);
        let font = FontId::proportional(size::WORDS);
        let mut left = rect.left();
        for (at, name) in ["Errors", "Warnings", "Hints", "Ignored"].into_iter().enumerate() {
            let count = self.counts.and_then(|counts| counts.get(at).copied());
            let on = self.on.get(at) == Some(&true) && count.is_some_and(|count| count > 0);
            let words = count.map(|count| count.to_string()).unwrap_or_default();
            let width = ui.painter().layout_no_wrap(words.clone(), font.clone(), look.text).size().x.ceil() + 2.0 * gap::s() + SIGN + 5.0;
            let from = if at == IGNORED { rect.right() - width } else { left };
            let chip = Rect::from_min_size(pos2(from, rect.top()), vec2(width, size::row(CHIP)));
            left = chip.right() + gap::xs();
            let can = count.is_some_and(|count| count > 0);
            let response = ui.interact(chip, ui.scope_id().with(("count", at)), if can { Sense::click() } else { Sense::hover() });
            response.widget_info(|| WidgetInfo::selected(Role::CheckBox, can, on, name));
            if on {
                ui.painter().rect_filled(chip, size::RADIUS, ground(&look));
            } else if can && response.hovered() {
                ui.painter().rect_filled(chip, size::RADIUS, look.hover);
            }
            let (icon, ink) = if at == IGNORED { ("eye-off", look.quiet) } else { sign(u8::try_from(at).unwrap_or(u8::MAX), &look) };
            let ink = if can { ink } else { look.pale };
            icons::paint(ui.painter(), pos2(chip.left() + gap::s() + SIGN / 2.0, chip.center().y), icon, SIGN, ink);
            let place = chip.with_min_x(chip.left() + gap::s() + SIGN + 5.0);
            words_in(ui, place, unsorted(&words), font.clone(), if on { look.text } else { look.quiet }, Align2::LEFT_CENTER);
            if response.has_focus() {
                ring(ui, chip);
            }
            if response.on_hover_text(name).clicked() {
                deeds.push(Deed::Turn(at));
            }
        }
    }

    fn rows(&self, ui: &mut Ui, rect: Rect, deeds: &mut Vec<Deed>) {
        let look = Look::of(ui);
        let count = self.kinds.len();
        let now = self.kinds.iter().position(|kind| Some(kind.check.as_str()) == self.chosen);
        let mut ui = ui.new_child(UiBuilder::new().max_rect(rect).id_salt("kinds"));
        let keys = stop(&ui, ui.scope_id().with("keys"), rect);
        let mut to = None;
        if keys.has && fresh(&ui) && count > 0 {
            let (down, up) = ui.input(|input| (input.num_presses(Key::ArrowDown), input.num_presses(Key::ArrowUp)));
            let next = now.unwrap_or(0).saturating_add(down).min(count - 1).saturating_sub(up);
            to = Some(next).filter(|next| Some(*next) != now);
        }
        let mut took = false;
        ScrollArea::vertical().auto_shrink(false).max_height(rect.height()).show_viewport(&mut ui, |ui, seen| {
            let problems = count as f32 * size::row(ROW) + 2.0 * gap::s();
            ui.set_height(problems + self.missed.len() as f32 * size::row(MISSED));
            let all = ui.max_rect();
            let place = |at: usize| {
                let corner = pos2(all.left() + gap::s(), all.top() + gap::s() + at as f32 * size::row(ROW));
                Rect::from_min_size(corner, vec2(rect.width() - 2.0 * gap::s(), size::row(ROW)))
            };
            if let Some(to) = to {
                ui.scroll_to_rect(place(to).expand(gap::s()), None);
            }
            for (at, kind) in self.kinds.iter().enumerate() {
                let row = place(at);
                if row.bottom() < all.top() + seen.min.y || row.top() > all.top() + seen.max.y {
                    continue;
                }
                let response = ui.interact(row, ui.scope_id().with(&kind.check), Sense::click());
                response.widget_info(|| WidgetInfo::selected(Role::Button, true, now == Some(at), &kind.label));
                if now == Some(at) {
                    ui.painter().rect_filled(row, size::RADIUS, ground(&look));
                } else if response.hovered() {
                    ui.painter().rect_filled(row, size::RADIUS, look.hover);
                }
                if keys.ring && now == Some(at) || response.has_focus() {
                    ring(ui, row);
                }
                self.row(ui, row.shrink2(vec2(9.0, 0.0)), kind);
                context_menu(ui, &response, unsorted(&kind.label), |ui| menu(ui, kind, deeds));
                if response.clicked() {
                    (to, took) = (Some(at), true);
                }
            }
            // After the problems, the checks that did not run.
            for (at, missed) in self.missed.iter().enumerate() {
                let corner = pos2(all.left() + gap::s(), all.top() + problems + at as f32 * size::row(MISSED));
                let row = Rect::from_min_size(corner, vec2(rect.width() - 2.0 * gap::s(), size::row(MISSED)));
                if row.bottom() < all.top() + seen.min.y || row.top() > all.top() + seen.max.y {
                    continue;
                }
                let leads = missed.error.is_some();
                let sense = if leads { Sense::click() } else { Sense::hover() };
                let response = ui.interact(row, ui.scope_id().with(("missed", at)), sense);
                response.widget_info(|| WidgetInfo::labeled(Role::Button, leads, format!("{}, {}", missed.name, missed.why)));
                if leads && response.hovered() {
                    ui.painter().rect_filled(row, size::RADIUS, look.hover);
                }
                if response.has_focus() {
                    ring(ui, row);
                }
                let inner = row.shrink2(vec2(9.0, 0.0));
                icons::paint(ui.painter(), pos2(inner.left() + SIGN / 2.0, row.center().y), "minus", SIGN, look.quiet);
                let words = inner.with_min_x(inner.left() + SIGN + 9.0);
                words_in(
                    ui,
                    words.with_max_y(row.center().y),
                    unsorted(&missed.name),
                    FontId::proportional(size::WORDS),
                    look.quiet,
                    Align2::LEFT_BOTTOM,
                );
                words_in(
                    ui,
                    words.with_min_y(row.center().y),
                    unsorted(&missed.why),
                    FontId::proportional(size::SMALL),
                    look.quiet,
                    Align2::LEFT_TOP,
                );
                if response.clicked()
                    && let Some(error) = &missed.error
                {
                    deeds.push(Deed::Code(error.clone()));
                }
            }
        });
        if took {
            keys.take(&ui, false);
        }
        if let Some(kind) = to.and_then(|to| self.kinds.get(to)) {
            deeds.push(Deed::Choose(kind.check.clone()));
        }
    }

    fn row(&self, ui: &Ui, row: Rect, kind: &Kind) {
        let look = Look::of(ui);
        let open = if self.on.get(usize::from(kind.severity)) == Some(&true) { kind.open() } else { 0 };
        let (icon, ink) = sign(kind.severity, &look);
        // A kind of which only ignored ones are seen is pale.
        let (icon, ink, text, count) = match open {
            0 => ("eye-off", look.quiet, look.quiet, kind.ignored()),
            open => (icon, ink, look.text, open),
        };
        icons::paint(ui.painter(), pos2(row.left() + SIGN / 2.0, row.center().y), icon, SIGN, ink);
        let font = FontId::proportional(size::WORDS);
        let count = count.to_string();
        let wide = ui.painter().layout_no_wrap(count.clone(), font.clone(), look.quiet).size().x;
        words_in(ui, row, unsorted(&count), font.clone(), look.quiet, Align2::RIGHT_CENTER);
        let name = Rect::from_min_max(pos2(row.left() + SIGN + 9.0, row.top()), pos2(row.right() - wide - gap::s(), row.bottom()));
        words_in(ui, name, unsorted(&kind.label), font, text, Align2::LEFT_CENTER);
    }
}

fn menu(ui: &mut Ui, kind: &Kind, deeds: &mut Vec<Deed>) {
    if kind.repairable && menu_row(ui, "Repair…", true) {
        deeds.push(Deed::Repair(kind.check.clone()));
    }
    let glyphs = kind.glyphs();
    if menu_row(ui, "Select All Glyphs with This Problem", !glyphs.is_empty()) {
        deeds.push(Deed::Select(glyphs));
    }
    if menu_row(ui, "Ignore…", kind.open() > 0) {
        deeds.push(Deed::Ignore(kind.check.clone(), kind.label.clone(), Vec::new()));
    }
}

/// The ring that fills while the font is checked; `true` when it was pressed.
fn progress(ui: &mut Ui, part: f32) -> bool {
    let look = Look::of(ui);
    let (place, response) = ui.allocate_exact_size(vec2(size::control(), size::control()), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Stop Checking"));
    if response.hovered() {
        ui.painter().rect_filled(place, size::RADIUS, look.hover);
    }
    ring_part(ui, place.center(), 0.0, part);
    if response.has_focus() {
        ring(ui, place);
    }
    response.on_hover_text("Stop Checking").clicked()
}
