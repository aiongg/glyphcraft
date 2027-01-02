//! A folder as words: the folders it lies in with › between them, the last ones where not all fit.

use egui::{Align2, FontId, Role, Sense, Ui, WidgetInfo, vec2};
use glyphcraft_kit::controls::{Face, words, words_in};
use glyphcraft_kit::{Label, Look, gap, icons, own, size, way};

use super::wide;

const BETWEEN: &str = "›";
const LEFT_OUT: &str = "…";

/// `folders` from the outer to the inner one as they show, in at most `width`. `told` is what the pointer finds out. A folder that
/// is `wrong` can't be used: it has the sign of an error before it. A path runs from the left in every language.
pub fn folder_path<'l>(ui: &mut Ui, folders: &[String], told: impl Into<Label<'l>>, wrong: bool, width: f32) {
    let told = told.into();
    let look = Look::of(ui);
    let long = |words: &str| wide(ui, words, Face::Plain, size::WORDS);
    let step = long(BETWEEN) + 2.0 * gap::xs() + 2.0;
    let before = size::ICON + gap::s();
    let room = width - before;
    // From the inner one on, as many as fit, with room for the sign that some are left out.
    let mut shown: Vec<(&str, f32)> = Vec::new();
    let mut taken = 0.0;
    for (at, folder) in folders.iter().rev().enumerate() {
        let own = long(folder);
        let rest = if at + 1 < folders.len() { step + long(LEFT_OUT) } else { 0.0 };
        if at > 0 && taken + step + own + rest > room {
            shown.push((LEFT_OUT, long(LEFT_OUT)));
            taken += step + long(LEFT_OUT);
            break;
        }
        taken += own + if at > 0 { step } else { 0.0 };
        shown.push((folder, own));
    }
    let (rect, response) = ui.allocate_exact_size(vec2((before + taken).min(width).max(before), size::control()), Sense::hover());
    let (icon, ink) = if wrong { ("error", look.bad) } else { ("folder", look.quiet) };
    way::as_it_is(|| {
        icons::paint(ui.painter(), rect.left_center() + vec2(size::ICON / 2.0, 0.0), icon, size::ICON, ink);
        let mut left = rect.left() + before;
        for (at, (folder, wide)) in shown.iter().rev().enumerate() {
            if at > 0 {
                let place = rect.with_min_x(left).with_max_x(left + step);
                words_in(ui, place, BETWEEN, FontId::proportional(size::WORDS), look.pale, Align2::CENTER_CENTER);
                left += step;
            }
            words(ui, rect.with_min_x(left).with_max_x((left + wide + 1.0).min(rect.right() + 1.0)), own(*folder), look.text);
            left += wide;
        }
    });
    let said = folders.join(" › ");
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, &said));
    if !told.is_empty() {
        response.on_hover_text(told.shown());
    }
}
