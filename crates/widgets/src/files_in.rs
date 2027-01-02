//! Fonts, pictures and drawings from files, chosen in a window or dragged in: they go to a letter, and several pictures or
//! drawings to the glyphs they are named after.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use glyphcraft_kit::engine::Session;
use glyphcraft_kit::engine::kept_pages::{self, KeptPage};
use glyphcraft_kit::engine::links::is_packed;
use glyphcraft_kit::engine::model::{At, Font, LayerSide, PageWork};
use glyphcraft_kit::state::{PictureAt, Question};
use glyphcraft_kit::{Cx, Value, json, plain};

const OUTLINES: &str = "file.importOutlines";
const BACKGROUND: &str = "layers.backgroundFromFile";
/// The number of the dialog that asks which glyph of a font is meant.
pub const CHOOSE_GLYPH: &str = "23.1.5";
/// The number of the question about files that are named after no glyph.
pub const NO_GLYPH: &str = "23.5.10";
/// The most files named one by one.
const NAMED: usize = 3;

/// The kinds of file that are fonts.
pub const FONTS: [&str; 13] =
    ["glyphcraft", "glyphs", "glyphspackage", "ufo", "ufoz", "designspace", "sfd", "otf", "ttf", "ttc", "otc", "woff", "woff2"];
pub const PICTURES: [&str; 8] = ["png", "jpg", "jpeg", "tif", "tiff", "psd", "pdf", "svg"];
/// Pictures of pages, which can be traced.
pub const SCANS: [&str; 7] = ["png", "jpg", "jpeg", "tif", "tiff", "psd", "pdf"];
/// The window Trace Pages.
pub const TRACE_PAGES: &str = "22.2.19";
/// Where the canvas notes that a dropped font goes to a letter.
const CLAIM: &str = "glyphcraft.font-on-letter";

pub fn is_font(file: &Path) -> bool {
    file.extension().and_then(|kind| kind.to_str()).is_some_and(|kind| FONTS.iter().any(|own| own.eq_ignore_ascii_case(kind)))
}

/// Says whether a font dropped now goes to a letter, so that the app doesn't open it.
pub fn claim(ctx: &egui::Context, on: bool) {
    let at = on.then(|| ctx.cumulative_frame_nr());
    ctx.data_mut(|data| data.insert_temp(egui::Id::new(CLAIM), at));
}

pub fn claimed(ctx: &egui::Context) -> bool {
    let (at, now) = (ctx.data(|data| data.get_temp::<Option<u64>>(egui::Id::new(CLAIM))).flatten(), ctx.cumulative_frame_nr());
    at.is_some_and(|at| now.saturating_sub(at) <= 2)
}

/// Puts files behind letters, each on a background of its own: the outlines of a font, or a picture. Without `glyphs`,
/// pictures go to the glyphs they are named after. `all`: in every master. A single glyph that a font lacks is asked for.
pub fn backgrounds(cx: &Cx<'_>, files: Vec<PathBuf>, glyphs: Option<Vec<String>>, master: Option<String>, all: bool) {
    let mut params = json!({ "files": files, "allMasters": all });
    if let Some(map) = params.as_object_mut() {
        if let Some(master) = master.or_else(|| cx.master().map(str::to_owned)) {
            map.insert("master".to_owned(), json!(master));
        }
        if let Some(glyphs) = &glyphs {
            map.insert("glyphs".to_owned(), json!(glyphs));
        }
    }
    let one = glyphs.filter(|glyphs| glyphs.len() == 1 && files.len() == 1);
    cx.work_then(
        move |session, _, stand| match session.execute(BACKGROUND, &params) {
            Ok(reply) => {
                let lacks = reply.get("lacking").and_then(Value::as_array).is_some_and(|list| !list.is_empty());
                let ask = one.filter(|_| lacks);
                let asks = ask.is_some();
                if let Some(names) = ask {
                    stand.question = Some(Question { command: BACKGROUND, params: params.clone(), names });
                }
                (behind(&reply), asks)
            }
            Err(e) => (Some(plain(&e)), false),
        },
        |cx, (words, asks)| {
            if let Some(words) = words {
                cx.say(words);
            }
            if asks {
                cx.open(CHOOSE_GLYPH);
            }
        },
    );
}

/// What the foot of the window says after [`backgrounds`].
pub fn behind(reply: &Value) -> Option<String> {
    let list = |key: &str| reply.get(key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let mut said = Vec::new();
    let added = list("added").len();
    if added > 0 {
        said.push(if added == 1 { "1 background added".to_owned() } else { format!("{added} backgrounds added") });
    }
    let some = |names: Vec<String>| {
        let shown: Vec<String> = names.iter().take(NAMED).cloned().collect();
        let more = names.len().saturating_sub(shown.len());
        let more = if more > 0 { format!(" and {more} more") } else { String::new() };
        format!("{}{more}", shown.join(", "))
    };
    let mut lacking: Vec<(&str, Vec<String>)> = Vec::new();
    for entry in list("lacking") {
        let text = |key: &str| entry.get(key).and_then(Value::as_str).unwrap_or_default();
        match lacking.iter_mut().find(|(file, _)| *file == text("file")) {
            Some((_, names)) => names.push(text("glyph").to_owned()),
            None => lacking.push((text("file"), vec![text("glyph").to_owned()])),
        }
    }
    said.extend(lacking.into_iter().map(|(file, names)| format!("{} has no {}", shown(Path::new(file)), some(names))));
    let without: Vec<String> = list("unmatched").iter().filter_map(Value::as_str).map(|file| shown(Path::new(file))).collect();
    if !without.is_empty() {
        said.push(format!("no glyph of that name: {}", some(without)));
    }
    if !list("skipped").is_empty() {
        said.push(format!("{} left out because the glyph is locked", list("skipped").len()));
    }
    (!said.is_empty()).then(|| said.join("; "))
}

/// Brings in drawings. A single one goes to `letter`, a glyph and its layer; else the question comes up when the font lacks
/// a glyph for one. In an icon set each becomes an icon of its own.
pub fn outlines(cx: &Cx<'_>, files: Vec<PathBuf>, letter: Option<(String, String)>) {
    let Some(font) = cx.font() else { return };
    if let Some((glyph, layer)) = letter.filter(|_| files.len() == 1) {
        bring_in(cx, json!({ "files": files, "layer": layer, "glyphs": [glyph] }));
        return;
    }
    if is_icon_set(font) {
        bring_in(cx, json!({ "files": files, "as": "icons" }));
        return;
    }
    let named = |file: &PathBuf| file.file_stem().and_then(|stem| stem.to_str()).is_some_and(|stem| font.glyph(stem).is_some());
    let names: Vec<String> = files.iter().filter(|file| !named(file)).map(|file| shown(file)).collect();
    let params = json!({ "files": files, "layer": cx.master() });
    if names.is_empty() {
        bring_in(cx, params);
        return;
    }
    cx.desk(move |_, stand| stand.question = Some(Question { command: OUTLINES, params, names }));
    cx.open(NO_GLYPH);
}

/// A page whose work the font keeps, as the window Trace Pages reads it.
#[derive(Clone)]
pub struct Kept {
    /// The whole path, or the name of a picture the font holds itself.
    pub file: PathBuf,
    pub held: Option<Arc<[u8]>>,
    /// The page of a PDF, from 0.
    pub index: usize,
    /// The same on all pages that were read together.
    pub set: Option<String>,
    pub work: Arc<PageWork>,
    /// Its file can be found.
    pub there: bool,
}

/// What the window Trace Pages is asked for.
#[derive(Clone)]
pub struct ToTrace {
    font: u64,
    /// Scans to read.
    pub files: Vec<PathBuf>,
    /// A page to go back to.
    pub back: Option<Back>,
    /// All pages whose work the font keeps.
    pub kept: Arc<Vec<Kept>>,
}

/// A letter on a page whose work the font keeps.
#[derive(Clone)]
pub struct Back {
    pub page: Kept,
    /// The letter, as a share of the width and the height of the scan.
    pub at: Option<At>,
    /// The master it is drawn in.
    pub master: String,
}

thread_local! {
    /// What is on its way to the window Trace Pages.
    static TO_TRACE: std::cell::RefCell<Vec<ToTrace>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn kept_as(session: &Session, page: KeptPage) -> Kept {
    let held = session.font().ok().filter(|font| is_packed(&font.files, &page.file)).and_then(|font| font.files.0.get(&page.file).cloned());
    let file = session.asset_file(&session.stored_scan(&page.file)).filter(|_| held.is_none());
    let there = held.is_some() || file.as_deref().is_some_and(Path::is_file);
    Kept { file: file.unwrap_or_else(|| page.file.into()), held, index: page.page.saturating_sub(1) as usize, set: page.set, work: page.work, there }
}

fn kept_in(session: &Session) -> Arc<Vec<Kept>> {
    let pages = session.font().map(kept_pages::all).unwrap_or_default();
    Arc::new(pages.into_iter().map(|(page, _)| kept_as(session, page)).collect())
}

/// Opens Trace Pages with these scans, or adds them there. One whose work the font keeps comes as it was left.
pub fn trace(cx: &Cx<'_>, files: Vec<PathBuf>) {
    let Some(font) = cx.doc().map(|doc| doc.id).filter(|_| !files.is_empty()) else { return };
    cx.work_then(
        |session, _, _| kept_in(session),
        move |cx, kept| {
            TO_TRACE.with_borrow_mut(|waiting| waiting.push(ToTrace { font, files, back: None, kept }));
            cx.open(TRACE_PAGES);
        },
    );
}

/// The picture at a place, when the font keeps the work on its page.
pub fn traced_image(font: &Font, at: &PictureAt) -> Option<(KeptPage, Option<At>)> {
    let layer = font.glyph(&at.glyph)?.layers.iter().find(|layer| layer.id == at.layer)?;
    let image = layer.image_on(if at.background { LayerSide::Background } else { LayerSide::Foreground })?;
    kept_pages::of_image(font, image)
}

/// Opens Trace Pages with the page a picture lies on, as it was left, before the letter of the picture.
pub fn trace_again(cx: &Cx<'_>, at: PictureAt) {
    let Some(font) = cx.doc().map(|doc| doc.id) else { return };
    let back = move |session: &Session| {
        let font = session.font().ok()?;
        let (page, place) = traced_image(font, &at)?;
        let master = font.glyph(&at.glyph)?.layers.iter().find(|layer| layer.id == at.layer)?.master.clone();
        Some(Back { page: kept_as(session, page), at: place, master })
    };
    cx.work_then(
        move |session, _, _| (back(session), kept_in(session)),
        move |cx, (back, kept)| match back {
            Some(back) if back.page.there => {
                TO_TRACE.with_borrow_mut(|waiting| waiting.push(ToTrace { font, files: Vec::new(), back: Some(back), kept }));
                cx.open(TRACE_PAGES);
            }
            Some(back) => cx.say(missing(&back.page)),
            None => {}
        },
    );
}

/// What is said of a page whose file cannot be found.
pub fn missing(page: &Kept) -> String {
    format!("{} is missing", shown(&page.file))
}

/// What waits for the window of this font.
pub fn take_scans(font: u64) -> Vec<ToTrace> {
    TO_TRACE.with_borrow_mut(|waiting| waiting.extract_if(.., |one| one.font == font).collect())
}

/// Whether pictures without a letter are pages of letters: all are scans, none is named after a glyph by its name or its
/// character, and the font is no icon set.
pub fn are_pages(font: &Font, files: &[PathBuf]) -> bool {
    let is_scan =
        |file: &PathBuf| file.extension().and_then(|kind| kind.to_str()).is_some_and(|kind| SCANS.iter().any(|own| own.eq_ignore_ascii_case(kind)));
    let named = |file: &PathBuf| {
        file.file_stem().and_then(|stem| stem.to_str()).is_some_and(|stem| {
            let mut chars = stem.chars();
            let one = chars.next().filter(|_| chars.next().is_none());
            font.glyph(stem).is_some() || one.is_some_and(|one| font.glyphs.iter().any(|glyph| glyph.unicodes.contains(&u32::from(one))))
        })
    };
    !files.is_empty() && files.iter().all(is_scan) && !files.iter().any(named) && !is_icon_set(font)
}

/// Whether the font holds icons and no letters: each glyph but .notdef and space has a code of the private area, or there
/// is no other yet.
pub fn is_icon_set(font: &Font) -> bool {
    let mut others = font.glyphs.iter().filter(|glyph| glyph.name != ".notdef" && glyph.name != "space");
    others.all(|glyph| !glyph.unicodes.is_empty() && glyph.unicodes.iter().all(|code| (0xE000..=0xF8FF).contains(code)))
}

/// Imports drawings with `params`, and says what came in.
pub fn bring_in(cx: &Cx<'_>, params: Value) {
    cx.work(move |session, _, _| match session.execute(OUTLINES, &params) {
        Ok(reply) => left_out(&reply, "imported", "drawing"),
        Err(e) => Some(plain(&e)),
    });
}

fn shown(file: &Path) -> String {
    file.file_name().map_or_else(|| file.display().to_string(), |name| name.to_string_lossy().into_owned())
}

/// What the foot of the window says: how many came in, and which files didn't.
fn left_out(reply: &Value, done: &str, what: &str) -> Option<String> {
    let list = |key: &str| reply.get(key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let count = list(done).len();
    let mut words = if count == 1 { format!("1 {what} added") } else { format!("{count} {what}s added") };
    let file = |entry: &Value| entry.as_str().or_else(|| entry.get("file")?.as_str()).map(|file| shown(Path::new(file)));
    let without = list("unmatched");
    let failed = list("failed");
    for (entries, why) in [(without, "no glyph of that name"), (failed, "could not be read")] {
        if entries.is_empty() {
            continue;
        }
        let names: Vec<String> = entries.iter().filter_map(file).take(NAMED).collect();
        let more = entries.len().saturating_sub(names.len());
        let more = if more > 0 { format!(" and {more} more") } else { String::new() };
        words.push_str(&format!("; {why}: {}{more}", names.join(", ")));
    }
    if !list("skipped").is_empty() {
        words.push_str(&format!("; {} left out because the glyph is locked", list("skipped").len()));
    }
    Some(words)
}
