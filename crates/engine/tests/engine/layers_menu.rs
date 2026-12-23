//! `layers.rowMenu`, `layers.menuAction`, `layers.drop`: the Layers palette's row menu and row drag.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// Glyph `A` (a rectangle) in a font with the Weight axis and two masters, Regular at 0 and Bold at 100, and three
/// backups of Regular named `b0`, `b1`, `b2`. Returns the session, Regular's master row id and the backup ids.
fn session() -> (Session, String, Vec<String>) {
    let mut s = Session::with_document();
    run(&mut s, "font.axes.add", json!({}));
    run(&mut s, "font.master.add", json!({"name": "Bold", "axes": {"wght": 100}}));
    run(&mut s, "path.addRectangle", json!({"glyph": "A", "x": 0, "y": 0, "width": 300, "height": 600}));
    for name in ["b0", "b1", "b2"] {
        run(&mut s, "layers.addBackupLayer", json!({"glyphs": ["A"], "name": name}));
    }
    let rows = run(&mut s, "layers.rows", json!({"glyphs": ["A"]}));
    let master = rows["rows"][0]["id"].as_str().unwrap().to_string();
    let backups = backup_ids(&mut s);
    assert_eq!(backups.len(), 3, "{rows}");
    (s, master, backups)
}

/// The ids of A's backup rows in palette order.
fn backup_ids(s: &mut Session) -> Vec<String> {
    let rows = run(s, "layers.rows", json!({"glyphs": ["A"]}));
    rows["rows"].as_array().unwrap().iter().filter(|r| r["kind"] == "backup").map(|r| r["id"].as_str().unwrap().to_string()).collect()
}

fn item<'v>(menu: &'v Value, id: &str) -> &'v Value {
    menu["items"].as_array().unwrap().iter().find(|i| i["id"] == id).unwrap_or_else(|| panic!("no item {id}: {menu}"))
}

#[test]
fn use_as_master_is_refused_on_an_intermediate_layer() {
    let (mut s, _, backups) = session();
    run(&mut s, "layers.setIntermediate", json!({"glyph": "A", "layer": backups[0], "coordinates": {"wght": 50}}));
    let menu = run(&mut s, "layers.rowMenu", json!({"glyphs": ["A"], "row": backups[0]}));
    assert_eq!(item(&menu, "layers.useAsMaster")["refused"], "Only a backup layer can become the master layer", "{menu}");
    assert_eq!(item(&menu, "layers.setIntermediate")["checked"], true, "the row has the status: {menu}");
    assert!(menu["items"].as_array().unwrap().iter().all(|i| i["id"] != "layers.clearIntermediate"), "{menu}");
    let before = run(&mut s, "layers.rows", json!({"glyphs": ["A"]}));
    assert!(s.execute("layers.menuAction", &json!({"glyphs": ["A"], "row": backups[0], "id": "layers.useAsMaster"})).is_err());
    assert_eq!(run(&mut s, "layers.rows", json!({"glyphs": ["A"]})), before, "a refused item changes nothing");
}

#[test]
fn a_ticked_status_item_takes_the_status_off_and_an_unticked_one_asks_for_the_editor() {
    let (mut s, _, backups) = session();
    let open = run(&mut s, "layers.menuAction", json!({"glyphs": ["A"], "row": backups[1], "id": "layers.setIntermediate"}));
    assert_eq!(open["editor"]["part"], "intermediate", "{open}");
    assert_eq!(open["steps"].as_array().unwrap().len(), 0);
    run(&mut s, "layers.menuAction", json!({"glyphs": ["A"], "row": backups[1], "id": "layers.setIntermediate", "coordinates": {"wght": 50}}));
    let rows = run(&mut s, "layers.rows", json!({"glyphs": ["A"]}));
    assert!(rows["rows"].as_array().unwrap().iter().any(|r| r["id"] == backups[1].as_str() && r["brace"] == "{50}"), "{rows}");
    run(&mut s, "layers.menuAction", json!({"glyphs": ["A"], "row": backups[1], "id": "layers.setIntermediate"}));
    assert_eq!(backup_ids(&mut s).len(), 3, "the intermediate layer is a backup again");
}

/// The colour items skip a selected master layer and are refused on a master layer alone; Re-Interpolate is refused on a
/// backup and on a colour layer.
#[test]
fn colour_items_skip_master_layers_and_re_interpolate_refuses_layers_without_a_place() {
    let (mut s, master, backups) = session();
    let of_master = run(&mut s, "layers.rowMenu", json!({"glyphs": ["A"], "row": master}));
    assert!(item(&of_master, "layer.convertToColor")["refused"].is_string(), "{of_master}");
    assert_eq!(item(&of_master, "layers.reInterpolate")["refused"], Value::Null, "{of_master}");
    let of_backup = run(&mut s, "layers.rowMenu", json!({"glyphs": ["A"], "row": backups[0]}));
    assert_eq!(item(&of_backup, "layer.convertToColor")["refused"], Value::Null, "{of_backup}");
    assert!(item(&of_backup, "layers.reInterpolate")["refused"].is_string(), "{of_backup}");

    run(&mut s, "layers.menuAction", json!({"glyphs": ["A"], "layers": [master, backups[0]], "row": backups[0], "id": "layer.convertToColor"}));
    let rows = run(&mut s, "layers.rows", json!({"glyphs": ["A"]}));
    let coloured: Vec<&Value> = rows["rows"].as_array().unwrap().iter().filter(|r| !r["color"].is_null()).map(|r| &r["id"]).collect();
    assert_eq!(coloured, [&json!(backups[0])], "{rows}");
    let of_colour = run(&mut s, "layers.rowMenu", json!({"glyphs": ["A"], "row": backups[0]}));
    assert!(item(&of_colour, "layers.reInterpolate")["refused"].is_string(), "{of_colour}");
}

#[test]
fn deleting_two_selected_layers_is_one_undo_step() {
    let (mut s, master, backups) = session();
    let selected = json!([backups[0], backups[1]]);
    let menu = run(&mut s, "layers.rowMenu", json!({"glyphs": ["A"], "layers": selected, "row": backups[0]}));
    assert_eq!(menu["rows"], selected, "the item acts on the selection the row is part of: {menu}");
    let master_menu = run(&mut s, "layers.rowMenu", json!({"glyphs": ["A"], "row": master}));
    assert_eq!(item(&master_menu, "layers.delete")["refused"], "A master layer goes with its master");
    run(&mut s, "layers.menuAction", json!({"glyphs": ["A"], "layers": selected, "row": backups[0], "id": "layers.delete"}));
    assert_eq!(backup_ids(&mut s), vec![backups[2].clone()]);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(backup_ids(&mut s), backups, "one undo brings both back");
}

#[test]
fn a_drop_between_rows_reorders_and_onto_the_master_row_restores_the_backup() {
    let (mut s, master, backups) = session();
    let out = run(&mut s, "layers.drop", json!({"glyphs": ["A"], "layer": backups[2], "above": master, "below": backups[0]}));
    assert_eq!(out["action"], "reorder", "{out}");
    assert_eq!(out["toIndex"], 0);
    assert_eq!(backup_ids(&mut s), vec![backups[2].clone(), backups[0].clone(), backups[1].clone()]);
    let same = run(&mut s, "layers.drop", json!({"glyphs": ["A"], "layer": backups[2], "above": master, "below": backups[0]}));
    assert_eq!(same["action"], "nothing", "dropped where it is: {same}");
    assert!(s.execute("layers.drop", &json!({"glyphs": ["A"], "layer": master, "below": backups[1]})).is_err(), "a master row stays");
    let restore = run(&mut s, "layers.drop", json!({"glyphs": ["A"], "layer": backups[1], "over": master, "name": "was master"}));
    assert_eq!(restore["action"], "useAsMaster", "{restore}");
    let rows = run(&mut s, "layers.rows", json!({"glyphs": ["A"]}));
    assert!(rows["rows"].as_array().unwrap().iter().any(|r| r["name"] == "was master" && r["kind"] == "backup"), "{rows}");
}

#[test]
fn a_drop_with_several_glyphs_lands_next_to_the_same_row_in_each() {
    let mut s = Session::with_document();
    // A has a layer of its own above the two it shares with B.
    run(&mut s, "layers.addBackupLayer", json!({"glyphs": ["A"], "name": "only A"}));
    let shared: Vec<Value> = ["one", "two"]
        .iter()
        .map(|name| run(&mut s, "layers.addBackupLayer", json!({"glyphs": ["A", "B"], "name": name}))["layer"].clone())
        .collect();
    let out = run(&mut s, "layers.drop", json!({"glyphs": ["A", "B"], "layer": shared[0], "above": shared[1]}));
    assert_eq!((&out["action"], &out["toIndex"]), (&json!("reorder"), &json!(2)), "{out}");
    let mut names = |glyph: &str| -> Vec<String> {
        let rows = run(&mut s, "layers.list", json!({"glyph": glyph}));
        rows["layers"].as_array().unwrap().iter().skip(1).map(|r| r["name"].as_str().unwrap().to_string()).collect()
    };
    assert_eq!(names("A"), ["only A", "two", "one"]);
    assert_eq!(names("B"), ["two", "one"]);
}
