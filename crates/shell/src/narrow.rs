//! 24.10: in a narrow window the panels beside the page become icons, and panels again when there is room for them.

use std::sync::Arc;

use craft::behavior::dock::{Action, Column, Node, Workspace};
use glyphcraft_kit::size;

use crate::dock::{self, PanelId};
use crate::window::Window;

/// The least width the panels leave the page before they become icons.
const LEAST_PAGE: f32 = 480.0;
/// The least height an open group is of use in, and the height of one that is only its tabs.
const USABLE: f32 = 150.0;
const TABS: f32 = 28.0;

/// The columns at the edges of the window. Columns that float are not among them.
pub(crate) fn columns(root: Option<&Node<PanelId>>) -> Vec<&Column<PanelId>> {
    let (mut nodes, mut found): (Vec<_>, Vec<_>) = (root.into_iter().collect(), Vec::new());
    while let Some(node) = nodes.pop() {
        match node {
            Node::Split { first, second, .. } => nodes.extend([&**first, &**second]),
            Node::Dock { columns, .. } => found.extend(columns),
            _ => {}
        }
    }
    found
}

pub(crate) fn panels(column: &Column<PanelId>) -> impl Iterator<Item = &PanelId> {
    column.groups.iter().flat_map(|group| &group.panels)
}

fn turn(workspace: &mut Workspace<PanelId>, panels: &[PanelId], iconic: bool) {
    for panel in panels {
        // One that was closed or pulled out since is not in a column any more.
        if let Err(e) = workspace.apply(Action::set_iconic(*panel, iconic), false, dock::permissions) {
            log::debug!("the column of {} stays as it is: {e:?}", panel.0);
        }
    }
}

impl Window {
    /// Turns the panels into icons when the page has too little room in `width` points, and back when it has enough.
    pub(crate) fn fit(&mut self, width: f32) {
        let columns = columns(self.workspace.layout().root.as_ref());
        let opens = |column: &Column<PanelId>| !column.iconic || panels(column).any(|panel| self.folded.contains(panel));
        let taken: f32 = columns.iter().map(|column| if opens(column) { column.width.unwrap_or(size::right()) } else { dock::column() }).sum();
        let narrow = width - taken < LEAST_PAGE;
        if narrow && self.folded.is_empty() {
            let open: Vec<PanelId> =
                columns.into_iter().filter(|column| !column.iconic).filter_map(|column| panels(column).next().copied()).collect();
            if !open.is_empty() {
                turn(Arc::make_mut(&mut self.workspace), &open, true);
                self.folded = open;
            }
        } else if !narrow && !self.folded.is_empty() {
            let folded = std::mem::take(&mut self.folded);
            turn(Arc::make_mut(&mut self.workspace), &folded, false);
            self.flyout = self.flyout.filter(|panel| self.workspace.layout().opens_in_flyout(panel));
        }
    }

    /// A column that was icons (`was`) and is open now, in a room of `height` points: the groups that would be too low
    /// to use are left as their tabs.
    pub(crate) fn make_room(&mut self, was: &[PanelId], height: f32) {
        let mut low = Vec::new();
        for column in columns(self.workspace.layout().root.as_ref()) {
            if column.iconic || !panels(column).any(|panel| was.contains(panel)) {
                continue;
            }
            let usable = ((height - column.groups.len() as f32 * size::row(TABS)) / (USABLE - size::row(TABS))).max(1.0) as usize;
            let open = column.groups.iter().filter(|group| !group.minimized);
            low.extend(open.skip(usable).filter_map(|group| group.panels.first().copied()));
        }
        for panel in low {
            if let Err(e) = Arc::make_mut(&mut self.workspace).apply(Action::set_minimized(panel, true), false, dock::permissions) {
                log::debug!("the group of {} stays open: {e:?}", panel.0);
            }
        }
    }

    /// The panels as they stand when the window is wide enough: what a workspace remembers.
    pub(crate) fn arrangement(&self) -> Workspace<PanelId> {
        let mut workspace = Workspace::clone(&self.workspace);
        turn(&mut workspace, &self.folded, false);
        workspace
    }
}
