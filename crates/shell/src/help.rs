//! 12.2.5 Help: the page about the window in front (**F1**), and the search at the top of the menu *Help* (21.1.11), off
//! the Mac, whose own menu has a search field of the system.
//!
//! The bar is put together from craft's parts, because craft's own field in *Help* lists commands alone and runs what is
//! picked. Here a menu row that is found is shown in its menu and marked, a row of a right-click menu only says where it is,
//! and the pages of the handbook open in the browser.

use craft::menu::{MenuBar as Menus, Node, context};
use craft::theme::Srgba;
use craft::ui::contract::{Props as _, Show as _};
use craft::ui::display::Divider;
use craft::ui::menu::{MenuBar, MenuItem, MenuTitle};
use craft::ui::runtime::windows::WindowHost;
use egui::{Id, Key, Ui};
use glyphcraft_kit::{Look, controls, gap, handbook, list, ours, t, told, way};
use glyphcraft_state::Front;

use crate::app::App;
use crate::help_words::WORDS;
use crate::menus::NOT_BUILT;

pub const ROW: &str = "help.glyphcraft-help";
const HELP: &str = "Help";
/// The name of the menus of the context menus in the list, and what each begins with.
const CONTEXT: &str = "21.2.";
const AT_A_CLICK: &str = "Right-click";
/// The rows every context menu has: the menu bar has them too.
const EVERYWHERE: [&str; 5] = ["Cut", "Copy", "Paste", "Delete", "Select All"];
/// The most rows of each kind that are found.
const MOST: usize = 8;
const WIDE: f32 = 340.0;

/// The page about the window that has the keys.
fn page_in_front(app: &App) -> &'static str {
    let fallback = || handbook::of("start").unwrap_or("index");
    if app.window.font.is_none() {
        return fallback();
    }
    let at = WindowHost::of(&app.ctx).key_window();
    let here = at == app.window.viewport.unwrap_or(egui::ViewportId::ROOT);
    let drawn_at = |id: &&&'static str| app.window.viewports.get(**id) == Some(&at);
    // In the font's own window only what is open over it counts: the docked panels are drawn there too.
    let open = app.window.open.iter().rev().filter(drawn_at).find_map(|id| handbook::of(id));
    let pulled = || app.window.viewports.iter().filter(|(_, viewport)| !here && **viewport == at).find_map(|(id, _)| handbook::of(id));
    let view = if app.window.stand.front == Front::Glyphs { "glyphs" } else { "edit" };
    open.or_else(pulled).or_else(|| handbook::of(view)).unwrap_or_else(fallback)
}

/// *Help › GlyphCraft Help* and **F1**.
pub fn open_front(app: &mut App) {
    let page = page_in_front(app);
    if let Err(e) = handbook::open(page) {
        app.window.say = e;
    }
}

/// What is kept of the menus between two frames.
#[derive(Clone, Default)]
struct Kept {
    words: String,
    /// The frame the field was drawn in last: a menu opened again starts empty, with the cursor in the field.
    drawn: u64,
    /// The menu to open, by its place, and the row to mark in it.
    open: Option<usize>,
    marked: Option<String>,
}

/// A row of the menu bar that is found.
struct Row {
    label: String,
    place: String,
    menu: usize,
    command: String,
}

fn has(label: &str, words: &str) -> bool {
    let label = label.to_lowercase();
    words.split_whitespace().all(|word| label.contains(word))
}

/// Whether a row is meant: each typed word stands in its name or among its other words.
fn known(label: &str, row: &str, words: &str) -> bool {
    let row = crate::keys::row(row);
    let others = WORDS.iter().find(|(id, _)| *id == row).map_or("", |(_, others)| others);
    has(&format!("{label} {others} {}", ours(others)), words)
}

fn menu_rows(menus: &Menus, words: &str) -> Vec<Row> {
    fn walk(nodes: &[Node], place: &str, menu: usize, words: &str, found: &mut Vec<Row>) {
        for node in nodes {
            match node {
                Node::Item(item) if item.disabled_reason.as_deref() != Some(NOT_BUILT) && known(&item.label, &item.command.id, words) => {
                    let (label, command) = (item.label.to_string(), item.command.id.to_string());
                    found.push(Row { label, place: place.to_owned(), menu, command });
                }
                Node::Submenu { label, children, .. } => walk(children, &format!("{place} › {label}"), menu, words, found),
                _ => {}
            }
        }
    }
    let mut found = Vec::new();
    for (at, menu) in menus.menus.iter().enumerate().filter(|(_, menu)| menu.title.as_str() != t(HELP) && menu.title.as_str() != "Parts") {
        walk(&menu.children, &menu.title, at, words, &mut found);
    }
    // The ones that begin with what was typed come first, then those with it in their name, then those found by another word.
    found.sort_by_key(|row| (!row.label.to_lowercase().starts_with(words), !has(&row.label, words)));
    found.truncate(MOST);
    found
}

/// The rows that only a right-click shows, each with where to click.
fn context_rows(words: &str, listed: &[Row]) -> Vec<(&'static str, String)> {
    let mut found: Vec<(&'static str, String)> = Vec::new();
    for entry in list::entries().iter().filter(|entry| entry.id.starts_with(CONTEXT) && !entry.later) {
        let place = entry.how.trim().trim_end_matches('.').replace('*', "");
        if !place.starts_with(AT_A_CLICK) {
            continue;
        }
        for row in entry.rows.iter().filter(|row| !row.later && !row.note.as_deref().is_some_and(|note| note.starts_with("one row each"))) {
            let Some(label) = row.label.as_deref() else { continue };
            let known = EVERYWHERE.contains(&label) || listed.iter().any(|menu| menu.label == label) || found.iter().any(|(had, _)| *had == label);
            if !known && has(label, words) {
                found.push((label, place.clone()));
            }
        }
    }
    found.truncate(MOST);
    found
}

/// The pages found by their titles, then by their headings: what stands in the row, where it is, and the page.
fn pages(words: &str) -> Vec<(&'static str, &'static str, &'static str)> {
    let all = handbook::pages();
    let titles = all.iter().filter(|page| has(&page.title, words)).map(|page| (page.title.as_str(), "", page.name.as_str()));
    let headings = all.iter().flat_map(|page| {
        page.headings.iter().filter(|heading| has(heading, words)).map(|heading| (heading.as_str(), page.title.as_str(), page.name.as_str()))
    });
    titles.chain(headings).take(MOST).collect()
}

fn heading(ui: &mut Ui, words: &'static str) {
    let quiet = Look::of(ui).quiet;
    ui.horizontal(|ui| {
        ui.add_space(gap::m());
        ui.label(egui::RichText::new(t(words)).color(quiet));
    });
}

fn open_page(page: &str) {
    if let Err(e) = handbook::open(page) {
        log::warn!("{e}");
    }
}

/// The rows of the menu *Help*: the search field, then its own rows, or what was found.
fn help_rows(ui: &mut Ui, menus: &Menus, own: &[Node], kept: &mut Kept) {
    let now = ui.ctx().cumulative_pass_nr();
    let fresh = kept.drawn.saturating_add(1) < now;
    kept.drawn = now;
    if fresh {
        kept.words.clear();
    }
    ui.set_min_width(WIDE);
    let (_, entered) = controls::search_entered(ui, "Search", &mut kept.words, fresh, WIDE);
    let words = kept.words.trim().to_lowercase();
    if words.is_empty() {
        context::rows(ui, own);
        return;
    }
    let rows = menu_rows(menus, &words);
    let clicks = context_rows(&words, &rows);
    let found = pages(&words);
    let entered = entered && ui.input(|input| input.key_pressed(Key::Enter));
    let mut chosen = rows.first().filter(|_| entered);
    if rows.is_empty() && clicks.is_empty() && found.is_empty() {
        heading(ui, "Nothing found");
    }
    if !rows.is_empty() || !clicks.is_empty() {
        heading(ui, "Menus");
    }
    for row in &rows {
        let item = MenuItem::new(row.label.clone()).shortcut(row.place.clone()).id_salt(("menu", row.command.clone()));
        if item.show(ui).ran {
            chosen = Some(row);
        }
    }
    for (label, place) in &clicks {
        MenuItem::new(t(label)).shortcut(told(place)).id_salt(("click", *label)).show(ui);
    }
    if let Some(row) = chosen {
        (kept.open, kept.marked) = (Some(row.menu), Some(row.command.clone()));
    }
    if !found.is_empty() {
        heading(ui, "Handbook");
    }
    for (at, (label, place, page)) in found.iter().enumerate() {
        let item = MenuItem::new((*label).to_owned()).id_salt(("page", at));
        // A heading says whose it is.
        let item = if place.is_empty() { item } else { item.shortcut((*place).to_owned()) };
        if item.show(ui).ran {
            open_page(page);
        }
    }
    if entered
        && rows.is_empty()
        && let Some((_, _, page)) = found.first()
    {
        open_page(page);
    }
    let help: Vec<Node> = own.iter().filter(|node| matches!(node, Node::Item(item) if item.command.id.as_str() == ROW)).cloned().collect();
    if !help.is_empty() {
        Divider::horizontal().show(ui);
        context::rows(ui, &help);
    }
}

/// Tints the row `marked`, and the submenus on the way to it. `true` when it is among `nodes`.
fn mark(nodes: &mut [Node], marked: &str, color: Srgba) -> bool {
    let mut any = false;
    for node in nodes {
        let here = match node {
            Node::Item(item) => item.command.id.as_str() == marked,
            Node::Submenu { children, .. } => mark(children, marked, color),
            _ => false,
        };
        if here {
            *node = node.clone().tint(color);
            any = true;
        }
    }
    any
}

/// The menus in the title bar. Gives where they end, counted from the start of the bar.
pub fn menu_bar(ui: &mut Ui, menus: &Menus) -> f32 {
    let key = Id::unique(("the menus", ui.ctx().viewport_id()));
    let mut kept: Kept = ui.data(|data| data.get_temp(key)).unwrap_or_default();
    let mut shown = menus.clone();
    if let Some(marked) = kept.marked.clone() {
        let [r, g, b, _] = Look::of(ui).hold.to_array().map(|part| f32::from(part) / 255.0);
        for menu in &mut shown.menus {
            mark(&mut menu.children, &marked, Srgba::rgb(r, g, b));
        }
    }
    let open = kept.open;
    let out = {
        let kept = &mut kept;
        let mut search = Some(kept);
        let titles = shown.menus.iter().map(|menu| {
            let title = menu.title.to_string();
            match search.take_if(|_| title == t(HELP)) {
                Some(kept) => MenuTitle::new(title, move |ui| help_rows(ui, menus, &menu.children, kept)),
                None => MenuTitle::new(title, |ui| context::rows(ui, &menu.children)),
            }
        });
        let mut bar = MenuBar::new(t("Menu bar"), titles.collect());
        if let Some(at) = open {
            bar = bar.open_menu(at);
        }
        bar.show(ui)
    };
    if kept.open.is_some() && out.open_title == kept.open {
        kept.open = None;
    } else if !out.open && kept.open.is_none() {
        kept.marked = None;
    }
    if kept.open.is_some() {
        ui.ctx().request_repaint();
    }
    ui.data_mut(|data| data.insert_temp(key, kept));
    if way::from_right() { -out.titles.left() } else { out.titles.right() }
}
