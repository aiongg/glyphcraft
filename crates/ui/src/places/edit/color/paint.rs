//! The color drawings of letters, kept while the letter, its parts and the colors stay the same.
//!
//! What a letter draws comes from the engine ([`content`]), as in the old window; the palette and the text color are those
//! of Edit. Only letters at a weight somebody drew have one: between two drawings a letter is black.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use egui::Color32;
use glyphcraft_engine::color::AssetStore;
use glyphcraft_engine::color::layers as kinds;
use glyphcraft_engine::color::palette;
use glyphcraft_model::{Font, Glyph, Layer};

use crate::canvas::color::{ColorArt, ColorFiles, Mode, Sources, cell_color, cell_mode, content, has_color, stamp, swatch};
use crate::places::shared::store::parts;

/// Most letters kept at a weight; past it they are found again.
const MAX_KEPT: usize = 20_000;

/// How letters are painted.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Setting {
    pub palette: usize,
    /// The text color.
    pub ink: Color32,
    pub dark: bool,
}

struct Kept {
    /// The turn it was last found right in.
    turn: u64,
    /// The glyph and every glyph it is made of.
    made_of: Vec<Arc<Glyph>>,
    art: Option<Arc<ColorArt>>,
}

/// The letters of a weight.
struct Weight {
    turn: u64,
    mode: Mode,
    /// What [`stamp`] says of its palettes.
    stamp: u64,
    palette: usize,
    letters: HashMap<Arc<str>, Kept>,
}

/// What the held letter was drawn from.
#[derive(PartialEq)]
struct HeldKey {
    turn: u64,
    glyph: String,
    layer: String,
    hidden: HashSet<String>,
}

#[derive(Default)]
pub struct Art {
    files: ColorFiles,
    font: Option<Arc<Font>>,
    setting: Option<Setting>,
    /// Counts the changes of the font and of the setting.
    turn: u64,
    weights: HashMap<String, Weight>,
    held: Option<(HeldKey, Option<Arc<ColorArt>>)>,
}

impl Art {
    /// Before letters are asked for in a pass.
    pub fn begin(&mut self, doc: u64, font: &Arc<Font>, setting: Setting) {
        self.files.follow(Some(doc));
        if self.setting != Some(setting) {
            self.setting = Some(setting);
            self.weights.clear();
            self.turn += 1;
        }
        if !self.font.as_ref().is_some_and(|f| Arc::ptr_eq(f, font)) {
            self.font = Some(Arc::clone(font));
            self.turn += 1;
        }
    }

    /// Brings a weight in step with the font: its letters go when its colors changed.
    fn weigh(&mut self, font: &Font, setting: Setting, master: &str) {
        if self.weights.get(master).is_some_and(|w| w.turn == self.turn) {
            return;
        }
        let (mode, stamp) = (cell_mode(font, master, setting.dark), stamp(font, master));
        let last = palette::read(font, Some(master)).map_or(0, |p| p.palettes().len().saturating_sub(1));
        let before = self.weights.remove(master).filter(|w| w.mode == mode && w.stamp == stamp && w.letters.len() < MAX_KEPT);
        let letters = before.map(|w| w.letters).unwrap_or_default();
        self.weights.insert(master.to_string(), Weight { turn: self.turn, mode, stamp, palette: setting.palette.min(last), letters });
    }

    /// Finds the color drawing of a letter at a weight.
    pub fn letter(&mut self, name: &Arc<str>, master: &str, assets: &dyn AssetStore) {
        let (Some(font), Some(setting)) = (self.font.clone(), self.setting) else { return };
        self.weigh(&font, setting, master);
        let turn = self.turn;
        let files = &mut self.files;
        let Some(weight) = self.weights.get_mut(master) else { return };
        let Some(glyph) = font.glyph(name).filter(|glyph| has_color(glyph, &weight.mode)) else {
            weight.letters.remove(name);
            return;
        };
        if let Some(kept) = weight.letters.get_mut(name) {
            let stands = |g: &Arc<Glyph>| font.glyph(&g.name).is_some_and(|now| Arc::ptr_eq(now, g));
            if kept.turn == turn || kept.made_of.iter().all(stands) {
                kept.turn = turn;
                return;
            }
        }
        let mut made_of = Vec::new();
        parts(&font, glyph, 0, &mut made_of);
        let mut sources = Sources { assets, files, text: swatch::text(setting.ink), palette: weight.palette };
        let art = cell_color(&font, glyph, &weight.mode, &mut sources);
        weight.letters.insert(Arc::clone(name), Kept { turn, made_of, art });
    }

    /// The drawing [`Art::letter`] found.
    pub fn found(&self, name: &str, master: &str) -> Option<&ColorArt> {
        self.weights.get(master)?.letters.get(name)?.art.as_deref()
    }

    /// The held letter as `layer` shows it: a picture layer its picture, any other the letter's colors, without the layers
    /// in `hidden`.
    pub fn held(
        &mut self,
        glyph: &Arc<Glyph>,
        master: &str,
        layer: &Layer,
        hidden: &HashSet<String>,
        assets: &dyn AssetStore,
    ) -> Option<Arc<ColorArt>> {
        let (font, setting) = (self.font.clone()?, self.setting?);
        let key = HeldKey { turn: self.turn, glyph: glyph.name.clone(), layer: layer.id.clone(), hidden: hidden.clone() };
        if let Some((kept, art)) = &self.held
            && *kept == key
        {
            return art.clone();
        }
        self.weigh(&font, setting, master);
        let weight = self.weights.get(master)?;
        let on = kinds::kind(layer);
        let mode = on.map_or_else(|| weight.mode.clone(), |kind| Mode::Layers { master: master.to_string(), kind });
        let mut art = None;
        if has_color(glyph, &mode) {
            let mut shown = Glyph::clone(glyph);
            shown.layers.retain(|l| !hidden.contains(&l.id));
            let mut sources = Sources { assets, files: &mut self.files, text: swatch::text(setting.ink), palette: weight.palette };
            let found = content(&font, &shown, &mode, on.map(|_| layer), &mut sources).filter(|c| !c.is_empty());
            art = found.map(|c| Arc::new(ColorArt::new(c)));
        }
        self.held = Some((key, art.clone()));
        art
    }
}
