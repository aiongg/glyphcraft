//! One place in the window: its options row, its panes, its middle and the row of weights.

use craft::ui::contract::ShowContainer as _;
use craft::ui::layout_components::Stack;
use craft::ui::runtime::env::Env;
use craft::ui::runtime::focus::{self, FocusTarget, KeepKeys, KeyUse};
use egui::{Align, CursorIcon, Id, Layout, Pos2, Rect, Role, Sense, Stroke, Ui, WidgetInfo, pos2, vec2};

use super::{FrameWords, Places, split_bottom, split_top, weights_row};
use crate::app::GlyphCraftApp;
use crate::app::timing::time;
use crate::places::kit::{self, Icon, Way};
use crate::places::tokens::{Look, gap, part, size};
use crate::places::used::{self, Part};
use crate::places::{Parts, def};

/// Shows a slot in `rect`; `second` is the one beside the first.
pub fn show(ui: &mut Ui, rect: Rect, places: &mut Places, app: &mut GlyphCraftApp, second: bool) {
    let look = Look::of(ui);
    let Some((parts, clean)) = places.with(app, second, |made, cx| (made.parts(cx), made.clean())) else { return };
    let slot = if second { places.second.as_mut() } else { Some(&mut places.first) };
    if let Some(slot) = slot {
        slot.parts = parts;
    }
    // A press anywhere in the slot gives it the keys.
    if places.second.is_some() && ui.ctx().input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| rect.contains(p))) {
        places.on_second = second;
    }
    let mut rest = rect;
    if second {
        let (head, below) = split_top(rest, size::guest());
        guest_head(ui, head, places, app, parts);
        rest = below;
    }
    if parts.options && !places.strips() {
        let (row, below) = split_top(rest, if second { size::guest() } else { size::options() });
        ui.painter().rect_filled(row, 0.0, look.pane);
        ui.painter().hline(row.x_range(), row.top() + 0.5, look.rule());
        ui.painter().hline(row.x_range(), row.bottom() - 0.5, look.rule());
        let inside = row.shrink2(vec2(part::M, 1.0));
        if !clean {
            places.with(app, second, |made, cx| {
                // It has the options of what one does in the middle.
                let here = Part { slot: cx.slot, place: cx.place, name: used::MIDDLE };
                used::part(ui, row, here, |ui| {
                    kit::part(ui, inside, (cx.slot, "options"), Layout::left_to_right(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = part::S;
                        time("options", || made.options(ui, cx));
                    });
                });
            });
        }
        rest = below;
    } else {
        ui.painter().hline(rest.x_range(), rest.top() + 0.5, look.rule());
        rest.min.y += 1.0;
    }
    if !second && places.docks() {
        crate::places::edit::frame::show(ui, rest, places, app, parts, clean);
    } else {
        panes(ui, rest, places, app, second, parts, clean);
    }
}

/// The bar of the second place: which place it is, whether it follows the first, and closing it.
fn guest_head(ui: &mut Ui, head: Rect, places: &mut Places, app: &mut GlyphCraftApp, parts: Parts) {
    let look = Look::of(ui);
    let words = Env::of(ui).words::<FrameWords>();
    ui.painter().rect_filled(head, 0.0, look.frame);
    let now = places.second.as_ref().map_or("", |s| s.place);
    let choices: Vec<_> =
        super::super::PLACES.iter().filter(|d| d.shows || d.id == now).map(|d| craft::ui::contract::Entry::new(d.id, (d.title)(ui))).collect();
    let inside = head.shrink2(vec2(gap::S, 0.0));
    let mut go = None;
    let mut close = false;
    let mut link = None;
    kit::part(ui, inside, "guest", Layout::left_to_right(Align::Center), |ui| {
        go = kit::pick(ui, words.place.as_str(), &now, &choices, 112.0);
        ui.with_layout(kit::from_end(Align::Center), |ui| {
            close = kit::icon_button(ui, Icon::Close, words.close.as_str(), "", None, true).clicked();
            if let Some(setup) = &mut places.window.second {
                if parts.right && kit::icon_button(ui, Icon::PaneRight, words.width_right.as_str(), "", Some(setup.right.open), true).clicked() {
                    setup.right.open = !setup.right.open;
                }
                if parts.left && kit::icon_button(ui, Icon::PaneLeft, words.width_left.as_str(), "", Some(setup.left.open), true).clicked() {
                    setup.left.open = !setup.left.open;
                }
                if kit::icon_button(ui, Icon::Chain, words.linked.as_str(), "", Some(setup.linked), true).clicked() {
                    link = Some(!setup.linked);
                }
            }
        });
    });
    if let Some(d) = go.and_then(def) {
        places.go(app, true, d.id, &serde_json::Value::Null);
    }
    if let Some(link) = link {
        places.link(link);
        if link && places.edits(false) && places.edits(true) {
            places.pass_letter(app, false);
        }
    }
    if close {
        places.settle(app);
        places.beside(None);
    }
}

fn panes(ui: &mut Ui, rect: Rect, places: &mut Places, app: &mut GlyphCraftApp, second: bool, parts: Parts, clean: bool) {
    let look = Look::of(ui);
    let words = Env::of(ui).words::<FrameWords>();
    let bare = places.window.bare;
    let setup = if second { places.window.second.clone().unwrap_or_default() } else { places.window.first.clone() };
    let mut room = rect.width() - size::MIDDLE_MIN;
    let mut take = |shows: bool, width: f32| {
        let width = if shows && !bare && room >= *size::PANE.start() { width.min(room) } else { 0.0 };
        room -= width;
        width
    };
    let left = take(parts.left && setup.left.open, setup.left.width);
    let panel = places.with(app, second, |made, _| made.right_panel()).flatten();
    let right = take(parts.right && setup.right.open, setup.right.width.max(panel.unwrap_or(0.0)));
    places.with(app, second, |made, _| made.right_shows(right > 0.0));
    // The left pane is the first one: from the right it stands at the right, and the right one at the left.
    let way = Way::of(rect);
    let left_rect = Rect::from_min_max(rect.min, pos2(rect.left() + left, rect.bottom()));
    let right_rect = Rect::from_min_max(pos2(rect.right() - right, rect.top()), rect.max);
    let middle = Rect::from_min_max(pos2(left_rect.right(), rect.top()), pos2(right_rect.left(), rect.bottom()));
    centre(ui, way.rect(middle), places, app, second, parts, clean, true);

    if left > 0.0 {
        // Little of it lies over the paper, where Edit has a ruler.
        let edge = way.rect(Rect::from_x_y_ranges(left_rect.right() - 5.0..=left_rect.right() + 3.0, rect.y_range()));
        let (line, left_rect) = (way.x(left_rect.right() - 0.5), way.rect(left_rect));
        ui.painter().rect_filled(left_rect, 0.0, look.pane);
        if !clean {
            places.with(app, second, |made, cx| {
                used::part(ui, left_rect, Part { slot: cx.slot, place: cx.place, name: used::LEFT }, |ui| {
                    kit::part(ui, left_rect, (cx.slot, cx.place, "left"), Layout::top_down(Align::Min), |ui| time("left", || made.left(ui, cx)));
                });
            });
        }
        ui.painter().vline(line, left_rect.y_range(), look.rule());
        if let Some(at) = grip(ui, edge, (second, "left"), words.width_left.as_str(), CursorIcon::ResizeColumn) {
            set_width(places, second, true, way.x(at.x) - rect.left());
        }
    }
    if right > 0.0 {
        let edge = way.rect(Rect::from_x_y_ranges(right_rect.left() - 4.0..=right_rect.left() + 5.0, rect.y_range()));
        let (line, right_rect) = (way.x(right_rect.left() + 0.5), way.rect(right_rect));
        ui.painter().rect_filled(right_rect, 0.0, look.pane);
        if !clean {
            places.with(app, second, |made, cx| {
                used::part(ui, right_rect, Part { slot: cx.slot, place: cx.place, name: used::RIGHT }, |ui| {
                    kit::part(ui, right_rect, (cx.slot, cx.place, "right"), Layout::top_down(Align::Min), |ui| {
                        if panel.is_some() {
                            time("right", || made.right(ui, cx));
                            return;
                        }
                        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                            ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
                            time("right", || made.right(ui, cx));
                            ui.add_space(gap::L);
                        });
                    });
                });
            });
        }
        ui.painter().vline(line, right_rect.y_range(), look.rule());
        if let Some(at) = grip(ui, edge, (second, "right"), words.width_right.as_str(), CursorIcon::ResizeColumn) {
            set_width(places, second, false, rect.right() - way.x(at.x));
        }
    }
}

/// The middle of a place with the row of weights under it, as far as it has one and `row` asks for it.
#[expect(clippy::too_many_arguments, reason = "the slot's parts, handed on by its two frames")]
pub fn centre(ui: &mut Ui, rect: Rect, places: &mut Places, app: &mut GlyphCraftApp, second: bool, parts: Parts, clean: bool, row: bool) {
    let look = Look::of(ui);
    let words = Env::of(ui).words::<FrameWords>();
    let linked = second && places.window.second.as_ref().is_some_and(|setup| setup.linked);
    let mut middle = rect;
    // A second place that follows the first needs no weights of its own.
    let weights = row && parts.weights && !linked && !places.strips() && places.doc.as_ref().is_some_and(|d| d.facts.weights);
    if weights {
        let (above, row) = split_bottom(middle, size::WEIGHTS.min(middle.height() / 2.0));
        middle = above;
        if places.weights_row.is_none_or(|lowest| lowest.bottom() < row.bottom()) {
            places.weights_row = Some(row);
        }
        ui.painter().rect_filled(row, 0.0, look.pane);
        ui.painter().hline(row.x_range(), row.top() + 0.5, look.rule());
        if !clean {
            time("weights", || weights_row::show(ui, row, places, app, second));
        }
    }

    ui.painter().rect_filled(middle, 0.0, look.paper);
    // Always use Light Mode keeps a view's paper light under a dark window. What opens over it has the window's look
    // (`app::appearance::in_window`).
    let appearance = app.models.appearance.clone();
    places.with(app, second, |made, cx| {
        let scope = match cx.place {
            "edit" => appearance.edit_view_scope(),
            "glyphs" => appearance.font_view_scope(),
            _ => None,
        };
        let id = cx.slot.with("canvas");
        let canvas = ui.interact(middle, id, Sense::click_and_drag());
        canvas.widget_info(|| WidgetInfo::labeled(Role::Canvas, true, words.paper.as_str()));
        // The paper holds the keyboard: Tab and the arrows are the place's own while no field has it.
        focus::host_canvas(ui.ctx(), id, KeyUse::CANVAS.with_keep(KeepKeys::Tab).with_claims(made.claims()));
        // A press on a row of an open popup leaves the keyboard with nobody: the canvas taking it would close the popup.
        let idle = ui.ctx().memory(|m| m.focused().is_none()) && !used::menu_open(ui.ctx());
        used::reads_keys(ui.ctx(), cx.slot, id);
        if canvas.clicked() || canvas.drag_started() || (cx.active && (idle || used::canvas_asks(ui.ctx(), cx.slot))) {
            let _ = focus::request(ui.ctx(), FocusTarget::Id(id));
        }
        let here = Part { slot: cx.slot, place: cx.place, name: used::MIDDLE };
        used::part(ui, middle, here, |ui| {
            kit::part(ui, middle, (cx.slot, cx.place, "middle"), Layout::top_down(Align::Min), |ui| {
                time("middle", || match scope {
                    Some(scope) => {
                        let _ = Stack::new().fill().theme(scope).show(ui, |ui, _| {
                            ui.painter().rect_filled(middle, 0.0, Look::of(ui).paper);
                            made.middle(ui, &canvas, cx);
                        });
                    }
                    None => made.middle(ui, &canvas, cx),
                });
            });
        });
    });
}

fn set_width(places: &mut Places, second: bool, left: bool, width: f32) {
    let setup = if second { places.window.second.as_mut() } else { Some(&mut places.window.first) };
    if let Some(setup) = setup {
        let pane = if left { &mut setup.left } else { &mut setup.right };
        // Dragged far enough in, the pane closes.
        pane.open = width > *size::PANE.start() / 2.0;
        pane.width = width.round().clamp(*size::PANE.start(), *size::PANE.end());
    }
}

/// An edge one can drag: where the pointer has it now.
pub fn grip(ui: &Ui, rect: Rect, id: impl std::hash::Hash + std::fmt::Debug, name: &str, cursor: CursorIcon) -> Option<Pos2> {
    let response = ui.interact(rect, Id::unique(("places.grip", id)), Sense::drag()).on_hover_cursor(cursor);
    response.widget_info(|| WidgetInfo::labeled(Role::Canvas, true, name));
    if response.is_pointer_button_down_on() {
        // It lies over the parts at its sides.
        used::passes(ui.ctx());
    }
    if response.hovered() || response.dragged() {
        let look = Look::of(ui);
        let line = Stroke::new(2.0, look.hold);
        if rect.width() < rect.height() {
            ui.painter().vline(rect.center().x - 0.5, rect.y_range(), line);
        } else {
            ui.painter().hline(rect.x_range(), rect.center().y - 0.5, line);
        }
    }
    response.dragged().then(|| response.interact_pointer_pos()).flatten()
}
