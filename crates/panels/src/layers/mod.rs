//! 20.1.6 Layers: the masters with the drawings of the open glyph under each, and the shapes of the drawing one works in.
//! A click on a master shows the letter in it, one on a shape selects it; a right click opens the row's menu (21.2.16).

mod editor;
mod masters;
mod shapes;

use egui::ScrollArea;
use glyphcraft_kit::controls::{Heading, fresh, icon_button};
use glyphcraft_kit::engine::cmd::layers_rows::{LayerRow, panel_rows};
use glyphcraft_kit::engine::model::{Font, Glyph, Layer};
use glyphcraft_kit::menu::{menu_button, menu_line, menu_row};
use glyphcraft_kit::{Cx, Part, Ui, icons, json, size};

use editor::Editor;

#[derive(Default)]
pub struct Layers {
    /// The glyph the rest is about; another one starts afresh.
    glyph: String,
    /// The row under the masters that was clicked: what **−** deletes.
    picked: Option<Target>,
    editor: Option<Editor>,
    /// The shape that is being dragged, by its place in the drawing.
    dragged: Option<usize>,
}

/// A row below a master.
#[derive(Clone, Debug, PartialEq)]
enum Target {
    /// A drawing, by its layer's id.
    Layer(String),
    /// An axis of a glyph that is used as a component, by its name.
    Axis(String),
}

/// What a person did, carried out after the rows are drawn.
enum Act {
    Master(String),
    Pick(Target),
    /// Shows a drawing behind the letter, or no more.
    Eye(String, bool),
    CopyHere(String),
    Calculate(String),
    UseAsMaster(String),
    Edit(Editor),
    /// What the open field holds is wanted, or given up.
    Done(bool),
    Delete(Target),
    Keep {
        every: bool,
    },
    Colour,
    AddAxis,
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
}

impl<'a> Here<'a> {
    fn of(cx: &Cx<'a>) -> Option<Here<'a>> {
        let font = cx.font()?;
        let glyph = font.glyph(cx.letter()?)?;
        let rows = panel_rows(font, std::slice::from_ref(&glyph.name));
        Some(Here { font, glyph, rows, master: cx.master()? })
    }

    fn layer(&self, id: &str) -> Option<&'a Layer> {
        self.glyph.layers.iter().find(|layer| layer.id == id)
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
            let picked = self.picked.is_some();
            let mut buttons = |ui: &mut Ui| heading_buttons(ui, here.as_ref(), picked, &mut above);
            let masters = cx.font().map_or(0, |font| font.masters.len());
            let _ =
                Heading::new("Masters").count(masters).controls(&mut buttons).show(ui, |ui| masters::show(ui, cx, here.as_ref(), self, &mut acts));
            for act in above {
                match (act, &self.picked) {
                    (Act::DeletePicked, Some(target)) => acts.push(Act::Delete(target.clone())),
                    (act, _) => acts.push(act),
                }
            }
            if let Some(here) = &here
                && let Some(layer) = here.layer(here.master)
            {
                let _ = Heading::new("Shapes in the letter").count(layer.shapes.len()).show(ui, |ui| shapes::show(ui, cx, here, &mut self.dragged));
            }
        });
        for act in acts {
            self.carry_out(act, cx, here.as_ref());
        }
    }
}

impl Layers {
    fn carry_out(&mut self, act: Act, cx: &Cx<'_>, here: Option<&Here<'_>>) {
        if let Act::Master(id) = act {
            self.picked = None;
            cx.desk(move |desk, stand| desk.show_master(stand, &id));
            return;
        }
        let Some(here) = here else { return };
        let glyph = here.glyph.name.clone();
        match act {
            Act::Master(_) | Act::DeletePicked => {}
            Act::Pick(target) => self.picked = Some(target),
            Act::Eye(layer, on) => cx.run("layers.toggleVisibility", json!({"glyphs": [glyph], "layer": layer, "visible": on})),
            Act::CopyHere(from) => cx.run("edit.copyLayerToLayer", json!({"glyphs": [glyph], "from": from, "to": here.master})),
            Act::Calculate(layer) => cx.run("layers.reInterpolate", json!({"glyph": glyph, "layer": layer})),
            Act::UseAsMaster(layer) => cx.run("layers.useAsMaster", json!({"glyphs": [glyph], "layers": [layer]})),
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
            Act::Delete(Target::Axis(axis)) => {
                self.picked = None;
                cx.run("smartGlyph.removeProperty", json!({"glyph": glyph, "property": axis}));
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
            Act::Colour => cx.run("layer.convertToColorPalette", json!({"glyph": glyph, "layer": here.master, "add": true})),
            Act::AddAxis => cx.run("smartGlyph.addProperty", json!({"glyph": glyph})),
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
        if menu_row(ui, "Color", true) {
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
            acts.push(Act::AddAxis);
        }
    });
    if icon_button(ui, "trash", "Delete", picked) {
        acts.push(Act::DeletePicked);
    }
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
