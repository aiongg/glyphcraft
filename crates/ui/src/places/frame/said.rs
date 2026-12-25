//! What the window says over its bottom line: an answer or a refusal in a few words. It goes by itself after the time
//! it takes to read, or with the next press or key. Only a fault the person has to act on stays, with a cross. "Saving…"
//! stands from before a save until it is done (`app::saving`). What tells of a step the person may not have wanted has a
//! button that takes the step back, as long as it is the last one. What tells of letters to draw next has one that opens
//! them, and what tells of something left to do one that does it.
//!
//! What is said belongs to the font that shows then ([`Places::tell`]). It goes when another font comes to the front; a fault
//! that stays waits there until its font shows again, and goes with it when that is closed.
//!
//! It stands above the row of weights, whose names and scale one works with, and above a row with buttons that a place has
//! at its bottom ([`keep_clear`]). The line about a file another program
//! changed (`shell::disk_watch`) stands above it.

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, WordSet as _};
use egui::{Context, Event, Id, Rect, Stroke, StrokeKind, Ui, pos2, vec2};
use glyphcraft_engine::file_access::Reader;
use serde_json::json;

use super::{FrameWords, Places};
use crate::app::recovery::NOT_COPIED;
use crate::app::{GlyphCraftApp, names, notices, plain_text};
use crate::control;
use crate::places::kit::{self, Icon, Way, icon};
use crate::places::tokens::{Look, bold, font, gap, size};

/// How long something said stays at least and at most, for each letter of it, and with a button, in seconds.
const LEAST: f64 = 3.2;
const MOST: f64 = 9.0;
const WITH_BUTTON: f64 = 10.0;
const PER_LETTER: f64 = 0.05;
/// A press or a key this soon after belongs to what was said, in seconds.
const FRESH: f64 = 0.8;
/// The widest it gets, the room of its cross, and that around the word of its button.
const WIDEST: f32 = 720.0;
const CROSS: f32 = 26.0;
const AROUND: f32 = gap::M;

/// Something the window says.
pub struct Said {
    pub words: String,
    /// The app's status line it tells of, in English with ids: `words` is then English too, and what is drawn is
    /// `app.told` as long as that says the same, else made of this ([`Self::drawn`]).
    status: Option<String>,
    since: f64,
    goes: Goes,
    /// The step its button takes back, or is for: the font as that step left it ([`step_of`]).
    undoes: Option<(u64, u64)>,
    /// The letters its button opens.
    opens: Vec<String>,
    /// The name of its button and the commands it runs, one after the other.
    runs: Option<(String, Vec<CommandRef>)>,
    /// The font it belongs to; `None`: no font was open.
    of: Option<u64>,
    /// The language the name of its button is in (`Tongue::generation`).
    language: Option<u64>,
    /// To whom it was said: a request the automation roots confine gets only the words that were said to it.
    reader: Reader,
}

/// A button that runs a command, which was made for the font at this step ([`step_of`]).
pub struct Does {
    pub button: String,
    pub command: CommandRef,
    pub step: Option<(u64, u64)>,
}

/// The font that shows and its revision: another one after the next step.
pub fn step_of(app: &GlyphCraftApp) -> Option<(u64, u64)> {
    app.session.doc().ok().map(|doc| (doc.id, doc.revision))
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

/// Where something said is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stands {
    Here,
    /// Its font is behind another one.
    Waits,
    Gone,
}

impl Places {
    /// Says `said` about the font that shows.
    pub(super) fn tell(&mut self, app: &GlyphCraftApp, said: Said) {
        let reader = if said.status.is_some() { control::said_to(app).clone() } else { Reader::here() };
        self.said = Some(Said { of: step_of(app).map(|(font, _)| font), language: app.tongue.generation(), reader, ..said });
    }

    /// Says nothing any more. The same words said again are news again.
    fn drop_said(&mut self, app: &mut GlyphCraftApp) {
        if app.status == self.status_seen {
            app.status.clear();
        }
        self.status_seen.clone_from(&app.status);
        self.said = None;
    }

    /// The words that stand in the window now, in English where they are a row of the catalogs or a message, as far as a
    /// request may know them.
    pub(super) fn said_words(&self, app: &GlyphCraftApp) -> Option<String> {
        let said = self.said.as_ref().filter(|said| stands(said, app) == Stands::Here)?;
        if !said.reader.tells_here() {
            return Some(control::as_told(&said.words, &said.reader).into());
        }
        let english = if said.status.is_none() { app.tongue.english_of(&said.words).into_iter().next() } else { None };
        Some(notices::plain(english.unwrap_or_else(|| said.words.clone())))
    }
}

fn stands(said: &Said, app: &GlyphCraftApp) -> Stands {
    let open: Vec<u64> = app.session.documents().iter().map(|doc| doc.id).collect();
    said.stands(step_of(app).map(|(font, _)| font), &open)
}

impl Said {
    pub fn passing(words: String, now: f64) -> Said {
        Said {
            words,
            status: None,
            since: now,
            goes: Goes::ByItself,
            undoes: None,
            opens: Vec::new(),
            runs: None,
            of: None,
            language: None,
            reader: Reader::PERSON,
        }
    }

    /// What `step` did, with a button that takes it back.
    pub fn undoable(words: String, step: Option<(u64, u64)>, now: f64) -> Said {
        Said { undoes: step, ..Said::passing(words, now) }
    }

    /// `words` about `letters`, with a button that opens them.
    pub fn opening(words: String, letters: Vec<String>, now: f64) -> Said {
        Said { opens: letters, ..Said::passing(words, now) }
    }

    /// `words` with a button that does `does`, as long as the step it is for is the last.
    pub fn doing(words: String, does: Does, now: f64) -> Said {
        Said { undoes: does.step, runs: Some((does.button, vec![does.command])), ..Said::passing(words, now) }
    }

    /// What a command did to the masters. A button that takes the step back first counts as long as `step` is the last.
    pub fn of_masters(told: crate::shell::every_master::Told, step: Option<(u64, u64)>, now: f64) -> Said {
        let undoes = told.button.as_ref().and_then(|(_, runs)| runs.first()).filter(|first| first.id == "edit.undo").and(step);
        Said { undoes, runs: told.button, status: Some(told.words.clone()), ..Said::passing(told.words, now) }
    }

    /// What the app's status line `text` says in `words`. Of the failures, `failed`, one of a file stays, and that there
    /// is no safety copy: work may not be kept.
    pub fn status(text: &str, words: String, failed: bool, now: f64) -> Said {
        let stays = failed && ["file.", "project.", NOT_COPIED].iter().any(|files| text.starts_with(files));
        Said { goes: if stays { Goes::ByCross } else { Goes::ByItself }, status: Some(text.to_owned()), ..Said::passing(words, now) }
    }

    /// The words in the language of the window.
    fn drawn(&self, app: &GlyphCraftApp) -> String {
        let t = &app.tongue;
        if self.goes == Goes::WithSave {
            return t.words::<FrameWords>().saving.as_str().to_string();
        }
        match &self.status {
            Some(_) if t.is_english() => self.words.clone(),
            Some(status) => match app.told.as_ref().filter(|told| told.is(status, t)) {
                Some(told) => told.shown.clone(),
                None => plain_text::said(t, status, app.session.font().ok(), names::step),
            },
            None => self.words.clone(),
        }
    }

    /// How long it takes to read, and to decide where there is a button.
    fn lasts(&self) -> f64 {
        if self.has_button() {
            return WITH_BUTTON;
        }
        (self.words.chars().count() as f64 * PER_LETTER).clamp(LEAST, MOST)
    }

    fn has_button(&self) -> bool {
        self.undoes.is_some() || !self.opens.is_empty() || self.runs.is_some()
    }

    /// Whether what its button takes back is no longer the last step, or what it does was made for another one, now that
    /// the font is at `step`.
    fn is_past(&self, step: Option<(u64, u64)>) -> bool {
        self.undoes.is_some() && self.undoes != step
    }

    /// Where it is while the font `front` shows, of those that are `open`. The word about a save is about every font.
    fn stands(&self, front: Option<u64>, open: &[u64]) -> Stands {
        if self.goes == Goes::WithSave || self.of == front {
            Stands::Here
        } else if self.goes == Goes::ByCross && self.of.is_some_and(|font| open.contains(&font)) {
            Stands::Waits
        } else {
            Stands::Gone
        }
    }

    /// Whether it goes now; `acted`: the person pressed something or typed; `on_it`: the pointer is over it, which holds one
    /// with a button.
    fn over(&self, now: f64, acted: bool, on_it: bool) -> bool {
        let age = now - self.since;
        let held = on_it && self.has_button();
        self.goes == Goes::ByItself && ((age >= self.lasts() && !held) || (acted && age >= FRESH))
    }
}

/// The rows kept clear, with the pass they were drawn in.
type Clear = (u64, Vec<Rect>);

fn clear_key() -> Id {
    Id::unique("places.said.clear")
}

/// Keeps `row`, which a place draws in this pass at its bottom, clear of what the window says: its words and buttons may be
/// needed while a fault stands there.
pub fn keep_clear(ctx: &Context, row: Rect) {
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|data| {
        let (of, rows) = data.get_temp_mut_or_default::<Clear>(clear_key());
        if *of != pass {
            (*of, *rows) = (pass, Vec::new());
        }
        rows.push(row);
    });
}

/// The top of what stands at the bottom of the window from `line` up, `line` where nothing does.
fn above_rows(ctx: &Context, line: f32) -> f32 {
    let (of, rows) = ctx.data(|data| data.get_temp::<Clear>(clear_key())).unwrap_or_default();
    let rows = if of == ctx.cumulative_pass_nr() { rows } else { Vec::new() };
    rows.iter().filter(|row| row.bottom() >= line - 1.0).map(|row| row.top()).fold(line, f32::min)
}

/// Shows it in `whole`, the window without the row at its bottom. Returns how far down what stands above it may reach.
pub fn show(ui: &mut Ui, whole: Rect, places: &mut Places, app: &mut GlyphCraftApp) -> f32 {
    // A row of weights that ends higher up belongs to a place above another one: this line does not reach it.
    let line = whole.bottom();
    let row = places.weights_row.filter(|row| row.bottom() >= line - 1.0);
    let foot = above_rows(ui.ctx(), row.map_or(line, |row| row.top())) - gap::L;
    let saves = places.said.as_ref().is_some_and(|said| said.goes == Goes::WithSave);
    if app.held.waits() && !saves {
        let words = FrameWords::english().saving.as_str().to_string();
        places.said = Some(Said { goes: Goes::WithSave, ..Said::passing(words, 0.0) });
    } else if (saves && !app.held.waits())
        // The name of a button is written once: after a change of language it would stay in the other one.
        || places.said.as_ref().is_some_and(|said| said.is_past(step_of(app)) || (said.runs.is_some() && said.language != app.tongue.generation()))
    {
        places.said = None;
    } else if places.said.as_ref().is_some_and(|said| stands(said, app) == Stands::Gone) {
        places.drop_said(app);
    }
    let Some(said) = places.said.as_ref().filter(|said| stands(said, app) == Stands::Here) else { return foot };
    let stays = said.goes == Goes::ByCross;
    let (now, acted) = ui.ctx().input(|i| {
        let acts = |event: &Event| matches!(event, Event::PointerButton { pressed: true, .. } | Event::Key { pressed: true, .. });
        (i.time, i.events.iter().any(acts))
    });
    let look = Look::of(ui);
    let words = Env::of(ui).words::<FrameWords>();
    let does = match &said.runs {
        Some((name, _)) => name.as_str(),
        None if said.undoes.is_some() => words.undo.as_str(),
        None => words.open.as_str(),
    };
    let button = said.has_button().then(|| kit::lay(ui.painter(), does, bold(size::TEXT), look.paper));
    let area = egui::Area::new(Id::unique("places.said")).order(egui::Order::Tooltip).fixed_pos(whole.min).fade_in(said.goes != Goes::WithSave);
    let mut top = foot;
    let pointer = ui.ctx().input(|i| i.pointer.hover_pos());
    let mut on_it = false;
    let shown = area.show(ui.ctx(), |ui| {
        // The room at the end: of the cross, or of the button.
        let cross = if stays { CROSS } else { button.as_ref().map_or(0.0, |word| word.size().x + 2.0 * AROUND) };
        let room = (whole.width() - 2.0 * gap::XL).min(WIDEST);
        let galley = kit::lay_lines(ui.painter(), &said.drawn(app), font(size::TEXT), look.paper, room - 32.0 - cross);
        let wide = galley.size() + vec2(32.0 + cross, 16.0);
        let rect = Rect::from_min_size(pos2(whole.center().x - wide.x / 2.0, foot - wide.y), wide);
        top = rect.top() - gap::S;
        on_it = pointer.is_some_and(|at| rect.contains(at));
        ui.painter().rect_filled(rect, look.radius_menu, look.text);
        let way = Way::of(rect);
        let text = way.rect(Rect::from_min_max(rect.min, pos2(rect.right() - cross, rect.bottom())));
        ui.painter().galley(text.center() - galley.size() / 2.0, galley, look.paper);
        if let Some(word) = button {
            let at = way.rect(Rect::from_min_max(pos2(rect.right() - cross - 4.0, rect.top() + 4.0), rect.max - vec2(4.0, 4.0)));
            let button = kit::press(ui, at, ui.scope_id().with("does"), does, true);
            let edge = if button.hovered() { look.paper } else { look.paper.gamma_multiply(0.5) };
            ui.painter().rect_stroke(at, look.radius_chip, Stroke::new(1.0, edge), StrokeKind::Inside);
            ui.painter().galley(at.center() - word.size() / 2.0, word, look.paper);
            return (button.clicked(), button.contains_pointer() || button.is_pointer_button_down_on());
        }
        if !stays {
            // It lets presses through.
            return (false, false);
        }
        let at = way.rect(Rect::from_center_size(pos2(rect.right() - 8.0 - CROSS / 2.0, rect.center().y), vec2(CROSS, CROSS)));
        icon::paint(ui.painter(), at, Icon::Close, size::icon(), look.paper);
        (kit::press(ui, at, ui.scope_id().with("said"), words.dismiss.as_str(), true).clicked(), false)
    });
    // What is said stays while the button is pressed, until it is let go.
    let (pressed, on_button) = shown.inner;
    let runs = said.runs.as_ref().filter(|_| pressed).map(|(_, runs)| runs.clone());
    let takes_back = pressed && said.undoes.is_some();
    let opens = if pressed { said.opens.clone() } else { Vec::new() };
    if pressed || said.over(now, acted && !on_button, on_it) {
        places.drop_said(app);
        if let Some(runs) = runs {
            places.settle(app);
            runs.into_iter().for_each(|command| super::run(places, app, command));
        } else if takes_back {
            // The font's step, whatever the place would take back first.
            places.settle(app);
            super::run(places, app, CommandRef::new("edit.undo"));
        } else if let Some(first) = opens.first() {
            let at = json!({ "glyph": first, "glyphs": opens, "tool": "select" });
            places.go(app, places.on_second, crate::places::edit::DEF.id, &at);
        }
    } else if said.goes == Goes::ByItself {
        // Past its time it waits for the pointer to leave.
        let left = said.lasts() - (now - said.since);
        if left <= 0.0 {
            return top;
        }
        ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(left.max(0.02)));
    }
    top
}

#[cfg(test)]
mod tests {
    use craft::ui::runtime::commands::CommandRef;

    use super::{Does, Goes, Said, Stands};

    #[test]
    fn a_message_goes_by_itself_or_with_the_next_press_but_a_lost_file_stays() {
        let said = Said::status("glyph.removeGlyph: no glyph", "Remove Glyph: no glyph".into(), true, 10.0);
        assert_eq!(
            [said.over(10.1, true, false), said.over(11.0, false, false), said.over(11.0, true, false), said.over(14.0, false, true)],
            [false, false, true, true]
        );
        let long = Said::passing("a".repeat(500), 10.0);
        assert_eq!([long.over(18.0, false, false), long.over(19.1, false, false)], [false, true]);
        let lost = Said::status("file.save: the disk is full", "Save: the disk is full".into(), true, 10.0);
        assert!(!lost.over(1000.0, true, false));
        let no_copy = format!("{} the disk is full", super::NOT_COPIED);
        assert!(!Said::status(&no_copy, no_copy.clone(), true, 10.0).over(1000.0, true, false));
        let added = Said::undoable("h was added".into(), Some((1, 5)), 10.0);
        assert_eq!(
            [added.over(19.9, false, false), added.over(11.0, true, false), added.over(20.1, false, false)],
            [false, true, true],
            "time to press Undo"
        );
        assert_eq!([added.over(60.0, false, true), added.over(60.0, true, true)], [false, true], "it stays under the pointer");
        let to_draw = Said::opening("Now draw acute accent".into(), vec!["acutecomb".into()], 10.0);
        assert_eq!(
            [to_draw.over(15.0, false, false), to_draw.over(20.1, false, false), to_draw.is_past(Some((1, 6)))],
            [false, true, false],
            "time to press Open"
        );
        let past = [Some((1, 5)), Some((1, 6)), Some((2, 5)), None].map(|step| added.is_past(step));
        assert_eq!((past, long.is_past(Some((1, 6)))), ([false, true, true, true], false), "Undo takes back only this step");
        let step = Some((1, 5));
        let again = Said::doing("Bold is off".into(), Does { button: "Export".into(), command: CommandRef::new("edit.undo"), step }, 10.0);
        assert_eq!(
            [again.over(15.0, false, false), again.is_past(step), again.is_past(Some((1, 6)))],
            [false, false, true],
            "its command is for this step"
        );
        let button = Some(("Undo".to_string(), vec![CommandRef::new("edit.undo")]));
        let masters =
            |button| crate::shell::every_master::Told { words: "Flipped in 3 masters".into(), shown: "Flipped in 3 masters".into(), button };
        let (undo, plain) = (Said::of_masters(masters(button), Some((1, 5)), 10.0), Said::of_masters(masters(None), Some((1, 5)), 10.0));
        assert_eq!([undo.is_past(Some((1, 6))), plain.is_past(Some((1, 6)))], [true, false]);
        assert_eq!([undo.over(15.0, false, false), plain.over(15.0, false, false)], [false, true], "time to press the button");
        assert!(Said::status("file.save: saved", "Saved".into(), false, 10.0).over(14.0, false, false), "only a failure stays");
    }

    #[test]
    fn a_message_about_one_font_does_not_stand_over_another() {
        let of = |said: Said, of| Said { of, ..said };
        let passing = || Said::passing("h was added".into(), 10.0);
        let lost = || Said::status("file.save: the disk is full", "Save: the disk is full".into(), true, 10.0);
        let cases = [
            (of(passing(), Some(1)), Some(1), Stands::Here),
            (of(passing(), Some(1)), Some(2), Stands::Gone),
            (of(passing(), Some(1)), None, Stands::Gone),
            (of(passing(), None), None, Stands::Here),
            (of(passing(), None), Some(2), Stands::Gone),
            (of(lost(), Some(1)), Some(1), Stands::Here),
            (of(lost(), Some(1)), Some(2), Stands::Waits),
            (of(lost(), Some(3)), Some(2), Stands::Gone),
            (of(lost(), None), Some(2), Stands::Gone),
            (Said { goes: Goes::WithSave, ..of(passing(), None) }, Some(2), Stands::Here),
        ];
        for (at, (said, front, stands)) in cases.into_iter().enumerate() {
            assert_eq!(said.stands(front, &[1, 2]), stands, "case {at}");
        }
    }
}
