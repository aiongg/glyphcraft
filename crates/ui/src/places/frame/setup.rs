//! The panel under Setup: the panes of this window. Arrangements kept under a name and a second place have no controls
//! here yet; `places.arrange` and `places.go` reach both.

use craft::ui::runtime::env::Env;
use egui::{Align, Align2, Id, Layout, Rect, Ui, pos2, vec2};

use super::Places;
use super::arrange::Arrangement;
use crate::app::GlyphCraftApp;
use crate::places::kit::{self, say};
use crate::places::tokens::{Look, bold, gap, size};

craft::ui::words! {
    /// The words of the panel under Setup.
    pub struct SetupWords {
        window: "glyphcraftSetup.window" = "This window";
        left_pane: "glyphcraftSetup.leftPane" = "Left pane";
        right_pane: "glyphcraftSetup.rightPane" = "Right pane";
        plain: "glyphcraftSetup.plain" = "As it came";
    }
}

/// The panel's state.
pub struct Panel {
    pub open: bool,
    /// The button it hangs under.
    pub under: Rect,
}

impl Default for Panel {
    fn default() -> Self {
        Panel { open: false, under: Rect::ZERO }
    }
}

/// Takes the setup `name`.
pub fn take(places: &mut Places, app: &mut GlyphCraftApp, name: &str) {
    if let Some(window) = places.setups.find(name) {
        places.settle(app);
        places.arrange(window);
        places.setup = Some(name.to_string());
    }
}

const WIDTH: f32 = 300.0;

pub fn show(ui: &mut Ui, places: &mut Places, app: &mut GlyphCraftApp) {
    if !places.panel.open {
        return;
    }
    let words = Env::of(ui).words::<SetupWords>();
    let under = places.panel.under;
    let at = pos2((under.right() - WIDTH).max(gap::S), under.bottom() + 6.0);
    let area = egui::Area::new(Id::unique("places.setup")).order(egui::Order::Foreground).fixed_pos(at).show(ui.ctx(), |ui| {
        let ground = ui.painter().add(egui::Shape::Noop);
        let area = Rect::from_min_size(at + vec2(gap::M, gap::M), vec2(WIDTH - 2.0 * gap::M, 10_000.0));
        let used = {
            let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(area).layout(Layout::top_down(Align::Min)));
            inner.spacing_mut().item_spacing = egui::Vec2::ZERO;
            content(&mut inner, places, app, &words);
            inner.min_rect()
        };
        let rect = Rect::from_min_max(at, pos2(at.x + WIDTH, used.bottom() + gap::M));
        ui.allocate_rect(rect, egui::Sense::hover());
        let look = Look::of(ui);
        let shadow = egui::Shadow { offset: [0, 10], blur: 36, spread: 0, color: look.shade };
        let edge = egui::epaint::RectShape::new(rect, size::RADIUS_MENU, look.paper, look.rule(), egui::StrokeKind::Outside);
        ui.painter().set(ground, egui::Shape::Vec(vec![shadow.as_shape(rect, size::RADIUS_MENU).into(), edge.into()]));
        rect
    });
    let pressed = ui.ctx().input(|i| i.pointer.any_pressed().then(|| i.pointer.interact_pos()).flatten());
    let outside = pressed
        .is_some_and(|p| !area.inner.contains(p) && !under.contains(p) && ui.ctx().layer_id_at(p).is_none_or(|l| l.order < egui::Order::Foreground));
    if outside || ui.ctx().input(|i| i.key_pressed(egui::Key::Escape)) {
        places.panel.open = false;
    }
}

fn head(ui: &mut Ui, words: &str) {
    let look = Look::of(ui);
    let rect = ui.allocate_space(vec2(ui.available_width(), 26.0)).1;
    say(ui, pos2(rect.left() + gap::S, rect.center().y), Align2::LEFT_CENTER, words, bold(size::SMALL), look.quiet);
}

fn content(ui: &mut Ui, places: &mut Places, app: &mut GlyphCraftApp, words: &SetupWords) {
    head(ui, words.window.as_str());
    let first = &mut places.window.first;
    if kit::switch(ui, words.left_pane.as_str(), first.left.open) {
        first.left.open = !first.left.open;
    }
    if kit::switch(ui, words.right_pane.as_str(), first.right.open) {
        first.right.open = !first.right.open;
    }
    if kit::row(ui, None, words.plain.as_str(), "", false).clicked() {
        places.settle(app);
        places.arrange(Arrangement::default());
    }
}
