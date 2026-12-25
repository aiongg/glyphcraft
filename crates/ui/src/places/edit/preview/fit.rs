//! Letters fitted to pixels by their hinting, for the preview as pixels.
//!
//! A font of the letters that show and nothing else is built in memory, as the hinting tool does for one letter
//! (`canvas/hinting/pixels.rs`), so its cost does not grow with the font. It is built once nothing changed for a moment,
//! never while one drags; until then, and for a font without hinting, the letters show as they are drawn.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;
use std::time::Duration;

use glyphcraft_engine::compile::{self, Flavour, Options};
use glyphcraft_engine::guard::catch_panic;
use glyphcraft_engine::hinting::imported::{ImportedProgram, imported_program};
use glyphcraft_engine::hinting::tt_instructions;
use glyphcraft_engine::model::{Font, Glyph, GlyphTable, Target};
use glyphcraft_geom::BezPath;
use glyphcraft_model::axes;
use glyphcraft_render::hinted::{HintedRenderer, Intent};

use super::super::lay::Laid;
use super::page::fresh;
use crate::canvas::hinting::pixels;
use crate::places::PlaceCx;
use crate::places::shared::store::WeightKey;
use crate::places::shared::weights::Weight;

/// Seconds without a change before the font is built.
const REST: f64 = 0.3;
/// Most letters it has, and most weights.
const MAX_LETTERS: usize = 200;
const MAX_WEIGHTS: usize = 8;

/// The letters that show, by their weight: each line has that of its own place on the axes.
type Wanted = BTreeMap<WeightKey, (Weight, BTreeSet<Arc<str>>)>;

#[derive(Default)]
pub struct Fit {
    /// The page the letters were read from.
    page: u64,
    font: Option<Arc<Font>>,
    wanted: Wanted,
    /// When to build.
    due: Option<f64>,
    built: BTreeMap<WeightKey, Small>,
    /// Differs for all that was ever built.
    pub turn: u64,
}

/// A weight with the letters that show.
struct Small {
    places: HashMap<String, u32>,
    renderer: HintedRenderer,
}

impl Fit {
    /// Brings the letters in step with the page `turn`.
    pub fn follow(&mut self, turn: u64, laid: &Laid, ctx: &egui::Context, cx: &mut PlaceCx<'_>) {
        let now = ctx.input(|i| i.time);
        if self.page != turn {
            self.page = turn;
            let mut wanted = Wanted::new();
            for line in &laid.lines {
                let Some(weight) = line.view.weight() else { continue };
                let names = line.letters.iter().filter(|letter| letter.missing.is_none()).map(|letter| Arc::clone(&letter.name));
                wanted.entry(line.view.key()).or_insert_with(|| (weight.clone(), BTreeSet::new())).1.extend(names);
            }
            let font = &cx.view.doc.font;
            if wanted != self.wanted || !self.font.as_ref().is_some_and(|f| Arc::ptr_eq(f, font)) {
                self.font = Some(Arc::clone(font));
                self.wanted = wanted;
                self.built.clear();
                self.turn = fresh();
                self.due = Some(now + REST);
            }
        }
        let Some(due) = self.due else { return };
        if due > now {
            ctx.request_repaint_after(Duration::from_secs_f64((due - now).min(REST) + 0.01));
            return;
        }
        self.due = None;
        self.build(cx);
        self.turn = fresh();
    }

    fn build(&mut self, cx: &mut PlaceCx<'_>) {
        if self.wanted.len() > MAX_WEIGHTS || self.wanted.values().any(|(_, names)| names.len() > MAX_LETTERS) {
            return;
        }
        let font = Arc::clone(&cx.view.doc.font);
        let options = Options { skip_features: true, ..pixels::options(&cx.old_window().session) };
        for (at, (weight, names)) in &self.wanted {
            let Some(target) = target(&font, weight) else { continue };
            if let Ok(Some(small)) = catch_panic(|| Small::of(&font, &target, names, &options)) {
                self.built.insert(at.clone(), small);
            }
        }
    }

    /// The letter `name` at a weight, fitted to `size` pixels per em: in pixels, up from its origin.
    pub fn letter(&self, weight: &WeightKey, name: &str, size: u16) -> Option<BezPath> {
        let small = self.built.get(weight)?;
        let outline = small.renderer.outline(*small.places.get(name)?, size).ok()?;
        outline.hinted.then_some(outline.path)
    }
}

/// The weight as a compile takes it. One that nobody drew is an instance of the font.
fn target(font: &Font, weight: &Weight) -> Option<Target> {
    if let Some(master) = &weight.drawn {
        return Some(Target::Master(master.clone()));
    }
    let there = |location: &[f64]| weight.location.iter().enumerate().all(|(i, v)| (axes::design_value(location, i) - v).abs() < 1e-6);
    font.instances.iter().position(|i| i.kind.is_none() && there(&i.location.in_order(&font.axes))).map(Target::Instance)
}

fn is_hinted(glyph: &Glyph) -> bool {
    glyph
        .layers
        .iter()
        .any(|layer| !matches!(imported_program(layer), ImportedProgram::Absent) || tt_instructions(layer).is_ok_and(|list| !list.is_empty()))
}

impl Small {
    /// `None` where no letter has hinting, or the font cannot be built.
    fn of(font: &Font, target: &Target, names: &BTreeSet<Arc<str>>, options: &Options) -> Option<Small> {
        let mut wanted: BTreeSet<String> = BTreeSet::new();
        for name in names {
            wanted.extend(pixels::glyph_closure(font, name).ok()?);
        }
        let glyphs: Vec<Arc<Glyph>> = font.glyphs.iter().filter(|glyph| wanted.contains(&glyph.name)).cloned().collect();
        if !glyphs.iter().any(|glyph| is_hinted(glyph)) {
            return None;
        }
        let mut small = font.clone();
        small.glyphs = GlyphTable::from_glyphs(glyphs);
        let compiled = compile::compile(&small, target, Flavour::TrueType, options).ok()?;
        let places = compiled.glyph_order.into_iter().zip(0..).collect();
        let renderer = HintedRenderer::new(compiled.bytes.into(), Intent::Grayscale).ok()?;
        Some(Small { places, renderer })
    }
}
