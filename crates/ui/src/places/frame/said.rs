//! What the window says over its bottom line: an answer or a refusal in a few words. It goes by itself after the time
//! it takes to read, or with the next press or key. Only a fault the person has to act on stays, with a cross. "Saving…"
//! stands from before a save until it is done (`app::saving`).
//!
//! It stands above the row of weights, whose names and scale one works with. The line about a file another program
//! changed (`shell::disk_watch`) stands above it.

use craft::ui::runtime::env::Env;
use egui::{Event, Id, Rect, Ui, pos2, vec2};

use super::{FrameWords, Places};
use crate::app::GlyphCraftApp;
use crate::places::kit::{self, Icon, icon};
use crate::places::tokens::{Look, font, gap, size};

/// How long something said stays at least and at most, and for each letter of it, in seconds.
const LEAST: f64 = 3.2;
const MOST: f64 = 9.0;
const PER_LETTER: f64 = 0.05;
/// A press or a key this soon after belongs to what was said, in seconds.
const FRESH: f64 = 0.8;
/// The widest it gets, and the room of its cross.
const WIDEST: f32 = 720.0;
const CROSS: f32 = 26.0;

/// Something the window says.
pub struct Said {
    pub words: String,
    since: f64,
    goes: Goes,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Goes {
    /// After a while, or with the next press or key.
    ByItself,
    /// With its cross, or for something newer to say.
    ByCross,
    /// With the save it tells of.
    WithSave,
}

impl Said {
    pub fn passing(words: String, now: f64) -> Said {
        Said { words, since: now, goes: Goes::ByItself }
    }

    /// What the app's status line `text` says in `words`. Of the failures, `failed`, one of a file stays: work may not
    /// be kept.
    pub fn status(text: &str, words: String, failed: bool, now: f64) -> Said {
        let stays = failed && ["file.", "project."].iter().any(|files| text.starts_with(files));
        Said { words, since: now, goes: if stays { Goes::ByCross } else { Goes::ByItself } }
    }

    /// How long it takes to read.
    fn lasts(&self) -> f64 {
        (self.words.chars().count() as f64 * PER_LETTER).clamp(LEAST, MOST)
    }

    /// Whether it goes now; `acted`: the person pressed something or typed.
    fn over(&self, now: f64, acted: bool) -> bool {
        let age = now - self.since;
        self.goes == Goes::ByItself && (age >= self.lasts() || (acted && age >= FRESH))
    }
}

/// Shows it in the window `whole`. Returns how far down what stands above it may reach.
pub fn show(ui: &mut Ui, whole: Rect, places: &mut Places, app: &mut GlyphCraftApp) -> f32 {
    // A row of weights that ends higher up belongs to a place above another one: this line does not reach it.
    let line = whole.bottom() - size::keys();
    let row = places.weights_row.filter(|row| row.bottom() >= line - 1.0);
    let foot = row.map_or(line, |row| row.top()) - gap::L;
    let saves = places.said.as_ref().is_some_and(|said| said.goes == Goes::WithSave);
    if app.held.waits() && !saves {
        let words = Env::of(ui).words::<FrameWords>().saving.as_str().to_string();
        places.said = Some(Said { words, since: 0.0, goes: Goes::WithSave });
    } else if saves && !app.held.waits() {
        places.said = None;
    }
    let Some(said) = &places.said else { return foot };
    let stays = said.goes == Goes::ByCross;
    let (now, acted) = ui.ctx().input(|i| {
        let acts = |event: &Event| matches!(event, Event::PointerButton { pressed: true, .. } | Event::Key { pressed: true, .. });
        (i.time, i.events.iter().any(acts))
    });
    let look = Look::of(ui);
    let close = Env::of(ui).words::<FrameWords>().dismiss.as_str().to_string();
    let area = egui::Area::new(Id::unique("places.said")).order(egui::Order::Tooltip).fixed_pos(whole.min).fade_in(said.goes != Goes::WithSave);
    let mut top = foot;
    let pressed = area.show(ui.ctx(), |ui| {
        let cross = if stays { CROSS } else { 0.0 };
        let room = (whole.width() - 2.0 * gap::XL).min(WIDEST);
        let galley = ui.painter().layout(said.words.clone(), font(size::TEXT), look.paper, room - 32.0 - cross);
        let wide = galley.size() + vec2(32.0 + cross, 16.0);
        let rect = Rect::from_min_size(pos2(whole.center().x - wide.x / 2.0, foot - wide.y), wide);
        top = rect.top() - gap::S;
        ui.painter().rect_filled(rect, look.radius_menu, look.text);
        let text = Rect::from_min_max(rect.min, pos2(rect.right() - cross, rect.bottom()));
        ui.painter().galley(text.center() - galley.size() / 2.0, galley, look.paper);
        if !stays {
            // It lets presses through.
            return false;
        }
        let at = Rect::from_center_size(pos2(rect.right() - 8.0 - CROSS / 2.0, rect.center().y), vec2(CROSS, CROSS));
        icon::paint(ui.painter(), at, Icon::Close, size::icon(), look.paper);
        kit::press(ui, at, ui.scope_id().with("said"), &close, true).clicked()
    });
    if pressed.inner || said.over(now, acted) {
        // The same words said again are news again.
        if app.status == places.status_seen {
            app.status.clear();
        }
        places.status_seen.clone_from(&app.status);
        places.said = None;
    } else if said.goes == Goes::ByItself {
        let left = said.lasts() - (now - said.since);
        ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(left.max(0.02)));
    }
    top
}

#[cfg(test)]
mod tests {
    use super::Said;

    #[test]
    fn a_message_goes_by_itself_or_with_the_next_press_but_a_lost_file_stays() {
        let said = Said::status("glyph.removeGlyph: no glyph", "Remove Glyph: no glyph".into(), true, 10.0);
        assert_eq!([said.over(10.1, true), said.over(11.0, false), said.over(11.0, true), said.over(14.0, false)], [false, false, true, true]);
        let long = Said::passing("a".repeat(500), 10.0);
        assert_eq!([long.over(18.0, false), long.over(19.1, false)], [false, true]);
        let lost = Said::status("file.save: the disk is full", "Save: the disk is full".into(), true, 10.0);
        assert!(!lost.over(1000.0, true));
        assert!(Said::status("file.save: saved", "Saved".into(), false, 10.0).over(14.0, false), "only a failure stays");
    }
}
