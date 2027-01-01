//! Finish the field first. A field gives the font its text when it loses the keys, and a field that goes away while it has
//! them gives nothing. So whatever takes one away (closing a window, closing a font, quitting) lets the fields go, has
//! them drawn, and only then does what was asked.

use craft::ui::runtime::focus;
use egui::{Context, Event, Id, Key, Modifiers, Rect, Response, Sense, Ui, ViewportId};
use glyphcraft_kit::engine::model::Font;
use glyphcraft_kit::state::Picked;
use glyphcraft_kit::{Held, Said};

use crate::app::App;
use crate::closing::Then;
use crate::window::Window;

/// Passes that are drawn with the keys let go before the deed: a plain field learns of it one pass after craft's.
const PASSES: u8 = 2;

#[derive(Clone, Copy)]
pub(crate) enum After {
    /// ⌘W, or the row Close.
    CloseFront,
    ClosePart(&'static str),
    Leave(Then),
    /// The fields only give their texts.
    Nothing,
}

pub(crate) struct Finishing {
    after: After,
    /// The window it was asked in.
    window: u64,
    left: u8,
}

/// For so many frames after a key in a field, and after the field let the keys go, what is asked for may be what was typed.
pub(crate) const TYPED: u8 = 3;
/// A field that was left gives its text at the latest so many passes after that.
const GIVES: u64 = 2;
/// So many passes after a command changed the font, a text that goes without being given is gone because of it: the answers a
/// panel shows, and with them what its field is about, can be some frames old.
const FOLLOWS: u64 = 8;

/// What is typed in the fields of a window, those of its pulled-out panels and of its other windows too.
#[derive(Default)]
pub(crate) struct Typing {
    /// The windows of the system in which a field has the keys.
    pub at: Vec<ViewportId>,
    /// The fields that have the keys there, and those that were just left and still have to give their text.
    pub drafts: Vec<Draft>,
    /// For how many frames more what a part asks for may be what was typed in a field (`working`).
    pub lately: u8,
    /// The glyphs of texts that were lost because a command changed the font. The window has not told of them yet.
    lost: Vec<Vec<String>>,
}

/// Where a field is: the window of the system, and there the pulled-out panel, or nothing.
type Place = (ViewportId, &'static str);

/// A field that has the keys, or had them until just now.
pub(crate) struct Draft {
    place: Place,
    field: Id,
    /// What it is about, if it says so. One that doesn't keeps its text itself.
    about: Option<String>,
    /// A text was typed in it that it has not given yet.
    typed: bool,
    /// The pass in which it let the keys go.
    left: Option<u64>,
    /// A command changed the font: until which pass its text is followed, and the glyphs it is about that are gone.
    followed: Option<(u64, Vec<String>)>,
}

/// What one pass shows of the fields of a place.
struct Seen {
    place: Place,
    pass: u64,
    /// The field that has the keys.
    field: Option<Id>,
    /// What the fields said.
    said: Said,
    /// A key that changes a text was pressed.
    writes: bool,
    /// Esc was pressed, which gives up what was typed.
    gives_up: bool,
}

impl Typing {
    /// Whether one of the fields holds a text it has not given yet.
    pub fn has_draft(&self, ctx: &Context) -> bool {
        self.drafts.iter().any(|draft| draft.typed && crate::windows::is_there(ctx, draft.place.0))
    }

    /// Follows the fields that have the keys, as a command changed the font from `before` to `after`.
    pub fn follow(&mut self, ctx: &Context, picked: &Picked, before: &Font, after: &Font) {
        let gone = |name: &str| before.glyph(name).is_some() && after.glyph(name).is_none();
        for draft in &mut self.drafts {
            let mut names: Vec<String> =
                draft.about.iter().flat_map(|of| of.split_whitespace()).filter(|name| gone(name)).map(str::to_owned).collect();
            if names.is_empty() {
                names = picked.iter().filter(|name| gone(name)).cloned().collect();
            }
            draft.followed = Some((ctx.cumulative_pass_nr_for(draft.place.0).saturating_add(FOLLOWS), names));
            if crate::windows::is_there(ctx, draft.place.0) {
                ctx.request_repaint_of(draft.place.0);
            }
        }
    }

    /// Forgets the fields of pulled-out panels that are drawn no more, as they were hidden, closed or put back: nothing else would.
    pub fn keep_panels(&mut self, ctx: &Context, drawn: impl Fn(&'static str, ViewportId) -> bool) {
        let Typing { drafts, lost, .. } = self;
        drafts.retain(|draft| {
            let (at, panel) = draft.place;
            let keeps = panel.is_empty() || drawn(panel, at);
            let pass = ctx.cumulative_pass_nr_for(at);
            if !keeps && draft.typed && pass > 0 {
                draft.lose(pass, lost);
            }
            keeps
        });
    }

    /// The glyphs of the texts that were lost since the last call, a list for each text.
    pub fn take_lost(&mut self) -> Vec<Vec<String>> {
        std::mem::take(&mut self.lost)
    }

    /// Keeps up with the fields of a place. Gives whether one let the keys go.
    fn see(&mut self, seen: Seen) -> bool {
        let Seen { place, pass, field, said: Said { mut given, field: held }, writes, gives_up } = seen;
        let about = if let Some(Held::For(of)) = &held { Some(of.clone()) } else { None };
        let mut left = false;
        let Typing { drafts, lost, .. } = self;
        for draft in drafts.iter_mut().filter(|draft| draft.place == place) {
            let leaves = draft.left.is_none() && Some(draft.field) != field;
            if leaves {
                draft.left = Some(pass);
                left = true;
            }
            // The text that is given is that of the field one leaves, before anything is typed in the next one.
            if draft.left.is_some() {
                draft.typed &= !std::mem::take(&mut given) && !(leaves && gives_up);
                continue;
            }
            let other = about.is_some() && draft.about.is_some() && draft.about != about;
            if other && draft.typed && !given {
                draft.lose(pass, lost);
                draft.typed = false;
            }
            draft.about = about.clone().or(draft.about.take());
            draft.followed.take_if(|(until, _)| *until < pass);
            draft.typed = (draft.typed || writes) && !given && !gives_up && held != Some(Held::Nothing);
        }
        if let Some(field) = field.filter(|_| !drafts.iter().any(|draft| draft.place == place && draft.left.is_none())) {
            let typed = writes && !given && held != Some(Held::Nothing);
            drafts.push(Draft { place, field, about, typed, left: None, followed: None });
        }
        drafts.retain(|draft| {
            let Some(at) = draft.left.filter(|_| draft.place == place) else { return true };
            // A window that was closed and opened again counts its passes from the start.
            if draft.typed && (at..at.saturating_add(GIVES)).contains(&pass) {
                return true;
            }
            if draft.typed && pass >= at {
                draft.lose(at, lost);
            }
            false
        });
        left
    }
}

impl Draft {
    /// Its text went without being given, in the pass `at`.
    fn lose(&self, at: u64, lost: &mut Vec<Vec<String>>) {
        if let Some((until, names)) = &self.followed
            && self.about.is_some()
            && at <= *until
        {
            lost.push(names.clone());
        }
    }
}

/// Notes what is typed in this window of the system, after its content is drawn, or in the pulled-out `panel` after that is drawn in
/// its room there. What is typed `lately` is how long what is asked for may be that; a field that only has the keys says nothing, as a
/// click on a button can leave them to it.
pub(crate) fn note(ctx: &Context, panel: Option<(&'static str, Rect)>, typing: &mut Typing) {
    let (at, said) = (ctx.viewport_id(), glyphcraft_kit::take_said());
    typing.drafts.retain(|draft| crate::windows::is_there(ctx, draft.place.0));
    let typed = types_now(ctx, &typing.at);
    typing.at.retain(|other| *other != at);
    let field = has_field(ctx).then(|| ctx.memory(|memory| memory.focused()).unwrap_or(Id::NULL));
    if field.is_some() {
        typing.at.push(at);
    }
    // Several panels can share the window.
    let inside = |field: &Id| panel.is_none_or(|(_, room)| ctx.read_response(*field).is_some_and(|shown| room.intersects(shown.rect)));
    let field = field.filter(inside);
    let (writes, gives_up) = ctx.input(|input| {
        let escape = |event: &Event| matches!(event, Event::Key { key: Key::Escape, pressed: true, .. });
        (input.events.iter().any(crate::agents::changes_text), input.events.iter().any(escape))
    });
    let place = (at, panel.map_or("", |(id, _)| id));
    let left = typing.see(Seen { place, pass: ctx.cumulative_pass_nr(), field, said, writes, gives_up });
    if typed || left {
        typing.lately = TYPED;
    }
    if typing.drafts.iter().any(|draft| draft.place == place && (draft.left.is_some() || draft.followed.is_some())) {
        ctx.request_repaint();
    }
}

/// Whether the field that has the keys holds one line.
fn one_line(ctx: &Context) -> bool {
    ctx.memory(|memory| memory.focused()).and_then(|at| ctx.read_response(at)).is_some_and(|at| at.rect.height() <= ONE_LINE)
}

#[cfg(test)]
impl Typing {
    /// The fields of the app's first window are drawn no more.
    pub fn no_fields_for_test(&mut self) {
        for pass in [1, 1 + GIVES] {
            let place = (ViewportId::ROOT, "");
            self.see(Seen { place, pass, field: None, said: Said::default(), writes: false, gives_up: false });
        }
    }
}

/// A field of the app's first window with a text for `about` that is not given yet.
#[cfg(test)]
pub(crate) fn draft_for_test(about: &str) -> Vec<Draft> {
    vec![Draft { place: (ViewportId::ROOT, ""), field: Id::NULL, about: Some(about.to_owned()), typed: true, left: None, followed: None }]
}

fn has_field(ctx: &Context) -> bool {
    ctx.text_edit_focused() || crate::apart::text_field(ctx)
}

/// Whether a field of this window of the system got a key in this frame, or let the keys go since the last [`note`].
pub(crate) fn types_now(ctx: &Context, typing: &[ViewportId]) -> bool {
    let (before, now) = (typing.contains(&ctx.viewport_id()), has_field(ctx));
    let key = |event: &Event| matches!(event, Event::Text(_) | Event::Paste(_) | Event::Ime(_) | Event::Key { pressed: true, .. });
    (before && !now) || ((before || now) && ctx.input(|input| input.events.iter().any(key)))
}

/// Lets the field of this window of the system go, before its content is drawn.
pub(crate) fn let_go(ctx: &Context, waits: bool) {
    if waits {
        focus::release_keyboard(ctx);
    }
}

/// Keeps the key that closes a window from the fields, for which it also means "delete the word before". Call it after
/// the commands had the key and before the content is drawn.
pub(crate) fn keep_close_key(ui: &Ui) {
    if ui.ctx().text_edit_focused() || crate::apart::text_field(ui.ctx()) {
        ui.input_mut(|input| input.consume_key(Modifiers::COMMAND, Key::W));
    }
}

/// The highest field Return leaves: a higher one holds lines.
const ONE_LINE: f32 = 44.0;

/// The ground of a window and whether Return leaves its field, read before the content is drawn. Give it to [`beside`]
/// after it.
pub(crate) struct Ground {
    ground: Response,
    returns: bool,
}

pub(crate) fn ground(ui: &Ui) -> Ground {
    keep_close_key(ui);
    let ctx = ui.ctx();
    let entered = ui.input(|input| input.key_pressed(Key::Enter) && input.modifiers.is_none());
    let returns = entered && (ctx.text_edit_focused() || crate::apart::text_field(ctx)) && one_line(ctx);
    // Under all the content, so that a click on any control is that control's.
    Ground { ground: ui.interact(ui.max_rect(), ui.id().with("ground"), Sense::click()), returns }
}

/// A click beside the fields and Return finish the one that has the keys.
pub(crate) fn beside(ctx: &Context, Ground { ground, returns }: Ground) {
    let keeps = glyphcraft_kit::controls::take_keeps_return(ctx);
    if ground.clicked() || (returns && !keeps) {
        focus::release_keyboard(ctx);
    }
}

impl App {
    /// Whether `after` has to wait for the fields. It is then done once they are drawn.
    pub(crate) fn finish_first(&mut self, after: After) -> bool {
        // The one that waited is being done.
        if self.finished {
            return false;
        }
        let typed = |window: &Window| {
            !window.parts.held_texts().is_empty()
                || match after {
                    After::ClosePart(part) => window.viewports.get(part).is_some_and(|at| window.typing.at.contains(at)),
                    _ => window.typing.at.iter().any(|at| crate::windows::is_there(&self.ctx, *at) || *at == ViewportId::ROOT),
                }
        };
        let needed = match after {
            After::Leave(_) | After::Nothing => self.all().any(typed),
            After::CloseFront | After::ClosePart(_) => typed(&self.window),
        };
        if needed {
            // A window that was asked to close just before still does.
            if let Some(Finishing { after: After::Leave(first @ (Then::Close(_) | Then::Quit)), .. }) = self.finishing
                && !matches!(after, After::Leave(then) if then == first)
            {
                self.works.leave_after(first);
            }
            self.finishing = Some(Finishing { after, window: self.window.id, left: PASSES });
            self.ctx.request_repaint_of(ViewportId::ROOT);
        }
        needed
    }

    /// After each frame: does what waited for the fields.
    pub(crate) fn finish_fields(&mut self) {
        let Some(finishing) = &mut self.finishing else { return };
        if finishing.left > 0 {
            finishing.left = finishing.left.saturating_sub(1);
            self.ctx.request_repaint_of(ViewportId::ROOT);
            return;
        }
        let Some(Finishing { after, window, .. }) = self.finishing.take() else { return };
        if !self.turn_to(window) {
            return;
        }
        self.finished = true;
        match after {
            After::CloseFront => crate::rows::close_front(self),
            After::ClosePart(part) => self.close_part(part),
            After::Leave(then) => self.leave(then),
            After::Nothing => {}
        }
        self.finished = false;
        self.ctx.request_repaint_of(ViewportId::ROOT);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use glyphcraft_kit::json;

    use super::*;

    /// What happens to the field of a place, a pass each.
    #[derive(Clone, Copy, Debug)]
    enum Step {
        /// A key in the field that has the keys.
        Key,
        /// A pass without anything.
        Idle,
        /// The keys go to the next field.
        Tab,
        /// The field that had the keys gives its text.
        Gives,
        /// It is shown for another glyph.
        Other,
        /// No field is shown any more, or none has the keys.
        Gone,
        Esc,
        /// A command that took the name of the glyph has ended.
        Ends,
    }

    /// A text that goes with its field after a command took away what it was for is told of, once, and no other is: a text the
    /// field gave, one that was given up, one that is still there, and one that went for another reason.
    #[test]
    fn a_text_that_goes_with_its_glyph_is_told_of() {
        use Step::*;
        let rows: &[(&[Step], usize)] = &[
            (&[Key, Ends, Other, Idle, Idle], 1),
            (&[Key, Ends, Gone, Idle, Idle], 1),
            (&[Key, Ends, Idle, Idle, Idle, Gone, Idle, Idle], 1),
            (&[Key, Tab, Ends, Idle, Idle, Idle], 1),
            (&[Ends, Key, Other, Idle, Idle], 1),
            (&[Key, Ends, Gives, Other, Idle, Idle], 0),
            (&[Key, Ends, Tab, Gives, Idle, Idle], 0),
            (&[Key, Tab, Gives, Ends, Other, Idle, Idle], 0),
            (&[Key, Ends, Gone, Gives, Idle, Idle], 0),
            (&[Key, Ends, Esc, Gone, Idle, Idle], 0),
            (&[Key, Ends, Idle, Idle, Idle], 0),
            (&[Key, Other, Gone, Idle, Idle], 0),
            (&[Idle, Ends, Other, Gone, Idle, Idle], 0),
        ];
        let font = |name: Option<&str>| {
            let mut app = App::for_test();
            app.session.execute("file.new", &json!({})).unwrap();
            if let Some(name) = name {
                app.session.execute("glyph.newGlyph", &json!({"name": name})).unwrap();
            }
            std::sync::Arc::clone(&app.session.active().unwrap().font)
        };
        let (before, after) = (font(Some("one.typed")), font(None));
        for (steps, lost) in rows {
            let (ctx, mut typing) = (Context::default(), Typing::default());
            let (mut field, mut about) = (Some(1_u64), "one.typed");
            let place = (ViewportId::ROOT, "");
            let mut pass = 0;
            for step in std::iter::once(&Idle).chain(*steps) {
                match step {
                    Ends => {
                        typing.follow(&ctx, &Picked::default(), &before, &after);
                        continue;
                    }
                    Tab => field = Some(2),
                    Gone => field = None,
                    Other => about = "other",
                    Key | Idle | Gives | Esc => {}
                }
                pass += 1;
                let said = Said { given: matches!(step, Gives), field: field.map(|_| Held::For(about.to_owned())) };
                let field = field.map(|at| Id::unique(at));
                typing.see(Seen { place, pass, field, said, writes: matches!(step, Key), gives_up: matches!(step, Esc) });
            }
            let told = typing.take_lost();
            assert_eq!(told.len(), *lost, "{steps:?}");
            assert!(told.iter().all(|names| *names == ["one.typed"]), "{steps:?}: {told:?}");
            assert!(typing.drafts.iter().all(|draft| draft.left.is_none()), "{steps:?}: a field that was left stays");
        }
    }

    /// A panel that is drawn no more holds no text, and the page keeps its own.
    #[test]
    fn a_panel_that_is_gone_holds_nothing() {
        let mut typing = Typing::default();
        for panel in ["", "info", "other"] {
            let said = Said { given: false, field: Some(Held::For("one.typed".to_owned())) };
            typing.see(Seen { place: (ViewportId::ROOT, panel), pass: 1, field: Some(Id::unique(panel)), said, writes: true, gives_up: false });
        }
        typing.keep_panels(&Context::default(), |panel, _| panel == "other");
        assert_eq!(typing.drafts.iter().map(|draft| draft.place.1).collect::<Vec<_>>(), ["", "other"]);
    }

    /// A window that was closed over a field and is open again counts its passes from 1: the field of before holds nothing for long.
    #[test]
    fn a_window_that_is_open_again_holds_nothing() {
        let mut typing = Typing::default();
        for (pass, field, typed) in [(900, Some(Id::unique("field")), 1), (901, None, 1), (1, None, 0)] {
            let said = Said { given: false, field: field.map(|_| Held::For("one.typed".to_owned())) };
            typing.see(Seen { place: (ViewportId::ROOT, ""), pass, field, said, writes: field.is_some(), gives_up: false });
            assert_eq!(typing.drafts.iter().filter(|draft| draft.typed).count(), typed, "{pass}");
        }
        assert!(typing.take_lost().is_empty());
    }

    /// A search holds nothing back, whatever is typed in it, and a panel doesn't touch the texts of its neighbour.
    #[test]
    fn a_search_and_a_neighbour_hold_nothing() {
        let mut typing = Typing::default();
        let mut see = |panel: &'static str, held: Option<Held>| {
            let field = held.as_ref().map(|_| Id::unique(panel));
            let said = Said { given: false, field: held };
            typing.see(Seen { place: (ViewportId::ROOT, panel), pass: 1, field, said, writes: true, gives_up: false });
            typing.drafts.iter().filter(|draft| draft.typed).count()
        };
        assert_eq!(see("search", Some(Held::Nothing)), 0);
        assert_eq!(see("info", Some(Held::For("one.typed".to_owned()))), 1);
        assert_eq!(see("search", None), 1);
    }

    /// A window with a field that is typed in is not closed, and the app not quit, before the field was drawn without the
    /// keys: the text would be lost.
    #[test]
    fn closing_and_quitting_wait_for_a_typed_field() {
        let mut app = App::for_test();
        app.session.execute("file.new", &json!({})).unwrap();
        app.settle();
        let font = app.session.active().unwrap().id;
        let window = app.window_of(font).unwrap();
        assert!(app.turn_to(window));
        app.window.open.push("22.1");
        app.window.viewports.insert("22.1", ViewportId::ROOT);
        app.window.typing.at.push(ViewportId::ROOT);

        app.close_part("22.1");
        assert!(app.window.open.contains(&"22.1"), "closed over the field");
        for _ in 0..=PASSES {
            app.finish_fields();
        }
        assert!(!app.window.open.contains(&"22.1"));

        app.window.typing.at = vec![ViewportId::ROOT];
        app.leave(Then::Quit);
        assert!(!app.gone && app.closing.is_none(), "left over the field");
        for _ in 0..=PASSES {
            app.finish_fields();
        }
        assert!(app.gone || app.closing.is_some());
    }
}
