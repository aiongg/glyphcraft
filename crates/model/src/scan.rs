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
    /// ([`Font::drop_unused_scans`]). Else they name it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// The page of a PDF that `file` is, from 1; the first one where there is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<u32>,
    /// The first one applied comes first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub adjustments: Vec<Adjustment>,
    /// What was done with it in Trace Pages.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "crate::page_work::lenient")]
    pub work: Option<std::sync::Arc<crate::PageWork>>,
}

impl ScanPage {
    /// Whether it says nothing of its page.
    pub fn is_empty(&self) -> bool {
        self.adjustments.is_empty() && self.work.is_none()
    }

    pub fn adjustment(&self, id: u32) -> Option<&Adjustment> {
        self.adjustments.iter().find(|one| one.id == id)
    }

    /// Whether both name their scan, and not the same page of the same one.
    fn is_of_another(&self, other: &ScanPage) -> bool {
        let (Some(own), Some(file)) = (&self.file, &other.file) else { return false };
        plain_path(own) != plain_path(file) || self.page.unwrap_or(1) != other.page.unwrap_or(1)
    }

    /// The label of the pages it was read together with.
    fn set(&self) -> Option<&str> {
        self.work.as_ref().filter(|work| !work.damaged)?.set.as_deref()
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

    /// The ids that those of `from`, pages of another font, need here, where a page of another scan has theirs: that of the record this
    /// font has of their page, else a free one.
    fn ids_apart(&self, from: &[ScanPage]) -> std::collections::HashMap<String, String> {
        let clashes = |page: &&ScanPage| self.scans.iter().any(|own| own.id == page.id && own.is_of_another(page));
        let mut taken: std::collections::HashSet<String> = self.scans.iter().chain(from).map(|page| page.id.clone()).collect();
        let mut out = std::collections::HashMap::new();
        for page in from.iter().filter(clashes) {
            let known = self.scans.iter().find(|own| own.file.is_some() && !own.is_of_another(page)).map(|own| own.id.clone());
            let id = known.or_else(|| (2..).map(|n| format!("{}-{n}", page.id)).find(|id| !taken.contains(id))).unwrap_or_default();
            taken.insert(id.clone());
            out.insert(page.id.clone(), id);
        }
        out
    }

    /// Before `layers` of another font come in, whose pages are `pages`: gives those pages ids of their own where this font has a page of
    /// another scan under theirs, and the images on them with it. The scans of `pages` are told as this font tells its own.
    pub fn part_scans<'l>(&self, pages: &mut [ScanPage], layers: impl Iterator<Item = &'l mut Layer>) {
        let ids = self.ids_apart(pages);
        if ids.is_empty() {
            return;
        }
        for page in pages {
            if let Some(id) = ids.get(&page.id) {
                page.id = id.clone();
            }
        }
        for image in layers.flat_map(Layer::images_mut) {
            if let Some(id) = image.scan.as_ref().and_then(|scan| ids.get(scan)) {
                image.scan = Some(id.clone());
            }
        }
    }

    /// This font with [`Font::part_scans`] done for `into`, which takes glyphs of it. `None` where nothing changes.
    pub fn scans_apart(&self, into: &Font) -> Option<Font> {
        let ids = into.ids_apart(&self.scans);
        if ids.is_empty() {
            return None;
        }
        let mut out = self.clone();
        let named = |glyph: &crate::Glyph| images(glyph).any(|(.., image)| image.scan.as_ref().is_some_and(|scan| ids.contains_key(scan)));
        let names: Vec<String> = self.glyphs.iter().filter(|glyph| named(glyph)).map(|glyph| glyph.name.clone()).collect();
        for page in std::sync::Arc::make_mut(&mut out.scans) {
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

    /// The records with work that no image lies on.
    pub fn pages_at_rest(&self) -> Vec<&ScanPage> {
        let rests = |page: &&ScanPage| page.file.is_some() && page.work.is_some();
        if !self.scans.iter().any(|page| rests(&page)) {
            return Vec::new();
        }
        let used = self.used_scans();
        self.scans.iter().filter(rests).filter(|page| !used.contains(page.id.as_str())).collect()
    }

    /// The ids of pages that images name.
    fn used_scans(&self) -> std::collections::HashSet<&str> {
        self.glyphs.iter().flat_map(|glyph| images(glyph)).filter_map(|(.., image)| image.scan.as_deref()).collect()
    }

    /// After glyphs of another font came in, whose pages are `from`: takes the pages their images lie on, and those at rest that were read
    /// together with them. A page this font has already stays as it is here, and an image whose page neither has lies on none. Where the
    /// same id can be another page there, [`Font::part_scans`] comes first.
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
            let page = page.map(|page| ScanPage { work: page.work.filter(|work| !work.damaged), ..page });
            pages.extend(page.filter(|page| !page.is_empty()));
        }
        let sets: std::collections::HashSet<String> = pages.iter().skip(self.scans.len()).filter_map(ScanPage::set).map(str::to_owned).collect();
        if !sets.is_empty() {
            let own: std::collections::HashSet<(String, u32)> = self.scanned().into_iter().flatten().collect();
            for page in from.iter().filter(|page| page.set().is_some_and(|set| sets.contains(set))) {
                let Some(file) = page.file.as_deref() else { continue };
                let is_there = |one: &ScanPage| one.id == page.id || (one.file.is_some() && !one.is_of_another(page));
                if !pages.iter().any(is_there) && !own.contains(&(plain_path(file).to_owned(), page.page.unwrap_or(1))) {
                    pages.push(page.clone());
                }
            }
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
            self.scans = std::sync::Arc::new(pages);
            self.share_work();
        }
    }

    /// The file and the page each record of [`Font::scans`] is of. `None` for one that names no file and has no image.
    fn scanned(&self) -> Vec<Option<(String, u32)>> {
        let mut of: std::collections::HashMap<&str, (&str, u32)> = std::collections::HashMap::new();
        for (.., image) in self.glyphs.iter().flat_map(|glyph| images(glyph)) {
            if let (Some(id), Some(path)) = (image.scan.as_deref(), image.path.as_deref()) {
                of.entry(id).or_insert((path, image.page.unwrap_or(1)));
            }
        }
        let mut out = Vec::with_capacity(self.scans.len());
        for page in self.scans.iter() {
            let at = match &page.file {
                Some(file) => Some((file.as_str(), page.page.unwrap_or(1))),
                None => of.get(page.id.as_str()).copied(),
            };
            out.push(at.map(|(file, page)| (plain_path(file).to_owned(), page)));
        }
        out
    }

    /// Has all records of one page hold the same work: that of the first one that has some.
    pub fn share_work(&mut self) {
        if self.scans.len() < 2 || self.scans.iter().all(|page| page.work.is_none()) {
            return;
        }
        let of = self.scanned();
        let mut first = std::collections::HashMap::new();
        for (page, at) in self.scans.iter().zip(&of) {
            if let (Some(at), Some(work)) = (at, &page.work) {
                first.entry(at).or_insert_with(|| std::sync::Arc::clone(work));
            }
        }
        let works: Vec<_> = of.iter().map(|at| first.get(at.as_ref()?).cloned()).collect();
        self.set_works(works);
    }

    /// Gives every record of the page `page` of `file` this work. False where the font has none.
    pub fn set_work(&mut self, file: &str, page: u32, work: &std::sync::Arc<crate::PageWork>) -> bool {
        let here = |at: &Option<(String, u32)>| at.as_ref().is_some_and(|(own, number)| own == plain_path(file) && *number == page);
        let works: Vec<_> = self.scanned().iter().map(|at| here(at).then(|| std::sync::Arc::clone(work))).collect();
        let any = works.iter().any(Option::is_some);
        self.set_works(works);
        any
    }

    /// Puts each work into the record at its place; `None` leaves that one as it is.
    fn set_works(&mut self, works: Vec<Option<std::sync::Arc<crate::PageWork>>>) {
        let new = |page: &ScanPage, work: &Option<std::sync::Arc<crate::PageWork>>| match (work, &page.work) {
            (Some(work), Some(own)) => !std::sync::Arc::ptr_eq(work, own),
            (work, None) => work.is_some(),
            (None, _) => false,
        };
        if self.scans.iter().zip(&works).any(|(page, work)| new(page, work)) {
            let pages = std::sync::Arc::make_mut(&mut self.scans).iter_mut().zip(works);
            pages.filter(|(_, work)| work.is_some()).for_each(|(page, work)| page.work = work);
        }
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
    /// A page that lost its last image is forgotten, unless it was read together with one that has an image ([`Font::drop_unused_scans`]).
    pub fn settle_scans(&mut self, before: &Font) -> Result<(), String> {
        let there = |page: &ScanPage, one: &Adjustment| {
            let now = self.scans.iter().find(|now| now.id == page.id);
            now.and_then(|now| now.adjustment(one.id)).is_some_and(|now| now.kind.same_kind(&one.kind))
        };
        // An adjustment that is gone can have values in glyphs the edit left alone.
        let all = !std::sync::Arc::ptr_eq(&self.scans, &before.scans)
            && before.scans.iter().any(|page| page.adjustments.iter().any(|one| !there(page, one)));
        let pages = |glyph: &crate::Glyph| -> Vec<String> { images(glyph).filter_map(|(.., image)| image.scan.clone()).collect() };
        let mut settled = Vec::new();
        let mut settle = |glyph: &crate::Glyph| -> Result<(), String> {
            for (at, layer, side, image) in images(glyph) {
                let now = self.settled(layer, image).map_err(|why| format!("glyph `{}` layer `{}`: {why}", glyph.name, layer.id))?;
                settled.extend(now.map(|now| (glyph.name.clone(), at, side, now)));
            }
            Ok(())
        };
        let mut left = false;
        for (glyph, was) in self.glyphs.changed_since(&before.glyphs) {
            if let Some(was) = was.filter(|_| !self.scans.is_empty()) {
                let now = pages(glyph);
                left |= pages(was).iter().any(|page| !now.contains(page));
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
            self.name_scans(before);
            self.drop_unused_scans();
        }
        Ok(())
    }

    /// Has the records with work that lost their last image since `before` name their scan.
    fn name_scans(&mut self, before: &Font) {
        if self.scans.iter().all(|page| page.work.is_none() || page.file.is_some()) {
            return;
        }
        let was: std::collections::HashMap<&str, (String, u32)> =
            before.scans.iter().zip(before.scanned()).filter_map(|(page, at)| Some((page.id.as_str(), at?))).collect();
        let now = self.scanned();
        let lost = self.scans.iter().zip(&now).enumerate().filter(|(_, (page, at))| at.is_none() && page.work.is_some());
        let lost: Vec<(usize, (String, u32))> = lost.filter_map(|(n, (page, _))| Some((n, was.get(page.id.as_str())?.clone()))).collect();
        if lost.is_empty() {
            return;
        }
        let pages = std::sync::Arc::make_mut(&mut self.scans);
        for (n, (file, number)) in lost {
            if let Some(page) = pages.get_mut(n) {
                (page.file, page.page) = (Some(file), Some(number).filter(|number| *number > 1));
            }
        }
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

    /// Forgets the pages no image lies on. The work on one that was read together with a page that has an image stays, in one record: their
    /// letters have common averages, and the pages are opened together.
    pub fn drop_unused_scans(&mut self) {
        if self.scans.is_empty() {
            return;
        }
        let used = self.used_scans();
        let is_used = |page: &ScanPage| used.contains(page.id.as_str());
        if self.scans.iter().all(is_used) {
            return;
        }
        let of = self.scanned();
        let on_images = || self.scans.iter().zip(&of).filter(|(page, _)| is_used(page));
        let sets: std::collections::HashSet<&str> = on_images().filter_map(|(page, _)| page.set()).collect();
        let mut there: std::collections::HashSet<&(String, u32)> = on_images().filter_map(|(_, at)| at.as_ref()).collect();
        let mut kept = Vec::with_capacity(self.scans.len());
        for (page, at) in self.scans.iter().zip(&of) {
            let of_a_set = || page.file.is_some() && page.set().is_some_and(|set| sets.contains(set));
            if is_used(page) || (of_a_set() && at.as_ref().is_some_and(|at| there.insert(at))) {
                kept.push(page.clone());
            }
        }
        if kept.len() != self.scans.len() {
            self.scans = std::sync::Arc::new(kept);
        }
    }

    /// Forgets the work on pages that could not be read, and gives the ids of those pages.
    pub fn take_damaged_work(&mut self) -> Vec<String> {
        let damaged = |page: &ScanPage| page.work.as_ref().is_some_and(|work| work.damaged);
        let ids: Vec<String> = self.scans.iter().filter(|page| damaged(page)).map(|page| page.id.clone()).collect();
        if !ids.is_empty() {
            std::sync::Arc::make_mut(&mut self.scans).iter_mut().filter(|page| damaged(page)).for_each(|page| page.work = None);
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
    let mut written = std::collections::HashSet::new();
    pages.iter().map(move |page| match &page.work {
        Some(work) if !written.insert(std::sync::Arc::as_ptr(work)) => std::borrow::Cow::Owned(ScanPage { work: None, ..page.clone() }),
        _ => std::borrow::Cow::Borrowed(page),
    })
}

/// What [`crate::Font::check`] asks of the pages.
pub(crate) fn check_scans(pages: &[ScanPage]) -> Result<(), String> {
    if pages.len() > MAX_SCANS {
        return Err(format!("more than {MAX_SCANS} pages have adjustments"));
    }
    let mut ids = std::collections::HashSet::with_capacity(pages.len());
    for page in pages {
        if page.id.is_empty() || page.id.len() > crate::MAX_NAME_LEN || !ids.insert(page.id.as_str()) {
            return Err("a page with adjustments has no id of its own".into());
        }
        if page.page == Some(0) || page.file.as_deref() == Some("") {
            return Err("a page of a scan names no file or no page".into());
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
            Font {
                glyphs: crate::GlyphTable::from_glyphs(vec![std::sync::Arc::new(glyph)]),
                scans: std::sync::Arc::new(vec![page]),
                ..Font::new("Scans")
            }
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
        std::sync::Arc::make_mut(&mut now.scans)[0].adjustments.pop();
        now.settle_scans(&before).unwrap();
        assert!(own(&now).is_empty());
    }
}
