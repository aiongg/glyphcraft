//! One feature file per target, from the entries (M8.3).
//!
//! Rows: `featureEditor.outputOrder`, `featureEditor.featureBody`, `featureEditor.classContent`,
//! `featureEditor.afdkoSyntax`, `featureCode.mm.singleSource`, `fontInfo.features.stylisticSetNames`
//! (the `featureNames` output), `kerning.groupClassNames`, `kerning.explicitKernFeature`,
//! `fea.featureNames`, `font.features.expandCode`'s data path.
//!
//! The pipeline for one entry, each pass returning its [`OffsetMap`]:
//! [`crate::tokens::expand`] → [`crate::lower::lower`] (`#ifdef VARIABLE` and the syntax
//! extensions) → [`crate::variable::lower`] (conditions and variable values; the condition
//! sets are numbered across the entries). Each entry becomes one
//! virtual file holding its full statement (`@Name = [ … ];`, `feature tag { … } tag;`,
//! a prefix's code as it is), and the root file includes them in the oracles' order: classes,
//! prefixes, features, each group in sidebar order. Disabled entries are left out. Kerning
//! groups the code refers to are defined as `@MMK_L_`/`@MMK_R_` classes before the first entry.
//!
//! The text around each entry's code is glyphsLib's, so [`Assembly::expanded_text`] equals the
//! `features.fea` glyphsLib writes for the same entries (with disabled entries left out), with
//! these differences:
//!
//! - feature notes are not written (fontc leaves them out too), except the name of a stylistic set
//!   that has no labels and is named there;
//! - a label in a language without a Windows language id is left out (as fontc does; glyphsLib
//!   stops with an error);
//! - the kerning-group classes the code uses are defined first; the reference compilers leave
//!   them undefined.
//!
//! The text around each entry follows glyphsLib's feature builder (`builder/features.py`,
//! Apache-2.0).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::Range;

use glyphcraft_fea::{Diagnostic, Limits, MAX_DIAGNOSTICS, MAX_INCLUDE_FILES, Severity, VirtualFiles};
use glyphcraft_model::{DEFAULT_LANGUAGE, Features, Font, Localized, Snippet, language_id};

use crate::fea_variable::{LowerTarget, VariableSyntax};
use crate::lower::FileState;
use crate::source_map::{EntryDiagnostic, EntryKind, EntryRange, EntryRef, OffsetMap, SourceMap};
use crate::{FeatureError, MAX_ENTRIES, MAX_ENTRY_BYTES, Target, TargetValues};

/// The path of the root file of every assembly.
pub const ROOT_FILE: &str = "features.fea";
/// The virtual file that defines the kerning-group classes the code uses.
pub const KERNING_GROUPS_FILE: &str = "entries/kerning-groups.fea";
/// The comment that marks where the generated kerning goes in a hand-written `kern` feature.
pub const AUTOMATIC_CODE_MARKER: &str = "# Automatic Code";
/// The printable characters that end a class name in feature code.
const NAME_ENDS: &str = " !'()*+,;<=>?@[\\]{}";
/// glyphsLib's name for a prefix without a name; no `# Prefix:` comment is written for it.
const ANONYMOUS_PREFIX: &str = "<anonymous>";

/// The assembled feature file of one target.
#[derive(Clone, Debug, PartialEq)]
pub struct Assembly {
    pub files: VirtualFiles,
    pub map: SourceMap,
    /// Rules the lowering left out because they can never apply, placed in their entries.
    pub warnings: Vec<EntryDiagnostic>,
    /// The condition sets of each feature block with `condition` statements, for the variable font
    /// ([`glyphcraft_fea::CompileRequest::overlaid`]).
    pub conditions: Vec<glyphcraft_fea::ConditionBlock>,
}

impl Assembly {
    /// Every file's text joined in include order, includes replaced by the files they name:
    /// what `font.features.expandCode` shows. Includes of files outside the assembly stay.
    pub fn expanded_text(&self) -> String {
        let lines: Vec<&str> = self
            .files
            .root_text()
            .split('\n')
            .map(|line| line.strip_prefix("include(").and_then(|l| l.strip_suffix(");")).and_then(|path| self.files.get(path)).unwrap_or(line))
            .collect();
        lines.join("\n")
    }
}

/// The prefix that holds metamorphosis input (MIF) code for an AAT `morx` table. It is not feature
/// code, so no assembly includes it.
pub const MORX_PREFIX: &str = "morx";

/// Where the lines of an assembly's files stand in [`Assembly::expanded_text`].
pub struct ExpandedLines<'a> {
    root: &'a str,
    /// The line, from 1, of each line of the root file; an include's is the first of its file.
    root_lines: Vec<usize>,
    /// The number of lines before each included file.
    before: HashMap<&'a str, usize>,
}

impl<'a> ExpandedLines<'a> {
    /// Of `files`, an assembly's, with the code of contextual marks added or not.
    pub fn new(files: &'a VirtualFiles) -> Self {
        let mut out = Self { root: files.root(), root_lines: Vec::new(), before: HashMap::new() };
        let mut before = 0usize;
        for line in files.root_text().split('\n') {
            out.root_lines.push(before.saturating_add(1));
            let included = line.strip_prefix("include(").and_then(|l| l.strip_suffix(");")).and_then(|path| Some((path, files.get(path)?)));
            if let Some((path, text)) = included {
                out.before.entry(path).or_insert(before);
                before = before.saturating_add(line_ends(text));
            }
            before = before.saturating_add(1);
        }
        out
    }

    /// The line of the expanded text that holds line `line` (from 1) of `file`; `None` for a file
    /// that is not in it, such as one an entry includes. Columns are the same in both.
    pub fn line(&self, file: &str, line: usize) -> Option<usize> {
        if file == self.root {
            return self.root_lines.get(line.checked_sub(1)?).copied();
        }
        self.before.get(file).map(|before| before.saturating_add(line))
    }
}

/// The line ends in `text`, a line feed standing after it: line feeds, and carriage returns
/// that no line feed follows.
fn line_ends(text: &str) -> usize {
    let next = text.bytes().skip(1).chain(std::iter::once(b'\n'));
    text.bytes().zip(next).filter(|&(b, next)| b == b'\n' || (b == b'\r' && next != b'\n')).count()
}

/// The virtual file that holds `entry` in every assembly.
pub fn entry_path(entry: EntryRef) -> String {
    let kind = match entry.kind {
        EntryKind::Prefix => "prefix",
        EntryKind::Class => "class",
        EntryKind::Feature => "feature",
    };
    format!("entries/{kind}-{}.fea", entry.index)
}

/// Assembles `entries` (the font's own, or the result of Update and the instance parameters)
/// for `target`. `font` supplies the kerning groups and the stylistic set names' context;
/// `values` the token values. Diagnostics of the passes come back as [`FeatureError::Code`],
/// mapped to the entries.
pub fn assemble(font: &Font, entries: &Features, target: &Target, values: &dyn TargetValues) -> Result<Assembly, FeatureError> {
    let count = entries.prefixes.len().saturating_add(entries.classes.len()).saturating_add(entries.features.len());
    if count > MAX_ENTRIES {
        return Err(FeatureError::Limit { what: "prefixes, classes and features", limit: MAX_ENTRIES });
    }
    let groups = [(EntryKind::Class, &entries.classes), (EntryKind::Prefix, &entries.prefixes), (EntryKind::Feature, &entries.features)];
    let lower_target = if target.is_variable() { LowerTarget::Variable } else { LowerTarget::Static(values.location()) };
    let mut syntax = VariableSyntax::new(values.feature_axes(), lower_target);
    let mut state = FileState::new(values.glyphs().iter().map(String::as_str).chain(font.glyphs.iter().map(|g| g.name.as_str())));
    for entry in groups.iter().flat_map(|(_, list)| list.iter()) {
        state.avoid_names(&entry.code);
        syntax.avoid_names(&entry.code);
    }
    let mut pieces: Vec<(EntryRef, String, OffsetMap)> = Vec::new();
    let mut diagnostics: Vec<EntryDiagnostic> = Vec::new();
    let mut warnings: Vec<EntryDiagnostic> = Vec::new();
    for (kind, list) in groups {
        for (index, entry) in list.iter().enumerate() {
            if entry.disabled || (kind == EntryKind::Prefix && entry.name == MORX_PREFIX) {
                continue;
            }
            if entry.code.len() > MAX_ENTRY_BYTES {
                return Err(FeatureError::Limit { what: "bytes of code in one entry", limit: MAX_ENTRY_BYTES });
            }
            let entry_ref = EntryRef { kind, index };
            match run_passes(kind, entry, target, values, &mut state, &mut syntax) {
                Ok((text, map, found)) => {
                    for (range, diagnostic) in found.into_iter().take(MAX_DIAGNOSTICS.saturating_sub(warnings.len())) {
                        warnings.push(EntryDiagnostic { place: range.map(|range| EntryRange { entry: entry_ref, range }), diagnostic });
                    }
                    pieces.push((entry_ref, text, map));
                }
                Err((found, map)) => {
                    for diagnostic in found {
                        if diagnostics.len() >= MAX_DIAGNOSTICS {
                            break;
                        }
                        let place = EntryRange { entry: entry_ref, range: map.nearest_range(diagnostic.span.clone()) };
                        diagnostics.push(EntryDiagnostic { place: Some(place), diagnostic });
                    }
                }
            }
        }
    }
    if !diagnostics.is_empty() {
        return Err(FeatureError::Code(diagnostics));
    }

    let groups_text = kerning_groups(font, entries, &pieces, values);
    // The root file and the kerning groups' file take two of the files a compile may read.
    if pieces.len() > MAX_INCLUDE_FILES.saturating_sub(2) {
        return Err(FeatureError::Limit { what: "prefixes, classes and features to compile", limit: MAX_INCLUDE_FILES.saturating_sub(2) });
    }
    let mut includes: Vec<String> = Vec::with_capacity(pieces.len().saturating_add(1));
    if !groups_text.is_empty() {
        includes.push(format!("include({KERNING_GROUPS_FILE});"));
    }
    includes.extend(pieces.iter().map(|(entry, _, _)| format!("include({});", entry_path(*entry))));
    let root = if includes.is_empty() { String::new() } else { includes.join("\n\n") + "\n" };

    let limit = Limits::default().text_bytes;
    let total = pieces.iter().fold(root.len().saturating_add(groups_text.len()), |n, (_, text, _)| n.saturating_add(text.len()));
    if total > limit {
        return Err(FeatureError::Limit { what: "bytes of assembled code", limit });
    }

    let unusable = |d: Diagnostic| FeatureError::Unsupported(d.message);
    let mut files = VirtualFiles::new(ROOT_FILE, &root).map_err(unusable)?;
    if !groups_text.is_empty() {
        files.insert(KERNING_GROUPS_FILE, &groups_text).map_err(unusable)?;
    }
    let mut map = SourceMap::new();
    for (entry, text, offsets) in pieces {
        let code = groups.iter().find(|(kind, _)| *kind == entry.kind).and_then(|(_, list)| list.get(entry.index));
        let path = entry_path(entry);
        files.insert(&path, &text).map_err(unusable)?;
        map.add(path, entry, offsets, code.map_or("", |entry| entry.code.as_str()));
    }
    Ok(Assembly { files, map, warnings, conditions: syntax.conditions() })
}

/// An entry's text after the passes, the map back to its stored code, and its warnings, each
/// with its range in the stored code when it has one there.
type Passed = (String, OffsetMap, Vec<(Option<Range<usize>>, Diagnostic)>);

/// Token expansion, the entry's wrapper, the syntax extensions and the variable syntax over one
/// entry: the text and the map back to the stored code, or the
/// diagnostics of the pass that failed with the map from that pass's input to the stored code.
/// The syntax extensions see the wrapper: a `standalone` lookup closes and reopens the
/// `feature tag { … } tag;` block, so it needs the tag.
fn run_passes(
    kind: EntryKind,
    entry: &Snippet,
    target: &Target,
    values: &dyn TargetValues,
    state: &mut FileState,
    syntax: &mut VariableSyntax,
) -> Result<Passed, (Vec<Diagnostic>, OffsetMap)> {
    let (expanded, tokens_map) = crate::tokens::expand(&entry.code, values, kind).map_err(|d| (non_empty(d), OffsetMap::identity()))?;
    let (wrapped, wrapped_map) = wrap(kind, entry, &expanded, &tokens_map);
    let (lowered, lower_map) = crate::lower::lower_after(&wrapped, target.is_variable(), state).map_err(|d| (non_empty(d), wrapped_map.clone()))?;
    let map = OffsetMap::compose(&wrapped_map, &lower_map);
    let (text, variable_map, warnings) = crate::variable::lower(&lowered, syntax).map_err(|d| (non_empty(d), map.clone()))?;
    // The warnings' spans are in the lowering's input; `map` takes them to the stored code.
    let warnings = warnings.into_iter().map(|w| (map.try_source_range(w.span.clone()), w)).collect();
    Ok((text, OffsetMap::compose(&map, &variable_map), warnings))
}

/// A failed pass always says why.
fn non_empty(mut diagnostics: Vec<Diagnostic>) -> Vec<Diagnostic> {
    if diagnostics.is_empty() {
        diagnostics.push(Diagnostic::request(Severity::Error, "the code could not be prepared for compiling"));
    }
    diagnostics
}

/// The entry's statement around its prepared `code`, as glyphsLib writes it, and the map from
/// that text to the stored code. Text outside `code` maps to nothing.
fn wrap(kind: EntryKind, entry: &Snippet, code: &str, map: &OffsetMap) -> (String, OffsetMap) {
    let automatic = if entry.automatic { "# automatic\n" } else { "" };
    let (head, tail) = match kind {
        EntryKind::Class => {
            let at = if entry.name.starts_with('@') { "" } else { "@" };
            (format!("{automatic}{at}{} = [ ", entry.name), "\n];".to_string())
        }
        EntryKind::Prefix => {
            let name = entry.name.replace(['\n', '\r'], " ");
            let comment = if name.is_empty() || name == ANONYMOUS_PREFIX { String::new() } else { format!("# Prefix: {name}\n") };
            (format!("{comment}{automatic}"), String::new())
        }
        EntryKind::Feature => {
            let tag = &entry.name;
            let mut head = format!("feature {tag} {{\n");
            let names =
                if entry.labels.is_empty() { glyphcraft_model::feature_text::noted_names(&entry.notes).0 } else { feature_names(&entry.labels) };
            for line in names {
                head.push_str(&line);
                head.push('\n');
            }
            head.push_str(automatic);
            // A hand-written kern feature gets the generated kerning after its code.
            let marker = tag == "kern" && !entry.automatic && !code.contains(AUTOMATIC_CODE_MARKER);
            let marker = if marker { format!("\n{AUTOMATIC_CODE_MARKER}\n") } else { String::new() };
            (head, format!("{marker}\n}} {tag};"))
        }
    };
    let mut wrapper = OffsetMap::default();
    // Blank lines at the end map to nothing, so that what is missing there is told at the last line with code.
    let end = code.trim_end().len();
    wrapper.push(head.len()..head.len().saturating_add(end), 0..end);
    let text = format!("{head}{code}{tail}");
    (text, OffsetMap::compose(map, &wrapper))
}

/// The `featureNames` block of a feature's labels, one line each: the default language without
/// a platform, the others as Windows names in their language. Empty labels and languages
/// without a Windows id are left out; no labels, no block. The labels' text tokens are expanded
/// before this, by the compiler, which knows the master and instance being built.
fn feature_names(labels: &[Localized]) -> Vec<String> {
    let mut lines = Vec::new();
    for label in labels.iter().filter(|l| !l.value.is_empty()) {
        let value = label.value.replace('\\', "\\005c").replace('"', "\\0022");
        if label.language == DEFAULT_LANGUAGE {
            lines.push(format!("  name \"{value}\";"));
        } else if let Some(id) = language_id(&label.language) {
            lines.push(format!("  name 3 1 0x{id:X} \"{value}\";"));
        }
    }
    if !lines.is_empty() {
        lines.insert(0, "featureNames {".to_string());
        lines.push("};".to_string());
    }
    lines
}

/// Definitions of the `@MMK_L_`/`@MMK_R_` classes the prepared code refers to and no class entry
/// defines, with the target's glyphs of each kerning group in font order. A group none of whose
/// glyphs is exported has them all, so that the rules with it go as those with the glyphs do. A
/// group without glyphs is not defined, so the compiler reports the reference to it.
fn kerning_groups(font: &Font, entries: &Features, pieces: &[(EntryRef, String, OffsetMap)], values: &dyn TargetValues) -> String {
    let defined: HashSet<&str> = entries.classes.iter().filter(|c| !c.disabled).map(|c| c.name.strip_prefix('@').unwrap_or(&c.name)).collect();
    // (side letter, group name)
    let mut wanted: BTreeSet<(char, String)> = BTreeSet::new();
    for (_, text, _) in pieces {
        for (at, _) in text.match_indices("@MMK_") {
            let rest = text.get(at.saturating_add(1)..).unwrap_or_default();
            // The compiler reads a class name up to white space or one of its punctuation marks.
            let class: &str = rest.split(|c: char| c.is_ascii_control() || NAME_ENDS.contains(c)).next().unwrap_or_default();
            let Some(group) = class.strip_prefix("MMK_L_").map(|g| ('L', g)).or_else(|| class.strip_prefix("MMK_R_").map(|g| ('R', g))) else {
                continue;
            };
            if !group.1.is_empty() && !defined.contains(class) {
                wanted.insert((group.0, group.1.to_string()));
            }
        }
    }
    if wanted.is_empty() {
        return String::new();
    }
    let exported: HashSet<&str> = values.glyphs().iter().map(String::as_str).collect();
    // The exported members, then the others.
    let mut members: BTreeMap<(char, String), [Vec<&str>; 2]> = BTreeMap::new();
    for glyph in font.glyphs.iter() {
        let hidden = !exported.contains(glyph.name.as_str());
        // A glyph's right group holds it when it is the left member of a pair: `@MMK_L_`.
        for (side, group) in [('L', &glyph.kern_groups.right), ('R', &glyph.kern_groups.left)] {
            if let Some(group) = group {
                let key = (side, group.clone());
                if wanted.contains(&key) {
                    let [shown, others] = members.entry(key).or_default();
                    let list = if hidden { others } else { shown };
                    list.push(glyph.name.as_str());
                }
            }
        }
    }
    let lines: Vec<String> = members
        .iter()
        .map(|((side, group), [shown, others])| {
            let glyphs = if shown.is_empty() { others } else { shown };
            format!("@MMK_{side}_{group} = [{}];", glyphs.join(" "))
        })
        .collect();
    lines.join("\n")
}

#[cfg(test)]
#[path = "assemble_tests.rs"]
mod tests;
