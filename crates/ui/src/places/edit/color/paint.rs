//! The color drawings of letters, kept while the letter, its parts and the colors stay the same.
//!
//! What a letter draws comes from the engine ([`content`]), as in the old window; the palette and the text color are those
//! of Edit. Between two drawings the engine blends the color layers; where it can't, the letter is black.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use egui::Color32;
use glyphcraft_engine::Session;
use glyphcraft_engine::color::AssetStore;
use glyphcraft_engine::color::layers::{self as kinds, ColorLayerKind, GlyphColor, glyph_color};
use glyphcraft_engine::color::palette::{self, PaletteInfo};
use glyphcraft_engine::interp_cache::SessionInterpExt as _;
use glyphcraft_model::{Font, Glyph, Layer};

use crate::canvas::color::{ColorArt, ColorFiles, Mode, Sources, cell_color, cell_mode, content, has_color, stamp, swatch};
use crate::places::shared::store::Parts;
use crate::places::shared::weights;

/// Most letters kept at a weight; past it they are found again.
const MAX_KEPT: usize = 20_000;
/// Most places between the drawings whose letters are kept.
const MAX_PLACES: usize = 64;
/// Letters blended at once.
const BATCH: usize = 400;

/// How letters are painted.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Setting {
    /// The palette somebody chose; without one each drawing shows the palette of its own for what it stands on
    /// ([`shown_palette`]).
    pub palette: Option<usize>,
    /// The text color.
    pub ink: Color32,
    pub dark: bool,
}

/// The palette that shows of `count` palettes that `info` describes: the chosen one, else on a dark background the first
/// for dark backgrounds, else the first.
pub fn shown_palette(info: &[PaletteInfo], count: usize, chosen: Option<usize>, dark: bool) -> usize {
    let for_dark = || info.iter().position(|p| p.dark).filter(|_| dark);
    chosen.or_else(for_dark).unwrap_or(0).min(count.saturating_sub(1))
}

/// [`shown_palette`] of the palettes that apply to `master`.
fn palette_of(font: &Font, master: &str, setting: Setting) -> usize {
    let info = palette::stored(font, Some(master)).ok().flatten().map(palette::palette_info).unwrap_or_default();
    let count = palette::read(font, Some(master)).map_or(0, |p| p.palettes().len());
    shown_palette(&info, count, setting.palette, setting.dark)
}

struct Kept {
    /// The turn it was last found right in.
    turn: u64,
    made_of: Parts,
    art: Option<Arc<ColorArt>>,
}

impl Kept {
    /// Whether it is still what `font` has, at `turn`.
    fn stands(&mut self, font: &Font, turn: u64) -> bool {
        if self.turn != turn && !self.made_of.stand_in(font) {
            return false;
        }
        self.turn = turn;
        true
    }

    fn new(font: &Font, glyph: &Arc<Glyph>, turn: u64, art: Option<Arc<ColorArt>>) -> Kept {
        Kept { turn, made_of: Parts::of(font, glyph), art }
    }
}

/// The color drawings of letters at one place of the axes.
#[derive(Default)]
pub struct Letters(HashMap<Arc<str>, Kept>);

impl Letters {
    pub fn art(&self, name: &str) -> Option<&ColorArt> {
        self.0.get(name)?.art.as_deref()
    }
}

/// The letters of a weight.
struct Weight {
    turn: u64,
    mode: Mode,
    /// What [`stamp`] says of its palettes.
    stamp: u64,
    palette: usize,
    letters: Letters,
    /// Color layers, each by itself, by their letter and their id: the layers of two letters may have the same id.
    alone: HashMap<(String, String), Kept>,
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
    /// The state of the image and SVG files ([`crate::places::shared::doc::Doc::files`]).
    beside: u64,
    /// Counts the changes of the font, of the setting and of the files.
    turn: u64,
    weights: HashMap<String, Weight>,
    /// The letters between the drawings, by the bits of their place on the axes.
    between: HashMap<Vec<u64>, Letters>,
    held: Option<(HeldKey, Option<Arc<ColorArt>>)>,
}

impl Art {
    /// Before letters are asked for in a pass.
    pub fn begin(&mut self, doc: u64, font: &Arc<Font>, beside: u64, setting: Setting) {
        self.files.follow(Some(doc));
        if (self.setting, self.beside) != (Some(setting), beside) {
            (self.setting, self.beside) = (Some(setting), beside);
            self.weights.clear();
            self.between.clear();
            self.turn += 1;
        }
        if !self.font.as_ref().is_some_and(|f| Arc::ptr_eq(f, font)) {
            // The palettes stand in the info of the font or of its weights.
            let same = |f: &Arc<Font>| Arc::ptr_eq(&f.masters, &font.masters) && Arc::ptr_eq(&f.info, &font.info) && f.axes.shares(&font.axes);
            if !self.font.as_ref().is_some_and(same) {
                self.between.clear();
            }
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
        let palette = palette_of(font, master, setting);
        let same = |w: &Weight| w.mode == mode && w.stamp == stamp && w.palette == palette;
        let before = self.weights.remove(master).filter(|w| same(w) && w.letters.0.len() + w.alone.len() < MAX_KEPT);
        let (letters, alone) = before.map(|w| (w.letters, w.alone)).unwrap_or_default();
        self.weights.insert(master.to_string(), Weight { turn: self.turn, mode, stamp, palette, letters, alone });
    }

    /// Finds the color drawing of a letter at a weight.
    pub fn letter(&mut self, name: &Arc<str>, master: &str, assets: &dyn AssetStore) {
        let (Some(font), Some(setting)) = (self.font.clone(), self.setting) else { return };
        self.weigh(&font, setting, master);
        let turn = self.turn;
        let files = &mut self.files;
        let Some(weight) = self.weights.get_mut(master) else { return };
        let Some(glyph) = font.glyph(name).filter(|glyph| has_color(&font, glyph, &weight.mode)) else {
            weight.letters.0.remove(name);
            return;
        };
        if weight.letters.0.get_mut(name).is_some_and(|kept| kept.stands(&font, turn)) {
            return;
        }
        let mut sources = Sources { assets, files, text: swatch::text(setting.ink), palette: weight.palette };
        let art = cell_color(&font, glyph, &weight.mode, &mut sources);
        weight.letters.0.insert(Arc::clone(name), Kept::new(&font, glyph, turn, art));
    }

    /// Finds the color drawings of letters at `location`, between the drawings, as `session` blends them.
    pub fn between(&mut self, names: &[Arc<str>], location: &[f64], session: &mut Session, assets: &dyn AssetStore) {
        let (Some(font), Some(setting)) = (self.font.clone(), self.setting) else { return };
        let place = bits(location);
        if self.between.len() >= MAX_PLACES && !self.between.contains_key(&place) {
            self.between.clear();
        }
        let turn = self.turn;
        let letters = self.between.entry(place).or_default();
        let mut wanted: Vec<String> = Vec::new();
        for name in names {
            let Some(glyph) = font.glyph(name).filter(|glyph| glyph_color(glyph) != GlyphColor::None) else {
                letters.0.remove(name);
                continue;
            };
            if !letters.0.get_mut(name).is_some_and(|kept| kept.stands(&font, turn)) && !wanted.contains(&glyph.name) {
                wanted.push(glyph.name.clone());
            }
        }
        for batch in wanted.chunks(BATCH) {
            let all = session.location_color_view(location, batch).ok();
            for name in batch {
                // One letter that does not blend must not keep the others from showing.
                let view = all.clone().or_else(|| session.location_color_view(location, std::slice::from_ref(name)).ok());
                let art = view.and_then(|view| {
                    let master = view.masters.first()?.id.clone();
                    let text = swatch::text(setting.ink);
                    let mut sources = Sources { assets, files: &mut self.files, text, palette: palette_of(&view, &master, setting) };
                    cell_color(&view, view.glyph(name)?, &Mode::Layers { master, kind: ColorLayerKind::FullColor }, &mut sources)
                });
                if let Some(glyph) = font.glyph(name) {
                    letters.0.insert(name.as_str().into(), Kept::new(&font, glyph, turn, art));
                }
            }
        }
    }

    /// The drawings that [`Art::letter`] or [`Art::between`] found at a weight.
    pub fn at(&self, weight: &weights::Weight) -> Option<&Letters> {
        match &weight.drawn {
            Some(master) => self.weights.get(master).map(|w| &w.letters),
            None => self.between.get(&bits(&weight.location)),
        }
    }

    /// Counts what the drawings are made from: the font, the setting and the files.
    pub fn turn(&self) -> u64 {
        self.turn
    }

    /// The color drawing of `glyph`, a glyph of the font with something taken out of it, which nobody else shows. It is not kept.
    pub fn changed(&mut self, glyph: &Glyph, master: &str, assets: &dyn AssetStore) -> Option<Arc<ColorArt>> {
        let (font, setting) = (self.font.clone()?, self.setting?);
        self.weigh(&font, setting, master);
        let weight = self.weights.get(master)?;
        let mut sources = Sources { assets, files: &mut self.files, text: swatch::text(setting.ink), palette: weight.palette };
        cell_color(&font, glyph, &weight.mode, &mut sources)
    }

    /// What the color layer `layer` of the held letter draws by itself.
    pub fn alone(&mut self, glyph: &Arc<Glyph>, master: &str, layer: &Layer, assets: &dyn AssetStore) -> Option<Arc<ColorArt>> {
        let (font, setting) = (self.font.clone()?, self.setting?);
        let kind = kinds::kind(layer)?;
        self.weigh(&font, setting, master);
        let turn = self.turn;
        let files = &mut self.files;
        let weight = self.weights.get_mut(master)?;
        let key = (glyph.name.clone(), layer.id.clone());
        if let Some(kept) = weight.alone.get_mut(&key)
            && kept.stands(&font, turn)
        {
            return kept.art.clone();
        }
        let mut only = Glyph::clone(glyph);
        only.layers.retain(|l| l.id == layer.id || kinds::kind(l).is_none());
        let mode = Mode::Layers { master: master.to_string(), kind };
        let mut sources = Sources { assets, files, text: swatch::text(setting.ink), palette: weight.palette };
        let found = content(&font, &only, &mode, Some(layer), &mut sources).filter(|c| !c.is_empty());
        let art = found.map(|c| Arc::new(ColorArt::new(c)));
        weight.alone.insert(key, Kept::new(&font, glyph, turn, art.clone()));
        art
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
        if has_color(&font, glyph, &mode) {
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

/// A place on the axes as a key.
fn bits(location: &[f64]) -> Vec<u64> {
    location.iter().map(|v| v.to_bits()).collect()
}
