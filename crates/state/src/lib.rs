//! What stands on the desk of one font: its tabs, the lines in each, the open letter, what of the tab is seen and the
//! way back. No window, no drawing, no font: letters are glyph names, and whoever shows a name asks the font. Whoever changes
//! the font says which glyphs it has, so that only those count as selected or open ([`Desk::let_go`], [`Desk::look`],
//! [`Picked::keep`]).
//!
//! The windows of a font share its [`Desk`]; which tab a window shows is the window's own ([`Front`]).
#![forbid(unsafe_code)]

use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;

use glyphcraft_model::Layer;
use glyphcraft_tools::ShapeId;

mod kept;
mod past;
mod picked;
mod tab;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests;

pub use kept::KeptDesk;
pub use picked::Picked;
pub use tab::{Alone, Camera, Caret, Direction, Drawing, Features, Fit, Inside, Line, Mode, Place, Shown, Tab};

/// The most letters a line keeps, the most lines a tab keeps and the most tabs a font keeps.
pub const MAX_LETTERS: usize = 20_000;
pub const MAX_LINES: usize = 2_000;
pub const MAX_TABS: usize = 500;
/// How many closed tabs can be reopened.
const MAX_CLOSED: usize = 50;

/// A tab for as long as the font is open. Reopening gives it back.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TabId(u64);

impl TabId {
    pub fn number(self) -> u64 {
        self.0
    }
}

/// What a window shows: the overview, or a tab.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Front {
    #[default]
    Glyphs,
    Tab(TabId),
}

#[derive(Clone, Debug)]
struct Closed {
    /// The place it stood at.
    at: usize,
    tab: Tab,
    /// Its glyphs left the font. It can be reopened once one of them is back.
    lost: bool,
}

impl Closed {
    fn can_reopen(&self, has: impl Fn(&str) -> bool) -> bool {
        !self.lost || self.tab.has_any(has)
    }
}

/// The tabs of one font.
#[derive(Clone, Debug, Default)]
pub struct Desk {
    tabs: Vec<Tab>,
    /// The last one closed at the end.
    closed: Vec<Closed>,
    next: u64,
    /// The shapes of the letters that are hidden from sight, as the engine has them.
    pub hidden: HashSet<ShapeId>,
    /// The masters drawn as thin outlines behind the open letter, whichever letter that is.
    pub compared: BTreeSet<String>,
    /// The id of the font's first master, which a line without one shows.
    pub first_master: Option<String>,
}

impl Desk {
    pub fn tabs(&self) -> &[Tab] {
        &self.tabs
    }

    pub fn tab(&self, id: TabId) -> Option<&Tab> {
        self.tabs.iter().find(|tab| tab.id == id)
    }

    pub fn tab_mut(&mut self, id: TabId) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|tab| tab.id == id)
    }

    /// Says which step of the font is its newest: what is typed from now on came after it.
    pub fn stamp(&mut self, font_step: u64) {
        for tab in &mut self.tabs {
            tab.stamp(font_step);
        }
    }

    /// Moves a line to the end of another tab.
    pub fn move_line(&mut self, from: TabId, line: usize, to: TabId) {
        let room = self.tab(to).is_some_and(|tab| tab.lines().len() < MAX_LINES);
        if from != to
            && room
            && let Some(line) = self.tab_mut(from).and_then(|tab| tab.take_line(line))
            && let Some(tab) = self.tab_mut(to)
        {
            tab.add_line(line);
        }
    }

    /// The tab a window shows.
    pub fn front(&self, front: Front) -> Option<&Tab> {
        match front {
            Front::Glyphs => None,
            Front::Tab(id) => self.tab(id),
        }
    }

    /// A new tab after the last one, with one line of `letters`.
    pub fn add(&mut self, letters: Vec<String>) -> Option<TabId> {
        if self.tabs.len() >= MAX_TABS {
            return None;
        }
        self.next = self.next.saturating_add(1);
        let id = TabId(self.next);
        self.tabs.push(Tab::new(id, letters));
        Some(id)
    }

    /// Opens glyphs from the overview: one glyph goes to the tab that holds only that letter, if there is one; several
    /// open in one new tab, in one line.
    pub fn open(&mut self, letters: &[String]) -> Option<TabId> {
        if let [one] = letters
            && let Some(tab) = self.tabs.iter().find(|tab| tab.holds_only(one))
        {
            return Some(tab.id);
        }
        self.add(letters.to_vec())
    }

    /// Closes a tab. Gives what the window shows then: the tab that takes its place, else the one before, else Glyphs.
    pub fn close(&mut self, id: TabId) -> Front {
        let Some(at) = self.place_of(id) else { return Front::Glyphs };
        let tab = self.tabs.remove(at);
        if self.closed.len() >= MAX_CLOSED {
            self.closed.remove(0);
        }
        self.closed.push(Closed { at, tab, lost: false });
        let beside = self.tabs.get(at).or_else(|| self.tabs.last());
        beside.map_or(Front::Glyphs, |tab| Front::Tab(tab.id))
    }

    /// Closes every tab but `id`. Reopen brings them back one by one, the first of the row first.
    pub fn close_others(&mut self, id: TabId) {
        let others: Vec<TabId> = self.tabs.iter().rev().map(|tab| tab.id).filter(|other| *other != id).collect();
        for other in others {
            self.close(other);
        }
    }

    /// `has` says which glyphs the font has.
    pub fn can_reopen(&self, has: impl Fn(&str) -> bool) -> bool {
        self.closed.iter().any(|closed| closed.can_reopen(&has))
    }

    /// Brings the tab closed last back to its old place, passing over those whose glyphs are all gone.
    pub fn reopen(&mut self, has: impl Fn(&str) -> bool) -> Option<TabId> {
        let last = self.closed.iter().rposition(|closed| closed.can_reopen(&has))?;
        let Closed { at, tab, .. } = self.closed.remove(last);
        let id = tab.id;
        self.tabs.insert(at.min(self.tabs.len()), tab);
        Some(id)
    }

    /// Before a change of the font is followed: notes the tabs that have a glyph of it; `had` says which it had.
    pub fn note_there(&mut self, had: impl Fn(&str) -> bool) {
        for tab in self.tabs.iter_mut().chain(self.closed.iter_mut().map(|closed| &mut closed.tab)) {
            tab.there = tab.there || tab.has_any(&had);
        }
    }

    /// Closes the tabs that lost their last glyph since [`Desk::note_there`]; `undone`: a step was taken back, which takes the
    /// letters that came with it out of the lines. Gives each tab that was closed, with what its window shows then.
    pub fn let_go(&mut self, has: impl Fn(&str) -> bool, undone: bool) -> Vec<(TabId, Front)> {
        for closed in &mut self.closed {
            closed.lost |= std::mem::take(&mut closed.tab.there) && !closed.tab.has_any(&has);
        }
        let mut lost = Vec::new();
        for tab in &mut self.tabs {
            if undone {
                tab.drop_undone(&has);
            }
            if std::mem::take(&mut tab.there) && !tab.is_empty() && !tab.has_any(&has) {
                lost.push(tab.id);
            }
        }
        // The last first, so that Reopen brings them back in the order of the row.
        let close = |id: TabId| {
            let next = self.close(id);
            if let Some(closed) = self.closed.last_mut() {
                closed.lost = true;
            }
            (id, next)
        };
        lost.into_iter().rev().map(close).collect()
    }

    /// Sees which open letters the font lacks: they don't count as open until it has them.
    pub fn look(&mut self, has: impl Fn(&str) -> bool) {
        for tab in &mut self.tabs {
            tab.look(&has);
        }
    }

    /// Moves a tab so that it stands at `to` among the others.
    pub fn move_tab(&mut self, id: TabId, to: usize) {
        if let Some(from) = self.place_of(id) {
            let tab = self.tabs.remove(from);
            self.tabs.insert(to.min(self.tabs.len()), tab);
        }
    }

    /// The tab `by` steps from what a window shows, around the end; Glyphs is the first of the row.
    pub fn step(&self, from: Front, by: isize) -> Front {
        let now = match from {
            Front::Glyphs => 0,
            Front::Tab(id) => self.place_of(id).map_or(0, |at| at.saturating_add(1)),
        };
        let count = self.tabs.len().saturating_add(1);
        let to = now.cast_signed().saturating_add(by).rem_euclid(count.cast_signed()).cast_unsigned();
        to.checked_sub(1).and_then(|at| self.tabs.get(at)).map_or(Front::Glyphs, |tab| Front::Tab(tab.id))
    }

    /// Shows the master `id`: with the Text tool in the selected letters, else in the line one works in; in the Glyphs view in
    /// all of it. Where the open letter stands side by side in several masters, the one in `id` opens.
    pub fn show_master(&mut self, stand: &mut Stand, id: &str) {
        self.in_front(stand, id, Tab::show_master);
    }

    /// The same for the open letter alone, or the selected letters.
    pub fn show_letter_master(&mut self, stand: &mut Stand, id: &str) {
        self.in_front(stand, id, Tab::show_letter_master);
    }

    fn in_front(&mut self, stand: &mut Stand, id: &str, show: impl FnOnce(&mut Tab, &str, bool)) {
        let first = self.first_master.clone();
        let tab = match stand.front {
            Front::Glyphs => None,
            Front::Tab(tab) => self.tab_mut(tab),
        };
        match tab {
            Some(tab) => {
                if let Some(first) = first {
                    tab.name_first(&first);
                }
                show(tab, id, stand.tool == Tool::Text);
            }
            None => stand.master = Some(id.to_owned()),
        }
    }

    /// Follows a renamed glyph in every line.
    pub fn renamed(&mut self, old: &str, new: &str) {
        let open = self.tabs.iter_mut().chain(self.closed.iter_mut().map(|closed| &mut closed.tab));
        for letter in open.flat_map(Tab::every_letter) {
            if letter == old {
                *letter = new.to_owned();
            }
        }
    }

    /// Follows glyphs that were all renamed at once, in every line; `now` gives a glyph's new name.
    pub fn follow<'a>(&mut self, now: impl Fn(&str) -> Option<&'a str>) {
        let open = self.tabs.iter_mut().chain(self.closed.iter_mut().map(|closed| &mut closed.tab));
        for letter in open.flat_map(Tab::every_letter) {
            if let Some(name) = now(letter) {
                *letter = name.to_owned();
            }
        }
    }

    fn place_of(&self, id: TabId) -> Option<usize> {
        self.tabs.iter().position(|tab| tab.id == id)
    }
}

/// A tool of the row at the left.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Tool {
    #[default]
    Select,
    Lasso,
    Pen,
    Pencil,
    Rectangle,
    Ellipse,
    Knife,
    Rotate,
    Scale,
    Text,
    Measure,
    Note,
    Hand,
    Zoom,
}

impl Tool {
    pub const ALL: [Tool; 14] = [
        Tool::Select,
        Tool::Lasso,
        Tool::Pen,
        Tool::Pencil,
        Tool::Rectangle,
        Tool::Ellipse,
        Tool::Knife,
        Tool::Rotate,
        Tool::Scale,
        Tool::Text,
        Tool::Measure,
        Tool::Note,
        Tool::Hand,
        Tool::Zoom,
    ];

    /// Whether it draws in the open letter, and has nothing to do in a tab without one.
    pub fn draws(self) -> bool {
        !matches!(self, Tool::Text | Tool::Hand | Tool::Zoom | Tool::Note | Tool::Measure)
    }
}

/// What a click with the Note tool adds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NoteKind {
    #[default]
    Text,
    Arrow,
    Circle,
    Plus,
    Minus,
}

/// The picture behind a letter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PictureAt {
    pub glyph: String,
    pub layer: String,
    pub background: bool,
}

/// An adjustment of the picture behind a letter: its number on the page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdjustmentAt {
    pub of: PictureAt,
    pub id: u32,
}

/// An outline that is in no font yet and lies over the scan of a letter.
#[derive(Clone, Debug)]
pub struct TracedOver {
    /// The id of the open document, and the glyph.
    pub doc: u64,
    pub glyph: String,
    /// The outline alone, under the id of the layer it is for.
    pub layer: Arc<Layer>,
}

/// What one window shows of a font: beside its tab, the tool and what is switched on.
#[derive(Clone, Debug, Default)]
pub struct Stand {
    pub front: Front,
    pub tool: Tool,
    /// The menu rows with a check mark that are on, by their ids.
    pub on: std::collections::BTreeSet<&'static str>,
    /// The id of the master the overview shows; the font's first while there is none.
    pub master: Option<String>,
    /// The glyphs selected in the overview, all of which the font has.
    pub picked: Picked,
    /// Which glyphs the overview shows.
    pub overview: Overview,
    /// What a dialog is asking about before a command runs.
    pub question: Option<Question>,
    /// The rectangle or ellipse whose size is asked for (23.1.3), and the width and height typed last.
    pub shape: Option<NewShape>,
    pub shape_size: Option<[f64; 2]>,
    /// The row of the menu Filter that the filter window (23.1.1) opens for: `filter.round-corners`.
    pub filter: Option<&'static str>,
    /// The outline that Trace Image would give the open letter, while its window is open.
    pub traced: Option<TracedOver>,
    /// What a click with the Note tool adds.
    pub note: NoteKind,
    /// A menu row that the open letter carries out when it is drawn next, as it has the tools and the clipboard: `edit.copy`.
    pub wish: Option<&'static str>,
    /// What the font refused last of what was entered in a field, until something is changed.
    pub refused: Option<Refused>,
    /// The steps of a row of a right-click menu, `{command, params}` each, which the open letter carries out when it is drawn
    /// next: some of them change the selection or the focus.
    pub steps: Vec<serde_json::Value>,
    /// What *Copy Attributes* took.
    pub attributes: Option<String>,
    /// The side of the letters, `left` or `right`, and a group of it that the window Kerning Groups (22.2.14) is to show
    /// when it is drawn next.
    pub groups_at: Option<(&'static str, Option<String>)>,
    /// The picture whose file the window Links (22.2.20) is to show when it is drawn next.
    pub linked_at: Option<PictureAt>,
    /// The pairs selected in the panel Kerning, for the dialogs about kerning.
    pub pairs: KernPairs,
    /// The column of the font's color palettes that the canvas shows (20.1.1).
    pub color_palette: usize,
    /// The panel that puts the cursor into its first field when it is drawn next, by its number.
    pub cursor_in: Option<&'static str>,
    /// What the field of Add Glyphs (23.2.1) holds when the dialog is drawn next.
    pub add_text: Option<String>,
    /// The picture behind the open letter is selected.
    pub picture: bool,
    /// The adjustment that is selected in Layers.
    pub adjustment: Option<AdjustmentAt>,
    /// The selected width point of a stroke in the open letter: the shape, the node that ends its segment, its number there.
    pub width_point: Option<(usize, usize, usize)>,
    /// The width point a command just made or moved, which the canvas selects when it is drawn next.
    pub width_point_made: Option<(usize, usize, usize)>,
    /// The preview has a window of its own (22.2.17), so none stands below the canvas.
    pub preview_out: bool,
    /// A command works on a copy of the font: it can be looked at, and changed when that is done.
    pub busy: bool,
    /// What is done now was typed: if the engine refuses it because of that command, it is done once more after it.
    pub comes_again: bool,
    /// What the panel Dimensions and the canvas tell each other.
    pub dimensions: Dimensions,
    /// What the panel Used In, the canvas and the link between them share.
    pub used_in: UsedIn,
    /// The panels that were drawn in the last frame, by their numbers.
    pub panels: Vec<&'static str>,
}

/// What the panel Dimensions (20.1.11) and the canvas tell each other.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Dimensions {
    /// The script whose reference glyphs the panel lists.
    pub script: String,
    /// The cut that the next line of Measure moves: the glyph and the cut.
    pub moving: Option<(String, u32)>,
}

/// What the panel Used In (20.1.12) holds beside what it shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UsedIn {
    /// While it is there, what is done to one component is done to the same one in other glyphs.
    pub link: Option<Link>,
    /// What `out` is about: the letter, the component's glyph and the master.
    pub about: Option<(String, String, String)>,
    /// The glyphs the link leaves out.
    pub out: BTreeSet<String>,
    /// The link changes every master.
    pub all_masters: bool,
    /// A change is shown in the font and not made yet, as while something is dragged.
    pub held: bool,
}

/// The link from the component of one letter to the same one in other glyphs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub letter: String,
    /// The glyph the component shows.
    pub base: String,
    pub master: String,
    pub component: ShapeId,
    /// The other glyphs with the component in the same place, each with its place among their shapes.
    pub members: Vec<(String, usize)>,
    /// Steps of Undo after this number have not been taken to the others; 0 until the link is first looked after.
    pub seen: u64,
}

/// Kerning pairs of a font, each side as the commands spell it: a glyph's name or `@group`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KernPairs {
    /// The font, as [`Stand::pairs`] stays when another one is opened.
    pub font: u64,
    /// `ltr`, `rtl` or `vertical`.
    pub direction: &'static str,
    pub sides: Vec<(String, String)>,
}

/// Why what was entered in a field wasn't taken.
#[derive(Clone, Debug)]
pub struct Refused {
    pub field: String,
    pub words: String,
}

/// A shape that waits for its size.
#[derive(Clone, Debug)]
pub struct NewShape {
    pub command: &'static str,
    /// The command's parameters without `width` and `height`.
    pub params: serde_json::Value,
}

/// A command that waits until it is said what happens to the glyphs the font already has (23.2.2).
#[derive(Clone, Debug)]
pub struct Question {
    pub command: &'static str,
    /// The command's parameters without the answer.
    pub params: serde_json::Value,
    pub names: Vec<String>,
}

impl Stand {
    /// Follows glyphs that were all renamed at once in what is selected.
    pub fn follow<'a>(&mut self, now: impl Fn(&str) -> Option<&'a str>) {
        self.picked.follow(now);
    }
}

/// Whose character list: the font's, or that of a style by its place among the exports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListOf {
    Font,
    Style(usize),
}

/// What narrows the overview: the rows of its sidebar and its search field. The sidebar writes it, the grid reads it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Overview {
    /// The selected rows of the sidebar as paths, such as `categories/Letter`; none shows every glyph.
    pub entries: Vec<String>,
    /// The tags selected in the sidebar; a glyph shown has all of them.
    pub tags: Vec<String>,
    /// Only the glyphs marked To Review.
    pub to_review: bool,
    /// Only the glyphs whose sides were never set in the master shown.
    pub unspaced: bool,
    /// Only the glyphs changed since the last save.
    pub changed: bool,
    /// Only the components of this kind, as `glyph.listComponents` names it, in its order.
    pub components: Option<String>,
    /// Only the glyphs that use this one as a component.
    pub uses: Option<String>,
    /// Only the glyphs that are not on the character list of the font or of a style.
    pub off_list: Option<ListOf>,
    /// The order of the components: by name, not the most useful first.
    pub components_by_name: bool,
    pub search: String,
    /// The one thing that is searched, `name`, `unicode` or `note`; all of them while `None`.
    pub field: Option<&'static str>,
    pub match_case: bool,
    pub regex: bool,
    /// A menu row the view carries out when it draws, because it takes the clipboard or the cursor: `edit.copy`,
    /// `edit.find-glyph`.
    pub wish: Option<&'static str>,
}

impl Overview {
    /// Lets go of everything selected in the sidebar. What is searched stays.
    pub fn show_all(&mut self) {
        self.entries.clear();
        self.tags.clear();
        (self.to_review, self.unspaced, self.changed, self.components, self.uses) = (false, false, false, None, None);
        self.off_list = None;
    }

    /// Whether nothing in the sidebar is selected but *All*.
    pub fn shows_all(&self) -> bool {
        let own = self.to_review || self.unspaced || self.changed || self.components.is_some() || self.uses.is_some() || self.off_list.is_some();
        self.entries.is_empty() && self.tags.is_empty() && !own
    }
}
