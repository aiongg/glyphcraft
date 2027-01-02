//! The pages of scans whose work in Trace Pages the font keeps ([`PageWork`]), and the letters on them.
//!
//! An open font has the work in the records of its pages ([`glyphcraft_model::ScanPage::work`]). So has our own file. A `.glyphs`, UFO or
//! designspace holds finished pictures and no records:
//!
//! | When | What |
//! |---|---|
//! | the font is read | [`read_in`] makes records of the text under [`KEY`] in its user data, each with the file of its scan, and the finished pictures name them |
//! | a save made the finished pictures | [`gather`] and [`mark`] leave such records in what it writes |
//! | the file is written | [`for_file`] makes the text of them |
//!
//! The text is a list with a page each: its file, told as the paths of images are, its page, the label of the pages it was read together
//! with, the work, and for each glyph its pictures with the place of the letter on the page. A page at rest ([`ScanPage::resting`]) is there
//! without glyphs. Work that is damaged takes nothing else of its page along.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use glyphcraft_geom::Point;
use glyphcraft_model::plist::Value as Plist;
use glyphcraft_model::{At, Font, Image, LayerSide, PageOf, PageWork, ScanPage, Traced, plain_path, share};
use serde::{Deserialize, Serialize};

use crate::assets::ImageBase;
use crate::links::Linked;
use crate::own_pictures::{Placing, Writes};
use crate::{EngineError, Result, Session};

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
    /// The same on all pages that were read together.
    pub set: Option<String>,
    pub work: Arc<PageWork>,
}

impl KeptPage {
    /// Whether both are the same page of the same file.
    pub fn is_same(&self, other: &KeptPage) -> bool {
        self.page == other.page && plain_path(&self.file) == plain_path(&other.file)
    }
}

/// A page with what the font keeps of it. Its work can have been damaged.
#[derive(Clone)]
struct Page {
    file: String,
    page: u32,
    traced: Traced,
}

impl Page {
    fn at(&self) -> PageOf {
        (plain_path(&self.file).to_owned(), self.page)
    }

    fn kept(self) -> Option<KeptPage> {
        Some(KeptPage { file: self.file, page: self.page, set: self.traced.set, work: self.traced.work? })
    }
}

#[derive(Serialize, Deserialize)]
struct Entry {
    file: String,
    #[serde(default = "first", skip_serializing_if = "is_first")]
    page: u32,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "glyphcraft_model::page_work::lenient_set")]
    set: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    glyphs: BTreeMap<String, Vec<Picture>>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "glyphcraft_model::page_work::lenient")]
    work: Option<Arc<PageWork>>,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct Picture {
    picture: String,
    master: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    background: bool,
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

/// The pages of a text, and whether some of it could not be read.
fn read(text: &str) -> (Vec<Entry>, bool) {
    let list = if text.len() > MAX_TEXT { None } else { serde_json::from_str::<Vec<&serde_json::value::RawValue>>(text).ok() };
    let Some(list) = list else { return (Vec::new(), true) };
    let count = list.len();
    let good = |entry: &Entry| entry.page > 0 && !entry.file.is_empty();
    let mut pages: Vec<Entry> = list.into_iter().take(MAX_PAGES).filter_map(|one| serde_json::from_str(one.get()).ok()).filter(good).collect();
    let mut lost = pages.len() != count;
    for entry in &mut pages {
        if entry.work.as_ref().is_some_and(|work| work.damaged) {
            (entry.work, lost) = (None, true);
        }
    }
    // Without work a page still says which ones it was read together with.
    pages.retain(|entry| entry.work.is_some() || (entry.set.is_some() && !entry.glyphs.is_empty()));
    (pages, lost)
}

/// Ids for records that name their scan, the same ones each time a font with the same pages is saved or read: by the name of the file and
/// its page, and not by its folder, which changes when the font is saved elsewhere. Scans of one name in several folders take theirs in the
/// order of their checksums. In the order of `pages`; none is one of `taken`.
fn ids_of(pages: &[Page], mut taken: HashSet<String>) -> Vec<String> {
    let name = |page: &Page| plain_path(&page.file).rsplit(['/', '\\']).next().unwrap_or_default().to_owned();
    let mut order: Vec<usize> = (0..pages.len()).collect();
    let sum = |page: &Page| page.traced.work.as_ref().and_then(|work| work.sum.clone());
    order.sort_by_cached_key(|at| pages.get(*at).map(|page| (name(page), page.page, sum(page), plain_path(&page.file).to_owned())));
    let mut out = vec![String::new(); pages.len()];
    for at in order {
        let (Some(page), Some(slot)) = (pages.get(at), out.get_mut(at)) else { continue };
        let stem: String = crate::links::sum_of(format!("{}#{}", name(page), page.page).as_bytes()).chars().take(12).collect();
        let names = (1..).map(|n| if n == 1 { format!("page-{stem}") } else { format!("page-{stem}-{n}") });
        *slot = names.into_iter().find(|name| !taken.contains(name)).unwrap_or(stem);
        taken.insert(slot.clone());
    }
    out
}

fn record(id: String, page: Page, resting: bool) -> ScanPage {
    let Page { file, page, traced: Traced { set, work } } = page;
    ScanPage { id, file: Some(file), page: Some(page).filter(|page| *page > 1), set, resting, work, ..ScanPage::default() }
}

/// Makes records of the pages under the key of a font that was just read, and says so when some of them cannot be read.
pub fn read_in(font: &mut Font, warnings: &mut Vec<String>) {
    let Some(held) = font.info.user_data.get(KEY) else { return };
    let (mut pages, lost) = held.as_str().map_or_else(|| (Vec::new(), true), read);
    Arc::make_mut(&mut font.info).user_data.0.entries.retain(|(key, _)| key.as_str() != KEY);
    if lost {
        warnings.push("the work on a page in Trace Pages was damaged and is left out".to_owned());
    }
    pages.sort_by(|a, b| (plain_path(&a.file), a.page).cmp(&(plain_path(&b.file), b.page)));
    // A picture of a glyph that another program renamed or copied is found by its name alone.
    let (mut of_glyph, mut of_any): (HashMap<(&str, &str), Vec<(usize, &Picture)>>, HashMap<&str, Vec<(usize, &Picture)>>) = Default::default();
    for (at, page) in pages.iter().enumerate() {
        for (glyph, picture) in page.glyphs.iter().flat_map(|(glyph, all)| all.iter().map(move |picture| (glyph.as_str(), picture))) {
            let path = plain_path(&picture.picture);
            of_glyph.entry((glyph, path)).or_default().push((at, picture));
            of_any.entry(path).or_default().push((at, picture));
        }
    }
    // Those of this master, else all; of two pages none.
    let pick = |all: &Vec<(usize, &Picture)>, master: &str, side: LayerSide| -> Option<(usize, Option<At>)> {
        let own: Vec<_> = all.iter().filter(|(_, picture)| picture.master == master).collect();
        let own = if own.is_empty() { all.iter().collect() } else { own };
        let (at, _) = **own.first()?;
        let picture = own.iter().find(|(_, picture)| picture.background == (side == LayerSide::Background)).or(own.first())?.1;
        own.iter().all(|(other, _)| *other == at).then_some((at, picture.at))
    };
    let mut found: Vec<(String, usize, LayerSide, usize, Option<At>)> = Vec::new();
    for glyph in font.glyphs.iter() {
        for (layer_at, layer) in glyph.layers.iter().enumerate().filter(|(_, layer)| !layer.exports_image()) {
            for (side, image) in SIDES.into_iter().filter_map(|side| Some((side, layer.image_on(side)?))).filter(|(_, image)| image.scan.is_none()) {
                let Some(path) = image.path.as_deref().map(plain_path) else { continue };
                let all = of_glyph.get(&(glyph.name.as_str(), path)).or_else(|| of_any.get(path));
                if let Some((page, at)) = all.and_then(|all| pick(all, &layer.master, side)) {
                    found.push((glyph.name.clone(), layer_at, side, page, at));
                }
            }
        }
    }
    let used: HashSet<usize> = found.iter().map(|(.., page, _)| *page).collect();
    let sets: HashSet<&str> = used.iter().filter_map(|at| pages.get(*at)?.set.as_deref()).collect();
    // One whose glyphs are gone is gone with them.
    let rests = |page: &Entry| page.glyphs.is_empty() && page.set.as_deref().is_some_and(|set| sets.contains(set));
    let (places, kept): (Vec<usize>, Vec<Page>) = pages
        .iter()
        .enumerate()
        .filter(|(at, page)| used.contains(at) || rests(page))
        .map(|(at, page)| {
            let traced = Traced { set: page.set.clone(), work: page.work.clone() };
            (at, Page { file: page.file.clone(), page: page.page, traced })
        })
        .unzip();
    let ids = ids_of(&kept, font.scans.iter().map(|page| page.id.clone()).collect());
    let records: HashMap<usize, String> = places.iter().copied().zip(ids.iter().cloned()).collect();
    if !kept.is_empty() {
        let new = places.iter().zip(ids).zip(kept).map(|((at, id), page)| record(id, page, !used.contains(at)));
        Arc::make_mut(&mut font.scans).extend(new);
    }
    for (glyph, layer, side, page, at) in found {
        if let Some(mut glyph) = font.glyphs.get_mut(&glyph)
            && let Some(image) = glyph.layers.get_mut(layer).and_then(|layer| layer.image_on_mut(side))
        {
            (image.scan, image.at) = (records.get(&page).cloned(), at);
        }
    }
    font.share_work();
}

/// `written` as a file without records of pages holds it: with the text under the key, and with no record. `None` where no work is kept.
/// `written` is `font` with its pictures under the names they have in the file, where a JPEG can be a PNG; the scans are told as in `font`.
/// The second is what the text has no room for, as [`read`] would refuse it: whole pages, the last ones, as the list of losses names them.
pub fn for_file(font: &Font, written: &Font) -> Option<(Font, Option<serde_json::Value>)> {
    let spots = spots(font);
    if spots.is_empty() {
        return None;
    }
    let resting = at_rest(font, &spots);
    let entry = |page: Page| {
        let (file, page, Traced { set, work }) = (plain_path(&page.file).to_owned(), page.page, page.traced);
        Entry { file, page, set, glyphs: BTreeMap::new(), work }
    };
    let mut pages: Vec<Entry> = Vec::new();
    let mut places: HashMap<PageOf, usize> = HashMap::new();
    for ((glyph, layer, side), mut page, at) in spots {
        let image_in = |font: &Font| {
            let layer = font.glyph(&glyph)?.layers.iter().find(|own| own.id == layer)?;
            Some((layer.master.clone(), plain_path(layer.image_on(side)?.path.as_deref()?).to_owned()))
        };
        let (Some((_, was)), Some((master, path))) = (image_in(font), image_in(written)) else { continue };
        // The picture is the scan itself, and lies in the file under another name, with other bytes.
        if was != path && plain_path(&page.file) == was {
            page.file.clone_from(&path);
            if let Some(work) = &mut page.traced.work {
                Arc::make_mut(work).sum = None;
            }
        }
        let picture = Picture { picture: path, master, background: side == LayerSide::Background, at };
        let at = *places.entry(page.at()).or_insert_with(|| {
            pages.push(entry(page));
            pages.len() - 1
        });
        if let Some(entry) = pages.get_mut(at) {
            let own = entry.glyphs.entry(glyph).or_default();
            if !own.contains(&picture) {
                own.push(picture);
            }
        }
    }
    pages.extend(resting.into_iter().map(entry));
    pages.sort_by(|a, b| (&a.file, a.page).cmp(&(&b.file, b.page)));
    let (mut text, mut kept) = (String::from("["), 0);
    for page in pages.iter().take(MAX_PAGES) {
        let one = serde_json::to_string(page).ok()?;
        if text.len() + one.len() + 2 > MAX_TEXT {
            break;
        }
        text.push_str(if kept > 0 { "," } else { "" });
        text.push_str(&one);
        kept += 1;
    }
    text.push(']');
    let left: Vec<String> = pages.iter().skip(kept).map(|page| format!("{} (page {})", page.file, page.page)).collect();
    let what = "pages in Trace Pages, which the file has no room for: the work on them";
    let left = (!left.is_empty()).then(|| serde_json::json!({ "entries": left.len(), "what": what, "items": left }));
    let mut out = written.clone();
    out.scans = Arc::default();
    on_images(&mut out, |image| (image.scan, image.at) = (None, None));
    Arc::make_mut(&mut out.info).user_data.0.insert(KEY, Plist::String(text.as_str().into()));
    Some((out, left))
}

/// Runs `change` on the images that name a record.
fn on_images(font: &mut Font, change: impl Fn(&mut Image)) {
    let named = |layer: &glyphcraft_model::Layer| SIDES.into_iter().any(|side| layer.image_on(side).is_some_and(|image| image.scan.is_some()));
    let names: Vec<String> = font.glyphs.iter().filter(|glyph| glyph.layers.iter().any(named)).map(|glyph| glyph.name.clone()).collect();
    for name in names {
        let Some(mut glyph) = font.glyphs.get_mut(&name) else { continue };
        for layer in &mut glyph.layers {
            for side in SIDES {
                if let Some(image) = layer.image_on_mut(side).filter(|image| image.scan.is_some()) {
                    change(image);
                }
            }
        }
    }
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

/// The page an image lies on, when the font keeps the work on it, and where the letter is on that page.
pub fn of_image(font: &Font, image: &Image) -> Option<(KeptPage, Option<At>)> {
    let (page, at) = page_of(font.scan_of(image)?, image)?;
    Some((page.kept()?, at))
}

/// The page of `image`, which lies on that of `record`, and the place of the letter there.
fn page_of(record: &ScanPage, image: &Image) -> Option<(Page, Option<At>)> {
    let traced = Traced { set: record.set.clone(), work: record.work.clone() };
    let path = image.path.as_deref()?;
    Some(match &record.file {
        // A letter that was traced again names the scan itself.
        Some(file) if plain_path(file) != plain_path(path) => (Page { file: file.clone(), page: record.page.unwrap_or(1), traced }, image.at),
        _ => (Page { file: path.to_owned(), page: image.page.unwrap_or(1), traced }, image.at.or_else(|| place(image))),
    })
}

/// An image on a page: its glyph, the id of its layer, and the side.
type Spot = (String, String, LayerSide);

/// The images that lie on a page Trace Pages knows.
fn spots(font: &Font) -> Vec<(Spot, Page, Option<At>)> {
    let traced = font.scans.iter().filter(|page| page.work.is_some() || page.set.is_some());
    let records: HashMap<&str, &ScanPage> = traced.map(|page| (page.id.as_str(), page)).collect();
    if records.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for glyph in font.glyphs.iter() {
        for layer in glyph.layers.iter().filter(|layer| !layer.exports_image()) {
            for (side, image) in SIDES.into_iter().filter_map(|side| Some((side, layer.image_on(side)?))) {
                let record = image.scan.as_deref().and_then(|id| records.get(id));
                if let Some((page, at)) = record.and_then(|record| page_of(record, image)) {
                    out.push(((glyph.name.clone(), layer.id.clone(), side), page, at));
                }
            }
        }
    }
    out
}

/// The pages at rest with work that were read together with one of `spots`.
fn at_rest(font: &Font, spots: &[(Spot, Page, Option<At>)]) -> Vec<Page> {
    let sets: HashSet<&str> = spots.iter().filter_map(|(_, page, _)| page.traced.set.as_deref()).collect();
    let mut there: HashSet<PageOf> = spots.iter().map(|(_, page, _)| page.at()).collect();
    let mut out: Vec<Page> = Vec::new();
    for page in font.pages_at_rest().filter(|page| page.work.is_some() && page.set.as_deref().is_some_and(|set| sets.contains(set))) {
        let Some(file) = page.file.clone() else { continue };
        let page = Page { file, page: page.page.unwrap_or(1), traced: Traced { set: page.set.clone(), work: page.work.clone() } };
        if there.insert(page.at()) {
            out.push(page);
        }
    }
    out
}

/// Every page whose work the font keeps, with the names of the glyphs on it. A page at rest has none.
pub fn all(font: &Font) -> Vec<(KeptPage, Vec<String>)> {
    let mut out: Vec<(Page, Vec<String>)> = Vec::new();
    let mut places: HashMap<PageOf, usize> = HashMap::new();
    let spots = spots(font);
    let resting = at_rest(font, &spots);
    for ((glyph, ..), page, _) in spots {
        let at = *places.entry(page.at()).or_insert(out.len());
        match out.get_mut(at) {
            Some((_, glyphs)) if glyphs.last() == Some(&glyph) => {}
            Some((_, glyphs)) => glyphs.push(glyph),
            None => out.push((page, vec![glyph])),
        }
    }
    out.extend(resting.into_iter().map(|page| (page, Vec::new())));
    out.into_iter().filter_map(|(page, glyphs)| Some((page.kept()?, glyphs))).collect()
}

/// What [`mark`] puts into the font once it has its finished pictures.
pub struct Gathered {
    spots: Vec<(Spot, Page, Option<At>)>,
    resting: Vec<Page>,
}

/// Notes which images lie on which pages, before finished pictures take their place.
pub fn gather(font: &Font) -> Gathered {
    let spots = spots(font);
    Gathered { resting: at_rest(font, &spots), spots }
}

impl Gathered {
    /// Puts the scans that the font holds itself, in `held`, beside the file at `to`, where its pages can be opened again: in `writes` what
    /// is still to write. `told_from` is the file whose folder the paths of its images start from until they are told from that of `to`.
    pub fn take_out(&mut self, held: &glyphcraft_model::FileStore, to: &Path, told_from: Option<&Path>, writes: &mut Writes) -> Result<()> {
        let folder = |path: &Path| std::path::absolute(path).ok().and_then(|path| path.parent().map(Path::to_path_buf));
        let Some(base) = folder(to) else { return Ok(()) };
        let stays = told_from.and_then(folder).as_ref() == Some(&base);
        let mut placing = Placing::beside(to, writes);
        let mut placed: HashMap<String, String> = HashMap::new();
        for page in self.spots.iter_mut().map(|(_, page, _)| page).chain(&mut self.resting) {
            let Some(name) = page.file.strip_prefix(crate::links::PACKED) else { continue };
            let Some(bytes) = held.0.get(&page.file) else { continue };
            let file = match placed.get(&page.file) {
                Some(file) => file.clone(),
                None => {
                    let file = placing.put(name.rsplit(['/', '\\']).next().unwrap_or(name), bytes)?;
                    let file = std::path::absolute(&file).ok().and_then(|file| file.to_str().map(str::to_owned));
                    let told = file.and_then(|file| if stays { crate::assets::relative_to(&file, None, &base) } else { Some(file) });
                    let told = told.ok_or_else(|| EngineError::Io(format!("{name} cannot be named in a font")))?;
                    placed.insert(page.file.clone(), told.clone());
                    told
                }
            };
            page.file = file;
        }
        placing.finish(writes)
    }
}

/// Gives the finished pictures a record of their page, as [`read_in`] makes them of the file.
pub fn mark(font: &mut Font, gathered: Gathered) {
    if gathered.spots.is_empty() {
        return;
    }
    let mut pages: BTreeMap<PageOf, (Traced, bool)> = BTreeMap::new();
    let on_images = gathered.spots.iter().map(|(_, page, _)| (page, false));
    for (page, resting) in on_images.chain(gathered.resting.iter().map(|page| (page, true))) {
        pages.entry(page.at()).or_insert_with(|| (page.traced.clone(), resting));
    }
    let (pages, resting): (Vec<Page>, Vec<bool>) =
        pages.into_iter().map(|((file, page), (traced, resting))| (Page { file, page, traced }, resting)).unzip();
    let ids = ids_of(&pages, HashSet::new());
    let of: HashMap<PageOf, String> = pages.iter().zip(&ids).map(|(page, id)| (page.at(), id.clone())).collect();
    for ((glyph, layer, side), page, at) in gathered.spots {
        if let Some(mut glyph) = font.glyphs.get_mut(&glyph)
            && let Some(image) = glyph.layers.iter_mut().find(|own| own.id == layer).and_then(|layer| layer.image_on_mut(side))
        {
            (image.scan, image.at) = (of.get(&page.at()).cloned(), at);
        }
    }
    font.scans = Arc::new(ids.into_iter().zip(pages).zip(resting).map(|((id, page), resting)| record(id, page, resting)).collect());
}

/// The records of a font, each with the page it is of.
struct Records(Vec<(ScanPage, Option<PageOf>)>);

impl Records {
    fn of(font: &Font) -> Records {
        Records(font.scans.iter().cloned().zip(font.scanned()).collect())
    }

    /// The record of the same page in this state of the font: the one of that id, else of that file and page, else the only one of a scan
    /// with the same bytes. An id can be of another page where that one is gone.
    fn of_page(&self, page: &ScanPage, at: &Option<PageOf>) -> Option<&(ScanPage, Option<PageOf>)> {
        fn sum(page: &ScanPage) -> Option<&str> {
            page.work.as_ref()?.sum.as_deref()
        }
        let number = |at: &Option<PageOf>| at.as_ref().map_or(1, |(_, number)| *number);
        let by_id = self.0.iter().find(|(one, there)| one.id == page.id && (there == at || !one.other_bytes(page)));
        let by_file = || self.0.iter().find(|(_, there)| at.is_some() && there == at);
        let by_bytes = || {
            let mut same = self.0.iter().filter(|(one, there)| sum(page).is_some() && sum(one) == sum(page) && number(there) == number(at));
            same.next().filter(|_| same.next().is_none())
        };
        by_id.or_else(by_file).or_else(by_bytes)
    }

    /// [`Records::of_page`], else what this state has of the record of that page in `base`, which both states come from: the scan can have
    /// been linked anew in one of them, and the page have a new id in the other.
    fn since(&self, base: &Records, page: &ScanPage, at: &Option<PageOf>) -> Option<&ScanPage> {
        let through = || base.of_page(page, at).and_then(|(page, at)| self.of_page(page, at));
        self.of_page(page, at).or_else(through).map(|(one, _)| one)
    }
}

/// Of a value here, in the file and in what both come from: that of the file where it has one and changed it, else the one here.
fn newer<T: PartialEq + Clone>(here: Option<&T>, file: Option<&T>, base: Option<&T>) -> Option<T> {
    file.filter(|file| here.is_none() || base != Some(*file)).or(here).cloned()
}

/// After `next` was put together from `cur`, the font of a document, and `disk`, its file, which both come from `base`: gives each page the
/// work on it that changed in the file. What the file has no longer, or cannot be read there, stays here, and so does a scan that was
/// linked anew here. Where the work was changed here too, that is told. The adjustments and masks of `next` stay.
pub fn merge_work(next: &mut Font, cur: &Font, disk: &Font, base: &Font) -> Vec<String> {
    if cur.scans.is_empty() && disk.scans.is_empty() {
        return Vec::new();
    }
    let [own, theirs, before] = [cur, disk, base].map(Records::of);
    let work = |page: Option<&ScanPage>| page.and_then(|page| page.work.clone()).filter(|work| !work.damaged);
    let mut told: std::collections::BTreeSet<PageOf> = Default::default();
    // The labels of sets that the file changed, by the ones here.
    let mut labels: HashMap<String, String> = HashMap::new();
    let mut merged = |page: &ScanPage, at: &Option<PageOf>| -> ScanPage {
        let [own, theirs, before] = [&own, &theirs, &before].map(|all| all.since(&before, page, at));
        let [here, file, base] = [own, theirs, before].map(work);
        let now = newer(here.as_ref(), file.as_ref(), base.as_ref());
        if here.is_some() && here != base && here != now {
            told.extend(at.clone());
        }
        fn label(page: Option<&ScanPage>) -> Option<&String> {
            page.and_then(|page| page.set.as_ref())
        }
        let set = newer(label(own), label(theirs), label(before));
        if let Some((was, set)) = label(own).zip(set.as_ref()).filter(|(was, set)| was != set) {
            labels.insert(was.clone(), set.clone());
        }
        let scan = match (own, theirs) {
            (Some(own), Some(theirs)) if own.file.is_some() && theirs.file.is_some() => {
                let moved = before.is_none_or(|before| (&before.file, before.page) != (&theirs.file, theirs.page));
                if moved { theirs } else { own }
            }
            _ => page,
        };
        ScanPage { file: scan.file.clone(), page: scan.page, set, work: now, ..page.clone() }
    };
    let mut all = Records(Records::of(next).0.iter().map(|(page, at)| (merged(page, at), at.clone())).collect());
    for from in [&own, &theirs] {
        for (page, at) in from.0.iter().filter(|(page, _)| page.resting && page.file.is_some()) {
            if all.since(&before, page, at).is_some() {
                continue;
            }
            let mut page = merged(page, at);
            let ids = std::iter::once(page.id.clone()).chain((2..).map(|n| format!("{}-{n}", page.id)));
            page.id = ids.into_iter().find(|id| all.0.iter().all(|(one, _)| one.id != *id)).unwrap_or_default();
            all.0.push((page, at.clone()));
        }
    }
    for (page, _) in all.0.iter_mut().filter(|(page, _)| page.resting) {
        if let Some(set) = page.set.as_ref().and_then(|set| labels.get(set)) {
            page.set = Some(set.clone());
        }
    }
    next.scans = Arc::new(all.0.into_iter().map(|(page, _)| page).collect());
    next.drop_unused_scans();
    hold_scans(next, 0..next.scans.len(), &[cur, disk]);
    let name = |(file, page): PageOf| if page > 1 { format!("{file} (page {page})") } else { file };
    told.into_iter()
        .map(|at| format!("the work in Trace Pages on {} was changed here and in the file: that of the file is taken", name(at)))
        .collect()
}

/// Has `font` hold the scans that its records `at` name in the first of the fonts `from` that holds them.
fn hold_scans(font: &mut Font, at: std::ops::Range<usize>, from: &[&Font]) {
    for at in at {
        let Some(file) = font.scans.get(at).and_then(|page| page.file.clone()).filter(|file| file.starts_with(crate::links::PACKED)) else {
            continue;
        };
        let Some(bytes) = from.iter().find_map(|from| from.files.0.get(&file)) else { continue };
        let held = crate::links::hold(font, &file, bytes);
        if held != file
            && let Some(page) = Arc::make_mut(&mut font.scans).get_mut(at)
        {
            page.file = Some(held);
        }
    }
}

/// [`Font::take_resting`], with the scans that `from` holds itself.
pub fn bring_resting(font: &mut Font, from: &Font) {
    let new = font.take_resting(from);
    hold_scans(font, new, &[from]);
}

/// After the images of `link` were pointed at the file `new`: the records that name it go along.
pub fn follow_link(font: &mut Font, link: &crate::links::Link, new: &str) {
    rewrite_files(font, |file| link.records.iter().any(|own| own == file).then(|| new.to_owned()));
}

impl Session {
    /// The last state of the active document that had pages without a letter which were read together with one of `pages`, when it has
    /// none of them now: the last letter of their set was cut, and comes back from the clipboard. For [`bring_resting`].
    pub fn state_with_resting(&self, pages: &[ScanPage]) -> Option<Arc<Font>> {
        let sets: HashSet<&str> = pages.iter().filter_map(|page| page.set.as_deref()).collect();
        let has = |font: &Font| font.pages_at_rest().any(|page| page.set.as_deref().is_some_and(|set| sets.contains(set)));
        let doc = self.active()?;
        if sets.is_empty() || has(&doc.font) {
            return None;
        }
        let step = doc.history.undo.iter().rev().find(|step| has(&step.font))?;
        let now = ImageBase::of(doc);
        if step.path == now.path {
            return Some(Arc::clone(&step.font));
        }
        let mut font = Font::clone(&step.font);
        crate::assets::carry_image_paths(&mut font, &ImageBase { path: step.path.clone(), in_ufo: now.in_ufo }, &now);
        Some(Arc::new(font))
    }

    /// The pages of `font`, the one of the active document, with the ids `on`, for a clipboard. Their scans are told by whole paths.
    pub fn copied_scans(&self, font: &Font, on: &HashSet<&str>) -> Vec<ScanPage> {
        let mut out: Vec<ScanPage> = font.scans.iter().filter(|page| on.contains(page.id.as_str())).cloned().collect();
        for page in &mut out {
            if let Some(full) = page.file.as_deref().and_then(|file| self.whole_path(file)) {
                page.file = Some(full);
            }
        }
        out
    }

    /// The files of copied `layers` and `pages` ([`Session::copied_scans`]), by the paths they have in `font`, the one of the active
    /// document: of an image on disk its whole path, of a scan that the font holds itself its checksum.
    pub fn copied_paths<'l>(
        &self,
        font: &Font,
        pages: &[ScanPage],
        layers: impl Iterator<Item = &'l glyphcraft_model::Layer>,
    ) -> BTreeMap<String, String> {
        let store = self.assets();
        let mut out = BTreeMap::new();
        for file in pages.iter().filter_map(|page| page.file.as_ref()).filter(|file| file.starts_with(crate::links::PACKED)) {
            if let Some(bytes) = font.files.0.get(file).filter(|_| !out.contains_key(file)) {
                out.insert(file.clone(), crate::links::sum_of(bytes));
            }
        }
        for layer in layers {
            for path in crate::assets::images_of(layer).into_iter().filter_map(|image| image.path.as_deref()) {
                // One that lies in the font goes another way ([`Session::bring_packed`], [`crate::image_carry`]).
                if !out.contains_key(path)
                    && !crate::links::is_inside(&store.on_layer(&layer.master, path))
                    && let Some(full) = self.whole_path(path)
                {
                    out.insert(path.to_owned(), full);
                }
            }
        }
        out
    }

    /// Before the copied `layers` come into the font of the active document: tells their files on disk, which `paths` has
    /// ([`Session::copied_paths`]), and those of their `pages` ([`Session::copied_scans`]) as it does, and gives those pages an id of
    /// their own whose id another page has here. A scan that the other font holds itself goes into `held`, as the files of images do in
    /// [`Session::bring_packed`], and into the font with [`crate::image_carry::settle`].
    pub fn bring_scans<'l>(
        &self,
        pages: &mut [ScanPage],
        held: &mut glyphcraft_model::FileStore,
        paths: &BTreeMap<String, String>,
        layers: impl Iterator<Item = &'l mut glyphcraft_model::Layer>,
    ) {
        let Ok(font) = self.font() else { return };
        let mut layers: Vec<&mut glyphcraft_model::Layer> = layers.collect();
        // As the font names them already.
        let named =
            if paths.is_empty() && pages.iter().all(|page| page.file.is_none()) { Default::default() } else { crate::links::named_files(font) };
        let here: HashMap<String, &str> = named.iter().filter_map(|own| Some((self.whole_path(own)?, *own))).collect();
        let tell = |full: &str| here.get(full).map(|own| (*own).to_owned()).or_else(|| self.stored_image_path(full));
        for image in layers.iter_mut().flat_map(|layer| crate::assets::images_mut(layer)) {
            let on_disk = image.path.as_ref().filter(|path| !path.starts_with(crate::links::PACKED));
            let Some((path, full)) = on_disk.and_then(|path| Some((path, paths.get(path)?))) else { continue };
            // A path that leads to the file here too stays, unless this font tells the file in another way: then the image would lie on
            // another page than those here.
            let told_so = named.contains(path.as_str()) || (!here.contains_key(full) && !Path::new(path).is_absolute());
            if !(told_so && self.whole_path(path).as_ref() == Some(full))
                && let Some(told) = tell(full)
            {
                image.path = Some(told);
            }
        }
        for page in pages.iter_mut() {
            let Some(file) = page.file.clone() else { continue };
            if !file.starts_with(crate::links::PACKED) {
                if let Some(told) = tell(&file) {
                    page.file = Some(plain_path(&told).to_owned());
                }
                continue;
            }
            let all = self.held_at(&file);
            // What the work was done on is asked only where nobody noted what was held: the scan can have been replaced since.
            let sum = paths.get(&file).or_else(|| page.work.as_ref().filter(|_| all.len() > 1).and_then(|work| work.sum.as_ref()));
            let bytes = match sum {
                Some(sum) => all.iter().find(|(_, one)| one == sum),
                None => all.first().filter(|_| all.len() == 1),
            };
            let bytes = bytes.map(|(bytes, _)| bytes);
            if bytes.is_some() && bytes == font.files.0.get(&file) {
                continue;
            }
            if let Some(bytes) = bytes {
                held.0.insert(file.clone(), Arc::clone(bytes));
            }
            page.file = Some(format!("{}{file}", crate::image_carry::KEYED));
        }
        font.part_scans(pages, layers.into_iter());
    }

    /// The scan `file` of a page as the asset store takes it. In a UFO a scan that is shown as it is lies among its images.
    pub fn stored_scan(&self, file: &str) -> String {
        let font = self.font().ok().filter(|font| glyphcraft_model::is_ufo_family(font.source.format) && !crate::image_carry::on_disk(file));
        let image = font.and_then(|font| {
            let mut layers = font.glyphs.iter().flat_map(|glyph| &glyph.layers);
            layers
                .find(|layer| crate::assets::images_of(layer).iter().any(|image| image.path.as_deref().is_some_and(|path| plain_path(path) == file)))
        });
        image.map_or_else(|| file.to_owned(), |layer| self.assets().on_layer(&layer.master, file).into_owned())
    }

    /// The absolute path of a scan on disk that the active document names.
    fn whole_path(&self, file: &str) -> Option<String> {
        if file.starts_with(crate::links::PACKED) {
            return None;
        }
        crate::assets::normalize(&self.asset_file(file)?)?.to_str().map(str::to_owned)
    }
}

/// Gives the scans on disk that records name the paths `rewrite` makes of them; `None` keeps one. Returns how many changed.
pub(crate) fn rewrite_paths(font: &mut Font, rewrite: impl Fn(&str) -> Option<String>) -> usize {
    rewrite_files(font, |file| if crate::links::is_inside(file) { None } else { rewrite(file) })
}

/// [`rewrite_paths`] for those the font holds too.
pub fn rewrite_files(font: &mut Font, rewrite: impl Fn(&str) -> Option<String>) -> usize {
    let new = |page: &ScanPage| {
        let file = page.file.as_deref()?;
        rewrite(file).map(|new| plain_path(&new).to_owned()).filter(|new| new != file)
    };
    let changed: Vec<(usize, String)> = font.scans.iter().enumerate().filter_map(|(at, page)| Some((at, new(page)?))).collect();
    let count = changed.len();
    for (at, file) in changed {
        if let Some(page) = Arc::make_mut(&mut font.scans).get_mut(at) {
            page.file = Some(file);
        }
    }
    if count > 0 {
        // In the order of [`read_in`], or the font read from the file would be another one than the one that was saved.
        let scans = Arc::make_mut(&mut font.scans);
        let (slots, mut pages): (Vec<usize>, Vec<ScanPage>) =
            scans.iter().enumerate().filter(|(_, page)| page.file.is_some()).map(|(at, page)| (at, page.clone())).unzip();
        pages.sort_by(|a, b| (&a.file, a.page).cmp(&(&b.file, b.page)));
        for (at, page) in slots.into_iter().zip(pages) {
            if let Some(slot) = scans.get_mut(at) {
                *slot = page;
            }
        }
    }
    count
}
