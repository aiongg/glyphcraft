//! The keys of the windows beside the font's: Font Info, a dialog, a pulled-out panel. A key pressed there never changes the
//! font behind it: of the menu rows only those of [`rows::beside`] run, and Cut, Copy and Paste go to that window, whose part
//! finds them in its input as `Event::Cut`, `Copy` and `Paste` while `controls::keys_free`.

use craft::ui::runtime::commands::{FireSource, Fired};
use craft::ui::runtime::keys::unclaimed_events;
use craft::ui::runtime::windows::WindowHost;
use egui::{Event, Ui, ViewportCommand, ViewportId};

use crate::app::App;
use crate::rows;

/// Clipboard events that wait for the next frame of the window they are for.
pub type Clips = Vec<(ViewportId, Event)>;

fn is_clip(event: &Event) -> bool {
    matches!(event, Event::Cut | Event::Copy | Event::Paste(_))
}

/// Puts what waits for this window into its input, before its content is drawn.
pub fn hand_over(ui: &Ui, clips: &mut Clips) {
    let here = ui.ctx().viewport_id();
    let events: Vec<Event> = clips.extract_if(.., |(at, _)| *at == here).map(|(_, event)| event).collect();
    if !events.is_empty() {
        ui.input_mut(|input| input.events.extend(events));
    }
}

/// Keeps what was cut, copied or pasted here and taken by no field and no command for the next frame, after the content is
/// drawn: craft takes these events out of the input before anything is drawn.
pub fn keep(ui: &Ui, clips: &mut Clips) {
    let drawn: Vec<Event> = ui.input(|input| input.events.iter().filter(|event| is_clip(event)).cloned().collect());
    let left: Vec<Event> = unclaimed_events(ui.ctx()).into_iter().filter(|event| is_clip(event) && !drawn.contains(event)).collect();
    if left.is_empty() {
        return;
    }
    // Two panels in one window find the same events.
    let here = ui.ctx().viewport_id();
    *clips = left.into_iter().map(|event| (here, event)).collect();
    ui.ctx().request_repaint();
}

impl App {
    /// The window with the keys, when it is not the window of a font.
    pub(crate) fn apart(&self) -> Option<ViewportId> {
        let at = WindowHost::of(&self.ctx).key_window();
        // The root is what craft names when no window has the keys.
        if at != ViewportId::ROOT && !self.all().any(|window| window.viewport == Some(at)) {
            return Some(at);
        }
        self.window.part_in_front.and_then(|part| self.window.viewports.get(part)).copied()
    }

    /// Gives Cut, Copy or Paste to the window `at`. `false` for any other row.
    pub(crate) fn clip_to(&mut self, at: ViewportId, row: &str, words: Option<&str>) -> bool {
        let event = match (row, words) {
            (rows::CUT, _) => Event::Cut,
            (rows::COPY, _) => Event::Copy,
            (rows::PASTE, Some(words)) => Event::Paste(words.to_owned()),
            (rows::PASTE, None) => {
                self.ctx.send_viewport_cmd_to(at, ViewportCommand::RequestPaste);
                return true;
            }
            _ => return false,
        };
        // Only one window has the keys: what waits for another one is of no use any more.
        self.window.clips.retain(|(other, _)| *other == at);
        self.window.clips.push((at, event));
        self.ctx.request_repaint();
        true
    }

    /// Whether a command ends here: its key was pressed in a window beside the font's, and it is for that window or for none.
    pub(crate) fn kept_apart(&mut self, fired: &Fired) -> bool {
        let Some(at) = self.apart().filter(|_| fired.source == FireSource::Key) else { return false };
        let id = fired.command.id.as_ref();
        if rows::CLIP.contains(&id) {
            // A paste without words is one of a picture or a file, which no part takes.
            if let Some(words) = fired.pasted.as_ref().map_or(Some(None), |pasted| pasted.text.as_deref().map(Some)) {
                self.clip_to(at, id, words);
            }
            return true;
        }
        let panel = self.window.places.iter().any(|(_, place)| *place == at);
        !rows::beside(id, panel)
    }

    /// Runs a row chosen in the menu bar of a Mac, which stands over all windows.
    pub(crate) fn run_from_bar(&mut self, id: &str) {
        if self.apart().is_none_or(|at| !self.clip_to(at, id, None)) {
            self.run_row(id);
        }
    }
}
