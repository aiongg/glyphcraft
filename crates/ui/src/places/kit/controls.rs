//! Buttons, segments, sliders, titles.

use egui::{Align2, Id, Rect, Response, Role, Sense, Stroke, Ui, Vec2, WidgetInfo, pos2, vec2};

use super::icon::{self, Icon};
use super::text::{lay, lay_in, say};
use super::way::Way;
use super::{key, press, press_on};
use crate::app::appearance::in_window;
use crate::app::tongue::Tongue;
use crate::places::tokens::{Look, bold, font, gap, size};

/// A tooltip: what the control does, and its key.
fn hint(response: Response, name: &str, keys: &str) -> Response {
    if keys.is_empty() { response.on_hover_text(name) } else { response.on_hover_text(format!("{name}  ({keys})")) }
}

/// Lays `width` × `height` points out in the row and returns them.
fn room(ui: &mut Ui, width: f32, height: f32) -> Rect {
    ui.allocate_space(vec2(width, height)).1
}

/// A button that is only an icon. `on` is `None` for one that does something, and whether it is on for a switch.
pub fn icon_button(ui: &mut Ui, icon: Icon, name: &str, keys: &str, on: Option<bool>, enabled: bool) -> Response {
    let rect = room(ui, size::icon_button(), size::control());
    let id = ui.scope_id().with(("icon", key(ui, name)));
    let response = match on {
        Some(on) => press_on(ui, rect, id, name, enabled, on),
        None => press(ui, rect, id, name, enabled),
    };
    let look = &Look::of(ui);
    let pressed = on == Some(true);
    if pressed || (enabled && response.hovered()) {
        ui.painter().rect_filled(rect, look.radius, if pressed { look.soft } else { look.hover });
    }
    focus_ring(ui, &response, rect, look);
    let colour = if pressed { look.hold } else { look.icon };
    icon::paint(ui.painter(), rect, icon, size::icon(), if enabled { colour } else { colour.gamma_multiply(0.35) });
    let keys = shortcut(ui.ctx(), keys);
    hint(response, name, &keys)
}

/// The modifiers of a shortcut as it is written here, with the sign and the word a Mac has for each, in its order.
const MAC_KEYS: [(&str, char, &str); 3] = [("Alt", '\u{2325}', "Option"), ("Shift", '\u{21e7}', "Shift"), ("Ctrl", '\u{2318}', "Cmd")];

/// A shortcut written `Ctrl Shift Z` as this system writes it: `⇧⌘Z` on a Mac, or `Shift Cmd Z` there when the font of
/// the window lacks a sign. The names of keys are in the language of the window.
pub fn shortcut(ctx: &egui::Context, keys: &str) -> String {
    let t = Tongue::of_ctx(ctx);
    if ctx.os() != egui::os::OperatingSystem::Mac {
        return key_names(&t, keys);
    }
    let font = font(size::CAPTION);
    let signs = ctx.fonts_mut(|f| MAC_KEYS.iter().all(|(_, sign, _)| f.has_glyph(&font, *sign)));
    let keys = named_keys(&t, keys, |k| MAC_KEYS.iter().all(|(word, _, _)| *word != k));
    let shown = mac_shortcut(&keys, signs);
    if signs { shown } else { named_keys(&t, &shown, |k| MAC_KEYS.iter().any(|(_, _, word)| *word == k)) }
}

/// `keys`, such as `Ctrl Shift Z` or `Ctrl+Enter`, with the names of keys in the language of `t`.
pub fn key_names(t: &Tongue, keys: &str) -> String {
    named_keys(t, keys, |_| true)
}

/// [`key_names`] for the keys that `ours` picks. A letter or a sign is no name.
fn named_keys(t: &Tongue, keys: &str, ours: impl Fn(&str) -> bool) -> String {
    if t.is_english() {
        return keys.to_string();
    }
    let mut out = String::with_capacity(keys.len());
    for part in keys.split_inclusive([' ', '+']) {
        let key = part.trim_end_matches([' ', '+']);
        if key.chars().nth(1).is_some() && ours(key) {
            out.push_str(&t.name(key));
            out.push_str(part.strip_prefix(key).unwrap_or_default());
        } else {
            out.push_str(part);
        }
    }
    out
}

fn mac_shortcut(keys: &str, signs: bool) -> String {
    let held = MAC_KEYS.iter().filter(|(word, _, _)| keys.split(' ').any(|k| k == *word));
    let rest = keys.split(' ').filter(|k| MAC_KEYS.iter().all(|(word, _, _)| word != k));
    if signs {
        held.map(|(_, sign, _)| *sign).chain(rest.flat_map(str::chars)).collect()
    } else {
        held.map(|(_, _, word)| *word).chain(rest).collect::<Vec<_>>().join(" ")
    }
}

/// How far the ring stands out from what it goes around: its distance, and how thick it is.
const RING_OFF: f32 = 1.0;
const RING: f32 = 2.0;

/// The accent around what holds the keyboard. It shows whole around a control that fills the part of the window it is
/// drawn in ([`super::part`]).
pub fn focus_ring(ui: &Ui, response: &Response, rect: Rect, look: &Look) {
    if response.has_focus() {
        let painter = ui.painter().with_clip_rect(ui.clip_rect().expand(RING_OFF + RING));
        painter.rect_stroke(rect.expand(RING_OFF), look.radius, Stroke::new(RING, look.hold), egui::StrokeKind::Outside);
    }
}

/// A button with words on the full width it is given, or as wide as its words.
pub fn button(ui: &mut Ui, words: &str, wide: bool, enabled: bool) -> Response {
    let look = &Look::of(ui);
    let words_wide = lay(ui.painter(), words, font(size::TEXT), look.text).size().x;
    let width = if wide { ui.available_width() } else { words_wide + 2.0 * gap::M };
    let rect = room(ui, width, size::control() + 2.0);
    let response = press(ui, rect, ui.scope_id().with(("button", key(ui, words))), words, enabled);
    let active = enabled && response.hovered();
    ui.painter().rect(rect, look.radius, look.paper, look.control_edge(active), egui::StrokeKind::Inside);
    focus_ring(ui, &response, rect, look);
    let colour = match (active, enabled) {
        (true, _) => look.hold,
        (false, true) => look.text,
        (false, false) => look.pale,
    };
    let galley = lay_in(ui.painter(), words, font(size::TEXT), colour, rect.width() - gap::S);
    let at = Align2::CENTER_CENTER.anchor_size(rect.center(), galley.size()).min;
    ui.painter().galley(at, galley, colour);
    response
}

/// Choices beside each other on a track, one of them on. Returns the one that was pressed.
pub fn segments<T: Copy + PartialEq>(ui: &mut Ui, now: T, choices: &[(T, &str, &str)]) -> Option<T> {
    let look = &Look::of(ui);
    let laid: Vec<_> = choices.iter().map(|(_, words, _)| lay(ui.painter(), words, font(size::TEXT), look.quiet)).collect();
    let width: f32 = laid.iter().map(|g| g.size().x + 2.0 * gap::M).sum::<f32>() + 4.0;
    let track = room(ui, width, size::control());
    ui.painter().rect_filled(track, look.radius_track, look.hover);
    let way = Way::of(track);
    let (mut x, mut picked) = (track.left() + 2.0, None);
    for ((value, words, tip), galley) in choices.iter().zip(&laid) {
        let rect = Rect::from_min_size(pos2(x, track.top() + 2.0), vec2(galley.size().x + 2.0 * gap::M, track.height() - 4.0));
        x = rect.right();
        let rect = way.rect(rect);
        let on = *value == now;
        let response = press_on(ui, rect, ui.scope_id().with(("segment", key(ui, words))), words, true, on);
        if on {
            ui.painter().rect(rect, look.radius_chip, look.paper, look.control_edge(false), egui::StrokeKind::Outside);
        }
        focus_ring(ui, &response, rect, look);
        say(ui, rect.center(), Align2::CENTER_CENTER, words, font(size::TEXT), if on || response.hovered() { look.ink } else { look.quiet });
        let response = if tip.is_empty() { response } else { response.on_hover_text(*tip) };
        if response.clicked() {
            picked = Some(*value);
        }
    }
    picked
}

/// A place in the top bar.
pub fn nav_button(ui: &mut Ui, words: &str, id: &str, on: bool, side: f32) -> Response {
    let look = &Look::of(ui);
    // The words do not move when they turn bold.
    let wide = lay(ui.painter(), words, font(size::TEXT), look.quiet).size().x;
    let rect = room(ui, wide + 2.0 * side, size::control());
    let response = press_on(ui, rect, Id::unique(("places.nav", id)), words, true, on);
    if on {
        ui.painter().rect(rect, look.radius, look.paper, look.control_edge(false), egui::StrokeKind::Outside);
    } else if response.hovered() {
        ui.painter().rect_filled(rect, look.radius, look.hover);
    }
    focus_ring(ui, &response, rect, look);
    let (face, colour) = if on { (bold(size::TEXT), look.ink) } else { (font(size::TEXT), look.quiet) };
    say(ui, rect.center(), Align2::CENTER_CENTER, words, face, colour);
    response
}

/// The room of [`pick`] beside its words: before them, and with the arrow after them.
const BESIDE_WORDS: f32 = gap::S + gap::XL;

/// How wide [`pick`] must be to show `words` whole.
pub fn pick_width(ui: &Ui, words: &str) -> f32 {
    (lay(ui.painter(), words, bold(size::TEXT), Look::of(ui).text).size().x + BESIDE_WORDS).ceil()
}

/// Words with an arrow that open a list of choices. An entry can have other words while the list is closed
/// (`Entry::closed_label`). Returns the choice picked.
pub fn pick<T: craft::behavior::Value>(ui: &mut Ui, name: &str, now: &T, choices: &[craft::ui::contract::Entry<T>], width: f32) -> Option<T> {
    let look = &Look::of(ui);
    let words = choices.iter().find(|e| e.value() == Some(now)).map(|e| e.face_label().as_str().to_string()).unwrap_or_default();
    let rect = room(ui, width, size::control());
    let response = ui.interact(rect, ui.scope_id().with(("pick", key(ui, name))), Sense::click());
    response.widget_info(|| {
        let mut info = WidgetInfo::labeled(Role::ComboBox, true, name);
        info.current_text_value = Some(words.clone());
        info
    });
    if response.hovered() {
        ui.painter().rect_filled(rect, look.radius, look.hover);
    }
    focus_ring(ui, &response, rect, look);
    let galley = lay_in(ui.painter(), &words, bold(size::TEXT), look.text, rect.width() - BESIDE_WORDS);
    let way = Way::of(rect);
    let at = way.rect(Align2::LEFT_CENTER.anchor_size(pos2(rect.left() + gap::S, rect.center().y), galley.size())).min;
    ui.painter().galley(at, galley, look.text);
    let arrow = Rect::from_center_size(pos2(rect.right() - gap::M - 2.0, rect.center().y), Vec2::splat(size::icon()));
    icon::paint(ui.painter(), way.rect(arrow), Icon::Down, size::icon(), look.quiet);
    let menu = craft::ui::menu::Menu::new(name.to_string()).opened_by(&response, craft::ui::contract::Trigger::Click);
    in_window(ui, response.id.with("menu"), |ui| super::field::picked(menu.pick(ui, choices).picked, ui))
}

/// The size of the letters on the paper: a small and a large letter with a slider between them.
pub fn size_slider(ui: &mut Ui, name: &str, value: &mut f32, range: std::ops::RangeInclusive<f32>, width: f32) -> bool {
    size_slider_told(ui, (name, name), value, range, width)
}

/// As [`size_slider`], with a hint that says more than the name.
pub fn size_slider_told(ui: &mut Ui, (name, hint): (&str, &str), value: &mut f32, range: std::ops::RangeInclusive<f32>, width: f32) -> bool {
    let look = &Look::of(ui);
    let (low, high) = (*range.start(), *range.end());
    let rect = room(ui, width + 34.0, size::control());
    let way = Way::of(rect);
    let (small, large) = (way.anchor(Align2::LEFT_CENTER), way.anchor(Align2::RIGHT_CENTER));
    say(ui, way.pos(pos2(rect.left(), rect.center().y + 1.0)), small, "a", font(size::CAPTION), look.quiet);
    say(ui, way.pos(pos2(rect.right(), rect.center().y - 1.0)), large, "a", font(18.0), look.quiet);
    let track = Rect::from_center_size(pos2(rect.left() + 14.0 + width / 2.0, rect.center().y), vec2(width, size::line(20.0)));
    let response = ui.interact(way.rect(track), ui.scope_id().with(("size", key(ui, name))), Sense::click_and_drag());
    let (from, to) = (track.left() + 7.0, track.right() - 7.0);
    let mut changed = false;
    if let Some(at) = response.interact_pointer_pos()
        && (response.dragged() || response.clicked())
        && to > from
    {
        let new = low + (high - low) * ((way.x(at.x) - from) / (to - from)).clamp(0.0, 1.0);
        changed = (new - *value).abs() > f32::EPSILON;
        *value = new;
    }
    response.widget_info(|| WidgetInfo::slider(true, f64::from(*value), name));
    let part = if high > low { ((*value - low) / (high - low)).clamp(0.0, 1.0) } else { 0.0 };
    ui.painter().rect_filled(way.rect(Rect::from_center_size(track.center(), vec2(width, 3.0))), 2.0, look.track);
    let knob = way.pos(pos2(from + (to - from) * part, track.center().y));
    let edge = if response.hovered() || response.dragged() { look.hold } else { look.quiet };
    ui.painter().circle(knob, 7.0, look.paper, Stroke::new(1.5, edge));
    let _ = response.on_hover_text(hint);
    changed
}

/// The title of a section of a pane: it folds the section. `tip` says what the thing is that it names, and may be empty.
/// Give each a scope of its own. Returns whether it was pressed.
pub fn title(ui: &mut Ui, words: &str, tip: &str, count: Option<usize>, folded: bool, held: bool) -> bool {
    let look = &Look::of(ui);
    let rect = room(ui, ui.available_width(), size::line(20.0));
    let way = Way::of(rect);
    let area = Rect::from_min_max(pos2(rect.left() - gap::M - 2.0, rect.top()), rect.max);
    let response = press_on(ui, way.rect(area), ui.scope_id().with("title"), words, true, !folded);
    let (start, anchor) = (way.pos(pos2(rect.left(), rect.center().y)), way.anchor(Align2::LEFT_CENTER));
    let head = way.rect(say(ui, start, anchor, words, bold(size::TEXT), if held { look.hold } else { look.text }));
    if let Some(count) = count {
        say(ui, way.pos(pos2(head.right() + gap::S, rect.center().y)), anchor, &Tongue::of(ui).count(count), font(size::SMALL), look.quiet);
    }
    if response.hovered() || folded || response.has_focus() {
        let at = Rect::from_center_size(pos2(rect.left() - 9.0, rect.center().y), Vec2::splat(size::icon()));
        icon::paint(ui.painter(), way.rect(at), if folded { Icon::Fold } else { Icon::Down }, size::icon(), look.quiet);
    }
    let pressed = response.clicked();
    if !tip.is_empty() {
        let _ = response.on_hover_text(tip);
    }
    pressed
}

/// Says at the pointer what the thing is that stands in `rect`. `id` tells it from others beside it.
pub fn tip(ui: &Ui, id: impl std::hash::Hash + std::fmt::Debug, rect: Rect, words: &str) {
    let _ = ui.interact(rect, ui.scope_id().with(("tip", id)), Sense::hover()).on_hover_text(words);
}

/// A round mark one can set. Returns whether it was pressed.
pub fn dot(ui: &mut Ui, name: &str, fill: Option<egui::Color32>, on: bool) -> bool {
    let look = &Look::of(ui);
    let rect = room(ui, 20.0, 24.0);
    let response = press_on(ui, rect, ui.scope_id().with(("dot", key(ui, name))), name, true, on);
    if response.hovered() {
        ui.painter().rect_filled(rect, look.radius_chip, look.hover);
    }
    ui.painter().circle(rect.center(), 5.0, fill.unwrap_or(look.paper), Stroke::new(1.0, look.edge));
    if on {
        ui.painter().circle_stroke(rect.center(), 7.5, Stroke::new(2.0, look.hold));
    }
    response.on_hover_text(name).clicked()
}

/// A row of a list: an icon, words, a quiet word at the end.
pub fn row(ui: &mut Ui, icon: Option<Icon>, words: &str, quiet: &str, on: bool) -> Response {
    let look = &Look::of(ui);
    let rect = room(ui, ui.available_width(), size::row(32.0));
    let response = press_on(ui, rect, ui.scope_id().with(("row", words)), words, true, on);
    if on || response.hovered() {
        ui.painter().rect_filled(rect, look.radius, if on { look.soft } else { look.hover });
    }
    let way = Way::of(rect);
    let mut x = rect.left() + gap::S;
    if let Some(icon) = icon {
        let at = Rect::from_center_size(pos2(x + size::icon() / 2.0, rect.center().y), Vec2::splat(size::icon()));
        icon::paint(ui.painter(), way.rect(at), icon, size::icon(), look.quiet);
        x += size::icon() + gap::S + 2.0;
    }
    let end = pos2(rect.right() - gap::S, rect.center().y);
    let end = way.rect(say(ui, way.pos(end), way.anchor(Align2::RIGHT_CENTER), quiet, font(size::SMALL), look.quiet));
    let colour = if on { look.hold } else { look.text };
    let galley = lay_in(ui.painter(), words, font(size::TEXT), colour, end.left() - x - gap::S);
    let (at, cut) = (way.rect(Align2::LEFT_CENTER.anchor_size(pos2(x, rect.center().y), galley.size())).min, galley.elided);
    ui.painter().galley(at, galley, colour);
    // Words the row has no room for are in its hint.
    if cut { response.on_hover_text(words) } else { response }
}

/// A switch with words. Returns whether it was pressed.
pub fn switch(ui: &mut Ui, words: &str, on: bool) -> bool {
    switch_row(ui, words, on).clicked()
}

/// [`switch`] with a hint that says what it does.
pub fn switch_told(ui: &mut Ui, words: &str, tip: &str, on: bool) -> bool {
    switch_row(ui, words, on).on_hover_text(tip).clicked()
}

fn switch_row(ui: &mut Ui, words: &str, on: bool) -> Response {
    let look = &Look::of(ui);
    let rect = room(ui, ui.available_width(), size::row(32.0));
    let response = press_on(ui, rect, ui.scope_id().with(("switch", key(ui, words))), words, true, on);
    if response.hovered() {
        ui.painter().rect_filled(rect, look.radius, look.hover);
    }
    let way = Way::of(rect);
    say(ui, way.pos(pos2(rect.left() + gap::S, rect.center().y)), way.anchor(Align2::LEFT_CENTER), words, font(size::TEXT), look.text);
    let track = Rect::from_center_size(pos2(rect.right() - gap::S - 13.0, rect.center().y), vec2(26.0, 16.0));
    ui.painter().rect_filled(way.rect(track), 8.0, if on { look.hold } else { look.track });
    let knob = pos2(if on { track.right() - 8.0 } else { track.left() + 8.0 }, track.center().y);
    ui.painter().circle_filled(way.pos(knob), 6.0, look.paper);
    response
}

#[cfg(test)]
mod tests {
    use super::mac_shortcut;

    #[test]
    fn a_mac_writes_signs_or_words() {
        assert_eq!(mac_shortcut("Ctrl Shift Z", true), "\u{21e7}\u{2318}Z");
        assert_eq!(mac_shortcut("Ctrl Shift Z", false), "Shift Cmd Z");
        assert_eq!(mac_shortcut("\\", false), "\\");
    }
}
