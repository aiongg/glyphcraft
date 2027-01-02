//! Rows that open: a name, a few words at its end, and under the open one its text. One stop for Tab: ↑ and ↓ go through the
//! rows, Space or Return opens and closes one.

use egui::{Align2, FontId, Key, RichText, Role, ScrollArea, Sense, Ui, WidgetInfo, pos2, vec2};
use glyphcraft_kit::controls::{fresh, words_in};
use glyphcraft_kit::{Look, Way, gap, icons, own, size, t};

use super::{edge, stop};

const ROW: f32 = 34.0;

pub struct OpenRow<'a> {
    /// A text of the app.
    pub name: &'static str,
    /// A name or a number.
    pub end: &'a str,
    /// Texts of others, such as licenses: they show as they are.
    pub text: &'a [String],
}

/// What a person is at in the rows.
#[derive(Clone, Copy, Default)]
pub struct Opened {
    pub at: usize,
    pub open: Option<usize>,
}

/// Shows the rows, at most `height` high; more scroll.
pub fn open_rows(ui: &mut Ui, rows: &[OpenRow<'_>], state: &mut Opened, height: f32) {
    let look = Look::of(ui);
    let id = ui.scope_id().with("open rows");
    let mut toggle = None;
    let mut reveal = false;
    let out = ui.scope(|ui| {
        ScrollArea::vertical().id_salt("open rows").max_height(height).auto_shrink([false, true]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let width = ui.available_width();
            let keys = stop(ui, id, egui::Rect::from_min_size(ui.cursor().min, vec2(width, rows.len() as f32 * size::row(ROW))));
            if keys.has && fresh(ui) {
                let (down, up, turn) = ui.input(|input| {
                    let turn = input.key_pressed(Key::Space) || input.key_pressed(Key::Enter);
                    (input.key_pressed(Key::ArrowDown), input.key_pressed(Key::ArrowUp), turn)
                });
                if down || up {
                    let to = if down { state.at.saturating_add(1) } else { state.at.saturating_sub(1) };
                    state.at = to.min(rows.len().saturating_sub(1));
                    reveal = true;
                }
                if turn {
                    toggle = Some(state.at);
                }
            }
            for (at, row) in rows.iter().enumerate() {
                let (rect, response) = ui.allocate_exact_size(vec2(width, size::row(ROW)), Sense::CLICK);
                let open = state.open == Some(at);
                response.widget_info(|| WidgetInfo::selected(Role::ListItem, true, open, format!("{}, {}", t(row.name), row.end)));
                if at > 0 {
                    ui.painter().hline(rect.x_range(), rect.top(), egui::Stroke::new(1.0, look.line));
                }
                if keys.ring && state.at == at {
                    ui.painter().rect_stroke(rect, size::RADIUS, egui::Stroke::new(2.0, look.hold), egui::StrokeKind::Inside);
                } else if response.hovered() {
                    ui.painter().rect_filled(rect.shrink(1.0), size::RADIUS, look.hover);
                }
                if reveal && state.at == at {
                    ui.scroll_to_rect(rect, None);
                }
                let way = Way::of(rect);
                let inner = rect.shrink2(vec2(gap::m(), 0.0));
                let turn = if open { "chevron-down" } else { "chevron-right" };
                icons::paint(ui.painter(), way.pos(pos2(inner.right() - size::ICON / 2.0, inner.center().y)), turn, size::ICON, look.quiet);
                let ends = inner.with_max_x(inner.right() - size::ICON - gap::s());
                words_in(ui, way.rect(ends), own(row.end), FontId::proportional(size::SMALL), look.quiet, Align2::RIGHT_CENTER);
                let end = ui.painter().layout_no_wrap(row.end.to_owned(), FontId::proportional(size::SMALL), look.quiet).size().x;
                let name = inner.with_max_x(ends.right() - end - gap::m());
                words_in(ui, way.rect(name), row.name, FontId::proportional(size::WORDS), look.text, Align2::LEFT_CENTER);
                if response.clicked() {
                    keys.take(ui, false);
                    state.at = at;
                    toggle = Some(at);
                }
                if open {
                    egui::Frame::new().inner_margin(egui::Margin::symmetric(gap::m() as i8, gap::s() as i8)).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = gap::s();
                        for words in row.text {
                            ui.add(egui::Label::new(RichText::new(words).size(size::SMALL).color(look.quiet)).wrap());
                        }
                    });
                }
            }
        });
    });
    edge(ui, out.response.rect, false);
    if let Some(at) = toggle {
        state.open = (state.open != Some(at)).then_some(at);
        ui.ctx().request_repaint();
    }
}
