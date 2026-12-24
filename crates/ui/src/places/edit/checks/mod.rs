//! The panel Checks: what is wrong in the font, by the place that repairs it, and the sign at the held letter while one
//! draws.
//!
//! | Module | Holds |
//! |---|---|
//! | [`found`] | a run of the checks and its answer, sorted for the list |
//! | [`list`] | what shows: the head, the groups, the letters |
//!
//! The checks run on a copy of the font on a thread of their own (`release::work`), again when the font stood still for
//! a moment, and examine only the drawings that changed ([`glyphcraft_engine::AuditMemory`]). The whole font is looked at
//! while the list shows; the sign asks for the held letter alone. Those that need the finished files compile them, so
//! they run when one asks, and in Release.
//!
//! A run away from the document leaves the one the engine keeps for commands and agents alone. So a repair names its
//! checks and letters instead of results, and finds them again in the font as it is then.

pub mod found;
mod list;

use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use egui::{Context, Pos2, Rect, StrokeKind, Ui, pos2, vec2};
use glyphcraft_engine::Session;
use serde_json::{Value, json};

use self::found::{About, Found, Kind, KindKey, Profiles, Repair, Scope};
use self::list::{List, ListKey, Row};
use crate::places::PlaceCx;
use crate::places::kit::{self, Icon};
use crate::places::release::work::{Checked, Desk};
use crate::places::tokens::{Look, gap};
use crate::shell::font_audit::reveal::font_info_tab;
use crate::shell::font_audit::run::Severity;

craft::ui::words! {
    /// The words of the panel Checks.
    pub struct ChecksWords {
        /// Which set of checks runs: what the font is for.
        profile: "glyphcraftChecks.profile" = "Font for";
        outlines: "glyphcraftChecks.outlines" = "Outlines";
        opentype: "glyphcraftChecks.opentype" = "OpenType";
        universal: "glyphcraftChecks.universal" = "Universal";
        strict: "glyphcraftChecks.strict" = "Strict";
        legibility: "glyphcraftChecks.legibility" = "Vehicles";
        /// Whether the list is about the font or the held letter.
        font: "glyphcraftChecks.font" = "Font";
        letter: "glyphcraftChecks.letter" = "Letter";
        more: "glyphcraftChecks.more" = "List of checks";
        show_ignored: "glyphcraftChecks.showIgnored" = "Show ignored";
        everything: "glyphcraftChecks.everything" = "Everything";
        warnings: "glyphcraftChecks.warnings" = "Warnings and faults";
        faults_only: "glyphcraftChecks.faultsOnly" = "Only faults";
        check_files: "glyphcraftChecks.checkFiles" = "Check the files";
        edit_profile: "glyphcraftChecks.editProfile" = "Choose checks…";
        report: "glyphcraftChecks.report" = "Audit report…";
        /// Before a number.
        fix: "glyphcraftChecks.fix" = "Fix";
        fix_all: "glyphcraftChecks.fixAll" = "Fix all";
        nothing_fixed: "glyphcraftChecks.nothingFixed" = "Nothing could be fixed";
        ignore: "glyphcraftChecks.ignore" = "Ignore";
        ignore_all: "glyphcraftChecks.ignoreAll" = "Ignore all";
        unignore: "glyphcraftChecks.unignore" = "Stop ignoring";
        unignore_all: "glyphcraftChecks.unignoreAll" = "Stop ignoring all";
        go: "glyphcraftChecks.go" = "Go there";
        show_letters: "glyphcraftChecks.showLetters" = "Show in Glyphs";
        /// In place of the list.
        none: "glyphcraftChecks.none" = "No faults";
        /// The sign at the held letter.
        faults: "glyphcraftChecks.faults" = "Faults";
        /// The places, as the heads of the list.
        drawing: "glyphcraftChecks.drawing" = "Drawing";
        spacing: "glyphcraftChecks.spacing" = "Spacing";
        kerning: "glyphcraftChecks.kerning" = "Kerning";
        marks: "glyphcraftChecks.marks" = "Marks";
        features: "glyphcraftChecks.features" = "Features";
        weights: "glyphcraftChecks.weights" = "Weights";
        letters: "glyphcraftChecks.letters" = "Letters";
        files: "glyphcraftChecks.files" = "Names and files";
        /// What makes no file wrong: overlaps, points off the grid, near misses, taste.
        details: "glyphcraftChecks.details" = "Details";
        /// Some of the font files could not be made, so nothing is known of them.
        unmade: "glyphcraftChecks.unmade" = "Files not checked";
        /// Leads to the page Files, which says what stops them and has the repair.
        stops: "glyphcraftChecks.stops" = "What stops the files";
        /// From the audit report to the list.
        back: "glyphcraftChecks.back" = "Back";
    }
}

/// The answer to a repair ([`Checks::answer`]).
pub const FIXED: &str = "checks.fixed";
/// How long a letter stays pale after its repair, at least, in seconds: until the font has changed.
const PALE: f64 = 0.6;
/// Passes a letter that is gone to has to show before its points are selected, and the most one waits for it.
const SETTLED: u8 = 3;
const PATIENCE: u8 = 60;

/// A font at a revision.
type At = (u64, u64);
type Answer = Result<Found, String>;

/// A letter whose fault was repaired or ignored, until the next run says what is left.
struct Wait {
    check: String,
    about: About,
    /// `None`: every one of its kind.
    name: Option<Arc<str>>,
    since: f64,
}

/// The points of a fault one goes to, until its letter shows.
struct Wanted {
    font: At,
    glyph: Arc<str>,
    master: String,
    layer: String,
    points: Vec<[usize; 2]>,
    passes: u8,
    there: u8,
}

/// The sum the sign shows, and what it is of.
struct Counted {
    font: At,
    whole: bool,
    glyph: Arc<str>,
    count: usize,
    worst: Severity,
}

/// What a press in the list asks for.
enum Act {
    Go(Arc<Kind>, Option<usize>),
    /// All of a kind, or the letters named.
    Fix(Arc<Kind>, Option<Vec<usize>>),
    /// Every fault the list shows that can be repaired without changing how a letter looks; the details stay.
    FixSafe,
    Ignore(Arc<Kind>, Option<usize>),
    Unignore(Arc<Kind>, Option<usize>),
    /// The letters of a kind, in Glyphs.
    Letters(Arc<Kind>),
    Open(KindKey),
    /// The audit report, where the list is.
    Report,
    /// What stops the files, in Release.
    Files,
}

/// The checks of one place.
#[derive(Default)]
pub struct Checks {
    whole: Checked<At, Answer>,
    /// The held letter, while the list does not show.
    held: Checked<(u64, u64, Arc<str>), Answer>,
    files: Checked<At, Answer>,
    /// The font whose files somebody asked to be checked.
    asked: Option<At>,
    /// The audit report shows in place of the list, in Release.
    report: bool,
    /// Only the held letter.
    here: bool,
    ignored: bool,
    least: Severity,
    list: Option<(ListKey, Rc<List>)>,
    /// The sets of checks to choose from, of the font as it was then.
    profiles: Option<(At, Profiles)>,
    /// The kinds that show all their letters.
    open: HashSet<KindKey>,
    /// How high a kind stands, so that those out of sight are not drawn, and the width and the list it was at.
    heights: HashMap<KindKey, f32>,
    laid: Option<(f32, ListKey)>,
    waits: Vec<Wait>,
    wanted: Option<Wanted>,
    counted: Option<Counted>,
    /// The pass the list showed in last.
    shown: Option<u64>,
    /// What is said when a repair changed nothing, in the language of the window.
    nothing: String,
}

fn now(cx: &PlaceCx<'_>) -> At {
    (cx.view.doc.id, cx.view.doc.revision)
}

/// The answer about the font `id`, which may be of an earlier revision.
fn known(of: &Checked<At, Answer>, id: u64) -> Option<(&At, &Found)> {
    of.known().filter(|(at, _)| at.0 == id).and_then(|(at, found)| Some((at, found.as_ref().ok()?)))
}

impl Checks {
    /// Has the whole font looked at again when it changed. `files`: also what would be written.
    pub fn keep(&mut self, ctx: &Context, cx: &mut PlaceCx<'_>, files: bool) {
        if cx.changing() {
            return;
        }
        let at = now(cx);
        let memory = known(&self.whole, at.0).and_then(|(_, found)| found.memory.clone());
        self.whole.keep(cx, ctx, &at, "checks", move |session: &mut Session, desk: &Desk| found::look(session, desk, &Scope::Source, memory));
        if files {
            self.asked = Some(at);
        }
        self.asked = self.asked.filter(|asked| asked.0 == at.0);
        if let Some(asked) = self.asked {
            self.files
                .keep(cx, ctx, &asked, "checks of the files", |session: &mut Session, desk: &Desk| found::look(session, desk, &Scope::Files, None));
        }
        let (fresh, time) = (self.whole.fresh(&at), cx.now());
        self.waits.retain(|wait| !fresh || time - wait.since < PALE);
        if fresh && !self.waits.is_empty() {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(PALE));
        }
    }

    /// The sets of checks one can choose from, and the font's own, which is known before any check ran.
    fn profiles(&mut self, cx: &mut PlaceCx<'_>) -> Profiles {
        let at = now(cx);
        if let Some((of, profiles)) = &self.profiles
            && *of == at
        {
            return profiles.clone();
        }
        let profiles = cx.query("audit.profile.list", &json!({})).map(|list| Profiles::read(&list)).unwrap_or_default();
        self.profiles = Some((at, profiles.clone()));
        profiles
    }

    /// How many faults the font has, without the details; `None` before the first look.
    pub fn count(&self, cx: &PlaceCx<'_>) -> Option<usize> {
        let id = cx.view.doc.id;
        let of = |found: &Found| found.kinds.iter().filter(|kind| kind.fault()).map(|kind| kind.count).sum::<usize>();
        let (_, whole) = known(&self.whole, id)?;
        Some(of(whole) + known(&self.files, id).map_or(0, |(_, files)| of(files)))
    }

    /// Why some files could not be checked, as far as they were asked for.
    fn unmade(&self, cx: &PlaceCx<'_>) -> &[String] {
        known(&self.files, cx.view.doc.id).map(|(_, found)| found.unmade.as_slice()).unwrap_or_default()
    }

    /// The list as it shows, made once for each answer and choice.
    fn list(&mut self, cx: &PlaceCx<'_>) -> (ListKey, Rc<List>) {
        let id = cx.view.doc.id;
        let (whole, files) = (known(&self.whole, id), known(&self.files, id));
        let key = ListKey {
            whole: whole.map(|(at, _)| *at),
            files: files.map(|(at, _)| *at),
            here: self.here.then(|| Arc::clone(&cx.focus.glyph)),
            ignored: self.ignored,
            least: self.least,
        };
        if let Some((of, list)) = &self.list
            && *of == key
        {
            return (key, Rc::clone(list));
        }
        let kinds = [whole, files].into_iter().flatten().flat_map(|(_, found)| &found.kinds);
        let list = Rc::new(List::of(kinds, &key));
        self.list = Some((key.clone(), Rc::clone(&list)));
        (key, list)
    }

    fn waits(&self, kind: &Kind, name: Option<&Arc<str>>) -> bool {
        let of = |wait: &Wait| wait.about == kind.about && wait.check == kind.check;
        self.waits.iter().any(|wait| of(wait) && (wait.name.is_none() || wait.name.as_ref() == name))
    }

    fn wait(&mut self, kind: &Kind, name: Option<Arc<str>>, cx: &PlaceCx<'_>) {
        self.waits.push(Wait { check: kind.check.clone(), about: kind.about, name, since: cx.now() });
    }

    fn act(&mut self, act: Act, list: &List, cx: &mut PlaceCx<'_>) {
        match act {
            Act::Go(kind, letter) => self.go(&kind, letter, cx),
            Act::Fix(kind, letters) => {
                let mut params = json!({ "checks": [kind.check], "safeOnly": false });
                if let Some(letters) = letters.filter(|_| kind.about == About::Letters) {
                    let names: Vec<Arc<str>> = letters
                        .iter()
                        .filter_map(|i| kind.letters.get(*i))
                        .filter(|letter| letter.fixable > 0 && !letter.ignored)
                        .map(|letter| Arc::clone(&letter.name))
                        .collect();
                    if let Some(o) = params.as_object_mut() {
                        o.insert("glyphs".into(), json!(names.iter().map(|name| &**name).collect::<Vec<&str>>()));
                    }
                    for name in names {
                        self.wait(&kind, Some(name), cx);
                    }
                } else {
                    self.wait(&kind, None, cx);
                }
                cx.ask(FIXED, "audit.fix", params);
            }
            Act::FixSafe => {
                let rows: Vec<&Row> = list.rows().filter(|row| row.safe > 0).collect();
                let checks: BTreeSet<&str> = rows.iter().map(|row| row.kind.check.as_str()).collect();
                let mut params = json!({ "checks": checks, "safeOnly": true });
                // A fault of the font is found only when every letter is looked at.
                if rows.iter().all(|row| row.kind.about == About::Letters)
                    && let Some(o) = params.as_object_mut()
                {
                    let letters = rows.iter().flat_map(|row| row.letters.iter().filter_map(move |i| row.kind.letters.get(*i)));
                    let names: BTreeSet<&str> = letters.filter(|letter| letter.safe > 0 && !letter.ignored).map(|letter| &*letter.name).collect();
                    o.insert("glyphs".into(), json!(names));
                }
                cx.ask(FIXED, "audit.fix", params);
            }
            Act::Ignore(kind, letter) => {
                let name = letter.and_then(|i| kind.letters.get(i)).map(|letter| Arc::clone(&letter.name));
                let mut params = json!({ "check": kind.check });
                if let (Some(name), Some(o)) = (&name, params.as_object_mut()) {
                    o.insert("glyph".into(), json!(&**name));
                }
                self.wait(&kind, name, cx);
                cx.run("audit.ignoreIssue", params);
            }
            Act::Unignore(kind, letter) => {
                let name = letter.and_then(|i| kind.letters.get(i)).map(|letter| Arc::clone(&letter.name));
                // One that was ignored with all of its kind has no entry of its own.
                let entries = cx.query("audit.listIgnored", &json!({})).unwrap_or_default();
                let own = |name: &Arc<str>| {
                    let list = entries.get("entries").and_then(Value::as_array).into_iter().flatten();
                    let text = |entry: &Value, key: &str| entry.get(key).and_then(Value::as_str).map(str::to_string);
                    list.into_iter().any(|e| text(e, "check").as_deref() == Some(kind.check.as_str()) && text(e, "glyph").as_deref() == Some(&**name))
                };
                let params = match name.filter(|name| own(name)) {
                    Some(name) => json!({ "check": kind.check, "glyph": &*name }),
                    None => json!({ "check": kind.check }),
                };
                cx.run("audit.unignoreIssue", params);
            }
            Act::Letters(kind) => show_letters(&kind, cx),
            Act::Report => self.report = true,
            Act::Files => cx.go("release", json!({ "page": "files" })),
            Act::Open(key) => {
                self.heights.remove(&key);
                if !self.open.remove(&key) {
                    self.open.insert(key);
                }
            }
        }
    }

    /// Goes to the place that repairs a fault, with its letter held at the weight it was found in.
    fn go(&mut self, kind: &Kind, letter: Option<usize>, cx: &mut PlaceCx<'_>) {
        let letter = letter.and_then(|i| kind.letters.get(i));
        let there = |name: &str| cx.view.doc.font.glyph(name).is_some();
        let name = letter.map(|letter| Arc::clone(&letter.name)).filter(|name| there(name));
        let master = letter.and_then(|letter| letter.master.clone());
        let weight = master.as_ref().and_then(|id| cx.view.doc.weights.iter().position(|w| w.drawn.as_ref() == Some(id)));
        if let Some(weight) = weight {
            cx.hold_weight(weight);
        }
        match (kind.repair, &name) {
            (Repair::Drawing, Some(name)) => {
                self.want(name, letter, master, cx);
                cx.go("edit", json!({ "tool": "select", "glyph": &**name }));
            }
            (Repair::Spacing, Some(name)) => cx.go("edit", json!({ "tool": "space", "glyph": &**name })),
            (Repair::Kerning, _) => {
                let pair = letter.and_then(|letter| Some([&*letter.name, &**letter.second.as_ref()?]));
                cx.go("edit", pair.map_or_else(|| json!({ "tool": "kern" }), |pair| json!({ "tool": "kern", "pair": pair })));
            }
            (repair, name) => {
                if let Some(name) = name {
                    cx.hold(name);
                }
                match repair {
                    Repair::Marks => cx.go("marks", if name.is_some() { json!({ "page": "one" }) } else { json!({}) }),
                    Repair::Features => cx.go("features", json!({})),
                    Repair::Weights => cx.go("weights", json!({ "view": if name.is_some() { "letter" } else { "styles" } })),
                    Repair::Letters if name.is_some() => show_letters(kind, cx),
                    Repair::Letters => cx.go("glyphs", json!({})),
                    _ => {
                        let field = kind.field.as_deref().unwrap_or_default();
                        cx.fire(CommandRef::with_params("font.info", json!({ "tab": font_info_tab(field), "field": field })));
                    }
                }
            }
        }
    }

    /// Remembers the points of a fault, when they are still those of the drawing that will show.
    fn want(&mut self, name: &Arc<str>, letter: Option<&found::Letter>, master: Option<String>, cx: &PlaceCx<'_>) {
        let font = now(cx);
        self.wanted = None;
        let (Some(letter), Some(master)) = (letter, master) else { return };
        let Some(layer) = letter.layer.clone().filter(|_| !letter.points.is_empty() && self.whole.fresh(&font)) else { return };
        let glyph = cx.view.doc.font.glyph(name);
        if glyph.is_some_and(|glyph| glyph.layers.iter().any(|l| l.id == layer && l.is_master_layer() && l.master == master)) {
            self.wanted = Some(Wanted { font, glyph: Arc::clone(name), master, layer, points: letter.points.clone(), passes: 0, there: 0 });
        }
    }

    /// Selects the points of the fault one went to, once its letter is open for drawing (`draws`). Called in every pass.
    pub fn arrive(&mut self, ctx: &Context, draws: bool, cx: &mut PlaceCx<'_>) {
        let Some(mut wanted) = self.wanted.take() else { return };
        if wanted.font != now(cx) || wanted.passes > PATIENCE {
            return;
        }
        let drawn = cx.view.weight().and_then(|weight| weight.drawn.as_ref());
        let there = draws && cx.focus.glyph == wanted.glyph && drawn == Some(&wanted.master);
        wanted.passes += 1;
        wanted.there += u8::from(there);
        if wanted.there < SETTLED {
            self.wanted = Some(wanted);
            ctx.request_repaint();
            return;
        }
        cx.run("selection.set", json!({ "glyph": &*wanted.glyph, "layer": wanted.layer, "points": wanted.points, "shapes": [] }));
    }

    /// The answer to [`FIXED`]. A refusal shows by itself.
    pub fn answer(&mut self, out: &Result<Value, String>, cx: &mut PlaceCx<'_>) {
        let nothing = out.as_ref().is_ok_and(|out| out.get("applied").and_then(Value::as_array).is_none_or(Vec::is_empty));
        if out.is_err() || nothing {
            self.waits.clear();
        }
        if nothing {
            cx.say(self.nothing.clone());
        }
    }

    /// How many faults the letter `glyph` has of those one repairs in it, and the worst. Details don't count.
    fn of_letter(&mut self, glyph: &Arc<str>, listed: bool, cx: &PlaceCx<'_>) -> Option<(usize, Severity)> {
        let id = cx.view.doc.id;
        let whole = known(&self.whole, id).filter(|_| listed || self.whole.fresh(&now(cx)));
        let held = || self.held.known().filter(|((doc, _, name), _)| *doc == id && name == glyph);
        let (font, found) = match whole {
            Some((at, found)) => (*at, found),
            None => held().and_then(|((doc, revision, _), found)| Some(((*doc, *revision), found.as_ref().ok()?)))?,
        };
        let whole = whole.is_some();
        if let Some(c) = self.counted.as_ref().filter(|c| c.font == font && c.whole == whole && c.glyph == *glyph) {
            return Some((c.count, c.worst));
        }
        let (mut count, mut worst) = (0, Severity::Info);
        for kind in found.kinds.iter().filter(|kind| kind.fault() && kind.repair.while_drawing() && kind.about == About::Letters) {
            for letter in kind.letters.iter().filter(|l| l.name == *glyph && !l.ignored) {
                count += letter.count;
                worst = worst.max(letter.worst);
            }
        }
        self.counted = Some(Counted { font, whole, glyph: Arc::clone(glyph), count, worst });
        Some((count, worst))
    }

    /// The sign at the held letter: how many faults it has. It stands at `corner`, as far as `room` shows it. A press
    /// opens the list at this letter.
    pub fn sign(&mut self, ui: &Ui, corner: Pos2, room: Rect, cx: &mut PlaceCx<'_>) {
        let glyph = Arc::clone(&cx.focus.glyph);
        let pass = ui.ctx().cumulative_pass_nr();
        let listed = self.shown.is_some_and(|shown| pass.saturating_sub(shown) <= 1);
        if !listed && !cx.changing() && cx.view.doc.font.glyph(&glyph).is_some() {
            let at = now(cx);
            let scope = Scope::Letter(Arc::clone(&glyph));
            let key = (at.0, at.1, Arc::clone(&glyph));
            if !self.whole.fresh(&at) {
                self.held.keep(cx, ui.ctx(), &key, "checks of a letter", move |session: &mut Session, desk: &Desk| {
                    found::look(session, desk, &scope, None)
                });
            }
        }
        let Some((count, worst)) = self.of_letter(&glyph, listed, cx).filter(|(count, _)| *count > 0) else { return };
        let words = Env::of(ui).words::<ChecksWords>();
        let look = Look::of(ui);
        let text = count.to_string();
        let size = kit::badge_size(ui, &text);
        let inner = room.shrink2(size / 2.0 + vec2(gap::S, gap::S));
        if !inner.is_positive() {
            return;
        }
        let rect = Rect::from_center_size(inner.clamp(pos2(corner.x - size.x / 2.0, corner.y - size.y / 2.0)), size);
        // The numbers under the letter stand at the same corner.
        let rect = kit::text::above(ui.ctx(), cx.slot, rect);
        let response = kit::press(ui, rect, cx.slot.with("checks.sign"), &format!("{}: {text}", words.faults.as_str()), true);
        ui.painter().rect(rect, look.radius, look.paper, look.control_edge(response.hovered()), StrokeKind::Inside);
        kit::controls::focus_ring(ui, &response, rect, look);
        kit::mark(ui, pos2(rect.left() + gap::XS + 2.0, rect.center().y), Icon::Warning, &text, tint(look, worst));
        if response.on_hover_text(words.faults.as_str()).clicked() {
            self.here = true;
            cx.run("audit.showPanel", json!({ "visible": true }));
        }
    }
}

/// The colour of a sign for something as bad as this.
fn tint(look: &Look, worst: Severity) -> egui::Color32 {
    match worst {
        Severity::Fail => look.bad,
        Severity::Warn => look.warn,
        Severity::Info => look.quiet,
    }
}

/// Shows the letters of a kind in Glyphs.
fn show_letters(kind: &Kind, cx: &mut PlaceCx<'_>) {
    let names: Vec<&str> = kind.letters.iter().filter(|letter| !letter.ignored).map(|letter| &*letter.name).collect();
    cx.go("glyphs", json!({ "show": { "title": kind.label, "names": names } }));
}

#[cfg(test)]
mod tests;
