//! A click on a problem opens its glyph, always in the same tab.

use glyphcraft_kit::Cx;
use glyphcraft_kit::state::{Front, Place, TabId};

/// The tab this window's clicks go to.
#[derive(Clone, Default)]
pub struct Opened(std::rc::Rc<std::cell::Cell<Option<TabId>>>);

impl Opened {
    pub fn glyph(&self, cx: &Cx<'_>, name: &str) {
        let (kept, name) = (self.0.clone(), name.to_owned());
        cx.desk(move |desk, stand| {
            let tab = kept.get().filter(|id| desk.tab(*id).is_some()).or_else(|| desk.open(std::slice::from_ref(&name)));
            let Some(id) = tab else { return };
            if let Some(line) = desk.tab_mut(id).and_then(|tab| tab.line_mut(0)) {
                line.letters = vec![name];
            }
            if let Some(tab) = desk.tab_mut(id) {
                tab.open_at(Place::default());
            }
            kept.set(Some(id));
            stand.front = Front::Tab(id);
        });
    }
}
