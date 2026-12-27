//! 23.2.6 Delete a glyph in use: the glyphs that are built with it, and what becomes of its shape in them.

use egui::{Align2, FontId, Label, RichText, Sense, vec2};
use glyphcraft_kit::controls::words_in;
use glyphcraft_kit::cx::plain;
use glyphcraft_kit::{Cx, Look, Part, Ui, gap, json, size};
use glyphcraft_widgets::acting::{other_users, targets};
use glyphcraft_widgets::form;

use super::picture;

/// The height of one glyph of the list.
const ROW: f32 = 30.0;

#[derive(Default)]
pub struct Delete {
    /// The font and its state the rest was worked out for.
    of: Option<(u64, u64)>,
    /// The glyphs that go.
    names: Vec<String>,
    users: Vec<User>,
}

/// A glyph that stays and loses a part.
struct User {
    name: String,
    character: Option<char>,
    /// Which of the glyphs that go it is built with.
    parts: String,
}

impl Delete {
    fn look(&mut self, cx: &Cx<'_>) {
        let of = cx.doc().map(|doc| (doc.id, doc.revision));
        if self.of == of {
            return;
        }
        self.of = of;
        self.names = targets(cx);
        let Some(font) = cx.font() else { return };
        let user = |user: glyphcraft_widgets::acting::User<'_>| User {
            character: font.glyph(user.glyph).and_then(|glyph| glyph.unicodes.first().copied()).and_then(char::from_u32),
            name: user.glyph.to_owned(),
            parts: user.of.join(" + "),
        };
        self.users = other_users(font, &self.names).into_iter().map(user).collect();
    }
}

impl Part for Delete {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        self.look(cx);
        let look = Look::of(ui);
        let used = match self.users.len() {
            1 => "1 other glyph".to_owned(),
            count => format!("{count} other glyphs"),
        };
        let head = match &*self.names {
            [name] => format!("{name} is used in {used}:"),
            names => format!("These {} glyphs are used in {used}:", names.len()),
        };
        ui.add(Label::new(RichText::new(head).color(look.text)).wrap());
        ui.add_space(gap::S);
        let drawn = cx.doc().zip(cx.master());
        let (list, height) = form::listing(ui, ROW, self.users.len());
        list.show_rows(ui, height, self.users.len(), |ui, shown| {
            for user in self.users.get(shown).unwrap_or_default() {
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
                let (place, rest) = rect.split_left_right_at_x(rect.left() + ROW);
                if let Some((doc, master)) = drawn {
                    picture(ui, place, cx.letters, doc, &user.name, master, user.character);
                }
                let (name, parts) = rest.split_left_right_at_x(rest.center().x);
                words_in(ui, name.shrink2(vec2(gap::S, 0.0)), &user.name, FontId::proportional(size::WORDS), look.text, Align2::LEFT_CENTER);
                // Of one glyph the first line has the name.
                if self.names.len() > 1 {
                    words_in(ui, parts, &user.parts, FontId::proportional(size::SMALL), look.quiet, Align2::LEFT_CENTER);
                }
            }
        });
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        let components = match button {
            "Remove" => "remove",
            "Decompose" => "decompose",
            _ => return true,
        };
        self.look(cx);
        if !self.names.is_empty() {
            let params = json!({ "glyphs": self.names, "components": components, "metricsKeys": "dissolve" });
            cx.work(move |session, _, _| session.execute("glyph.removeGlyph", &params).err().map(|e| plain(&e)));
        }
        true
    }
}
