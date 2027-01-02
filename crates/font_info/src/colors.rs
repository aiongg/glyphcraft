//! 16.1.4: the format an export writes its colors in, and the palette an SVG table has.

use egui::Ui;
use glyphcraft_kit::controls::pick;
use glyphcraft_kit::engine::color::export::{
    COLOR_LAYERS_TO_COLR, COLOR_LAYERS_TO_SVG, COLOR_PALETTE_FOR_SVG, EXPORT_COLR_TABLE, EXPORT_SBIX_TABLE, EXPORT_SVG_TABLE, MASTER_COLOR,
    has_color_layers,
};
use glyphcraft_kit::engine::model::{Font, Instance, Params, param_flag};
use glyphcraft_kit::{Cx, Label, Value, fill, json, own};
use glyphcraft_widgets::Asked;
use glyphcraft_widgets::fields::SEVERAL;
use glyphcraft_widgets::form::row;

use crate::exports::{part, places_of};
use crate::sheet::{Hand, batch, row_step};

const AS_IN_EXPORT: usize = 0;
const COLR: usize = 1;
const SVG: usize = 2;
const BOTH: usize = 3;
const NONE: usize = 4;
const CHOICES: [&str; 5] = ["As in the Export Window", "COLR", "SVG", "Both", "None"];
/// The entries a choice is made of.
const ENTRIES: [&str; 5] = [COLOR_LAYERS_TO_SVG, COLOR_LAYERS_TO_COLR, EXPORT_COLR_TABLE, EXPORT_SVG_TABLE, EXPORT_SBIX_TABLE];

#[derive(Default)]
pub struct Colors {
    /// Whether the font has colors, for one state of it.
    colored: Option<(u64, u64, bool)>,
    palettes: Asked,
}

impl Colors {
    /// The section of the chosen exports, for a font with colors. Gives the entries that stand in it.
    pub fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, of: &Value, font: &Font, chosen: &[&Instance]) -> &'static [&'static str] {
        let mut seen = chosen.iter().map(|export| choice(&export.params));
        let first = seen.next().unwrap_or(AS_IN_EXPORT);
        let same = seen.all(|other| other == first);
        if same && first == AS_IN_EXPORT && !self.has_colors(cx, font) {
            return &[];
        }
        let with_svg = same && [SVG, BOTH].contains(&first);
        part(ui, "Color", |_| {});
        {
            row(ui, "Color", |ui| {
                let mut choices: Vec<Label<'_>> = CHOICES.map(Label::from).to_vec();
                let now = if same { first } else { choices.len() };
                if !same {
                    choices.push(SEVERAL.into());
                }
                if let Some(which) = pick(ui, "Color", now, &choices, 220.0).filter(|which| *which != now && *which < CHOICES.len()) {
                    choose(cx, hand, of, which);
                }
            });
            if with_svg {
                self.palette(ui, cx, hand, of, chosen);
            }
        }
        // With None, the entry for pictures made of pixels says what the menu says.
        let none = chosen.iter().all(|export| choice(&export.params) == NONE);
        let all =
            const { &[COLOR_LAYERS_TO_SVG, COLOR_LAYERS_TO_COLR, EXPORT_COLR_TABLE, EXPORT_SVG_TABLE, COLOR_PALETTE_FOR_SVG, EXPORT_SBIX_TABLE] };
        if none { all } else { all.get(..all.len() - 1).unwrap_or_default() }
    }

    fn has_colors(&mut self, cx: &Cx<'_>, font: &Font) -> bool {
        let Some((id, revision)) = cx.doc().map(|doc| (doc.id, doc.revision)) else { return false };
        match self.colored {
            Some((of, at, has)) if (of, at) == (id, revision) => has,
            _ => {
                let has = layered(font) || has_color_layers(font);
                self.colored = Some((id, revision, has));
                has
            }
        }
    }

    fn palette(&self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, of: &Value, chosen: &[&Instance]) {
        let Some(answer) = self.palettes.get(ui, cx, "colorPalette.list", &json!({})) else { return };
        let info = answer.get("info").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
        let count = answer.get("palettes").and_then(Value::as_array).map_or(0, Vec::len);
        if count < 2 {
            return;
        }
        let name = |at: usize| match info.get(at).and_then(|palette| palette.get("name")?.as_str()) {
            Some(name) => own(name),
            None => fill!("Palette {number}", number = at.saturating_add(1)),
        };
        let mut names: Vec<Label<'_>> = (0..count).map(name).collect();
        let stated =
            |export: &&Instance| export.params.get(COLOR_PALETTE_FOR_SVG).and_then(|value| value.as_num()).map_or(0.0, |number| number.as_f64());
        let mut seen = chosen.iter().map(stated);
        let first = seen.next().unwrap_or(0.0);
        let same = seen.all(|other| other == first);
        let now = (0..count).find(|at| same && *at as f64 == first).unwrap_or_else(|| {
            names.push(if same { fill!("Palette {number} is missing", number = first + 1.0) } else { SEVERAL.into() });
            count
        });
        row(ui, "Palette for SVG", |ui| {
            let Some(which) = pick(ui, "Palette for SVG", now, &names, 220.0).filter(|which| *which != now && *which < count) else {
                return;
            };
            let of = places_of(of);
            hand.work(cx, move |session| {
                let step = |at: &usize| row_step("instance", &json!(at), COLOR_PALETTE_FOR_SVG, json!({"kind": "value", "value": which}));
                batch(session, "Palette for SVG", of.iter().map(step).collect())
            });
        });
    }
}

/// Whether the font has a master for each color.
fn layered(font: &Font) -> bool {
    font.masters.iter().any(|master| master.params.get(MASTER_COLOR).is_some())
}

/// What the entries of an export come to.
fn choice(params: &Params) -> usize {
    let flag = |name: &str| params.get(name).and_then(param_flag);
    let (layers, colr, svg) = (flag(COLOR_LAYERS_TO_SVG), flag(EXPORT_COLR_TABLE), flag(EXPORT_SVG_TABLE));
    if layers.or(colr).or(svg).or(flag(COLOR_LAYERS_TO_COLR)).is_none() {
        return AS_IN_EXPORT;
    }
    match (colr.unwrap_or(true), layers.unwrap_or(false) && svg.unwrap_or(true)) {
        (true, false) => COLR,
        (false, true) => SVG,
        (true, true) => BOTH,
        (false, false) => NONE,
    }
}

fn choose(cx: &Cx<'_>, hand: &Hand, of: &Value, which: usize) {
    let of = places_of(of);
    hand.work(cx, move |session| {
        let font = session.font().map_err(|e| glyphcraft_kit::plain(&e))?;
        let (colr, svg) = ([COLR, BOTH].contains(&which), [SVG, BOTH].contains(&which));
        let layered = layered(font);
        let mut steps = Vec::new();
        for (at, export) in of.iter().filter_map(|at| Some((json!(at), font.instances.get(*at)?))) {
            for key in ENTRIES {
                let there = export.params.0.iter().find(|param| param.name == key);
                let value = match key {
                    _ if which == AS_IN_EXPORT => None,
                    COLOR_LAYERS_TO_SVG | EXPORT_SVG_TABLE => Some(svg),
                    EXPORT_COLR_TABLE => Some(colr),
                    COLOR_LAYERS_TO_COLR => layered.then_some(colr),
                    // Pictures made of pixels go only with None.
                    _ => (which == NONE).then_some(false),
                };
                // An entry for pictures that a person made themselves stays.
                let own = key == EXPORT_SBIX_TABLE && choice(&export.params) != NONE;
                if let Some(on) = value {
                    steps.push(row_step("instance", &at, key, json!({"kind": "value", "value": on})));
                    if there.is_some_and(|param| param.disabled) {
                        steps.push(row_step("instance", &at, key, json!({"kind": "enabled", "value": true})));
                    }
                } else if there.is_some() && !own {
                    steps.push(row_step("instance", &at, key, json!({"kind": "remove"})));
                }
            }
        }
        batch(session, "Color of the Export", steps)
    });
}
