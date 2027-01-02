//! What an agent must not reach: a file outside its folder, the window's input, and the window itself without the token.
#![allow(clippy::unwrap_used)]

use std::net::{Ipv4Addr, SocketAddr};

use craft_automation::client::ControlClient;

use super::*;

fn folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("glyphcraft-agents-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

fn ask(app: &mut App, roots: &Arc<AutomationRoots>, method: &str, params: Value) -> Result<Value, String> {
    Ask { roots: Arc::clone(roots), work: None, typing: false, fields: Fields::default() }.run(app, method, &params, &mut None)
}

fn execute(app: &mut App, roots: &Arc<AutomationRoots>, command: &str, params: Value) -> Result<Value, String> {
    ask(app, roots, "engine.execute", json!({"command": command, "params": params}))
}

#[test]
fn an_agent_reads_and_writes_only_in_its_folder() {
    let (inside, outside) = (folder("inside"), folder("outside"));
    let roots = AutomationRoots::for_agents(Some(&inside), Some(&inside), None).unwrap();
    let mut app = App::for_test();
    execute(&mut app, &roots, "file.new", json!({})).unwrap();
    let away = outside.join("away.glyphcraft");
    execute(&mut app, &roots, "file.saveAs", json!({"path": away})).unwrap_err();
    assert!(!away.exists());
    execute(&mut app, &roots, "file.saveAs", json!({"path": inside.join("here.glyphcraft")})).unwrap();
    std::fs::copy(inside.join("here.glyphcraft"), &away).unwrap();
    execute(&mut app, &roots, "file.open", json!({"path": away})).unwrap_err();
    shot(&mut app, &roots, &json!({"path": outside.join("shot.png")})).unwrap_err();
    std::fs::remove_dir_all(inside).unwrap();
    std::fs::remove_dir_all(outside).unwrap();
}

#[test]
fn an_agent_has_no_input_in_the_window() {
    let inside = folder("input");
    let roots = AutomationRoots::for_agents(Some(&inside), Some(&inside), None).unwrap();
    let mut app = App::for_test();
    for method in ["ui.click", "ui.drag", "ui.key", "ui.type", "ui.text", "ui.elements", "app.run", "app.row", "app.answer"] {
        assert!(ask(&mut app, &roots, method, json!({})).unwrap_err().contains(NO_INPUT), "{method}");
    }
    std::fs::remove_dir_all(inside).unwrap();
}

#[test]
fn no_one_gets_in_without_the_token() {
    let dir = folder("token");
    let mut saved = Saved { consent: true, ..Saved::default() };
    saved.settings.read_root = dir.join("fonts").to_string_lossy().into_owned();
    saved.settings.write_root = saved.settings.read_root.clone();
    saved.write(&dir).unwrap();
    let ctx = Context::default();
    let mut agents = Agents::new(Some(dir.clone()), &ctx);
    let began = Instant::now();
    while agents.link.status().port.is_none() && began.elapsed() < Duration::from_secs(30) {
        agents.follow(&ctx);
        std::thread::sleep(Duration::from_millis(10));
    }
    let port = agents.link.status().port.expect("the window never listened");
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    assert!(ControlClient::connect_challenged(addr, &"0".repeat(64)).is_err());
    drop(agents);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn an_agent_does_not_change_settings() {
    let inside = folder("settings");
    let roots = AutomationRoots::for_agents(Some(&inside), Some(&inside), None).unwrap();
    let mut app = App::for_test();
    let before = app.session.settings().stored().clone();
    let steps = json!({"steps": [{"command": "settings.set", "params": {"id": "user.sendCrashReports", "value": true}}]});
    execute(&mut app, &roots, "settings.set", json!({"id": "user.sendCrashReports", "value": true})).unwrap_err();
    execute(&mut app, &roots, "command.batch", steps).unwrap_err();
    assert_eq!(*app.session.settings().stored(), before);
    std::fs::remove_dir_all(inside).unwrap();
}

#[test]
fn an_agent_gives_up_no_work_without_discard() {
    let inside = folder("work");
    let roots = AutomationRoots::for_agents(Some(&inside), Some(&inside), None).unwrap();
    let mut app = App::for_test();
    execute(&mut app, &roots, "file.new", json!({})).unwrap();
    execute(&mut app, &roots, "file.saveAs", json!({"path": inside.join("a.glyphcraft")})).unwrap();
    execute(&mut app, &roots, "glyph.newGlyph", json!({"name": "work.one"})).unwrap();
    execute(&mut app, &roots, "file.revertToSaved", json!({})).unwrap_err();
    execute(&mut app, &roots, "edit.clearHistory", json!({})).unwrap_err();
    execute(&mut app, &roots, "edit.undo", json!({})).unwrap();
    execute(&mut app, &roots, "file.close", json!({})).unwrap_err();
    execute(&mut app, &roots, "glyph.newGlyph", json!({"name": "work.two"})).unwrap_err();
    execute(&mut app, &roots, "edit.redo", json!({})).unwrap();
    // A batch is no way around it: its steps to redo go when it ends.
    execute(&mut app, &roots, "edit.undo", json!({})).unwrap();
    let steps = json!({"steps": [{"command": "glyph.newGlyph", "params": {"name": "work.three"}}]});
    execute(&mut app, &roots, "command.batch", steps).unwrap_err();
    execute(&mut app, &roots, "edit.redo", json!({})).unwrap();
    std::fs::remove_dir_all(inside).unwrap();
}

#[test]
fn every_project_command_says_what_it_does_with_unsaved_work() {
    let listed: Vec<&str> = engine::agent_rules::PROJECT_REPLACES.iter().chain(engine::agent_rules::PROJECT_KEEPS).copied().collect();
    for spec in engine::command_specs().iter().filter(|spec| spec.id.starts_with("project.")) {
        assert!(listed.contains(&spec.id), "{}: add it to a table of agent_rules.rs", spec.id);
    }
}

#[test]
fn an_agent_adds_no_link_and_writes_no_include() {
    let inside = folder("kept-inside");
    let roots = AutomationRoots::for_agents(Some(&inside), Some(&inside), None).unwrap();
    let mut app = App::for_test();
    execute(&mut app, &roots, "file.new", json!({})).unwrap();
    execute(&mut app, &roots, "file.saveAs", json!({"path": inside.join("a.glyphcraft")})).unwrap();
    std::fs::write(inside.join("near.fea"), "# near\n").unwrap();
    execute(&mut app, &roots, "font.features.addPrefix", json!({"name": "near", "code": "include(near.fea);"})).unwrap_err();
    // Notes, names and what is switched off can become code.
    let text = "# include(near.fea)";
    execute(&mut app, &roots, "font.features.addPrefix", json!({"name": "near", "code": text})).unwrap_err();
    execute(&mut app, &roots, "font.features.addFeature", json!({"tag": "ss01", "code": "sub a by b;"})).unwrap();
    let why = execute(&mut app, &roots, "font.features.setNotes", json!({"kind": "feature", "name": "ss01", "notes": text})).unwrap_err();
    assert!(format!("{why:?}").contains("include(near.fea) in the feature ss01"), "{why:?}");
    execute(&mut app, &roots, "font.features.setLabel", json!({"tag": "ss01", "name": text})).unwrap_err();
    let named = json!({"scope": "font", "name": "Add Prefix", "value": "a include(near.fea);sub a by b;"});
    execute(&mut app, &roots, "font.customParameters.add", named).unwrap_err();
    Scope::request(Some(Arc::clone(&roots))).run(|| {
        file_access::write(&inside.join("near.fea"), b"include(more.fea);").unwrap_err();
        file_access::write(&inside.join("near.fea"), b"# include(more.fea);").unwrap_err();
    });
    std::fs::remove_dir_all(inside).unwrap();
}

#[test]
fn a_batch_writes_no_link_to_disk() {
    let (inside, outside) = (folder("batch-inside"), folder("batch-outside"));
    let roots = AutomationRoots::for_agents(Some(&inside), Some(&inside), None).unwrap();
    let mut app = App::for_test();
    let file = inside.join("a.glyphcraft");
    execute(&mut app, &roots, "file.new", json!({})).unwrap();
    execute(&mut app, &roots, "file.saveAs", json!({"path": file})).unwrap();
    let param = json!({"scope": "font", "name": "Import Font", "value": outside.join("secret.glyphs")});
    let steps = json!({"steps": [
        {"command": "font.customParameters.add", "params": param},
        {"command": "file.save"},
        {"command": "font.customParameters.remove", "params": {"scope": "font", "name": "Import Font"}},
    ]});
    execute(&mut app, &roots, "command.batch", steps).unwrap_err();
    assert!(!std::fs::read_to_string(&file).unwrap().contains("secret"));
    // The refusal ends with its request.
    execute(&mut app, &roots, "file.save", json!({})).unwrap();
    std::fs::remove_dir_all(inside).unwrap();
    std::fs::remove_dir_all(outside).unwrap();
}

#[test]
fn a_parameter_links_no_file_outside() {
    let inside = folder("parameter");
    let roots = AutomationRoots::for_agents(Some(&inside), Some(&inside), None).unwrap();
    let mut app = App::for_test();
    execute(&mut app, &roots, "file.new", json!({})).unwrap();
    execute(&mut app, &roots, "file.saveAs", json!({"path": inside.join("a.glyphcraft")})).unwrap();
    let code = json!({"scope": "font", "name": "Add Prefix", "value": "x; include(../secret.fea);"});
    execute(&mut app, &roots, "font.customParameters.add", code).unwrap_err();
    let off = json!({"scope": "font", "name": "Import Font", "value": "../secret.glyphs", "enabled": false, "addMissing": true});
    execute(&mut app, &roots, "font.customParameters.set", off).unwrap_err();
    std::fs::remove_dir_all(inside).unwrap();
}

#[test]
fn an_agent_brings_no_link_that_leaves_its_folder() {
    let (inside, outside) = (folder("link-inside"), folder("link-outside"));
    let roots = AutomationRoots::for_agents(Some(&inside), Some(&inside), None).unwrap();
    let mut app = App::for_test();
    execute(&mut app, &roots, "file.new", json!({})).unwrap();
    std::fs::write(outside.join("secret.fea"), "# secret\n").unwrap();
    let code = format!("include({});", outside.join("secret.fea").display());
    execute(&mut app, &roots, "font.features.addPrefix", json!({"name": "trap", "code": code})).unwrap_err();
    std::fs::remove_dir_all(inside).unwrap();
    std::fs::remove_dir_all(outside).unwrap();
}
