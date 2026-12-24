//! The panel of setups: how this window is divided, and the arrangements kept under a name.

use craft::ui::runtime::env::Env;
use egui::{Align, Align2, Id, Layout, Rect, Ui, pos2, vec2};

use super::Places;
use super::arrange::{Arrangement, Beside};
use crate::app::GlyphCraftApp;
use crate::places::kit::{self, Icon, say};
use crate::places::tokens::{Look, bold, gap, size};

craft::ui::words! {
    /// The words of the panel of setups.
    pub struct SetupWords {
        window: "glyphcraftSetup.window" = "This window";
        one: "glyphcraftSetup.one" = "One place";
        right: "glyphcraftSetup.right" = "Two, side by side";
        below: "glyphcraftSetup.below" = "Two, one below";
        with: "glyphcraftSetup.with" = "Second place";
        left_pane: "glyphcraftSetup.leftPane" = "Left pane";
        right_pane: "glyphcraftSetup.rightPane" = "Right pane";
        kept: "glyphcraftSetup.kept" = "Kept setups";
        name: "glyphcraftSetup.name" = "Name for this setup";
        keep: "glyphcraftSetup.keep" = "Keep";
        forget: "glyphcraftSetup.forget" = "Forget this setup";
        plain: "glyphcraftSetup.plain" = "As it came";
    }
}

/// The panel's state.
pub struct Panel {
    pub open: bool,
    /// The button it hangs under.
    pub under: Rect,
    name: String,
}

impl Default for Panel {
    fn default() -> Self {
        Panel { open: false, under: Rect::ZERO, name: String::new() }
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
    let area = egui::Area::new(Id::new("places.setup")).order(egui::Order::Foreground).fixed_pos(at).show(ui.ctx(), |ui| {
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
    let now = places.second.as_ref().map(|_| places.window.beside);
    let other = if places.first.place == super::super::draw::DEF.id { super::super::space::DEF.id } else { super::super::draw::DEF.id };
    let second = places.second.as_ref().map_or(other, |s| s.place);
    for (icon, title, to) in
        [(Icon::Setup, &words.one, None), (Icon::Beside, &words.right, Some(Beside::Right)), (Icon::Below, &words.below, Some(Beside::Below))]
    {
        if kit::row(ui, Some(icon), title.as_str(), "", now == to).clicked() && now != to {
            places.settle(app);
            match to {
                Some(beside) if places.second.is_some() => places.window.beside = beside,
                Some(beside) => places.beside(Some((second, beside))),
                None => places.beside(None),
            }
        }
    }
    if places.second.is_some() {
        let choices: Vec<_> = places.shown().map(|d| craft::ui::contract::Entry::new(d.id, (d.title)(ui))).collect();
        if let Some(id) = kit::pick(ui, words.with.as_str(), &second, &choices, ui.available_width()) {
            places.go(app, true, id, &serde_json::Value::Null);
        }
    }
    let first = &mut places.window.first;
    if kit::switch(ui, words.left_pane.as_str(), first.left.open) {
        first.left.open = !first.left.open;
    }
    if kit::switch(ui, words.right_pane.as_str(), first.right.open) {
        first.right.open = !first.right.open;
    }
    ui.add_space(gap::S);
    head(ui, words.kept.as_str());
    if kit::row(ui, None, words.plain.as_str(), "", false).clicked() {
        places.settle(app);
        places.arrange(Arrangement::default());
        places.setup = None;
    }
    let names: Vec<String> = places.setups.named.iter().map(|s| s.name.clone()).collect();
    for name in names {
        let rect = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), 32.0));
        let bin = Rect::from_min_size(pos2(rect.right() - 32.0, rect.top()), vec2(32.0, 32.0));
        let on = places.setup.as_deref() == Some(&name);
        let taken =
            kit::part(ui, Rect::from_min_max(rect.min, pos2(bin.left(), rect.bottom())), (&name, "row"), Layout::top_down(Align::Min), |ui| {
                kit::row(ui, None, &name, "", on).clicked()
            });
        let forgot = kit::part(ui, bin, (&name, "bin"), Layout::left_to_right(Align::Center), |ui| {
            kit::icon_button(ui, Icon::Close, words.forget.as_str(), "", None, true).clicked()
        });
        ui.allocate_space(rect.size());
        if taken {
            take(places, app, &name);
        }
        if forgot {
            places.setups.remove(&name);
        }
    }
    ui.add_space(gap::S);
    let line = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), 30.0));
    let (field, button) =
        (Rect::from_min_max(line.min, line.max - vec2(72.0, 0.0)), Rect::from_min_max(pos2(line.right() - 64.0, line.top()), line.max));
    let mut name = std::mem::take(&mut places.panel.name);
    kit::find(ui, field, Id::new("places.setup.name"), words.name.as_str(), &mut name);
    let ready = !name.trim().is_empty();
    let keep = kit::part(ui, button, "keep", Layout::top_down(Align::Min), |ui| kit::button(ui, words.keep.as_str(), true, ready).clicked());
    ui.allocate_space(line.size());
    if keep && ready {
        let window = places.arrangement();
        if places.setups.save(&name, &window) {
            places.setup = Some(name.trim().to_string());
            name.clear();
        }
    }
    places.panel.name = name;
}
