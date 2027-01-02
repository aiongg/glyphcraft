//! Finished drawings of letters into the font: traced ones, each with the scan it was made from behind it, or with a picture.
//! Command: `glyph.addTraced`. The command of the whole way, from pages to letters, ends in [`add`] too.
//!
//! | Step | Function |
//! |---|---|
//! | The glyph of a letter of the page, and of its further drawings | [`glyph_of`], [`alternate`] |
//! | What happens to each drawing | [`plan`] |
//! | The scans: links, and how their pages are cleaned up | [`link`], [`records`] |
//! | The pictures' files | [`crate::own_pictures`] |
//! | All of it as one step of Undo | [`add`] |

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use base64::Engine as _;
use glyphcraft_features::turns::{self, Turning};
use glyphcraft_geom::{BezPath, Point, Rect, Shape as _, Vec2, path_from_svg, round_to_grid};
use glyphcraft_imagery::ImageFormat;
use glyphcraft_model::glyphdata::{GlyphData, code_point_name};
use glyphcraft_model::{
    Adjustment, AdjustmentKind, Anchor, FileStore, Font, Glyph, Image, Layer, LayerSide, MAX_ADJUSTMENTS, MAX_COORDINATE, MAX_GLYPHS, MAX_NAME_LEN,
    MAX_OUTLINE_ELEMENTS, Mask, PageOf, PageWork, Path, ScanPage, Shape, Traced, Transform, insert_by_sort_key, plain_path,
};
use glyphcraft_pathops::contours_from_bez;
use glyphcraft_scan::drawn::Lying;
use glyphcraft_scan::forms;
use serde_json::{Value, json};
use unicode_normalization::UnicodeNormalization as _;

use super::autotrace::to_path;
use super::common::grid;
use super::glyph_set::fresh_glyph;
use super::layers::new_layer_id;
use super::*;
use crate::EngineError;
use crate::params::Params;

pub const ID: &str = "glyph.addTraced";

/// Most drawings one call adds.
const MAX_DRAWINGS: usize = 20_000;
/// Most nodes of all of them.
const MAX_NODES: usize = 4_000_000;
/// Most pages they were found on.
const MAX_PAGES: usize = 1_000;
/// Two pages lie alike when their numbers differ by less: percent in a command are shares in the font.
const ALIKE: f64 = 1e-9;
/// Most bytes of all their pictures.
const MAX_PICTURES: usize = 1 << 30;
/// The room beside a letter without one, as a share of the em.
const USUAL_ROOM: f64 = 0.05;
/// Alternates are stylistic sets as long as those have numbers.
const LAST_SET: usize = 20;
/// The name of the background with the scan or the picture.
const SCAN: &str = "Scan";
/// Ligatures with a character of their own.
pub(super) const LIGATURES: [(&str, u32); 5] = [("ff", 0xFB00), ("fi", 0xFB01), ("fl", 0xFB02), ("ffi", 0xFB03), ("ffl", 0xFB04)];

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        "glyph.addTraced",
        "Add Traced Letters",
        [],
        None,
        "{drawings: [{name: string (the letter as the page has it: \"a\", \"fi\"; \"a.sc\" a small capital, \"1.osf\" an old-style figure, \"T.initial\" an initial), outline: SVG path data (y up, in units, (0, 0) = the letter's anchor on the baseline), scan?: {page: number (its place in `pages`, from 0), position: [x, y] (the lower left corner of the file before its page is straightened), scale: units for one pixel of the file, or for one point of a PDF, pivot: [x, y] (what the page is straightened around), mask: SVG path data (closed paths: what shows of the scan)} (all in units from the anchor), picture?: {png: base64, anchor: [x, y] (in pixels from the bottom left), unitsPerPixel: number} (in place of `scan`), left?, right?: number (sidebearings; default: 5 % of the em), leftCut?, rightCut?: [x, y] (where joined writing was cut from its neighbours, in units from the anchor: the anchors `entry` and `exit`)}], pages?: [{file: path of a scan, page?: number (of a PDF, from 1), sum?: string (the first 32 hexadecimal digits of the SHA-256 of the file the drawings were made from: nothing is added when the file is another one by now), adjustments?: [{kind: \"levels\" | \"invert\" | \"evenPaper\" | \"straighten\", black?, white?: percent, angle?: degrees, tilt?: [across, down] (percent), photo?: [lean, height]}] (the first one applied comes first; where the font straightens the page in the same way already, its own stay), work?: {kind: \"print\" | \"handwriting\", script, …} (what was done on the page, as image.getTracedPage tells it: the font keeps it for the next time the page is opened, in place of what it has of that page)}], master?: id (default: the first), existing?: \"keep\" | \"replace\" | \"background\" (default: keep; what happens to glyphs that are drawn in this master), alternatesInTurn?: bool (default: false; rules in `calt` give a letter with several drawings another one each time it comes again), space?: number (width of the space, where the font has none or nothing is drawn yet)} put finished drawings into the font as one step of Undo. The first drawing of a name is the glyph, the next ones its alternates a.ss01, a.ss02… Each scan is linked, and lies locked on a background layer exactly behind its outline, as does each picture. With `background` outline and scan go behind the glyph and it stays as it is. Only `master` is drawn in; locked glyphs are kept → {added: [names], replaced: [names], background: [names], kept: [names], count, folder?: path of the pictures}",
        has_doc,
        add_traced
    )
    .files(const { &[FileParam::read("pages[].file")] })]
}

/// What happens to a letter whose glyph is drawn already.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Existing {
    #[default]
    Keep,
    Replace,
    Background,
}

impl Existing {
    pub fn read(p: &Params) -> Result<Existing> {
        match p.opt_str("existing")? {
            None | Some("keep") => Ok(Existing::Keep),
            Some("replace") => Ok(Existing::Replace),
            Some("background") => Ok(Existing::Background),
            Some(other) => Err(p.bad(format!("`existing` is \"keep\", \"replace\" or \"background\", not \"{other}\""))),
        }
    }
}

/// What lies behind a drawing.
#[derive(Clone, Debug)]
pub enum Behind {
    /// A picture of its own.
    Picture {
        png: Arc<[u8]>,
        /// `(0, 0)` of the outline, in pixels from the bottom left.
        anchor: Point,
        units_per_pixel: f64,
    },
    /// The page it was found on, by its place among the [`Scanned`].
    Scan(Lying),
}

/// A page on which drawings were found.
#[derive(Clone, Debug)]
pub struct Scanned {
    pub file: String,
    /// The page of a PDF, from 1.
    pub page: u32,
    /// The checksum of the file the drawings were made from, as [`crate::links::sum_of`] gives it.
    pub sum: Option<String>,
    /// The first one applied comes first.
    pub adjustments: Vec<AdjustmentKind>,
    /// What was done on it, for the font to keep. What the font cannot hold ([`PageWork::check`]) is left out, and the reply says so.
    pub work: Option<Arc<PageWork>>,
}

/// One finished drawing of a letter.
#[derive(Clone, Debug)]
pub struct Drawing {
    /// A name of [`glyphcraft_scan::reading::Reading::examples`].
    pub name: String,
    pub outline: BezPath,
    pub behind: Option<Behind>,
    pub left: Option<f64>,
    pub right: Option<f64>,
    pub left_cut: Option<Point>,
    pub right_cut: Option<Point>,
}

#[derive(Clone, Debug, Default)]
pub struct Options {
    /// The first when `None`.
    pub master: Option<String>,
    pub existing: Existing,
    pub space: Option<f64>,
    /// The letters with several drawings take turns ([`glyphcraft_features::turns`]).
    pub in_turn: bool,
}

/// The path of `file` as the font stores it.
pub fn stored_path(s: &Session, file: &str) -> Result<String> {
    let wrong = |why: String| EngineError::Io(format!("{file}: {why}"));
    if s.font().is_ok_and(|font| crate::links::is_packed(&font.files, file)) {
        return Ok(file.to_owned());
    }
    let full = if cfg!(target_arch = "wasm32") {
        file.to_owned()
    } else {
        std::path::absolute(file).map_err(|e| wrong(e.to_string()))?.to_string_lossy().into_owned()
    };
    s.stored_image_path(&full).ok_or_else(|| wrong("this is not a usable path".into()))
}

fn add_traced(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new(ID, v)?;
    let given = p.array("drawings")?;
    if given.len() > MAX_DRAWINGS {
        return Err(p.bad(format!("more than {MAX_DRAWINGS} drawings at once")));
    }
    let mut bytes = 0usize;
    let mut drawings = Vec::with_capacity(given.len());
    for (n, one) in given.iter().enumerate() {
        let drawing = read(one, &mut bytes).map_err(|why| p.bad(format!("drawing {}: {why}", n + 1)))?;
        drawings.push(drawing);
    }
    let given = p.opt_array("pages")?.map(Vec::as_slice).unwrap_or_default();
    if given.len() > MAX_PAGES {
        return Err(p.bad(format!("more than {MAX_PAGES} pages")));
    }
    let pages =
        given.iter().enumerate().map(|(n, one)| page(one).map_err(|why| p.bad(format!("page {n}: {why}")))).collect::<Result<Vec<Scanned>>>()?;
    let options = Options {
        master: p.opt_str("master")?.map(str::to_owned),
        existing: Existing::read(&p)?,
        space: p.opt_f64("space")?,
        in_turn: p.bool_or("alternatesInTurn", false)?,
    };
    add(s, &p, drawings, &pages, &options)
}

fn page(v: &Value) -> std::result::Result<Scanned, String> {
    let page = match v.get("page").filter(|v| !v.is_null()) {
        None => 1,
        Some(page) => page.as_u64().and_then(|page| u32::try_from(page).ok()).filter(|page| *page > 0).ok_or("`page` is a number from 1")?,
    };
    let adjustments = match v.get("adjustments").filter(|v| !v.is_null()) {
        None => Vec::new(),
        Some(list) => list.as_array().ok_or("`adjustments` is a list")?.iter().map(adjustment).collect::<std::result::Result<Vec<_>, _>>()?,
    };
    if adjustments.len() > MAX_ADJUSTMENTS {
        return Err(format!("a page has at most {MAX_ADJUSTMENTS} adjustments"));
    }
    let file = v.get("file").and_then(Value::as_str).ok_or("`file` is missing")?;
    let sum = match v.get("sum").filter(|v| !v.is_null()) {
        None => None,
        Some(sum) => Some(sum.as_str().ok_or("`sum` is a text")?.to_owned()),
    };
    let work = match v.get("work").filter(|v| !v.is_null()) {
        None => None,
        Some(work) => {
            let work: PageWork = serde_json::from_value(work.clone()).map_err(|e| format!("`work`: {e}"))?;
            Some(Arc::new(work))
        }
    };
    Ok(Scanned { file: file.to_owned(), page, sum, adjustments, work })
}

fn adjustment(v: &Value) -> std::result::Result<AdjustmentKind, String> {
    let number = |key: &str, usual: f64| match v.get(key).filter(|v| !v.is_null()) {
        None => Ok(usual),
        Some(v) => v.as_f64().ok_or_else(|| format!("`{key}` is a number")),
    };
    let pair = |key: &str| match v.get(key).filter(|v| !v.is_null()) {
        None => Ok(None),
        Some(v) => match v.as_array().map(|list| list.iter().map(Value::as_f64).collect::<Vec<_>>()).as_deref() {
            Some([Some(a), Some(b)]) => Ok(Some([*a, *b])),
            _ => Err(format!("`{key}` is a list of two numbers")),
        },
    };
    let kind = match v.get("kind").and_then(Value::as_str) {
        Some("levels") => AdjustmentKind::Levels { black: number("black", 0.0)? / 100.0, white: number("white", 100.0)? / 100.0 },
        Some("invert") => AdjustmentKind::Invert,
        Some("evenPaper") => AdjustmentKind::EvenPaper,
        Some("straighten") => AdjustmentKind::Straighten {
            angle: number("angle", 0.0)?,
            tilt: pair("tilt")?.unwrap_or_default().map(|tilt| tilt / 100.0),
            photo: pair("photo")?,
        },
        _ => return Err("the `kind` of an adjustment is \"levels\", \"invert\", \"evenPaper\" or \"straighten\"".into()),
    };
    kind.check()?;
    Ok(kind)
}

fn read(v: &Value, bytes: &mut usize) -> std::result::Result<Drawing, String> {
    let pair = |v: Option<&Value>, key: &str| -> std::result::Result<Option<Point>, String> {
        let Some(v) = v.filter(|v| !v.is_null()) else { return Ok(None) };
        let numbers: Option<Vec<f64>> = v.as_array().and_then(|list| list.iter().map(Value::as_f64).collect());
        match numbers.as_deref() {
            Some([x, y]) if x.abs() <= MAX_COORDINATE && y.abs() <= MAX_COORDINATE => Ok(Some(Point::new(*x, *y))),
            _ => Err(format!("`{key}` is [x, y]")),
        }
    };
    let number = |v: &Value, key: &str| -> std::result::Result<Option<f64>, String> {
        let Some(v) = v.get(key).filter(|v| !v.is_null()) else { return Ok(None) };
        v.as_f64().filter(|v| v.abs() <= MAX_COORDINATE).map(Some).ok_or_else(|| format!("`{key}` is a number within ±{MAX_COORDINATE}"))
    };
    let text = |key: &str| v.get(key).and_then(Value::as_str).ok_or_else(|| format!("`{key}` is missing"));
    let outline = path_from_svg(text("outline")?).map_err(|e| format!("`outline`: {e}"))?;
    let scan = match v.get("scan").filter(|v| !v.is_null()) {
        None => None,
        Some(scan) => {
            let point = |key: &str| pair(scan.get(key), key)?.ok_or_else(|| format!("`scan` has no `{key}`"));
            let page = scan.get("page").and_then(Value::as_u64).and_then(|page| usize::try_from(page).ok());
            let mask = scan.get("mask").and_then(Value::as_str).ok_or("`scan` has no `mask`")?;
            Some(Behind::Scan(Lying {
                scan: page.ok_or("`scan` has no `page`")?,
                position: point("position")?,
                scale: number(scan, "scale")?.filter(|scale| *scale > 0.0).ok_or("`scale` is more than 0")?,
                pivot: point("pivot")?,
                mask: path_from_svg(mask).map_err(|e| format!("`mask`: {e}"))?,
            }))
        }
    };
    let picture = match v.get("picture").filter(|v| !v.is_null()) {
        None => None,
        Some(picture) => {
            let data = picture.get("png").and_then(Value::as_str).ok_or("`picture` has no `png`")?;
            *bytes = bytes.saturating_add(data.len() / 4 * 3);
            if *bytes > MAX_PICTURES {
                return Err(format!("the pictures are more than {MAX_PICTURES} bytes together"));
            }
            let png = base64::engine::general_purpose::STANDARD.decode(data).map_err(|e| format!("`png`: {e}"))?;
            let info = glyphcraft_imagery::sniff(&png).map_err(|e| format!("`png`: {e}"))?;
            if info.format != ImageFormat::Png {
                return Err("`png` is no PNG file".into());
            }
            let units_per_pixel = number(picture, "unitsPerPixel")?.filter(|u| *u > 0.0).ok_or("`unitsPerPixel` is more than 0")?;
            let anchor = pair(picture.get("anchor"), "anchor")?.ok_or("`picture` has no `anchor`")?;
            Some(Behind::Picture { png: Arc::from(png), anchor, units_per_pixel })
        }
    };
    Ok(Drawing {
        name: text("name")?.to_owned(),
        outline,
        behind: scan.or(picture),
        left: number(v, "left")?,
        right: number(v, "right")?,
        left_cut: pair(v.get("leftCut"), "leftCut")?,
        right_cut: pair(v.get("rightCut"), "rightCut")?,
    })
}

/// The glyph a letter of the page is, with its characters. One the font has under another name counts.
pub fn glyph_of(font: &Font, data: &GlyphData, name: &str) -> (String, Vec<u32>) {
    let (text, form) = forms::parted(name);
    let text: String = text.nfc().collect();
    let codes: Vec<u32> = text.chars().map(u32::from).collect();
    let having = |code: u32| font.glyphs.iter().find(|g| g.unicodes.contains(&code)).map(|g| g.name.clone());
    let single = match codes.as_slice() {
        [one] => Some(*one),
        _ => LIGATURES.iter().find(|(letters, _)| *letters == text).map(|(_, code)| *code),
    };
    let joined = || {
        let names: Vec<String> = codes.iter().map(|code| code_point_name(*code)).collect();
        let nice = || codes.iter().map(|code| data.nice_name(*code)).collect::<Vec<_>>().join("_");
        data.canonical_name(&names.join("_")).unwrap_or_else(nice)
    };
    let base = match single {
        Some(code) => {
            having(code).or_else(|| (codes.len() > 1).then(joined).filter(|name| font.glyph(name).is_some())).unwrap_or_else(|| data.nice_name(code))
        }
        None => joined(),
    };
    if form.is_empty() { (base, single.into_iter().collect()) } else { (format!("{base}{form}"), Vec::new()) }
}

/// The name of the drawing `n` of a glyph, from 1 on.
fn alternate(glyph: &str, n: usize) -> String {
    if n <= LAST_SET { format!("{glyph}.ss{n:02}") } else { format!("{glyph}.alt{n}") }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Fate {
    Add,
    Replace,
    /// Behind the glyph, which stays.
    Behind,
}

/// A drawing on its way into the font, in the units of its glyph.
struct Job {
    glyph: String,
    fate: Fate,
    codes: Vec<u32>,
    paths: Vec<Path>,
    width: f64,
    entry: Option<Point>,
    exit: Option<Point>,
    /// The image, and what it shows.
    behind: Option<(Image, Shown)>,
}

enum Shown {
    /// A picture of its own, still without a file.
    Picture(Arc<[u8]>),
    /// The page of that place.
    Scan(usize),
}

fn drawn<'f>(font: &'f Font, glyph: &str, master: &str) -> Option<&'f Layer> {
    font.glyph(glyph)?.layer(master).filter(|layer| !layer.shapes.is_empty())
}

/// Which glyph each drawing goes to and what happens there; `None` for one that is left out, with the names of those kept.
fn plan(
    font: &Font,
    data: &GlyphData,
    drawings: &[Drawing],
    master: &str,
    existing: Existing,
) -> (Vec<Option<(String, Fate, Vec<u32>)>>, Vec<String>) {
    let mut letters: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (i, one) in drawings.iter().enumerate() {
        letters.entry(one.name.as_str()).or_default().push(i);
    }
    let mut out = vec![None; drawings.len()];
    let mut kept = Vec::new();
    let mut taken: HashSet<String> = HashSet::new();
    for (name, places) in letters {
        let (glyph, codes) = glyph_of(font, data, name);
        let locked = |glyph: &str| font.glyph(glyph).is_some_and(|g| g.info.locked);
        let there = drawn(font, &glyph, master).is_some();
        if locked(&glyph) || (there && existing == Existing::Keep) {
            kept.push(glyph);
            continue;
        }
        let mut number = 0;
        for (n, place) in places.into_iter().enumerate() {
            let own = loop {
                let own = if number == 0 { glyph.clone() } else { alternate(&glyph, number) };
                number += 1;
                // Two letters of the page can be one glyph, and a font can have alternates without the glyph.
                let free = !taken.contains(&own) && !locked(&own);
                if free && (existing != Existing::Keep || drawn(font, &own, master).is_none()) {
                    break own;
                }
            };
            let fate = match (drawn(font, &own, master).is_some(), existing) {
                (true, Existing::Background) => (own.clone(), Fate::Behind),
                // An alternate the font does not have lies behind the glyph: no glyph is made for a letter that stays.
                (false, Existing::Background) if there => (glyph.clone(), Fate::Behind),
                (true, _) => (own.clone(), Fate::Replace),
                (false, _) => (own.clone(), Fate::Add),
            };
            taken.insert(own);
            if let Some(slot) = out.get_mut(place) {
                *slot = Some((fate.0, fate.1, if n == 0 { codes.clone() } else { Vec::new() }));
            }
        }
    }
    (out, kept)
}

/// The left and right end of what is drawn on `layer` itself.
fn ends(layer: &Layer) -> Option<(f64, f64)> {
    let paths = layer.shapes.iter().filter_map(|shape| if let Shape::Path(path) = shape { path.to_bez().ok() } else { None });
    let bounds: Option<Rect> = paths.map(|path| path.bounding_box()).reduce(|a, b| a.union(b));
    bounds.map(|b| (b.x0, b.x1))
}

/// Puts `drawings` into the font of the active document.
pub fn add(s: &mut Session, p: &Params, drawings: Vec<Drawing>, pages: &[Scanned], options: &Options) -> Result<Value> {
    if drawings.is_empty() {
        return Err(p.bad("`drawings` is empty"));
    }
    let data = s.glyph_data()?;
    let font = s.font()?;
    let master = match &options.master {
        Some(id) => font.master(id).map_err(|_| p.bad(format!("there is no master `{id}`")))?.id.clone(),
        None => font.default_master()?.id.clone(),
    };
    let step = grid(font);
    let usual = USUAL_ROOM * f64::from(font.units_per_em);
    let (fates, kept) = plan(font, &data, &drawings, &master, options.existing);

    let mut nodes = 0usize;
    let mut jobs = Vec::new();
    for (n, (one, fate)) in drawings.into_iter().zip(fates).enumerate() {
        let Some((glyph, fate, codes)) = fate else { continue };
        let wrong = |why: String| p.bad(format!("drawing {} (`{}`): {why}", n + 1, one.name));
        if one.name.trim().is_empty() || glyph.len() > MAX_NAME_LEN {
            return Err(wrong("the name is empty or too long".into()));
        }
        let ink = one.outline.bounding_box();
        if one.outline.is_empty() || !(ink.x0.is_finite() && ink.x1.is_finite() && ink.y0.is_finite() && ink.y1.is_finite()) {
            return Err(wrong("there is no outline".into()));
        }
        // Behind a glyph the drawing begins where the glyph does.
        let start = match (fate, drawn(font, &glyph, &master)) {
            (Fate::Behind, Some(layer)) => ends(layer).map_or((layer.width - ink.width()) / 2.0, |(left, _)| left),
            _ => one.left.unwrap_or(usual),
        };
        // By whole steps: the nodes come to lie on the grid the same way wherever the letter stands.
        let shift = Vec2::new(round_to_grid(start - ink.x0, step), 0.0);
        let mut paths = Vec::new();
        let mut own = 0usize;
        for contour in contours_from_bez(&(glyphcraft_geom::Affine::translate(shift) * one.outline)) {
            own = own.saturating_add(contour.nodes.len());
            paths.extend(to_path(&contour, step).map_err(&wrong)?);
        }
        nodes = nodes.saturating_add(own);
        if own > MAX_OUTLINE_ELEMENTS || nodes > MAX_NODES {
            return Err(wrong("the outlines have too many nodes".into()));
        }
        if paths.is_empty() {
            return Err(wrong("there is no outline".into()));
        }
        let at = |pos: Point, scale: f64| Transform::Decomposed { pos: (pos + shift).into(), scale: (scale, scale), angle: 0.0, slant: (0.0, 0.0) };
        let behind = match one.behind {
            None => None,
            Some(Behind::Picture { png, anchor, units_per_pixel: by }) => {
                let image = Image { transform: at(Point::new(-anchor.x * by, -anchor.y * by), by), locked: true, ..Image::default() };
                Some((image, Shown::Picture(png)))
            }
            Some(Behind::Scan(lying)) => {
                if pages.get(lying.scan).is_none() {
                    return Err(wrong(format!("`pages` has no page {}", lying.scan)));
                }
                let mut mask = Vec::new();
                for contour in contours_from_bez(&(glyphcraft_geom::Affine::translate(shift) * lying.mask)) {
                    nodes = nodes.saturating_add(contour.nodes.len());
                    // A mask smaller than the grid stays as it is: without one the whole page would show.
                    let path = to_path(&contour, step).map_err(&wrong)?;
                    mask.extend(if path.is_some() { path } else { to_path(&contour, 0.0).map_err(&wrong)? });
                }
                if mask.is_empty() {
                    return Err(wrong("the mask of its scan encloses nothing".into()));
                }
                let image = Image {
                    transform: at(lying.position, lying.scale),
                    mask: Some(Mask::new(mask.into_iter().map(Shape::Path).collect())),
                    pivot: Some((lying.pivot + shift).into()),
                    locked: true,
                    ..Image::default()
                };
                Some((image, Shown::Scan(lying.scan)))
            }
        };
        jobs.push(Job {
            glyph,
            fate,
            codes,
            paths,
            width: round_to_grid(ink.x1 + shift.x + one.right.unwrap_or(usual), step).max(0.0),
            entry: one.left_cut.map(|at| glyphcraft_geom::round_point(at + shift, step)),
            exit: one.right_cut.map(|at| glyphcraft_geom::round_point(at + shift, step)),
            behind,
        });
    }
    let new = jobs.iter().filter(|job| font.glyph(&job.glyph).is_none()).count();
    if font.glyphs.len().saturating_add(new) >= MAX_GLYPHS {
        return Err(p.bad(format!("the font would have more than {MAX_GLYPHS} glyphs")));
    }
    let there = font.glyphs.iter().find(|g| g.name == "space" || g.unicodes.contains(&0x20)).map(|g| g.name.clone());
    // The space of a font where nothing but `.notdef` is drawn is the usual one of new fonts: nobody chose it.
    let begun = font.glyphs.iter().any(|g| g.name != ".notdef" && drawn(font, &g.name, &master).is_some());
    let space = options.space.filter(|width| *width > 0.0 && !(begun && there.is_some()));

    let mut links: BTreeMap<usize, Image> = BTreeMap::new();
    let mut counted = HashMap::new();
    for job in &jobs {
        if let Some((_, Shown::Scan(at))) = &job.behind
            && !links.contains_key(at)
            && let Some(page) = pages.get(*at)
        {
            links.insert(*at, link(s, page, &mut counted)?);
        }
    }

    let (mut held, mut not_kept) = (pages.to_vec(), Vec::new());
    for page in &mut held {
        if let Some(Err(why)) = page.work.as_ref().map(|work| work.check()) {
            not_kept.push(json!({"file": page.file, "page": page.page, "reason": why}));
            page.work = None;
        }
    }
    let pages = held.as_slice();
    // All pages that are open are one set from now on, with those each of them was read together with before.
    let has_work = pages.iter().any(|page| page.work.is_some());
    let open = pages.iter().filter(|_| has_work).map(|page| Ok((plain_path(&stored_path(s, &page.file)?).to_owned(), page.page)));
    let open: Vec<PageOf> = open.collect::<Result<_>>()?;
    let of = font.scanned();
    let on_open = font.scans.iter().zip(&of).filter(|(_, at)| at.as_ref().is_some_and(|at| open.contains(at)));
    let labels: BTreeSet<String> = on_open.filter_map(|(page, _)| page.set.clone()).collect();
    let set = labels.first().cloned().or_else(|| if has_work { set_of(pages) } else { None });
    // The work on a page none of whose letters comes now still goes to the records the font has of it.
    let works = open.iter().zip(pages).filter_map(|(at, page)| Some((at.clone(), Traced { set: set.clone(), work: Some(page.work.clone()?) })));
    let works: HashMap<PageOf, Traced> = works.collect();

    // A UFO holds its pictures. Beside another font they are files, written before the font names them.
    let in_ufo = s.active().is_some_and(|doc| crate::assets::ImageBase::of(doc).in_ufo);
    let pictures =
        jobs.iter().filter_map(|job| if let Some((_, Shown::Picture(png))) = &job.behind { Some((job.glyph.as_str(), png)) } else { None });
    let mut store = FileStore::default();
    let mut folder = None;
    let paths: Vec<String> = if in_ufo {
        pictures
            .enumerate()
            .map(|(n, (glyph, png))| {
                let key = format!("images/{n}/{}.png", crate::own_pictures::file_stem(glyph));
                store.0.insert(key.clone(), Arc::clone(png));
                format!("{}{key}", crate::image_carry::KEYED)
            })
            .collect()
    } else {
        let (writes, paths) = s.place_pictures(pictures)?;
        folder = writes.first().and_then(|(file, _)| Some(file.parent()?.to_string_lossy().into_owned()));
        crate::work::check()?;
        s.write_pictures(writes)?;
        paths
    };

    let letters: HashSet<String> = jobs.iter().filter(|job| job.fate != Fate::Behind).map(|job| job.glyph.clone()).collect();
    let mut names: HashMap<Fate, Vec<String>> = HashMap::new();
    let count = jobs.iter().map(|job| job.glyph.as_str()).collect::<HashSet<_>>().len() + usize::from(space.is_some());
    s.edit("Add Traced Letters", |font| {
        let mut new: Vec<Glyph> = Vec::new();
        let mut used: HashSet<u32> = font.glyphs.iter().flat_map(|g| g.unicodes.iter().copied()).collect();
        let mut paths_of = paths.into_iter();
        if font.pages_at_rest().next().is_some() {
            let of = font.scanned();
            let again = |(page, at): (&ScanPage, &Option<PageOf>)| page.resting && at.as_ref().is_some_and(|at| works.contains_key(at));
            let kept = font.scans.iter().zip(&of).filter(|one| !again(*one)).map(|(page, _)| page.clone()).collect();
            font.scans = Arc::new(kept);
        }
        records(font, &mut links, pages);
        for mut job in jobs {
            let behind = job.behind.take().and_then(|(image, shown)| match shown {
                Shown::Picture(_) => Some(Image { path: Some(paths_of.next()?), ..image }),
                Shown::Scan(at) => {
                    let Image { path, page, scan, extra, .. } = links.get(&at)?.clone();
                    Some(Image { path, page, scan, extra, ..image })
                }
            });
            job.codes.retain(|code| used.insert(*code));
            let own = names.entry(job.fate).or_default();
            if own.last() != Some(&job.glyph) {
                own.push(job.glyph.clone());
            }
            if font.glyph(&job.glyph).is_some() {
                let mut glyph = font.glyph_mut(&job.glyph)?;
                if glyph.unicodes.is_empty() {
                    glyph.unicodes = std::mem::take(&mut job.codes);
                }
                draw(&mut glyph, &master, job, behind)?;
            } else {
                let mut glyph = fresh_glyph(font, &data, &job.glyph, &job.codes);
                draw(&mut glyph, &master, job, behind)?;
                new.push(glyph);
            }
        }
        if let Some(width) = space {
            let widen = |glyph: &mut Glyph| {
                if let Some(layer) = glyph.layers.iter_mut().find(|layer| layer.id == master) {
                    layer.width = round_to_grid(width, step);
                }
            };
            if let Some(name) = &there {
                widen(&mut *font.glyph_mut(name)?);
                names.entry(Fate::Replace).or_default().push(name.clone());
            } else {
                let mut glyph = fresh_glyph(font, &data, "space", &[0x20]);
                widen(&mut glyph);
                names.entry(Fate::Add).or_default().push(glyph.name.clone());
                new.push(glyph);
            }
        }
        let added: Vec<String> = new.iter().map(|glyph| glyph.name.clone()).collect();
        insert_by_sort_key(font, &data, new)?;
        super::new_parts::ready_marks(font, &data, &added)?;
        if !store.0.is_empty() {
            crate::image_carry::settle(font, &store);
        }
        if options.in_turn {
            turn(font, &letters);
        }
        if set.is_some() {
            let of = font.scanned();
            let joins = |(page, at): (&mut ScanPage, &Option<PageOf>)| {
                if at.as_ref().is_some_and(|at| open.contains(at)) || page.set.as_ref().is_some_and(|set| labels.contains(set)) {
                    page.set.clone_from(&set);
                }
            };
            Arc::make_mut(&mut font.scans).iter_mut().zip(&of).for_each(joins);
        }
        // A record whose letters were all traced anew is none of its page any more.
        font.drop_unused_scans();
        for at in font.set_traced(&works) {
            if let Some(traced) = works.get(&at) {
                rest(font, at, traced.clone());
            }
        }
        font.drop_unused_scans();
        let there = font.traced();
        for (at, page) in open.iter().zip(pages).filter(|(at, page)| page.work.is_some() && !there.contains_key(*at)) {
            let why = "no letter of the font has its scan behind it";
            not_kept.push(json!({"file": page.file, "page": at.1, "reason": why}));
        }
        Ok(())
    })?;
    let mut list = |fate: Fate| names.remove(&fate).unwrap_or_default();
    let mut reply = json!({
        "added": list(Fate::Add), "replaced": list(Fate::Replace), "background": list(Fate::Behind), "kept": kept, "count": count,
    });
    if let (Some(folder), Some(reply)) = (folder, reply.as_object_mut()) {
        reply.insert("folder".into(), json!(folder));
    }
    if let Some(reply) = reply.as_object_mut().filter(|_| !not_kept.is_empty()) {
        reply.insert("workNotKept".into(), not_kept.into());
    }
    Ok(reply)
}

/// An image of `page`: its path, the page and what it remembers of the file.
/// `counted` has the number of pages of each PDF, so that a book is read once and not for each of its pages.
fn link(s: &Session, page: &Scanned, counted: &mut HashMap<String, usize>) -> Result<Image> {
    let path = stored_path(s, &page.file)?;
    let facts = s.link_facts(&path);
    let Some(linked) = facts.linked.as_ref().filter(|_| facts.is_image()) else {
        let why = facts.trouble.map_or_else(|| "this is no image or PDF".to_owned(), |(_, why)| why);
        return Err(EngineError::Io(format!("{}: {why}", page.file)));
    };
    if page.sum.as_ref().is_some_and(|sum| *sum != linked.sum) {
        return Err(EngineError::Io(format!("{}: the file has changed since it was read", page.file)));
    }
    let refuse = |why: String| Err(EngineError::Io(format!("{}: {why}", page.file)));
    if facts.format == ImageFormat::Pdf {
        let count = match counted.get(&path) {
            Some(count) => *count,
            None => {
                let bytes = s.assets().read(&path).map_err(|e| EngineError::Io(format!("{}: {e}", page.file)))?;
                let count = glyphcraft_io_pdf::page_count(&bytes).map_err(|e| EngineError::Io(format!("{}: {e}", page.file)))?;
                counted.insert(path.clone(), count);
                count
            }
        };
        if page.page as usize > count {
            return refuse(format!("the PDF has no page {}", page.page));
        }
    } else if !facts.format.decodable() {
        return refuse("this is no PNG, JPEG, TIFF, PSD or PDF".to_owned());
    } else if page.page > 1 {
        return refuse("the file has one page only".to_owned());
    }
    let mut image = Image { path: Some(path), page: Some(page.page).filter(|page| *page > 1), ..Image::default() };
    linked.keep(&mut image);
    Ok(image)
}

/// How a page is straightened: its angle and its tilt, and what a photo has beside them.
type Straightened = ([f64; 3], Option<[f64; 2]>);

fn straightened<'a>(mut all: impl Iterator<Item = &'a AdjustmentKind>) -> Option<Straightened> {
    all.find_map(|kind| match *kind {
        AdjustmentKind::Straighten { angle, tilt: [across, down], photo } => Some(([angle, across, down], photo)),
        _ => None,
    })
}

fn straightened_alike(one: Option<Straightened>, other: Option<Straightened>) -> bool {
    let near = |a: &[f64], b: &[f64]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < ALIKE);
    match (one, other) {
        (None, None) => true,
        (Some((turned, photo)), Some((other, other_photo))) => {
            near(&turned, &other)
                && match (photo, other_photo) {
                    (None, None) => true,
                    (Some(photo), Some(other)) => near(&photo, &other),
                    _ => false,
                }
        }
        _ => false,
    }
}

/// Names on each of the `links` how its page is cleaned up. Where the font straightens the page in the same way already, it stays as it
/// is there; another way has a record of its own, since the letters on it lie elsewhere.
fn records(font: &mut Font, links: &mut BTreeMap<usize, Image>, pages: &[Scanned]) {
    // The pages that are done: one that is given twice has one record.
    let mut done: Vec<Image> = Vec::new();
    for (at, image) in links {
        let Some(page) = pages.get(*at) else { continue };
        let wanted = straightened(page.adjustments.iter());
        let alike = |own: &ScanPage| straightened_alike(straightened(own.adjustments.iter().map(|one| &one.kind)), wanted);
        let sides = [LayerSide::Foreground, LayerSide::Background];
        let images = font.glyphs.iter().flat_map(|glyph| &glyph.layers).flat_map(|layer| sides.into_iter().filter_map(|side| layer.image_on(side)));
        let known = images
            .chain(&done)
            .filter(|other| other.same_page(image))
            .filter_map(|other| font.scan_of(other))
            .find(|own| alike(own))
            .map(|own| own.id.clone());
        if known.is_some() || (page.adjustments.is_empty() && page.work.is_none()) {
            image.scan = known;
            done.push(image.clone());
            continue;
        }
        let id = crate::scan_view::new_id(font, image);
        let adjustments = (1..).zip(&page.adjustments).map(|(id, kind)| Adjustment { id, hidden: false, kind: *kind }).collect();
        Arc::make_mut(&mut font.scans).push(ScanPage { id: id.clone(), adjustments, work: page.work.clone(), ..ScanPage::default() });
        image.scan = Some(id);
        done.push(image.clone());
    }
}

/// Gives `font` a record of a page no letter lies on, which stays while one lies on another page of its set.
fn rest(font: &mut Font, (file, page): PageOf, Traced { set, work }: Traced) {
    let page = Some(page).filter(|page| *page > 1);
    let id = crate::scan_view::new_id(font, &Image { path: Some(file.clone()), page, ..Image::default() });
    Arc::make_mut(&mut font.scans).push(ScanPage { id, file: Some(file), page, set, resting: true, work, ..ScanPage::default() });
}

/// The label of pages that are read together for the first time, told by their files and numbers in whatever order. None for a single one.
fn set_of(pages: &[Scanned]) -> Option<String> {
    let mut all: Vec<String> = pages.iter().map(|page| format!("{}#{}", page.sum.as_ref().unwrap_or(&page.file), page.page)).collect();
    all.sort();
    (all.len() > 1).then(|| crate::links::sum_of(all.join("\n").as_bytes()).chars().take(12).collect())
}

/// Those of `letters` that have alternates take turns, beside the glyphs that do already.
fn turn(font: &mut Font, letters: &HashSet<String>) {
    let mut turns = turns::read(&font.features).unwrap_or_default();
    let own: Vec<Turning> = turns::found(font).into_iter().filter(|one| letters.contains(&one.glyph)).collect();
    turns.letters.retain(|there| own.iter().all(|one| one.glyph != there.glyph));
    turns.letters.extend(own);
    // Very many letters are looked for less far back; more than that take no turns, as for the command that sets them.
    turns.reach =
        (1..=turns.reach).rev().find(|reach| turns::rules(&turns::Turns { reach: *reach, ..turns.clone() }) <= turns::MAX_TURN_RULES).unwrap_or(0);
    if turns.reach == 0 {
        return;
    }
    font.features = Arc::new(turns::write(&font.features, &turns, font));
}

/// Puts the drawing on the master's layer, or behind it, and its image behind.
fn draw(glyph: &mut Glyph, master: &str, job: Job, image: Option<Image>) -> Result<()> {
    if glyph.layer(master).is_none() {
        glyph.layers.push(Layer::new(master, job.width));
    }
    let mut behind = Vec::new();
    let mut width = job.width;
    if let Some(layer) = glyph.layers.iter_mut().find(|layer| layer.is_master_layer() && layer.id == master) {
        let shapes: Vec<Shape> = job.paths.into_iter().map(Shape::Path).collect();
        if job.fate == Fate::Behind {
            width = layer.width;
            behind = shapes;
        } else {
            layer.width = width;
            layer.shapes = shapes;
            if !layer.info.hints.is_empty() {
                layer.info.hints.clear();
            }
            for (name, at) in [("entry", job.entry), ("exit", job.exit)] {
                let Some(at) = at else { continue };
                layer.anchors.retain(|anchor| anchor.name != name);
                layer.anchors.push(Anchor::new(name, at.x, at.y));
            }
        }
    }
    if behind.is_empty() && image.is_none() {
        return Ok(());
    }
    let taken = |name: &str| glyph.layers.iter().any(|layer| layer.info.name.as_deref() == Some(name));
    let title = (1..=glyph.layers.len() + 1).map(|n| if n == 1 { SCAN.to_owned() } else { format!("{SCAN} {n}") }).find(|name| !taken(name));
    let id = new_layer_id(&format!("{}|{master}|scan|{}", glyph.name, glyph.layers.len()), |id| glyph.layers.iter().any(|layer| layer.id == id));
    let mut layer = Layer::new(master, width);
    layer.id = id.ok_or_else(|| EngineError::Internal("no free layer id".into()))?;
    layer.info.name = title;
    layer.info.visible = true;
    layer.make_background(false);
    layer.shapes = behind;
    layer.info.image = image;
    let at = glyph.layers.iter().rposition(|layer| layer.master == master).map_or(glyph.layers.len(), |at| at + 1);
    glyph.layers.insert(at, layer);
    Ok(())
}
