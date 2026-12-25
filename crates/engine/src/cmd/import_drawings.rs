//! File › Import › Outlines with `as`: drawing files that become glyphs of their own, icons or letters, at a size that suits
//! the font.
//!
//! [`Drawings::read`] reads the files once. [`Settings`] say what becomes of them, [`Drawings::usual`] what they are at the
//! start. [`Drawings::plan`] gives each file its glyph, its code and what stands in the way, [`Outline::fit`] its place in a
//! master. `file.importPlan` tells all of that without a change, `file.importOutlines` carries it out, and a window that
//! shows the files before the import calls the same functions.

use std::collections::{BTreeMap, HashMap, HashSet};

use glyphcraft_geom::{Affine, BezPath, ParamCurve as _, Rect, Shape as _, round_to_grid};
use glyphcraft_io_svg::glyph_name_for_file;
use glyphcraft_model::glyphdata::{GlyphData, validate};
use glyphcraft_model::{Dimension, Font, Glyph, Layer, MAX_NAME_LEN, Master, Metrics, Path, Shape, data_props, insert_by_sort_key};
use glyphcraft_spacing::WIDTH_RANGE;
use serde_json::{Map, Value, json};

pub use super::clipboard::MAX_IMPORT_FILES;
use super::clipboard::{Drawing, MAX_IMPORT_NODES, SAME_HEIGHT, import_files, read_bytes, read_drawing};
use super::common::{LOCKED, grid, in_range, master_metrics};
use super::glyph_set::fresh_glyph;
use super::*;
use crate::EngineError;
use crate::params::{Params, codepoint};

/// A drawing whose page is lower than this many units is read at the height [`FINE`]: the readers keep a thousandth of a
/// unit, which shows once such a drawing is as high as a letter.
const SMALL: f64 = 16.0;
/// The height the page of a drawing gets that is too small or too large to be read as it is.
const FINE: f64 = 4_000.0;
/// The room beside a drawing at the start, in thousandths of the em.
const SIDEBEARING: f64 = 50.0;
/// The first code icons get: the private use area begins just before.
const FIRST_CODE: u32 = 0xE001;
/// The private use area of the first plane, and where the next one begins.
const PRIVATE_USE: std::ops::RangeInclusive<u32> = 0xE000..=0xF8FF;
const MORE_PRIVATE_USE: u32 = 0xF_0000;
/// The name of a file whose own name has nothing a glyph's name can have.
const NAMELESS: &str = "icon";
/// Most contours, and most nodes, whose nesting is worked out for a drawing filled by the even-odd rule.
const MAX_NESTED: (usize, usize) = (400, 20_000);

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "file.importPlan",
            "Plan Import",
            [],
            None,
            "{files: [paths], as?, size?, width?, sidebearings?, unicodeFrom?, names?, existing?: as for file.importOutlines with `as`; each one left out is what suits the files, `as` and `size` too, master?: id (default: the first master)} what file.importOutlines would make of drawing files, without a change: the settings as they stand, and for each file its glyph, code and place. `exists` says that the font, or a file before it, has the name already, and `addAs` the name it gets beside that one; `glyph` is left out for a file that stays out → {as, size, width, sidebearings, unicodeFrom: hex | \"none\", count: glyphs it would import, items: [{file, name, exists?: true, addAs?: name, existing?: \"replace\" | \"add\" | \"skip\", glyph?: name, replaces?: true, unicode?: hex, advance?: number, bounds?: [xMin, yMin, xMax, yMax], notes?, error?}]}",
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

const KINDS: &[(&str, Kind)] = &[("icons", Kind::Icons), ("glyphs", Kind::Glyphs)];
const SIZES: &[(&str, Size)] =
    &[("artboard", Size::Artboard), ("capHeight", Size::CapHeight), ("xHeight", Size::XHeight), ("original", Size::Original)];
const WIDTHS: &[(&str, Width)] = &[("artboard", Width::Artboard), ("sidebearings", Width::Sidebearings)];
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
}

impl Settings {
    /// The parameters of `file.importOutlines` that carry out `plan`.
    pub fn params(&self, plan: &Plan) -> Value {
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
    /// The advance width of the glyph.
    pub advance: f64,
}

/// The outlines of a file, y up, in units of its own.
#[derive(Clone, Debug)]
pub struct Outline {
    paths: Vec<Path>,
    /// The box of the curves.
    area: Rect,
    /// The box of all points, handles included.
    reach: Rect,
    /// How many units here one unit of the file has.
    unit: f64,
    artboard: Option<Rect>,
    svg: bool,
    /// What the reader left out.
    notes: Option<String>,
}

impl Outline {
    fn new(drawing: Drawing, unit: f64, artboard: Option<Rect>) -> std::result::Result<Outline, String> {
        let Drawing { paths, notes, svg, .. } = drawing;
        let area = paths.iter().filter_map(super::transform::path_box).reduce(|a, b| a.union(b));
        let reach = glyphcraft_geom::bounds(paths.iter().flat_map(|path| path.nodes.iter().map(glyphcraft_model::Node::point)));
        let (Some(area), Some(reach)) = (area, reach) else { return Err("the file has no outlines".into()) };
        Ok(Outline { paths, area, reach, unit, artboard, svg, notes })
    }

    fn nodes(&self) -> usize {
        self.paths.iter().map(|path| path.nodes.len()).sum()
    }

    /// The curves, for a picture of the drawing.
    pub fn curves(&self) -> BezPath {
        self.paths.iter().filter_map(|path| path.to_bez().ok()).flatten().collect()
    }

    /// Whether anything of it is filled: a drawing of lines alone shows nothing in a font.
    pub fn is_filled(&self) -> bool {
        self.paths.iter().any(|path| path.closed)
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
        let (dx, advance) = match (settings.width, &self.artboard) {
            (Width::Artboard, Some(artboard)) => (-artboard.min_x() * scale, artboard.width() * scale),
            _ => (settings.sidebearings - self.area.min_x() * scale, self.area.width() * scale + 2.0 * settings.sidebearings),
        };
        let advance = round_to_grid(advance, step);
        if !WIDTH_RANGE.contains(&advance) {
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
}

/// Reads the drawing in `file`.
fn read_outline(file: &str) -> std::result::Result<Outline, String> {
    let bytes = read_bytes(file).map_err(|e| e.to_string())?;
    let plain = read_drawing(&bytes, 0.0, None);
    let again = match &plain {
        Ok(drawing) => drawing.page.is_some_and(|page| page.height < SMALL),
        // Its numbers may be beyond the range of coordinates as they are.
        Err(_) => true,
    };
    let fine = again.then(|| read_drawing(&bytes, 0.0, Some(FINE)).ok()).flatten();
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
    if drawing.svg && bytes.windows(7).any(|word| word == b"evenodd") {
        turn_holes(&mut drawing.paths);
    }
    Outline::new(drawing, unit, artboard)
}

/// Makes every other contour of a drawing filled by the even-odd rule run the other way, from the outside in: a font fills
/// by the nonzero rule, and the holes would be gone.
fn turn_holes(paths: &mut [Path]) {
    if paths.len() > MAX_NESTED.0 || paths.iter().map(|path| path.nodes.len()).sum::<usize>() > MAX_NESTED.1 {
        return;
    }
    let closed = |(i, path): (usize, &Path)| {
        let curve = path.closed.then(|| path.to_bez().ok()).flatten()?;
        let first = curve.segments().next()?.start();
        let area = curve.area();
        Some((i, curve, first, area))
    };
    let all: Vec<(usize, BezPath, glyphcraft_geom::Point, f64)> = paths.iter().enumerate().filter_map(closed).collect();
    let turned: Vec<usize> = all
        .iter()
        .filter(|(i, _, first, area)| {
            let holds =
                |other: &&(usize, BezPath, glyphcraft_geom::Point, f64)| other.0 != *i && other.3.abs() > area.abs() && other.1.winding(*first) != 0;
            let filled = all.iter().filter(holds).count().is_multiple_of(2);
            (*area > 0.0) != filled
        })
        .map(|(i, ..)| *i)
        .collect();
    for i in turned {
        if let Some(path) = paths.get_mut(i)
            && let Ok(other) = super::node::reversed(path)
        {
            *path = other;
        }
    }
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
        }
    }

    /// What `settings` make of the files in `font`.
    pub fn plan(&self, font: &Font, data: &GlyphData, settings: &Settings) -> Plan {
        let (metrics, step) = (font.masters.iter().map(|m| master_metrics(font, m)).collect::<Vec<_>>(), grid(font));
        let mut codes = codes_of(font);
        let mut next = settings.unicode_from;
        let mut names = Names { font, given: HashSet::new(), last: HashMap::new() };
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
            });
            codes.extend(item.unicode);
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
}

/// The names that are given in an import.
struct Names<'a> {
    font: &'a Font,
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
            // Nothing is lost where nothing is drawn.
            let empty = there.is_some_and(|glyph| glyph.layers.iter().all(|layer| layer.shapes.is_empty()));
            let usual = if item.can_replace && empty { Existing::Replace } else { Existing::Add };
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
    let mut out = drawings.usual(font);
    out.kind = choice(p, "as", KINDS)?.unwrap_or(out.kind);
    out.size = choice(p, "size", SIZES)?.unwrap_or(out.size);
    out.width = choice(p, "width", WIDTHS)?.unwrap_or(out.width);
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
    let long = |key: &str, len: usize| p.bad(format!("`{key}` has {len} entries for {count} files: give one for each file"));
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

fn import_plan(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("file.importPlan", p)?;
    let drawings = Drawings::read(import_files(&p)?);
    let (data, font) = (s.glyph_data()?, s.font()?);
    let master = match p.opt_str("master")? {
        Some(id) => font.master(id)?,
        None => font.default_master()?,
    };
    let (metrics, step) = room_in(font, master);
    let settings = settings(&p, &drawings, font)?;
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
                put("advance", json!(fit.advance));
                put("bounds", json!([at.min_x(), at.min_y(), at.max_x(), at.max_y()].map(|v| round_to_grid(v, step))));
            }
            if let Some(notes) = &outline.notes {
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
    /// The master, its drawing and its advance width.
    layers: Vec<(String, Vec<Path>, f64)>,
    notes: Option<String>,
}

/// `file.importOutlines` with `as`.
pub(super) fn import(s: &mut Session, p: &Params) -> Result<Value> {
    if let Some(key) = ["glyphs", "layer", "side", "onMissingGlyph", "scale"].into_iter().find(|key| p.get(key).is_some()) {
        return Err(p.bad(format!("`{key}` is for an import into glyphs of the font, without `as`")));
    }
    let drawings = Drawings::read(import_files(p)?);
    let data = s.glyph_data()?;
    let font = s.font()?;
    let settings = settings(p, &drawings, font)?;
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
        let place = |(id, metrics): &(String, Metrics)| {
            let fit = outline.fit(&settings, metrics, step)?;
            Ok((id.clone(), outline.placed(fit, step), fit.advance))
        };
        match masters.iter().map(place).collect::<std::result::Result<Vec<_>, String>>() {
            Ok(layers) => {
                jobs.push(Job { file: item.file, glyph, replaces: item.replaces, unicode: item.unicode, layers, notes: outline.notes.clone() });
            }
            Err(why) => failed.push((item.file, why)),
        }
    }
    if jobs.is_empty()
        && let Some((file, why)) = failed.first()
    {
        let more = if failed.len() > 1 { format!(" ({} more files failed)", failed.len() - 1) } else { String::new() };
        return Err(p.bad(format!("nothing was imported: {file}: {why}{more}")));
    }

    let (mut imported, mut added, mut replaced) = (Vec::new(), Vec::new(), Vec::new());
    if !jobs.is_empty() {
        s.edit("Import Outlines", |font| {
            let mut new = Vec::new();
            for job in jobs {
                let codes: Vec<u32> = job.unicode.into_iter().collect();
                let mut entry = json!({"file": job.file, "glyph": job.glyph, "paths": job.layers.first().map_or(0, |(_, paths, _)| paths.len())});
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
            Ok(())
        })?;
    }
    let failed: Vec<Value> = failed.into_iter().map(|(file, error)| json!({"file": file, "error": error})).collect();
    Ok(json!({
        "imported": imported, "added": added, "replaced": replaced, "leftOut": left_out, "unmatched": [], "failed": failed, "skipped": []
    }))
}

/// Puts `layers` into the masters of `glyph` in place of what is drawn there. The intermediate, alternate, color and smart
/// layers go, which belong to the drawing that was there; versions that were kept stay.
fn draw(glyph: &mut Glyph, layers: Vec<(String, Vec<Path>, f64)>) {
    glyph.layers.retain(|layer| layer.is_master_layer() || layer.is_backup_layer());
    if !glyph.info.parts.is_empty() {
        glyph.info.parts.clear();
    }
    for (master, paths, advance) in layers {
        if glyph.layer(&master).is_none() {
            glyph.layers.push(Layer::new(master.as_str(), advance));
        }
        let Some(layer) = glyph.layers.iter_mut().find(|layer| layer.is_master_layer() && layer.id == master) else { continue };
        layer.width = advance;
        layer.shapes = paths.into_iter().map(Shape::Path).collect();
        if !layer.info.hints.is_empty() {
            layer.info.hints.clear();
        }
    }
}
