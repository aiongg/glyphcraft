//! 20.2 Properties: what belongs to the thing one has selected and doesn't stand in the control bar. At the top a small picture
//! of it and its name, under them only the fields that apply.

mod adjustment;
mod anchor;
mod attached;
mod background;
mod component;
mod form;
mod handle;
mod image;
mod line;
mod path;
mod width;

use egui::{Rect, ScrollArea, Stroke, StrokeKind, vec2};
use glyphcraft_kit::controls::pick;
use glyphcraft_kit::engine::cmd::layer_display::canvas_outline;
use glyphcraft_kit::engine::model::backgrounds::BACKGROUND_SOURCE;
use glyphcraft_kit::engine::model::fc_keys::FORM_FOR;
use glyphcraft_kit::engine::model::{Layer, Path, Shape, nib, node_width, width_points};
use glyphcraft_kit::letters::{BezPath, fit};
use glyphcraft_kit::{Cx, Label, Look, Part, Tool, Ui, count, fill, gap, icons, own, size, t};
use glyphcraft_widgets::acting;
use glyphcraft_widgets::blocks::line as rule;
use glyphcraft_widgets::fields::SEVERAL;

use crate::head::{GAP, Head, Letters};
use crate::layers::{attached_icon, attached_shown, shape_shown};
use crate::target::side;

/// The side of an icon on the paper of the head, and of a selected node.
const SIGN: f32 = 22.0;
const NODE: f32 = 6.0;
/// How many paths the picture shows of several.
const PICTURED: usize = 8;

#[derive(Default)]
pub struct Properties {
    component: component::Components,
    places: form::Places,
    attached: attached::Attached,
    image: image::Images,
    adjustment: adjustment::Adjustments,
    background: background::Source,
    handle: handle::Handles,
    widths: path::Widths,
    /// How high it was when it was drawn last.
    high: f32,
}

/// What Properties is about.
enum About<'a> {
    Nothing,
    Line,
    Path(path::Chosen<'a>),
    Width(width::Chosen<'a>),
    Component(component::Chosen<'a>),
    /// A corner component, cap component or brush picked in Layers.
    Attached(&'a Layer),
    Picture,
    Adjustment(adjustment::Chosen<'a>),
    Anchors,
    /// Nothing selected in a form of a letter.
    Form(&'a str),
    /// A background that came from a font.
    Background(&'a Layer),
    /// Something without a field here, with its icon and its name.
    Other(&'static str, Label<'static>),
}

impl Part for Properties {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        if cx.doc().is_none() {
            return;
        }
        let about = applies(cx);
        if matches!(about, About::Nothing) {
            // In the Glyphs view, what is selected is whole glyphs.
            let glyphs = if cx.tab().is_none() { acting::chosen(cx).len() } else { 0 };
            let words: Label<'_> = match glyphs {
                0 => "Nothing selected".into(),
                count => count!(count, "{n} glyph", "{n} glyphs"),
            };
            ui.label(egui::RichText::new(words.shown()).color(Look::of(ui).quiet));
            return;
        }
        let room = ui.available_height();
        let out = ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            if self.high > room {
                // The scroll bar lies over the edge at the end.
                ui.set_max_width((ui.available_width() - gap::s()).max(size::control()));
            }
            ui.spacing_mut().item_spacing.y = GAP;
            self.about(ui, cx, &about);
        });
        self.high = out.content_size.y;
    }
}

impl Properties {
    fn about(&mut self, ui: &mut Ui, cx: &Cx<'_>, about: &About<'_>) {
        let Some(tab) = cx.tab() else { return };
        if matches!(about, About::Line) {
            line::show(ui, cx);
            return;
        }
        let Some((glyph, layer)) = tab.open_letter().zip(cx.layer()) else { return };
        let selection = &tab.selection;
        match about {
            About::Nothing | About::Line => {}
            About::Form(name) => self.places.show(ui, cx, name),
            About::Path(chosen) => {
                path_head(ui, cx, chosen);
                self.handle.show(ui, cx, chosen);
                path::show(ui, cx, chosen, &mut self.widths);
                if chosen.side == "foreground" {
                    self.attached.show(ui, cx, (glyph, layer), &[], &chosen.nodes, true);
                }
            }
            About::Width(chosen) => {
                Head::new(t("Width Point")).show(ui, |ui, paper| icon(ui, paper, "stroke-width"));
                rule(ui);
                width::show(ui, cx, chosen);
            }
            About::Component(chosen) => {
                component_head(ui, cx, chosen);
                self.component.show(ui, cx, chosen);
            }
            About::Attached(own) => {
                let hints: Vec<usize> = selection.hints.iter().copied().collect();
                let first = hints.first().and_then(|at| own.info.hints.get(*at));
                let several = hints.len() > 1;
                let name = match first {
                    Some(hint) if !several => attached_shown(hint),
                    _ => count!(hints.len(), "{n} part", "{n} parts"),
                };
                Head::new(name.shown()).show(ui, |ui, paper| icon(ui, paper, first.map_or("corner", attached_icon)));
                if !several {
                    rule(ui);
                }
                self.attached.show(ui, cx, (glyph, layer), &hints, &[], several);
            }
            About::Picture => self.image.show(ui, cx, glyph, layer),
            About::Adjustment(chosen) => self.adjustment.show(ui, cx, chosen),
            About::Anchors => {
                let names: Vec<String> = selection.anchors.iter().cloned().collect();
                let name = match names.as_slice() {
                    [name] => own(name),
                    _ => count!(names.len(), "{n} anchor", "{n} anchors"),
                };
                Head::new(name.shown()).show(ui, |ui, paper| icon(ui, paper, "anchor"));
                let names: Vec<String> = names.into_iter().filter(|name| name.starts_with('*')).collect();
                if let Some(glyph) = cx.font().and_then(|font| font.glyph(glyph)).filter(|_| !names.is_empty() && !cx.in_background()) {
                    rule(ui);
                    anchor::show(ui, cx, glyph, layer, &names);
                }
            }
            About::Background(own) => self.background.show(ui, cx, glyph, own),
            About::Other(sign, name) => {
                Head::new(name.shown()).show(ui, |ui, paper| icon(ui, paper, sign));
            }
        }
    }
}

/// An icon on the paper of the head.
fn icon(ui: &Ui, paper: Rect, name: &str) {
    icons::paint(ui.painter(), paper.center(), name, SIGN, Look::of(ui).icon);
}

/// The paths as they are drawn, or the selected nodes on them, which then are pale.
fn path_head(ui: &mut Ui, cx: &Cx<'_>, chosen: &path::Chosen<'_>) {
    let nodes: Vec<_> = chosen.nodes.iter().filter_map(|at| path::path(chosen.shapes, at.0)?.nodes.get(at.1)).collect();
    let on_curve = nodes.iter().filter(|node| node.on_curve()).count();
    let on_curves = || count!(on_curve, "{n} node", "{n} nodes");
    let handles = |n: usize| count!(n, "{n} handle", "{n} handles");
    let name = match (chosen.whole, chosen.paths.as_slice()) {
        (true, [at]) => chosen.shapes.get(*at).map_or_else(|| own(""), |shape| shape_shown(*at, shape)),
        (true, paths) => count!(paths.len(), "{n} path", "{n} paths"),
        (false, _) if on_curve > 0 && on_curve < nodes.len() => {
            fill!("{nodes}, {handles}", nodes = on_curves(), handles = handles(nodes.len().saturating_sub(on_curve)))
        }
        (false, _) if on_curve > 0 => on_curves(),
        (false, _) => handles(nodes.len()),
    };
    Head::new(name.shown()).show(ui, |ui, paper| {
        let look = Look::of(ui);
        let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(paper));
        let paths: Vec<_> = chosen.paths.iter().take(PICTURED).filter_map(|at| path::path(chosen.shapes, *at)).collect();
        let mut all = BezPath::new();
        let nib = |path: &&Path| matches!(nib::Kind::of(&path.info.attrs), nib::Kind::Oval | nib::Kind::Flat);
        if let Some(font) = cx.font().filter(|_| paths.iter().any(nib)) {
            // What a nib draws is thick and thin: the outline is filled, as on the canvas.
            let shapes = paths.iter().map(|path| Shape::Path((*path).clone())).collect();
            all = canvas_outline(font, &Layer { shapes, ..Layer::new(chosen.layer.master.as_str(), chosen.layer.width) });
        }
        let drawn = !all.elements().is_empty();
        for outline in paths.iter().filter(|_| !drawn).filter_map(|path| path.to_bez().ok()) {
            all.extend(outline.iter());
        }
        let widest = paths.iter().filter_map(|path| node_width::path_stroke(path)).map(|stroke| stroke.0).reduce(f64::max);
        // An open path without a stroke is a line, not an area.
        let stroke = widest.or_else(|| paths.iter().all(|path| !path.closed).then_some(0.0)).filter(|_| !drawn);
        let ink = if chosen.whole { look.ink } else { look.pale };
        let Some((at, scale)) = fit(&painter, &all, paper.shrink(2.0), stroke, ink) else { return };
        if chosen.whole {
            return;
        }
        for node in nodes.iter().filter(|node| node.on_curve() || on_curve == 0) {
            let place = at + vec2(node.x as f32 * scale, -node.y as f32 * scale);
            painter.rect(Rect::from_center_size(place, vec2(NODE, NODE)), 0.0, look.hand, Stroke::NONE, StrokeKind::Inside);
        }
    });
    rule(ui);
}

fn component_head(ui: &mut Ui, cx: &Cx<'_>, chosen: &component::Chosen<'_>) {
    let first = chosen.parts.first().and_then(|at| match chosen.shapes.get(*at) {
        Some(Shape::Component(part)) => Some(part.glyph.as_str()),
        _ => None,
    });
    let name = match (first, chosen.parts.len()) {
        (Some(name), 1) => own(name),
        (_, count) => count!(count, "{n} component", "{n} components"),
    };
    Head::new(name.shown()).show(ui, |ui, paper| {
        if let Some((master, glyph)) = cx.master().zip(first) {
            Letters::of(cx, &[glyph], master).paint(ui, cx, paper, Look::of(ui).ink);
        }
    });
}

/// What it is about, by the tool and by what is selected in the open letter.
fn applies<'a>(cx: &Cx<'a>) -> About<'a> {
    let Some(tab) = cx.tab() else { return About::Nothing };
    if cx.tool() == Tool::Text {
        return About::Line;
    }
    let open = tab.open_letter().zip(cx.layer()).and_then(|(name, id)| {
        let glyph = cx.font()?.glyph(name)?;
        let layer: &Layer = glyph.layers.iter().find(|layer| layer.id == id)?;
        Some((glyph.name.as_str(), layer))
    });
    let Some((glyph, layer)) = open else { return About::Nothing };
    let (selection, behind) = (&tab.selection, cx.in_background());
    if cx.stand.picture && selection.is_empty() && !cx.in_mask() && layer.image_on(cx.side()).is_some() {
        return About::Picture;
    }
    if let Some(chosen) = cx.stand.adjustment.as_ref().filter(|_| selection.is_empty()).and_then(|one| adjustment::Chosen::of(cx, one, &layer.id)) {
        return About::Adjustment(chosen);
    }
    if let Some(place) = cx.stand.width_point.filter(|_| selection.is_empty() && !behind)
        && let Some(Shape::Path(path)) = layer.shapes.get(place.0)
        && let Some(point) = path.nodes.get(place.1).and_then(|node| width_points::get(node).get(place.2).copied())
    {
        return About::Width(width::Chosen { glyph, layer, place, point });
    }
    let shapes: &[Shape] = layer.parts(cx.side()).shapes;
    let chosen = || selection.shapes.iter().copied().chain(selection.points.iter().map(|point| point.0));
    let mut paths: Vec<usize> = chosen().filter(|at| matches!(shapes.get(*at), Some(Shape::Path(_)))).collect();
    paths.sort_unstable();
    paths.dedup();
    if paths.is_empty() && !behind && attached::any(layer, selection.hints.iter().copied()) {
        return About::Attached(layer);
    }
    if !paths.is_empty() {
        let nodes: Vec<(usize, usize)> = selection.points.iter().copied().filter(|at| paths.contains(&at.0)).collect();
        // A path is selected as a whole, or by all of its nodes.
        let all = |at: &usize| {
            let own = nodes.iter().filter(|node| node.0 == *at).count();
            selection.shapes.contains(at)
                || path::path(shapes, *at).is_some_and(|path| own >= path.nodes.iter().filter(|node| node.on_curve()).count())
        };
        let whole = paths.iter().all(all);
        return About::Path(path::Chosen { glyph, layer, shapes, side: side(cx), paths, nodes, whole });
    }
    let mut parts: Vec<usize> = chosen().filter(|at| matches!(shapes.get(*at), Some(Shape::Component(_)))).collect();
    parts.sort_unstable();
    parts.dedup();
    if !parts.is_empty() {
        return About::Component(component::Chosen { glyph, layer, shapes, side: side(cx), parts });
    }
    if !selection.anchors.is_empty() {
        return About::Anchors;
    }
    let one_or = |count: usize, one: &'static str, several: Label<'static>| if count == 1 { one.into() } else { several };
    if !selection.guides.is_empty() {
        let count = selection.guides.len();
        return About::Other("guide", one_or(count, "Guide", count!(count, "{n} guide", "{n} guides")));
    }
    if !selection.annotations.is_empty() {
        let count = selection.annotations.len();
        return About::Other("tool-note", one_or(count, "Note", count!(count, "{n} note", "{n} notes")));
    }
    if !selection.hints.is_empty() {
        let count = selection.hints.len();
        return About::Other("tool-hint", one_or(count, "Hint", count!(count, "{n} hint", "{n} hints")));
    }
    if layer.is_background_layer() && layer.info.user_data.get(BACKGROUND_SOURCE).is_some() {
        return About::Background(layer);
    }
    // One that is built of a form has that form's places.
    let form = cx.font().and_then(|font| font.glyph(glyph)).and_then(|glyph| glyph.info.user_data.get(FORM_FOR)?.as_dict());
    if form.is_some_and(|form| form.get("from").is_none()) {
        return About::Form(glyph);
    }
    About::Nothing
}

/// The value all have; `None` where they differ or there are none.
fn shared<T: PartialEq>(mut values: impl Iterator<Item = T>) -> Option<T> {
    let first = values.next()?;
    values.all(|value| value == first).then_some(first)
}

/// A menu of choices for one or several things. `None` as `now` says that they differ. Gives the place of the one picked.
fn choice<'l>(ui: &mut Ui, name: impl Into<Label<'l>>, now: Option<usize>, names: &[Label<'_>]) -> Option<usize> {
    let mut entries = names.to_vec();
    let shown = now.unwrap_or_else(|| {
        entries.push(SEVERAL.into());
        names.len()
    });
    let width = ui.available_width().max(size::control());
    pick(ui, name, shown, &entries, width).filter(|at| *at < names.len() && Some(*at) != now)
}
