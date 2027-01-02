//! The pages of a window in a menu at its side: an icon and a name each, the chosen one on gray. One stop for Tab, which the
//! arrows go through.

use egui::{Align2, FontId, Key, Rect, Sense, Ui, pos2, vec2};
use glyphcraft_kit::controls::{fresh, idle_keys, words_in};
use glyphcraft_kit::{Look, Way, gap, icons, size, t};

use super::stop;

const ROW: f32 = 32.0;
/// Under this width only the icons stand, and the names are their tips.
const NAMED: f32 = 100.0;

pub struct PageMenu<'a> {
    /// The name and the icon of each page.
    pub pages: &'a [(&'static str, &'a str)],
}

impl PageMenu<'_> {
    /// Fills the width there is; gives the page that was asked for.
    pub fn show(self, ui: &mut Ui, now: usize) -> Option<usize> {
        let width = ui.available_width();
        let named = width >= NAMED;
        let top = ui.cursor().top();
        let height = size::row(ROW) * self.pages.len() as f32;
        let (whole, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        let keys = stop(ui, ui.scope_id().with("pages"), whole);
        let look = Look::of(ui);
        let mut asked = None;
        if keys.has {
            idle_keys(ui, ui.scope_id().with("pages"));
        }
        if keys.has && fresh(ui) {
            let (down, up) = ui.input(|input| (input.key_pressed(Key::ArrowDown), input.key_pressed(Key::ArrowUp)));
            if down && now.saturating_add(1) < self.pages.len() {
                asked = Some(now.saturating_add(1));
            }
            if up && now > 0 {
                asked = Some(now.saturating_sub(1));
            }
        }
        for (at, (name, icon)) in self.pages.iter().enumerate() {
            let place = Rect::from_min_size(pos2(whole.left(), top + size::row(ROW) * at as f32), vec2(width, size::row(ROW)));
            let page = ui.interact(place, ui.scope_id().with(("page", at)), Sense::CLICK);
            page.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, at == now, t(name)));
            if at == now {
                ui.painter().rect_filled(place, size::RADIUS, look.edge);
            } else if page.hovered() {
                ui.painter().rect_filled(place, size::RADIUS, look.hover);
            }
            if at == now && keys.ring {
                ui.painter().rect_stroke(place, size::RADIUS, egui::Stroke::new(2.0, look.hold), egui::StrokeKind::Inside);
            }
            let ink = if at == now { look.text } else { look.quiet };
            let way = Way::of(place);
            let middle = if named { place.left() + gap::s() + size::ICON / 2.0 } else { place.center().x };
            icons::paint(ui.painter(), way.pos(pos2(middle, place.center().y)), icon, size::ICON, ink);
            if named {
                let room = place.with_min_x(middle + size::ICON / 2.0 + gap::s());
                words_in(ui, way.rect(room), *name, FontId::proportional(size::WORDS), look.text, Align2::LEFT_CENTER);
            }
            if page.clicked() {
                keys.take(ui, false);
                asked = Some(at);
            }
            if !named {
                page.on_hover_text(t(name));
            }
        }
        asked
    }
}
