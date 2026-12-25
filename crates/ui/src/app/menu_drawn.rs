//! The menus as the window draws them, on Windows, Linux and in the browser: one bar for the window with panels and the
//! window with places.

use std::borrow::Cow;
use std::collections::HashSet;

use craft::menu::{Item, MenuBar, MenuBarOutput, MenuBarUi, Node};
use craft::ui::contract::Tracked;
use egui::Ui;

use super::GlyphCraftApp;
use super::menus_dynamic::SHOW_REPORTER;
use super::native_menu::each_item;
use super::tongue::Tongue;
use super::{document_menu, plain_text};
use crate::places::make;
use crate::shell::every_master;

/// The keys that reach the drawn bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarKeys {
    /// F10, Alt alone, and Alt with a letter.
    All,
    /// F10. For a window in which Alt is held over the canvas: let go, it leaves the keyboard where it is.
    NoAlt,
    None,
}

/// The bar over the tree of the catalog, its rows named as the held modifiers make them.
pub fn show(ui: &mut Ui, app: &GlyphCraftApp, keys: BarKeys) -> MenuBarOutput {
    let held = craft_ext::menu::held_alternate_labels(ui, app.catalog.drawn_menu(), |command| {
        app.catalog.alternate_label(&command.id).map(|label| app.tongue.command(&command.id, &label).into_owned())
    });
    // While a held modifier relabels rows the bar is a value of this pass alone; otherwise the catalog's own.
    let relabelled = match held {
        Cow::Owned(bar) => Some(Tracked::new(bar)),
        Cow::Borrowed(_) => None,
    };
    let bar = MenuBarUi::new(relabelled.as_ref().unwrap_or(app.catalog.drawn_menu()));
    match keys {
        BarKeys::All => bar,
        BarKeys::NoAlt => bar.alt_keys(false),
        BarKeys::None => bar.keyboard(false),
    }
    .show(ui)
}

/// How deep submenus are followed.
const MAX_DEPTH: usize = 8;

/// `menu` in the language of `t`, each name with its English beside it: craft takes the underlined letter and the Mac its
/// search from it. An item that has its English already, and a submenu of Script in `folders`, has a name of its own.
/// `master` is the one in use, which a submenu is named after.
pub(super) fn in_language(menu: &MenuBar, t: &Tongue, folders: &HashSet<&str>, master: Option<&str>) -> MenuBar {
    let only = master.map(|master| (every_master::only_name(master), every_master::only_name_drawn(t, master)));
    let none = HashSet::new();
    let mut bar = menu.clone();
    for menu in &mut bar.menus {
        let names = Names { t, folders: if menu.title == "Script" { folders } else { &none }, only: only.as_ref() };
        let shown = t.name(&menu.title).into_owned();
        menu.english = Some(std::mem::replace(&mut menu.title, shown));
        translate(&mut menu.children, &names, MAX_DEPTH);
    }
    bar
}

/// `menu` for the window in English: the names as they are, the reasons as messages of the window ([`write_reasons`]).
pub(super) fn in_english(menu: &MenuBar, t: &Tongue) -> MenuBar {
    let mut bar = menu.clone();
    for menu in &mut bar.menus {
        each_item(&mut menu.children, &mut |item| write_reasons(item, t));
    }
    bar
}

/// How the names of one menu are found.
struct Names<'a> {
    t: &'a Tongue,
    /// The submenus with a name of their own.
    folders: &'a HashSet<&'a str>,
    /// The submenu of the master in use: its name in English, and as it is drawn.
    only: Option<&'a (String, String)>,
}

fn translate(nodes: &mut [Node], names: &Names<'_>, depth: usize) {
    let t = names.t;
    for node in nodes {
        match node {
            Node::Item(item) => translate_item(item, t),
            Node::Submenu { label, english, children, .. } => {
                if english.is_none() && !names.folders.contains(label.as_str()) {
                    let shown = match names.only {
                        Some((only, drawn)) if only == label => drawn.clone(),
                        _ => t.name(label).into_owned(),
                    };
                    *english = Some(std::mem::replace(label, shown));
                }
                if let Some(depth) = depth.checked_sub(1) {
                    translate(children, names, depth);
                }
            }
            Node::Heading(text) => *text = t.name(text).into_owned(),
            _ => {}
        }
    }
}

craft::ui::words! {
    /// Rows with the name of something in them.
    pub struct DrawnMenuWords {
        /// The row of a reporter module, which shows what it draws.
        show_reporter: template "glyphcraftDrawnMenu.showReporter" = "Show {name}";
    }
}

/// The label of a row that has a name out of a font or a module beside words of ours.
fn with_name(item: &Item, t: &Tongue) -> Option<String> {
    if item.command.id == make::MAKE {
        return Some(make::label_drawn(t, &item.label));
    }
    if item.command.id == SHOW_REPORTER {
        let name = item.label.strip_prefix("Show ")?;
        return Some(t.words::<DrawnMenuWords>().show_reporter.fill(&[("name", name)]));
    }
    ["document.activate", "window.project.select"].contains(&item.command.id.as_str()).then(|| document_menu::drawn(t, &item.label))
}

fn translate_item(item: &mut Item, t: &Tongue) {
    write_reasons(item, t);
    let shown = with_name(item, t).or_else(|| item.english.is_none().then(|| t.command(&item.command.id, &item.label).into_owned()));
    if let Some(shown) = shown {
        item.english = Some(std::mem::replace(&mut item.label, shown));
    }
}

/// Why a row can't run, as a message on a line of its own. Call it before the row gets its English name.
fn write_reasons(item: &mut Item, t: &Tongue) {
    // What a macro or a module says of itself, or a path.
    let own_tip = item.english.is_some() && item.enabled;
    for why in [&mut item.tooltip, &mut item.disabled_reason].into_iter().flatten().filter(|_| !own_tip) {
        *why = plain_text::refusal(t, why, None);
    }
}
