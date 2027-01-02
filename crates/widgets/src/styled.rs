//! What a preview shows: letters at the master of their line, at an instance, in every instance, or where axis sliders
//! stand; with black and white swapped, upside down, blurred, or in
//! pixels. What is chosen changes the preview alone, never the font.

use std::collections::{BTreeSet, HashMap};
use std::f32::consts::TAU;
use std::rc::Rc;

use egui::{Color32, Painter, Pos2, Ui, vec2};
use glyphcraft_geom::Affine;
use glyphcraft_kit::controls::{Slide, field_row, icon_toggle, pick, pick_parted, slider_in_row};
use glyphcraft_kit::engine::DocState;
use glyphcraft_kit::letters::{BezPath, fill};
use glyphcraft_kit::state::Features;
use glyphcraft_kit::tongue::{Label, own, t};
use glyphcraft_kit::{Cx, Now, Value, fill, json};

use crate::Asked;
use crate::color_letters::{ColorLetters, Way};
use crate::fields::Combo;
use crate::pixels::{self, Grid, Of};

/// The size that is as large as fits.
const FIT: &str = "Fit";
const SIZES_OFFERED: [u16; 8] = [12, 18, 24, 36, 48, 72, 144, 288];
/// The least and the most points of a size.
const SMALLEST: f32 = 6.0;
const LARGEST: f32 = 2000.0;
/// The most instances shown side by side.
const MOST: usize = 64;
/// How far a blurred letter spreads, as a share of the em.
const BLUR: f32 = 0.022;
/// How much one of the thirteen copies of a blurred letter covers.
const FAINT: f32 = 0.13;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shows {
    #[default]
    Master,
    /// By its place in the font.
    Instance(usize),
    /// One letter in every instance.
    All,
    Sliders,
}

/// One letter of a line, in font units.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub glyph: String,
    pub x: f64,
    /// How far above the baseline it stands.
    pub y: f64,
    pub advance: f64,
    /// Which of the styles it is drawn in: only *All Styles* has more than one.
    style: usize,
}

/// A line of text that a preview shows.
pub struct Text<'a> {
    /// The glyphs that are seen.
    pub shown: &'a [&'a str],
    /// The glyphs that were typed, and the features they are set with.
    pub typed: &'a [String],
    pub features: &'a Features,
    pub right_to_left: bool,
    /// Figures and words of the other direction keep their order.
    pub mixed: bool,
}

/// The outlines of some letters at one location.
#[derive(Default)]
struct Style {
    asked: Asked,
    from: Option<Rc<Value>>,
    paths: HashMap<String, (f64, BezPath)>,
}

impl Style {
    /// Asks for the letters at `location`, and reads the answer once.
    fn read(&mut self, ui: &Ui, cx: &Cx<'_>, names: &BTreeSet<&str>, location: &Value) {
        let question = json!({ "glyphs": names, "location": location });
        let Some(answer) = self.asked.get(ui, cx, "font.glyphOutlines", &question) else { return };
        if self.from.as_ref().is_some_and(|from| Rc::ptr_eq(from, &answer.value)) {
            return;
        }
        let glyphs = answer["glyphs"].as_array().into_iter().flatten();
        let path = |glyph: &Value| {
            let outline = BezPath::from_svg(glyph["outline"].as_str()?).ok()?;
            Some((glyph["name"].as_str()?.to_owned(), (glyph["width"].as_f64()?, outline)))
        };
        self.paths = glyphs.filter_map(path).collect();
        self.from = Some(answer.value);
    }
}

/// What was chosen for a preview, to begin another one with.
#[derive(Clone)]
pub struct Choices {
    shows: Shows,
    sliders: Vec<f64>,
    swapped: bool,
    turned: bool,
    blurred: bool,
    palette: usize,
    size: Option<f32>,
    grid: Grid,
}

#[derive(Default)]
pub struct Styled {
    pub shows: Shows,
    /// Where each slider stands.
    sliders: Vec<f64>,
    pub swapped: bool,
    pub turned: bool,
    pub blurred: bool,
    /// The size of one em in points; none: as large as fits the room.
    pub size: Option<f32>,
    /// How letters are shown in pixels.
    pub grid: Grid,
    line: Asked,
    styles: Vec<Style>,
    /// The palette of the color letters.
    palette: usize,
    palettes: Asked,
    colors: ColorLetters,
    /// The palette chosen in Color when it was last looked at.
    followed: usize,
    /// The palette shown is made for dark backgrounds only.
    dark: bool,
}

/// The instances a preview offers, by their place in the font.
fn instances(doc: &DocState) -> impl Iterator<Item = (usize, &glyphcraft_kit::engine::model::Instance)> {
    doc.font.instances.iter().enumerate().filter(|(_, instance)| instance.visible && instance.kind.as_deref() != Some("variable"))
}

fn located(doc: &DocState, values: &[f64]) -> Value {
    let by_tag: HashMap<&str, f64> = doc.font.axes.iter().zip(values).map(|(axis, value)| (axis.tag.as_str(), *value)).collect();
    json!(by_tag)
}

impl Styled {
    pub fn choices(&self) -> Choices {
        let Styled { shows, ref sliders, swapped, turned, blurred, palette, size, grid, .. } = *self;
        Choices { shows, sliders: sliders.clone(), swapped, turned, blurred, palette, size, grid }
    }

    pub fn begin_with(&mut self, choices: Choices) {
        let Choices { shows, sliders, swapped, turned, blurred, palette, size, grid } = choices;
        (self.shows, self.sliders, self.swapped, self.turned, self.blurred, self.palette) = (shows, sliders, swapped, turned, blurred, palette);
        (self.size, self.grid) = (size, grid);
    }

    /// The list of what can be shown; `all`: also one letter in every instance.
    pub fn choose(&mut self, ui: &mut Ui, doc: &DocState, all: bool, width: f32) {
        let mut choices: Vec<(Shows, Label<'_>)> = vec![(Shows::Master, "This Master".into())];
        choices.extend(instances(doc).map(|(at, instance)| (Shows::Instance(at), own(&instance.name))));
        // A line after the master, and one after the instances.
        let mut lines = vec![1];
        if choices.len() > 1 {
            lines.push(choices.len());
        }
        if all && choices.len() > 2 {
            choices.push((Shows::All, "All Instances".into()));
        }
        if !doc.font.axes.is_empty() {
            choices.push((Shows::Sliders, "Axis Sliders".into()));
        }
        let now = choices.iter().position(|(shows, _)| *shows == self.shows);
        if now.is_none() {
            self.shows = Shows::Master;
        }
        let names: Vec<Label<'_>> = choices.iter().map(|(_, name)| name.clone()).collect();
        if let Some((shows, _)) = pick_parted(ui, "Preview Shows", now.unwrap_or(0), &names, &lines, width).and_then(|at| choices.get(at)) {
            self.shows = *shows;
        }
    }

    /// Takes the palette chosen in Color, and notes whether it is one for dark backgrounds.
    pub fn follow_palette(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        if cx.stand.color_palette != self.followed {
            (self.palette, self.followed) = (cx.stand.color_palette, cx.stand.color_palette);
        }
        let Some(master) = cx.master() else { return };
        let Some(answer) = self.palettes.get(ui, cx, "colorPalette.list", &json!({ "master": master })) else { return };
        let info = answer["info"].as_array().and_then(|all| all.get(self.palette.min(all.len().saturating_sub(1))));
        let flag = |key: &str| info.is_some_and(|info| info[key].as_bool() == Some(true));
        self.dark = flag("dark") && !flag("light");
    }

    /// Which palette the color letters take their colors from, in a font with several. Letters between the masters are in one
    /// color.
    pub fn choose_palette(&mut self, ui: &mut Ui, cx: &Cx<'_>, width: f32) {
        let Some(master) = cx.master().filter(|_| self.of_master()) else { return };
        let Some(answer) = self.palettes.get(ui, cx, "colorPalette.list", &json!({ "master": master })) else { return };
        let named = |(at, info): (usize, &Value)| match info["name"].as_str() {
            Some(name) => own(name.to_owned()),
            None => fill!("Palette {n}", n = at + 1),
        };
        let names: Vec<Label<'_>> = answer["info"].as_array().into_iter().flatten().enumerate().map(named).collect();
        self.palette = self.palette.min(names.len().saturating_sub(1));
        if names.len() > 1
            && let Some(palette) = pick(ui, "Palette", self.palette, &names, width)
        {
            self.palette = palette;
        }
    }

    /// How large the letters are: in pixels, with the hints in a menu `hints` wide, or fitted to the room, or a number of points that is typed or picked.
    pub fn choose_size(&mut self, ui: &mut Ui, cx: &Cx<'_>, width: f32, hints: f32) {
        if cx.is_on(pixels::SWITCH) {
            self.grid.choose(ui, hints);
            return;
        }
        let now = self.size.map_or_else(|| t(FIT).to_owned(), |size| format!("{size} pt"));
        let usual: Vec<String> = std::iter::once(t(FIT).to_owned()).chain(SIZES_OFFERED.iter().map(|size| format!("{size} pt"))).collect();
        let Some(typed) = Combo::new("Preview Size", Some(&now), &usual).hands_back().show(ui, width) else { return };
        let typed = typed.trim();
        if typed.is_empty() || typed.eq_ignore_ascii_case(FIT) || typed == t(FIT) {
            self.size = None;
        } else if let Ok(size) = typed.trim_end_matches("pt").trim().replace(',', ".").parse::<f32>()
            && size.is_finite()
        {
            self.size = Some(size.clamp(SMALLEST, LARGEST));
        }
    }

    /// The ways to look at the letters.
    pub fn looks(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        for (icon, name, on) in [
            ("swap", "Black and White Swapped", &mut self.swapped),
            ("upside-down", "Upside Down", &mut self.turned),
            ("blur", "Blur", &mut self.blurred),
        ] {
            if icon_toggle(ui, icon, name, *on) {
                *on = !*on;
            }
        }
        pixels::toggle(ui, cx);
    }

    /// The style of a letter of the line; `master` is that of its line.
    pub fn style_of(&self, doc: &DocState, master: &str, item: &Item) -> Of {
        match self.shows {
            Shows::Master => Of::Master(master.to_owned(), None),
            Shows::Instance(at) => Of::Instance(at),
            Shows::All => Of::Instance(instances(doc).nth(item.style).map_or(usize::MAX, |(at, _)| at)),
            Shows::Sliders => Of::Place(self.sliders.clone()),
        }
    }

    /// Where a letter is painted, and how much each copy covers: a blurred one is made of faint copies around its place, so
    /// that its edges run out.
    pub fn copies(&self, at: Pos2, em: f32) -> Vec<(Pos2, f32)> {
        if !self.blurred {
            return vec![(at, 1.0)];
        }
        let around = |step: usize| {
            let angle = TAU * step as f32 / 12.0;
            let far = em * BLUR * if step.is_multiple_of(2) { 1.0 } else { 0.5 };
            (at + vec2(angle.cos(), angle.sin()) * far, FAINT)
        };
        std::iter::once((at, FAINT)).chain((0..12).map(around)).collect()
    }

    /// A slider for each axis, from the smallest to the largest value of the masters. They begin where `master` stands.
    pub fn axes(&mut self, ui: &mut Ui, doc: &DocState, master: &str) {
        self.fit(doc, master);
        let places: Vec<Vec<f64>> = doc.font.masters.iter().map(|master| master.location.in_order(&doc.font.axes).into_owned()).collect();
        for (at, (axis, value)) in doc.font.axes.iter().zip(&mut self.sliders).enumerate() {
            if axis.hidden {
                continue;
            }
            let values = places.iter().filter_map(|place| place.get(at).copied()).filter(|value| value.is_finite());
            let (low, high) = values.fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), value| (low.min(value), high.max(value)));
            if low >= high {
                continue;
            }
            for slide in field_row(ui, own(&axis.name), |ui| slider_in_row(ui, own(&axis.name), Now::One(Some(*value)), low..=high, true)) {
                match slide {
                    // A drag gives whole numbers where the axis is long enough; a typed value stays.
                    Slide::To(to) => *value = if high - low >= 10.0 { to.round() } else { to }.clamp(low, high),
                    Slide::Set(to) => *value = to.clamp(low, high),
                    _ => {}
                }
            }
        }
    }

    /// Sliders of another font's axes are set anew.
    fn fit(&mut self, doc: &DocState, master: &str) {
        if self.sliders.len() != doc.font.axes.len() {
            self.sliders = doc.font.master(master).ok().map(|master| master.location.in_order(&doc.font.axes).into_owned()).unwrap_or_default();
            self.sliders.resize(doc.font.axes.len(), 0.0);
        }
    }

    /// Whether the letters are those of the master, which the window keeps: their places are the caller's to give.
    pub fn of_master(&self) -> bool {
        self.shows == Shows::Master
    }

    /// The letters with their places between the masters; `current` is the one that *All Styles* is about. `None`
    /// until the engine has answered.
    pub fn line(&mut self, ui: &Ui, cx: &Cx<'_>, doc: &DocState, master: &str, text: &Text<'_>, current: Option<&str>) -> Option<Vec<Item>> {
        self.fit(doc, master);
        let places: Vec<Vec<f64>> = match self.shows {
            Shows::Master => return None,
            Shows::Instance(at) => vec![doc.font.instances.get(at)?.location.in_order(&doc.font.axes).into_owned()],
            Shows::Sliders => vec![self.sliders.clone()],
            Shows::All => instances(doc).take(MOST).map(|(_, instance)| instance.location.in_order(&doc.font.axes).into_owned()).collect(),
        };
        self.styles.resize_with(places.len(), Style::default);
        let names: BTreeSet<&str> = if self.shows == Shows::All { current.into_iter().collect() } else { text.shown.iter().copied().collect() };
        if names.is_empty() {
            return None;
        }
        for (style, place) in self.styles.iter_mut().zip(&places) {
            style.read(ui, cx, &names, &located(doc, place));
        }
        if self.shows == Shows::All {
            let mut x = 0.0;
            let mut items = Vec::with_capacity(places.len());
            for (at, style) in self.styles.iter().enumerate() {
                let Some((advance, _)) = current.and_then(|current| style.paths.get(current)) else { continue };
                items.push(Item { glyph: current?.to_owned(), x, y: 0.0, advance: *advance, style: at });
                x += advance;
            }
            return Some(items);
        }
        let (script, language) = text.features.language.clone().unzip();
        let mut question = json!({ "glyphs": text.typed, "features": text.features.on, "script": script, "language": language,
            "direction": if text.right_to_left { "rtl" } else { "ltr" }, "bidi": text.mixed });
        // An instance has accents and features of its own.
        let place = match self.shows {
            Shows::Instance(at) => ("instance", json!(at)),
            _ => ("location", located(doc, places.first()?)),
        };
        if let Some(question) = question.as_object_mut() {
            question.insert(place.0.to_owned(), place.1);
        }
        let answer = self.line.get(ui, cx, "preview.line", &question)?;
        let item = |item: &Value| {
            let of = |key: &str| item[key].as_f64();
            Some(Item { glyph: item["glyph"].as_str()?.to_owned(), x: of("x")?, y: of("y").unwrap_or(0.0), advance: of("advance")?, style: 0 })
        };
        Some(answer["items"].as_array()?.iter().filter_map(item).collect())
    }

    /// Whether the engine has answered and the letter has no drawing here: its masters don't match.
    pub fn fails(&self, glyph: &str) -> bool {
        !self.of_master()
            && self.shows != Shows::All
            && self.styles.first().is_some_and(|style| style.from.is_some() && !style.paths.contains_key(glyph))
    }

    /// The colors of the ground and of the letters.
    pub fn colors(&self, paper: Color32, ink: Color32) -> (Color32, Color32) {
        // A dark palette stands on the darker of the two.
        let turned = self.dark && egui::Rgba::from(paper).intensity() > egui::Rgba::from(ink).intensity();
        if self.swapped != turned { (ink, paper) } else { (paper, ink) }
    }

    /// Paints a letter whose origin is at `at`; `master` for one the window keeps.
    #[allow(clippy::too_many_arguments)]
    pub fn paint(&self, painter: &Painter, cx: &Cx<'_>, doc: &DocState, master: &str, item: &Item, at: Pos2, scale: f32, ink: Color32) {
        let em = f32::from(doc.font.units_per_em.max(1)) * scale;
        let copies = self.copies(at, em);
        let own = self.of_master();
        let way = Way { palette: self.palette, text: ink, upside_down: self.turned };
        if own && self.colors.paint(painter, doc, (&item.glyph, master), scale, &way, &copies) {
            return;
        }
        if own && !self.turned && !self.blurred {
            cx.letters.paint(painter, doc, &item.glyph, master, at, scale, ink);
            return;
        }
        let kept = own.then(|| cx.letters.outline(doc, &item.glyph, master)).flatten();
        let between = || self.styles.get(item.style)?.paths.get(&item.glyph).map(|(_, path)| path);
        let Some(path) = kept.as_deref().or_else(between) else { return };
        let turned;
        let path = if self.turned {
            turned = Affine::scale(-1.0) * path.clone();
            &turned
        } else {
            path
        };
        for (at, share) in copies {
            fill(painter, path, at, scale, if self.blurred { ink.gamma_multiply(share) } else { ink });
        }
    }
}

impl Item {
    /// A letter of the master, at a place the caller knows.
    pub fn of_master(glyph: String, (x, y): (f64, f64), advance: f64) -> Item {
        Item { glyph, x, y, advance, style: 0 }
    }
}
