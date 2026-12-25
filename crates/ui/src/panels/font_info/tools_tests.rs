//! Behaviour tests of Font Info's clean-up menus, the parameter arrows, the Duplicate button of Exports, the Font
//! tab's lists and the axis rows in a narrow panel.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use craft::host::Host;
use craft::ui::contract::Tracked;
use craft::ui::testing::Fixture;
use glyphcraft_engine::Session;
use glyphcraft_engine::fontinfo::Scope;
use serde_json::{Value, json};

use super::masters_tab::open_dialog;
use super::{Props, show};
use crate::app::models::font_exports::{ExportEntry, ExportFields, ExportsModel};
use crate::app::models::font_info::{AxisModel, Editor, FontInfoModel, RowMark, RowModel, RowSort};
use crate::app::models::font_lists::{AxisNameRow, SequenceRow};
use crate::app::{APP, GlyphCraftApp, Msg};
use crate::dialogs::font_info_tools as tools;
use crate::shell::font_info::{FontInfoTab, RowKey, select_rows};

const ROOM: egui::Vec2 = egui::vec2(1120.0, 1000.0);

fn panel(model: FontInfoModel, room: egui::Vec2) -> (Fixture, Rc<RefCell<Vec<Msg>>>) {
    let model = Tracked::new(model);
    let posted = Rc::new(RefCell::new(Vec::new()));
    let seen = Rc::clone(&posted);
    let mut fixture = Fixture::new(move |ui| {
        let mut sent = Vec::new();
        show(ui, Props { model: &model, sent: &mut sent });
        seen.borrow_mut().extend(sent);
    });
    fixture.room(room).settle();
    (fixture, posted)
}

fn press(fixture: &mut Fixture, label: &str) {
    let target = fixture.by_label(label).unwrap_or_else(|| panic!("no `{label}`"));
    fixture.click(&target).settle();
}

fn param(key: &str, occurrence: usize, mark: RowMark) -> RowModel {
    let editor = Editor::Text(String::new());
    RowModel {
        sort: RowSort::Param,
        key: key.into(),
        label: key.into(),
        occurrence,
        enabled: true,
        removable: true,
        mark,
        editor,
        ..RowModel::default()
    }
}

fn exports(selected: Vec<usize>, params: Vec<RowModel>) -> FontInfoModel {
    let entry = |name: &str| ExportEntry { name: name.into(), active: true, variable: false };
    let exports = ExportsModel {
        entries: vec![entry("Regular"), entry("Bold")],
        fields: Some(ExportFields { statics: selected.clone(), ..ExportFields::default() }),
        selected,
        plus: vec![true; 4],
        params,
        ..ExportsModel::default()
    };
    FontInfoModel { open: true, tab: FontInfoTab::Exports, exports, ..FontInfoModel::default() }
}

/// The arrows move the one selected parameter of the one selected export; a row that passes another of its name stays
/// selected. Without a selected row, with two exports, or at the end of the list they do nothing.
#[test]
fn the_arrows_move_the_selected_parameter() {
    let (up, down) = ("Move the selected parameter up", "Move the selected parameter down");
    let rows = |marked: usize| -> Vec<RowModel> {
        let mark = |at: usize| if at == marked { RowMark::Lead } else { RowMark::None };
        vec![param("fileName", 0, mark(0)), param("Filter", 0, mark(1)), param("Filter", 1, mark(2))]
    };
    let step = |row: usize, to: usize| Msg::run("font.customParameters.move", json!({"scope": "instance", "target": 1, "row": row, "toIndex": to}));
    let follow = |index: usize| Msg::Shell(select_rows(Scope::Instance, &[RowKey { param: true, key: "Filter".into(), index }], "set"));
    let cases: [(Vec<usize>, usize, &str, Vec<Msg>); 7] = [
        (vec![1], 1, up, vec![step(1, 0)]),
        (vec![1], 1, down, vec![step(1, 2), follow(1)]),
        (vec![1], 2, up, vec![step(2, 1), follow(0)]),
        (vec![1], 2, down, Vec::new()),
        (vec![1], 0, up, Vec::new()),
        (vec![1], 9, up, Vec::new()),
        (vec![0, 1], 1, up, Vec::new()),
    ];
    for (selected, marked, arrow, want) in cases {
        let (mut fixture, posted) = panel(exports(selected.clone(), rows(marked)), ROOM);
        press(&mut fixture, arrow);
        assert_eq!(*posted.borrow(), want, "exports {selected:?}, row {marked}, {arrow}");
    }
}

/// Duplicate copies the selected exports, and the copies become the selection.
#[test]
fn duplicate_copies_the_selected_exports_and_selects_the_copies() {
    let (mut fixture, posted) = panel(exports(vec![0, 1], Vec::new()), ROOM);
    press(&mut fixture, "Duplicate the selected exports");
    let copy = Msg::run("font.instance.duplicate", json!({"instances": [0, 1]}));
    assert_eq!(*posted.borrow(), vec![copy.clone()]);

    let mut app = GlyphCraftApp::with_edit_tab(Session::with_document(), Arc::new(Host::builder(APP).build()));
    while app.session.font().expect("a font").instances.len() < 2 {
        app.session.execute("font.instance.add", &json!({})).expect("an export");
    }
    // What is selected there is made for the tab that shows.
    app.sent.push(Msg::Shell(craft::ui::runtime::commands::CommandRef::with_params("font.info", json!({"tab": "exports"}))));
    app.sent.push(copy);
    app.drain();
    assert_eq!(app.models.font_info.exports.selected, vec![1, 3], "{}", app.status);
}

/// Each tab's menu opens the clean-up dialogs. Add Release Fields adds the fields the font lacks, in one step the
/// engine takes; Remove Export Profile waits for a profile of the person's own.
#[test]
fn the_menus_open_their_dialogs_and_add_the_release_fields() {
    // A tab, its menu, and each item with the dialog it opens.
    type TabMenu = (FontInfoTab, &'static str, &'static [(&'static str, &'static str)]);
    let menus: [TabMenu; 3] = [
        (
            FontInfoTab::Font,
            "Clean up and complete the font info",
            &[
                ("Sync Version String…", tools::SYNC_VERSION),
                ("Clean Up Names…", tools::CLEAN_NAMES),
                ("Clear Generated Font Info…", tools::CLEAR_GENERATED),
            ],
        ),
        (
            FontInfoTab::Masters,
            "Clean up the metrics of all masters",
            &[("Sync Vertical Metrics…", tools::SYNC_VERTICAL_METRICS), ("Sort Alignment Zones…", tools::SORT_ZONES)],
        ),
        (
            FontInfoTab::Exports,
            "Clean up exports, export profiles",
            &[
                ("Sync Style Linking…", tools::SYNC_STYLE_LINKING),
                ("Clean Up Exports…", tools::CLEAN_EXPORTS),
                ("Export Profiles…", "dialog.exportProfiles"),
            ],
        ),
    ];
    let mut app = GlyphCraftApp::with_edit_tab(Session::with_document(), Arc::new(Host::builder(APP).build()));
    for (tab, button, items) in menus {
        app.sent.push(Msg::Shell(craft::ui::runtime::commands::CommandRef::with_params("font.info.selectTab", json!({"tab": tab.name()}))));
        app.drain();
        let model: FontInfoModel = (*app.models.font_info).clone();
        for (item, dialog) in items {
            let (mut fixture, posted) = panel(model.clone(), ROOM);
            press(&mut fixture, button);
            press(&mut fixture, item);
            assert_eq!(*posted.borrow(), vec![open_dialog(dialog, json!({}))], "{item}");
        }
    }

    let mut model = FontInfoModel { open: true, ..FontInfoModel::default() };
    model.font.fields = vec![RowModel { key: "designers".into(), label: "Designer".into(), ..RowModel::default() }];
    let (mut fixture, posted) = panel(model, ROOM);
    press(&mut fixture, "Clean up and complete the font info");
    press(&mut fixture, "Add Release Fields");
    let batch = posted.borrow().first().cloned().expect("the batch");
    app.session.execute("font.info.addField", &json!({"scope": "font", "key": "designers"})).expect("the field it has");
    app.sent.push(batch);
    app.drain();
    let held: Vec<String> = app.session.font().expect("a font").info.properties.0.iter().map(|p| p.key.clone()).collect();
    assert!(super::tools_menu::RELEASE_FIELDS.iter().all(|key| held.iter().filter(|h| h == key).count() == 1), "{held:?}: {}", app.status);

    let (mut fixture, posted) = panel(exports(vec![0], Vec::new()), ROOM);
    press(&mut fixture, "Clean up exports, export profiles");
    press(&mut fixture, "Remove Export Profile…");
    assert!(posted.borrow().is_empty(), "no profile to remove: {:?}", posted.borrow());
}

/// The Font tab's lists edit and remove their entries; a sequence the glyph's name gives keeps its minus disabled.
#[test]
fn axis_value_names_and_sequences_edit_and_remove() {
    let mut model = FontInfoModel { open: true, ..FontInfoModel::default() };
    model.font.axes = vec![AxisModel { name: "Weight".into(), tag: "wght".into(), ..AxisModel::default() }];
    model.font.lists.axis_names = vec![AxisNameRow { name: "Text".into(), place: "Weight 450".into() }];
    let sequence = |base: &str, from_name: bool| SequenceRow {
        base: base.into(),
        selector: "FE00".into(),
        glyph: "alt".into(),
        from_name,
        ..SequenceRow::default()
    };
    model.font.lists.sequences = vec![sequence("4E00", false)];
    let mut named = model.clone();
    named.font.lists.sequences = vec![sequence("4E00", true)];
    let (mut fixture, posted) = panel(model, ROOM);
    for label in ["Edit this name and its axis values", "Remove this name", "Remove this variation sequence", "Add a variation sequence"] {
        press(&mut fixture, label);
    }
    let want: [Msg; 4] = [
        open_dialog(tools::AXIS_VALUE_NAME, json!({"name": "Text"})),
        Msg::run("font.statLabels.set", json!({"name": "Text", "remove": true})),
        Msg::run("font.variationSequences.remove", json!({"base": "4E00", "selector": "FE00"})),
        open_dialog(tools::VARIATION_SEQUENCE, Value::Object(Default::default())),
    ];
    assert_eq!(*posted.borrow(), want);

    let (mut fixture, posted) = panel(named, ROOM);
    press(&mut fixture, "Remove this variation sequence");
    assert!(posted.borrow().is_empty(), "{:?}", posted.borrow());
}

/// In a narrow panel the label of an axis's Hidden check box stays on one line.
#[test]
fn the_hidden_label_stays_whole_in_a_narrow_panel() {
    let height = |width: f32| {
        let mut model = FontInfoModel { open: true, ..FontInfoModel::default() };
        model.font.axes = vec![AxisModel { name: "Weight".into(), tag: "wght".into(), ..AxisModel::default() }];
        let (fixture, _) = panel(model, egui::vec2(width, 1000.0));
        fixture.texts().iter().find(|t| t.text.starts_with("Hidden")).expect("the label").rect.height()
    };
    assert!(height(320.0) <= height(1120.0) + 1.0, "{} against {}", height(320.0), height(1120.0));
}
