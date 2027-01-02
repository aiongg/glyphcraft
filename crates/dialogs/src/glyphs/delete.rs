//! 23.2.6 Delete a glyph in use: the glyphs that are built with it, and what becomes of its shape in them.

use glyphcraft_kit::dialog::QUESTION;
use glyphcraft_kit::{Cx, Label, Part, Room, Ui, json, own};
use glyphcraft_widgets::acting::{other_users, remove, targets};
use glyphcraft_widgets::blocks::{Drawn, GlyphStrip, Sign, grouped};

use super::sign;

#[derive(Default)]
pub struct Delete {
    /// The font and its state the rest was worked out for.
    of: Option<(u64, u64)>,
    /// The glyphs that go.
    names: Vec<String>,
    /// These and the locked ones among those selected, which stay.
    asked: Vec<String>,
    /// Those that stay and lose a part.
    users: Vec<Sign>,
}

impl Delete {
    fn look(&mut self, cx: &Cx<'_>) {
        let of = cx.doc().map(|doc| (doc.id, doc.revision));
        if self.of == of {
            return;
        }
        self.of = of;
        self.asked = targets(cx);
        let Some(font) = cx.font() else { return };
        self.names = self.asked.iter().filter(|name| font.glyph(name).is_some_and(|glyph| !glyph.info.locked)).cloned().collect();
        // Of one glyph the first line has the name.
        let several = self.names.len() > 1;
        let user = |user: glyphcraft_widgets::acting::User<'_>| sign(font, user.glyph, if several { user.of.join(" + ") } else { String::new() });
        self.users = other_users(font, &self.names).into_iter().map(user).collect();
    }
}

impl Part for Delete {
    fn title(&mut self, cx: &Cx<'_>) -> Option<Label<'static>> {
        self.look(cx);
        let users = match self.users.len() {
            1 => "1 glyph uses".to_owned(),
            count => format!("{} glyphs use", grouped(count as u64)),
        };
        Some(match &*self.names {
            [name] => own(format!("{users} {name}")),
            names => glyphcraft_kit::fill!("{users} these {names} glyphs", users, names = grouped(names.len() as u64)),
        })
    }

    fn room(&self) -> Room {
        Room::Wide(QUESTION)
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        self.look(cx);
        GlyphStrip::new(&self.users).show_large(ui, Drawn::of(cx));
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        let components = match button {
            "Remove" => "remove",
            "Decompose" => "decompose",
            _ => return true,
        };
        self.look(cx);
        if !self.names.is_empty() {
            let params = json!({ "glyphs": self.asked, "components": components, "metricsKeys": "dissolve" });
            remove(cx, params);
        }
        true
    }
}
