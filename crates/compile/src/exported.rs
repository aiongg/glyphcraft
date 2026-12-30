//! What an export of one entry writes about the font besides its glyphs, without building it
//! (`font.instance.names`): the `name` records, the style classes and flags, and for a variable font
//! its named instances and axis values.
//!
//! The rules are the compiler's own ([`crate::info`], [`crate::var::names`], [`crate::var::fvar`],
//! [`crate::var::stat`]); this module runs them on a font without the glyphs they do not read. Only
//! the glyphs that text tokens name, and the glyphs their components use, are kept and interpolated.
//! The names that feature code (`featureNames`, `cvParameters`, `sizemenuname`, a `name` table block)
//! and colour palettes (CPAL labels) add are here too: the feature code is compiled against the
//! glyph names alone, with the compiler's own name ID rules ([`crate::build::merge_code_names`],
//! [`crate::build::cpal_with_labels`]). What a TrueType autohinting run adds, its
//! family suffix and its note in the version string, is here too
//! ([`crate::tt_hints::add_autohint_names`]). A token that reads a glyph reads it before Filter and PreFilter run.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_color::export::{Switches, has_color_layers};
use glyphcraft_features::per_master::{MasterCode, master_code};
use glyphcraft_fontinfo::tokens::{TokenContext, expand, has_tokens, keys};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::plist::Value;
use glyphcraft_model::{Font, GlyphTable, Params, Properties, PropertyValue, Resolved, ResolvedGlyph, Shape, Target};

use crate::info::{self, Info};
use crate::var::stat::StatInput;
use crate::var::{self, VarAxes, VarInstance};
use crate::{CompileError, Options};

/// Most glyphs kept for text tokens.
const MAX_TOKEN_GLYPHS: usize = 1024;
/// Most texts whose unresolved tokens are listed for one entry.
pub const MAX_TOKEN_PROBLEMS: usize = 64;

/// What holds a text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextScope {
    Font,
    /// A master, by id.
    Master(String),
    Instance,
}

/// A text whose tokens name nothing: it is written as it stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TokenProblem {
    pub scope: TextScope,
    /// A custom parameter rather than a General field.
    pub param: bool,
    /// The property key or parameter name; `familyName` and `styleName` for the built-in names.
    pub key: String,
    /// Which of the parameters of this name the scope has, from 0.
    pub index: usize,
    pub tokens: Vec<String>,
}

/// What the export of a static instance writes.
#[derive(Clone, Debug)]
pub struct ExportedStatic {
    /// The instance resolved without its glyphs, its tokens as written.
    pub resolved: Resolved,
    /// The font the instance is compiled from, with the glyphs its tokens read.
    pub source: Font,
    pub info: Info,
    pub tokens: Vec<TokenProblem>,
    pub warnings: Vec<String>,
}

/// What the export of a variable font setting writes.
#[derive(Clone, Debug)]
pub struct ExportedVariable {
    pub info: Info,
    /// The file name without extension.
    pub file_stem: String,
    /// The axis tags, in `fvar` order.
    pub axes: Vec<String>,
    pub instances: Vec<VarInstance>,
    /// `None` when the font turns the table off.
    pub stat: Option<StatInput>,
    pub tokens: Vec<TokenProblem>,
    pub warnings: Vec<String>,
}

/// One font, ready to say what its exports write.
pub struct ExportedNames<'a> {
    font: &'a Font,
    /// The font with the glyphs its tokens read, and no kerning.
    reduced: Font,
}

impl<'a> ExportedNames<'a> {
    pub fn new(font: &'a Font) -> Self {
        Self::with_data(font, None)
    }

    /// `data` is the document's glyph data, the built-in data when absent.
    pub fn with_data(font: &'a Font, data: Option<&Arc<GlyphData>>) -> Self {
        let glyphs = token_glyphs(font);
        let mut kept = Vec::new();
        if !glyphs.is_empty() {
            // What they follow may not be among the kept ones.
            let followed = crate::followers::of(font, data);
            let from = followed.as_ref().unwrap_or(font);
            kept.extend(from.glyphs.iter().filter(|g| glyphs.contains(g.name.as_str())).cloned());
        }
        let reduced = Font { glyphs: GlyphTable::from_glyphs(kept), kerning: Arc::default(), ..font.clone() };
        Self { font, reduced }
    }

    /// The font whose exports are described.
    pub fn font(&self) -> &'a Font {
        self.font
    }

    /// The `name` table block the feature code of `source` writes, when its code can write one. The code is
    /// compiled against the names of the exported glyphs, with no kerning or mark positioning added. Its own
    /// name IDs start at `first_name_id` or above the source's names, whichever is higher.
    fn code_names(
        &self,
        source: &Font,
        resolved: &Resolved,
        style: &str,
        first_name_id: u16,
        options: &Options,
        warnings: &mut Vec<String>,
    ) -> Option<Vec<u8>> {
        if options.skip_features {
            return None;
        }
        let writes = |code: &str| NAME_WRITERS.iter().any(|w| code.contains(w));
        let mut shared = source.features.prefixes.iter().chain(&source.features.classes).chain(&source.features.features);
        // A master read from its own UFO may have a feature file of its own.
        let own = source.master(&resolved.master).is_ok_and(|m| matches!(master_code(source, m), MasterCode::Own(code) if writes(code)));
        if !own && !shared.any(|s| !s.disabled && writes(&s.code)) {
            return None;
        }
        let order: Vec<ResolvedGlyph> = glyphcraft_model::glyph_order(self.font)
            .into_iter()
            .filter_map(|i| self.font.glyphs.as_arcs().get(i))
            .filter(|g| g.export)
            .take(MAX_CODE_GLYPHS)
            .map(|g| ResolvedGlyph {
                name: g.name.clone(),
                unicodes: Vec::new(),
                export: true,
                production_name: None,
                category: None,
                sub_category: None,
                width: 0.0,
                no_advance: false,
                vert_width: None,
                vert_origin: None,
                contours: Vec::new(),
                components: Vec::new(),
                anchors: Vec::new(),
            })
            .collect();
        let data = crate::compile_glyph_data(options);
        let edits = crate::export_params::ExportEdits::default();
        let input = crate::layout::LayoutInput {
            font: Some(source),
            whole: Some(self.font),
            data: data.as_deref(),
            resolved,
            order: &order,
            edits: &edits,
            first_name_id: info::first_free_name_id(resolved, style).max(first_name_id),
            include_dir: options.feature_dir.as_deref(),
            include_check: options.include_check.as_ref(),
            include_texts: &options.include_texts,
            variable: None,
            feature_axes: options.feature_axes.as_ref(),
            alternates: &options.alternates,
            assembled: None,
        };
        let layout_options = crate::layout::LayoutOptions { regenerate_automatic: false, gpos: false, implicit: false, ..Default::default() };
        match crate::layout::build(&input, &layout_options, &mut Vec::new()) {
            Ok(tables) => tables.compiled.name,
            Err(e) => {
                warnings.push(format!("the names the feature code writes were left out: {e}"));
                None
            }
        }
    }

    /// The font the static instance at `index` is compiled from, with the glyphs its tokens read, and
    /// the instance resolved without its glyphs, its tokens as written.
    pub(crate) fn instance_source(&self, index: usize, options: &Options, warnings: &mut Vec<String>) -> Result<(Font, Resolved), CompileError> {
        let target = Target::Instance(index);
        let source = match crate::needs_instance_font(self.font, &target) {
            Some(index) => crate::instance_source(&self.reduced, index, &Options { followed: true, ..options.clone() }, warnings)?,
            None => self.reduced.clone(),
        };
        let bare = Font { glyphs: GlyphTable::default(), ..source.clone() };
        let resolved = crate::drawing::resolve(&bare, &target)?;
        Ok((source, resolved))
    }

    /// What [`crate::compile`] writes for the static instance at `index`.
    pub fn static_instance(&self, index: usize, options: &Options) -> Result<ExportedStatic, CompileError> {
        let mut warnings = Vec::new();
        let (source, resolved) = self.instance_source(index, options, &mut warnings)?;
        let mut named = resolved.clone();
        info::expand_tokens(Some(&source), &mut named, &mut warnings);
        let mut info = info::derive(&named, &options.style_name, &mut warnings);
        let code = self.code_names(&source, &named, &options.style_name, var::names::FIRST_FONT_NAME_ID, options, &mut warnings);
        crate::build::merge_code_names(&mut info.names, code.as_deref(), &[], &mut warnings);
        if options.version_stamp {
            info::stamp_version(&mut info, &named);
        }
        // As a TrueType export writes them.
        crate::tt_hints::add_autohint_names(&source, &named, options, &mut info);
        if has_color_layers(self.font) {
            let plan = crate::color::plan(Some(self.font), &resolved, options);
            palette_names(plan, &mut info, &mut warnings);
        }
        let tokens = token_problems(&source, &resolved.master, Some(index));
        Ok(ExportedStatic { resolved, source, info, tokens, warnings })
    }

    /// What [`var::compile_variable`] writes for the variable font setting at `setting`.
    pub fn variable_setting(&self, setting: usize, options: &Options) -> Result<ExportedVariable, CompileError> {
        let mut warnings = Vec::new();
        let font = var::setting_font(&self.reduced, Some(setting));
        let font: &Font = &font;
        let (designspace, names, mut resolved) = named_variable(font, Some(setting), &mut warnings)?;
        let axes = VarAxes::from_designspace(&designspace)?;
        let tables = var::name_tables(font, &designspace, &axes, &names, var::static_names(&resolved, &names.style), &resolved)?;
        info::expand_tokens(Some(font), &mut resolved, &mut warnings);
        let mut info = info::derive(&resolved, &names.style, &mut warnings);
        info::add_names(&mut info, &tables.names);
        info::add_localized_names(&mut info, &tables.localized);
        warnings.extend(tables.warnings);
        let code = self.code_names(font, &resolved, &names.style, var::first_name_id_after(&tables.names), options, &mut warnings);
        crate::build::merge_code_names(&mut info.names, code.as_deref(), &tables.names, &mut warnings);
        if options.version_stamp {
            info::stamp_version(&mut info, &resolved);
        }
        let hinted = var::setting_options(font, Some(setting), options, &mut warnings);
        crate::tt_hints::add_autohint_names(font, &resolved, &hinted, &mut info);
        if has_color_layers(self.font) {
            let switches = Switches { cbdt: options.cbdt, ..Switches::from_params(&resolved.params) };
            palette_names(crate::color::variable_plan(Some(self.font), &resolved.master, &switches, &[]), &mut info, &mut warnings);
        }
        Ok(ExportedVariable {
            info,
            file_stem: names.file_stem,
            axes: axes.axes.iter().map(|a| a.tag.to_string()).collect(),
            instances: tables.instances,
            stat: tables.stat_input,
            tokens: token_problems(font, &resolved.master, Some(setting)),
            warnings,
        })
    }
}

/// The variable font of `font`, which has the values of its `setting` ([`var::setting_font`]): its designspace, its names,
/// and its origin with those names, resolved without glyphs.
fn named_variable(
    font: &Font,
    setting: Option<usize>,
    warnings: &mut Vec<String>,
) -> Result<(glyphcraft_interp::Designspace, var::names::VariableNames, Resolved), CompileError> {
    let designspace = var::variable_designspace(font, setting)?;
    let origin = designspace.origin().cloned().ok_or(CompileError::NotYetImplemented("a designspace without an origin"))?;
    let mut names = var::names::variable_names(font, setting)?;
    let public = var::public_names(font, setting, &origin.id, &mut names)?;
    let bare = Font { glyphs: GlyphTable::default(), ..font.clone() };
    let mut resolved = crate::drawing::resolve(&bare, &Target::Master(origin.id))?;
    names.apply(font, setting, &designspace, &mut resolved);
    warnings.append(&mut names.warnings);
    warnings.extend(crate::drawing::public_info_note(public.apply(&mut resolved)));
    Ok((designspace, names, resolved))
}

/// The PostScript name (name ID 6) of the variable font of `font` at `setting`, as its file has it; `None` when it has none.
pub fn variable_postscript_name(font: &Font, setting: Option<usize>) -> Result<Option<String>, CompileError> {
    let reduced = ExportedNames::new(font).reduced;
    let font = var::setting_font(&reduced, setting);
    let mut quiet = Vec::new();
    let (_, names, mut resolved) = named_variable(&font, setting, &mut quiet)?;
    info::expand_tokens(Some(&font), &mut resolved, &mut quiet);
    Ok(info::derive(&resolved, &names.style, &mut quiet).name(6))
}

/// Most glyph names the feature code is compiled against.
const MAX_CODE_GLYPHS: usize = 200_000;

/// What in feature code writes a name: its blocks and what an `include` may bring in.
const NAME_WRITERS: [&str; 5] = ["featureNames", "cvParameters", "sizemenuname", "nameid", "include"];

/// Adds the labels of the palettes `plan` writes to `CPAL`, with the compiler's name IDs.
fn palette_names(plan: glyphcraft_color::export::ExportPlan, info: &mut Info, warnings: &mut Vec<String>) {
    let Some(cpal) = plan.cpal else { return };
    let pending = crate::color::PendingCpal { plan: cpal, added: Vec::new() };
    if let Err(e) = crate::build::cpal_with_labels(&pending, &mut info.names, warnings) {
        warnings.push(format!("the palette names were left out: {e}"));
    }
}

/// Calls `read` with every text of `properties` and `params` a token may stand in: whether it is a parameter's, its key,
/// its place among the parameters of that name, and the text.
fn texts<'a>(properties: &'a Properties, params: &'a Params, mut read: impl FnMut(bool, &'a str, usize, &'a str)) {
    for p in &properties.0 {
        match &p.value {
            PropertyValue::Single(v) => read(false, &p.key, 0, v),
            PropertyValue::Localized(values) => values.iter().for_each(|l| read(false, &p.key, 0, &l.value)),
        }
    }
    let mut seen: HashMap<&str, usize> = HashMap::new();
    for p in &params.0 {
        let next = seen.entry(p.name.as_str()).or_insert(0);
        let index = *next;
        *next = index.saturating_add(1);
        if let Value::String(v) = &p.value
            && !p.disabled
        {
            read(true, &p.name, index, v.as_str());
        }
    }
}

/// The glyphs the text tokens of `font` read, with every glyph their components use in any layer: at most
/// [`MAX_TOKEN_GLYPHS`].
fn token_glyphs(font: &Font) -> HashSet<String> {
    let mut open: Vec<String> = Vec::new();
    let mut add = |text: &str| {
        if has_tokens(text) {
            let named = keys(text).into_iter().filter_map(|key| key.split_once(':')).map(|(glyph, _)| glyph.trim().to_string());
            open.extend(named.filter(|name| font.glyph(name).is_some()));
        }
    };
    add(&font.family_name);
    texts(&font.info.properties, &font.info.params, |_, _, _, text| add(text));
    for m in font.masters.iter() {
        texts(&m.properties, &m.params, |_, _, _, text| add(text));
    }
    for i in font.instances.iter() {
        add(&i.name);
        texts(&i.properties, &i.params, |_, _, _, text| add(text));
    }
    let mut kept = HashSet::new();
    while let Some(name) = open.pop() {
        if kept.len() >= MAX_TOKEN_GLYPHS {
            break;
        }
        let Some(glyph) = font.glyph(&name) else { continue };
        if !kept.insert(name) {
            continue;
        }
        let bases: BTreeSet<&str> = glyph
            .layers
            .iter()
            .flat_map(|l| l.shapes.iter())
            .filter_map(|s| match s {
                Shape::Component(c) => Some(c.glyph.as_str()),
                _ => None,
            })
            .collect();
        open.extend(bases.into_iter().filter(|base| !kept.contains(*base)).map(str::to_string));
    }
    kept
}

/// The texts whose tokens name nothing when `font` is exported at its master `master`, or at its instance `instance`. A
/// text that a narrower scope replaces is not written and not listed.
fn token_problems(font: &Font, master: &str, instance: Option<usize>) -> Vec<TokenProblem> {
    let instance = instance.and_then(|i| font.instances.get(i));
    let master = font.masters.iter().find(|m| m.id == master);
    let width = |glyph: &str, master: &str| font.glyph(glyph).and_then(|g| g.layer(master)).map(|l| l.width);
    let ctx = TokenContext { font, master, instance, glyph_width: &width };
    let mut out: Vec<TokenProblem> = Vec::new();
    let mut check = |scope: TextScope, param: bool, key: &str, index: usize, text: &str| {
        if !has_tokens(text) {
            return;
        }
        let tokens = expand(text, &ctx).unresolved;
        if tokens.is_empty() {
            return;
        }
        let full = out.len() >= MAX_TOKEN_PROBLEMS;
        match out.iter_mut().find(|p| p.scope == scope && p.param == param && p.key == key && p.index == index) {
            Some(problem) => {
                let new: Vec<String> = tokens.into_iter().filter(|t| !problem.tokens.contains(t)).collect();
                problem.tokens.extend(new);
            }
            None if !full => out.push(TokenProblem { scope, param, key: key.to_string(), index, tokens }),
            None => {}
        }
    };
    let holds = |properties: &Properties, params: &Params, param: bool, key: &str| {
        if param { params.0.iter().any(|p| !p.disabled && p.name == key) } else { properties.get(key).is_some() }
    };
    let by_instance = |param: bool, key: &str| instance.is_some_and(|i| holds(&i.properties, &i.params, param, key));
    let by_master = |param: bool, key: &str| master.is_some_and(|m| holds(&m.properties, &m.params, param, key));
    if let Some(i) = instance {
        check(TextScope::Instance, false, "styleName", 0, &i.name);
        texts(&i.properties, &i.params, |param, key, index, text| check(TextScope::Instance, param, key, index, text));
    }
    if let Some(m) = master {
        texts(&m.properties, &m.params, |param, key, index, text| {
            if !by_instance(param, key) {
                check(TextScope::Master(m.id.clone()), param, key, index, text);
            }
        });
    }
    check(TextScope::Font, false, "familyName", 0, &font.family_name);
    texts(&font.info.properties, &font.info.params, |param, key, index, text| {
        if !by_instance(param, key) && !by_master(param, key) {
            check(TextScope::Font, param, key, index, text);
        }
    });
    out
}

#[cfg(test)]
mod tests {
    use glyphcraft_model::{Instance, Path};
    use skrifa::FontRef;
    use skrifa::raw::TableProvider;

    use super::*;
    use crate::{Flavour, compile};

    fn records(bytes: &[u8]) -> Vec<(u16, u16, u16, u16, String)> {
        let font = FontRef::new(bytes).unwrap();
        let name = font.name().unwrap();
        let data = name.string_data();
        let text = |r: &skrifa::raw::tables::name::NameRecord| r.string(data).unwrap().chars().collect::<String>();
        let mut out: Vec<_> =
            name.name_record().iter().map(|r| (r.platform_id(), r.encoding_id(), r.language_id(), r.name_id().to_u16(), text(r))).collect();
        out.sort();
        out
    }

    fn font() -> Font {
        let mut f = Font::new("Slice Sans");
        for (name, width) in [("A", 600.0), ("B", 500.0)] {
            if f.glyph(name).is_none() {
                f.add_glyph(name, Vec::new(), width).unwrap();
            }
            let mut g = f.glyph_mut(name).unwrap();
            let layer = g.layers.first_mut().unwrap();
            layer.width = width;
            layer.shapes.push(Shape::Path(Path::rect(50.0, 0.0, 450.0, 700.0)));
        }
        Arc::make_mut(&mut f.info).properties.set("designers", "Ada {{{familyName}}} {{{nothing}}}", true);
        let mut bold = Instance { name: "Bold".into(), exports: true, is_bold: true, ..Default::default() };
        bold.properties.set("descriptions", "{{{A:width}}} units, {{{no such}}}", true);
        Arc::make_mut(&mut f.instances).push(bold);
        f
    }

    #[test]
    fn the_names_are_those_of_the_compiled_instance_and_bad_tokens_name_their_row() {
        let f = font();
        let options = Options::default();
        let names = ExportedNames::new(&f);
        assert_eq!(names.reduced.glyphs.len(), 1, "only the glyph a token reads is kept");
        let out = names.static_instance(0, &options).unwrap();
        let built = compile(&f, &Target::Instance(0), Flavour::TrueType, &options).unwrap();
        let mut given: Vec<_> = out.info.names.iter().map(|r| (r.platform, r.encoding, r.language, r.id, r.text.clone())).collect();
        given.sort();
        assert_eq!(given, records(&built.bytes));
        assert_eq!(out.info.name(10).as_deref(), Some("600 units, {{{no such}}}"));
        let rows: Vec<_> = out.tokens.iter().map(|t| (t.scope.clone(), t.key.as_str(), t.tokens.clone())).collect();
        assert_eq!(
            rows,
            [(TextScope::Instance, "descriptions", vec!["no such".to_string()]), (TextScope::Font, "designers", vec!["nothing".to_string()])]
        );
    }

    /// Stylistic set 1 is named by feature code and a dark palette by its label; both take name IDs from the
    /// compiler's own rules, in a static and in a variable build.
    #[test]
    fn feature_code_and_palette_names_are_in_the_answer() {
        use glyphcraft_color::layers::with_kind;
        use glyphcraft_color::palette::{COLOR_PALETTES_PARAM, store_dark};
        use glyphcraft_color::{ColorLayerKind, Palettes, Rgba};
        use glyphcraft_model::{Layer, LayerAttrs, PaletteEntry, Snippet};

        let mut f = font();
        f.add_glyph("A.ss01", Vec::new(), 600.0).unwrap();
        let palettes = Palettes::new(vec![vec![Rgba::new(1, 2, 3, 255)], vec![Rgba::new(250, 250, 250, 255)]]).unwrap();
        Arc::make_mut(&mut f.info).params.set(COLOR_PALETTES_PARAM, store_dark(None, &palettes, "Night"));
        let mut layer = Layer::new("m01", 600.0);
        layer.id = "A-1".into();
        layer.info.attrs = with_kind(&LayerAttrs::default(), Some(ColorLayerKind::Palette(PaletteEntry::Index(0))));
        layer.shapes.push(Shape::Path(Path::rect(50.0, 0.0, 450.0, 700.0)));
        f.glyph_mut("A").unwrap().layers.push(layer);
        let code = "featureNames { name \"Alternate A\"; name 1 0 0 \"Alt A (Mac)\"; };\nsub A by A.ss01;".to_string();
        Arc::make_mut(&mut f.features).features.push(Snippet { name: "ss01".into(), code, ..Default::default() });

        let options = Options { version_stamp: true, ..Options::default() };
        let names = ExportedNames::new(&f);
        let out = names.static_instance(0, &options).unwrap();
        let built = compile(&f, &Target::Instance(0), Flavour::TrueType, &options).unwrap();
        let mut given: Vec<_> = out.info.names.iter().map(|r| (r.platform, r.encoding, r.language, r.id, r.text.clone())).collect();
        given.sort();
        let compiled = records(&built.bytes);
        assert_eq!(given, compiled);
        let set = compiled.iter().find(|r| r.4 == "Alternate A").map(|r| r.3).unwrap();
        let label = compiled.iter().find(|r| r.4 == "Night").map(|r| r.3).unwrap();
        assert!(set >= 256 && label >= 256 && set != label, "{compiled:?}");
        assert_eq!(compiled.iter().filter(|r| r.3 == set).count(), 2, "the Mac record shares the ID");
    }
}
