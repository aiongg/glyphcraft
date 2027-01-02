//! The scan behind a letter: what of a placed image shows, and how its page is cleaned up. The image file stays as it is; a font
//! holds the shape of the mask and the numbers of the adjustments.
//!
//! | What | Where | In |
//! |---|---|---|
//! | mask | [`Image::mask`] | font units, so that it is edited as an outline is |
//! | adjustments of a page, for all letters on it | [`crate::Font::scans`], named by [`Image::scan`] | |
//! | what was done with the page in Trace Pages | [`ScanPage::work`], the same one in every record of a page | shares of the page |
//! | the same adjustment with other values, for one letter | [`Image::own`] | |
//! | what *Straighten* turns the page around | [`Image::pivot`] | font units |
//!
//! Whoever moves an image goes through [`Image::place`], which takes its mask along.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_geom::{Affine, BezPath, Point, Shape as _};
use serde::{Deserialize, Serialize};

use crate::{Anchor, Annotation, Font, Guide, Image, Layer, LayerSide, Node, NodeKind, Path, Shape, Transform, in_range};

/// Most adjustments of one page.
pub const MAX_ADJUSTMENTS: usize = 16;
/// Most pages with adjustments in one font.
pub const MAX_SCANS: usize = crate::MAX_GLYPHS;
/// Most nodes of one mask. A letter cut out of a scan has some hundred.
pub const MAX_MASK_NODES: usize = 100_000;
/// The strongest tilt of a photo that is laid flat.
pub const MOST_TILT: f64 = 0.36;
/// The strongest lean.
const MOST_LEAN: f64 = 1.0;
/// How far from a corner of an upright rectangle, in pixels of the image, a mask may be to be one.
const SQUARE: f64 = 1e-3;

/// What of an image shows.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Mask {
    /// Closed paths: the image shows where they would be filled. Without any the whole image does.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shapes: Vec<Shape>,
    /// The whole image shows, and the shape is kept.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    /// What the other sides of a layer have beside shapes. [`check_mask`] refuses it.
    #[serde(skip)]
    pub(crate) none: NoParts,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct NoParts {
    pub anchors: Vec<Anchor>,
    pub guides: Vec<Guide>,
    pub annotations: Vec<Annotation>,
}

impl Mask {
    pub fn new(shapes: Vec<Shape>) -> Mask {
        Mask { shapes, ..Mask::default() }
    }

    /// The part `crop` (x, y, width and height in pixels from the bottom left) of an image placed by `transform`; `None` where
    /// that is no shape.
    pub fn of_crop(crop: [f64; 4], transform: &Transform) -> Option<Mask> {
        let [x, y, w, h] = crop;
        let affine = transform.affine();
        let corners = [(x, y), (x + w, y), (x + w, y + h), (x, y + h)].map(|corner| affine * Point::from(corner));
        let fine = w > 0.0 && h > 0.0 && affine.determinant().abs() > f64::EPSILON * f64::EPSILON;
        (fine && corners.iter().all(|p| in_range(p.x) && in_range(p.y))).then(|| {
            let nodes = corners.map(|p| Node::new(p.x, p.y, NodeKind::Line)).to_vec();
            Mask::new(vec![Shape::Path(Path::new(true, nodes))])
        })
    }

    /// The part of an image placed by `transform` that shows, as [`Image::crop`] has it, where the mask is an upright rectangle
    /// of the image. A mask that is hidden counts as one that isn't.
    pub fn as_crop(&self, transform: &Transform) -> Option<[f64; 4]> {
        let [Shape::Path(path)] = self.shapes.as_slice() else { return None };
        let [a, b, c, d] = path.nodes.as_slice() else { return None };
        if !path.closed || path.nodes.iter().any(|n| n.kind != NodeKind::Line) {
            return None;
        }
        let affine = transform.affine();
        if affine.determinant().is_nan() || affine.determinant().abs() <= f64::EPSILON * f64::EPSILON {
            return None;
        }
        let back = affine.inverse();
        let corners = [a, b, c, d].map(|n| back * n.point());
        let (mut low, mut high) = (Point::new(f64::MAX, f64::MAX), Point::new(f64::MIN, f64::MIN));
        for p in corners {
            (low.x, low.y, high.x, high.y) = (low.x.min(p.x), low.y.min(p.y), high.x.max(p.x), high.y.max(p.y));
        }
        let near = |v: f64, other: f64| (v - other).abs() <= SQUARE;
        let on_corner = |p: &Point| (near(p.x, low.x) || near(p.x, high.x)) && (near(p.y, low.y) || near(p.y, high.y));
        // Each side runs along the image, and the next one across it.
        let next = corners.iter().cycle().skip(1);
        let along: Vec<bool> = corners.iter().zip(next).map(|(p, q)| near(p.y, q.y) && !near(p.x, q.x)).collect();
        let across = corners.iter().zip(corners.iter().cycle().skip(1)).map(|(p, q)| near(p.x, q.x) && !near(p.y, q.y));
        let turns = along.iter().zip(across).zip([true, false].into_iter().cycle());
        let upright = turns.clone().all(|((along, across), even)| if even { *along } else { across })
            || turns.clone().all(|((along, across), even)| if even { across } else { *along });
        // What was a whole pixel comes back as one.
        let even = |v: f64| (v * 1e6).round() / 1e6 + 0.0;
        let crop = [low.x, low.y, high.x - low.x, high.y - low.y].map(even);
        (upright && corners.iter().all(on_corner) && crop.iter().all(|v| v.is_finite())).then_some(crop)
    }

    /// The shape of the mask in font units; `None` where the whole image shows.
    pub fn outline(&self) -> Option<BezPath> {
        if self.hidden {
            return None;
        }
        let mut out = BezPath::new();
        for shape in &self.shapes {
            if let Shape::Path(path) = shape
                && path.closed
                && let Ok(drawn) = path.to_bez()
            {
                out.extend(drawn);
            }
        }
        (!out.elements().is_empty()).then_some(out)
    }

    /// Moves every node with `by`.
    fn apply(&mut self, by: Affine) {
        for shape in &mut self.shapes {
            match shape {
                Shape::Path(path) => path.nodes.iter_mut().for_each(|node| node.map(by)),
                Shape::Component(component) => component.transform = Transform::Matrix((by * component.affine()).as_coeffs()),
                Shape::Image(_) | Shape::Raw(_) => {}
            }
        }
    }
}

/// How a page is cleaned up, for all letters on it. An image names it by its id, which stays when the file gets another name.
/// Two records are of one page when it is straightened in two ways.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ScanPage {
    pub id: String,
    /// The scan, told as the paths of images are, where the images on this page are finished pictures of it, or where no image lies on it
    /// ([`ScanPage::resting`]). Else they name it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// The page of a PDF that `file` is, from 1; the first one where there is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<u32>,
    /// The first one applied comes first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub adjustments: Vec<Adjustment>,
    /// The same on all pages that were read together in Trace Pages: their letters have common averages, and they are opened together.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "crate::page_work::lenient_set")]
    pub set: Option<String>,
    /// No image lay on it when its work came into the font. It stays while an image lies on another page of its `set`
    /// ([`Font::drop_unused_scans`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub resting: bool,
    /// What was done with it in Trace Pages.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "crate::page_work::lenient")]
    pub work: Option<Arc<crate::PageWork>>,
}

/// A page of a scan: its file as [`plain_path`] tells it, and its number from 1.
pub type PageOf = (String, u32);

/// What Trace Pages keeps of a page, the same in every record of it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Traced {
    pub set: Option<String>,
    pub work: Option<Arc<crate::PageWork>>,
}

impl ScanPage {
    /// Whether it says nothing of its page.
    pub fn is_empty(&self) -> bool {
        self.adjustments.is_empty() && self.work.is_none() && self.set.is_none()
    }

    /// Whether the work on both was done on scans with the same bytes.
    fn same_bytes(&self, other: &ScanPage) -> bool {
        let sum = |page: &ScanPage| page.work.as_ref().and_then(|work| work.sum.clone());
        sum(self).is_some_and(|own| sum(other) == Some(own))
    }

    /// Whether the work on both is known to be done on scans with other bytes. Where two states of one font have a record of one id, only
    /// this tells that it is of another page: an id can be used again once its page is gone.
    pub fn other_bytes(&self, other: &ScanPage) -> bool {
        let sum = |page: &ScanPage| page.work.as_ref().and_then(|work| work.sum.clone());
        sum(self).zip(sum(other)).is_some_and(|(own, other)| own != other)
    }

    /// Whether both name one page of a scan that was linked anew or copied since.
    fn same_scan(&self, other: &ScanPage) -> bool {
        let name = |page: &ScanPage| page.file.as_deref().and_then(|file| file.rsplit(['/', '\\']).next()).map(str::to_owned);
        self.same_bytes(other) && name(self) == name(other) && self.page.unwrap_or(1) == other.page.unwrap_or(1)
    }

    pub fn adjustment(&self, id: u32) -> Option<&Adjustment> {
        self.adjustments.iter().find(|one| one.id == id)
    }

    /// The page that `file` and `page` name.
    fn named_page(&self) -> Option<PageOf> {
        Some((plain_path(self.file.as_deref()?).to_owned(), self.page.unwrap_or(1)))
    }

    /// What Trace Pages keeps of it, when that is not damaged.
    fn traced(&self) -> Traced {
        Traced { set: self.set.clone(), work: self.work.clone().filter(|work| !work.damaged) }
    }

    /// An id none of the adjustments has.
    pub fn free_id(&self) -> u32 {
        (1..).find(|id| self.adjustment(*id).is_none()).unwrap_or(u32::MAX)
    }
}

/// One step of cleaning up a page.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Adjustment {
    /// Which one of its page this is, wherever it stands in the order.
    pub id: u32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    pub kind: AdjustmentKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AdjustmentKind {
    /// What is darker than `black` becomes black, what is lighter than `white` white: brightness from 0 to 1.
    Levels {
        black: f64,
        white: f64,
    },
    Invert,
    /// The paper becomes white and what is on it gray.
    EvenPaper,
    Straighten {
        /// Degrees, counterclockwise.
        angle: f64,
        /// How strongly a photo was tilted, across and down.
        tilt: [f64; 2],
        /// How far a photo leans the upright strokes, and how much lower than wide it shows a square. Without them they are
        /// those that usually come with the tilt.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        photo: Option<[f64; 2]>,
    },
}

impl AdjustmentKind {
    /// Its name in commands.
    pub fn name(&self) -> &'static str {
        match self {
            AdjustmentKind::Levels { .. } => "levels",
            AdjustmentKind::Invert => "invert",
            AdjustmentKind::EvenPaper => "evenPaper",
            AdjustmentKind::Straighten { .. } => "straighten",
        }
    }

    /// Whether both are of one kind, whatever their values.
    pub fn same_kind(&self, other: &AdjustmentKind) -> bool {
        self.name() == other.name()
    }

    pub fn check(&self) -> Result<(), String> {
        match *self {
            AdjustmentKind::Levels { black, white } if !(0.0 <= black && black < white && white <= 1.0) => {
                Err("the black level must be below the white one, and both from 0 to 1".into())
            }
            AdjustmentKind::Straighten { angle, tilt: [across, down], photo } => {
                if !(angle.abs() <= 180.0) {
                    return Err("the angle of a page must be from -180 to 180 degrees".into());
                }
                if !(across.abs() <= MOST_TILT && down.abs() <= MOST_TILT) {
                    return Err(format!("the tilt of a page must be from -{MOST_TILT} to {MOST_TILT}"));
                }
                if photo.is_some_and(|[lean, flat]| !(lean.abs() <= MOST_LEAN && (0.2..5.0).contains(&flat))) {
                    return Err("the lean or the height of a page is out of range".into());
                }
                Ok(())
            }
            AdjustmentKind::Levels { .. } | AdjustmentKind::Invert | AdjustmentKind::EvenPaper => Ok(()),
        }
    }
}

impl Image {
    /// Places the image by `transform`, and its mask with it.
    pub fn place(&mut self, transform: Transform) {
        let old = self.transform.affine();
        let same = self.transform == transform;
        self.transform = transform;
        if same || (self.mask.is_none() && self.pivot.is_none()) {
            return;
        }
        let det = old.determinant();
        let by = self.transform.affine() * old.inverse();
        if det.is_finite() && det != 0.0 && by.is_finite() {
            if let Some(mask) = &mut self.mask {
                mask.apply(by);
            }
            self.pivot = self.pivot.map(|at| (by * Point::from(at)).into());
        }
    }

    /// The outline of the part that shows, in font units: by the mask, else by the crop; `None` where the whole image does.
    pub fn shown_outline(&self) -> Option<BezPath> {
        match &self.mask {
            Some(mask) => mask.outline(),
            None => Mask::of_crop(self.crop?, &self.transform)?.outline(),
        }
    }

    /// The crop for a file that has no masks: its mask where that is an upright rectangle that shows, and that of an image
    /// without a mask.
    pub fn stored_crop(&self) -> Option<[f64; 4]> {
        match &self.mask {
            Some(mask) => mask.as_crop(&self.transform).filter(|_| !mask.hidden),
            None => self.crop,
        }
    }

    /// The smallest rectangle, as [`Image::crop`] has it, around the part that shows; `None` where the whole image does.
    pub fn shown_crop(&self) -> Option<[f64; 4]> {
        self.stored_crop().or_else(|| {
            let outline = self.mask.as_ref()?.outline()?;
            let affine = self.transform.affine();
            if !(affine.determinant().abs() > f64::EPSILON * f64::EPSILON) {
                return None;
            }
            let area = (affine.inverse() * outline).bounding_box();
            Some([area.x0, area.y0, area.width(), area.height()])
        })
    }

    /// The page it shows.
    fn page_of(&self) -> Option<PageOf> {
        Some((plain_path(self.path.as_deref()?).to_owned(), self.page.unwrap_or(1)))
    }

    /// Whether the image shows the same page of the same file.
    pub fn same_page(&self, other: &Image) -> bool {
        self.path.is_some() && self.path == other.path && self.page.unwrap_or(1) == other.page.unwrap_or(1)
    }
}

impl Layer {
    /// Whether the image of the layer is a part of the exported glyph, and not something to draw after. Its crop stays one.
    pub fn exports_image(&self) -> bool {
        self.info.attrs.svg || self.info.attrs.sbix_size.is_some()
    }

    /// The image of the side `side`; that of a mask is the one it belongs to.
    pub fn image_on(&self, side: LayerSide) -> Option<&Image> {
        match side {
            LayerSide::Foreground | LayerSide::Mask => self.info.image.as_ref(),
            LayerSide::Background | LayerSide::BackgroundMask => self.info.background.as_ref()?.image.as_ref(),
        }
    }

    /// [`Layer::image_on`] for editing.
    pub fn image_on_mut(&mut self, side: LayerSide) -> Option<&mut Image> {
        // Writing through the box of a layer that has none of this would make one.
        self.image_on(side)?;
        match side {
            LayerSide::Foreground | LayerSide::Mask => self.info.image.as_mut(),
            LayerSide::Background | LayerSide::BackgroundMask => self.info.background.as_mut()?.image.as_mut(),
        }
    }

    /// Its images on both sides, for editing.
    pub fn images_mut(&mut self) -> Vec<&mut Image> {
        if self.image_on(LayerSide::Foreground).is_none() && self.image_on(LayerSide::Background).is_none() {
            return Vec::new();
        }
        let info = &mut *self.info;
        info.image.iter_mut().chain(info.background.as_mut().and_then(|background| background.image.as_mut())).collect()
    }

    /// The mask that is the side `side`; `None` for the other sides.
    pub fn mask_on(&self, side: LayerSide) -> Option<&Mask> {
        match side {
            LayerSide::Foreground | LayerSide::Background => None,
            LayerSide::Mask | LayerSide::BackgroundMask => self.image_on(side)?.mask.as_ref(),
        }
    }

    /// Makes the crops of its images masks; a change of nothing where there are none.
    pub fn crops_to_masks(&mut self) -> bool {
        let has = |image: Option<&Image>| image.is_some_and(|image| image.crop.is_some() && image.mask.is_none());
        if self.exports_image() {
            return false;
        }
        let mut any = false;
        for side in [LayerSide::Foreground, LayerSide::Background] {
            if !has(self.image_on(side)) {
                continue;
            }
            if let Some(image) = self.image_on_mut(side)
                && let Some(mask) = image.crop.and_then(|crop| Mask::of_crop(crop, &image.transform))
            {
                (image.crop, image.mask) = (None, Some(mask));
                any = true;
            }
        }
        any
    }
}

impl Font {
    /// [`Layer::crops_to_masks`] of all layers.
    pub fn crops_to_masks(&mut self) {
        let cropped = |layer: &Layer| {
            let crops = |side| layer.image_on(side).is_some_and(|image| image.crop.is_some());
            !layer.exports_image() && (crops(LayerSide::Foreground) || crops(LayerSide::Background))
        };
        let names: Vec<String> = self.glyphs.iter().filter(|glyph| glyph.layers.iter().any(cropped)).map(|glyph| glyph.name.clone()).collect();
        for name in names {
            if let Some(mut glyph) = self.glyphs.get_mut(&name) {
                glyph.layers.iter_mut().for_each(|layer| _ = layer.crops_to_masks());
            }
        }
    }

    /// The crops its masks are stored as in a file that has no masks, and no mask at all.
    pub fn masks_to_crops(&mut self) {
        let sides = [LayerSide::Foreground, LayerSide::Background];
        let masked = |layer: &Layer| sides.iter().any(|side| layer.image_on(*side).is_some_and(|image| image.mask.is_some()));
        let names: Vec<String> = self.glyphs.iter().filter(|glyph| glyph.layers.iter().any(masked)).map(|glyph| glyph.name.clone()).collect();
        for name in names {
            let Some(mut glyph) = self.glyphs.get_mut(&name) else { continue };
            for layer in &mut glyph.layers {
                for side in sides {
                    if let Some(image) = layer.image_on_mut(side).filter(|image| image.mask.is_some()) {
                        (image.crop, image.mask) = (image.stored_crop(), None);
                    }
                }
            }
        }
    }

    /// The ids that the records `from` of another font need here, so that no page gets a second record with the same adjustments: that of
    /// the one this font has of their page, and a free one where a record of another page has theirs. `of` are the pages of `from`. One
    /// that `base`, the font both come from, has under the same id is the same record.
    fn ids_apart(&self, from: &[ScanPage], of: &[Option<PageOf>], base: Option<&Font>) -> HashMap<String, String> {
        let own = self.scanned();
        let own: Vec<(&ScanPage, &Option<PageOf>)> = self.scans.iter().zip(&own).collect();
        let before = base.map(Font::scanned).unwrap_or_default();
        let before: HashMap<&str, &PageOf> =
            base.iter().flat_map(|base| base.scans.iter()).zip(&before).filter_map(|(page, at)| Some((page.id.as_str(), at.as_ref()?))).collect();
        let mut taken: HashSet<String> = self.scans.iter().chain(from).map(|page| page.id.clone()).collect();
        let with_id = |page: &ScanPage| own.iter().find(|(one, _)| one.id == page.id);
        // The record of its id here is of the same page, also where two states of one font have its scan in two places.
        let stays = |page: &ScanPage, at: &PageOf| {
            with_id(page).is_some_and(|(one, there)| {
                there.as_ref().is_none_or(|there| there == at)
                    || before.get(page.id.as_str()) == Some(&at)
                    || (base.is_some() && one.same_bytes(page))
            })
        };
        let (kept, others): (Vec<_>, Vec<_>) =
            from.iter().zip(of).filter_map(|(page, at)| Some((page, at.as_ref()?))).partition(|(page, at)| stays(page, at));
        let mut given: HashSet<&str> = kept.iter().map(|(page, _)| page.id.as_str()).collect();
        let mut out = HashMap::new();
        for (page, at) in others {
            // A finished picture has its adjustments in it, and is on no page of the scan itself.
            let alike = |one: &ScanPage| one.adjustments == page.adjustments && (one.resting || one.file.is_some() == page.file.is_some());
            let known = own.iter().find(|(one, there)| there.as_ref() == Some(at) && alike(one) && !given.contains(one.id.as_str()));
            let id = if let Some((one, _)) = known {
                given.insert(one.id.as_str());
                one.id.clone()
            } else if with_id(page).is_some() {
                (2..).map(|n| format!("{}-{n}", page.id)).find(|id| !taken.contains(id)).unwrap_or_default()
            } else {
                continue;
            };
            taken.insert(id.clone());
            out.insert(page.id.clone(), id);
        }
        out
    }

    /// Before `layers` of another font come in, whose pages are `pages`: gives those pages ids of their own where this font has another
    /// page under theirs, and the images on them with it. The scans of both are told as this font tells its own.
    pub fn part_scans<'l>(&self, pages: &mut [ScanPage], layers: impl Iterator<Item = &'l mut Layer>) {
        let mut images: Vec<&mut Image> = layers.flat_map(Layer::images_mut).filter(|image| image.scan.is_some()).collect();
        let on = |page: &ScanPage| images.iter().filter(|image| image.scan.as_ref() == Some(&page.id)).find_map(|image| image.page_of());
        let of: Vec<Option<PageOf>> = pages.iter().map(|page| page.named_page().or_else(|| on(page))).collect();
        let ids = self.ids_apart(pages, &of, None);
        for page in pages {
            if let Some(id) = ids.get(&page.id) {
                page.id = id.clone();
            }
        }
        for image in &mut images {
            if let Some(id) = image.scan.as_ref().and_then(|scan| ids.get(scan)) {
                image.scan = Some(id.clone());
            }
        }
    }

    /// This font with [`Font::part_scans`] done for `into`, which takes glyphs of it. `None` where nothing changes. `base` is the font both
    /// come from, where there is one.
    pub fn scans_apart(&self, into: &Font, base: Option<&Font>) -> Option<Font> {
        if self.scans.is_empty() || into.scans.is_empty() {
            return None;
        }
        let ids = into.ids_apart(&self.scans, &self.scanned(), base);
        if ids.is_empty() {
            return None;
        }
        let mut out = self.clone();
        let named = |glyph: &crate::Glyph| images(glyph).any(|(.., image)| image.scan.as_ref().is_some_and(|scan| ids.contains_key(scan)));
        let names: Vec<String> = self.glyphs.iter().filter(|glyph| named(glyph)).map(|glyph| glyph.name.clone()).collect();
        for page in Arc::make_mut(&mut out.scans) {
            if let Some(id) = ids.get(&page.id) {
                page.id = id.clone();
            }
        }
        for name in names {
            let Some(mut glyph) = out.glyphs.get_mut(&name) else { continue };
            for image in glyph.layers.iter_mut().flat_map(Layer::images_mut) {
                if let Some(id) = image.scan.as_ref().and_then(|scan| ids.get(scan)) {
                    image.scan = Some(id.clone());
                }
            }
        }
        Some(out)
    }

    /// The pages images lie on, by the ids of their records, each with the scan its first image names.
    fn on_images(&self) -> HashMap<&str, Option<(&str, u32)>> {
        let mut out: HashMap<&str, Option<(&str, u32)>> = HashMap::new();
        for (.., image) in self.glyphs.iter().flat_map(|glyph| images(glyph)) {
            let Some(id) = image.scan.as_deref() else { continue };
            let at = image.path.as_deref().map(|path| (path, image.page.unwrap_or(1)));
            let own = out.entry(id).or_insert(at);
            *own = own.or(at);
        }
        out
    }

    /// After glyphs of another font came in, whose pages are `from`: takes the pages their images lie on. A page this font has already stays
    /// as it is here, and an image whose page neither has lies on none. Where the same id can be another page there, [`Font::part_scans`]
    /// comes first.
    pub fn take_scans(&mut self, from: &[ScanPage]) {
        let sides = [LayerSide::Foreground, LayerSide::Background];
        let of = |glyph: &crate::Glyph, known: &[ScanPage]| -> Vec<String> {
            let images = glyph.layers.iter().flat_map(|layer| sides.iter().filter_map(|side| layer.image_on(*side)));
            images.filter_map(|image| image.scan.clone()).filter(|id| !known.iter().any(|page| page.id == *id)).collect()
        };
        let missing: std::collections::BTreeSet<String> = self.glyphs.iter().flat_map(|glyph| of(glyph, &self.scans)).collect();
        if missing.is_empty() {
            return;
        }
        let mut pages = Vec::clone(&self.scans);
        for id in &missing {
            let page = from.iter().find(|page| page.id == *id).cloned();
            let page = page.map(|page| ScanPage { work: page.work.filter(|work| !work.damaged), resting: false, ..page });
            pages.extend(page.filter(|page| !page.is_empty()));
        }
        let lost: Vec<String> = self.glyphs.iter().filter(|glyph| !of(glyph, &pages).is_empty()).map(|glyph| glyph.name.clone()).collect();
        for name in lost {
            let Some(mut glyph) = self.glyphs.get_mut(&name) else { continue };
            for image in glyph.layers.iter_mut().flat_map(Layer::images_mut) {
                if image.scan.as_ref().is_some_and(|id| !pages.iter().any(|page| page.id == *id)) {
                    (image.scan, image.own, image.at) = (None, Vec::new(), None);
                }
            }
        }
        if pages.len() != self.scans.len() {
            self.scans = Arc::new(pages);
            self.share_work();
        }
    }

    /// The pages without an image that the font keeps for their work. That is absent where its file cannot be read.
    pub fn pages_at_rest(&self) -> impl Iterator<Item = &ScanPage> {
        self.scans.iter().filter(|page| page.resting && page.file.is_some())
    }

    /// Takes the pages at rest of `from`, another state of this font, that were read together with one an image lies on here, and that
    /// this font has no record of, also where their scan lies elsewhere by now. Gives the places of their records.
    pub fn take_resting(&mut self, from: &Font) -> std::ops::Range<usize> {
        let end = self.scans.len();
        if from.pages_at_rest().next().is_none() {
            return end..end;
        }
        let used = self.on_images();
        let sets: HashSet<&str> =
            self.scans.iter().filter(|page| used.contains_key(page.id.as_str())).filter_map(|page| page.set.as_deref()).collect();
        let mut there: HashSet<PageOf> = self.scanned().into_iter().flatten().collect();
        let mut taken: HashSet<String> = self.scans.iter().map(|page| page.id.clone()).collect();
        let mut new = Vec::new();
        for page in from.pages_at_rest().filter(|page| page.set.as_deref().is_some_and(|set| sets.contains(set))) {
            let same = |own: &ScanPage| own.same_scan(page) || (own.id == page.id && !own.other_bytes(page));
            if !self.scans.iter().any(same) && page.named_page().is_some_and(|at| there.insert(at)) {
                let ids = std::iter::once(page.id.clone()).chain((2..).map(|n| format!("{}-{n}", page.id)));
                let id = ids.into_iter().find(|id| !taken.contains(id)).unwrap_or_default();
                taken.insert(id.clone());
                new.push(ScanPage { id, ..page.clone() });
            }
        }
        if !new.is_empty() {
            Arc::make_mut(&mut self.scans).extend(new);
        }
        end..self.scans.len()
    }

    /// The page each record of [`Font::scans`] is of. `None` for one that names no file and has no image.
    pub fn scanned(&self) -> Vec<Option<PageOf>> {
        if self.scans.is_empty() {
            return Vec::new();
        }
        let of = self.on_images();
        let on = |page: &ScanPage| of.get(page.id.as_str()).copied().flatten().map(|(file, page)| (plain_path(file).to_owned(), page));
        self.scans.iter().map(|page| page.named_page().or_else(|| on(page))).collect()
    }

    /// What Trace Pages keeps of each page.
    pub fn traced(&self) -> HashMap<PageOf, Traced> {
        let mut out: HashMap<PageOf, Traced> = HashMap::new();
        for (page, at) in self.scans.iter().zip(self.scanned()) {
            if let Some(at) = at.filter(|_| page.set.is_some() || page.work.is_some()) {
                let (own, now) = (out.entry(at).or_default(), page.traced());
                (own.set, own.work) = (own.set.take().or(now.set), own.work.take().or(now.work));
            }
        }
        out
    }

    /// Has all records of one page hold the same work and the same set: those of the first one that has some.
    pub fn share_work(&mut self) {
        if self.scans.len() > 1 && self.scans.iter().any(|page| page.set.is_some() || page.work.is_some()) {
            self.set_traced(&self.traced());
        }
    }

    /// Gives every record of each of the pages `all` what is there for it. Returns the pages the font has no record of.
    pub fn set_traced(&mut self, all: &HashMap<PageOf, Traced>) -> Vec<PageOf> {
        let of = self.scanned();
        let same = |page: &ScanPage, now: &Traced| {
            page.set == now.set
                && match (&page.work, &now.work) {
                    (Some(own), Some(work)) => Arc::ptr_eq(own, work),
                    (own, work) => own.is_none() && work.is_none(),
                }
        };
        let now = |at: &Option<PageOf>| at.as_ref().and_then(|at| all.get(at));
        let news: Vec<(usize, &Traced)> = (self.scans.iter().zip(&of).enumerate())
            .filter_map(|(n, (page, at))| now(at).filter(|now| !same(page, now)).map(|now| (n, now)))
            .collect();
        if !news.is_empty() {
            let pages = Arc::make_mut(&mut self.scans);
            for (n, now) in news {
                if let Some(page) = pages.get_mut(n) {
                    (page.set, page.work) = (now.set.clone(), now.work.clone());
                }
            }
        }
        let there: HashSet<&PageOf> = of.iter().flatten().collect();
        let mut missing: Vec<PageOf> = all.keys().filter(|at| !there.contains(at)).cloned().collect();
        missing.sort();
        missing
    }

    /// Has every image of the glyphs an edit changed hold what one of its layer can; `before` is the font it was made from.
    ///
    /// | The image | What becomes of it |
    /// |---|---|
    /// | is exported with its glyph ([`Layer::exports_image`]) | its mask becomes a crop; an error where it shows something a crop does not |
    /// | of any other layer | its crop becomes a mask, unless it has one |
    /// | has values of its own | it keeps those for an adjustment of its page with the same id and of the same kind |
    /// | lies on a page without adjustments | it lies on none |
    ///
    /// A page that lost its last image is forgotten ([`Font::drop_unused_scans`]).
    pub fn settle_scans(&mut self, before: &Font) -> Result<(), String> {
        let there = |page: &ScanPage, one: &Adjustment| {
            let now = self.scans.iter().find(|now| now.id == page.id);
            now.and_then(|now| now.adjustment(one.id)).is_some_and(|now| now.kind.same_kind(&one.kind))
        };
        // An adjustment that is gone can have values in glyphs the edit left alone.
        let all = !Arc::ptr_eq(&self.scans, &before.scans) && before.scans.iter().any(|page| page.adjustments.iter().any(|one| !there(page, one)));
        let pages = |glyph: &crate::Glyph| -> Vec<String> { images(glyph).filter_map(|(.., image)| image.scan.clone()).collect() };
        let mut settled = Vec::new();
        let mut settle = |glyph: &crate::Glyph| -> Result<(), String> {
            for (at, layer, side, image) in images(glyph) {
                let now = self.settled(layer, image).map_err(|why| format!("glyph `{}` layer `{}`: {why}", glyph.name, layer.id))?;
                settled.extend(now.map(|now| (glyph.name.clone(), at, side, now)));
            }
            Ok(())
        };
        let resting: HashSet<&str> = self.scans.iter().filter(|page| page.resting).map(|page| page.id.as_str()).collect();
        // Whether a page lost an image, or one at rest got one.
        let mut left = false;
        for (glyph, was) in self.glyphs.changed_since(&before.glyphs) {
            if !self.scans.is_empty() {
                let now = pages(glyph);
                left |= was.is_some_and(|was| pages(was).iter().any(|page| !now.contains(page)));
                left |= now.iter().any(|page| resting.contains(page.as_str()));
            }
            if !all {
                settle(glyph)?;
            }
        }
        if all {
            self.glyphs.iter().try_for_each(|glyph| settle(glyph))?;
        }
        // A glyph that is gone took its images along.
        left |= !self.scans.is_empty() && self.glyphs.gone_since(&before.glyphs).any(|was| !pages(was).is_empty());
        for (name, at, side, now) in settled {
            if let Some(mut glyph) = self.glyphs.get_mut(&name)
                && let Some(image) = glyph.layers.get_mut(at).and_then(|layer| layer.image_on_mut(side))
            {
                *image = now;
            }
        }
        if left {
            self.drop_unused_scans();
        }
        Ok(())
    }

    /// `image` of `layer` as [`Font::settle_scans`] leaves it; `None` where that is as it is.
    fn settled(&self, layer: &Layer, image: &Image) -> Result<Option<Image>, String> {
        if image.crop.is_none() && image.mask.is_none() && image.scan.is_none() && image.own.is_empty() && image.pivot.is_none() && image.at.is_none()
        {
            return Ok(None);
        }
        let mut now = image.clone();
        if layer.exports_image() {
            if self.adjustments_of(image).iter().any(|one| !one.hidden) {
                return Err("its image has adjustments, which an exported image cannot have".into());
            }
            if let Some(mask) = now.mask.take() {
                let shows = mask.outline().is_some();
                now.crop = if shows { Some(mask.as_crop(&image.transform).ok_or("the mask of its image is no rectangle")?) } else { None };
            }
            (now.scan, now.own, now.pivot, now.at) = (None, Vec::new(), None, None);
        } else {
            if let Some(crop) = now.crop {
                now.mask = now.mask.or_else(|| Mask::of_crop(crop, &now.transform));
                now.crop = now.crop.filter(|_| now.mask.is_none());
            }
            let page = self.scan_of(image);
            now.own.retain(|own| page.and_then(|page| page.adjustment(own.id)).is_some_and(|one| one.kind.same_kind(&own.kind)));
            now.scan = now.scan.filter(|_| page.is_some());
            now.at = now.at.filter(|_| page.is_some());
        }
        Ok((now != *image).then_some(now))
    }

    /// Forgets the pages no image lies on. One at rest stays while an image lies on a page of its set, and is at rest no more when one
    /// lies on itself.
    pub fn drop_unused_scans(&mut self) {
        if self.scans.is_empty() {
            return;
        }
        if self.scans.iter().any(|page| page.resting) {
            self.share_work();
        }
        let used = self.on_images();
        if self.scans.iter().all(|page| !page.resting && used.contains_key(page.id.as_str())) {
            return;
        }
        let of = self.scanned();
        let on_images = || self.scans.iter().zip(&of).filter(|(page, _)| used.contains_key(page.id.as_str()));
        let sets: HashSet<&str> = on_images().filter_map(|(page, _)| page.set.as_deref()).collect();
        let mut there: HashSet<&PageOf> = on_images().filter_map(|(_, at)| at.as_ref()).collect();
        // The pages at rest that got finished pictures. The images on any other are the scan itself, and name it.
        let resting: HashMap<&str, Option<PageOf>> = self.pages_at_rest().map(|page| (page.id.as_str(), page.named_page())).collect();
        let picture = |image: &Image| {
            let id = image.scan.as_ref()?;
            resting.get(id.as_str()).is_some_and(|scan| image.page_of() != *scan).then(|| id.clone())
        };
        let pictures: HashSet<String> = self.glyphs.iter().flat_map(|glyph| images(glyph)).filter_map(|(.., image)| picture(image)).collect();
        let mut kept = Vec::with_capacity(self.scans.len());
        for (page, at) in self.scans.iter().zip(&of) {
            match used.get(page.id.as_str()) {
                Some(_) if page.resting => {
                    let (file, number) = if pictures.contains(&page.id) { (page.file.clone(), page.page) } else { (None, None) };
                    kept.push(ScanPage { file, page: number, resting: false, ..page.clone() });
                }
                Some(_) => kept.push(page.clone()),
                None => {
                    let rests = page.resting && page.set.as_deref().is_some_and(|set| sets.contains(set));
                    if rests && at.as_ref().is_some_and(|at| there.insert(at)) {
                        kept.push(page.clone());
                    }
                }
            }
        }
        if kept != *self.scans {
            self.scans = Arc::new(kept);
        }
    }

    /// Forgets the work on pages that could not be read, and gives the ids of those pages.
    pub fn take_damaged_work(&mut self) -> Vec<String> {
        let damaged = |page: &ScanPage| page.work.as_ref().is_some_and(|work| work.damaged);
        let ids: Vec<String> = self.scans.iter().filter(|page| damaged(page)).map(|page| page.id.clone()).collect();
        if !ids.is_empty() {
            let pages = Arc::make_mut(&mut self.scans);
            pages.retain(|page| !(page.resting && damaged(page)));
            pages.iter_mut().filter(|page| damaged(page)).for_each(|page| page.work = None);
        }
        ids
    }

    /// The page `image` lies on, when the font has a record of it.
    pub fn scan_of(&self, image: &Image) -> Option<&ScanPage> {
        let id = image.scan.as_deref()?;
        self.scans.iter().find(|page| page.id == id)
    }

    /// The adjustments of `image` as they count for it, hidden ones included: those of its page, with its own values where it has
    /// some. The first one applied comes first.
    pub fn adjustments_of(&self, image: &Image) -> Vec<Adjustment> {
        let Some(page) = self.scan_of(image) else { return Vec::new() };
        page.adjustments
            .iter()
            .map(|one| image.own.iter().find(|own| own.id == one.id && own.kind.same_kind(&one.kind)).unwrap_or(one).clone())
            .collect()
    }
}

/// The images of `glyph`, each with the place of its layer, the layer and the side.
fn images(glyph: &crate::Glyph) -> impl Iterator<Item = (usize, &Layer, LayerSide, &Image)> {
    let sides = [LayerSide::Foreground, LayerSide::Background];
    glyph
        .layers
        .iter()
        .enumerate()
        .flat_map(move |(at, layer)| sides.into_iter().filter_map(move |side| Some((at, layer, side, layer.image_on(side)?))))
}

/// A path as two of them are compared.
pub fn plain_path(path: &str) -> &str {
    path.strip_prefix("./").unwrap_or(path)
}

/// Writes the pages, the work on each of them once: with the first of its records. [`Font::share_work`] gives it to the others again.
pub(crate) fn write_scans<S: serde::Serializer>(pages: &[ScanPage], to: S) -> Result<S::Ok, S::Error> {
    to.collect_seq(written_once(pages))
}

/// The pages, each work with the first of its records alone.
pub fn written_once(pages: &[ScanPage]) -> impl Iterator<Item = std::borrow::Cow<'_, ScanPage>> {
    let mut written = HashSet::new();
    pages.iter().map(move |page| match &page.work {
        Some(work) if !written.insert(Arc::as_ptr(work)) => std::borrow::Cow::Owned(ScanPage { work: None, ..page.clone() }),
        _ => std::borrow::Cow::Borrowed(page),
    })
}

/// What [`crate::Font::check`] asks of the pages.
pub(crate) fn check_scans(pages: &[ScanPage]) -> Result<(), String> {
    if pages.len() > MAX_SCANS {
        return Err(format!("more than {MAX_SCANS} pages have adjustments"));
    }
    let mut ids = HashSet::with_capacity(pages.len());
    for page in pages {
        if page.id.is_empty() || page.id.len() > crate::MAX_NAME_LEN || !ids.insert(page.id.as_str()) {
            return Err("a page with adjustments has no id of its own".into());
        }
        if page.page == Some(0) || page.file.as_deref() == Some("") {
            return Err("a page of a scan names no file or no page".into());
        }
        if page.set.as_ref().is_some_and(|set| set.is_empty() || set.len() > crate::MAX_NAME_LEN) {
            return Err("the pages a page was read together with have no label, or a long one".into());
        }
        check_adjustments(&page.adjustments)?;
        if let Some(work) = page.work.as_ref().filter(|work| !work.damaged) {
            work.check().map_err(|why| format!("the work on a page in Trace Pages: {why}"))?;
        }
    }
    Ok(())
}

fn check_adjustments(list: &[Adjustment]) -> Result<(), String> {
    if list.len() > MAX_ADJUSTMENTS {
        return Err(format!("a page has more than {MAX_ADJUSTMENTS} adjustments"));
    }
    for (at, one) in list.iter().enumerate() {
        if list.iter().skip(at + 1).any(|other| other.id == one.id) {
            return Err("two adjustments of a page have one id".into());
        }
        one.kind.check()?;
    }
    Ok(())
}

/// What [`crate::Font::check_glyph`] asks of an image beside its placement. The shapes of the mask are checked as those of a layer are.
pub(crate) fn check_image(image: &Image) -> Result<(), String> {
    check_adjustments(&image.own)?;
    if image.pivot.is_some_and(|(x, y)| !(in_range(x) && in_range(y))) {
        return Err("the middle of an image is not a number or is out of range".into());
    }
    if image.page == Some(0) {
        return Err("the pages of a file count from 1".into());
    }
    let Some(mask) = &image.mask else { return Ok(()) };
    if image.path.is_none() {
        return Err("there is no image to mask".into());
    }
    if mask.none != NoParts::default() || mask.shapes.iter().any(|shape| !matches!(shape, Shape::Path(_))) {
        return Err("a mask holds paths only".into());
    }
    let nodes: usize = mask.shapes.iter().map(|shape| if let Shape::Path(path) = shape { path.nodes.len() } else { 0 }).sum();
    if nodes > MAX_MASK_NODES {
        return Err(format!("a mask has more than {MAX_MASK_NODES} nodes"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_crop_comes_back_from_its_mask_however_the_image_is_placed() {
        let crop = [12.0, 7.5, 140.0, 160.0];
        let placed = [
            Transform::Decomposed { pos: (106.0, -89.0), scale: (0.9, 0.8), angle: 3.0, slant: (0.0, 0.0) },
            Transform::Decomposed { pos: (0.1, 0.2), scale: (-0.3, 0.3), angle: 0.0, slant: (4.0, 0.0) },
            Transform::Matrix([0.0, 0.24, -0.24, 0.0, 300.0, 10.0]),
        ];
        for transform in placed {
            let mask = Mask::of_crop(crop, &transform).unwrap();
            assert_eq!(mask.as_crop(&transform), Some(crop), "{transform:?}");
            // Moved with its image it is the same part of it.
            let mut image = Image { path: Some("a.png".into()), transform, mask: Some(mask), ..Image::default() };
            image.place(Transform::Matrix([0.5, 0.1, -0.1, 0.7, 40.0, 3.0]));
            assert_eq!(image.mask.as_ref().unwrap().as_crop(&image.transform), Some(crop), "{transform:?}");
        }
        let mut other = Mask::of_crop(crop, &Transform::default()).unwrap();
        if let Shape::Path(path) = &mut other.shapes[0] {
            path.nodes[1].x += 1.0;
        }
        assert_eq!(other.as_crop(&Transform::default()), None, "a corner was moved");
    }

    /// Turns red when a pasted letter shows another adjustment with its own values because the two have one id.
    #[test]
    fn own_values_stay_only_with_an_adjustment_of_their_kind() {
        let levels = |black| AdjustmentKind::Levels { black, white: 1.0 };
        let one = |id, kind| Adjustment { id, hidden: false, kind };
        let font = |kinds: [AdjustmentKind; 2], own: Vec<Adjustment>| {
            let mut layer = Layer::new("m01", 500.0);
            layer.info.image = Some(Image { path: Some("page.png".into()), scan: Some("page".into()), own, ..Image::default() });
            let mut glyph = crate::Glyph::new("a");
            glyph.layers.push(layer);
            let page = ScanPage { id: "page".into(), adjustments: vec![one(1, kinds[0]), one(2, kinds[1])], ..ScanPage::default() };
            Font { glyphs: crate::GlyphTable::from_glyphs(vec![Arc::new(glyph)]), scans: Arc::new(vec![page]), ..Font::new("Scans") }
        };
        let own = |font: &Font| font.glyph("a").unwrap().layers[0].info.image.as_ref().unwrap().own.iter().map(|own| own.id).collect::<Vec<_>>();
        let before = font([AdjustmentKind::Invert, levels(0.1)], Vec::new());
        // The letter comes from a font in which the first one is Levels.
        let mut now = Font { glyphs: font([levels(0.0); 2], vec![one(1, levels(0.3)), one(2, levels(0.4))]).glyphs, ..before.clone() };
        now.settle_scans(&before).unwrap();
        assert_eq!(own(&now), [2]);
        // The page loses the one the letter has a value for, and the edit leaves the letter alone.
        let before = now;
        let mut now = before.clone();
        Arc::make_mut(&mut now.scans)[0].adjustments.pop();
        now.settle_scans(&before).unwrap();
        assert!(own(&now).is_empty());
    }
}
