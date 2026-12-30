//! A package's side files: nothing in them is lost, and every feature snippet has a file.

use super::*;

fn file(files: &Files, path: &str) -> String {
    String::from_utf8(files.get(path).unwrap_or_else(|| panic!("{path} in {:?}", files.keys())).clone()).unwrap()
}

#[test]
fn unknown_keys_of_a_packages_side_files_stay_beside_the_known_ones() {
    let mut files = write_package(&read(V4_CONTEXT).unwrap()).unwrap();
    let ui = "{\ndisplayStrings = (\nabc,\n);\nzoom = 2;\n}\n";
    files.insert("UIState.plist".into(), ui.into());
    let kerning = file(&files, "kerning.plist").replace("kerningContext = {", "extra = 1;\nkerningContext = {");
    files.insert("kerning.plist".into(), kerning.clone().into());
    let mut font = read_package(&files).unwrap();
    assert_eq!(*font.display_strings, ["abc"]);
    assert_eq!(font.kerning.context.len(), 2, "an unknown key does not hide the kerning");
    let out = write_package(&font).unwrap();
    assert_eq!((file(&out, "UIState.plist").as_str(), file(&out, "kerning.plist")), (ui, kerning));
    Arc::make_mut(&mut font.display_strings).clear();
    Arc::make_mut(&mut font.kerning).context.clear();
    let out = write_package(&font).unwrap();
    assert_eq!(file(&out, "UIState.plist"), "{\nzoom = 2;\n}\n");
    assert_eq!(file(&out, "kerning.plist"), "{\nextra = 1;\n}\n");
}

#[test]
fn display_strings_stay_out_of_the_file_when_their_parameter_is_off() {
    let mut font = read(V3).unwrap();
    font.display_strings = Arc::new(vec!["abc".into()]);
    assert!(write(&font).unwrap().contains("DisplayStrings"));
    Arc::make_mut(&mut font.info).params.0.push(glyphcraft_model::Param::new("Write DisplayStrings", int(0)));
    assert!(!write(&font).unwrap().contains("DisplayStrings = "));
    assert!(!write_package(&font).unwrap().contains_key("UIState.plist"));
}

#[test]
fn every_feature_snippet_has_a_file_of_its_own() {
    let mut font = read(V4_CONTEXT).unwrap();
    let snippet = |name: &str, code: &str| Snippet { name: name.into(), code: code.into(), ..Default::default() };
    Arc::make_mut(&mut font.features).prefixes = vec![snippet("a", "# 1"), snippet("a", "# 2"), snippet("a.2", "# 3"), snippet("x/y", "# 4")];
    Arc::make_mut(&mut font.files).0.insert("features/_x_y.fea".into(), Arc::from(b"# mine".as_slice()));
    let files = write_package(&font).unwrap();
    assert_eq!(file(&files, "features/_x_y.fea"), "# mine", "a file of no snippet is not replaced");
    let back = read_package(&files).unwrap();
    let read_back = |f: &Font| f.features.prefixes.iter().map(|p| (p.name.clone(), p.code.clone())).collect::<Vec<_>>();
    assert_eq!(read_back(&back), read_back(&font));
    assert_eq!(write_package(&back).unwrap(), files);
}

#[test]
fn a_missing_feature_file_is_reported_and_keeps_the_other_features() {
    let mut font = read(V4_CONTEXT).unwrap();
    let snippet = |name: &str| Snippet { name: name.into(), code: "sub a by b;".into(), ..Default::default() };
    Arc::make_mut(&mut font.features).features = vec![snippet("calt"), snippet("liga")];
    let mut files = write_package(&font).unwrap();
    files.remove("features/calt.fea").unwrap();
    let (back, warnings) = read_package_reporting(&files).unwrap();
    assert!(warnings.iter().any(|w| w.contains("calt.fea")), "{warnings:?}");
    assert_eq!(back.features.features.iter().map(|f| f.code.as_str()).collect::<Vec<_>>(), ["", "sub a by b;"]);
    assert_eq!(file(&write_package(&back).unwrap(), "fontinfo.plist").matches("file = calt.fea;").count(), 1);
}

/// A save in another version that stopped halfway leaves a package whose glyph files are of another version than its font
/// information. Its glyphs open without shapes.
#[test]
fn glyph_files_of_another_version_than_the_package_are_named() {
    let (old, new) = (read(V2).unwrap(), read(V3).unwrap());
    let mut old_as_new = old.clone();
    crate::set_format_version(&mut old_as_new, 3);
    let (old_files, new_files) = (write_package(&old).unwrap(), write_package(&old_as_new).unwrap());
    for (info, glyphs) in [(&old_files, &new_files), (&new_files, &old_files)] {
        let mut mixed = glyphs.clone();
        mixed.insert("fontinfo.plist".into(), info["fontinfo.plist"].clone());
        let (_, warnings) = read_package_reporting(&mixed).unwrap();
        assert!(warnings.iter().any(|w| w.contains("these glyphs are of another version") && w.contains("`A`")), "{warnings:?}");
    }
    for files in [old_files, new_files, write_package(&new).unwrap()] {
        let (_, warnings) = read_package_reporting(&files).unwrap();
        assert!(!warnings.iter().any(|w| w.contains("another version")), "{warnings:?}");
    }
}

/// Version 4 writes a color with parts from 0 to 1, older versions with bytes.
#[test]
fn glyph_files_with_colors_of_another_version_are_named() {
    let with_color = |color: &str| {
        let mut files = write_package(&read(V3).unwrap()).unwrap();
        let file = files.keys().find(|k| k.ends_with("/A_.glyph")).unwrap().clone();
        let text = String::from_utf8(files[&file].clone()).unwrap().replacen("glyphname = A;", &format!("color = {color};\nglyphname = A;"), 1);
        files.insert(file, text.into_bytes());
        let (_, warnings) = read_package_reporting(&files).unwrap();
        warnings.iter().any(|w| w.contains("the colors of these glyphs") && w.contains("`A`"))
    };
    assert!(with_color("(0.5,0,0,1)"));
    assert!(!with_color("(120,0,0,255)") && !with_color("3"));
}
