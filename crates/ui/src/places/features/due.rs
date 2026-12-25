//! Which entries the app writes are out of date: what Update would change or remove. Features the font has the
//! letters for and lacks are not counted, and a press does not add them: the person may have left them out. Update runs on a
//! copy of the font beside the window's work, once the letters, the kerning and the code rest for a moment. The font does not change.

use std::rc::Rc;
use std::sync::{Arc, Mutex};

use glyphcraft_engine::Session;
use glyphcraft_model::{Features, Font};
use glyphcraft_spacing::kerning::KernIndex;
use serde_json::{Value, json};

use crate::places::PlaceCx;
use crate::places::shared::doc::Doc;
use crate::places::shared::order::Order;
use crate::shell::font_info_tabs::EntryKind;

/// The command that brings them up to date, as one undo step.
pub const UPDATE: &str = "font.features.update";

/// The parameters of [`UPDATE`]: it does what [`Due::list`] says and no more.
pub fn params() -> Value {
    json!({ "add": false })
}

/// How long the font must rest before it is looked at, and how often to look for the end, in seconds.
const PAUSE: f64 = 0.8;
const LOOK: f64 = 0.1;
/// Most entries listed.
const MOST: usize = 1_000;

/// What the entries are written from. The letters count by their order, which stays the same while one is drawn on; both
/// are held, so that no other can come to their address.
#[derive(Clone)]
struct Of {
    document: u64,
    features: Arc<Features>,
    order: Rc<Order>,
    kerning: Option<Arc<KernIndex>>,
}

impl Of {
    fn new(doc: &Doc) -> Of {
        Of { document: doc.id, features: Arc::clone(&doc.font.features), order: Rc::clone(&doc.order), kerning: doc.kerning.clone() }
    }

    fn same(&self, other: &Of) -> bool {
        let kerning = match (&self.kerning, &other.kerning) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        self.document == other.document && Rc::ptr_eq(&self.order, &other.order) && kerning && Arc::ptr_eq(&self.features, &other.features)
    }
}

type Entries = Vec<(EntryKind, String)>;
type Landing = Arc<Mutex<Option<Entries>>>;

/// The last look, and the one under way.
#[derive(Default)]
pub struct Due {
    since: Option<(Of, f64)>,
    running: Option<(Of, Landing)>,
    done: Option<(Of, Entries)>,
}

impl Due {
    /// Follows the font. Returns how many seconds until a pass should look again; `None` when all is known.
    pub fn step(&mut self, cx: &mut PlaceCx<'_>) -> Option<f64> {
        let now = Of::new(&cx.view.doc);
        if let Some((of, landing)) = self.running.take() {
            // A job the host could not run is gone without a result. Asked first: a job ends after it left one.
            let gone = Arc::strong_count(&landing) == 1;
            let landed = landing.lock().ok().and_then(|mut out| out.take());
            match landed {
                Some(list) => self.done = Some((of, list)),
                None if gone => self.done = Some((of, Vec::new())),
                None => self.running = Some((of, landing)),
            }
        }
        if self.done.as_ref().is_some_and(|(of, _)| of.document != now.document) {
            self.done = None;
        }
        if self.done.as_ref().is_some_and(|(of, _)| of.same(&now)) {
            return None;
        }
        if self.running.is_some() {
            return Some(LOOK);
        }
        // Nothing in the font is written by the app, so nothing can be out of date.
        let features = &cx.view.doc.font.features;
        if !features.prefixes.iter().chain(&features.classes).chain(&features.features).any(|e| e.automatic) {
            self.done = Some((now, Vec::new()));
            return None;
        }
        let time = cx.now();
        let since = match &self.since {
            Some((of, since)) if of.same(&now) => *since,
            _ => {
                self.since = Some((now.clone(), time));
                time
            }
        };
        // A change that is open rests when it is an undo step.
        let left = if cx.changing() { PAUSE } else { PAUSE - (time - since) };
        if left > 0.0 {
            return Some(left.max(LOOK));
        }
        let landing = Landing::default();
        begin(Arc::clone(&landing), cx);
        self.running = Some((now, landing));
        Some(LOOK)
    }

    /// What is out of date, as of the last look.
    pub fn list(&self) -> &[(EntryKind, String)] {
        self.done.as_ref().map(|(_, list)| list.as_slice()).unwrap_or_default()
    }

    /// Whether the code of the feature `tag` is one of those.
    pub fn feature(&self, tag: &str) -> bool {
        self.list().iter().any(|(kind, name)| *kind == EntryKind::Feature && name.trim() == tag)
    }
}

fn begin(landing: Landing, cx: &mut PlaceCx<'_>) {
    let font = Arc::clone(&cx.view.doc.font);
    let app = cx.old_window();
    let path = app.session.active().and_then(|d| d.path.clone());
    let wake = app.window.clone();
    let job = move || {
        let list = glyphcraft_engine::guard::catch_panic(|| look(&font, path)).unwrap_or_default();
        if let Ok(mut out) = landing.lock() {
            *out = Some(list);
        }
        drop(landing);
        if let Some(ctx) = wake {
            ctx.request_repaint();
        }
    };
    app.control.own_scope().run(|| crate::jobs::spawn(&app.host, "features out of date", job));
}

/// What Update says it did to a copy of `font`; nothing when it is refused.
fn look(font: &Arc<Font>, path: Option<std::path::PathBuf>) -> Entries {
    let mut session = Session::new();
    let reply = session.add_document(Font::clone(font), path).and_then(|()| session.execute(UPDATE, &params()));
    reply.map(|reply| entries(&reply)).unwrap_or_default()
}

fn entries(reply: &Value) -> Entries {
    let of = |key: &str| reply.get(key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let all = of("added").iter().chain(of("updated")).chain(of("removed"));
    let one = |v: &Value| {
        let kind = v.get("kind").and_then(Value::as_str)?;
        Some((EntryKind::from_name(kind)?, v.get("name")?.as_str()?.to_string()))
    };
    all.take(MOST).filter_map(one).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_update_adds_changes_and_removes_is_due() {
        let reply = json!({
            "added": [{"kind": "feature", "name": "liga"}], "updated": [{"kind": "class", "name": "Uppercase"}],
            "removed": [{"kind": "feature", "name": "smcp"}, {"kind": "other", "name": "x"}], "notGenerated": [{"name": "frac"}],
        });
        let names: Vec<String> = entries(&reply).into_iter().map(|(_, name)| name).collect();
        assert_eq!(names, ["liga", "Uppercase", "smcp"]);
    }
}
