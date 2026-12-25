//! The Features tab's work off the window's thread (M8.25): the check of the code as typed, and the compile after the
//! code changed.
//!
//! - **Expansion.** While the Features tab shows the expanded code of a build (`FeaturesView::expanded`),
//!   `font.features.expandCode` runs the same way (`glyphcraft_engine::cmd::features_expand::expand_font`): at once for a
//!   build or setting not expanded yet, after the pause when the document changed.
//! - **Check.** The code editor reports the code as typed (`ViewMsg::FeatureDraft`). Once the draft has stood for
//!   [`CHECK_PAUSE`] seconds, `font.features.check` runs on it through the host's jobs (a thread of its own on the
//!   desktop; at once on the web and in tests with inline jobs), with the font of the revision shown then. One check
//!   runs at a time. An answer stands for the draft together with what it was checked against ([`CheckOn`]): once
//!   either changed, the draft is checked again after the pause, and a check that lands for the old one is dropped. The
//!   answer goes to the view state (`FeaturesView::checked`), which the code editor underlines.
//! - **Compile.** After a command that changes the feature entries, when they changed in another way (undo, a macro), and
//!   when the last compile no longer describes the document or may not (`glyphcraft_engine::feature_state::Standing`),
//!   the current master is compiled in the background, and the code checked for every other master, instance and the
//!   variable font, once the document has stood still for [`CHECK_PAUSE`] seconds, and at once when the tab's Compile button
//!   asks ([`ask`]; the button is busy meanwhile). The job runs all of `font.features.compile` but the keeping of its
//!   result (`glyphcraft_engine::feature_state::compile_ahead`). When it lands on the revision it read,
//!   `font.features.compile` runs on the window's thread and takes that result. An edit in between stops the check of the
//!   targets before the next one and starts the compile again; so does the Compile button for another master. The active
//!   document is compiled, one compile at a time. A document that is left before the compile it needs has landed is owed
//!   it (`FeatureWork::owed`), and gets it once it is the active one again and has stood still. An included
//!   file that another program changed counts as new code once the window looked at the disk again
//!   (`glyphcraft_engine::kept_files`).
//! - **Instance compile.** While the Exports tab shows one instance with feature-code parameters, that instance's code
//!   is compiled the same way (`glyphcraft_engine::cmd::features_check::compile_instance`): at once for an instance not
//!   compiled yet, after the pause when the document changed. A result of a revision or an instance no longer shown is
//!   dropped. The answer goes to the view state (`ExportsView::problems`), which the tab shows under the parameters.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex};

use glyphcraft_engine::cmd::features_check::{CheckContext, check_context, check_font, compile_instance};
use glyphcraft_engine::cmd::features_expand::expand_font;
use glyphcraft_engine::feature_state::{AheadCompile, SessionFeaturesExt as _, Standing, compile_ahead};
use glyphcraft_engine::include_files::IncludeTexts;
use glyphcraft_engine::model::glyphdata::GlyphData;
use glyphcraft_engine::model::{Features, Font, Snippet};
use glyphcraft_engine::work::{self, Token};
use glyphcraft_engine::{DocState, Session};
use glyphcraft_window::tabs::Tab;
use serde_json::{Value, json};

use crate::app::{GlyphCraftApp, Msg};
use crate::shell::dock::PanelId;
use crate::shell::font_info::FontInfoTab;
use crate::shell::font_info_tabs::{CheckedDraft, ExpandKey, ExpandTarget, Expansion, FeatureDraft, InstanceProblems, ParamProblem};

/// How long, in seconds, a draft or a document must stand still before it is checked or compiled.
pub const CHECK_PAUSE: f64 = 0.5;
/// How often a frame looks for finished work, in seconds.
const POLL: f64 = 0.03;

/// Where a job leaves its result.
type Landing<T> = Arc<Mutex<Option<T>>>;

/// The state of a document that its code is compiled from: the revision, and what stands for the files the code includes.
/// `None` there when they are too many to follow, for which no compile begins again.
pub type Reads = (u64, Option<u64>);

/// What a compile of `doc` reads now.
pub fn reads(session: &Session, doc: &DocState) -> Reads {
    (doc.revision, session.includes_seen(doc).included.as_ref().map(|included| included.key))
}

/// What a compile job read: the document's id and state, and the master.
type CompileKey = (u64, Reads, String);

/// A compile under way: what it reads, what stops it, and its result to come.
type CompileJob = (CompileKey, Arc<Token>, Landing<Option<AheadCompile>>);

/// What an instance compile reads: the document's id and state, and the instance's index.
type InstanceKey = (u64, Reads, usize);

/// An instance compile under way: what it reads, the parameters it compiles, and its result to come.
type InstanceJob = (InstanceKey, Vec<ParamProblem>, Landing<Result<Value, String>>);

/// What a check reads besides the draft.
#[derive(Clone)]
struct CheckOn {
    document: u64,
    revision: u64,
    /// Stands for the files the code includes ([`glyphcraft_engine::kept_files`]).
    includes: u64,
    master: Option<String>,
    glyph_data: Arc<GlyphData>,
}

impl PartialEq for CheckOn {
    fn eq(&self, other: &Self) -> bool {
        (self.document, self.revision, self.includes, &self.master) == (other.document, other.revision, other.includes, &other.master)
            && Arc::ptr_eq(&self.glyph_data, &other.glyph_data)
    }
}

/// The checks and compiles under way and what waits for them.
#[derive(Default)]
pub struct FeatureWork {
    /// The draft last seen with what a check of it reads, and the time the two were first seen.
    seen: Option<((FeatureDraft, CheckOn), f64)>,
    /// The check under way, and what it checks.
    #[allow(clippy::type_complexity)]
    check: Option<((FeatureDraft, CheckOn), Landing<Result<Value, String>>)>,
    /// What the answer in `FeaturesView::checked` was read from.
    checked_on: Option<CheckOn>,
    /// The open documents that wait for a compile, by id: of new code, or in place of one that was dropped. A document
    /// goes when its compile starts, and comes back when the result is dropped; a compile that fails is not tried again.
    owed: BTreeSet<u64>,
    /// The feature entries of each open document and the changed texts of its included files, as last seen.
    codes: HashMap<u64, (Arc<Features>, IncludeTexts)>,
    /// The active document and what stands for its included files ([`Reads`]), as last seen.
    files: Option<(u64, Option<u64>)>,
    /// The document and its state last seen while a compile waits, and the time it was first seen.
    still: Option<((u64, Reads), f64)>,
    /// The document and its state last asked whether the last compile still describes it, the time it was first seen, and
    /// whether it was asked: once per state, so a compile that fails is not tried again.
    doubted: Option<((u64, Reads), f64, bool)>,
    /// The compile under way.
    compile: Option<CompileJob>,
    /// The document and master the Compile button asked for, until that compile lands.
    asked: Option<(u64, String)>,
    /// The instance the Exports tab shows, and the time it was first seen at this revision.
    shown: Option<(InstanceKey, f64)>,
    /// The instance compile under way.
    instance: Option<InstanceJob>,
    /// The expansion the Features tab shows, and the time it was first seen at this revision.
    expand_seen: Option<(ExpandKey, f64)>,
    /// The expansion under way.
    expand: Option<(ExpandKey, Landing<Result<Value, String>>)>,
}

impl FeatureWork {
    /// Whether the document `id` waits for a compile.
    fn owes(&self, id: Option<u64>) -> bool {
        id.is_some_and(|id| self.owed.contains(&id))
    }

    /// Takes the wait out of the pauses, as if they had passed: for tests, which do not wait.
    #[cfg(test)]
    pub fn skip_pauses(&mut self) {
        if let Some((_, since)) = &mut self.seen {
            *since = f64::NEG_INFINITY;
        }
        if let Some((_, since)) = &mut self.still {
            *since = f64::NEG_INFINITY;
        }
        if let Some((_, since, _)) = &mut self.doubted {
            *since = f64::NEG_INFINITY;
        }
        if let Some((_, since)) = &mut self.shown {
            *since = f64::NEG_INFINITY;
        }
        if let Some((_, since)) = &mut self.expand_seen {
            *since = f64::NEG_INFINITY;
        }
    }
}

/// The commands of the feature entries that change no code.
const KEEP_CODE: [&str; 3] = ["font.features.compile", "font.features.setNotes", "font.features.showSnippetFolder"];

/// After a run of `id`: code that changed is compiled in the background.
pub fn after_run(app: &mut GlyphCraftApp, id: &str) {
    let changes = id.starts_with("font.features.") && !KEEP_CODE.contains(&id) && glyphcraft_engine::find_command(id).is_some_and(|c| c.journal);
    if changes {
        want(app);
    }
}

/// Whether the two sets of entries hold the same code under the same names.
fn same_code(a: &Features, b: &Features) -> bool {
    let same = |a: &[Snippet], b: &[Snippet]| {
        let one = |e: &Snippet| (e.name.clone(), e.disabled, e.labels.clone());
        a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.code == b.code && one(a) == one(b))
    };
    same(&a.prefixes, &b.prefixes) && same(&a.classes, &b.classes) && same(&a.features, &b.features)
}

/// Feature entries and included files that changed since the last look are compiled in the background, however they changed: an
/// undo, a macro, an agent's command or another program. That holds for the entries of every open document, since a command
/// can change one that is not the active one. A document looked at for the first time is left as it is.
fn watch_entries(app: &mut GlyphCraftApp) {
    let (session, work) = (&app.session, &mut app.feature_work);
    let open = |id: &u64| session.documents().iter().any(|doc| doc.id == *id);
    work.owed.retain(open);
    work.codes.retain(|id, _| open(id));
    for doc in session.documents() {
        let (entries, texts) = (&doc.font.features, doc.changed_includes());
        if let Some((before, read)) = work.codes.get(&doc.id) {
            let same_texts = read == texts;
            if same_texts && Arc::ptr_eq(before, entries) {
                continue;
            }
            if !same_texts || !same_code(before, entries) {
                work.owed.insert(doc.id);
            }
        }
        work.codes.insert(doc.id, (Arc::clone(entries), texts.clone()));
    }
    let now = session.active().map(|doc| (doc.id, reads(session, doc).1));
    if let (Some((seen, before)), Some((id, files))) = (work.files, now)
        && seen == id
        && before != files
    {
        work.owed.insert(id);
    }
    work.files = now;
}

/// Wants a compile when the last one no longer describes the active document, or may not (`Standing::Unsure`: the automatic
/// code has to be written again to tell), whatever changed: a glyph, an anchor, a kerning pair. It is asked once the
/// document stands still. Returns the time since when it does, or how many seconds until it may be asked.
fn watch_last_compile(app: &mut GlyphCraftApp, now: f64) -> Result<Option<f64>, f64> {
    let Some(doc) = app.session.active() else { return Ok(None) };
    let Some(state) = app.session.feature_state_of(doc.id) else { return Ok(None) };
    let read = reads(&app.session, doc);
    // Files too many to follow begin no compile.
    if read.1.is_none() || (state.revision == doc.revision && state.includes == app.session.includes_seen(doc).key) {
        return Ok(None);
    }
    let active = (doc.id, read);
    let since = match &app.feature_work.doubted {
        Some((seen, _, true)) if *seen == active => return Ok(None),
        Some((seen, since, false)) if *seen == active => *since,
        _ => {
            app.feature_work.doubted = Some((active, now, false));
            now
        }
    };
    let wait = CHECK_PAUSE - (now - since);
    if wait > 0.0 {
        return Err(wait.max(POLL));
    }
    let current = state.standing(&app.session, doc) == Standing::Current;
    app.feature_work.doubted = Some((active, since, true));
    Ok((!current).then_some(since))
}

/// Compiles the active document's code in the background once it stands still, without a notice when it is done.
pub fn want(app: &mut GlyphCraftApp) {
    if let Some(doc) = app.session.active() {
        app.feature_work.owed.insert(doc.id);
    }
}

/// Compiles the active document's current master in the background now: the Features tab's Compile button. A compile
/// of the same revision, master and included files under way is the one asked for.
pub fn ask(app: &mut GlyphCraftApp) -> Result<(), String> {
    let doc = app.session.active().ok_or("no document is open")?;
    // An included file may have been written a moment ago, without the window losing the focus. A compile under way that
    // read files too many to follow is not taken then (`step_compile`).
    app.session.look_at_all(doc);
    let id = doc.id;
    let master = crate::shell::masters::current_master_id(&doc.font, app.view.tab()).ok_or("the font has no master")?;
    check_context(&app.session).map_err(|e| e.to_string())?;
    app.feature_work.asked = Some((id, master));
    if app.feature_work.compile.is_none() {
        app.feature_work.still = None;
        start_compile(app);
    } else {
        stop_unwanted(app);
    }
    show_busy(app);
    Ok(())
}

/// The Compile button is busy while the compile it asked for is under way.
fn show_busy(app: &mut GlyphCraftApp) {
    let busy = app.feature_work.asked.is_some();
    if app.view.font_info.features.compiling != busy {
        app.view.font_info.features.compiling = busy;
        app.view_changed();
    }
}

/// One frame's look at the work: collects what finished, starts what is due, and asks for a frame when work waits.
pub fn logic(app: &mut GlyphCraftApp, ctx: &egui::Context) {
    let now = ctx.input(|i| i.time);
    if let Some(wait) = step(app, now) {
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait.max(0.0)));
    }
}

/// [`logic`] at time `now`, in seconds; returns how many seconds until a frame should look again.
pub fn step(app: &mut GlyphCraftApp, now: f64) -> Option<f64> {
    watch_entries(app);
    let waits = [step_check(app, now), step_compile(app, now), step_instance(app, now), step_expand(app, now)];
    show_busy(app);
    waits.into_iter().flatten().reduce(f64::min)
}

fn take<T>(landing: &Landing<T>) -> Option<T> {
    landing.lock().ok().and_then(|mut l| l.take())
}

fn step_check(app: &mut GlyphCraftApp, now: f64) -> Option<f64> {
    let shows = app.session.active().map(|doc| doc.id);
    let draft = app.view.font_info.features.drafts.iter().rfind(|draft| Some(draft.document) == shows && !draft.gone).cloned();
    // Without a draft the editor shows the stored code: the last compile speaks for it, and a check could go stale.
    if draft.is_none() && app.view.font_info.features.checked.take().is_some() {
        app.view_changed();
    }
    let typed = draft.and_then(|draft| Some((draft, check_on(app)?)));
    let work = &mut app.feature_work;
    match &typed {
        None => work.seen = None,
        Some(t) if work.seen.as_ref().is_none_or(|(seen, _)| seen != t) => work.seen = Some((t.clone(), now)),
        Some(_) => {}
    }
    if let Some((asked, landing)) = &work.check
        && let Some(result) = take(landing)
    {
        let asked = asked.clone();
        work.check = None;
        if typed.as_ref() == Some(&asked) {
            let (draft, on) = asked;
            let diagnostics = result.map(|r| crate::app::models::font_features::checked(&r, &draft.key)).unwrap_or_default();
            work.checked_on = Some(on);
            app.view.font_info.features.checked = Some(CheckedDraft { draft, diagnostics });
            app.view_changed();
        }
    }
    let work = &app.feature_work;
    if work.check.is_some() {
        return Some(POLL);
    }
    let (wanted, since) = work.seen.clone()?;
    if app.view.font_info.features.checked.as_ref().is_some_and(|c| c.draft == wanted.0) && work.checked_on.as_ref() == Some(&wanted.1) {
        return None;
    }
    let wait = CHECK_PAUSE - (now - since);
    if wait > 0.0 {
        return Some(wait.max(POLL));
    }
    start_check(app, wanted);
    app.feature_work.check.is_some().then_some(POLL)
}

/// What a check started now would read.
fn check_on(app: &GlyphCraftApp) -> Option<CheckOn> {
    let doc = app.session.active()?;
    Some(CheckOn {
        document: doc.id,
        revision: doc.revision,
        includes: app.session.includes_seen(doc).key,
        master: crate::shell::masters::current_master_id(&doc.font, app.view.tab()),
        glyph_data: app.session.glyph_data_of(doc).ok()?,
    })
}

/// Starts the check of `draft` against the active document as it is now, which `on` stands for.
fn start_check(app: &mut GlyphCraftApp, (draft, on): (FeatureDraft, CheckOn)) {
    let Some(doc) = app.session.active() else { return };
    let font = Arc::clone(&doc.font);
    let Ok(cx) = check_context(&app.session) else { return };
    let mut params = draft.key.with(&[("code", json!(draft.code))]);
    if let (Some(m), Some(obj)) = (on.master.clone(), params.as_object_mut()) {
        obj.insert("master".into(), Value::String(m));
    }
    let landing: Landing<Result<Value, String>> = Arc::default();
    let out = Arc::clone(&landing);
    let wake = app.window.clone();
    let job = move || {
        let result = run_check(&font, &cx, &params);
        if let Ok(mut slot) = out.lock() {
            *slot = Some(result);
        }
        if let Some(ctx) = wake {
            ctx.request_repaint();
        }
    };
    app.feature_work.check = Some(((draft, on), landing));
    crate::jobs::spawn(&app.host, "feature code check", job);
}

fn run_check(font: &glyphcraft_engine::model::Font, cx: &CheckContext, params: &Value) -> Result<Value, String> {
    glyphcraft_engine::guard::catch_panic(|| check_font(font, cx, params).map_err(|e| e.to_string()))
        .unwrap_or_else(|e| Err(format!("the check stopped: {e}")))
}

fn step_compile(app: &mut GlyphCraftApp, now: f64) -> Option<f64> {
    let active = app.session.active().map(|d| (d.id, reads(&app.session, d)));
    let shown = active.map(|(id, _)| id);
    if let Some((left, _)) = app.feature_work.asked.take_if(|(id, _)| shown != Some(*id)) {
        app.feature_work.owed.insert(left);
    }
    stop_unwanted(app);
    if let Some((key, token, landing)) = &app.feature_work.compile
        && let Some(result) = take(landing)
    {
        let (key, stopped) = (key.clone(), token.is_cancelled());
        app.feature_work.compile = None;
        // Of files that are too many to follow, and a compile was asked for meanwhile.
        let files = app.session.active().map(|d| app.session.includes_seen(d).key);
        let overtaken = result.as_ref().is_some_and(|made| Some(made.state.includes) != files);
        if active != Some((key.0, key.1)) || overtaken || (stopped && app.feature_work.asked.is_none()) {
            app.feature_work.owed.insert(key.0);
        } else if !stopped {
            land_compile(app, key, result);
        }
        if app.feature_work.asked.is_some() && !app.feature_work.owes(shown) {
            // The compile that landed, or was stopped, was of another master or another document.
            start_compile(app);
        }
    }
    if app.feature_work.compile.is_some() {
        return Some(POLL);
    }
    if !app.feature_work.owes(shown) {
        app.feature_work.still = None;
        match watch_last_compile(app, now) {
            // The document stood still long enough while it was in doubt.
            Ok(Some(since)) => app.feature_work.still = active.map(|active| (active, since)),
            Ok(None) => return None,
            Err(wait) => return Some(wait),
        }
    }
    let active = active?;
    let work = &mut app.feature_work;
    if work.still.as_ref().is_none_or(|(seen, _)| *seen != active) {
        work.still = Some((active, now));
    }
    let since = work.still.as_ref().map_or(now, |(_, at)| *at);
    let wait = CHECK_PAUSE - (now - since);
    if wait > 0.0 {
        return Some(wait.max(POLL));
    }
    work.still = None;
    start_compile(app);
    app.feature_work.compile.is_some().then_some(POLL)
}

/// Stops the compile under way when its result would be dropped: the document it read changed or is no longer the active
/// one, or the Compile button asked for another master.
fn stop_unwanted(app: &GlyphCraftApp) {
    let Some(((doc, read, master), token, _)) = &app.feature_work.compile else { return };
    let current = app.session.active().is_some_and(|d| d.id == *doc && reads(&app.session, d) == *read);
    let other = app.feature_work.asked.as_ref().is_some_and(|(d, m)| d == doc && m != master);
    if !current || other {
        token.cancel();
    }
}

/// Keeps the compile that landed on the revision it read: `font.features.compile` takes it and only maps the
/// diagnostics. A compile that failed has no result; the command then says why.
fn land_compile(app: &mut GlyphCraftApp, (doc, _, master): CompileKey, result: Option<AheadCompile>) {
    let params = match result {
        Some(compile) => {
            app.session.keep_ahead_compile(compile);
            json!({ "master": master, "targets": "all" })
        }
        // The command fails as the job did, before it checks the other targets here on the window's thread.
        None => json!({ "master": master }),
    };
    if app.feature_work.asked.as_ref().is_some_and(|(d, m)| *d == doc && *m == master) {
        app.feature_work.asked = None;
        if let Err(error) = app.apply_msg(Msg::run("font.features.compile", params)) {
            app.status = error;
        }
    } else {
        let _ = app.session.execute("font.features.compile", &params);
    }
    // The command may have been refused before it took it.
    app.session.drop_ahead_compile();
}

/// Starts the background compile of the active document: of the master the Compile button asked for, else of the
/// current one. Nothing waits for a compile that cannot start.
fn start_compile(app: &mut GlyphCraftApp) {
    let asked = app.feature_work.asked.take();
    let Some(doc) = app.session.active() else { return };
    let (id, revision, font) = (doc.id, doc.revision, Arc::clone(&doc.font));
    app.feature_work.owed.remove(&id);
    let asked_master = asked.filter(|(d, _)| *d == id).map(|(_, m)| m);
    let Some(master) = asked_master.clone().or_else(|| crate::shell::masters::current_master_id(&font, app.view.tab())) else { return };
    let Ok(cx) = check_context(&app.session) else { return };
    app.feature_work.asked = asked_master.map(|m| (id, m));
    let previous = app.session.feature_state_of(id);
    let builds = app.session.preview_builds();
    let landing: Landing<Option<AheadCompile>> = Arc::default();
    let out = Arc::clone(&landing);
    let wake = app.window.clone();
    let key: CompileKey = (id, reads(&app.session, doc), master);
    let job_master = key.2.clone();
    let token = Token::new();
    let stop = Arc::clone(&token);
    let job = move || {
        let compile = || compile_ahead(&font, id, revision, &job_master, &cx, previous, &builds, true);
        let result = glyphcraft_engine::guard::catch_panic(|| work::with(stop, None, compile));
        if let Ok(mut slot) = out.lock() {
            *slot = Some(result.ok().flatten());
        }
        if let Some(ctx) = wake {
            ctx.request_repaint();
        }
    };
    app.feature_work.compile = Some((key, token, landing));
    crate::jobs::spawn(&app.host, "feature code compile", job);
}

/// The build the expanded-code view shows: the one picked, else the current master, also when the one picked is gone.
pub fn expand_target(font: &Font, tab: &Tab, picked: Option<&ExpandTarget>) -> Option<ExpandTarget> {
    let there = picked.filter(|t| match t {
        ExpandTarget::Master(id) => font.masters.iter().any(|m| m.id == *id),
        ExpandTarget::Instance(at) => font.instances.get(*at).is_some_and(|i| i.kind.is_none()),
        ExpandTarget::Variable => true,
    });
    there.cloned().or_else(|| crate::shell::masters::current_master_id(font, tab).map(ExpandTarget::Master))
}

/// What the Features tab's expanded-code view needs, while it shows.
fn wanted_expansion(app: &GlyphCraftApp) -> Option<ExpandKey> {
    if app.view.font_info.tab != FontInfoTab::Features || !app.view.panel_shows(PanelId::FontInfo) {
        return None;
    }
    let shown = app.view.font_info.features.expanded.as_ref()?;
    let doc = app.session.active()?;
    Some((doc.id, reads(&app.session, doc), expand_target(&doc.font, app.view.tab(), shown.target.as_ref())?, shown.generated))
}

fn step_expand(app: &mut GlyphCraftApp, now: f64) -> Option<f64> {
    let wanted = wanted_expansion(app);
    if let Some((key, landing)) = &app.feature_work.expand
        && let Some(result) = take(landing)
    {
        let key = key.clone();
        app.feature_work.expand = None;
        if wanted.as_ref() == Some(&key) {
            app.view.font_info.features.expansion = Some(expansion(key, result));
            app.view_changed();
        }
    }
    let Some(wanted) = wanted else {
        app.feature_work.expand_seen = None;
        if app.view.font_info.features.expansion.take().is_some() {
            app.view_changed();
        }
        return None;
    };
    if app.feature_work.expand.is_some() {
        return Some(POLL);
    }
    let known = app.view.font_info.features.expansion.as_ref().map(|e| e.key.clone());
    if known.as_ref() == Some(&wanted) {
        return None;
    }
    let since = match &app.feature_work.expand_seen {
        Some((seen, since)) if *seen == wanted => *since,
        _ => {
            app.feature_work.expand_seen = Some((wanted.clone(), now));
            now
        }
    };
    // The build shown before waits until the document stands still.
    let wait = CHECK_PAUSE - (now - since);
    if known.is_some_and(|(doc, _, target, generated)| (doc, &target, generated) == (wanted.0, &wanted.2, wanted.3)) && wait > 0.0 {
        return Some(wait.max(POLL));
    }
    start_expand(app, wanted);
    app.feature_work.expand.is_some().then_some(POLL)
}

/// The expansion that `result`, `font.features.expandCode`'s answer, is.
fn expansion(key: ExpandKey, result: Result<Value, String>) -> Expansion {
    match result {
        Ok(reply) => Expansion {
            key,
            code: Arc::new(reply.get("code").and_then(Value::as_str).unwrap_or_default().to_string()),
            refused: crate::app::models::font_features::strings(reply.get("refused")),
            problem: None,
        },
        Err(problem) => Expansion { key, code: Arc::default(), refused: Vec::new(), problem: Some(problem) },
    }
}

/// Starts the expansion of `key`.
fn start_expand(app: &mut GlyphCraftApp, key: ExpandKey) {
    let Some(doc) = app.session.active() else { return };
    let font = Arc::clone(&doc.font);
    let Ok(cx) = check_context(&app.session) else { return };
    let landing: Landing<Result<Value, String>> = Arc::default();
    let out = Arc::clone(&landing);
    let wake = app.window.clone();
    let raw = json!({ "target": key.2.param(), "includeImplicit": key.3 });
    let job = move || {
        let result = glyphcraft_engine::guard::catch_panic(|| expand_font(&font, &cx, &raw).map_err(|e| e.to_string()))
            .unwrap_or_else(|e| Err(format!("the expansion stopped: {e}")));
        if let Ok(mut slot) = out.lock() {
            *slot = Some(result);
        }
        if let Some(ctx) = wake {
            ctx.request_repaint();
        }
    };
    app.feature_work.expand = Some((key, landing));
    crate::jobs::spawn(&app.host, "feature code expansion", job);
}

/// Font Info shows its Exports tab.
pub fn exports_tab_shows(app: &GlyphCraftApp) -> bool {
    app.view.font_info.tab == FontInfoTab::Exports && app.view.panel_shows(PanelId::FontInfo)
}

/// The one instance the Exports tab shows while Font Info shows that tab.
fn shown_instance(app: &GlyphCraftApp) -> Option<InstanceKey> {
    if !exports_tab_shows(app) {
        return None;
    }
    let doc = app.session.active()?;
    let selected = crate::app::models::font_exports::shown_exports(&app.view.font_info.exports.selected, doc.id, &doc.font);
    match selected.as_slice() {
        [one] => Some((doc.id, reads(&app.session, doc), *one)),
        _ => None,
    }
}

fn step_instance(app: &mut GlyphCraftApp, now: f64) -> Option<f64> {
    let wanted = shown_instance(app);
    if let Some((key, _, landing)) = &app.feature_work.instance
        && let Some(result) = take(landing)
    {
        let key = *key;
        let job = app.feature_work.instance.take();
        if let Some((_, mut params, _)) = job
            && wanted == Some(key)
        {
            if let Ok(reply) = result {
                crate::app::models::font_exports::place_problems(&mut params, &reply);
            }
            keep_problems(app, key, params);
        }
    }
    let Some(wanted) = wanted else {
        app.feature_work.shown = None;
        return None;
    };
    if app.feature_work.instance.is_some() {
        return Some(POLL);
    }
    let known = app.view.font_info.exports.problems.as_ref().map(|p| (p.doc, p.reads, p.instance));
    if known == Some(wanted) {
        return None;
    }
    let since = match app.feature_work.shown {
        Some((seen, since)) if seen == wanted => since,
        _ => {
            app.feature_work.shown = Some((wanted, now));
            now
        }
    };
    // An instance compiled before waits until the document stands still.
    let wait = CHECK_PAUSE - (now - since);
    if known.is_some_and(|(doc, _, instance)| (doc, instance) == (wanted.0, wanted.2)) && wait > 0.0 {
        return Some(wait.max(POLL));
    }
    start_instance(app, wanted);
    app.feature_work.instance.is_some().then_some(POLL)
}

/// The Exports tab shows `params`, what the compile of `key` found.
fn keep_problems(app: &mut GlyphCraftApp, (doc, reads, instance): InstanceKey, params: Vec<ParamProblem>) {
    let found = Some(InstanceProblems { doc, reads, instance, params });
    let before = app.view.font_info.exports.problems.as_ref().map(|p| &p.params);
    let changed = before != found.as_ref().map(|p| &p.params);
    app.view.font_info.exports.problems = found;
    if changed {
        app.view_changed();
    }
}

/// Starts the instance compile of `key`, when the instance has a feature-code parameter switched on.
fn start_instance(app: &mut GlyphCraftApp, key: InstanceKey) {
    let Some(doc) = app.session.active() else { return };
    let font = Arc::clone(&doc.font);
    let params = crate::app::models::font_exports::code_params(&font, key.2);
    if params.is_empty() {
        keep_problems(app, key, params);
        return;
    }
    let Ok(cx) = check_context(&app.session) else { return };
    let landing: Landing<Result<Value, String>> = Arc::default();
    let out = Arc::clone(&landing);
    let wake = app.window.clone();
    let instance = key.2;
    let job = move || {
        let raw = json!({ "instance": instance });
        let result = glyphcraft_engine::guard::catch_panic(|| compile_instance(&font, &cx, &raw).map_err(|e| e.to_string()));
        if let Ok(mut slot) = out.lock() {
            *slot = Some(result.unwrap_or_else(Err));
        }
        if let Some(ctx) = wake {
            ctx.request_repaint();
        }
    };
    app.feature_work.instance = Some((key, params, landing));
    crate::jobs::spawn(&app.host, "instance feature code compile", job);
}
