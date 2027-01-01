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
//! The text is a list with a page each: its file, told as the paths of images are, its page, the work, and for each glyph its pictures with
//! the place of the letter on the page. A page without a letter, read together with one that has some, is there without glyphs. The work on
//! a page goes with the last letter of all the pages that were read together.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use glyphcraft_geom::Point;
use glyphcraft_model::plist::Value as Plist;
use glyphcraft_model::{At, Font, Image, LayerSide, PageWork, ScanPage, plain_path, share};
use serde::{Deserialize, Serialize};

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
    pub work: Arc<PageWork>,
}

impl KeptPage {
    /// Whether both are the same page of the same file.
    pub fn is_same(&self, other: &KeptPage) -> bool {
        self.page == other.page && plain_path(&self.file) == plain_path(&other.file)
    }
}

#[derive(Serialize, Deserialize)]
struct Entry {
    file: String,
    #[serde(default = "first", skip_serializing_if = "is_first")]
    page: u32,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    glyphs: BTreeMap<String, Vec<Picture>>,
    work: Arc<PageWork>,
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
    let good = |entry: &Entry| entry.page > 0 && !entry.file.is_empty() && entry.work.check().is_ok();
    let pages: Vec<Entry> = list.into_iter().take(MAX_PAGES).filter_map(|one| serde_json::from_str(one.get()).ok()).filter(good).collect();
    let lost = pages.len() != count;
    (pages, lost)
}

/// Ids for records that name their scan, the same ones each time a font with the same pages is saved or read: by the name of the file and
/// its page, and not by its folder, which changes when the font is saved elsewhere. Scans of one name in several folders take theirs in the
/// order of their checksums. In the order of `pages`; none is one of `taken`.
fn ids_of(pages: &[KeptPage], mut taken: HashSet<String>) -> Vec<String> {
    let name = |page: &KeptPage| plain_path(&page.file).rsplit(['/', '\\']).next().unwrap_or_default().to_owned();
    let mut order: Vec<usize> = (0..pages.len()).collect();
    order.sort_by_cached_key(|at| pages.get(*at).map(|page| (name(page), page.page, page.work.sum.clone(), plain_path(&page.file).to_owned())));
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

fn record(id: String, page: KeptPage) -> ScanPage {
    let KeptPage { file, page, work } = page;
    ScanPage { id, file: Some(file), page: Some(page).filter(|page| *page > 1), adjustments: Vec::new(), work: Some(work) }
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
    let mut used: HashSet<usize> = found.iter().map(|(.., page, _)| *page).collect();
    let sets: HashSet<&str> = used.iter().filter_map(|at| pages.get(*at)?.work.set.as_deref()).collect();
    let together = |page: &Entry| page.work.set.as_deref().is_some_and(|set| sets.contains(set));
    used.extend(pages.iter().enumerate().filter(|(_, page)| together(page)).map(|(at, _)| at));
    let (places, kept): (Vec<usize>, Vec<KeptPage>) = pages
        .iter()
        .enumerate()
        .filter(|(at, _)| used.contains(at))
        .map(|(at, page)| (at, KeptPage { file: page.file.clone(), page: page.page, work: Arc::clone(&page.work) }))
        .unzip();
    let ids = ids_of(&kept, font.scans.iter().map(|page| page.id.clone()).collect());
    let records: HashMap<usize, String> = places.into_iter().zip(ids.iter().cloned()).collect();
    if !kept.is_empty() {
        Arc::make_mut(&mut font.scans).extend(ids.into_iter().zip(kept).map(|(id, page)| record(id, page)));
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
pub fn for_file(font: &Font, written: &Font) -> Option<Font> {
    let spots = spots(font);
    if spots.is_empty() {
        return None;
    }
    let resting = at_rest(font, &spots);
    let mut pages: Vec<Entry> = Vec::new();
    for ((glyph, layer, side), mut page, at) in spots {
        let image_in = |font: &Font| {
            let layer = font.glyph(&glyph)?.layers.iter().find(|own| own.id == layer)?;
            Some((layer.master.clone(), plain_path(layer.image_on(side)?.path.as_deref()?).to_owned()))
        };
        let (Some((_, was)), Some((master, path))) = (image_in(font), image_in(written)) else { continue };
        // The picture is the scan itself, and lies in the file under another name, with other bytes.
        if was != path && plain_path(&page.file) == was {
            page.file.clone_from(&path);
            Arc::make_mut(&mut page.work).sum = None;
        }
        let picture = Picture { picture: path, master, background: side == LayerSide::Background, at };
        let file = plain_path(&page.file);
        let entry = match pages.iter().position(|own| own.page == page.page && own.file == file) {
            Some(own) => own,
            None => {
                pages.push(Entry { file: file.to_owned(), page: page.page, glyphs: BTreeMap::new(), work: page.work });
                pages.len() - 1
            }
        };
        if let Some(entry) = pages.get_mut(entry) {
            let own = entry.glyphs.entry(glyph).or_default();
            if !own.contains(&picture) {
                own.push(picture);
            }
        }
    }
    let plain = |page: KeptPage| Entry { file: plain_path(&page.file).to_owned(), page: page.page, glyphs: BTreeMap::new(), work: page.work };
    pages.extend(resting.into_iter().map(plain));
    pages.sort_by(|a, b| (&a.file, a.page).cmp(&(&b.file, b.page)));
    let text = serde_json::to_string(&pages).ok()?;
    let mut out = written.clone();
    out.scans = Arc::default();
    on_images(&mut out, |image| (image.scan, image.at) = (None, None));
    Arc::make_mut(&mut out.info).user_data.0.insert(KEY, Plist::String(text.as_str().into()));
    Some(out)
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
    let record = font.scan_of(image)?;
    let work = Arc::clone(record.work.as_ref()?);
    let path = image.path.as_deref()?;
    Some(match &record.file {
        // A letter that was traced again names the scan itself.
        Some(file) if plain_path(file) != plain_path(path) => (KeptPage { file: file.clone(), page: record.page.unwrap_or(1), work }, image.at),
        _ => (KeptPage { file: path.to_owned(), page: image.page.unwrap_or(1), work }, image.at.or_else(|| place(image))),
    })
}

/// An image on a page: its glyph, the id of its layer, and the side.
type Spot = (String, String, LayerSide);

/// The images that lie on a page whose work the font keeps.
fn spots(font: &Font) -> Vec<(Spot, KeptPage, Option<At>)> {
    if font.scans.iter().all(|page| page.work.is_none()) {
        return Vec::new();
    }
    let mut out = Vec::new();
    for glyph in font.glyphs.iter() {
        for layer in glyph.layers.iter().filter(|layer| !layer.exports_image()) {
            for (side, image) in SIDES.into_iter().filter_map(|side| Some((side, layer.image_on(side)?))) {
                if let Some((page, at)) = of_image(font, image) {
                    out.push(((glyph.name.clone(), layer.id.clone(), side), page, at));
                }
            }
        }
    }
    out
}

/// The pages without a letter whose work the font keeps, since they were read together with one of `spots`.
fn at_rest(font: &Font, spots: &[(Spot, KeptPage, Option<At>)]) -> Vec<KeptPage> {
    let sets: HashSet<&str> = spots.iter().filter_map(|(_, page, _)| page.work.set.as_deref()).collect();
    let mut out: Vec<KeptPage> = Vec::new();
    for page in font.pages_at_rest() {
        let (Some(file), Some(work)) = (&page.file, &page.work) else { continue };
        let page = KeptPage { file: file.clone(), page: page.page.unwrap_or(1), work: Arc::clone(work) };
        let is_there = spots.iter().map(|(_, own, _)| own).chain(&out).any(|own| own.is_same(&page));
        if !is_there && page.work.set.as_deref().is_some_and(|set| sets.contains(set)) {
            out.push(page);
        }
    }
    out
}

/// Every page whose work the font keeps, with the names of the glyphs on it. A page without one has none.
pub fn all(font: &Font) -> Vec<(KeptPage, Vec<String>)> {
    let mut out: Vec<(KeptPage, Vec<String>)> = Vec::new();
    let spots = spots(font);
    let resting = at_rest(font, &spots);
    for ((glyph, ..), page, _) in spots {
        match out.iter_mut().find(|(own, _)| own.is_same(&page)) {
            Some((_, glyphs)) if glyphs.last() == Some(&glyph) => {}
            Some((_, glyphs)) => glyphs.push(glyph),
            None => out.push((page, vec![glyph])),
        }
    }
    out.extend(resting.into_iter().map(|page| (page, Vec::new())));
    out
}

/// What [`mark`] puts into the font once it has its finished pictures.
pub struct Gathered {
    spots: Vec<(Spot, KeptPage, Option<At>)>,
    /// The pages without a letter.
    resting: Vec<KeptPage>,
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
    let mut pages: BTreeMap<(String, u32), Arc<PageWork>> = BTreeMap::new();
    for page in gathered.spots.iter().map(|(_, page, _)| page).chain(&gathered.resting) {
        pages.entry((plain_path(&page.file).to_owned(), page.page)).or_insert_with(|| Arc::clone(&page.work));
    }
    let pages: Vec<KeptPage> = pages.into_iter().map(|((file, page), work)| KeptPage { file, page, work }).collect();
    let ids = ids_of(&pages, HashSet::new());
    let of: HashMap<(String, u32), String> = pages.iter().zip(&ids).map(|(page, id)| ((page.file.clone(), page.page), id.clone())).collect();
    for ((glyph, layer, side), page, at) in gathered.spots {
        if let Some(mut glyph) = font.glyphs.get_mut(&glyph)
            && let Some(image) = glyph.layers.iter_mut().find(|own| own.id == layer).and_then(|layer| layer.image_on_mut(side))
        {
            (image.scan, image.at) = (of.get(&(plain_path(&page.file).to_owned(), page.page)).cloned(), at);
        }
    }
    font.scans = Arc::new(ids.into_iter().zip(pages).map(|(id, page)| record(id, page)).collect());
}

/// Gives `font` the work that the file of a document, `disk`, has on pages where `base`, the file as it was read before, has another or
/// none. The adjustments and masks of `font` stay.
pub fn take_work(font: &mut Font, disk: &Font, base: &Font) {
    let before = all(base);
    let mut news = false;
    for (page, _) in all(disk) {
        if before.iter().any(|(own, _)| own.is_same(&page) && own.work == page.work) {
            continue;
        }
        news = true;
        if font.set_work(&page.file, page.page, &page.work) {
            continue;
        }
        // One with letters comes with them.
        let rests = |own: &&ScanPage| own.file.as_deref().map(plain_path) == Some(plain_path(&page.file)) && own.page.unwrap_or(1) == page.page;
        if let Some(own) = disk.pages_at_rest().into_iter().find(rests).filter(|own| font.scans.iter().all(|there| there.id != own.id)) {
            Arc::make_mut(&mut font.scans).push(own.clone());
        }
    }
    if news {
        font.drop_unused_scans();
    }
}

/// After the images of the file `old` were pointed at `new`: the records that name it go along.
pub fn follow_link(font: &mut Font, old: &str, new: &str) {
    rewrite_paths(font, |file| (plain_path(file) == plain_path(old)).then(|| new.to_owned()));
}

impl Session {
    /// The pages of `font`, the one of the active document, for a clipboard: those with the ids `on`, and the ones without a letter that
    /// were read together with them. Their scans are told by whole paths.
    pub fn copied_scans(&self, font: &Font, on: &HashSet<&str>) -> Vec<ScanPage> {
        let set = |page: &ScanPage| page.work.as_ref().and_then(|work| work.set.clone());
        let mut out: Vec<ScanPage> = font.scans.iter().filter(|page| on.contains(page.id.as_str())).cloned().collect();
        let sets: HashSet<String> = out.iter().filter_map(set).collect();
        let together =
            font.pages_at_rest().into_iter().filter(|page| !on.contains(page.id.as_str()) && set(page).is_some_and(|set| sets.contains(&set)));
        out.extend(together.cloned());
        for page in &mut out {
            if let Some(full) = page.file.as_deref().and_then(|file| self.whole_path(file)) {
                page.file = Some(full);
            }
        }
        out
    }

    /// Before the copied `layers` come into the font of the active document: tells the scans of their `pages` ([`Session::copied_scans`]) as
    /// it does, and gives those an id of their own whose id another page has here.
    pub fn bring_scans<'l>(&self, pages: &mut [ScanPage], layers: impl Iterator<Item = &'l mut glyphcraft_model::Layer>) {
        let Ok(font) = self.font() else { return };
        for page in pages.iter_mut() {
            let Some(file) = page.file.clone().filter(|file| !file.starts_with(crate::links::PACKED)) else { continue };
            let here = font.scans.iter().filter_map(|own| own.file.as_ref()).find(|own| self.whole_path(own).is_some_and(|own| own == file));
            if let Some(told) = here.cloned().or_else(|| self.stored_image_path(&file)) {
                page.file = Some(plain_path(&told).to_owned());
            }
        }
        font.part_scans(pages, layers);
    }

    /// The absolute path of a scan on disk that the active document names.
    fn whole_path(&self, file: &str) -> Option<String> {
        if file.starts_with(crate::links::PACKED) {
            return None;
        }
        crate::assets::normalize(&self.asset_file(file)?)?.to_str().map(str::to_owned)
    }
}

/// Gives the scans that records name the paths `rewrite` makes of them; `None` keeps one. Returns how many changed.
pub(crate) fn rewrite_paths(font: &mut Font, rewrite: impl Fn(&str) -> Option<String>) -> usize {
    let new = |page: &ScanPage| {
        let file = page.file.as_deref().filter(|file| !file.starts_with(crate::links::PACKED))?;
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
