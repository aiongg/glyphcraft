//! Name records of a variable font: the names of axes and named instances, and the family,
//! style, PostScript and file names the variable font parameters set (M9.6).
//!
//! Rows: `compile.nameIdAllocation`, `instances.namedInstancesInVariable` (records), parameters
//! `Variable Font Family Name`, `Variable Font File Name`, `Variable Font Style Name`,
//! `Variable SubfamilyName`, `variablePostscriptFontName`, `variableStyleName`,
//! `variableStyleNames`, `variationsPostScriptNamePrefix`.
//!
//! Contract: name IDs for `fvar` and `STAT` are allocated from [`FIRST_FONT_NAME_ID`] upwards in
//! the order the builders ask, the same text getting the same ID, as fontc allocates them; the
//! static name records (IDs below 256) keep their IDs, and an ID the source's own records take
//! (`Name Table Entry`) is passed over. At most 32,767 IDs are allocated.
//!
//! A name with translations is one ID with a record per language, as fontTools'
//! `addMultilingualName` writes it. It shares an ID, allocated or static, only with a name that has
//! the same text in every language.
//!
//! Reuse of static records follows fontc (`fontir` `StaticMetadata::new`, Apache-2.0): axis and
//! instance names never reuse an ID below 256, except that the named instance at the default
//! location takes ID 2 or 17 when that record holds its name; `STAT` labels may reuse any static
//! record ([`NameAllocator::id_for_any`]).

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use glyphcraft_fontinfo::tokens::has_tokens;
use glyphcraft_interp::{Designspace, InterpError};
use glyphcraft_model::plist::{Number, Value};
use glyphcraft_model::{Font, Instance, LangName, Master, PropertyValue, Resolved, is_ufo_family, language_id};
use write_fonts::types::NameId;

use crate::CompileError;
use crate::info::{NameTokens, warn_unresolved};

/// The first name ID free for font-specific names.
pub const FIRST_FONT_NAME_ID: u16 = 256;
/// The last name ID allocated (IDs above 32,767 are reserved).
pub const LAST_FONT_NAME_ID: u16 = 32_767;
/// The most static records an allocator keeps for reuse.
pub const MAX_STATIC_RECORDS: usize = 4_096;
/// The longest PostScript name (name ID 6) and PostScript prefix (name ID 25) written.
pub const MAX_POSTSCRIPT_LEN: usize = 63;
/// The most translations of one name read.
pub const MAX_TRANSLATIONS: usize = 256;
/// The most records in other languages written.
pub const MAX_LOCALIZED_RECORDS: usize = 32_767;
/// The Windows language id of the English records.
pub const ENGLISH: u16 = 0x409;

/// A name in languages other than English: Windows language id and text, one per language, in
/// language order.
pub type Translations = Vec<(u16, String)>;

/// The translations among a designspace's `xml:lang` names; a language without a Windows id is
/// left out with a warning.
pub fn translations(names: &[LangName], warnings: &mut Vec<String>) -> Translations {
    collect(names.iter().map(|n| (n.language.as_str(), n.name.as_str())), glyphcraft_model::windows_language::windows_language, warnings)
}

fn collect<'a>(names: impl Iterator<Item = (&'a str, &'a str)>, id_of: impl Fn(&str) -> Option<u16>, warnings: &mut Vec<String>) -> Translations {
    let mut out = BTreeMap::new();
    for (language, name) in names.take(MAX_TRANSLATIONS) {
        let name = name.trim();
        if name.is_empty() {
            continue;
        }
        match id_of(language) {
            Some(ENGLISH) => {}
            Some(id) => {
                out.entry(id).or_insert_with(|| name.to_string());
            }
            None => {
                let w = format!("the names in language `{language}` were left out: the language has no Windows language id");
                if !warnings.contains(&w) {
                    warnings.push(w);
                }
            }
        }
    }
    out.into_iter().collect()
}

pub const VARIABLE_FAMILY_NAME: &str = "Variable Font Family Name";
pub const VARIABLE_FILE_NAME: &str = "Variable Font File Name";
pub const VARIABLE_STYLE_NAME: &str = "Variable Font Style Name";
pub const VARIABLE_SUBFAMILY_NAME: &str = "Variable SubfamilyName";
pub const VARIABLE_POSTSCRIPT_NAME: &str = "variablePostscriptFontName";
pub const VARIATIONS_POSTSCRIPT_PREFIX: &str = "variationsPostScriptNamePrefix";
/// The fvar name of a static instance (parameter or property).
pub const VARIABLE_STYLE_NAME_KEY: &str = "variableStyleName";
/// The fvar name of a static instance, one text per language (property).
pub const VARIABLE_STYLE_NAMES: &str = "variableStyleNames";
/// The file name parameter the oracles read on a variable font setting.
pub const FILE_NAME: &str = "fileName";
/// A static instance's own PostScript name (property), the fallback for its `fvar` PostScript
/// name.
pub const POSTSCRIPT_FONT_NAME: &str = "postscriptFontName";

/// Hands out name IDs for the variable tables.
#[derive(Clone, Debug, PartialEq)]
pub struct NameAllocator {
    next: u16,
    records: Vec<(NameId, String)>,
    /// Text and translations to the allocated ID.
    index: BTreeMap<(String, Translations), NameId>,
    /// The static records (IDs below 256) a default instance or a `STAT` label may reuse.
    fixed: Vec<(NameId, String)>,
    /// The font-specific IDs the source's own records take, which are not allocated.
    taken: BTreeSet<u16>,
    /// The translations of the static records.
    fixed_translations: BTreeMap<NameId, BTreeMap<u16, String>>,
    /// The allocated records in other languages.
    localized: Vec<(NameId, u16, String)>,
}

impl Default for NameAllocator {
    fn default() -> Self {
        Self::new()
    }
}

impl NameAllocator {
    /// An allocator starting at [`FIRST_FONT_NAME_ID`].
    pub fn new() -> Self {
        Self {
            next: FIRST_FONT_NAME_ID,
            records: Vec::new(),
            index: BTreeMap::new(),
            fixed: Vec::new(),
            taken: BTreeSet::new(),
            fixed_translations: BTreeMap::new(),
            localized: Vec::new(),
        }
    }

    /// An allocator that knows the static name records (`(ID, text)`), so a default instance and
    /// `STAT` labels can reuse those with an ID below 256; an ID of 256 or more is not allocated
    /// again.
    pub fn with_static(records: impl IntoIterator<Item = (NameId, String)>) -> Self {
        let mut out = Self::new();
        for (id, text) in records.into_iter().take(MAX_STATIC_RECORDS) {
            if id.to_u16() < FIRST_FONT_NAME_ID {
                out.fixed.push((id, text));
            } else {
                out.taken.insert(id.to_u16());
            }
        }
        out
    }

    /// The static records in other languages, as `(ID, language, text)`. For the allocator's setup,
    /// before the first name.
    pub fn add_static_translations(&mut self, records: impl IntoIterator<Item = (NameId, u16, String)>) {
        for (id, language, text) in records.into_iter().take(MAX_STATIC_RECORDS) {
            if id.to_u16() < FIRST_FONT_NAME_ID {
                self.fixed_translations.entry(id).or_default().insert(language, text);
            } else {
                self.taken.insert(id.to_u16());
            }
        }
    }

    /// The allocator with `first` as the next free ID (at least [`FIRST_FONT_NAME_ID`]), for a font
    /// that has font-specific names already.
    pub fn starting_at(self, first: u16) -> Self {
        Self { next: first.max(FIRST_FONT_NAME_ID), ..self }
    }

    /// The ID of `text`: the one it already has, else the next free one. Fails past
    /// [`LAST_FONT_NAME_ID`].
    pub fn id_for(&mut self, text: &str) -> Result<NameId, CompileError> {
        self.id_for_names(text, &[])
    }

    /// [`Self::id_for`] for a name with translations. Fails past [`MAX_LOCALIZED_RECORDS`] too.
    pub fn id_for_names(&mut self, text: &str, translations: &[(u16, String)]) -> Result<NameId, CompileError> {
        let key = (text.to_string(), translations.to_vec());
        if let Some(id) = self.index.get(&key) {
            return Ok(*id);
        }
        while self.next <= LAST_FONT_NAME_ID && self.taken.contains(&self.next) {
            self.next = self.next.saturating_add(1);
        }
        if self.next > LAST_FONT_NAME_ID {
            return Err(CompileError::Table {
                table: "name",
                message: format!("more than {} names for axes, instances and style attributes", LAST_FONT_NAME_ID - FIRST_FONT_NAME_ID + 1),
            });
        }
        if self.localized.len().saturating_add(translations.len()) > MAX_LOCALIZED_RECORDS {
            return Err(CompileError::Table { table: "name", message: format!("more than {MAX_LOCALIZED_RECORDS} translated names") });
        }
        let id = NameId::new(self.next);
        self.next = self.next.saturating_add(1);
        self.records.push((id, text.to_string()));
        self.localized.extend(translations.iter().map(|(language, t)| (id, *language, t.clone())));
        self.index.insert(key, id);
        Ok(id)
    }

    /// Whether the static record `id` says `translations`. A name without any reuses a record by
    /// its English text alone.
    fn says(&self, id: NameId, translations: &[(u16, String)]) -> bool {
        translations.is_empty() || self.fixed_translations.get(&id).is_some_and(|have| have.iter().eq(translations.iter().map(|(l, t)| (l, t))))
    }

    /// The subfamily name ID of the named instance at the default location: ID 2 or 17 when that
    /// static record holds `text` (the smaller one when both do), else [`Self::id_for`].
    pub fn id_for_default_instance(&mut self, text: &str) -> Result<NameId, CompileError> {
        self.id_for_default_names(text, &[])
    }

    /// [`Self::id_for_default_instance`] for a name with translations.
    pub fn id_for_default_names(&mut self, text: &str, translations: &[(u16, String)]) -> Result<NameId, CompileError> {
        let reusable = [NameId::SUBFAMILY_NAME, NameId::TYPOGRAPHIC_SUBFAMILY_NAME];
        let found = self.fixed.iter().filter(|(id, t)| reusable.contains(id) && t == text && self.says(*id, translations)).map(|(id, _)| *id).min();
        match found {
            Some(id) => Ok(id),
            None => self.id_for_names(text, translations),
        }
    }

    /// The smallest static record ID holding `text`, else [`Self::id_for`]. For `STAT` labels and
    /// the elided fallback name, which may reuse any record.
    pub fn id_for_any(&mut self, text: &str) -> Result<NameId, CompileError> {
        match self.fixed.iter().filter(|(_, t)| t == text).map(|(id, _)| *id).min() {
            Some(id) => Ok(id),
            None => self.id_for(text),
        }
    }

    /// The allocated records in other languages: ID, language, text.
    pub fn localized(&self) -> &[(NameId, u16, String)] {
        &self.localized
    }

    /// The records allocated so far, in ID order.
    pub fn records(&self) -> &[(NameId, String)] {
        &self.records
    }
}

/// The names of one variable font.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VariableNames {
    pub family: String,
    /// The default instance's style name.
    pub style: String,
    pub postscript_name: Option<String>,
    /// The prefix of the named instances' PostScript names.
    pub postscript_prefix: Option<String>,
    /// The file name without extension.
    pub file_stem: String,
    /// The text tokens of the PostScript name and prefix that name nothing.
    pub warnings: Vec<String>,
}

impl VariableNames {
    /// Puts into `resolved`, the origin of the variable font of `designspace`, what is said of the
    /// whole font: the family name; the PostScript name, which the unique identifier (name ID 3)
    /// repeats; and the weight and width classes, which are the axes' defaults in `fvar` (a
    /// setting's Axis Mappings can move those). For a UFO source the classes take the place of the
    /// file's own, as fontTools' `varLib` sets them (`set_default_weight_width_slant`, MIT).
    ///
    /// The text tokens of every other name are expanded for the setting of `font` at `setting`. Those
    /// that name nothing stay, for the compile to warn of. In the PostScript names of variable fonts (their default language) they are gone, and
    /// [`Self::warnings`] has them.
    pub(crate) fn apply(&self, font: &Font, setting: Option<usize>, designspace: &Designspace, resolved: &mut Resolved) {
        for (key, read) in [(VARIABLE_POSTSCRIPT_NAME, &self.postscript_name), (VARIATIONS_POSTSCRIPT_PREFIX, &self.postscript_prefix)] {
            // Every parameter of the name, also a second one, is read or passed over by now.
            resolved.params.remove(key);
            if let Some(read) = read
                && resolved.properties.value(key).is_some()
            {
                resolved.properties.set(key, read, false);
            }
        }
        crate::info::expand_tokens_as(Some(font), resolved, setting, &mut Vec::new());
        // A prefix none of whose characters a PostScript name can have is no name.
        if resolved.properties.value(VARIATIONS_POSTSCRIPT_PREFIX).is_some_and(|v| !v.contains(|c: char| c.is_ascii_alphanumeric())) {
            resolved.properties.remove(VARIATIONS_POSTSCRIPT_PREFIX);
        }
        resolved.family_name.clone_from(&self.family);
        if let Some(name) = &self.postscript_name {
            resolved.properties.set(POSTSCRIPT_FONT_NAME, name, false);
        }
        let ufo = is_ufo_family(resolved.format);
        for axis in designspace.axes().iter().filter(|a| a.external.minimum < a.external.maximum) {
            let user = axis.external.default;
            if let Some(slot) = resolved.axes.get_mut(axis.font_axis) {
                slot.user = user;
            }
            let class = match axis.tag.as_str() {
                "wght" => ("weightClass", crate::info::weight_class_at(user)),
                "wdth" => ("widthClass", crate::info::nearest_width_class(user)),
                _ => continue,
            };
            if ufo {
                resolved.params.set(class.0, Value::Number(Number::int(i64::from(class.1))));
            }
        }
    }

    /// `post.italicAngle` of a variable font of a UFO-family source with a `slnt` axis: the
    /// axis's default, within -90 to 90, as fontTools' `varLib` sets it
    /// (`set_default_weight_width_slant`, MIT). `CFF ` and the caret slope keep the origin's.
    pub(crate) fn post_italic_angle(&self, designspace: &Designspace, resolved: &Resolved) -> Option<f64> {
        if !is_ufo_family(resolved.format) {
            return None;
        }
        let slant = designspace.axes().iter().find(|a| a.tag.as_str() == "slnt" && a.external.minimum < a.external.maximum)?;
        Some(slant.external.default.clamp(-90.0, 90.0))
    }
}

/// A text parameter's value, trimmed; `None` when absent, not text, or empty.
fn param_text(params: &glyphcraft_model::Params, name: &str) -> Option<String> {
    params.get(name).and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}

/// A property's default-language value, trimmed; `None` when absent or empty.
fn property_text(properties: &glyphcraft_model::Properties, key: &str) -> Option<String> {
    properties.value(key).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}

/// `text` as a file name: path separators, control characters and the characters file systems
/// refuse replaced by `-`; leading dots dropped so the file is never hidden or a parent path.
fn file_safe(text: &str) -> String {
    let replaced: String =
        text.chars().map(|c| if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') { '-' } else { c }).collect();
    replaced.trim().trim_start_matches('.').to_string()
}

/// `text` as a PostScript name: printable ASCII without spaces and without the characters the
/// format reserves, at most [`MAX_POSTSCRIPT_LEN`] characters.
fn postscript_safe(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_ascii_graphic() && !matches!(c, '[' | ']' | '(' | ')' | '{' | '}' | '<' | '>' | '/' | '%'))
        .take(MAX_POSTSCRIPT_LEN)
        .collect()
}

/// The variable font setting at `setting`, refused when it is not one.
fn setting_instance(font: &Font, setting: usize) -> Result<&Instance, CompileError> {
    let inst = font.instances.get(setting).ok_or(InterpError::UnknownInstance(setting))?;
    if inst.kind.as_deref() != Some("variable") {
        return Err(InterpError::NotAVariableSetting(setting).into());
    }
    Ok(inst)
}

/// The names of the variable font of `setting` (`None`: the default font), from the setting's
/// and the font's parameters.
///
/// - Family: Variable Font Family Name (the setting's, else the font's), else the setting's
///   family name, else the font's.
/// - Style: Variable SubfamilyName, else Variable Font Style Name or `variableStyleName`, else
///   the origin master's name.
/// - PostScript name: `variablePostscriptFontName` (property or parameter) of the setting, else
///   its PostScript Font Name, else the font's parameter; `None` leaves name ID 6 to the static
///   derivation.
/// - PostScript prefix (name ID 25): `variationsPostScriptNamePrefix`, ASCII letters and digits
///   only.
/// - File name: Variable Font File Name (or the setting's `fileName`), else the oracles' default:
///   the font's family name, `-` and the setting's name unless it is Regular, then `VF`, spaces
///   removed. A setting called `Regular 2` (or another number) gives the family name, `VF` and the
///   number.
///
/// Text tokens are expanded as in a static font, for the setting at the origin master. A file name that
/// is stated keeps them as written, as a static font's does.
pub fn variable_names(font: &Font, setting: Option<usize>) -> Result<VariableNames, CompileError> {
    let inst = setting.map(|s| setting_instance(font, s)).transpose()?;
    // The setting's value first, then the font's.
    let param = |name: &str| inst.and_then(|i| param_text(&i.params, name)).or_else(|| param_text(&font.info.params, name));
    let property = |key: &str| inst.and_then(|i| property_text(&i.properties, key));
    let origin = origin_master(font, setting);
    let expander = || NameTokens::new(font, origin.map_or("", |m| m.id.as_str()), setting);
    // The compile warns of the tokens left in the family and style names; the PostScript names lose
    // theirs with their braces, so those are listed here.
    let (mut tokens, mut stripped) = (expander(), expander());

    let family = param(VARIABLE_FAMILY_NAME).or_else(|| property("familyNames")).unwrap_or_else(|| font.family_name.trim().to_string());
    let family = tokens.expanded(family);

    let style = match param(VARIABLE_SUBFAMILY_NAME).or_else(|| param(VARIABLE_STYLE_NAME)).or_else(|| param(VARIABLE_STYLE_NAME_KEY)) {
        Some(s) => s,
        None => origin.map_or_else(|| "Regular".to_string(), |m| m.name.clone()),
    };
    let style = tokens.expanded(style);

    let postscript_name = property(VARIABLE_POSTSCRIPT_NAME)
        .or_else(|| param(VARIABLE_POSTSCRIPT_NAME))
        .or_else(|| property(POSTSCRIPT_FONT_NAME))
        .map(|s| postscript_safe(&stripped.expanded(s)))
        .filter(|s| !s.is_empty());

    let postscript_prefix = param(VARIATIONS_POSTSCRIPT_PREFIX)
        .or_else(|| property(VARIATIONS_POSTSCRIPT_PREFIX))
        .or_else(|| property_text(&font.info.properties, VARIATIONS_POSTSCRIPT_PREFIX))
        .map(|s| stripped.expanded(s).chars().filter(char::is_ascii_alphanumeric).take(MAX_POSTSCRIPT_LEN).collect::<String>())
        .filter(|s| !s.is_empty());

    let explicit = inst
        .and_then(|i| param_text(&i.params, VARIABLE_FILE_NAME).or_else(|| param_text(&i.params, FILE_NAME)))
        .or_else(|| param_text(&font.info.params, VARIABLE_FILE_NAME))
        .map(|s| file_safe(&s))
        .filter(|s| !s.is_empty());
    let file_stem = match explicit {
        Some(s) => s,
        None => {
            let mut stem = tokens.expanded(font.family_name.clone());
            let name = inst.map(|i| i.name.trim()).filter(|n| !n.is_empty() && *n != "Regular");
            // `Regular 2` is what a further setting is called until it gets a name: only its number counts.
            let number = name.and_then(|n| n.strip_prefix("Regular ")).filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
            if let Some(name) = name.filter(|_| number.is_none()) {
                stem.push('-');
                stem.push_str(&tokens.expanded(name.to_string()));
            }
            stem.push_str("VF");
            stem.push_str(number.unwrap_or_default());
            file_safe(&stem.replace(' ', ""))
        }
    };

    let mut warnings = Vec::new();
    warn_unresolved("text tokens in the PostScript names of the variable font", stripped.unresolved(), &mut warnings);
    Ok(VariableNames { family, style, postscript_name, postscript_prefix, file_stem, warnings })
}

/// The variable font's origin master; the font's default master when the designspace cannot be built (the
/// compile reports that error itself).
fn origin_master(font: &Font, setting: Option<usize>) -> Option<&Master> {
    let designspace = match setting {
        Some(s) => Designspace::for_setting(font, s),
        None => Designspace::new(font),
    };
    designspace
        .ok()
        .and_then(|d| d.origin().and_then(|o| font.masters.iter().find(|m| m.id == o.id)))
        .or_else(|| glyphcraft_model::axes::origin(font))
}

/// The keys of an instance's properties and parameters that `fvar` reads.
const INSTANCE_NAME_KEYS: [&str; 6] =
    [VARIABLE_STYLE_NAMES, VARIABLE_STYLE_NAME_KEY, VARIABLE_STYLE_NAME, "styleNames", VARIABLE_POSTSCRIPT_NAME, POSTSCRIPT_FONT_NAME];

/// `font` with the text tokens in the names of its static instances that `fvar` and `STAT` read
/// expanded, each as the instance's own export expands them: a number or a glyph's width is the one at
/// the instance. The names of an instance that cannot be made keep their tokens, with a warning. `fvar` and `STAT` read
/// only instances that the variable fonts name.
pub fn with_instance_names<'a>(font: &'a Font, warnings: &mut Vec<String>) -> Cow<'a, Font> {
    let reads = |key: &str| INSTANCE_NAME_KEYS.contains(&key);
    let holds = |i: &Instance| {
        let in_property = |value: &PropertyValue| match value {
            PropertyValue::Single(v) => has_tokens(v),
            PropertyValue::Localized(values) => values.iter().any(|l| has_tokens(&l.value)),
        };
        has_tokens(&i.name)
            || i.properties.0.iter().any(|p| reads(&p.key) && in_property(&p.value))
            || i.params.0.iter().any(|p| reads(&p.name) && p.value.as_str().is_some_and(has_tokens))
    };
    let picked: Vec<usize> =
        font.instances.iter().enumerate().filter(|(_, i)| i.is_named_in_variable_fonts() && holds(i)).map(|(index, _)| index).collect();
    if picked.is_empty() {
        return Cow::Borrowed(font);
    }
    let exported = crate::exported::ExportedNames::new(font);
    let mut out = font.clone();
    let instances = std::sync::Arc::make_mut(&mut out.instances);
    let mut unresolved = BTreeSet::new();
    for index in picked {
        let Some(instance) = instances.get_mut(index) else { continue };
        let (source, resolved) = match exported.instance_source(index, &crate::Options::default(), &mut Vec::new()) {
            Ok(made) => made,
            Err(e) => {
                warnings.push(format!("the names of instance `{}` keep their text tokens: {e}", instance.name));
                continue;
            }
        };
        let mut tokens = NameTokens::new(&source, &resolved.master, Some(index));
        tokens.run(&mut instance.name);
        tokens.run_texts(&mut instance.properties, &mut instance.params, reads);
        unresolved.extend(tokens.unresolved());
    }
    warn_unresolved("text tokens in the names of instances", unresolved, warnings);
    Cow::Owned(out)
}

/// The name a static instance has in `fvar`: its `variableStyleNames` property, else its
/// `variableStyleName` or Variable Font Style Name (property or parameter), else its name.
pub fn instance_fvar_name(instance: &Instance) -> String {
    property_text(&instance.properties, VARIABLE_STYLE_NAMES)
        .or_else(|| property_text(&instance.properties, VARIABLE_STYLE_NAME_KEY))
        .or_else(|| param_text(&instance.params, VARIABLE_STYLE_NAME_KEY))
        .or_else(|| param_text(&instance.params, VARIABLE_STYLE_NAME))
        .unwrap_or_else(|| instance.name.trim().to_string())
}

/// The translations of [`instance_fvar_name`]: those of the property that gives the name,
/// `variableStyleNames` or, when the instance's name is used, `styleNames`. A
/// `variableStyleName` override has none.
pub fn instance_translations(instance: &Instance, warnings: &mut Vec<String>) -> Translations {
    let key = if property_text(&instance.properties, VARIABLE_STYLE_NAMES).is_some() {
        VARIABLE_STYLE_NAMES
    } else if property_text(&instance.properties, VARIABLE_STYLE_NAME_KEY).is_some()
        || param_text(&instance.params, VARIABLE_STYLE_NAME_KEY).is_some()
        || param_text(&instance.params, VARIABLE_STYLE_NAME).is_some()
    {
        return Vec::new();
    } else {
        "styleNames"
    };
    let Some(PropertyValue::Localized(values)) = instance.properties.get(key).map(|p| &p.value) else { return Vec::new() };
    let others = values.iter().filter(|l| !matches!(l.language.as_str(), "dflt" | "default" | "ENG"));
    collect(others.map(|l| (l.language.as_str(), l.value.as_str())), language_id, warnings)
}

/// The PostScript name a static instance has in `fvar`: its `variablePostscriptFontName`, else its
/// PostScript Font Name, as fontc reads them.
pub fn instance_postscript_name(instance: &Instance) -> Option<String> {
    property_text(&instance.properties, VARIABLE_POSTSCRIPT_NAME)
        .or_else(|| property_text(&instance.properties, POSTSCRIPT_FONT_NAME))
        .or_else(|| param_text(&instance.params, VARIABLE_POSTSCRIPT_NAME))
        .or_else(|| param_text(&instance.params, POSTSCRIPT_FONT_NAME))
        .map(|s| postscript_safe(&s))
        .filter(|s| !s.is_empty())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use glyphcraft_model::Param;
    use glyphcraft_model::plist::Str;

    use super::*;

    fn text(s: &str) -> Value {
        Value::String(Str::new(s))
    }

    fn font_with_setting(name: &str) -> Font {
        let mut f = Font::new("My Family");
        Arc::make_mut(&mut f.instances).push(Instance { name: "Bold".into(), ..Default::default() });
        Arc::make_mut(&mut f.instances).push(Instance { name: name.into(), kind: Some("variable".into()), ..Default::default() });
        f
    }

    #[test]
    fn name_ids_are_shared_and_allocated_from_256() {
        let mut names = NameAllocator::with_static([(NameId::new(1), "Fam".to_string()), (NameId::new(2), "Regular".to_string())]);
        assert_eq!(names.id_for("Weight").unwrap(), NameId::new(256));
        assert_eq!(names.id_for("Light").unwrap(), NameId::new(257));
        assert_eq!(names.id_for("Weight").unwrap(), NameId::new(256));
        // The default instance reuses ID 2; other names never take a static ID.
        assert_eq!(names.id_for_default_instance("Regular").unwrap(), NameId::new(2));
        assert_eq!(names.id_for("Regular").unwrap(), NameId::new(258));
        assert_eq!(names.id_for_default_instance("Book").unwrap(), NameId::new(259));
        assert_eq!(names.id_for_any("Fam").unwrap(), NameId::new(1));
        let ids: Vec<u16> = names.records().iter().map(|(id, _)| id.to_u16()).collect();
        assert_eq!(ids, vec![256, 257, 258, 259]);
    }

    #[test]
    fn name_ids_stop_at_the_reserved_range() {
        let mut names = NameAllocator::new();
        for i in 0..usize::from(LAST_FONT_NAME_ID - FIRST_FONT_NAME_ID + 1) {
            names.id_for(&i.to_string()).unwrap();
        }
        assert!(names.id_for("one more").is_err());
        assert!(names.id_for("0").is_ok());
    }

    #[test]
    fn an_id_the_source_s_own_records_take_is_passed_over() {
        let mut names = NameAllocator::with_static([(NameId::new(2), "Regular".to_string()), (NameId::new(256), "Mine".to_string())]);
        names.add_static_translations([(NameId::new(258), 0x407, "Meins".to_string())]);
        assert_eq!(names.id_for("Weight").unwrap(), NameId::new(257));
        assert_eq!(names.id_for("Bold").unwrap(), NameId::new(259));
        assert_eq!(names.id_for_default_instance("Regular").unwrap(), NameId::new(2));
    }

    #[test]
    fn variable_names_default_to_the_reference_file_name() {
        let f = font_with_setting("Italic");
        let n = variable_names(&f, Some(1)).unwrap();
        assert_eq!(n.family, "My Family");
        assert_eq!(n.file_stem, "MyFamily-ItalicVF");
        assert_eq!(n.postscript_name, None);
        assert_eq!(n.postscript_prefix, None);
        let n = variable_names(&font_with_setting("Regular"), Some(1)).unwrap();
        assert_eq!(n.file_stem, "MyFamilyVF");
        assert_eq!(variable_names(&f, None).unwrap().file_stem, "MyFamilyVF");
        // An instance that is not a setting is refused.
        assert!(variable_names(&f, Some(0)).is_err());
        assert!(variable_names(&f, Some(7)).is_err());
    }

    #[test]
    fn variable_name_parameters_override_the_defaults() {
        let mut f = font_with_setting("Italic");
        Arc::make_mut(&mut f.info).params.0.push(Param::new(VARIABLE_FAMILY_NAME, text("Font Family VF")));
        Arc::make_mut(&mut f.info).params.0.push(Param::new(VARIATIONS_POSTSCRIPT_PREFIX, text("My Fam-2!")));
        let setting = &mut Arc::make_mut(&mut f.instances)[1];
        setting.params.0.push(Param::new(VARIABLE_FILE_NAME, text("../Out/Var")));
        setting.params.0.push(Param::new(VARIABLE_SUBFAMILY_NAME, text("Book")));
        setting.properties.set(VARIABLE_POSTSCRIPT_NAME, "MyFamVar-Book Italic", false);
        let n = variable_names(&f, Some(1)).unwrap();
        assert_eq!(n.family, "Font Family VF");
        assert_eq!(n.style, "Book");
        assert_eq!(n.postscript_name.as_deref(), Some("MyFamVar-BookItalic"));
        assert_eq!(n.postscript_prefix.as_deref(), Some("MyFam2"));
        assert_eq!(n.file_stem, "-Out-Var");
    }

    #[test]
    fn instance_names_for_fvar() {
        let mut inst = Instance { name: "Bold".into(), ..Default::default() };
        assert_eq!(instance_fvar_name(&inst), "Bold");
        assert_eq!(instance_postscript_name(&inst), None);
        inst.properties.set(VARIABLE_STYLE_NAMES, "Bold Condensed", true);
        inst.properties.set(POSTSCRIPT_FONT_NAME, "PostBold", false);
        assert_eq!(instance_fvar_name(&inst), "Bold Condensed");
        assert_eq!(instance_postscript_name(&inst).as_deref(), Some("PostBold"));
        inst.properties.set(VARIABLE_POSTSCRIPT_NAME, "VarBold", false);
        assert_eq!(instance_postscript_name(&inst).as_deref(), Some("VarBold"));
    }
}
