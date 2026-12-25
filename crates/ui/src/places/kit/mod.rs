//! The controls every place is made of (`docs/ui-places.md`).
//!
//! They take their colours and sizes from [`crate::places::tokens`] and their words from the caller. Each one tells
//! egui what it is and what it is called, which is how assistive technology and the control channel find it.
//!
//! Typed text is craft's own field ([`field`]), so focus, input methods and the edit menu work as in the rest of the
//! app; menus are craft's too. What is painted here is what craft has no part for in this look: segments on a track,
//! icon buttons without a frame, sections that fold under a plain title, the slider with its two letters, chips of
//! letters.

pub mod chip;
pub mod controls;
pub mod field;
pub mod icon;
pub mod panel;
pub mod sign;
pub mod text;
pub mod way;

pub use chip::{Chip, chip, chips, chips_out};
pub use controls::{button, dot, icon_button, nav_button, pick, pick_width, row, segments, size_slider, switch, switch_told, tip, title};
pub use field::{Typed, after_tab, end_typing, find, menu_left, picked, typed, typed_number, typing_ended};
pub use icon::Icon;
pub use sign::{badge, badge_size, mark, mark_width, sign};
pub use text::{lay, lay_line, lay_lines, number, say, tell_cut, write_line};
pub use way::{Way, from_end, from_start};

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use craft::host::Host;
use craft::i18n::{CalendarDate, DateStyle, DateTime, Lang};
use craft::ui::runtime::env::Env;
use egui::{Event, Id, IdSalt, Key, Modifiers, Rect, Response, Role, Sense, Ui, UiBuilder, WidgetInfo};

use crate::app::tongue::Tongue;

craft::ui::words! {
    /// What the controls put together of the words they are given.
    pub struct KitWords {
        /// The name of a control with its value after it.
        named: template "glyphcraftKit.named" = "{name}: {value}";
        /// The name of a sign with what it says.
        told: template "glyphcraftKit.told" = "{name}, {value}";
        /// The name of one of several controls that are called alike.
        numbered: template "glyphcraftKit.numbered" = "{name} {n}";
        /// A number with its unit.
        measured: template "glyphcraftKit.measured" = "{value} {unit}";
        /// What a button does, in one master: `Add Anchor in Regular Only`.
        limited: template "glyphcraftKit.limited" = "{what} {only}";
    }
}

/// `name` with `value` after it, as a control that holds a value is called.
pub fn named(ui: &Ui, name: &str, value: &str) -> String {
    Env::of(ui).words::<KitWords>().named.fill(&[("name", name), ("value", value)])
}

/// `written`, a day with or without a time (`2026-12-24`, `2026-12-24 08:30`), as the region of the window writes it. In
/// English it stays as it is, and so does what is no date.
pub fn date(host: &Host, written: &str) -> String {
    let read = || {
        let i18n = host.i18n().filter(|_| host.lang() != Lang::EN)?;
        let mut parts = written.get(..10)?.splitn(3, '-');
        let date = CalendarDate::new(parts.next()?.parse().ok()?, parts.next()?.parse().ok()?, parts.next()?.parse().ok()?)?;
        let time = written.get(11..16).and_then(|time| time.split_once(':'));
        let time = time.and_then(|(hour, minute)| Some((hour.parse::<u8>().ok()?, minute.parse::<u8>().ok()?)));
        let style = if time.is_some() { DateStyle::DATE_TIME } else { DateStyle::DATE };
        let (hour, minute) = time.unwrap_or_default();
        Some(i18n.dates().format(DateTime { date, hour, minute, second: 0 }, style))
    };
    read().unwrap_or_else(|| written.to_string())
}

/// The most words [`key`] keeps; the next one starts over.
const KEPT_WORDS: usize = 4096;

/// The words of [`key`] by what is drawn, and the language they are kept for.
type KeptWords = (Option<u64>, HashMap<String, String>);

/// `words`, which are drawn in the language of the window, for an `Id`: in English, so that a control keeps its `Id`, and
/// with it the keyboard and what is typed, when the language changes. Not for names out of the font, which could be a word
/// of the window too.
pub fn key<'a>(ui: &Ui, words: &'a str) -> Cow<'a, str> {
    let t = Tongue::of(ui);
    if t.is_english() {
        return Cow::Borrowed(words);
    }
    let kept = ui.data_mut(|d| Arc::clone(d.get_temp_mut_or_default::<Arc<Mutex<KeptWords>>>(Id::unique("places.kit.words"))));
    let mut kept = kept.lock().unwrap_or_else(PoisonError::into_inner);
    if kept.0 != t.generation() || kept.1.len() >= KEPT_WORDS {
        *kept = (t.generation(), HashMap::new());
    }
    if let Some(english) = kept.1.get(words) {
        return Cow::Owned(english.clone());
    }
    let english = t.key_of(words);
    kept.1.insert(words.to_string(), english.clone());
    Cow::Owned(english)
}

/// Whether an Escape came in this pass, for what is dragged: it is given up. craft leaves the key in the input only while the
/// paper or a widget of egui has the keyboard. Else, as while a tool draws in Edit, it takes the key out and stops the drag of
/// egui before the pass, so that `dragged()` is false already and `drag_stopped()` true, as after a release.
pub fn gives_up(ctx: &egui::Context) -> bool {
    ctx.input(|i| i.key_pressed(Key::Escape)) || !craft::ui::runtime::keys::escape_places(ctx).is_empty()
}

/// A place to press in `rect`, called `name`.
pub fn press(ui: &Ui, rect: Rect, id: Id, name: &str, enabled: bool) -> Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let response = ui.interact(rect, id, sense);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, name));
    if enabled { response.on_hover_cursor(egui::CursorIcon::PointingHand) } else { response }
}

/// [`press`] for something that is on or off.
pub fn press_on(ui: &Ui, rect: Rect, id: Id, name: &str, enabled: bool, on: bool) -> Response {
    press_check(ui, rect, id, name, enabled, Some(on))
}

/// [`press_on`] for a check, which is neither on nor off while `on` is `None`: a screen reader says so.
pub fn press_check(ui: &Ui, rect: Rect, id: Id, name: &str, enabled: bool, on: Option<bool>) -> Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let response = ui.interact(rect, id, sense);
    response.widget_info(|| match on {
        Some(on) => WidgetInfo::selected(Role::Button, enabled, on, name),
        // A check box without a state is a mixed one.
        None => WidgetInfo::labeled(Role::CheckBox, enabled, name),
    });
    if enabled { response.on_hover_cursor(egui::CursorIcon::PointingHand) } else { response }
}

/// A part of the window with a layout of its own: what `add` draws stays inside `rect`. `layout` is written for a window
/// that reads from the left; in one that reads from the right it is turned ([`way::layout`]).
pub fn part<R>(ui: &mut Ui, rect: Rect, name: impl std::hash::Hash + std::fmt::Debug, layout: egui::Layout, add: impl FnOnce(&mut Ui) -> R) -> R {
    let mut child = ui.new_child(UiBuilder::new().max_rect(rect).layout(way::layout(layout)).id_salt(name));
    child.set_clip_rect(ui.clip_rect().intersect(rect));
    child.spacing_mut().item_spacing = egui::Vec2::ZERO;
    add(&mut child)
}

fn keeper() -> egui::Id {
    egui::Id::unique("places.keeps keys")
}

/// The list `id` has the keyboard and keeps it after a key it used; a button gives it back to the canvas.
pub fn keep_keys(ctx: &egui::Context, id: egui::Id) {
    ctx.data_mut(|d| d.insert_temp(keeper(), id));
}

/// Whether `id` is the list that last called [`keep_keys`].
pub fn keeps_keys(ctx: &egui::Context, id: egui::Id) -> bool {
    ctx.data(|d| d.get_temp::<egui::Id>(keeper())) == Some(id)
}

/// Hands the keys that went down to `takes`, for a control that has the keyboard and reads them itself, each with what was held
/// as it went down: by the end of a slow pass Shift may be up again. A key it says `true` to is the control's own: neither it
/// nor what it types is heard by anything else, such as the canvas.
pub fn take_keys(ui: &Ui, mut takes: impl FnMut(Key, Modifiers) -> bool) {
    ui.input_mut(|i| {
        let mut taken = false;
        i.events.retain(|event| match event {
            Event::Key { key, pressed: true, modifiers, .. } => {
                taken = takes(*key, *modifiers);
                !taken
            }
            // What a key types comes right after it.
            Event::Text(_) => !std::mem::take(&mut taken),
            _ => {
                taken = false;
                true
            }
        });
    });
}

/// Scroll bars of `ui` without a track: on light paper the theme's track is darker than the handle on it.
pub fn bare_scroll(ui: &mut Ui) {
    ui.visuals_mut().extreme_bg_color = egui::Color32::TRANSPARENT;
}

/// The id of the scroll area `id` in the body of a popover or a dialog. craft measures such a body in a run of its own before
/// the one that shows, in the same pass and often at another place, and egui paints a warning over a scroll area whose id it
/// meets at two places in a pass. So each measuring run of a pass has another id, and only the run that shows has `id`.
pub fn scroll_id(ui: &Ui, id: impl std::hash::Hash + std::fmt::Debug) -> IdSalt {
    let id = IdSalt::new(id);
    if !ui.is_sizing_pass() {
        return id;
    }
    let pass = ui.ctx().cumulative_pass_nr();
    let key = ui.scope_id().with(("scroll area measured", id));
    // Counted from nothing in each pass, so that egui keeps the state of a few and not of every run there was.
    let nth = ui.data(|d| d.get_temp::<(u64, u32)>(key)).filter(|(last, _)| *last == pass).map_or(0, |(_, nth)| nth.saturating_add(1));
    ui.data_mut(|d| d.insert_temp(key, (pass, nth)));
    IdSalt::new(("measured", id, nth))
}

#[cfg(test)]
mod tests {
    use egui::{Context, Event, Key, Modifiers, RawInput};

    use super::take_keys;

    /// With a key goes the character it types, and nothing else. Shift counts as it was when the key went down.
    #[test]
    fn a_key_a_control_takes_is_heard_by_nothing_else() {
        let down = |key, modifiers| Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers };
        let text = |text: &str| Event::Text(text.into());
        let others = [down(Key::A, Modifiers::NONE), text("a"), text(" ")];
        let mut events = vec![down(Key::Space, Modifiers::NONE), text(" ")];
        events.extend(others.clone());
        events.push(down(Key::ArrowLeft, Modifiers::SHIFT));
        let up = Event::ModifiersChanged(Modifiers::NONE);
        events.push(up.clone());
        let (mut heard, mut left) = (Vec::new(), Vec::new());
        let mut output = Context::default().run_ui(RawInput { events, ..RawInput::default() }, |ui| {
            // egui may run a pass twice.
            (heard, left) = (Vec::new(), Vec::new());
            take_keys(ui, |key, held| {
                heard.push((key, held.shift));
                key != Key::A
            });
            left.extend(ui.input(|i| i.events.clone()));
        });
        output.textures_delta.clear();
        assert_eq!(heard, [(Key::Space, false), (Key::A, false), (Key::ArrowLeft, true)]);
        assert_eq!(left, others.into_iter().chain([up]).collect::<Vec<_>>());
    }
}
