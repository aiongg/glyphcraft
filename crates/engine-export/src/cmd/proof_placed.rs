//! The layout `placed` of `font.proof`: pages that were set elsewhere, printed as they stand.
//!
//! The caller breaks the lines and fills the columns; it gives the place of each line and the glyphs in it. So a page shown
//! on the screen has the same lines on paper, whatever its columns, line spacing, sizes and styles. The outlines come
//! from the document's drawings, at its masters and between them, as the window shows them; nothing is compiled. A drawing that
//! is left out of the interpolation is not printed: its glyph looks as in a style there ([`crate::finished`]).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_compile::drawing::shown_outline;
use glyphcraft_geom::{BezPath, PathEl, Shape as _};
use glyphcraft_model::alternates::switches_at;
use glyphcraft_model::guide_follow::{Holder, placed};
use glyphcraft_model::{Font, Glyph, Layer, metric};
use glyphcraft_proof::{
    Colors as _, MAX_VECTOR_GLYPHS, MAX_VECTOR_MARKS, MAX_VECTOR_SEGMENTS, Mark, PageMark, PlacedLetter, PlacedPages, ProofOptions, VectorInk,
};
use serde_json::{Map, Value};

use super::Result;
use super::proof::Source;
use super::proof_color::{Letters, Place};
use super::view_export::{guide_line, key_of, nodes, segments};
use crate::EngineError;
use crate::interp_cache::{InterpCache, ViewError, unblended};
use crate::params::Params;

/// The name of the layout.
pub(super) const LAYOUT: &str = "placed";
/// Most sheets of paper, and most glyphs, labels and frames on all of them together.
pub const MAX_PLACED_SHEETS: usize = 500;
pub const MAX_PLACED: usize = 250_000;
/// Most styles the lines are set in.
const MAX_STYLES: usize = 1_000;
/// Longest label, in bytes.
const MAX_LABEL: usize = 1_000;
/// The sizes of a line and of a label, in points.
const SIZES: std::ops::RangeInclusive<f64> = 1.0..=2_000.0;
/// Largest place on a sheet, in points, and in a line, in font units, to either side.
const MAX_POINTS: f64 = 100_000.0;
const MAX_UNITS: f64 = 10_000_000.0;
/// Glyphs interpolated in one go.
const BATCH: usize = 400;
/// The frame in place of a glyph without a drawing: its least width, its height and the room at its sides, in ems.
const LEAST: f64 = 0.3;
const HIGH: f64 = 0.6;
const SIDE: f64 = 0.05;
/// How far guides go beyond a letter's heights, in ems.
const BEYOND: f64 = 0.1;
/// The parameters that go with the layout; another would have no effect.
const KEYS: &[&str] = &["document", "layout", "placed", "pageSize", "color", "format", "output", "outputDir", "noClobber", "labelFont", "foot"];

enum Style {
    /// The master with this id.
    Master(String),
    /// A place between the masters, one coordinate per axis.
    Location(Vec<f64>),
}

struct Line {
    /// Points per em.
    size: f64,
    at: [f64; 2],
    /// `at` is the middle of the line, not its left end.
    middle: bool,
    /// The place in [`Placed::used`] of each glyph, and how far right and up of `at` it stands, in font units.
    glyphs: Vec<(usize, f64, f64)>,
}

#[derive(Default)]
struct Sheet {
    /// The labels and frames.
    marks: Vec<PageMark>,
    lines: Vec<Line>,
    /// Labels that say the advance width of a line's first glyph: the place in `marks`, and the line.
    widths: Vec<(usize, usize)>,
}

/// A glyph in one style.
struct Used {
    style: usize,
    glyph: String,
}

/// What the letters of the pages show.
#[derive(Clone, Copy)]
struct Parts {
    /// Their shapes are filled; otherwise they have a light fill and a thin contour.
    filled: bool,
    /// The nodes and handles of their paths.
    nodes: bool,
    /// Their own guides and those of their master, in the room of each letter.
    guides: bool,
}

/// The pages as they were given, for one font.
pub(super) struct Placed {
    size: [f64; 2],
    parts: Parts,
    styles: Vec<Style>,
    sheets: Vec<Sheet>,
    used: Vec<Used>,
}

/// Whether `params` ask for this layout.
pub(super) fn asked(params: &Value) -> bool {
    params.get("layout").and_then(Value::as_str) == Some(LAYOUT)
}

/// `value` as an object with no other keys than `keys`.
fn object<'v>(p: &Params<'_>, value: &'v Value, what: &str, keys: &[&str]) -> Result<&'v Map<String, Value>> {
    let map = value.as_object().ok_or_else(|| p.bad(format!("{what} must be an object")))?;
    match map.keys().find(|key| !keys.contains(&key.as_str())) {
        Some(key) => Err(p.bad(format!("{what} has no `{key}`: it takes {}", keys.join(", ")))),
        None => Ok(map),
    }
}

fn list<'v>(p: &Params<'_>, map: &'v Map<String, Value>, key: &str) -> Result<&'v [Value]> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(&[]),
        Some(Value::Array(list)) => Ok(list),
        Some(_) => Err(p.bad(format!("`{key}` of `placed` must be a list"))),
    }
}

fn number(p: &Params<'_>, value: Option<&Value>, key: &str, most: f64) -> Result<f64> {
    let number = value.and_then(Value::as_f64).filter(|v| v.is_finite() && v.abs() <= most);
    number.ok_or_else(|| p.bad(format!("`{key}` holds numbers from -{most} to {most}")))
}

fn numbers<const N: usize>(p: &Params<'_>, value: Option<&Value>, key: &str) -> Result<[f64; N]> {
    let given = value.and_then(Value::as_array).filter(|list| list.len() == N).ok_or_else(|| p.bad(format!("`{key}` needs {N} numbers")))?;
    let mut out = [0.0; N];
    for (to, value) in out.iter_mut().zip(given) {
        *to = number(p, Some(value), key, MAX_POINTS)?;
    }
    Ok(out)
}

fn size(p: &Params<'_>, map: &Map<String, Value>) -> Result<f64> {
    let size = map.get("size").and_then(Value::as_f64).filter(|size| SIZES.contains(size));
    size.ok_or_else(|| p.bad(format!("a line and a label of `placed` need `size`, from {} to {} points", SIZES.start(), SIZES.end())))
}

fn flag(p: &Params<'_>, map: &Map<String, Value>, key: &str) -> Result<bool> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(false),
        Some(value) => value.as_bool().ok_or_else(|| p.bad(format!("`{key}` of `placed` must be true or false"))),
    }
}

fn style(p: &Params<'_>, font: &Font, value: &Value) -> Result<Style> {
    let map = object(p, value, "a style of `placed`", &["master", "location"])?;
    match (map.get("master"), map.get("location")) {
        (Some(master), None) => {
            let name = master.as_str().ok_or_else(|| p.bad("`master` of a style is a master's id or name"))?;
            let found = font.masters.iter().find(|m| m.id == name).or_else(|| font.masters.iter().find(|m| m.name == name));
            found.map(|m| Style::Master(m.id.clone())).ok_or_else(|| p.bad(format!("no master has the id or name `{name}`")))
        }
        (None, Some(location)) => {
            let given = location.as_array().filter(|list| !list.is_empty() && list.len() == font.axes.len());
            let given = given.ok_or_else(|| p.bad(format!("`location` of a style needs a number for each axis of the font: {}", font.axes.len())))?;
            Ok(Style::Location(given.iter().map(|v| number(p, Some(v), "location", MAX_UNITS)).collect::<Result<_>>()?))
        }
        _ => Err(p.bad("a style of `placed` is {master} or {location}")),
    }
}

/// Reads and checks the pages in `p`, for `font`.
pub(super) fn read(p: &Params<'_>, raw: &Value, font: &Font) -> Result<Placed> {
    if let Some(key) = raw.as_object().and_then(|map| map.keys().find(|key| !KEYS.contains(&key.as_str()))) {
        return Err(p.bad(format!("`{key}` does not apply to the layout {LAYOUT}: it takes {}", KEYS.join(", "))));
    }
    if !p.bool_or("document", false)? {
        return Err(p.bad(format!("the layout {LAYOUT} proofs the active document: give `document` true")));
    }
    if p.opt_str("format")?.is_some_and(|format| format != "pdf" && format != "svg") {
        return Err(p.bad(format!("the layout {LAYOUT} makes PDF or SVG pages")));
    }
    let size = match p.get("pageSize") {
        None => ProofOptions::default().page_size,
        given => numbers(p, given, "pageSize")?,
    };
    let given = p.get("placed").ok_or_else(|| p.bad(format!("the layout {LAYOUT} needs `placed`")))?;
    let map = object(p, given, "`placed`", &["styles", "sheets", "filled", "nodes", "guides"])?;
    let parts = Parts {
        filled: map.get("filled").is_none_or(Value::is_null) || flag(p, map, "filled")?,
        nodes: flag(p, map, "nodes")?,
        guides: flag(p, map, "guides")?,
    };
    let styles = list(p, map, "styles")?;
    let sheets = list(p, map, "sheets")?;
    if styles.len() > MAX_STYLES {
        return Err(p.bad(format!("`placed` takes at most {MAX_STYLES} styles")));
    }
    if sheets.is_empty() || sheets.len() > MAX_PLACED_SHEETS {
        return Err(p.bad(format!("`placed` takes from 1 to {MAX_PLACED_SHEETS} sheets")));
    }
    let styles = styles.iter().map(|value| style(p, font, value)).collect::<Result<Vec<_>>>()?;
    let mut reader = Reader { p, font, styles: styles.len(), left: MAX_PLACED, known: HashMap::new(), used: Vec::new() };
    let sheets = sheets.iter().map(|value| reader.sheet(value)).collect::<Result<Vec<_>>>()?;
    let used = reader.used;
    Ok(Placed { size, parts, styles, sheets, used })
}

struct Reader<'a, 'p> {
    p: &'a Params<'p>,
    font: &'a Font,
    styles: usize,
    /// How many more glyphs, labels and frames the pages take.
    left: usize,
    /// The place in `used` of each glyph, by style.
    known: HashMap<(usize, &'a str), usize>,
    used: Vec<Used>,
}

impl<'a> Reader<'a, '_> {
    fn take(&mut self, count: usize) -> Result<()> {
        let left = self.left.checked_sub(count);
        self.left = left.ok_or_else(|| self.p.bad(format!("`placed` holds at most {MAX_PLACED} glyphs, labels and boxes")))?;
        Ok(())
    }

    fn sheet(&mut self, value: &'a Value) -> Result<Sheet> {
        let p = self.p;
        let map = object(p, value, "a sheet of `placed`", &["lines", "labels", "boxes"])?;
        let (lines, labels, boxes) = (list(p, map, "lines")?, list(p, map, "labels")?, list(p, map, "boxes")?);
        self.take(labels.len().saturating_add(boxes.len()))?;
        let mut sheet = Sheet::default();
        for value in boxes {
            sheet.marks.push(PageMark::Frame(numbers(p, Some(value), "boxes")?));
        }
        for value in labels {
            let map = object(p, value, "a label of `placed`", &["text", "widthOf", "size", "at", "middle"])?;
            let text = match (map.get("text"), map.get("widthOf")) {
                (Some(text), None) => text.as_str().filter(|text| text.len() <= MAX_LABEL),
                (None, Some(line)) => {
                    let line = line.as_u64().and_then(|line| usize::try_from(line).ok()).filter(|line| *line < lines.len());
                    let line = line.ok_or_else(|| p.bad("`widthOf` of a label is the place of one of the sheet's lines, from 0"))?;
                    sheet.widths.push((sheet.marks.len(), line));
                    Some("")
                }
                _ => None,
            };
            let text = text.ok_or_else(|| p.bad(format!("a label of `placed` needs `text` of at most {MAX_LABEL} bytes, or `widthOf`")))?;
            let at = numbers(p, map.get("at"), "at")?;
            sheet.marks.push(PageMark::Label { text: text.to_string(), at, size: size(p, map)?, middle: flag(p, map, "middle")? });
        }
        for value in lines {
            sheet.lines.push(self.line(value)?);
        }
        Ok(sheet)
    }

    fn line(&mut self, value: &'a Value) -> Result<Line> {
        let p = self.p;
        let map = object(p, value, "a line of `placed`", &["style", "size", "at", "middle", "glyphs", "offsets", "raised"])?;
        let style = match map.get("style") {
            None | Some(Value::Null) => 0,
            Some(value) => value.as_u64().and_then(|n| usize::try_from(n).ok()).unwrap_or(usize::MAX),
        };
        if style >= self.styles {
            return Err(p.bad("`style` of a line is the place of one of the styles of `placed`, from 0"));
        }
        let (names, offsets, raised) = (list(p, map, "glyphs")?, list(p, map, "offsets")?, list(p, map, "raised")?);
        if offsets.len() != names.len() || !(raised.is_empty() || raised.len() == names.len()) {
            return Err(p.bad("a line of `placed` needs one of `offsets` for each of its `glyphs`, and as many of `raised` or none"));
        }
        self.take(names.len())?;
        let size = size(p, map)?;
        let mut glyphs = Vec::with_capacity(names.len());
        for (i, (name, x)) in names.iter().zip(offsets).enumerate() {
            let name = name.as_str().ok_or_else(|| p.bad("`glyphs` of a line holds glyph names"))?;
            let x = number(p, Some(x), "offsets", MAX_UNITS)?;
            let y = raised.get(i).map_or(Ok(0.0), |y| number(p, Some(y), "raised", MAX_UNITS))?;
            glyphs.push((self.glyph(style, name)?, x, y));
        }
        Ok(Line { size, at: numbers(p, map.get("at"), "at")?, middle: flag(p, map, "middle")?, glyphs })
    }

    /// The place in `used` of the glyph `name` in a style.
    fn glyph(&mut self, style: usize, name: &'a str) -> Result<usize> {
        if let Some(nth) = self.known.get(&(style, name)).copied() {
            return Ok(nth);
        }
        if self.font.glyph(name).is_none() {
            return Err(self.p.bad(format!("the font has no glyph `{name}`")));
        }
        let nth = self.used.len();
        self.known.insert((style, name), nth);
        self.used.push(Used { style, glyph: name.to_string() });
        Ok(nth)
    }
}

/// A glyph in one style, drawn.
#[derive(Default)]
struct Drawn {
    /// Its place among the letters of the pages; `None` for one that has no drawing.
    letter: Option<usize>,
    /// Its advance, in font units.
    width: f64,
    /// Its nodes and handles, and its guides, in font units with y up from its origin.
    nodes: Vec<Mark>,
    guides: Vec<Mark>,
}

/// The closed contours of `outline`: an open path is not ink, so a filled page leaves it out.
fn closed_only(outline: &BezPath) -> BezPath {
    let mut kept = Vec::new();
    let mut contour = Vec::new();
    for el in outline.elements() {
        if matches!(el, PathEl::MoveTo(_)) {
            contour.clear();
        }
        contour.push(*el);
        if matches!(el, PathEl::ClosePath) {
            kept.append(&mut contour);
        }
    }
    BezPath::from_vec(kept)
}

/// The letters of the pages as they are made.
struct Making<'a> {
    parts: Parts,
    source: &'a Source,
    letters: Vec<PlacedLetter>,
    /// The style of each letter.
    styles: Vec<usize>,
    drawn: Vec<Drawn>,
    /// How many segments the outlines may still have, and how many nodes, handles and guides the letters.
    left: usize,
    marks_left: usize,
}

/// Where a letter is drawn from: the font, its master, and the font whose drawing has the nodes.
struct From<'a> {
    font: &'a Font,
    master: &'a str,
    nodes: &'a Font,
}

impl Making<'_> {
    /// Draws the glyph `nth` of `used`.
    fn draw(&mut self, p: &Params<'_>, (nth, used): (usize, &Used), at: &From<'_>, colors: Option<&Letters>) -> Result<()> {
        let From { font: from, master, .. } = *at;
        let Some(glyph) = from.glyph(&used.glyph) else { return Ok(()) };
        let Some(layer) = glyph.layer(master) else { return Ok(()) };
        let outline = shown_outline(from, glyph, master).unwrap_or_default();
        let segments = segments(&closed_only(&outline));
        let left = self.left.checked_sub(segments.len());
        self.left = left.ok_or_else(|| p.bad(format!("the outlines have more than {MAX_VECTOR_SEGMENTS} segments: print fewer glyphs")))?;
        if self.letters.len() >= MAX_VECTOR_GLYPHS {
            return Err(p.bad(format!("the pages use more than {MAX_VECTOR_GLYPHS} different letters: print fewer glyphs")));
        }
        let color = colors.is_some_and(|colors| colors.has(&used.glyph));
        let width = if layer.width.is_finite() { layer.width } else { 0.0 };
        let drawing = at.nodes.glyph(&used.glyph).and_then(|glyph| Some((&**glyph, glyph.layer(master)?))).unwrap_or((&**glyph, layer));
        let nodes = if self.parts.nodes { self.nodes(p, drawing.1)? } else { Vec::new() };
        let guides = if self.parts.guides { self.guides(p, at.nodes, drawing, master, &outline)? } else { Vec::new() };
        if let Some(drawn) = self.drawn.get_mut(nth) {
            *drawn = Drawn { letter: Some(self.letters.len()), width, nodes, guides };
            self.letters.push(PlacedLetter { name: used.glyph.clone(), segments, color });
            self.styles.push(used.style);
        }
        Ok(())
    }

    fn count(&mut self, p: &Params<'_>) -> Result<()> {
        self.marks_left = self.marks_left.checked_sub(1).ok_or_else(|| too_many(p))?;
        Ok(())
    }

    fn nodes(&mut self, p: &Params<'_>, layer: &Layer) -> Result<Vec<Mark>> {
        let mut marks = Vec::new();
        nodes(layer, |x, y| [x, y], &mut |mark| {
            self.count(p)?;
            marks.push(mark);
            Ok::<(), EngineError>(())
        })?;
        Ok(marks)
    }

    /// The guides of `layer` and those of its master that are for `glyph`, as far as the letter goes: its advance and the
    /// heights of the font, and more where the outline does.
    fn guides(&mut self, p: &Params<'_>, font: &Font, (glyph, layer): (&Glyph, &Layer), master: &str, outline: &BezPath) -> Result<Vec<Mark>> {
        let em = f64::from(font.units_per_em.max(1));
        let Ok(master) = font.master(master) else { return Ok(Vec::new()) };
        let width = if layer.width.is_finite() { layer.width } else { 0.0 };
        let mut room =
            [0.0, font.metric_pos(master, metric::DESCENDER, -0.2 * em), width.max(0.0), font.metric_pos(master, metric::ASCENDER, 0.8 * em)];
        let bounds = outline.bounding_box();
        if !outline.elements().is_empty() && [bounds.x0, bounds.y0, bounds.x1, bounds.y1].iter().all(|v| v.is_finite()) {
            room = [room[0].min(bounds.x0), room[1].min(bounds.y0), room[2].max(bounds.x1), room[3].max(bounds.y1)];
        }
        let room = [room[0], -room[3] - BEYOND * em, room[2], -room[1] + BEYOND * em];
        let hidden = super::guide::out_of_scope(font, &self.source.glyph_data, glyph, master);
        let own = layer.info.guides.iter().map(|guide| placed(guide, Holder::Layer, layer.width));
        let shared =
            master.guides.iter().enumerate().filter(|(at, _)| !hidden.contains(at)).map(|(_, guide)| placed(guide, Holder::Master, layer.width));
        let mut marks = Vec::new();
        for guide in own.chain(shared) {
            if let Some((from, to)) = guide_line(&guide, |x, y| [x, -y], room) {
                self.count(p)?;
                marks.push(Mark::Line { from: [from[0], -from[1]], to: [to[0], -to[1]], ink: VectorInk::Guide });
            }
        }
        Ok(marks)
    }
}

fn too_many(p: &Params<'_>) -> EngineError {
    p.bad(format!("the letters show more than {MAX_VECTOR_MARKS} nodes, handles and guides: print fewer glyphs"))
}

impl Placed {
    /// How many sheets there are.
    pub(super) fn count(&self) -> usize {
        self.sheets.len()
    }

    /// The family, and the master when all lines are of one.
    pub(super) fn label(&self, font: &Font) -> String {
        let style = match self.styles.as_slice() {
            [Style::Master(id)] => font.master(id).map_or("", |master| master.name.as_str()),
            _ => "",
        };
        format!("{} {style}", font.family_name).trim().to_string()
    }

    /// The pages as files: one PDF of all of them, or an SVG of each. With the letters in their colors or black.
    pub(super) fn files(&self, p: &Params<'_>, source: &Source, color: bool, svg: bool) -> Result<Vec<Vec<u8>>> {
        let font = &source.font;
        let finished = crate::finished::finished(font, Some(&source.glyph_data)).unwrap_or_else(|| Arc::clone(font));
        let Making { letters, styles, drawn, .. } = self.letters(p, source, &finished, color)?;
        let em = f64::from(font.units_per_em.max(1));
        let mut left = MAX_VECTOR_MARKS;
        let pages = self.sheets.iter().map(|sheet| page(sheet, &drawn, em, &mut left).ok_or_else(|| too_many(p))).collect::<Result<_>>()?;
        let pages = PlacedPages {
            title: self.label(font),
            foot: super::proof::foot_line(p)?,
            size: self.size,
            outlined: !self.parts.filled,
            letters,
            pages,
            label_font: super::proof::label_font(p)?,
        };
        // The colors of one style at a time, with the files and drawings they keep: the letters go by style.
        let mut colors: Option<(usize, Letters)> = None;
        let mut drawing = |letter: usize, pixels_per_unit: f64| {
            let style = *styles.get(letter)?;
            if colors.as_ref().is_none_or(|(of, _)| *of != style) {
                colors = Some((style, self.colors(source, &finished, style)?));
            }
            let (_, colors) = colors.as_mut()?;
            colors.drawing(&pages.letters.get(letter)?.name, pixels_per_unit)
        };
        if svg {
            return (0..pages.pages.len()).map(|page| Ok(glyphcraft_proof::write_page_svg(&pages, page, &mut drawing)?.into_bytes())).collect();
        }
        Ok(vec![glyphcraft_proof::write_pages(&pages, &mut drawing)?])
    }

    /// The colors of the letters in the style `nth`: at a master those of `finished`.
    fn colors(&self, source: &Source, finished: &Arc<Font>, nth: usize) -> Option<Letters> {
        let (font, place) = match self.styles.get(nth)? {
            Style::Master(id) => (finished, Place::master(finished, id)),
            Style::Location(location) => (&source.font, Place::Location(location.clone())),
        };
        Some(Letters::at(Arc::clone(font), source.revision, place, Arc::clone(&source.assets)))
    }

    /// The letters of every style: at a master as `finished` has them ([`crate::finished::finished`]).
    fn letters<'s>(&self, p: &Params<'_>, source: &'s Source, finished: &Arc<Font>, color: bool) -> Result<Making<'s>> {
        let font = &source.font;
        let drawn = self.used.iter().map(|_| Drawn::default()).collect();
        let mut making = Making {
            parts: self.parts,
            source,
            letters: Vec::new(),
            styles: Vec::new(),
            drawn,
            left: MAX_VECTOR_SEGMENTS,
            marks_left: MAX_VECTOR_MARKS,
        };
        let mut blends = InterpCache::new();
        for (nth, style) in self.styles.iter().enumerate() {
            let used: Vec<(usize, &Used)> = self.used.iter().enumerate().filter(|(_, used)| used.style == nth).collect();
            let colors = if color { self.colors(source, finished, nth) } else { None };
            let (own, location) = match style {
                Style::Master(id) => {
                    let Ok(master) = font.master(id) else { continue };
                    let location = (0..font.axes.len()).map(|i| master.location.design(&font.axes, i)).collect();
                    (Some(id.as_str()), location)
                }
                Style::Location(location) => (None, location.clone()),
            };
            // At a master, only a glyph with another form for a range of weights has to be made.
            let switches = |used: &Used| font.glyph(&used.glyph).is_some_and(|glyph| switches_at(font, glyph, &location));
            let (made, drawn): (Vec<_>, Vec<_>) = used.into_iter().partition(|(_, used)| own.is_none() || switches(used));
            for one in drawn {
                if let Some(id) = own {
                    making.draw(p, one, &From { font: finished, master: id, nodes: font }, colors.as_ref())?;
                }
            }
            for batch in made.chunks(BATCH) {
                let names: Vec<String> = batch.iter().map(|(_, used)| used.glyph.clone()).collect();
                let view = match (blends.location_drawings(font, source.revision, &location, &names), own) {
                    (Ok(view), _) => Some(view),
                    (Err(e), own) => match (ViewError::from(e).refusing(|message| p.bad(message)), own) {
                        (EngineError::Cancelled, _) => return Err(EngineError::Cancelled),
                        (e, None) => return Err(e),
                        (_, Some(_)) => None,
                    },
                };
                for one in batch {
                    let whole = unblended(font, view.as_deref(), &one.1.glyph.as_str().into()).is_none();
                    let there = view
                        .as_deref()
                        .filter(|_| whole)
                        .and_then(|view| Some(From { font: view, master: view.masters.first()?.id.as_str(), nodes: view }));
                    // A glyph with a part that does not blend is not drawn without that part: a master has its own drawing.
                    if let Some(from) = there.or_else(|| own.map(|id| From { font: finished, master: id, nodes: font })) {
                        making.draw(p, *one, &from, colors.as_ref())?;
                    }
                }
            }
        }
        Ok(making)
    }
}

/// What stands on a sheet, the guides over the letters and the nodes over both; `em` is the font's units per em and `left`
/// how many more nodes, handles and guides the pages take. `None` when that is too few.
fn page(sheet: &Sheet, drawn: &[Drawn], em: f64, left: &mut usize) -> Option<Vec<PageMark>> {
    let mut marks = sheet.marks.clone();
    for (mark, line) in &sheet.widths {
        let first = sheet.lines.get(*line).and_then(|line| line.glyphs.first()).and_then(|(nth, ..)| drawn.get(*nth));
        if let (Some(first), Some(PageMark::Label { text, .. })) = (first, marks.get_mut(*mark)) {
            *text = format!("{}", first.width.round());
        }
    }
    let (mut guides, mut nodes) = (Vec::new(), Vec::new());
    // A guide of the master is in one place for all marks on a letter.
    let mut seen = HashSet::new();
    for line in &sheet.lines {
        let scale = line.size / em;
        let last = line.glyphs.last().and_then(|(nth, x, _)| Some(x + drawn.get(*nth)?.width));
        let shift = last.filter(|_| line.middle).map_or(0.0, |end| end / 2.0);
        let [start, baseline] = line.at;
        for (nth, x, y) in &line.glyphs {
            let Some(glyph) = drawn.get(*nth) else { continue };
            let (x, y) = (start + (x - shift) * scale, baseline - y * scale);
            marks.push(match glyph.letter {
                Some(letter) => PageMark::Letter { letter, at: [x, y], scale },
                None => {
                    let wide = (glyph.width * scale).max(LEAST * line.size) - 2.0 * SIDE * line.size;
                    PageMark::Frame([x + SIDE * line.size, y - HIGH * line.size, wide, HIGH * line.size])
                }
            });
            *left = left.checked_sub(glyph.guides.len().saturating_add(glyph.nodes.len()))?;
            let at = |[px, py]: [f64; 2]| [x + px * scale, y - py * scale];
            let moved = |mark: &Mark| match *mark {
                Mark::Line { from, to, ink } => Mark::Line { from: at(from), to: at(to), ink },
                Mark::Node { at: place, on_curve } => Mark::Node { at: at(place), on_curve },
                other => other,
            };
            guides.extend(glyph.guides.iter().map(moved).filter(|mark| match mark {
                Mark::Line { from, to, .. } => seen.insert(key_of(*from, *to)),
                _ => true,
            }));
            nodes.extend(glyph.nodes.iter().map(moved));
        }
    }
    marks.extend(guides.into_iter().chain(nodes).map(PageMark::Drawing));
    Some(marks)
}
