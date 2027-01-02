//! The menu bar and the context menus, made from the list. A row nobody has built is there and gray.

use craft::keymap::Chord;
use craft::menu::{Item, ItemRole, Menu, MenuBar, MenuRole, Node, Platforms};
use craft::platform::open::Intake;
use craft::ui::contract::Tracked;
use craft::ui::runtime::commands::CommandRef;
use glyphcraft_kit::cx::FULL_SCREEN;
use glyphcraft_kit::list::{self, Kind};
use glyphcraft_kit::{Cx, RowState, handbook, ours, told};
use std::path::{Path, PathBuf};

use crate::apart;
use crate::app::App;
use crate::commanded::not_behind;
use crate::dock::PanelId;
use crate::rows::QUIT;
use crate::{help, keys, rows, surfaces};
use glyphcraft_kit::controls::cut_left_out;

/// Goes to a place: the one row of View that begins with *Show* and switches nothing on.
const TO_GLYPHS: &str = "view.show-in-glyphs-view";
const SHOW: &str = "Show ";
pub(crate) const NOT_BUILT: &str = "Not built yet";
/// The menu named after the app, which only a Mac has.
const APP_MENU: &str = "GlyphCraft";
const SETTINGS: &str = "glyphcraft.settings";
const ABOUT: &str = "glyphcraft.about-glyphcraft";
const UPDATES: &str = "glyphcraft.check-for-updates";
/// The rows a Mac puts into the menus View and Help itself.
const FROM_MAC: &[&str] = &[FULL_SCREEN, "help.search"];

/// A key as the list writes it: `⇧⌘Z`.
pub fn chord(key: &str) -> Option<Chord> {
    Chord::parse(key).inspect_err(|e| log::debug!("the key {key}: {e:?}")).ok()
}

/// Files that go into a font when they are dropped, instead of being opened: the part under the pointer takes them.
const INTO_A_FONT: &[&str] = &["svg", "eps", "pdf", "png", "jpg", "jpeg", "tif", "tiff", "psd"];

fn goes_into_a_font(file: &Path) -> bool {
    file.extension().and_then(|kind| kind.to_str()).is_some_and(|kind| INTO_A_FONT.iter().any(|own| own.eq_ignore_ascii_case(kind)))
}

/// The files the system asks to open, and the fonts that were dropped.
pub fn files_of(intake: &Intake) -> Vec<PathBuf> {
    match intake {
        Intake::Open(paths) => paths.clone(),
        Intake::Dropped { files } => files.iter().filter_map(|file| file.path.clone()).filter(|file| !goes_into_a_font(file)).collect(),
        _ => Vec::new(),
    }
}

/// Makes the menus again and keeps them when something in them changed.
pub fn refresh(app: &mut App) {
    app.offer();
    app.note_steps();
    let bar = app.read(|cx| bar(app, cx, cfg!(target_os = "macos")));
    if *app.window.menu != bar {
        app.window.menu = Tracked::new(bar);
    }
    let mut shown = (*app.window.menu).clone();
    for menu in &mut shown.menus {
        menu.title = ours(menu.title.as_str()).shown().to_owned().into();
        menu.children = in_language_of_window(std::mem::take(&mut menu.children));
    }
    if *app.window.menu_shown != shown {
        app.window.menu_shown = Tracked::new(shown);
    }
}

/// Rows whose label is a name somebody gave: a font, a file or a workspace.
const NAMED: [&str; 4] = [rows::OPEN_FONT, rows::OPEN_RECENT, rows::OWN_WORKSPACE, rows::DELETE_OWN];

/// The label of a row, which may name a step or a filter at its end: `Undo Add Node`, `Rerun: Offset Curve`.
fn label_in_language(id: &str, label: &str) -> String {
    for (row, start) in [(rows::UNDO, "Undo "), (rows::REDO, "Redo ")] {
        let whole = ours(label);
        if let Some(step) = label.strip_prefix(start).filter(|_| id == row && whole.shown() == label) {
            let step = ours(step);
            return if row == rows::UNDO { glyphcraft_kit::fill!("Undo {step}", step) } else { glyphcraft_kit::fill!("Redo {step}", step) }
                .shown()
                .to_owned();
        }
    }
    match label.split_once(": ") {
        Some((row, name)) => format!("{}: {}", ours(row), ours(name)),
        None => ours(label).shown().to_owned(),
    }
}

/// Rows of the menu bar as they are drawn. [`bar`] makes them in English, by which the rows are found.
pub fn in_language_of_window(nodes: Vec<Node>) -> Vec<Node> {
    if glyphcraft_kit::tongue::with(glyphcraft_kit::tongue::Tongue::is_english) {
        return nodes;
    }
    let row = |mut item: Item| {
        let id = item.command.id.to_string();
        if !NAMED.iter().any(|named| id.starts_with(named)) {
            item.label = label_in_language(&id, &item.label).into();
        }
        item.disabled_reason = item.disabled_reason.map(|why| told(&why).into());
        Node::Item(item)
    };
    nodes
        .into_iter()
        .map(|node| match node {
            Node::Item(item) => row(item),
            Node::Submenu { .. } => {
                let mut node = node;
                if let Node::Submenu { label, children, .. } = &mut node {
                    *label = ours(label.as_str()).shown().to_owned().into();
                    *children = in_language_of_window(std::mem::take(children));
                }
                node
            }
            node => node,
        })
        .collect()
}

/// The menus as a Mac or another system has them.
pub fn bar(app: &App, cx: &Cx<'_>, mac: bool) -> MenuBar {
    let mut menus: Vec<Menu> = Vec::new();
    for menu in list::menus() {
        // A menu with nothing but what comes later, such as Script, is not there yet.
        if menu.name == APP_MENU && !mac || all_later(&menu.rows) {
            continue;
        }
        let mut nodes = nodes(app, cx, &menu.rows, mac);
        // Off the Mac the rows of the app's own menu stand where they do in other programs.
        if !mac {
            match menu.name {
                "File" => nodes.extend([Node::Separator, moved(app, cx, QUIT)]),
                "Edit" => nodes.extend([Node::Separator, moved(app, cx, SETTINGS)]),
                "Help" => nodes.extend([Node::Separator, moved(app, cx, UPDATES), moved(app, cx, ABOUT)]),
                _ => {}
            }
        }
        // Every open font, the front one ticked.
        if menu.name == "Window" {
            nodes.push(Node::Separator);
            nodes.extend(app.session.documents().iter().take(rows::MOST_FONTS).enumerate().map(|(at, doc)| {
                let item = named(app, format!("{}{at}", rows::OPEN_FONT), doc.shown_name());
                Node::Item(item.check(app.window.font == Some(doc.id)))
            }));
        }
        // Without the pages of the handbook there is nothing to open.
        if !handbook::there() {
            nodes.retain(|node| !matches!(node, Node::Item(item) if item.command == keys::command(help::ROW)));
        }
        match menu.name {
            "View" => nodes = shows_apart(nodes),
            // Help has no rows that do nothing.
            "Help" => nodes.retain(|node| !matches!(node, Node::Item(item) if item.disabled_reason.as_deref() == Some(NOT_BUILT))),
            _ => {}
        }
        menus.push(Menu::new(menu.name, tidy(nodes)));
    }
    if app.tried && std::env::var_os("GLYPHCRAFT_PARTS").is_some_and(|value| value == "1") {
        menus.push(parts(app));
    }
    let mut bar = MenuBar::new(menus);
    for (title, role) in [
        (APP_MENU, MenuRole::App),
        ("File", MenuRole::File),
        ("Edit", MenuRole::Edit),
        ("View", MenuRole::View),
        ("Window", MenuRole::Window),
        ("Help", MenuRole::Help),
    ] {
        bar.tag_menu(title, role);
    }
    for (id, role) in [(ABOUT, ItemRole::About), (SETTINGS, ItemRole::Settings), (QUIT, ItemRole::Quit)] {
        bar.tag_item(&CommandRef::new(id), role);
    }
    bar
}

fn all_later(rows: &[list::Node]) -> bool {
    rows.iter().all(|node| match node {
        list::Node::Line => true,
        list::Node::Row(row) => row.later,
    })
}

/// The rows that switch something on begin with *Show*: they lie in one submenu *Show*, at the place of the last of them, and
/// have that word only outside it.
fn shows_apart(nodes: Vec<Node>) -> Vec<Node> {
    let (mut rest, mut shows, mut place) = (Vec::new(), Vec::new(), 0);
    for node in nodes {
        match node {
            Node::Item(mut item) if item.command != keys::command(TO_GLYPHS) && item.label.starts_with(SHOW) => {
                item.label = item.label.split_off(SHOW.len());
                shows.push(Node::Item(item));
                place = rest.len();
            }
            // The lines between them part them in the submenu too.
            Node::Separator => {
                shows.push(Node::Separator);
                rest.push(node);
            }
            _ => rest.push(node),
        }
    }
    let shows = tidy(shows);
    if !shows.is_empty() {
        rest.insert(place.min(rest.len()), Node::submenu("Show", shows));
    }
    rest
}

fn moved(app: &App, cx: &Cx<'_>, id: &str) -> Node {
    list::rows().get(id).map_or(Node::Separator, |row| item(app, cx, row))
}

/// Whether a row can be used and is ticked: what the app registered, else the shell's own rows, else the part it opens.
fn state(app: &App, cx: &Cx<'_>, row: &list::MenuRow) -> Option<RowState> {
    if row.later {
        return None;
    }
    if app.window.font.is_none() && !rows::without_font(row.id) {
        return Some(RowState { enabled: false, checked: None });
    }
    if rows::changes_font(app, row.id) || rows::behind_dialog(app, row.id) || not_behind(cx, row.id).is_some() {
        return Some(RowState { enabled: false, checked: None });
    }
    // Rows of a list that are copied and pasted, not cut. In a field Cut is for its words.
    if row.id == rows::CUT
        && let Some(at) = app.apart().or(app.window.viewport)
        && cut_left_out(&app.ctx, at)
        && !apart::text_field(&app.ctx)
    {
        return Some(RowState { enabled: false, checked: None });
    }
    // In a window beside the font's, its part says what can be copied. A gray row of a Mac's menu bar would keep the key.
    if rows::CLIP.contains(&row.id) && app.apart().is_some() {
        return Some(RowState::ON);
    }
    let mut defs = app.registry.rows.iter().filter(|def| def.row == row.id);
    if let Some(first) = defs.next().map(|def| (def.state)(cx)) {
        return Some(if first.enabled { first } else { defs.map(|def| (def.state)(cx)).find(|state| state.enabled).unwrap_or(first) });
    }
    if let Some(offer) = app.window.offers.of(row.id) {
        return Some(RowState { enabled: offer.refused.is_none(), checked: offer.checked });
    }
    if let Some(def) = rows::find(row.id) {
        return Some((def.state)(app));
    }
    let surface = surfaces::opened_by(row).filter(|surface| app.registry.has(surface.id))?;
    let checked = (surface.kind == Kind::Panel).then(|| app.window.shows(PanelId(surface.id)));
    Some(RowState { enabled: true, checked })
}

/// Why a row that is built can't be used now.
fn reason(app: &App, row: &list::MenuRow) -> Option<String> {
    if app.window.font.is_none() && !rows::without_font(row.id) {
        return Some("Open a font first".to_owned());
    }
    if rows::behind_dialog(app, row.id) {
        return Some(rows::BEHIND_DIALOG.to_owned());
    }
    if let Some(words) = app.read(|cx| not_behind(cx, row.id)) {
        return Some(words.to_owned());
    }
    let needs = || app.registry.rows.iter().find(|def| def.row == row.id && !def.needs.is_empty()).map(|def| def.needs);
    app.window
        .offers
        .of(row.id)
        .and_then(|offer| offer.refused.map(|words| said(row.label, words)))
        .or_else(|| Some(needs().or_else(|| rows::needs(row.id))?.to_owned()))
}

/// The engine's reason in the words of the window: without the name of the row, which stands beside it, and with "open a
/// letter" where the engine says "edit a glyph".
fn said(label: &str, words: &str) -> String {
    let own = words.strip_prefix(label).and_then(|rest| rest.strip_prefix(": ")).unwrap_or(words);
    if let Some(rest) = own.strip_prefix("edit a glyph") {
        return format!("Open a letter{rest}");
    }
    if own == "select a glyph first" {
        return "Open a letter or select glyphs first".to_owned();
    }
    let mut letters = own.chars();
    letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
}

fn nodes(app: &App, cx: &Cx<'_>, rows: &[list::Node], mac: bool) -> Vec<Node> {
    let mut nodes = Vec::new();
    for node in rows {
        let row = match node {
            list::Node::Line => {
                nodes.push(Node::Separator);
                continue;
            }
            list::Node::Row(row) => row,
        };
        if row.later {
            continue;
        }
        // craft's Mac menus have the rows of the system themselves.
        if row.system && row.id != QUIT && row.id.starts_with("glyphcraft.") || row.system && row.id.starts_with("window.") {
            continue;
        }
        if row.id == rows::RECENT_FONTS {
            let fonts = app.recent.files.iter().enumerate();
            nodes.extend(fonts.map(|(at, font)| Node::Item(named(app, format!("{}{at}", rows::OPEN_RECENT), font.name.clone()))));
            continue;
        }
        if row.id == rows::OWN_WORKSPACES || row.id == rows::DELETABLE {
            let shows = row.id == rows::OWN_WORKSPACES;
            let start = if shows { rows::OWN_WORKSPACE } else { rows::DELETE_OWN };
            nodes.extend(app.workspaces.own().enumerate().map(|(at, (id, name))| {
                let item = Item::new(CommandRef::new(format!("{start}{at}")), name.to_owned()).platforms(Platforms::ALL);
                Node::Item(if shows { item.check(app.window.workspace_id == id) } else { item })
            }));
            continue;
        }
        // One row in the list stands for many here, such as the fonts opened last: nothing until something fills it.
        if row.note.is_some_and(|note| note.starts_with("one row each")) || mac && FROM_MAC.contains(&row.id) {
            continue;
        }
        let inside = tidy(self::nodes(app, cx, &row.rows, mac));
        if inside.is_empty() {
            nodes.push(item(app, cx, row));
        } else {
            nodes.push(Node::submenu(row.label, inside).open_with_disabled_children(true));
        }
    }
    nodes
}

/// The row `id` of a font, with its name.
fn named(app: &App, id: String, name: String) -> Item {
    let behind = rows::behind_dialog(app, &id);
    let item = Item::new(CommandRef::new(id), name).platforms(Platforms::ALL).enabled(!behind);
    if behind { item.disabled_reason(rows::BEHIND_DIALOG) } else { item }
}

fn item(app: &App, cx: &Cx<'_>, row: &list::MenuRow) -> Node {
    // `Rerun: *last filter*` names what stands there once there is something.
    let label = match row.id {
        rows::UNDO if rows::of_text(app, row.id) && rows::of_exchange(app, row.id) => "Undo Replace Letter",
        rows::REDO if rows::of_text(app, row.id) && rows::of_exchange(app, row.id) => "Redo Replace Letter",
        rows::UNDO if rows::of_text(app, row.id) => "Undo Typing",
        rows::REDO if rows::of_text(app, row.id) => "Redo Typing",
        FULL_SCREEN if rows::full_screen(app) => "Exit Full Screen",
        _ => row.label.split(": *").next().unwrap_or(row.label),
    };
    let state = state(app, cx, row);
    // With no letter open, and for a step made in a component opened from the open letter, the row says which step it is.
    let step = [rows::UNDO, rows::REDO].contains(&row.id) && !rows::of_text(app, row.id);
    let step = step.then(|| app.window.steps.named(row.id)).flatten();
    let label = step.map_or_else(|| label.to_owned(), |step| format!("{label} {step}"));
    let named = app.registry.rows.iter().filter(|def| def.row == row.id).find_map(|def| (def.names)(cx));
    let label = named.map_or_else(|| label.clone(), |name| format!("{label}: {name}"));
    let mut item = Item::new(keys::command(row.id), label).enabled(state.is_some_and(|state| state.enabled));
    if let Some(checked) = state.and_then(|state| state.checked) {
        item = item.check(checked);
    }
    let reason = if state.is_none() { Some(NOT_BUILT.to_owned()) } else { reason(app, row) };
    if let Some(reason) = reason {
        item = item.disabled_reason(reason);
    }
    if let Some(held) = app.window.offers.of(row.id).and_then(|offer| offer.held) {
        item = item.alternate(held);
    }
    Node::Item(item.platforms(Platforms::ALL))
}

/// No line at the start, at the end or after another line.
fn tidy(nodes: Vec<Node>) -> Vec<Node> {
    let mut tidied: Vec<Node> = Vec::with_capacity(nodes.len());
    for node in nodes {
        if !matches!(node, Node::Separator) || tidied.last().is_some_and(|last| !matches!(last, Node::Separator)) {
            tidied.push(node);
        }
    }
    if matches!(tidied.last(), Some(Node::Separator)) {
        tidied.pop();
    }
    tidied
}

/// Every panel, window and dialog of the list, while the app is tried with a control channel: many dialogs open only from a
/// step of the work that isn't built.
fn parts(app: &App) -> Menu {
    let mut groups: Vec<(&str, Vec<Node>)> = Vec::new();
    for surface in list::surfaces() {
        let group = match surface.kind {
            Kind::Panel => "Panels",
            Kind::Window => "Windows",
            Kind::Dialog | Kind::Question => surface.entries.first().map_or("", |entry| entry.group.as_str()),
        };
        let built = app.registry.has(surface.id);
        let item = Item::new(CommandRef::new(format!("{}{}", rows::OPEN_PART, surface.id)), format!("{}  {}", surface.id, surface.name)).check(built);
        match groups.last_mut().filter(|(name, _)| *name == group) {
            Some((_, items)) => items.push(Node::Item(item)),
            None => groups.push((group, vec![Node::Item(item)])),
        }
    }
    Menu::new("Parts", groups.into_iter().map(|(name, items)| Node::submenu(name, items)).collect())
}

/// The rows inside the row `id` of the menu bar.
pub fn nodes_of(id: &str, menu: &MenuBar) -> Vec<Node> {
    fn find<'a>(label: &str, nodes: &'a [Node]) -> Option<&'a [Node]> {
        nodes.iter().find_map(|node| match node {
            Node::Submenu { label: own, children, .. } if own == label => Some(children.as_slice()),
            Node::Submenu { children, .. } => find(label, children),
            _ => None,
        })
    }
    let Some(row) = list::rows().get(id) else { return Vec::new() };
    menu.menus.iter().find_map(|menu| find(row.label, &menu.children)).map(<[Node]>::to_vec).unwrap_or_default()
}

/// Every row of the menu bar with its state, to see what is missing: `none` nobody has built, `gray` can't be used now, `on`.
pub fn as_list(app: &App) -> String {
    app.read(|cx| {
        fn walk(app: &App, cx: &Cx<'_>, rows: &[list::Node], text: &mut String) {
            for node in rows {
                let list::Node::Row(row) = node else { continue };
                if !row.rows.is_empty() {
                    walk(app, cx, &row.rows, text);
                    continue;
                }
                let state = match state(app, cx, row) {
                    None if row.later => "later",
                    None if row.system => "system",
                    None if row.note.is_some_and(|note| note.starts_with("one row each")) => "many",
                    None => "none",
                    Some(state) if state.enabled => "on",
                    Some(_) => "gray",
                };
                let why = Some(row).filter(|_| state == "gray").and_then(|row| reason(app, row)).unwrap_or_default();
                text.push_str(&format!("{state}\t{}\t{why}\t{}\n", row.id, row.note.unwrap_or_default()));
            }
        }
        let mut text = String::new();
        for menu in list::menus() {
            walk(app, cx, &menu.rows, &mut text);
        }
        text
    })
}
