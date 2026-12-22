//! `glyphcraft-cli features`, run as a user runs it: the reference tools' forms of compile and
//! decompile.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::PathBuf;
use std::process::Command;

use glyphcraft_engine::Session;
use serde_json::{Value, json};

fn cli(args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_glyphcraft-cli")).args(args).output().unwrap();
    (out.status.code().unwrap_or(-1), String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned())
}

/// A folder holding `Font.ttf`, the new document's font (glyphs `a` and `b`).
fn font() -> (PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("glyphcraft-cli-features-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut s = Session::with_document();
    let ttf = dir.join("Font.ttf");
    s.execute("file.exportStatic", &json!({ "destination": ttf, "timestamp": 0 })).unwrap();
    (dir, ttf)
}

#[test]
fn features_compile_and_decompile_take_the_reference_tools_forms() {
    let (dir, ttf) = font();
    let ttf_s = ttf.to_str().unwrap();
    let p = |name: &str| dir.join(name).to_str().unwrap().to_owned();

    // Feature code compiled into a font: FEATURES --font FONT.
    std::fs::write(dir.join("smcp.fea"), "feature smcp {\n  sub a by b;\n} smcp;\n").unwrap();
    let (code, _, stderr) = cli(&["features", "compile", &p("smcp.fea"), "--font", ttf_s, "-o", &p("Out.ttf")]);
    assert_eq!(code, 0, "{stderr}");
    let (code, stdout, stderr) = cli(&["features", "list", &p("Out.ttf")]);
    assert_eq!(code, 0, "{stderr}");
    assert!(stdout.contains("GSUB smcp"), "{stdout}");

    // FontDame text compiled to TTX: FILE --syntax mti --to ttx.
    std::fs::write(
        dir.join("gsub.txt"),
        "FontDame GSUB table\nscript table begin\nlatn\tdefault\t\t0\nscript table end\n\
         feature table begin\n0\tsmcp\tl\nfeature table end\nlookup\tl\tsingle\na\tb\nlookup end\n",
    )
    .unwrap();
    let (code, _, stderr) = cli(&["features", "compile", &p("gsub.txt"), "--syntax", "mti", "--to", "ttx", "--font", ttf_s, "-o", &p("gsub.ttx")]);
    assert_eq!(code, 0, "{stderr}");
    let ttx = std::fs::read_to_string(dir.join("gsub.ttx")).unwrap();
    assert!(ttx.contains("<GSUB>"), "{ttx}");
    assert!(ttx.contains("<Substitution in=\"a\" out=\"b\"/>"), "{ttx}");

    // Decompiled with the development names a GOADB maps back: --names source --goadb FILE.
    std::fs::write(dir.join("GlyphOrderAndAliasDB"), "a src.a\nb src.b\n").unwrap();
    let (code, stdout, stderr) = cli(&["features", "decompile", &p("Out.ttf"), "--names", "source", "--goadb", &p("GlyphOrderAndAliasDB")]);
    assert_eq!(code, 0, "{stderr}");
    assert!(stdout.contains("src.a") && stdout.contains("src.b"), "{stdout}");
    let (code, _, _) = cli(&["features", "decompile", &p("Out.ttf"), "--names", "source"]);
    assert_eq!(code, 2, "--names source without --goadb is a usage error");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn features_freeze_takes_the_reference_freezers_options() {
    // Its own folder: `font()`'s is shared by name with the other test of this process.
    let dir = std::env::temp_dir().join(format!("glyphcraft-cli-freeze-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let ttf = dir.join("Font.ttf");
    Session::with_document().execute("file.exportStatic", &json!({ "destination": ttf, "timestamp": 0 })).unwrap();
    let p = |name: &str| dir.join(name).to_str().unwrap().to_owned();
    std::fs::write(dir.join("smcp.fea"), "feature smcp {\n  sub a by b;\n} smcp;\n").unwrap();
    let (code, _, stderr) = cli(&["features", "compile", &p("smcp.fea"), "--font", ttf.to_str().unwrap(), "-o", &p("Smcp.ttf")]);
    assert_eq!(code, 0, "{stderr}");

    // -r prints what would change and writes nothing.
    let (code, stdout, stderr) = cli(&["features", "freeze", &p("Smcp.ttf"), &p("Report.ttf"), "-f", "smcp", "-r"]);
    assert_eq!(code, 0, "{stderr}");
    assert!(stdout.contains("U+0061 a -> b"), "{stdout}");
    assert!(!dir.join("Report.ttf").exists());

    // FONT OUT -f TAGS -S -U SUFFIX -z, as the reference tool takes them.
    let (code, _, stderr) = cli(&["features", "freeze", &p("Smcp.ttf"), &p("Frozen.ttf"), "-f", "smcp", "-S", "-U", "SC", "-z"]);
    assert_eq!(code, 0, "{stderr}");
    assert!(dir.join("Frozen.ttf").exists());
    // Frozen already: nothing maps to `a` any more.
    let (code, stdout, stderr) = cli(&["features", "freeze", &p("Frozen.ttf"), "-f", "smcp", "-r"]);
    assert_eq!(code, 0, "{stderr}");
    assert!(!stdout.contains("U+0061"), "{stdout}");

    // A feature the font lacks is an input error; no feature at all is a usage error.
    let (code, _, stderr) = cli(&["features", "freeze", &p("Smcp.ttf"), "-f", "onum", "-r"]);
    assert_ne!(code, 0);
    assert!(stderr.contains("onum"), "{stderr}");
    let (code, _, _) = cli(&["features", "freeze", &p("Smcp.ttf")]);
    assert_eq!(code, 2);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn features_never_write_over_what_they_read() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-cli-features-outputs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let ttf = dir.join("Font.ttf");
    Session::with_document().execute("file.exportStatic", &json!({ "destination": ttf, "timestamp": 0 })).unwrap();
    let fea = dir.join("smcp.fea");
    std::fs::write(&fea, "feature smcp {\n  sub a by b;\n} smcp;\n").unwrap();
    let (font, code_file) = (ttf.to_str().unwrap(), fea.to_str().unwrap());
    let before = (std::fs::read(&ttf).unwrap(), std::fs::read(&fea).unwrap());
    for line in [
        &["normalize", font, "-o", font][..],
        &["compile", code_file, "--font", font, "-o", code_file],
        &["compile", code_file, "--font", font, "--emit-fea", font],
    ] {
        assert_eq!(cli(&[&["features"][..], line].concat()).0, 2, "{line:?}");
    }
    assert_eq!((std::fs::read(&ttf).unwrap(), std::fs::read(&fea).unwrap()), before);

    // An output that cannot be written is not an input that cannot be read.
    let text = dir.join("text.fea");
    std::fs::write(&text, "").unwrap();
    assert_eq!(cli(&["features", "decompile", font, "-o", text.to_str().unwrap(), "--no-clobber"]).0, 4);
    assert_eq!(cli(&["features", "compile", code_file, "--font", font, "-o", text.to_str().unwrap(), "--no-clobber"]).0, 4);
    assert_eq!(cli(&["features", "compile", code_file, "--font", dir.join("missing.ttf").to_str().unwrap()]).0, 3);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn lint_json_lists_its_messages_as_every_subcommand_does() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-cli-features-lint-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let ttf = dir.join("Font.ttf");
    Session::with_document().execute("file.exportStatic", &json!({ "destination": ttf, "timestamp": 0 })).unwrap();
    let lint = |name: &str, code: &str| {
        let file = dir.join(name);
        std::fs::write(&file, code).unwrap();
        let file = file.to_str().unwrap().to_owned();
        let (code, stdout, stderr) = cli(&["features", "lint", &file, "--font", ttf.to_str().unwrap(), "--json"]);
        let v: Value = serde_json::from_str(&stdout).unwrap_or_else(|e| panic!("{e}: {stdout}{stderr}"));
        assert_eq!(v["input"], json!(file));
        (code, v)
    };
    let (code, v) = lint("good.fea", "feature smcp {\n  sub a by b;\n} smcp;\n");
    assert_eq!((code, &v["errors"]), (0, &json!([])), "{v}");

    let (code, v) = lint("bad.fea", "feature smcp {\n  sub a by nosuchglyph;\n} smcp;\n");
    assert_eq!(code, 1, "{v}");
    let errors = v["errors"].as_array().unwrap();
    let found = v["diagnostics"].as_array().unwrap().iter().filter(|d| d["severity"] == "error").count();
    assert!(found > 0 && errors.len() == found, "{v}");
    assert!(errors[0].as_str().unwrap().contains("bad.fea:2:"), "{v}");
    let _ = std::fs::remove_dir_all(&dir);
}
