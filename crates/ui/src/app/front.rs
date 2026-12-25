//! Whose font a posted message is for.
//!
//! What the window posts is for the font it shows then, and it runs in that one, whichever font a message before it, a
//! script or a question brings to the front meanwhile. Views do not say it: [`claim`] notes the font of all that was
//! posted, before a drain runs it and whenever another font comes to the front ([`crate::shell::tabs::follow_document`]).
//!
//! | The message ([`Reach`]) | with another font in front | with its font closed |
//! |---|---|---|
//! | acts on a font, as any command unless it is known not to | runs in its font, then the other one is in front again | does not run, and the status line says so |
//! | is of the window, its settings or the list of open fonts | runs | runs |
//! | is a step on the canvas or in a cell, which ended with the change of fonts | is dropped | is dropped |

use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;

use super::about::About;
use super::{GlyphCraftApp, Msg, Preview, ViewMsg, close};
use crate::places::follow::Answer;

/// A message and the font it was posted for; `None` while no font was open, and for what names its font itself.
#[derive(Clone, Debug)]
pub struct Posted {
    about: Option<Arc<About>>,
    pub msg: Msg,
}

impl Posted {
    /// A message for no font in particular.
    pub(super) fn free(msg: Msg) -> Posted {
        Posted { about: None, msg }
    }
}

/// What a message acts on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reach {
    Window,
    Font,
    /// What is drawn or typed at this moment.
    Moment,
}

/// The commands that act on no font in front: they set up the window or the app, or name what they act on.
const FREE: &[&str] = &[
    "document.activate",
    "document.showNext",
    "document.showPrevious",
    "file.new",
    "file.newFromGlyphSets",
    "file.newProject",
    "file.open",
    "file.openRecent",
    "file.openRecovered",
    "places.arrange",
    "places.go",
    "places.proofTemplate",
    "plugin.installFromFile",
    "plugin.setEnabled",
];
/// The same, by the beginning of their ids.
const FREE_AREAS: &[&str] = &["app.", "files.", "pluginManager.", "project.", "settings.", "sharing.", "window."];

pub(crate) fn reach(msg: &Msg) -> Reach {
    match msg {
        Msg::Run(command) | Msg::Shell(command) => command_reach(command),
        Msg::Ask(question) => command_reach(&question.command),
        Msg::Change(Preview::Begin(_)) => Reach::Font,
        // Of a change that ended when another font came to the front.
        Msg::Change(_) | Msg::Preview(_) | Msg::Tool(_) => Reach::Moment,
        Msg::For(..) | Msg::Show(_) => Reach::Window,
        Msg::View(view) => match view {
            ViewMsg::SelectForNext(_) | ViewMsg::SelectGlyph(_) => Reach::Font,
            ViewMsg::SelectTool(_)
            | ViewMsg::Agents(_)
            | ViewMsg::ToolsLastUsed(_)
            | ViewMsg::TogglePanel(_)
            | ViewMsg::LayerMenu(None)
            | ViewMsg::TextPreviewArea(_)
            | ViewMsg::SidebarMenu(_)
            | ViewMsg::FeatureFilter(_)
            | ViewMsg::FeatureNotesHeight(_)
            | ViewMsg::FeatureFind(_)
            | ViewMsg::FeatureExpanded(_)
            | ViewMsg::FeaturePreview(None)
            | ViewMsg::FontViewSearchFocused
            // A typed code names its font.
            | ViewMsg::FeatureDraft(_)
            | ViewMsg::FeatureLeft(_)
            | ViewMsg::FeaturePut(_)
            | ViewMsg::FeatureDiscard(_) => Reach::Window,
            ViewMsg::LayerMenu(Some(_))
            | ViewMsg::FeatureCompletion(_)
            | ViewMsg::FeaturePreview(Some(_))
            | ViewMsg::FeatureCaretPlaced
            | ViewMsg::FeatureJumped
            | ViewMsg::UncheckedCells(_)
            | ViewMsg::FontViewRevealed
            | ViewMsg::FontViewCell(_)
            | ViewMsg::FontViewEditCell(_)
            | ViewMsg::FontViewNextCell { .. }
            | ViewMsg::Bitmap(_) => Reach::Moment,
        },
    }
}

/// The commands `window.…` that set up the window, whatever their parameters are. Any other one with parameters may name
/// something in a font, or mean what the window showed of it.
const SET_UP: &[&str] = &[
    "window.closePrompt",
    "window.fileQuestion",
    "window.macroPanel",
    "window.newWindow",
    "window.palette",
    "window.pluginManager",
    "window.previewPanel",
    "window.resetLayout",
    "window.startWindow",
    "window.togglePanel",
];
/// The parameters of `places.go` that name nothing in a font.
const WHERE: &[&str] = &["place", "second"];

/// Whether a command of the window or its places is for the font it was posted for.
fn names_of_font(command: &CommandRef) -> bool {
    let id = command.id.as_str();
    let Some(params) = command.params.as_object() else { return false };
    if id == "places.go" {
        return params.keys().any(|key| !WHERE.contains(&key.as_str()));
    }
    id.starts_with("window.") && !id.starts_with("window.project.") && !SET_UP.contains(&id) && !params.is_empty()
}

fn command_reach(command: &CommandRef) -> Reach {
    let id = command.id.as_str();
    if names_of_font(command) {
        return Reach::Font;
    }
    // A dialog that stays with its font is for the one it is asked for in.
    let free = FREE.contains(&id) || FREE_AREAS.iter().any(|area| id.starts_with(area)) || crate::shell::switches::is_engines(id);
    if free && !crate::dialogs::fonts::keeps(id) { Reach::Window } else { Reach::Font }
}

/// The messages that wait, in the order they run.
pub(crate) fn waiting(app: &GlyphCraftApp) -> impl Iterator<Item = &Msg> {
    app.posted.iter().map(|posted| &posted.msg).chain(&app.sent).chain(app.control.given()).chain(&app.control.pressed)
}

/// Whether no message waits.
pub(crate) fn is_idle(app: &GlyphCraftApp) -> bool {
    app.posted.is_empty() && app.sent.is_empty()
}

/// Notes that what was posted until now is for the font in front, which the views read.
pub(crate) fn claim(app: &mut GlyphCraftApp) {
    show_now(app);
    let about = app.shown.clone();
    note(app, about);
}

/// Another font came to the front in the place of `was`: what was posted until now is for that one, also when it was
/// closed.
pub(crate) fn changed(app: &mut GlyphCraftApp, was: Option<u64>) {
    let open = app.session.documents().iter().find(|doc| Some(doc.id) == was);
    let about = match open {
        Some(doc) => Some(Arc::new(About::Font { id: doc.id, title: doc.title.clone() })),
        None => app.shown.clone().filter(|about| about.font() == was),
    };
    note(app, about);
    show_now(app);
}

fn note(app: &mut GlyphCraftApp, about: Option<Arc<About>>) {
    let sent = std::mem::take(&mut app.sent);
    app.posted.extend(sent.into_iter().map(|msg| Posted { about: about.clone(), msg }));
}

/// Keeps the font in front, whose title is asked for once it is closed.
fn show_now(app: &mut GlyphCraftApp) {
    let about = About::active(&app.session);
    if app.shown.as_deref() != about.as_ref() {
        app.shown = about.map(Arc::new);
    }
}

/// The font that is in front only for the messages of another font.
#[derive(Default)]
pub(crate) struct Loan {
    /// The one lent, and the one that comes back.
    of: Option<(u64, u64)>,
}

impl Loan {
    /// Applies `posted` to its font.
    pub(crate) fn apply(&mut self, app: &mut GlyphCraftApp, posted: Posted) -> Result<(), String> {
        let Posted { about, msg } = posted;
        let reach = reach(&msg);
        let front = app.session.active().map(|doc| doc.id);
        let own = about.as_ref().and_then(|about| about.font());
        if own.is_none() || reach == Reach::Window {
            let back = self.give_back(app);
            return app.apply_msg(msg).and(back);
        }
        // What is of the moment is for the font in front without a loan, except a step of a change that began in the loan.
        let no_change = app.session.interaction().is_none();
        if own != front || (reach == Reach::Moment && no_change) {
            self.give_back(app)?;
            let front = app.session.active().map(|doc| doc.id);
            if own != front && reach == Reach::Moment {
                return Ok(());
            }
            if let Some(about) = about.filter(|_| own != front) {
                if let Err(error) = about.show(app) {
                    // The place that asked waits for a reply.
                    if let (Msg::Ask(question), Some(places)) = (msg, &mut app.places) {
                        places.answers.push(Answer { question, out: Err(error.clone()), ran: None });
                    }
                    return Err(error);
                }
                self.of = own.zip(front);
            }
        }
        app.apply_msg(msg)
    }

    /// Puts the font in front that was there before, unless a message brought another one.
    pub(crate) fn give_back(&mut self, app: &mut GlyphCraftApp) -> Result<(), String> {
        let Some((lent, front)) = self.of.take() else { return Ok(()) };
        // A dialog that a command opened behind itself is for the font it ran in.
        crate::dialogs::fonts::note_opened(app);
        let open = |id: u64| app.session.documents().iter().any(|doc| doc.id == id);
        let still = app.session.active().is_none_or(|doc| doc.id == lent) || !open(lent);
        if still && open(front) { close::activate(app, front) } else { Ok(()) }
    }
}

#[cfg(test)]
#[path = "front_tests.rs"]
mod tests;
