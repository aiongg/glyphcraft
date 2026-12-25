//! The panel Palettes (card C2): the colors of a color font. The palettes are the font's, or those of the weight one works at
//! when it has its own. The one that is chosen here is the one the letters show.

use std::cell::Cell;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, WordSet as _};
use egui::{Align2, Rect, Ui, pos2, vec2};
use glyphcraft_engine::color::Rgba;
use glyphcraft_engine::color::palette::{self, PaletteInfo};
use glyphcraft_engine::font_changes::FontChange;
use glyphcraft_model::Font;
use serde_json::json;

use super::super::Edit;
use super::super::color::{Scheme, popover};
use super::super::frame::panels::{Body, PanelDef, Stands};
use crate::app::carry::{moves_rows, row_in};
use crate::canvas::color::swatch;
use crate::places::PlaceCx;
use crate::places::kit::panel::{self, Button, Choice, HeadIcon, List, MenuRow, Row, RowTurn, Section, Segment, Turn, follow};
use crate::places::kit::{self, Icon, Way};
use crate::places::tokens::{Look, font, part};
use crate::places::used::{self, Thing};

pub const DEF: PanelDef =
    PanelDef::new("edit.palettes", |w| &w.edit_palettes, |w| &w.edit_palettes_for, "swatches", Stands::Dock, Body::Own(show)).menu(rows, picked);

craft::ui::words! {
    /// The words of the panel Palettes.
    pub struct PalettesWords {
        palette: "glyphcraftEditPalettes.palette" = "Palette";
        new_palette: "glyphcraftEditPalettes.newPalette" = "New Palette";
        /// A palette without a name of its own.
        numbered: template "glyphcraftEditPalettes.numbered" = "Palette {number}";
        any: "glyphcraftEditPalettes.any" = "Any";
        light: "glyphcraftEditPalettes.light" = "Light";
        dark: "glyphcraftEditPalettes.dark" = "Dark";
        /// A color without a name of its own.
        color: "glyphcraftEditPalettes.color" = "Color";
        edit_color: "glyphcraftEditPalettes.editColor" = "Edit Color";
        /// What one can put into the list while it is empty.
        colors: "glyphcraftEditPalettes.colors" = "Colors";
        add_color: "glyphcraftEditPalettes.addColor" = "Add Color";
        duplicate_palette: "glyphcraftEditPalettes.duplicatePalette" = "Duplicate Palette";
        delete_color: "glyphcraftEditPalettes.deleteColor" = "Delete Color";
        rename_palette: "glyphcraftEditPalettes.renamePalette" = "Rename Palette";
        dark_palette: "glyphcraftEditPalettes.darkPalette" = "Generate Dark Palette";
        delete_palette: "glyphcraftEditPalettes.deletePalette" = "Delete Palette";
    }
}

/// The rows of the panel's menu.
const RENAME: &str = "rename";
const DARK: &str = "dark";
const DELETE: &str = "delete";

/// What the panel keeps from pass to pass.
#[derive(Default)]
pub struct State {
    /// The palettes of the last pass, for the panel's menu.
    scheme: Option<Scheme>,
    /// The row that is selected. One that was just added may still be on its way: it is the one after the last.
    on: Option<usize>,
    /// The row whose color is edited.
    open: Option<usize>,
    /// The palette that is renamed, and whether its field had the keyboard yet.
    renaming: Option<(usize, bool)>,
}

impl State {
    /// The colors and the palettes go along with their places in the lists, which are those of the weight that has its own.
    pub(in crate::places::edit) fn carry(&mut self, change: &FontChange) {
        let none = self.on.or(self.open).is_none() && self.renaming.is_none();
        let Some(scheme) = self.scheme.as_ref().filter(|_| !none && moves_rows(change)) else { return };
        let [old, new] = [&change.before, &change.after].map(|font| Lists::of(font, scheme.own.as_deref()));
        let row = |row: usize| {
            let came = row == old.colors.len() && new.colors.len() == old.colors.len() + 1;
            if came { Some(row) } else { row_in(change, &old.colors, &new.colors, row) }
        };
        self.on = self.on.and_then(row);
        self.open = self.open.and_then(row);
        self.renaming = self.renaming.and_then(|(palette, held)| Some((row_in(change, &old.palettes, &new.palettes, palette)?, held)));
    }
}

/// What tells the rows of the panel apart.
struct Lists {
    /// Each color by its name and what it is in every palette.
    colors: Vec<(Option<String>, Vec<Option<Rgba>>)>,
    palettes: Vec<(Vec<Rgba>, Option<PaletteInfo>)>,
}

impl Lists {
    /// Those of `font`, or of its master `own`.
    fn of(font: &Font, own: Option<&str>) -> Lists {
        let palettes = palette::read(font, own).unwrap_or_default();
        let stored = palette::stored(font, own).ok().flatten();
        let mut names = stored.map(|value| palette::color_names(value, palettes.rows())).unwrap_or_default().into_iter();
        let mut info = stored.map(palette::palette_info).unwrap_or_default().into_iter();
        let color = |row| (0..palettes.palettes().len()).map(|nth| palettes.get(nth, row)).collect();
        let colors = (0..palettes.rows()).map(|row| (names.next().flatten(), color(row))).collect();
        let palettes = palettes.palettes().iter().map(|colors| (colors.clone(), info.next())).collect();
        Lists { colors, palettes }
    }
}

/// The backgrounds a palette is meant for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ground {
    Any,
    Light,
    Dark,
}

impl Ground {
    /// As `colorPalette.setPalette` takes it.
    fn id(self) -> &'static str {
        match self {
            Ground::Any => "any",
            Ground::Light => "light",
            Ground::Dark => "dark",
        }
    }

    fn of(scheme: &Scheme) -> Ground {
        match scheme.info.get(scheme.shown).map(|info| (info.light, info.dark)) {
            Some((true, false)) => Ground::Light,
            Some((false, true)) => Ground::Dark,
            _ => Ground::Any,
        }
    }
}

/// What was done in the body.
enum Act {
    Show(usize),
    Ground(Ground),
    Rename(String),
    /// The renaming is over without another name.
    Keep,
    On(usize),
    Color(u16, Turn<Rgba>),
}

/// The color in the row `row` of the palette that shows, for the key Delete.
fn thing(scheme: &Scheme, row: Option<usize>) -> Thing {
    Thing::of((scheme.shown, row))
}

fn count(scheme: &Scheme) -> usize {
    scheme.palettes.palettes().len()
}

fn show(edit: &mut Edit, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
    let words = Env::of(ui).words::<PalettesWords>();
    let scheme = edit.canvas.layers.color.palettes_here(cx, Look::of(ui));
    let state = &mut edit.panels.palettes;
    let own = |scheme: &Option<Scheme>| scheme.as_ref().and_then(|scheme| scheme.own.clone());
    if own(&state.scheme) != own(&scheme) {
        // The rows are those of other palettes: of a weight that has its own, or of the font.
        *state = State::default();
    }
    state.scheme.clone_from(&scheme);
    let Some(scheme) = scheme else { return };
    let lines = scheme.palettes.rows();
    let on = state.on.filter(|row| *row < lines);
    state.open = state.open.filter(|row| *row < lines);
    state.renaming = state.renaming.filter(|(palette, _)| *palette == scheme.shown && *palette < count(&scheme));

    let ((acts, first), pressed) = panel::body_and_foot(
        ui,
        "edit.palettes",
        |ui| {
            let mut acts = Vec::new();
            ui.add_space(part::M);
            if count(&scheme) == 0 {
                let first = Section::bare(ui, "palettes.none", |ui| {
                    let rect = panel::one(ui);
                    Button::new(words.new_palette.as_str()).show(ui, rect).clicked()
                });
                return (acts, first);
            }
            Section::bare(ui, "palettes.which", |ui| which(ui, &scheme, &mut state.renaming, &words, &mut acts));
            Section::bare(ui, "palettes.colors", |ui| colors(ui, &scheme, (on, &mut state.open), &words, &mut acts));
            (acts, false)
        },
        |ui| {
            let left = vec![
                HeadIcon::new("add", Icon::Plus, words.add_color.as_str()),
                HeadIcon::new("copy", Icon::Copy, words.duplicate_palette.as_str()).off(count(&scheme) == 0),
            ];
            let right =
                vec![HeadIcon::new("delete", Icon::Trash, words.delete_color.as_str()).key("Del").off(on.is_none()).deletes(thing(&scheme, on))];
            panel::foot(ui, left, right)
        },
    );

    let shown = scheme.shown;
    for act in acts {
        match act {
            Act::Show(palette) => edit.canvas.layers.color.show_palette(palette),
            Act::Ground(ground) => {
                // A window in dark colors begins with the first dark palette: another mark is not to change which one shows.
                edit.canvas.layers.color.show_palette(shown);
                cx.run("colorPalette.setPalette", scheme.params(json!({ "palette": shown, "background": ground.id() })));
            }
            Act::Rename(name) => {
                state.renaming = None;
                cx.run("colorPalette.setPalette", scheme.params(json!({ "palette": shown, "name": name })));
            }
            Act::Keep => state.renaming = None,
            Act::On(row) => state.on = Some(row),
            Act::Color(row, turn) => {
                let set = |color: Rgba| scheme.params(json!({ "palette": shown, "index": row, "color": color.hex() }));
                follow(cx, PalettesWords::english().edit_color.as_str(), turn, |color| CommandRef::with_params("colorPalette.setColor", set(color)));
            }
        }
    }
    // The first color makes the first palette.
    match pressed.or(first.then_some("add")) {
        Some("add") => {
            state.on = Some(lines);
            cx.run("colorPalette.addColor", scheme.params(json!({ "color": swatch::first(lines).hex() })));
        }
        Some("copy") => {
            edit.canvas.layers.color.show_palette(count(&scheme));
            cx.run("colorPalette.addPalette", scheme.params(json!({ "copyFrom": shown })));
        }
        Some("delete") => {
            if let Some(row) = on {
                state.open = None;
                cx.run("colorPalette.removeColor", scheme.params(json!({ "index": row })));
            }
        }
        _ => {}
    }
}

/// The name of the palette `nth`.
fn name_of(scheme: &Scheme, nth: usize, words: &PalettesWords) -> String {
    let own = scheme.info.get(nth).and_then(|info| info.name.clone());
    own.unwrap_or_else(|| words.numbered.fill(&[("number", (nth + 1).to_string().as_str())]))
}

/// The palette that shows, or the field for its new name, and the backgrounds it is for.
fn which(ui: &mut Ui, scheme: &Scheme, renaming: &mut Option<(usize, bool)>, words: &PalettesWords, acts: &mut Vec<Act>) {
    let rect = panel::one(ui);
    if let Some((palette, held)) = renaming {
        let id = ui.scope_id().with(("palettes.name", *palette));
        let now = name_of(scheme, *palette, words);
        let out = kit::typed(ui, rect, id, words.rename_palette.as_str(), &now, "", !*held);
        let over = out.escaped || (*held && !out.has_focus) || (out.has_focus && kit::typing_ended(ui.ctx()));
        // The menu one came from takes the keyboard away once more.
        *held |= out.has_focus && !kit::menu_left(ui.ctx());
        if let Some(name) = out.entered {
            acts.push(Act::Rename(name.trim().to_string()));
        } else if over {
            acts.push(Act::Keep);
        }
    } else {
        let choices: Vec<Choice<usize>> = (0..count(scheme)).map(|nth| Choice::new(nth, name_of(scheme, nth, words))).collect();
        if let Some(palette) = List::new(words.palette.as_str(), Some(&scheme.shown), &choices).show(ui, rect) {
            acts.push(Act::Show(palette));
        }
    }
    let grounds = [(Ground::Any, &words.any), (Ground::Light, &words.light), (Ground::Dark, &words.dark)];
    let grounds = grounds.map(|(ground, name)| Segment::words(ground, name.as_str()));
    let rect = panel::one(ui);
    if let Some(ground) = panel::segments(ui, rect, Some(Ground::of(scheme)), &grounds) {
        acts.push(Act::Ground(ground));
    }
}

/// `#RRGGBB` without its sign, and how opaque a color is that lets something through.
fn code(color: Rgba) -> String {
    let code = format!("{:02X}{:02X}{:02X}", color.r, color.g, color.b);
    if color.a == u8::MAX { code } else { format!("{code}  {:.0} %", f32::from(color.a) / f32::from(u8::MAX) * 100.0) }
}

/// The colors of the palette that shows. Only the rows one sees are drawn: a palette can have thousands.
fn colors(ui: &mut Ui, scheme: &Scheme, (on, open): (Option<usize>, &mut Option<usize>), words: &PalettesWords, acts: &mut Vec<Act>) {
    let colors = scheme.palettes.palette(scheme.shown).unwrap_or_default();
    if colors.is_empty() {
        panel::empty(ui, words.colors.as_str());
        return;
    }
    let look = Look::of(ui);
    let last = colors.len().saturating_sub(1).to_string();
    let number = kit::lay(ui.painter(), &last, font(part::TEXT), look.quiet).size().x.max(part::L);
    panel::list(ui, |ui| {
        let (top, high, seen) = (ui.cursor().top(), part::row(), ui.clip_rect());
        let above = colors.iter().enumerate().take_while(|(nth, _)| top + (*nth + 1) as f32 * high < seen.top()).count();
        let shows = |nth: usize| top + nth as f32 * high <= seen.bottom();
        ui.allocate_space(vec2(ui.available_width(), above as f32 * high));
        let mut drawn = above;
        for (nth, color) in colors.iter().enumerate().skip(above).take_while(|(nth, _)| shows(*nth)) {
            drawn += 1;
            color_row(ui, (nth, *color, number), scheme, (on, &mut *open), words, acts);
        }
        ui.allocate_space(vec2(ui.available_width(), colors.len().saturating_sub(drawn) as f32 * high));
    });
}

/// One color: its number, in a column `number` wide, its swatch, its name and its code.
fn color_row(
    ui: &mut Ui,
    (nth, color, number): (usize, Rgba, f32),
    scheme: &Scheme,
    (on, open): (Option<usize>, &mut Option<usize>),
    words: &PalettesWords,
    acts: &mut Vec<Act>,
) {
    let look = Look::of(ui);
    let name = scheme.names.get(nth).cloned().flatten().unwrap_or_else(|| words.color.as_str().to_string());
    let code = code(color);
    let place = Cell::new(Rect::NOTHING);
    let paint = |ui: &Ui, rect: Rect| {
        place.set(rect);
        let way = Way::of(rect);
        kit::say(ui, way.pos(rect.left_center()), way.anchor(Align2::LEFT_CENTER), &nth.to_string(), font(part::TEXT), look.quiet);
    };
    let row = Row::new(("palettes.color", nth), &name).quiet(&code).on(on == Some(nth)).paint(number + part::S + part::SWATCH, &paint);
    let turn = row.show(ui).1;
    if turn.is_some() {
        acts.push(Act::On(nth));
    }
    if matches!(turn, Some(RowTurn::Press(_) | RowTurn::Open)) {
        used::picks(ui.ctx(), thing(scheme, Some(nth)));
    }
    if turn == Some(RowTurn::Open) {
        *open = Some(nth);
    }
    let at = place.get();
    let at = Way::of(at).rect(Rect::from_min_max(pos2(at.right() - part::SWATCH, at.top()), at.max));
    let shade = swatch::shade(color);
    let button = panel::salted(ui, ("palettes.swatch", nth), |ui| panel::swatch(ui, at, words.edit_color.as_str(), shade, false));
    if button.clicked() {
        acts.push(Act::On(nth));
        used::picks(ui.ctx(), thing(scheme, Some(nth)));
        *open = (*open != Some(nth)).then_some(nth);
    }
    let Ok(row) = u16::try_from(nth) else { return };
    if *open == Some(nth) {
        let mut stays = true;
        let turns = popover::of_row(ui, &button, &mut stays, row, color);
        acts.extend(turns.into_iter().map(|turn| Act::Color(row, turn)));
        if !stays {
            *open = None;
        }
    }
}

/// The rows behind the three dots.
fn rows(edit: &Edit, ui: &Ui) -> Vec<MenuRow> {
    let words = Env::of(ui).words::<PalettesWords>();
    let count = edit.panels.palettes.scheme.as_ref().map_or(0, count);
    vec![
        MenuRow::new(RENAME, words.rename_palette.as_str()).off(count == 0),
        MenuRow::new(DARK, words.dark_palette.as_str()).off(count == 0),
        MenuRow::new(DELETE, words.delete_palette.as_str()).off(count < 2),
    ]
}

fn picked(edit: &mut Edit, row: &'static str, cx: &mut PlaceCx<'_>) {
    let state = &mut edit.panels.palettes;
    let Some(scheme) = &state.scheme else { return };
    let shown = scheme.shown;
    match row {
        RENAME => state.renaming = Some((shown, false)),
        DARK => {
            edit.canvas.layers.color.show_palette(count(scheme));
            cx.run("color.generateDarkPalette", scheme.params(json!({ "palette": shown })));
        }
        DELETE => {
            edit.canvas.layers.color.show_palette(shown.saturating_sub(1));
            cx.run("colorPalette.removePalette", scheme.params(json!({ "palette": shown })));
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use glyphcraft_engine::Session;
    use serde_json::Value;

    use super::*;

    /// The color that is selected and the palette that is renamed stay the same ones while others are removed, made or changed, also by
    /// Undo; they are let go of when they are gone.
    #[test]
    fn the_rows_stay_with_their_colors_and_palettes() {
        let undo = || ("edit.undo", json!({}));
        let color_goes = |row: usize| ("colorPalette.removeColor", json!({"index": row}));
        let another = |row: usize| ("colorPalette.setColor", json!({"palette": 0, "index": row, "color": "#123456"}));
        let palette_goes = |palette: usize| ("colorPalette.removePalette", json!({"palette": palette}));
        let new_color = ("colorPalette.addColor", json!({"color": "#FFFFFF"}));
        type Steps = Vec<(&'static str, Value)>;
        let cases: [(Steps, Option<usize>, Option<usize>); 9] = [
            (vec![color_goes(0)], Some(0), Some(1)),
            (vec![color_goes(0), undo()], Some(1), Some(1)),
            (vec![color_goes(2)], Some(1), Some(1)),
            (vec![color_goes(1)], None, Some(1)),
            (vec![color_goes(1), undo()], None, Some(1)),
            (vec![another(1)], Some(1), Some(1)),
            (vec![new_color], Some(1), Some(1)),
            (vec![palette_goes(0)], Some(1), Some(0)),
            (vec![palette_goes(1)], Some(1), None),
        ];
        for (steps, color, renamed) in cases {
            let mut s = Session::with_document();
            for colors in ["#110000", "#220000", "#330000"] {
                s.execute("colorPalette.addColor", &json!({"color": colors})).unwrap();
            }
            for palette in [1, 2] {
                s.execute("colorPalette.addPalette", &json!({})).unwrap();
                s.execute("colorPalette.setColor", &json!({"palette": palette, "index": 0, "color": format!("#0000{palette}0")})).unwrap();
            }
            let palettes = palette::read(s.font().unwrap(), None).unwrap();
            let scheme = Scheme { palettes: palettes.into(), info: Vec::new().into(), names: Vec::new().into(), shown: 0, own: None };
            let mut state = State { scheme: Some(scheme), on: Some(1), open: Some(1), renaming: Some((1, true)) };
            s.report_font_changes();
            for (id, params) in &steps {
                s.execute(id, params).unwrap();
            }
            s.take_font_changes().iter().for_each(|change| state.carry(change));
            assert_eq!((state.on, state.open), (color, color), "{steps:?}");
            assert_eq!(state.renaming, renamed.map(|palette| (palette, true)), "{steps:?}");
        }
    }
}
