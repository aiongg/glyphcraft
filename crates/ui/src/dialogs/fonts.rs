//! Whose font a dialog works on.
//!
//! Every row of [`ROWS`](super::ROWS) says it ([`Whose`]), so a new dialog cannot leave it open. Most dialogs are asked
//! for by a command and stay with the font that was in front then ([`Whose::Kept`]), whichever font comes to the front
//! while they are open:
//! - their module runs with that font lent to the session ([`with`]): it reads its own font, and the tabs and the tools
//!   of the font in front stay as they are;
//! - what they post goes as [`Msg::For`]: the person acts in the dialog, so its font comes to the front;
//! - when their font is closed they close with it;
//! - asked for again with another font in front, the old dialog closes, with what was typed into it, before the new one opens.
//!
//! A module that carries something out itself instead of posting it calls [`act`] first.

use std::collections::BTreeMap;

use craft::ui::dialog::{DialogHost, StackDialog};
use craft::ui::runtime::commands::CommandRef;
use serde_json::Value;

use super::{Module, ROWS};
use crate::app::about::About;
use crate::app::{GlyphCraftApp, Msg};

/// One dialog module.
pub struct Row {
    pub name: &'static str,
    pub run: Module,
    pub whose: Whose,
}

/// Whose font a dialog works on.
pub enum Whose {
    /// No font: the window, its settings, or a file that is no open font.
    Window,
    /// It names its fonts in what it keeps and in what it posts.
    Own,
    /// The font in front, whichever that is: it shows that one's state anew when another comes.
    Front,
    /// An interaction of its font runs for as long as it is open, and the engine lets no other font come to the front then.
    Held,
    /// The font that was in front when it was asked for.
    Kept(Kept),
}

/// A dialog that stays with its font.
pub struct Kept {
    /// The shell commands that open the dialog or work in it.
    pub commands: &'static [&'static str],
    /// The app's state asks for the dialog, or says that it is open.
    pub open: fn(&GlyphCraftApp) -> bool,
    /// Has the state say "closed". Runs only while [`Kept::open`].
    pub put_away: fn(&mut GlyphCraftApp) -> Undo,
    pub dialog: Shown,
}

/// Takes back what [`Kept::put_away`] did.
pub type Undo = Box<dyn FnOnce(&mut GlyphCraftApp)>;

/// The dialog type of a row on the host.
pub struct Shown {
    is_open: fn(&DialogHost) -> bool,
    close: fn(&mut DialogHost),
    /// Drops an answer that waits.
    forget: fn(&mut DialogHost),
}

impl Shown {
    pub const fn of<D: StackDialog>() -> Shown {
        Shown { is_open: is_open::<D>, close: close::<D>, forget: forget::<D> }
    }
}

fn is_open<D: StackDialog>(host: &DialogHost) -> bool {
    host.is_open::<D>()
}

fn close<D: StackDialog>(host: &mut DialogHost) {
    if let Some(id) = host.get::<D>().map(StackDialog::id) {
        host.close_by_id(id);
    }
}

fn forget<D: StackDialog>(host: &mut DialogHost) {
    while host.take::<D>().is_some() {}
}

/// The fonts of the open dialogs, by the name of their row.
#[derive(Default)]
pub struct Fonts {
    of: BTreeMap<&'static str, Asked>,
    /// The font in front, while another one is lent to a module.
    front: Option<u64>,
}

/// What is known of a dialog that stays with its font.
struct Asked {
    /// The font it was asked for last.
    about: About,
    /// The font the dialog on the host was opened for; `None` while none is.
    shown: Option<u64>,
}

impl Fonts {
    /// The dialog `name` works on no font any more.
    pub(super) fn forget(&mut self, name: &str) {
        self.of.remove(name);
    }

    /// The font the dialog `name` is open for.
    pub(crate) fn about(&self, name: &str) -> Option<&About> {
        self.of.get(name).map(|asked| &asked.about)
    }

    fn ask(&mut self, name: &'static str, about: About) {
        let shown = self.of.get(name).and_then(|asked| asked.shown);
        self.of.insert(name, Asked { about, shown });
    }
}

/// The rows that stay with their font and that the command `id` opens or works in.
fn kept_by(id: &str) -> impl Iterator<Item = (&'static Row, &'static Kept)> {
    ROWS.iter().filter_map(move |row| match &row.whose {
        Whose::Kept(kept) if kept.commands.contains(&id) => Some((row, kept)),
        _ => None,
    })
}

/// Whether the command `id` opens a dialog that stays with its font, or works in one.
pub(crate) fn keeps(id: &str) -> bool {
    kept_by(id).next().is_some()
}

/// Runs the shell command `id` through `run`. A dialog it works in that is open for another font is as good as closed
/// for it, unless it fails; afterwards the dialog is the font's in front.
pub(crate) fn around(app: &mut GlyphCraftApp, id: &str, run: impl FnOnce(&mut GlyphCraftApp) -> Result<(), String>) -> Result<(), String> {
    let front = app.session.active().map(|doc| doc.id);
    let others = kept_by(id).filter(|(row, kept)| (kept.open)(app) && app.dialog_fonts.about(row.name).is_some_and(|about| about.font() != front));
    let others: Vec<&Kept> = others.map(|(_, kept)| kept).collect();
    let undo: Vec<Undo> = others.into_iter().map(|kept| (kept.put_away)(app)).collect();
    let out = run(app);
    if out.is_ok() {
        asked(app, id);
    } else {
        undo.into_iter().for_each(|undo| undo(app));
    }
    out
}

/// The command `id` ran, or something else did what it does: the dialogs it opened are for the font in front.
pub(crate) fn asked(app: &mut GlyphCraftApp, id: &str) {
    let Some(about) = About::active(&app.session) else { return };
    for (row, kept) in kept_by(id) {
        if (kept.open)(app) {
            app.dialog_fonts.ask(row.name, about.clone());
        }
    }
}

/// The dialogs that opened by no command of their row are for the font in front.
pub(crate) fn note_opened(app: &mut GlyphCraftApp) {
    for row in ROWS {
        if let Whose::Kept(kept) = &row.whose {
            note(app, row.name, kept);
        }
    }
}

fn note(app: &mut GlyphCraftApp, name: &'static str, kept: &Kept) {
    if app.dialog_fonts.about(name).is_none()
        && (kept.open)(app)
        && let Some(about) = About::active(&app.session)
    {
        app.dialog_fonts.ask(name, about);
    }
}

/// Runs `f` with the font of the dialog `name` as the session's active one; the font in front stays there. Fails when the
/// dialog's font was closed.
pub(crate) fn with<R>(app: &mut GlyphCraftApp, name: &str, f: impl FnOnce(&mut GlyphCraftApp) -> R) -> Result<R, String> {
    let Some(about) = app.dialog_fonts.about(name).cloned() else { return Ok(f(app)) };
    if !about.is_open(&app.session) {
        return Err(about.closed());
    }
    let front = app.session.active().map(|doc| doc.id);
    if about.font() == front || app.dialog_fonts.front.is_some() {
        return Ok(f(app));
    }
    if let Some(font) = about.font() {
        app.dialog_fonts.front = app.session.lend(font);
    }
    let out = f(app);
    // `act` may have brought it to the front for good.
    if let Some(front) = app.dialog_fonts.front.take() {
        app.session.lend(front);
    }
    Ok(out)
}

/// The person acts in the dialog whose module runs: its font comes to the front, for good, before the module carries
/// that out.
pub(crate) fn act(app: &mut GlyphCraftApp) -> Result<(), String> {
    let Some(front) = app.dialog_fonts.front.take() else { return Ok(()) };
    let about = About::active(&app.session);
    app.session.lend(front);
    about.map_or(Ok(()), |about| about.show(app))?;
    // The module goes on in this pass, and may read the models of the window.
    app.project();
    Ok(())
}

/// Runs the module of `row` for this pass.
pub(super) fn run(host: &mut DialogHost, app: &mut GlyphCraftApp, row: &'static Row) {
    let Whose::Kept(kept) = &row.whose else { return (row.run)(host, app) };
    note(app, row.name, kept);
    let Some(Asked { about, shown }) = app.dialog_fonts.of.get(row.name) else { return (row.run)(host, app) };
    let (about, shown) = (about.clone(), *shown);
    let closed = !about.is_open(&app.session);
    if closed && (kept.open)(app) {
        let _ = (kept.put_away)(app);
    }
    if closed || shown.is_some_and(|shown| Some(shown) != about.font()) {
        if (kept.dialog.is_open)(host) {
            // It is gone once the host ran; the module runs again after that.
            return (kept.dialog.close)(host);
        }
        (kept.dialog.forget)(host);
        if closed {
            app.dialog_fonts.forget(row.name);
            return (row.run)(host, app);
        }
    }
    let posted = app.sent.len();
    if let Err(closed) = with(app, row.name, |app| (row.run)(host, app)) {
        app.status = closed;
        return;
    }
    if app.session.active().map(|doc| doc.id) != about.font() {
        let own = app.sent.split_off(posted.min(app.sent.len()));
        app.sent.extend(own.into_iter().map(|msg| addressed(kept, &about, msg)));
    }
    let open = (kept.dialog.is_open)(host);
    if open || (kept.open)(app) {
        if let Some(asked) = app.dialog_fonts.of.get_mut(row.name) {
            asked.shown = about.font().filter(|_| open);
        }
    } else {
        app.dialog_fonts.forget(row.name);
    }
}

/// `msg` as a dialog of the font `about` posts it with another font in front. To close itself it needs no font in front.
fn addressed(kept: &Kept, about: &About, msg: Msg) -> Msg {
    match msg {
        Msg::For(..) | Msg::Show(_) | Msg::View(_) => msg,
        Msg::Shell(command) if closes(kept, &command) => Msg::Shell(command),
        msg => Msg::For(about.clone(), Box::new(msg)),
    }
}

fn closes(kept: &Kept, command: &CommandRef) -> bool {
    let is = |key: &str, value: bool| command.params.get(key).and_then(Value::as_bool) == Some(value);
    kept.commands.contains(&command.id.as_str()) && (is("open", false) || is("close", true))
}
