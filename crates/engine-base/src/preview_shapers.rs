//! The shapers the previews shape with: the preview font of a master, or of a static instance. `preview.render` takes
//! the `GSUB`-only font ([`shaper`]), `textPreview.layout` the full one with `GPOS` ([`full_shaper`]).
//!
//! A master's shaper comes from the document's last feature compile while that describes the font (`GSUB` only), else
//! from the preview build kept for the revision, else from a build made here and kept for the other readers. An
//! instance's comes from a build of the instance, whose parameters change its features and, in the full font, whose
//! kerning and marks are the instance's. The last [`MAX_SHAPERS`] are kept by document revision and
//! state of the included files ([`crate::kept_files`]).
//!
//! [`text_shaper`] is for everything that shows text: it has a shaper for code with an error too. What counts, in this order:
//! 1. the compile of the code, which is what an export gives;
//! 2. the layout tables of the compiled font the document was opened from, while it has the glyphs and the code it was opened
//!    with ([`opened`]). Moved anchors, kerning and widths don't matter, as lines take those from the font itself;
//! 3. a compile without what has the errors ([`glyphcraft_compile::without_faults`]).

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::sync::Arc;

pub use glyphcraft_compile::live::code_differs_by_master;
use glyphcraft_compile::preview::{PreviewFont, PreviewKind, instance_layout_font_of, private_use_code_point};
use glyphcraft_compile::without_faults::without_faults;
use glyphcraft_compile::{CompileError, DataRef, Options};
pub use glyphcraft_fea::FeatureSummary;
use glyphcraft_fea::LayoutTable;
use glyphcraft_model::{Font, LayoutTables, OpenedLayout, Target};
use glyphcraft_tables::sfnt::{self, Flavour, SfntFont};
use glyphcraft_textlayout::{PreviewShaper, shaping::Tag};

use crate::feature_state::{SessionFeaturesExt as _, SharedBuild, Standing, build_previews};
use crate::file_access::PerReader;
use crate::{EngineError, Result, Session};

/// Shapers kept.
const MAX_SHAPERS: usize = 8;

/// Most bytes of an opened font's layout tables that are kept. Those of a font for Chinese with 65,535 glyphs have less than 1 MB.
const MAX_OPENED: usize = 32 << 20;
/// What a shaper reads of a font.
const SHAPED_WITH: [&[u8; 4]; 8] = [b"head", b"hhea", b"maxp", b"hmtx", b"cmap", b"GDEF", b"GSUB", b"GPOS"];

/// Where a preview font is made: a master, or the static instance at an index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PreviewPlace {
    Master(String),
    Instance(usize),
}

/// A document, its revision, its included files, the place and whether the font is the full one.
type Key = (u64, u64, u64, PreviewPlace, bool);

/// One list for each reader ([`PerReader`]).
#[derive(Default)]
struct Shapers(PerReader<Kept>);

type Kept = VecDeque<(Key, std::result::Result<Arc<PreviewShaper>, String>)>;

/// The shaper of a preview font.
pub fn shaper_of(preview: &PreviewFont) -> std::result::Result<Arc<PreviewShaper>, String> {
    let tags: Vec<Tag> = preview.features.iter().map(|f| f.tag).collect();
    PreviewShaper::new(Arc::from(preview.bytes.as_slice()), &preview.glyph_order, &preview.private_use, &tags)
        .map(|shaper| Arc::new(shaper.with_generated(&preview.generated)))
        .map_err(|e| e.to_string())
}

/// The compile options a preview font of the active document is built with: the session's glyph data, and the folder
/// included feature files are read from.
pub fn build_options(s: &Session) -> Result<Options> {
    let cx = crate::cmd::features_check::check_context(s)?;
    Ok(Options {
        glyph_data: DataRef(Some(cx.glyph_data)),
        feature_dir: cx.include_dir,
        include_check: crate::file_access::include_check(),
        include_texts: cx.include_texts,
        automatic: cx.automatic,
        ..Options::default()
    })
}

/// The shaper of the active document's `GSUB`-only preview font at `place`, or why its feature code gives none.
pub fn shaper(s: &mut Session, place: &PreviewPlace) -> Result<std::result::Result<Arc<PreviewShaper>, String>> {
    kept_or_built(s, place, false)
}

/// The shaper of the active document's full preview font (`GSUB` and `GPOS`) at `place`, as Text Preview shapes.
pub fn full_shaper(s: &mut Session, place: &PreviewPlace) -> Result<std::result::Result<Arc<PreviewShaper>, String>> {
    kept_or_built(s, place, true)
}

pub fn kept_or_built(s: &mut Session, place: &PreviewPlace, full: bool) -> Result<std::result::Result<Arc<PreviewShaper>, String>> {
    let doc = s.doc()?;
    let key: Key = (doc.id, doc.revision, s.includes_seen(doc).key, place.clone(), full);
    if let Some((_, kept)) = s.slot_mut::<Shapers>().0.get_mut().iter().find(|(k, _)| *k == key) {
        return Ok(kept.clone());
    }
    let made = build(s, place, full)?;
    // A stopped build says nothing of the document.
    crate::work::check()?;
    let kept = s.slot_mut::<Shapers>().0.get_mut();
    while kept.len() >= MAX_SHAPERS {
        kept.pop_front();
    }
    kept.push_back((key, made.clone()));
    Ok(made)
}

/// What text is shaped with, also while the feature code has an error.
#[derive(Clone, Debug)]
pub struct TextShaper {
    pub shaper: Arc<PreviewShaper>,
    pub features: Vec<FeatureSummary>,
    /// Why the code as it stands gives no shaper.
    pub wrong: Option<String>,
    /// What of the code is left out for its errors.
    pub left_out: Vec<String>,
}

/// A shaper for code with an error: with its features, and what of the code is left out.
type Standin = (Arc<PreviewShaper>, Vec<FeatureSummary>, Vec<String>);

/// The last text shapers for code with an error.
#[derive(Default)]
struct Standins(PerReader<VecDeque<(Key, Option<Standin>)>>);

/// The shaper for text of the active document at `place`; `Err` says why there is none. See the top of this file for what counts.
pub fn text_shaper(s: &mut Session, place: &PreviewPlace) -> Result<std::result::Result<TextShaper, String>> {
    let wrong = match full_shaper(s, place)? {
        Ok(shaper) => return Ok(Ok(TextShaper { shaper, features: Vec::new(), wrong: None, left_out: Vec::new() })),
        Err(wrong) => wrong,
    };
    let doc = s.doc()?;
    let key: Key = (doc.id, doc.revision, s.includes_seen(doc).key, place.clone(), true);
    let kept = s.slot_mut::<Standins>().0.get_mut().iter().find(|(k, _)| *k == key).map(|(_, made)| made.clone());
    let made = match kept {
        Some(made) => made,
        None => {
            let made = standin(s, place)?;
            crate::work::check()?;
            let kept = s.slot_mut::<Standins>().0.get_mut();
            while kept.len() >= MAX_SHAPERS {
                kept.pop_front();
            }
            kept.push_back((key, made.clone()));
            made
        }
    };
    Ok(match made {
        Some((shaper, features, left_out)) => Ok(TextShaper { shaper, features, wrong: Some(wrong), left_out }),
        None => Err(wrong),
    })
}

fn standin(s: &Session, place: &PreviewPlace) -> Result<Option<Standin>> {
    let font = &s.doc()?.font;
    if let Some((shaper, features)) = opened(font) {
        return Ok(Some((shaper, features, Vec::new())));
    }
    let target = match place {
        PreviewPlace::Master(id) => Target::Master(id.clone()),
        PreviewPlace::Instance(i) => Target::Instance(*i),
    };
    Ok(match without_faults(font, &target, &build_options(s)?) {
        Ok(made) => shaper_of(&made.font).ok().map(|shaper| (shaper, made.font.features, made.left_out)),
        Err(CompileError::Cancelled) => return Err(EngineError::Cancelled),
        Err(_) => None,
    })
}

/// A number for what a compile of the substitutions reads of `font`: its glyphs with their characters, and the feature code.
/// Drawing changes nothing in it.
pub fn text_state(font: &Font) -> u64 {
    let mut hasher = DefaultHasher::new();
    for glyph in font.glyphs.iter() {
        (glyph.name.as_str(), &glyph.unicodes, glyph.export).hash(&mut hasher);
    }
    let features = &font.features;
    for (kind, list) in [&features.prefixes, &features.classes, &features.features].into_iter().enumerate() {
        for entry in list {
            (kind, &entry.name, &entry.code, entry.automatic, entry.disabled).hash(&mut hasher);
        }
    }
    hasher.finish()
}

/// Keeps in `font`, as it was just read from the compiled font `sfnt`, the layout tables of that. A font whose tables are
/// larger than [`MAX_OPENED`] or damaged keeps none: its text waits for the compile.
pub fn keep_opened(font: &mut Font, sfnt: &[u8], face: Option<u32>, read: glyphcraft_decompile::ReadLayout) {
    let Ok(whole) = sfnt::read(sfnt, face.unwrap_or(0)) else { return };
    let mut shaped = SfntFont::new(Flavour::TrueType);
    let mut size = 0usize;
    for tag in SHAPED_WITH {
        let Some(table) = whole.get(*tag) else { continue };
        size = size.saturating_add(table.len());
        if size > MAX_OPENED {
            return;
        }
        shaped.insert(*tag, table.to_vec());
    }
    let Ok(bytes) = sfnt::write(&shaped, &sfnt::WriteOptions::default()) else { return };
    let gone = (0..=u16::MAX).zip(read.names).filter(|(_, name)| font.glyph(name).is_none()).collect();
    let tables = LayoutTables { font: bytes, gone, given_back: read.given_back, of: text_state(font) };
    font.source.opened_layout = OpenedLayout(Some(Arc::new(tables)));
}

/// Keeps the layout tables of `read`, a font just opened, in `renamed`: the same with other names for its glyphs, in the
/// same order. The tables know glyphs by their place, so they still speak of the same ones.
pub fn keep_opened_renamed(read: &Font, renamed: &mut Font) {
    let Some(tables) = read.source.opened_layout.0.as_ref().filter(|tables| tables.of == text_state(read)) else { return };
    let (font, gone, given_back) = (tables.font.clone(), tables.gone.clone(), tables.given_back.clone());
    renamed.source.opened_layout = OpenedLayout(Some(Arc::new(LayoutTables { font, gone, given_back, of: text_state(renamed) })));
}

/// The shaper of the layout tables `font` was opened with, and their features; `None` when it was not opened from a compiled
/// font, or a glyph, a character or the code was changed since: the tables would then speak of other glyphs.
pub fn opened(font: &Font) -> Option<(Arc<PreviewShaper>, Vec<FeatureSummary>)> {
    let tables = font.source.opened_layout.0.as_ref().filter(|tables| tables.of == text_state(font))?;
    let mut own = font.glyphs.iter();
    let count = font.glyphs.iter().count().saturating_add(tables.gone.len());
    let mut names: Vec<String> = Vec::with_capacity(count);
    for gid in (0..=u16::MAX).take(count) {
        names.push(match tables.gone.get(&gid) {
            Some(name) => name.clone(),
            None => own.next()?.name.clone(),
        });
    }
    // Glyphs without a character get one, as in a preview font, which no glyph of the font has.
    let taken: HashSet<u32> = font.glyphs.iter().flat_map(|glyph| glyph.unicodes.iter().copied()).collect();
    let mut free = (0..).map_while(private_use_code_point).filter(|code| !taken.contains(code));
    let bare = |name: &String| font.glyph(name).is_none_or(|glyph| glyph.unicodes.is_empty());
    let private_use: Vec<(u32, u16)> =
        (0..=u16::MAX).zip(&names).skip(1).filter(|(_, name)| bare(name)).map_while(|(gid, _)| Some((free.next()?, gid))).collect();
    let features = features_of(&sfnt::read(&tables.font, 0).ok()?);
    let tags: Vec<Tag> = features.iter().map(|feature| feature.tag).collect();
    let shaper = PreviewShaper::new(Arc::from(tables.font.as_slice()), &names, &private_use, &tags).ok()?;
    Some((Arc::new(shaper.with_generated(&tables.given_back)), features))
}

/// The features of a compiled font, each once per table; none when its lists are damaged.
fn features_of(font: &SfntFont) -> Vec<FeatureSummary> {
    let mut found: BTreeMap<(bool, [u8; 4]), (Vec<(Tag, Tag)>, HashSet<u16>)> = BTreeMap::new();
    for entry in glyphcraft_tables::features::list_features(font).unwrap_or_default() {
        let (systems, lookups) = found.entry((entry.table == *b"GPOS", entry.feature)).or_default();
        let system = (Tag::new(&entry.script), Tag::new(&entry.language));
        if !systems.contains(&system) {
            systems.push(system);
        }
        lookups.extend(entry.lookups);
    }
    let summary = |((gpos, tag), (language_systems, lookups)): ((bool, [u8; 4]), (Vec<(Tag, Tag)>, HashSet<u16>))| FeatureSummary {
        tag: Tag::new(&tag),
        table: if gpos { LayoutTable::Gpos } else { LayoutTable::Gsub },
        language_systems,
        lookups: lookups.len(),
    };
    found.into_iter().map(summary).collect()
}

fn build(s: &Session, place: &PreviewPlace, full: bool) -> Result<std::result::Result<Arc<PreviewShaper>, String>> {
    let doc = s.doc()?;
    let options = build_options(s)?;
    let master = match place {
        PreviewPlace::Master(master) => master,
        PreviewPlace::Instance(i) => {
            let kind = if full { PreviewKind::Full } else { PreviewKind::GsubOnly };
            return match instance_layout_font_of(&doc.font, *i, kind, &options) {
                Err(CompileError::Cancelled) => Err(EngineError::Cancelled),
                made => Ok(made.map_err(|e| e.to_string()).and_then(|f| shaper_of(&f))),
            };
        }
    };
    if !full
        && let Some(state) = s.feature_state()
        && state.master == *master
        && state.standing(s, doc) == Standing::Current
        && let Some(preview) = &state.preview
    {
        return Ok(shaper_of(preview));
    }
    let (builds, includes) = (s.preview_builds(), s.includes_seen(doc).key);
    let result = match builds.get(doc.id, doc.revision, master, includes) {
        Some(kept) => kept.result.clone(),
        None => {
            let result = build_previews(&doc.font, master, &options).map(Arc::new).map_err(Arc::new);
            if crate::work::cancelled() || result.as_ref().is_err_and(|e| matches!(**e, CompileError::Cancelled)) {
                return Err(EngineError::Cancelled);
            }
            builds.put(SharedBuild { doc: doc.id, revision: doc.revision, master: master.clone(), includes, result: result.clone() });
            result
        }
    };
    Ok(result.map_err(|e| e.to_string()).and_then(|b| shaper_of(if full { &b.full } else { &b.gsub_only })))
}
