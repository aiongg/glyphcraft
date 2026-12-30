//! A preview font kept current while the drawings and the kerning change: lines of text after an edit without a new
//! build (row `textPreview.layout`).
//!
//! A [`LiveBase`] is one full build of the preview font ([`crate::preview`]) at one place, with what its generated
//! lookups were made from. While a changed font has the same structure ([`LiveBase::accepts`]: the glyphs with their
//! code points, categories, groups, anchor names and components, the feature code, the settings, the same kerning
//! pairs), its `GSUB`, `GDEF`, `cmap` and the numbering of its `GPOS` lookups stay. [`LiveBase::font_for`] then gives
//! the bytes of a font that shapes the glyphs asked for as a full build of the changed font does: the advances, the
//! kerning and the mark attachment of those glyphs are made by the compiler's own stages from a small font that holds
//! only them, and the generated `GPOS` lookups hold only these rules ([`crate::live_gpos`]). The lookups the feature
//! code spells out stay byte for byte. The time grows with the glyphs asked for, not with the font.
//!
//! The place asked for may be another than the base's ([`LiveBase::serves`]): another master, an instance
//! or any location on the axes, where the small font is interpolated.
//!
//! Files the feature code includes are the caller's to read ([`Included`]): a base goes with their state.
//!
//! Every doubt is answered with a full build: `accepts` says no and `font_for` gives `None` where the new font could be
//! written differently. The automatic feature code is an export's ([`crate::automatic`]), and a base is no good once an
//! export writes another; where only that is in doubt, `accepts` says so ([`Accepted::ButForTheCode`]). What a base cannot
//! follow at all, so that every edit of a glyph or of the kerning takes a build: code with tokens, which read the
//! drawings, contextual marks, contextual kerning and optical bounds, the glyph lists of the export parameters, and the
//! source filters that change drawings.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_fea::{FeatureKey, GeneratedLookups, GeneratedRules, GlyphId16, LookupOrigin};
use glyphcraft_features::marks::{MarkLimits, MarkRequest};
use glyphcraft_features::per_master::{MasterCode, master_code};
use glyphcraft_features::{FEATURE_WRITERS_KEY, KernRequest, MarkSpacing};
use glyphcraft_interp::doc_rules::{DocRules, document_rules, swaps_at};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{
    Component, Font, Glyph, GlyphTable, Instance, KernFirst, KernTable, Kerning, Layer, MasterKerning, Params, ResolvedGlyph, Shape, Target,
    is_ufo_family, side_group, ufo_classes,
};
use glyphcraft_spacing::kerning::KernIndex;

use crate::automatic::Written;
use crate::layout::{LayoutOptions, LiveInputs};
use crate::live_gpos::{Gpos, Subtables, kind_of, subtables};
use crate::preview::{Prepared, PreviewFont, PreviewKind, Stages};
use crate::{CompileError, Options};

/// Most kerning pairs added since the base was built.
const MAX_NEW_PAIRS: usize = 256;
/// Most glyphs whose groups those pairs name.
const MAX_NEW_MEMBERS: usize = 4_000;

/// Where a line stands on the axes.
#[derive(Clone, Debug, PartialEq)]
pub enum LivePlace {
    Target(Target),
    /// Internal coordinates, one per axis.
    Location(Vec<f64>),
}

/// How a full build of a font stands to a base ([`LiveBase::accepts`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Accepted {
    /// It differs only in what [`LiveBase::font_for`] remakes.
    Yes,
    /// It may have other automatic feature code beside that: a drawing the generators measure is another one.
    ButForTheCode,
    No,
}

/// The files the feature code includes, as they are on disk or changed in the document.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Included {
    /// Tells two states of the files apart.
    pub key: u64,
    /// What stands in them.
    pub code: Vec<Arc<str>>,
}

/// A build of the preview font that is kept current.
#[derive(Debug)]
pub struct LiveBase {
    font: Font,
    place: LivePlace,
    options: Options,
    /// `None`: they cannot be told, so the base is good for the font it was built from only.
    included: Option<Included>,
    full: Arc<PreviewFont>,
    /// `None`: only a font with these very glyphs and this kerning is served.
    parts: Option<Parts>,
    other_places: bool,
    /// The designspace's rules, which swap glyphs in an instance.
    rules: Option<DocRules>,
    /// The automatic feature code of the build and the glyphs it was written for; `None`: the code is as stored.
    automatic: Option<(Vec<String>, Arc<Written>)>,
}

#[derive(Debug)]
struct Parts {
    inputs: LiveInputs,
    gpos: Option<Gpos>,
    /// For each generated lookup the `GPOS` lookup its rules stand in; `None` for one that was not written.
    slots: Vec<Option<usize>>,
    /// Exported glyph name → glyph id.
    ids: HashMap<String, u16>,
    /// Per glyph id, whether the kerning takes it for a mark, and of which kind.
    marks: Vec<Option<MarkSpacing>>,
    /// Where `hmtx` starts in the full font.
    hmtx: usize,
}

/// What a font has for a few glyphs.
struct Made {
    advances: Vec<(u16, u16)>,
    /// `GPOS` lookup → its rules, each list with its anchor name.
    rules: BTreeMap<usize, Vec<(String, GeneratedRules)>>,
    /// The `GPOS` lookups those rules replace the contents of.
    replaced: HashSet<usize>,
}

/// `place` as a target of `font`; a location becomes one more instance.
fn target_at(font: &mut Font, place: &LivePlace) -> Target {
    match place {
        LivePlace::Target(target) => target.clone(),
        LivePlace::Location(location) => {
            let location = font.axes.at(location.iter().copied());
            let instances = Arc::make_mut(&mut font.instances);
            instances.push(Instance { name: "Preview Location".into(), location, exports: false, ..Instance::default() });
            Target::Instance(instances.len() - 1)
        }
    }
}

pub(crate) fn same<T: PartialEq>(a: &Arc<T>, b: &Arc<T>) -> bool {
    Arc::ptr_eq(a, b) || a == b
}

impl LiveBase {
    /// The full build of `font` at `place`, kept. `included`: the files its feature code includes, `None` when they
    /// cannot be told.
    pub fn build(font: &Font, place: &LivePlace, options: &Options, included: Option<Included>) -> Result<LiveBase, CompileError> {
        let mut at_place = font.clone();
        let target = target_at(&mut at_place, place);
        let layout = LayoutOptions { debug_lookups: true, keep_inputs: true, ..LayoutOptions::default() };
        let mut stages = Stages::run_with(&at_place, &target, options, layout)?;
        let inputs = stages.layout.inputs.take();
        let master = match &target {
            Target::Master(id) => id.as_str(),
            Target::Instance(_) => "",
        };
        let full = stages.font(master, PreviewKind::Full)?;
        let parts = inputs.zip(included.as_ref()).and_then(|(inputs, included)| Parts::of(font, &stages, *inputs, &full, included));
        // Code that goes by the drawings may be another one at another place.
        let measured = stages.automatic.as_ref().is_some_and(|(_, written)| written.measured());
        let other_places = parts.is_some() && !measured && one_base(font, included.as_ref());
        let rules = is_ufo_family(font.source.format).then(|| document_rules(font)).flatten();
        Ok(LiveBase {
            font: font.clone(),
            place: place.clone(),
            options: options.clone(),
            included,
            full: Arc::new(full),
            parts,
            other_places,
            rules,
            automatic: stages.automatic.take(),
        })
    }

    /// The font as built, for the font it was built from. It also finds the glyphs a line shows, in every font
    /// [`LiveBase::accepts`] takes.
    pub fn full(&self) -> &Arc<PreviewFont> {
        &self.full
    }

    pub fn place(&self) -> &LivePlace {
        &self.place
    }

    /// Whether `font` is the one the base was built from, as far as the full font shows it.
    pub fn is_of(&self, font: &Font) -> bool {
        same_settings(&self.font, font) && same_glyphs(&self.font, font) && same(&self.font.kerning, &font.kerning)
    }

    /// Whether a full build of `font` with `options` differs from this one only in what [`LiveBase::font_for`] remakes.
    pub fn accepts(&self, font: &Font, options: &Options, included: Option<&Included>) -> Accepted {
        // The check of included files is the caller's own.
        let options_same = self.options.glyph_data == options.glyph_data && self.options.feature_dir == options.feature_dir;
        let files_same = included.is_some() && self.included.as_ref() == included;
        if !options_same || !files_same || !same_settings(&self.font, font) {
            return Accepted::No;
        }
        let Some(parts) = &self.parts else {
            let is_same = same_glyphs(&self.font, font) && same(&self.font.kerning, &font.kerning);
            return if is_same { Accepted::Yes } else { Accepted::No };
        };
        let (before, now) = (self.font.glyphs.as_arcs(), font.glyphs.as_arcs());
        if before.len() != now.len() || !before.iter().zip(now).all(|(a, b)| Arc::ptr_eq(a, b) || same_structure(a, b)) {
            return Accepted::No;
        }
        let mut added = Vec::new();
        if !same(&self.font.kerning, &font.kerning) {
            let pairs = new_pairs(&self.font.kerning, &font.kerning).filter(|_| parts.inputs.kern_scripts.is_some());
            let Some(pairs) = pairs.filter(|pairs| self.has_room(font, pairs)) else { return Accepted::No };
            added = pairs;
        }
        self.writes_the_same(font, &added, options)
    }

    /// Whether an export of `font`, whose structure is the base's and which kerns the pairs `added` more, for which the
    /// base has room, writes the automatic feature code as it stands in the base. Nothing is written to find out: where
    /// that would take it, the answer is not `Yes`, and the build that follows writes the code.
    fn writes_the_same(&self, font: &Font, added: &[NewPair], options: &Options) -> Accepted {
        let Some((names, written)) = &self.automatic else { return Accepted::Yes };
        // The code lists the scripts that kern in any master. Those of a pair at the base's own place are listed, as
        // `has_room` found them kerned there, and so are those of the same pair in another master; of any other pair in
        // another master nothing is known.
        let first = font.masters.first().map(|m| m.id.as_str()).filter(|id| matches!(&self.place, LivePlace::Target(Target::Master(m)) if m == id));
        let listed = first.is_some_and(|first| {
            let there: HashSet<(&str, &str)> = added.iter().filter(|p| p.master == first).map(|p| (p.first.as_str(), p.second.as_str())).collect();
            added.iter().all(|p| there.contains(&(p.first.as_str(), p.second.as_str())))
        });
        let same_pairs = listed || written.holds_for_pairs(&self.font, added);
        if same_pairs && written.holds_for_glyphs(&self.font, font) {
            return Accepted::Yes;
        }
        if matches!(self.place, LivePlace::Target(Target::Master(_)))
            && let Some(data) = crate::compile_glyph_data(options)
            && options.automatic.known(font, &data, Some(names)).flatten().is_some_and(|now| now.features == written.features)
        {
            return Accepted::Yes;
        }
        if same_pairs { Accepted::ButForTheCode } else { Accepted::No }
    }

    /// Whether [`LiveBase::font_for`] can be asked for `place`, the base's own or another: nothing in the font says that
    /// a feature, a glyph's drawing or a class is another one there. The answer to [`LiveBase::font_for`] can still be
    /// `None`, for a place that kerns scripts the base's does not.
    pub fn serves(&self, font: &Font, place: &LivePlace) -> bool {
        if *place == self.place {
            return true;
        }
        // Where a rule swaps glyphs, groups and anchors are others'.
        self.other_places
            && self.swaps(font, &self.place).is_empty()
            && self.swaps(font, place).is_empty()
            && match place {
                LivePlace::Target(Target::Instance(i)) => {
                    font.instances.get(*i).is_some_and(|inst| inst.kind.is_none() && plain(&inst.params) && inst.user_data.0.entries.is_empty())
                }
                _ => true,
            }
    }

    /// The glyphs of `font` that rules of the designspace swap at `place`. A master keeps its own.
    fn swaps(&self, font: &Font, place: &LivePlace) -> Vec<(String, String)> {
        let location = match place {
            LivePlace::Target(Target::Master(_)) => None,
            LivePlace::Target(Target::Instance(i)) => font.instances.get(*i).map(|inst| inst.location.in_order(&font.axes)),
            LivePlace::Location(location) => Some(Cow::Borrowed(location.as_slice())),
        };
        self.rules.as_ref().zip(location).map(|(rules, at)| swaps_at(rules, &at, |n| font.glyphs.get(n).is_some())).unwrap_or_default()
    }

    /// The preview font of `font`, which [`LiveBase::accepts`], for lines that show no other glyphs than `gids`:
    /// the names, private-use code points and features of [`LiveBase::full`] stay right for it. `None`: it takes a
    /// build at `place`.
    pub fn font_for(&self, font: &Font, place: &LivePlace, gids: &[u16]) -> Result<Option<Vec<u8>>, CompileError> {
        let Some(parts) = &self.parts else { return Ok(None) };
        let Some(made) = self.made(parts, font, place, gids)? else { return Ok(None) };
        let mut bytes = self.full.bytes.clone();
        for (gid, advance) in &made.advances {
            let at = parts.hmtx.saturating_add(4 * usize::from(*gid));
            let Some(place) = bytes.get_mut(at..at.saturating_add(2)) else { return Ok(None) };
            place.copy_from_slice(&advance.to_be_bytes());
        }
        if !made.replaced.is_empty() {
            let mut lookups: HashMap<usize, Subtables> = HashMap::with_capacity(made.rules.len());
            for (slot, rules) in made.rules {
                let list: Vec<(&str, GeneratedRules)> = rules.iter().map(|(class, rules)| (class.as_str(), rules.clone())).collect();
                let Some(tables) = subtables(&list) else { return Ok(None) };
                lookups.insert(slot, tables);
            }
            let Some(gpos) = parts.gpos.as_ref().and_then(|g| g.with(&made.replaced, &lookups)) else { return Ok(None) };
            if put_table(&mut bytes, *b"GPOS", &gpos).is_none() {
                return Ok(None);
            }
        }
        Ok(Some(bytes))
    }

    /// Whether the lookups have room for the pairs added to the kerning of `font`.
    fn has_room(&self, font: &Font, added: &[NewPair]) -> bool {
        let Some(parts) = &self.parts else { return false };
        let (mut names, mut groups) = (HashSet::new(), HashSet::new());
        for side in added.iter().flat_map(|pair| [pair.first.as_str(), pair.second.as_str()]) {
            match side_group(side) {
                Some(group) => groups.insert(group),
                None => names.insert(side),
            };
        }
        let named = |g: &Glyph| names.contains(g.name.as_str()) || groups_of(g).any(|group| groups.contains(group));
        let gids: Vec<u16> =
            font.glyphs.iter().filter(|g| named(g)).filter_map(|g| parts.ids.get(&g.name).copied()).take(MAX_NEW_MEMBERS + 1).collect();
        gids.len() <= MAX_NEW_MEMBERS && self.made(parts, font, &self.place, &gids).is_ok_and(|made| made.is_some())
    }

    /// The advances and the generated rules `font` has at `place` for the glyphs `gids`.
    fn made(&self, parts: &Parts, font: &Font, place: &LivePlace, gids: &[u16]) -> Result<Option<Made>, CompileError> {
        let gids: BTreeSet<u16> = gids.iter().copied().collect();
        let own_place = *place == self.place;
        let kerning = !(own_place && same(&font.kerning, &self.font.kerning)) && !(font.kerning.is_empty() && self.font.kerning.is_empty());
        let scripts = parts.inputs.kern_scripts.as_ref();
        if kerning && scripts.is_none() {
            return Ok(None);
        }
        let names: Vec<&str> = gids.iter().filter_map(|gid| self.full.glyph_order.get(usize::from(*gid))).map(String::as_str).collect();
        // A swap needs both its glyphs.
        let swaps = self.swaps(font, place);
        let held: Vec<&str> = names.iter().copied().chain(swaps.iter().flat_map(|(a, b)| [a.as_str(), b.as_str()])).collect();
        // The glyph that one of these follows may not be among them. A master's preview has the drawings as they are stored.
        let as_stored = matches!(place, LivePlace::Target(Target::Master(_)));
        let followed = if as_stored { None } else { crate::followers::of(font, self.options.glyph_data.0.as_ref()) };
        let mut small = few(followed.as_ref().unwrap_or(font), &held, kerning);
        if !own_place && !small.glyphs.iter().all(|g| alike_in_masters(g)) {
            return Ok(None);
        }
        let target = target_at(&mut small, place);
        let options = Options { followed: true, ..self.options.clone() };
        let mut quiet = Vec::new();
        let Prepared { source, resolved, glyphs, edits, .. } = Prepared::new(&small, &target, &options, &mut quiet)?;
        if !edits.is_empty() {
            return Ok(None);
        }
        let mut order: Vec<(u16, ResolvedGlyph)> =
            glyphs.into_iter().filter_map(|g| Some((*parts.ids.get(&g.name)?, g))).filter(|(gid, _)| gids.contains(gid)).collect();
        order.sort_by_key(|(gid, _)| *gid);
        // Only the drawn `.notdef` is not a glyph of the font.
        if order.len() != names.iter().filter(|n| font.glyphs.get(n).is_some()).count() {
            return Ok(None);
        }
        let (order_ids, glyphs): (Vec<u16>, Vec<ResolvedGlyph>) = order.into_iter().unzip();
        let ids: Vec<GlyphId16> = order_ids.iter().copied().map(GlyphId16::new).collect();
        let no_names: HashMap<&str, &str> = HashMap::new();
        let kern_glyphs = crate::kern::glyphs_at(order_ids.iter().copied().map(Some).zip(&glyphs), &no_names, parts.inputs.gdef_classes.as_ref());
        // A mark that gets or loses its advance goes to other lookups.
        if own_place || kerning {
            let before = |gid: &u16| parts.marks.get(usize::from(*gid)).copied().flatten();
            if order_ids.iter().zip(&kern_glyphs).any(|(gid, g)| before(gid) != g.mark) {
                return Ok(None);
            }
        }

        let whole = &parts.inputs.generated;
        let is_pair = |rules: &GeneratedRules| matches!(rules, GeneratedRules::Pair { .. });
        let mut rules: Vec<(usize, GeneratedRules)> = Vec::new();
        if whole.lookups.iter().any(|l| !is_pair(&l.rules)) {
            let data = crate::compile_glyph_data(&self.options);
            let input = crate::marks::input(Some(&*source), data.as_deref(), &resolved, &glyphs, &no_names, Vec::new(), None, &mut quiet);
            let request =
                MarkRequest { input: &input, master: &resolved.master, tags: parts.inputs.mark_tags, limits: MarkLimits::default(), gsub: None };
            let Ok(Some(marks)) = glyphcraft_features::implicit::marks_among(whole, &ids, &request) else { return Ok(None) };
            rules.extend(marks);
        }
        if let Some(scripts) = scripts.filter(|_| kerning) {
            let index = KernIndex::new(&source);
            let request = KernRequest {
                font: &source,
                index: &index,
                master: &resolved.master,
                glyphs: &kern_glyphs,
                tags: parts.inputs.kern_tags,
                limits: crate::kern::limits(),
                language_systems: &[],
                gsub: None,
                variable: None,
                alternates: None,
            };
            let Ok(Some(pairs)) = glyphcraft_features::kern_lookups_among(&request, &ids, scripts) else { return Ok(None) };
            rules.extend(pairs);
        }

        let slot_of = |index: usize| parts.slots.get(index).copied().flatten();
        let replaced = whole.lookups.iter().enumerate().filter(|(_, l)| kerning || !is_pair(&l.rules)).filter_map(|(i, _)| slot_of(i)).collect();
        let mut by_slot: BTreeMap<usize, Vec<(String, GeneratedRules)>> = BTreeMap::new();
        for (index, list) in rules {
            let class = whole.lookups.get(index).map(|l| l.class.clone()).unwrap_or_default();
            match slot_of(index) {
                Some(slot) => by_slot.entry(slot).or_default().push((class, list)),
                // The base wrote no lookup for them.
                None if has_rules(&list) => return Ok(None),
                None => {}
            }
        }
        let advances = order_ids.iter().zip(&glyphs).map(|(gid, g)| (*gid, crate::u16_of(g.width))).collect();
        Ok(Some(Made { advances, rules: by_slot, replaced }))
    }
}

impl Parts {
    /// `None` when edits of `font` cannot be followed.
    fn of(font: &Font, stages: &Stages, mut inputs: LiveInputs, full: &PreviewFont, included: &Included) -> Option<Parts> {
        let read_from_drawings = inputs.written_as_code || code_has(font, included, &["$"]);
        if read_from_drawings || stages.source_filtered || !stages.edits.is_empty() || !inputs.generated.axes.is_empty() {
            return None;
        }
        // The rules of contextual kerning depend on every pair of their glyphs, and have lookups of their own.
        if inputs.generated.lookups.iter().any(|l| matches!(l.rules, GeneratedRules::Context { .. })) {
            return None;
        }
        // Groups of a master's own are read from its file, not from the glyphs.
        if font.masters.iter().any(|m| glyphcraft_interp::kern_groups::own_kern_groups(font, &m.id).is_some()) {
            inputs.kern_scripts = None;
        }
        let gpos = match &stages.layout.compiled.gpos {
            Some(bytes) => Some(Gpos::new(bytes)?),
            None => None,
        };
        let origins = stages.layout.compiled.lookup_debug.as_ref().map_or(&[][..], |d| d.gpos.as_slice());
        let slots = slots(&inputs.generated, origins, gpos.as_ref())?;
        let marks = crate::kern::glyphs(&stages.glyphs, &HashMap::new(), inputs.gdef_classes.as_ref()).iter().map(|g| g.mark).collect();
        let ids = stages.glyphs.iter().zip(0u16..=u16::MAX).map(|(g, gid)| (g.name.clone(), gid)).collect();
        let (_, hmtx, length) = find_table(&full.bytes, *b"hmtx")?;
        (length >= 4 * stages.glyphs.len()).then_some(Parts { inputs, gpos, slots, ids, marks, hmtx })
    }
}

/// All feature code of the font: its entries, and the files of masters that have their own.
pub fn feature_code(font: &Font) -> impl Iterator<Item = &str> {
    let f = &font.features;
    let entries = f.prefixes.iter().chain(&f.classes).chain(&f.features).map(|s| s.code.as_str());
    entries.chain(font.masters.iter().filter_map(move |m| match master_code(font, m) {
        MasterCode::Own(code) => Some(code),
        MasterCode::Shared | MasterCode::Outdated => None,
    }))
}

/// Whether the feature code can give other values in one master than in another: a value for places on the axes, one read
/// from the drawings, or a master with code of its own.
pub fn code_differs_by_master(font: &Font) -> bool {
    let by_place =
        |code: &str| code.split('(').skip(1).filter_map(|rest| rest.split(')').next()).any(|value| value.contains('=') && value.contains(':'));
    feature_code(font).any(|code| code.contains('$') || by_place(code))
        || font.masters.iter().any(|master| matches!(master_code(font, master), MasterCode::Own(_)))
}

/// Whether the code or a file it includes holds one of `words` outside comments and the names of included files.
fn code_has(font: &Font, included: &Included, words: &[&str]) -> bool {
    let written = |line: &str| {
        let line = without_includes(line.split('#').next().unwrap_or_default());
        words.iter().any(|w| line.contains(w))
    };
    feature_code(font).chain(included.code.iter().map(|c| &**c)).any(|c| c.split(['\n', '\r']).any(written))
}

/// `line` without its `include(file)` statements.
fn without_includes(line: &str) -> Cow<'_, str> {
    if !line.contains("include") {
        return Cow::Borrowed(line);
    }
    let (mut out, mut rest) = (String::with_capacity(line.len()), line);
    while let Some((before, after)) = rest.split_once("include") {
        out.push_str(before);
        out.push(' ');
        rest = after.trim_start().strip_prefix('(').and_then(|name| name.split_once(')')).map_or(after, |(_, after)| after);
    }
    out.push_str(rest);
    Cow::Owned(out)
}

/// The features whose generated lookups the compiler adds as one block.
fn block(feature: &FeatureKey) -> Option<u8> {
    block_of(feature.feature.to_be_bytes())
}

fn block_of(tag: [u8; 4]) -> Option<u8> {
    match &tag {
        b"curs" => Some(0),
        b"kern" | b"dist" | b"vkrn" => Some(1),
        b"abvm" => Some(2),
        b"blwm" => Some(3),
        b"mark" => Some(4),
        b"mkmk" => Some(5),
        _ => None,
    }
}

/// Whether an entry adds rules to its lookup.
fn has_rules(rules: &GeneratedRules) -> bool {
    match rules {
        GeneratedRules::Pair { glyph_pairs, class_pairs } => {
            !glyph_pairs.is_empty() || class_pairs.iter().any(|p| !p.left.is_empty() && !p.right.is_empty())
        }
        GeneratedRules::MarkToBase { marks, bases } | GeneratedRules::MarkToMark { marks, bases } => !marks.is_empty() && !bases.is_empty(),
        GeneratedRules::MarkToLigature { marks, ligatures } => !marks.is_empty() && !ligatures.is_empty(),
        GeneratedRules::Cursive { glyphs } => !glyphs.is_empty(),
        GeneratedRules::Context { rules } => !rules.is_empty(),
    }
}

/// The `GPOS` lookup of each generated one. The compiler keeps the order of the generated lookups inside a block, and
/// they are the lookups without a place in the code; `None` when the table does not look like that.
fn slots(generated: &GeneratedLookups, origins: &[LookupOrigin], gpos: Option<&Gpos>) -> Option<Vec<Option<usize>>> {
    if gpos.map_or(0, Gpos::lookup_count) != origins.len() {
        return None;
    }
    let mut free: HashMap<u8, std::collections::VecDeque<usize>> = HashMap::new();
    for (index, origin) in origins.iter().enumerate().filter(|(_, o)| o.place.is_none() && o.name.is_none()) {
        let (_, _, feature) = origin.feature?;
        free.entry(block_of(feature.to_be_bytes())?).or_default().push_back(index);
    }
    let mut blocks: HashMap<usize, u8> = HashMap::new();
    for (key, indices) in &generated.features {
        for index in indices {
            blocks.insert(*index, block(key)?);
        }
    }
    let mut out = Vec::with_capacity(generated.lookups.len());
    for run in generated.lookups.chunk_by(|_, next| next.joined) {
        let first = out.len();
        let block = (first..first.saturating_add(run.len())).find_map(|i| blocks.get(&i));
        let slot = match block.filter(|_| run.iter().any(|l| has_rules(&l.rules))) {
            Some(block) => Some(free.get_mut(block)?.pop_front()?),
            None => None,
        };
        for lookup in run {
            let slot = slot.filter(|_| has_rules(&lookup.rules));
            if let Some(slot) = slot
                && gpos?.kind(slot)? != kind_of(&lookup.rules)
            {
                return None;
            }
            out.push(slot);
        }
    }
    free.values().all(std::collections::VecDeque::is_empty).then_some(out)
}

/// The kerning groups a glyph is in, whichever side.
fn groups_of(g: &Glyph) -> impl Iterator<Item = &str> {
    let k = &g.kern_groups;
    [&k.left, &k.right, &k.top, &k.bottom].into_iter().filter_map(|g| g.as_deref())
}

/// `font` with the glyphs `names` alone and the glyphs their components use, in the font's order, and with the kerning
/// among `names` or none.
fn few(font: &Font, names: &[&str], kerning: bool) -> Font {
    let mut held: BTreeSet<usize> = BTreeSet::new();
    let mut open: Vec<usize> = names.iter().filter_map(|n| font.glyphs.position(n)).collect();
    while let Some(at) = open.pop() {
        if !held.insert(at) {
            continue;
        }
        let shapes = font.glyphs.as_arcs().get(at).into_iter().flat_map(|g| &g.layers).flat_map(|l| &l.shapes);
        open.extend(shapes.filter_map(|s| if let Shape::Component(c) = s { font.glyphs.position(&c.glyph) } else { None }));
    }
    let mut out = font.clone();
    out.glyphs = GlyphTable::from_glyphs(held.iter().filter_map(|at| font.glyphs.as_arcs().get(*at)).cloned().collect());
    out.kerning = if kerning { Arc::new(kerning_among(font, names)) } else { Arc::default() };
    out
}

/// The kerning of `font` between the glyphs `names` and their groups. Of the right-to-left pairs also those with only
/// one side here: a glyph's side of its group depends on whether it has any.
fn kerning_among(font: &Font, names: &[&str]) -> Kerning {
    let glyphs: HashSet<&str> = names.iter().copied().collect();
    let groups: HashSet<&str> = names.iter().filter_map(|n| font.glyphs.get(n)).flat_map(|g| groups_of(g)).collect();
    let holds = |side: &str| side_group(side).map_or_else(|| glyphs.contains(side), |group| groups.contains(group));
    let table = |table: &KernTable, both: bool| -> KernTable {
        let master = |m: &MasterKerning| {
            let first = |f: &KernFirst| {
                let here = holds(&f.first);
                if both && !here {
                    return None;
                }
                let seconds: Vec<(String, f64)> = f.seconds.iter().filter(|(s, _)| (here && !both) || holds(s)).cloned().collect();
                (!seconds.is_empty()).then(|| KernFirst { first: f.first.clone(), seconds })
            };
            MasterKerning { master: m.master.clone(), firsts: m.firsts.iter().filter_map(first).collect() }
        };
        KernTable(table.0.iter().map(master).collect())
    };
    let k = &font.kerning;
    Kerning { ltr: table(&k.ltr, true), rtl: table(&k.rtl, false), vertical: table(&k.vertical, true), context: Vec::new() }
}

/// A pair that a master kerns and did not kern before.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct NewPair {
    pub(crate) master: String,
    pub(crate) first: String,
    pub(crate) second: String,
}

/// The pairs `now` has and `before` has not; `None` when it lacks one of `before`'s, or has too
/// many new ones. A pair of two groups with the value 0 is no pair: the kern writer leaves it out.
pub(crate) fn new_pairs(before: &Kerning, now: &Kerning) -> Option<Vec<NewPair>> {
    if before.context != now.context {
        return None;
    }
    let mut added = Vec::new();
    for (a, b) in [(&before.ltr, &now.ltr), (&before.rtl, &now.rtl), (&before.vertical, &now.vertical)] {
        let empty = MasterKerning::default();
        for old in &a.0 {
            let new = b.0.iter().find(|m| m.master == old.master).unwrap_or(&empty);
            changed_pairs(old, new, &mut added)?;
        }
        for new in b.0.iter().filter(|m| !a.0.iter().any(|old| old.master == m.master)) {
            changed_pairs(&empty, new, &mut added)?;
        }
    }
    Some(added)
}

fn counts(first: &str, second: &str, value: f64) -> bool {
    value != 0.0 || side_group(first).is_none() || side_group(second).is_none()
}

fn changed_pairs(old: &MasterKerning, new: &MasterKerning, added: &mut Vec<NewPair>) -> Option<()> {
    let in_place = old.firsts.len() <= new.firsts.len() && old.firsts.iter().zip(&new.firsts).all(|(a, b)| a.first == b.first);
    let places: HashMap<&str, &KernFirst> = if in_place { HashMap::new() } else { new.firsts.iter().map(|f| (f.first.as_str(), f)).collect() };
    let nothing = KernFirst::default();
    let mut compare = |a: &KernFirst, b: &KernFirst| -> Option<()> {
        if a.seconds == b.seconds {
            return Some(());
        }
        let first = if a.first.is_empty() { b.first.as_str() } else { a.first.as_str() };
        let present = |f: &KernFirst| -> HashSet<String> {
            f.seconds.iter().filter(|(second, value)| counts(first, second, *value)).map(|(second, _)| second.clone()).collect()
        };
        let (had, has) = (present(a), present(b));
        if !had.is_subset(&has) || added.len().saturating_add(has.len() - had.len()) > MAX_NEW_PAIRS {
            return None;
        }
        let pair = |second: &String| NewPair { master: new.master.clone(), first: first.to_string(), second: second.clone() };
        added.extend(has.difference(&had).map(pair));
        Some(())
    };
    for (i, a) in old.firsts.iter().enumerate() {
        let b = if in_place { new.firsts.get(i) } else { places.get(a.first.as_str()).copied() };
        compare(a, b.unwrap_or(&nothing))?;
    }
    let known: HashSet<&str> = if in_place { HashSet::new() } else { old.firsts.iter().map(|f| f.first.as_str()).collect() };
    let skipped = if in_place { old.firsts.len() } else { 0 };
    for b in new.firsts.iter().skip(skipped).filter(|f| !known.contains(f.first.as_str())) {
        compare(&nothing, b)?;
    }
    Some(())
}

/// Whether everything outside the glyphs and the kerning that a preview font is made from is the same.
pub(crate) fn same_settings(a: &Font, b: &Font) -> bool {
    a.units_per_em == b.units_per_em
        && a.family_name == b.family_name
        && a.source == b.source
        && a.axes == b.axes
        && a.metrics == b.metrics
        && a.stems == b.stems
        && a.numbers == b.numbers
        && same(&a.masters, &b.masters)
        && same(&a.instances, &b.instances)
        && same(&a.info, &b.info)
        && same(&a.features, &b.features)
        && same(&a.groups, &b.groups)
        && same(&a.files, &b.files)
        && same(&a.extra, &b.extra)
}

fn same_glyphs(a: &Font, b: &Font) -> bool {
    let (a, b) = (a.glyphs.as_arcs(), b.glyphs.as_arcs());
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| Arc::ptr_eq(a, b) || a == b)
}

/// Whether two states of a glyph give it the same place in every table but for its advance and its anchors' places.
pub(crate) fn same_structure(a: &Glyph, b: &Glyph) -> bool {
    let info = |g: &Glyph| {
        let i = &g.info;
        [&i.production, &i.category, &i.sub_category, &i.script, &i.case, &i.direction, &i.opentype_category].map(Clone::clone)
    };
    a.name == b.name
        && a.unicodes == b.unicodes
        && a.export == b.export
        && a.kern_groups == b.kern_groups
        && a.extra == b.extra
        && info(a) == info(b)
        && a.layers.len() == b.layers.len()
        && a.layers.iter().zip(&b.layers).all(|(a, b)| same_layer(a, b))
}

fn same_layer(a: &Layer, b: &Layer) -> bool {
    let (old, new) = (components(a), components(b));
    a.id == b.id
        && a.master == b.master
        && a.info.attrs == b.info.attrs
        && a.anchors.len() == b.anchors.len()
        && a.anchors.iter().zip(&b.anchors).all(|(a, b)| a.name == b.name)
        && old.len() == new.len()
        && old.iter().zip(&new).all(|(a, b)| a.glyph == b.glyph && a.info == b.info && turned(a) == turned(b))
}

fn components(l: &Layer) -> Vec<&Component> {
    l.shapes.iter().filter_map(|s| if let Shape::Component(c) = s { Some(c) } else { None }).collect()
}

/// Whether the glyph has the same anchors and components in every master, so that each of them attaches it alike.
fn alike_in_masters(g: &Glyph) -> bool {
    let of = |l: &Layer| {
        let mut anchors: Vec<String> = l.anchors.iter().map(|a| a.name.clone()).collect();
        anchors.sort_unstable();
        (anchors, components(l).into_iter().map(|c| c.glyph.clone()).collect::<Vec<_>>())
    };
    let mut layers = g.layers.iter().filter(|l| l.is_master_layer()).map(of);
    let first = layers.next();
    layers.all(|l| Some(l) == first)
}

/// How a component's transform turns what it moves: a flip passes other anchors on.
fn turned(c: &Component) -> [i8; 4] {
    let [a, b, c, d, _, _] = c.affine().as_coeffs();
    [a, b, c, d].map(|v| {
        if v.abs() < 1e-9 {
            0
        } else if v > 0.0 {
            1
        } else {
            -1
        }
    })
}

/// Parameters of a master or an instance that say nothing about glyphs, features, kerning or marks: vertical metrics,
/// line positions, names and hinting values.
fn plain(params: &Params) -> bool {
    const QUIET: &[&str] = &[
        "typo",
        "hhea",
        "vhea",
        "win",
        "underline",
        "strikeout",
        "subscript",
        "superscript",
        "panose",
        "vendor",
        "blue",
        "family",
        "stylename",
        "weightclass",
        "widthclass",
    ];
    params.0.iter().filter(|p| !p.disabled).all(|p| {
        let name = p.name.to_lowercase();
        QUIET.iter().any(|q| name.starts_with(q))
    })
}

/// Whether a build at any place of `font` has the glyphs, classes and features of a build at any other, so that the
/// first master's is worth building for all of them but those where a rule of a designspace swaps glyphs.
pub fn one_base(font: &Font, included: Option<&Included>) -> bool {
    let Some(included) = included else { return false };
    let places = code_has(font, included, &["(", "condition", "variation"]);
    let own = |m: &glyphcraft_model::Master| {
        !plain(&m.params)
            || m.user_data.get(FEATURE_WRITERS_KEY).is_some()
            || m.user_data.get(crate::components_opt::FILTERS_KEY).is_some()
            || !matches!(master_code(font, m), MasterCode::Shared)
            || font.gives_only_glyphs(m)
    };
    if places || font.masters.iter().any(own) || font.glyphs.iter().any(|g| g.layers.iter().any(|l| !l.info.attrs.axis_rules.is_empty())) {
        return false;
    }
    if !is_ufo_family(font.source.format) {
        return true;
    }
    let Ok(data) = GlyphData::new() else { return false };
    let classes = |id: &str| ufo_classes::stated(font, id, &ufo_classes::rule_classes(font, id, &data));
    let mut masters = font.masters.iter();
    let first = masters.next().map(|m| classes(&m.id));
    masters.all(|m| Some(classes(&m.id)) == first)
}

/// Where the record of a table stands in a font file, and where the table starts and its length.
fn find_table(bytes: &[u8], tag: [u8; 4]) -> Option<(usize, usize, usize)> {
    let count = usize::from(u16::from_be_bytes(bytes.get(4..6)?.try_into().ok()?));
    let long = |at: usize| usize::try_from(u32::from_be_bytes(bytes.get(at..at.checked_add(4)?)?.try_into().ok()?)).ok();
    (0..count)
        .map(|i| 12 + 16 * i)
        .find(|at| bytes.get(*at..at.saturating_add(4)) == Some(tag.as_slice()))
        .and_then(|at| Some((at, long(at.checked_add(8)?)?, long(at.checked_add(12)?)?)))
}

/// Puts `table` behind the font in `bytes` in place of the table it has under `tag`. The checksums stay the old
/// table's: a shaper does not read them, and the font is not written to a file.
fn put_table(bytes: &mut Vec<u8>, tag: [u8; 4], table: &[u8]) -> Option<()> {
    let (record, _, _) = find_table(bytes, tag)?;
    bytes.resize(bytes.len().next_multiple_of(4), 0);
    let (at, length) = (u32::try_from(bytes.len()).ok()?, u32::try_from(table.len()).ok()?);
    bytes.extend_from_slice(table);
    bytes.get_mut(record.checked_add(8)?..record.checked_add(12)?)?.copy_from_slice(&at.to_be_bytes());
    bytes.get_mut(record.checked_add(12)?..record.checked_add(16)?)?.copy_from_slice(&length.to_be_bytes());
    Some(())
}

#[cfg(test)]
#[path = "live_tests.rs"]
mod tests;
