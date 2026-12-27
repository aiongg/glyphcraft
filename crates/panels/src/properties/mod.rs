//! 20.2 Properties: what belongs to the thing one has selected and doesn't stand in the control bar. Only the section that
//! applies is shown.

mod component;
mod glyph;
mod line;
mod path;

use egui::{Align2, FontId, Rect, ScrollArea, Sense, pos2, vec2};
use glyphcraft_kit::controls::{pick, section, words, words_in};
use glyphcraft_kit::engine::model::{Layer, Shape};
use glyphcraft_kit::{Cx, Look, Part, Tool, Ui, gap, list, size};
use glyphcraft_widgets::fields::SEVERAL;

use crate::picture;

/// The glyph, the line of text, a path and a component, by their numbers.
const GLYPH: &str = "20.2.1";
const LINE: &str = "20.2.2";
const PATH: &str = "20.2.3";
const COMPONENT: &str = "20.2.4";
/// The room of a code at the right of the letter's name.
const CODE: f32 = 56.0;

#[derive(Default)]
pub struct Properties {
    glyph: glyph::Glyphs,
    component: component::Components,
}

/// What Properties is about.
enum About<'a> {
    Glyph,
    Line,
    Path(path::Chosen<'a>),
    Component(component::Chosen<'a>),
}

impl Part for Properties {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        if cx.doc().is_none() {
            return;
        }
        let about = applies(cx);
        let number = match about {
            About::Glyph => GLYPH,
            About::Line => LINE,
            About::Path(_) => PATH,
            About::Component(_) => COMPONENT,
        };
        let Some(entry) = list::entry(number) else { return };
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            // The scroll bar lies over the right edge.
            ui.set_max_width((ui.available_width() - gap::S - gap::XS).max(size::CONTROL));
            head(ui, cx);
            section(ui, &entry.name, |ui| {
                ui.spacing_mut().item_spacing.y = gap::S;
                match &about {
                    About::Glyph => self.glyph.show(ui, cx),
                    About::Line => line::show(ui, cx),
                    About::Path(chosen) => path::show(ui, cx, chosen),
                    About::Component(chosen) => self.component.show(ui, cx, chosen),
                }
            });
        });
    }
}

/// The letter one works in, at the top: its picture, its name and its code.
fn head(ui: &mut Ui, cx: &Cx<'_>) {
    let Some(doc) = cx.doc() else { return };
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), picture::ROW + gap::S), Sense::hover());
    let inner = rect.shrink2(vec2(gap::S, gap::XS));
    let look = Look::of(ui);
    let glyph = cx.letter().and_then(|name| doc.font.glyph(name));
    let Some((glyph, master)) = glyph.zip(cx.master()) else {
        let many = if cx.tab().is_none() { cx.stand.picked.len() } else { 0 };
        if many > 1 {
            words(ui, inner, &format!("{many} glyphs"), look.text);
        }
        return;
    };
    let square = picture::frame(ui, inner);
    cx.letters.paint_in(ui.painter(), doc, &glyph.name, master, square, look.ink);
    let text = Rect::from_min_max(pos2(square.right() + gap::S, inner.top()), inner.max);
    let code = glyph.unicodes.first().map(|code| format!("U+{code:04X}")).unwrap_or_default();
    words(ui, text.with_max_x(text.right() - CODE), &glyph.name, look.text);
    words_in(ui, text, &code, FontId::proportional(size::SMALL), look.quiet, Align2::RIGHT_CENTER);
}

/// What the section is for, by the tool and by what is selected in the open letter.
fn applies<'a>(cx: &Cx<'a>) -> About<'a> {
    let Some(tab) = cx.tab() else { return About::Glyph };
    if cx.tool() == Tool::Text {
        return About::Line;
    }
    let open = tab.open_letter().zip(cx.master()).and_then(|(name, master)| {
        let glyph = cx.font()?.glyph(name)?;
        let layer: &Layer = glyph.layers.iter().find(|layer| layer.id == master)?;
        Some((glyph.name.as_str(), layer))
    });
    let Some((glyph, layer)) = open else { return About::Glyph };
    let selection = &tab.selection;
    let chosen = || selection.shapes.iter().copied().chain(selection.points.iter().map(|point| point.0));
    let mut paths: Vec<usize> = chosen().filter(|at| matches!(layer.shapes.get(*at), Some(Shape::Path(_)))).collect();
    paths.sort_unstable();
    paths.dedup();
    if !paths.is_empty() {
        let nodes = selection.points.iter().copied().collect();
        return About::Path(path::Chosen { glyph, layer, paths, nodes });
    }
    let parts: Vec<usize> = chosen().filter(|at| matches!(layer.shapes.get(*at), Some(Shape::Component(_)))).collect();
    if parts.is_empty() { About::Glyph } else { About::Component(component::Chosen { glyph, layer, parts }) }
}

/// The value all have; `None` where they differ or there are none.
fn shared<T: PartialEq>(mut values: impl Iterator<Item = T>) -> Option<T> {
    let first = values.next()?;
    values.all(|value| value == first).then_some(first)
}

/// A menu of choices for one or several things. `None` as `now` says that they differ. Gives the place of the one picked.
fn choice(ui: &mut Ui, name: &str, now: Option<usize>, names: &[&str]) -> Option<usize> {
    let mut entries: Vec<String> = names.iter().map(|name| (*name).to_owned()).collect();
    let shown = now.unwrap_or_else(|| {
        entries.push(SEVERAL.to_owned());
        names.len()
    });
    let width = ui.available_width().max(size::CONTROL);
    pick(ui, name, shown, &entries, width).filter(|at| *at < names.len() && Some(*at) != now)
}
