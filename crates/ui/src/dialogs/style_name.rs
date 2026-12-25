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
        title: "glyphcraftStyleName.title" = "Name of the New Style";
        name: "glyphcraftStyleName.name" = "Name";
        taken: "glyphcraftStyleName.taken" = "The font has a master or a style with this name.";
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
    about: About,
}

/// Whether a new style can be called `name`. Its ends are left out of it.
fn fits(name: &str) -> bool {
    let name = name.trim();
    !name.is_empty() && name.len() <= MAX_NAME_LEN && !name.chars().any(char::is_control)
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
    type Result = Msg;

    fn id(&self) -> DialogId {
        self.id
    }

    fn show(&mut self, ui: &mut Ui, _: &DialogStack) -> Option<DialogResult<Msg>> {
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
                fits(name) && !taken
            },
        );
        match (shown.accepted, shown.closed) {
            (Some(name), _) => Some(self.named(&name).map_or(DialogResult::Cancel, DialogResult::Ok)),
            (None, Some(_)) => Some(DialogResult::Cancel),
            (None, None) => None,
        }
    }
}

/// Opens the question for the command that waits for a name, and posts it with the one it got.
pub fn run(host: &mut DialogHost, app: &mut GlyphCraftApp) {
    if let Some(asked) = app.dialogs.naming.take()
        && host.get_mut::<StyleName>().is_none()
        && let Some((about, doc)) = About::active(&app.session).zip(app.session.active())
    {
        let font = Arc::clone(&doc.font);
        host.open(StyleName { id: dialog_id("glyphcraft.styleName"), name: String::new(), font, open: true, asked, about });
    }
    if let Some(dialog) = host.get_mut::<StyleName>()
        && let Some(doc) = app.session.documents().iter().find(|doc| doc.id == dialog.asked.doc)
    {
        dialog.font = Arc::clone(&doc.font);
    }
    if let Some(DialogResult::Ok(msg)) = host.take::<StyleName>() {
        app.sent.push(msg);
    }
}
