//! The Info box of a selected placed image (`infoBox.image`), in place of the selection part while the edited side's
//! image is selected (`canvas::images`).
//!
//! | Control | Runs |
//! |---|---|
//! | X, Y: the image's position (its bottom-left corner before rotation) | `image.setTransform` with `x` or `y` |
//! | W, H: the whole image's size in font units | `image.setTransform` with `width` or `height`, with both while the lock between them is closed |
//! | the lock between W and H, closed at first | `infoBox.setSizeLock` with `image` |
//! | rotation in degrees, counter-clockwise | `image.setTransform` with `rotation` |
//! | the arrow | `image.revealFile`: the file in the system's file manager |
//! | the lock | `image.lock`; a locked image cannot be selected, so the box closes |
//!
//! The values are what `image.getInfo` reports (`app::models::image_box`). W and H need the file's pixel size and are left out
//! without it; a sheared image shows X and Y only. Under the fields, why the file cannot be drawn, when it cannot.

use craft::theme::variant::Tone;
use craft::ui::buttons::Button;
use craft::ui::buttons::toggle_button::ToggleButton;
use craft::ui::contract::{Bind, Props as _, Show as _, ShowContainer as _};
use craft::ui::display::Text;
use craft::ui::layout_components::{Row, Stack};
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use craft::ui::sections::Section;
use egui::Ui;
use serde_json::json;

use super::widgets;
use crate::app::Msg;
pub use crate::app::models::image_box::ImageBox;
use crate::app::plain_text;
use crate::app::tongue::Tongue;
use crate::icons;

craft::ui::words! {
    /// The words of the image Info box.
    pub struct ImageBoxWords {
        title: "glyphcraftInfoBoxImage.title" = "Image";
        x: "glyphcraftInfoBoxImage.x" = "X";
        y: "glyphcraftInfoBoxImage.y" = "Y";
        width: "glyphcraftInfoBoxImage.width" = "W";
        height: "glyphcraftInfoBoxImage.height" = "H";
        /// The lock between W and H.
        together: "glyphcraftInfoBoxImage.together" = "Keep W and H in proportion";
        /// The rotation field, counter-clockwise in degrees.
        rotation: "glyphcraftInfoBoxImage.rotation" = "⟲";
        /// The button that shows the image's file in the file manager.
        reveal: "glyphcraftInfoBoxImage.reveal" = "→";
        reveal_tip: "glyphcraftInfoBoxImage.revealTip" = "Reveal Image File";
        lock: "glyphcraftInfoBoxImage.lock" = "Lock Image";
    }
}

/// The box of `b`; what the person changed goes to `sent`.
pub fn view(ui: &mut Ui, b: &ImageBox, sent: &mut Vec<Msg>) {
    let words = Env::of(ui).words::<ImageBoxWords>();
    Section::new(words.title.clone()).show(ui, |ui, _| {
        Stack::new().show(ui, |ui, _| {
            Row::new().show(ui, |ui, _| {
                for (label, key, value) in [(&words.x, "x", b.x), (&words.y, "y", b.y)] {
                    if let Some(v) = widgets::number(ui, label.clone(), value) {
                        sent.push(Msg::run("image.setTransform", b.targets(json!({ key: v }))));
                    }
                }
            });
            // Without the file's pixel size the image has no displayed size to edit.
            if b.width.is_some() || b.height.is_some() {
                Row::new().show(ui, |ui, _| {
                    if let Some(v) = widgets::number(ui, words.width.clone(), b.width) {
                        sent.push(Msg::run("image.setTransform", b.targets(b.sized("width", v))));
                    }
                    let lock = ToggleButton::new(words.together.clone(), Bind::given(b.size_locked))
                        .icon(icons::id(if b.size_locked { "lock" } else { "lock-open" }))
                        .icon_only()
                        .tooltip(words.together.clone())
                        .show(ui);
                    if lock.events.committed().is_some() {
                        let params = json!({ "locked": !b.size_locked, "image": true });
                        sent.push(Msg::Shell(CommandRef::with_params("infoBox.setSizeLock", params)));
                    }
                    if let Some(v) = widgets::number(ui, words.height.clone(), b.height) {
                        sent.push(Msg::run("image.setTransform", b.targets(b.sized("height", v))));
                    }
                });
            }
            Row::new().show(ui, |ui, _| {
                if b.rotation.is_some()
                    && let Some(v) = widgets::number(ui, words.rotation.clone(), b.rotation)
                {
                    sent.push(Msg::run("image.setTransform", b.targets(json!({ "rotation": v }))));
                }
                if Button::new(words.reveal.clone()).tooltip(words.reveal_tip.clone()).show(ui).clicked() {
                    sent.push(Msg::Shell(CommandRef::with_params("image.revealFile", b.targets(json!({})))));
                }
                if Button::new(words.lock.clone()).tooltip(words.lock.clone()).show(ui).clicked() {
                    sent.push(Msg::run("image.lock", b.targets(json!({}))));
                }
            });
            if let Some(problem) = &b.problem {
                Text::new(plain_text::refusal(&Tongue::of(ui), problem, None)).tone(Tone::Warn).show(ui);
            }
        });
    });
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use craft::ui::testing::Fixture;
    use egui::{Key, Modifiers};

    use serde_json::Value;

    use super::*;

    fn fixture(b: ImageBox) -> (Fixture, Rc<RefCell<Vec<Msg>>>) {
        let posted = Rc::new(RefCell::new(Vec::new()));
        let seen = Rc::clone(&posted);
        let mut fixture = Fixture::new(move |ui| {
            let mut sent = Vec::new();
            view(ui, &b, &mut sent);
            seen.borrow_mut().extend(sent);
        });
        fixture.settle();
        (fixture, posted)
    }

    #[test]
    fn typed_values_set_the_transform_and_the_buttons_reveal_and_lock() {
        let b = ImageBox {
            glyph: "A".into(),
            layer: "m01".into(),
            side: Some("background".into()),
            x: Some(10.0),
            y: Some(0.0),
            width: Some(100.0),
            height: Some(50.0),
            size_locked: true,
            rotation: Some(0.0),
            problem: None,
        };
        let (mut f, posted) = fixture(b);
        let width = f.by_label("W").expect("the W field");
        f.click(&width).key(Key::A, Modifiers::COMMAND).type_text("200").key(Key::Enter, Modifiers::NONE).settle();
        let reveal = f.by_label("→").expect("the reveal button");
        f.click(&reveal).settle();
        let lock = f.by_label("Lock Image").expect("the lock button");
        f.click(&lock).settle();
        let target = json!({"glyph": "A", "layer": "m01", "side": "background"});
        let with = |extra: Value| {
            let mut t = target.clone();
            t.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            t
        };
        assert_eq!(
            *posted.borrow(),
            vec![
                Msg::run("image.setTransform", with(json!({"width": 200.0, "height": 100.0}))),
                Msg::Shell(CommandRef::with_params("image.revealFile", target.clone())),
                Msg::run("image.lock", target.clone()),
            ]
        );

        // Open, the lock leaves the other side alone, and a press closes it.
        let open = ImageBox { size_locked: false, width: Some(100.0), height: Some(50.0), ..ImageBox::default() };
        assert_eq!(open.sized("height", 100.0), json!({"height": 100.0}));
        let (mut f, posted) = fixture(open);
        let lock = f.by_label("Keep W and H in proportion").expect("the lock between W and H");
        f.click(&lock).settle();
        assert_eq!(*posted.borrow(), vec![Msg::Shell(CommandRef::with_params("infoBox.setSizeLock", json!({"locked": true, "image": true})))]);

        let (f, _) = fixture(ImageBox { width: None, height: None, problem: Some("the file cannot be found".into()), ..ImageBox::default() });
        assert!(f.by_label("W").is_none(), "no size without the file's pixel size");
        assert!(f.by_label("the file cannot be found").is_some());
    }
}
