//! 20.1.1 Color: the fill and the stroke of the shapes of a color drawing (`front`), and the palettes of the font (`list`). The chosen
//! palette is the one the canvas shows. A master with palettes of its own shows and changes those.

mod front;
pub(crate) use front::{paint_none, paint_ramp};
mod list;

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use egui::{Align, vec2};
use glyphcraft_kit::controls::{icon_button, icon_toggle};
use glyphcraft_kit::menu::menu_button;
use glyphcraft_kit::{Cx, Label, Look, Part, Value, fill, gap, json, own, size, way};
use glyphcraft_widgets::Asked;
use glyphcraft_widgets::color_pick::{Rgba, hex, parse};

use front::{Front, Goes, Selected};
use list::List;

#[derive(Default)]
pub struct Color {
    asked: Asked,
    front: Front,
    list: List,
    /// The palette as it was when the pointer went down.
    held: Vec<Rgba>,
    /// The undo step the last click on a color made.
    painted: FirstClick,
}

/// The newest undo step before a click and after it.
#[derive(Clone, Default)]
struct FirstClick(Arc<[AtomicU64; 2]>);

impl FirstClick {
    /// Notes the newest step, before (0) or after (1) what the click runs.
    fn note(&self, cx: &Cx<'_>, at: usize) {
        let steps = self.0.clone();
        cx.work(move |session, _, _| {
            let newest = session.doc().ok().and_then(|doc| doc.history.undo.last()).map_or(0, |step| step.step);
            if let Some(slot) = steps.get(at) {
                slot.store(newest, Relaxed);
            }
            None
        });
    }

    /// Takes back what the click did, leaving nothing to undo or redo.
    fn take_back(&self, cx: &Cx<'_>) {
        let steps = self.0.clone();
        cx.work(move |session, _, _| {
            let [before, after] = [0, 1].map(|at| steps.get(at).map_or(0, |step| step.swap(0, Relaxed)));
            let newest = session.doc().ok().and_then(|doc| doc.history.undo.last()).map(|step| step.step);
            if after != before && newest == Some(after) {
                if let Err(error) = session.execute("edit.undo", &json!({})) {
                    return Some(glyphcraft_kit::plain(&error));
                }
                if let Ok(doc) = session.doc_mut() {
                    doc.history.redo.pop();
                }
            }
            None
        });
    }
}

/// One palette of the answer.
struct Palette {
    /// Its name in the font, or its number.
    name: Label<'static>,
    light: bool,
    dark: bool,
    colors: Vec<Rgba>,
}

/// The palettes that apply, and how to write to them.
struct Palettes<'a> {
    all: Vec<Palette>,
    /// The name of each color, empty for none.
    names: Vec<String>,
    /// The one that shows.
    at: usize,
    /// The master whose own palettes these are.
    master: Option<&'a str>,
}

impl Palettes<'_> {
    /// `params` for the palettes that show: naming a master that has none of its own would give it some.
    fn to(&self, mut params: Value) -> Value {
        if let (Some(master), Some(map)) = (self.master, params.as_object_mut()) {
            map.insert("master".to_owned(), Value::from(master));
        }
        params
    }
}

impl Part for Color {
    fn show(&mut self, ui: &mut egui::Ui, cx: &Cx<'_>) {
        if cx.doc().is_none() {
            return;
        }
        let question = cx.master().map_or_else(|| json!({}), |master| json!({"master": master}));
        let Some(answer) = self.asked.get(ui, cx, "colorPalette.list", &question) else { return };
        let all = read(&answer.value);
        let own = (answer.value["source"].as_str() == Some("master")).then(|| answer.value["master"].as_str()).flatten();
        let names = answer.value["names"].as_array().into_iter().flatten().map(|name| name.as_str().unwrap_or_default().to_owned()).collect();
        let at = cx.stand.color_palette.min(all.len().saturating_sub(1));
        let palettes = Palettes { all, names, at, master: own };
        if !ui.input(|input| input.pointer.any_down()) {
            self.held = palettes.all.get(at).map(|palette| palette.colors.clone()).unwrap_or_default();
        }

        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        let goes = Goes::of(cx);
        let held = front::Palette { colors: &self.held, names: &palettes.names, master: own };
        let used = self.front.show(ui, cx, &goes, &held);
        rule(ui);
        let foot = size::foot() + 1.0;
        let room = (ui.available_height() - foot).max(size::control() * 3.0);
        // With nothing selected a click in the list only chooses the color.
        let painted = goes.selected().filter(|selected| !selected.whole);
        let used = used.filter(|_| painted.is_some());
        let chosen = self.list.show(ui, cx, &palettes, (painted, used), room);
        if let Some(at) = chosen.used {
            self.painted.note(cx, 0);
            match &goes {
                Goes::To(selected) if !selected.whole => self.front.use_color(cx, selected, at, None),
                Goes::To(_) => {}
                Goes::Lacks(lacking) => lacking.fill(cx, at),
                Goes::No(why) => cx.say(why.as_str()),
            }
            self.painted.note(cx, 1);
        }
        if chosen.opened {
            self.painted.take_back(cx);
        }
        if let Some((pointer, row)) = chosen.dropped
            && let Some(selected) = goes.selected()
            && let Some(offset) = self.front.on_bar(pointer)
        {
            self.front.drop_color(cx, selected, offset, row);
        }
        self.foot(ui, cx, &palettes, used, painted);
    }
}

impl Color {
    /// List or grid, a new color, and the chosen one away.
    fn foot(&mut self, ui: &mut egui::Ui, cx: &Cx<'_>, palettes: &Palettes<'_>, used: Option<usize>, selected: Option<&Selected>) {
        rule(ui);
        ui.allocate_ui_with_layout(vec2(ui.available_width(), size::foot()), way::from_end(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.add_space(gap::xs());
            // Rename, order, and the light and dark background of the palette that shows.
            menu_button(ui, "more", "Palette Menu", !palettes.all.is_empty(), |ui| self.list.menu(ui, cx, palettes, palettes.at));
            let row = used.or(self.list.chosen).filter(|at| *at < self.held.len());
            if icon_button(ui, "trash", "Remove Color", row.is_some())
                && let Some(row) = row
            {
                cx.run("colorPalette.removeColor", palettes.to(json!({"index": row})));
                self.list.chosen = None;
            }
            if icon_button(ui, "plus", "Add Color", true) {
                // Black would show nothing on a letter: a color the palette hasn't got, with its picker open.
                let params = palettes.to(json!({"color": hex(unused(&self.held))}));
                match selected {
                    Some(selected) => {
                        let add = json!({"command": "colorPalette.addColor", "params": params});
                        self.front.use_color(cx, selected, self.held.len(), Some(add));
                    }
                    None => cx.run("colorPalette.addColor", params),
                }
                self.list.add(palettes.at, self.held.len());
            }
            ui.add_space(gap::s());
            if icon_toggle(ui, "view-grid", "Grid", self.list.grid) {
                self.list.grid = true;
            }
            if icon_toggle(ui, "view-list", "List", !self.list.grid) {
                self.list.grid = false;
            }
        });
    }
}

/// A color that is none of `colors`.
fn unused(colors: &[Rgba]) -> Rgba {
    const FIRST: [Rgba; 8] = [
        [230, 57, 70, 255],
        [29, 122, 243, 255],
        [46, 160, 67, 255],
        [245, 166, 35, 255],
        [142, 68, 173, 255],
        [0, 150, 167, 255],
        [233, 30, 140, 255],
        [141, 90, 60, 255],
    ];
    // Past the usual ones, shades that step through the range; one of any `colors.len() + 1` of them is free.
    let shade = |at: usize| {
        let [_, _, high, low] = u32::try_from(at).unwrap_or(0).wrapping_mul(0x9E37_79B9).to_be_bytes();
        [high, low, 160, 255]
    };
    FIRST.into_iter().chain((1..=colors.len().saturating_add(1)).map(shade)).find(|color| !colors.contains(color)).unwrap_or(FIRST[0])
}

/// A line across the panel.
fn rule(ui: &mut egui::Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), egui::Sense::hover());
    ui.painter().rect_filled(rect, 0.0, Look::of(ui).line);
}

fn read(answer: &Value) -> Vec<Palette> {
    let list = |key: &str| answer[key].as_array().map(Vec::as_slice).unwrap_or_default();
    let told = list("info");
    list("palettes")
        .iter()
        .enumerate()
        .map(|(at, colors)| {
            let info = told.get(at);
            let flag = |key: &str| info.is_some_and(|info| info[key].as_bool() == Some(true));
            Palette {
                name: info
                    .and_then(|info| info["name"].as_str())
                    .map_or_else(|| fill!("Palette {number}", number = at + 1), |name| own(name.to_owned())),
                light: flag("light"),
                dark: flag("dark"),
                colors: colors.as_array().into_iter().flatten().filter_map(Value::as_str).map(parse).collect(),
            }
        })
        .collect()
}
