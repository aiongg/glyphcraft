//! `glyphcraft-cli control`: the services beside the session (settings folder, recovery copies, extension folders).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use serde_json::{Value, json};

/// A running server, killed when dropped.
struct Server {
    child: Child,
    client: BufReader<TcpStream>,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Server {
    /// Starts it on a free port, which its first note names.
    fn start(settings: &Path, more: &[&str]) -> Server {
        let mut child = Command::new(env!("CARGO_BIN_EXE_glyphcraft-cli"))
            .args(["control", "--listen", "127.0.0.1:0", "--settings-dir", settings.to_str().unwrap()])
            .args(more)
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut notes = BufReader::new(child.stderr.take().unwrap());
        let address = loop {
            let mut line = String::new();
            assert_ne!(notes.read_line(&mut line).unwrap(), 0, "the server ended");
            if let Some((_, address)) = line.trim_end().split_once("control channel at ") {
                break address.to_string();
            }
        };
        // Its later notes are read, so the pipe never fills.
        std::thread::spawn(move || notes.lines().count());
        let stream = TcpStream::connect(address).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(60))).unwrap();
        Server { child, client: BufReader::new(stream) }
    }

    fn run(&mut self, command: &str, params: Value) -> Value {
        let request = json!({"id": 1, "method": "engine.execute", "params": {"command": command, "params": params}});
        writeln!(self.client.get_mut(), "{request}").unwrap();
        let mut line = String::new();
        self.client.read_line(&mut line).unwrap();
        let reply: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(reply["ok"], true, "{command}: {reply}");
        reply["result"].clone()
    }
}

fn folder(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-cli-control-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("Macros")).unwrap();
    dir
}

/// A setting is on disk once its reply is there, so a killed server loses none; the next one starts with it and lists
/// the folder's macros.
#[test]
fn settings_and_macros_of_the_folder_apply_and_changes_are_kept() {
    let dir = folder("settings");
    std::fs::write(
        dir.join("Macros/One.fcmacro"),
        r#"{"format": "glyphcraft.macro", "version": 1, "title": "One",
        "steps": [{"command": "glyph.newGlyph", "params": {"name": "A.macro"}}]}"#,
    )
    .unwrap();
    let mut server = Server::start(&dir, &[]);
    server.run("settings.set", json!({"id": "start.showAtLaunch", "value": false}));
    drop(server);
    let mut server = Server::start(&dir, &[]);
    assert_eq!(server.run("settings.get", json!({"id": "start.showAtLaunch"}))["value"], false);
    server.run("script.run", json!({"macro": "One.fcmacro"}));
    drop(server);
    let _ = std::fs::remove_dir_all(&dir);
}

/// External Preview runs while its setting is on, and never with automation roots, whatever the settings say.
#[test]
fn external_preview_follows_its_setting_but_not_with_roots() {
    let dir = folder("preview");
    let mut server = Server::start(&dir, &[]);
    assert!(server.run("sharing.status", json!({}))["address"].is_null());
    server.run("settings.set", json!({"id": "sharing.enableExternalPreview", "value": true}));
    let status = server.run("sharing.status", json!({}));
    // A computer without a network has no address to give and says so.
    assert!(status["address"].is_string() || status["problem"].is_string(), "{status}");
    drop(server);
    let root = dir.to_str().unwrap().to_string();
    let mut server = Server::start(&dir, &["--automation-read-root", &root]);
    let status = server.run("sharing.status", json!({}));
    assert_eq!((&status["enabled"], &status["address"], &status["problem"]), (&json!(true), &Value::Null, &Value::Null));
    drop(server);
    let _ = std::fs::remove_dir_all(&dir);
}
