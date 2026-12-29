//! 22.2.8 A tab pulled out of the row into a window of its own, and put back into a row. Both windows show the same font;
//! each tab stands in the row of one of them. A window that was pulled out lists the tabs it holds; every other window of the
//! font lists the tabs nobody holds. Such a window goes when its last tab does.

use egui::{Pos2, Rect, Vec2, vec2};
use glyphcraft_state::{Front, TabId};

use crate::app::App;
use crate::window::Window;

/// Where the new window stands, from the point the tab was let go: about where its tab is in the row.
const HOLDS_AT: Vec2 = vec2(200.0, 40.0);

impl App {
    /// Puts the tab in front of the window in hand right: a tab made here belongs here, one that another window holds is
    /// shown there, and after closing the last tab of a pulled-out window that window goes.
    pub(crate) fn sort_tabs(&mut self) {
        let Some(font) = self.window.font else { return };
        let Some(desk) = self.desks.get(&font) else { return };
        let there: Vec<TabId> = desk.tabs().iter().map(|tab| tab.id).collect();
        let others = || self.beside.iter().filter(|window| window.font == Some(font) && self.windows.order.contains(&window.id));
        // Without a window that lists the rest, this one does.
        if self.window.own.is_some() && others().all(|window| window.own.is_some()) {
            self.window.own = None;
        }
        let holder = |id: TabId| others().find(|window| window.own.as_ref().is_some_and(|own| own.contains(&id))).map(|window| window.id);
        let held: Vec<TabId> = there.iter().copied().filter(|id| holder(*id).is_some()).collect();
        let last = self.window.last_front;
        let closed = matches!(last, Front::Tab(id) if !there.contains(&id));
        let mut shown_by = None;
        if let Front::Tab(id) = self.window.stand.front
            && !self.window.lists(id, &held)
            && !closed
        {
            match holder(id) {
                Some(window) => shown_by = Some((window, id)),
                None => {
                    if let Some(own) = &mut self.window.own {
                        own.push(id);
                    }
                }
            }
        }
        if let Some(own) = &mut self.window.own {
            own.retain(|id| there.contains(id));
        }
        if let Front::Tab(id) = self.window.stand.front
            && !self.window.lists(id, &held)
        {
            let back = matches!(last, Front::Tab(last) if there.contains(&last) && self.window.lists(last, &held));
            let beside = there.iter().rev().copied().find(|id| self.window.lists(*id, &held));
            self.window.stand.front = if back { last } else { beside.map_or(Front::Glyphs, Front::Tab) };
        }
        self.window.last_front = self.window.stand.front;
        self.window.tabs.held = held;
        self.window.tabs.own.clone_from(&self.window.own);
        if self.window.own.as_ref().is_some_and(Vec::is_empty) {
            self.drop_window(self.window.id);
        }
        if let Some((window, id)) = shown_by {
            if let Some(shown) = self.window_mut(window) {
                shown.stand.front = Front::Tab(id);
            }
            self.bring(window);
        }
    }

    /// Carries out the drop of a tab that was let go away from the row of the window in hand, at `at` in that window: into the
    /// row under the pointer, else into a new window there.
    pub(crate) fn drop_tab(&mut self) {
        let Some((id, at)) = self.window.tabs.dropped.take() else { return };
        let Some(font) = self.window.font else { return };
        let screen = self.window.inner.map(|inner| inner.min + at.to_vec2());
        // The window the drag began in lies in front of the others.
        let over_own = screen.zip(self.window.inner).is_some_and(|(screen, inner)| inner.contains(screen));
        let target = screen.filter(|_| !over_own).and_then(|screen| {
            let mut windows = self.beside.iter().filter(|window| window.font == Some(font) && self.windows.order.contains(&window.id));
            windows.find(|window| window.row_on_screen().is_some_and(|row| row.contains(screen))).map(|window| window.id)
        });
        match target {
            Some(target) => self.give_tab(id, target),
            // A window with this tab alone is already what was asked for.
            None if self.window.own.as_deref() == Some(&[id]) => {}
            None => self.pull_out(id, screen),
        }
    }

    /// Takes `id` out of the row of the window in hand.
    fn let_go_of(&mut self, id: TabId) {
        if let Some(own) = &mut self.window.own {
            own.retain(|other| *other != id);
        }
        if self.window.stand.front == Front::Tab(id) {
            // Not a jump to the window that holds it now.
            self.window.stand.front = Front::Glyphs;
            self.window.last_front = Front::Glyphs;
            let beside = self.desk().tabs().iter().rev().map(|tab| tab.id).find(|other| *other != id);
            if let Some(beside) = beside.filter(|beside| self.window.tabs.lists(*beside)) {
                self.window.stand.front = Front::Tab(beside);
            }
        }
    }

    /// Puts `id` into the row of the window `to`.
    fn give_tab(&mut self, id: TabId, to: u64) {
        let Some(window) = self.window_mut(to) else { return };
        // Two windows that list the rest show the same row already.
        if window.own.is_none() && self.window.own.is_none() {
            return;
        }
        let Some(window) = self.window_mut(to) else { return };
        if let Some(own) = &mut window.own {
            own.push(id);
        }
        window.stand.front = Front::Tab(id);
        window.last_front = Front::Tab(id);
        self.let_go_of(id);
        self.bring(to);
    }

    fn pull_out(&mut self, id: TabId, screen: Option<Pos2>) {
        let number = self.windows.number();
        let mut window = self.window_like_this(number);
        window.own = Some(vec![id]);
        window.stand.front = Front::Tab(id);
        window.last_front = Front::Tab(id);
        let size = self.windows.size;
        window.place = screen.map(|screen| Rect::from_min_size(screen - HOLDS_AT, size));
        self.let_go_of(id);
        self.add(window);
        self.bring(number);
    }
}

impl Window {
    /// Whether this window's row has the tab `id`; `held` are the tabs other windows hold.
    fn lists(&self, id: TabId, held: &[TabId]) -> bool {
        self.own.as_ref().map_or_else(|| !held.contains(&id), |own| own.contains(&id))
    }

    fn row_on_screen(&self) -> Option<Rect> {
        Some(self.tabs.row?.translate(self.inner?.min.to_vec2()))
    }
}
