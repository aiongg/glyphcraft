//! The glyphs of the features the font is ready for, and of those that are not exported: a few for the picture in the
//! list, and how many there are. The first are added to a copy of the font beside the window's work, and their rules say
//! it. The font does not change.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use glyphcraft_engine::Session;
use glyphcraft_model::Font;
use serde_json::{Value, json};

use super::book::Rule;
use super::due::UPDATE;
use crate::places::PlaceCx;

/// Rules read of a feature, and glyphs kept of it.
const RULES: usize = 1_000;
const FEW: usize = 3;

/// What a feature puts in the place of other glyphs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Forms {
    pub few: Vec<Arc<str>>,
    pub count: usize,
}

type Found = HashMap<String, Forms>;
type Landing = Arc<Mutex<Option<Found>>>;

#[derive(Default)]
pub struct Suggested {
    running: Option<Landing>,
    found: Found,
}

impl Suggested {
    /// Looks for the glyphs of `tags`; what was known of others is forgotten.
    pub fn begin(&mut self, tags: Vec<String>, cx: &mut PlaceCx<'_>) {
        *self = Suggested::default();
        if tags.is_empty() {
            return;
        }
        let landing = Landing::default();
        self.running = Some(Arc::clone(&landing));
        let font = Arc::clone(&cx.view.doc.font);
        let app = cx.old_window();
        let path = app.session.active().and_then(|d| d.path.clone());
        let wake = app.window.clone();
        let job = move || {
            let found = glyphcraft_engine::guard::catch_panic(|| look(&font, path, &tags)).unwrap_or_default();
            if let Ok(mut out) = landing.lock() {
                *out = Some(found);
            }
            drop(landing);
            if let Some(ctx) = wake {
                ctx.request_repaint();
            }
        };
        app.control.own_scope().run(|| crate::jobs::spawn(&app.host, "suggested features", job));
    }

    /// Takes what came. The job wakes the window when it ends.
    pub fn step(&mut self) {
        let landed = self.running.as_ref().and_then(|landing| landing.lock().ok().and_then(|mut out| out.take()));
        if let Some(found) = landed {
            self.found = found;
            self.running = None;
        }
    }

    pub fn of(&self, tag: &str) -> Option<&Forms> {
        self.found.get(tag)
    }
}

/// The glyphs `tags` lead to once a copy of `font` has every feature it is ready for; nothing when that is refused.
fn look(font: &Arc<Font>, path: Option<std::path::PathBuf>, tags: &[String]) -> Found {
    let mut session = Session::new();
    let added = session.add_document(Font::clone(font), path).and_then(|()| session.execute(UPDATE, &json!({ "add": true })));
    if added.is_err() {
        return Found::new();
    }
    let mut out = Found::new();
    for tag in tags {
        let ask = json!({ "feature": tag, "limit": RULES, "glyphs": FEW });
        let reply = session.execute("font.features.rules", &ask).unwrap_or_default();
        let rules = reply.get("rules").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
        let forms = forms(rules.iter().filter_map(Rule::read));
        if forms.count > 0 {
            out.insert(tag.clone(), forms);
        }
    }
    out
}

fn forms(rules: impl Iterator<Item = Rule>) -> Forms {
    let mut out = Forms::default();
    for set in rules.flat_map(|rule| rule.results) {
        out.count += set.count;
        for name in set.glyphs {
            if out.few.len() < FEW && !out.few.contains(&name) {
                out.few.push(name);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_suggestion_knows_its_glyphs() {
        let mut font = Font::new("Test");
        // A new font has the basic Latin letters.
        font.glyphs = Default::default();
        for (name, code) in [("a", 0x61), ("b", 0x62)] {
            font.add_glyph(name, vec![code], 500.0).unwrap();
            font.add_glyph(&format!("{name}.sc"), Vec::new(), 500.0).unwrap();
        }
        let found = look(&Arc::new(font), None, &["smcp".to_string(), "liga".to_string()]);
        let forms = found.get("smcp").unwrap();
        assert_eq!((forms.count, forms.few.iter().map(|n| &**n).collect::<Vec<_>>()), (2, vec!["a.sc", "b.sc"]));
        assert!(!found.contains_key("liga"));
    }
}
