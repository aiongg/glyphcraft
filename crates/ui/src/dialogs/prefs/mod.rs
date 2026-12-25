//! Settings in the window with places (`app.settings`), called Preferences on Windows and Linux: the sections in a list
//! at the left with a search field above it, the shown section at the right, Cancel and OK below. The window without
//! places keeps its own (`dialogs/settings.rs`); both read and write the same settings.
//!
//! craft pads the title row and the body alike, by its roomy padding; the lines of the window go from edge to edge, so
//! the body takes the margin back and draws the line under the title itself.
//!
//! A change acts at once. OK keeps the changes; Cancel, Escape and the close box put the settings back as they were when
//! the window opened (`app.settings {cancel: true}`). Escape in a field leaves the field first, and during a drag it gives up
//! the drag. In the search field Escape empties the field, and in an empty one it cancels; Down and Enter go to the first
//! thing found. A control that gets the keyboard scrolls into view. A row whose value differs from its default has Reset
//! beside it, but for the two sets of themes, where one picks another; the sign beside the section's title resets the
//! section, the themes too. Below [`NARROW`] points the list is a field at the top.
//!
//! | Module | Holds |
//! |---|---|
//! | [`table`] | every row: its section and group, what it shows, what a choice writes, what Reset gives back |
//! | [`rows`] | how a row stands |
//! | [`page`] | the body of a section and the rows a search finds |
//! | [`theme`] | the themes as pictures |
//! | [`canvas`] | the colours of the canvas |
//! | [`preview`] | the piece of a line the canvas colours are tried on |
//! | [`lists`] | Sample Texts, Word Lists, Languages |
//! | [`other`] | Device Preview and Extensions |
//! | `agents` | AI Agents, not on the web |
//! | [`model`] | what the window shows, copied from the app each pass |

#[cfg(not(target_arch = "wasm32"))]
pub mod agents;
pub mod canvas;
pub mod lists;
pub mod model;
pub mod other;
pub mod page;
pub mod preview;
pub mod rows;
pub mod table;
pub mod theme;
pub mod words;

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod agents_tests;
#[cfg(test)]
mod tests;

use craft::theme_store::AppearanceAction;
use craft::ui::contract::{Bind, Props as _, ShowContainer as _};
use craft::ui::dialog::{Dialog, DialogHost, DialogId, DialogResult, DialogStack, StackDialog, dialog_id};
use craft::ui::runtime::env::Env;
use craft::ui::runtime::keys;
use craft::ui::runtime::overlay::{Backdrop, CloseReason};
use egui::{Align2, Key, Layout, Rect, Role, ScrollArea, Sense, Ui, Vec2, WidgetInfo, pos2, vec2};
use serde_json::{Value, json};

use self::model::Model;
use self::table::Page;
use self::words::PrefsWords;
use super::languages::LanguagesWords;
use super::windows;
use super::word_lists::WordListsWords;
use crate::app::suite::Suite;
use crate::app::{GlyphCraftApp, Msg};
use crate::places::kit::panel::{self, Button, Choice, DialogPress, List, Text};
use crate::places::kit::{self, Icon, Way};
use crate::places::tokens::{Look, bold, font, part};

/// The size the window opens at.
const SIZE: Vec2 = vec2(760.0, 620.0);
/// The least size of the window: a list still shows rows.
const LEAST: Vec2 = vec2(360.0, 400.0);
/// More than craft's title row and pads take of [`SIZE`].
const HEAD: f32 = 80.0;
/// The room at the two sides of a section, from the line of the list and to the edge of the window.
const PAGE_START: f32 = 20.0;
const PAGE_END: f32 = part::L;
/// The width of the list of sections.
const LIST: f32 = 184.0;
/// Narrower than this the list is a field at the top.
pub const NARROW: f32 = 640.0;
/// The height of one section in the list.
const ENTRY: f32 = 28.0;
/// The most characters searched for.
const MAX_FIND: usize = 80;

/// What the window asks of the app that no command of the engine does.
#[derive(Clone, Debug, PartialEq)]
pub enum Asked {
    Library(AppearanceAction),
    ApplyMine,
    Retry,
    Dismiss,
    ChooseProgram,
    /// The folder agents save to when `write`, else the one they open from.
    #[cfg(not(target_arch = "wasm32"))]
    ChooseAgentsFolder {
        write: bool,
    },
}

/// What the window keeps of its own while it is open.
#[derive(Default)]
pub struct Local {
    /// What is typed into the search field.
    pub find: String,
    /// The search field had the keyboard in the pass before.
    pub find_held: bool,
    /// The search field asks for the keyboard until it has it.
    pub take_find: bool,
    /// Down or Enter in the search field: after this pass the keyboard goes to the first thing found.
    pub to_found: Option<u64>,
    /// Escape in the empty search field: the window closes as for Cancel.
    pub cancel: bool,
    /// The pictures of the themes.
    pub tiles: theme::Tiles,
    /// The text field of the Extensions section's Add.
    pub new_index: crate::dialogs::extension_indexes::NewIndex,
    pub shortcuts: crate::dialogs::settings_shortcuts::ShortcutsInPage,
    /// The section whose body stood last, so that a new one starts at its top.
    pub shown: Option<Page>,
    /// The drag of a number that goes on.
    pub drag: Option<rows::Drag>,
}

/// The window on the dialog host.
pub struct PrefsDialog {
    id: DialogId,
    pub model: Model,
    pub local: Local,
    pub outbox: Vec<Msg>,
    pub asked: Vec<Asked>,
    /// The app closed the window: the next pass ends the dialog.
    pub close: bool,
}

impl PrefsDialog {
    fn new(model: Model) -> PrefsDialog {
        PrefsDialog { id: dialog_id("glyphcraft.prefs"), model, local: Local::default(), outbox: Vec::new(), asked: Vec::new(), close: false }
    }

    /// Before a pass: what the app holds now, and what the window asked of it.
    fn sync(&mut self, app: &mut GlyphCraftApp) {
        for asked in std::mem::take(&mut self.asked) {
            carry_out(app, asked);
        }
        if let Some(suite) = &mut app.suite {
            if let Some(theme) = suite.take_imported() {
                let draft = &mut app.view.settings.draft;
                draft.change = std::mem::take(&mut draft.change).then(theme);
                app.view.settings.section = Page::Theme.id().to_string();
            }
            suite.preview(Some(&app.view.settings.draft));
        }
        self.local.shortcuts.sync(app);
        self.model = Model::of(app);
        self.local.tiles.sync(app);
    }
}

fn carry_out(app: &mut GlyphCraftApp, asked: Asked) {
    #[cfg(not(target_arch = "wasm32"))]
    if let Asked::ChooseAgentsFolder { write } = asked {
        agents::choose(app, write);
        return;
    }
    if asked == Asked::ChooseProgram {
        let w = app.tongue.words::<PrefsWords>();
        let request = craft::host::PickRequest::open("program").title(w.choose_program.as_str().trim_end_matches('…'));
        app.picks.pick(&app.host, &app.session, request, w.no_picker.as_str(), |path| {
            let path = path.to_str()?.to_string();
            Some(Msg::run("settings.set", json!({ "id": "export.ttfAutohintBinary", "value": path })))
        });
        return;
    }
    let Some(suite): Option<&mut Suite> = app.suite.as_mut() else { return };
    match asked {
        Asked::Library(action) => {
            if let Err(why) = suite.run(action) {
                app.status = why.to_string();
            }
        }
        Asked::ApplyMine => suite.apply_mine(),
        Asked::Retry => suite.retry(),
        Asked::Dismiss => suite.dismiss(),
        Asked::ChooseProgram => {}
        #[cfg(not(target_arch = "wasm32"))]
        Asked::ChooseAgentsFolder { .. } => {}
    }
}

fn shell(id: &str, params: Value) -> Msg {
    Msg::Shell(craft::ui::runtime::commands::CommandRef::with_params(id, params))
}

/// Picks a section.
pub(crate) fn pick(page: Page) -> Msg {
    shell("app.settings", json!({ "section": page.id() }))
}

impl StackDialog for PrefsDialog {
    /// What OK still has to post: the click on it may have ended an edit in a field. `None` when the app closed the window.
    type Result = Option<Vec<Msg>>;

    fn id(&self) -> DialogId {
        self.id
    }

    fn show(&mut self, ui: &mut Ui, _: &DialogStack) -> Option<DialogResult<Self::Result>> {
        if self.close {
            return Some(DialogResult::Ok(None));
        }
        ui.data_mut(|d| d.insert_temp(drawn(), true));
        let w = Env::of(ui).words::<PrefsWords>();
        let title = if cfg!(target_os = "macos") { w.title.clone() } else { w.title_pc.clone() };
        let dialog = Dialog::new(title).id_salt("glyphcraft.prefs").opened(Bind::given(true)).roomy(true).title_rule(false);
        let dialog = dialog.backdrop(Backdrop::None).escape_leaves_fields(true);
        let margin = Env::of(ui).tokens.space.pad.roomy;
        let PrefsDialog { model, local, outbox, asked, .. } = self;
        let mut press = None;
        // Until the button comes up an Escape is the drag's, also where craft hands it to the dialog: one that follows the
        // Escape that gave the drag up changes nothing.
        let dragged = held(ui, local);
        // A scrolling body gets a room taller than the window, with the foot below what shows: the parts that can be
        // long scroll by themselves.
        let dialog = windows::listing(ui, "settings", SIZE)(dialog).overlay(|overlay| overlay.body_scroll(false).min_size(LEAST));
        let shown = dialog.show(ui, |ui, cx| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            if !ui.is_sizing_pass() && !keys::escape_places(ui.ctx()).is_empty() {
                give_up(ui, local, outbox);
            }
            // What shows of the body with its bottom margin: down to the end of the dialog, and of the window.
            let room = ui.available_rect_before_wrap();
            let bottom = (cx.rect.bottom() + margin).min(ui.ctx().content_rect().bottom());
            if ui.is_sizing_pass() || !bottom.is_finite() || bottom <= room.top() {
                press = body(ui, model, local, &w, outbox, asked);
                return;
            }
            // craft clips at the margin that the window takes back.
            let mut clip = ui.clip_rect();
            clip.min.x -= margin;
            clip.max += Vec2::splat(margin);
            ui.set_clip_rect(clip);
            ui.allocate_rect(Rect::from_min_max(room.min, pos2(room.right(), (bottom - margin).max(room.top()))), Sense::hover());
            let whole = Rect::from_min_max(pos2(room.left() - margin, room.top()), pos2(room.right() + margin, bottom));
            press = kit::part(ui, whole, "prefs.room", Layout::top_down(egui::Align::Min), |ui| body(ui, model, local, &w, outbox, asked));
        });
        if std::mem::take(&mut local.cancel) {
            return Some(DialogResult::Cancel);
        }
        match shown.output.closed {
            Some(CloseReason::Escape) if dragged => give_up(ui, local, outbox),
            Some(_) => return Some(DialogResult::Cancel),
            None => {}
        }
        press.map(|press| match press {
            DialogPress::Main => DialogResult::Ok(Some(std::mem::take(outbox))),
            _ => DialogResult::Cancel,
        })
    }
}

/// Where the window notes that it was drawn.
fn drawn() -> egui::Id {
    egui::Id::unique("glyphcraft.prefs.drawn")
}

/// Whether the window was drawn since it was last asked.
pub(crate) fn take_drawn(ctx: &egui::Context) -> bool {
    ctx.data_mut(|d| d.remove_temp::<bool>(drawn())).unwrap_or_default()
}

/// Whether a drag goes on or a mouse button is still down after one.
fn held(ui: &Ui, local: &Local) -> bool {
    local.drag.is_some() || ui.input(|i| i.pointer.any_down())
}

/// Ends the drag that goes on, if one does, with the settings as they were before it.
fn give_up(ui: &Ui, local: &mut Local, sent: &mut Vec<Msg>) {
    if rows::drags(local.drag.as_ref()) {
        ui.ctx().stop_dragging();
        rows::give_up(&mut local.drag, sent);
    }
}

/// Everything inside the window.
pub fn body(ui: &mut Ui, model: &Model, local: &mut Local, w: &PrefsWords, sent: &mut Vec<Msg>, asked: &mut Vec<Asked>) -> Option<DialogPress> {
    let look = Look::of(ui);
    let mut room = ui.available_rect_before_wrap();
    if !room.is_finite() || ui.is_sizing_pass() {
        room = Rect::from_min_size(room.min, vec2(SIZE.x, SIZE.y - HEAD));
        ui.allocate_rect(room, Sense::hover());
        return None;
    }
    ui.allocate_rect(room, Sense::hover());
    let way = Way::of(room);
    let logical = room;
    let foot = Rect::from_min_max(pos2(logical.left(), (logical.bottom() - part::dialog_foot()).max(logical.top())), logical.max);
    let above = Rect::from_min_max(logical.min, pos2(logical.right(), foot.top()));
    let narrow = room.width() < NARROW;
    local.tiles.narrow = narrow;
    let (list, content) = if narrow {
        let top = Rect::from_min_size(above.min, vec2(above.width(), 2.0 * part::field() + 2.0 * part::M + part::S));
        (top, Rect::from_min_max(pos2(above.left(), top.bottom()), above.max))
    } else {
        let list = Rect::from_min_size(above.min, vec2(LIST, above.height()));
        ui.painter().vline(way.x(list.right()), above.y_range(), look.rule());
        (list, Rect::from_min_max(pos2(list.right(), above.top()), above.max))
    };
    kit::part(ui, way.rect(list), "prefs.list", Layout::top_down(egui::Align::Min), |ui| sections(ui, model, local, w, narrow, sent));
    kit::part(ui, way.rect(content), "prefs.page", Layout::top_down(egui::Align::Min), |ui| {
        content_of(ui, model, local, w, sent, asked);
    });
    ui.painter().hline(room.x_range(), room.top() + 0.5, look.rule());
    let mut press = None;
    kit::part(ui, foot, "prefs.foot", Layout::top_down(egui::Align::Min), |ui| {
        press = panel::dialog_foot(ui, None, Button::new(w.cancel.as_str()), Button::new(w.ok.as_str()));
    });
    // A drag whose row went away while the button was down is over with the button.
    if !ui.input(|i| i.pointer.any_down()) {
        local.drag = None;
    }
    press
}

/// The search field and the list of sections; in a narrow window a field to pick a section.
fn sections(ui: &mut Ui, model: &Model, local: &mut Local, w: &PrefsWords, narrow: bool, sent: &mut Vec<Msg>) {
    let look = Look::of(ui);
    let pad = part::L;
    let at = ui.allocate_space(vec2(ui.available_width(), part::field() + 2.0 * part::M)).1;
    let field = Rect::from_center_size(at.center(), vec2((at.width() - 2.0 * pad).max(1.0), part::field()));
    search(ui, field, local, w);
    if narrow {
        let at = ui.allocate_space(vec2(ui.available_width(), part::field() + part::S)).1;
        let field = Rect::from_center_size(at.center(), vec2((at.width() - 2.0 * pad).max(1.0), part::field()));
        let pages: Vec<Page> = Page::listed().collect();
        let now = pages.iter().position(|p| *p == model.page);
        let entries: Vec<Choice<usize>> = pages.iter().enumerate().map(|(nth, p)| Choice::new(nth, p.title(w))).collect();
        if let Some(page) = List::new(w.section.as_str(), now.as_ref(), &entries).show(ui, field).and_then(|nth| pages.get(nth)) {
            local.find.clear();
            sent.push(pick(*page));
        }
        return;
    }
    ScrollArea::vertical().id_salt(kit::scroll_id(ui, "prefs.sections")).auto_shrink([false, false]).show(ui, |ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        for page in Page::listed() {
            if page.starts_group() {
                let rule = ui.allocate_space(vec2(ui.available_width(), part::M)).1;
                ui.painter().hline(rule.shrink2(vec2(pad, 0.0)).x_range(), rule.center().y, look.rule());
            }
            let row = ui.allocate_space(vec2(ui.available_width(), ENTRY)).1;
            let way = Way::of(row);
            let on = page == model.page && local.find.trim().is_empty();
            let name = page.title(w);
            let response = ui.interact(row, ui.scope_id().with(("prefs.section", page)), Sense::click());
            response.widget_info(|| WidgetInfo::selected(Role::Button, true, on, name));
            if on {
                ui.painter().rect_filled(row, 0.0, look.soft);
            } else if response.hovered() {
                ui.painter().rect_filled(row, 0.0, look.hover);
            }
            if response.has_focus() {
                ui.painter().rect_stroke(row.shrink(1.0), 0.0, egui::Stroke::new(1.0, look.hold), egui::StrokeKind::Inside);
            }
            let at = way.pos(pos2(row.left() + pad, row.center().y));
            kit::say(ui, at, way.anchor(Align2::LEFT_CENTER), name, font(part::TEXT), look.text);
            if response.clicked() {
                local.find.clear();
                sent.push(pick(page));
            }
        }
        rows::follow_focus(ui);
    });
}

/// The search field, with its own Escape, Down and Enter.
fn search(ui: &mut Ui, at: Rect, local: &mut Local, w: &PrefsWords) {
    let (had_keys, empty) = (local.find_held, local.find.is_empty());
    let text = Text::new(w.find.as_str(), None).icon(Icon::Find).placeholder(w.find.as_str()).limit(MAX_FIND);
    let typed = text.take(local.take_find).live(ui, at, &mut local.find);
    local.find_held = typed.has_focus;
    local.take_find &= !typed.has_focus;
    if !had_keys {
        return;
    }
    // The field may have the keyboard while a slider or a number is dragged, and an Escape then is the drag's.
    if !held(ui, local) && !keys::escape_places(ui.ctx()).is_empty() {
        // The field puts back what it had when the keyboard came to it, which is not what Escape is for here.
        local.find.clear();
        local.cancel = empty;
        local.take_find = !empty;
        ui.ctx().request_repaint();
    } else if !local.find.trim().is_empty() && ui.input(|i| i.key_pressed(Key::ArrowDown) || i.key_pressed(Key::Enter)) {
        local.to_found = Some(ui.ctx().cumulative_pass_nr());
        ui.ctx().request_repaint();
    }
}

/// The title with its reset, and the section or the rows found.
fn content_of(ui: &mut Ui, model: &Model, local: &mut Local, w: &PrefsWords, sent: &mut Vec<Msg>, asked: &mut Vec<Asked>) {
    let searching = !local.find.trim().is_empty();
    // A search has no section, so no title either.
    if !searching {
        title_row(ui, model, w, sent);
    }
    let shown = (!searching).then_some(model.page);
    let fresh = local.shown != shown;
    local.shown = shown;
    let room = ui.available_rect_before_wrap();
    if !searching && matches!(model.page, Page::SampleTexts | Page::WordLists | Page::Languages) {
        // Their lines go from edge to edge, and they scroll their own parts.
        kit::part(ui, room, ("prefs.lists", model.page), Layout::top_down(egui::Align::Min), |ui| {
            page::show(ui, model, local, w, sent, asked);
        });
        return;
    }
    let (left, right) = if Way::of(room).turns() { (PAGE_END, PAGE_START) } else { (PAGE_START, PAGE_END) };
    if !searching && model.page == Page::Keys {
        let at = Rect::from_min_max(pos2(room.left() + left, room.top()), pos2(room.right() - right, room.bottom()));
        kit::part(ui, at, "prefs.shortcuts", Layout::top_down(egui::Align::Min), |ui| {
            page::show(ui, model, local, w, sent, asked);
        });
        return;
    }
    let mut scroll = ScrollArea::vertical().id_salt(kit::scroll_id(ui, "prefs.body")).auto_shrink([false, false]);
    if fresh {
        scroll = scroll.vertical_scroll_offset(0.0);
    }
    kit::part(ui, room, "prefs.scrolled", Layout::top_down(egui::Align::Min), |ui| {
        scroll.show(ui, |ui| {
            let wide = (ui.available_width() - left - right).max(1.0);
            let at = Rect::from_min_size(pos2(ui.max_rect().left() + left, ui.cursor().top()), vec2(wide, f32::INFINITY));
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(at).layout(Layout::top_down(egui::Align::Min)));
            child.spacing_mut().item_spacing = Vec2::ZERO;
            // The controls of the page are those that come after the ones there are now.
            let before = child.memory(|m| m.focus_candidates().len());
            page::show(&mut child, model, local, w, sent, asked);
            if local.to_found.is_some_and(|asked| child.ctx().cumulative_pass_nr() > asked) {
                local.to_found = None;
                if let Some(first) = child.memory(|m| m.focus_candidates().get(before).map(|c| c.id)) {
                    child.memory_mut(|m| m.request_focus(first));
                    child.ctx().request_repaint();
                }
            }
            let used = child.min_rect().height() + part::L;
            ui.allocate_space(vec2(ui.available_width(), used));
            rows::follow_focus(ui);
        });
    });
}

/// The name of the shown section, the "i" that says what its list is for, and Reset for the section, which is off until
/// one of its values differs from its default.
fn title_row(ui: &mut Ui, model: &Model, w: &PrefsWords, sent: &mut Vec<Msg>) {
    let look = Look::of(ui);
    let head = ui.allocate_space(vec2(ui.available_width(), rows::ROW + part::M)).1;
    let outer = Way::of(head);
    let inner = outer.rect(Rect::from_min_max(pos2(head.left() + PAGE_START, head.top()), pos2(head.right() - PAGE_END, head.bottom())));
    let way = Way::of(inner);
    let at = way.pos(pos2(inner.left(), inner.center().y));
    let title = kit::say(ui, at, way.anchor(Align2::LEFT_CENTER), model.page.title(w), bold(part::TEXT), look.text);
    let help = match model.page {
        Page::WordLists => Some(Env::of(ui).words::<WordListsWords>().note.as_str().to_string()),
        Page::Languages => Some(Env::of(ui).words::<LanguagesWords>().note.as_str().to_string()),
        _ => None,
    };
    if let Some(help) = help {
        let x = if way.turns() { title.left() - 14.0 } else { title.right() + 14.0 };
        let at = Rect::from_center_size(pos2(x, inner.center().y), vec2(16.0, 16.0));
        let response = ui.interact(at, ui.scope_id().with("prefs.about"), Sense::hover());
        response.widget_info(|| WidgetInfo::labeled(Role::Label, true, &help));
        kit::icon::paint(ui.painter(), at, Icon::Info, 16.0, look.quiet);
        response.on_hover_text(help);
    }
    if model.page.resettable() {
        let differs = match model.page {
            Page::Keys => model.own_shortcuts,
            #[cfg(not(target_arch = "wasm32"))]
            Page::Agents => model.agents.as_ref().is_some_and(|agents| !agents.resets().is_empty()),
            page => table::page_differs(page, &model.state),
        };
        let side = rows::SLOT;
        let at = way.rect(Rect::from_center_size(pos2(inner.right() - side / 2.0, inner.center().y), vec2(side, side)));
        let button = panel::IconButton::new(Icon::Reset, w.reset_section.as_str());
        let button = if differs { button } else { button.off(true).quiet() };
        if button.show(ui, at).clicked() {
            #[cfg(not(target_arch = "wasm32"))]
            sent.extend(model.agents.iter().filter(|_| model.page == Page::Agents).flat_map(agents::AgentsModel::resets));
            sent.extend(table::reset_page(model.page, &model.state));
        }
    }
}

/// Opens the window while the app asks for it, refreshes it, posts what the person did and closes it when the app
/// closed it.
pub fn run(host: &mut DialogHost, app: &mut GlyphCraftApp) {
    // Settings may have opened again since the app closed them.
    let answer = host.take::<PrefsDialog>().filter(|answer| !matches!(answer, DialogResult::Ok(None)));
    if let Some(answer) = answer
        && app.view.settings.open
    {
        let close = match answer {
            DialogResult::Ok(edits) => {
                let mut edits = edits.unwrap_or_default();
                app.sent.append(&mut edits);
                json!({ "open": false })
            }
            _ => json!({ "cancel": true }),
        };
        app.sent.push(shell("app.settings", close));
    } else if !app.view.settings.open {
        if let Some(dialog) = host.get_mut::<PrefsDialog>() {
            dialog.close = true;
        }
    } else {
        match host.get_mut::<PrefsDialog>() {
            Some(dialog) => {
                app.sent.append(&mut dialog.outbox);
                dialog.sync(app);
            }
            None if super::queued(app, "app.settings") => {}
            None => {
                app.view.settings.lost_shortcut.clear();
                let mut dialog = PrefsDialog::new(Model::of(app));
                dialog.sync(app);
                host.open(dialog);
            }
        }
    }
}
