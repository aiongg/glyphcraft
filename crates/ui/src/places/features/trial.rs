//! Trying a rule before it is kept: the command runs on a copy of the font beside the window's work, and preview fonts
//! are built from what it gives. The font itself does not change, and what the command says is what keeping the rule
//! will say.

use std::rc::Rc;
use std::sync::{Arc, Mutex};

use glyphcraft_engine::Session;
use glyphcraft_engine::compile::Options;
use glyphcraft_engine::feature_state::build_previews;
use glyphcraft_engine::preview_shapers::shaper_of;
use glyphcraft_model::Font;
use glyphcraft_textlayout::PreviewShaper;
use serde_json::Value;

use crate::app::models::text_preview::shaping::build_options;
use crate::places::PlaceCx;
use crate::places::proof::set::Setting;
use crate::places::shared::store::WeightKey;

/// How long the rule must stay as it is before it is tried, and how often to look for the end, in seconds.
const PAUSE: f64 = 0.25;
const LOOK: f64 = 0.04;
/// The least part of a drawing in a weight that counts, and most drawings a trial builds.
const LEAST: f64 = 1e-4;
const MAX_MASTERS: usize = 8;

/// What is tried, on which font, at which weight.
#[derive(Clone, Debug, PartialEq)]
pub struct Want {
    /// The document, its revision and the files its feature code includes.
    pub doc: (u64, u64, u64),
    pub weight: WeightKey,
    pub command: &'static str,
    pub params: Value,
}

/// What came of it.
#[derive(Clone)]
pub struct Tried {
    /// The warnings of the engine, or why it refuses the rule.
    pub said: Result<Vec<String>, String>,
    /// The preview font with the rule, for each drawing of the weight with its part in it.
    by: Vec<(String, f64, Arc<PreviewShaper>)>,
}

type Landing = Arc<Mutex<Option<Tried>>>;

/// The last trial, and the one under way.
#[derive(Default)]
pub struct Trials {
    since: Option<(Want, f64)>,
    running: Option<(Want, Landing)>,
    done: Option<(Want, Rc<Tried>)>,
}

impl Trials {
    /// Tries `want` once it stays the same for a moment. Returns how many seconds until a pass should look again.
    pub fn step(&mut self, want: &Want, cx: &mut PlaceCx<'_>) -> Option<f64> {
        let landed = self.running.as_ref().and_then(|(_, landing)| landing.lock().ok().and_then(|mut out| out.take()));
        if let Some(tried) = landed
            && let Some((what, _)) = self.running.take()
        {
            self.done = Some((what, Rc::new(tried)));
        }
        if self.done.as_ref().is_some_and(|(done, _)| done == want) {
            return None;
        }
        // One at a time: the newest wish begins when the one before it ends.
        if self.running.is_some() {
            return Some(LOOK);
        }
        let now = cx.now();
        let since = match &self.since {
            Some((what, since)) if what == want => *since,
            _ => {
                self.since = Some((want.clone(), now));
                now
            }
        };
        let left = PAUSE - (now - since);
        if left > 0.0 {
            return Some(left.max(LOOK));
        }
        let landing = Landing::default();
        begin(want.clone(), Arc::clone(&landing), cx)?;
        self.running = Some((want.clone(), landing));
        Some(LOOK)
    }

    /// What came of `want`; `None` while it is not known.
    pub fn of(&self, want: &Want) -> Option<&Rc<Tried>> {
        self.done.as_ref().filter(|(done, _)| done == want).map(|(_, tried)| tried)
    }

    pub fn forget(&mut self) {
        self.since = None;
        self.done = None;
    }
}

impl Tried {
    /// What a text is set with to show the rule; `None` when the rule was refused or no preview font came of it.
    pub fn setting(&self, now: &Setting) -> Option<Setting> {
        let found = self.said.is_ok() && self.by.iter().any(|(id, ..)| *id == now.master);
        found.then(|| Setting {
            weight: now.weight.clone(),
            master: now.master.clone(),
            by: self.by.clone(),
            whole: self.by.len() == now.by.len(),
            error: None,
            wake: None,
        })
    }
}

fn begin(want: Want, landing: Landing, cx: &mut PlaceCx<'_>) -> Option<()> {
    let weight = cx.view.doc.weights.iter().find(|weight| WeightKey::of(weight) == want.weight)?;
    let masters: Vec<(String, f64)> = weight.blend.iter().filter(|(_, part)| part.abs() > LEAST).take(MAX_MASTERS).cloned().collect();
    let font = Arc::clone(&cx.view.doc.font);
    let app = cx.old_window();
    let mut options = build_options(&app.session);
    options.automatic = options.automatic.aside();
    let path = app.session.active().and_then(|d| d.path.clone());
    let job = move || {
        let tried = glyphcraft_engine::guard::catch_panic(|| run(&font, path, &want, &masters, &options));
        let tried = tried.unwrap_or_else(|e| Tried { said: Err(e.to_string()), by: Vec::new() });
        if let Ok(mut out) = landing.lock() {
            *out = Some(tried);
        }
    };
    crate::control::OWN.run(|| crate::jobs::spawn(&app.host, "feature rule trial", job));
    Some(())
}

fn run(font: &Arc<Font>, path: Option<std::path::PathBuf>, want: &Want, masters: &[(String, f64)], options: &Options) -> Tried {
    let mut session = Session::new();
    let reply = session.add_document(Font::clone(font), path).and_then(|()| session.execute(want.command, &want.params));
    let reply = match reply {
        Ok(reply) => reply,
        Err(e) => return Tried { said: Err(e.to_string()), by: Vec::new() },
    };
    let warnings = warnings(&reply);
    let Ok(changed) = session.font() else { return Tried { said: Ok(warnings), by: Vec::new() } };
    let mut changed = Font::clone(changed);
    // A feature that is switched off shows its rules here too.
    let index = reply.get("entry").and_then(|e| e.get("index")).and_then(Value::as_u64).and_then(|i| usize::try_from(i).ok());
    let is_feature = reply.get("entry").and_then(|e| e.get("kind")).and_then(Value::as_str) == Some("feature");
    if let Some(index) = index.filter(|_| is_feature)
        && let Some(entry) = Arc::make_mut(&mut changed.features).features.get_mut(index)
    {
        entry.disabled = false;
    }
    let mut by = Vec::with_capacity(masters.len());
    for (master, part) in masters {
        let built = build_previews(&changed, master, options).ok().and_then(|b| shaper_of(&b.full).ok());
        if let Some(shaper) = built {
            by.push((master.clone(), *part, shaper));
        }
    }
    Tried { said: Ok(warnings), by }
}

/// The warnings in the reply of a command that wrote a rule.
pub fn warnings(reply: &Value) -> Vec<String> {
    let list = reply.get("warnings").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    list.iter().filter_map(Value::as_str).map(str::to_string).collect()
}
