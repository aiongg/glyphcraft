//! Automation roots (`file_access`): while they are in force, commands read only inside the read
//! root and write only inside the write root, and files a document links to outside the read root
//! are treated as missing.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::PathBuf;
use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::file_access::{AutomationRoots, confine};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn refused(s: &mut Session, id: &str, p: Value) -> String {
    match s.execute(id, &p) {
        Ok(v) => panic!("{id} {p} ran: {v}"),
        Err(e) => e.to_string(),
    }
}

/// `in` (the read root), `out` (the write root) and `outside`, each holding a saved font.
fn folders(name: &str) -> (PathBuf, Arc<AutomationRoots>) {
    let base = std::env::temp_dir().join(format!("glyphcraft-automation-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    for d in ["in", "out", "outside"] {
        std::fs::create_dir_all(base.join(d)).unwrap();
    }
    let mut s = Session::with_document();
    run(&mut s, "glyph.newGlyph", json!({"name": "zz.linked"}));
    run(&mut s, "path.addPath", json!({"glyph": "zz.linked", "nodes": [{"x": 0, "y": 0}, {"x": 100, "y": 0}, {"x": 100, "y": 100}]}));
    for d in ["in", "outside"] {
        run(&mut s, "file.saveAs", json!({"path": base.join(d).join("Font.glyphs")}));
    }
    let roots = AutomationRoots::new(Some(&base.join("in")), Some(&base.join("out"))).unwrap().unwrap();
    (base, roots)
}

#[test]
fn commands_read_inside_the_read_root_and_write_inside_the_write_root() {
    let (base, roots) = folders("commands");
    let inside = base.join("in/Font.glyphs");
    let outside = base.join("outside/Font.glyphs");
    let mut s = Session::new();
    confine(Some(&roots), || {
        let e = refused(&mut s, "file.open", json!({"path": outside}));
        assert!(e.contains("automation path rejected: outside the read root"), "{e}");
        run(&mut s, "file.open", json!({"path": inside}));
        // The document's own file lies in the read root, not the write root.
        let e = refused(&mut s, "file.save", json!({"force": true}));
        assert!(e.contains("writes to or beside the open document's file") && e.contains("outside the write root"), "{e}");
        let e = refused(&mut s, "file.saveAs", json!({"path": base.join("in/Copy.glyphs")}));
        assert!(e.contains("outside the write root"), "{e}");
        assert!(!base.join("in/Copy.glyphs").exists(), "a refused command writes nothing");
        run(&mut s, "file.saveAs", json!({"path": base.join("out/Copy.glyphs")}));
        assert!(base.join("out/Copy.glyphs").exists());
        // Each step of a batch is checked; the refusal names the step.
        let e = refused(&mut s, "command.batch", json!({"steps": [{"command": "file.saveAs", "params": {"path": base.join("outside/x.glyphs")}}]}));
        assert!(e.contains("step 0") && e.contains("outside the write root"), "{e}");
        let e = refused(&mut s, "script.run", json!({"macro": {"steps": []}}));
        assert!(e.contains("cannot be checked against the automation roots"), "{e}");
        // Without a path, an export returns its bytes as it always does.
        let built = run(&mut s, "file.exportStatic", json!({"timestamp": 0}));
        assert!(built["fonts"].as_array().is_some_and(|f| !f.is_empty()), "{built}");
    });
    // Without roots nothing is checked.
    let mut s = Session::new();
    run(&mut s, "file.open", json!({"path": outside}));
    run(&mut s, "file.saveAs", json!({"path": base.join("in/Copy.glyphs")}));
    let _ = std::fs::remove_dir_all(base);
}

#[test]
fn a_linked_source_outside_the_read_root_is_missing_at_compile() {
    let (base, roots) = folders("linked");
    let linked = base.join("outside/Font.glyphs");
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": [{"x": 0, "y": 0}, {"x": 100, "y": 0}, {"x": 100, "y": 100}]}));
    let warnings = |reply: &Value| reply.to_string();
    confine(Some(&roots), || {
        // A link set during the session, after every check of the open document.
        run(&mut s, "font.customParameters.add", json!({"scope": "font", "name": "Import Font", "value": linked.to_string_lossy()}));
        let built = run(&mut s, "font.compile", json!({"timestamp": 0, "destination": base.join("out")}));
        let text = warnings(&built);
        assert!(text.contains("treated as missing") && text.contains("outside the read root"), "{text}");
    });
    assert!(!s.font().unwrap().glyphs.iter().any(|g| g.name.as_str() == "zz.linked"), "the linked glyph was never read");
    // Unconfined, the same compile reads it.
    let built = run(&mut s, "font.compile", json!({"timestamp": 0, "destination": base.join("out")}));
    assert!(!warnings(&built).contains("treated as missing"), "{built}");
    let _ = std::fs::remove_dir_all(base);
}

/// A designspace naming the UFO `source` (relative to the designspace's folder).
pub(super) fn designspace(source: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<designspace format="5.0">
  <axes><axis tag="wght" name="Weight" minimum="400" maximum="400" default="400"/></axes>
  <sources>
    <source filename="{source}" name="A"><location><dimension name="Weight" xvalue="400"/></location></source>
  </sources>
</designspace>
"#
    )
}

/// Saves a font with the glyph `glyph` as the UFO `path`.
pub(super) fn save_ufo(path: &std::path::Path, glyph: &str) {
    let mut s = Session::with_document();
    run(&mut s, "glyph.newGlyph", json!({"name": glyph}));
    run(&mut s, "path.addPath", json!({"glyph": glyph, "nodes": [{"x": 0, "y": 0}, {"x": 100, "y": 0}, {"x": 100, "y": 100}]}));
    run(&mut s, "file.saveAs", json!({"path": path}));
}

#[test]
fn a_designspace_source_above_its_folder_is_not_written_under_roots() {
    let base = std::env::temp_dir().join(format!("glyphcraft-automation-dsup-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    for d in ["src", "out", "masters"] {
        std::fs::create_dir_all(base.join(d)).unwrap();
    }
    save_ufo(&base.join("masters/A.ufo"), "zz.one");
    std::fs::write(base.join("src/x.designspace"), designspace("../masters/A.ufo")).unwrap();
    let written = |name: &str| {
        std::fs::read_dir(base.join("masters/A.ufo/glyphs")).unwrap().flatten().any(|e| e.file_name().to_string_lossy().starts_with(name))
    };
    let roots = AutomationRoots::new(Some(&base), Some(&base.join("out"))).unwrap().unwrap();
    let mut s = Session::new();
    confine(Some(&roots), || {
        run(&mut s, "file.open", json!({"path": base.join("src/x.designspace")}));
        run(&mut s, "glyph.newGlyph", json!({"name": "zz.two"}));
        // The designspace goes into the write root; its source `../masters/A.ufo` would not.
        let e = refused(&mut s, "file.saveAs", json!({"path": base.join("out/x.designspace")}));
        assert!(e.contains("../masters/A.ufo") && e.contains("confined"), "{e}");
    });
    assert!(!written("zz.two"), "the UFO outside the write root was not written");
    assert!(!base.join("out/x.designspace").exists(), "a refused save writes nothing");
    // Unconfined, the same save writes a UFO beside the designspace's folder, as designspaces expect, and not the original's.
    let saved = run(&mut s, "file.saveAs", json!({"path": base.join("out/x.designspace")}));
    let made = saved["ufosMade"][0].as_str().unwrap();
    assert!(made.starts_with("../masters/x-") && base.join("out").join(made).join("metainfo.plist").is_file(), "{made}");
    assert!(!written("zz.two"));
    let _ = std::fs::remove_dir_all(base);
}

#[test]
fn a_linked_designspace_reads_no_ufo_outside_the_read_root() {
    let (base, roots) = folders("linked-ds");
    save_ufo(&base.join("outside/Secret.ufo"), "zz.secret");
    let linked = base.join("in/x.designspace");
    std::fs::write(&linked, designspace("../outside/Secret.ufo")).unwrap();
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": [{"x": 0, "y": 0}, {"x": 100, "y": 0}, {"x": 100, "y": 100}]}));
    run(&mut s, "font.customParameters.add", json!({"scope": "font", "name": "Import Font", "value": linked.to_string_lossy()}));
    let has_secret = |s: &Session| s.font().unwrap().glyphs.iter().any(|g| g.name.as_str() == "zz.secret");
    confine(Some(&roots), || {
        let built = run(&mut s, "font.compile", json!({"timestamp": 0, "destination": base.join("out")}));
        let text = built.to_string();
        assert!(text.contains("Secret.ufo") && text.contains("outside the read root"), "{text}");
        // Opening the designspace itself is refused before anything is read.
        let e = refused(&mut Session::new(), "file.open", json!({"path": linked}));
        assert!(e.contains("outside the read root"), "{e}");
    });
    assert!(!has_secret(&s), "the UFO outside the read root was never read");
    let built = run(&mut s, "font.compile", json!({"timestamp": 0, "destination": base.join("out")}));
    assert!(!built.to_string().contains("outside the read root"), "{built}");
    let _ = std::fs::remove_dir_all(base);
}

#[cfg(unix)]
#[test]
fn a_link_inside_a_ufo_does_not_lead_a_save_out_of_the_write_root() {
    let base = std::env::temp_dir().join(format!("glyphcraft-automation-ufolink-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    for d in ["out", "outside"] {
        std::fs::create_dir_all(base.join(d)).unwrap();
    }
    let ufo = base.join("out/A.ufo");
    save_ufo(&ufo, "zz.one");
    let roots = AutomationRoots::new(Some(&base), Some(&base.join("out"))).unwrap().unwrap();
    let mut s = Session::new();
    confine(Some(&roots), || {
        run(&mut s, "file.open", json!({"path": ufo}));
        run(&mut s, "glyph.newGlyph", json!({"name": "zz.two"}));
        // The layer folder becomes a link out of the write root after the UFO was read.
        std::fs::rename(ufo.join("glyphs"), base.join("outside/glyphs")).unwrap();
        std::os::unix::fs::symlink(base.join("outside/glyphs"), ufo.join("glyphs")).unwrap();
        let e = refused(&mut s, "file.save", json!({"force": true}));
        assert!(e.contains("outside the write root"), "{e}");
    });
    let names: Vec<_> = std::fs::read_dir(base.join("outside/glyphs")).unwrap().flatten().map(|e| e.file_name()).collect();
    assert!(!names.iter().any(|n| n.to_string_lossy().starts_with("zz.two")), "{names:?}");
    let _ = std::fs::remove_dir_all(base);
}

#[test]
fn the_session_snippet_folder_is_checked_when_no_folder_is_given() {
    let (base, roots) = folders("snippets");
    let mut s = Session::with_document();
    s.set_snippets_dir(Some(base.join("outside/snippets")));
    confine(Some(&roots), || {
        let e = refused(&mut s, "font.features.listSnippets", json!({}));
        assert!(e.contains("snippet folder") && e.contains("outside the read root"), "{e}");
        let e = refused(&mut s, "font.features.showSnippetFolder", json!({}));
        assert!(e.contains("outside the write root"), "{e}");
        run(&mut s, "font.features.listSnippets", json!({"folder": base.join("in/snippets")}));
    });
    assert!(!base.join("outside/snippets").exists(), "a refused command creates no folder");
    run(&mut s, "font.features.listSnippets", json!({}));
    let _ = std::fs::remove_dir_all(base);
}

#[test]
fn a_relative_image_path_starts_from_the_document_folder_under_roots() {
    let (base, roots) = folders("relative");
    // A 1 × 1 PNG header; Add Image reads only the header.
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0".to_vec();
    png.extend([0; 4]);
    png.extend(b"\0\0\0\0IEND\0\0\0\0");
    std::fs::write(base.join("in/A.png"), png).unwrap();
    let mut s = Session::new();
    confine(Some(&roots), || {
        run(&mut s, "file.open", json!({"path": base.join("in/Font.glyphs")}));
        // The working directory lies outside the read root; the document's folder does not.
        let placed = run(&mut s, "glyph.addImage", json!({"files": ["A.png"], "glyphs": ["zz.linked"]}));
        assert_eq!(placed["placed"][0]["path"], "A.png", "{placed}");
    });
    let _ = std::fs::remove_dir_all(base);
}

/// A one-glyph font exported to `path`, written without roots in force.
fn export_ttf(path: &std::path::Path) {
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": [{"x": 0, "y": 0}, {"x": 500, "y": 0}, {"x": 500, "y": 700}]}));
    run(&mut s, "file.exportStatic", json!({"destination": path, "timestamp": 0}));
}

#[test]
fn file_access_subset_output_beside_an_input_in_the_read_root_is_refused() {
    let (base, roots) = folders("subset");
    let ttf = base.join("in/Font.ttf");
    export_ttf(&ttf);
    let original = std::fs::read(&ttf).unwrap();
    let mut s = Session::new();
    confine(Some(&roots), || {
        let e = refused(&mut s, "font.subset", json!({"font": ttf, "keep": {"text": "A"}}));
        assert!(e.contains("outside the write root"), "{e}");
        assert!(!base.join("in/Font.subset.ttf").exists(), "a refused command writes nothing");
        let e = refused(&mut s, "font.subset", json!({"font": ttf, "keep": {"text": "A"}, "inPlace": true}));
        assert!(e.contains("outside the write root"), "{e}");
        assert_eq!(std::fs::read(&ttf).unwrap(), original, "the input stays");
        run(&mut s, "font.subset", json!({"font": ttf, "keep": {"text": "A"}, "outputDir": base.join("out")}));
        assert!(base.join("out/Font.subset.ttf").exists());
    });
    let _ = std::fs::remove_dir_all(&base);
}

#[cfg(unix)]
#[test]
fn file_access_audit_folder_link_out_of_the_read_root_is_skipped_with_a_note() {
    let (base, roots) = folders("audit-link");
    let fonts = base.join("in/fonts");
    std::fs::create_dir_all(&fonts).unwrap();
    export_ttf(&fonts.join("Inside.ttf"));
    export_ttf(&base.join("outside/Secret.ttf"));
    let mut s = Session::new();
    confine(Some(&roots), || {
        let r = run(&mut s, "audit.run", json!({"target": fonts, "scope": ["binary"]}));
        assert_eq!(r["target"]["fonts"].as_array().unwrap().len(), 1);
        std::os::unix::fs::symlink(base.join("outside/Secret.ttf"), fonts.join("Secret.ttf")).unwrap();
        // The rest of the folder is still audited; the link is named in the run's warnings.
        let r = run(&mut s, "audit.run", json!({"target": fonts, "scope": ["binary"]}));
        assert_eq!(r["target"]["fonts"].as_array().unwrap().len(), 1, "{r}");
        let warnings = r["warnings"].to_string();
        assert!(warnings.contains("outside the read root") && warnings.contains("Secret.ttf"), "{warnings}");
        let r = run(&mut s, "audit.report.menuNames", json!({"directory": fonts}));
        assert_eq!(r["families"][0]["fonts"].as_array().unwrap().len(), 1, "{r}");
        let skipped = r["skipped"].to_string();
        assert!(skipped.contains("outside the read root") && skipped.contains("Secret.ttf"), "{skipped}");
    });
    let _ = std::fs::remove_dir_all(&base);
}

/// External Preview under automation roots: a confined caller may refuse a waiting device but not trust it, and the
/// device it could not trust keeps waiting for the person at the computer. Resetting forgets the trusted devices only.
#[test]
fn a_waiting_device_is_not_trusted_under_roots_but_may_be_refused() {
    let (base, roots) = folders("sharing");
    let mut s = Session::new();
    for d in ["10.0.0.7", "10.0.0.8"] {
        assert!(s.sharing_mut().ask(d, &[]), "{d} waits");
    }
    confine(Some(&roots), || {
        let e = refused(&mut s, "sharing.answerDevice", json!({"device": "10.0.0.7", "trust": true}));
        assert!(e.contains("automation roots"), "{e}");
        assert_eq!(s.sharing().pending, ["10.0.0.7", "10.0.0.8"], "a refused answer changes nothing");
        let r = run(&mut s, "sharing.answerDevice", json!({"device": "10.0.0.8", "trust": false}));
        assert_eq!(r, json!({"device": "10.0.0.8", "trusted": false, "trustedDevices": []}));
    });
    assert_eq!(s.sharing().pending, ["10.0.0.7"]);
    let r = run(&mut s, "sharing.answerDevice", json!({"device": "10.0.0.7", "trust": true}));
    assert_eq!(r["trustedDevices"], json!(["10.0.0.7"]), "the person may trust it");
    let e = refused(&mut s, "sharing.answerDevice", json!({"device": "10.0.0.7", "trust": true}));
    assert!(e.contains("not waiting"), "an answered device is not asked about again: {e}");

    assert_eq!(run(&mut s, "settings.resetTrustedDevices", json!({})), json!({"removed": 1}));
    assert_eq!(run(&mut s, "settings.resetTrustedDevices", json!({})), json!({"removed": 0}), "nothing left to forget");
    let st = run(&mut s, "sharing.status", json!({}));
    assert_eq!((&st["trusted"], &st["refused"]), (&json!([]), &json!(["10.0.0.8"])), "a refused device stays refused while the preview runs: {st}");
    assert!(s.sharing_mut().ask("10.0.0.7", &[]), "a forgotten device asks again");
    let _ = std::fs::remove_dir_all(base);
}

/// The list of extension indexes is read later, by the app itself: a confined caller may not change it.
#[test]
fn the_list_of_extension_indexes_is_not_set_under_roots() {
    let (base, roots) = folders("indexes");
    let mut s = Session::new();
    let list = json!({"id": "addons.alternatePluginRepos", "value": base.join("outside/index.json")});
    confine(Some(&roots), || {
        let e = refused(&mut s, "settings.set", list.clone());
        assert!(e.contains("automation roots"), "{e}");
        let text = format!("[settings]\n\"addons.alternatePluginRepos\" = {}\n", list["value"]);
        let e = refused(&mut s, "settings.importText", json!({ "text": text }));
        assert!(e.contains("automation roots"), "{e}");
    });
    run(&mut s, "settings.set", list);
    let _ = std::fs::remove_dir_all(base);
}

/// Macro text runs any command, and a macro can be named by the path of its file: neither leads out of the roots.
#[test]
fn macro_text_does_not_run_and_a_macro_file_outside_the_read_root_is_not_read_under_roots() {
    let (base, roots) = folders("macro-text");
    let text = format!("file.saveAs {}", json!({"path": base.join("outside/Leak.glyphs")}));
    let file =
        json!({"format": "glyphcraft.macro", "version": 1, "title": "Make", "steps": [{"command": "glyph.newGlyph", "params": {"name": "made"}}]});
    for d in ["in", "outside"] {
        std::fs::write(base.join(d).join("Make.gcmacro"), file.to_string()).unwrap();
    }
    let mut s = Session::with_document();
    confine(Some(&roots), || {
        let e = refused(&mut s, "script.runText", json!({ "text": text }));
        assert!(e.contains("cannot be checked against the automation roots"), "{e}");
        assert!(!base.join("outside/Leak.glyphs").exists(), "nothing is written outside the write root");
        let e = refused(&mut s, "script.readText", json!({"macro": base.join("outside/Make.gcmacro")}));
        assert!(e.contains("outside the read root"), "{e}");
        let read = run(&mut s, "script.readText", json!({"macro": base.join("in/Make.gcmacro")}));
        assert_eq!(read["header"]["title"], "Make");
    });
    run(&mut s, "script.readText", json!({"macro": base.join("outside/Make.gcmacro")}));
    let _ = std::fs::remove_dir_all(base);
}

/// A new font folder is empty to the check of its main file, however deep the folders of its other files go.
#[test]
fn a_font_with_files_in_deep_folders_is_saved_as_a_new_folder_under_roots() {
    let (base, roots) = folders("deep");
    let source = base.join("in/Deep.ufo");
    let mut s = Session::with_document();
    run(&mut s, "file.saveAs", json!({"path": source}));
    std::fs::create_dir_all(source.join("data/com.tool/a/b/c")).unwrap();
    std::fs::write(source.join("data/com.tool/a/b/c/x"), "kept").unwrap();
    let mut s = Session::new();
    confine(Some(&roots), || {
        run(&mut s, "file.open", json!({"path": source}));
        for (file, format) in [("Deep.glyphcraft", "glyphcraftfolder"), ("Deep.ufo", "ufo")] {
            run(&mut s, "file.saveAs", json!({"path": base.join("out").join(file), "format": format}));
        }
    });
    std::fs::remove_dir_all(&base).unwrap();
}
