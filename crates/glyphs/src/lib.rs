//! 18.2 The Glyphs view: every glyph of the font in a grid or a table, the sidebar beside it and the foot below.
#![forbid(unsafe_code)]

mod foot;
mod grid;
mod keys;
mod menu;
mod rows;
mod shown;
mod sidebar;
mod table;

use std::collections::BTreeSet;

use egui::Rect;
use glyphcraft_kit::controls::words_in;
use glyphcraft_kit::{Cx, Front, Look, Part, Ui, View, size};
use glyphcraft_widgets::{Asked, acting};

pub use rows::ROWS;

use crate::shown::List;

pub fn part() -> Box<dyn Part> {
    Box::new(Glyphs { side: 76.0, ..Glyphs::default() })
}

pub fn sidebar() -> Box<dyn Part> {
    Box::new(sidebar::Sidebar::default())
}

/// The clipboard has answered after so many frames and seconds, or it is empty.
const FRAMES: u32 = 10;
const PATIENCE: f64 = 0.5;
/// How long, in seconds, a text that comes later still belongs to Paste Special and is not pasted at once.
const LATE: f64 = 5.0;

/// Paste Special between the menu row and the answer of the clipboard.
struct Special {
    since: f64,
    frames: u32,
    /// The dialog is open without a text.
    open: bool,
}

/// The three views, in the order of their buttons at the foot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Show {
    #[default]
    Grid,
    Details,
    Table,
}

#[derive(Default)]
struct Glyphs {
    /// The side of a cell, from the slider at the foot.
    side: f32,
    show: Show,
    lister: shown::Lister,
    /// The signs of the cells seen, and the facts under their names.
    marks: Asked,
    facts: Asked,
    /// Where a selection with Shift or a drag begins, and the glyph the keys act on.
    anchor: Option<String>,
    cursor: Option<String>,
    /// While cells are dragged over: what was selected before.
    dragged: Option<BTreeSet<String>>,
    /// The glyph to scroll to at the next frame.
    reveal: Option<String>,
    /// The glyph that was selected alone at the last frame.
    seen: Option<String>,
    /// How far the view is scrolled, and how many cells a row and rows a page hold.
    offset: f32,
    columns: usize,
    page_rows: usize,
    /// The letters typed to jump to a glyph, and when the last one was typed.
    typed: (String, f64),
    /// The glyph whose name is being typed over, and what stands in the field.
    renaming: Option<(String, String)>,
    /// The clipboard was asked for Paste Special and has not answered.
    special: Option<Special>,
    table: table::Table,
}

impl Part for Glyphs {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let room = ui.max_rect();
        let (page, foot) = room.split_top_bottom_at_y(room.bottom() - size::FOOT);
        let mut list = self.lister.list(ui, cx);
        if self.show == Show::Table {
            list = self.table.sorted(ui, cx, list);
        }
        self.follow(cx);
        self.keys(ui, cx, &list);
        self.carry_out(ui, cx, &list);
        self.wait_for_clipboard(ui, cx);
        match self.show {
            Show::Table => self.table(ui, page, cx, &list),
            Show::Grid | Show::Details => self.grid(ui, page, cx, &list),
        }
        if list.names.is_empty() {
            let nothing = match &self.lister.problem {
                Some(problem) => Some(problem.to_string()),
                None if !cx.stand.overview.search.is_empty() || !cx.stand.overview.entries.is_empty() || !cx.stand.overview.tags.is_empty() => {
                    Some("No glyphs".to_owned())
                }
                None => None,
            };
            if let Some(words) = nothing {
                let line = Rect::from_center_size(page.center(), egui::vec2(page.width() * 0.8, size::CONTROL));
                words_in(ui, line, &words, egui::FontId::proportional(size::WORDS), Look::of(ui).quiet, egui::Align2::CENTER_CENTER);
            }
        }
        let foot = Rect::from_min_max(foot.min, room.max);
        glyphcraft_kit::theme::as_window(ui, foot, |ui| self.foot(ui, foot, cx, &list));
    }
}

impl Glyphs {
    /// Scrolls to a glyph that was selected from outside the view, such as a new one.
    fn follow(&mut self, cx: &Cx<'_>) {
        let gone = |name: &String| cx.font().is_some_and(|font| font.glyph(name).is_none());
        if self.cursor.as_ref().is_some_and(gone) {
            // Renamed with others, or removed: the first of the selected ones takes its place.
            self.cursor = cx.stand.picked.iter().find(|name| !gone(name)).cloned();
            self.anchor.clone_from(&self.cursor);
            self.reveal.clone_from(&self.cursor);
        }
        let alone = cx.stand.picked.first().filter(|_| cx.stand.picked.len() == 1);
        if alone == self.seen.as_ref() {
            return;
        }
        self.seen = alone.cloned();
        if let Some(name) = alone.filter(|name| self.cursor.as_ref() != Some(*name)) {
            self.cursor = Some(name.clone());
            self.anchor = Some(name.clone());
            self.reveal = Some(name.clone());
        }
    }

    /// Where the glyph to scroll to stands. The list is a frame or more behind the font, so the wish stays until the glyph
    /// is in it, or is no longer selected.
    fn place_to_reveal(&mut self, cx: &Cx<'_>, list: &List) -> Option<usize> {
        let name = self.reveal.as_ref()?;
        let place = list.place(name);
        if place.is_some() || !cx.stand.picked.contains(name) {
            self.reveal = None;
        }
        place
    }

    /// Opens Paste Special without a text when the clipboard is empty, as it doesn't answer then.
    fn wait_for_clipboard(&mut self, ui: &Ui, cx: &Cx<'_>) {
        let Some(special) = self.special.as_mut().filter(|_| glyphcraft_kit::controls::fresh(ui)) else { return };
        let waited = ui.input(|input| input.time) - special.since;
        special.frames = special.frames.saturating_add(1);
        if special.open {
            if waited > LATE {
                self.special = None;
            }
        } else if special.frames > FRAMES && waited > PATIENCE {
            special.open = true;
            menu::paste_special(None, cx);
        } else {
            ui.ctx().request_repaint();
        }
    }

    /// Does what a menu row left for the view.
    fn carry_out(&mut self, ui: &Ui, cx: &Cx<'_>, list: &List) {
        let Some(wish) = cx.stand.overview.wish else { return };
        // The sidebar has the search field.
        if wish == "edit.find-glyph" || !glyphcraft_kit::controls::fresh(ui) {
            return;
        }
        cx.desk(|_, stand| stand.overview.wish = None);
        match wish {
            "edit.copy" => menu::copy(cx, ui.ctx(), &acting::targets(cx)),
            "edit.cut" => menu::cut(cx, ui.ctx(), acting::targets(cx)),
            "edit.paste" => ui.ctx().send_viewport_cmd(egui::ViewportCommand::RequestPaste),
            "edit.paste-special" => {
                // A field with the cursor would take the text.
                if let Some(field) = ui.ctx().memory(|memory| memory.focused()) {
                    ui.ctx().memory_mut(|memory| memory.surrender_focus(field));
                }
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                self.special = Some(Special { since: ui.input(|input| input.time), frames: 0, open: false });
            }
            "edit.select-all" => {
                let names = list.names.iter().cloned().collect();
                cx.desk(move |_, stand| stand.picked = names);
            }
            _ => {}
        }
    }

    /// Selects one glyph alone and makes it the one the keys act on.
    fn pick_one(&mut self, name: &str, cx: &Cx<'_>) {
        self.anchor = Some(name.to_owned());
        self.cursor = Some(name.to_owned());
        let name = name.to_owned();
        cx.desk(move |_, stand| {
            stand.picked.clear();
            stand.picked.insert(name);
        });
    }

    /// A click selects one glyph; with ⌘ it adds or takes away, with ⇧ it selects up to it.
    fn choose(&mut self, ui: &Ui, name: &str, cx: &Cx<'_>, list: &List) {
        let keys = ui.input(|input| input.modifiers);
        if keys.shift
            && let Some((from, to)) = self.anchor.as_deref().and_then(|anchor| list.place(anchor)).zip(list.place(name))
        {
            let names: Vec<String> = list.between(from, to).cloned().collect();
            self.cursor = Some(name.to_owned());
            cx.desk(move |_, stand| stand.picked.extend(names));
        } else if keys.command {
            self.anchor = Some(name.to_owned());
            self.cursor = Some(name.to_owned());
            let name = name.to_owned();
            cx.desk(move |_, stand| {
                if !stand.picked.remove(&name) {
                    stand.picked.insert(name);
                }
            });
        } else {
            self.pick_one(name, cx);
        }
    }

    /// Opens the glyph, or all that are selected when it is one of them. One letter stands large, several in one line.
    fn open(&mut self, name: &str, cx: &Cx<'_>, list: &List) {
        let picked = &cx.stand.picked;
        let names = if picked.len() > 1 && picked.contains(name) {
            list.names.iter().filter(|name| picked.contains(*name)).cloned().collect()
        } else {
            vec![name.to_owned()]
        };
        open(names, cx);
    }

    /// The field in the place of a name. Return takes it, Esc leaves the name as it was.
    fn rename_field(&mut self, ui: &mut Ui, rect: Rect, cx: &Cx<'_>) {
        let Some((old, new)) = &mut self.renaming else { return };
        let taken = new != old && cx.font().is_some_and(|font| font.glyph(new).is_some());
        let field = egui::TextEdit::singleline(new).id(egui::Id::unique("glyph.rename")).font(egui::FontId::proportional(size::SMALL));
        let field = field.background_color(Look::of(ui).pane).text_color(Look::of(ui).text);
        let field = ui.put(rect.expand2(egui::vec2(0.0, 2.0)), field);
        if taken {
            let look = Look::of(ui);
            let under = rect.translate(egui::vec2(0.0, rect.height() + 3.0));
            let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("glyph.rename.taken")));
            let galley = painter.layout_no_wrap("This name is taken".to_owned(), egui::FontId::proportional(size::SMALL), look.bad);
            let at = egui::Align2::CENTER_TOP.anchor_size(under.center_top(), galley.size());
            painter.rect_filled(at.expand(3.0), size::RADIUS, look.pane);
            painter.galley(at.min, galley, look.bad);
        }
        let (enter, escape) = ui.input(|input| (input.key_pressed(egui::Key::Enter), input.key_pressed(egui::Key::Escape)));
        if !(field.lost_focus() || enter || escape) {
            if !field.has_focus() {
                field.request_focus();
            }
            return;
        }
        if taken && enter {
            field.request_focus();
            return;
        }
        let (old, new) = (std::mem::take(old), new.trim().to_owned());
        self.renaming = None;
        if escape || taken || new.is_empty() || new == old {
            return;
        }
        cx.work(move |session, desk, stand| {
            let answer = match session.execute("glyph.rename", &glyphcraft_kit::json!({ "glyph": old, "newName": new })) {
                Ok(answer) => answer,
                Err(e) => return Some(e.to_string()),
            };
            // A typed code such as `uni0041` becomes the usual name.
            let name = answer.get("name").and_then(|name| name.as_str()).map_or(new, str::to_owned);
            if stand.picked.remove(&old) {
                stand.picked.insert(name.clone());
            }
            desk.renamed(&old, &name);
            None
        });
    }
}

/// Opens glyphs in a tab: one in its own, large; several in one line.
fn open(names: Vec<String>, cx: &Cx<'_>) {
    let master = cx.master().map(str::to_owned);
    cx.desk(move |desk, stand| {
        let before = desk.tabs().len();
        let Some(id) = desk.open(&names) else { return };
        stand.front = Front::Tab(id);
        if desk.tabs().len() == before {
            return;
        }
        if let Some(tab) = desk.tab_mut(id) {
            if let Some(line) = tab.line_mut(0) {
                line.master = master;
            }
            tab.go(if names.len() == 1 { View::Letter } else { View::Line });
        }
    });
}
