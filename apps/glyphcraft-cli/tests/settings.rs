//! The settings folder of `run`: settings written headless are read back, the user's glyph data names the glyphs of a
//! file opened headless, and an empty folder name or a dry run writes nothing.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use std::path::{Path, PathBuf};
use std::process::Command;

/// Runs the CLI with `HOME` in `home` and no other settings folder named; exit code, stdout, stderr.
fn cli(home: &Path, args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_glyphcraft-cli"))
        .args(args)
        .env("HOME", home)
        .env_remove("XDG_CONFIG_HOME")
        .env_remove("APPDATA")
        .env_remove("GLYPHCRAFT_SETTINGS_DIR")
        .output()
        .unwrap();
    (out.status.code().unwrap_or(-1), String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned())
}

fn temp(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-cli-settings-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The names in `dir`.
fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

/// The app's settings folder with `HOME` in `home`; none on Windows, where `APPDATA` is removed.
fn app_folder(home: &Path) -> Option<PathBuf> {
    if cfg!(target_os = "macos") {
        Some(home.join("Library/Application Support/GlyphCraft"))
    } else if cfg!(windows) {
        None
    } else {
        Some(home.join(".config/glyphcraft"))
    }
}

/// A UFO with one glyph, `uniE123` at U+E123.
fn ufo(dir: &Path) -> PathBuf {
    let ufo = dir.join("a.ufo");
    let plist = |body: &str| {
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\"><dict>{body}</dict></plist>\n"
        )
    };
    std::fs::create_dir_all(ufo.join("glyphs")).unwrap();
    std::fs::write(ufo.join("metainfo.plist"), plist("<key>creator</key><string>test</string><key>formatVersion</key><integer>2</integer>")).unwrap();
    std::fs::write(ufo.join("fontinfo.plist"), plist("<key>familyName</key><string>T</string><key>unitsPerEm</key><integer>1000</integer>")).unwrap();
    std::fs::write(ufo.join("glyphs/contents.plist"), plist("<key>uniE123</key><string>uniE123.glif</string>")).unwrap();
    std::fs::write(
        ufo.join("glyphs/uniE123.glif"),
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<glyph name=\"uniE123\" format=\"1\"><advance width=\"500\"/><unicode hex=\"E123\"/></glyph>\n",
    )
    .unwrap();
    ufo
}

#[test]
fn settings_written_headless_are_read_back_and_custom_glyph_data_names_an_opened_file() {
    let home = temp("home");
    let dir = temp("folder");
    std::fs::create_dir_all(dir.join("Info")).unwrap();
    std::fs::write(dir.join("Info/GlyphData.xml"), br#"<glyphData><glyph unicode="E123" name="myGlyph" category="Letter"/></glyphData>"#).unwrap();
    let folder = dir.to_str().unwrap();
    let source = ufo(&home);
    let open = format!(r#"{{"path": "{}"}}"#, source.display());

    let (code, _, err) =
        cli(&home, &["run", "--settings-dir", folder, "--cmd", "settings.set", "--params", r#"{"id": "editing.leverRatio", "value": 7}"#]);
    assert_eq!(code, 0, "{err}");
    let config = std::fs::read_to_string(dir.join("config.toml")).unwrap();
    assert!(config.contains("\"editing.leverRatio\" = 7"), "{config}");
    let (code, out, err) = cli(&home, &["run", "--settings-dir", folder, "--cmd", "settings.get", "--params", r#"{"id": "editing.leverRatio"}"#]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains(r#""value":7"#), "{out}");

    let (code, out, err) = cli(&home, &["run", "--settings-dir", folder, "--cmd", "file.open", "--params", &open, "--cmd", "glyph.getInfo"]);
    assert_eq!(code, 0, "{err}");
    // The glyph keeps the name its UFO gives it; what the folder says of its character counts.
    assert!(out.contains(r#""renamed":0"#) && out.contains(r#""category":{"source":"custom","value":"Letter"}"#), "{out}");

    // The user setting that keeps imported names, read from the same folder.
    let keep = r#"{"id": "user.keepGlyphNamesFromImportedFiles", "value": true}"#;
    assert_eq!(cli(&home, &["run", "--settings-dir", folder, "--cmd", "settings.set", "--params", keep]).0, 0);
    let (code, out, err) = cli(&home, &["run", "--settings-dir", folder, "--cmd", "file.open", "--params", &open]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains(r#""renamed":0"#), "{out}");
    assert_eq!(names(&home), ["a.ufo"], "the app's own folder is not touched");
}

#[test]
fn an_empty_settings_folder_name_or_a_dry_run_writes_nothing() {
    let home = temp("empty-home");
    let set = r#"{"id": "editing.powerNudge", "value": true}"#;
    let (code, _, err) = cli(&home, &["run", "--settings-dir", "", "--cmd", "settings.set", "--params", set]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(names(&home), Vec::<String>::new());

    let out = Command::new(env!("CARGO_BIN_EXE_glyphcraft-cli"))
        .args(["run", "--cmd", "settings.set", "--params", set])
        .env("HOME", &home)
        .env_remove("XDG_CONFIG_HOME")
        .env("GLYPHCRAFT_SETTINGS_DIR", "")
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(names(&home), Vec::<String>::new());

    let (code, _, err) = cli(&home, &["--dry-run", "run", "--cmd", "settings.set", "--params", set]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(names(&home), Vec::<String>::new(), "a dry run writes no settings");

    // Without a name, the app's folder.
    assert_eq!(cli(&home, &["run", "--cmd", "settings.set", "--params", set]).0, 0);
    if let Some(folder) = app_folder(&home) {
        let config = std::fs::read_to_string(folder.join("config.toml")).unwrap();
        assert!(config.contains("\"editing.powerNudge\" = true"), "{config}");
    }
}
