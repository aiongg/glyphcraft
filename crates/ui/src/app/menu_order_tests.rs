//! The menu bar against `glyphcraft_engine::menu_layout`, the table of its order.

use std::collections::BTreeMap;

use craft::menu::Node;
use glyphcraft_engine::menu_layout::{Entry, places};

use super::catalog::{has_engine_row, has_shell_row};
use crate::shell::commands::MODULES;
use crate::testing::TestApp;

/// Every command with a row in the menu bar is in the table once, in the menu its `menu` path names, and the table
/// names only commands there are. A new menu command gets its line in `crates/engine/src/menu_layout.rs`.
#[test]
fn every_menu_command_is_in_the_table_once() {
    let mut table: BTreeMap<&str, Vec<Vec<&str>>> = BTreeMap::new();
    for (path, entry) in places() {
        if let Entry::Row(id) = entry {
            table.entry(id).or_default().push(path);
        }
    }
    let engine = glyphcraft_engine::command_specs().iter().filter(|c| has_engine_row(c)).map(|c| (c.id, c.menu));
    let shell = MODULES.iter().flat_map(|m| m.commands).filter(|c| has_shell_row(c)).map(|c| (c.id, c.menu));
    let commands: BTreeMap<&str, Vec<Vec<&str>>> = engine.chain(shell).map(|(id, menu)| (id, vec![menu.to_vec()])).collect();
    let missing: Vec<_> = commands.iter().filter(|(id, _)| !table.contains_key(*id)).collect();
    let is_command = |id: &str| glyphcraft_engine::find_command(id).is_some() || crate::shell::commands::find(id).is_some();
    let unknown: Vec<&str> = table.keys().copied().filter(|id| !is_command(id)).collect();
    let elsewhere: Vec<_> = commands.iter().filter(|(id, path)| table.get(*id).is_some_and(|places| places != *path)).collect();
    assert!(missing.is_empty(), "menu commands not in the table: {missing:?}");
    assert!(unknown.is_empty(), "the table names commands there are not: {unknown:?}");
    assert!(elsewhere.is_empty(), "the table has them elsewhere or twice: {elsewhere:?}");
}

/// No submenu holds a single row, no menu names two entries alike, and the lines between groups reach the bar the
/// window and the Mac's menu bar are drawn from.
#[test]
fn the_bar_has_groups_and_no_submenu_of_one_row() {
    fn check(title: &str, nodes: &[Node], wrong: &mut Vec<String>) {
        let mut labels: Vec<&str> = Vec::new();
        for node in nodes {
            match node {
                Node::Item(item) => labels.push(&item.label),
                Node::Submenu { label, children, .. } => {
                    labels.push(label);
                    // Without recent files its one row says so.
                    if children.len() < 2 && label != "Open Recent" {
                        wrong.push(format!("{title} › {label} has one row"));
                    }
                    check(&format!("{title} › {label}"), children, wrong);
                }
                _ => {}
            }
        }
        let count = labels.len();
        labels.sort_unstable();
        labels.dedup();
        if labels.len() < count {
            wrong.push(format!("{title} has two entries of one name"));
        }
    }
    let mut t = TestApp::new();
    t.frame();
    let mut wrong = Vec::new();
    for menu in &t.app.catalog.menu.menus {
        check(&menu.title, &menu.children, &mut wrong);
        if menu.children.len() > 8 && !menu.children.iter().any(|n| matches!(n, Node::Separator)) {
            wrong.push(format!("{} has no groups", menu.title));
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}
