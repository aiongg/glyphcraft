//! The menu rows the shell carries out itself: tabs, workspaces, the window. All others belong to the parts (`RowDef`) or
//! open a panel, a window or a dialog.

use craft::host::target::WindowState;
use craft::ui::runtime::windows::{WindowAction, WindowHost};
use glyphcraft_kit::cx::FULL_SCREEN;
use glyphcraft_kit::list::{self, Kind};
use glyphcraft_kit::{Desk, Fit, Front, RowState, Tool, json};
use glyphcraft_state::{Drawing, Tab};

use crate::app::App;
use crate::closing::Then;
use crate::surfaces::opened_by;
use crate::window::Window;
use crate::windows::SETTINGS;
use crate::workspaces::BarPlace;
use crate::{dock, tools};

/// A row the shell carries out.
pub struct ShellRow {
    pub row: &'static str,
    pub state: fn(&App) -> RowState,
    pub run: fn(&mut App),
}

pub const GLYPH_INFO: &str = "window.glyph-info";
pub const HIDE_PANELS: &str = "window.hide-panels";
/// The control bar stands in a row below the canvas.
pub const BAR_BELOW: &str = "window.control-bar.below-the-canvas";
/// The control bar floats over the foot of the canvas.
pub const BAR_BOTTOM: &str = "window.control-bar.bottom-of-canvas";
/// The row that quits.
pub const QUIT: &str = "glyphcraft.quit-glyphcraft";
pub const UNDO: &str = "edit.undo";
pub const REDO: &str = "edit.redo";
/// The rows of the clipboard, which go to the window with the keys.
pub const CUT: &str = "edit.cut";
pub const COPY: &str = "edit.copy";
pub const PASTE: &str = "edit.paste";
pub const SELECT_ALL: &str = "edit.select-all";
/// The rows whose keys mean something in every text field; Cut, Copy and Paste never leave a field.
pub const OF_FIELDS: [&str; 5] = [SELECT_ALL, "edit.undo", "edit.redo", "edit.delete", "glyph.delete-glyph"];
pub const CLIP: [&str; 3] = [CUT, COPY, PASTE];
/// The menu row under which a debug build lists every part, to open those no menu opens.
pub const OPEN_PART: &str = "parts.";
/// The masters ⌘1 to ⌘9 show, each with its number after it.
pub const MASTER: &str = "view.master-";
/// The rows of the open fonts in the Window menu, each with its place after it, and how many get one.
pub const OPEN_FONT: &str = "window.font-";
pub const MOST_FONTS: usize = 64;
/// The rows of the fonts opened last, each with its place after it.
pub const OPEN_RECENT: &str = "file.open-recent.at-";
/// The row of the list that stands for them, and the one that empties the list.
pub const RECENT_FONTS: &str = "file.open-recent.recent-fonts";
/// The rows of a person's own workspaces, to show and to delete one, each with its place after it, and the rows of the list
/// that stand for them.
pub const OWN_WORKSPACE: &str = "window.workspace.own-";
pub const DELETE_OWN: &str = "window.workspace.delete-own-";
pub const OWN_WORKSPACES: &str = "window.workspace.your-workspaces";
pub const DELETABLE: &str = "window.workspace.delete-workspace.your-own-workspaces";
const DELETE_WORKSPACE: &str = "window.workspace.delete-workspace";
const CLEAR_RECENT: &str = "file.open-recent.clear-menu";

fn on(_: &App) -> RowState {
    RowState::ON
}

fn when(enabled: bool) -> RowState {
    RowState { enabled, checked: None }
}

fn ticked(checked: bool) -> RowState {
    RowState { enabled: true, checked: Some(checked) }
}

/// Whether Undo or Redo is about the lines, and the step of the font that comes next here is older (for Redo: newer): what
/// was typed counts while no letter is open (with the Text tool, or with none opened), a letter that took the place of
/// another with every tool.
pub fn of_text(app: &App, row: &str) -> bool {
    (app.window.stand.tool == Tool::Text || of_exchange(app, row) || tab(app).is_some_and(|tab| tab.open_letter().is_none()))
        && app.apart().is_none()
        && app.window.at_work.is_none()
        && tab(app).is_some_and(|tab| match row {
            UNDO => tab.can_undo(app.window.steps.next(UNDO)),
            REDO => tab.can_redo(app.window.steps.next(REDO)),
            _ => false,
        })
}

/// Whether the change of the lines that Undo or Redo comes to put a letter in the place of another.
pub fn of_exchange(app: &App, row: &str) -> bool {
    tab(app).is_some_and(|tab| tab.exchanged(row == UNDO))
}

/// Whether Undo or Redo has a step to come to.
fn has_step(app: &App, row: &str) -> RowState {
    when(app.is_step_of_window(row) || of_text(app, row) || app.window.steps.next(row).is_some())
}

/// One step of the window with the keys or of the text, else one of the font.
fn step(app: &mut App, row: &str, of_tab: fn(&mut Tab) -> bool) {
    app.note_steps();
    let mut done = app.step_of_window(row);
    if !done && of_text(app, row) {
        change_tab(app, |tab| done = of_tab(tab));
    }
    if !done {
        app.font_step_by(row);
    }
}

fn front(app: &mut App, change: impl FnOnce(&mut Desk, Front) -> Front) {
    let now = app.window.stand.front;
    app.window.stand.front = change(app.desk(), now);
}

/// The tab `by` steps on in the row of this window, over those another window holds.
fn next_tab(app: &mut App, by: isize) {
    let lists = |now: Front| match now {
        Front::Glyphs => true,
        Front::Tab(id) => app.window.tabs.lists(id),
    };
    let Some(desk) = app.desk_now() else { return };
    let mut to = app.window.stand.front;
    for _ in 0..=desk.tabs().len() {
        to = desk.step(to, by);
        if lists(to) {
            break;
        }
    }
    app.window.stand.front = to;
}

/// The tab this window shows; `None` in the Glyphs view.
fn tab(app: &App) -> Option<&Tab> {
    app.desk_now()?.front(app.window.stand.front)
}

fn change_tab(app: &mut App, change: impl FnOnce(&mut Tab)) {
    if let Front::Tab(id) = app.window.stand.front
        && let Some(tab) = app.desk().tab_mut(id)
    {
        change(tab);
    }
}

/// Whether a row would change the font in front while a command works on it: it is gray then. What only shows something, or
/// waits for the command as Save does, stays.
pub fn changes_font(app: &App, id: &str) -> bool {
    /// The rows of the menus that change fonts which don't change one. Windows such as Font Info open: one looks there.
    const LOOKS: &[&str] = &[
        COPY,
        SELECT_ALL,
        "edit.deselect-all",
        "edit.find-glyph",
        "edit.sample-text",
        "edit.show-all-masters",
        "edit.kerning-groups",
        "font.font-info",
        "font.check",
        "font.compare",
        "font.links",
    ];
    const CHANGES: &[&str] = &["file.revert", "file.browse-versions", "file.what-is-missing", "file.import."];
    if !app.is_busy(app.window.font) || LOOKS.contains(&id) {
        return false;
    }
    if [UNDO, REDO].contains(&id) {
        return !of_text(app, id) && !app.is_step_of_window(id);
    }
    // In a line of text, and in a field, they are about the words.
    let words = app.window.stand.tool == Tool::Text && tab(app).is_some() || crate::apart::text_field(&app.ctx) || app.apart().is_some();
    if id.starts_with("edit.") {
        return !words;
    }
    ["font.", "glyph.", "path.", "filter."].iter().chain(CHANGES).any(|start| id.starts_with(start))
}

pub const BEHIND_DIALOG: &str = "Close the open dialog first";

/// Whether an open dialog, such as that of a filter, would keep what the row `id` opens from every click: a window, or a font,
/// which gets one. Settings lies over the dialog.
pub fn behind_dialog(app: &App, id: &str) -> bool {
    const FONTS: &[&str] = &["file.new", "file.new-from-languages", "file.new-icon-set", "file.open", "file.browse-versions", "window.new-window"];
    let window = || list::rows().get(id).and_then(|row| opened_by(row)).filter(|part| part.kind == Kind::Window && part.id != SETTINGS);
    app.all().any(Window::dialog_waits)
        && (FONTS.contains(&id) || [OPEN_RECENT, OPEN_FONT].iter().any(|start| id.starts_with(start)) || window().is_some())
}

/// Whether a row can be used on the start screen.
pub fn without_font(id: &str) -> bool {
    const FILE: &[&str] =
        &["file.new", "file.new-from-languages", "file.new-icon-set", "file.open", "file.close-window", "file.close-tab", FULL_SCREEN];
    FILE.contains(&id) || ["file.open-recent", "glyphcraft.", "help.", OPEN_PART, OPEN_FONT].iter().any(|start| id.starts_with(start))
}

/// Whether the key of a row works while a window such as Font Info has the keys. Those that change the open letter don't.
pub fn anywhere(id: &str) -> bool {
    ["file.", "window.", "glyphcraft.", "help."].iter().any(|start| id.starts_with(start)) || id == "font.font-info"
}

/// Whether the key of a row works in a window beside the font's: what works anywhere, Undo and Redo, and in a pulled-out
/// panel the view of the window it belongs to.
pub fn beside(id: &str, panel: bool) -> bool {
    anywhere(id) || matches!(id, "edit.undo" | "edit.redo") || panel && id.starts_with("view.")
}

static ROWS: &[ShellRow] = &[
    ShellRow { row: "file.new", state: on, run: |app| app.open_with("file.new", &json!({})) },
    ShellRow { row: "file.new-icon-set", state: on, run: |app| app.open_with("file.new", &json!({ "familyName": "Icons", "glyphs": "none" })) },
    ShellRow { row: "file.open", state: on, run: App::ask_open },
    ShellRow { row: CLEAR_RECENT, state: |app| when(!app.recent.files.is_empty()), run: App::clear_recent },
    ShellRow { row: "file.save", state: |app| when(app.doc().is_some()), run: |app| app.save(app.whose()) },
    ShellRow { row: "file.save-as", state: |app| when(app.doc().is_some()), run: |app| app.ask_save(app.whose(), None) },
    ShellRow { row: "file.close-tab", state: on, run: close_front },
    ShellRow { row: "file.close-window", state: on, run: |app| app.leave(Then::Close(app.window.id)) },
    ShellRow { row: QUIT, state: on, run: |app| app.leave(Then::Quit) },
    ShellRow {
        row: "file.revert",
        state: |app| when(app.doc().is_some_and(|doc| doc.modified() && doc.path.is_some())),
        run: |app| {
            if let Some(font) = app.window.font {
                app.leave(Then::Revert(font));
            }
        },
    },
    ShellRow { row: UNDO, state: |app| has_step(app, UNDO), run: |app| step(app, UNDO, Tab::undo) },
    ShellRow { row: REDO, state: |app| has_step(app, REDO), run: |app| step(app, REDO, Tab::redo) },
    ShellRow {
        row: "edit.new-line",
        state: |app| when(tab(app).is_some()),
        run: |app| {
            tools::choose(app, Tool::Text);
            change_tab(app, Tab::new_line);
        },
    },
    ShellRow {
        row: "edit.show-all-masters",
        state: |app| when(tab(app).is_some_and(|tab| !tab.is_empty()) && app.doc().is_some_and(|doc| doc.font.masters.len() > 1)),
        run: |app| {
            let masters: Vec<String> = app.doc().into_iter().flat_map(|doc| doc.font.masters.iter()).map(|master| master.id.clone()).collect();
            change_tab(app, |tab| {
                tab.show_masters(&masters);
                if tab.shown.large {
                    tab.fit = Some(Fit::Line);
                }
            });
        },
    },
    ShellRow {
        row: "path.edit-background",
        state: |app| {
            tab(app)
                .filter(|tab| tab.open_letter().is_some())
                .map_or(RowState::OFF, |tab| ticked(tab.drawing().is_some_and(|drawing| drawing.background && !drawing.mask)))
        },
        run: |app| {
            change_tab(app, |tab| {
                let now = tab.drawing().cloned().unwrap_or_default();
                // From a mask it goes to what is drawn in front of its picture.
                tab.open_drawing(Drawing { background: !now.background && !now.mask, mask: false, ..now });
            });
        },
    },
    ShellRow {
        row: "glyph.create-component-from-selection",
        state: |app| {
            let part = |tab: &Tab| tab.open_letter().is_some() && !(tab.selection.points.is_empty() && tab.selection.shapes.is_empty());
            when(tab(app).is_some_and(part))
        },
        run: |app| app.window.open("23.2.8"),
    },
    ShellRow { row: "view.glyphs", state: |app| ticked(app.window.stand.front == Front::Glyphs), run: |app| app.window.stand.front = Front::Glyphs },
    ShellRow { row: "view.new-tab", state: on, run: new_tab },
    ShellRow { row: "view.next-tab", state: on, run: |app| next_tab(app, 1) },
    ShellRow { row: "view.previous-tab", state: on, run: |app| next_tab(app, -1) },
    ShellRow { row: "view.reopen-closed-tab", state: can_reopen, run: reopen_tab },
    ShellRow { row: "window.reopen-closed-tab", state: can_reopen, run: reopen_tab },
    ShellRow { row: "window.new-window", state: on, run: App::new_window },
    ShellRow {
        row: "window.workspace.essentials",
        state: |app| ticked(app.window.workspace_id == dock::ESSENTIALS),
        run: |app| app.choose_workspace(dock::ESSENTIALS),
    },
    ShellRow {
        row: "window.workspace.spacing-and-kerning",
        state: |app| ticked(app.window.workspace_id == dock::SPACING),
        run: |app| app.choose_workspace(dock::SPACING),
    },
    ShellRow { row: "window.workspace.reset", state: on, run: App::reset_workspace },
    ShellRow { row: "window.workspace.new-workspace", state: App::new_workspace_state, run: App::ask_new_workspace },
    // Gray until there is one of one's own; then a submenu.
    ShellRow { row: DELETE_WORKSPACE, state: |_| when(false), run: |_| {} },
    ShellRow {
        row: "window.control-bar.above-the-tabs",
        state: |app| ticked(app.window.bar_place() == BarPlace::Above),
        run: |app| app.window.set_bar_place(BarPlace::Above),
    },
    ShellRow { row: BAR_BELOW, state: |app| ticked(app.window.bar_place() == BarPlace::Below), run: |app| app.window.set_bar_place(BarPlace::Below) },
    ShellRow {
        row: BAR_BOTTOM,
        state: |app| ticked(app.window.bar_place() == BarPlace::Bottom),
        run: |app| app.window.set_bar_place(BarPlace::Bottom),
    },
    ShellRow { row: "view.previous-master", state: |app| when(several_masters(app)), run: |app| step_master(app, false) },
    ShellRow { row: "view.next-master", state: |app| when(several_masters(app)), run: |app| step_master(app, true) },
    ShellRow { row: FULL_SCREEN, state: on, run: turn_full_screen },
    ShellRow { row: crate::help::ROW, state: on, run: crate::help::open_front },
    ShellRow { row: HIDE_PANELS, state: |app| ticked(app.window.bare), run: |app| app.window.bare = !app.window.bare },
];

/// The window of the system that the window in hand is drawn in.
fn own_window(app: &App) -> egui::ViewportId {
    app.window.viewport.unwrap_or(egui::ViewportId::ROOT)
}

pub fn full_screen(app: &App) -> bool {
    WindowHost::of(&app.ctx).facts(own_window(app)).is_some_and(|facts| facts.state == WindowState::Fullscreen)
}

/// Into full screen, or back. On Windows the two states never overlap: a maximized window that goes full screen leaves the
/// taskbar in front of it, black (winit#4756), so it is restored before and maximized again after.
fn turn_full_screen(app: &mut App) {
    let (host, window) = (WindowHost::of(&app.ctx), own_window(app));
    let maximized = host.facts(window).is_some_and(|facts| facts.state == WindowState::Maximized);
    if full_screen(app) {
        host.act(window, WindowAction::SetFullscreen(false));
        if std::mem::take(&mut app.window.was_maximized) {
            host.act(window, WindowAction::SetMaximized(true));
        }
    } else {
        app.window.was_maximized = cfg!(windows) && maximized;
        if app.window.was_maximized {
            host.act(window, WindowAction::SetMaximized(false));
        }
        host.act(window, WindowAction::SetFullscreen(true));
    }
}

fn can_reopen(app: &App) -> RowState {
    let has = |name: &str| app.doc().is_some_and(|doc| doc.font.glyph(name).is_some());
    when(app.desk_now().is_some_and(|desk| desk.can_reopen(has)))
}

fn reopen_tab(app: &mut App) {
    let Some(font) = app.doc().map(|doc| std::sync::Arc::clone(&doc.font)) else { return };
    front(app, |desk, now| desk.reopen(|name| font.glyph(name).is_some()).map_or(now, Front::Tab));
}

/// Why a row of the shell is gray when it is.
pub fn needs(id: &str) -> Option<&'static str> {
    Some(match id {
        "edit.undo" => "There is nothing to undo",
        "edit.redo" => "There is nothing to redo",
        "file.revert" => "The font has no changes since the last save",
        "view.reopen-closed-tab" | "window.reopen-closed-tab" => "There is no closed tab to reopen",
        CLEAR_RECENT => "No font was opened yet",
        "path.edit-background" => "Open a letter first",
        "edit.new-line" => "Open a tab first",
        "view.previous-master" | "view.next-master" => "Needs a font with several masters",
        "edit.show-all-masters" => "Needs an open letter and a font with several masters",
        DELETE_WORKSPACE => "You have no workspace of your own",
        "edit.cut" | "edit.copy" | "edit.deselect-all" => "Select something first",
        "edit.paste" | "edit.delete" | "edit.paste-after" | "edit.add-placeholder" => "Open a letter first",
        "view.zoom-to-selection" => "Select something in the open letter first",
        "view.zoom-in" | "view.zoom-out" | "view.zoom-to-letter" | "view.zoom-to-all-lines" | "view.actual-size" => "Open a tab first",
        "glyph.create-component-from-selection" => "Select shapes or nodes in the open letter first",
        "glyph.delete-glyph" => "Select glyphs in the Glyphs view first",
        "glyph.duplicate"
        | "glyph.update-glyph-info"
        | "glyph.create-composite"
        | "glyph.decompose"
        | "glyph.set-anchors"
        | "glyph.reset-anchors" => "Open a letter or select glyphs first",
        _ => return None,
    })
}

pub fn find(id: &str) -> Option<&'static ShellRow> {
    ROWS.iter().find(|row| row.row == id)
}

fn several_masters(app: &App) -> bool {
    app.doc().is_some_and(|doc| doc.font.masters.len() > 1)
}

/// Shows the master beside the one in hand; after the last one comes the first.
fn step_master(app: &mut App, on: bool) {
    app.with_cx(|cx| {
        let (Some(font), Some(now)) = (cx.font(), cx.master()) else { return };
        let count = font.masters.len();
        let Some(at) = font.masters.iter().position(|master| master.id == now) else { return };
        let to = if on { at.saturating_add(1) } else { at.saturating_add(count).saturating_sub(1) };
        let Some(master) = to.checked_rem(count).and_then(|to| font.masters.get(to)) else { return };
        let id = master.id.clone();
        cx.desk(move |desk, stand| desk.show_master(stand, &id));
    });
}

/// Closes the window such as Font Info or a pulled-out panel that is in front, else the tab, or with the tab Glyphs in front the window.
pub(crate) fn close_front(app: &mut App) {
    if app.finish_first(crate::finishing::After::CloseFront) {
        return;
    }
    if let Some(part) = app.window.part_in_front.take() {
        return app.close_part(part);
    }
    if app.window.close_pulled_out(WindowHost::of(&app.ctx).key_window()) {
        return;
    }
    match app.window.stand.front {
        Front::Tab(id) => app.window.stand.front = app.desk().close(id),
        Front::Glyphs => app.leave(Then::Close(app.window.id)),
    }
}

/// A new tab is empty, starts with the text cursor and is in the master in hand.
fn new_tab(app: &mut App) {
    let master = app.read(|cx| cx.master().map(str::to_owned));
    if let Some(id) = app.desk().add(Vec::new()) {
        if let Some(line) = app.desk().tab_mut(id).and_then(|tab| tab.line_mut(0)) {
            line.master = master;
        }
        app.window.stand.front = Front::Tab(id);
        app.window.stand.tool = glyphcraft_kit::Tool::Text;
    }
}
