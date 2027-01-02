//! 5.2.3, 4.2.1 The bar over the page while a component or a path is open alone: where one is, how many glyphs that changes,
//! and the way back. A version or a color drawing has a bar in quiet colors, a background none: its page is tinted.

use egui::{Align2, Color32, FontId, Id, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use glyphcraft_kit::controls::name_in;
use glyphcraft_kit::engine::cmd::layers_rows::{ColorEntry, rows};
use glyphcraft_kit::engine::model::backgrounds::SHAPE_NAME;
use glyphcraft_kit::state::{Drawing, Tab};
use glyphcraft_kit::{Cx, Front, Label, Look, Way, count, gap, icons, own, size, t, theme, told, told_as};

use glyphcraft_tools::side_view;
use glyphcraft_widgets::isolate;

use crate::Page;

fn high() -> f32 {
    size::foot() + 8.0
}
/// The height of its buttons.
const BUTTON: f32 = 24.0;
/// How strong everything else is while a component or the background is open.
pub(crate) const REST: f32 = 0.3;

/// Whether a component or a path is worked on alone.
fn isolated(cx: &Cx<'_>) -> bool {
    cx.tab().is_some_and(|tab| !tab.inside().is_empty() || tab.alone().is_some())
}

/// Whether a component, a path or a background is open, and everything else is pale.
pub(crate) fn sets_apart(page: &Page<'_>) -> bool {
    !page.cx.types_line() && (isolated(page.cx) || page.cx.background_open())
}

/// The tint of the page then: that of what is not in the font for a background, green for what is isolated.
pub(crate) fn ground(page: &Page<'_>) -> Option<Color32> {
    let tint = if page.cx.background_open() { page.look.apart_ground() } else { page.look.good.gamma_multiply(0.09) };
    sets_apart(page).then_some(tint)
}

/// The name of the version, color drawing or other layer that is open instead of the master's drawing, and the range or
/// place it is for where its name is another.
fn version(cx: &Cx<'_>) -> Option<(Label<'static>, Option<String>)> {
    let id = cx.layer().filter(|layer| cx.master() != Some(layer))?;
    let row = rows(cx.font()?, cx.tab()?.open_letter()?).into_iter().find(|row| row.id == id)?;
    // A color drawing is called what its row in Layers is, not after the drawing it was made from.
    let (name, range) = match row.color {
        Some(ColorEntry::Full { .. }) => (Label::from("Color"), None),
        Some(ColorEntry::Svg { .. }) => (own("SVG"), None),
        Some(ColorEntry::Palette { label, .. }) => (told_as(&label), None),
        Some(ColorEntry::IColor { label, .. }) => (own(label), None),
        // A drawing of an alternate shape goes by the name a person gave the shape, else by its range alone.
        None => match row.brace.or(row.bracket) {
            Some(range) => (own(shape_name(cx, id).unwrap_or_default()), Some(range)),
            None => (own(row.name), None),
        },
    };
    let range = range.filter(|range| !range.is_empty() && *range != name.english());
    match (name.is_empty(), range) {
        (false, range) => Some((name, range)),
        (true, range) => range.map(|range| (own(range), None)),
    }
}

/// The name of the alternate shape the drawing `id` belongs to: any of the drawings with its range can hold it.
fn shape_name(cx: &Cx<'_>, id: &str) -> Option<String> {
    let glyph = cx.font()?.glyph(cx.tab()?.open_letter()?)?;
    let rules = &glyph.layers.iter().find(|layer| layer.id == id)?.info.attrs.axis_rules;
    let mut shape = glyph.layers.iter().filter(|layer| layer.info.attrs.axis_rules == *rules);
    shape.find_map(|layer| layer.own_text(SHAPE_NAME)).map(str::to_owned)
}

/// A path that is open alone stays open after a change of master: the same path of the new master.
pub(crate) fn follow_alone(page: &Page<'_>) {
    let cx = page.cx;
    let Some(alone) = cx.tab().and_then(|tab| tab.alone()) else { return };
    let (Some(doc), Some(worked)) = (cx.doc(), page.worked()) else { return };
    let (drawing, side) = page.drawing(worked.letter);
    let Some(layer) = doc.font.glyph(&worked.glyph).and_then(|glyph| glyph.layers.iter().find(|layer| layer.id == drawing)) else { return };
    let shapes = side_view(layer, side).shapes.clone();
    let master = worked.letter.master.clone();
    match &alone.seen {
        Some((seen, at)) if *seen != master => {
            let (called, at) = (alone.name.clone(), *at);
            cx.change_tab(move |tab| isolate::again(tab, &shapes, &called, at));
        }
        seen => {
            let Some(at) = isolate::own(alone, &shapes).first().copied() else { return };
            if seen.as_ref().is_none_or(|(_, now)| *now != at) {
                cx.change_tab(move |tab| tab.saw_alone(master, at));
            }
        }
    }
}

/// What the bar says: whether something is open alone, and the drawing that is open instead of the master's.
fn shown(page: &Page<'_>) -> (bool, Option<(Label<'static>, Option<String>)>) {
    if page.cx.tab().is_none() || page.cx.types_line() {
        return (false, None);
    }
    // A background says what it is by its color alone.
    (isolated(page.cx), version(page.cx).filter(|_| !page.cx.background_open()))
}

/// How much of the top of the page the bar covers.
pub(crate) fn height(page: &Page<'_>) -> f32 {
    let (isolated, version) = shown(page);
    if isolated || version.is_some() { high() } else { 0.0 }
}

pub(crate) fn show(ui: &mut Ui, page: &Page<'_>) {
    let Some(tab) = page.cx.tab() else { return };
    let (isolated, version) = shown(page);
    if isolated || version.is_some() {
        let rect = Rect::from_min_size(page.room.min, vec2(page.room.width(), high()));
        theme::as_window(ui, rect, |ui| bar(ui, rect, page.cx, tab, (isolated, version)));
    }
}

fn bar(ui: &mut Ui, rect: Rect, cx: &Cx<'_>, tab: &Tab, (isolated, version): (bool, Option<(Label<'static>, Option<String>)>)) {
    let (look, way) = (Look::of(ui), Way::of(rect));
    let (fill, ink) = if isolated { (look.good, look.paper) } else { (look.band, look.text) };
    let quiet = ink.gamma_multiply(0.8);
    ui.painter().rect_filled(rect, 0.0, look.paper);
    ui.painter().rect_filled(rect, 0.0, fill);
    if !isolated {
        ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, look.rule());
    }
    // What lies behind it takes none of its clicks.
    let _ = ui.interact(rect, Id::unique("editing"), Sense::click_and_drag());

    let chevron = |ui: &Ui, x: &mut f32| {
        icons::paint(ui.painter(), way.pos(pos2(*x + 4.0, rect.center().y)), "chevron-right", 10.0, quiet);
        *x += 8.0 + gap::s();
    };
    let plain = |ui: &Ui, x: &mut f32, words: &str, color: Color32| {
        let galley = ui.painter().layout_no_wrap(short(words), FontId::proportional(size::WORDS + 1.0), color);
        let place = Align2::LEFT_CENTER.anchor_size(pos2(*x, rect.center().y), galley.size());
        ui.painter().galley(way.rect(place).min, galley, color);
        *x = place.right() + gap::s();
    };
    let mut x = rect.left() + gap::m();
    let inside = tab.inside();
    if !isolated {
        let done = button(ui, "Done", way.pos(pos2(rect.right() - gap::m(), rect.center().y)), way.anchor(Align2::RIGHT_CENTER), (ink, look.paper));
        if done.clone().on_hover_text(t("Back to the master")).clicked() {
            cx.change_tab(|tab| tab.open_drawing(Drawing::default()));
        }
        x += gap::xs();
        let Some((name, range)) = version else { return };
        // A kept version can't be changed, so only the other drawings are being edited.
        let drawn = cx.layer().zip(cx.font()).zip(cx.tab().and_then(|tab| tab.open_letter()));
        let kept = drawn.and_then(|((id, font), letter)| font.glyph(letter)?.layers.iter().find(|layer| layer.id == id));
        if !kept.is_some_and(|layer| layer.is_version()) {
            plain(ui, &mut x, t("Editing"), quiet);
        }
        let font = FontId::proportional(size::WORDS + 1.0);
        let wide = |text: &str| ui.painter().layout_no_wrap(text.to_owned(), font.clone(), ink).size().x;
        // The name gives way to the range, which stays whole.
        let after = range.as_deref().map_or(0.0, |range| wide(range) + gap::m());
        let room = (way.rect(done.rect).left() - gap::m() - after - x).max(0.0);
        let place = Rect::from_min_size(pos2(x, rect.top()), vec2(wide(&name).min(room), rect.height()));
        name_in(ui, way.rect(place), &name, font.clone(), ink, Align2::LEFT_CENTER);
        if wide(&name) > room {
            ui.interact(way.rect(place), Id::unique("editing name"), Sense::hover()).on_hover_text(name.shown());
        }
        x = place.right() + gap::m();
        if let Some(range) = range {
            plain(ui, &mut x, &range, quiet);
        }
        return;
    }
    let back = Rect::from_min_size(pos2(x, rect.center().y - BUTTON / 2.0), vec2(BUTTON, BUTTON));
    let shown = way.rect(back);
    let press = ui.interact(shown, Id::unique("out of isolation"), Sense::click());
    press.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t("Back")));
    if press.hovered() {
        ui.painter().rect_filled(shown, size::RADIUS, ink.gamma_multiply(0.18));
    }
    icons::paint(ui.painter(), shown.center(), "move-left", size::ICON, ink);
    if press.on_hover_text(t("Back (Esc)")).clicked() {
        cx.change_tab(|tab| {
            tab.go_out();
        });
    }
    x = back.right() + gap::s();

    let alone = tab.alone().map(|alone| told(&alone.name));
    // The names of the components that are open, the innermost last; each but the last is a way back.
    let last = inside.len().saturating_sub(1);
    for (steps, part) in inside.iter().enumerate() {
        if steps > 0 {
            chevron(ui, &mut x);
        }
        if steps == last && alone.is_none() {
            plain(ui, &mut x, &part.glyph, ink);
        } else if word(ui, &own(&part.glyph), &mut x, rect, (quiet, ink)) {
            cx.change_tab(move |tab| {
                tab.go_outside(steps.saturating_add(1));
                tab.leave_alone();
            });
        }
    }
    if let Some(name) = &alone {
        if !inside.is_empty() {
            chevron(ui, &mut x);
        }
        plain(ui, &mut x, name, ink);
    }
    let uses = tab.shown.uses.as_ref().filter(|(name, _)| alone.is_none() && inside.last().is_some_and(|part| part.glyph == *name));
    if let Some((name, many)) = uses {
        let words = count!(*many, "Component, used in {n} glyph", "Component, used in {n} glyphs");
        x += gap::xs();
        if word(ui, &words, &mut x, rect, (quiet, ink)) {
            let name = name.clone();
            cx.desk(move |_, stand| {
                stand.overview.show_all();
                stand.overview.search.clear();
                stand.overview.uses = Some(name);
                stand.front = Front::Glyphs;
            });
        }
    }
}

fn short(words: &str) -> String {
    words.chars().take(60).collect()
}

/// A button at `at`, in its own fill and color of words.
fn button(ui: &Ui, name: &'static str, at: Pos2, side: Align2, (fill, color): (Color32, Color32)) -> Response {
    let words = t(name);
    let galley = ui.painter().layout_no_wrap(words.to_owned(), FontId::proportional(size::WORDS), color);
    let rect = side.anchor_size(at, vec2(galley.size().x + 2.0 * gap::m(), BUTTON));
    let response = ui.interact(rect, Id::unique(("editing", name)), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, words));
    ui.painter().rect_filled(rect, size::RADIUS, fill);
    if response.hovered() {
        ui.painter().rect(rect, size::RADIUS, color.gamma_multiply(0.12), Stroke::NONE, StrokeKind::Inside);
    }
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, color);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The name of a level at `x` from the start of the bar on, which moves behind it; `true` when it was clicked.
fn word(ui: &Ui, name: &Label<'_>, x: &mut f32, bar: Rect, (color, over): (Color32, Color32)) -> bool {
    let galley = ui.painter().layout_no_wrap(short(name), FontId::proportional(size::WORDS + 1.0), Color32::PLACEHOLDER);
    let rect = Rect::from_min_size(pos2(*x, bar.top()), vec2(galley.size().x, bar.height()));
    *x = rect.right() + gap::s();
    let id = Id::unique(("editing level", name.english().to_owned(), rect.left() as i64));
    let rect = Way::of(bar).rect(rect);
    let response = ui.interact(rect, id, Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name.shown()));
    let color = if response.hovered() { over } else { color };
    let at = pos2(rect.left(), rect.center().y - galley.size().y / 2.0);
    if response.hovered() {
        ui.painter().hline(rect.x_range(), at.y + galley.size().y, Stroke::new(1.0, color));
    }
    ui.painter().galley(at, galley, color);
    response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}
