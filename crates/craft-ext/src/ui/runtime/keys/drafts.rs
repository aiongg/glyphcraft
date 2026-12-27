//! What an automation client typed and nobody entered yet.
//!
//! A text field keeps what is typed as a draft and gives it to the app when it loses the keyboard, which a press anywhere
//! else brings about. So the person's press can enter a client's text, and the app cannot tell whose it was. [`Hold`]
//! stands before the input of a window. Once the app says that a client's input went to a window ([`typed`]), and until no
//! field there has the keyboard any more, it looks at what the person does before the window gets it:
//!
//! - It changes the text: the text is theirs from here on, and nothing else happens.
//! - It moves in the text, copies or undoes: the window gets it, and it is no act of the person's ([`super::gate::acts`]).
//! - Enter, Tab or Escape in the field: the window gets it. What the field does then is the client's ([`entering`]), and
//!   the act counts [`PASSES`] passes later.
//! - Anything else waits for as many passes. In the first one the fields let go of the keyboard, so that the client's text is
//!   entered before the person's press arrives.
//!
//! Meant for craft-ui-contract, `src/runtime/keys/`, with [`super::gate`].

use std::time::Duration;

use craft::ui::runtime::focus;
use craft::ui::runtime::motion::{self, Instant};
use craft::ui::runtime::windows::WindowHost;
use egui::{Context, Event, Id, ImeEvent, Key, ViewportId};

use super::gate;

/// Passes in which the app takes what a field entered: a dialog gives its answer a frame after the press, that posts a
/// command, and the command runs in the frame after.
pub const PASSES: u32 = 4;
/// A window that had no pass while the others had this many, for [`UNDRAWN`], is hidden.
const OTHERS: u32 = 8;
const UNDRAWN: Duration = Duration::from_millis(250);
/// Most windows the client's text is known of; there are never as many.
const MOST: usize = 64;

/// Where the client's text in a window stands.
#[derive(Clone, Copy)]
enum Stage {
    /// It may stand in a field, which nobody left. `without`: passes in which no field had the keyboard.
    Stands { without: u32 },
    /// It is entered.
    Enters(Entering),
}

#[derive(Clone, Copy)]
struct Entering {
    /// By a key of the person's in its field, which does with it what it does. Else the field lets go of the keyboard.
    by_key: bool,
    /// Passes of its window since.
    passes: u32,
    /// Passes without one of its window, and since when.
    others: u32,
    since: Instant,
}

impl Entering {
    fn begins(by_key: bool) -> Stage {
        Stage::Enters(Entering { by_key, passes: 0, others: 0, since: motion::now() })
    }

    /// Its window is hidden. The text enters once the window has passes again.
    fn hidden(&self) -> bool {
        self.others >= OTHERS && motion::now().saturating_duration_since(self.since) >= UNDRAWN
    }
}

#[derive(Clone, Copy)]
struct Draft {
    window: ViewportId,
    /// The frame of its last pass.
    frame: u64,
    stage: Stage,
}

#[derive(Clone, Default)]
struct Drafts {
    list: Vec<Draft>,
    /// The person pressed a key that enters one, and it has yet to count.
    owed: bool,
}

fn with<R>(ctx: &Context, f: impl FnOnce(&mut Drafts) -> R) -> R {
    ctx.data_mut(|d| f(d.get_temp_mut_or_default::<Drafts>(Id::unique("craft_ext.keys.drafts"))))
}

/// Says that input of a client goes to `window`, which can type there.
pub fn typed(ctx: &Context, window: ViewportId) {
    with(ctx, |drafts| {
        let stands = Stage::Stands { without: 0 };
        if let Some(draft) = drafts.list.iter_mut().find(|draft| draft.window == window) {
            draft.stage = stands;
        } else if drafts.list.len() < MOST {
            drafts.list.push(Draft { window, frame: 0, stage: stands });
        }
    });
}

/// Whether a text of a client's may stand in a field that nobody left.
pub fn stand(ctx: &Context) -> bool {
    with(ctx, |drafts| drafts.list.iter().any(|draft| matches!(draft.stage, Stage::Stands { .. })))
}

/// Whether a text of a client's is left anywhere, also in a hidden window.
pub fn any(ctx: &Context) -> bool {
    with(ctx, |drafts| !drafts.list.is_empty())
}

/// Input came to `window`. A text that waited there because the window was hidden is entered now, before what the person does.
fn shows(ctx: &Context, window: ViewportId) {
    with(ctx, |drafts| {
        for draft in drafts.list.iter_mut().filter(|draft| draft.window == window) {
            if let Stage::Enters(entering) = &mut draft.stage {
                (entering.others, entering.since) = (0, motion::now());
            }
        }
    });
}

/// Whether a text of a client's is entered in these passes. What the window does meanwhile is the client's.
pub fn entering(ctx: &Context) -> bool {
    with(ctx, |drafts| drafts.list.iter().any(|draft| matches!(&draft.stage, Stage::Enters(entering) if !entering.hidden())))
}

/// Whether a key of the person's enters it: beside the text, what comes of the key is the person's.
pub fn entering_by_key(ctx: &Context) -> bool {
    with(ctx, |drafts| drafts.list.iter().any(|draft| matches!(&draft.stage, Stage::Enters(entering) if entering.by_key && !entering.hidden())))
}

/// Has every text of a client's entered in the next passes, for the person did something that is no event of a window.
pub fn enter(ctx: &Context) {
    let windows = with(ctx, |drafts| {
        for draft in &mut drafts.list {
            if matches!(draft.stage, Stage::Stands { .. }) {
                draft.stage = Entering::begins(false);
            }
        }
        drafts.list.iter().map(|draft| draft.window).collect::<Vec<_>>()
    });
    // A window that closed since would be made again, empty, by asking for it.
    for window in windows.into_iter().filter(|window| ctx.cumulative_pass_nr_for(*window) > 0) {
        ctx.request_repaint_of(window);
    }
}

/// Counts a round of the app in which no window had a pass.
pub fn undrawn(ctx: &Context) {
    with(ctx, |drafts| skip(&mut drafts.list, None));
}

/// Counts a pass that none of the texts in `list` had but the one in `window`.
fn skip(list: &mut [Draft], window: Option<ViewportId>) {
    for draft in list.iter_mut().filter(|draft| Some(draft.window) != window) {
        if let Stage::Enters(entering) = &mut draft.stage {
            entering.others = entering.others.saturating_add(1);
        }
    }
}

/// Whether a text field has the keyboard in `window`, as its last pass ended.
fn typing(ctx: &Context, window: ViewportId) -> bool {
    let host = WindowHost::of(ctx);
    host.key_window() == window && host.typing()
}

/// A pass of the running window begins, after its input came and before anything in it is drawn.
pub fn begin(ctx: &Context) {
    let window = ctx.viewport_id();
    if with(ctx, |drafts| drafts.list.is_empty()) {
        return;
    }
    let frame = ctx.cumulative_frame_nr_for(window);
    let (typing, idle) = (typing(ctx, window), WindowHost::of(ctx).injected_idle());
    let (release, counts, goes_on) = with(ctx, |drafts| {
        skip(&mut drafts.list, Some(window));
        let mut release = false;
        for draft in drafts.list.iter_mut().filter(|draft| draft.window == window) {
            let again = std::mem::replace(&mut draft.frame, frame) == frame;
            let Stage::Enters(entering) = &mut draft.stage else { continue };
            // The passes of one frame have the same input.
            if !again || entering.passes == 0 {
                entering.passes = entering.passes.saturating_add(1);
            }
            (entering.others, entering.since) = (0, motion::now());
            release |= !entering.by_key && entering.passes == 1;
            // The key may have left the field as it was, or the client goes on typing.
            if entering.passes > PASSES && (!idle || entering.by_key && typing) {
                draft.stage = Stage::Stands { without: 0 };
            }
        }
        drafts.list.retain(|draft| !matches!(&draft.stage, Stage::Enters(entering) if entering.passes > PASSES));
        let goes_on = drafts.list.iter().any(|draft| matches!(&draft.stage, Stage::Enters(entering) if !entering.hidden()));
        (release, !goes_on && std::mem::take(&mut drafts.owed), goes_on)
    });
    if release {
        focus::release_keyboard(ctx);
    }
    if counts {
        gate::acted(ctx);
    }
    if goes_on {
        ctx.request_repaint();
    }
}

/// The running pass ends: a window in which no field has the keyboard for some passes holds no text of a client's.
pub fn end(ctx: &Context) {
    let window = ctx.viewport_id();
    if !stand(ctx) {
        return;
    }
    let host = WindowHost::of(ctx);
    // Of a window that has not the keyboard only egui knows which field had it last.
    let holds = if host.key_window() == window { host.typing() } else { ctx.memory(|memory| memory.focused().is_some()) };
    let moves = !host.injected_idle_at_pass_end();
    with(ctx, |drafts| {
        for draft in drafts.list.iter_mut().filter(|draft| draft.window == window) {
            if let Stage::Stands { without } = &mut draft.stage {
                *without = if holds || moves { 0 } else { without.saturating_add(1) };
            }
        }
        drafts.list.retain(|draft| !matches!(draft.stage, Stage::Stands { without } if without > PASSES));
    });
}

/// What an act of the person's is to a client's text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Does {
    Changes,
    /// It moves in the text, or reads it.
    Stays,
    /// It ends the typing by a key the field takes.
    Enters,
    Leaves,
}

/// What `event`, an act, does to the text of the field that has the keyboard.
fn does(event: &Event) -> Does {
    match event {
        Event::Text(_) | Event::Paste(_) | Event::Cut => Does::Changes,
        Event::Ime(ime) => match ime {
            ImeEvent::Commit(_) | ImeEvent::Preedit { .. } | ImeEvent::DeleteSurrounding { .. } => Does::Changes,
            _ => Does::Stays,
        },
        Event::Copy => Does::Stays,
        Event::Key { key: Key::Backspace | Key::Delete, .. } => Does::Changes,
        Event::Key { key, modifiers, .. } if gate::writes(*key, *modifiers) => Does::Changes,
        Event::Key { key: Key::Enter | Key::Escape | Key::Tab, modifiers, .. } if !(modifiers.command || modifiers.ctrl) => Does::Enters,
        Event::Key { key, modifiers, .. } => {
            let moves =
                matches!(key, Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown | Key::Home | Key::End | Key::PageUp | Key::PageDown);
            // With Alt a key writes another sign, which comes as a text.
            let sign = modifiers.alt && !(modifiers.command || modifiers.ctrl) && gate::writes(*key, egui::Modifiers::NONE);
            let edits = modifiers.command && matches!(key, Key::A | Key::C | Key::V | Key::X | Key::Y | Key::Z);
            if moves || sign || edits { Does::Stays } else { Does::Leaves }
        }
        _ => Does::Leaves,
    }
}

/// How `event` goes on.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Goes {
    /// The window gets it, and it counts for the person.
    On,
    /// The window gets it, and it does not count.
    Aside,
    Waits,
}

/// What the person does in `event`, an act in `window`, while a client's text may stand in a field.
fn meets(ctx: &Context, window: ViewportId, event: &Event) -> Goes {
    let here = typing(ctx, window) && with(ctx, |drafts| drafts.list.iter().any(|d| d.window == window && matches!(d.stage, Stage::Stands { .. })));
    let does = if here { does(event) } else { Does::Leaves };
    if does == Does::Changes {
        // What the client still sends comes after it.
        if !WindowHost::of(ctx).injected_idle() {
            return Goes::On;
        }
        with(ctx, |drafts| drafts.list.retain(|draft| draft.window != window));
        if !stand(ctx) {
            return Goes::On;
        }
    }
    let alone = with(ctx, |drafts| drafts.list.iter().filter(|draft| matches!(draft.stage, Stage::Stands { .. })).all(|d| d.window == window));
    match does {
        Does::Stays if alone => Goes::Aside,
        Does::Enters if alone => {
            with(ctx, |drafts| {
                drafts.owed = true;
                for draft in drafts.list.iter_mut().filter(|draft| draft.window == window) {
                    draft.stage = Entering::begins(true);
                }
            });
            ctx.request_repaint_of(window);
            Goes::Aside
        }
        _ => {
            enter(ctx);
            Goes::Waits
        }
    }
}

/// The input of one window that waits for a client's text to be entered.
#[derive(Default)]
pub struct Hold {
    events: Vec<Event>,
    files: Vec<egui::DroppedFileHandle>,
}

impl Hold {
    /// The part of `events` and of `files`, dropped on `window`, that goes on into its next pass, after what waited. It is
    /// counted for [`gate::acts`].
    pub fn pass(&mut self, ctx: &Context, window: ViewportId, events: Vec<Event>, files: &mut Vec<egui::DroppedFileHandle>) -> Vec<Event> {
        shows(ctx, window);
        // What waited for one text does not wait for the next.
        let mut free = self.waiting() && !entering(ctx);
        let mut queue = std::mem::take(&mut self.events);
        queue.extend(events);
        self.files.append(files);
        if !self.files.is_empty() && !free && stand(ctx) {
            enter(ctx);
        }
        let dropped = !self.files.is_empty() && !entering(ctx);
        if dropped {
            files.append(&mut self.files);
        }
        let mut out = Vec::with_capacity(queue.len());
        let mut counted = Vec::with_capacity(queue.len());
        for event in queue {
            if !self.events.is_empty() {
                self.events.push(event);
                continue;
            }
            let goes = if !gate::is_act(ctx, window, &event) {
                Goes::On
            } else if entering(ctx) {
                Goes::Waits
            } else if std::mem::take(&mut free) || !stand(ctx) {
                Goes::On
            } else {
                meets(ctx, window, &event)
            };
            match goes {
                Goes::On => {
                    counted.push(event.clone());
                    out.push(event);
                }
                Goes::Aside => out.push(event),
                Goes::Waits => self.events.push(event),
            }
        }
        gate::count(ctx, window, &counted, dropped);
        if self.waiting() {
            ctx.request_repaint_of(window);
        }
        out
    }

    /// Whether something waits for a later pass.
    pub fn waiting(&self) -> bool {
        !self.events.is_empty() || !self.files.is_empty()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use egui::{Modifiers, PointerButton, Pos2, RawInput};

    use super::*;

    fn key(key: Key, modifiers: Modifiers) -> Event {
        Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }
    }

    fn press() -> Event {
        Event::PointerButton { pos: Pos2::ZERO, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE }
    }

    /// Runs one pass with the input `hold` lets through and answers what that was.
    fn pass(ctx: &Context, hold: &mut Hold, events: Vec<Event>) -> Vec<Event> {
        let through = hold.pass(ctx, ViewportId::ROOT, events, &mut Vec::new());
        // Only this counts the frames.
        let mut out = ctx.run_ui(RawInput { events: through.clone(), ..RawInput::default() }, |ui| {
            begin(ui.ctx());
            end(ui.ctx());
        });
        out.textures_delta.clear();
        through
    }

    #[test]
    fn what_an_act_does_to_a_text() {
        let command = Modifiers::COMMAND;
        for (event, expected) in [
            (key(Key::A, Modifiers::NONE), Does::Changes),
            (key(Key::A, Modifiers::SHIFT), Does::Changes),
            (key(Key::Backspace, command), Does::Changes),
            (Event::Paste("a".into()), Does::Changes),
            (key(Key::ArrowLeft, command), Does::Stays),
            (key(Key::A, command), Does::Stays),
            (key(Key::L, Modifiers::ALT), Does::Stays),
            (Event::Copy, Does::Stays),
            (key(Key::Enter, Modifiers::NONE), Does::Enters),
            (key(Key::Tab, Modifiers::SHIFT), Does::Enters),
            (key(Key::Enter, command), Does::Leaves),
            (key(Key::S, command), Does::Leaves),
            (key(Key::F5, Modifiers::NONE), Does::Leaves),
            (press(), Does::Leaves),
        ] {
            assert_eq!(does(&event), expected, "{event:?}");
        }
    }

    /// The person's press waits while the client's text is entered, with what comes after it, and counts when it arrives.
    #[test]
    fn a_press_comes_after_the_text() {
        let (ctx, mut hold) = (Context::default(), Hold::default());
        pass(&ctx, &mut hold, Vec::new());
        assert_eq!(pass(&ctx, &mut hold, vec![press()]).len(), 1, "no client typed");
        typed(&ctx, ViewportId::ROOT);
        let before = gate::acts(&ctx);
        assert!(pass(&ctx, &mut hold, vec![press()]).is_empty() && entering(&ctx) && !stand(&ctx));
        assert!(pass(&ctx, &mut hold, vec![Event::PointerMoved(Pos2::ZERO)]).is_empty());
        let mut passes = 2;
        let arrived = loop {
            assert!(entering(&ctx) || !hold.waiting() || passes > PASSES as usize, "it waits for the text alone");
            assert_eq!(gate::acts(&ctx), before);
            passes += 1;
            let through = pass(&ctx, &mut hold, Vec::new());
            if !through.is_empty() {
                break through;
            }
            assert!(passes < 20);
        };
        assert_eq!((arrived.len(), hold.waiting()), (2, false));
        assert!(passes > PASSES as usize && gate::acts(&ctx) != before && !entering(&ctx));
    }

    /// A client that typed where no field has the keyboard any more leaves nothing to enter.
    #[test]
    fn a_text_is_forgotten_without_a_field() {
        let (ctx, mut hold) = (Context::default(), Hold::default());
        typed(&ctx, ViewportId::ROOT);
        for _ in 0..=PASSES + 1 {
            pass(&ctx, &mut hold, Vec::new());
        }
        assert!(!stand(&ctx));
        assert_eq!(pass(&ctx, &mut hold, vec![press()]).len(), 1);
    }

    /// A window that has no passes any more does not keep the person waiting. Once it shows again the text there is still the
    /// client's, and what the person does in it comes after.
    #[test]
    fn a_hidden_window_is_not_waited_for() {
        let (ctx, mut hold) = (Context::default(), Hold::default());
        let other = ViewportId::from_hash_of("other");
        typed(&ctx, other);
        assert!(pass(&ctx, &mut hold, vec![press()]).is_empty());
        std::thread::sleep(UNDRAWN);
        let arrived = (0..=OTHERS + 1).any(|_| !pass(&ctx, &mut hold, Vec::new()).is_empty());
        assert!(arrived && !entering(&ctx) && any(&ctx));
        let mut hold = Hold::default();
        assert!(hold.pass(&ctx, other, vec![press()], &mut Vec::new()).is_empty() && entering(&ctx));
    }
}
