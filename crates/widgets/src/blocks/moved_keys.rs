//! Keys that go from one command to another: the keys, who had them struck through, an arrow and who gets them.

use egui::{FontId, Frame, Label, Margin, RichText, Stroke, Ui};
use glyphcraft_kit::controls::{Face, font_as};
use glyphcraft_kit::{Look, gap, size, tongue};

use super::onward;

pub fn moved_keys<'f, 't>(ui: &mut Ui, keys: &str, from: impl Into<tongue::Label<'f>>, to: impl Into<tongue::Label<'t>>) {
    let (look, from, to) = (Look::of(ui), from.into(), to.into());
    let words = FontId::proportional(size::WORDS);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = gap::m();
        let cap = Frame::new().fill(look.paper).stroke(Stroke::new(1.0, look.split)).corner_radius(size::RADIUS);
        cap.inner_margin(Margin::symmetric(gap::s() as i8, gap::xs() as i8)).show(ui, |ui| {
            ui.add(Label::new(RichText::new(keys).size(size::TITLE).color(look.text)).extend());
        });
        ui.add(Label::new(RichText::new(from.shown()).font(words.clone()).strikethrough().color(look.quiet)).wrap());
        ui.label(RichText::new(onward().shown()).font(words).color(look.quiet));
        let bold = font_as(ui, Face::Bold, size::WORDS);
        ui.add(Label::new(RichText::new(to.shown()).font(bold).color(look.text)).wrap());
    });
}
