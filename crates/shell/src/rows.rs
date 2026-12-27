//! The menu rows the shell carries out itself: tabs, workspaces, the window. All others belong to the parts (`RowDef`) or
//! open a panel, a window or a dialog.

use std::sync::Arc;

use glyphcraft_kit::{Desk, Front, RowState, json};

use crate::app::App;
use crate::closing::Then;
use crate::{closing, dock};

/// A row the shell carries out.
pub struct ShellRow {
    pub row: &'static str,
    pub state: fn(&App) -> RowState,
    pub run: fn(&mut App),
}

/// The control bar stands below the page.
pub const BAR_BELOW: &str = "window.control-bar.below-the-page";
/// The row that quits.
pub const QUIT: &str = "glyphcraft.quit-glyphcraft";
/// The menu row under which a debug build lists every part, to open those no menu opens.
pub const OPEN_PART: &str = "parts.";

fn on(_: &App) -> RowState {
    RowState::ON
}

fn when(enabled: bool) -> RowState {
    RowState { enabled, checked: None }
}

fn ticked(checked: bool) -> RowState {
    RowState { enabled: true, checked: Some(checked) }
}

fn run(app: &mut App, command: &str) {
    if let Err(e) = app.session.execute(command, &json!({})) {
        app.window.say = e.to_string();
    }
}

fn front(app: &mut App, change: impl FnOnce(&mut Desk, Front) -> Front) {
    let now = app.window.stand.front;
    app.window.stand.front = change(app.desk(), now);
}

fn arrange(app: &mut App, name: &str) {
    if let Some(workspace) = dock::workspace(name) {
        app.window.arrange(name, Arc::new(workspace));
    }
}

fn bar(app: &mut App, below: bool) {
    if below {
        app.window.stand.on.insert(BAR_BELOW)
    } else {
        app.window.stand.on.remove(BAR_BELOW)
    };
}

static ROWS: &[ShellRow] = &[
    ShellRow { row: "file.new", state: on, run: |app| app.leave(Then::Font("file.new", json!({}))) },
    ShellRow { row: "file.open", state: on, run: App::ask_open },
    ShellRow { row: "file.save", state: |app| when(app.session.active().is_some()), run: App::save },
    ShellRow { row: "file.save-as", state: |app| when(app.session.active().is_some()), run: |app| app.ask_save(None) },
    ShellRow { row: "file.close-tab", state: on, run: close_tab },
    ShellRow { row: "file.close-window", state: on, run: |app| closing::quit(&app.ctx) },
    ShellRow { row: QUIT, state: on, run: |app| closing::quit(&app.ctx) },
    ShellRow {
        row: "file.revert",
        state: |app| when(app.session.active().is_some_and(|doc| doc.modified() && doc.path.is_some())),
        run: |app| app.leave(Then::Revert),
    },
    ShellRow {
        row: "edit.undo",
        state: |app| when(app.session.active().is_some_and(|doc| !doc.history.undo.is_empty())),
        run: |app| run(app, "edit.undo"),
    },
    ShellRow {
        row: "edit.redo",
        state: |app| when(app.session.active().is_some_and(|doc| !doc.history.redo.is_empty())),
        run: |app| run(app, "edit.redo"),
    },
    ShellRow { row: "view.glyphs", state: |app| ticked(app.window.stand.front == Front::Glyphs), run: |app| app.window.stand.front = Front::Glyphs },
    ShellRow { row: "view.new-tab", state: on, run: new_tab },
    ShellRow { row: "view.next-tab", state: on, run: |app| front(app, |desk, now| desk.step(now, 1)) },
    ShellRow { row: "view.previous-tab", state: on, run: |app| front(app, |desk, now| desk.step(now, -1)) },
    ShellRow {
        row: "view.reopen-closed-tab",
        state: |app| when(app.desk_now().is_some_and(Desk::can_reopen)),
        run: |app| front(app, |desk, now| desk.reopen().map_or(now, Front::Tab)),
    },
    ShellRow {
        row: "window.workspace.essentials",
        state: |app| ticked(app.window.workspace_name == dock::ESSENTIALS),
        run: |app| arrange(app, dock::ESSENTIALS),
    },
    ShellRow {
        row: "window.workspace.numbers-at-letter",
        state: |app| ticked(app.window.workspace_name == dock::NUMBERS),
        run: |app| arrange(app, dock::NUMBERS),
    },
    ShellRow {
        row: "window.workspace.spacing-and-kerning",
        state: |app| ticked(app.window.workspace_name == dock::SPACING),
        run: |app| arrange(app, dock::SPACING),
    },
    ShellRow {
        row: "window.workspace.reset",
        state: on,
        run: |app| {
            let name = app.window.workspace_name.clone();
            let own = app.window.own_workspaces.iter().find(|(own, _)| *own == name).map(|(_, workspace)| Arc::clone(workspace));
            match own {
                Some(workspace) => app.window.arrange(&name, workspace),
                None => arrange(app, &name),
            }
        },
    },
    ShellRow { row: "window.control-bar.above-the-tabs", state: |app| ticked(!app.window.stand.on.contains(BAR_BELOW)), run: |app| bar(app, false) },
    ShellRow { row: BAR_BELOW, state: |app| ticked(app.window.stand.on.contains(BAR_BELOW)), run: |app| bar(app, true) },
    ShellRow { row: "window.hide-panels", state: |app| ticked(app.window.bare), run: |app| app.window.bare = !app.window.bare },
];

pub fn find(id: &str) -> Option<&'static ShellRow> {
    ROWS.iter().find(|row| row.row == id)
}

/// Closes the tab, or with the tab Glyphs in front the window.
fn close_tab(app: &mut App) {
    match app.window.stand.front {
        Front::Tab(id) => app.window.stand.front = app.desk().close(id),
        Front::Glyphs => closing::quit(&app.ctx),
    }
}

/// A new tab is empty and starts with the text cursor.
fn new_tab(app: &mut App) {
    if let Some(id) = app.desk().add(Vec::new()) {
        app.window.stand.front = Front::Tab(id);
        app.window.stand.tool = glyphcraft_kit::Tool::Text;
    }
}
