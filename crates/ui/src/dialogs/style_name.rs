//! The name of a new style whose usual name the font has already (`places/weights/names.rs`): the field is empty and has the
//! keyboard, and OK waits for a name that no other style has. The command that adds the style runs with it. Cancel adds
//! nothing.

use std::sync::Arc;

use craft::theme::variant::Tone;
use craft::ui::contract::{Bind, Show as _};
use craft::ui::dialog::{DialogHost, DialogId, DialogResult, DialogStack, StackDialog, dialog_id};
use craft::ui::display::Text;
use craft::ui::patterns::form_dialogs::FormDialog;
use craft::ui::runtime::env::Env;
use craft::ui::text::TextField;
use egui::Ui;
use glyphcraft_engine::model::{Font, MAX_NAME_LEN};

use super::windows;
use crate::app::about::About;
use crate::app::{GlyphCraftApp, Msg};
use crate::places::Question;
use crate::places::weights::names;

craft::ui::words! {
    /// The words of the question for the name of a style.
    pub struct StyleNameWords {
        title: "glyphcraftStyleName.title" = "Name of the New Instance";
        name: "glyphcraftStyleName.name" = "Name";
        taken: "glyphcraftStyleName.taken" = "The font has a master or an instance with this name.";
        changed: "glyphcraftStyleName.changed" = "The font changed meanwhile: no instance was added.";
    }
}

/// The question, with the command that waits for the name.
pub struct StyleName {
    id: DialogId,
    name: String,
    /// The font it goes to, as it is now.
    font: Arc<Font>,
    open: bool,
    asked: Question,
    /// The font the command was made for: it names styles by their places.
    made_for: Arc<Font>,
    about: About,
}

impl StyleName {
    /// What runs once it is called `name`.
    fn named(&self, name: &str) -> Option<Msg> {
        let open = names::open_in(&self.asked.command)?;
        let command = names::filled(&self.asked.command, open, name.trim());
        Some(Msg::For(self.about.clone(), Box::new(Msg::Ask(Question { command, ..self.asked.clone() }))))
    }
}

impl StackDialog for StyleName {
    /// What to run, or nothing once the font is another one than it was made for.
    type Result = Option<Msg>;

    fn id(&self) -> DialogId {
        self.id
    }

    fn show(&mut self, ui: &mut Ui, _: &DialogStack) -> Option<DialogResult<Option<Msg>>> {
        let words = Env::of(ui).words::<StyleNameWords>();
        let StyleName { name, font, open, .. } = self;
        let shown = FormDialog::new(words.title.clone(), Bind::bound(name)).shaped(windows::form(ui, "styleName")).opened(Bind::bound(open)).show(
            ui,
            |ui, _, name| {
                TextField::new(words.name.clone(), Bind::bound(name)).limit(MAX_NAME_LEN).show(ui);
                let taken = names::taken(font, name.trim());
                if taken {
                    Text::new(words.taken.clone()).tone(Tone::Bad).show(ui);
                }
                names::fits(name) && !taken
            },
        );
        match (shown.accepted, shown.closed) {
            (Some(name), _) => Some(DialogResult::Ok(self.named(&name).filter(|_| Arc::ptr_eq(&self.font, &self.made_for)))),
            (None, Some(_)) => Some(DialogResult::Cancel),
            (None, None) => None,
        }
    }
}

/// Opens the question for the command that waits for a name, and posts it with the one it got.
pub fn run(host: &mut DialogHost, app: &mut GlyphCraftApp) {
    if let Some(asked) = app.dialogs.naming.take()
        && host.get_mut::<StyleName>().is_none()
        && let Some(doc) = app.session.documents().iter().find(|doc| doc.id == asked.doc)
    {
        let about = About::Font { id: doc.id, title: doc.title.clone() };
        let font = Arc::clone(&doc.font);
        let made_for = Arc::clone(&font);
        host.open(StyleName { id: dialog_id("glyphcraft.styleName"), name: String::new(), font, open: true, asked, made_for, about });
    }
    if let Some(dialog) = host.get_mut::<StyleName>()
        && let Some(doc) = app.session.documents().iter().find(|doc| doc.id == dialog.asked.doc)
    {
        dialog.font = Arc::clone(&doc.font);
    }
    match host.take::<StyleName>() {
        Some(DialogResult::Ok(Some(msg))) => app.sent.push(msg),
        Some(DialogResult::Ok(None)) => app.status = app.tongue.words::<StyleNameWords>().changed.as_str().to_string(),
        _ => {}
    }
}
