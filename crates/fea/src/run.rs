//! One compile: the request's checks, then fea-rs on a thread with a large stack, then the
//! tables written to bytes.

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex, OnceLock};

use fea_rs::compile::Compilation;
use fea_rs::parse::{SourceLoadError, SourceResolver};
use fea_rs::typed::{self, AstNode};
use fea_rs::{DiagnosticSet, GlyphMap, Kind, Node, NodeOrToken, Opts, ParseTree};
use write_fonts_052::tables::gdef::{Gdef, GlyphClassDef};
use write_fonts_052::tables::gpos::Gpos;
use write_fonts_052::tables::gsub::Gsub;
use write_fonts_052::tables::layout::{ClassDef, FeatureList, ScriptList};
use write_fonts_052::types::F2Dot14;

use crate::debug::{LookupOrigin, Positions};
use crate::dialect::Dialect;
use crate::feature_variations::{settle_gpos, settle_gsub};
use crate::lift::{Lifted, Scope};
use crate::provider::{self, Provider};
use crate::resolve::{self, Loaded, MapResolver};
use crate::var_values::Resolved;
use crate::variations::Info;
use crate::{
    CompileRequest, Compiled, Diagnostic, FeaVariations, FeatureSummary, FirstPass, GeneratedLookups, GlyphClass, GlyphOrder, HeadValues,
    LayoutTable, Limits, MetricsValues, Os2Values, STACK_SIZE, Severity,
};

/// A request read up to where its generated lookups count: all that its first pass and its compile share.
pub(crate) struct Ready<'a> {
    req: CompileRequest<'a>,
    root: String,
    /// The files as written.
    sources: Loaded,
    /// The files without the statements [`crate::lift`] takes out, as fea-rs reads them, are in here.
    lifted: Lifted,
    /// What the tables fea-rs builds need after that.
    dialect: Dialect,
    /// [`CompileRequest::overlaid`] in the font's coordinates.
    overlaid: Vec<crate::overlap::Block>,
    /// The font's glyphs with those it is made without, where the code is compiled with both.
    all: Option<GlyphOrder>,
    /// The axes of the design a static font is made from, for the code's condition sets.
    design: Option<&'a dyn FeaVariations>,
    /// For a static font: its location as a normalised coordinate per axis.
    fixed: Option<Vec<F2Dot14>>,
    /// Why the axes of a static font cannot be used.
    unusable: Option<Diagnostic>,
    /// The code parsed and found valid, by the first run that got there.
    parsed: OnceLock<Parsed>,
    /// `GSUB` as fea-rs built it in the first pass, for a compile that can take it.
    gsub: Mutex<Option<Option<Gsub>>>,
    /// A compile follows the first pass, which then looks for advice beside its own work.
    both: bool,
    /// The warnings of [`crate::advice`] and [`crate::conflicts`], placed in the parsed tree's files.
    advised: OnceLock<Vec<Diagnostic>>,
}

struct Parsed {
    glyph_map: GlyphMap,
    tree: ParseTree,
    messages: Vec<Diagnostic>,
}

/// One run over what is [`Ready`].
struct Job<'a> {
    ready: &'a Ready<'a>,
    root: &'a str,
    files: &'a Loaded,
    sources: &'a Loaded,
    /// [`resolve::missing`] of the request's files.
    missing: &'static str,
    lifted: &'a Lifted,
    dialect: &'a Dialect,
    overlaid: &'a [crate::overlap::Block],
    /// The variable values of the code's table blocks.
    resolved: Resolved,
    /// The glyphs the code is compiled with: the font's, then those it is made without.
    order: &'a GlyphOrder,
    /// How many of them the font has.
    kept: usize,
    generated: Option<&'a GeneratedLookups>,
    variations: Option<&'a dyn FeaVariations>,
    design: Option<&'a dyn FeaVariations>,
    fixed: Option<&'a [F2Dot14]>,
    first_name_id: u16,
    gpos: bool,
    lookup_per_rule_type: bool,
    debug_lookups: bool,
    limits: Limits,
    mode: Mode,
}

/// How far a run goes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    /// Parse and validate ([`crate::validate`]).
    Validate,
    /// Parse, validate and compile `GSUB` alone, without generated lookups ([`crate::first_pass`]).
    FirstPass,
    /// Everything ([`crate::compile`]).
    Build,
    /// Parse alone ([`crate::unreadable`]).
    Parse,
    /// Parse, then look for rules that can never match ([`crate::unreachable_rules`]).
    Unreachable,
}

/// What a run gives back.
pub(crate) enum Output {
    Compiled(Box<Compiled>),
    FirstPass(Box<FirstPass>),
}

/// One run of `mode` on the request.
pub(crate) fn run(req: &CompileRequest, mode: Mode) -> Result<Output, Vec<Diagnostic>> {
    let build = mode == Mode::Build;
    check_request(req)?;
    if build {
        check_generated(req, req.generated)?;
    }
    Ready::new(req, build)?.run(mode, req.generated)
}

fn check_request(req: &CompileRequest) -> Result<(), Vec<Diagnostic>> {
    let refuse = |m: String| Err(vec![Diagnostic::request(Severity::Error, m)]);
    if req.glyph_order.is_empty() {
        return refuse("the font has no glyphs".into());
    }
    if req.files.total_bytes() > req.limits.text_bytes {
        return refuse(format!("the feature code is larger than {} bytes", req.limits.text_bytes));
    }
    Ok(())
}

fn check_generated(req: &CompileRequest, generated: Option<&GeneratedLookups>) -> Result<(), Vec<Diagnostic>> {
    let Some(generated) = generated else { return Ok(()) };
    provider::check(generated, req.glyph_order.len(), req.limits.rules, req.limits.ligature_components).map_err(|d| vec![d])
}

impl<'a> Ready<'a> {
    /// The request without its generated lookups, for a first pass and a compile of the same code.
    pub(crate) fn for_both(req: &CompileRequest<'a>) -> Result<Self, Vec<Diagnostic>> {
        check_request(req)?;
        Ok(Self { both: true, ..Self::new(&CompileRequest { generated: None, ..*req }, true)? })
    }

    /// The compile with `generated`, of a request made ready with [`Self::for_both`].
    pub(crate) fn compile(&self, generated: Option<&GeneratedLookups>) -> Result<Output, Vec<Diagnostic>> {
        // Generated feature variations are part of what is made ready, and so is a font variable by its generated values alone.
        let apart = |g: &GeneratedLookups| !g.feature_variations.is_empty() || (self.req.variations.is_none() && !g.axes.is_empty());
        if generated.is_some_and(apart) {
            return run(&CompileRequest { generated, ..self.req }, Mode::Build);
        }
        check_generated(&self.req, generated)?;
        self.run(Mode::Build, generated)
    }

    /// `listed`: the rules that need a glyph the font is made without are listed, for a compile.
    fn new(req: &CompileRequest<'a>, listed: bool) -> Result<Self, Vec<Diagnostic>> {
        let limits = req.limits;
        let (root, files) = resolve::load(req.files, &limits)?;
        // With every glyph of its source the code compiles as it does for the full font; the tables lose the
        // others before they are written. Without room for them the code loses their rules here (`left_out.rs`).
        let all = req.glyph_order.with_all();
        let order = all.as_ref().unwrap_or(req.glyph_order);
        let font = all.is_some().then_some(req.glyph_order).filter(|_| listed);
        // A static font whose axes cannot be used compiles as one without axes: only code with
        // variable syntax needs them, and its errors then name the reason.
        let is_static = req.variations.is_none() && req.generated.is_none_or(|g| g.axes.is_empty());
        let (info, unusable) = match (req.variations, req.instance) {
            (Some(variations), _) => (Info::new(Some(variations), &[]).map_err(|d| vec![d])?, None),
            (None, Some(instance)) if is_static => match Info::new(Some(instance.variations), &[]) {
                Ok(info) => (info, None),
                Err(why) => (None, Some(why)),
            },
            _ => (None, None),
        };
        let instance = req.instance.filter(|_| is_static && info.is_some());
        let at = info.as_ref().zip(instance).map(|(info, instance)| info.normalize_design(instance.design));
        let fixed = is_static.then(|| info.as_ref().zip(at.as_ref()).map(|(info, at)| info.coordinates(at)).unwrap_or_default());
        let scope = Scope {
            info: info.as_ref(),
            overlaid: req.overlaid,
            at: at.as_ref(),
            revision: req.revision,
            lookup_per_rule_type: req.lookup_per_rule_type,
            font,
            missing: resolve::missing(req.files),
        };
        let mut lifted = crate::lift::lift(&root, &files, order, &limits, scope)?;
        let varied = req.generated.into_iter().flat_map(|g| g.feature_variations.iter().map(|v| v.tag));
        let (settled, dialect) = crate::dialect::settle(&root, &lifted.files, order, &limits, varied)
            .map_err(|found| found.into_iter().map(|d| lifted.place(d)).collect::<Vec<_>>())?;
        lifted.settle(settled, &limits)?;
        if order.has_aliases() {
            let rewritten = on_big_stack(|| Ok(crate::alias::rewrites(&root, &lifted.files, order, &limits)))?;
            lifted.replace_names(rewritten, &limits)?;
        }
        resolve::recheck(&root, &lifted.files, &limits).map_err(|found| found.into_iter().map(|d| lifted.place(d)).collect::<Vec<_>>())?;
        let overlaid = info.iter().flat_map(|info| req.overlaid.iter().map(move |block| info.block(block))).collect();
        Ok(Self {
            req: *req,
            root,
            sources: files,
            lifted,
            dialect,
            overlaid,
            design: instance.map(|i| i.variations),
            all,
            fixed,
            unusable,
            parsed: OnceLock::new(),
            gsub: Mutex::new(None),
            both: false,
            advised: OnceLock::new(),
        })
    }

    pub(crate) fn run(&self, mode: Mode, generated: Option<&GeneratedLookups>) -> Result<Output, Vec<Diagnostic>> {
        let Self { req, lifted, .. } = self;
        let (build, limits) = (mode == Mode::Build, req.limits);
        // The first pass compiles `GSUB` alone; validating code of a font without axes leaves the
        // refusal of its variable values to the compile.
        let unresolved = matches!(mode, Mode::FirstPass | Mode::Unreachable | Mode::Parse)
            || (mode == Mode::Validate && req.variations.is_none() && req.instance.is_none());
        let (resolved, value_warnings) = if unresolved {
            (Resolved::default(), Vec::new())
        } else {
            crate::var_values::resolve(lifted, req.variations, req.instance.as_ref(), limits.diagnostics.max(1))?
        };
        let job = Job {
            ready: self,
            root: &self.root,
            files: &lifted.files,
            sources: &self.sources,
            missing: resolve::missing(req.files),
            lifted,
            dialect: &self.dialect,
            overlaid: &self.overlaid,
            resolved,
            order: self.all.as_ref().unwrap_or(req.glyph_order),
            kept: req.glyph_order.len(),
            generated,
            variations: req.variations,
            design: self.design,
            fixed: self.fixed.as_deref(),
            first_name_id: req.first_name_id,
            gpos: req.gpos,
            lookup_per_rule_type: req.lookup_per_rule_type,
            debug_lookups: req.debug_lookups,
            limits,
            mode,
        };
        let result = on_big_stack(|| job.run());
        let advice = self.advised.get().filter(|_| mode != Mode::FirstPass).cloned().unwrap_or_default();
        let max = limits.diagnostics.max(1);
        let placed = |found: Vec<Diagnostic>| -> Vec<Diagnostic> {
            // Last, so that the limit drops advice before it drops an error. A file included twice
            // is read twice and says everything once.
            let mut advised: Vec<Diagnostic> = Vec::new();
            for d in advice.into_iter().map(|d| lifted.place(d)) {
                if !advised.contains(&d) {
                    advised.push(d);
                }
            }
            let mut found: Vec<Diagnostic> = found.into_iter().map(|d| lifted.place(d)).collect();
            found.append(&mut advised);
            if matches!(mode, Mode::Validate | Mode::Build) {
                found.extend(lifted.warnings.iter().chain(&value_warnings).cloned());
            }
            if build {
                found.extend(lifted.anonymous_warnings.iter().cloned());
            }
            found.truncate(max);
            found
        };
        match result {
            Ok(Output::Compiled(mut compiled)) => {
                compiled.warnings = placed(std::mem::take(&mut compiled.warnings));
                Ok(Output::Compiled(compiled))
            }
            Ok(Output::FirstPass(mut first)) => {
                first.warnings = placed(std::mem::take(&mut first.warnings));
                Ok(Output::FirstPass(first))
            }
            Err(mut found) => {
                found.extend(self.unusable.clone().filter(|_| found.iter().any(|d| d.message.contains("variable font"))));
                Err(placed(found))
            }
        }
    }
}

/// Runs `work` on a thread with a [`STACK_SIZE`] stack and turns a panic into a diagnostic.
/// On wasm there are no threads and a panic aborts; the checks are all there is.
pub(crate) fn on_big_stack<T: Send>(work: impl FnOnce() -> Result<T, Vec<Diagnostic>> + Send) -> Result<T, Vec<Diagnostic>> {
    if cfg!(target_arch = "wasm32") {
        return work();
    }
    std::thread::scope(|scope| {
        let handle = std::thread::Builder::new()
            .name("fea-rs".into())
            .stack_size(STACK_SIZE)
            .spawn_scoped(scope, work)
            .map_err(|e| vec![Diagnostic::request(Severity::Error, format!("the feature compiler could not start: {e}"))])?;
        handle.join().unwrap_or_else(|payload| {
            let what =
                payload.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| payload.downcast_ref::<String>().cloned()).unwrap_or_default();
            Err(vec![Diagnostic::request(Severity::Error, format!("the feature compiler failed on this code ({what}); please report it"))])
        })
    })
}

/// Both results, `other` worked out on a thread of its own with a [`STACK_SIZE`] stack where there are threads. A panic
/// in it goes on here.
pub fn beside<A, B: Send>(here: impl FnOnce() -> A, other: impl Fn() -> B + Sync) -> (A, B) {
    if cfg!(target_arch = "wasm32") {
        return (here(), other());
    }
    std::thread::scope(|scope| {
        let thread = std::thread::Builder::new().name("fea-beside".into()).stack_size(STACK_SIZE).spawn_scoped(scope, &other);
        let first = here();
        let second = match thread.map(|thread| thread.join()) {
            Ok(Ok(second)) => second,
            Ok(Err(panic)) => std::panic::resume_unwind(panic),
            Err(_) => other(),
        };
        (first, second)
    })
}

impl Job<'_> {
    fn run(&self) -> Result<Output, Vec<Diagnostic>> {
        let max = self.limits.diagnostics.max(1);
        let generated_axes = self.generated.map_or(&[][..], |g| g.axes.as_slice());
        let axes = || {
            let info = Info::new(self.variations.or(self.design), generated_axes).map_err(|d| vec![d])?;
            if let Some(info) = &info
                && !generated_axes.is_empty()
                && info.tags() != generated_axes
            {
                return Err(vec![Diagnostic::request(Severity::Error, "the generated values' axes are not the font's axes")]);
            }
            Ok(info)
        };
        let (parsed, info) = match self.ready.parsed.get() {
            Some(parsed) => (parsed, axes()?),
            None => {
                let glyph_map = GlyphMap::new(self.order.names().iter().map(String::as_str))
                    .map_err(|e| vec![Diagnostic::request(Severity::Error, format!("the glyph order cannot be used: {e}"))])?;
                let (tree, mut messages) = self.parse(self.files, &glyph_map, max)?;
                if self.mode == Mode::Parse {
                    return Ok(Output::Compiled(Box::default()));
                }
                if self.mode == Mode::Unreachable {
                    let warnings = self.advise(&self.places(&tree), crate::advice::unreachable(tree.root(), max));
                    return Ok(Output::Compiled(Box::new(Compiled { warnings, ..Compiled::default() })));
                }
                let info = axes()?;
                let validated = fea_rs::compile::validate(&tree, &glyph_map, info.as_ref());
                messages.extend(convert(&tree, &validated, max));
                messages.truncate(max);
                if validated.has_errors() {
                    // Code with errors (or checked without its font) is advised too.
                    if self.mode != Mode::FirstPass {
                        let _ = self.ready.advised.set(self.advise(&self.places(&tree), crate::advice::warnings(tree.root(), max)));
                    }
                    return Err(messages);
                }
                (self.ready.parsed.get_or_init(|| Parsed { glyph_map, tree, messages }), info)
            }
        };
        if self.ready.advised.get().is_some() || (self.mode == Mode::FirstPass && !self.ready.both) {
            return self.go_on(parsed, info.as_ref(), max);
        }
        let advise = || {
            let (tree, remap) = (&parsed.tree, self.places(&parsed.tree));
            let mut found = self.advise(&remap, crate::advice::warnings(tree.root(), max));
            found.extend(self.advise(&remap, crate::conflicts::find(tree.root(), self.order)));
            found
        };
        let (result, advised) = beside(|| self.go_on(parsed, info.as_ref(), max), advise);
        let _ = self.ready.advised.set(advised);
        result
    }

    /// The run from the parsed and valid code on.
    fn go_on(&self, parsed: &Parsed, info: Option<&Info>, max: usize) -> Result<Output, Vec<Diagnostic>> {
        let Parsed { glyph_map, tree, messages } = parsed;
        let mut messages = messages.clone();
        // Places in the files, worked out on first use.
        let remap = self.places(tree);
        let source = |file: &str, pos: usize| self.lifted.source(file, pos);
        // Checked and validated as written, so messages name the files; then compiled from one
        // file with the lookup breaks, its messages put back where they came from.
        if self.lookup_per_rule_type && self.mode != Mode::Validate {
            let why = match crate::split::split(tree.root()) {
                Ok(None) => None,
                Ok(Some(split)) => match self.reparse(&split.text, glyph_map, info, max) {
                    Ok(rewritten) => {
                        let remap = Remap::new(tree, self.root, self.files, split.inserts, self.limits.text_bytes);
                        let positions = Positions { rewritten: Some(&split.text), locate: &|pos: usize| remap.place(pos), source: &source };
                        let convert = |set: &DiagnosticSet| remap.convert(set, max);
                        return self.finish(&rewritten, glyph_map, info, max, messages, &convert, &positions);
                    }
                    Err(why) => Some(why),
                },
                Err(why) => Some(why),
            };
            if let Some(why) = why {
                messages.push(Diagnostic::request(Severity::Warning, format!("rules of different types may share a lookup: {why}")));
                messages.truncate(max);
            }
        }
        let positions = Positions { rewritten: None, locate: &|pos: usize| remap.place(pos), source: &source };
        self.finish(tree, glyph_map, info, max, messages, &|set: &DiagnosticSet| convert(tree, set, max), &positions)
    }

    fn places<'t>(&'t self, tree: &'t ParseTree) -> Remap<'t> {
        Remap::new(tree, self.root, self.files, Vec::new(), self.limits.text_bytes)
    }

    /// What [`crate::advice`] or [`crate::conflicts`] found in the tree of `remap`, at its places in the files.
    fn advise(&self, remap: &Remap, found: Vec<crate::advice::Found>) -> Vec<Diagnostic> {
        found
            .into_iter()
            .map(|(range, message)| match remap.place(range.start) {
                Some((file, start)) => Diagnostic::at(file, start..start.saturating_add(range.len()), Severity::Warning, message),
                None => Diagnostic::request(Severity::Warning, message),
            })
            .collect()
    }

    /// `files` parsed from the root file and checked against the limits.
    fn parse(&self, files: &Loaded, glyph_map: &GlyphMap, max: usize) -> Result<(ParseTree, Vec<Diagnostic>), Vec<Diagnostic>> {
        let root_dir = self.root.rsplit_once('/').map_or("", |(d, _)| d).to_string();
        let resolver = MapResolver { files: files.clone(), root_dir, missing: self.missing };
        let (tree, parsed) = fea_rs::parse::parse_root(PathBuf::from(self.root), Some(glyph_map), Box::new(resolver))
            .map_err(|e| vec![Diagnostic::at(self.root, 0..0, Severity::Error, e.to_string())])?;
        let messages = convert(&tree, &parsed, max);
        if parsed.has_errors() {
            return Err(messages);
        }
        let refusals = crate::check::tree(tree.root(), self.order.len(), &self.limits, files);
        if !refusals.is_empty() {
            return Err(refusals);
        }
        Ok((tree, messages))
    }

    /// The code [`crate::split`] wrote out, parsed, checked and validated; why it cannot be
    /// used when it cannot.
    fn reparse(&self, text: &str, glyph_map: &GlyphMap, info: Option<&Info>, max: usize) -> Result<ParseTree, String> {
        if text.len() > self.limits.text_bytes {
            return Err(format!("with the lookup breaks the code is larger than {} bytes", self.limits.text_bytes));
        }
        let first = |d: Vec<Diagnostic>| d.into_iter().next().map_or_else(String::new, |d| d.message);
        let files = Arc::new(BTreeMap::from([(self.root.to_string(), Arc::<str>::from(text))]));
        let (tree, _) = self.parse(&files, glyph_map, max).map_err(first)?;
        let validated = fea_rs::compile::validate(&tree, glyph_map, info);
        if validated.has_errors() {
            return Err(first(convert(&tree, &validated, 1)));
        }
        Ok(tree)
    }

    /// The run from validated code on: `GSUB` alone for the first pass, every table for a build.
    /// `convert` turns fea-rs's messages about `tree` into ours; `positions` places its lookups.
    #[allow(clippy::too_many_arguments)]
    fn finish(
        &self,
        tree: &ParseTree,
        glyph_map: &GlyphMap,
        info: Option<&Info>,
        max: usize,
        mut messages: Vec<Diagnostic>,
        convert: &dyn Fn(&DiagnosticSet) -> Vec<Diagnostic>,
        positions: &Positions<'_>,
    ) -> Result<Output, Vec<Diagnostic>> {
        match self.mode {
            Mode::Validate | Mode::Parse | Mode::Unreachable => {
                return Ok(Output::Compiled(Box::new(Compiled { warnings: messages, ..Compiled::default() })));
            }
            Mode::FirstPass => {
                return first_pass(tree, glyph_map, info, max, messages, convert, self).map(|f| Output::FirstPass(Box::new(f)));
            }
            Mode::Build => {}
        }
        // The first pass built it from the same code; nothing generated goes into it here. It is not kept where fea-rs
        // records the lookups: without the rules of `GSUB` it has no places for them, and gives the name of a block of
        // them to the next lookup of `GPOS`.
        let built = self.ready.gsub.lock().ok().and_then(|mut kept| kept.take());
        let opts = Opts::new().compile_gsub(built.is_none()).compile_gpos(self.gpos).max_error_messages(max).compile_debg(self.records());
        let provider = self.generated.map(|generated| {
            let claim_kerning = !self.unlisted(tree).is_empty();
            Provider { generated, under: &self.dialect.generated, claim_kerning }
        });
        // One variation store for the code's variable values and the generated deltas.
        match fea_rs::compile::compile::<Info, Provider>(tree, glyph_map, info, provider.as_ref(), opts) {
            Ok((mut compilation, warnings)) => {
                messages.extend(convert(&warnings));
                messages.truncate(max);
                if let Some(gsub) = built {
                    compilation.gsub = gsub;
                }
                self.output(tree, compilation, messages, positions).map(|c| Output::Compiled(Box::new(c)))
            }
            Err(errors) => {
                messages.extend(convert(&errors));
                messages.truncate(max);
                Err(messages)
            }
        }
    }

    /// Whether fea-rs records where each lookup comes from: for [`CompileRequest::debug_lookups`] and for `useExtension`.
    fn records(&self) -> bool {
        self.debug_lookups || self.dialect.extends()
    }

    /// The kerned scripts that the code's language systems leave out.
    fn unlisted(&self, tree: &ParseTree) -> BTreeSet<crate::Tag> {
        let Some(generated) = self.generated else { return BTreeSet::new() };
        crate::kerned_scripts::unlisted(generated, &language_systems(tree, self.dialect))
    }

    fn output(
        &self,
        tree: &ParseTree,
        mut c: Compilation,
        mut warnings: Vec<Diagnostic>,
        positions: &Positions<'_>,
    ) -> Result<Compiled, Vec<Diagnostic>> {
        if c.name.is_some() {
            c.remap_name_ids(self.first_name_id);
        }
        let gdef_from_code = c.gdef_classes.is_some();
        if let Some(generated) = self.generated.filter(|g| !gdef_from_code && !g.glyph_classes.is_empty()) {
            let class_def: ClassDef = generated.glyph_classes.iter().map(|(g, c)| (*g, gdef_class(*c) as u16)).collect();
            c.gdef.get_or_insert_with(Default::default).glyph_class_def.set(class_def);
        }
        if !self.gpos {
            c.gpos = None;
        }
        if let (Some(gpos), Some(generated)) = (c.gpos.as_mut(), self.generated.filter(|g| crate::contexts::has_claim(g))) {
            crate::contexts::finish(gpos, generated).map_err(|why| not_written("GPOS", why))?;
        }
        if let (Some(gpos), true) = (c.gpos.as_mut(), self.generated.is_some_and(crate::provider::has_claim)) {
            crate::provider::drop_claim(gpos);
        }
        if self.variations.is_some_and(|v| v.part().is_some()) {
            if let Some(gsub) = c.gsub.as_mut()
                && gsub.feature_variations.as_mut().is_some_and(crate::part::drop_never)
            {
                gsub.feature_variations = Default::default();
            }
            if let Some(gpos) = c.gpos.as_mut()
                && gpos.feature_variations.as_mut().is_some_and(crate::part::drop_never)
            {
                gpos.feature_variations = Default::default();
            }
        }
        let kerned = c.gpos.as_mut().map(crate::kerned_scripts::take_claim).unwrap_or_default();
        let varied = self.generated.filter(|g| !g.feature_variations.is_empty());
        let joined = !self.dialect.generated.is_empty();
        // While the features of the generated records can still be told from the code's.
        if let (Some(generated), Some(gsub), true) = (varied, c.gsub.as_mut(), joined) {
            crate::provider::join_feature_variations(gsub, self.dialect, self.overlaid, generated).map_err(|why| not_written("GSUB", why))?;
        } else if let Some(gsub) = c.gsub.as_mut()
            && let Some(fv) = gsub.feature_variations.as_mut()
        {
            let records = &mut fv.feature_variation_records;
            crate::provider::overlay_code(records, &gsub.feature_list, self.dialect, self.overlaid).map_err(|why| not_written("GSUB", why))?;
        }
        if let Some(gpos) = c.gpos.as_mut()
            && let Some(fv) = gpos.feature_variations.as_mut()
        {
            let records = &mut fv.feature_variation_records;
            crate::provider::overlay_code(records, &gpos.feature_list, self.dialect, self.overlaid).map_err(|why| not_written("GPOS", why))?;
        }
        // Before the conditions go: a language system without lookups at the location stays one.
        self.dialect.finish_gsub(&mut c.gsub, self.fixed.is_none(), self.overlaid).map_err(|why| not_written("GSUB", why))?;
        self.dialect.finish_gpos(&mut c.gpos, self.fixed.is_none(), self.overlaid).map_err(|why| not_written("GPOS", why))?;
        if let Some(at) = self.fixed {
            settle_gsub(&mut c.gsub, at);
            settle_gpos(&mut c.gpos, at);
        }
        if let Some(gpos) = c.gpos.as_mut()
            && let Err(why) = crate::kerned_scripts::complete(gpos, &kerned, &self.unlisted(tree))
        {
            let message = format!("text of the kerned scripts without a languagesystem statement may lose its marks: {why}");
            warnings.push(Diagnostic::request(Severity::Warning, message));
        }
        let mut lookup_debug =
            if self.debug_lookups { Some(crate::debug::build(tree, &c, self.files, self.sources, positions).map_err(|d| vec![d])?) } else { None };
        for origin in lookup_debug.iter_mut().flat_map(|d| d.gsub.iter_mut().chain(&mut d.gpos)) {
            if origin.name.as_deref().is_some_and(|name| self.dialect.is_apart(name)) {
                *origin = LookupOrigin::default();
            } else if let Some(name) = origin.name.as_mut() {
                *name = self.dialect.lookup_name(name).to_string();
            }
        }
        let recorded = self.dialect.recorded(&c, self.files).ok_or_else(|| vec![crate::debug::unreadable()])?;
        self.dialect.extend(&mut c, &recorded);
        if let (Some(generated), Some(gsub), false) = (varied, c.gsub.as_mut(), joined) {
            crate::provider::order_feature_variations(gsub, generated);
        }
        let mut errors = Vec::new();
        if let Some(gdef) = c.gdef.as_mut() {
            self.lifted.apply_carets(gdef);
            if let Err(why) = crate::var_values::apply_carets(gdef, &self.resolved) {
                errors.push(Diagnostic::request(Severity::Error, format!("the variable ligature carets could not be written: {why}")));
            }
        }
        if let Some(base) = c.base.as_mut() {
            warnings.extend(crate::base::min_max(tree.root(), base));
            if let Err(why) = crate::var_values::apply_base(base, &self.resolved) {
                errors.push(Diagnostic::request(Severity::Error, format!("the variable BASE values could not be written: {why}")));
            }
        }
        // Nothing behind this adds a glyph id to them.
        self.cut(&mut c.gsub, &mut c.gpos, &mut c.gdef)?;
        for (origins, features) in lookup_debug.iter_mut().flat_map(|debug| {
            [(&mut debug.gsub, c.gsub.as_ref().map(|t| &*t.feature_list)), (&mut debug.gpos, c.gpos.as_ref().map(|t| &*t.feature_list))]
        }) {
            let left: BTreeSet<crate::Tag> = features.into_iter().flat_map(|list| &list.feature_records).map(|f| f.feature_tag).collect();
            for origin in origins {
                origin.feature = origin.feature.filter(|(_, _, tag)| left.contains(tag));
            }
        }
        let mut dump = |name: &str, bytes: Option<Result<Vec<u8>, write_fonts_052::error::Error>>| match bytes {
            Some(Ok(b)) => Some(b),
            Some(Err(e)) => {
                errors.push(Diagnostic::request(Severity::Error, format!("the {name} table could not be written: {e}")));
                None
            }
            None => None,
        };
        let (gsub, gpos) = beside(|| c.gsub.as_mut().map(crate::overflow::dump_gsub), || c.gpos.as_ref().map(write_fonts_052::dump_table));
        let gsub = dump("GSUB", gsub);
        let gpos = dump("GPOS", gpos);
        let gdef = dump("GDEF", c.gdef.as_ref().map(write_fonts_052::dump_table));
        let base = dump("BASE", c.base.as_ref().map(write_fonts_052::dump_table));
        let name = dump("name", c.name.as_ref().map(write_fonts_052::dump_table));
        let stat = dump("STAT", c.stat.as_ref().map(write_fonts_052::dump_table));
        if !errors.is_empty() {
            return Err(errors);
        }
        let mut features = Vec::new();
        if let Some(t) = &c.gsub {
            summarize(&mut features, LayoutTable::Gsub, &t.script_list, &t.feature_list);
        }
        if let Some(t) = &c.gpos {
            summarize(&mut features, LayoutTable::Gpos, &t.script_list, &t.feature_list);
        }
        // fea-rs keeps the last block of each table only; the statements of all of them count.
        let hhea = table_metrics(tree.root(), Kind::HheaTableNode);
        let hhea = |keyword: &str| hhea.get(keyword).copied();
        let hhea = MetricsValues {
            caret_offset: hhea("CaretOffset"),
            ascender: hhea("Ascender"),
            descender: hhea("Descender"),
            line_gap: hhea("LineGap"),
            ..MetricsValues::default()
        };
        let vhea = table_metrics(tree.root(), Kind::VheaTableNode);
        let vhea = |keyword: &str| vhea.get(keyword).copied();
        let vhea = MetricsValues {
            ascender: vhea("VertTypoAscender"),
            descender: vhea("VertTypoDescender"),
            line_gap: vhea("VertTypoLineGap"),
            ..MetricsValues::default()
        };
        let os2 = c.os2_builder.as_ref().map_or_else(Os2Values::default, |o| Os2Values {
            weight_class: o.us_weight_class,
            width_class: o.us_width_class,
            fs_type: o.fs_type,
            family_class: o.s_family_class,
            panose: o.panose_10,
            unicode_range: o.unicode_range.as_ref().map(|_| unicode_range(o)),
            vendor_id: o.ach_vend_id,
            win_ascent: o.us_win_ascent,
            win_descent: o.us_win_descent,
            code_page_range: o.code_page_range.as_ref().map(|_| code_page_range(o)),
            x_height: o.sx_height,
            cap_height: o.s_cap_height,
            typo_ascender: o.s_typo_ascender,
            typo_descender: o.s_typo_descender,
            typo_line_gap: o.s_typo_line_gap,
            lower_optical_point_size: o.us_lower_optical_point_size,
            upper_optical_point_size: o.us_upper_optical_point_size,
            ..Os2Values::default()
        });
        let mut compiled = Compiled {
            gsub,
            gpos,
            gdef,
            base,
            name,
            stat,
            head: HeadValues { font_revision: c.head.as_ref().map(|h| h.font_revision.to_f64()) },
            hhea,
            vhea,
            os2,
            features,
            metric_variations: Vec::new(),
            vmtx: crate::VmtxValues::default(),
            gdef_from_code,
            lookup_debug,
            anonymous: Vec::new(),
            warnings,
            left_out: self.lifted.rules_left_out.clone(),
        };
        self.lifted.finish(&mut compiled, &self.resolved.values);
        for values in [&mut compiled.vmtx.origins, &mut compiled.vmtx.advances] {
            values.retain(|glyph, _| self.has(*glyph));
        }
        Ok(compiled)
    }

    /// Whether the font has `glyph`, else it is one the code alone knows.
    fn has(&self, glyph: crate::GlyphId16) -> bool {
        usize::from(glyph.to_u16()) < self.kept
    }

    /// Takes the glyphs the font is made without out of the tables.
    fn cut(&self, gsub: &mut Option<Gsub>, gpos: &mut Option<Gpos>, gdef: &mut Option<Gdef>) -> Result<(), Vec<Diagnostic>> {
        if self.kept >= self.order.len() {
            return Ok(());
        }
        crate::cut::cut(self.kept, gsub, gpos, gdef)
            .map_err(|why| vec![Diagnostic::request(Severity::Error, format!("the glyphs that aren't exported could not be left out: {why}"))])
    }
}

/// The language systems the code lists, each once in code order.
fn language_systems(tree: &ParseTree, dialect: &Dialect) -> Vec<(crate::Tag, crate::Tag)> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for system in tree.typed_root().statements().filter_map(typed::LanguageSystem::cast) {
        let system = (system.script().to_raw(), system.language().to_raw());
        if !dialect.is_stand_in(system.1) && seen.insert(system) {
            out.push(system);
        }
    }
    out
}

/// The first pass fontc makes over the code before the feature writers run: `GSUB` alone, and
/// what the writers read from the code (its language systems, its top-level features and their
/// `# Automatic Code` markers, the classes of a `table GDEF` block). For a static font the code's
/// feature variations are taken at its location.
fn first_pass(
    tree: &ParseTree,
    glyph_map: &GlyphMap,
    info: Option<&Info>,
    max: usize,
    mut messages: Vec<Diagnostic>,
    convert: &dyn Fn(&DiagnosticSet) -> Vec<Diagnostic>,
    job: &Job<'_>,
) -> Result<FirstPass, Vec<Diagnostic>> {
    let opts = Opts::new().compile_gpos(false).max_error_messages(max);
    let mut compilation = match fea_rs::compile::compile::<Info, Provider>(tree, glyph_map, info, None, opts) {
        Ok((compilation, warnings)) => {
            messages.extend(convert(&warnings));
            messages.truncate(max);
            compilation
        }
        Err(errors) => {
            messages.extend(convert(&errors));
            messages.truncate(max);
            return Err(messages);
        }
    };
    if let Ok(mut kept) = job.ready.gsub.lock()
        && job.ready.both
        && !job.records()
    {
        *kept = Some(compilation.gsub.clone());
    }
    job.dialect.finish_gsub(&mut compilation.gsub, false, &[]).map_err(|why| not_written("GSUB", why))?;
    if let Some(at) = job.fixed {
        settle_gsub(&mut compilation.gsub, at);
    }
    job.cut(&mut compilation.gsub, &mut None, &mut None)?;
    let gsub = match compilation.gsub.as_mut().map(crate::overflow::dump_gsub).transpose() {
        Ok(bytes) => bytes,
        Err(e) => return Err(vec![Diagnostic::request(Severity::Error, format!("the GSUB table could not be written: {e}"))]),
    };
    let gdef_classes = compilation.gdef_classes.as_ref().map(|classes| {
        classes.iter().filter(|(g, _)| job.has(**g)).filter_map(|(g, c)| Some((*g, glyph_class(*c)?))).collect::<std::collections::BTreeMap<_, _>>()
    });
    let mut features: Vec<(crate::Tag, bool)> = Vec::new();
    for statement in tree.typed_root().statements() {
        if let Some(feature) = typed::Feature::cast(statement) {
            let (tag, marker) = (feature.tag().to_raw(), feature.has_insert_marker());
            if job.dialect.own.contains_key(&tag) {
                continue;
            }
            match features.iter_mut().find(|(t, _)| *t == tag) {
                Some(found) => found.1 |= marker,
                None => features.push((tag, marker)),
            }
        }
    }
    for tag in job.lifted.features_left_out.iter().filter_map(|tag| crate::dialect::tag(tag)) {
        if !features.iter().any(|(known, _)| *known == tag) {
            features.push((tag, false));
        }
    }
    Ok(FirstPass { language_systems: language_systems(tree, job.dialect), features, gsub, gdef_classes, warnings: messages })
}

fn not_written(table: &str, why: String) -> Vec<Diagnostic> {
    vec![Diagnostic::request(Severity::Error, format!("the {table} table could not be written: {why}"))]
}

fn glyph_class(class: GlyphClassDef) -> Option<GlyphClass> {
    match class {
        GlyphClassDef::Base => Some(GlyphClass::Base),
        GlyphClassDef::Ligature => Some(GlyphClass::Ligature),
        GlyphClassDef::Mark => Some(GlyphClass::Mark),
        GlyphClassDef::Component => Some(GlyphClass::Component),
        _ => None,
    }
}

fn gdef_class(class: GlyphClass) -> GlyphClassDef {
    match class {
        GlyphClass::Base => GlyphClassDef::Base,
        GlyphClass::Ligature => GlyphClassDef::Ligature,
        GlyphClass::Mark => GlyphClassDef::Mark,
        GlyphClass::Component => GlyphClassDef::Component,
    }
}

// The builder keeps the ranges in private wrappers; the built table has the words.
fn unicode_range(o: &fea_rs::compile::Os2Builder) -> [u32; 4] {
    let t = o.build();
    [t.ul_unicode_range_1, t.ul_unicode_range_2, t.ul_unicode_range_3, t.ul_unicode_range_4]
}

fn code_page_range(o: &fea_rs::compile::Os2Builder) -> [u32; 2] {
    let t = o.build();
    [t.ul_code_page_range_1.unwrap_or_default(), t.ul_code_page_range_2.unwrap_or_default()]
}

/// The values the statements of the code's `table` blocks (`hhea` or `vhea`) give, by keyword; a
/// later statement counts.
fn table_metrics(root: &Node, table: Kind) -> HashMap<String, i16> {
    let blocks = root.iter_children().filter_map(NodeOrToken::as_node).filter(|n| n.kind() == table);
    let statements = blocks.flat_map(|b| b.iter_children().filter_map(NodeOrToken::as_node)).filter(|n| n.kind() == Kind::MetricValueNode);
    let mut out = HashMap::new();
    for statement in statements {
        let mut tokens = statement.iter_children().filter_map(NodeOrToken::as_token);
        let keyword = tokens.find(|t| !matches!(t.kind, Kind::Whitespace | Kind::Comment));
        let value = tokens.find(|t| t.kind == Kind::Number).and_then(|t| t.text.parse::<i16>().ok());
        if let (Some(keyword), Some(value)) = (keyword, value) {
            out.insert(keyword.text.to_string(), value);
        }
    }
    out
}

fn summarize(out: &mut Vec<FeatureSummary>, table: LayoutTable, scripts: &ScriptList, features: &FeatureList) {
    for (index, record) in features.feature_records.iter().enumerate() {
        let mut language_systems = Vec::new();
        for script in &scripts.script_records {
            let has = |lang: &write_fonts_052::tables::layout::LangSys| lang.feature_indices.iter().any(|&i| usize::from(i) == index);
            if script.script.default_lang_sys.as_ref().is_some_and(has) {
                language_systems.push((script.script_tag, crate::Tag::new(b"dflt")));
            }
            for lang in &script.script.lang_sys_records {
                if has(&lang.lang_sys) {
                    language_systems.push((script.script_tag, lang.lang_sys_tag));
                }
            }
        }
        let lookups = record.feature.lookup_list_indices.iter().collect::<std::collections::BTreeSet<_>>().len();
        out.push(FeatureSummary { tag: record.feature_tag, table, language_systems, lookups });
    }
}

/// fea-rs's warning of a FontRevision without three decimals; [`crate::advice`] gives it with the value.
const REVISION_DECIMALS: &str = "version number should have exactly three decimal places";

/// fea-rs's warnings of the texts a `cvParameters` block leaves out. The feature file format has
/// each of them optional.
const LEFT_OUT_VARIANT_TEXTS: [&str; 4] = [
    "missing 'FeatUiLabelNameIdKw' node",
    "missing 'FeatUiTooltipTextNameIdKw' node",
    "missing 'SampleTextNameId' node",
    "missing 'ParamUiLabelNameId' node",
];

/// fea-rs's messages with the path of the file each is in.
fn convert(tree: &ParseTree, set: &DiagnosticSet, max: usize) -> Vec<Diagnostic> {
    set.diagnostics()
        .iter()
        .filter(|d| d.text() != REVISION_DECIMALS && !LEFT_OUT_VARIANT_TEXTS.contains(&d.text()))
        .take(max)
        .map(|d| {
            let file = tree.get_source(d.message.file).map(|s| s.path().to_string_lossy().into_owned()).unwrap_or_default();
            let severity = if d.is_error() { Severity::Error } else { Severity::Warning };
            let glyph =
                (d.text() == Diagnostic::NO_GLYPH).then(|| tree.get_source(d.message.file)?.text().get(d.span()).map(str::to_string)).flatten();
            Diagnostic { glyph, ..Diagnostic::at(file, d.span(), severity, worded(d.text())) }
        })
        .collect()
}

/// fea-rs's message, reworded where it misleads: a class substituted by a class of another
/// length names both counts, the target's first (fea-rs puts the target's count where it names
/// the replacement).
fn worded(text: &str) -> String {
    let counts = text
        .strip_prefix("class has different length (")
        .and_then(|rest| rest.strip_suffix(')'))
        .and_then(|rest| rest.split_once(") than target ("))
        .and_then(|(target, replacement)| Some((target.trim().parse::<usize>().ok()?, replacement.trim().parse::<usize>().ok()?)));
    match counts {
        Some((target, replacement)) => format!(
            "the replacement class has {replacement} glyphs and the target class {target}: a class replaced by a class needs the same number of glyphs in both"
        ),
        None => text.to_string(),
    }
}

/// Puts fea-rs's messages about the code [`crate::split`] wrote out back at the place in the
/// files the code came from.
pub(crate) struct Remap<'a> {
    tree: &'a ParseTree,
    root: &'a str,
    files: &'a Loaded,
    /// [`crate::split::Split::inserts`], each with the offset of its text in the written-out code
    /// in front.
    inserts: Vec<(usize, usize, usize)>,
    /// The most stretches and include statements [`origins`] follows.
    max_steps: usize,
    /// Worked out on the first message; `None` when it cannot be.
    chunks: OnceCell<Option<Vec<Chunk>>>,
}

/// A stretch `start..end` of the original code (included files in place) and where it came
/// from.
struct Chunk {
    start: usize,
    end: usize,
    from: Origin,
}

enum Origin {
    /// `file`, from byte `local` on.
    At { file: String, local: usize },
    /// Code that these bytes of the root file include; only the statements are known.
    Included(Range<usize>),
}

impl<'a> Remap<'a> {
    pub(crate) fn new(tree: &'a ParseTree, root: &'a str, files: &'a Loaded, inserts: Vec<(usize, usize)>, max_steps: usize) -> Self {
        let mut shift = 0usize;
        let inserts = inserts.into_iter().map(|(at, len)| {
            let start = at.saturating_add(shift);
            shift = shift.saturating_add(len);
            (start, at, len)
        });
        Self { tree, root, files, inserts: inserts.collect(), max_steps, chunks: OnceCell::new() }
    }

    /// The messages in `set` at their places in the files. A message about an inserted lookup
    /// break is left out; one whose place cannot be worked out is about the request.
    fn convert(&self, set: &DiagnosticSet, max: usize) -> Vec<Diagnostic> {
        set.diagnostics()
            .iter()
            .filter(|d| !LEFT_OUT_VARIANT_TEXTS.contains(&d.text()))
            .take(max)
            .filter_map(|d| {
                let severity = if d.is_error() { Severity::Error } else { Severity::Warning };
                let span = d.span();
                let start = self.original(span.start, false)?;
                let end = self.original(span.end, true).unwrap_or(start).max(start);
                Some(match self.locate(start, end) {
                    Some((file, range)) => Diagnostic::at(file, range, severity, worded(d.text())),
                    None => Diagnostic::request(severity, worded(d.text())),
                })
            })
            .collect()
    }

    /// The offset in the original code of `pos` in the written-out code; for a start (not
    /// `end`) inside inserted text, `None`.
    fn original(&self, pos: usize, end: bool) -> Option<usize> {
        // The inserts before `pos`; its offset among the written code is behind the last of them.
        let before = self.inserts.partition_point(|&(start, _, _)| if end { start < pos } else { start <= pos });
        let Some(&(start, at, len)) = before.checked_sub(1).and_then(|i| self.inserts.get(i)) else { return Some(pos) };
        let behind = pos.checked_sub(start)?;
        match behind.checked_sub(len) {
            Some(past) => at.checked_add(past),
            None => end.then_some(at),
        }
    }

    /// The file, and the byte offset in it, of `pos` in the written-out code.
    pub(crate) fn place(&self, pos: usize) -> Option<(String, usize)> {
        let start = self.original(pos, false)?;
        self.locate(start, start).map(|(file, range)| (file, range.start))
    }

    /// The file and range of `start..end` in the original code.
    fn locate(&self, start: usize, end: usize) -> Option<(String, Range<usize>)> {
        let chunks = self.chunks.get_or_init(|| origins(self.tree, self.root, self.files, self.max_steps)).as_ref()?;
        let chunk = chunks.get(chunks.partition_point(|c| c.end <= start))?;
        let from = start.checked_sub(chunk.start)?;
        let to = end.min(chunk.end).checked_sub(chunk.start)?;
        Some(match &chunk.from {
            Origin::At { file, local } => (file.clone(), local.saturating_add(from)..local.saturating_add(to)),
            Origin::Included(statements) => (self.root.to_string(), statements.clone()),
        })
    }
}

/// The most levels of a file's tree searched for include statements.
const MAX_INCLUDE_SEARCH_DEPTH: usize = 256;

/// Where each stretch of `tree`'s code came from.
///
/// fea-rs writes included files in place and keeps the origin of each stretch in a source map
/// it does not make public (fea-rs 1.0.0); its tokens carry only their place in the joined code.
/// So the joining is done again here: each file is parsed alone, which leaves its include
/// statements in place with their byte ranges, and each statement is replaced by the file it
/// names, as fea-rs replaces it. Every stretch is then checked against the code.
///
/// fea-rs parses an included file in the context of the statement that includes it (inside a
/// feature block, say), and here it is parsed as a file of its own. When that finds the include
/// statements differently and the checks fail, a stretch from an included file is placed at the
/// root file's include statements instead, so a message never names the wrong file. `None`
/// when even the root file's stretches do not match.
fn origins(tree: &ParseTree, root: &str, files: &Loaded, max_steps: usize) -> Option<Vec<Chunk>> {
    let code: String = tree.root().iter_tokens().map(|t| t.as_str()).collect();
    let mut join = Join {
        files,
        resolver: MapResolver { files: files.clone(), root_dir: parent(root).to_string(), missing: "" },
        found: HashMap::new(),
        chunks: Vec::new(),
        at: 0,
        steps: max_steps,
    };
    let complete = join.file(root, 0).is_some();
    let holds = |c: &Chunk| match &c.from {
        Origin::At { file, local } => {
            files.get(file.as_str()).and_then(|t| t.get(*local..local.saturating_add(c.end.saturating_sub(c.start)))) == code.get(c.start..c.end)
        }
        Origin::Included(_) => true,
    };
    if complete && join.at == code.len() && join.chunks.iter().all(holds) {
        return Some(join.chunks);
    }
    // The root file's own stretches, with the code between them placed at the root file's
    // statements between them: its include statements.
    let root_len = files.get(root)?.len();
    let mut out = Vec::new();
    let (mut at, mut local_at) = (0usize, 0usize);
    for chunk in join.chunks.into_iter().filter(|c| matches!(&c.from, Origin::At { file, .. } if file == root)) {
        if !holds(&chunk) {
            return None;
        }
        let &Origin::At { local, .. } = &chunk.from else { return None };
        if chunk.start > at {
            out.push(Chunk { start: at, end: chunk.start, from: Origin::Included(local_at..local) });
        }
        at = chunk.end;
        local_at = local.saturating_add(chunk.end.saturating_sub(chunk.start));
        out.push(chunk);
    }
    if code.len() > at {
        out.push(Chunk { start: at, end: code.len(), from: Origin::Included(local_at..root_len) });
    }
    Some(out)
}

/// A file's include statements: their byte ranges and the files they name.
type Includes = Rc<Vec<(Range<usize>, String)>>;

/// The state of [`origins`]' joining.
struct Join<'a> {
    files: &'a Loaded,
    resolver: MapResolver,
    found: HashMap<String, Includes>,
    chunks: Vec<Chunk>,
    /// The length of the code joined so far.
    at: usize,
    /// What may still be followed: stretches added and include statements replaced.
    steps: usize,
}

impl Join<'_> {
    /// Adds `path` at the end of the joined code, its include statements replaced.
    fn file(&mut self, path: &str, depth: usize) -> Option<()> {
        if depth > crate::MAX_INCLUDE_DEPTH {
            return None;
        }
        let len = self.files.get(path)?.len();
        let includes = self.includes(path)?;
        let mut pos = 0;
        for (range, target) in includes.iter() {
            self.stretch(path, pos, range.start)?;
            pos = range.end;
            self.steps = self.steps.checked_sub(1)?;
            self.file(target, depth + 1)?;
        }
        self.stretch(path, pos, len)
    }

    fn stretch(&mut self, path: &str, from: usize, to: usize) -> Option<()> {
        let len = to.checked_sub(from)?;
        if len > 0 {
            self.steps = self.steps.checked_sub(1)?;
            let end = self.at.checked_add(len)?;
            self.chunks.push(Chunk { start: self.at, end, from: Origin::At { file: path.to_string(), local: from } });
            self.at = end;
        }
        Some(())
    }

    /// The include statements of `path`, from a parse of the file alone.
    fn includes(&mut self, path: &str) -> Option<Includes> {
        if let Some(found) = self.found.get(path) {
            return Some(found.clone());
        }
        let text = self.files.get(path)?.clone();
        if !text.contains("include") {
            let none = Rc::new(Vec::new());
            self.found.insert(path.to_string(), Rc::clone(&none));
            return Some(none);
        }
        let alone = OneFile { path: path.to_string(), text };
        let (tree, _) = fea_rs::parse::parse_root(PathBuf::from(path), None, Box::new(alone)).ok()?;
        let mut statements = Vec::new();
        include_statements(tree.root(), 0, &mut statements)?;
        let found: Vec<(Range<usize>, String)> = statements
            .into_iter()
            .map(|(range, raw)| {
                let target = self.resolver.resolve_raw_path(std::path::Path::new(&raw), Some(std::path::Path::new(path)));
                (range, target.to_string_lossy().into_owned())
            })
            .collect();
        let found = Rc::new(found);
        self.found.insert(path.to_string(), found.clone());
        Some(found)
    }
}

/// The include statements under `node` in order, each with its byte range and the path it
/// names, as fea-rs collects them.
fn include_statements(node: &Node, depth: usize, out: &mut Vec<(Range<usize>, String)>) -> Option<()> {
    if depth > MAX_INCLUDE_SEARCH_DEPTH {
        return None;
    }
    for child in node.iter_children().filter_map(NodeOrToken::as_node) {
        if child.kind() == Kind::IncludeNode {
            let path = child.iter_children().filter_map(NodeOrToken::as_token).find(|t| t.kind == Kind::Path)?;
            out.push((child.range(), path.text.to_string()));
        } else {
            include_statements(child, depth + 1, out)?;
        }
    }
    Some(())
}

/// One file and nothing else, so that a parse leaves its include statements in place.
struct OneFile {
    path: String,
    text: Arc<str>,
}

impl SourceResolver for OneFile {
    fn get_contents(&self, path: &std::path::Path) -> Result<Arc<str>, SourceLoadError> {
        if path.to_string_lossy() == self.path.as_str() {
            Ok(self.text.clone())
        } else {
            Err(SourceLoadError::new(path.to_path_buf(), "not read here"))
        }
    }
}

fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(dir, _)| dir)
}
