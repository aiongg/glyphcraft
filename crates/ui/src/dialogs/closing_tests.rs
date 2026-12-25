//! A person can leave every dialog: each one the window has opens, and Escape, its × and its cancel button close it for
//! good. The other buttons do their job, and a dialog that closed opens again. The keys and clicks go through the window,
//! frame by frame, as the desktop app runs them.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use craft::host::{Host, Picked, ScriptedFiles};
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::WindowKey;
use craft::ui::shell::WindowDialogs;
use craft::ui::testing::Frames;
use craft::ui::testing::input::key_press;
use egui::{Event, Id, Key, Modifiers, PointerButton, Pos2, Rect, pos2};
use glyphcraft_engine::Session;
use glyphcraft_model::{AlignmentZone, Axis, Component, Font, Instance, Master, Node, NodeKind, Path as Outline, PerAxis, Shape};
use serde_json::{Value, json};

use super::whole_tests::{WINDOWS, as_before, cut_off, resize};
use super::{SPECS, filters_with_params, form, generated_id};
use crate::app::recovery::{Leftover, Problem, RecoveryHost, Snapshot};
use crate::app::{APP, GlyphCraftApp, Msg, ViewMsg};
use crate::places::Question;
use crate::shell::components::{SmartGlyphView, SmartTargets};
use crate::testing::TestApp;

/// Frames in which an opened dialog shows, or a closed one is gone.
pub(super) const SETTLE: usize = 4;

/// One dialog: the type that shows it (`craft` ones have no type here), how it opens, and how a person leaves it.
pub(super) struct Row {
    pub(super) dialog: &'static str,
    pub(super) open: Box<dyn Fn(&mut TestApp)>,
    escape: bool,
    /// A click outside closes it.
    outside: bool,
    /// It has a × in its header.
    cross: bool,
    /// It has a button that leaves it as it was.
    button: bool,
    /// What the font needs for it beside [`session`]; the row then has a window of its own.
    setup: Option<fn(&mut Session)>,
}

fn row(dialog: &'static str, open: impl Fn(&mut TestApp) + 'static) -> Row {
    Row { dialog, open: Box::new(open), escape: true, outside: false, cross: true, button: true, setup: None }
}

/// A dialog without a cancel button in its footer.
fn no_button(row: Row) -> Row {
    Row { button: false, ..row }
}

/// A floating tool window: craft leaves Escape to the window under it, and none of its buttons closes it.
fn tool_window(row: Row) -> Row {
    Row { escape: false, button: false, ..row }
}

/// Opened by a shell command, as a menu item or a button fires it.
fn shell(dialog: &'static str, id: &'static str, params: Value) -> Row {
    row(dialog, move |t| send(t, Msg::Shell(CommandRef::with_params(id, params.clone()))))
}

/// Opened by a row of the Font Info panel.
fn info(dialog: &'static str, kind: &'static str, name: &'static str) -> Row {
    shell(dialog, "font.info.openDialog", json!({"dialog": kind, "scope": "font", "name": name, "index": 0}))
}

/// A question before a save, about the font in front.
fn ask(t: &mut TestApp, typed: bool) {
    let doc = t.app.session.active().map_or(0, |doc| doc.id);
    t.app.view.file_questions.ask_for_test(typed, doc);
}

pub(super) fn send(t: &mut TestApp, msg: Msg) {
    t.app.sent.push(msg);
}

/// A leftover copy of an earlier run, offered once more each time the recovery starts.
struct OneLeftover;

impl RecoveryHost for OneLeftover {
    fn leftovers(&mut self) -> Vec<Leftover> {
        vec![Leftover {
            key: "a".into(),
            title: "Work".into(),
            original: None,
            format: None,
            through: None,
            path: PathBuf::from("none"),
            age: Duration::from_secs(90),
        }]
    }
    fn offered(&mut self, _: &str) {}
    fn write(&mut self, _: Snapshot) {}
    fn discard(&mut self, _: u64) {}
    fn adopt(&mut self, _: u64, _: &str) {}
    fn remove(&mut self, _: &str) {}
    fn problem(&mut self) -> Option<Problem> {
        None
    }
    fn finish(&mut self) {}
}

fn outline(closed: bool, points: &[(f64, f64)]) -> Shape {
    Shape::Path(Outline::new(closed, points.iter().map(|&(x, y)| Node::new(x, y, NodeKind::Line)).collect()))
}

/// Two masters on a weight axis, a static and a variable instance, an outline with a corner component and a
/// PostScript hint in `A`, and a component in `B`.
fn session() -> Session {
    let mut font = Font::new("Dialogs");
    font.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
    let template = font.masters[0].clone();
    font.masters = Arc::new(vec![
        Master { name: "Light".into(), location: PerAxis::as_read(vec![30.0]), ..template.clone() },
        Master { id: "bold".into(), name: "Bold".into(), location: PerAxis::as_read(vec![120.0]), ..template },
    ]);
    font.instances = Arc::new(vec![
        Instance { name: "Regular".into(), location: PerAxis::as_read(vec![75.0]), ..Instance::default() },
        Instance { name: "VF".into(), kind: Some("variable".into()), ..Instance::default() },
    ]);
    font.add_glyph("_corner.one", Vec::new(), 600.0).unwrap();
    font.glyph_mut("_corner.one").unwrap().layer_mut("m01").unwrap().shapes =
        vec![outline(false, &[(0.0, 50.0), (-50.0, 50.0), (-50.0, 0.0), (25.0, 0.0)])];
    font.glyph_mut("A").unwrap().layer_mut("m01").unwrap().shapes =
        vec![outline(true, &[(100.0, 0.0), (400.0, 0.0), (400.0, 500.0), (100.0, 500.0)])];
    font.glyph_mut("B").unwrap().layer_mut("m01").unwrap().shapes = vec![Shape::Component(Component::new("A", 0.0, 0.0))];
    let mut s = Session::new();
    s.add_document(font, None).unwrap();
    s.execute("cornerComponent.add", &json!({"glyph": "A", "points": [[0, 0]], "corner": "_corner.one"})).unwrap();
    s.edit("layers", |font| {
        let mut wide = font.glyph("_corner.one").unwrap().layers[0].clone();
        wide.id = "wide".into();
        font.glyph_mut("_corner.one")?.layers.push(wide);
        Ok(())
    })
    .unwrap();
    for (command, params) in [
        ("hint.ps.addHorizontalHint", json!({"glyph": "A", "origin": 0, "size": 20})),
        ("bitmap.setStrikes", json!({"add": [{"ppem": 12}]})),
        ("font.stems.add", json!({"orientation": "vertical"})),
        ("font.customParameters.add", json!({"scope": "font", "name": "Virtual Master", "value": [{"Axis": "Weight", "Location": 75}]})),
        ("font.customParameters.add", json!({"scope": "master", "targets": 1, "name": "Axis Location"})),
        ("font.customParameters.add", json!({"scope": "master", "targets": 0, "name": "Master Color", "value": "0,0,0,255"})),
        ("fontView.addListFilter", json!({"name": "Wanted", "glyphs": ["A", "Z.alt"]})),
        ("fontView.addFilterFolder", json!({"name": "Work"})),
    ] {
        s.execute(command, &params).unwrap_or_else(|e| panic!("{command}: {e}"));
    }
    s
}

/// Two more fonts, of one master each.
fn more_fonts(s: &mut Session) {
    s.execute("file.new", &json!({})).unwrap();
    s.execute("file.new", &json!({})).unwrap();
}

/// The folder of the files these setups write.
fn scratch() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-ui-closing-specs-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn execute(s: &mut Session, id: &str, params: Value) {
    s.execute(id, &params).unwrap_or_else(|e| panic!("{id}: {e}"));
}

/// The font in a file, with one earlier version of it kept.
fn kept_version(s: &mut Session) {
    let dir = scratch();
    s.set_versions_dir(Some(dir.join("Versions")));
    execute(s, "settings.set", json!({"id": "user.useVersions", "value": true}));
    execute(s, "file.saveAs", json!({"path": dir.join("Kept.glyphcraft")}));
    execute(s, "spacing.setWidth", json!({"glyphs": ["C"], "value": 999}));
    execute(s, "file.save", json!({}));
}

fn other_version() -> PathBuf {
    scratch().join("Other.glyphcraft")
}

/// Another version of the font in a file, with a width of its own.
fn differing_file(_: &mut Session) {
    let mut other = session();
    execute(&mut other, "spacing.setWidth", json!({"glyphs": ["C"], "value": 999}));
    execute(&mut other, "file.saveAs", json!({"path": other_version()}));
}

fn two_components(s: &mut Session) {
    s.edit("components", |font| {
        font.glyph_mut("B")?.layer_mut("m01").unwrap().shapes = Vec::new();
        font.glyph_mut("A")?.layer_mut("m01").unwrap().shapes = [0.0, 50.0].map(|x| Shape::Component(Component::new("C", x, 0.0))).to_vec();
        Ok(())
    })
    .unwrap();
}

fn narrow_stem(s: &mut Session) {
    s.edit("stem", |font| {
        font.glyph_mut("A")?.layer_mut("m01").unwrap().shapes = vec![outline(true, &[(100.0, 0.0), (180.0, 0.0), (180.0, 500.0), (100.0, 500.0)])];
        Ok(())
    })
    .unwrap();
}

/// A zone as high as two steps of a coarse grid.
fn zone_on_the_grid(s: &mut Session) {
    s.edit("zone", |font| {
        Arc::make_mut(&mut font.info).settings.grid_length = Some(10.0);
        for master in Arc::make_mut(&mut font.masters) {
            master.zones = vec![AlignmentZone { pos: 500.0, size: 20.0 }];
        }
        Ok(())
    })
    .unwrap();
}

fn imported_hinting(s: &mut Session) {
    execute(s, "font.customParameters.add", json!({"scope": "master", "targets": 0, "name": "prep Table Assembly", "value": "PUSHB[ ] 1"}));
}

fn cid_keyed(s: &mut Session) {
    s.execute("cid.convertToCid", &json!({"registry": "Adobe", "ordering": "Identity", "supplement": 0})).unwrap();
}

/// The window with panels over [`session`], or with `places` the one with places.
pub(crate) fn app(setup: Option<fn(&mut Session)>, places: bool) -> TestApp {
    let mut session = session();
    if let Some(setup) = setup {
        setup(&mut session);
    }
    let mut t = TestApp::with(session);
    if places {
        crate::places::commands::switch(&mut t.app, true);
        t.frames(2);
        send(&mut t, Msg::Shell(CommandRef::with_params("places.go", json!({"place": "weights", "glyph": "A"}))));
    }
    send(&mut t, Msg::View(ViewMsg::SelectGlyph("A".into())));
    t.frames(2);
    t
}

/// Every dialog of [`super::ROWS`]; `dir` holds the font collection `Two.ttc` and the drawing `home.svg`.
pub(super) fn modules(dir: &Path) -> Vec<Row> {
    let (ttc, designspace, svg) = (dir.join("Two.ttc"), dir.join("Font.designspace"), dir.join("home.svg"));
    let mut rows = vec![
        info("FieldPicker", "fieldPicker", ""),
        info("ParameterPicker", "parameterPicker", ""),
        info("FeaturePicker", "featurePicker", ""),
        info("Os2BitsDialog", "os2Bits", "fsType"),
        info("PanoseDialog", "panose", "panose"),
        info("GlyphListDialog", "glyphs", "Keep Glyphs"),
        info("RecordTableDialog", "records", "gasp Table"),
        tool_window(shell("InstructionsDialog", "hint.tt.editInstructions", json!({"target": "fpgm"}))),
        shell("DefinitionsDialog", "window.ttfZones", json!({})),
        tool_window(shell("DebuggerDialog", "window.ttDebugger", json!({"glyph": "A"}))),
        row("PreviewAddressDialog", |t| t.app.tt.preview_address.open = true),
        shell("AboutDialog", "app.about", json!({})),
        shell("RenameGroup", "dialog.renameKerningGroup", json!({"side": "left", "from": "A", "pair": {"left": "@A", "right": "V"}})),
        row("StyleName", |t| {
            // Regular is a style of this font, so the new one has no name yet.
            let doc = t.app.session.active().unwrap();
            let name = crate::places::weights::names::suggest(&doc.font, 400.0);
            let command = CommandRef::with_params("font.instance.add", json!({"styleName": name}));
            let doc = doc.id;
            send(t, Msg::Ask(Question { slot: Id::NULL, place: "weights", doc, tag: "", command, then: None, regrouped: None }));
        }),
        row("PasteConflict", |t| {
            t.app.view.kerning.question =
                Some(crate::shell::kerning_window::Question::Paste { params: serde_json::Map::new(), conflicts: Vec::new(), count: 1 });
        }),
        shell("AuditDialog", "dialog.auditKerningExceptions", json!({})),
        shell("MatchDialog", "dialog.matchKerning", json!({})),
        shell("craft: the result of Match Kerning", "dialog.matchKerning", json!({"run": true})),
        shell("BatchDialog", "dialog.autoKern", json!({})),
        shell("BatchDialog", "dialog.kernToDistance", json!({})),
        shell("BatchDialog", "dialog.removeKerningPairs", json!({})),
        shell("BatchDialog", "dialog.verticalKerning", json!({})),
        shell("OverlayDialog", "dialog.overlayFonts", json!({})),
        shell("StartDialog", "window.startWindow", json!({"chooser": true})),
        shell("SettingsDialog", "app.settings", json!({})),
        // The same command in the window with places, which has a dialog of its own for it.
        shell("PrefsDialog", "app.settings", json!({})),
        shell("ShortcutsEditor", "settings.editShortcuts", json!({})),
        row("LossDialog", move |t| send(t, Msg::run("file.saveAs", json!({"path": designspace})))),
        row("MembersDialog", move |t| send(t, Msg::run("file.open", json!({"path": ttc})))),
        row("OpenReportDialog", |t| {
            crate::app::open_report::after_run(&mut t.app, "file.open", &json!({"viewOnly": false, "warnings": ["first thing"]}));
            send(t, Msg::Shell(CommandRef::with_params("file.openReport", json!({}))));
        }),
        tool_window(row("ExportResultsDialog", |t| t.app.view.export_results.open = true)),
        shell("ReviewDialog", "hint.ps.reviewHints", json!({"glyph": "A"})),
        tool_window(shell("ActionsDialog", "dialog.actions", json!({}))),
        shell("ProfileDialog", "audit.editProfile", json!({})),
        shell("ProfileDialog", "audit.editProfile", json!({"duplicate": true})),
        row("SmartGlyphDialog", |t| t.app.view.components.smart_glyph = Some(SmartGlyphView { glyph: "A".into(), ..SmartGlyphView::default() })),
        row("SmartComponentDialog", |t| {
            t.app.view.components.smart_component =
                Some(SmartTargets { glyph: "B".into(), layer: "m01".into(), background: false, components: vec![0] });
        }),
        shell("SampleStringsDialog", "edit.selectSampleText", json!({})),
        shell("FindGlyphsDialog", "edit.find", json!({"query": "A"})),
        no_button(row("ExternalDialog", |t| t.app.view.extensions.external.open = true)),
        no_button(row("ExternalDialog", |t| {
            t.app.view.extensions.external.open = true;
            t.app.view.extensions.external.reviewing = true;
        })),
        shell("ManagerDialog", "window.pluginManager", json!({})),
        shell("ImportOutlinesDialog", "dialog.importOutlines", json!({"files": [svg]})),
        row("TypedDialog", |t| ask(t, true)),
        row("IncludeDialog", |t| ask(t, false)),
        shell("AxisMappingsDialog", "axisMappings.showDialog", json!({})),
        tool_window(shell("CrossAxisDialog", "window.crossAxisMappings", json!({}))),
        shell("PrintDialog", "file.print", json!({})),
        row("craft: unsaved changes", |t| {
            let _ = crate::app::close::fired(&mut t.app, &CommandRef::with_params("file.close", json!({})));
        }),
        row("ChangedOnDiskDialog", |t| t.app.view.changed_on_disk = Some(Default::default())),
        row("craft: a device asks for the preview", |t| {
            t.app.view.settings.noticed.clear();
            let _ = t.app.session.sharing_mut().ask("192.168.1.20", &[]);
        }),
        no_button(row("craft: recovered documents", |t| crate::app::recovery::start(&mut t.app, Some(Box::new(OneLeftover))))),
        Row { outside: true, cross: false, button: false, ..shell("craft: the command palette", "app.commandPalette", json!({})) },
    ];
    for (id, params) in [
        ("glyph.addComponent", json!({})),
        ("glyph.addComponentAllMasters", json!({})),
        ("cornerComponent.add", json!({"glyph": "A", "points": [[0, 0]]})),
        ("capComponent.add", json!({"glyph": "A", "points": [[0, 0]]})),
        ("segmentComponent.add", json!({"glyph": "A", "segments": [[0, 0]]})),
        ("brush.add", json!({"glyph": "A", "segments": [[0, 0]]})),
    ] {
        rows.push(row("GlyphPicker", move |t| {
            assert!(super::glyph_picker::fired(&mut t.app, id, &params), "{id} opens the picker");
        }));
    }
    rows
}

/// What the dialog `id` needs to open: its parameters, and what the font needs.
fn needs(id: &str) -> (Value, Option<fn(&mut Session)>) {
    let strike = json!({"ppem": 12, "depth": 1});
    let params = match id {
        "dialog.addGlyphsExisting" => json!({"text": "A", "existing": ["A"], "onExisting": "keep"}),
        "dialog.assignBackgroundMasters" => return (json!({"glyphs": ["A"], "font": 0}), Some(more_fonts)),
        "dialog.interpolateFonts" | "dialog.mergeFontsToMasters" => return (json!({}), Some(more_fonts)),
        "dialog.editCidSubfonts" | "dialog.flattenCid" => return (json!({}), Some(cid_keyed)),
        "dialog.browseVersions" => return (json!({}), Some(kept_version)),
        "dialog.copyComponentTransformation" => return (json!({}), Some(two_components)),
        "dialog.mergeFromFile" => return (json!({"path": other_version()}), Some(differing_file)),
        "dialog.removeImportedHinting" => return (json!({}), Some(imported_hinting)),
        "dialog.saveActionSet" => json!({"steps": [{"command": "path.reverseDirection", "params": {}}]}),
        "dialog.saveRecordedMacro" => return (json!({}), Some(|s| execute(s, "script.recordMacro", json!({"action": "start"})))),
        "dialog.stemWidth" => return (json!({}), Some(narrow_stem)),
        "dialog.widenZones" => return (json!({}), Some(zone_on_the_grid)),
        "fontInfo.removeExportProfile" => {
            return (json!({}), Some(|s| execute(s, "file.saveExportProfile", json!({"name": "Mine", "settings": {}}))));
        }
        "dialog.axisLocation" => json!({"targets": 1}),
        "dialog.masterColorPicker" => json!({"targets": ["m01"]}),
        "dialog.bitmapWidth" => json!({"glyph": "A", "strike": strike}),
        "dialog.importFeaturesMissingGlyphs" => json!({"text": "feature liga {\n  sub f i by f_i;\n} liga;\n"}),
        "dialog.importOutlinesMissingGlyph" => json!({"files": ["Z.svg"], "onMissingGlyph": "add"}),
        "dialog.listFilterEditor" => json!({"filter": "filters/Wanted"}),
        "dialog.filterFolder" => json!({"filter": "filters/Work"}),
        "dialog.missingGlyphs" => json!({"entry": "filters/Wanted"}),
        "dialog.pasteSpecial" => json!({"text": "", "targets": ["A"]}),
        "fontInfo.masterIconPicker" => json!({"masters": [0]}),
        "fontInfo.metricEditor" => json!({"metric": 0}),
        "fontInfo.stemScope" => json!({"stem": 0}),
        "popover.cornerLayerSize" => json!({"glyph": "_corner.one", "layer": "wide"}),
        _ => json!({}),
    };
    (params, None)
}

/// The dialogs written as specs and the ones generated for the filters.
fn specs() -> Vec<Row> {
    let written = SPECS.iter().flat_map(|specs| specs.iter()).map(|d| d.id.to_string());
    let generated = filters_with_params().into_iter().map(|(command, _)| generated_id(command));
    let ids: BTreeSet<String> = written.chain(generated).collect();
    ids.into_iter()
        .map(|id| {
            let (params, setup) = needs(&id);
            let open = move |t: &mut TestApp| {
                if let Err(e) = form::open_command(&mut t.app, &json!({"dialog": id, "params": params})) {
                    t.app.status = format!("{id}: {e}");
                }
            };
            Row { setup, ..row("SpecDialog", open) }
        })
        .collect()
}

pub(crate) fn shows(t: &TestApp) -> bool {
    !openings(t).is_empty() || t.app.view.commands.palette_open
}

/// The number of each open dialog's opening: a dialog that opens again has another one.
pub(crate) fn openings(t: &TestApp) -> Vec<Option<u64>> {
    WindowDialogs::of(&t.frames.ctx, &WindowKey::main()).with(|host| host.open_dialogs().iter().map(|d| host.open_serial(d.id)).collect())
}

/// An enabled button of the window's dialog.
#[derive(Clone, Debug)]
pub(super) struct Button {
    pub(super) label: String,
    at: Pos2,
    /// Its middle, from the top of the dialog.
    down: f32,
}

pub(super) fn buttons(t: &mut TestApp) -> Vec<Button> {
    let all = t.ok("ui.elements", json!({"limit": 2000}))["elements"].as_array().cloned().unwrap_or_default();
    let rect = |e: &Value| -> Option<Rect> {
        let [x0, y0, x1, y1]: [f32; 4] = serde_json::from_value(e["rect"].clone()).ok()?;
        Some(Rect::from_min_max(pos2(x0, y0), pos2(x1, y1)))
    };
    let dialog = all.iter().rev().find(|e| e["role"] == "dialog" || e["role"] == "alertDialog").and_then(rect);
    let Some(dialog) = dialog else { return Vec::new() };
    all.iter()
        .filter(|e| e["role"] == "button" && e["enabled"] == true)
        .filter_map(|e| Some((e["label"].as_str()?.to_string(), rect(e)?.center())))
        .filter(|(_, at)| dialog.contains(*at))
        .map(|(label, at)| Button { label, at, down: at.y - dialog.top() })
        .collect()
}

fn click(at: Pos2) -> Vec<Vec<Event>> {
    let press = |pressed| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    vec![vec![Event::PointerMoved(at)], vec![press(true)], vec![press(false)]]
}

/// What the button may be called that leaves the open dialog as it was.
pub(super) fn leaving(t: &TestApp) -> [&'static str; 6] {
    let own = t.app.dialogs.open.as_ref().map_or("", |d| d.buttons[1]);
    [own, "Cancel", "Close", "Done", "Later", "OK"]
}

/// The input of one way out of a dialog, a list of events a frame; `Err` says why it cannot be tried.
fn way_out(t: &mut TestApp, way: &str) -> Result<Vec<Vec<Event>>, String> {
    /// Height of a dialog's header, in points.
    const HEADER: f32 = 48.0;
    if way == "Escape" {
        // The first one may be the focused field's.
        let release = Event::Key { key: Key::Escape, physical_key: None, pressed: false, repeat: false, modifiers: Modifiers::NONE };
        return Ok(vec![vec![key_press(Key::Escape, Modifiers::NONE), release]; 2]);
    }
    if way == "a click outside" {
        return Ok(click(pos2(30.0, 700.0)));
    }
    let found = buttons(t);
    let cross = way == "×";
    let leaves = leaving(t);
    let labels: &[&str] = if cross { &["Close"] } else { &leaves };
    let named = |label: &&str| found.iter().rev().find(|b| b.label == **label && (b.down < HEADER) == cross);
    let at = labels.iter().find_map(named).map(|b| b.at).ok_or_else(|| format!("no such button among {found:?}"))?;
    Ok(click(at))
}

/// What goes wrong with the dialog of `row`, each way out tried on a fresh opening.
fn faults(shared: &mut TestApp, row: &Row, places: bool) -> Vec<String> {
    let mut own = row.setup.map(|setup| app(Some(setup), places));
    let t = own.as_mut().unwrap_or(shared);
    let mut out = Vec::new();
    for (way, _) in
        [("Escape", row.escape), ("a click outside", row.outside), ("×", row.cross), ("the cancel button", row.button)].into_iter().filter(|w| w.1)
    {
        t.app.status.clear();
        (row.open)(t);
        t.frames(SETTLE);
        let name = format!("{} {}", row.dialog, t.app.dialogs.open.as_ref().map_or("", |d| d.id.as_str()));
        if !shows(t) {
            out.push(format!("{name}: does not open: {}", t.app.status));
            *t = app(row.setup, places);
            break;
        }
        let first = openings(t);
        let mut again = false;
        match way_out(t, way) {
            Ok(input) => {
                for events in input {
                    if !shows(t) {
                        break;
                    }
                    for frame in std::iter::once(events).chain(vec![Vec::new(); SETTLE]) {
                        t.frame_with(frame);
                        again |= openings(t).iter().any(|n| !first.contains(n));
                    }
                }
                if shows(t) {
                    out.push(format!("{name}: {way} does not close it"));
                } else if again {
                    out.push(format!("{name}: opens again for a moment after {way}"));
                }
            }
            Err(e) => out.push(format!("{name}: {way}: {e}")),
        }
        if shows(t) {
            *t = app(row.setup, places);
        }
    }
    out
}

/// What of the dialog of `row` is cut off, in each of the windows it has to fit in.
fn cuts(shared: &mut TestApp, row: &Row, places: bool) -> Vec<String> {
    let mut own = row.setup.map(|setup| app(Some(setup), places));
    let t = own.as_mut().unwrap_or(shared);
    let mut out = Vec::new();
    for window in WINDOWS {
        resize(t, window);
        (row.open)(t);
        t.frames(SETTLE);
        let name = format!("{} {}", row.dialog, t.app.dialogs.open.as_ref().map_or("", |d| d.id.as_str()));
        if shows(t) {
            let last = if row.button { leaving(t).to_vec() } else { Vec::new() };
            out.extend(cut_off(t, window.0, &last).into_iter().map(|wrong| format!("{name} in {window:?}: {wrong}")));
        } else {
            out.push(format!("{name} in {window:?}: does not open: {}", t.app.status));
        }
        for events in way_out(t, "Escape").unwrap_or_default() {
            t.frame_with(events);
            t.frames(SETTLE);
        }
        if shows(t) {
            *t = app(row.setup, places);
        }
    }
    as_before(t);
    out
}

/// Tries every row with `faults`, shared out over a few windows that run side by side: windows with panels, or with `places`.
fn check(places: bool, rows: impl Fn() -> Vec<Row> + Sync, faults: impl Fn(&mut TestApp, &Row, bool) -> Vec<String> + Sync) {
    const WINDOWS: usize = 4;
    let share = |first: usize| {
        let mut t = app(None, places);
        rows().iter().skip(first).step_by(WINDOWS).flat_map(|row| faults(&mut t, row, places)).collect::<Vec<String>>()
    };
    let faults: Vec<String> = std::thread::scope(|scope| {
        let running: Vec<_> = (0..WINDOWS)
            .map(|first| {
                scope.spawn({
                    let share = &share;
                    move || share(first)
                })
            })
            .collect();
        running.into_iter().flat_map(|window| window.join().unwrap()).collect()
    });
    assert!(faults.is_empty(), "{} faults:\n{}", faults.len(), faults.join("\n"));
}

/// The dialog types this crate has, read from its source.
fn types(dir: &Path, found: &mut BTreeSet<String>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            types(&path, found);
        } else if path.extension().is_some_and(|e| e == "rs") {
            let source = std::fs::read_to_string(&path).unwrap();
            let named = source.lines().filter_map(|l| l.strip_prefix("impl StackDialog for ")?.split([' ', '<']).next());
            found.extend(named.map(str::to_string));
        }
    }
}

/// A new folder with the font collection and the drawing the rows open.
pub(super) fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-ui-closing-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("home.svg"), r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M3 11L12 3l9 8v10H3z"/></svg>"#)
        .unwrap();
    let mut s = Session::with_document();
    let (ttf, ttc) = (dir.join("One.ttf"), dir.join("Two.ttc"));
    s.execute("file.exportStatic", &json!({"destination": ttf, "timestamp": 0})).unwrap();
    s.execute("collection.pack", &json!({"fonts": [ttf, ttf], "output": ttc})).unwrap();
    dir
}

#[test]
fn every_dialog_type_has_a_row() {
    let mut known = BTreeSet::new();
    types(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut known);
    let rows = modules(Path::new("")).into_iter().chain(specs());
    let tried: BTreeSet<String> = rows.map(|r| r.dialog.to_string()).filter(|d| !d.starts_with("craft: ")).collect();
    assert_eq!(tried, known);
}

#[test]
fn escape_the_cross_and_cancel_close_every_module_dialog() {
    let dir = folder("modules");
    check(false, || modules(&dir).into_iter().filter(|row| row.dialog != "PrefsDialog").collect(), faults);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn escape_the_cross_and_cancel_close_every_spec_dialog() {
    check(false, specs, faults);
    let _ = std::fs::remove_dir_all(scratch());
}

/// Every dialog opens over the window with places, and is left there in the same ways. In place of the command palette it
/// has its Search, which is no dialog (`places::frame`'s tests).
#[test]
fn every_dialog_opens_and_closes_in_the_window_with_places() {
    let dir = folder("places");
    check(true, || in_places(&dir), faults);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The dialogs the window with places has.
fn in_places(dir: &Path) -> Vec<Row> {
    let elsewhere = ["craft: the command palette", "SettingsDialog"];
    modules(dir).into_iter().chain(specs()).filter(|row| !elsewhere.contains(&row.dialog)).collect()
}

#[test]
fn nothing_of_any_dialog_is_cut_off() {
    let dir = folder("whole");
    check(true, || in_places(&dir), cuts);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Presses the button `label` of the window's dialog.
pub(super) fn press(t: &mut TestApp, label: &str) {
    let found = buttons(t);
    let at = found.iter().rev().find(|b| b.label == label).unwrap_or_else(|| panic!("no {label} among {found:?}")).at;
    for events in click(at) {
        t.frame_with(events);
    }
    t.frames(SETTLE);
}

/// The dialogs whose app state says "open" while they show: the button does its job and closes the dialog, its command
/// closes it too, and after each of the two it opens again.
#[test]
fn ok_does_its_job_and_a_closed_dialog_opens_again() {
    let shell = |id: &'static str, params: Value| (id, params);
    let text = |t: &TestApp| crate::canvas::text::reply(&t.app)["text"].clone();
    let components = |t: &TestApp| json!(t.app.session.font().unwrap().glyph("B").unwrap().layers[0].shapes.len());
    type Did = fn(&TestApp) -> Value;
    type Call = (&'static str, Value);
    let picker = "editView.chooseGlyph";
    let jobs: [(Call, Call, &str, Did); 3] = [
        (shell("edit.find", json!({"query": "A"})), shell("edit.find", json!({"open": false})), "Insert", text),
        (shell(picker, json!({"glyph": "B", "query": "A"})), shell(picker, json!({"open": false})), "Choose", components),
        (shell("edit.selectSampleText", json!({})), shell("edit.selectSampleText", json!({"index": 1})), "Choose", text),
    ];
    for (open, close, button, did) in jobs {
        let mut t = app(None, false);
        let run = |t: &mut TestApp, (id, params): &Call| {
            t.app.status.clear();
            send(t, Msg::Shell(CommandRef::with_params(*id, params.clone())));
            t.frames(SETTLE);
            assert!(t.app.status.is_empty(), "{id} {params}: {}", t.app.status);
        };
        run(&mut t, &open);
        assert!(shows(&t), "{open:?} opens it");
        run(&mut t, &close);
        assert!(!shows(&t), "{close:?} closes it");
        run(&mut t, &("editView.setText", json!({"text": "B"})));
        run(&mut t, &open);
        assert!(shows(&t), "{open:?} opens it after its command closed it");
        let before = did(&t);
        press(&mut t, button);
        assert!(!shows(&t), "{open:?}: {button} closes it");
        assert_ne!(did(&t), before, "{open:?}: {button} does its job: {}", t.app.status);
        run(&mut t, &open);
        assert!(shows(&t), "{open:?} opens it after {button}");
    }
}

/// The width of A in the file at `path`.
fn width(path: &Path) -> f64 {
    let mut s = Session::new();
    s.execute("file.open", &json!({"path": path})).unwrap();
    s.font().unwrap().glyph("A").unwrap().layers[0].width
}

/// The question after a save that another program was faster with: it gave A the width 1234 in the file, and the open font
/// has 777. Save As… writes `Other.glyphspackage`. With the folder, the file and that other one.
fn changed_by_another(name: &str) -> (TestApp, PathBuf, PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("glyphcraft-ui-changed-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (path, elsewhere) = (dir.join("Font.glyphspackage"), dir.join("Other.glyphspackage"));
    let files = ScriptedFiles::answering([Picked::Saved { path: elsewhere.clone(), file_type: None }]);
    let host = Host::builder(APP).files(Arc::new(files)).build();
    let mut t = TestApp::over(Frames::new(), GlyphCraftApp::with_edit_tab(session(), Arc::new(host)));
    t.ok("engine.execute", json!({"command": "file.saveAs", "params": {"path": path}}));
    let mut other = Session::new();
    other.execute("file.open", &json!({"path": path})).unwrap();
    other.execute("spacing.setWidth", &json!({"glyphs": ["A"], "value": 1234})).unwrap();
    other.execute("file.save", &json!({})).unwrap();
    t.ok("engine.execute", json!({"command": "spacing.setWidth", "params": {"glyphs": ["A"], "value": 777}}));

    send(&mut t, Msg::run("file.save", json!({})));
    t.frames(SETTLE);
    assert!(shows(&t), "the save asks: {}", t.app.status);
    assert!(!t.app.status.contains("changed on disk"), "the question says it: {}", t.app.status);
    (t, dir, path, elsewhere)
}

/// An answer is about the font that was saved, also from behind another one. Once that font was closed, nothing is written
/// and that is said.
#[test]
fn a_changed_file_is_answered_for_its_own_font() {
    for (i, (button, closed)) in [("Replace", false), ("Save As…", false), ("Replace", true), ("Save As…", true)].into_iter().enumerate() {
        let (mut t, dir, path, elsewhere) = changed_by_another(&format!("font-{i}"));
        let asked = t.app.session.active().unwrap().id;
        t.ok("engine.execute", json!({"command": "file.new", "params": {}}));
        if closed {
            t.ok("engine.execute", json!({"command": "document.activate", "params": {"index": 0}}));
            t.ok("engine.execute", json!({"command": "file.close", "params": {"discard": true}}));
        }
        t.frames(SETTLE);
        assert_ne!(t.app.session.active().unwrap().id, asked);
        press(&mut t, button);
        let written = |wanted: &str| !closed && button == wanted;
        assert_eq!(width(&path), if written("Replace") { 777.0 } else { 1234.0 }, "{button}, {closed}: {}", t.app.status);
        assert_eq!(elsewhere.exists(), written("Save As…"), "{button}, {closed}: {}", t.app.status);
        assert_eq!(t.app.status.contains("was closed meanwhile"), closed, "{button}: {}", t.app.status);
        assert!(t.app.session.documents().iter().all(|d| d.id == asked || d.path.is_none()), "the other font is not written");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// A save refused because another program changed the file, answered in each way, while a device waits for the preview:
/// each of the two questions gets its own answer, and no text for programmers shows beside it.
#[test]
fn the_changed_on_disk_question_and_the_device_notice_each_get_their_answer() {
    for button in ["Review…", "Replace", "Save As…", "Cancel"] {
        let (mut t, dir, path, elsewhere) = changed_by_another(&button.len().to_string());
        assert!(t.app.session.sharing_mut().ask("192.168.1.20", &[]));
        t.frames(SETTLE);
        press(&mut t, button);
        assert_eq!(width(&path), if button == "Replace" { 777.0 } else { 1234.0 }, "{button}: {}", t.app.status);
        assert_eq!(elsewhere.exists(), button == "Save As…", "{button}: {}", t.app.status);
        assert_eq!(t.app.session.active().unwrap().modified(), matches!(button, "Cancel" | "Review…"), "{button}: {}", t.app.status);
        assert_eq!(t.app.view.changed_on_disk, None, "{button}");
        let external = &t.app.view.extensions.external;
        assert_eq!((external.open, external.reviewing), (button == "Review…", button == "Review…"), "{button}");
        if external.open {
            assert!(!external.lines.is_empty(), "the other program's change is listed");
            press(&mut t, "Reject All");
        }

        assert!(shows(&t), "{button}: the device is asked about next");
        press(&mut t, "Accept");
        assert!(!shows(&t) && t.app.session.sharing().pending.is_empty(), "{button}: {}", t.app.status);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// A click on a tab of a dialog shows that tab, the first time and on the way back.
#[test]
fn a_clicked_tab_shows() {
    let mut t = app(None, false);
    send(&mut t, Msg::Shell(CommandRef::with_params("file.export", json!({}))));
    t.frames(SETTLE);
    let tabs = |t: &mut TestApp| t.ok("ui.elements", json!({"role": "tab", "limit": 2000}))["elements"].as_array().cloned().unwrap();
    for label in ["Variable Fonts", "OTF", "Variable Fonts"] {
        let tab = tabs(&mut t).into_iter().find(|e| e["label"] == label).unwrap_or_else(|| panic!("no tab {label}"));
        t.ok("ui.click", json!({"element": tab["id"]}));
        t.frames(3 * SETTLE);
        assert!(tabs(&mut t).iter().any(|e| e["label"] == label && e["selected"] == true), "{label} shows");
    }
}
