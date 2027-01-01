//! A font with more glyphs than one font file holds, exported as several fonts that are installed beside each other: each with
//! its part of the characters ([`glyphcraft_compile::split`]) and a family name of its own.

use std::collections::{BTreeSet, HashSet};

use glyphcraft_compile::split::{self, Split};
use glyphcraft_compile::{MAX_FONT_GLYPHS, info, layout, lost_kerning, var};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::plist::{Array, Value as Plist};
use glyphcraft_model::{Font, ranges};
use serde_json::{Value, json};

use super::compile::{self, Job, Pick};
use super::font_names::{Names, each_params, in_stem};
use super::*;
use crate::params::Params;

/// The longest family name that is taken, in bytes.
const MAX_NAME_BYTES: usize = 256;
/// Most blocks that are named for all files.
const MAX_BLOCKS: usize = 1_024;
const UNICODE_RANGES: [&str; 2] = ["unicodeRanges", "openTypeOS2UnicodeRanges"];
const CODE_PAGES: [&str; 2] = ["codePageRanges", "openTypeOS2CodePageRanges"];
const CODE_PAGE_REST: &str = "codePageRangesUnsupportedBits";
/// The parameters that make a font of fewer glyphs than the document exports.
const SUBSETS: [&str; 2] = ["Keep Glyphs", "Remove Glyphs"];
/// The parameter that makes one of more glyphs.
const MORE: &str = "Export Glyphs";

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        query "file.exportSplit",
        "Files of a Split Font",
        [],
        None,
        "{split?: as in file.exportStatic, keepGlyphs?: [names], removeGlyphs?: [names], iconNames?: bool} the files an export divides a font into when it has more glyphs than one font file holds → {limit: how many glyphs a file holds, files: [{name: its family name, named: whether split gives that name, glyphs: how many it has, with .notdef, characters, scripts: [{script, name, characters}] (the most first), blocks: [{name, characters, fits: [places in files of the other files that have room for it]}]}] (empty when the font fits into one file)}",
        has_doc,
        files_of
    )]
}

/// What an export makes of the font, to see whether each of its fonts fits into one file by itself.
pub(super) enum Makes<'a> {
    Static(&'a [Job]),
    Variable(&'a [Option<usize>]),
}

impl Makes<'_> {
    /// Whether every font of these is small enough by its own Keep Glyphs, Remove Glyphs and Export Glyphs.
    fn each_fits(&self, font: &Font) -> bool {
        let states = |params: &glyphcraft_model::Params| SUBSETS.iter().chain([&MORE]).any(|name| params.get(name).is_some());
        let lists = states(&font.info.params) || font.masters.iter().any(|m| states(&m.params)) || font.instances.iter().any(|i| states(&i.params));
        lists
            && match self {
                Makes::Static(jobs) => jobs.iter().all(|job| split::fits(font, &job.target, MAX_FONT_GLYPHS)),
                Makes::Variable(settings) => settings.iter().all(|setting| var::fits_in_one_file(font, *setting).is_ok()),
            }
    }
}

/// One file as the parameter `split` has it.
#[derive(Default)]
struct Chosen {
    name: Option<String>,
    blocks: Vec<String>,
}

fn chosen(p: &Params) -> Result<Vec<Chosen>> {
    let Some(files) = p.opt_object("split")?.and_then(|split| split.get("files")).filter(|files| !files.is_null()) else { return Ok(Vec::new()) };
    let files = files.as_array().filter(|files| files.len() <= split::MAX_FILES);
    let files = files.ok_or_else(|| p.bad(format!("`split.files` is a list of at most {} files", split::MAX_FILES)))?;
    let mut blocks = 0usize;
    files
        .iter()
        .map(|file| {
            let name = match file.get("name") {
                None | Some(Value::Null) => None,
                Some(name) => {
                    let name = name.as_str().map(str::trim).filter(|name| name.len() <= MAX_NAME_BYTES && !name.chars().any(char::is_control));
                    let name = name.ok_or_else(|| p.bad("`name` of a file in `split` must be a family name"))?;
                    Some(name.to_owned()).filter(|name| !name.is_empty())
                }
            };
            let named = match file.get("blocks") {
                None | Some(Value::Null) => Vec::new(),
                Some(list) => {
                    let names = list.as_array().and_then(|list| list.iter().map(|name| name.as_str().map(str::to_owned)).collect::<Option<Vec<_>>>());
                    names.ok_or_else(|| p.bad("`blocks` of a file in `split` must be a list of names"))?
                }
            };
            blocks = blocks.saturating_add(named.len());
            if blocks > MAX_BLOCKS {
                return Err(p.bad(format!("`split` names more than {MAX_BLOCKS} blocks")));
            }
            Ok(Chosen { name, blocks: named })
        })
        .collect()
}

/// A font divided into files.
pub(super) struct Parts<'f> {
    font: &'f Font,
    split: Split,
    /// The family name of the font, and of each file with whether it was chosen.
    family: String,
    names: Vec<(String, bool)>,
    /// The code page bits of all its characters.
    pages: BTreeSet<u32>,
}

/// The files of `font`; `None` when it fits into one. `title` stands for a family without a name.
pub(super) fn parts<'f>(p: &Params, font: &'f Font, data: &GlyphData, title: &str, makes: &[Makes<'_>]) -> Result<Option<Parts<'f>>> {
    let chosen = chosen(p)?;
    if split::count(font) <= MAX_FONT_GLYPHS || (!makes.is_empty() && makes.iter().all(|makes| makes.each_fits(font))) {
        return Ok(None);
    }
    crate::work::check()?;
    let blocks: Vec<Vec<String>> = chosen.iter().map(|file| file.blocks.clone()).collect();
    Ok(split::split(font, data, &blocks, MAX_FONT_GLYPHS).map(|split| Parts::new(font, split, &chosen, title)))
}

/// What a PostScript name keeps of a family name.
fn squeezed(name: &str) -> String {
    name.chars().filter(char::is_ascii_alphanumeric).collect()
}

impl<'f> Parts<'f> {
    fn new(font: &'f Font, split: Split, chosen: &[Chosen], title: &str) -> Self {
        let family = if font.family_name.trim().is_empty() { title } else { font.family_name.as_str() }.to_owned();
        let own = |at: usize| split.files.get(at).and_then(|file| file.chosen).and_then(|at| chosen.get(at)).and_then(|file| file.name.clone());
        let first = own(0).unwrap_or_else(|| family.clone());
        let names = split
            .files
            .iter()
            .enumerate()
            .map(|(at, file)| match own(at) {
                Some(name) => (name, true),
                None if at == 0 => (family.clone(), false),
                None => (format!("{first} {}", file.suffix), false),
            })
            .collect();
        let pages = ranges::code_page_bits(&codes(font));
        Parts { font, split, family, names, pages }
    }

    pub(super) fn len(&self) -> usize {
        self.split.files.len()
    }

    pub(super) fn name(&self, at: usize) -> &str {
        self.names.get(at).map_or(self.family.as_str(), |(name, _)| name.as_str())
    }

    /// The files that are still too large, each with what to say about it.
    pub(super) fn too_large(&self) -> Vec<(usize, String)> {
        let large = self.split.files.iter().enumerate().filter(|(_, file)| file.count > MAX_FONT_GLYPHS);
        large
            .map(|(at, file)| (at, format!("{} has {} glyphs, and a font file holds at most {MAX_FONT_GLYPHS}", self.name(at), file.count)))
            .collect()
    }

    /// Two files with one family name, which could not be installed beside each other.
    pub(super) fn same_name(&self) -> Option<&str> {
        let mut seen = HashSet::new();
        self.names.iter().map(|(name, _)| name.as_str()).find(|name| !seen.insert(name.to_lowercase()))
    }

    /// Refuses files that cannot be written beside each other.
    pub(super) fn check(&self, p: &Params) -> Result<()> {
        if let Some(name) = self.same_name() {
            return Err(p.bad(format!("two files of the split font have the family name {name}: give one of them another name")));
        }
        match self.too_large().into_iter().next() {
            Some((_, why)) => Err(p.bad(why)),
            None => Ok(()),
        }
    }

    /// What is lost between the files, and the rules that no file has because their glyphs aren't exported.
    pub(super) fn warnings(&self, data: &GlyphData) -> Vec<String> {
        let mut out: Vec<String> = layout::rules_without(self.font, data, &self.split.never_exported(self.font)).into_iter().collect();
        match self.split.rules_apart {
            0 => {}
            1 => out.push("1 rule left out: its glyphs are in different files".to_owned()),
            n => out.push(format!("{n} rules left out: their glyphs are in different files")),
        }
        out.extend(lost_kerning::apart_warning(&self.split.pairs_apart));
        out
    }

    /// The font of file `at`.
    pub(super) fn font(&self, at: usize) -> Result<Font> {
        let mut out = split::font_of(self.font, &self.split, at);
        // The glyphs of the other files are in it by name, so the font it is made of says whether there is a space.
        if at == 0
            && let Some(spaced) = with_space(self.font, &out)?
        {
            out = spaced;
        }
        let name = self.name(at);
        if at > 0 || name != self.family {
            let suffix = name.strip_prefix(self.family.as_str()).map(str::trim).filter(|rest| !rest.is_empty());
            let suffix = suffix.or_else(|| self.split.files.get(at).map(|file| file.suffix.as_str()).filter(|suffix| !suffix.is_empty()));
            let (stem, new_stem) = (squeezed(&self.family), squeezed(name));
            let family = |value: &str| match (value.strip_prefix(self.family.as_str()), suffix) {
                (Some(rest), _) => format!("{name}{rest}"),
                // A name in another language.
                (None, Some(suffix)) => format!("{value} {suffix}"),
                (None, None) => name.to_owned(),
            };
            let stem = |value: &str| match value.strip_prefix(stem.as_str()).filter(|_| !stem.is_empty() && !new_stem.is_empty()) {
                Some(rest) => format!("{new_stem}{rest}"),
                None => in_stem(value, &suffix.map(squeezed).filter(|suffix| !suffix.is_empty()).unwrap_or_else(|| at.saturating_add(1).to_string())),
            };
            Names { family: &family, stem: &stem }.give(&mut out);
            out.family_name = name.to_owned();
        }
        self.bits(&mut out, at);
        Ok(out)
    }

    /// Takes the stated Unicode ranges out, which the compiler then reads off the characters, and the stated code pages whose
    /// characters went to another file.
    fn bits(&self, font: &mut Font, at: usize) {
        let here = ranges::code_page_bits(&codes(font));
        each_params(font, |params| {
            params.0.retain(|param| !UNICODE_RANGES.contains(&param.name.as_str()) && param.name != CODE_PAGE_REST);
            params.0.retain_mut(|param| {
                if !CODE_PAGES.contains(&param.name.as_str()) {
                    return true;
                }
                let stated = info::code_pages(&param.value).unwrap_or_default();
                // A page no character stands for is the designer's word about the whole font, so it stays with the first file.
                let kept = stated.into_iter().filter(|bit| here.contains(bit) || (at == 0 && !self.pages.contains(bit)));
                let items: Vec<Plist> = kept.map(|bit| Plist::String(format!("bit {bit}").into())).collect();
                let any = !items.is_empty();
                param.set_value(Plist::Array(Array { items, ..Array::default() }));
                any
            });
        });
    }

    fn json(&self, data: &GlyphData) -> Vec<Value> {
        let files = self.split.files.iter().zip(&self.names);
        files
            .map(|(file, (name, named))| {
                let scripts: Vec<Value> = file
                    .scripts
                    .iter()
                    .map(|(script, count)| json!({ "script": script, "name": data.script_display_name(script), "characters": count }))
                    .collect();
                let blocks: Vec<Value> =
                    file.blocks.iter().map(|block| json!({ "name": block.name, "characters": block.characters, "fits": block.fits })).collect();
                let characters: usize = file.blocks.iter().map(|block| block.characters).sum();
                json!({ "name": name, "named": named, "glyphs": file.count, "characters": characters, "scripts": scripts, "blocks": blocks })
            })
            .collect()
    }
}

/// `out`, the first file of `font`, with a space when `font` has none. The limit of [`crate::export_steps::with_space`] counts
/// every glyph, so it is asked about a font of the exported ones alone.
fn with_space(font: &Font, out: &Font) -> Result<Option<Font>> {
    if font.glyph("space").is_some() {
        return Ok(None);
    }
    let mut own = out.clone();
    own.glyphs.retain(|glyph| glyph.export);
    let Some(spaced) = crate::export_steps::with_space(&own)? else { return Ok(None) };
    let Some(space) = spaced.glyph("space") else { return Ok(None) };
    let mut out = out.clone();
    out.glyphs.push((**space).clone());
    Ok(Some(out))
}

fn codes(font: &Font) -> BTreeSet<u32> {
    font.glyphs.iter().filter(|glyph| glyph.export).flat_map(|glyph| glyph.unicodes.iter().copied()).collect()
}

/// Whether `warning` tells of rules that one file lacks: in a split font most of them are in another file, and
/// [`Parts::warnings`] tells of those that are in none.
pub(super) fn of_one_file(warning: &str) -> bool {
    layout::tells_rules_left_out(warning)
}

fn files_of(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("file.exportSplit", v)?;
    let doc = s.doc()?;
    let data = s.glyph_data_of(doc)?;
    let chosen = super::compile_export::subset(&p, &doc.font)?;
    let font = chosen.as_ref().unwrap_or(&doc.font);
    let jobs = compile::jobs_noting(font, &Pick::Exportable, false, &p, &mut Vec::new()).unwrap_or_default();
    let mut makes = vec![Makes::Static(&jobs)];
    let own = if font.masters.len() > 1 { var::with_subspace_settings(font)? } else { None };
    let settings = var::variable_targets(own.as_ref().unwrap_or(font));
    if font.masters.len() > 1 {
        makes.push(Makes::Variable(&settings));
    }
    let parts = parts(&p, font, &data, &doc.title, &makes)?;
    Ok(json!({ "limit": MAX_FONT_GLYPHS, "files": parts.map_or_else(Vec::new, |parts| parts.json(&data)) }))
}
