//! The workspaces (12.1.2): the three of the app and those a person saved. Each remembers what is moved in it, until Reset
//! brings its saved arrangement back. They belong to the app and hold for every font; a window has the one it shows.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use craft::behavior::dock::{DockEdge, NamedWorkspace, Node, Workspace, WorkspaceChrome, WorkspaceKeeps, WorkspaceSet};
use craft::ui::contract::{Bind, Props as _, Show as _, Sizing};
use craft::ui::runtime::focus::FocusRequest;
use craft::ui::text::TextField;
use egui::Ui;
use glyphcraft_kit::dialog::{Button, Dialog, Given, Role};
use glyphcraft_kit::letters::BezPath;
use glyphcraft_kit::list::{self, Kind};
use glyphcraft_kit::{RowState, gap};
use glyphcraft_widgets::blocks::{Arranged, PictureColumn, arrangement};
use serde::{Deserialize, Serialize};

use crate::app::App;
use crate::asking::{dialog, paragraph};
use crate::dock::{self, PAGE, PanelId};
use crate::rows::BAR_BELOW;
use crate::window::Window;

/// The most workspaces a person can have.
pub const MAX_OWN: usize = 50;
/// The longest name of one, in letters.
const MAX_NAME: usize = 60;
/// The width of the dialog for a new one, and of the question whether to delete one.
const NEW: f32 = 400.0;
const DELETE: f32 = 300.0;
/// The letters on the page of the picture.
const LETTERS: [char; 2] = ['A', 'V'];

type Arrangement = Workspace<PanelId>;

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct Workspaces {
    set: WorkspaceSet<PanelId>,
    /// The workspaces left with the control bar elsewhere than they were saved with, and whether it is below the page.
    bar_moved: BTreeMap<String, bool>,
    /// Those saved with the control bar below the page.
    bar_below: BTreeSet<String>,
    /// A panel opened from its icon closes with a click elsewhere (Auto-Collapse in the menu of the column).
    pub auto_collapse: bool,
    #[serde(skip)]
    asking: Option<(u64, Question)>,
}

/// What is asked, in the window that wanted it.
enum Question {
    New { name: String, fresh: bool },
    Delete { id: String },
}

impl Default for Workspaces {
    fn default() -> Workspaces {
        let mut workspaces = Workspaces {
            set: WorkspaceSet::new(Vec::new()),
            bar_moved: BTreeMap::new(),
            bar_below: BTreeSet::new(),
            auto_collapse: false,
            asking: None,
        };
        workspaces.fit();
        workspaces
    }
}

/// Whether the app has this panel now.
fn known(panel: &PanelId) -> bool {
    *panel == PAGE || dock::all().any(|own| own == *panel)
}

impl Workspaces {
    /// Brings what was read in step with the workspaces and panels the app has.
    pub fn fit(&mut self) {
        self.set.builtin = dock::BUILT_IN.iter().map(|(id, name, make)| NamedWorkspace::new(*id, *name, make())).collect();
        self.set.saved.truncate(MAX_OWN);
        let usual = dock::for_saved();
        for own in &mut self.set.saved {
            own.layout.reconcile(known, dock::permissions, &usual);
        }
        let layouts: BTreeMap<String, Arrangement> =
            self.set.builtin.iter().chain(&self.set.saved).map(|workspace| (workspace.id.clone(), workspace.layout.clone())).collect();
        self.set.edited.retain(|id, moved| {
            let Some(saved) = layouts.get(id) else { return false };
            moved.reconcile(known, dock::permissions, saved);
            true
        });
        if !layouts.contains_key(&self.set.current) {
            dock::ESSENTIALS.clone_into(&mut self.set.current);
        }
    }

    /// The workspace a new window shows.
    pub fn current(&self) -> &str {
        &self.set.current
    }

    pub fn name(&self, id: &str) -> &str {
        self.set.find(id).map_or("", |workspace| &workspace.name)
    }

    /// Those a person saved: id and name.
    pub fn own(&self) -> impl Iterator<Item = (&str, &str)> {
        self.set.saved.iter().map(|own| (own.id.as_str(), own.name.as_str()))
    }

    /// Whether something is asked about them.
    pub fn asks(&self) -> bool {
        self.asking.is_some()
    }

    fn own_id(&self, at: usize) -> Option<String> {
        self.set.saved.get(at).map(|own| own.id.clone())
    }

    /// How a workspace was left, else how it was saved, and whether the control bar is below the page.
    pub fn shown(&self, id: &str) -> Option<(Arrangement, bool)> {
        let layout = self.set.edited.get(id).or_else(|| self.set.find(id).map(|workspace| &workspace.layout))?;
        Some((layout.clone(), self.bar_moved.get(id).copied().unwrap_or_else(|| self.bar_below.contains(id))))
    }

    /// Remembers how a workspace looks now. One that looks as it was saved needs nothing remembered.
    fn note(&mut self, id: &str, live: &Arrangement, below: bool) {
        let Some(saved) = self.set.find(id) else { return };
        if saved.layout == *live {
            self.set.edited.remove(id);
        } else {
            self.set.edited.insert(id.to_owned(), live.clone());
        }
        if self.bar_below.contains(id) == below {
            self.bar_moved.remove(id);
        } else {
            self.bar_moved.insert(id.to_owned(), below);
        }
        id.clone_into(&mut self.set.current);
    }

    fn forget_moves(&mut self, id: &str) {
        self.set.edited.remove(id);
        self.bar_moved.remove(id);
    }
}

impl Window {
    /// Shows a workspace as it was left.
    pub fn show_workspace(&mut self, workspaces: &Workspaces, id: &str) {
        let Some((layout, below)) = workspaces.shown(id) else { return };
        id.clone_into(&mut self.workspace_id);
        Arc::make_mut(&mut self.workspace).replace(layout);
        self.folded.clear();
        self.flyout = None;
        self.bare = false;
        if below {
            self.stand.on.insert(BAR_BELOW);
        } else {
            self.stand.on.remove(BAR_BELOW);
        }
        self.noted = Some((Arc::clone(&self.workspace), below));
    }

    /// Closes the panels that stand in windows of their own, in a font window that opens beside another: there each would
    /// lie exactly over the same panel of the other. The workspace doesn't take that for a change.
    pub(crate) fn leave_pulled_out(&mut self) {
        let layout = self.workspace.layout();
        let out: Vec<PanelId> = dock::all().filter(|panel| layout.floating.iter().any(|window| window.contains(panel))).collect();
        for panel in out {
            let _ = Arc::make_mut(&mut self.workspace).set_visible(panel, false, None, false, dock::permissions);
        }
        if let Some((seen, _)) = &mut self.noted {
            *seen = Arc::clone(&self.workspace);
        }
    }
}

impl App {
    /// Remembers what was moved in the windows since the last call; the window in hand has the last word.
    pub(crate) fn note_workspaces(&mut self) {
        let workspaces = &mut self.workspaces;
        for window in self.beside.iter_mut().chain(std::iter::once(&mut self.window)) {
            let below = window.stand.on.contains(BAR_BELOW);
            if window.noted.as_ref().is_some_and(|(seen, bar)| Arc::ptr_eq(seen, &window.workspace) && *bar == below) {
                continue;
            }
            workspaces.note(&window.workspace_id, &window.arrangement(), below);
            window.noted = Some((Arc::clone(&window.workspace), below));
        }
    }

    pub(crate) fn choose_workspace(&mut self, id: &str) {
        self.note_workspaces();
        self.window.show_workspace(&self.workspaces, id);
        id.clone_into(&mut self.workspaces.set.current);
    }

    /// Brings back the arrangement the workspace was saved with.
    pub(crate) fn reset_workspace(&mut self) {
        let id = self.window.workspace_id.clone();
        self.workspaces.forget_moves(&id);
        self.window.show_workspace(&self.workspaces, &id);
    }

    /// Brings back an arrangement that can be shown when that of the window in hand can't: as the workspace was saved, else the
    /// first of the app.
    pub(crate) fn mend_workspace(&mut self) {
        self.reset_workspace();
        if self.window.workspace.validate().is_err() {
            self.window.show_workspace(&self.workspaces, dock::ESSENTIALS);
        }
        self.window.say = "The panels could not be shown as they were left. They stand as at the start again.".to_owned();
        self.ctx.request_repaint();
    }

    pub(crate) fn choose_own_workspace(&mut self, at: usize) {
        if let Some(id) = self.workspaces.own_id(at) {
            self.choose_workspace(&id);
        }
    }

    pub(crate) fn ask_new_workspace(&mut self) {
        self.workspaces.asking = Some((self.window.id, Question::New { name: String::new(), fresh: true }));
    }

    pub(crate) fn ask_delete_workspace(&mut self, at: usize) {
        self.workspaces.asking = self.workspaces.own_id(at).map(|id| (self.window.id, Question::Delete { id }));
    }

    /// Whether another workspace can be saved.
    pub(crate) fn new_workspace_state(&self) -> RowState {
        RowState { enabled: self.workspaces.set.saved.len() < MAX_OWN, checked: None }
    }

    fn save_workspace(&mut self, name: &str) {
        self.note_workspaces();
        let below = self.window.stand.on.contains(BAR_BELOW);
        let layout = self.window.arrangement();
        match self.workspaces.set.save(name, layout, WorkspaceChrome::default(), WorkspaceKeeps::NONE) {
            Ok(id) => {
                if below {
                    self.workspaces.bar_below.insert(id.clone());
                }
                self.window.workspace_id = id;
            }
            // The button is gray for a name that can't be used.
            Err(e) => log::warn!("the workspace {name} is not saved: {e:?}"),
        }
    }

    /// Deletes a workspace of the person's own. A window that shows it goes to the first of the app.
    fn delete_workspace(&mut self, id: &str) {
        let workspaces = &mut self.workspaces;
        workspaces.set.saved.retain(|own| own.id != id);
        workspaces.forget_moves(id);
        workspaces.bar_below.remove(id);
        if workspaces.set.current == id {
            dock::ESSENTIALS.clone_into(&mut workspaces.set.current);
        }
        for window in std::iter::once(&mut self.window).chain(&mut self.beside).filter(|window| window.workspace_id == id) {
            window.show_workspace(&self.workspaces, dock::ESSENTIALS);
        }
    }
}

/// Shows the question: a name for a new workspace (23.7.4), or whether to delete one (23.7.5).
pub fn show(ui: &mut Ui, app: &mut App) {
    let Some((window, question)) = app.workspaces.asking.take() else { return };
    if window != app.window.id {
        // The question goes with its window.
        if app.windows.order.contains(&window) {
            app.workspaces.asking = Some((window, question));
        }
        return;
    }
    let letters = app.picture_letters();
    let letters = letters.as_ref().map(|(letters, em)| (letters.iter().map(|(path, width)| (path.as_ref(), *width)).collect::<Vec<_>>(), *em));
    let letters: Option<(&[(&BezPath, f64)], u16)> = letters.as_ref().map(|(letters, em)| (letters.as_slice(), *em));
    match question {
        Question::New { mut name, mut fresh } => {
            let taken = app.workspaces.set.check_name(&name).map_or(!name.trim().is_empty(), |(_, own)| own.is_some());
            let ready = !taken && !name.trim().is_empty();
            let arranged = pictured(&app.window.arrangement(), app.window.stand.on.contains(BAR_BELOW));
            let buttons = vec![Button::cancel(), Button::action("Create").ready(ready)];
            let given = dialog(ui, &Dialog::new("newWorkspace", "New Workspace", NEW, buttons), |ui| {
                ui.horizontal(|ui| {
                    arrangement(ui, "The arrangement now", &arranged, letters);
                    ui.add_space(gap::M);
                    // The sentence stands under the field, beside the picture: the window has the room for it there.
                    ui.vertical(|ui| {
                        let field = TextField::new("Name".to_owned(), Bind::bound(&mut name))
                            .sizing(Sizing::FillWidth)
                            .limit(MAX_NAME)
                            .id_salt("workspace name");
                        let field = if fresh { field.request_focus(FocusRequest::Take) } else { field };
                        field.show(ui);
                        if taken {
                            paragraph(ui, "This name exists already.");
                        }
                    });
                });
                if ui.is_enabled() {
                    fresh = false;
                }
            });
            match given {
                Given::Nothing => app.workspaces.asking = Some((window, Question::New { name, fresh })),
                Given::Button(1) if ready => app.save_workspace(&name),
                Given::Button(_) | Given::Closed => {}
            }
        }
        Question::Delete { id } => {
            let title = format!("Delete “{}”?", app.workspaces.name(&id));
            let arranged = app.workspaces.shown(&id).map(|(layout, below)| pictured(&layout, below)).unwrap_or_default();
            let buttons = vec![Button::new("Delete", Role::Loses), Button::cancel()];
            let given = dialog(ui, &Dialog::question("deleteWorkspace", title, DELETE, buttons), |ui| {
                arrangement(ui, "Its arrangement", &arranged, letters);
            });
            match given {
                Given::Nothing => app.workspaces.asking = Some((window, Question::Delete { id })),
                Given::Button(0) => app.delete_workspace(&id),
                Given::Button(_) | Given::Closed => {}
            }
        }
    }
}

/// What the small picture of an arrangement shows.
fn pictured(workspace: &Arrangement, below: bool) -> Arranged {
    fn walk(node: &Node<PanelId>, found: &mut Arranged) {
        match node {
            Node::Split { first, second, .. } => {
                walk(first, found);
                walk(second, found);
            }
            Node::Dock { side, columns, .. } => {
                let columns = columns.iter().map(|column| PictureColumn { panels: column.groups.len(), iconic: column.iconic });
                match side {
                    DockEdge::Start => found.start.extend(columns),
                    _ => found.end.extend(columns),
                }
            }
            _ => {}
        }
    }
    let layout = workspace.layout();
    let mut found = Arranged { bar_below: below, floating: layout.floating.len(), ..Arranged::default() };
    if let Some(root) = &layout.root {
        walk(root, &mut found);
    }
    found
}

impl App {
    /// The letters on the page of the picture, from the font of the window in hand; `None` without a font that has them.
    fn picture_letters(&self) -> Option<(Vec<(Arc<BezPath>, f64)>, u16)> {
        self.read(|cx| {
            let (doc, master) = cx.doc().zip(cx.master())?;
            let letter = |c: char| {
                let glyph = doc.font.encoded_glyph(u32::from(c))?;
                let width = glyph.layer(master)?.width;
                let outline = cx.letters.outline(doc, &glyph.name, master).filter(|path| !path.elements().is_empty())?;
                Some((outline, width))
            };
            let letters: Option<Vec<_>> = LETTERS.into_iter().map(letter).collect();
            Some((letters?, doc.font.units_per_em))
        })
    }
}
