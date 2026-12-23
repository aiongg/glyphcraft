//! Where a filter or folder of the sidebar can move: one place up or down among its neighbours, to the end of a folder
//! beside it, or out of its folder. The actions menu and an entry's context menu offer them (`fontView.moveFilter`).

use craft::ui::runtime::commands::CommandRef;
use serde_json::{Value, json};

use crate::app::Msg;
use crate::app::models::sidebar::{SidebarModel, SidebarRow};
use crate::app::sidebar::path_value;

/// Most folders the menus offer to move into.
const MAX_FOLDERS: usize = 32;

/// A way to move an entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Move {
    Up,
    Down,
    Out,
    /// Into the folder of this name beside it.
    Into(String),
}

/// The entries of the folder (or the section) at `parent`, in order.
fn level<'a>(model: &'a SidebarModel, parent: &[String]) -> Vec<&'a SidebarRow> {
    model.rows.iter().filter(|r| r.is_filter() && r.path.split_last().is_some_and(|(_, above)| above == parent)).collect()
}

/// The moves of `row`, each with what it posts; nothing when it cannot move that way. Up and Down are always listed, Out
/// only in a folder.
pub fn moves(model: &SidebarModel, row: &SidebarRow) -> Vec<(Move, Vec<Msg>)> {
    let Some((_, parent)) = row.path.split_last().filter(|_| row.is_filter()) else { return Vec::new() };
    let beside = level(model, parent);
    let at = beside.iter().position(|r| r.path == row.path);
    // The engine counts the places without the moved entry.
    let up = at.and_then(|at| at.checked_sub(1));
    let down = at.map(|at| at.saturating_add(1)).filter(|to| *to < beside.len());
    let to = |index: Option<usize>| index.map(|index| post(model, row, parent, index)).unwrap_or_default();
    let mut out = vec![(Move::Up, to(up)), (Move::Down, to(down))];
    for folder in beside.iter().filter(|r| r.kind == "folder" && r.path != row.path).take(MAX_FOLDERS) {
        out.push((Move::Into(folder.label.clone()), post(model, row, &folder.path, level(model, &folder.path).len())));
    }
    // The section itself is no folder to leave.
    if parent.len() > 1
        && let Some((_, above)) = parent.split_last()
    {
        let after = level(model, above).iter().position(|r| r.path == parent).map_or(0, |at| at.saturating_add(1));
        out.push((Move::Out, post(model, row, above, after)));
    }
    out
}

/// The move of `row` to `index` in `parent`, and the selection that follows the entry, or those in its folder, to the
/// new path.
fn post(model: &SidebarModel, row: &SidebarRow, parent: &[String], index: usize) -> Vec<Msg> {
    let mut params = json!({ "filter": path_value(&row.path), "index": index });
    // The section alone is the top level, which the command takes as no parent.
    if parent.len() > 1
        && let Value::Object(params) = &mut params
    {
        params.insert("parent".into(), path_value(parent));
    }
    let mut out = vec![Msg::run("fontView.moveFilter", params)];
    let mut moved = parent.to_vec();
    moved.extend(row.path.last().cloned());
    if moved != row.path && model.selected.iter().any(|path| path.starts_with(&row.path)) {
        let follow = |path: &Vec<String>| match path.strip_prefix(row.path.as_slice()) {
            Some(inside) => path_value(&[moved.as_slice(), inside].concat()),
            None => path_value(path),
        };
        let entries: Vec<Value> = model.selected.iter().map(follow).collect();
        out.push(Msg::Shell(CommandRef::with_params("fontView.selectSidebarEntries", json!({ "entries": entries, "mode": "replace" }))));
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use serde_json::json;

    use craft::ui::runtime::commands::CommandRef;

    use super::{Move, moves};
    use crate::app::Msg;
    use crate::app::models::sidebar::{SidebarModel, SidebarRow};

    fn row(path: &str, kind: &str) -> SidebarRow {
        let path: Vec<String> = path.split('/').map(str::to_string).collect();
        SidebarRow { label: path.last().cloned().unwrap_or_default(), path, kind: kind.into(), ..SidebarRow::default() }
    }

    /// Filters: One, Folder (Inner), Two.
    #[test]
    fn an_entry_moves_among_its_neighbours_and_in_and_out_of_folders() {
        let rows = vec![
            row("filters", "section"),
            row("filters/One", "smart"),
            row("filters/Folder", "folder"),
            row("filters/Folder/Inner", "list"),
            row("filters/Two", "list"),
        ];
        let model = SidebarModel { has_font: true, rows, ..SidebarModel::default() };
        let of = |path: &str, wanted: Move| {
            let entry = model.rows.iter().find(|r| r.path.join("/") == path).unwrap();
            moves(&model, entry).into_iter().find(|(m, _)| *m == wanted).map(|(_, posts)| posts)
        };
        let run = |params| Some(vec![Msg::run("fontView.moveFilter", params)]);
        assert_eq!(of("filters/One", Move::Up), Some(Vec::new()), "the first entry");
        assert_eq!(of("filters/One", Move::Down), run(json!({"filter": "filters/One", "index": 1})));
        assert_eq!(of("filters/Two", Move::Up), run(json!({"filter": "filters/Two", "index": 1})));
        assert_eq!(of("filters/Two", Move::Down), Some(Vec::new()), "the last entry");
        assert_eq!(of("filters/Two", Move::Into("Folder".into())), run(json!({"filter": "filters/Two", "index": 1, "parent": "filters/Folder"})));
        assert_eq!(of("filters/Folder/Inner", Move::Out), run(json!({"filter": "filters/Folder/Inner", "index": 2})));
        assert_eq!(of("filters/One", Move::Out), None, "at the top already");
    }

    #[test]
    fn a_selected_entry_follows_the_folder_it_is_in() {
        let rows =
            vec![row("filters", "section"), row("filters/Outer", "folder"), row("filters/Folder", "folder"), row("filters/Folder/Inner", "list")];
        let selected = ["filters/Folder/Inner", "filters/Outer"].map(|p| row(p, "").path).to_vec();
        let model = SidebarModel { has_font: true, rows, selected, ..SidebarModel::default() };
        let entry = model.rows.iter().find(|r| r.path.join("/") == "filters/Folder").unwrap();
        let (_, posts) = moves(&model, entry).into_iter().find(|(m, _)| *m == Move::Into("Outer".into())).unwrap();
        let entries = json!(["filters/Outer/Folder/Inner", "filters/Outer"]);
        assert_eq!(
            posts.get(1),
            Some(&Msg::Shell(CommandRef::with_params("fontView.selectSidebarEntries", json!({"entries": entries, "mode": "replace"}))))
        );
    }
}
