//! The picture behind a letter as it shows: the mask and the adjustments a font holds ([`glyphcraft_model::Mask`]) put into
//! what [`glyphcraft_scan::adjust`] calculates from the file.
//!
//! | Who | What for |
//! |---|---|
//! | Edit View | the part behind the open letter |
//! | `glyph.autotraceImage` | the ink that is traced |
//! | `view.export` | the picture in the drawing |
//! | a save as `.glyphs` or UFO | a finished picture for each letter ([`finish`]) |
//!
//! A scan counts its pixels from the top left, an image its own units from the bottom left: pixels, or points for a PDF.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use glyphcraft_color::{AssetError, AssetStore};
use glyphcraft_geom::{Affine, BezPath, PathEl, Point, Rect, flatten};
use glyphcraft_imagery::{Rgba8, to_png};
use glyphcraft_model::{Adjustment, AdjustmentKind, Font, Image, Layer, LayerSide, Renamed, ScanPage, Transform, is_ufo_family};
use glyphcraft_scan::adjust::{Lies, MAX_PART, Part, Scan, Step, Straighten};

pub use crate::cmd::image::PDF_PIXELS_PER_POINT;
use crate::{Result, work};

/// How far, in pixels of the scan, the lines of a mask may be from its curves.
const FLAT: f64 = 0.1;
/// The same as a share of a mask that is much larger than what is seen of it, and most points of all its lines.
const FLAT_SHARE: f64 = 1e-6;
const MAX_POINTS: usize = 1_000_000;
/// Most pixels of a finished picture; a larger part is made smaller.
const MAX_FINISHED: f64 = (1u64 << 24) as f64;
/// The folder in the paths of finished pictures that have no place yet.
const FINISHED: &str = "finished pictures/";
/// The two sides of a layer that have an image.
const SIDES: [LayerSide; 2] = [LayerSide::Foreground, LayerSide::Background];

// ── the file ────────────────────────────────────────────────────────────────────────────────────

/// A scan read from its file.
#[derive(Clone)]
pub struct Opened {
    pub scan: Arc<Scan>,
    /// Units of the image one pixel spans.
    pub unit: f64,
    /// Some pixels of the file are clear. In `scan` they lie on white.
    pub clear: bool,
}

/// Why a scan cannot be read, in words.
#[derive(Clone, Debug)]
pub enum Unread {
    Unreadable(String),
    TooLarge(String),
}

impl Unread {
    pub fn message(self) -> String {
        match self {
            Unread::Unreadable(why) | Unread::TooLarge(why) => why,
        }
    }
}

/// Reads scans, and keeps the last one while its file stays as it is: a page is large, and many letters lie on it. Work on several
/// letters goes page by page.
#[derive(Default)]
pub struct Pages(Mutex<Option<(Named, Opened)>>);

/// A file as the store names it, its version there, and the page.
type Named = (String, Option<u64>, u32);

impl Pages {
    /// Page `page`, from 1, of `file` as the store names it ([`AssetStore::on_layer`]).
    pub fn open(&self, store: &dyn AssetStore, file: &str, page: u32) -> std::result::Result<Opened, Unread> {
        let mut held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let named = (file.to_owned(), store.version(file), page);
        if let Some((_, opened)) = held.as_ref().filter(|(name, _)| *name == named) {
            return Ok(opened.clone());
        }
        // Two of them do not fit into memory side by side.
        *held = None;
        let opened = read(store, file, page)?;
        *held = Some((named, opened.clone()));
        Ok(opened)
    }

    /// Lets go of the page.
    pub fn clear(&self) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }
}

fn read(store: &dyn AssetStore, file: &str, page: u32) -> std::result::Result<Opened, Unread> {
    let bytes = store.read(file).map_err(|e| match e {
        AssetError::TooLarge { .. } => Unread::TooLarge(e.to_string()),
        _ => Unread::Unreadable(e.to_string()),
    })?;
    opened(&bytes, page)
}

/// Page `page`, from 1, of a file that was read already.
pub fn opened(bytes: &[u8], page: u32) -> std::result::Result<Opened, Unread> {
    let most = glyphcraft_scan::MAX_PIXELS;
    let pixels = glyphcraft_imagery::sniff(bytes).map_or(0, |info| u64::from(info.width) * u64::from(info.height));
    let decoded = crate::cmd::image::decode_page(bytes, page, most);
    let decoded = decoded.map_err(|e| if pixels > most { Unread::TooLarge(e) } else { Unread::Unreadable(e) })?;
    let Rgba8 { width, height, pixels } = decoded.image;
    let clear = pixels.iter().skip(3).step_by(4).any(|alpha| *alpha != 255);
    let scan = Scan::new(width, height, pixels).map_err(|e| Unread::Unreadable(e.to_string()))?;
    Ok(Opened { scan: Arc::new(scan), unit: decoded.units_per_pixel, clear })
}

// ── from the font ───────────────────────────────────────────────────────────────────────────────

/// What is calculated for an image, in pixels of its scan.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    /// The adjustments that are not hidden, the first one applied first.
    pub steps: Vec<Step>,
    pub pivot: Point,
    /// Closed lines; `None` where the whole image shows.
    pub mask: Option<Vec<Vec<Point>>>,
    /// From the scan to font units.
    pub to_font: Affine,
}

/// The adjustments of `image` that are not hidden, the first one applied first.
pub fn steps(font: &Font, image: &Image) -> Vec<Step> {
    font.adjustments_of(image).iter().filter(|one| !one.hidden).map(step).collect()
}

fn step(one: &Adjustment) -> Step {
    match one.kind {
        AdjustmentKind::Levels { black, white } => Step::Levels { black, white },
        AdjustmentKind::Invert => Step::Invert,
        AdjustmentKind::EvenPaper => Step::EvenPaper,
        AdjustmentKind::Straighten { angle, tilt: [across, down], photo } => Step::Straighten(match photo {
            Some([lean, flat]) => Straighten { angle, tilt: (across, down), lean, flat },
            None => Straighten::typed(angle, (across, down)),
        }),
    }
}

/// An id for the page `image` shows, by what its file holds, so that two fonts of one scan give it the same one.
pub fn new_id(font: &Font, image: &Image) -> String {
    let file = crate::links::Linked::of(image).map(|linked| linked.sum).or_else(|| image.path.clone()).unwrap_or_default();
    let sum = crate::links::sum_of(format!("{file}#{}", image.page.unwrap_or(1)).as_bytes());
    let stem: String = sum.chars().take(12).collect();
    let mut names = std::iter::once(stem.clone()).chain((2..).map(|n| format!("{stem}-{n}")));
    names.find(|id| font.scans.iter().all(|page| page.id != *id)).unwrap_or(stem)
}

/// A step as a font holds it.
pub fn kind_of(step: &Step) -> AdjustmentKind {
    match *step {
        Step::Levels { black, white } => AdjustmentKind::Levels { black, white },
        Step::Invert => AdjustmentKind::Invert,
        Step::EvenPaper => AdjustmentKind::EvenPaper,
        Step::Straighten(Straighten { angle, tilt: (across, down), lean, flat }) => {
            AdjustmentKind::Straighten { angle, tilt: [across, down], photo: Some([lean, flat]) }
        }
    }
}

/// Whether `image` shows something else than the part [`Image::stored_crop`] of the first page of its file.
pub fn is_changed(font: &Font, image: &Image) -> bool {
    let masked = image.mask.as_ref().is_some_and(|mask| mask.outline().is_some()) && image.stored_crop().is_none();
    masked || image.page.unwrap_or(1) > 1 || font.adjustments_of(image).iter().any(|one| !one.hidden)
}

/// How `image` shows, whose scan is `width` × `height` pixels large, each `unit` of its units. An error in words where nothing of it
/// can be seen or its mask has too many curves.
pub fn look(font: &Font, image: &Image, (width, height): (u32, u32), unit: f64) -> std::result::Result<Look, String> {
    let high = f64::from(height);
    let to_font = image.transform.affine() * Affine::new([unit, 0.0, 0.0, -unit, 0.0, unit * high]);
    let det = to_font.determinant();
    if !to_font.is_finite() || !(det.abs() > 1e-18) {
        return Err("it is placed so that nothing of it can be seen".into());
    }
    let back = to_font.inverse();
    let mask = image.shown_outline().map(|outline| lines_of(back * outline)).transpose()?;
    let middle = || bounds(mask.iter().flatten().flatten()).map_or(Point::new(f64::from(width) / 2.0, high / 2.0), |area| area.center());
    let pivot = image.pivot.map_or_else(middle, |at| back * Point::from(at));
    Ok(Look { steps: steps(font, image), pivot, mask, to_font })
}

/// `outline`, in pixels of a scan, as closed lines.
fn lines_of(outline: BezPath) -> std::result::Result<Vec<Vec<Point>>, String> {
    let size = outline.control_box();
    let apart = FLAT.max(size.width().max(size.height()) * FLAT_SHARE);
    let (mut lines, mut count): (Vec<Vec<Point>>, usize) = (Vec::new(), 0);
    flatten(outline, apart, |el| {
        count += 1;
        match el {
            _ if count > MAX_POINTS => {}
            PathEl::MoveTo(p) => lines.push(vec![p]),
            PathEl::LineTo(p) => lines.last_mut().into_iter().for_each(|line| line.push(p)),
            _ => {}
        }
    });
    if count > MAX_POINTS { Err("its mask has too many curves to be drawn".into()) } else { Ok(lines) }
}

fn bounds<'p>(points: impl Iterator<Item = &'p Point>) -> Option<Rect> {
    glyphcraft_geom::bounds(points.copied())
}

impl Look {
    /// Where something of a scan of this size shows, in whole pixels; `None` where nothing does.
    pub fn area(&self, (width, height): (u32, u32)) -> Option<Rect> {
        let (width, height) = (f64::from(width), f64::from(height));
        let whole = Rect::new(0.0, 0.0, width, height);
        let Some(mask) = &self.mask else { return Some(whole) };
        // Once straightened, a page can reach beyond its picture.
        let straightened = self.steps.iter().any(|step| matches!(step, Step::Straighten(_)));
        let reach = if straightened { whole.inflate(width / 2.0, height / 2.0) } else { whole };
        // A corner on the edge of a pixel takes in no other one, however it was rounded on its way through the font.
        let area = bounds(mask.iter().flatten())?.inflate(-1e-6, -1e-6).expand();
        let shown = area.intersect(reach);
        (shown.width() >= 1.0 && shown.height() >= 1.0).then_some(shown)
    }

    /// The part that shows, cut by the mask, at the size of the scan or smaller, with at most `most` pixels.
    pub fn part(&self, scan: &Scan, most: f64) -> std::result::Result<(Part, f64), String> {
        self.part_in(scan, self.area(scan.size()).ok_or("its mask leaves nothing of it")?, most)
    }

    /// `area` of the scan, cut by the mask, as a picture of `size` pixels for the screen.
    pub fn shown(&self, scan: &Scan, area: Rect, size: (u32, u32)) -> std::result::Result<Part, String> {
        let mut part = scan.part(&self.steps, self.pivot, area, size, &work::cancelled).map_err(|e| e.to_string())?;
        if let Some(mask) = &self.mask {
            part.cut(mask, &work::cancelled).map_err(|e| e.to_string())?;
        }
        Ok(part)
    }

    /// Whether `other` shows the same of the scan: a picture that is moved takes its mask along, and its numbers are then rounded
    /// in another way.
    pub fn shows_same(&self, other: &Look) -> bool {
        let near = |a: &Point, b: &Point| (a.x - b.x).abs() < 1e-3 && (a.y - b.y).abs() < 1e-3;
        let line = |(a, b): (&Vec<Point>, &Vec<Point>)| a.len() == b.len() && a.iter().zip(b).all(|(a, b)| near(a, b));
        let masks = match (&self.mask, &other.mask) {
            (None, None) => true,
            (Some(a), Some(b)) => a.len() == b.len() && a.iter().zip(b).all(line),
            _ => false,
        };
        masks && self.steps == other.steps && near(&self.pivot, &other.pivot)
    }

    /// [`Look::part`] of `area`.
    fn part_in(&self, scan: &Scan, area: Rect, most: f64) -> std::result::Result<(Part, f64), String> {
        let most = most.min(MAX_PART as f64);
        // Sides that are made smaller are rounded up.
        let by = if area.area() <= most { 1.0 } else { (area.area() / (0.98 * most)).sqrt() };
        let side = |length: f64| (length / by).ceil().max(1.0) as u32;
        let (width, height) = (side(area.width()), side(area.height()));
        // Every pixel is as high as wide.
        let area = Rect::new(area.x0, area.y0, area.x0 + f64::from(width) * by, area.y0 + f64::from(height) * by);
        let mut part = scan.part(&self.steps, self.pivot, area, (width, height), &work::cancelled).map_err(|e| e.to_string())?;
        if let Some(mask) = &self.mask {
            part.cut(mask, &work::cancelled).map_err(|e| e.to_string())?;
        }
        Ok((part, by))
    }
}

/// Where the image of the part `area` lies in the font, whose pixels are `by` of those of a scan `height` pixels high, in place of
/// the image placed by `transform`.
pub fn placed(transform: Transform, area: Rect, by: f64, height: u32, unit: f64) -> Transform {
    let corner = Point::new(area.x0 * unit, (f64::from(height) - area.y1) * unit);
    let by = by * unit;
    match transform {
        Transform::Decomposed { scale, angle, slant, .. } => {
            let at = transform.affine() * corner;
            Transform::Decomposed { pos: (at.x, at.y), scale: (scale.0 * by, scale.1 * by), angle, slant }
        }
        Transform::Matrix(_) => Transform::Matrix((transform.affine() * Affine::translate(corner.to_vec2()) * Affine::scale(by)).as_coeffs()),
    }
}

/// The picture of `image` as it shows, and where it lies.
pub fn finished(font: &Font, image: &Image, opened: &Opened, most: f64) -> std::result::Result<(Rgba8, Transform), String> {
    let (scan, size) = (&opened.scan, opened.scan.size());
    let look = look(font, image, size, opened.unit)?;
    let (part, by) = look.part(scan, most)?;
    let transform = placed(image.transform, part.area, by, size.1, opened.unit);
    Ok((Rgba8 { width: part.width, height: part.height, pixels: part.pixels }, transform))
}

/// A picture of a whole page, for all letters on it that have no mask and the same adjustments.
struct WholePage {
    steps: Vec<Step>,
    /// How the page lies in it, where it is straightened.
    lies: Option<Lies>,
    path: String,
    png: Arc<[u8]>,
    area: Rect,
    by: f64,
}

impl WholePage {
    /// How the page lies for an image that `look`s so. `None` where its picture is its own: it has a mask, or the page is
    /// straightened in several steps.
    fn lies(look: &Look, size: (u32, u32)) -> Option<Option<Lies>> {
        let mut turns = look.steps.iter().filter_map(|step| if let Step::Straighten(straighten) = step { Some(straighten) } else { None });
        match (&look.mask, turns.next(), turns.next()) {
            (None, None, _) => Some(None),
            (None, Some(one), None) => Lies::new(size, one, look.pivot).ok().map(Some),
            _ => None,
        }
    }
}

/// A line for the list of what a save leaves out, for a font whose images [`finish`] was not asked to finish: a command that writes
/// files of its own, and not the document.
pub fn unfinished(font: &Font) -> Option<serde_json::Value> {
    let shows =
        |layer: &Layer| !layer.exports_image() && SIDES.into_iter().filter_map(|side| layer.image_on(side)).any(|image| is_changed(font, image));
    let glyphs: Vec<&str> = font.glyphs.iter().filter(|glyph| glyph.layers.iter().any(shows)).map(|glyph| glyph.name.as_str()).collect();
    let what = "masks and adjustments of images, which show as they were scanned";
    (!glyphs.is_empty()).then(|| serde_json::json!({ "entries": glyphs.len(), "what": what, "items": glyphs }))
}

// ── for a file that has only images and crops ───────────────────────────────────────────────────

/// Where an image is: the name of its glyph, the id of its layer, and the side.
type Spot = (String, String, LayerSide);

/// What [`finish`] made.
#[derive(Default)]
pub struct Finished {
    /// The pictures by the paths the images of the font have until [`Finished::settle`].
    files: BTreeMap<String, Arc<[u8]>>,
    /// The images it changed, with what they were.
    was: Vec<(Spot, Image)>,
    /// Those of them that got a picture.
    drawn: BTreeSet<Spot>,
    /// The glyphs whose scan cannot be read, and whose picture is that of an earlier save.
    earlier: BTreeSet<String>,
    /// The glyphs whose image the file shows as it was scanned: it cannot be read or drawn.
    as_scanned: BTreeSet<String>,
    /// The images that show in the file what they show here: they only lie on a page whose work is kept.
    alike: BTreeSet<Spot>,
}

/// The images of a file that holds neither masks nor adjustments: each that shows something its file and a crop do not is
/// replaced by a finished picture of its own. What is hidden has no place at all. An upright rectangle stays a mask, which the
/// writers store as a crop ([`Image::stored_crop`]). Without `draw`, for a report, no scan is read and the pictures are empty.
///
/// `told_from` is the file the paths of the images are told from already, where that is another one than `assets` starts from.
/// `doc`, for a save of a document, says which pictures the save before it made: one stays where its scan cannot be read.
pub fn finish(font: &mut Font, assets: &dyn AssetStore, told_from: Option<&Path>, draw: bool, doc: Option<&crate::DocState>) -> Result<Finished> {
    let mut out = Finished::default();
    let mut jobs: Vec<(String, u32, Spot)> = Vec::new();
    let folder = told_from.and_then(|file| Some(std::path::absolute(file).ok()?.parent()?.to_path_buf()));
    for glyph in font.glyphs.iter() {
        let mut inside = None;
        for layer in glyph.layers.iter().filter(|layer| !layer.exports_image()) {
            for (side, image) in SIDES.into_iter().filter_map(|side| Some((side, layer.image_on(side)?))) {
                let Some(path) = image.path.as_deref() else { continue };
                let hidden = image.mask.as_ref().is_some_and(|mask| mask.outline().is_none()) || image.scan.is_some();
                if hidden || is_changed(font, image) {
                    let held = inside.get_or_insert_with(|| crate::image_carry::stored(font, glyph));
                    let on_disk = folder.as_ref().filter(|_| !held.contains_key(&(layer.master.clone(), path.to_owned())));
                    let moved = on_disk.and_then(|folder| crate::assets::normalize(&folder.join(path))?.to_str().map(str::to_owned));
                    let file = moved.unwrap_or_else(|| assets.on_layer(&layer.master, path).into_owned());
                    jobs.push((file, image.page.unwrap_or(1), (glyph.name.clone(), layer.id.clone(), side)));
                }
            }
        }
    }
    if jobs.is_empty() {
        return Ok(out);
    }
    jobs.sort_by(|a, b| (&a.0, a.1).cmp(&(&b.0, b.1)));
    let blank = Arc::from(to_png(&Rgba8 { width: 1, height: 1, pixels: vec![255; 4] }).unwrap_or_default());
    let pages = Pages::default();
    // Of the page at hand, and whether it cannot be read.
    let (mut at_hand, mut whole, mut lost): ((String, u32), Vec<WholePage>, bool) = Default::default();
    let renames = doc.map(crate::DocState::renames_since_saved).unwrap_or_default();
    let before = font.clone();
    work::plan(jobs.len());
    for (file, page, spot) in jobs {
        work::check()?;
        let Some(was) = before.glyph(&spot.0).and_then(|glyph| image_at(&glyph.layers, &spot)) else { continue };
        let mut now = plain(was);
        let hidden = was.mask.as_ref().is_some_and(|mask| mask.outline().is_none());
        if !hidden && !is_changed(&before, was) && before.scan_of(was).is_none_or(|page| page.adjustments.is_empty()) {
            out.alike.insert(spot.clone());
        }
        if is_changed(&before, was) {
            if (at_hand.0.as_str(), at_hand.1) != (file.as_str(), page) {
                (at_hand, whole, lost) = ((file.clone(), page), Vec::new(), false);
            }
            // `None` where the page cannot be read.
            let picture = if !draw {
                assets.exists(&file).then(|| Some((out.name(&spot.0, &blank), Arc::clone(&blank), was.transform)))
            } else if lost {
                None
            } else {
                let opened = pages.open(assets, &file, page);
                opened.ok().map(|opened| out.draw(&before, (&spot.0, was), &opened, &mut whole).ok())
            };
            work::check()?;
            lost = picture.is_none();
            let picture = picture.unwrap_or_else(|| {
                let (png, transform) = doc.and_then(|doc| earlier_picture(doc, &renames, &spot, was, assets))?;
                out.earlier.insert(spot.0.clone());
                Some((out.name(&spot.0, &png), png, transform))
            });
            match picture {
                Some((path, png, transform)) => {
                    (now.path, now.transform, now.crop) = (Some(path), transform, None);
                    out.drawn.insert(spot.clone());
                    crate::links::Linked::of_bytes(&png).keep(&mut now);
                }
                None => _ = out.as_scanned.insert(spot.0.clone()),
            }
        }
        if let Some(mut glyph) = font.glyphs.get_mut(&spot.0)
            && let Some(image) = image_at_mut(&mut glyph.layers, &spot)
        {
            *image = now;
        }
        out.was.push((spot, was.clone()));
        work::advance(1, "Saving");
    }
    font.scans = Arc::default();
    Ok(out)
}

/// The picture the last save of `doc` made in place of `image`, the one at `spot`, and where it lies. `renames` are those since then.
fn earlier_picture(
    doc: &crate::DocState,
    renames: &[Renamed],
    spot: &Spot,
    image: &Image,
    assets: &dyn AssetStore,
) -> Option<(Arc<[u8]>, Transform)> {
    let held = doc.ext::<Whole>()?;
    let name = match renames.iter().find(|renamed| renamed.to == spot.0) {
        Some(renamed) => &renamed.from,
        // Another glyph had the name.
        None if renames.iter().any(|renamed| renamed.from == spot.0) => return None,
        None => &spot.0,
    };
    let (at, picture) = held.made.iter().find(|((glyph, layer, side), _)| (glyph, layer, side) == (name, &spot.1, &spot.2))?;
    // Else the file names the scan itself there.
    if !held.drawn.contains(at) {
        return None;
    }
    // A file that goes elsewhere tells the path of the scan anew.
    let was = image_at(&held.whole.glyph(name)?.layers, at)?;
    let named = |image: &Image| image.path.as_deref().and_then(|path| Path::new(path).file_name()).map(std::ffi::OsStr::to_os_string);
    let same = (was.scan.is_some() && was.scan == image.scan) || (named(was) == named(image) && was.page == image.page);
    let png = match held_file(&held.saved, held.saved.glyph(name)?, at).filter(|_| same) {
        Some(key) => Arc::clone(held.saved.files.0.get(&key)?),
        None if same => assets.read(picture.path.as_deref()?).ok()?,
        None => return None,
    };
    // The picture goes where the scan went since.
    let moved = image.transform.affine() * was.transform.affine().inverse();
    let transform = if was.transform == image.transform || !moved.is_finite() {
        picture.transform
    } else {
        Transform::Matrix((moved * picture.transform.affine()).as_coeffs())
    };
    Some((png, transform))
}

/// `image` as a file without masks and adjustments holds it.
fn plain(image: &Image) -> Image {
    Image { crop: image.stored_crop(), mask: None, page: None, scan: None, own: Vec::new(), pivot: None, at: None, ..image.clone() }
}

fn image_at<'l>(layers: &'l [Layer], (_, id, side): &Spot) -> Option<&'l Image> {
    layers.iter().find(|layer| layer.id == *id)?.image_on(*side)
}

fn image_at_mut<'l>(layers: &'l mut [Layer], (_, id, side): &Spot) -> Option<&'l mut Image> {
    layers.iter_mut().find(|layer| layer.id == *id)?.image_on_mut(*side)
}

impl Finished {
    pub fn is_empty(&self) -> bool {
        self.was.is_empty()
    }

    /// The finished picture of the image of a glyph: its path until [`Finished::settle`], its content, and where it lies. `whole` are
    /// those of the whole page so far.
    fn draw(
        &mut self,
        font: &Font,
        (glyph, image): (&str, &Image),
        opened: &Opened,
        whole: &mut Vec<WholePage>,
    ) -> std::result::Result<(String, Arc<[u8]>, Transform), String> {
        let (size, unit) = (opened.scan.size(), opened.unit);
        let look = look(font, image, size, unit)?;
        let png = |part: &mut Part| {
            let pixels = Rgba8 { width: part.width, height: part.height, pixels: std::mem::take(&mut part.pixels) };
            to_png(&pixels).map(Arc::<[u8]>::from).map_err(|e| e.to_string())
        };
        let Some(lies) = WholePage::lies(&look, size) else {
            let (mut part, by) = look.part(&opened.scan, MAX_FINISHED)?;
            let png = png(&mut part)?;
            return Ok((self.name(glyph, &png), png, placed(image.transform, part.area, by, size.1, unit)));
        };
        if let Some(made) = whole.iter().find(|made| made.steps == look.steps) {
            let (area, larger) = match (&lies, &made.lies) {
                (Some(lies), Some(other)) => lies.of(other, made.area),
                _ => (made.area, 1.0),
            };
            return Ok((made.path.clone(), Arc::clone(&made.png), placed(image.transform, area, made.by * larger, size.1, unit)));
        }
        // A letter on the edge of the page is in the picture of another one too.
        let (mut part, by) = match lies.as_ref().and_then(|lies| lies.whole(size)) {
            Some(area) => look.part_in(&opened.scan, area.expand(), MAX_FINISHED)?,
            None => look.part(&opened.scan, MAX_FINISHED)?,
        };
        let png = png(&mut part)?;
        let path = self.name(glyph, &png);
        whole.push(WholePage { steps: look.steps, lies, path: path.clone(), png: Arc::clone(&png), area: part.area, by });
        Ok((path, png, placed(image.transform, part.area, by, size.1, unit)))
    }

    fn name(&mut self, glyph: &str, png: &Arc<[u8]>) -> String {
        let stem = crate::own_pictures::file_stem(glyph);
        let names = (1..).map(|n| if n == 1 { format!("{FINISHED}{stem}.png") } else { format!("{FINISHED}{stem}_{n}.png") });
        let free = names.into_iter().find(|name| self.files.get(name).is_none_or(|held| held == png)).unwrap_or_default();
        self.files.insert(free.clone(), Arc::clone(png));
        free
    }

    /// Lines for the list of what a save leaves out.
    pub fn losses(&self, family: &str) -> Vec<serde_json::Value> {
        loss_lines(&self.told(), family)
    }

    fn told(&self) -> Told {
        let odd = |glyph: &str| self.earlier.contains(glyph) || self.as_scanned.contains(glyph);
        let shown = self.was.iter().map(|(spot, _)| spot).filter(|spot| !self.alike.contains(*spot)).map(|(glyph, ..)| glyph);
        let finished = shown.filter(|glyph| !odd(glyph)).cloned().collect();
        [finished, self.earlier.clone(), self.as_scanned.clone()]
    }

    /// The files of the document together with the finished pictures.
    pub fn store<'a>(&'a self, assets: &'a dyn AssetStore) -> impl AssetStore + 'a {
        WithFinished { files: &self.files, assets }
    }

    /// Gives the finished pictures their places: `put` gets the name of a file and its content, and says the path the font names
    /// it by.
    pub fn settle(&self, font: &mut Font, put: &mut dyn FnMut(&str, &Arc<[u8]>) -> Result<String>) -> Result<()> {
        let mut paths: HashMap<&str, String> = HashMap::new();
        for (held, png) in &self.files {
            paths.insert(held, put(held.trim_start_matches(FINISHED), png)?);
        }
        for (spot, _) in &self.was {
            if let Some(mut glyph) = font.glyphs.get_mut(&spot.0)
                && let Some(image) = image_at_mut(&mut glyph.layers, spot)
                && let Some(path) = image.path.as_deref().and_then(|path| paths.get(path))
            {
                image.path = Some(path.clone());
            }
        }
        Ok(())
    }

    /// The font the document goes on with after a save wrote `written`: the same one with its masks, adjustments and scans.
    /// `before` is the font of the document, and `rebased` the same with the paths of its images told from the saved file.
    pub fn undone(&self, written: &Font, before: &Font, rebased: &Font) -> Font {
        let mut out = written.clone();
        out.scans = Arc::clone(&rebased.scans);
        for (spot, was) in &self.was {
            let Some(glyph) = before.glyph(&spot.0) else { continue };
            // The finished picture is no file of this font, unless it is one all the same.
            let made = out.glyph(&spot.0).map(|glyph| (crate::image_carry::stored(&out, glyph), image_at(&glyph.layers, spot).cloned()));
            let master = glyph.layers.iter().find(|layer| layer.id == spot.1).map(|layer| layer.master.clone()).unwrap_or_default();
            if let Some((stored, Some(image))) = made
                && image.path != was.path
                && let Some(key) = stored.get(&(master.clone(), image.path.unwrap_or_default()))
                && !before.files.0.contains_key(key)
            {
                Arc::make_mut(&mut out.files).0.remove(key);
            }
            let mut image = was.clone();
            let held = image.path.clone().and_then(|path| crate::image_carry::stored(before, glyph).get(&(master, path)).cloned());
            image.path = match held.as_ref().and_then(|key| Some((key, before.files.0.get(key)?))) {
                // A file of its UFO goes on to be one.
                Some((key, bytes)) if out.source.format == before.source.format && !key.starts_with(crate::links::PACKED) => {
                    Arc::make_mut(&mut out.files).0.insert(key.clone(), Arc::clone(bytes));
                    image.path
                }
                Some((key, bytes)) => Some(crate::links::hold(&mut out, key, bytes)),
                None => {
                    let path = rebased.glyph(&spot.0).and_then(|glyph| image_at(&glyph.layers, spot)).and_then(|image| image.path.clone());
                    let into_ufo = is_ufo_family(out.source.format) && !is_ufo_family(before.source.format);
                    if into_ufo { path.map(crate::image_carry::disk_path) } else { path }
                }
            };
            if let Some(mut glyph) = out.glyphs.get_mut(&spot.0)
                && let Some(slot) = image_at_mut(&mut glyph.layers, spot)
            {
                *slot = image;
            }
        }
        // So are the scans of its pages that it holds itself.
        let packed = |file: &String| file.starts_with(crate::links::PACKED);
        let held = out.scans.iter().filter_map(|page| page.file.clone()).filter(packed).collect::<BTreeSet<_>>();
        let held = held.into_iter().filter_map(|file| Some((before.files.0.get(&file).cloned()?, file)));
        let held: HashMap<String, String> =
            held.map(|(bytes, file)| (crate::links::hold(&mut out, &file, &bytes), file)).map(|(now, file)| (file, now)).collect();
        crate::kept_pages::rewrite_files(&mut out, |file| held.get(file).cloned());
        out
    }
}

/// The glyphs of each line of [`loss_lines`].
type Told = [BTreeSet<String>; 3];

fn loss_lines(told: &Told, family: &str) -> Vec<serde_json::Value> {
    const WHAT: [&str; 3] = [
        "masks and adjustments of images, which the file holds as finished pictures",
        "scans that are missing or cannot be read: the file keeps the finished pictures of the last save",
        "masks and adjustments of images that are missing or cannot be drawn: the file names them as they were scanned",
    ];
    let lines = told.iter().zip(WHAT).filter(|(glyphs, _)| !glyphs.is_empty());
    lines.map(|(glyphs, what)| serde_json::json!({ "family": family, "entries": glyphs.len(), "what": what, "items": glyphs })).collect()
}

/// What a save put finished pictures in place of, kept with the document: [`DocState::saved`] is the font as its file has it.
pub struct Whole {
    /// The saved font this was worked out for, and that font with its masks and adjustments.
    saved: Arc<Font>,
    whole: Arc<Font>,
    /// The images with finished pictures as the file has them.
    made: Vec<(Spot, Image)>,
    /// Those of them that are pictures of their own.
    drawn: BTreeSet<Spot>,
    /// What the save told of them.
    told: Told,
    /// A saved font of the document that is another one by now, and what [`DocState::saved_whole`] made of it.
    followed: Mutex<Option<(Arc<Font>, Arc<Font>)>>,
}

impl Whole {
    fn new(saved: &Arc<Font>, whole: Arc<Font>, made: Vec<(Spot, Image)>, drawn: BTreeSet<Spot>, told: Told) -> Whole {
        Whole { saved: Arc::clone(saved), whole, made, drawn, told, followed: Mutex::default() }
    }

    /// After a save wrote `saved` with the pictures of `finished`, and the document went on with `after`. `earlier`, of a save that
    /// wrote one layer beside the others, goes on for what that left in the file.
    pub fn after_save(earlier: Option<&Whole>, finished: &Finished, saved: &Arc<Font>, after: &Arc<Font>) -> Option<Whole> {
        let of_file = |spot: &Spot| Some((spot.clone(), image_at(&saved.glyph(&spot.0)?.layers, spot)?.clone()));
        let mut made: Vec<(Spot, Image)> = finished.was.iter().filter_map(|(spot, _)| of_file(spot)).collect();
        let Some(earlier) = earlier else {
            return (!made.is_empty()).then(|| Whole::new(saved, Arc::clone(after), made, finished.drawn.clone(), finished.told()));
        };
        let mut whole = Font::clone(saved);
        put_back(&mut whole, &earlier.made, &earlier.whole, true);
        put_back(&mut whole, &made, after, true);
        let replaced: BTreeSet<&Spot> = finished.was.iter().map(|(spot, _)| spot).collect();
        made.extend(earlier.made.iter().filter(|(spot, _)| !replaced.contains(spot)).cloned());
        let drawn = earlier.drawn.iter().filter(|spot| !replaced.contains(spot)).chain(&finished.drawn).cloned().collect();
        let mut told = finished.told();
        told.iter_mut().zip(&earlier.told).for_each(|(now, earlier)| now.extend(earlier.iter().cloned()));
        Some(Whole::new(saved, Arc::new(whole), made, drawn, told))
    }
}

impl crate::DocState {
    /// The saved font with the masks and adjustments it had in the document, where its file has finished pictures. It costs nothing to
    /// ask again and again.
    pub fn saved_whole(&self) -> Arc<Font> {
        match self.ext::<Whole>() {
            None => Arc::clone(&self.saved),
            Some(held) if Arc::ptr_eq(&held.saved, &self.saved) => Arc::clone(&held.whole),
            Some(held) => {
                let mut followed = held.followed.lock().unwrap_or_else(PoisonError::into_inner);
                if let Some((_, whole)) = followed.as_ref().filter(|(saved, _)| Arc::ptr_eq(saved, &self.saved)) {
                    return Arc::clone(whole);
                }
                let mut whole = Font::clone(&self.saved);
                put_back(&mut whole, &held.made, &held.whole, true);
                let whole = Arc::new(whole);
                *followed = Some((Arc::clone(&self.saved), Arc::clone(&whole)));
                whole
            }
        }
    }

    /// Has [`DocState::saved_whole`] go by a saved font that changed with the file.
    pub fn follow_saved(&mut self) {
        let whole = self.saved_whole();
        if let Some((made, drawn, told)) = self.ext::<Whole>().map(|held| (held.made.clone(), held.drawn.clone(), held.told.clone())) {
            let now = Whole::new(&self.saved, whole, made, drawn, told);
            self.set_ext(now);
        }
    }

    /// What a save told of the pictures the document's file has, as [`Finished::losses`] says it.
    pub fn finished_losses(&self, family: &str) -> Vec<serde_json::Value> {
        let Some(held) = self.ext::<Whole>() else { return Vec::new() };
        let mut told = held.told.clone();
        // A report reads no scan, so it takes each of them for one that can be drawn.
        let [finished, earlier, as_scanned] = &mut told;
        finished.extend(earlier.iter().chain(as_scanned.iter()).cloned());
        loss_lines(&told, family)
    }

    /// Gives the glyphs of `font` that came from the document's file the images they stand for, where they show finished pictures.
    pub fn without_finished(&self, font: &mut Font) {
        if let Some(held) = self.ext::<Whole>() {
            put_back(font, &held.made, &held.whole, false);
        }
    }
}

/// Puts the images of `from` where `font` has those of `made`, with the files and the adjustments they need. A page both have is that
/// of `from` with `theirs`, else that of `font`; the work on a page is that of `font` either way, which is the later one.
fn put_back(font: &mut Font, made: &[(Spot, Image)], from: &Font, theirs: bool) {
    let works = font.traced();
    // A file holds its numbers rounded.
    let near = |a: &Image, b: &Image| {
        let (a, b) = (a.transform.affine().as_coeffs(), b.transform.affine().as_coeffs());
        a.iter().zip(b).enumerate().all(|(at, (a, b))| (a - b).abs() <= if at < 4 { 1e-4 } else { 0.01 })
    };
    let (mut pages, mut pictures, mut taken) = (Vec::clone(&font.scans), BTreeSet::new(), BTreeSet::new());
    for (spot, picture) in made {
        let Some(glyph) = from.glyph(&spot.0) else { continue };
        let Some(image) = image_at(&glyph.layers, spot) else { continue };
        let Some(there) = font.glyph(&spot.0) else { continue };
        let now = image_at(&there.layers, spot)
            .filter(|now| now.path == picture.path && now.mask.is_none() && (now.scan.is_none() || now.scan == picture.scan));
        if !now.is_some_and(|now| near(now, picture)) {
            continue;
        }
        pictures.extend(held_file(font, there, spot));
        if let Some(key) = held_file(from, glyph, spot)
            && let Some(bytes) = from.files.0.get(&key)
            && !font.files.0.contains_key(&key)
        {
            Arc::make_mut(&mut font.files).0.insert(key, Arc::clone(bytes));
        }
        if let Some(page) = from.scan_of(image).filter(|page| taken.insert(page.id.clone())) {
            match pages.iter_mut().find(|one| one.id == page.id) {
                Some(own) if theirs => *own = page.clone(),
                Some(_) => {}
                None => pages.push(page.clone()),
            }
        }
        if let Some(mut glyph) = font.glyphs.get_mut(&spot.0)
            && let Some(slot) = image_at_mut(&mut glyph.layers, spot)
        {
            *slot = image.clone();
        }
    }
    if theirs {
        let name = |page: &ScanPage| (page.file.clone(), page.page);
        let resting: HashSet<_> = from.pages_at_rest().map(name).collect();
        pages.retain(|page| !page.resting || !resting.contains(&name(page)));
    }
    if pages != *font.scans {
        font.scans = Arc::new(pages);
    }
    crate::kept_pages::bring_resting(font, from);
    font.set_traced(&works);
    font.drop_unused_scans();
    if theirs {
        let places: HashMap<&str, usize> = from.scans.iter().enumerate().map(|(at, page)| (page.id.as_str(), at)).collect();
        let place = |page: &ScanPage| places.get(page.id.as_str()).copied().unwrap_or(usize::MAX);
        if !font.scans.is_sorted_by_key(place) {
            Arc::make_mut(&mut font.scans).sort_by_key(place);
        }
    }
    // A picture several letters show stays while one of them still does.
    let named: BTreeSet<String> = made.iter().filter_map(|(spot, _)| held_file(font, font.glyph(&spot.0)?, spot)).collect();
    let unused: Vec<String> = pictures.into_iter().filter(|key| !named.contains(key) && !from.files.0.contains_key(key)).collect();
    if !unused.is_empty() {
        let files = &mut Arc::make_mut(&mut font.files).0;
        unused.iter().for_each(|key| _ = files.remove(key));
    }
}

/// The file of `font` the image at `spot` of `glyph` names.
fn held_file(font: &Font, glyph: &glyphcraft_model::Glyph, spot: &Spot) -> Option<String> {
    let layer = glyph.layers.iter().find(|layer| layer.id == spot.1)?;
    let path = layer.image_on(spot.2)?.path.clone()?;
    crate::image_carry::stored(font, glyph).remove(&(layer.master.clone(), path))
}

struct WithFinished<'a> {
    files: &'a BTreeMap<String, Arc<[u8]>>,
    assets: &'a dyn AssetStore,
}

impl AssetStore for WithFinished<'_> {
    fn on_layer<'p>(&self, master: &str, path: &'p str) -> std::borrow::Cow<'p, str> {
        if self.files.contains_key(path) { path.into() } else { self.assets.on_layer(master, path) }
    }

    fn read(&self, path: &str) -> std::result::Result<Arc<[u8]>, AssetError> {
        self.files.get(path).map_or_else(|| self.assets.read(path), |bytes| Ok(Arc::clone(bytes)))
    }

    fn exists(&self, path: &str) -> bool {
        self.files.contains_key(path) || self.assets.exists(path)
    }

    fn version(&self, path: &str) -> Option<u64> {
        self.assets.version(path)
    }
}
