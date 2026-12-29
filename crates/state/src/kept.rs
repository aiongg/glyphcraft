//! A desk as it is written down when the font closes, and given back when it opens again (12.1.6): the tabs with their
//! names, lines, cursor, open letter, zoom and place. What is read may be damaged or made for another state of the font, so
//! nothing in it is taken as it stands.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::tab::{Camera, Caret, Direction, Features, LINE_SIZE, Line, Mode, Place, Tab};
use crate::{Desk, Front, MAX_LETTERS, MAX_LINES, MAX_TABS, Stand, TabId};

/// The sizes a line can have, in points for one em.
const SIZES: std::ops::RangeInclusive<f64> = 1.0..=10_000.0;
/// The zoom of a page, and how far its corner can be from where it starts.
const SCALES: std::ops::RangeInclusive<f64> = 1e-6..=1e6;
const FARTHEST: f64 = 1e9;
/// The longest text of tabs a font carries, or is read from one.
const MAX_TEXT: usize = 1 << 20;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct KeptDesk {
    tabs: Vec<KeptTab>,
    /// The tab in front; `None` for Glyphs.
    front: Option<usize>,
    /// The master of the Glyphs view.
    master: Option<String>,
    /// The masters drawn behind the open letter.
    compared: BTreeSet<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct KeptTab {
    name: Option<String>,
    lines: Vec<KeptLine>,
    /// The line and the letter the cursor stands before.
    caret: (usize, usize),
    open: Option<(usize, usize)>,
    /// What was seen of the tab, in a file from before a page always held all lines. The camera of a single line counts from
    /// another place.
    #[serde(skip_serializing)]
    view: Option<String>,
    camera: Option<Camera>,
    direction: Direction,
    mode: Mode,
    features: Features,
    /// The font had one of its glyphs. A tab that had none is a text the font is still to get letters for.
    there: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct KeptLine {
    letters: Vec<String>,
    master: Option<String>,
    size: f64,
    placeholders: BTreeSet<usize>,
    /// Masters of single letters.
    own: BTreeMap<usize, String>,
    /// The pair a list put into a line of its own.
    #[serde(skip_serializing_if = "Option::is_none")]
    shows: Option<Vec<String>>,
    /// Letters the features don't join to the one before.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    apart: BTreeSet<usize>,
}

impl Default for KeptLine {
    fn default() -> KeptLine {
        KeptLine {
            letters: Vec::new(),
            master: None,
            size: LINE_SIZE,
            placeholders: BTreeSet::new(),
            own: BTreeMap::new(),
            shows: None,
            apart: BTreeSet::new(),
        }
    }
}

fn sound(camera: &Camera) -> bool {
    let corner = [camera.x, camera.y].iter().all(|at| at.abs() <= FARTHEST);
    corner && SCALES.contains(&camera.scale) && camera.room.iter().all(|side| *side > 0.0 && *side <= FARTHEST)
}

impl KeptDesk {
    /// What is worth keeping of a font's desk, and of the window that shows it; `has` says which glyphs the font has.
    pub fn of(desk: &Desk, stand: &Stand, has: impl Fn(&str) -> bool) -> KeptDesk {
        let tabs = desk.tabs.iter().map(|tab| KeptTab {
            name: tab.name.clone(),
            lines: tab
                .lines
                .iter()
                .map(|line| KeptLine {
                    letters: line.letters.clone(),
                    master: line.master.clone(),
                    size: line.size,
                    placeholders: line.placeholders.clone(),
                    own: line.own.clone(),
                    shows: line.shows.clone(),
                    apart: line.apart.clone(),
                })
                .collect(),
            caret: (tab.caret.line, tab.caret.at),
            open: tab.open.map(|place| (place.line, place.letter)),
            view: None,
            camera: tab.camera.filter(sound),
            direction: tab.direction,
            mode: tab.mode,
            features: tab.features.clone(),
            there: tab.has_any(&has),
        });
        let front = match stand.front {
            Front::Glyphs => None,
            Front::Tab(id) => desk.place_of(id),
        };
        KeptDesk { tabs: tabs.collect(), front, master: stand.master.clone(), compared: desk.compared.clone() }
    }

    /// The tabs as the font carries them (11.9): names, texts and order, without the cursor, the zoom and the place, which
    /// would change the file with every look at it. `None` without tabs.
    pub fn for_font(&self) -> Option<String> {
        let tabs = self.tabs.iter().map(|tab| KeptTab {
            name: tab.name.clone(),
            lines: tab.lines.clone(),
            direction: tab.direction,
            mode: tab.mode,
            features: tab.features.clone(),
            ..KeptTab::default()
        });
        let desk = KeptDesk { tabs: tabs.collect(), ..KeptDesk::default() };
        let text = (!desk.tabs.is_empty()).then(|| serde_json::to_string(&desk).ok()).flatten();
        text.filter(|text| text.len() <= MAX_TEXT)
    }

    /// The tabs a font carries. `None` for a text that is damaged or holds none.
    pub fn from_font(text: &str) -> Option<KeptDesk> {
        let desk: KeptDesk = serde_json::from_str((text.len() <= MAX_TEXT).then_some(text)?).ok()?;
        (!desk.tabs.is_empty()).then_some(desk)
    }

    /// The desk again, and in `stand` what the window shows of it. Tabs whose glyphs all left the font since are closed.
    pub fn again(self, stand: &mut Stand, has: impl Fn(&str) -> bool) -> Desk {
        let mut desk = Desk { compared: self.compared, ..Desk::default() };
        for tab in self.tabs.into_iter().take(MAX_TABS) {
            desk.next = desk.next.saturating_add(1);
            desk.tabs.push(tab.again(TabId(desk.next)));
        }
        stand.front = self.front.and_then(|at| desk.tabs.get(at)).map_or(Front::Glyphs, |tab| Front::Tab(tab.id));
        stand.master = self.master;
        for (id, next) in desk.let_go(&has, false) {
            if stand.front == Front::Tab(id) {
                stand.front = next;
            }
        }
        desk.look(has);
        desk
    }
}

impl KeptTab {
    fn again(self, id: TabId) -> Tab {
        let lines = self.lines.into_iter().take(MAX_LINES).map(|mut line| {
            line.letters.truncate(MAX_LETTERS);
            let size = if SIZES.contains(&line.size) { line.size } else { LINE_SIZE };
            Line {
                letters: line.letters,
                master: line.master,
                size,
                placeholders: line.placeholders,
                own: line.own,
                shows: line.shows,
                apart: line.apart,
            }
        });
        let mut tab = Tab::new(id, Vec::new());
        tab.lines = lines.collect();
        if tab.lines.is_empty() {
            tab.lines.push(Line::new(Vec::new()));
        }
        tab.rename(&self.name.unwrap_or_default());
        tab.set_caret(Caret { line: self.caret.0, at: self.caret.1 });
        tab.keep_open();
        if let Some((line, letter)) = self.open {
            tab.open_at(Place { line, letter });
        }
        if self.view.is_none_or(|view| view == "allLines") {
            tab.camera = self.camera.filter(sound);
        }
        (tab.direction, tab.mode, tab.features) = (self.direction, self.mode, self.features);
        tab.there = self.there;
        tab
    }
}
