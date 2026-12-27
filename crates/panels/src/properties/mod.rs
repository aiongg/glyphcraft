//! 20.2 Properties: what belongs to the thing one has selected and doesn't stand in the control bar. Only the section that
//! applies is shown.

mod anchor;
mod attached;
mod component;
mod glyph;
mod image;
mod line;
mod path;
mod width;

use egui::{Rect, ScrollArea, Sense, pos2, vec2};
use glyphcraft_kit::controls::{pick, section, words};
use glyphcraft_kit::engine::model::{Layer, Shape, width_points};
use glyphcraft_kit::{Cx, Look, Part, Tool, Ui, gap, list, size};
use glyphcraft_widgets::acting;
use glyphcraft_widgets::fields::SEVERAL;

use crate::picture;

/// The glyph, the line of text, a path and a component, by their numbers.
const GLYPH: &str = "20.2.1";
const LINE: &str = "20.2.2";
const PATH: &str = "20.2.3";
const COMPONENT: &str = "20.2.4";
const ATTACHED: &str = "20.2.5";
const PICTURE: &str = "20.2.6";

#[derive(Default)]
pub struct Properties {
    glyph: glyph::Glyphs,
    component: component::Components,
    attached: attached::Attached,
    image: image::Images,
}

/// What Properties is about.
enum About<'a> {
    Glyph,
    Line,
    Path(path::Chosen<'a>),
    Width(width::Chosen<'a>),
    Component(component::Chosen<'a>),
    /// A corner component, cap component or brush picked in Layers.
    Attached,
    Picture,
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
            About::Path(_) | About::Width(_) => PATH,
            About::Component(_) => COMPONENT,
            About::Attached => ATTACHED,
            About::Picture => PICTURE,
        };
        let Some(entry) = list::entry(number) else { return };
        if matches!(about, About::Glyph) && glyph::none(cx) {
            ui.label(egui::RichText::new("No glyph selected").color(Look::of(ui).quiet));
            return;
        }
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            // The scroll bar lies over the right edge.
            ui.set_max_width((ui.available_width() - gap::S - gap::XS).max(size::CONTROL));
            head(ui, cx);
            if !matches!(about, About::Attached | About::Picture) {
                section(ui, &entry.name, |ui| {
                    ui.spacing_mut().item_spacing.y = gap::S;
                    match &about {
                        About::Glyph => self.glyph.show(ui, cx),
                        About::Line => line::show(ui, cx),
                        About::Path(chosen) => path::show(ui, cx, chosen),
                        About::Width(chosen) => width::show(ui, cx, chosen),
                        About::Component(chosen) => self.component.show(ui, cx, chosen),
                        About::Attached | About::Picture => {}
                    }
                });
            }
            self.below(ui, cx, &about);
        });
    }
}

impl Properties {
    /// What stands under the section: what sits on the selected nodes, the context of the selected anchors, and the picture,
    /// selected or beside the glyph.
    fn below(&mut self, ui: &mut Ui, cx: &Cx<'_>, about: &About<'_>) {
        let Some(tab) = cx.tab() else { return };
        let Some((glyph, layer)) = tab.open_letter().zip(cx.layer()) else { return };
        let selection = &tab.selection;
        match about {
            About::Path(chosen) => {
                let points: Vec<(usize, usize)> = chosen.nodes.clone();
                self.attached.show(ui, cx, glyph, layer, &[], &points);
            }
            About::Attached => {
                let hints: Vec<usize> = selection.hints.iter().copied().collect();
                self.attached.show(ui, cx, glyph, layer, &hints, &[]);
            }
            About::Picture => self.image.show(ui, cx, glyph, layer),
            About::Glyph if selection.is_empty() => self.image.show(ui, cx, glyph, layer),
            About::Glyph if !cx.in_background() => {
                let names: Vec<String> = selection.anchors.iter().filter(|name| name.starts_with('*')).cloned().collect();
                if let Some(glyph) = cx.font().and_then(|font| font.glyph(glyph)).filter(|_| !names.is_empty()) {
                    anchor::show(ui, cx, glyph, layer, &names);
                }
            }
            _ => {}
        }
    }
}

/// The letter one works in, at the top: its picture and its name.
fn head(ui: &mut Ui, cx: &Cx<'_>) {
    let Some(doc) = cx.doc() else { return };
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), picture::ROW + gap::S), Sense::hover());
    let inner = rect.shrink2(vec2(gap::S, gap::XS));
    let look = Look::of(ui);
    let glyph = cx.letter().and_then(|name| doc.font.glyph(name));
    let Some((glyph, layer)) = glyph.zip(cx.layer()) else {
        let many = if cx.tab().is_none() { acting::chosen(cx).len() } else { 0 };
        if many > 1 {
            words(ui, inner, &format!("{many} glyphs"), look.text);
        }
        return;
    };
    let square = picture::frame(ui, inner);
    cx.letters.paint_in(ui.painter(), doc, &glyph.name, layer, square, look.ink);
    let text = Rect::from_min_max(pos2(square.right() + gap::S, inner.top()), inner.max);
    words(ui, text, &glyph.name, look.text);
}

/// What the section is for, by the tool and by what is selected in the open letter.
fn applies<'a>(cx: &Cx<'a>) -> About<'a> {
    let Some(tab) = cx.tab() else { return About::Glyph };
    if cx.tool() == Tool::Text {
        return About::Line;
    }
    let open = tab.open_letter().zip(cx.layer()).and_then(|(name, id)| {
        let glyph = cx.font()?.glyph(name)?;
        let layer: &Layer = glyph.layers.iter().find(|layer| layer.id == id)?;
        Some((glyph.name.as_str(), layer))
    });
    let Some((glyph, layer)) = open else { return About::Glyph };
    let selection = &tab.selection;
    if cx.stand.picture && selection.is_empty() && layer.info.image.is_some() {
        return About::Picture;
    }
    if let Some(place) = cx.stand.width_point.filter(|_| selection.is_empty() && !cx.in_background())
        && let Some(Shape::Path(path)) = layer.shapes.get(place.0)
        && let Some(point) = path.nodes.get(place.1).and_then(|node| width_points::get(node).get(place.2).copied())
    {
        return About::Width(width::Chosen { glyph, layer, place, point });
    }
    let chosen = || selection.shapes.iter().copied().chain(selection.points.iter().map(|point| point.0));
    let mut paths: Vec<usize> = chosen().filter(|at| matches!(layer.shapes.get(*at), Some(Shape::Path(_)))).collect();
    paths.sort_unstable();
    paths.dedup();
    if paths.is_empty() && attached::any(layer, selection.hints.iter().copied()) {
        return About::Attached;
    }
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
