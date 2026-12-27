//! TrueType hinting at export: `cvt `, `fpgm`, `prep` and the glyph programs.
//!
//! Rows: `hinting.tt.export.manualWhenAutohintOff`, `hinting.tt.export.compileError`,
//! `hinting.tt.export.instanceValues`, `hinting.tt.replicateToOtherMasters`,
//! `hinting.tt.param.controlValueProgram`, `Export TrueType Hints`, `cvt Table`,
//! `prep Table Assembly`, `fpgm Table Assembly`, `TTFMinimumDistance`,
//! `hinting.tt.variable.extraNodeHintsIgnored`.
//!
//! | Case | What the font gets |
//! |---|---|
//! | hints stripped, Export TrueType Hints off, or no glyph with instructions and no imported tables | no TrueType hinting |
//! | Autohint on (the instance's Autohint parameter, else the export option) | our `cvt `, `fpgm` and `prep` with what the TTFAutohint options add, and the autohinter's program for every simple glyph ([`glyphcraft_hinting::autohint_glyph`] on the layer being exported); manual instructions and imported tables are not written; with the Dehint option, no TrueType hinting |
//! | the same with bit 1 of `fsType` set and without the Ignore Restrictions option | no TrueType hinting, with a warning |
//! | the same with the Hint Composites option | every composite is written as contours and hinted as one outline ([`component_options`]) |
//! | cvt Table, prep Table Assembly or fpgm Table Assembly on the master or instance | those tables as they are; manual instructions are not compiled, with a warning, since they call functions of our own `fpgm` |
//! | otherwise | our `cvt `, `fpgm` and `prep` for the zones and stems of the master or instance being built, and a glyph program for each glyph whose hint-master layer has instructions (below); with no such glyph, only the glyphs' own programs |
//!
//! A glyph's own program (raw assembly, set by `hint.tt.setAssembly` or kept from an opened
//! font) is written as it is in place of its Instructor hints, in every case but Autohint, and
//! needs none of the cvt Table, prep or fpgm Table Assembly parameters.
//!
//! Glyph programs: the instructions of the hint master's layer, compiled against the point
//! numbers of the outline being written ([`crate::points`]) with the zones, stems and Delta
//! column of the build. Composites get none. The hint master is the main master, or, in a font
//! with a discrete axis, the hint master of the build's value of it
//! ([`glyphcraft_hinting::settings::hint_master_at`]): a glyph without instructions there takes
//! the main master's when they fit its outline, and is exported without any, with a warning,
//! when they do not ([`glyphcraft_hinting::tt::tt_source`]). A glyph whose instructions cannot be
//! compiled is exported without them, with a warning naming the glyph and the reason. `maxp` takes the
//! largest needs [`glyphcraft_ttasm::analyse`] finds in `fpgm`, `prep` and every glyph program.
//! A variable font gets the hint master's programs without Delta instructions (the handbook
//! leaves them out of variable fonts) and without instructions on extra nodes, which have no
//! point in an outline that keeps its overlaps (one warning per glyph); its `cvt ` follows the
//! other masters through `cvar` ([`crate::var::cvar`]); the instructions of an intermediate layer
//! that differ from the hint master's are left out, with one warning naming the glyphs. A
//! static instance at an intermediate layer's location takes that layer's instructions.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_hinting::control::ControlInstructions;
use glyphcraft_hinting::imported::{ImportedProgram, imported_program, numbers_turned};
use glyphcraft_hinting::ps::ps_hint_layer;
use glyphcraft_hinting::settings::{
    TTF_STEMS, TTF_ZONES, derived_tt_stems, derived_tt_zones, family_tt_zones, hint_master_at, laid_out, main_master, stated_tt_counts,
    stated_tt_counts_differ,
};
use glyphcraft_hinting::tt::{TtSource, delta_column_key, has_tt_instructions, join_hints, same_nodes, tt_source};
use glyphcraft_hinting::{
    AutoGlyph, FontPrograms, GlyphContext, GlyphOutline, HintSettings, TtAutohintOptions, autohint_glyph, glyph_program, listed_like, tt_instructions,
};
use glyphcraft_interp::instance::values_master;
use glyphcraft_model::axes::same_discrete_values;
use glyphcraft_model::pinned::intermediate_location;
use glyphcraft_model::plist::{Array, Dict, Number, Str, Value};
use glyphcraft_model::{Font, Glyph, Hint, Instance, Layer, Master, Param, Resolved, ResolvedGlyph};
pub use glyphcraft_ttasm::uses_font_programs;
use glyphcraft_ttasm::{FunctionTable, ProgramLimits, analyse};
use read_fonts::tables::glyf::CurvePoint;
use write_fonts::tables::glyf::{Contour, SimpleGlyph};

use crate::components_opt::{ComponentOptions, SplitGlyphs};
use crate::outline::{Flavour, Prepared};
use crate::points::exported;
use crate::var::cvar::CvarMasters;
use crate::{CompileError, Options};

/// Why a variable export leaves a TrueType Instructor instruction out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VariableDrop {
    /// It names an extra node, which a font that keeps its overlaps has no point for.
    ExtraNode,
    /// A Delta instruction.
    Delta,
    /// It is on an intermediate layer whose instructions differ from the hint master's.
    IntermediateLayer,
}

impl VariableDrop {
    /// The name the engine's queries report.
    pub fn name(self) -> &'static str {
        match self {
            Self::ExtraNode => "extraNode",
            Self::Delta => "delta",
            Self::IntermediateLayer => "intermediateLayer",
        }
    }
}

/// Why a variable export leaves out `t`, an instruction of a hint master's layer. An
/// instruction on an extra node counts as that, also when it is a Delta.
pub fn variable_drop(t: &glyphcraft_hinting::TtInstruction) -> Option<VariableDrop> {
    if t.points().iter().any(|p| matches!(p, glyphcraft_hinting::TtPoint::Intersection { .. })) {
        Some(VariableDrop::ExtraNode)
    } else if matches!(t.kind, glyphcraft_hinting::TtKind::Delta { .. }) {
        Some(VariableDrop::Delta)
    } else {
        None
    }
}

/// The layer of `glyph` whose instructions a variable export has where `layer`, one of its layers,
/// stands: the main master's, or with a discrete axis the one [`tt_source`] names for the layer's
/// value of it.
pub fn variable_hint_layer<'a>(font: &Font, glyph: &'a Glyph, layer: &Layer) -> Option<&'a Layer> {
    let main = main_master(font);
    let hint_master = match layer_location(font, layer) {
        Some(at) => hint_master_at(font, &at),
        None => main.clone(),
    };
    tt_source(glyph, &hint_master, &main, layer).layer()
}

/// The design location of `layer`: its own when it is an intermediate layer, else its master's.
fn layer_location(font: &Font, layer: &Layer) -> Option<Vec<f64>> {
    intermediate_location(font, layer).or_else(|| font.master(&layer.master).ok().map(|m| m.location.in_order(&font.axes).into_owned()))
}

/// Whether `layer` is an intermediate layer with instructions other than those of `main`, the
/// layer a variable export has them from ([`variable_hint_layer`]). Unreadable instructions
/// count as differing.
pub fn intermediate_instructions_differ(layer: &Layer, main: Option<&Layer>) -> bool {
    if layer.is_master_layer() || layer.info.attrs.coordinates.is_empty() {
        return false;
    }
    let typed = |l: &Layer| {
        tt_instructions(l).map(|list| list.into_iter().map(|(_, t)| glyphcraft_hinting::TtInstruction { source: None, ..t }).collect::<Vec<_>>())
    };
    match typed(layer) {
        Ok(own) => !own.is_empty() && main.and_then(|m| typed(&listed_like(m, layer)).ok()).as_ref() != Some(&own),
        Err(_) => true,
    }
}

/// `maxStackElements` written when the analysis could not follow an imported program, so the
/// font does not under-state what it needs.
pub const UNCERTAIN_STACK: u16 = 1024;
/// Most glyphs named in one warning.
const MAX_NAMED: usize = 10;

/// The TrueType hinting of a font.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TtHinting {
    pub cvt: Vec<i16>,
    pub fpgm: Vec<u8>,
    pub prep: Vec<u8>,
    /// Glyphs written with a program, by index in the glyph order, each with its points.
    pub glyphs: Vec<(usize, SimpleGlyph)>,
    /// Composite glyphs written with a program, by index in the glyph order (imported programs
    /// only).
    pub composites: Vec<(usize, Vec<u8>)>,
    /// The merged needs for `maxp`.
    pub limits: ProgramLimits,
    /// Appended to the version string (name ID 5): the autohinter's Detailed info.
    pub version_suffix: Option<String>,
    /// The autohinter's family suffix, which [`add_family_suffix`] adds to the names.
    pub family_suffix: Option<String>,
    /// The TTFA table the autohinter's TTFA table option asks for: its options and control
    /// instructions as text.
    pub ttfa: Option<Vec<u8>>,
}

/// The hint settings of the master or instance `resolved` was resolved at, or `None` with a
/// warning when its hinting parameters cannot be read.
pub(crate) fn settings_for(source: &Font, resolved: &Resolved, warnings: &mut Vec<String>) -> Option<HintSettings> {
    let read = match resolved.instance.filter(|i| source.instances.get(*i).is_some()) {
        Some(i) => HintSettings::for_instance(source, i, &resolved.master),
        None => HintSettings::for_master(source, &resolved.master),
    };
    match read {
        Ok(s) => Some(s),
        Err(e) => {
            warnings.push(format!("the hinting parameters cannot be read ({e}); the font was written without TrueType hints"));
            None
        }
    }
}

/// Warns about glyphs whose intermediate layers carry instructions that differ from the hint
/// master's: a variable font has one program per glyph. Only the layers at the values of the
/// discrete axes that master `built` is at count: the others are in another variable font.
fn warn_intermediate_programs(source: &Font, order: &[ResolvedGlyph], built: &str, warnings: &mut Vec<String>) {
    let at = source.master(built).map(|m| m.location.in_order(&source.axes).into_owned()).unwrap_or_default();
    let here = |l: &Layer| layer_location(source, l).is_none_or(|place| same_discrete_values(source, &place, &at));
    let differing: Vec<String> = order
        .iter()
        .filter(|g| {
            let Some(glyph) = source.glyph(&g.name) else { return false };
            glyph.layers.iter().any(|l| {
                !l.is_master_layer()
                    && has_tt_instructions(l)
                    && here(l)
                    && intermediate_instructions_differ(l, variable_hint_layer(source, glyph, l))
            })
        })
        .map(|g| g.name.clone())
        .collect();
    if !differing.is_empty() {
        warnings.push(format!(
            "a variable font has one TrueType program per glyph, the hint master's, so the instructions of the intermediate layers of {} were left out",
            names(&differing)
        ));
    }
}

/// The warning for glyphs exported without instructions because the hint master `hint_master` has
/// none for them and those of the main master `main` do not fit their outlines.
fn unfit_warning(font: &Font, hint_master: &str, main: &str, glyphs: &[String]) -> String {
    format!(
        "master `{}` has no TrueType instructions for {}, and those of master `{}` do not fit their outlines, so none are taken for them",
        master_name(font, hint_master),
        names(glyphs),
        master_name(font, main)
    )
}

fn master_name<'a>(font: &'a Font, id: &'a str) -> &'a str {
    font.masters.iter().find(|m| m.id == id).map_or(id, |m| font.master_label(m))
}

pub(crate) fn names<S: std::fmt::Display>(list: &[S]) -> String {
    let mut out = list.iter().take(MAX_NAMED).map(|n| format!("`{n}`")).collect::<Vec<_>>().join(", ");
    if list.len() > MAX_NAMED {
        out.push_str(&format!(" and {} more", list.len() - MAX_NAMED));
    }
    out
}

pub(crate) fn autohinted(settings: &HintSettings, options: &Options) -> bool {
    settings.autohint.unwrap_or(options.hinting.autohint)
}

/// How the note the autohinter's Detailed info adds to the version string starts; the options
/// follow, then a closing parenthesis.
const VERSION_NOTE: &str = "; GlyphCraft TrueType autohinter (";

/// What the autohinter's Detailed info appends to the version string (name ID 5).
fn suffix_of(options: &TtAutohintOptions) -> Option<String> {
    options.detailed_info.then(|| format!("{VERSION_NOTE}{})", options.to_text()))
}

/// The version string `text` without the note an earlier run of the autohinter left at its end.
pub fn without_version_note(text: &str) -> &str {
    match text.rfind(VERSION_NOTE) {
        Some(at) if text.ends_with(')') => text.get(..at).unwrap_or(text),
        _ => text,
    }
}

/// The settings of a TrueType build of `resolved` and the setup of the autohinter it runs; `None` when the build writes
/// no TrueType hints, is not autohinted, or the font may not be ([`restricted`]). `fs_type` is the build's `OS/2`
/// `fsType`.
fn autohinter_of(source: &Font, resolved: &Resolved, options: &Options, fs_type: u16) -> Option<(HintSettings, AutoSetup)> {
    if options.hinting.strip {
        return None;
    }
    let settings = settings_for(source, resolved, &mut Vec::new())?;
    if !settings.export_tt_hints || !autohinted(&settings, options) {
        return None;
    }
    let auto = AutoSetup::new(&settings, &mut Vec::new())?;
    (!restricted(fs_type, &auto.options)).then_some((settings, auto))
}

/// Adds to the names of `info` what the autohinter of a TrueType build of `resolved` adds to them
/// ([`TtHinting::add_to_names`]), found without hinting a glyph: nothing when the build's font has no autohinter hints,
/// also where its font programs cannot be built. Zones that are measured on the glyphs are measured on those `source`
/// has, so where a preview gives a font reduced to a few glyphs, a program that fails for a measured zone alone can fail
/// in the build and not here, or here and not in the build.
pub(crate) fn add_autohint_names(source: &Font, resolved: &Resolved, options: &Options, info: &mut crate::info::Info) {
    let Some((mut settings, auto)) = autohinter_of(source, resolved, options, info.fs_type) else { return };
    let mut hinting = TtHinting::default();
    hinting.name_changes(&auto.options);
    if hinting.version_suffix.is_none() && hinting.family_suffix.is_none() {
        return;
    }
    let measured = measured_zones(source, &mut settings, &auto, (info.metrics.win_ascent, info.metrics.win_descent));
    if programs_of_font(source, &settings, Some(&auto), &measured, &mut Vec::new()).is_some() {
        hinting.add_to_names(info);
    }
}

impl TtHinting {
    /// Takes over what the autohinter's `options` change in the names.
    fn name_changes(&mut self, options: &TtAutohintOptions) {
        self.version_suffix = suffix_of(options);
        self.family_suffix = Some(options.family_suffix.clone()).filter(|s| !s.is_empty());
    }

    /// Adds the autohinter's family suffix and version note to the names of `info`.
    pub(crate) fn add_to_names(&self, info: &mut crate::info::Info) {
        if let Some(suffix) = &self.family_suffix {
            add_family_suffix(&mut info.names, suffix);
        }
        if let Some(suffix) = &self.version_suffix {
            add_version_suffix(info, suffix);
        }
    }
}

/// Appends `suffix` to every version string of `info`, as the assembly of a hinted build does:
/// a record the suffix would take past [`crate::info::MAX_NAME_CHARS`] is left as it is.
fn add_version_suffix(info: &mut crate::info::Info, suffix: &str) {
    for r in info.names.iter_mut().filter(|r| r.id == 5) {
        if r.text.chars().count() + suffix.chars().count() <= crate::info::MAX_NAME_CHARS {
            r.text.push_str(suffix);
        }
    }
}

/// The TTFAutohint options and control instructions of an autohinted build.
pub(crate) struct AutoSetup {
    pub(crate) options: TtAutohintOptions,
    pub(crate) control: ControlInstructions,
    /// The control instructions as given, for the TTFA table.
    control_text: String,
}

impl AutoSetup {
    /// The options and control instructions of `settings`, or `None` when Dehint is on (the
    /// font then gets no TrueType hinting). Options or control instructions that cannot be read
    /// are left out, with a warning.
    pub(crate) fn new(settings: &HintSettings, warnings: &mut Vec<String>) -> Option<Self> {
        let options = match settings.tt_autohint_options.as_deref().map(TtAutohintOptions::parse) {
            None => TtAutohintOptions::default(),
            Some(Ok((o, ignored))) => {
                if !ignored.is_empty() {
                    warnings.push(format!("the built-in TrueType autohinter ignores these TTFAutohint options: {}", ignored.join(", ")));
                }
                o
            }
            Some(Err(e)) => {
                warnings.push(format!("the TTFAutohint options cannot be read ({e}); the defaults were used"));
                TtAutohintOptions::default()
            }
        };
        if options.dehint {
            return None;
        }
        let control = match settings.tt_autohint_control.as_deref().map(glyphcraft_hinting::control::parse) {
            None => ControlInstructions::default(),
            Some(Ok(c)) => c,
            Some(Err(e)) => {
                warnings.push(format!("the TTFAutohint control instructions cannot be read ({e}); they were left out"));
                ControlInstructions::default()
            }
        };
        Some(Self { options, control, control_text: settings.tt_autohint_control.clone().unwrap_or_default() })
    }

    /// Turns the glyph indexes and ranges of the control instructions into the names of `order`,
    /// the font's final glyph order. Instructions that grow past their limits are left out, with
    /// a warning.
    pub(crate) fn resolve(&mut self, order: &[ResolvedGlyph], warnings: &mut Vec<String>) {
        let names: Vec<&str> = order.iter().map(|g| g.name.as_str()).collect();
        match self.control.resolve_glyphs(&names) {
            Ok(found) => warnings.extend(found),
            Err(e) => {
                warnings.push(format!("the TTFAutohint control instructions cannot be read ({e}); they were left out"));
                self.control = ControlInstructions::default();
            }
        }
    }

    /// The TTFA table: the options, then the control instructions, as text.
    fn ttfa(&self) -> Vec<u8> {
        let mut text = self.options.to_text();
        if !self.control_text.is_empty() {
            text.push('\n');
            text.push_str(&self.control_text);
        }
        text.into_bytes()
    }

    /// Does the Dehint option of `settings` leave the font without TrueType hinting?
    fn dehint(settings: &HintSettings) -> bool {
        Self::new(settings, &mut Vec::new()).is_none()
    }
}

/// Does the master carry imported tables (cvt Table, prep or fpgm Table Assembly)? They are
/// written instead of glyph programs.
pub(crate) fn imported(settings: &HintSettings) -> bool {
    settings.cvt.is_some() || settings.prep_assembly.is_some() || settings.fpgm_assembly.is_some()
}

/// Is autohinting a font whose `OS/2` `fsType` is `fs_type` refused? Bit 1 set is refused unless
/// the Ignore Restrictions option is on.
pub fn restricted(fs_type: u16, options: &TtAutohintOptions) -> bool {
    fs_type & (1 << 1) != 0 && !options.ignore_restrictions
}

/// The component options of a build of `resolved`: with the Hint Composites option of an
/// autohinted TrueType build, every composite is written as contours, so it is hinted as one
/// outline. Where the autohinter does not run, the composites stay.
pub(crate) fn component_options(source: Option<&Font>, resolved: &Resolved, flavour: Flavour, options: &Options) -> ComponentOptions {
    let mut out = options.components.clone();
    if flavour == Flavour::TrueType
        && !out.decompose_all
        && source
            .and_then(|f| autohinter_of(f, resolved, options, crate::info::fs_type(&resolved.params)))
            .is_some_and(|(_, a)| a.options.hint_composites)
    {
        out.decompose_all = true;
    }
    out
}

/// Does [`tt_hinting`] compile glyph programs for the font `resolved` was resolved from with
/// `options`? The checks it makes before it looks at any glyph.
pub(crate) fn compiles_glyph_programs(source: &Font, resolved: &Resolved, options: &Options) -> bool {
    if options.hinting.strip {
        return false;
    }
    settings_for(source, resolved, &mut Vec::new())
        .is_some_and(|s| s.export_tt_hints && if autohinted(&s, options) { !AutoSetup::dehint(&s) } else { !imported(&s) })
}

/// Does [`tt_hinting`] write the glyphs' own imported programs for the font `resolved` was
/// resolved from with `options`?
pub(crate) fn writes_own_programs(source: &Font, resolved: &Resolved, options: &Options) -> bool {
    settings_for(source, resolved, &mut Vec::new()).is_some_and(|s| own_programs_wanted(&s, options))
}

/// Does a build with these settings write glyphs' own programs, for the glyphs whose program can
/// be written ([`own_program`])?
fn own_programs_wanted(settings: &HintSettings, options: &Options) -> bool {
    !options.hinting.strip && settings.export_tt_hints && !autohinted(settings, options)
}

/// Does the static font of `settings` hold the simple glyph `name`, prepared as `prepared`, with
/// its own program, so with the nodes of its layer as its points?
pub(crate) fn exports_own_program(source: &Font, settings: &HintSettings, options: &Options, name: &str, prepared: &Prepared) -> bool {
    let Some(layer) = source.glyph(name).and_then(|g| g.layer(&settings.master)) else { return false };
    own_programs_wanted(settings, options) && matches!(own_program(source, settings, name, layer, Some(prepared), None), OwnProgram::Glyph(_))
}

/// The composites among `glyphs` that the static font of `resolved` writes with their own
/// programs, as long as they stay composites.
pub(crate) fn composites_with_own_programs(source: &Font, resolved: &Resolved, glyphs: &[ResolvedGlyph], options: &Options) -> HashSet<String> {
    let Some(settings) = settings_for(source, resolved, &mut Vec::new()).filter(|s| own_programs_wanted(s, options)) else {
        return HashSet::new();
    };
    let kept = |g: &&ResolvedGlyph| {
        let Some(layer) = source.glyph(&g.name).and_then(|s| s.layer(&settings.master)) else { return false };
        let composite = Prepared::Composite { components: Vec::new(), overlaps: false };
        !g.components.is_empty() && matches!(own_program(source, &settings, &g.name, layer, Some(&composite), None), OwnProgram::Composite(_))
    };
    glyphs.iter().filter(kept).map(|g| g.name.clone()).collect()
}

/// The layer of glyph `name` for master `built` when a variable font of `masters` (ids) can keep
/// the imported program on it, which numbers the layer's nodes.
pub(crate) fn own_program_layer<'a, 'm>(source: &'a Font, name: &str, built: &str, masters: impl Iterator<Item = &'m str>) -> Option<&'a Layer> {
    let layer = source.glyph(name)?.layer(built)?;
    (matches!(imported_program(layer), ImportedProgram::Current(_)) && masters_match(source, masters, name, layer)).then_some(layer)
}

/// The TrueType hinting for the glyphs of `order` with outlines `outlines`, or `None` when the
/// font gets those of the glyphs that match in every master. `source` is the font `resolved` was resolved from; `variable`: the masters of
/// a variable font, whose outlines are the default master's.
#[allow(clippy::too_many_arguments)]
pub fn tt_hinting(
    source: &Font,
    resolved: &Resolved,
    order: &[ResolvedGlyph],
    outlines: &[Prepared],
    options: &Options,
    win_metrics: (f64, f64),
    fs_type: u16,
    variable: Option<&CvarMasters>,
    warnings: &mut Vec<String>,
) -> Result<Option<TtHinting>, CompileError> {
    if options.hinting.strip {
        return Ok(None);
    }
    let Some(settings) = settings_for(source, resolved, warnings) else { return Ok(None) };
    if !settings.export_tt_hints {
        return Ok(None);
    }
    // A variable font joins no components, and the autohinter hints a joined glyph as any outline.
    let by_hand = variable.is_none() && !autohinted(&settings, options);
    let made = hinting_with(source, settings, order, outlines, options, win_metrics, fs_type, variable, warnings)?;
    if by_hand && let Some(made) = &made {
        warn_joined_without_programs(order, outlines, made, warnings);
    }
    Ok(made)
}

/// Names the composites that became one outline because their components overlap and have no
/// program for it, while a component has one, which would have hinted it in the composite.
fn warn_joined_without_programs(order: &[ResolvedGlyph], outlines: &[Prepared], made: &TtHinting, warnings: &mut Vec<String>) {
    let with_program: HashSet<usize> = made
        .glyphs
        .iter()
        .filter(|(_, g)| !g.instructions.is_empty())
        .map(|(gid, _)| *gid)
        .chain(made.composites.iter().map(|(gid, _)| *gid))
        .collect();
    let joined = |gid: usize| !matches!(outlines.get(gid), None | Some(Prepared::Empty | Prepared::Composite { .. }));
    let index: HashMap<&str, usize> = order.iter().enumerate().map(|(i, g)| (g.name.as_str(), i)).collect();
    let mut reached = HashSet::new();
    crate::overlapping::each_user(order, &index, with_program.iter().copied().collect(), |gid| {
        // A glyph that cannot be a composite passes no program on.
        order.get(gid).is_some_and(|g| !crate::outline::must_decompose(g, crate::Flavour::TrueType)) && reached.insert(gid)
    });
    let mut lost: Vec<usize> = reached.into_iter().filter(|gid| !with_program.contains(gid) && joined(*gid)).collect();
    lost.sort_unstable();
    let lost: Vec<&str> = lost.into_iter().filter_map(|gid| order.get(gid)).map(|g| g.name.as_str()).collect();
    if !lost.is_empty() {
        warnings.push(format!(
            "the components of {} overlap and were joined into one outline, which has no TrueType instructions, though glyphs it was made from have; the parameter Keep Overlapping Components keeps the components with their instructions",
            names(&lost)
        ));
    }
}

/// The autohinter's TrueType hinting of a compiled font's own outlines (row
/// `autohint.tt.runFont`), as an autohinted export hints a source; `None`, with the reason in
/// `warnings`, when none can be made. `font` is the compiled font read as a source of one master,
/// its glyphs in glyph-id order and the nodes of their paths the points of the font.
/// `outlines` holds each glyph's `glyf` points ([`Prepared::Points`]), and [`Prepared::Empty`] for a glyph
/// that gets no program: a composite, or one not to be hinted. `settings` are the master's, with
/// the TT zones and stems, options and control instructions of the run; `win_metrics` are the
/// Windows ascent and descent, not finite when the font has none.
pub fn autohint_outlines(
    font: &Font,
    settings: HintSettings,
    outlines: &[Prepared],
    win_metrics: (f64, f64),
    fs_type: u16,
    warnings: &mut Vec<String>,
) -> Result<Option<TtHinting>, CompileError> {
    let settings = HintSettings { autohint: Some(true), ..settings };
    let width = |g: &glyphcraft_model::Glyph| g.layer(&settings.master).map_or(0.0, |l| l.width);
    let order: Vec<ResolvedGlyph> = font.glyphs.iter().map(|g| ResolvedGlyph::new(g.name.as_str(), width(g))).collect();
    let options = Options { remove_overlap: false, ..Options::default() };
    hinting_with(font, settings, &order, outlines, &options, win_metrics, fs_type, None, warnings)
}

/// [`tt_hinting`] with the hint settings of the build given.
#[allow(clippy::too_many_arguments)]
fn hinting_with(
    source: &Font,
    mut settings: HintSettings,
    order: &[ResolvedGlyph],
    outlines: &[Prepared],
    options: &Options,
    win_metrics: (f64, f64),
    fs_type: u16,
    variable: Option<&CvarMasters>,
    warnings: &mut Vec<String>,
) -> Result<Option<TtHinting>, CompileError> {
    // The contours of a split mixed glyph are a glyph of their own, which gets its instructions.
    let split = SplitGlyphs::of(source, order);
    let split_from: HashSet<&str> = order.iter().filter(|g| split.contains(&g.name)).map(|g| split.source(&g.name)).collect();

    // The glyphs with instructions, from their hint-master layer or in its place the main
    // master's, and those the main master's do not fit.
    let mut instructed: Vec<(usize, Vec<glyphcraft_hinting::TtInstruction>)> = Vec::new();
    let mut unreadable = Vec::new();
    let mut unfit: Vec<usize> = Vec::new();
    for (gid, g) in order.iter().enumerate() {
        if split_from.contains(g.name.as_str()) {
            continue;
        }
        let Some(glyph) = source.glyph(split.source(&g.name)) else { continue };
        let layer = if settings.tt_master == settings.main_master {
            glyph.layer(&settings.main_master)
        } else {
            let Some(built) = glyph.layer(&settings.master) else { continue };
            let from = tt_source(glyph, &settings.tt_master, &settings.main_master, built);
            if from == TtSource::Unfit {
                unfit.push(gid);
            }
            from.layer()
        };
        let Some(layer) = layer else { continue };
        // The points are found on the layer being built, so its nodes are the ones to name.
        let layer = match glyph.layer(&settings.master) {
            Some(built) => listed_like(layer, built),
            None => Cow::Borrowed(layer),
        };
        match tt_instructions(&layer) {
            Ok(list) if !list.is_empty() => instructed.push((gid, list.into_iter().map(|(_, t)| t).collect::<Vec<_>>())),
            Ok(_) => {}
            Err(e) => unreadable.push(format!("{} ({e})", g.name)),
        }
    }
    if !unreadable.is_empty() {
        warnings
            .push(format!("the TrueType instructions of these glyphs cannot be read, so they were exported without them: {}", unreadable.join(", ")));
    }

    if variable.is_some() {
        warn_intermediate_programs(source, order, &settings.master, warnings);
    }

    let mut raw = Imported::default();
    let mut measured = glyphcraft_hinting::MeasuredZones::default();
    let auto = if autohinted(&settings, options) {
        let Some(mut auto) = AutoSetup::new(&settings, warnings) else { return Ok(None) };
        auto.resolve(order, warnings);
        if restricted(fs_type, &auto.options) {
            warnings.push("the TrueType autohinter was not run, since bit 1 of fsType (restricted license embedding) is set; the TTFAutohint option Ignore Restrictions lets it run".to_string());
            return Ok(None);
        }
        if !instructed.is_empty() {
            let list: Vec<String> = instructed.iter().filter_map(|(gid, _)| order.get(*gid).map(|g| g.name.clone())).collect();
            warnings.push(format!("Autohint is on, so the TrueType autohinter replaced the manual instructions of {}", names(&list)));
        }
        let by_hand: Vec<&str> = order
            .iter()
            .filter(|g| {
                let glyph = source.glyph(split.source(&g.name));
                glyph.and_then(|glyph| ps_hint_layer(source, glyph, &settings, glyph.layer(&settings.master)?)).is_some()
            })
            .map(|g| g.name.as_str())
            .collect();
        if !by_hand.is_empty() {
            warnings
                .push(format!("the PostScript hints of {} are not used: a TrueType font takes none, and the autohinter hinted it", names(&by_hand)));
        }
        instructed = (0..order.len()).map(|gid| (gid, Vec::new())).collect();
        measured = measured_zones(source, &mut settings, &auto, win_metrics);
        warnings.extend(measured.warnings.iter().cloned());
        Some(auto)
    } else {
        if imported(&settings) {
            let mut tables = imported_tables(source, &settings, &instructed, order, outlines, variable, warnings);
            if let Some(t) = tables.as_mut() {
                stated_maxp(source, &settings.master, &mut t.limits);
            }
            return Ok(tables);
        }
        // A glyph's own program wins over its Instructor hints.
        raw = imported_glyph_programs(source, &settings, order, outlines, variable, warnings);
        let raw_gids = raw.gids();
        let overruled: Vec<String> =
            instructed.iter().filter(|(gid, _)| raw_gids.contains(gid)).filter_map(|(gid, _)| order.get(*gid).map(|g| g.name.clone())).collect();
        if !overruled.is_empty() {
            warnings.push(format!(
                "{} have TrueType instructions of their own, which were written in place of their TrueType Instructor hints",
                names(&overruled)
            ));
        }
        instructed.retain(|(gid, _)| !raw_gids.contains(gid));
        // A glyph without an outline of its own would get no program in any case.
        let without: Vec<String> = unfit
            .iter()
            .filter(|gid| !raw_gids.contains(*gid) && !matches!(outlines.get(**gid), None | Some(Prepared::Empty | Prepared::Composite { .. })))
            .filter_map(|gid| order.get(*gid).map(|g| g.name.clone()))
            .collect();
        if !without.is_empty() {
            warnings.push(unfit_warning(source, &settings.tt_master, &settings.main_master, &without));
        }
        None
    };
    if instructed.is_empty() {
        return Ok(raw_only(raw, warnings));
    }

    let Some((programs, functions)) = programs_of_font(source, &settings, auto.as_ref(), &measured, warnings) else {
        // The glyphs' own programs need none of the font's.
        return Ok(raw_only(raw, warnings));
    };
    let instance = settings.instance.and_then(|i| source.instances.get(i));
    let location = instance.map(|i| &i.location).or_else(|| source.master(&settings.master).ok().map(|m| &m.location));
    let delta_column = if variable.is_some() { None } else { location.map(|l| delta_column_key(&l.in_order(&source.axes))) };

    let per_glyph = auto.as_ref().map(|a| a.control.by_glyph(source, warnings)).unwrap_or_default();
    let no_control = ControlInstructions::default();
    let mut limits = programs.limits;
    let mut glyphs = Vec::new();
    let mut deltas_dropped = false;
    let mut cubic = Vec::new();
    for (gid, instructions) in &instructed {
        crate::check_stop()?;
        let (Some(g), Some(prepared)) = (order.get(*gid), outlines.get(*gid)) else { continue };
        if matches!(prepared, Prepared::Empty | Prepared::Composite { .. }) {
            continue;
        }
        if matches!(prepared, Prepared::Cubic(_)) {
            cubic.push(g.name.clone());
            continue;
        }
        let source_name = split.source(&g.name);
        let Some(layer) = source.glyph(source_name).and_then(|sg| sg.layer(&settings.master)) else { continue };
        // The nodes where the outline has them: `prepared` is made of it.
        let resolved = layer.resolved();
        let mut built: &Layer = &resolved;
        let decomposed;
        if auto.is_some() && split.contains(&g.name) {
            decomposed =
                Layer { shapes: built.shapes.iter().filter(|s| matches!(s, glyphcraft_model::Shape::Path(_))).cloned().collect(), ..built.clone() };
            built = &decomposed;
        } else if auto.is_some() && built.shapes.iter().any(|s| !matches!(s, glyphcraft_model::Shape::Path(_))) {
            // A layer with components is hinted as the outline the export writes.
            let Some(glyph) = source.glyph(&g.name) else { continue };
            let Ok(outline) = source.outline_of(glyph, &settings.master) else { continue };
            decomposed = outline_layer(built, &outline);
            built = &decomposed;
        }
        let mut zones = settings.tt_zones_for(source, source_name);
        let mut group = 0;
        if let Some(auto) = &auto {
            let style = measured.styles.of(source, source_name, &auto.options);
            let Some(own) = style.group() else { continue };
            group = own;
            zones = measured.styles.zones_of(style, &zones);
        }
        let mut stems = settings.tt_stems_for(source, source_name);
        if auto.is_some() {
            stems = measured.styles.stems_of(group, &settings, stems);
        }
        let autohinted;
        let mut after_iup = Vec::new();
        let instructions: &[glyphcraft_hinting::TtInstruction] = match &auto {
            Some(auto) => {
                let Some(e) = exported(built, &[], prepared, options.remove_overlap && variable.is_none()) else { continue };
                let control = per_glyph.get(source_name).unwrap_or(&no_control);
                let input = AutoGlyph {
                    // The name its control instructions are under: that of the glyph a split one was made from.
                    glyph: source_name,
                    layer: built,
                    settings: &settings,
                    zones: Some(&zones),
                    stems: Some(&stems),
                    options: &auto.options,
                    control,
                    points: Some(&e.map),
                    delta_column: delta_column.as_deref(),
                };
                match autohint_glyph(&input) {
                    Ok(h) => {
                        warnings.extend(h.warnings);
                        autohinted = h.instructions;
                        after_iup = h.shifts;
                    }
                    Err(err) => {
                        warnings.push(format!("glyph `{}`: the TrueType autohinter failed ({err}); it was exported without instructions", g.name));
                        continue;
                    }
                }
                if autohinted.is_empty() && after_iup.is_empty() {
                    continue;
                }
                &autohinted
            }
            None => instructions,
        };
        // A variable font keeps its overlaps, so extra nodes have no point in it.
        let on_regular_nodes;
        let extra = |t: &glyphcraft_hinting::TtInstruction| variable_drop(t) == Some(VariableDrop::ExtraNode);
        let instructions = if variable.is_some() && instructions.iter().any(extra) {
            on_regular_nodes = instructions.iter().filter(|t| !extra(t)).cloned().collect::<Vec<_>>();
            warnings.push(format!(
                "glyph `{}`: {} {instructions} left out, since a variable font keeps its overlaps",
                g.name,
                instructions.len().saturating_sub(on_regular_nodes.len()),
                instructions = glyphcraft_model::noun(
                    instructions.len().saturating_sub(on_regular_nodes.len()),
                    "TrueType instruction on extra nodes was",
                    "TrueType instructions on extra nodes were"
                )
            ));
            on_regular_nodes.as_slice()
        } else {
            instructions
        };
        let Some(e) = exported(built, instructions, prepared, options.remove_overlap && variable.is_none()) else {
            warnings.push(format!("glyph `{}`: its exported points cannot be numbered, so it was exported without TrueType instructions", g.name));
            continue;
        };
        deltas_dropped |= variable.is_some() && instructions.iter().any(|t| variable_drop(t) == Some(VariableDrop::Delta));
        let cx = GlyphContext {
            glyph: &g.name,
            instructions,
            points: &e.map,
            outline: GlyphOutline { points: &e.outline, contour_ends: &e.contour_ends, advance: crate::ot_round(g.width) },
            layout: &programs.layout,
            functions: &functions,
            settings: &settings,
            zones: Some(&zones),
            stems: Some(&stems),
            delta_column: delta_column.as_deref(),
            auto_stems: auto.is_some(),
            auto_group: group,
            zone_reach: glyphcraft_hinting::zone_reach(f64::from(source.units_per_em)),
        };
        match glyph_program(&cx) {
            Ok(p) => {
                warnings.extend(p.warnings.iter().map(|w| format!("glyph {w}")));
                let mut bytes = p.bytes;
                // The control instructions' corrections after IUP.
                match glyphcraft_hinting::shift_program(&after_iup, &e.map) {
                    Ok(extra) if extra.is_empty() => {}
                    Ok(extra) if bytes.len().saturating_add(extra.len()) <= glyphcraft_ttasm::MAX_GLYPH_PROGRAM_BYTES => {
                        match analyse(&extra, &functions) {
                            Ok(l) => limits.merge(&l),
                            Err(_) => limits.uncertain = true,
                        }
                        bytes.extend(extra);
                    }
                    Ok(_) => {
                        warnings.push(format!("glyph `{}`: its control-instruction shifts make its program too long; they were left out", g.name))
                    }
                    Err(err) => warnings.push(format!("glyph `{}`: its control-instruction shifts were left out ({err})", g.name)),
                }
                if bytes.is_empty() {
                    continue;
                }
                limits.merge(&p.limits);
                limits.max_size_of_instructions = limits.max_size_of_instructions.max(u16::try_from(bytes.len()).unwrap_or(u16::MAX));
                let mut glyph = e.glyph;
                glyph.instructions = bytes;
                glyphs.push((*gid, glyph));
            }
            Err(err) => warnings
                .push(format!("glyph `{}`: there was a problem compiling its TrueType instructions ({err}); it was exported without them", g.name)),
        }
    }
    if !cubic.is_empty() {
        warnings
            .push(format!("a program numbers quadratic points, so these glyphs with cubic curves have no TrueType instructions: {}", names(&cubic)));
    }
    if deltas_dropped {
        warnings.push("Delta instructions are not written into a variable font".to_string());
    }
    merge_program_limits(&mut limits, &raw, &functions);
    glyphs.append(&mut raw.glyphs);
    glyphs.sort_by_key(|(gid, _)| *gid);
    let composites = std::mem::take(&mut raw.composites);
    finish(&mut limits, warnings);
    let mut hinting = TtHinting {
        cvt: programs.cvt,
        fpgm: programs.fpgm,
        prep: programs.prep,
        glyphs,
        composites,
        limits,
        ttfa: auto.as_ref().filter(|a| a.options.ttfa_table).map(AutoSetup::ttfa),
        ..TtHinting::default()
    };
    if let Some(auto) = &auto {
        hinting.name_changes(&auto.options);
    }
    Ok(Some(hinting))
}

/// The TT zones the autohinter works with, added to `settings`: those measured on the glyphs and, with Windows
/// compatibility, two at the heights Windows clips to, so extremes there land on a pixel row.
fn measured_zones(source: &Font, settings: &mut HintSettings, auto: &AutoSetup, win_metrics: (f64, f64)) -> glyphcraft_hinting::MeasuredZones {
    let measured = glyphcraft_hinting::prepare_settings_with(source, settings, &auto.options, &auto.control);
    if auto.options.windows_compatibility {
        let (ascent, descent) = win_metrics;
        for (name, position, size) in [("winAscent", ascent, 1.0), ("winDescent", -descent, -1.0)] {
            if position.is_finite() && !settings.tt_zones.iter().any(|z| z.name == name) {
                settings.tt_zones.push(glyphcraft_hinting::TtZone { name: name.into(), position, size, ..Default::default() });
            }
        }
    }
    measured
}

/// The font's own programs, `cvt ` included, and the functions its `fpgm` defines: what every glyph program needs, the
/// autohinter's (`auto`) too. `None`, with a warning, when they cannot be built: the font then has none of these hints.
fn programs_of_font(
    source: &Font,
    settings: &HintSettings,
    auto: Option<&AutoSetup>,
    measured: &glyphcraft_hinting::MeasuredZones,
    warnings: &mut Vec<String>,
) -> Option<(FontPrograms, FunctionTable)> {
    let family = match family_tt_zones(source) {
        Ok(z) if auto.is_some() => measured.family_zones(z, settings),
        Ok(z) => z,
        Err(e) => {
            warnings.push(format!("the family TT zones cannot be read ({e}); its TrueType hints were left out"));
            return None;
        }
    };
    let settings = &with_own_deltas(source, settings);
    let programs: FontPrograms = match glyphcraft_hinting::font_programs(settings, &family, &settings.master) {
        Ok(p) => p,
        Err(e) => {
            warnings.push(format!("the TrueType font programs cannot be built ({e}); its TrueType hints were left out"));
            return None;
        }
    };
    warnings.extend(programs.warnings.iter().cloned());
    let mut programs = programs;
    if auto.is_some() {
        match glyphcraft_hinting::autohint_fpgm() {
            Ok(f) => programs.fpgm.extend(f),
            Err(e) => {
                warnings.push(format!("the TrueType autohinter's font program cannot be built ({e}); its TrueType hints were left out"));
                return None;
            }
        }
    }
    let functions = match FunctionTable::from_fpgm(&programs.fpgm) {
        Ok(f) => f,
        Err(e) => {
            warnings.push(format!("the TrueType font program cannot be read back ({e}); its TrueType hints were left out"));
            return None;
        }
    };
    if let Some(auto) = auto {
        match analyse(&programs.fpgm, &functions) {
            Ok(l) => programs.limits.merge(&l),
            Err(_) => programs.limits.uncertain = true,
        }
        match glyphcraft_hinting::autohint_prep(&auto.options, settings, &programs.layout, measured) {
            Ok((cvt, extra)) => {
                match analyse(&extra, &functions) {
                    Ok(l) => programs.limits.merge(&l),
                    Err(_) => programs.limits.uncertain = true,
                }
                programs.cvt.extend(cvt);
                programs.prep.extend(extra);
            }
            Err(e) => {
                // The glyph programs would read overshoot entries and storage it sets.
                warnings.push(format!("the TrueType autohinter's `prep` cannot be built ({e}); its TrueType hints were left out"));
                return None;
            }
        }
        // `maxp.maxSizeOfInstructions` counts glyph programs only.
        programs.limits.max_size_of_instructions = 0;
    }
    Some((programs, functions))
}

/// The column of zone and stem deltas named after `inst`; `None` when its name is the id of a master, whose column it is.
fn own_column<'a>(font: &Font, inst: &'a Instance) -> Option<&'a str> {
    (!font.masters.iter().any(|m| m.id == inst.name)).then_some(inst.name.as_str())
}

/// `settings` with a static instance's own column of zone and stem deltas in place of its master's. A
/// variable font has those of the default master, also one a setting names.
fn with_own_deltas<'a>(source: &Font, settings: &'a HintSettings) -> Cow<'a, HintSettings> {
    let instance = settings.instance.and_then(|i| source.instances.get(i)).filter(|i| i.kind.is_none());
    let Some(inst) = instance else { return Cow::Borrowed(settings) };
    let mut out = settings.clone();
    let zones = out.tt_zones.iter_mut().map(|z| &mut z.deltas);
    for deltas in zones.chain(out.tt_stems.iter_mut().map(|s| &mut s.deltas)) {
        if let Some(own) = own_column(source, inst).and_then(|name| deltas.get(name)).filter(|c| !c.is_empty()).cloned() {
            deltas.insert(settings.master.clone(), own);
        }
    }
    Cow::Owned(out)
}

/// A copy of `layer` whose shapes are the closed contours of `outline` (the layer's outline with
/// its components drawn in), for the autohinter; the export's point map matches its nodes by
/// position, as it does a layer's own.
fn outline_layer(layer: &Layer, outline: &glyphcraft_geom::BezPath) -> Layer {
    use glyphcraft_geom::PathEl;
    use glyphcraft_model::{Node, NodeKind, Path, Shape};
    let mut out = layer.clone();
    out.shapes.clear();
    let mut nodes: Vec<Node> = Vec::new();
    let mut start = None;
    let finish = |nodes: &mut Vec<Node>, start: Option<glyphcraft_geom::Point>, shapes: &mut Vec<Shape>| {
        if let (Some(p), Some(last)) = (start, nodes.last()) {
            // A contour that ends on its start point keeps that node once, at the end.
            if (last.x, last.y) != (p.x, p.y) {
                nodes.push(Node::new(p.x, p.y, NodeKind::Line));
            }
            if nodes.len() > 1 {
                shapes.push(Shape::Path(Path::new(true, std::mem::take(nodes))));
            }
        }
        nodes.clear();
    };
    for el in outline.elements() {
        match *el {
            PathEl::MoveTo(p) => {
                finish(&mut nodes, start, &mut out.shapes);
                start = Some(p);
            }
            PathEl::LineTo(p) => nodes.push(Node::new(p.x, p.y, NodeKind::Line)),
            PathEl::QuadTo(a, p) => {
                nodes.push(Node::new(a.x, a.y, NodeKind::OffCurve));
                nodes.push(Node::new(p.x, p.y, NodeKind::QCurve));
            }
            PathEl::CurveTo(a, b, p) => {
                nodes.push(Node::new(a.x, a.y, NodeKind::OffCurve));
                nodes.push(Node::new(b.x, b.y, NodeKind::OffCurve));
                nodes.push(Node::new(p.x, p.y, NodeKind::Curve));
            }
            PathEl::ClosePath => {
                finish(&mut nodes, start, &mut out.shapes);
                start = None;
            }
        }
    }
    finish(&mut nodes, start, &mut out.shapes);
    out
}

/// The tables the cvt Table, prep Table Assembly and fpgm Table Assembly parameters hold, with
/// the glyph programs an opened font brought ([`imported_glyph_programs`]).
fn imported_tables(
    source: &Font,
    settings: &HintSettings,
    instructed: &[(usize, Vec<glyphcraft_hinting::TtInstruction>)],
    order: &[ResolvedGlyph],
    outlines: &[Prepared],
    variable: Option<&CvarMasters>,
    warnings: &mut Vec<String>,
) -> Option<TtHinting> {
    let program = |text: &Option<String>, name: &str, warnings: &mut Vec<String>| -> Option<Vec<u8>> {
        let text = text.as_deref()?;
        match glyphcraft_ttasm::assemble(text) {
            Ok(b) => Some(b),
            Err(e) => {
                warnings.push(format!("the {name} parameter cannot be assembled ({e}), so it was left out"));
                None
            }
        }
    };
    let fpgm = program(&settings.fpgm_assembly, "fpgm Table Assembly", warnings).unwrap_or_default();
    let prep = program(&settings.prep_assembly, "prep Table Assembly", warnings).unwrap_or_default();
    let cvt = settings.cvt.clone().unwrap_or_default();
    let mut imported = imported_glyph_programs(source, settings, order, outlines, variable, warnings);
    let kept = imported.gids();
    let list: Vec<String> =
        instructed.iter().filter(|(gid, _)| !kept.contains(gid)).filter_map(|(gid, _)| order.get(*gid).map(|g| g.name.clone())).collect();
    if !list.is_empty() {
        warnings.push(format!(
            "the master carries imported TrueType tables (cvt Table, prep or fpgm Table Assembly), so the manual instructions of {} were not compiled; remove those parameters to export them",
            names(&list)
        ));
    }
    if fpgm.is_empty() && prep.is_empty() && cvt.is_empty() && imported.is_empty() {
        return None;
    }
    let mut limits = ProgramLimits::default();
    let functions = FunctionTable::from_fpgm(&fpgm).unwrap_or_default();
    for p in [&fpgm, &prep] {
        match analyse(p, &functions) {
            Ok(l) => limits.merge(&l),
            Err(_) => limits.uncertain = true,
        }
    }
    // `maxSizeOfInstructions` counts glyph programs only.
    limits.max_size_of_instructions = 0;
    merge_program_limits(&mut limits, &imported, &functions);
    finish(&mut limits, warnings);
    Some(TtHinting {
        cvt,
        fpgm,
        prep,
        glyphs: std::mem::take(&mut imported.glyphs),
        composites: std::mem::take(&mut imported.composites),
        limits,
        version_suffix: None,
        family_suffix: None,
        ttfa: None,
    })
}

/// Adds the autohinter's family `suffix` to `names` as the ttfautohint manual describes its
/// `--family-suffix`: after the family name in name IDs 1, 4, 16 and 21, and without its spaces
/// after the family name without spaces in ID 6 (family `Foo`, suffix ` 1`: `Foo 1`,
/// `Foo 1 Bold`, `Foo1-Bold`). A record's family name is the ID 1 text of its platform, encoding
/// and language, else the ID 16 text. A full name that does not start with it gets the suffix at
/// its end; a PostScript name, before its first hyphen, else at its end. A name that would grow
/// past [`crate::info::MAX_NAME_CHARS`] stays as it is.
pub fn add_family_suffix(names: &mut [crate::info::NameRecord], suffix: &str) {
    if suffix.is_empty() {
        return;
    }
    let compact: String = suffix.chars().filter(|c| *c != ' ').collect();
    let families: Vec<Option<String>> = names
        .iter()
        .map(|r| {
            [1, 16]
                .iter()
                .find_map(|id| names.iter().find(|n| n.id == *id && n.platform == r.platform && n.encoding == r.encoding && n.language == r.language))
        })
        .map(|n| n.map(|n| n.text.clone()).filter(|t| !t.is_empty()))
        .collect();
    for (r, family) in names.iter_mut().zip(families) {
        let text = match r.id {
            1 | 16 | 21 => format!("{}{suffix}", r.text),
            4 => match family.filter(|f| r.text.starts_with(f.as_str())) {
                Some(f) => format!("{f}{suffix}{}", r.text.get(f.len()..).unwrap_or_default()),
                None => format!("{}{suffix}", r.text),
            },
            6 => {
                let family: Option<String> = family.map(|f| f.chars().filter(|c| *c != ' ').collect());
                match family.filter(|f| !f.is_empty() && r.text.starts_with(f.as_str())) {
                    Some(f) => format!("{f}{compact}{}", r.text.get(f.len()..).unwrap_or_default()),
                    None => match r.text.split_once('-') {
                        Some((head, tail)) => format!("{head}{compact}-{tail}"),
                        None => format!("{}{compact}", r.text),
                    },
                }
            }
            _ => continue,
        };
        if text.chars().count() <= crate::info::MAX_NAME_CHARS {
            r.text = text;
        }
    }
}

/// A master's user-data key with the `maxp` values its UFO states for its programs
/// (`public.truetype.instructions`; the UFO reader's `glyphcraft_io_ufo::ttkeys::MAXP_KEY`).
const STATED_MAXP_KEY: &str = "com.glyphcraft.ttMaxp";

/// Raises `limits` to the `maxp` values the master's UFO stated, which the analysis may not see
/// (an index computed at run time). ufo2ft writes the stated values as they are; a stated value
/// below what the programs need is not taken.
fn stated_maxp(source: &Font, master: &str, limits: &mut ProgramLimits) {
    let Some(d) = source.masters.iter().find(|m| m.id == master).and_then(|m| m.user_data.get(STATED_MAXP_KEY)).and_then(Value::as_dict) else {
        return;
    };
    for (k, v) in &d.entries {
        let Some(n) = v.as_num().map(|n| n.as_f64()).filter(|n| n.is_finite() && *n >= 0.0) else { continue };
        let n = n.min(f64::from(u16::MAX)) as u16;
        let (slot, cap) = match k.as_str() {
            "maxFunctionDefs" => (&mut limits.max_function_defs, u16::MAX),
            "maxInstructionDefs" => (&mut limits.max_instruction_defs, u16::MAX),
            "maxStackElements" => (&mut limits.max_stack_elements, u16::MAX),
            "maxStorage" => (&mut limits.max_storage, u16::MAX),
            "maxTwilightPoints" => (&mut limits.max_twilight_points, u16::MAX),
            "maxZones" => (&mut limits.max_zones, 2),
            _ => continue,
        };
        *slot = (*slot).max(n.min(cap));
    }
}

/// Glyph programs kept from an opened font, ready to write.
#[derive(Default)]
struct Imported {
    glyphs: Vec<(usize, SimpleGlyph)>,
    composites: Vec<(usize, Vec<u8>)>,
}

impl Imported {
    fn is_empty(&self) -> bool {
        self.glyphs.is_empty() && self.composites.is_empty()
    }

    fn gids(&self) -> HashSet<usize> {
        self.glyphs.iter().map(|(g, _)| *g).chain(self.composites.iter().map(|(g, _)| *g)).collect()
    }

    fn programs(&self) -> impl Iterator<Item = &Vec<u8>> {
        self.glyphs.iter().map(|(_, g)| &g.instructions).chain(self.composites.iter().map(|(_, b)| b))
    }
}

/// Merges the needs of `imported`'s glyph programs, read against `functions`, into `limits`.
fn merge_program_limits(limits: &mut ProgramLimits, imported: &Imported, functions: &FunctionTable) {
    for p in imported.programs() {
        match analyse(p, functions) {
            Ok(l) => limits.merge(&l),
            Err(_) => limits.uncertain = true,
        }
        limits.max_size_of_instructions = limits.max_size_of_instructions.max(u16::try_from(p.len()).unwrap_or(u16::MAX));
    }
}

/// The hinting of a font whose only programs are its glyphs' own: no `cvt `, `fpgm` or `prep`.
fn raw_only(raw: Imported, warnings: &mut Vec<String>) -> Option<TtHinting> {
    if raw.is_empty() {
        return None;
    }
    let mut limits = ProgramLimits::default();
    merge_program_limits(&mut limits, &raw, &FunctionTable::default());
    finish(&mut limits, warnings);
    Some(TtHinting { glyphs: raw.glyphs, composites: raw.composites, limits, ..TtHinting::default() })
}

/// What a font being built makes of a glyph's own program.
enum OwnProgram {
    /// The glyph has none, or nothing to write one on.
    Absent,
    /// The outline changed since the program was stored.
    Stale,
    /// The font is an instance away from its master, so its outline is not the layer's.
    AwayFromMaster,
    /// The program cannot be written, for this reason.
    Unwritable(String),
    /// The points of a variable font are not the program's in every master.
    Mismatched,
    /// The program needs the font programs it was written for ([`uses_font_programs`]), and the
    /// font does not get them.
    Dependent,
    /// The program of a composite, whose components stay as the outline stage made them.
    Composite(Vec<u8>),
    /// The glyph, with its program, written from its layer's nodes in the order the program
    /// numbers them, without overlap removal or a change of direction.
    Glyph(SimpleGlyph),
}

/// The own program (`glyphcraft_hinting::imported`: imported with an opened font or set as
/// assembly) of glyph `name`, whose layer being built is `layer`, in a font that writes such
/// programs ([`own_programs_wanted`]). `prepared` is what the outline stage made of the glyph. A
/// variable font takes the program of a glyph whose shapes match in every master of that font.
fn own_program(
    source: &Font,
    settings: &HintSettings,
    name: &str,
    layer: &Layer,
    prepared: Option<&Prepared>,
    variable: Option<&CvarMasters>,
) -> OwnProgram {
    let text = match imported_program(layer) {
        ImportedProgram::Absent => return OwnProgram::Absent,
        ImportedProgram::Stale => return OwnProgram::Stale,
        ImportedProgram::Current(text) => text,
    };
    if let Some(masters) = variable {
        let ids = std::iter::once(masters.origin.as_str()).chain(masters.masters.iter().map(|(id, _)| id.as_str()));
        if !masters_match(source, ids, name, layer) {
            return OwnProgram::Mismatched;
        }
    } else if let Some(instance) = settings.instance.and_then(|i| source.instances.get(i))
        && !source.master(&settings.master).is_ok_and(|m| m.location == instance.location)
    {
        return OwnProgram::AwayFromMaster;
    }
    let bytes = match glyphcraft_ttasm::assemble(text) {
        Ok(b) if b.len() <= glyphcraft_ttasm::MAX_GLYPH_PROGRAM_BYTES => b,
        Ok(_) => return OwnProgram::Unwritable("the program is too long".to_string()),
        Err(e) => return OwnProgram::Unwritable(e.to_string()),
    };
    let Some(prepared) = prepared.filter(|_| !bytes.is_empty()) else { return OwnProgram::Absent };
    let dependent = !imported(settings) && uses_font_programs(&bytes);
    if matches!(prepared, Prepared::Composite { .. }) {
        // The program of a mixed glyph numbers points of contours the composite does not hold.
        return if layer.shapes.iter().any(|s| matches!(s, glyphcraft_model::Shape::Path(_))) {
            OwnProgram::Unwritable("its contours are a glyph of their own".to_string())
        } else if dependent {
            OwnProgram::Dependent
        } else {
            OwnProgram::Composite(bytes)
        };
    }
    match layer_points(layer) {
        // `gvar` moves the points the outline stage gave the glyph.
        Some(glyph) if variable.is_some() && !matches!(prepared, Prepared::Points(p) if p.contours == glyph.contours) => OwnProgram::Mismatched,
        Some(_) if dependent => OwnProgram::Dependent,
        Some(mut glyph) => {
            glyph.instructions = bytes;
            glyph.overlaps = variable.is_some();
            OwnProgram::Glyph(glyph)
        }
        // Outline preparation drops a contour of one point (the `.ttfautohint` glyph has one), so
        // only an empty outline without such points has nothing to instruct.
        None if matches!(prepared, Prepared::Empty) => OwnProgram::Absent,
        None if layer.shapes.iter().any(|s| matches!(s, glyphcraft_model::Shape::Component(_))) => {
            OwnProgram::Unwritable("its components are written as contours, whose points the program does not number".to_string())
        }
        None => OwnProgram::Unwritable("its outline is not the font's quadratic points".to_string()),
    }
}

/// The glyphs' own programs ([`own_program`]) in the font being built; they win over the glyphs'
/// Instructor hints. Those left out are named in `warnings`.
fn imported_glyph_programs(
    source: &Font,
    settings: &HintSettings,
    order: &[ResolvedGlyph],
    outlines: &[Prepared],
    variable: Option<&CvarMasters>,
    warnings: &mut Vec<String>,
) -> Imported {
    let mut out = Imported::default();
    let (mut stale, mut unwritable, mut mismatched, mut dependent, mut dropped) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), 0usize);
    for (gid, g) in order.iter().enumerate() {
        let Some(layer) = source.glyph(&g.name).and_then(|sg| sg.layer(&settings.master)) else { continue };
        match own_program(source, settings, &g.name, layer, outlines.get(gid), variable) {
            OwnProgram::Absent => {}
            OwnProgram::Stale => stale.push(g.name.clone()),
            OwnProgram::AwayFromMaster => dropped += 1,
            OwnProgram::Unwritable(reason) => unwritable.push(format!("{} ({reason})", g.name)),
            OwnProgram::Mismatched => mismatched.push(g.name.clone()),
            OwnProgram::Dependent => dependent.push(g.name.clone()),
            OwnProgram::Composite(program) => out.composites.push((gid, program)),
            OwnProgram::Glyph(glyph) => out.glyphs.push((gid, glyph)),
        }
    }
    if !stale.is_empty() {
        warnings.push(format!("the imported TrueType programs of {} were left out, since their outlines changed", names(&stale)));
    }
    if !unwritable.is_empty() {
        warnings.push(format!("the imported TrueType programs of these glyphs cannot be written, so they were left out: {}", unwritable.join(", ")));
    }
    if !mismatched.is_empty() {
        warnings.push(format!(
            "the imported TrueType programs of {} were left out of the variable font, since its points do not match the glyph's in every master",
            names(&mismatched)
        ));
    }
    if dropped > 0 {
        warnings.push(format!(
            "{dropped} {programs} left out of an instance away from its master",
            programs = glyphcraft_model::noun(dropped, "imported glyph program was", "imported glyph programs were")
        ));
    }
    if !dependent.is_empty() {
        dependent.sort();
        warnings.push(format!(
            "the TrueType programs of {} call functions or use the control values, storage or twilight points of the font programs they were written for, which are not exported without the cvt Table, prep Table Assembly and fpgm Table Assembly parameters, so they were left out",
            names(&dependent)
        ));
    }
    out
}

/// Whether the glyph has the same shapes in each of `masters` (ids) as on `layer`: the same number of
/// shapes of the same kind, and in each path the same number of nodes, so a program that numbers
/// the points holds at every master.
pub(crate) fn masters_match<'m>(source: &Font, mut masters: impl Iterator<Item = &'m str>, name: &str, layer: &Layer) -> bool {
    use glyphcraft_model::Shape;
    let shape = |s: &Shape| match s {
        Shape::Path(p) => Some(p.nodes.len()),
        _ => None,
    };
    let want: Vec<Option<usize>> = layer.shapes.iter().map(shape).collect();
    let Some(glyph) = source.glyph(name) else { return false };
    masters.all(|id| glyph.layer(id).is_some_and(|l| l.shapes.len() == want.len() && l.shapes.iter().map(shape).collect::<Vec<_>>() == want))
}

/// The `glyf` entry of a layer's paths: one contour per closed path, its nodes in the order the
/// layer's program numbers them, rounded half up. `None` when the layer holds anything but closed quadratic paths or a
/// coordinate does not fit.
pub(crate) fn layer_points(layer: &Layer) -> Option<SimpleGlyph> {
    let turned = numbers_turned(layer);
    let mut contours = Vec::with_capacity(layer.shapes.len());
    for shape in &layer.shapes {
        let glyphcraft_model::Shape::Path(p) = shape else { return None };
        let p = glyphcraft_hinting::imported::numbered(p, turned);
        if !p.closed || p.nodes.is_empty() || p.nodes.iter().any(|n| n.kind == glyphcraft_model::NodeKind::Curve) {
            return None;
        }
        let coordinate = |v: f64| i16::try_from(crate::ot_round(v) as i64).ok();
        let points = p.nodes.iter().map(|n| Some(CurvePoint::new(coordinate(n.x)?, coordinate(n.y)?, n.on_curve()))).collect::<Option<Vec<_>>>()?;
        contours.push(Contour::from(points));
    }
    if contours.is_empty() {
        return None;
    }
    let mut glyph = SimpleGlyph { contours, ..SimpleGlyph::default() };
    glyph.recompute_bounding_box();
    Some(glyph)
}

/// Makes `limits` safe to write when the analysis could not follow every program.
fn finish(limits: &mut ProgramLimits, warnings: &mut Vec<String>) {
    if limits.uncertain {
        limits.max_stack_elements = limits.max_stack_elements.max(UNCERTAIN_STACK);
        limits.max_zones = 2;
        warnings.push(format!(
            "the TrueType programs use values the analysis cannot follow; maxp states {} stack elements and both zones",
            limits.max_stack_elements
        ));
    }
    limits.max_zones = limits.max_zones.max(1);
}

/// The key of a zone's or stem's pixel deltas: `{column: {PPM: shift}}`.
const DELTAS: &str = "deltas";

/// A master parameter that carries each master's TT zone positions and sizes and TT stem widths
/// through interpolation, as a list of numbers in the main master's order. Only the compiler
/// adds it, to the font it interpolates a static instance from.
const TT_VALUES: &str = "TT zone and stem values (compiler)";

/// `font` with [`TT_VALUES`] on every master, when a master states TTFZones or TTFStems; `None`
/// when no master does or the values cannot be read (the instance then keeps those of its
/// [`values_master`]).
pub(crate) fn with_tt_values(font: &Font) -> Option<Font> {
    if !font.masters.iter().any(|m| m.params.get(TTF_ZONES).is_some() || m.params.get(TTF_STEMS).is_some()) {
        return None;
    }
    let mut lists = Vec::with_capacity(font.masters.len());
    for m in font.masters.iter() {
        let s = HintSettings::for_master(font, &m.id).ok()?;
        let values: Vec<Value> = s
            .tt_zones
            .iter()
            .flat_map(|z| [z.position, z.size])
            .chain(s.tt_stems.iter().map(|t| t.size))
            .map(|v| Number::float(v).map(Value::Number))
            .collect::<Option<_>>()?;
        lists.push(values);
    }
    let mut out = font.clone();
    for (m, values) in Arc::make_mut(&mut out.masters).iter_mut().zip(lists) {
        m.params.0.push(Param::new(TT_VALUES, Value::Array(Array { items: values, ..Default::default() })));
    }
    Some(out)
}

/// The most glyph names one warning lists.
const MAX_NAMED_GLYPHS: usize = 20;

/// `glyphs` as "glyph `a`" or "glyphs `a`, `b` and 3 more".
fn name_list(glyphs: &[String]) -> String {
    let shown: Vec<String> = glyphs.iter().take(MAX_NAMED_GLYPHS).map(|g| format!("`{g}`")).collect();
    let rest = glyphs.len().saturating_sub(MAX_NAMED_GLYPHS);
    let noun = if glyphs.len() == 1 { "glyph" } else { "glyphs" };
    if rest > 0 { format!("{noun} {} and {rest} more", shown.join(", ")) } else { format!("{noun} {}", shown.join(", ")) }
}

/// A warning for static instance `instance` when the masters that weigh in it state different
/// numbers of TTFZones or TTFStems: their values then do not interpolate, and the instance keeps
/// those of its [`values_master`] (`hinting.tt.export.instanceValues`).
pub(crate) fn tt_count_note(font: &Font, instance: usize, options: &glyphcraft_interp::InterpOptions) -> Option<String> {
    if !font.masters.iter().any(|m| m.params.get(TTF_ZONES).is_some() || m.params.get(TTF_STEMS).is_some()) {
        return None;
    }
    let inst = font.instances.get(instance)?;
    let at = inst.location.in_order(&font.axes);
    let (designspace, declared) = glyphcraft_interp::Designspace::for_static(font, &at).ok()?;
    let location = designspace.instance_location(font, instance).ok()?;
    let weights = glyphcraft_interp::instance::master_weights(&designspace, &location, options).ok()?;
    let weighted: Vec<&Master> = weights.iter().filter(|(_, w)| *w != 0.0).filter_map(|(id, _)| font.masters.iter().find(|m| &m.id == id)).collect();
    if !stated_tt_counts_differ(&weighted) {
        return None;
    }
    let count = |n: usize, word: &str| if n == 1 { format!("1 {word}") } else { format!("{n} {word}s") };
    let list: Vec<String> = weighted
        .iter()
        .map(|m| {
            let [zones, stems] = stated_tt_counts(m);
            let zones = zones.unwrap_or_else(|| derived_tt_zones(font, m).len());
            let stems = stems.unwrap_or_else(|| derived_tt_stems(font, m).len());
            format!("`{}` has {} and {}", font.master_label(m), count(zones, "zone"), count(stems, "stem"))
        })
        .collect();
    let origin = declared.or_else(|| designspace.origin().map(|m| m.id.clone()))?;
    let kept = values_master(font, font.master(&origin).ok()?, &at);
    Some(format!(
        "the masters' TTFZones and TTFStems differ in number ({}), so the instance keeps the values of `{}`",
        list.join(", "),
        font.master_label(kept)
    ))
}

/// The glyphs whose intermediate layer with instructions stands exactly at the location of
/// instance `instance`: the interpolated layer is that layer, so its instructions are the
/// glyph's.
fn intermediate_at_instance(font: &Font, instance: usize) -> HashSet<String> {
    let mut out = HashSet::new();
    let Ok(designspace) = glyphcraft_interp::Designspace::new(font) else { return out };
    let Ok(location) = designspace.instance_location(font, instance) else { return out };
    for g in font.glyphs.iter() {
        if !g.layers.iter().any(|l| !l.is_master_layer() && !l.info.attrs.coordinates.is_empty() && !l.info.hints.is_empty()) {
            continue;
        }
        let Ok(sources) = glyphcraft_interp::GlyphSources::of(font, &designspace, &g.name) else { continue };
        let at_location = sources
            .at(&location)
            .into_iter()
            .any(|s| !s.is_master && s.location == location && g.layers.iter().any(|l| l.id == s.layer_id && !l.info.hints.is_empty()));
        if at_location {
            out.insert(g.name.clone());
        }
    }
    out
}

/// Finishes a static instance font `out` interpolated from `font` (after [`with_tt_values`]):
/// each glyph takes the hints of its main-master layer, the only layer whose TrueType
/// instructions count, when that layer has hints and the same paths; a glyph with an
/// intermediate layer at exactly the instance's location, and instructions on it, keeps that
/// layer's own (`hinting.tt.export.instanceValues`); the instance master's
/// TTFZones and TTFStems take the interpolated positions, sizes and widths
/// (`hinting.tt.export.instanceValues`). A glyph whose instance paths differ from its
/// main-master layer's keeps the hints of its interpolated layer, and `warnings` names it
/// (`hinting.ps.masters.transferByNodeLink`).
///
/// At a value of a discrete axis whose hint master is not the main master, the instructions come
/// from that master ([`take_hints_of`]). TTFZones and TTFStems that are not the main master's are
/// laid out as it lists them ([`lay_out_definitions`]), and their deltas are those of the
/// instance ([`settle_deltas`]).
pub(crate) fn finish_instance(font: &Font, instance: usize, out: &mut Font, warnings: &mut Vec<String>) {
    let main = main_master(font);
    let hint_master = font.instances.get(instance).map_or_else(|| main.clone(), |i| hint_master_at(font, &i.location.in_order(&font.axes)));
    let own = intermediate_at_instance(font, instance);
    if hint_master == main {
        take_main_hints(font, &main, &own, out, warnings);
    } else {
        take_hints_of(font, &hint_master, &main, &own, out, warnings);
    }
    let values = set_tt_values(font, &main, out);
    // The list instructions count in is the main master's, also where the instance has the
    // definitions of the master it sits at or was interpolated from.
    let others = || {
        let own = out.masters.first().and_then(|m| font.master(&m.id).ok());
        let from = own.zip(font.instances.get(instance)).map(|(own, i)| values_master(font, own, &i.location.in_order(&font.axes)));
        let stated = |m: &Master| m.params.get(TTF_ZONES).is_some() || m.params.get(TTF_STEMS).is_some();
        from.is_some_and(|m| m.id != main) && font.masters.iter().any(stated)
    };
    if hint_master != main || others() {
        lay_out_definitions(font, &main, values.as_deref(), out);
    }
    settle_deltas(font, instance, out, warnings);
}

/// Leaves the zones and stems of the instance font `out` the pixel deltas of static instance
/// `instance` of `font` only, in the column of the one master `out` has: those of the column
/// named after the instance, else of the master the instance sits at. Away from the masters a
/// column of theirs counts for nothing, as a pixel at one size has no value in between; then
/// `warnings` names the zones and stems that lose deltas, when the font has TrueType hints
/// (guess on `hinting.tt.zones.deltas`).
fn settle_deltas(font: &Font, instance: usize, out: &mut Font, warnings: &mut Vec<String>) {
    let Some(inst) = font.instances.get(instance) else { return };
    let at = font.master_at(&inst.location.in_order(&font.axes)).map(|m| m.id.as_str());
    let mut lost = Vec::new();
    let Some(master) = Arc::make_mut(&mut out.masters).first_mut() else { return };
    let id = master.id.clone();
    for p in master.params.0.iter_mut().filter(|p| !p.disabled && (p.name == TTF_ZONES || p.name == TTF_STEMS)) {
        let what = if p.name == TTF_ZONES { "zone" } else { "stem" };
        let Value::Array(items) = &mut p.value else { continue };
        for (i, item) in items.items.iter_mut().enumerate() {
            let Value::Dict(d) = item else { continue };
            // Deltas that cannot be read stay, for the export to report.
            let Some(table) = d.get(DELTAS).and_then(Value::as_dict).cloned() else { continue };
            let cells = |column: &str| table.get(column).filter(|c| c.as_dict().is_none_or(|c| !c.is_empty())).cloned();
            if let Some(own) = own_column(font, inst).and_then(cells).or_else(|| at.and_then(cells)) {
                let mut settled = Dict::default();
                settled.insert(id.as_str(), own);
                d.insert(DELTAS, Value::Dict(settled));
                continue;
            }
            d.retain(|key, _| key != DELTAS);
            if at.is_none() && font.masters.iter().any(|m| cells(&m.id).is_some()) {
                let name = d.get("name").and_then(Value::as_str).map_or_else(|| (i + 1).to_string(), |n| format!("`{n}`"));
                lost.push(format!("{what} {name}"));
            }
        }
    }
    let hinted = || {
        out.glyphs.iter().any(|g| g.layers.iter().any(has_tt_instructions))
            || HintSettings::for_instance(out, instance, &id).is_ok_and(|s| s.autohint == Some(true))
    };
    if !lost.is_empty() && hinted() {
        let more = lost.len().saturating_sub(MAX_NAMED_GLYPHS);
        lost.truncate(MAX_NAMED_GLYPHS);
        let rest = if more > 0 { format!(" and {more} more") } else { String::new() };
        warnings.push(format!(
            "instance `{}` lies between the masters, whose pixel deltas do not interpolate, so it has none for {}{rest}; deltas in a column named after the instance apply to it",
            inst.name,
            lost.join(", ")
        ));
    }
}

/// [`finish_instance`] for an instance font that becomes a source: the hints that are not TrueType
/// instructions stay as they were interpolated, so a hint without nodes keeps numbers that fit
/// the instance.
pub(crate) fn finish_instance_source(font: &Font, instance: usize, out: &mut Font, warnings: &mut Vec<String>) {
    let others = |g: &Glyph| g.layers.iter().find(|l| l.is_master_layer()).map(|l| join_hints(&l.info.hints, &[]));
    let interpolated: Vec<Option<Vec<Hint>>> = out.glyphs.iter().map(|g| others(g)).collect();
    finish_instance(font, instance, out, warnings);
    for (i, kept) in interpolated.into_iter().enumerate() {
        let Some(kept) = kept else { continue };
        if out.glyphs.as_arcs().get(i).and_then(|g| others(g)).is_none_or(|now| now == kept) {
            continue;
        }
        if let Some(mut g) = out.glyphs.get_mut_at(i)
            && let Some(layer) = g.layers.iter_mut().find(|l| l.is_master_layer())
        {
            layer.info.hints = join_hints(&kept, &layer.info.hints);
        }
    }
}

/// The node counts of a layer's paths.
fn path_lengths(l: &Layer) -> Vec<usize> {
    l.shapes
        .iter()
        .filter_map(|s| match s {
            glyphcraft_model::Shape::Path(p) => Some(p.nodes.len()),
            _ => None,
        })
        .collect()
}

/// The warning for glyphs of an instance whose paths differ from master `master`'s, so they keep
/// the hints of their interpolated layer.
fn kept_warning(font: &Font, master: &str, glyphs: &[String]) -> String {
    format!(
        "the instance's paths differ from master `{}`'s in {}, so their hints are not carried over from it and each keeps the hints of its interpolated layer",
        master_name(font, master),
        name_list(glyphs)
    )
}

/// Gives the glyphs of the instance font `out` their hints at a value of a discrete axis whose
/// hint master `hint_master` is not the main master `main`; glyphs named in `own` keep theirs.
///
/// TrueType instructions: the hint master's, or for a glyph without any there the main master's
/// when they fit its outline, else none, with a warning. A glyph whose paths differ from the hint
/// master's keeps those of its interpolated layer, with a warning, and without one when an
/// alternate or intermediate layer at this value has instructions, which are then meant for those
/// paths. PostScript hints come from the main master, as in [`take_main_hints`].
fn take_hints_of(font: &Font, hint_master: &str, main: &str, own: &HashSet<String>, out: &mut Font, warnings: &mut Vec<String>) {
    let at = font.master(hint_master).map(|m| m.location.in_order(&font.axes).into_owned()).unwrap_or_default();
    let other = |hints: &[Hint]| join_hints(hints, &[]);
    // Glyphs that keep their interpolated layer's PostScript hints or instructions, and those the
    // main master's instructions do not fit.
    let (mut kept_ps, mut kept_tt, mut unfit) = (Vec::new(), Vec::new(), Vec::new());
    for i in 0..out.glyphs.len() {
        let Some(built) = out.glyphs.as_arcs().get(i).cloned() else { continue };
        let Some(glyph) = font.glyph(&built.name).filter(|_| !own.contains(&built.name)) else { continue };
        let Some(layer) = built.layers.iter().find(|l| l.is_master_layer()) else { continue };
        let special = |wanted: fn(&Layer) -> bool| {
            glyph.layers.iter().any(|l| {
                !l.is_master_layer()
                    && l.is_source_layer()
                    && wanted(l)
                    && layer_location(font, l).is_some_and(|place| same_discrete_values(font, &place, &at))
            })
        };

        let instructions: Vec<Hint> = match tt_source(glyph, hint_master, main, layer) {
            TtSource::Layer(l) if same_nodes(l, layer) => listed_like(l, layer).info.hints.clone(),
            TtSource::Layer(_) => {
                if !special(has_tt_instructions) {
                    kept_tt.push(built.name.clone());
                }
                layer.info.hints.clone()
            }
            _ if special(has_tt_instructions) => layer.info.hints.clone(),
            TtSource::Unfit => {
                unfit.push(built.name.clone());
                Vec::new()
            }
            TtSource::None => Vec::new(),
        };
        let mut others = other(&layer.info.hints);
        if let Some(source) = glyph.layer(main).map(|l| (other(&l.info.hints), l)).filter(|(hints, _)| !hints.is_empty() && *hints != others) {
            if path_lengths(source.1) == path_lengths(layer) {
                others = other(&listed_like(source.1, layer).info.hints);
            } else if !special(|l| !join_hints(&l.info.hints, &[]).is_empty()) {
                kept_ps.push(built.name.clone());
            }
        }
        let hints = join_hints(&others, &instructions);
        if hints != layer.info.hints
            && let Some(mut g) = out.glyphs.get_mut_at(i)
            && let Some(layer) = g.layers.iter_mut().find(|l| l.is_master_layer())
        {
            layer.info.hints = hints;
        }
    }
    if !kept_ps.is_empty() {
        warnings.push(kept_warning(font, main, &kept_ps));
    }
    if !kept_tt.is_empty() {
        warnings.push(kept_warning(font, hint_master, &kept_tt));
    }
    if !unfit.is_empty() {
        warnings.push(unfit_warning(font, hint_master, main, &unfit));
    }
}

/// Gives the glyphs of the instance font `out` the hints of the main master `main`, as
/// [`finish_instance`] says; glyphs named in `own` keep theirs.
fn take_main_hints(font: &Font, main: &str, own: &HashSet<String>, out: &mut Font, warnings: &mut Vec<String>) {
    let shape = path_lengths;
    let mut unfit: Vec<String> = Vec::new();
    for i in 0..out.glyphs.len() {
        let Some(name) = out.glyphs.as_arcs().get(i).map(|g| g.name.clone()) else { continue };
        let Some(glyph) = font.glyph(&name) else { continue };
        if own.contains(&name) {
            continue;
        }
        let Some(source) = glyph.layer(main).filter(|l| !l.info.hints.is_empty()) else { continue };
        let differs = out
            .glyphs
            .as_arcs()
            .get(i)
            .is_some_and(|g| g.layers.iter().any(|l| l.is_master_layer() && l.info.hints != source.info.hints && shape(l) != shape(source)));
        // Hints placed on an alternate or intermediate layer are meant for the paths that differ.
        if differs && !glyph.layers.iter().any(|l| !l.is_master_layer() && l.is_source_layer() && !l.info.hints.is_empty()) {
            unfit.push(name.clone());
        }
        let needs = out
            .glyphs
            .as_arcs()
            .get(i)
            .is_some_and(|g| g.layers.iter().any(|l| l.is_master_layer() && l.info.hints != source.info.hints && shape(l) == shape(source)));
        if !needs {
            continue;
        }
        let Some(mut g) = out.glyphs.get_mut_at(i) else { continue };
        for layer in g.layers.iter_mut().filter(|l| l.is_master_layer()) {
            if layer.info.hints != source.info.hints && shape(layer) == shape(source) {
                let hints = listed_like(source, layer).info.hints.clone();
                layer.info.hints = hints;
            }
        }
    }
    if !unfit.is_empty() {
        warnings.push(kept_warning(font, main, &unfit));
    }
}

/// Gives the TTFZones and TTFStems of the instance font `out` the interpolated values
/// [`TT_VALUES`] carries, by name, and takes that parameter off. Returns the values, in the order
/// of the main master's zones and stems, when there is one for each.
fn set_tt_values(font: &Font, main: &str, out: &mut Font) -> Option<Vec<f64>> {
    let mut found = None;
    let masters = Arc::make_mut(&mut out.masters);
    for m in masters.iter_mut() {
        let Some(pos) = m.params.0.iter().position(|p| p.name == TT_VALUES) else { continue };
        let values: Vec<f64> = match m.params.0.remove(pos).value {
            Value::Array(a) => a.items.iter().filter_map(|v| v.as_num().map(|n| n.as_f64())).collect(),
            _ => continue,
        };
        let Ok(main_settings) = HintSettings::for_master(font, main) else { continue };
        let (zones, stems) = (&main_settings.tt_zones, &main_settings.tt_stems);
        if values.len() != zones.len() * 2 + stems.len() {
            continue;
        }
        let set = |d: &mut Dict, keys: [&str; 2], v: f64| {
            let key = keys.into_iter().find(|k| d.get(k).is_some()).unwrap_or(keys[0]);
            if let Some(n) = Number::float(v) {
                d.insert(key, Value::Number(n));
            }
        };
        for p in m.params.0.iter_mut().filter(|p| !p.disabled) {
            let Value::Array(items) = &mut p.value else { continue };
            for (i, item) in items.items.iter_mut().enumerate() {
                let Value::Dict(d) = item else { continue };
                let name = d.get("name").and_then(Value::as_str).map(str::to_string);
                if p.name == TTF_ZONES {
                    let what = name.unwrap_or_else(|| format!("zone {}", i + 1));
                    let Some(z) = zones.iter().position(|z| z.name == what) else { continue };
                    let (Some(&at), Some(&size)) = (values.get(2 * z), values.get(2 * z + 1)) else { continue };
                    set(d, ["position", "pos"], at);
                    set(d, ["size", "size"], size);
                } else if p.name == TTF_STEMS {
                    let what = name.unwrap_or_else(|| format!("stem {}", i + 1));
                    let Some(s) = stems.iter().position(|s| s.name == what) else { continue };
                    let Some(&width) = values.get(2 * zones.len() + s) else { continue };
                    set(d, ["width", "size"], width);
                }
            }
        }
        found = Some(values);
    }
    found
}

/// Writes the TTFZones and TTFStems of the instance font `out` as the main master `main` of
/// `font` lists them: instructions name zones and stems by their place in that list, and `out`
/// has the list of the master it was interpolated from. `values`: the interpolated values of
/// [`set_tt_values`]; without them each entry has those of the instance's entry of that name.
/// Lists that agree already are left as they are.
fn lay_out_definitions(font: &Font, main: &str, values: Option<&[f64]>, out: &mut Font) {
    let Some(id) = out.masters.first().map(|m| m.id.clone()) else { return };
    let (Ok(main_settings), Ok(own)) = (HintSettings::for_master(font, main), HintSettings::for_master(out, &id)) else { return };
    let (mut zones, mut stems) = laid_out((main_settings.tt_zones, main_settings.tt_stems), &own.tt_zones, &own.tt_stems);
    if let Some(values) = values {
        for (z, [position, size]) in zones.iter_mut().zip(values.as_chunks::<2>().0) {
            (z.position, z.size) = (*position, *size);
        }
        for (s, v) in stems.iter_mut().zip(values.iter().skip(2 * zones.len())) {
            s.size = *v;
        }
    }
    let Ok(main_master) = font.master(main) else { return };
    // The main master's stored entry carries the deltas; a zone or stem without one is derived
    // from the font's metrics and has none.
    let stored = |name: &str, i: usize| -> Dict {
        let items = main_master.params.get(name).and_then(Value::as_array).map(|a| a.items.as_slice()).unwrap_or_default();
        items.get(i).and_then(Value::as_dict).cloned().unwrap_or_default()
    };
    let number = |d: &mut Dict, key: &str, v: f64| {
        if let Some(n) = Number::float(v) {
            d.insert(key, Value::Number(n));
        }
    };
    let text = |d: &mut Dict, key: &str, v: &str| d.insert(key, Value::String(Str::new(v)));
    let list = |items: Vec<Value>| Value::Array(Array { items, ..Default::default() });
    let new_zones = (zones != own.tt_zones).then(|| {
        let entries = zones.iter().enumerate().map(|(i, z)| {
            let mut d = stored(TTF_ZONES, i);
            text(&mut d, "name", &z.name);
            number(&mut d, "position", z.position);
            number(&mut d, "size", z.size);
            // An empty name aligns the zone to none.
            text(&mut d, "align", z.align.as_deref().unwrap_or_default());
            if let Some(f) = &z.filter {
                text(&mut d, "filter", f);
            }
            Value::Dict(d)
        });
        list(entries.collect())
    });
    let new_stems = (stems != own.tt_stems).then(|| {
        let entries = stems.iter().enumerate().map(|(i, s)| {
            let mut d = stored(TTF_STEMS, i);
            text(&mut d, "name", &s.name);
            d.insert("horizontal", Value::Number(Number::int(i64::from(s.horizontal))));
            number(&mut d, "width", s.size);
            if let Some(f) = &s.filter {
                text(&mut d, "filter", f);
            }
            Value::Dict(d)
        });
        list(entries.collect())
    });
    let masters = Arc::make_mut(&mut out.masters);
    let Some(m) = masters.first_mut() else { return };
    for (name, value) in [(TTF_ZONES, new_zones), (TTF_STEMS, new_stems)] {
        if let Some(v) = value {
            m.params.set(name, v);
        }
    }
}
