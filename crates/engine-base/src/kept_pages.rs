//! The pages of scans whose work in Trace Pages the font keeps ([`PageWork`]), and the letters on them.
//!
//! | The font | Where the work is |
//! |---|---|
//! | has masks and adjustments | the record of the page that the image names ([`glyphcraft_model::ScanPage::work`]) |
//! | was read from a `.glyphs` or UFO, which has finished pictures instead | under [`KEY`] in the font's user data |
//!
//! Under the key stands a text, a list with a page each: its file, told as the paths of images are, its page, the work, and for each
//! glyph the file name of its picture with the place of the letter on the page. A save writes it anew ([`gather`], [`write`]) from what
//! the glyphs show, so the work on a page goes with its last letter.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use glyphcraft_geom::Point;
use glyphcraft_model::plist::Value as Plist;
use glyphcraft_model::{At, Font, Image, LayerSide, PageWork, share};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::links::Linked;

pub const KEY: &str = "com.glyphcraft.tracedPages";
/// Most bytes of the text, and most pages in it.
const MAX_TEXT: usize = 64 << 20;
const MAX_PAGES: usize = 10_000;
const SIDES: [LayerSide; 2] = [LayerSide::Foreground, LayerSide::Background];

#[derive(Clone, Debug, PartialEq)]
pub struct KeptPage {
    /// The scan, as the font names it.
    pub file: String,
    /// From 1.
    pub page: u32,
    pub work: Arc<PageWork>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Entry {
    file: String,
    #[serde(default = "first", skip_serializing_if = "is_first")]
    page: u32,
    glyphs: BTreeMap<String, Vec<Picture>>,
    work: Arc<PageWork>,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct Picture {
    picture: String,
    /// The letter on the scan, as shares of its width and height.
    #[serde(flatten, default, skip_serializing_if = "Option::is_none")]
    at: Option<At>,
}

fn first() -> u32 {
    1
}

fn is_first(page: &u32) -> bool {
    *page == 1
}

impl Entry {
    fn page(&self) -> KeptPage {
        KeptPage { file: self.file.clone(), page: self.page, work: Arc::clone(&self.work) }
    }
}

fn text(font: &Font) -> Option<&str> {
    font.info.user_data.get(KEY)?.as_str()
}

/// The pages of a text, and whether some of it could not be read.
fn read(text: &str) -> (Vec<Entry>, bool) {
    let list = if text.len() > MAX_TEXT { None } else { serde_json::from_str::<Vec<Value>>(text).ok() };
    let Some(list) = list else { return (Vec::new(), true) };
    let count = list.len();
    let good = |entry: &Entry| entry.page > 0 && !entry.file.is_empty() && entry.work.check().is_ok();
    let pages: Vec<Entry> = list.into_iter().take(MAX_PAGES).filter_map(|one| serde_json::from_value(one).ok()).filter(good).collect();
    let lost = pages.len() != count;
    (pages, lost)
}

/// The pages under the key. The last text is kept as it was read: a menu asks again and again.
fn entries(font: &Font) -> Arc<Vec<Entry>> {
    thread_local! {
        static LAST: RefCell<Option<(String, Arc<Vec<Entry>>)>> = const { RefCell::new(None) };
    }
    let Some(text) = text(font) else { return Arc::default() };
    LAST.with_borrow_mut(|last| match last {
        Some((own, pages)) if own == text => Arc::clone(pages),
        _ => {
            let pages = Arc::new(read(text).0);
            *last = Some((text.to_owned(), Arc::clone(&pages)));
            pages
        }
    })
}

fn put(font: &mut Font, pages: &[Entry]) {
    let text = if pages.is_empty() { None } else { serde_json::to_string(pages).ok() };
    if text.as_deref() == self::text(font) && text.is_some() {
        return;
    }
    if text.is_none() && font.info.user_data.get(KEY).is_none() {
        return;
    }
    let user = &mut Arc::make_mut(&mut font.info).user_data.0;
    match text {
        Some(text) => drop(user.insert(KEY, Plist::String(text.as_str().into()))),
        None => user.entries.retain(|(key, _)| key.as_str() != KEY),
    }
}

/// Takes what is damaged or beyond the limits out of a font that was just read, and says so.
pub fn take_damaged(font: &mut Font, warnings: &mut Vec<String>) {
    let Some(held) = font.info.user_data.get(KEY) else { return };
    let (pages, lost) = held.as_str().map_or_else(|| (Vec::new(), true), read);
    if lost {
        put(font, &pages);
        warnings.push("the work on a page in Trace Pages was damaged and is left out".to_owned());
    }
}

fn file_name(path: &str) -> &str {
    Path::new(path).file_name().and_then(|name| name.to_str()).unwrap_or(path)
}

/// Where the letter in front of `image` is on its scan: what the page is straightened around, or the middle of its mask.
fn place(image: &Image) -> Option<At> {
    let (width, height) = Linked::of(image)?.size?;
    let to_font = image.transform.affine();
    if !to_font.is_finite() || !(to_font.determinant().abs() > 1e-18) {
        return None;
    }
    let at = match image.pivot {
        Some(at) => Point::from(at),
        None => glyphcraft_geom::Shape::bounding_box(&image.shown_outline()?).center(),
    };
    let at = to_font.inverse() * at;
    let (x, y) = (share(at.x, width), share(height - at.y, height));
    ((0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y)).then_some(At { x, y })
}

/// The page an image of `glyph` lies on, when the font keeps the work on it, and where the letter is on that page.
pub fn of_image(font: &Font, glyph: &str, image: &Image) -> Option<(KeptPage, Option<At>)> {
    let path = image.path.as_deref()?;
    if let Some(work) = font.scan_of(image).and_then(|page| page.work.as_ref()) {
        let page = KeptPage { file: path.to_owned(), page: image.page.unwrap_or(1), work: Arc::clone(work) };
        return Some((page, place(image)));
    }
    font.info.user_data.get(KEY)?;
    let (pages, name) = (entries(font), file_name(path));
    let of = |picture: &&Picture| picture.picture == name;
    // A glyph that was renamed or copied still shows the picture.
    let own = pages.iter().find_map(|page| Some((page, page.glyphs.get(glyph)?.iter().find(of)?)));
    let (page, picture) = own.or_else(|| pages.iter().find_map(|page| Some((page, page.glyphs.values().flatten().find(of)?))))?;
    Some((page.page(), picture.at))
}

/// An image on a page: its glyph, the id of its layer, and the side.
type Spot = (String, String, LayerSide);

/// The images that lie on a page whose work the font keeps.
fn spots(font: &Font) -> Vec<(Spot, KeptPage, Option<At>)> {
    if font.scans.iter().all(|page| page.work.is_none()) && font.info.user_data.get(KEY).is_none() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for glyph in font.glyphs.iter() {
        for layer in &glyph.layers {
            for (side, image) in SIDES.into_iter().filter_map(|side| Some((side, layer.image_on(side)?))) {
                if let Some((page, at)) = of_image(font, &glyph.name, image) {
                    out.push(((glyph.name.clone(), layer.id.clone(), side), page, at));
                }
            }
        }
    }
    out
}

fn is_same(one: &KeptPage, other: &KeptPage) -> bool {
    one.page == other.page && one.file == other.file && (Arc::ptr_eq(&one.work, &other.work) || one.work == other.work)
}

/// Every page whose work the font keeps and that a letter still lies on, with the names of its glyphs.
pub fn all(font: &Font) -> Vec<(KeptPage, Vec<String>)> {
    let mut out: Vec<(KeptPage, Vec<String>)> = Vec::new();
    for ((glyph, ..), page, _) in spots(font) {
        match out.iter_mut().find(|(own, _)| is_same(own, &page)) {
            Some((_, glyphs)) if glyphs.last() == Some(&glyph) => {}
            Some((_, glyphs)) => glyphs.push(glyph),
            None => out.push((page, vec![glyph])),
        }
    }
    out
}

/// What [`write`] puts into the font once its pictures have their names.
pub struct Gathered(Vec<(Spot, KeptPage, Option<At>)>);

/// Notes which images lie on which pages, before finished pictures take their place. With `native`, for a file that holds the records of
/// pages, only the images without such a record.
pub fn gather(font: &Font, native: bool) -> Gathered {
    let recorded = |(glyph, layer, side): &Spot| {
        let layer = font.glyph(glyph).and_then(|glyph| glyph.layers.iter().find(|own| own.id == *layer));
        layer.and_then(|layer| layer.image_on(*side)).and_then(|image| font.scan_of(image)).is_some_and(|page| page.work.is_some())
    };
    Gathered(spots(font).into_iter().filter(|(spot, ..)| !(native && recorded(spot))).collect())
}

/// Writes the pages under the key, each with the pictures its letters show now.
pub fn write(font: &mut Font, gathered: Gathered) {
    let mut pages: Vec<(KeptPage, Entry)> = Vec::new();
    for ((glyph, layer, side), page, at) in gathered.0 {
        let image = font.glyph(&glyph).and_then(|glyph| glyph.layers.iter().find(|own| own.id == layer)?.image_on(side));
        let Some(path) = image.and_then(|image| image.path.as_deref()) else { continue };
        let picture = Picture { picture: file_name(path).to_owned(), at };
        let entry = match pages.iter().position(|(own, _)| is_same(own, &page)) {
            Some(own) => own,
            None => {
                let file = page.file.strip_prefix("./").unwrap_or(&page.file).to_owned();
                let entry = Entry { file, page: page.page, glyphs: BTreeMap::new(), work: Arc::clone(&page.work) };
                pages.push((page, entry));
                pages.len() - 1
            }
        };
        if let Some((_, entry)) = pages.get_mut(entry) {
            let own = entry.glyphs.entry(glyph).or_default();
            if !own.contains(&picture) {
                own.push(picture);
            }
        }
    }
    let mut pages: Vec<Entry> = pages.into_iter().map(|(_, entry)| entry).collect();
    pages.sort_by(|a, b| (&a.file, a.page).cmp(&(&b.file, b.page)));
    put(font, &pages);
}

/// Gives the scans under the key the paths `rewrite` makes of them; `None` keeps one. Returns how many changed.
pub(crate) fn rewrite_paths(font: &mut Font, rewrite: impl Fn(&str) -> Option<String>) -> usize {
    if font.info.user_data.get(KEY).is_none() {
        return 0;
    }
    let mut pages = Vec::clone(&entries(font));
    let mut changed = 0;
    for page in &mut pages {
        if let Some(path) = rewrite(&page.file).filter(|path| *path != page.file) {
            page.file = path;
            changed += 1;
        }
    }
    if changed > 0 {
        put(font, &pages);
    }
    changed
}
