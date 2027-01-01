//! The fonts opened last (14.1.2), for the start screen and File › Open Recent. The engine keeps their paths in the settings;
//! here stands what is shown of them. Two letters of each font are kept as outlines in a small file of the settings folder,
//! written while the font is open, so that the start screen reads no font.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use craft::ui::primitives::{Revision, ThumbRender, ThumbRequest, ThumbSource};
use craft::ui::shell::{RecentFile, RecentView, ThumbKey};
use egui::{Color32, ColorImage};
use glyphcraft_kit::engine::model::Font;
use glyphcraft_kit::engine::model::axes;
use glyphcraft_kit::engine::settings::Reserved;
use glyphcraft_kit::engine::{DocState, Session};
use glyphcraft_kit::letters::{BezPath, path_from_svg};
use glyphcraft_kit::{Look, Value, json};
use glyphcraft_render::{Style, render_path};
use kurbo::{Affine, Shape as _, Vec2};

/// The folder of the pictures in the settings folder.
const FOLDER: &str = "Recent";
/// How long the list is good while no font is opened: a file can be deleted at any time.
const GOOD: Duration = Duration::from_secs(3);
/// The largest picture read, and the longest outline kept in one.
const MAX_FILE: u64 = 1024 * 1024;
const MAX_OUTLINE: usize = 500_000;
/// The share of a picture's height that an em takes.
const EM: f64 = 0.62;

#[derive(Default)]
pub struct Recent {
    /// Where the pictures are kept; `None` keeps none.
    folder: Option<PathBuf>,
    pub files: Vec<RecentFile>,
    /// How the start screen shows them.
    pub view: RecentView,
    /// When the list was made, and of which settings.
    made: Option<(Instant, u64)>,
    /// The state of each open font its picture was made of.
    kept: HashMap<u64, (PathBuf, Weak<Font>)>,
}

/// Seconds since 1970.
pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).ok().and_then(|since| i64::try_from(since.as_secs()).ok()).unwrap_or(0)
}

impl Recent {
    /// `settings` is the settings folder.
    pub fn new(settings: Option<&Path>, view: RecentView) -> Recent {
        Recent { folder: settings.map(|dir| dir.join(FOLDER)), view, ..Recent::default() }
    }

    /// The file of a font's picture.
    fn place(&self, font: &Path) -> Option<PathBuf> {
        place(self.folder.as_deref()?, font)
    }

    /// Keeps the pictures and the list in step with the fonts that are open.
    pub fn follow(&mut self, session: &mut Session) {
        self.kept.retain(|id, _| session.documents().iter().any(|doc| doc.id == *id));
        let mut drawn = false;
        for doc in session.documents() {
            let Some(path) = &doc.path else { continue };
            let same = |(kept, of): &(PathBuf, Weak<Font>)| kept == path && std::ptr::eq(of.as_ptr(), Arc::as_ptr(&doc.saved));
            if self.kept.get(&doc.id).is_some_and(same) {
                continue;
            }
            self.kept.insert(doc.id, (path.clone(), Arc::downgrade(&doc.saved)));
            if let Some(Err(e)) = self.place(path).map(|place| keep(doc, &place)) {
                log::warn!("the picture of a recent font: {e}");
            }
            drawn = true;
        }
        let revision = session.settings().revision();
        if !drawn && self.made.is_some_and(|(at, of)| of == revision && at.elapsed() < GOOD) {
            return;
        }
        let reply = session.query("file.recentDocuments", &json!({})).unwrap_or_default();
        let listed = reply.get("documents").and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
        let there = listed.iter().filter(|font| font.get("exists").and_then(Value::as_bool) == Some(true));
        let files = there.filter_map(|font| {
            let text = |key: &str| font.get(key).and_then(Value::as_str);
            let file = RecentFile::new(text("path")?, text("label")?);
            Some(match self.place(&file.path).and_then(|place| read(&place)).as_ref().and_then(|kept| kept.get("opened")?.as_i64()) {
                Some(opened) => file.opened(opened),
                None => file,
            })
        });
        self.files = files.collect();
        self.made = Some((Instant::now(), revision));
        if drawn {
            self.tidy();
        }
    }

    /// Takes a font off the list; its file stays.
    pub fn remove(&mut self, session: &mut Session, path: &Path) {
        let mut paths = session.settings().stored_recent_documents();
        paths.retain(|listed| Path::new(listed) != path);
        if let Err(e) = session.settings_mut().set_reserved(Reserved::RecentDocuments, &paths) {
            log::warn!("the recent fonts: {e}");
        }
        self.made = None;
    }

    /// Deletes the pictures of fonts that are no longer listed.
    fn tidy(&self) {
        let Some(folder) = &self.folder else { return };
        let wanted: Vec<PathBuf> = self.files.iter().filter_map(|file| self.place(&file.path)).collect();
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|ending| ending == "json") && !wanted.contains(&path) {
                let _ = std::fs::remove_file(path);
            }
        }
    }
}

/// The file in `folder` that belongs to a font.
fn place(folder: &Path, font: &Path) -> Option<PathBuf> {
    Some(folder.join(format!("{}.json", mark(font)?)))
}

/// What the files that belong to a font are named: the FNV-1a hash of the font's path.
pub fn mark(font: &Path) -> Option<String> {
    let full = std::path::absolute(font).ok()?;
    let hash = full.to_string_lossy().bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3));
    Some(format!("{hash:016x}"))
}

fn read(place: &Path) -> Option<Value> {
    if std::fs::metadata(place).ok()?.len() > MAX_FILE {
        return None;
    }
    serde_json::from_slice(&std::fs::read(place).ok()?).ok()
}

fn keep(doc: &DocState, place: &Path) -> std::io::Result<()> {
    if let Some(folder) = place.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let outline = letters(&doc.saved).map(|path| path.to_svg()).filter(|outline| outline.len() <= MAX_OUTLINE);
    std::fs::write(place, json!({ "opened": now(), "em": doc.saved.units_per_em, "letters": outline }).to_string())
}

/// One letter in the font's main master, and its width: `a`, else `A`, else the first it has.
pub(crate) fn letter(font: &Font) -> Option<(BezPath, f64)> {
    let master = &axes::origin(font).or(font.masters.first())?.id;
    let drawn = |name: &str| {
        let outline = font.outline(name, master).ok().filter(|outline| !outline.is_empty())?;
        let width = font.glyph(name)?.layers.iter().find(|layer| layer.id == *master)?.width;
        Some((outline, width))
    };
    let of = |c: char| font.encoded_glyph(u32::from(c)).and_then(|glyph| drawn(&glyph.name));
    let encoded = || font.glyphs.iter().filter(|glyph| !glyph.unicodes.is_empty()).find_map(|glyph| drawn(&glyph.name));
    of('a').or_else(|| of('A')).or_else(encoded)
}

/// `Aa` in the font's main master, else the first two letters it has.
fn letters(font: &Font) -> Option<BezPath> {
    let master = &axes::origin(font).or(font.masters.first())?.id;
    let drawn = |name: &str| {
        let outline = font.outline(name, master).ok().filter(|outline| !outline.is_empty())?;
        let width = font.glyph(name)?.layers.iter().find(|layer| layer.id == *master)?.width;
        Some((outline, width))
    };
    let of = |c: char| font.encoded_glyph(u32::from(c)).and_then(|glyph| drawn(&glyph.name));
    let mut chosen: Vec<(BezPath, f64)> = ['A', 'a'].into_iter().filter_map(of).collect();
    if chosen.is_empty() {
        let encoded = font.glyphs.iter().filter(|glyph| !glyph.unicodes.is_empty());
        chosen = encoded.filter_map(|glyph| drawn(&glyph.name)).take(2).collect();
    }
    let (mut line, mut at) = (BezPath::new(), 0.0);
    for (outline, width) in chosen {
        line.extend(Affine::translate(Vec2::new(at, 0.0)) * outline);
        at += width;
    }
    (!line.is_empty()).then_some(line)
}

/// Draws the kept letters in the colors of the window.
pub struct Pictures {
    folder: Option<PathBuf>,
    ink: Color32,
    paper: Color32,
    /// When each font was opened: its picture is as old.
    opened: HashMap<PathBuf, Option<i64>>,
}

/// The shape of a picture, wide to high.
pub const SHAPE: (u16, u16) = (3, 2);

impl Pictures {
    pub fn new(look: &Look, recent: &Recent) -> Pictures {
        Pictures {
            folder: recent.folder.clone(),
            ink: look.ink,
            paper: look.paper,
            opened: recent.files.iter().map(|file| (file.path.clone(), file.opened)).collect(),
        }
    }

    fn draw(&self, font: &Path, wide: u32) -> Option<ColorImage> {
        let kept = read(&place(self.folder.as_deref()?, font)?)?;
        let line = path_from_svg(kept.get("letters")?.as_str()?).ok()?;
        let em = kept.get("em").and_then(Value::as_f64).filter(|em| *em > 0.0)?;
        let bounds = line.bounding_box();
        let high = wide.checked_mul(u32::from(SHAPE.1))?.checked_div(u32::from(SHAPE.0))?.max(1);
        let (w, h) = (f64::from(wide), f64::from(high));
        // Letters larger than their em are made to fit.
        let scale = (h * EM / em).min(w * 0.84 / bounds.width()).min(h * 0.76 / bounds.height());
        if !scale.is_finite() || scale <= 0.0 {
            return None;
        }
        let middle = bounds.center();
        let place = Affine::new([scale, 0.0, 0.0, -scale, w / 2.0 - middle.x * scale, h / 2.0 + middle.y * scale]);
        let style = Style { ink: self.ink.to_array(), background: self.paper.to_array(), anti_alias: true };
        let image = render_path(&line, place, wide, high, &style).ok()?;
        Some(ColorImage::from_rgba_premultiplied([usize::try_from(wide).ok()?, usize::try_from(high).ok()?], &image.pixels))
    }
}

impl ThumbSource<ThumbKey> for Pictures {
    fn revision(&self, key: &ThumbKey, _: &ThumbRequest) -> Revision {
        let opened = match key {
            ThumbKey::Recent(path) => self.opened.get(path).copied().flatten(),
            _ => None,
        };
        Revision::of(&(opened, self.ink, self.paper))
    }

    fn render(&self, key: &ThumbKey, request: &ThumbRequest) -> ThumbRender {
        match key {
            ThumbKey::Recent(path) => self.draw(path, request.side).map_or(ThumbRender::Blank, ThumbRender::Ready),
            _ => ThumbRender::Blank,
        }
    }
}
