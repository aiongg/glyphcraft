//! 5.2.3, 4.2.1 The bar over the page while a component or the background is open: what one edits, how many glyphs that
//! changes, and the way back. A version or a color drawing has the same bar in quiet colors.

use egui::{Align2, Color32, FontId, Id, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use glyphcraft_kit::engine::cmd::layers_rows::rows;
use glyphcraft_kit::state::{Drawing, Tab};
use glyphcraft_kit::{Cx, Front, Look, Tool, gap, icons, size, theme};

use crate::Page;

const HEIGHT: f32 = 36.0;
/// The height of its buttons.
const BUTTON: f32 = 24.0;
/// How strong everything else is while a component or the background is open.
pub(crate) const REST: f32 = 0.3;

/// Whether a component or the background is open, and everything else is pale.
pub(crate) fn sets_apart(page: &Page<'_>) -> bool {
    page.cx.tool() != Tool::Text && (page.cx.in_background() || page.cx.tab().is_some_and(|tab| !tab.inside().is_empty()))
}

/// The tint of the page then: green for a component, gray for a background.
pub(crate) fn ground(page: &Page<'_>) -> Option<Color32> {
    let component = page.cx.tab().is_some_and(|tab| !tab.inside().is_empty());
    let tint = if component { page.look.good.gamma_multiply(0.09) } else { page.look.ink.gamma_multiply(0.07) };
    sets_apart(page).then_some(tint)
}

/// The name of the version, color drawing or other layer that is open instead of the master's drawing.
fn version(cx: &Cx<'_>) -> Option<String> {
    let id = cx.layer().filter(|layer| cx.master() != Some(layer))?;
    let row = rows(cx.font()?, cx.tab()?.open_letter()?).into_iter().find(|row| row.id == id)?;
    row.brace.or(row.bracket).or(Some(row.name)).filter(|name| !name.is_empty())
}

pub(crate) fn show(ui: &mut Ui, page: &Page<'_>) {
    let Some(tab) = page.cx.tab().filter(|_| page.cx.tool() != Tool::Text) else { return };
    let (apart, version) = (sets_apart(page), version(page.cx));
    if apart || version.is_some() {
        let rect = Rect::from_min_size(page.room.min, vec2(page.room.width(), HEIGHT));
        theme::as_window(ui, rect, |ui| bar(ui, rect, page.cx, tab, (apart, version)));
    }
}

fn bar(ui: &mut Ui, rect: Rect, cx: &Cx<'_>, tab: &Tab, (apart, version): (bool, Option<String>)) {
    let look = Look::of(ui);
    let (fill, ink) = if apart { (look.hold, look.on_hold) } else { (look.band, look.text) };
    let quiet = ink.gamma_multiply(0.8);
    ui.painter().rect_filled(rect, 0.0, look.paper);
    ui.painter().rect_filled(rect, 0.0, fill);
    if !apart {
        ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, look.rule());
    }
    // What lies behind it takes none of its clicks.
    let _ = ui.interact(rect, Id::unique("editing"), Sense::click_and_drag());

    let done = button(ui, "Done", pos2(rect.right() - gap::M, rect.center().y), Align2::RIGHT_CENTER, (ink, if apart { fill } else { look.paper }));
    if done.on_hover_text("Back to the whole letter").clicked() {
        cx.change_tab(move |tab| {
            if !tab.go_out() {
                tab.open_drawing(Drawing::default());
            }
        });
    }
    let mut end = rect.right() - gap::M - 60.0;
    if apart {
        let esc = ui.painter().text(pos2(end - gap::S, rect.center().y), Align2::RIGHT_CENTER, "Esc", FontId::proportional(size::SMALL), quiet);
        end = esc.left();
    }

    let clip = ui.clip_rect();
    ui.set_clip_rect(Rect::from_min_max(rect.min, pos2(end - gap::M, rect.bottom())).intersect(clip));
    let mut x = rect.left() + gap::L;
    let inside = tab.inside();
    let background = cx.in_background();
    let plain = |ui: &Ui, x: &mut f32, words: &str, color: Color32| {
        let at = ui.painter().text(pos2(*x, rect.center().y), Align2::LEFT_CENTER, short(words), FontId::proportional(size::WORDS + 1.0), color);
        *x = at.right() + gap::S;
    };
    let chevron = |ui: &Ui, x: &mut f32| {
        icons::paint(ui.painter(), pos2(*x + 4.0, rect.center().y), "chevron-right", 10.0, quiet);
        *x += 8.0 + gap::S;
    };
    if inside.is_empty() {
        plain(ui, &mut x, "Editing", quiet);
        match (background, &version) {
            (true, Some(name)) => plain(ui, &mut x, &format!("the background of {name}"), ink),
            (true, None) => plain(ui, &mut x, "the background", ink),
            (false, name) => plain(ui, &mut x, name.as_deref().unwrap_or_default(), ink),
        }
    } else {
        plain(ui, &mut x, "Editing", quiet);
        let after: Vec<&str> = version.as_deref().into_iter().chain(background.then_some("Background")).collect();
        // One component says where it is by the letter around it; from the second on each name is a way back.
        let way: Vec<&str> = if inside.len() > 1 || !after.is_empty() {
            tab.outer_letter().into_iter().chain(inside.iter().map(|part| part.glyph.as_str())).collect()
        } else {
            inside.iter().map(|part| part.glyph.as_str()).collect()
        };
        let last = way.len().saturating_sub(1);
        for (steps, name) in way.iter().enumerate() {
            if steps > 0 {
                chevron(ui, &mut x);
            }
            if steps == last {
                plain(ui, &mut x, name, ink);
            } else if word(ui, name, &mut x, rect, (quiet, ink)) {
                cx.change_tab(move |tab| {
                    tab.go_outside(steps);
                });
            }
        }
        for name in after {
            chevron(ui, &mut x);
            plain(ui, &mut x, name, ink);
        }
    }
    let uses = tab.shown.uses.as_ref().filter(|(name, _)| inside.last().is_some_and(|part| part.glyph == *name));
    if let Some((name, many)) = uses {
        let words = if *many == 1 { "Changes 1 glyph".to_owned() } else { format!("Changes {many} glyphs") };
        let shown = button(ui, &words, pos2(x + gap::S, rect.center().y), Align2::LEFT_CENTER, (ink.gamma_multiply(0.18), ink));
        if shown.on_hover_text(format!("Show the glyphs that use {name}")).clicked() {
            let name = name.clone();
            cx.desk(move |_, stand| {
                stand.overview.show_all();
                stand.overview.search.clear();
                stand.overview.uses = Some(name);
                stand.front = Front::Glyphs;
            });
        }
    }
    ui.set_clip_rect(clip);
}

fn short(words: &str) -> String {
    words.chars().take(60).collect()
}

/// A button at `at`, in its own fill and color of words.
fn button(ui: &Ui, words: &str, at: Pos2, side: Align2, (fill, color): (Color32, Color32)) -> Response {
    let galley = ui.painter().layout_no_wrap(words.to_owned(), FontId::proportional(size::WORDS), color);
    let rect = side.anchor_size(at, vec2(galley.size().x + 2.0 * gap::M, BUTTON));
    let response = ui.interact(rect, Id::unique(("editing", words.to_owned())), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, words));
    ui.painter().rect_filled(rect, size::RADIUS, fill);
    if response.hovered() {
        ui.painter().rect(rect, size::RADIUS, color.gamma_multiply(0.12), Stroke::NONE, StrokeKind::Inside);
    }
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, color);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The name of a level at `x`, which moves behind it; `true` when it was clicked.
fn word(ui: &Ui, name: &str, x: &mut f32, bar: Rect, (color, over): (Color32, Color32)) -> bool {
    let galley = ui.painter().layout_no_wrap(short(name), FontId::proportional(size::WORDS + 1.0), Color32::PLACEHOLDER);
    let rect = Rect::from_min_size(pos2(*x, bar.top()), vec2(galley.size().x, bar.height()));
    *x = rect.right() + gap::S;
    let response = ui.interact(rect, Id::unique(("editing level", name.to_owned(), rect.left() as i64)), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
    let color = if response.hovered() { over } else { color };
    let at = pos2(rect.left(), rect.center().y - galley.size().y / 2.0);
    if response.hovered() {
        ui.painter().hline(rect.x_range(), at.y + galley.size().y, Stroke::new(1.0, color));
    }
    ui.painter().galley(at, galley, color);
    response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}
