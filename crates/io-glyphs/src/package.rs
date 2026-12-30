//! The package form, `.glyphspackage`: the same document split into files in a directory.
//!
//! - `fontinfo.plist`: everything except the glyphs.
//! - `order.plist`: the glyph names in glyph order. Unlike the other files it does not end in a
//!   line break.
//! - `glyphs/<name>.glyph`: one glyph each. The file name is the glyph name with `_` after every
//!   uppercase letter and a leading `.` turned into `_` (`A_.glyph`, `_notdef.glyph`); a glyph
//!   stored under another name keeps it in [`Glyph::file_name`](glyphcraft_model::Glyph).
//! - `UIState.plist`: the edit tabs' display strings (`displayStrings`). Other keys of this file and
//!   of `kerning.plist` stay in [`Font::files`], in a file without the keys read, and are written
//!   back beside them.
//! - Format version 4 only: `features/*.fea` with each prefix's, class's and feature's code (the
//!   entry in `fontinfo.plist` names its file in `file`), `kerning.plist` with the kerning tables
//!   and the contextual kerning, and `note.md` with the font note. Version 3 keeps these in `fontinfo.plist`.
//! - Anything else is kept in [`Font::files`] and written back unchanged.
//!
//! The reader moves the side files' contents into the root dictionary before reading it, so a
//! package and a single file of the same font give the same model; the writer moves them back.
//! Feature files are named `tag.fea`, `@Class.fea` and `_Prefix.fea`; `.2`, `.3`… goes before the
//! extension of a name an earlier file has. A snippet stored under another name keeps it, unless
//! an earlier one has it.
//!
//! The functions here work on file contents by relative path; reading and writing the directory
//! is the caller's job, so they also run in the browser.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use glyphcraft_model::{FileStore, Font, SourceFormat};
use glyphcraft_plist::openstep::{self, Dialect};
use glyphcraft_plist::{Array, Dict, Layout, Num, Str, Value};

use crate::lenient::MAX_WARNINGS;
use crate::{GlyphsError, Result, bad, read_root, take, unread, write_root};

/// A package's files: relative path (with `/`) → contents.
pub type Files = BTreeMap<String, Vec<u8>>;

const FONTINFO: &str = "fontinfo.plist";
const ORDER: &str = "order.plist";
const GLYPHS_DIR: &str = "glyphs/";
const UI_STATE: &str = "UIState.plist";
const KERNING: &str = "kerning.plist";
const NOTE: &str = "note.md";
const FEATURES_DIR: &str = "features/";
/// The keys `kerning.plist` holds, in the order the writer puts them (sorted).
const KERNING_KEYS: [&str; 4] = ["kerningContext", "kerningLTR", "kerningRTL", "kerningVertical"];
/// The feature lists, with the key that names each item and the file-name rule's prefix.
const FEATURE_LISTS: [(&str, &str, &str); 3] = [("featurePrefixes", "name", "_"), ("classes", "name", "@"), ("features", "tag", "")];

/// The names of the feature files given out so far. The reader and the writer go through the
/// snippets in the same order, so both give a snippet the same name.
struct FeatureFileNames {
    taken: BTreeSet<String>,
    /// The last number tried for each stem.
    counts: BTreeMap<String, usize>,
}

impl FeatureFileNames {
    /// `other_files`: the paths of the package's files that belong to no snippet.
    fn new<'a>(other_files: impl Iterator<Item = &'a String>) -> Self {
        let taken = other_files.filter_map(|p| p.strip_prefix(FEATURES_DIR)).map(str::to_string).collect();
        Self { taken, counts: BTreeMap::new() }
    }

    /// The file of a snippet: `own`, the name it is stored under, unless an earlier file has it,
    /// else the rule's. Whether it is the rule's comes with it.
    fn next(&mut self, prefix: &str, name: &str, own: Option<&str>) -> (String, bool) {
        let rule = self.by_rule(prefix, name);
        match own.filter(|n| is_plain_file_name(n) && *n != rule && !self.taken.contains(*n)) {
            Some(own) => {
                self.taken.remove(&rule);
                self.taken.insert(own.to_string());
                (own.to_string(), false)
            }
            None => (rule, true),
        }
    }

    /// `prefix` + `name`, and while an earlier file has that name, `.2`, `.3`… before the
    /// extension. A character no file name can hold is `_`.
    fn by_rule(&mut self, prefix: &str, name: &str) -> String {
        let stem: String = prefix.chars().chain(name.chars()).map(|c| if matches!(c, '/' | '\\' | '\0') { '_' } else { c }).collect();
        let count = self.counts.entry(stem.clone()).or_insert(0);
        loop {
            *count = count.saturating_add(1);
            let file = if *count == 1 { format!("{stem}.fea") } else { format!("{stem}.{count}.fea") };
            if self.taken.insert(file.clone()) {
                return file;
            }
        }
    }
}

/// Takes the entries of a side file's dictionary whose keys are `read` and that `root` does not
/// have. `None` when nothing is left in it.
fn take_side_entries(side: Dict, read: impl Fn(&str) -> Option<&'static str>, root: &mut Dict) -> Option<Dict> {
    let mut rest = Dict::new();
    for (key, value) in side.entries {
        match read(key.as_str()) {
            Some(root_key) if root.get(root_key).is_none() => root.entries.push((root_key.into(), value)),
            _ => rest.entries.push((key, value)),
        }
    }
    (!rest.is_empty()).then_some(rest)
}

/// `entries` as a side file, with the entries the file kept in [`Font::files`] has under other keys.
fn with_kept_entries(mut entries: Dict, font: &Font, path: &str) -> Dict {
    let kept = font.files.0.get(path).and_then(|b| std::str::from_utf8(b).ok()).and_then(|t| openstep::parse(t).ok());
    if let Some(Value::Dict(kept)) = kept.map(|d| d.root) {
        for (key, value) in kept.entries {
            if entries.get(key.as_str()).is_none() {
                entries.entries.push((key, value));
            }
        }
        entries.entries.sort_by(|a, b| a.0.as_str().as_bytes().cmp(b.0.as_str().as_bytes()));
    }
    entries
}

fn is_plain_file_name(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\\', '\0'])
}

/// The file stem the reference gives a glyph's file.
pub fn glyph_file_stem(name: &str) -> String {
    let mut out = String::with_capacity(name.len() + 4);
    for (i, c) in name.chars().enumerate() {
        match c {
            '.' if i == 0 => out.push('_'),
            c if c.is_ascii_uppercase() => {
                out.push(c);
                out.push('_');
            }
            c => out.push(c),
        }
    }
    out
}

fn text<'a>(files: &'a Files, path: &str) -> Result<&'a str> {
    let bytes = files.get(path).ok_or_else(|| bad(path, "the package has no such file"))?;
    std::str::from_utf8(bytes).map_err(|_| bad(path, "not UTF-8 text"))
}

/// Whether a layer of the glyph file `glyph` has its shapes where format version `version` has none:
/// version 2 keeps them in `paths` and `components`, later ones in `shapes`.
fn has_shapes_of_other_version(glyph: &Value, version: i64) -> bool {
    let keys: &[&str] = if version < 3 { &["shapes"] } else { &["paths", "components"] };
    let filled = |layer: &Dict| keys.iter().any(|key| matches!(layer.get(key), Some(Value::Array(a)) if !a.items.is_empty()));
    let Some(Value::Array(layers)) = glyph.as_dict().and_then(|d| d.get("layers")) else { return false };
    layers.items.iter().filter_map(Value::as_dict).any(filled)
}

/// Whether the glyph file `glyph` has a color label written as only the versions on the other side of 4 write one: 4 has
/// components from 0 to 1, older ones have bytes.
fn has_colors_of_other_version(glyph: &Value, version: i64) -> bool {
    let other = |d: &Dict| {
        let Some(Value::Array(parts)) = d.get("color") else { return false };
        let mut parts = parts.items.iter().filter_map(Value::as_num).map(Num::as_f64);
        if version >= 4 { parts.any(|c| c > 1.0) } else { parts.any(|c| c.fract() != 0.0) }
    };
    let items = |d: &Dict, key: &str| match d.get(key) {
        Some(Value::Array(a)) => a.items.iter().filter_map(Value::as_dict).cloned().collect::<Vec<_>>(),
        _ => Vec::new(),
    };
    let Some(glyph) = glyph.as_dict() else { return false };
    let of_shape = |shape: &Dict| shape.get("attr").and_then(Value::as_dict).is_some_and(other);
    other(glyph) || items(glyph, "layers").iter().any(|layer| other(layer) || items(layer, "shapes").iter().any(of_shape))
}

/// The warning for `glyphs`, those of [`has_colors_of_other_version`].
fn other_colors_line(glyphs: &[String], version: i64) -> Option<String> {
    (!glyphs.is_empty()).then(|| {
        let written = if version >= 4 { "older than 4" } else { "4" };
        format!(
            "the package says that it is of format version {version}, but the colors of these glyphs are written as in version {written}, so they \
             are not shown: {}. A save that stopped halfway can leave a package like this; go back to a copy of it",
            some_named(glyphs)
        )
    })
}

/// The names of `glyphs`, of many the first ones and how many more there are.
fn some_named(glyphs: &[String]) -> String {
    let mut named: Vec<String> = glyphs.iter().take(MAX_NAMED).map(|n| format!("`{n}`")).collect();
    let more = glyphs.len().saturating_sub(MAX_NAMED);
    if more > 0 {
        named.push(format!("and {more} more"));
    }
    named.join(", ")
}

/// Most glyphs [`other_version_line`] names.
const MAX_NAMED: usize = 10;

/// The warning for `glyphs`, those of [`has_shapes_of_other_version`].
fn other_version_line(glyphs: &[String], version: i64) -> Option<String> {
    (!glyphs.is_empty()).then(|| {
        format!(
            "the package says that it is of format version {version}, but these glyphs are of another version, so their shapes are not shown and \
             their code points can be wrong: {}. Other glyphs can have wrong code points too. A save that stopped halfway can leave a package like this; go back to a copy of it",
            some_named(glyphs)
        )
    })
}

/// Reads a package from its files.
pub fn read_package(files: &Files) -> Result<Font> {
    read_package_reporting(files).map(|(font, _)| font)
}

/// [`read_package`], with warnings about what breaks the format's rules and was read in a plainer
/// form (the `lenient` module).
pub fn read_package_reporting(files: &Files) -> Result<(Font, Vec<String>)> {
    let info = openstep::parse(text(files, FONTINFO)?)?;
    let Value::Dict(mut root) = info.root else { return Err(bad(FONTINFO, "the top level is not a dictionary")) };
    if root.get("glyphs").is_some() {
        return Err(bad(FONTINFO, "glyphs belong in the glyphs folder"));
    }
    let version = match root.get(".formatVersion").and_then(Value::as_num) {
        Some(Num::Int(version)) => version,
        _ => 2,
    };
    let mut warnings = Vec::new();
    let mut consumed: Vec<String> = Vec::new();
    // What is left of a side file once the keys the root holds are read out of it.
    let mut left: BTreeMap<String, Dict> = BTreeMap::new();
    if files.contains_key(UI_STATE)
        && let Value::Dict(ui) = openstep::parse(text(files, UI_STATE)?).map_err(|e| bad(UI_STATE, e.to_string()))?.root
        && matches!(ui.get("displayStrings"), Some(Value::Array(_)))
        && root.get("DisplayStrings").is_none()
    {
        if let Some(rest) = take_side_entries(ui, |key| (key == "displayStrings").then_some("DisplayStrings"), &mut root) {
            left.insert(UI_STATE.into(), rest);
        }
        consumed.push(UI_STATE.into());
    }
    if files.contains_key(KERNING) {
        let Value::Dict(k) = openstep::parse(text(files, KERNING)?).map_err(|e| bad(KERNING, e.to_string()))?.root else {
            return Err(bad(KERNING, "the top level is not a dictionary"));
        };
        if let Some(rest) = take_side_entries(k, |key| KERNING_KEYS.into_iter().find(|known| *known == key), &mut root) {
            left.insert(KERNING.into(), rest);
        }
        consumed.push(KERNING.into());
    }
    if files.contains_key(NOTE) && root.get("note").is_none() {
        root.entries.push(("note".into(), Value::String(Str::new(text(files, NOTE)?))));
        consumed.push(NOTE.into());
    }
    // Feature code kept in files: put it where a single file has it, and remember each file name.
    let mut feature_files: Vec<Vec<Option<String>>> = Vec::new();
    for (list_key, _, _) in FEATURE_LISTS {
        let mut names = Vec::new();
        if let Some(Value::Array(items)) = root.get_mut(list_key) {
            for item in &mut items.items {
                let file = match item {
                    Value::Dict(d) if d.get("code").is_none() => d.get("file").and_then(Value::as_str).map(str::to_string),
                    _ => None,
                };
                if let (Some(file), Value::Dict(d)) = (&file, &mut *item) {
                    let path = format!("{FEATURES_DIR}{file}");
                    if is_plain_file_name(file) && files.contains_key(&path) {
                        let code = text(files, &path)?.to_string();
                        take(d, "file");
                        d.entries.push(("code".into(), Value::String(Str::new(code))));
                        consumed.push(path);
                        names.push(Some(file.clone()));
                        continue;
                    }
                    if warnings.len() < MAX_WARNINGS {
                        warnings.push(format!("the package has no feature file `{file}`, which its {list_key} name: its code is empty"));
                    }
                }
                names.push(None);
            }
        }
        feature_files.push(names);
    }
    let order: Vec<String> = match files.get(ORDER) {
        Some(_) => match openstep::parse(text(files, ORDER)?)?.root {
            Value::Array(a) => a.items.iter().filter_map(|v| v.as_str().map(str::to_string)).collect(),
            _ => return Err(bad(ORDER, "expected a list of glyph names")),
        },
        None => Vec::new(),
    };
    // Each glyph file, by glyph name.
    let mut by_name: BTreeMap<String, (String, Value)> = BTreeMap::new();
    let mut stray: Vec<(String, String)> = Vec::new();
    let mut of_other_version: Vec<String> = Vec::new();
    let mut colors_of_other_version: Vec<String> = Vec::new();
    for path in files.keys().filter(|p| p.starts_with(GLYPHS_DIR) && p.ends_with(".glyph")) {
        let stem = path.get(GLYPHS_DIR.len()..path.len() - ".glyph".len()).unwrap_or_default();
        if stem.contains('/') {
            continue;
        }
        let doc = openstep::parse(text(files, path)?).map_err(|e| bad(path, e.to_string()))?;
        let name =
            doc.root.as_dict().and_then(|d| d.get("glyphname")).and_then(Value::as_str).ok_or_else(|| bad(path, "a glyph file has no glyphname"))?;
        let name = name.to_string();
        if has_shapes_of_other_version(&doc.root, version) {
            of_other_version.push(name.clone());
        }
        if has_colors_of_other_version(&doc.root, version) {
            colors_of_other_version.push(name.clone());
        }
        stray.push((stem.to_string(), name.clone()));
        if by_name.insert(name.clone(), (stem.to_string(), doc.root)).is_some() {
            return Err(bad(path, format!("two glyph files hold `{name}`")));
        }
    }
    // Glyph order: as `order.plist` says, then any glyph it leaves out, by file name.
    let mut ordered: Vec<(String, Value)> = Vec::with_capacity(by_name.len());
    for name in &order {
        if let Some(entry) = by_name.remove(name) {
            ordered.push(entry);
        }
    }
    stray.sort();
    for (_, name) in stray {
        if let Some(entry) = by_name.remove(&name) {
            ordered.push(entry);
        }
    }
    let stems: Vec<String> = ordered.iter().map(|(s, _)| s.clone()).collect();
    root.entries.push((
        "glyphs".into(),
        Value::Array(Array { items: ordered.into_iter().map(|(_, v)| v).collect(), layout: Layout::Multiline, ..Default::default() }),
    ));
    warnings.extend(other_version_line(&of_other_version, version));
    warnings.extend(other_colors_line(&colors_of_other_version, version));
    let (mut font, root_warnings) = read_root(root)?;
    warnings.extend(root_warnings);
    font.source.format = SourceFormat::GlyphsPackage;
    for (i, stem) in stems.iter().enumerate() {
        if let Some(mut g) = font.glyphs.get_mut_at(i)
            && glyph_file_stem(&g.name) != *stem
        {
            g.file_name = Some(stem.clone());
        }
    }
    // A feature file whose name the rule would not give is remembered on its snippet.
    {
        let features = Arc::make_mut(&mut font.features);
        let lists = [&mut features.prefixes, &mut features.classes, &mut features.features];
        let mut names = FeatureFileNames::new(files.keys().filter(|p| !consumed.contains(p)));
        for ((list, (list_key, _, prefix)), read_names) in lists.into_iter().zip(FEATURE_LISTS).zip(&feature_files) {
            let places = unread::places(&font.extra, list_key);
            let read_names = read_names.iter().enumerate().filter(|(i, _)| !places.contains(i)).map(|(_, name)| name);
            for (snippet, read_name) in list.iter_mut().zip(read_names) {
                let (name, by_rule) = names.next(prefix, &snippet.name, read_name.as_deref());
                if !by_rule {
                    snippet.file_name = Some(name);
                }
            }
        }
    }
    let side: BTreeMap<String, Arc<[u8]>> = files
        .iter()
        .filter(|(p, _)| !consumed.contains(p))
        .filter(|(p, _)| p.as_str() != FONTINFO && p.as_str() != ORDER && !(p.starts_with(GLYPHS_DIR) && p.ends_with(".glyph")))
        .map(|(p, b)| (p.clone(), Arc::from(b.as_slice())))
        .chain(left.into_iter().map(|(p, d)| {
            // Any dialect: the file is read again before it is written.
            let text = openstep::write(&openstep::Document::new(Value::Dict(d)), Dialect::Glyphs3);
            (p, Arc::from(text.into_bytes()))
        }))
        .collect();
    font.files = Arc::new(FileStore(side));
    warnings.extend(crate::lenient::repair(&mut font));
    font.check()?;
    Ok((font, warnings))
}

/// Writes a document as a package's files.
pub fn write_package(font: &Font) -> Result<Files> {
    let (mut root, dialect) = write_root(font)?;
    let glyphs = match take(&mut root, "glyphs") {
        Some(Value::Array(a)) => a.items,
        _ => Vec::new(),
    };
    let write = |v: Value, d: Dialect| openstep::write(&openstep::Document::new(v), d).into_bytes();
    let mut out = Files::new();
    if let Some(strings) = take(&mut root, "DisplayStrings") {
        let mut ui = Dict::new();
        ui.entries.push(("displayStrings".into(), strings));
        out.insert(UI_STATE.into(), write(Value::Dict(with_kept_entries(ui, font, UI_STATE)), dialect));
    }
    if font.source.glyphs_version.unwrap_or(3) >= 4 {
        if let Some(Value::String(note)) = take(&mut root, "note") {
            out.insert(NOTE.into(), note.as_str().as_bytes().to_vec());
        }
        let mut kerning = Dict::new();
        for key in KERNING_KEYS {
            if let Some(table) = take(&mut root, key) {
                kerning.entries.push((key.into(), table));
            }
        }
        if !kerning.is_empty() {
            out.insert(KERNING.into(), write(Value::Dict(with_kept_entries(kerning, font, KERNING)), dialect));
        }
        let classes = crate::groups::classes(font);
        let lists = [font.features.prefixes.as_slice(), &classes, font.features.features.as_slice()];
        let mut names = FeatureFileNames::new(font.files.0.keys());
        for (snippets, (list_key, _, prefix)) in lists.into_iter().zip(FEATURE_LISTS) {
            let Some(Value::Array(items)) = root.get_mut(list_key) else { continue };
            // An item that could not be read has its code in the list, not in a file.
            let places = unread::written_places(&font.extra, list_key, snippets.len());
            let items = items.items.iter_mut().enumerate().filter(|(i, _)| !places.contains(i)).map(|(_, item)| item);
            for (item, snippet) in items.zip(snippets.iter()) {
                let Value::Dict(d) = item else { continue };
                let Some(Value::String(code)) = take(d, "code") else { continue };
                let (name, _) = names.next(prefix, &snippet.name, snippet.file_name.as_deref());
                // The name of a file the package did not have.
                take(d, "file");
                d.entries.push(("file".into(), Value::String(Str::new(name.as_str()))));
                d.entries.sort_by(|a, b| a.0.as_str().as_bytes().cmp(b.0.as_str().as_bytes()));
                out.insert(format!("{FEATURES_DIR}{name}"), code.as_str().as_bytes().to_vec());
            }
        }
    }
    out.insert(FONTINFO.into(), write(Value::Dict(root), dialect));
    let names: Vec<Value> = font.glyphs.iter().map(|g| Value::String(Str::new(g.name.as_str()))).collect();
    let mut order = openstep::Document::new(Value::Array(Array { items: names, layout: Layout::Multiline, ..Default::default() }));
    order.trailing = String::new();
    out.insert(ORDER.into(), openstep::write(&order, dialect).into_bytes());
    for (g, value) in font.glyphs.iter().zip(glyphs) {
        let stem = g.file_name.clone().unwrap_or_else(|| glyph_file_stem(&g.name));
        if stem.is_empty() || stem.contains(['/', '\\', '\0']) || stem == ".." {
            return Err(GlyphsError::Unsupported(format!("glyph `{}`: its name cannot be a file name in a package", g.name)));
        }
        let path = format!("{GLYPHS_DIR}{stem}.glyph");
        if out.insert(path.clone(), write(value, dialect)).is_some() {
            return Err(GlyphsError::Unsupported(format!("two glyphs would be written to {path}")));
        }
    }
    for (path, bytes) in &font.files.0 {
        out.entry(path.clone()).or_insert_with(|| bytes.to_vec());
    }
    Ok(out)
}
