//! Keys belong to the text field they are typed for, also while the keyboard is on its way to it or has just left it.
//!
//! craft's key stage gives the keys of a pass by the focus record of the pass before. A field that a command opens has
//! the keyboard one or two frames after the key that asked for it, and a field a press falls on has it at the end of
//! that pass, so what a quick hand types in between goes to the tools under the field. In the same way the Return after
//! a field closed by itself goes to whatever is behind it. [`Gate`] stands before the key stage: what is typed after
//! something that may move the keyboard waits for the field, at most [`COMES`] frames, and a key that belonged to a
//! field that is gone is dropped.
//!
//! A window that a command opens gets the keyboard from the window system, long after the key that asked for it. What is
//! typed until then comes in the window behind it. The app says that one opens ([`opens_window`]); [`KeyGate`] keeps the
//! keys back and gives them to the new window, for its field. Where no field takes them they are dropped, and so they are
//! when the window has no keyboard after two seconds.
//!
//! Meant for craft-ui-contract, `src/runtime/keys/input.rs`: there the key stage itself would hold the input back, with
//! the focus requests of the pass at hand, and no app would have to say where letters are typed on its canvas.

use std::collections::VecDeque;

use craft::ui::runtime::windows::WindowHost;
use egui::{Context, Event, Id, ImeEvent, Key, Modifiers, RawInput, ViewportId, ViewportIdMap};

use super::drafts::{self, Hold};

/// Frames a field has until it holds the keyboard. After them the keys go where they went before.
pub const COMES: u64 = 3;
/// How long a key counts as held without another press of it, in seconds: longer than any delay before a key repeats.
/// A release can get lost, so a key is not held for ever.
const HELD: f64 = 1.5;
/// How long after a field closed at a typed sign the keys are still the field's, in seconds.
const AFTER: f64 = 1.0;
/// Most events that wait. With more, all go on.
const MOST: usize = 512;
/// Frames the field of a new window has until it holds the keyboard, which is the window's already.
const FIRST_FIELD: u64 = 12;
/// How long a new window has until it holds the keyboard, in seconds. The app may stand still while the window is made and
/// get all keys of that time at once, so at least [`LIMIT_PASSES`] passes of the window behind it go by as well.
const LIMIT: f64 = 2.0;
const LIMIT_PASSES: u32 = 6;

/// What the gate knows of a pass before it begins.
#[derive(Clone, Copy, Debug, Default)]
pub struct Now {
    /// The number of the frame. Every pass of a frame has the same.
    pub frame: u64,
    /// Seconds.
    pub time: f64,
    /// Letters are typed into a field, or onto a canvas that takes them.
    pub typing: bool,
    /// Something that is no event of the window, such as an item of the Mac's menu bar, may have moved the keyboard.
    pub moved: bool,
    /// The app opened a window since the last pass ([`opens_window`]).
    pub opens: bool,
}

/// What the app says of the keyboard.
#[derive(Clone, Copy, Default)]
struct Said {
    writes: bool,
    moved: Option<ViewportId>,
    opens: bool,
}

fn said() -> Id {
    Id::unique("craft_ext.keys.gate")
}

/// Says whether letters are typed on the canvas, which is no text field for craft. It stands until the app says otherwise.
pub fn writing(ctx: &Context, on: bool) {
    ctx.data_mut(|d| d.get_temp_mut_or_default::<Said>(said()).writes = on);
}

/// Says that something that is no event of the window may move the keyboard in this frame.
pub fn moved(ctx: &Context) {
    let window = WindowHost::of(ctx).key_window();
    ctx.data_mut(|d| d.get_temp_mut_or_default::<Said>(said()).moved = Some(window));
}

/// Says that a window of its own opens in this frame, which takes the keyboard. Call it once, before the window shows.
pub fn opens_window(ctx: &Context) {
    ctx.data_mut(|d| d.get_temp_mut_or_default::<Said>(said()).opens = true);
}

fn acted_id() -> Id {
    Id::unique("craft_ext.keys.gate.acts")
}

/// Says that the person did something that is no event of the window, such as choosing an item of the Mac's menu bar.
pub fn acted(ctx: &Context) {
    ctx.data_mut(|d| {
        let acts = d.get_temp_mut_or_default::<u64>(acted_id());
        *acts = acts.wrapping_add(1);
    });
}

/// Moves whenever the person pressed, typed or dropped something or turned the wheel in one of the windows. The repeats of a
/// held key do not count, and neither does what an automation client injects: it comes into the input behind this gate.
pub fn acts(ctx: &Context) -> u64 {
    ctx.data(|d| d.get_temp(acted_id())).unwrap_or_default()
}

fn holding_id() -> Id {
    Id::unique("craft_ext.keys.gate.holding")
}

/// Whether the person holds down the button or key they pressed last, as in a drag. What it does goes on without another act.
pub fn holding(ctx: &Context) -> bool {
    ctx.data(|d| d.get_temp::<ViewportId>(holding_id())).is_some()
}

/// Whether `event` is a key of `window` that the person holds down, coming again.
fn repeats(ctx: &Context, window: ViewportId, event: &Event) -> bool {
    match event {
        // The system does not say that a press repeats: egui finds out later, from the keys that are down.
        Event::Key { key, pressed: true, repeat, .. } => *repeat || ctx.input_for(window, |i| i.key_down(*key)),
        _ => false,
    }
}

/// Whether the person does something with `event`, which came to `window` from the system.
pub(super) fn is_act(ctx: &Context, window: ViewportId, event: &Event) -> bool {
    match event {
        Event::Key { pressed: true, .. } => !repeats(ctx, window, event),
        // An input method says so that it is there or gone, also when a field asks for it.
        Event::Ime(ImeEvent::Preedit { text, .. }) if text.is_empty() => false,
        Event::Text(_)
        | Event::PointerButton { .. }
        // Over a number field it changes the value.
        | Event::MouseWheel { .. }
        | Event::Paste(_)
        | Event::Copy
        | Event::Cut
        | Event::Ime(_)
        | Event::Touch { .. }
        | Event::AccessKitActionRequest(_) => true,
        _ => false,
    }
}

/// Counts the input of a pass of `window` for [`acts`] and [`holding`], as it came from the system.
pub fn count(ctx: &Context, window: ViewportId, events: &[Event], dropped: bool) {
    let held = events.iter().any(|event| repeats(ctx, window, event));
    // The letter a held key types comes with each repeat.
    let act = |event: &Event| is_act(ctx, window, event) && !(held && matches!(event, Event::Text(_)));
    if dropped || events.iter().any(act) {
        acted(ctx);
    }
    for event in events {
        let holds = match event {
            // The Mac does not say when a key pressed with Command comes up.
            Event::Key { pressed, modifiers, .. } => *pressed && !modifiers.command,
            Event::PointerButton { pressed, .. } => *pressed,
            // A press in one window can take the keyboard from another.
            Event::WindowFocused(false) if ctx.data(|d| d.get_temp(holding_id())) == Some(window) => false,
            _ => continue,
        };
        ctx.data_mut(|d| {
            d.remove::<ViewportId>(holding_id());
            if holds {
                d.insert_temp(holding_id(), window);
            }
        });
    }
}

impl Now {
    /// The pass of `viewport` that begins at `time`.
    pub fn of(ctx: &Context, viewport: ViewportId, time: Option<f64>) -> Now {
        // Asked for first: it makes the record of a window that has its first pass.
        let last = ctx.input_for(viewport, |i| i.time);
        let said = ctx.data_mut(|d| {
            let said = d.get_temp_mut_or_default::<Said>(said());
            let now = *said;
            if said.moved == Some(viewport) {
                said.moved = None;
            }
            said.opens = false;
            now
        });
        let host = WindowHost::of(ctx);
        Now {
            frame: ctx.cumulative_frame_nr_for(viewport),
            time: time.unwrap_or(last),
            // The canvas is in the main window, and the field that has the keyboard in the window that has it.
            typing: (said.writes && viewport == ViewportId::ROOT) || (host.key_window() == viewport && host.typing()),
            moved: said.moved == Some(viewport),
            opens: said.opens,
        }
    }
}

/// Something that may move the keyboard.
#[derive(Clone, Copy)]
struct Opener {
    frame: u64,
    /// The first frame after it is too early: letters were typed when it came, and the frame may still show the old field,
    /// or it is the release of a click, which may select the field's text only then.
    late: bool,
    press: Option<(Key, Modifiers)>,
}

/// A key that is down.
#[derive(Clone, Copy)]
struct Down {
    key: Key,
    /// It was pressed for a field.
    typing: bool,
    sign: bool,
    seen: f64,
}

/// The gate of one window.
#[derive(Default)]
pub struct Gate {
    /// The frame of the last pass.
    frame: u64,
    waiting: VecDeque<Event>,
    /// How many of the first in `waiting` were typed before this window had the keyboard: only a field gets them.
    early: usize,
    opener: Option<Opener>,
    down: Vec<Down>,
    /// When the last sign went into a field, while nothing else was pressed since.
    sign: Option<f64>,
}

/// Whether `key` writes a character in a field.
pub fn writes(key: Key, mods: Modifiers) -> bool {
    !(mods.command || mods.ctrl || mods.alt) && (key == Key::Space || key.symbol_or_name().chars().count() == 1)
}

/// Whether `mods` make a shortcut of a key. With Ctrl and Alt together, AltGr, a key types.
fn chord(mods: Modifiers) -> bool {
    (mods.command || mods.ctrl) && !mods.alt
}

/// Whether `event` is typed, so that it is some field's or tool's.
fn typed(event: &Event) -> bool {
    match event {
        Event::Key { pressed, .. } => *pressed,
        Event::Ime(ime) => matches!(ime, ImeEvent::Commit(_)),
        _ => pastes(event) || matches!(event, Event::Text(_) | Event::Copy),
    }
}

fn pastes(event: &Event) -> bool {
    matches!(event, Event::Paste(_) | Event::Cut)
}

/// The keys that end the typing in a field.
fn ends(key: Key) -> bool {
    matches!(key, Key::Enter | Key::Escape | Key::Tab)
}

fn function(key: Key) -> bool {
    key.name().strip_prefix('F').is_some_and(|number| number.parse::<u8>().is_ok())
}

/// Whether `event` may give the keyboard to a field or take it away.
fn opens(event: &Event, typing: bool) -> bool {
    match event {
        // A press gives a field the keyboard. Its release selects the text of the field, at the end of a pass.
        Event::PointerButton { .. } => true,
        Event::Key { key, pressed: true, modifiers, .. } if typing => chord(*modifiers) || ends(*key) || function(*key),
        Event::Key { key, pressed: true, modifiers, .. } => {
            let moves = matches!(
                key,
                Key::ArrowLeft
                    | Key::ArrowRight
                    | Key::ArrowUp
                    | Key::ArrowDown
                    | Key::Home
                    | Key::End
                    | Key::PageUp
                    | Key::PageDown
                    | Key::Space
                    | Key::Backspace
                    | Key::Delete
            );
            chord(*modifiers) || !moves
        }
        // A sign without a key, as an input method sends it.
        Event::Text(_) | Event::Ime(ImeEvent::Commit(_)) => !typing,
        _ => false,
    }
}

impl Gate {
    /// The part of `events` that goes on into the pass `now`, after what waited. The rest waits or is dropped.
    pub fn pass(&mut self, events: Vec<Event>, now: Now) -> Vec<Event> {
        // A window that is closed and opened again has the same id and counts its frames from zero: nothing of the closed
        // one holds for it, neither its frames nor its keys.
        if now.frame < self.frame {
            *self = Gate::default();
        }
        self.frame = now.frame;
        if now.moved {
            self.opener = Some(Opener { frame: now.frame, late: now.typing, press: None });
        }
        let mut queue = std::mem::take(&mut self.waiting);
        queue.extend(events);
        let all = queue.len() > MOST;
        let mut out = Vec::with_capacity(queue.len());
        // The field's text changed in this pass.
        let mut edited = false;
        while let Some(event) = queue.pop_front() {
            if !all && self.waits(&event, now, edited) {
                queue.push_front(event);
                break;
            }
            // What a key types comes right after it and shares its fate.
            let press = matches!(event, Event::Key { pressed: true, .. });
            let text = if press && matches!(queue.front(), Some(Event::Text(_))) { queue.pop_front() } else { None };
            if self.early > 0 {
                self.early = self.early.saturating_sub(1 + usize::from(text.is_some()));
                if !now.typing {
                    continue;
                }
            }
            if self.drops(&event, now) {
                continue;
            }
            self.note(&event, now);
            edited |= text.is_some() || pastes(&event) || matches!(event, Event::Text(_) | Event::Ime(ImeEvent::Commit(_)));
            edited |= matches!(event, Event::Key { key: Key::Backspace | Key::Delete, pressed: true, .. });
            out.push(event);
            out.extend(text);
        }
        self.waiting = queue;
        out
    }

    /// Whether something waits for the next frame.
    pub fn waiting(&self) -> bool {
        !self.waiting.is_empty()
    }

    /// Counts every key as let go, for tests that send presses alone.
    pub fn let_go(&mut self) {
        self.down.clear();
    }

    /// The window has just got the keyboard, and `early` was typed for it before.
    fn takes_over(&mut self, early: Vec<Event>, now: Now) {
        self.early = early.len();
        for event in early.into_iter().rev() {
            self.waiting.push_front(event);
        }
        self.opener = Some(Opener { frame: now.frame, late: now.typing, press: None });
    }

    /// Whether `event` is the key that opened a window, held on.
    fn held_on(&self, event: &Event, now: Now) -> bool {
        let Event::Key { key, physical_key, pressed: true, modifiers, .. } = event else { return false };
        let opener = self.opener.and_then(|opener| opener.press) == Some((*key, *modifiers));
        (chord(*modifiers) && opener) || self.held(physical_key.unwrap_or(*key), now).is_some()
    }

    fn held(&self, key: Key, now: Now) -> Option<&Down> {
        self.down.iter().find(|down| down.key == key && now.time - down.seen < HELD)
    }

    fn waits(&self, event: &Event, now: Now, edited: bool) -> bool {
        if !typed(event) {
            return false;
        }
        // Return takes what the text before it finds, which a list shows a pass later.
        if edited && now.typing && matches!(event, Event::Key { key, .. } if ends(*key)) {
            return true;
        }
        let Some(opener) = self.opener else { return false };
        if let Event::Key { key, physical_key, modifiers, .. } = event
            && opener.press == Some((*key, *modifiers))
            && (chord(*modifiers) || self.held(physical_key.unwrap_or(*key), now).is_some())
        {
            // A held shortcut goes on at its own pace.
            return false;
        }
        let since = now.frame.saturating_sub(opener.frame);
        let there = now.typing && since > u64::from(opener.late);
        !there && since < if self.early > 0 { FIRST_FIELD } else { COMES }
    }

    /// Whether `event` belonged to a field that is gone, or is a held key that opened one.
    fn drops(&mut self, event: &Event, now: Now) -> bool {
        let closed = !now.typing && self.sign.is_some_and(|then| now.time - then < AFTER);
        let Event::Key { key, physical_key, pressed: true, modifiers, .. } = event else {
            return closed && matches!(event, Event::Text(_) | Event::Ime(ImeEvent::Commit(_)));
        };
        if chord(*modifiers) {
            return false;
        }
        let place = physical_key.unwrap_or(*key);
        if let Some(down) = self.down.iter_mut().find(|down| down.key == place && now.time - down.seen < HELD) {
            down.seen = now.time;
            return down.typing != now.typing;
        }
        let sign = writes(*key, *modifiers);
        // The next key of a word, pressed before the one that closed the field came up.
        let rolled = !now.typing && self.down.iter().any(|down| down.typing && down.sign && now.time - down.seen < HELD);
        let late = closed && (sign || ends(*key) || matches!(key, Key::Backspace | Key::Delete));
        if !(rolled || late) {
            return false;
        }
        if ends(*key) {
            self.sign = None;
        }
        self.down.retain(|down| down.key != place);
        self.down.push(Down { key: place, typing: true, sign, seen: now.time });
        true
    }

    fn note(&mut self, event: &Event, now: Now) {
        match event {
            Event::Key { key, physical_key, pressed: true, modifiers, .. } => {
                let place = physical_key.unwrap_or(*key);
                let sign = writes(*key, *modifiers);
                // The Mac sends no release of a key pressed with Cmd.
                if !chord(*modifiers) && self.held(place, now).is_none() {
                    self.down.retain(|down| down.key != place);
                    self.down.push(Down { key: place, typing: now.typing, sign, seen: now.time });
                }
                self.sign = (now.typing && sign).then_some(now.time);
            }
            Event::Key { key, physical_key, .. } => {
                let place = physical_key.unwrap_or(*key);
                self.down.retain(|down| down.key != place);
            }
            Event::Text(_) | Event::Ime(ImeEvent::Commit(_)) => self.sign = now.typing.then_some(now.time),
            Event::PointerButton { pressed: true, .. } => self.sign = None,
            Event::WindowFocused(false) => {
                self.down.clear();
                self.sign = None;
            }
            _ => {}
        }
        if opens(event, now.typing) {
            let press = if let Event::Key { key, modifiers, .. } = event { Some((*key, *modifiers)) } else { None };
            let released = matches!(event, Event::PointerButton { pressed: false, .. });
            self.opener = Some(Opener { frame: now.frame, late: now.typing || released, press });
        }
    }
}

/// A window that opens, until it has the keyboard.
#[derive(Default)]
struct Coming {
    since: f64,
    /// Passes of the windows behind it.
    passes: u32,
    /// The windows that had their first pass since.
    new: Vec<ViewportId>,
    /// What was typed for it.
    early: Vec<Event>,
}

impl Coming {
    /// Keeps what is typed in `events` and gives the rest back. `gate` is that of the window they came in.
    fn keep(&mut self, events: impl IntoIterator<Item = Event>, gate: &Gate, now: Now) -> Vec<Event> {
        let mut rest = Vec::new();
        let mut dropped = false;
        let mut let_go = Vec::new();
        for event in events {
            if let Event::Key { key, pressed: false, .. } = event {
                let_go.push(key);
            }
            // What a key types comes right after it and shares its fate.
            let follows = std::mem::take(&mut dropped) && matches!(event, Event::Text(_));
            let again = matches!(event, Event::Key { key, .. } if let_go.contains(&key));
            if follows || (!again && gate.held_on(&event, now)) {
                dropped = !follows;
                continue;
            }
            let kept = match &event {
                Event::Key { key: up, pressed: false, .. } => {
                    self.early.iter().any(|event| matches!(event, Event::Key { key, pressed: true, .. } if key == up))
                }
                event => typed(event),
            };
            if !kept {
                rest.push(event);
            } else if self.early.len() < MOST {
                self.early.push(event);
            }
        }
        rest
    }
}

/// A [`Hold`] and a [`Gate`] before the input of every window, and what is typed while a window opens. It has to be added to the context
/// before craft's runtime, which takes the keys out of the input.
#[derive(Default)]
pub struct KeyGate {
    gates: ViewportIdMap<Gate>,
    holds: ViewportIdMap<Hold>,
    coming: Option<Coming>,
}

impl KeyGate {
    /// The part of `events` that goes on into the pass `now` of `window`. `focused`: the window system says that it has the
    /// keyboard.
    fn pass(&mut self, window: ViewportId, focused: bool, events: Vec<Event>, now: Now) -> Vec<Event> {
        // egui counts the frames of a window that opens again from zero.
        let new = self.gates.get(&window).is_none_or(|gate| now.frame < gate.frame);
        if new {
            self.gates.insert(window, Gate::default());
        }
        if now.opens {
            let mut coming = Coming { since: now.time, ..self.coming.take().unwrap_or_default() };
            (coming.passes, coming.new) = (0, Vec::new());
            // What was typed right after the command waits for a field of the window it came in.
            for gate in self.gates.values_mut() {
                let waiting = std::mem::take(&mut gate.waiting);
                gate.waiting = coming.keep(waiting, gate, now).into();
                gate.early = 0;
            }
            self.coming = Some(coming);
        }
        let gate = self.gates.entry(window).or_default();
        let Some(mut coming) = self.coming.take() else { return gate.pass(events, now) };
        if new {
            coming.new.push(window);
        }
        let presses = events.iter().any(|event| matches!(event, Event::PointerButton { pressed: true, .. }));
        if coming.new.contains(&window) {
            if focused || presses || events.iter().any(typed) {
                gate.takes_over(coming.early, now);
            } else {
                self.coming = Some(coming);
            }
            return gate.pass(events, now);
        }
        coming.passes = coming.passes.saturating_add(1);
        // A press says where the keyboard goes.
        if presses || (now.time - coming.since > LIMIT && coming.passes > LIMIT_PASSES) {
            return gate.pass(events, now);
        }
        let rest = coming.keep(events, gate, now);
        self.coming = Some(coming);
        gate.pass(rest, now)
    }
}

impl egui::Plugin for KeyGate {
    fn debug_name(&self) -> &'static str {
        "craft_ext key gate"
    }

    fn input_hook(&mut self, ctx: &Context, input: &mut RawInput) {
        let window = input.viewport_id;
        let events = self.holds.entry(window).or_default().pass(ctx, window, std::mem::take(&mut input.events), &mut input.dropped_files);
        let now = Now::of(ctx, window, input.time);
        let focused = input.viewports.get(&window).is_some_and(|info| info.focused == Some(true));
        input.events = self.pass(window, focused, events, now);
        if self.gates.get(&window).is_some_and(Gate::waiting) {
            ctx.request_repaint_of(window);
        }
    }

    fn on_begin_pass(&mut self, ui: &mut egui::Ui) {
        drafts::begin(ui.ctx());
    }

    fn on_end_pass(&mut self, ui: &mut egui::Ui) {
        drafts::end(ui.ctx());
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    const NONE: Modifiers = Modifiers::NONE;

    fn key(key: Key, pressed: bool, modifiers: Modifiers) -> Event {
        Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }
    }

    /// Press and release of the keys of `word`, with their text.
    fn word(word: &str) -> Vec<Event> {
        word.chars()
            .flat_map(|c| {
                let k = Key::from_name(&c.to_ascii_uppercase().to_string()).unwrap();
                [key(k, true, NONE), Event::Text(c.into()), key(k, false, NONE)]
            })
            .collect()
    }

    /// What the person does counts once for each press, however long the key is held.
    #[test]
    fn the_repeats_of_a_held_key_are_no_acts() {
        let ctx = Context::default();
        let typed = || vec![key(Key::A, true, NONE), Event::Text("a".into())];
        let counted = |events: Vec<Event>| {
            let before = acts(&ctx);
            count(&ctx, ViewportId::ROOT, &events, false);
            ctx.begin_pass(RawInput { events, ..RawInput::default() });
            ctx.end_pass().textures_delta.clear();
            acts(&ctx) != before
        };
        assert!(counted(typed()));
        assert!(!counted(typed()) && !counted(typed()) && holding(&ctx), "held");
        assert!(!counted(vec![key(Key::A, false, NONE)]) && !holding(&ctx));
        assert!(counted(typed()), "pressed again");
        assert!(counted(vec![Event::Text("ä".into())]), "a letter without a key");
        assert!(!counted(vec![Event::PointerMoved(egui::Pos2::ZERO)]));
        let [press, release]: [Event; 2] = click().try_into().unwrap();
        assert!(counted(vec![press]) && holding(&ctx));
        assert!(!counted(vec![Event::PointerMoved(egui::Pos2::ZERO)]) && holding(&ctx), "a drag");
        count(&ctx, ViewportId(egui::Id::unique("another")), &[Event::WindowFocused(false)], false);
        assert!(holding(&ctx), "the press took the keyboard from another window");
        assert!(counted(vec![release]) && !holding(&ctx));
        let wheel = Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: egui::vec2(0.0, 1.0),
            phase: egui::TouchPhase::Move,
            modifiers: NONE,
            source: egui::MouseWheelSource::Wheel,
        };
        assert!(counted(vec![wheel]) && !holding(&ctx));
    }

    fn click() -> Vec<Event> {
        [true, false]
            .map(|pressed| Event::PointerButton { pos: egui::Pos2::ZERO, button: egui::PointerButton::Primary, pressed, modifiers: NONE })
            .into()
    }

    /// The gate over frames of a 60th of a second.
    #[derive(Default)]
    struct Run {
        gate: Gate,
        frame: u32,
        /// The text and the names of the other keys that went on, by whether a field had the keyboard.
        field: String,
        tools: String,
    }

    impl Run {
        fn frame(&mut self, typing: bool, events: Vec<Event>) -> &mut Run {
            let now = Now { frame: self.frame.into(), time: f64::from(self.frame) / 60.0, typing, ..Now::default() };
            self.frame += 1;
            let to = if typing { &mut self.field } else { &mut self.tools };
            for event in self.gate.pass(events, now) {
                match event {
                    Event::Text(text) => to.push_str(&text),
                    Event::Key { key, pressed: true, modifiers, .. } if !writes(key, modifiers) => to.push_str(&format!("[{}]", key.name())),
                    _ => {}
                }
            }
            self
        }

        fn went(&self) -> (&str, &str) {
            (&self.field, &self.tools)
        }
    }

    #[test]
    fn what_is_typed_after_an_opener_waits_for_the_field() {
        let chord = |k| vec![key(k, true, Modifiers::COMMAND), key(k, false, Modifiers::COMMAND)];
        // The field has the keyboard one, two or three frames after the key or the press that asks for it.
        for (opener, tools) in [(chord(Key::K), "[K]"), (word("n"), "n"), (click(), "")] {
            for comes in 1..=3 {
                let mut run = Run::default();
                let mut events = opener.clone();
                events.extend(word("era"));
                run.frame(false, events);
                for _ in 1..comes {
                    run.frame(false, Vec::new());
                }
                run.frame(true, word("se")).frame(true, Vec::new());
                assert_eq!(run.went(), ("erase", tools), "{comes}");
            }
        }
    }

    /// The click selects what the field holds after the text of its pass was typed.
    #[test]
    fn what_is_typed_with_the_release_of_a_click_waits_until_the_click_is_done() {
        let mut run = Run::default();
        let [press, release] = <[Event; 2]>::try_from(click()).unwrap();
        run.frame(false, vec![press]).frame(true, Vec::new());
        let mut events = vec![release];
        events.extend(word("ev"));
        run.frame(true, events).frame(true, Vec::new());
        assert_eq!(run.went(), ("", ""));
        run.frame(true, Vec::new());
        assert_eq!(run.went(), ("ev", ""));
    }

    #[test]
    fn without_a_field_the_keys_go_on_in_order_after_three_frames() {
        let mut run = Run::default();
        run.frame(false, word("vb"));
        assert_eq!(run.went(), ("", "v"));
        run.frame(false, Vec::new()).frame(false, word("p"));
        assert_eq!(run.went(), ("", "v"));
        run.frame(false, Vec::new());
        assert_eq!(run.went(), ("", "vb"));
        for _ in 0..3 {
            run.frame(false, Vec::new());
        }
        assert_eq!(run.went(), ("", "vbp"));
        assert!(!run.gate.waiting());
    }

    /// egui forgets the frames of a closed window, and a dialog has the same window id every time it opens.
    #[test]
    fn a_window_that_opens_again_takes_what_is_typed_at_once() {
        let mut run = Run::default();
        for _ in 0..200 {
            run.frame(true, Vec::new());
        }
        // The press that closes the window, and a key that still waits then.
        run.frame(true, click()).frame(true, word("x"));
        assert!(run.gate.waiting());
        run.frame = 0;
        run.frame(true, word("ab"));
        assert_eq!(run.went(), ("ab", ""));
        // Before the field has the keyboard they wait for it, as in a window that opens for the first time.
        run.frame(true, click());
        run.frame = 0;
        run.frame(false, click()).frame(false, word("cd")).frame(true, Vec::new());
        assert_eq!(run.went(), ("abcd", ""));
    }

    #[test]
    fn return_waits_for_what_the_text_before_it_finds() {
        let mut run = Run::default();
        let mut events = word("ab");
        events.push(key(Key::Enter, true, NONE));
        run.frame(true, events);
        assert_eq!(run.went(), ("ab", ""));
        run.frame(true, Vec::new());
        assert_eq!(run.went(), ("ab[Enter]", ""));
    }

    /// A field that closes at its last sign: the rest of the word, and the first Return, are nobody else's.
    #[test]
    fn a_field_that_closed_by_itself_keeps_the_keys_meant_for_it() {
        let enter = || vec![key(Key::Enter, true, NONE), key(Key::Enter, false, NONE)];
        let mut run = Run::default();
        run.frame(true, word("e")).frame(false, word("e")).frame(false, enter());
        assert_eq!(run.went(), ("e", ""));
        run.frame(false, enter());
        assert_eq!(run.went(), ("e", "[Enter]"));
        // After a while the keys are the tools' again.
        let mut run = Run::default();
        run.frame(true, word("e"));
        run.frame += 70;
        run.frame(false, word("v"));
        assert_eq!(run.went(), ("e", "v"));
        // The next key pressed before the last came up.
        let mut run = Run::default();
        run.frame(true, vec![key(Key::A, true, NONE), Event::Text("a".into())]);
        run.frame += 70;
        run.frame(false, word("b"));
        assert_eq!(run.went(), ("a", ""));
        // A field that Escape closed is done with: the next letter is a tool's.
        let mut run = Run::default();
        run.frame(true, word("a")).frame(true, vec![key(Key::Escape, true, NONE)]);
        for _ in 0..3 {
            run.frame(false, word(if run.frame == 2 { "v" } else { "" }));
        }
        run.frame(false, Vec::new());
        assert_eq!(run.went(), ("a[Escape]", "v"));
    }

    #[test]
    fn a_held_key_does_nothing_where_the_keyboard_went() {
        let held = |k, text: &str| {
            let mut events = vec![key(k, true, NONE)];
            events.extend((!text.is_empty()).then(|| Event::Text(text.into())));
            events
        };
        // Return closes the field and is held on.
        let mut run = Run::default();
        run.frame(true, held(Key::Enter, ""));
        for _ in 0..80 {
            run.frame(false, held(Key::Enter, ""));
        }
        assert_eq!(run.went(), ("[Enter]", ""));
        // The key that opens a field types nothing in it.
        let mut run = Run::default();
        run.frame(false, held(Key::N, "n")).frame(false, Vec::new());
        for _ in 0..80 {
            run.frame(true, held(Key::N, "n"));
        }
        assert_eq!(run.went(), ("", "n"));
        run.frame(true, vec![key(Key::N, false, NONE)]).frame(true, word("n"));
        assert_eq!(run.went(), ("n", "n"));
    }

    #[test]
    fn a_held_shortcut_does_not_pile_up() {
        let mut run = Run::default();
        for _ in 0..30 {
            run.frame(false, vec![key(Key::Z, true, Modifiers::COMMAND)]);
            assert!(!run.gate.waiting());
        }
        assert_eq!(run.tools.len(), 30 * "[Z]".len());
    }

    /// The later passes of a frame let nothing go, and too much at once does not wait.
    #[test]
    fn a_frame_counts_once_and_the_queue_has_an_end() {
        let mut gate = Gate::default();
        let now = Now { frame: 5, ..Now::default() };
        gate.pass(click(), now);
        for _ in 0..4 {
            assert!(gate.pass(vec![Event::Copy], now).is_empty());
        }
        assert_eq!(gate.pass(vec![Event::Copy; MOST], now).len(), MOST + 4);
        assert!(!gate.waiting());
    }

    #[test]
    fn an_item_of_the_menu_bar_opens_a_field_too() {
        let mut gate = Gate::default();
        let now = Now { frame: 5, moved: true, ..Now::default() };
        assert!(gate.pass(word("a"), now).is_empty());
        assert_eq!(gate.pass(Vec::new(), Now { frame: 6, typing: true, ..Now::default() }).len(), 3);
    }

    /// The gates of the main window and of one that opens, over frames of a 60th of a second.
    #[derive(Default)]
    struct Windows {
        gate: KeyGate,
        frame: u32,
        /// The frame the new window had its first pass in.
        since: u32,
    }

    impl Windows {
        /// The text and the names of the other keys that go on into a pass of the main window, or of the `other` one.
        fn pass(&mut self, other: bool, typing: bool, events: Vec<Event>) -> String {
            self.window(other, true, typing, events)
        }

        fn window(&mut self, other: bool, focused: bool, typing: bool, events: Vec<Event>) -> String {
            let (window, first) = if other { (ViewportId::from_hash_of("new"), self.since) } else { (ViewportId::ROOT, 0) };
            let now = Now { frame: (self.frame - first).into(), time: f64::from(self.frame) / 60.0, typing, ..Now::default() };
            went(self.gate.pass(window, focused, events, now))
        }

        /// The main window runs `events` with a command that opens a window, which the next pass hears of.
        fn opens(&mut self, events: Vec<Event>) -> String {
            let went = self.pass(false, false, events);
            self.frame += 1;
            self.since = self.frame;
            let now = Now { frame: self.frame.into(), time: f64::from(self.frame) / 60.0, opens: true, ..Now::default() };
            went + &self::went(self.gate.pass(ViewportId::ROOT, true, Vec::new(), now)) + &self.window(true, false, false, Vec::new())
        }
    }

    fn went(events: Vec<Event>) -> String {
        let name = |event: Event| match event {
            Event::Text(text) => Some(text),
            Event::Key { key, pressed: true, modifiers, .. } if !writes(key, modifiers) => Some(format!("[{}]", key.name())),
            _ => None,
        };
        events.into_iter().filter_map(name).collect()
    }

    fn enter(pressed: bool) -> Event {
        key(Key::Enter, pressed, NONE)
    }

    #[test]
    fn what_is_typed_while_a_window_opens_is_its_fields() {
        // The frames the window system takes to give the window the keyboard, and those its field takes after that. The
        // same window opens twice.
        let mut windows = Windows::default();
        for (keyboard, field) in [(1, 0), (4, 2), (100, 5), (4, 0)] {
            // The key of the command is held on, and the word begins in its frame.
            let mut events = vec![enter(true), enter(false)];
            events.extend(word("co"));
            assert_eq!(windows.opens(events), "[Enter]", "{keyboard}, {field}");
            for frame in 0..keyboard {
                windows.frame += 1;
                assert_eq!(windows.pass(false, true, if frame == 0 { word("rn") } else { Vec::new() }), "", "{keyboard}, {field}");
                assert_eq!(windows.window(true, false, false, Vec::new()), "", "{keyboard}, {field}");
            }
            let mut text = String::new();
            for frame in 0..field + 4 {
                windows.frame += 1;
                text += &windows.pass(true, frame >= field, if frame == 0 { word("er") } else { Vec::new() });
            }
            assert_eq!(text, "corner", "{keyboard}, {field}");
            windows.frame += 200;
            // The main window has its keys again.
            assert_eq!(windows.pass(false, true, word("a")), "a", "{keyboard}, {field}");
            windows.frame += 200;
        }
    }

    #[test]
    fn a_window_without_a_field_gets_nothing_that_was_typed_before() {
        let mut windows = Windows::default();
        windows.opens(vec![enter(true)]);
        // Return is held on, and pressed again.
        windows.frame += 1;
        assert_eq!(windows.pass(false, false, vec![enter(true), enter(false), enter(true)]), "");
        for _ in 0..20 {
            windows.frame += 1;
            assert_eq!(windows.pass(true, false, Vec::new()), "");
        }
        assert_eq!(windows.pass(true, false, vec![enter(false), enter(true)]), "[Enter]", "its own keys are not held up");
    }

    #[test]
    fn a_window_that_never_gets_the_keyboard_does_not_keep_the_keys() {
        let mut windows = Windows::default();
        windows.opens(Vec::new());
        // The app stood still while the window was made.
        windows.frame += 300;
        assert_eq!(windows.pass(false, true, word("a")), "");
        windows.frame += 1;
        let mut after = String::new();
        for _ in 0..10 {
            after += &windows.pass(false, true, word("b"));
            windows.frame += 6;
        }
        assert!(after.starts_with('b') && !after.contains('a') && after.len() > 3, "{after}");
        // A press in the main window ends it at once.
        windows.opens(Vec::new());
        windows.frame += 1;
        assert_eq!(windows.pass(false, true, word("a")), "");
        windows.pass(false, true, click());
        windows.frame += 5;
        assert_eq!(windows.pass(false, true, word("b")), "b");
    }
}
