//! Projects: export instances linked to a font file and kept in a project file of their own. The
//! font is read from disk (it need not be open) and never written.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::{Path, PathBuf};

use std::sync::Arc;

use glyphcraft_engine::{EngineError, Session, work};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn fails(s: &mut Session, id: &str, p: Value) -> String {
    match s.execute(id, &p) {
        Ok(v) => panic!("{id} {p} should fail, returned {v}"),
        Err(e) => e.to_string(),
    }
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-projects-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Value {
    json!([{"x": x0, "y": y0}, {"x": x1, "y": y0}, {"x": x1, "y": y1}, {"x": x0, "y": y1}])
}

/// Saves a one-master font with a drawn `A` and the instances Regular and Bold to
/// `dir/Family.glyphcraft`, closes it, and returns its path.
fn saved_font(dir: &Path) -> PathBuf {
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(60.0, 0.0, 560.0, 700.0)}));
    run(&mut s, "font.instance.add", json!({"styleName": "Regular"}));
    run(&mut s, "font.instance.add", json!({"styleName": "Bold", "weightClass": 700}));
    let path = dir.join("Family.glyphcraft");
    run(&mut s, "file.saveAs", json!({"path": path.to_string_lossy()}));
    run(&mut s, "file.close", json!({}));
    assert!(s.documents().is_empty());
    path
}

fn names(project: &Value) -> Vec<String> {
    project["instances"].as_array().unwrap().iter().map(|i| i["name"].as_str().unwrap().to_string()).collect()
}

fn active(s: &mut Session) -> Value {
    let list = run(s, "project.list", json!({}));
    let id = list["active"].as_u64().unwrap();
    list["projects"].as_array().unwrap().iter().find(|p| p["id"].as_u64() == Some(id)).unwrap().clone()
}

#[test]
fn a_project_is_linked_edited_saved_reopened_reverted_and_exported_with_its_font_closed() {
    let dir = temp("flow");
    let font_path = saved_font(&dir);
    let font_bytes = std::fs::read(&font_path).unwrap();
    let mut s = Session::new();

    let created = run(&mut s, "file.newProject", json!({}));
    assert_eq!(created["project"]["title"], "Untitled Project");
    assert!(names(&created["project"]).is_empty());

    // Linking reads the closed font and starts the list from its instances.
    let linked = run(&mut s, "project.linkFont", json!({"font": font_path.to_string_lossy()}));
    assert_eq!(linked["copied"], 2);
    assert_eq!(names(&linked["project"]), ["Regular", "Bold"]);
    assert!(s.documents().is_empty(), "linking opens no font document");

    run(&mut s, "project.removeInstances", json!({"instances": ["Bold"]}));
    let dup = run(&mut s, "project.duplicateInstances", json!({"instances": [0]}));
    assert_eq!(dup["indexes"], json!([1]));
    let edited = run(
        &mut s,
        "project.editInstance",
        json!({"instance": 1, "changes": {"styleName": "Web", "customParameters": [{"action": "add", "name": "fileName", "value": "Web-Out"}]}}),
    );
    assert_eq!(names(&edited["project"]), ["Regular", "Web"]);
    run(&mut s, "project.addInstance", json!({"styleName": "Extra", "at": 0}));
    run(
        &mut s,
        "project.editInstance",
        json!({"instance": "Extra", "changes": {"customParameters": [{"action": "add", "name": "Export Folder", "value": "extra"}, {"action": "add", "name": "fileName", "value": "Extra-Out"}]}}),
    );
    let moved = run(&mut s, "project.moveInstances", json!({"instances": ["Extra"], "to": 2}));
    assert_eq!(names(&moved["project"]), ["Regular", "Web", "Extra"]);
    let out = dir.join("out");
    run(&mut s, "project.setExportDestination", json!({"folder": out.to_string_lossy()}));

    // Export needs a saved project.
    let err = fails(&mut s, "project.export", json!({"timestamp": 0}));
    assert!(err.contains("save"), "{err}");

    let project_path = dir.join("web.glyphcraftproject");
    let saved = run(&mut s, "project.save", json!({"path": project_path.to_string_lossy()}));
    assert_eq!(saved["project"]["title"], "web");
    assert_eq!(saved["project"]["modified"], false);
    let text = std::fs::read_to_string(&project_path).unwrap();
    assert!(text.contains("\"format\": \"glyphcraft-project\""), "{text}");
    assert!(text.contains("\"font\": \"Family.glyphcraft\""), "the link is stored relative: {text}");
    assert!(text.contains("\"destination\": \"out\""), "{text}");

    let exported = run(&mut s, "project.export", json!({"timestamp": 0}));
    assert_eq!(exported["written"], 3, "{exported}");
    assert!(out.join("Web-Out.ttf").is_file());
    assert!(out.join("extra").join("Extra-Out.ttf").is_file(), "the Export Folder parameter places the file");
    assert!(s.documents().is_empty(), "export opens no font document");

    // Reopen: the project reads back as saved; revert takes the font's instances again.
    run(&mut s, "project.close", json!({}));
    assert!(s.projects().is_empty());
    let opened = run(&mut s, "project.open", json!({"path": project_path.to_string_lossy()}));
    assert_eq!(names(&opened["project"]), ["Regular", "Web", "Extra"]);
    assert_eq!(opened["project"]["fontRead"], true);
    assert_eq!(opened["project"]["font"], json!(font_path.to_string_lossy()));
    let again = run(&mut s, "project.open", json!({"path": project_path.to_string_lossy()}));
    assert_eq!(again["alreadyOpen"], true);
    assert_eq!(s.projects().len(), 1);
    let reverted = run(&mut s, "project.revertInstances", json!({}));
    assert_eq!(names(&reverted["project"]), ["Regular", "Bold"]);
    assert_eq!(reverted["project"]["modified"], true);
    let err = fails(&mut s, "project.close", json!({}));
    assert!(err.contains("unsaved"), "{err}");
    run(&mut s, "project.close", json!({"discard": true}));

    assert_eq!(std::fs::read(&font_path).unwrap(), font_bytes, "the font file is never written");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_broken_link_is_refused_at_export_and_reported_on_open() {
    let dir = temp("broken");
    let font_path = saved_font(&dir);
    let mut s = Session::new();
    run(&mut s, "file.newProject", json!({"font": font_path.to_string_lossy()}));
    run(&mut s, "project.setExportDestination", json!({"folder": dir.join("out").to_string_lossy()}));
    let project_path = dir.join("p.glyphcraftproject");
    run(&mut s, "project.save", json!({"path": project_path.to_string_lossy()}));

    std::fs::rename(&font_path, dir.join("Renamed.glyphcraft")).unwrap();
    let err = fails(&mut s, "project.export", json!({"timestamp": 0}));
    assert!(err.contains("choose the font again"), "{err}");
    assert!(!dir.join("out").exists(), "a failed export writes nothing");
    let err = fails(&mut s, "project.revertInstances", json!({}));
    assert!(err.contains("choose the font again"), "{err}");

    run(&mut s, "project.close", json!({}));
    let opened = run(&mut s, "project.open", json!({"path": project_path.to_string_lossy()}));
    assert_eq!(opened["project"]["fontRead"], false);
    assert!(!opened["warnings"].as_array().unwrap().is_empty());
    assert_eq!(names(&opened["project"]), ["Regular", "Bold"], "the instances stay");

    // Choosing the font again mends the link and keeps the project's instances.
    let relinked = run(&mut s, "project.linkFont", json!({"font": dir.join("Renamed.glyphcraft").to_string_lossy()}));
    assert_eq!(relinked["copied"], 0);
    assert_eq!(relinked["project"]["fontRead"], true);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_refused_project_command_changes_nothing() {
    let dir = temp("refused");
    let font_path = saved_font(&dir);
    let mut s = Session::new();
    let err = fails(&mut s, "project.addInstance", json!({}));
    assert!(err.contains("no project open"), "{err}");
    run(&mut s, "file.newProject", json!({"font": font_path.to_string_lossy()}));
    let before = active(&mut s);

    let refused = [
        ("project.moveInstances", json!({"instances": [0], "to": 5})),
        ("project.removeInstances", json!({"instances": ["Black"]})),
        ("project.editInstance", json!({"instance": 0, "changes": {"weightClass": 5000}})),
        ("project.editInstance", json!({"instance": 0, "changes": {"styleName": "X", "colour": 1}})),
        (
            "project.editInstance",
            json!({"instance": 0, "changes": {"styleName": "X", "customParameters": [{"action": "set", "name": "fileName", "value": "A"}]}}),
        ),
        ("project.addInstance", json!({"kind": "variableFontSetting", "weightClass": 700})),
        ("project.editInstance", json!({"instance": 0, "changes": {"fields": [{"action": "set", "key": "noSuchField", "value": "A"}]}})),
        ("project.linkFont", json!({"font": dir.join("missing.glyphs").to_string_lossy()})),
        ("project.save", json!({"path": dir.join("p.glyphsproject").to_string_lossy()})),
        ("project.save", json!({"path": dir.join("p.txt").to_string_lossy()})),
        ("project.save", json!({})),
        ("project.duplicateInstances", json!({"instances": [], "to": 0})),
    ];
    for (id, params) in refused {
        fails(&mut s, id, params.clone());
        assert_eq!(active(&mut s), before, "{id} {params} changed the project");
    }

    // A hostile project file is refused with a message and opens nothing.
    let junk = dir.join("junk.glyphcraftproject");
    std::fs::write(&junk, br#"{"format": "glyphcraft-project", "instances": [{"name": "A", "location": [1e308]}]}"#).unwrap();
    fails(&mut s, "project.open", json!({"path": junk.to_string_lossy()}));
    assert_eq!(s.projects().len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Saves a two-master font with a drawn `A` and no instances to `dir/Axis.glyphcraft`, closes it, and returns its path.
fn saved_variable_font(dir: &Path) -> PathBuf {
    let mut s = Session::with_document();
    run(&mut s, "font.axes.add", json!({"name": "Weight", "tag": "wght"}));
    run(&mut s, "font.master.add", json!({"name": "Bold"}));
    run(&mut s, "font.master.setAxisLocation", json!({"masters": [0], "location": [400]}));
    run(&mut s, "font.master.setAxisLocation", json!({"masters": [1], "location": [700]}));
    let masters: Vec<String> = s.font().unwrap().masters.iter().map(|m| m.id.clone()).collect();
    for (id, right) in masters.iter().zip([400.0, 560.0]) {
        run(&mut s, "path.addPath", json!({"glyph": "A", "layer": id, "nodes": rect(60.0, 0.0, right, 700.0)}));
    }
    s.edit("Notdef", |font| {
        let mut notdef = font.glyph_mut(".notdef")?;
        let shapes = notdef.layers[0].shapes.clone();
        notdef.layers.iter_mut().for_each(|layer| layer.shapes = shapes.clone());
        Ok(())
    })
    .unwrap();
    let path = dir.join("Axis.glyphcraft");
    run(&mut s, "file.saveAs", json!({"path": path.to_string_lossy()}));
    path
}

/// A retail and a trial setting of a project give the variable fonts a font holding the same settings gives, byte for
/// byte. A setting that is not active is left out.
#[test]
fn variable_font_settings_of_a_project_export_as_the_fonts_own_do() {
    let dir = temp("variable");
    let font_path = saved_variable_font(&dir);
    let out = dir.join("project");
    let mut s = Session::new();
    run(&mut s, "file.newProject", json!({}));
    run(&mut s, "project.linkFont", json!({"font": font_path.to_string_lossy()}));
    for name in ["Retail", "Trial", "Off"] {
        run(&mut s, "project.addInstance", json!({"kind": "variableFontSetting", "styleName": name}));
        let stem = json!({"customParameters": [{"action": "add", "name": "fileName", "value": format!("{name}VF")}]});
        run(&mut s, "project.editInstance", json!({"instance": name, "changes": stem}));
    }
    let folder = json!({"customParameters": [{"action": "add", "name": "Export Folder", "value": "Sub"}]});
    run(&mut s, "project.editInstance", json!({"instance": "Trial", "changes": folder}));
    run(&mut s, "project.editInstance", json!({"instance": "Off", "changes": {"active": false}}));
    run(&mut s, "project.setExportDestination", json!({"folder": out.to_string_lossy()}));
    run(&mut s, "project.save", json!({"path": dir.join("p.glyphcraftproject").to_string_lossy()}));
    let r = run(&mut s, "project.export", json!({"timestamp": 0}));
    assert_eq!(r["written"], 2, "{r}");

    let own = dir.join("font");
    let mut s = Session::new();
    run(&mut s, "file.open", json!({"path": font_path.to_string_lossy()}));
    for name in ["Retail", "Trial"] {
        let at = run(&mut s, "font.instance.addVariableFontSetting", json!({"name": name}))["index"].clone();
        let stem = json!({"scope": "instance", "targets": [at], "name": "fileName", "value": format!("{name}VF")});
        run(&mut s, "font.customParameters.add", stem);
        if name == "Trial" {
            run(&mut s, "font.customParameters.add", json!({"scope": "instance", "targets": [at], "name": "Export Folder", "value": "Sub"}));
        }
    }
    run(&mut s, "file.exportVariable", json!({"destination": own.to_string_lossy(), "timestamp": 0}));
    for name in ["RetailVF.ttf", "Sub/TrialVF.ttf"] {
        assert_eq!(std::fs::read(out.join(name)).unwrap(), std::fs::read(own.join(name)).unwrap(), "{name}");
    }
    assert!(!out.join("OffVF.ttf").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

/// General fields and coordinates of a project instance are edited; with the axis gone from the linked font the project
/// still opens, keeps its instances and warns.
#[test]
fn a_project_edits_fields_and_coordinates_and_survives_a_removed_axis() {
    let dir = temp("axis");
    let font_path = saved_variable_font(&dir);
    let mut s = Session::new();
    run(&mut s, "file.newProject", json!({}));
    run(&mut s, "project.linkFont", json!({"font": font_path.to_string_lossy()}));
    run(&mut s, "project.addInstance", json!({"styleName": "Medium", "axes": {"wght": 500}}));
    let fields = json!([
        {"action": "set", "key": "familyNames", "value": "Trial Sans"},
        {"action": "setLanguage", "key": "familyNames", "language": "DEU", "value": "Probe Sans"},
    ]);
    let edited = run(&mut s, "project.editInstance", json!({"instance": "Medium", "changes": {"axes": {"wght": 600}, "fields": fields}}));
    assert_eq!(edited["changed"].as_array().unwrap().len(), 2, "{edited}");
    let medium = |s: &Session| s.projects()[0].data.instances.iter().find(|i| i.name == "Medium").unwrap().clone();
    assert_eq!(medium(&s).location, glyphcraft_model::PerAxis::as_read(vec![600.0]));
    let project_path = dir.join("p.glyphcraftproject");
    run(&mut s, "project.save", json!({"path": project_path.to_string_lossy()}));
    run(&mut s, "project.close", json!({}));

    std::fs::rename(saved_font(&dir), &font_path).unwrap();
    let opened = run(&mut s, "project.open", json!({"path": project_path.to_string_lossy()}));
    assert!(opened["warnings"].as_array().unwrap().iter().any(|w| w.as_str().unwrap().contains("more axes")), "{opened}");
    assert_eq!(medium(&s).location, glyphcraft_model::PerAxis::as_read(vec![600.0]), "the coordinates are kept");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A project linked to a compiled font in its own destination folder refuses an export that
/// would write over that font.
#[test]
fn an_export_that_would_replace_the_linked_font_is_refused() {
    let dir = temp("replace");
    let source = saved_font(&dir);
    let out = dir.join("out");
    let mut s = Session::new();
    run(&mut s, "file.newProject", json!({}));
    run(&mut s, "project.linkFont", json!({"font": source.to_string_lossy()}));
    run(&mut s, "project.removeInstances", json!({"instances": ["Bold"]}));
    let file_name = json!({"customParameters": [{"action": "add", "name": "fileName", "value": "Shared"}]});
    run(&mut s, "project.editInstance", json!({"instance": "Regular", "changes": file_name}));
    run(&mut s, "project.setExportDestination", json!({"folder": out.to_string_lossy()}));
    run(&mut s, "project.save", json!({"path": dir.join("first.glyphcraftproject").to_string_lossy()}));
    run(&mut s, "project.export", json!({"timestamp": 0}));
    let compiled = out.join("Shared.ttf");
    let compiled_bytes = std::fs::read(&compiled).unwrap();
    run(&mut s, "project.close", json!({}));

    run(&mut s, "file.newProject", json!({}));
    let copied = run(&mut s, "project.linkFont", json!({"font": compiled.to_string_lossy()}))["copied"].as_u64().unwrap();
    run(&mut s, "project.addInstance", json!({"styleName": "Again"}));
    run(&mut s, "project.editInstance", json!({"instance": copied, "changes": file_name}));
    run(&mut s, "project.setExportDestination", json!({"folder": out.to_string_lossy()}));
    run(&mut s, "project.save", json!({"path": dir.join("second.glyphcraftproject").to_string_lossy()}));
    let err = fails(&mut s, "project.export", json!({"timestamp": 0}));
    assert!(err.contains("replace the linked font"), "{err}");
    assert_eq!(std::fs::read(&compiled).unwrap(), compiled_bytes, "the linked font is unchanged");
    let left: Vec<_> = std::fs::read_dir(&out).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(left, [std::ffi::OsString::from("Shared.ttf")], "no staged file is left behind");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn file_open_opens_a_project_file_as_a_project_and_activates_one_already_open() {
    let dir = temp("file-open");
    let font_path = saved_font(&dir);
    let mut s = Session::new();
    run(&mut s, "file.newProject", json!({}));
    run(&mut s, "project.linkFont", json!({"font": font_path.to_string_lossy()}));
    // Any case of the extension names a project file.
    let project_path = dir.join("web.GlyphCraftProject");
    run(&mut s, "project.save", json!({"path": project_path.to_string_lossy()}));
    run(&mut s, "project.close", json!({}));

    let opened = run(&mut s, "file.open", json!({"path": project_path.to_string_lossy()}));
    assert_eq!(opened["alreadyOpen"], false);
    assert_eq!(names(&opened["project"]), ["Regular", "Bold"]);
    assert!(s.documents().is_empty(), "a project opens no font document");
    let again = run(&mut s, "file.open", json!({"path": project_path.to_string_lossy()}));
    assert_eq!(again["alreadyOpen"], true);
    assert_eq!(s.projects().len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Saves a font with the axes Weight and Width, one master at 400, 100, to `dir/Two.glyphcraft`.
fn saved_two_axis_font(dir: &Path) -> PathBuf {
    let mut s = Session::with_document();
    run(&mut s, "font.axes.add", json!({"name": "Weight", "tag": "wght"}));
    run(&mut s, "font.axes.add", json!({"name": "Width", "tag": "wdth"}));
    run(&mut s, "font.master.setAxisLocation", json!({"masters": [0], "location": [400, 100]}));
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(60.0, 0.0, 560.0, 700.0)}));
    let path = dir.join("Two.glyphcraft");
    run(&mut s, "file.saveAs", json!({"path": path.to_string_lossy()}));
    path
}

/// A new instance goes among the weights of the project as it does in a font, unless `at` says where.
#[test]
fn a_new_instance_of_a_project_goes_to_its_place_by_weight() {
    let dir = temp("order");
    let font_path = saved_two_axis_font(&dir);
    let mut s = Session::new();
    run(&mut s, "file.newProject", json!({}));
    run(&mut s, "project.linkFont", json!({"font": font_path.to_string_lossy()}));
    for (name, wght, at, index) in [("Bold", 700, None, 0), ("Light", 300, None, 0), ("Medium", 500, None, 1), ("Last", 200, Some(3), 3)] {
        let mut params = json!({"styleName": name, "axes": {"wght": wght}});
        if let Some(at) = at {
            params["at"] = json!(at);
        }
        assert_eq!(run(&mut s, "project.addInstance", params)["index"], index, "{name}");
    }
    assert_eq!(names(&active(&mut s)), ["Light", "Medium", "Bold", "Last"]);
    let _ = std::fs::remove_dir_all(&dir);
}

fn stored_instance(project: &Path) -> Value {
    let text = std::fs::read_to_string(project).unwrap();
    let file: Value = serde_json::from_str(&text).unwrap();
    file
}

/// Coordinates are stored by axis tag: a linked font whose axes were reordered since keeps every value, and a project
/// file written without tags is read by position.
#[test]
fn instance_coordinates_follow_the_axes_by_tag_when_the_font_reorders_them() {
    let dir = temp("tags");
    let font_path = saved_two_axis_font(&dir);
    let mut s = Session::new();
    run(&mut s, "file.newProject", json!({}));
    run(&mut s, "project.linkFont", json!({"font": font_path.to_string_lossy()}));
    run(&mut s, "project.addInstance", json!({"styleName": "Narrow Bold", "axes": {"wght": 700, "wdth": 80}}));
    let project_path = dir.join("p.glyphcraftproject");
    run(&mut s, "project.save", json!({"path": project_path.to_string_lossy()}));
    assert_eq!(stored_instance(&project_path)["axes"], json!(["wght", "wdth"]));
    run(&mut s, "project.close", json!({}));

    // The font on disk now lists Width first.
    run(&mut s, "file.open", json!({"path": font_path.to_string_lossy()}));
    run(&mut s, "font.axes.reorder", json!({"order": ["wdth", "wght"]}));
    run(&mut s, "file.save", json!({}));
    run(&mut s, "file.close", json!({}));

    let opened = run(&mut s, "project.open", json!({"path": project_path.to_string_lossy()}));
    assert_eq!(opened["project"]["modified"], false, "{opened}");
    let narrow = |s: &Session| s.projects()[0].data.instances.iter().find(|i| i.name == "Narrow Bold").unwrap().clone();
    assert_eq!(narrow(&s).location, glyphcraft_model::PerAxis::as_read(vec![80.0, 700.0]));
    // Editing by tag lands on the right position.
    run(&mut s, "project.editInstance", json!({"instance": "Narrow Bold", "changes": {"axes": {"wght": 650}}}));
    assert_eq!(narrow(&s).location, glyphcraft_model::PerAxis::as_read(vec![80.0, 650.0]));
    run(&mut s, "project.save", json!({}));
    assert_eq!(stored_instance(&project_path)["axes"], json!(["wdth", "wght"]));
    run(&mut s, "project.close", json!({}));

    // A file from before the tags were stored: by position.
    let mut file = stored_instance(&project_path);
    file.as_object_mut().unwrap().remove("axes");
    std::fs::write(&project_path, serde_json::to_string(&file).unwrap()).unwrap();
    run(&mut s, "project.open", json!({"path": project_path.to_string_lossy()}));
    assert_eq!(narrow(&s).location, glyphcraft_model::PerAxis::as_read(vec![80.0, 650.0]));
    run(&mut s, "project.save", json!({"path": dir.join("q.glyphcraftproject").to_string_lossy()}));
    assert_eq!(stored_instance(&dir.join("q.glyphcraftproject"))["axes"], json!(["wdth", "wght"]));
    let _ = std::fs::remove_dir_all(&dir);
}

/// One edit changes several instances, fields included.
#[test]
fn an_edit_with_instances_changes_each_of_them() {
    let dir = temp("several");
    let font_path = saved_font(&dir);
    let mut s = Session::new();
    run(&mut s, "file.newProject", json!({}));
    run(&mut s, "project.linkFont", json!({"font": font_path.to_string_lossy()}));
    let fields = json!([{"action": "set", "key": "copyright", "value": "Copyright Test"}, {"action": "setLanguage", "key": "familyNames", "language": "DEU", "value": "Probe"}]);
    run(&mut s, "project.editInstance", json!({"instances": ["Regular", "Bold"], "changes": {"fields": fields}}));
    for inst in s.projects()[0].data.instances.iter() {
        assert_eq!(inst.properties.value("copyrights"), Some("Copyright Test"), "{}", inst.name);
        assert!(inst.properties.0.iter().any(|p| p.key == "familyNames"), "{}", inst.name);
    }
    let err = fails(&mut s, "project.editInstance", json!({"instance": 0, "instances": [1], "changes": {"active": false}}));
    assert!(err.contains("not both"), "{err}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The export reports every file it wrote and its progress per instance; a cancel writes nothing.
#[test]
fn a_project_export_reports_files_and_progress_and_a_cancel_writes_nothing() {
    let dir = temp("cancel");
    let font_path = saved_font(&dir);
    let out = dir.join("out");
    let mut s = Session::new();
    run(&mut s, "file.newProject", json!({}));
    run(&mut s, "project.linkFont", json!({"font": font_path.to_string_lossy()}));
    run(&mut s, "project.setExportDestination", json!({"folder": out.to_string_lossy()}));
    run(&mut s, "project.save", json!({"path": dir.join("p.glyphcraftproject").to_string_lossy()}));

    let token = work::Token::new();
    let stop = Arc::clone(&token);
    let report: work::Report = std::rc::Rc::new(move |_, _, _: &str| {
        stop.cancel();
    });
    let result = work::with(token, Some(report), || s.execute("project.export", &json!({"timestamp": 0})));
    assert!(matches!(result, Err(EngineError::Cancelled)), "{result:?}");
    assert!(!out.exists() || std::fs::read_dir(&out).unwrap().next().is_none(), "a cancelled export writes nothing");

    let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
    let log = std::rc::Rc::clone(&seen);
    let report: work::Report = std::rc::Rc::new(move |_, _, what: &str| log.borrow_mut().push(what.to_string()));
    let done = work::with(work::Token::new(), Some(report), || s.execute("project.export", &json!({"timestamp": 0}))).unwrap();
    assert_eq!(seen.borrow().as_slice(), ["Regular", "Bold"]);
    let files = done["files"].as_array().unwrap();
    assert_eq!(files.len(), 2, "{done}");
    assert_eq!(done["written"], 2);
    for (file, name) in files.iter().zip(["Regular", "Bold"]) {
        assert_eq!(file["instance"], name);
        assert_eq!(file["container"], "plain");
        assert!(Path::new(file["path"].as_str().unwrap()).is_file());
        assert!(file["bytes"].as_u64().unwrap() > 0);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn describe_lists_why_export_is_blocked_and_the_selected_entries_fields() {
    let dir = temp("describe");
    let font_path = saved_font(&dir);
    let mut s = Session::new();
    run(&mut s, "file.newProject", json!({}));
    let codes = |d: &Value| -> Vec<String> { d["blocked"].as_array().unwrap().iter().map(|b| b["code"].as_str().unwrap().to_string()).collect() };
    let d = run(&mut s, "project.describe", json!({}));
    assert_eq!(codes(&d), ["noFont", "noDestination", "noActiveInstance", "neverSaved"]);
    assert_eq!(d["canExport"], json!(false));

    run(&mut s, "project.linkFont", json!({"font": font_path.to_string_lossy()}));
    run(&mut s, "project.setExportDestination", json!({"folder": dir.join("out").to_string_lossy()}));
    let d = run(&mut s, "project.describe", json!({"select": ["Bold"]}));
    assert_eq!(codes(&d), ["neverSaved"]);
    assert_eq!(d["fields"][0]["name"], "Bold");
    assert_eq!(d["fields"][0]["weightClass"], 700);

    run(&mut s, "project.save", json!({"path": dir.join("p.glyphcraftproject").to_string_lossy()}));
    let d = run(&mut s, "project.describe", json!({}));
    assert!(codes(&d).is_empty(), "{d}");
    assert_eq!(d["canExport"], json!(true));
    assert_eq!(d["selected"], json!([0]));

    run(&mut s, "project.removeInstances", json!({"instances": ["Bold"]}));
    assert_eq!(codes(&run(&mut s, "project.describe", json!({}))), ["unsaved"]);
    assert!(s.execute("project.describe", &json!({"select": ["Nope"]})).is_err());
}

/// `project.list` gives the open projects in the order they were opened, with the one opened last active; closing
/// one keeps the active project where it can, else the next in line becomes active.
#[test]
fn project_list_follows_opening_and_closing() {
    let dir = temp("list");
    let font_path = saved_font(&dir);
    let mut s = Session::new();
    assert_eq!(run(&mut s, "project.list", json!({})), json!({"active": null, "projects": []}));

    run(&mut s, "file.newProject", json!({}));
    run(&mut s, "file.newProject", json!({"font": font_path.to_string_lossy()}));
    run(&mut s, "file.newProject", json!({}));
    let list = run(&mut s, "project.list", json!({}));
    let projects = list["projects"].as_array().unwrap().clone();
    let titles: Vec<&str> = projects.iter().map(|p| p["title"].as_str().unwrap()).collect();
    assert_eq!(titles, ["Untitled Project", "Untitled Project 2", "Untitled Project 3"]);
    let ids: Vec<u64> = projects.iter().map(|p| p["id"].as_u64().unwrap()).collect();
    assert!(ids.windows(2).all(|w| w[0] < w[1]), "ids in opening order: {ids:?}");
    assert_eq!(list["active"].as_u64(), Some(ids[2]), "the project opened last is active");

    let linked = &projects[1];
    assert_eq!(names(linked), ["Regular", "Bold"]);
    assert_eq!(linked["fontRead"], true);
    assert!(linked["font"].as_str().unwrap().ends_with("Family.glyphcraft"), "{linked}");
    assert_eq!(linked["path"], Value::Null, "never saved");
    assert_eq!((&projects[0]["font"], &projects[0]["fontRead"]), (&Value::Null, &json!(false)));
    assert!(projects[0]["instances"].as_array().unwrap().is_empty());

    // Closing one before the active project leaves the active project active.
    run(&mut s, "project.close", json!({"project": ids[1], "discard": true}));
    let list = run(&mut s, "project.list", json!({}));
    assert_eq!(list["active"].as_u64(), Some(ids[2]));
    assert_eq!(list["projects"].as_array().unwrap().len(), 2);

    // Closing the active project, the last in line, makes the one before it active.
    run(&mut s, "project.close", json!({"project": ids[2], "discard": true}));
    let list = run(&mut s, "project.list", json!({}));
    assert_eq!(list["active"].as_u64(), Some(ids[0]));
    let left: Vec<u64> = list["projects"].as_array().unwrap().iter().map(|p| p["id"].as_u64().unwrap()).collect();
    assert_eq!(left, [ids[0]]);

    run(&mut s, "project.close", json!({"discard": true}));
    assert_eq!(run(&mut s, "project.list", json!({})), json!({"active": null, "projects": []}));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A project without a font has no family name to state in its instances.
#[test]
fn a_project_without_a_font_states_no_family_in_a_renamed_bold() {
    let mut s = Session::new();
    run(&mut s, "file.newProject", json!({}));
    run(&mut s, "project.addInstance", json!({"styleName": "Regular"}));
    run(&mut s, "project.addInstance", json!({"styleName": "Bold"}));
    run(&mut s, "project.editInstance", json!({"instance": "Bold", "changes": {"isBold": true}}));
    let edited = run(&mut s, "project.editInstance", json!({"instance": "Bold", "changes": {"styleName": "Heavy"}}));
    assert!(edited["warnings"].to_string().contains("`Heavy` no longer exports"), "{edited}");
    let heavy = &s.projects()[0].data.instances[1];
    assert_eq!((heavy.name.as_str(), heavy.link_style.as_deref()), ("Heavy", Some("Regular")));
    assert!(heavy.properties.get("styleMapFamilyNames").is_none());
}
