//! 15.6 Letters as the pixels of a small size, with the hints an export writes: a font of these letters alone is compiled beside
//! the window, and every letter of it drawn once in each size, onto one sheet.

use glyphcraft_kit::unsorted;
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};

use egui::{Color32, ColorImage, Mesh, Pos2, Rect, TextureHandle, TextureOptions, Ui, pos2, vec2};
use glyphcraft_engine_base::cmd::compile::{self, Container, Dest, FontSource, Job, Report, Request, Sink};
use glyphcraft_kit::Cx;
use glyphcraft_kit::controls::icon_toggle;
use glyphcraft_kit::engine::compile::{Flavour, HintingOptions, Options};
use glyphcraft_kit::engine::hinting::imported::{self, ImportedProgram};
use glyphcraft_kit::engine::hinting::tt::has_tt_instructions;
use glyphcraft_kit::engine::model::{Font, Glyph, GlyphTable, Instance, MAX_COMPONENT_DEPTH, Shape, Target, corner};
use glyphcraft_kit::engine::{Session, external_autohint};
use glyphcraft_kit::menu::{menu_check, menu_line, menu_words};
use glyphcraft_render::hinted::{HintedRenderer, Intent};

use crate::beside::Beside;
use crate::fields::Num;

/// The row and the button that show pixels.
pub const SWITCH: &str = "view.show-pixels";
/// The pixels of an em.
const LEAST: u16 = 4;
const MOST: u16 = 400;
/// The sizes that are usual, for the lines under the chosen one.
const USUAL: [u16; 30] = [4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 16, 18, 20, 22, 24, 28, 32, 36, 40, 48, 56, 64, 72, 96, 128, 192, 256, 320, 400];
/// The sizes under each other.
pub const LINES: usize = 6;
/// The most glyphs of one preview font, with their components.
const MOST_GLYPHS: usize = 2_000;
/// The width of a sheet, and its greatest height.
const WIDE: usize = 1024;
const HIGH: usize = 8192;

/// Whose hints the letters have.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Hints {
    #[default]
    Ttf,
    Otf,
    None,
}

/// How letters are shown in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grid {
    /// The pixels of an em.
    pub size: u16,
    pub hints: Hints,
    pub way: Intent,
    /// How many points of the screen one pixel is wide.
    pub larger: u8,
}

impl Default for Grid {
    fn default() -> Grid {
        Grid { size: 12, hints: Hints::Ttf, way: Intent::Grayscale, larger: 2 }
    }
}

const HINTS: [(Hints, &str); 3] = [(Hints::Ttf, "TTF"), (Hints::Otf, "OTF"), (Hints::None, "No Hints")];
const WAYS: [(Intent, &str); 3] = [(Intent::Grayscale, "Grayscale"), (Intent::GdiClearType, "ClearType"), (Intent::DirectWrite, "DirectWrite")];
const LARGER: [(u8, &str); 3] = [(1, "1×"), (2, "2×"), (4, "4×")];

/// The rows of one group of the menu.
fn group<T: Copy + PartialEq>(ui: &mut Ui, choices: &[(T, &str)], now: &mut T) {
    for (choice, name) in choices {
        if menu_check(ui, unsorted(*name), Some(*choice == *now)) {
            *now = *choice;
        }
    }
}

impl Grid {
    /// The size, and beside it the hints, the display mode and the enlargement.
    pub fn choose(&mut self, ui: &mut Ui, width: f32) {
        let field = Num::new("Pixels per Em", f64::from(self.size)).decimals(0).between(f64::from(LEAST), f64::from(MOST)).unit("px");
        if let Some(size) = field.tip("Pixels per Em").hands_back().show(ui, 72.0) {
            self.size = (size.round() as u16).clamp(LEAST, MOST);
        }
        fn name<T: PartialEq>(choices: &[(T, &'static str)], now: &T) -> &'static str {
            choices.iter().find(|(choice, _)| choice == now).map_or("", |(_, name)| name)
        }
        let words = format!("{}, {}", name(&HINTS, &self.hints), name(&WAYS, &self.way));
        menu_words(ui, "Hints and Display Mode", unsorted(&words), width, |ui| {
            group(ui, &HINTS, &mut self.hints);
            menu_line(ui);
            group(ui, &WAYS, &mut self.way);
            menu_line(ui);
            group(ui, &LARGER, &mut self.larger);
        });
    }

    /// The chosen size and the usual ones after it.
    pub fn sizes(&self) -> impl Iterator<Item = u16> + use<> {
        let first = self.size;
        std::iter::once(first).chain(USUAL.into_iter().filter(move |size| *size > first)).take(LINES)
    }
}

/// The button of the switch.
pub fn toggle(ui: &mut Ui, cx: &Cx<'_>) {
    if icon_toggle(ui, "pixels", "Pixels", cx.is_on(SWITCH)) {
        cx.row(SWITCH);
    }
}

/// The style letters are drawn in.
#[derive(Clone, Debug, PartialEq)]
pub enum Of {
    /// A master; with a layer, this one stands in for the drawing of the master.
    Master(String, Option<String>),
    /// An instance, by its place in the font.
    Instance(usize),
    /// A place between the masters, a number for each axis.
    Place(Vec<f64>),
}

/// Glyphs in one style.
#[derive(Clone, Debug, PartialEq)]
pub struct Want {
    pub of: Of,
    pub glyphs: BTreeSet<String>,
}

/// A letter on the sheet, and where it stands: in pixels from its origin, upwards.
#[derive(Clone, Copy, Debug)]
pub struct Picture {
    part: Rect,
    left: f32,
    top: f32,
    wide: f32,
    high: f32,
}

/// The letters of a preview in all of its sizes.
#[derive(Default)]
pub struct Sheet {
    pub sizes: Vec<u16>,
    image: Arc<ColorImage>,
    /// By style and size.
    places: HashMap<(usize, u16), HashMap<String, Picture>>,
    /// Why a style has no letters.
    pub fault: Option<String>,
}

impl Sheet {
    pub fn picture(&self, style: usize, size: u16, glyph: &str) -> Option<&Picture> {
        self.places.get(&(style, size))?.get(glyph)
    }
}

/// A preview font with the names of its glyphs, or why there is none.
type Made = Result<(Arc<[u8]>, HashMap<String, u32>), String>;

/// The fonts last compiled, and what they were made of: another size or display mode needs no new ones.
type Fonts = Arc<Mutex<Option<(String, Arc<Vec<Made>>)>>>;

/// The pixels of some letters, with what was worked out last.
#[derive(Default)]
pub struct Pixels {
    work: Beside<Sheet>,
    fonts: Fonts,
    shown: Option<(Rc<Result<Sheet, String>>, TextureHandle)>,
}

impl Pixels {
    /// The letters, or those of a moment ago while they are worked out. `None` before the first ones.
    pub fn show(&mut self, ui: &Ui, cx: &Cx<'_>, wants: Vec<Want>, sizes: Vec<u16>, grid: Grid) -> Option<(&Sheet, &TextureHandle)> {
        let doc = cx.doc()?;
        let of = format!("{} {} {:?} {wants:?}", doc.id, doc.revision, grid.hints);
        let about = format!("{:?} {sizes:?} {of}", grid.way);
        let fonts = Arc::clone(&self.fonts);
        let made = self.work.get(ui, cx, &about, move |session| {
            let kept = fonts.lock().unwrap_or_else(PoisonError::into_inner).clone();
            let made = match kept.filter(|(key, _)| *key == of) {
                Some((_, made)) => made,
                None => {
                    let made: Arc<Vec<Made>> = Arc::new(wants.iter().map(|want| compiled(session, want, grid.hints)).collect());
                    *fonts.lock().unwrap_or_else(PoisonError::into_inner) = Some((of, Arc::clone(&made)));
                    made
                }
            };
            Ok(sheet(&made, &wants, sizes, grid))
        });
        let made = made.or_else(|| self.work.last(cx))?;
        if self.shown.as_ref().is_none_or(|(shown, _)| !Rc::ptr_eq(shown, &made)) {
            let image = made.as_ref().as_ref().ok()?.image.clone();
            let texture = ui.ctx().load_texture("pixels", image, TextureOptions::NEAREST);
            self.shown = Some((made, texture));
        }
        let (shown, texture) = self.shown.as_ref()?;
        Some((shown.as_ref().as_ref().ok()?, texture))
    }
}

/// `glyphs` with every glyph that is a part of one.
fn with_parts(font: &Font, glyphs: &BTreeSet<String>) -> Result<BTreeSet<String>, String> {
    let mut wanted = BTreeSet::new();
    let mut next: Vec<(String, usize)> = glyphs.iter().map(|name| (name.clone(), 0)).chain([(".notdef".to_owned(), 0)]).collect();
    while let Some((name, depth)) = next.pop() {
        if depth > MAX_COMPONENT_DEPTH || wanted.contains(&name) {
            continue;
        }
        let Some(glyph) = font.glyph(&name) else { continue };
        if wanted.len() >= MOST_GLYPHS {
            return Err(format!("More than {MOST_GLYPHS} glyphs are too many for a preview in pixels."));
        }
        for layer in &glyph.layers {
            let parts = layer.shapes.iter().filter_map(|shape| match shape {
                Shape::Component(part) => Some(part.glyph.to_string()),
                _ => None,
            });
            let corners = layer.info.hints.iter().filter_map(|hint| Some(corner::corner_hint(hint).ok()??.name));
            next.extend(parts.chain(corners).map(|part| (part, depth + 1)));
        }
        wanted.insert(name);
    }
    Ok(wanted)
}

/// Whether somebody instructed the letter, or it came with instructions: autohinting would replace them.
fn instructed(glyph: &Glyph) -> bool {
    glyph.layers.iter().any(|layer| has_tt_instructions(layer) || matches!(imported::imported_program(layer), ImportedProgram::Current(_)))
}

/// Puts the drawing of the layer `id` in the place of the master's.
fn stand_in(glyph: &mut Glyph, master: &str, id: &str) {
    let Some(from) = glyph.layers.iter().find(|layer| layer.id == id).cloned() else { return };
    if let Some(own) = glyph.layers.iter_mut().find(|layer| layer.id == master) {
        (own.width, own.shapes, own.anchors) = (from.width, from.shapes.clone(), from.anchors.clone());
        own.info.hints = from.info.hints.clone();
    }
}

/// The font of `want`, as an export of the same kind makes it, but with these glyphs alone and without features.
fn compiled(session: &Session, want: &Want, hints: Hints) -> Made {
    let whole = session.font().map_err(|e| e.to_string())?;
    let wanted = with_parts(whole, &want.glyphs)?;
    let mut font = whole.clone();
    let mut glyphs: Vec<Arc<Glyph>> = whole.glyphs.iter().filter(|glyph| wanted.contains(glyph.name.as_str())).cloned().collect();
    // A letter that is not exported shows its pixels all the same.
    glyphs.iter_mut().filter(|glyph| !glyph.export).for_each(|glyph| Arc::make_mut(glyph).export = true);
    let target = match &want.of {
        Of::Master(master, layer) => {
            if let Some(layer) = layer {
                glyphs.iter_mut().filter(|glyph| want.glyphs.contains(glyph.name.as_str())).for_each(|glyph| {
                    stand_in(Arc::make_mut(glyph), master, layer);
                });
            }
            Target::Master(master.clone())
        }
        Of::Instance(at) => Target::Instance(*at),
        Of::Place(place) => {
            let location = font.axes.at(place.iter().copied());
            let instances = Arc::make_mut(&mut font.instances);
            instances.push(Instance { name: "Pixels".to_owned(), location, ..Instance::default() });
            Target::Instance(instances.len().saturating_sub(1))
        }
    };
    let by_hand = hints == Hints::Ttf && glyphs.iter().any(|glyph| instructed(glyph));
    font.glyphs = GlyphTable::from_glyphs(glyphs);
    let flavour = if hints == Hints::Otf { Flavour::Cff } else { Flavour::TrueType };
    let options = Options {
        hinting: HintingOptions { autohint: hints != Hints::None && !by_hand, ..HintingOptions::default() },
        subroutinize: Some(false),
        skip_features: true,
        ..Options::default()
    };
    let request = Request {
        flavours: vec![flavour],
        containers: vec![Container::Plain],
        options,
        dest: Dest::Memory,
        first_only: false,
        autohinter: external_autohint::trusted(session),
        naming: Default::default(),
        instance_outputs: false,
        strict: false,
    };
    let job = Job { label: "Pixels".to_owned(), source: "pixels", target };
    let mut report = Report::default();
    let mut built = || {
        let mut sink = Sink::new(&request.dest, true, session.export_outside())?;
        let source = FontSource::of(session.doc()?);
        compile::build(&font, source, session.glyph_data()?, std::slice::from_ref(&job), &request, &mut sink, &mut report)?;
        if report.fonts.is_empty() { Err(compile::nothing_built(&report)) } else { Ok(()) }
    };
    built().map_err(|e| e.to_string())?;
    let made = report.fonts.into_iter().next().and_then(|font| {
        let bytes = font.files.into_iter().next()?.data?;
        let names = font.glyph_order.into_iter().zip(0..).collect();
        Some((bytes.into(), names))
    });
    made.ok_or_else(|| "The letters could not be drawn in pixels.".to_owned())
}

/// Draws every letter in every size, one beside the other.
fn sheet(fonts: &[Made], wants: &[Want], sizes: Vec<u16>, grid: Grid) -> Sheet {
    let mut places: HashMap<(usize, u16), HashMap<String, Picture>> = HashMap::new();
    let mut fault = None;
    let mut image: Vec<Color32> = Vec::new();
    // Where the next letter goes, and the end of its row.
    let (mut x, mut y, mut end) = (0, 0, 0);
    for (style, (font, want)) in fonts.iter().zip(wants).enumerate() {
        let drawn = font.as_ref().map_err(Clone::clone).and_then(|(bytes, names)| {
            let renderer = HintedRenderer::new(Arc::clone(bytes), grid.way).map_err(|e| e.to_string())?;
            Ok((if grid.hints == Hints::None { renderer.without_hinting() } else { renderer }, names))
        });
        let (renderer, names) = match drawn {
            Ok(drawn) => drawn,
            Err(e) => {
                fault = fault.or(Some(e));
                continue;
            }
        };
        for &size in &sizes {
            let row = places.entry((style, size)).or_default();
            for glyph in &want.glyphs {
                let Some(made) = names.get(glyph).and_then(|gid| renderer.pixels(*gid, size).ok()) else { continue };
                let (wide, high) = (made.image.width as usize, made.image.height as usize);
                if wide == 0 || high == 0 || wide > WIDE {
                    continue;
                }
                if x + wide > WIDE {
                    (x, y) = (0, end);
                }
                if y + high > HIGH {
                    break;
                }
                end = end.max(y + high);
                image.resize(end * WIDE, Color32::TRANSPARENT);
                for (from, to) in made.image.pixels.chunks_exact(wide * 4).zip(image.chunks_exact_mut(WIDE).skip(y)) {
                    for (from, to) in from.as_chunks::<4>().0.iter().zip(to.iter_mut().skip(x)) {
                        let [.., cover] = *from;
                        *to = Color32::from_rgba_premultiplied(cover, cover, cover, cover);
                    }
                }
                let part = Rect::from_min_size(pos2(x as f32, y as f32), vec2(wide as f32, high as f32));
                row.insert(glyph.clone(), Picture { part, left: made.left as f32, top: made.top as f32, wide: wide as f32, high: high as f32 });
                x += wide;
            }
        }
    }
    let height = end.max(1);
    image.resize(height * WIDE, Color32::TRANSPARENT);
    let (across, down) = (WIDE as f32, height as f32);
    for picture in places.values_mut().flat_map(HashMap::values_mut) {
        let part = picture.part;
        picture.part = Rect::from_min_max(pos2(part.min.x / across, part.min.y / down), pos2(part.max.x / across, part.max.y / down));
    }
    Sheet { sizes, image: Arc::new(ColorImage::new([WIDE, height], image)), places, fault }
}

/// Adds a letter whose origin is at `at`, each pixel `pixel` points wide.
pub fn put(mesh: &mut Mesh, picture: &Picture, at: Pos2, pixel: f32, ink: Color32, upside_down: bool) {
    let (left, top) = (picture.left * pixel, picture.top * pixel);
    let (right, bottom) = (left + picture.wide * pixel, top - picture.high * pixel);
    let part = picture.part;
    if upside_down {
        let turned = Rect { min: part.max, max: part.min };
        mesh.add_rect_with_uv(Rect::from_min_max(pos2(at.x - right, at.y + bottom), pos2(at.x - left, at.y + top)), turned, ink);
    } else {
        mesh.add_rect_with_uv(Rect::from_min_max(pos2(at.x + left, at.y - top), pos2(at.x + right, at.y - bottom)), part, ink);
    }
}
