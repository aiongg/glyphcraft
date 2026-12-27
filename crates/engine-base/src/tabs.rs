//! The Edit View tab model without a window: ids, positions, closing, reopening and one tab set per document.
//!
//! Font View is the fixed first position (1) of the strip; Edit View tabs follow. A tab keeps a payload `P` the
//! caller defines (its text, view and selection); this module only decides which tab shows, which closes and which
//! comes back. Tab ids count across documents, so one id names one tab in the whole window.
//!
//! Each open document has its own set. [`TabSet::follow_document`] puts the shown set away for its document and
//! brings the new active document's set back; a document shown for the first time opens on Font View with no tab,
//! and a closed document's set is dropped.

use std::collections::BTreeMap;

/// Most Edit View tabs open at once, per document.
pub const MAX_TABS: usize = 1_000;
/// Most closed tabs kept for Reopen Last Closed Tab; the oldest is dropped first.
pub const MAX_CLOSED_TABS: usize = 32;

/// One Edit View tab.
#[derive(Debug, Clone, PartialEq)]
pub struct Tab<P> {
    /// Stable for the session, unlike the tab's position in the strip; from 1.
    pub id: u64,
    pub payload: P,
}

/// Why a tab command did not run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TabError {
    TooMany,
    NoClosedTab,
    FontViewCannotClose,
    NoSuchPosition { position: usize, positions: usize },
    NoGlyph,
}

impl std::fmt::Display for TabError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TabError::TooMany => write!(f, "at most {MAX_TABS} tabs can be open"),
            TabError::NoClosedTab => write!(f, "no tab was closed"),
            TabError::FontViewCannotClose => write!(f, "Font View cannot be closed"),
            TabError::NoSuchPosition { position, positions } => {
                write!(
                    f,
                    "there is no tab at position {position} (1 is Font View; {positions} {positions_word} now)",
                    positions_word = glyphcraft_model::noun(positions, "position", "positions")
                )
            }
            TabError::NoGlyph => write!(f, "no glyph is selected"),
        }
    }
}

impl std::error::Error for TabError {}

/// The tabs of one document.
#[derive(Debug, Clone, PartialEq)]
pub struct Strip<P> {
    tabs: Vec<Tab<P>>,
    /// The showing tab's id; `None` while Font View shows.
    active: Option<u64>,
    /// Closed tabs and the index each had, the last closed at the end.
    closed: Vec<(usize, Tab<P>)>,
}

impl<P> Default for Strip<P> {
    fn default() -> Self {
        Strip { tabs: Vec::new(), active: None, closed: Vec::new() }
    }
}

/// The Edit View tabs of the active document, and the tab sets of the other open documents.
#[derive(Debug, Clone, PartialEq)]
pub struct TabSet<P> {
    shown: Strip<P>,
    /// The document `shown` belongs to; `None` until a document shows.
    document: Option<u64>,
    others: BTreeMap<u64, Strip<P>>,
    next_id: u64,
}

impl<P> Default for TabSet<P> {
    /// A window opens on Font View with no Edit View tab.
    fn default() -> Self {
        TabSet { shown: Strip::default(), document: None, others: BTreeMap::new(), next_id: 1 }
    }
}

impl<P> TabSet<P> {
    pub fn new() -> Self {
        Self::default()
    }

    /// The tabs in strip order, after Font View.
    pub fn tabs(&self) -> &[Tab<P>] {
        &self.shown.tabs
    }

    pub fn tab(&self, id: u64) -> Option<&Tab<P>> {
        self.shown.tabs.iter().find(|t| t.id == id)
    }

    pub fn tab_mut(&mut self, id: u64) -> Option<&mut Tab<P>> {
        self.shown.tabs.iter_mut().find(|t| t.id == id)
    }

    /// The showing tab's id; `None` while Font View shows.
    pub fn active(&self) -> Option<u64> {
        self.shown.active
    }

    pub fn font_view_shows(&self) -> bool {
        self.shown.active.is_none()
    }

    /// How many closed tabs Reopen Last Closed Tab can bring back.
    pub fn closed_count(&self) -> usize {
        self.shown.closed.len()
    }

    /// The index into [`TabSet::tabs`] of the tab `id`.
    pub fn index(&self, id: u64) -> Option<usize> {
        self.shown.tabs.iter().position(|t| t.id == id)
    }

    /// The showing tab's position: 1 for Font View.
    pub fn position(&self) -> usize {
        self.shown.active.and_then(|id| self.index(id)).map_or(1, |i| i.saturating_add(2))
    }

    /// How many positions the strip has: Font View and every Edit View tab.
    pub fn positions(&self) -> usize {
        self.shown.tabs.len().saturating_add(1)
    }

    /// The id of the tab at `position`; `None` for Font View or a position past the strip.
    pub fn id_at(&self, position: usize) -> Option<u64> {
        position.checked_sub(2).and_then(|i| self.shown.tabs.get(i)).map(|t| t.id)
    }

    /// Checks a 1-based position against the strip.
    pub fn check_position(&self, position: usize) -> Result<usize, TabError> {
        let positions = self.positions();
        if (1..=positions).contains(&position) { Ok(position) } else { Err(TabError::NoSuchPosition { position, positions }) }
    }

    /// Adds a tab at the end of the strip and shows it.
    pub fn open(&mut self, payload: P) -> Result<u64, TabError> {
        if self.shown.tabs.len() >= MAX_TABS {
            return Err(TabError::TooMany);
        }
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        self.shown.tabs.push(Tab { id, payload });
        self.shown.active = Some(id);
        Ok(id)
    }

    /// Adds a tab with an id of the caller's choosing at the end of the strip and leaves the showing one. Ids that
    /// [`TabSet::open`] gives later are higher.
    pub fn add(&mut self, id: u64, payload: P) -> Result<(), TabError> {
        if self.shown.tabs.len() >= MAX_TABS {
            return Err(TabError::TooMany);
        }
        self.next_id = self.next_id.max(id.saturating_add(1));
        self.shown.tabs.push(Tab { id, payload });
        Ok(())
    }

    /// The id [`TabSet::open`] gives next: higher than that of any tab the strip had.
    pub fn next_id(&self) -> u64 {
        self.next_id
    }

    /// The tabs in strip order, to change their payloads.
    pub fn payloads_mut(&mut self) -> impl Iterator<Item = (u64, &mut P)> {
        self.shown.tabs.iter_mut().map(|t| (t.id, &mut t.payload))
    }

    /// Takes the tab `id` out of the strip without keeping it for reopening; Font View shows when it was showing.
    pub fn remove(&mut self, id: u64) -> Option<P> {
        let at = self.index(id)?;
        if self.shown.active == Some(id) {
            self.shown.active = None;
        }
        Some(self.shown.tabs.remove(at).payload)
    }

    /// The closed tabs, to change their payloads.
    pub fn closed_mut(&mut self) -> impl Iterator<Item = (u64, &mut P)> {
        self.shown.closed.iter_mut().map(|(_, t)| (t.id, &mut t.payload))
    }

    /// Forgets the closed tabs whose payload `keep` refuses; `keep` may change a payload it keeps.
    pub fn retain_closed(&mut self, mut keep: impl FnMut(&mut P) -> bool) {
        self.shown.closed.retain_mut(|(_, tab)| keep(&mut tab.payload));
    }

    /// Shows the tab `to` (`None`: Font View); an id that is no tab shows Font View.
    pub fn show(&mut self, to: Option<u64>) {
        self.shown.active = to.filter(|id| self.index(*id).is_some());
    }

    /// Shows the tab at `position` (1 is Font View).
    pub fn show_position(&mut self, position: usize) -> Result<(), TabError> {
        let position = self.check_position(position)?;
        let to = self.id_at(position);
        self.show(to);
        Ok(())
    }

    /// Shows the tab to the right; after the last, Font View.
    pub fn show_next(&mut self) {
        let positions = self.positions();
        // `position` is in 1..=positions, so the modulo has a non-zero divisor.
        let next = self.position().checked_rem(positions).map_or(1, |r| r.saturating_add(1));
        let to = self.id_at(next);
        self.show(to);
    }

    /// Shows the tab to the left; before Font View, the last tab.
    pub fn show_previous(&mut self) {
        let positions = self.positions();
        let previous = match self.position().checked_sub(1) {
            Some(p) if p >= 1 => p,
            _ => positions,
        };
        let to = self.id_at(previous);
        self.show(to);
    }

    /// Closes the tab at `index` of [`TabSet::tabs`] and keeps it for reopening. When it was showing, the tab to its
    /// left shows, or Font View when it was the first. Returns the closed tab's id.
    pub fn close(&mut self, index: usize) -> Option<u64> {
        if index >= self.shown.tabs.len() {
            return None;
        }
        let tab = self.shown.tabs.remove(index);
        let id = tab.id;
        self.shown.closed.push((index, tab));
        if self.shown.closed.len() > MAX_CLOSED_TABS {
            self.shown.closed.remove(0);
        }
        if self.shown.active == Some(id) {
            self.shown.active = index.checked_sub(1).and_then(|i| self.shown.tabs.get(i)).map(|t| t.id);
        }
        Some(id)
    }

    /// Closes the tab at `position`; Font View (1) cannot close.
    pub fn close_position(&mut self, position: usize) -> Result<Option<u64>, TabError> {
        let position = self.check_position(position)?;
        let index = position.checked_sub(2).ok_or(TabError::FontViewCannotClose)?;
        Ok(self.close(index))
    }

    /// Closes every tab but `keep` (`None` keeps none), last first, and shows `keep`. Returns the closed ids.
    pub fn close_others(&mut self, keep: Option<u64>) -> Vec<u64> {
        let keep = keep.filter(|id| self.index(*id).is_some());
        self.shown.active = keep;
        let mut closed = Vec::new();
        let mut at = self.shown.tabs.len();
        while at > 0 {
            at -= 1;
            if self.shown.tabs.get(at).map(|t| t.id) != keep {
                closed.extend(self.close(at));
            }
        }
        closed
    }

    /// Brings the most recently closed tab back where it was and shows it. Returns its id.
    pub fn reopen(&mut self) -> Result<u64, TabError> {
        let (at, tab) = self.shown.closed.pop().ok_or(TabError::NoClosedTab)?;
        if self.shown.tabs.len() >= MAX_TABS {
            self.shown.closed.push((at, tab));
            return Err(TabError::TooMany);
        }
        let id = tab.id;
        let at = at.min(self.shown.tabs.len());
        self.shown.tabs.insert(at, tab);
        self.shown.active = Some(id);
        Ok(id)
    }

    /// Keeps the tabs on the active document's set. The set shown until now goes back to its document while that
    /// document is open and is dropped with it otherwise; sets of closed documents are dropped. Returns whether
    /// another document's set shows now.
    pub fn follow_document(&mut self, active: Option<u64>, open: &[u64]) -> bool {
        self.others.retain(|id, _| open.contains(id));
        let shown = self.document;
        match (shown, active) {
            (Some(shown), Some(now)) if shown == now => return false,
            // The window's first set becomes the first document's.
            (None, _) => {
                self.document = active;
                return false;
            }
            _ => {}
        }
        let away = std::mem::take(&mut self.shown);
        if let Some(shown) = shown.filter(|s| open.contains(s)) {
            self.others.insert(shown, away);
        }
        // A document shown for the first time opens on Font View.
        self.shown = active.and_then(|now| self.others.remove(&now)).unwrap_or_default();
        self.document = active;
        true
    }

    /// The glyphs a new tab opens with: the ones given, else the showing tab's edited glyph, else Font View's
    /// selection while Font View shows; no glyph at all is refused.
    pub fn new_tab_glyphs(&self, given: Option<Vec<String>>, edited: Option<String>, selection: &[String]) -> Result<Vec<String>, TabError> {
        let glyphs = match given {
            Some(glyphs) => glyphs,
            None if self.font_view_shows() => selection.to_vec(),
            None => edited.into_iter().collect(),
        };
        if glyphs.is_empty() { Err(TabError::NoGlyph) } else { Ok(glyphs) }
    }
}
