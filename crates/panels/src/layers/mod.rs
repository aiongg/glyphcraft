//! 20.1.6 Layers: the masters with the drawings of the open glyph under each, and the shapes of the drawing one works in.
//! A click on a master shows the letter in it, one on a drawing under it opens that drawing to be worked on, one on a shape
//! selects it; a right click opens the row's menu (21.2.16).

mod editor;
mod masters;
mod shapes;

use egui::ScrollArea;
use glyphcraft_kit::controls::{Heading, fresh, icon_button};
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::engine::cmd::layers_rows::{ColorEntry, LayerRow, panel_rows};
use glyphcraft_kit::engine::model::{Font, Glyph, Image, Layer};
use glyphcraft_kit::menu::{menu_button, menu_line, menu_row};
use glyphcraft_kit::state::{Drawing, Front, Refused};
use glyphcraft_kit::{Cx, Part, Ui, Value, gap, icons, json, message, size};
use glyphcraft_widgets::acting::chosen;
use glyphcraft_widgets::shape_menu::ShapeMenu;

use editor::Editor;

#[derive(Default)]
pub struct Layers {
    /// The glyph the rest is about; another one starts afresh.
    glyph: String,
    /// The row under the masters that was clicked: what **−** deletes, unless a drawing is open.
    picked: Option<Target>,
    editor: Option<Editor>,
    /// The shape that is being dragged, by its place in the drawing.
    dragged: Option<usize>,
    /// The menu of a shape's row.
    menu: ShapeMenu,
}

/// A row below a master.
#[derive(Clone, Debug, PartialEq)]
enum Target {
    /// A drawing, by its layer's id.
    Layer(String),
    /// An axis of a glyph that is used as a component, by its name.
    Axis(String),
    /// The picture placed in the open drawing.
    Picture,
}

/// What a person did, carried out after the rows are drawn.
enum Act {
    Master(String),
    /// Opens a drawing, by its layer's id and its master's.
    Open(String, String),
    Pick(Target),
    /// Shows a drawing behind the letter, or no more.
    Eye(String, bool),
    CopyHere(String),
    /// Calculates the drawing of a layer from the others, or only its width; a version takes the place of its master.
    Calculate {
        layer: String,
        width: bool,
        version: bool,
    },
    /// Makes a drawing a color drawing, or a version again.
    Color(String, bool),
    /// Takes the place between masters or the range away from a drawing.
    Plain(String, &'static str),
    UseAsMaster(String),
    Edit(Editor),
    /// What the open field holds is wanted, or given up.
    Done(bool),
    Delete(Target),
    Keep {
        every: bool,
    },
    Colour,
    /// The row that was picked is to go.
    DeletePicked,
}

/// The glyph in hand, with what the rows need of it.
struct Here<'a> {
    font: &'a Font,
    glyph: &'a Glyph,
    rows: Vec<LayerRow>,
    /// The id of the master in hand.
    master: &'a str,
    /// The id of the layer of the drawing one works in: the master's, or the one opened under it.
    open: &'a str,
}

impl<'a> Here<'a> {
    fn of(cx: &Cx<'a>) -> Option<Here<'a>> {
        let font = cx.font()?;
        let glyph = font.glyph(cx.letter()?)?;
        let rows = panel_rows(font, std::slice::from_ref(&glyph.name));
        Some(Here { font, glyph, rows, master: cx.master()?, open: cx.layer()? })
    }

    fn layer(&self, id: &str) -> Option<&'a Layer> {
        self.glyph.layers.iter().find(|layer| layer.id == id)
    }

    /// The picture placed in the open drawing.
    fn picture(&self) -> Option<&'a Image> {
        self.layer(self.open)?.info.image.as_ref()
    }

    /// Whether the glyph can be used as a component with axes of its own.
    fn part(&self) -> bool {
        self.glyph.name.starts_with('_') || !self.glyph.info.parts.is_empty()
    }
}

impl Part for Layers {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let here = Here::of(cx);
        let name = here.as_ref().map_or("", |here| here.glyph.name.as_str());
        if self.glyph != name {
            *self = Layers { glyph: name.to_owned(), ..Layers::default() };
        }
        let mut acts = Vec::new();
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            // The heading has buttons of its own, which collect what was asked beside the rows.
            let mut above = Vec::new();
            // What the trash button deletes: the drawing that is open, else the row that was clicked.
            let target = match here.as_ref().filter(|here| here.open != here.master) {
                Some(here) if self.picked != Some(Target::Picture) => Some(Target::Layer(here.open.to_owned())),
                _ => self.picked.clone(),
            };
            // A locked picture stays.
            let picked = match &target {
                Some(Target::Picture) => here.as_ref().and_then(Here::picture).is_some_and(|image| !image.locked),
                target => target.is_some(),
            };
            let mut buttons = |ui: &mut Ui| heading_buttons(ui, here.as_ref(), picked, &mut above);
            let masters = cx.font().map_or(0, |font| font.masters.len());
            let _ =
                Heading::new("Masters").count(masters).controls(&mut buttons).show(ui, |ui| masters::show(ui, cx, here.as_ref(), self, &mut acts));
            if let Some(here) = &here {
                message::refused(ui, cx, &editor::field_of(here), gap::S);
            }
            for act in above {
                match (act, &target) {
                    (Act::DeletePicked, Some(target)) => acts.push(Act::Delete(target.clone())),
                    (act, _) => acts.push(act),
                }
            }
            if let Some(here) = &here
                && let Some(layer) = here.layer(here.open)
            {
                let _ = Heading::new("Shapes in the letter")
                    .count(layer.shapes.len() + usize::from(layer.info.image.is_some()))
                    .show(ui, |ui| shapes::show(ui, cx, here, &mut self.dragged, &self.menu, &mut self.picked));
            }
        });
        for act in acts {
            self.carry_out(act, cx, here.as_ref());
        }
    }
}

impl Layers {
    fn carry_out(&mut self, act: Act, cx: &Cx<'_>, here: Option<&Here<'_>>) {
        if let Act::Open(layer, master) = act {
            self.picked = Some(Target::Layer(layer.clone()));
            open_drawing(cx, master, layer);
            return;
        }
        if let Act::Master(id) = act {
            self.picked = None;
            cx.desk(move |desk, stand| desk.show_letter_master(stand, &id));
            return;
        }
        if let (Act::CopyHere(from) | Act::Calculate { layer: from, .. }, Some(to)) = (&act, cx.master())
            && masters::several_glyphs(cx, here)
            && cx.font().is_some_and(|font| font.master(from).is_ok())
        {
            let glyphs = chosen(cx);
            match act {
                Act::CopyHere(_) => cx.run("edit.copyLayerToLayer", json!({"glyphs": *glyphs, "from": from, "to": to, "whole": true})),
                Act::Calculate { width, .. } => calculate(cx, json!({"glyphs": *glyphs, "layer": from}), width, false),
                _ => {}
            }
            return;
        }
        let Some(here) = here else { return };
        let glyph = here.glyph.name.clone();
        match act {
            Act::Master(_) | Act::Open(..) | Act::DeletePicked => {}
            Act::Pick(target) => self.picked = Some(target),
            // The eye of a master stays open when one goes to another letter.
            Act::Eye(layer, on) if here.font.master(&layer).is_ok() => cx.desk(move |desk, _| {
                if on {
                    desk.compared.insert(layer);
                } else {
                    desk.compared.remove(&layer);
                }
            }),
            Act::Eye(layer, on) => cx.run("layers.toggleVisibility", json!({"glyphs": [glyph], "layer": layer, "visible": on})),
            Act::CopyHere(from) => cx.run("edit.copyLayerToLayer", json!({"glyphs": [glyph], "from": from, "to": here.master, "whole": true})),
            Act::Calculate { layer, width, version } => {
                calculate(cx, json!({"glyph": glyph, "layer": layer}), width, version);
            }
            Act::Color(layer, on) => {
                cx.run(if on { "layer.convertToColor" } else { "layers.clearColor" }, json!({"glyph": glyph, "layer": layer}));
            }
            Act::Plain(layer, command) => cx.run(command, json!({"glyph": glyph, "layer": layer})),
            Act::UseAsMaster(layer) => cx.run("layers.useAsMaster", json!({"glyphs": [glyph], "layer": layer})),
            Act::Edit(editor) => self.editor = Some(editor),
            Act::Done(keep) => {
                if let Some(editor) = self.editor.take()
                    && keep
                {
                    editor.apply(cx, here);
                }
            }
            Act::Delete(Target::Layer(layer)) => {
                self.picked = None;
                cx.run("layers.delete", json!({"glyphs": [glyph], "layers": [layer]}));
            }
            Act::Delete(Target::Picture) => {
                self.picked = None;
                cx.run("edit.delete", json!({"glyph": glyph, "layer": here.open, "image": true}));
            }
            Act::Delete(Target::Axis(axis)) => {
                self.picked = None;
                // The drawings that are only for this axis go with it.
                let only = |layer: &&Layer| {
                    let poles = &layer.info.attrs.smart_poles;
                    layer.id != layer.master && !poles.is_empty() && poles.iter().all(|pole| pole.property == axis)
                };
                let layers: Vec<String> = here.glyph.layers.iter().filter(only).map(|layer| layer.id.clone()).collect();
                cx.work(move |session, _, _| {
                    let done = session.one_step("Delete Axis", |session| {
                        session.execute("smartGlyph.removeProperty", &json!({"glyph": glyph, "property": axis}))?;
                        if !layers.is_empty() {
                            session.execute("layers.delete", &json!({"glyphs": [&glyph], "layers": layers}))?;
                        }
                        Ok(())
                    });
                    done.err().map(|error| glyphcraft_kit::plain(&error))
                });
            }
            Act::Keep { every: false } => cx.run("layers.addBackupLayer", json!({"glyphs": [glyph], "master": here.master})),
            Act::Keep { every: true } => {
                let drawn = here.font.masters.iter().filter(|master| here.layer(&master.id).is_some());
                let masters: Vec<String> = drawn.map(|master| master.id.clone()).collect();
                cx.work(move |session, _, _| {
                    let done = session.one_step("Keep Version", |session| {
                        masters.iter().try_for_each(|master| {
                            session.execute("layers.addBackupLayer", &json!({"glyphs": [&glyph], "master": master})).map(|_| ())
                        })
                    });
                    done.err().map(|error| error.to_string())
                });
            }
            Act::Colour => {
                let params = json!({"glyph": glyph, "layer": here.master, "add": true});
                add_and_open(cx, here, move |session| session.execute("layer.convertToColor", &params));
            }
        }
    }
}

/// The buttons of the heading of the masters: keep a version, add a drawing, delete the picked row.
fn heading_buttons(ui: &mut Ui, here: Option<&Here<'_>>, picked: bool, acts: &mut Vec<Act>) {
    let drawn = here.is_some_and(|here| here.layer(here.master).is_some());
    if icon_button(ui, "version-add", "Keep Version", drawn) {
        acts.push(Act::Keep { every: ui.input(|input| input.modifiers.alt) });
    }
    menu_button(ui, "plus", "Add", drawn, |ui| {
        let Some(here) = here else { return };
        let axes = !here.font.axes.is_empty();
        // A master has one color drawing: each shape in it has its own color.
        let colored = here.rows.iter().any(|row| row.master == here.master && matches!(row.color, Some(ColorEntry::Full { .. })));
        if menu_row(ui, "Color", !colored) {
            acts.push(Act::Colour);
        }
        menu_line(ui);
        if menu_row(ui, "Between Masters", axes) {
            acts.push(Act::Edit(Editor::between(here, None)));
        }
        if menu_row(ui, "Switch Shape", axes) {
            acts.push(Act::Edit(Editor::switch(here, None)));
        }
        if menu_row(ui, "Add Axis", here.part()) {
            acts.push(Act::Edit(Editor::Axis { axis: None, name: String::new(), min: 0.0, max: 100.0 }));
        }
    });
    if icon_button(ui, "trash", "Delete", picked) {
        acts.push(Act::DeletePicked);
    }
}

/// Calculates the drawing `of` a layer from the others, or only its width. A version has no place of its own and takes its master's.
fn calculate(cx: &Cx<'_>, mut of: Value, width: bool, version: bool) {
    if let Some(params) = of.as_object_mut() {
        if width {
            params.insert("metricsOnly".to_owned(), json!(true));
        }
        if version {
            params.insert("location".to_owned(), json!({}));
        }
    }
    cx.run("layers.reInterpolate", of);
}

/// Shows the open letter in `master` and opens the drawing `layer` of the letter.
fn open_drawing(cx: &Cx<'_>, master: String, layer: String) {
    cx.desk(move |desk, stand| {
        desk.show_letter_master(stand, &master);
        if let Front::Tab(id) = stand.front
            && let Some(tab) = desk.tab_mut(id)
        {
            tab.open_drawing(Drawing { layer: Some(layer), background: false });
        }
    });
}

/// Runs `add`, which is one step of Undo and names the new `layer` in its answer, and opens that drawing of `master`.
fn add_and_open(cx: &Cx<'_>, here: &Here<'_>, add: impl FnOnce(&mut Session) -> glyphcraft_kit::engine::Result<Value> + 'static) {
    let (master, field) = (here.master.to_owned(), editor::field_of(here));
    cx.work(move |session, desk, stand| {
        let added = match add(session) {
            Ok(added) => added,
            Err(error) => {
                stand.refused = Some(Refused { field, words: glyphcraft_kit::plain(&error) });
                return None;
            }
        };
        stand.refused = None;
        if let Some(layer) = added.get("layer").and_then(Value::as_str) {
            desk.show_letter_master(stand, &master);
            if let Front::Tab(id) = stand.front
                && let Some(tab) = desk.tab_mut(id)
            {
                tab.open_drawing(Drawing { layer: Some(layer.to_owned()), background: false });
            }
        }
        None
    });
}

/// A small button that is only an icon, at `rect` inside a row; `tip` names it.
fn row_icon(ui: &mut Ui, rect: egui::Rect, salt: impl std::hash::Hash + std::fmt::Debug, icon: &str, tip: &str, colour: egui::Color32) -> bool {
    let response = ui.interact(rect, ui.scope_id().with((salt, icon)), egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
    icons::paint(ui.painter(), rect.center(), icon, size::ICON, colour);
    let clicked = response.clicked() && fresh(ui);
    response.on_hover_text(tip);
    clicked
}
