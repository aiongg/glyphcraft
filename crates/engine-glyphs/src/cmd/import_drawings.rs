//! File › Import › Outlines with `as`: drawing files that become glyphs of their own, icons or letters, or one that becomes
//! a part of a glyph there is, at a size that suits the font.
//!
//! [`Drawings::read`] reads the files once. [`Settings`] say what becomes of them, [`Drawings::usual`] what they are at the
//! start. [`Drawings::plan`] gives each file its glyph, its code and what stands in the way, [`Outline::fit`] its place in a
//! master. `file.importPlan` tells all of that without a change, `file.importOutlines` carries it out, and a window that
//! shows the files before the import calls the same functions.

pub use super::clipboard::MAX_IMPORT_FILES;

use std::collections::{BTreeMap, HashMap, HashSet};

use glyphcraft_geom::{Affine, BezPath, Rect, Shape as _, round_to_grid};
use glyphcraft_io_svg::glyph_name_for_file;
use glyphcraft_model::glyphdata::{GlyphData, validate};
use glyphcraft_model::{Dimension, Font, Glyph, Layer, LayerSide, MAX_NAME_LEN, Master, Metrics, Path, Shape, data_props, insert_by_sort_key};
use glyphcraft_spacing::WIDTH_RANGE;
use serde_json::{Map, Value, json};

use super::clipboard::{Drawing, Looks, MAX_IMPORT_NODES, SAME_HEIGHT, import_files, read_bytes, read_drawing};
use super::common::{LOCKED, grid, in_range, master_metrics};
use super::glyph_set::fresh_glyph;
use super::import_colors::Colors;
use super::layers::new_layer_id;
use super::stroke::to_paths;
use super::widths::BUILT_IN_LAYER_WIDTH;
use super::*;
use crate::EngineError;
use crate::params::{Params, Targets, codepoint};

/// A drawing whose page is lower than this many units is read at the height [`FINE`]: the readers keep a thousandth of a
/// unit, which shows once such a drawing is as high as a letter.
const SMALL: f64 = 16.0;
/// The height the page of a drawing gets that is too small or too large to be read as it is.
const FINE: f64 = 4_000.0;
/// The room beside a drawing at the start, in thousandths of the em.
const SIDEBEARING: f64 = 50.0;
/// The first code icons get, where the private use area begins.
const FIRST_CODE: u32 = 0xE000;
/// The private use area of the first plane, and where the next one begins.
const PRIVATE_USE: std::ops::RangeInclusive<u32> = 0xE000..=0xF8FF;
const MORE_PRIVATE_USE: u32 = 0xF_0000;
/// The name of a file whose own name has nothing a glyph's name can have.
const NAMELESS: &str = "icon";
/// The grid of the points of a drawing that is cut, in units of its own: that of the readers.
const PRECISION: f64 = 0.001;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "file.importPlan",
            "Plan Import",
            [],
            None,
            "{files: [paths], as?, size?, width?, sidebearings?, unicodeFrom?, names?, existing?, glyphs?, layer?, side?, allMasters?: as for file.importOutlines with `as`; each one left out is what suits the files, `as` (icons or glyphs) and `size` too, master?: id (default: the first master; with `as` part the layer says it)} what file.importOutlines would make of drawing files, without a change: the settings as they stand, and for each file its glyph, code and place. `exists` says that the font, or a file before it, has the name already, and `addAs` the name it gets beside that one; `glyph` is left out for a file that stays out → {as, size, width, sidebearings, unicodeFrom?: hex | \"none\", glyphs?, layer?, side?, allMasters? (these four in place of unicodeFrom with `as` part), count: glyphs it would import or draw in, items: [{file, name, exists?: true, addAs?: name, existing?: \"replace\" | \"add\" | \"skip\", glyph?: name, replaces?: true, unicode?: hex, advance?: number, bounds?: [xMin, yMin, xMax, yMax], notes?, error?}]}",
            has_doc,
            import_plan
        )
        .files(const { &[FileParam::read("files")] }),
    ]
}

/// What the files are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Pictures: symbols, with codes of the private use area.
    Icons,
    /// Letters and signs: their names say what they are.
    Glyphs,
    /// One file that is drawn in the glyph [`Settings::part`] names, beside what it has.
    Part,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    /// The artboard goes from the descender to the ascender, so the drawings of a set keep their sizes to each other. A
    /// drawing without an artboard is as high as a capital.
    Artboard,
    CapHeight,
    XHeight,
    /// A unit of the file is a unit of the font.
    Original,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Width {
    /// As wide as the artboard. A drawing without one gets the sidebearings.
    Artboard,
    /// As wide as the drawing, with [`Settings::sidebearings`] on both sides.
    Sidebearings,
    /// The glyph keeps its own, for [`Kind::Part`] only.
    Keep,
}

/// What a file does whose name is taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Existing {
    /// Its drawing takes the place of the one the glyph has.
    Replace,
    /// It becomes a glyph beside it, under [`Item::add_as`].
    Add,
    Skip,
}

const KINDS: &[(&str, Kind)] = &[("icons", Kind::Icons), ("glyphs", Kind::Glyphs), ("part", Kind::Part)];
const SIZES: &[(&str, Size)] =
    &[("artboard", Size::Artboard), ("capHeight", Size::CapHeight), ("xHeight", Size::XHeight), ("original", Size::Original)];
const WIDTHS: &[(&str, Width)] = &[("artboard", Width::Artboard), ("sidebearings", Width::Sidebearings), ("keep", Width::Keep)];
const EXISTING: &[(&str, Existing)] = &[("replace", Existing::Replace), ("add", Existing::Add), ("skip", Existing::Skip)];

/// The word for `value` in the parameters.
fn word<T: Copy + PartialEq>(all: &[(&'static str, T)], value: T) -> &'static str {
    all.iter().find(|(_, v)| *v == value).map_or("", |(word, _)| *word)
}

/// The value of the parameter `key`, one of `all`.
fn choice<T: Copy>(p: &Params, key: &str, all: &[(&'static str, T)]) -> Result<Option<T>> {
    let Some(given) = p.opt_str(key)? else { return Ok(None) };
    one_of(p, key, given, all).map(Some)
}

fn one_of<T: Copy>(p: &Params, key: &str, given: &str, all: &[(&'static str, T)]) -> Result<T> {
    all.iter().find(|(word, _)| *word == given).map(|(_, value)| *value).ok_or_else(|| {
        let words: Vec<String> = all.iter().map(|(word, _)| format!("\"{word}\"")).collect();
        p.bad(format!("`{key}` must be {}, got \"{given}\"", words.join(" or ")))
    })
}

/// The glyph a drawing becomes a part of, and where in it.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub glyph: String,
    /// The layer in use, and its side.
    pub layer: String,
    pub side: LayerSide,
    /// Whether the drawing goes into every master, and not only into the one of `layer`.
    pub all_masters: bool,
}

impl Part {
    /// The layer in use, unless the glyph has none in that master.
    pub fn layer_in<'f>(&self, font: &'f Font) -> Option<&'f Layer> {
        font.glyph(&self.glyph)?.layers.iter().find(|layer| layer.id == self.layer)
    }

    /// The master of the layer in use.
    fn master<'f>(&self, font: &'f Font) -> std::result::Result<&'f Master, String> {
        let id = self.layer_in(font).map_or(&self.layer, |layer| &layer.master);
        let master = font.masters.iter().find(|master| master.id == *id);
        master.ok_or_else(|| format!("glyph `{}` has no layer `{}`", self.glyph, self.layer))
    }

    /// The layers the drawing goes on, each with the metrics it is fitted to. While a glyph has no drawing in any master
    /// they all get this one: one that is drawn in some masters only can't be interpolated. A background, and a layer that
    /// is no master's, get it alone.
    fn places(&self, font: &Font) -> std::result::Result<Vec<(String, Metrics)>, String> {
        let glyph = font.glyph(&self.glyph).ok_or_else(|| format!("the font has no glyph `{}`", self.glyph))?;
        if glyph.info.locked {
            return Err(LOCKED.into());
        }
        let own = self.master(font)?;
        let of_a_master = self.side == LayerSide::Foreground && self.layer_in(font).is_none_or(Layer::is_master_layer);
        if of_a_master && (self.all_masters || !is_drawn(glyph)) {
            Ok(font.masters.iter().map(|master| (master.id.clone(), master_metrics(font, master))).collect())
        } else {
            Ok(vec![(self.layer.clone(), master_metrics(font, own))])
        }
    }
}

/// Whether `glyph` has a drawing in any master.
fn is_drawn(glyph: &Glyph) -> bool {
    glyph.layers.iter().any(|layer| layer.is_master_layer() && !layer.shapes.is_empty())
}

/// What becomes of the files.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub kind: Kind,
    pub size: Size,
    pub width: Width,
    /// The room on each side of a drawing, in units.
    pub sidebearings: f64,
    /// The code of the first icon; the next ones go up from there, past those the font has. `None`: icons get no code.
    pub unicode_from: Option<u32>,
    /// The names given in place of the files' own, by the places of the files.
    pub names: BTreeMap<usize, String>,
    /// What was chosen for files whose names are taken, by their places.
    pub existing: BTreeMap<usize, Existing>,
    /// For [`Kind::Part`].
    pub part: Option<Part>,
}

impl Settings {
    /// The width that counts. A background has none of its own, so the glyph keeps the one it has.
    pub fn width_in_use(&self) -> Width {
        match (&self.part, self.width) {
            (Some(part), _) if self.kind == Kind::Part && part.side == LayerSide::Background => Width::Keep,
            (_, Width::Keep) if self.kind != Kind::Part => Width::Artboard,
            (_, width) => width,
        }
    }

    /// The parameters of `file.importOutlines` that carry out `plan`.
    pub fn params(&self, plan: &Plan) -> Value {
        if let (Kind::Part, Some(part)) = (self.kind, &self.part) {
            return json!({
                "files": plan.items.iter().map(|item| &item.file).collect::<Vec<_>>(),
                "as": word(KINDS, self.kind),
                "size": word(SIZES, self.size),
                "width": word(WIDTHS, self.width_in_use()),
                "sidebearings": self.sidebearings,
                "glyphs": [part.glyph],
                "layer": part.layer,
                "side": part.side.as_str(),
                "allMasters": part.all_masters,
            });
        }
        json!({
            "files": plan.items.iter().map(|item| &item.file).collect::<Vec<_>>(),
            "as": word(KINDS, self.kind),
            "size": word(SIZES, self.size),
            "width": word(WIDTHS, self.width),
            "sidebearings": self.sidebearings,
            "unicodeFrom": self.unicode_from.map_or_else(|| "none".to_string(), hex),
            "names": plan.items.iter().map(|item| &item.name).collect::<Vec<_>>(),
            "existing": plan.items.iter().map(|item| word(EXISTING, item.existing)).collect::<Vec<_>>(),
        })
    }
}

fn hex(code: u32) -> String {
    format!("{code:04X}")
}

/// The metrics of `master` that a drawing is fitted to, and the grid it is rounded to ([`Outline::fit`]).
pub fn room_in(font: &Font, master: &Master) -> (Metrics, f64) {
    (master_metrics(font, master), grid(font))
}

/// Where a drawing stands in a master: its points times `scale`, moved by `dx` and `dy`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    pub scale: f64,
    pub dx: f64,
    pub dy: f64,
    /// The advance width of the glyph; `None` for one that keeps its own.
    pub advance: Option<f64>,
}

/// The outlines of a file, y up, in units of its own.
#[derive(Clone, Debug)]
pub struct Outline {
    paths: Vec<Path>,
    /// What one sees of them, where lines have a thickness.
    lines: Option<BezPath>,
    /// The box of what one sees.
    area: Rect,
    /// The box of all points, handles included.
    reach: Rect,
    /// How many units here one unit of the file has.
    unit: f64,
    artboard: Option<Rect>,
    svg: bool,
    /// The colors of an SVG drawing that needs more than the one of the text, in the units of the paths.
    colors: Option<Colors>,
    /// What the reader left out.
    notes: Option<String>,
}

impl Outline {
    fn new(drawing: Drawing, unit: f64, artboard: Option<Rect>) -> std::result::Result<Outline, String> {
        let Drawing { paths, notes, svg, .. } = drawing;
        let thick = paths.iter().any(|path| path.info.attrs.stroke_width.is_some());
        // A line whose thickness can't be worked out counts as its path.
        let lines = thick.then(|| drawn(&paths).ok()).flatten().map(|parts| parts.into_iter().flatten().collect::<BezPath>());
        let lines = lines.filter(|lines| !lines.elements().is_empty());
        let area = match &lines {
            Some(lines) => Some(lines.bounding_box()).filter(|area| area.is_finite()),
            None => paths.iter().filter_map(super::transform::path_box).reduce(|a, b| a.union(b)),
        };
        let reach = glyphcraft_geom::bounds(paths.iter().flat_map(|path| path.nodes.iter().map(glyphcraft_model::Node::point)));
        let (Some(area), Some(reach)) = (area, reach) else { return Err("the file has no outlines".into()) };
        Ok(Outline { paths, lines, area, reach: reach.union(area), unit, artboard, svg, colors: None, notes })
    }

    fn nodes(&self) -> usize {
        self.paths.iter().map(|path| path.nodes.len()).sum::<usize>().saturating_add(self.colors.as_ref().map_or(0, Colors::elements))
    }

    fn note(&mut self, note: &str) {
        self.notes = Some(match self.notes.take() {
            Some(notes) => format!("{notes}; {note}"),
            None => note.to_string(),
        });
    }

    /// The notes on this drawing where it becomes what `settings` say.
    fn notes_for(&self, settings: &Settings) -> Option<String> {
        let plain = (self.colors.is_some() && settings.kind != Kind::Icons).then_some(COLORS_LEFT_OUT);
        match (&self.notes, plain) {
            (Some(notes), Some(plain)) => Some(format!("{notes}; {plain}")),
            (notes, plain) => notes.clone().or(plain.map(str::to_string)),
        }
    }

    /// The curves, for a picture of the drawing.
    pub fn curves(&self) -> BezPath {
        if let Some(lines) = &self.lines {
            return lines.clone();
        }
        self.paths.iter().filter_map(|path| path.to_bez().ok()).flatten().collect()
    }

    /// Whether anything of it is filled: a drawing of lines without a thickness shows nothing in a font.
    pub fn is_filled(&self) -> bool {
        self.lines.is_some() || self.paths.iter().any(|path| path.closed)
    }

    /// What of the file is not in the drawing, in words.
    pub fn notes(&self) -> Option<&str> {
        self.notes.as_deref()
    }

    /// Where it stands among `metrics`, with an advance width on the font's grid of `step`; else why it can't.
    pub fn fit(&self, settings: &Settings, metrics: &Metrics, step: f64) -> std::result::Result<Fit, String> {
        let field = metrics.ascender - metrics.descender;
        let original = 1.0 / self.unit;
        let on_baseline = |scale: f64| (scale, -self.area.min_y() * scale);
        // A drawing without a height, such as a line across, has none to go by.
        let as_high = |height: f64| on_baseline(if self.area.height() > 0.0 { height / self.area.height() } else { original });
        let under_ascender = |artboard: &Rect, scale: f64| (scale, metrics.ascender - artboard.max_y() * scale);
        let (scale, dy) = match (settings.size, &self.artboard) {
            (Size::Artboard, Some(artboard)) => under_ascender(artboard, field / artboard.height()),
            (Size::Artboard, None) | (Size::CapHeight, _) => as_high(metrics.cap_height),
            (Size::XHeight, _) => as_high(metrics.x_height),
            // One drawn in the letter field keeps its place in it.
            (Size::Original, Some(artboard)) if (artboard.height() * original - field).abs() <= SAME_HEIGHT => under_ascender(artboard, original),
            (Size::Original, _) => on_baseline(original),
        };
        if !(scale.is_finite() && scale > 0.0) {
            return Err("the font's vertical metrics leave it no height".into());
        }
        let beside = settings.sidebearings - self.area.min_x() * scale;
        let (dx, advance) = match (settings.width_in_use(), &self.artboard) {
            (Width::Artboard, Some(artboard)) => (-artboard.min_x() * scale, Some(artboard.width() * scale)),
            // What was copied out of the glyph comes back at its place across.
            (Width::Keep, _) if settings.size == Size::Original => (0.0, None),
            (Width::Keep, Some(artboard)) => (-artboard.min_x() * scale, None),
            (Width::Keep, None) => (beside, None),
            _ => (beside, Some(self.area.width() * scale + 2.0 * settings.sidebearings)),
        };
        let advance = advance.map(|advance| round_to_grid(advance, step));
        if advance.is_some_and(|advance| !WIDTH_RANGE.contains(&advance)) {
            return Err(format!("it would be wider than {} units", WIDTH_RANGE.end()));
        }
        let ends =
            [self.reach.min_x() * scale + dx, self.reach.max_x() * scale + dx, self.reach.min_y() * scale + dy, self.reach.max_y() * scale + dy];
        if !ends.into_iter().all(in_range) {
            return Err("the drawing reaches beyond the range of coordinates".into());
        }
        Ok(Fit { scale, dx, dy, advance })
    }

    /// Its paths where `fit` puts them, on the grid of `step`.
    fn placed(&self, fit: Fit, step: f64) -> Vec<Path> {
        let mut paths = self.paths.clone();
        for path in &mut paths {
            for n in &mut path.nodes {
                n.x = round_to_grid(n.x * fit.scale + fit.dx, step);
                n.y = round_to_grid(n.y * fit.scale + fit.dy, step);
            }
            if path.info.attrs.stroke_width.is_some()
                && let Some(Dimension::Number(width)) = &mut path.info.attrs.stroke_width
            {
                *width *= fit.scale;
            }
        }
        paths
    }

    /// The drawing as `settings` put it on each of `places`; else why it can't stand on one.
    fn on_each(&self, settings: &Settings, places: &[(String, Metrics)], step: f64) -> std::result::Result<Vec<LayerDrawing>, String> {
        let place = |(id, metrics): &(String, Metrics)| {
            let fit = self.fit(settings, metrics, step)?;
            let colors = match self.colors.as_ref().filter(|_| settings.kind == Kind::Icons) {
                Some(colors) => colors.placed(fit.scale, fit.dx, fit.dy, step.max(PRECISION))?,
                None => Vec::new(),
            };
            Ok(LayerDrawing { layer: id.clone(), paths: self.placed(fit, step), advance: fit.advance, colors })
        };
        places.iter().map(place).collect()
    }
}

/// What goes on one layer.
struct LayerDrawing {
    layer: String,
    paths: Vec<Path>,
    /// The advance width; `None` for the one the layer has.
    advance: Option<f64>,
    /// The shapes of the color layer above it; empty for a drawing in one color.
    colors: Vec<Shape>,
}

/// The note on a colored drawing that is no icon.
const COLORS_LEFT_OUT: &str = "its colors were left out";

/// Reads the drawing in `file`.
fn read_outline(file: &str) -> std::result::Result<Outline, String> {
    let bytes = read_bytes(file).map_err(|e| e.to_string())?;
    let plain = read_drawing(&bytes, 0.0, None, Looks::Painted);
    let again = match &plain {
        Ok(drawing) => drawing.page.is_some_and(|page| page.height < SMALL),
        // Its numbers may be beyond the range of coordinates as they are.
        Err(_) => true,
    };
    let fine = again.then(|| read_drawing(&bytes, 0.0, Some(FINE), Looks::Painted).ok()).flatten();
    let high = fine.as_ref().and_then(|drawing| drawing.page).map(|page| page.height).filter(|high| *high > 0.0);
    let (mut drawing, unit) = match (fine, high) {
        (Some(drawing), Some(high)) => (drawing, FINE / high),
        _ => (plain.map_err(|e| e.to_string())?, 1.0),
    };
    let stated = drawing.page.filter(|page| page.stated && page.width > 0.0 && page.height > 0.0);
    let artboard = stated.map(|page| match high {
        Some(_) => Rect::new(0.0, -FINE, page.width * unit, 0.0),
        None => Rect::new(page.left, page.top - page.height, page.left + page.width, page.top),
    });
    // White is cut out here and not left to the glyph as a mask: a mask would also cut what a glyph has already, and the
    // drawing keeps the same points in every master.
    if drawing.paths.iter().any(|path| path.info.attrs.mask.is_some()) {
        let cut = drawn(&drawing.paths)?;
        drawing.paths = to_paths(&cut, &Path::new(true, Vec::new()), PRECISION, false).map_err(|e| e.to_string())?;
    }
    let svg = drawing.svg;
    let mut outline = Outline::new(drawing, unit, artboard)?;
    if svg {
        // Without a stated page the colors can't be laid over the outlines.
        let nowhere = Rect::new(0.0, 0.0, 100.0, 100.0);
        if let Some((colors, note)) = Colors::read(&bytes, artboard.unwrap_or(nowhere)) {
            if artboard.is_some() {
                outline.colors = Some(colors);
            } else {
                outline.note(COLORS_LEFT_OUT);
            }
            if let Some(note) = note.filter(|_| artboard.is_some()) {
                outline.note(&note);
            }
        }
    }
    Ok(outline)
}

/// The outline of `paths` with their lines as thick as they are, and with what is painted white taken away.
fn drawn(paths: &[Path]) -> std::result::Result<Vec<BezPath>, String> {
    let shapes: Vec<Shape> = paths.iter().cloned().map(Shape::Path).collect();
    glyphcraft_compile::drawing::shapes_outline(&Font::new(""), &shapes, "")
}

/// One of the files.
#[derive(Clone, Debug)]
pub struct DrawingFile {
    pub file: String,
    /// Its outlines, or why there are none.
    pub outline: std::result::Result<Outline, String>,
}

/// Files read for an import.
#[derive(Clone, Debug, Default)]
pub struct Drawings {
    pub files: Vec<DrawingFile>,
}

impl Drawings {
    /// Reads `files`, at most [`MAX_IMPORT_FILES`]. One that can't be read says why.
    pub fn read<'a>(files: impl IntoIterator<Item = &'a str>) -> Drawings {
        let mut nodes = 0usize;
        let read = |file: &str| {
            let mut outline = if nodes > MAX_IMPORT_NODES {
                Err(format!("the files before it hold {MAX_IMPORT_NODES} nodes: import fewer"))
            } else {
                read_outline(file)
            };
            if let Ok(read) = &outline {
                nodes = nodes.saturating_add(read.nodes());
                if nodes > MAX_IMPORT_NODES {
                    outline = Err(format!("the files hold more than {MAX_IMPORT_NODES} nodes together: import fewer"));
                }
            }
            DrawingFile { file: file.to_string(), outline }
        };
        Drawings { files: files.into_iter().take(MAX_IMPORT_FILES).map(read).collect() }
    }

    /// The settings that suit the files, for `font`.
    pub fn usual(&self, font: &Font) -> Settings {
        let letters = self.files.iter().filter(|one| names_a_character(glyph_name_for_file(&one.file))).count();
        let kind = if letters > 0 && letters.saturating_mul(2) >= self.files.len() { Kind::Glyphs } else { Kind::Icons };
        let with_artboard = |one: &DrawingFile| one.outline.as_ref().is_ok_and(|outline| outline.svg && outline.artboard.is_some());
        let size = if self.files.iter().any(with_artboard) { Size::Artboard } else { Size::CapHeight };
        Settings {
            kind,
            size,
            width: Width::Artboard,
            sidebearings: (SIDEBEARING * f64::from(font.units_per_em) / 1000.0).round(),
            unicode_from: free_code(FIRST_CODE, &codes_of(font)),
            names: BTreeMap::new(),
            existing: BTreeMap::new(),
            part: None,
        }
    }

    /// The settings that suit a drawing which becomes `part` of a glyph of `font`.
    pub fn usual_for(&self, font: &Font, part: Part) -> Settings {
        let width = if font.glyph(&part.glyph).is_some_and(|glyph| is_drawn(glyph)) { Width::Keep } else { Width::Artboard };
        Settings { kind: Kind::Part, width, part: Some(part), ..self.usual(font) }
    }

    /// What `settings` make of the files in `font`.
    pub fn plan(&self, font: &Font, data: &GlyphData, settings: &Settings) -> Plan {
        if settings.kind == Kind::Part {
            return self.plan_part(font, settings);
        }
        let (metrics, step) = (font.masters.iter().map(|m| master_metrics(font, m)).collect::<Vec<_>>(), grid(font));
        let mut codes = codes_of(font);
        let mut next = settings.unicode_from;
        let mut names = Names { font, icons: settings.kind == Kind::Icons, given: HashSet::new(), last: HashMap::new() };
        let items = self.files.iter().enumerate().map(|(at, one)| {
            let name = settings.names.get(&at).map_or_else(|| name_of(&one.file, font, data), |name| name.trim().to_string());
            let mut item = Item::new(&one.file, name);
            item.problem = match &one.outline {
                Ok(outline) => metrics.iter().find_map(|m| outline.fit(settings, m, step).err()),
                Err(why) => Some(why.clone()),
            };
            if item.problem.is_some() {
                return item;
            }
            names.settle(&mut item, settings.existing.get(&at).copied());
            let Some(glyph) = item.glyph.as_deref() else { return item };
            let kept = if item.replaces { font.glyph(glyph).and_then(|g| g.unicodes.first().copied()) } else { None };
            item.unicode = kept.or_else(|| match settings.kind {
                Kind::Icons => {
                    let code = free_code(next?, &codes)?;
                    next = code.checked_add(1);
                    Some(code)
                }
                Kind::Glyphs => data_props(glyph, &[], data, false).data_unicode.filter(|code| !codes.contains(code)),
                Kind::Part => None,
            });
            codes.extend(item.unicode);
            item
        });
        Plan { items: items.collect() }
    }

    /// The plan for a drawing that becomes a part of a glyph, whose name and code stay.
    fn plan_part(&self, font: &Font, settings: &Settings) -> Plan {
        let places = settings.part.as_ref().ok_or_else(|| "no glyph is open".to_string()).and_then(|part| part.places(font));
        let name = settings.part.as_ref().map(|part| part.glyph.clone()).unwrap_or_default();
        let step = grid(font);
        let items = self.files.iter().map(|one| {
            let mut item = Item::new(&one.file, name.clone());
            let fits = match (&one.outline, &places) {
                (Ok(outline), Ok(places)) => places.iter().try_for_each(|(_, metrics)| outline.fit(settings, metrics, step).map(|_| ())),
                (Err(why), _) | (_, Err(why)) => Err(why.clone()),
            };
            match fits {
                Ok(()) => {
                    item.unicode = font.glyph(&name).and_then(|glyph| glyph.unicodes.first().copied());
                    item.glyph = Some(name.clone());
                }
                Err(why) => item.problem = Some(why),
            }
            item
        });
        Plan { items: items.collect() }
    }
}

/// What becomes of one file.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub file: String,
    /// The name asked for: the file's own, or the one given in its place.
    pub name: String,
    /// The font has a glyph of that name, or a file before this one gets it.
    pub taken: bool,
    /// Whether its drawing can take the place of the one that has the name.
    pub can_replace: bool,
    /// The name it gets beside the one that has its own; empty while the name is free.
    pub add_as: String,
    pub existing: Existing,
    /// The glyph it becomes; `None` for a file that stays out.
    pub glyph: Option<String>,
    /// It takes the place of the drawing the glyph has.
    pub replaces: bool,
    pub unicode: Option<u32>,
    /// Why it can't be imported.
    pub problem: Option<String>,
}

impl Item {
    fn new(file: &str, name: String) -> Item {
        Item {
            file: file.to_string(),
            name,
            taken: false,
            can_replace: false,
            add_as: String::new(),
            existing: Existing::Add,
            glyph: None,
            replaces: false,
            unicode: None,
            problem: None,
        }
    }

    /// What it does where all files whose names are taken do `existing`: one that can take no other's place goes beside it.
    fn like_all(&self, existing: Existing) -> Existing {
        if existing == Existing::Replace && !self.can_replace { Existing::Add } else { existing }
    }
}

/// What becomes of the files, in their order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    pub items: Vec<Item>,
}

impl Plan {
    /// How many glyphs it imports.
    pub fn count(&self) -> usize {
        self.items.iter().filter(|item| item.glyph.is_some()).count()
    }

    /// The files whose names are taken, with their places.
    pub fn taken(&self) -> impl Iterator<Item = (usize, &Item)> {
        self.items.iter().enumerate().filter(|(_, item)| item.taken)
    }

    /// `existing` for every file whose name is taken, for [`Settings::existing`].
    pub fn for_all(&self, existing: Existing) -> BTreeMap<usize, Existing> {
        self.taken().map(|(at, item)| (at, item.like_all(existing))).collect()
    }

    /// Whether any of them can take the place of the drawing that has its name.
    pub fn can_replace(&self) -> bool {
        self.taken().any(|(_, item)| item.can_replace)
    }

    /// What all of them do; `None` while they differ.
    pub fn done_by_all(&self) -> Option<Existing> {
        let all = |existing: &Existing| self.taken().all(|(_, item)| item.existing == item.like_all(*existing));
        let replace = self.can_replace().then_some(Existing::Replace);
        replace.into_iter().chain([Existing::Add, Existing::Skip]).find(all)
    }
}

/// The names that are given in an import.
struct Names<'a> {
    font: &'a Font,
    /// Whether the files are icons.
    icons: bool,
    given: HashSet<String>,
    /// The last number given behind each name.
    last: HashMap<String, usize>,
}

impl Names<'_> {
    fn is_taken(&self, name: &str) -> bool {
        self.given.contains(name) || self.font.glyph(name).is_some()
    }

    /// `ring.1`, `ring.2`…: the first that is free, for `ring` and for `ring.1` alike, with the name and the number it is
    /// made of.
    fn free(&self, name: &str) -> (String, String, usize) {
        let numbered = name.rsplit_once('.').filter(|(base, n)| !base.is_empty() && !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
        let base = numbered.map_or(name, |(base, _)| base);
        let mut n = self.last.get(base).copied().unwrap_or(0);
        loop {
            n = n.saturating_add(1);
            let free = format!("{base}.{n}");
            // There are fewer names than numbers.
            if !self.is_taken(&free) || n == usize::MAX {
                return (free, base.to_string(), n);
            }
        }
    }

    /// Gives `item` its glyph. `chosen`: what it does when its name is taken.
    fn settle(&mut self, item: &mut Item, chosen: Option<Existing>) {
        let there = self.font.glyph(&item.name);
        if there.is_none()
            && let Err(e) = validate(&item.name, true)
        {
            item.problem = Some(e.to_string());
            return;
        }
        let given = self.given.contains(&item.name);
        item.taken = given || there.is_some();
        let locked = there.is_some_and(|glyph| glyph.info.locked);
        item.can_replace = !given && there.is_some() && !locked;
        let glyph = if item.taken {
            let (free, base, n) = self.free(&item.name);
            item.add_as = free;
            // Nothing is lost where nothing is drawn, and the new drawing of an icon is meant for the old one.
            let empty = there.is_some_and(|glyph| glyph.layers.iter().all(|layer| layer.shapes.is_empty()));
            let icon =
                self.icons && there.is_some_and(|glyph| glyph.unicodes.iter().any(|code| PRIVATE_USE.contains(code) || *code >= MORE_PRIVATE_USE));
            let usual = if item.can_replace && (empty || icon) { Existing::Replace } else { Existing::Add };
            item.existing = chosen.unwrap_or(usual);
            if item.existing == Existing::Replace && !item.can_replace {
                if locked && !given {
                    item.problem = Some(LOCKED.into());
                    return;
                }
                item.existing = Existing::Add;
            }
            match item.existing {
                Existing::Skip => return,
                Existing::Replace => {
                    item.replaces = true;
                    item.name.clone()
                }
                Existing::Add => {
                    self.last.insert(base, n);
                    item.add_as.clone()
                }
            }
        } else {
            item.name.clone()
        };
        if glyph.len() > MAX_NAME_LEN {
            item.problem = Some(format!("its name is longer than {MAX_NAME_LEN} bytes"));
            item.replaces = false;
            return;
        }
        self.given.insert(glyph.clone());
        item.glyph = Some(glyph);
    }
}

/// Whether a file of this name is a letter: it is called after one character, or by its code (`uni0041`).
fn names_a_character(name: &str) -> bool {
    let code = name.strip_prefix("uni").map(|hex| hex.split_once('.').map_or(hex, |(hex, _)| hex));
    name.chars().count() == 1 || code.is_some_and(|hex| hex.len() >= 4 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// The name a glyph gets from `file`: the file's own, where a glyph can have it. A file called after one character has the
/// name of that character (`7` is `seven`), and what no name can have becomes a hyphen.
fn name_of(file: &str, font: &Font, data: &GlyphData) -> String {
    let own = glyph_name_for_file(file).trim();
    if font.glyph(own).is_some() || validate(own, true).is_ok() {
        return own.to_string();
    }
    let mut chars = own.chars();
    if let (Some(one), None) = (chars.next(), chars.next()) {
        return data.nice_name(u32::from(one));
    }
    let mut name = String::with_capacity(own.len());
    for c in own.chars() {
        if c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.') {
            name.push(c);
        } else if !name.ends_with('-') {
            name.push('-');
        }
    }
    let name = name.trim_matches(['-', '.']);
    if name.is_empty() { NAMELESS.into() } else { name.to_string() }
}

fn codes_of(font: &Font) -> HashSet<u32> {
    font.glyphs.iter().flat_map(|glyph| glyph.unicodes.iter().copied()).collect()
}

/// The first character code from `from` on that is not among `used`. One that begins in a private use area stays in one.
fn free_code(from: u32, used: &HashSet<u32>) -> Option<u32> {
    let is_free = |code: &u32| {
        let character = char::from_u32(*code).is_some_and(|c| !c.is_control());
        let reserved = code & 0xFFFE == 0xFFFE || (0xFDD0..=0xFDEF).contains(code);
        character && !reserved && !used.contains(code)
    };
    if PRIVATE_USE.contains(&from) {
        (from..=*PRIVATE_USE.end()).chain(MORE_PRIVATE_USE..=u32::from(char::MAX)).find(is_free)
    } else {
        (from..=u32::from(char::MAX)).find(is_free)
    }
}

// ── The commands ────────────────────────────────────────────────────────────────────────────────

/// The settings in `p`, each one it lacks as it suits `drawings`.
fn settings(p: &Params, drawings: &Drawings, font: &Font) -> Result<Settings> {
    let kind = choice(p, "as", KINDS)?;
    let foreign: &[&str] = match kind {
        Some(Kind::Part) => &["onMissingGlyph", "scale", "unicodeFrom", "names", "existing", "master"],
        _ => &["glyphs", "layer", "side", "allMasters", "onMissingGlyph", "scale"],
    };
    if let Some(key) = foreign.iter().find(|key| p.get(key).is_some()) {
        let kinds = if kind == Some(Kind::Part) { "\"part\"" } else { "\"icons\" or \"glyphs\"" };
        return Err(p.bad(format!("`{key}` does not go with `as` {kinds}")));
    }
    let mut out = match kind {
        Some(Kind::Part) => drawings.usual_for(font, part(p, drawings, font)?),
        Some(kind) => Settings { kind, ..drawings.usual(font) },
        None => drawings.usual(font),
    };
    out.size = choice(p, "size", SIZES)?.unwrap_or(out.size);
    out.width = choice(p, "width", WIDTHS)?.unwrap_or(out.width);
    if out.width == Width::Keep && out.kind != Kind::Part {
        return Err(p.bad("`width` \"keep\" is for a part of a glyph, with `as` \"part\""));
    }
    if let Some(room) = p.opt_f64("sidebearings")? {
        if !WIDTH_RANGE.contains(&room) {
            return Err(p.bad(format!("`sidebearings` must be between 0 and {}, got {room}", WIDTH_RANGE.end())));
        }
        out.sidebearings = room;
    }
    match p.get("unicodeFrom") {
        None => {}
        Some(Value::String(none)) if none == "none" => out.unicode_from = None,
        Some(code) => {
            let code = codepoint(code)
                .ok_or_else(|| p.bad(format!("`unicodeFrom` must be a code point as hex text or a number, or \"none\", got {code}")))?;
            out.unicode_from = Some(code);
        }
    }
    let count = drawings.files.len();
    let long = |key: &str, len: usize| p.bad(format!("`{key}` needs one entry for each file: it has {len} for {count}"));
    if let Some(names) = p.opt_array("names")? {
        if names.len() != count {
            return Err(long("names", names.len()));
        }
        for (at, name) in names.iter().enumerate().filter(|(_, name)| !name.is_null()) {
            let name = name.as_str().ok_or_else(|| p.bad("`names` must be a list of names, null for a file that keeps its own"))?;
            out.names.insert(at, name.to_string());
        }
    }
    match p.get("existing") {
        Some(Value::Array(each)) => {
            if each.len() != count {
                return Err(long("existing", each.len()));
            }
            for (at, one) in each.iter().enumerate().filter(|(_, one)| !one.is_null()) {
                let one = one.as_str().ok_or_else(|| p.bad("`existing` must be a word, or a list with one for each file"))?;
                out.existing.insert(at, one_of(p, "existing", one, EXISTING)?);
            }
        }
        _ => {
            if let Some(all) = choice(p, "existing", EXISTING)? {
                out.existing = (0..count).map(|at| (at, all)).collect();
            }
        }
    }
    Ok(out)
}

/// The part of a glyph that `p` says the one file becomes.
fn part(p: &Params, drawings: &Drawings, font: &Font) -> Result<Part> {
    if drawings.files.len() != 1 {
        return Err(p.bad(format!("`files` has {} drawings: one at a time becomes a part of a glyph", drawings.files.len())));
    }
    let glyphs = p.opt_strings("glyphs")?.unwrap_or_default();
    let [glyph] = glyphs.as_slice() else {
        return Err(p.bad("`glyphs` must have the one glyph the drawing becomes a part of"));
    };
    let layer = match p.opt_str("layer")? {
        Some(id) => id.to_string(),
        None => font.default_master()?.id.clone(),
    };
    let side = match p.opt_str("side")? {
        None => LayerSide::Foreground,
        Some(side) => LayerSide::parse(side).ok_or_else(|| p.bad(format!("`side` must be \"foreground\" or \"background\", got \"{side}\"")))?,
    };
    Ok(Part { glyph: (*glyph).to_string(), layer, side, all_masters: p.bool_or("allMasters", false)? })
}

fn import_plan(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("file.importPlan", p)?;
    let drawings = Drawings::read(import_files(&p)?);
    let (data, font) = (s.glyph_data()?, s.font()?);
    let settings = settings(&p, &drawings, font)?;
    let master = match (&settings.part, p.opt_str("master")?) {
        (Some(part), _) => part.master(font).map_err(|why| p.bad(why))?,
        (None, Some(id)) => font.master(id)?,
        (None, None) => font.default_master()?,
    };
    let own_width = settings.part.as_ref().and_then(|part| part.layer_in(font)).map(|layer| layer.width);
    let (metrics, step) = room_in(font, master);
    let plan = drawings.plan(font, &data, &settings);
    let items = plan.items.iter().zip(&drawings.files).map(|(item, one)| {
        let mut out = Map::new();
        let mut put = |key: &str, value: Value| {
            out.insert(key.to_string(), value);
        };
        put("file", json!(item.file));
        put("name", json!(item.name));
        if item.taken {
            put("exists", json!(true));
            put("addAs", json!(item.add_as));
            put("existing", json!(word(EXISTING, item.existing)));
        }
        if let Some(glyph) = &item.glyph {
            put("glyph", json!(glyph));
        }
        if item.replaces {
            put("replaces", json!(true));
        }
        if let Some(code) = item.unicode {
            put("unicode", json!(hex(code)));
        }
        if let Some(why) = &item.problem {
            put("error", json!(why));
        }
        if let Ok(outline) = &one.outline {
            if let Ok(fit) = outline.fit(&settings, &metrics, step) {
                let at = Affine::new([fit.scale, 0.0, 0.0, fit.scale, fit.dx, fit.dy]).transform_rect_bbox(outline.area);
                if let Some(advance) = fit.advance.or(own_width) {
                    put("advance", json!(advance));
                }
                put("bounds", json!([at.min_x(), at.min_y(), at.max_x(), at.max_y()].map(|v| round_to_grid(v, step))));
            }
            if let Some(notes) = outline.notes_for(&settings) {
                put("notes", json!(notes));
            }
        }
        Value::Object(out)
    });
    let items: Vec<Value> = items.collect();
    let mut out = settings.params(&plan);
    if let Some(out) = out.as_object_mut() {
        for key in ["files", "names", "existing"] {
            out.remove(key);
        }
        out.insert("count".into(), json!(plan.count()));
        out.insert("items".into(), json!(items));
    }
    Ok(out)
}

/// A file on its way into the font.
struct Job {
    file: String,
    glyph: String,
    replaces: bool,
    unicode: Option<u32>,
    /// Its drawing in each master.
    layers: Vec<LayerDrawing>,
    notes: Option<String>,
}

/// `file.importOutlines` with `as`.
pub(super) fn import(s: &mut Session, p: &Params) -> Result<Value> {
    let drawings = Drawings::read(import_files(p)?);
    let data = s.glyph_data()?;
    let font = s.font()?;
    let settings = settings(p, &drawings, font)?;
    if let (Some(part), Some(one)) = (settings.part.clone(), drawings.files.first()) {
        return import_part(s, p, &settings, part, one);
    }
    let plan = drawings.plan(font, &data, &settings);
    let nodes = plan.items.iter().zip(&drawings.files).filter(|(item, _)| item.glyph.is_some());
    let nodes: usize = nodes.filter_map(|(_, one)| one.outline.as_ref().ok()).map(Outline::nodes).sum();
    if nodes.saturating_mul(font.masters.len()) > MAX_IMPORT_NODES {
        return Err(p.bad(format!("the files hold more than {MAX_IMPORT_NODES} nodes in all masters together: import fewer at a time")));
    }

    let step = grid(font);
    let masters: Vec<(String, Metrics)> = font.masters.iter().map(|m| (m.id.clone(), master_metrics(font, m))).collect();
    let (mut jobs, mut failed, mut left_out) = (Vec::new(), Vec::new(), Vec::new());
    for (item, one) in plan.items.into_iter().zip(&drawings.files) {
        if let Some(why) = item.problem {
            failed.push((item.file, why));
            continue;
        }
        let (Some(glyph), Ok(outline)) = (item.glyph, &one.outline) else {
            left_out.push(item.file);
            continue;
        };
        match outline.on_each(&settings, &masters, step) {
            Ok(layers) => {
                jobs.push(Job {
                    file: item.file,
                    glyph,
                    replaces: item.replaces,
                    unicode: item.unicode,
                    layers,
                    notes: outline.notes_for(&settings),
                });
            }
            Err(why) => failed.push((item.file, why)),
        }
    }
    if jobs.is_empty()
        && let Some((file, why)) = failed.first()
    {
        let more = if failed.len() > 1 {
            format!(" ({} {files} failed)", failed.len() - 1, files = glyphcraft_model::noun(failed.len() - 1, "more file", "more files"))
        } else {
            String::new()
        };
        return Err(p.bad(format!("nothing was imported: {file}: {why}{more}")));
    }

    let (mut imported, mut added, mut replaced) = (Vec::new(), Vec::new(), Vec::new());
    if !jobs.is_empty() {
        s.edit("Import Outlines", |font| {
            let mut new = Vec::new();
            for job in jobs {
                let codes: Vec<u32> = job.unicode.into_iter().collect();
                let mut entry = json!({"file": job.file, "glyph": job.glyph, "paths": job.layers.first().map_or(0, |one| one.paths.len())});
                if let Some(entry) = entry.as_object_mut() {
                    entry.extend(job.unicode.map(|code| ("unicode".to_string(), json!(hex(code)))));
                    entry.extend(job.notes.map(|notes| ("notes".to_string(), json!(notes))));
                }
                imported.push(entry);
                let mut glyph = if job.replaces {
                    font.glyph(&job.glyph)
                        .map(|glyph| Glyph::clone(glyph))
                        .ok_or_else(|| EngineError::Internal(format!("glyph `{}` vanished", job.glyph)))?
                } else {
                    fresh_glyph(font, &data, &job.glyph, &codes)
                };
                draw(&mut glyph, job.layers);
                if glyph.unicodes.is_empty() {
                    glyph.unicodes = codes;
                }
                if settings.kind == Kind::Icons {
                    glyph.info.category = Some("Symbol".into());
                }
                if job.replaces {
                    replaced.push(job.glyph.clone());
                    *font.glyph_mut(&job.glyph)? = glyph;
                } else {
                    added.push(job.glyph);
                    new.push(glyph);
                }
            }
            insert_by_sort_key(font, &data, new)?;
            super::new_parts::ready_marks(font, &data, &added)
        })?;
    }
    let failed: Vec<Value> = failed.into_iter().map(|(file, error)| json!({"file": file, "error": error})).collect();
    Ok(json!({
        "imported": imported, "added": added, "replaced": replaced, "leftOut": left_out, "unmatched": [], "failed": failed, "skipped": []
    }))
}

/// Draws `one` in the glyph and on the layers `part` says, after what is drawn there. The new paths of the layer in use are
/// the `selection` of the reply.
fn import_part(s: &mut Session, p: &Params, settings: &Settings, part: Part, one: &DrawingFile) -> Result<Value> {
    let nothing = |why: &String| p.bad(format!("nothing was imported: {}: {why}", one.file));
    let font = s.font()?;
    let places = part.places(font).map_err(|why| nothing(&why))?;
    let outline = one.outline.as_ref().map_err(nothing)?;
    if outline.nodes().saturating_mul(places.len()) > MAX_IMPORT_NODES {
        return Err(p.bad(format!("the file holds more than {MAX_IMPORT_NODES} nodes in all masters together")));
    }
    let drawings = outline.on_each(settings, &places, grid(font)).map_err(|why| nothing(&why))?;
    let layers: Vec<String> = places.into_iter().map(|(id, _)| id).collect();
    let first = s.edit("Import Outlines", |font| {
        let mut glyph = font.glyph_mut(&part.glyph)?;
        let mut first = 0;
        for LayerDrawing { layer: id, paths, advance, .. } in drawings {
            if !glyph.layers.iter().any(|layer| layer.id == id) {
                glyph.layers.push(Layer::new(id.as_str(), BUILT_IN_LAYER_WIDTH));
            }
            let Some(layer) = glyph.layers.iter_mut().find(|layer| layer.id == id) else { continue };
            if let Some(advance) = advance {
                layer.width = advance;
            }
            let shapes = layer.parts_mut(part.side).shapes;
            if id == part.layer {
                first = shapes.len();
            }
            shapes.extend(paths.into_iter().map(Shape::Path));
        }
        Ok(first)
    })?;
    let count = outline.paths.len();
    let mut selection = Targets::new("file.importOutlines", part.glyph.clone(), Some(part.layer));
    selection.side = part.side;
    selection.shapes = (first..first.saturating_add(count)).collect();
    let mut entry = json!({"file": one.file, "glyph": part.glyph, "paths": count, "layers": layers});
    if let (Some(notes), Some(entry)) = (outline.notes_for(settings), entry.as_object_mut()) {
        entry.insert("notes".into(), json!(notes));
    }
    Ok(json!({"imported": [entry], "added": [], "unmatched": [], "failed": [], "skipped": [], "selection": selection.to_json()}))
}

/// Puts `layers` into the masters of `glyph` in place of what is drawn there. The intermediate, alternate, color and smart
/// layers go, which belong to the drawing that was there; versions that were kept stay.
fn draw(glyph: &mut Glyph, layers: Vec<LayerDrawing>) {
    glyph.layers.retain(|layer| layer.is_master_layer() || layer.is_backup_layer());
    if !glyph.info.parts.is_empty() {
        glyph.info.parts.clear();
    }
    for LayerDrawing { layer: master, paths, advance, colors } in layers {
        if glyph.layer(&master).is_none() {
            glyph.layers.push(Layer::new(master.as_str(), BUILT_IN_LAYER_WIDTH));
        }
        let Some(layer) = glyph.layers.iter_mut().find(|layer| layer.is_master_layer() && layer.id == master) else { continue };
        if let Some(advance) = advance {
            layer.width = advance;
        }
        layer.shapes = paths.into_iter().map(Shape::Path).collect();
        if !layer.info.hints.is_empty() {
            layer.info.hints.clear();
        }
        let width = layer.width;
        if !colors.is_empty()
            && let Some(id) = new_layer_id(&format!("{master}/color"), |id| glyph.layers.iter().any(|layer| layer.id == id))
        {
            let mut color = Layer::new(master.as_str(), width);
            color.id = id;
            color.info.attrs.full_color = true;
            color.shapes = colors;
            let at = glyph.layers.iter().rposition(|layer| layer.master == master).map_or(glyph.layers.len(), |at| at + 1);
            glyph.layers.insert(at, color);
        }
    }
}
