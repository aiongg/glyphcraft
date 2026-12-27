//! Part of `extensions`: what only this area uses of it.

pub use glyphcraft_engine_base::extensions::*;

// ── Check modules in the audit (M13.5) ──────────────────────────────────────────────────────────
//
// `audit.run` runs every turned-on check module next to the built-in checks of its scope: on the
// layers it examines, on each source, on each compiled font, or once on the family. A module's
// findings join the result document under the check ids `check.plugin.<module id>.<finding
// name>`, with no fix; the canvas markers read them like any other result. A module that fails is
// reported once, as a check with status `error`, and is not run again in that run.

pub use module_checks::ModuleFont;
pub use module_checks::{
    MAX_MODULE_CHECK_IDS, MAX_MODULE_FINDINGS_PER_RUN, MODULE_CHECK_GROUP, MODULE_CHECK_PREFIX, MODULE_FINDING_CODE, ModuleChecks, ModuleRun,
    module_check_id, names_module_checks,
};

use std::collections::{BTreeMap, HashMap};
use std::io::Read as _;
use std::sync::Arc;

use glyphcraft_plugins::{Kind, Plugin};
use serde_json::{Value, json};

mod module_checks {
    use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
    use std::sync::{Arc, Mutex, OnceLock, PoisonError};

    use glyphcraft_audit::profile::{ModuleRules, Resolved};
    use glyphcraft_audit::{CheckScope, Finding as AuditFinding, Location, Severity as AuditSeverity, matches_pattern};
    use glyphcraft_model::{Font, Glyph, Layer};
    use glyphcraft_plugins::check::{Finding as ModuleFinding, Severity as ModuleSeverity, parse_findings};
    use glyphcraft_plugins::layer_json::LayerInput;
    use glyphcraft_plugins::{Kind, Plugin, Scope};
    use serde_json::{Value, json};

    use super::ExtensionState;
    use crate::module_input;

    pub use glyphcraft_audit::profile::{MODULE_CHECK_PREFIX, names_module_checks};
    /// The audit group of module checks (`groups: ["plugin"]`).
    pub const MODULE_CHECK_GROUP: &str = "plugin";
    /// The `code` of every module finding: the finding's name is already part of its check id.
    pub const MODULE_FINDING_CODE: &str = "module";
    /// Most distinct module check ids one process names. Each is kept for the life of the process,
    /// like the built-in ids, so a module that invents a new name on every run cannot grow memory
    /// without bound.
    pub const MAX_MODULE_CHECK_IDS: usize = 65_536;
    /// Most module findings one audit run keeps; the rest are counted in `summary.truncated`.
    pub const MAX_MODULE_FINDINGS_PER_RUN: usize = 100_000;

    static MODULE_CHECK_IDS: OnceLock<Mutex<HashSet<&'static str>>> = OnceLock::new();

    /// The check id of the finding `name` of module `module`: `check.plugin.<module>.<name>`. `None`
    /// once the process has named [`MAX_MODULE_CHECK_IDS`] distinct ids.
    pub fn module_check_id(module: &str, name: &str) -> Option<&'static str> {
        let id = format!("{MODULE_CHECK_PREFIX}{module}.{name}");
        let mut ids = MODULE_CHECK_IDS.get_or_init(Default::default).lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(&known) = ids.get(id.as_str()) {
            return Some(known);
        }
        if ids.len() >= MAX_MODULE_CHECK_IDS {
            return None;
        }
        let kept: &'static str = Box::leak(id.into_boxed_str());
        ids.insert(kept);
        Some(kept)
    }

    /// One turned-on check module of a run.
    #[derive(Clone, Debug)]
    struct Module {
        plugin: Arc<Plugin>,
        /// Its parameters (the manifest's defaults) as JSON.
        params: Vec<u8>,
        /// Whether the profile has built-in checks of the module's scope, so it runs the module's
        /// checks when it says nothing about them.
        by_default: bool,
    }

    /// The check modules one audit run uses, with what narrows their checks: the run's `checks`
    /// and `exclude` patterns and the profile.
    #[derive(Clone, Debug, Default)]
    pub struct ModuleChecks {
        modules: Vec<Module>,
        include: Vec<String>,
        exclude: Vec<String>,
        rules: ModuleRules,
    }

    /// A compiled font handed to binary and family modules.
    pub struct ModuleFont<'a> {
        /// The font's index in the target's font list.
        pub font: usize,
        pub id: &'a str,
        pub bytes: &'a [u8],
        pub face: u32,
    }

    /// The `scope` value of `audit.run` that a module scope answers to.
    fn row_scope(scope: Scope) -> &'static str {
        match scope {
            Scope::Layer | Scope::Source => CheckScope::Layer.row_scope(),
            Scope::Binary => CheckScope::Binary.row_scope(),
            Scope::Family => CheckScope::Family.row_scope(),
        }
    }

    impl ModuleChecks {
        /// The turned-on check modules of `extensions` (none in safe mode) with a check that
        /// `include` and `exclude` (check ids and `prefix*` patterns, as `audit.run` takes them),
        /// `scopes` and `profile` leave in.
        pub(crate) fn select(
            extensions: &ExtensionState,
            include: &[&str],
            exclude: &[&str],
            scopes: Option<&[&str]>,
            profile: &Resolved,
        ) -> ModuleChecks {
            let mut out = ModuleChecks {
                modules: Vec::new(),
                include: include.iter().map(|s| (*s).to_string()).collect(),
                exclude: exclude.iter().map(|s| (*s).to_string()).collect(),
                rules: profile.modules.clone(),
            };
            for m in extensions.registry.list() {
                if extensions.runnable(m.plugin.id(), Kind::Check).is_err() {
                    continue;
                }
                let manifest = m.plugin.manifest();
                if scopes.is_some_and(|s| !s.contains(&row_scope(manifest.scope))) {
                    continue;
                }
                let by_default = profile.checks.iter().any(|c| c.scope.row_scope() == row_scope(manifest.scope));
                let own = format!("{MODULE_CHECK_PREFIX}{}.", manifest.id);
                let wanted = if manifest.checks.is_empty() {
                    // The names are not known before the module runs.
                    let may_match = |pat: &&str| match pat.strip_suffix('*') {
                        Some(prefix) => prefix.starts_with(&own) || own.starts_with(prefix),
                        None => pat.starts_with(&own),
                    };
                    let all_excluded = exclude.iter().any(|pat| pat.strip_suffix('*').is_some_and(|prefix| own.starts_with(prefix)));
                    // A name no profile spells out: only a pattern covering the module matches it.
                    let any_name = format!("{own}\u{0}");
                    (include.is_empty() || include.iter().any(may_match))
                        && !all_excluded
                        && (out.rules.may_add(&own) || out.rules.decide(&any_name).unwrap_or(by_default))
                } else {
                    manifest.checks.iter().any(|c| out.selects(&format!("{own}{}", c.name), by_default))
                };
                if !wanted {
                    continue;
                }
                let Ok(params) = serde_json::to_vec(&Value::Object(manifest.defaults())) else { continue };
                out.modules.push(Module { plugin: m.plugin.clone(), params, by_default });
            }
            out
        }

        /// Whether a module of the run can report the check `id`.
        pub(crate) fn may_run(&self, id: &str) -> bool {
            self.modules.iter().any(|m| {
                let manifest = m.plugin.manifest();
                let name = id.strip_prefix(MODULE_CHECK_PREFIX).and_then(|rest| rest.strip_prefix(manifest.id.as_str())?.strip_prefix('.'));
                name.is_some_and(|name| manifest.checks.is_empty() || manifest.checks.iter().any(|c| c.name == name))
            })
        }

        fn has(&self, scope: Scope) -> bool {
            self.modules.iter().any(|m| m.plugin.manifest().scope == scope)
        }

        /// Whether a module reads layers.
        pub fn reads_layers(&self) -> bool {
            self.has(Scope::Layer)
        }

        /// Whether a module reads compiled fonts, so sources must be compiled.
        pub fn reads_fonts(&self) -> bool {
            self.has(Scope::Binary) || self.has(Scope::Family)
        }

        fn selects(&self, check: &str, by_default: bool) -> bool {
            (self.include.is_empty() || self.include.iter().any(|pat| matches_pattern(check, pat)))
                && !self.exclude.iter().any(|pat| matches_pattern(check, pat))
                && self.rules.decide(check).unwrap_or(by_default)
        }

        fn of_scope<'a>(&'a self, scope: Scope, state: &'a ModuleRun) -> Vec<&'a Module> {
            self.modules.iter().filter(|m| m.plugin.manifest().scope == scope && !state.errors.contains_key(m.plugin.id())).collect()
        }

        /// Runs each layer module on `layer` of `glyph` and adds its findings to `out`.
        pub fn run_layer(&self, font: &Font, glyph: &Glyph, layer: &Layer, state: &mut ModuleRun, out: &mut Vec<AuditFinding>) {
            for m in &self.modules {
                if m.plugin.manifest().scope != Scope::Layer || state.errors.contains_key(m.plugin.id()) {
                    continue;
                }
                let input = LayerInput::of_outline(font, glyph, layer).and_then(|input| input.to_json()).map_err(|e| e.to_string());
                let found = state.call(m, input, || format!("glyph {}, layer {}", glyph.name, layer.id));
                for f in found {
                    let at = Location { glyph: glyph.name.clone(), layer: layer.id.clone(), point: f.position, ..Location::default() };
                    out.extend(self.finding(m, f, at, state));
                }
            }
        }

        /// Runs each source module on `font`.
        pub(crate) fn run_source(&self, font: &Font, state: &mut ModuleRun, out: &mut Vec<AuditFinding>) {
            if !self.has(Scope::Source) {
                return;
            }
            let input = module_input::source(font).and_then(|v| serde_json::to_vec(&v).map_err(|e| e.to_string()));
            let modules: Vec<Module> = self.of_scope(Scope::Source, state).into_iter().cloned().collect();
            for m in &modules {
                for f in state.call(m, input.clone(), || "the source".to_string()) {
                    let at = Location { glyph: f.glyph.clone().unwrap_or_default(), point: f.position, ..Location::default() };
                    out.extend(self.finding(m, f, at, state));
                }
            }
        }

        /// Runs each binary module on each of `fonts` and each family module on all of them (two
        /// at least), adding each finding with the index of its font (`usize::MAX`: the family).
        pub(crate) fn run_fonts(&self, fonts: &[ModuleFont<'_>], state: &mut ModuleRun, out: &mut Vec<(usize, AuditFinding)>) {
            let tables = |m: &Module| m.plugin.manifest().tables.clone();
            for font in fonts {
                let modules: Vec<Module> = self.of_scope(Scope::Binary, state).into_iter().cloned().collect();
                for m in &modules {
                    let input = module_input::binary(font.id, font.bytes, font.face, &tables(m), &mut module_input::Budget::default())
                        .and_then(|v| serde_json::to_vec(&v).map_err(|e| e.to_string()));
                    for f in state.call(m, input, || font.id.to_string()) {
                        let at = table_location(&f, Some(font.id));
                        out.extend(self.finding(m, f, at, state).map(|f| (font.font, f)));
                    }
                }
            }
            if fonts.len() < 2 {
                return;
            }
            let modules: Vec<Module> = self.of_scope(Scope::Family, state).into_iter().cloned().collect();
            for m in &modules {
                let mut budget = module_input::Budget::default();
                let input = fonts
                    .iter()
                    .map(|font| module_input::binary(font.id, font.bytes, font.face, &tables(m), &mut budget))
                    .collect::<std::result::Result<Vec<Value>, String>>()
                    .and_then(|list| serde_json::to_vec(&json!({"fonts": list})).map_err(|e| e.to_string()));
                for f in state.call(m, input, || "the family".to_string()) {
                    let font = match f.font {
                        None => None,
                        Some(i) => match fonts.get(i) {
                            Some(font) => Some(font),
                            None => {
                                state.errors.insert(m.plugin.id().to_string(), format!("finding `{}` names a font that was not given", f.name));
                                break;
                            }
                        },
                    };
                    let at = table_location(&f, font.map(|f| f.id));
                    out.extend(self.finding(m, f, at, state).map(|f| (font.map_or(usize::MAX, |x| x.font), f)));
                }
            }
        }

        /// The audit finding for `f` of module `m` at `location`, unless it is filtered out or
        /// past a cap.
        fn finding(&self, m: &Module, f: ModuleFinding, location: Location, state: &mut ModuleRun) -> Option<AuditFinding> {
            let module = m.plugin.id();
            let Some(check) = module_check_id(module, &f.name) else {
                state.errors.insert(module.to_string(), format!("more than {MAX_MODULE_CHECK_IDS} module check names in this session"));
                return None;
            };
            if !self.selects(check, m.by_default) {
                return None;
            }
            if state.kept >= MAX_MODULE_FINDINGS_PER_RUN {
                state.truncated = state.truncated.saturating_add(1);
                return None;
            }
            state.kept += 1;
            state.modules_of.insert(check, module.to_string());
            Some(AuditFinding {
                check,
                code: MODULE_FINDING_CODE,
                severity: match f.severity {
                    ModuleSeverity::Error => AuditSeverity::Fail,
                    ModuleSeverity::Warning => AuditSeverity::Warn,
                    ModuleSeverity::Info => AuditSeverity::Info,
                },
                message: f.message,
                location,
                data: BTreeMap::new(),
                fix: None,
            })
        }
    }

    /// Where a binary or family finding is: its table and name ID in font `font`.
    fn table_location(f: &ModuleFinding, font: Option<&str>) -> Location {
        Location { font: font.map(str::to_string), table: f.table.clone(), name_id: f.name_id, ..Location::default() }
    }

    /// What the check modules did in one audit run.
    #[derive(Clone, Debug, Default)]
    pub struct ModuleRun {
        /// The modules that ran at least once.
        ran: BTreeSet<String>,
        /// The first failure of each module that failed.
        errors: BTreeMap<String, String>,
        /// The module behind each check id reported.
        modules_of: BTreeMap<&'static str, String>,
        kept: usize,
        /// Findings dropped past [`MAX_MODULE_FINDINGS_PER_RUN`].
        pub truncated: usize,
    }

    impl ModuleRun {
        /// Runs `m` on `input` and returns its findings. A failure, or a finding the module does
        /// not list, is recorded with `what` it was reading and gives no findings.
        fn call(&mut self, m: &Module, input: std::result::Result<Vec<u8>, String>, what: impl FnOnce() -> String) -> Vec<ModuleFinding> {
            let module = m.plugin.id();
            self.ran.insert(module.to_string());
            let listed = &m.plugin.manifest().checks;
            let found = input
                .and_then(|input| m.plugin.call(&input, &m.params).and_then(|output| parse_findings(&output)).map_err(|e| e.to_string()))
                .and_then(|found| match found.iter().find(|f| !listed.is_empty() && !listed.iter().any(|c| c.name == f.name)) {
                    Some(f) => Err(format!("finding `{}` is not among the module's checks", f.name)),
                    None => Ok(found),
                });
            match found {
                Ok(found) => found,
                Err(e) => {
                    self.errors.insert(module.to_string(), format!("{}: {e}", what()));
                    Vec::new()
                }
            }
        }

        /// The result document's `checks` entries for the modules that ran: each module check id with results
        /// (`results` and the worst severity as `status`, from `results`, the counts of the listed
        /// results by check id), each module that failed (`check.plugin.<module>`, status `error`,
        /// with `message`) and, with `include_passed`, each module that ran and reported nothing
        /// (status `pass`). Returns the entries, the passes and the errors.
        pub fn entries(&self, results: &HashMap<&str, (usize, AuditSeverity)>, include_passed: bool) -> (Vec<Value>, usize, usize) {
            let mut out = Vec::new();
            let mut reported: BTreeSet<&str> = BTreeSet::new();
            for (check, module) in &self.modules_of {
                if let Some((n, worst)) = results.get(check) {
                    reported.insert(module.as_str());
                    out.push(json!({"id": check, "status": worst.as_str(), "results": n}));
                }
            }
            let (mut passed, mut errors) = (0, 0);
            for module in &self.ran {
                let id = format!("{MODULE_CHECK_PREFIX}{module}");
                if let Some(message) = self.errors.get(module) {
                    errors += 1;
                    out.push(json!({"id": id, "status": "error", "results": 0, "message": message}));
                } else if !reported.contains(module.as_str()) {
                    passed += 1;
                    if include_passed {
                        out.push(json!({"id": id, "status": "pass", "results": 0}));
                    }
                }
            }
            (out, passed, errors)
        }

        /// The source, binary and family modules of `checks` that had nothing to read, each by its
        /// `check.plugin.<module>` with the reason.
        pub fn left_out(&self, checks: &ModuleChecks) -> Vec<(String, &'static str)> {
            let mut out = Vec::new();
            for m in &checks.modules {
                let reason = match m.plugin.manifest().scope {
                    Scope::Layer => continue,
                    Scope::Source => "the target holds no source",
                    Scope::Binary => "there is no compiled font to read",
                    Scope::Family => "a family check needs at least two compiled fonts",
                };
                if !self.ran.contains(m.plugin.id()) {
                    out.push((format!("{MODULE_CHECK_PREFIX}{}", m.plugin.id()), reason));
                }
            }
            out
        }
    }
}
