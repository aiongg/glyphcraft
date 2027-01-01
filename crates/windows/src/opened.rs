//! A click on a problem opens its glyph, always in the same tab.

use glyphcraft_kit::Cx;
use glyphcraft_kit::state::{Drawing, Front, Place, TabId};

/// Opens the glyph in the window of another open font.
pub fn in_font(cx: &Cx<'_>, font: u64, name: String, master: String) {
    cx.desk_of(font, move |desk, stand| {
        let Some(id) = desk.open(std::slice::from_ref(&name)) else { return };
        if let Some(tab) = desk.tab_mut(id) {
            tab.set_line_master(&master);
            tab.open_at(Place::default());
        }
        stand.front = Front::Tab(id);
    });
}

/// Where in the font a glyph is opened, and what is selected in it.
#[derive(Clone, Debug, Default)]
pub struct Spotted {
    pub glyph: String,
    /// The master, by its id; without one the line keeps the one it has.
    pub master: Option<String>,
    /// The layer, when it is not that of the master.
    pub layer: Option<String>,
    pub background: bool,
    pub nodes: Vec<(usize, usize)>,
    pub shapes: Vec<usize>,
}

/// The tab this window's clicks go to.
#[derive(Clone, Default)]
pub struct Opened(std::rc::Rc<std::cell::Cell<Option<TabId>>>);

impl Opened {
    pub fn glyph(&self, cx: &Cx<'_>, name: &str) {
        self.open(cx, name.to_owned(), |_| {});
    }

    /// Opens the glyph in its master with the faulty nodes selected.
    pub fn spot(&self, cx: &Cx<'_>, spot: Spotted) {
        let Spotted { glyph, master, layer, background, nodes, shapes } = spot;
        self.open(cx, glyph, move |tab| {
            if let Some(master) = &master {
                tab.set_line_master(master);
            }
            tab.open_drawing(Drawing { layer, background, mask: false });
            tab.selection = Default::default();
            tab.selection.points.extend(nodes);
            tab.selection.shapes.extend(shapes);
        });
    }

    fn open(&self, cx: &Cx<'_>, name: String, then: impl FnOnce(&mut glyphcraft_kit::state::Tab) + 'static) {
        let kept = self.0.clone();
        cx.desk(move |desk, stand| {
            let tab = kept.get().filter(|id| desk.tab(*id).is_some()).or_else(|| desk.open(std::slice::from_ref(&name)));
            let Some(id) = tab else { return };
            if let Some(line) = desk.tab_mut(id).and_then(|tab| tab.line_mut(0)) {
                line.letters = vec![name];
            }
            if let Some(tab) = desk.tab_mut(id) {
                tab.open_at(Place::default());
                then(tab);
            }
            kept.set(Some(id));
            stand.front = Front::Tab(id);
        });
    }
}
