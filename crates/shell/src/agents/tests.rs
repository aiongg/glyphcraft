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
    Ask { roots: Arc::clone(roots), work: None, typing: false }.run(app, method, &params, &mut None)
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
