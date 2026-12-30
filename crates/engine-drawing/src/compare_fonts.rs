//! The letters of fonts that a scanned page is compared with, so that its letters get their names: those of a font file,
//! of the open font, and of the fonts on the computer. This is the only place that chooses them.
//!
//! Small capitals, old-style figures and the ligatures of old type are taken from the features of a font
//! (`smcp`, `onum`, `liga`, `dlig`, `hlig`).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use glyphcraft_geom::{BezPath, Shape as _};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Font, metric};
use glyphcraft_scan::Kind;
use glyphcraft_scan::forms::{OLD_STYLE, SMALL_CAPITAL};
use glyphcraft_scan::reading::Reading;
use glyphcraft_scan::scripts::Script;
use glyphcraft_shaping::{FeatureSetting, ShapeRequest, ShapingFont, Tag, shape};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::raw::TableProvider as _;
use skrifa::{FontRef, GlyphId, MetadataProvider as _};
use unicode_normalization::UnicodeNormalization as _;

/// Most fonts of the computer that are compared with: each adds its letters to every comparison.
const MOST_ON_COMPUTER: usize = 24;
/// Most files looked at, how deep folders go, and the largest file read.
const MOST_FILES: usize = 4_000;
const DEPTH: usize = 4;
const LARGEST: u64 = 12 << 20;
/// Letters of a script a font must have to be compared with.
const LEAST_LETTERS: usize = 20;
/// The ligatures of old type. Those of new typefaces, such as Th, would only take letters away.
const LIGATURES: [&str; 14] = ["ff", "fi", "fl", "ffi", "ffl", "ct", "st", "ſt", "ſi", "ſl", "ſſ", "ch", "ck", "tz"];

/// The letters of one font.
#[derive(Clone, Debug, Default)]
pub struct Letters {
    /// The height of [`Script::measure`], in the units of the paths.
    pub x_height: f64,
    pub letters: Vec<(String, Vec<BezPath>)>,
}

/// The character a ligature has of its own.
fn code(name: &str) -> Option<char> {
    let mut chars = name.chars();
    match (name, chars.next(), chars.next()) {
        (_, Some(one), None) => Some(one),
        ("ff", ..) => Some('\u{FB00}'),
        ("fi", ..) => Some('\u{FB01}'),
        ("fl", ..) => Some('\u{FB02}'),
        ("ffi", ..) => Some('\u{FB03}'),
        ("ffl", ..) => Some('\u{FB04}'),
        ("st", ..) => Some('\u{FB06}'),
        ("ſt", ..) => Some('\u{FB05}'),
        _ => None,
    }
}

fn top(path: &BezPath) -> f64 {
    path.bounding_box().y1
}

/// The letters of the face `index` of a font file; `None` for one without the script.
pub fn of_file(bytes: &[u8], index: u32, script: Script) -> Option<Letters> {
    let font = FontRef::from_index(bytes, index).ok()?;
    let outlines = font.outline_glyphs();
    let draw = |glyph: GlyphId| {
        let mut pen = Pen::default();
        outlines.get(glyph)?.draw(DrawSettings::unhinted(Size::unscaled(), LocationRef::default()), &mut pen).ok()?;
        (!pen.0.elements().is_empty()).then_some(pen.0)
    };
    let map = font.charmap();
    let letter = |of: char| draw(map.map(of)?);
    let x_height = letter(script.measure()).map(|path| top(&path)).filter(|height| *height > 0.0)?;
    let mut letters: Vec<(String, Vec<BezPath>)> = script.letters().filter_map(|name| Some((name.to_owned(), vec![letter(code(name)?)?]))).collect();
    if letters.len() < LEAST_LETTERS {
        return None;
    }
    // Only the first face of a collection can be shaped.
    if index == 0
        && font.gsub().is_ok()
        && let Ok(shaping) = ShapingFont::new(Arc::from(bytes), &[])
    {
        let formed = |text: &str, tags: &[&[u8; 4]]| -> Option<BezPath> {
            let features: Vec<FeatureSetting> = tags.iter().map(|tag| FeatureSetting::global(Tag::new(tag), true)).collect();
            let shaped = shape(&shaping, &ShapeRequest { features: &features, ..ShapeRequest::new(text) }).ok()?;
            let [one] = shaped.as_slice() else { return None };
            let plain = text.chars().next().and_then(|c| map.map(c));
            (one.glyph != 0 && plain != Some(GlyphId::from(one.glyph))).then(|| draw(GlyphId::from(one.glyph)))?
        };
        let singles: Vec<char> = script.letters().filter_map(|name| code(name).filter(|_| name.chars().count() == 1)).collect();
        for c in singles.iter().filter(|c| c.is_lowercase()) {
            if let Some(path) = formed(&c.to_string(), &[b"smcp"]) {
                letters.push((format!("{c}{SMALL_CAPITAL}"), vec![path]));
            }
        }
        for c in '0'..='9' {
            if let Some(path) = formed(&c.to_string(), &[b"onum"]) {
                letters.push((format!("{c}{OLD_STYLE}"), vec![path]));
            }
        }
        for name in LIGATURES.iter().filter(|_| script == Script::Latin) {
            if letters.iter().all(|(there, _)| there != name)
                && let Some(path) = formed(name, &[b"liga", b"dlig", b"hlig"])
            {
                letters.push(((*name).to_owned(), vec![path]));
            }
        }
    }
    Some(Letters { x_height, letters })
}

/// The letters of the open font, as they are drawn in `master`.
pub fn of_font(font: &Font, master: &str, script: Script) -> Option<Letters> {
    let outline = |name: &str| {
        let layer = font.glyph(name)?.layer(master)?;
        Some(crate::cmd::layer_display::canvas_outline(font, layer)).filter(|path| !path.elements().is_empty())
    };
    let named = |of: char| font.glyphs.iter().find(|glyph| glyph.unicodes.contains(&u32::from(of))).map(|glyph| glyph.name.as_str());
    let x_height = outline(named(script.measure())?).map(|path| top(&path)).filter(|height| *height > 0.0)?;
    let mut letters = Vec::new();
    for name in script.letters() {
        let Some(glyph) = code(name).and_then(named) else { continue };
        letters.extend(outline(glyph).map(|path| (name.to_owned(), vec![path])));
        let form = match name.chars().next() {
            Some(c) if c.is_lowercase() && name.chars().count() == 1 => SMALL_CAPITAL,
            Some(c) if c.is_ascii_digit() => OLD_STYLE,
            _ => continue,
        };
        letters.extend(outline(&format!("{glyph}{form}")).map(|path| (format!("{name}{form}"), vec![path])));
    }
    Some(Letters { x_height, letters })
}

/// The letter a file is called after: `a.png`, `adieresis.png` or `ä.png`; `None` for any other name.
pub fn letter_of_file(data: &GlyphData, file: &Path) -> Option<String> {
    let stem = file.file_stem()?.to_str()?;
    let mut all = stem.nfc();
    if let (Some(one), None) = (all.next(), all.next()) {
        return Some(one.to_string());
    }
    data.lookup(stem, &[]).unicode.and_then(|code| char::from_u32(code.value)).map(String::from)
}

/// The x-height and the height of the capitals of a master, for [`Reading::for_font`].
pub fn heights(font: &Font, master: &str) -> Option<(f64, f64)> {
    let master = font.master(master).ok()?;
    let of = |kind: &str, usual: f64| font.metric_pos(master, kind, usual);
    Some((of(metric::X_HEIGHT, 500.0), of(metric::CAP_HEIGHT, 700.0)))
}

fn folders() -> Vec<PathBuf> {
    if cfg!(target_arch = "wasm32") {
        return Vec::new();
    }
    let var = |name: &str| std::env::var_os(name).map(PathBuf::from).filter(|path| path.is_absolute());
    let mut out = Vec::new();
    if cfg!(target_os = "macos") {
        out.extend(var("HOME").map(|home| home.join("Library/Fonts")));
        out.extend(["/Library/Fonts", "/System/Library/Fonts"].map(PathBuf::from));
    } else if cfg!(target_os = "windows") {
        out.extend(var("LOCALAPPDATA").map(|local| local.join("Microsoft/Windows/Fonts")));
        out.extend(var("WINDIR").map(|windows| windows.join("Fonts")));
    } else {
        out.extend(var("HOME").into_iter().flat_map(|home| [home.join(".local/share/fonts"), home.join(".fonts")]));
        out.extend(["/usr/local/share/fonts", "/usr/share/fonts"].map(PathBuf::from));
    }
    out
}

fn files(cancel: &dyn Fn() -> bool) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut open: Vec<(PathBuf, usize)> = folders().into_iter().rev().map(|folder| (folder, 0)).collect();
    let mut seen = 0usize;
    while let Some((folder, depth)) = open.pop() {
        let Ok(entries) = std::fs::read_dir(&folder) else { continue };
        let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
        paths.sort();
        for path in paths {
            seen += 1;
            if seen > MOST_FILES || cancel() {
                return out;
            }
            let font = path
                .extension()
                .and_then(|kind| kind.to_str())
                .is_some_and(|kind| ["ttf", "otf", "ttc", "otc"].contains(&kind.to_lowercase().as_str()));
            match std::fs::metadata(&path) {
                Ok(meta) if meta.is_dir() && depth < DEPTH => open.push((path, depth + 1)),
                Ok(meta) if meta.is_file() && font && meta.len() <= LARGEST => out.push(path),
                _ => {}
            }
        }
    }
    out
}

/// The family of an upright face for text of about the usual weight; `None` for any other, whose letters say little about
/// those of a page.
fn for_text(bytes: &[u8], kind: Kind) -> Option<String> {
    let font = FontRef::from_index(bytes, 0).ok()?;
    let os2 = font.os2().ok()?;
    let class = os2.s_family_class() >> 8;
    let written = class == 10 || os2.panose_10().first() == Some(&3);
    let fixed = font.post().is_ok_and(|post| post.is_fixed_pitch() != 0);
    let slanted = os2.fs_selection().bits() & 1 != 0;
    if !(300..=500).contains(&os2.us_weight_class()) || fixed || matches!(class, 9 | 12) || (written && kind == Kind::Print) {
        return None;
    }
    if slanted && !written {
        return None;
    }
    let name = |id| font.localized_strings(id).english_or_first().map(|name| name.to_string());
    name(skrifa::string::StringId::TYPOGRAPHIC_FAMILY_NAME).or_else(|| name(skrifa::string::StringId::FAMILY_NAME))
}

type Known = Vec<((Script, Kind), Arc<Vec<Letters>>)>;

/// The letters of the fonts on the computer that have the script, one style of a family. They are read once.
pub fn on_computer(script: Script, kind: Kind, cancel: &dyn Fn() -> bool) -> Arc<Vec<Letters>> {
    static KNOWN: Mutex<Known> = Mutex::new(Vec::new());
    let known = || KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((_, letters)) = known().iter().find(|(of, _)| *of == (script, kind)) {
        return Arc::clone(letters);
    }
    let mut out = Vec::new();
    let mut families = HashSet::new();
    // The folders are named by no parameter, and the reply tells nothing of the files.
    crate::file_access::unguarded(|| {
        let read = |path: &Path| std::fs::read(path).ok();
        for path in files(cancel) {
            if out.len() >= MOST_ON_COMPUTER || cancel() {
                break;
            }
            let Some(bytes) = read(&path) else { continue };
            // A font another program put there can be broken in any way.
            let letters = crate::guard::catch_panic_in("the fonts on the computer", || {
                let family = for_text(&bytes, kind)?;
                if families.contains(&family) { None } else { Some((family, of_file(&bytes, 0, script)?)) }
            });
            if let Ok(Some((family, letters))) = letters {
                families.insert(family);
                out.push(letters);
            }
        }
    });
    let out = Arc::new(out);
    if !cancel() {
        known().push(((script, kind), Arc::clone(&out)));
    }
    out
}

/// Gives the reading, before its first page, the letters of `fonts`, those that say most first.
pub fn hand_to<'l>(reading: &mut Reading, fonts: impl IntoIterator<Item = &'l Letters>) {
    for (number, font) in (0..u16::MAX).zip(fonts) {
        reading.compare_with(number, font.x_height, font.letters.iter().map(|(name, paths)| (name.as_str(), paths.clone())));
    }
}

#[derive(Default)]
struct Pen(BezPath);

impl OutlinePen for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to((f64::from(x), f64::from(y)));
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to((f64::from(x), f64::from(y)));
    }

    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        self.0.quad_to((f64::from(cx), f64::from(cy)), (f64::from(x), f64::from(y)));
    }

    fn curve_to(&mut self, ax: f32, ay: f32, bx: f32, by: f32, x: f32, y: f32) {
        self.0.curve_to((f64::from(ax), f64::from(ay)), (f64::from(bx), f64::from(by)), (f64::from(x), f64::from(y)));
    }

    fn close(&mut self) {
        self.0.close_path();
    }
}
