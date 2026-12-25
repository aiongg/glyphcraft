//! The name of the font's family and that of an instance in every format version of a `.glyphs` file: an export names the same
//! before and after a save in another version or a line says why not, and a new name reaches the file and the export. The rule is
//! in `crates/io-glyphs/src/names.rs`; here the commands, the files and the names an export writes run together.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_compile::info::{names_only, style_family};
use glyphcraft_engine::Session;
use glyphcraft_io_glyphs as glyphs;
use glyphcraft_model::plist::{Str, Value as Plist};
use glyphcraft_model::{Extra, Family, Font, Instance, Localized, Properties, Property, PropertyValue, SourceFormat};
use serde_json::{Value, json};

/// The name every edit gives.
const NEW: &str = "Neu";
/// The name of the master, which an instance without a name exports with.
const MASTER: &str = "Main";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Name {
    Family,
    Style,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Edit {
    Field,
    /// The value of the property for all languages.
    Property,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum When {
    BeforeTheSave,
    /// After the version was chosen in Font Settings, in the document that has it then.
    InTheNewVersion,
    /// In the file that was saved.
    AfterTheSave,
}

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

impl Name {
    fn key(self) -> &'static str {
        match self {
            Name::Family => "familyNames",
            Name::Style => "styleNames",
        }
    }

    fn field(self, font: &Font) -> &str {
        match self {
            Name::Family => &font.family_name,
            Name::Style => &font.instances[0].name,
        }
    }

    /// The languages and texts of the property.
    fn values(self, font: &Font) -> Vec<(String, String)> {
        let properties = match self {
            Name::Family => &font.info.properties,
            Name::Style => &font.instances[0].properties,
        };
        match properties.get(self.key()).map(|p| &p.value) {
            Some(PropertyValue::Single(text)) => vec![("dflt".into(), text.clone())],
            Some(PropertyValue::Localized(values)) => values.iter().map(|l| (l.language.clone(), l.value.clone())).collect(),
            None => Vec::new(),
        }
    }

    /// The name an export of the instance writes.
    fn exported(self, font: &Font) -> String {
        let names = style_family(&names_only(font), 0).unwrap();
        match self {
            Name::Family => names.family,
            Name::Style => names.as_regular.strip_prefix(&names.family).unwrap().trim().to_string(),
        }
    }

    /// Whether a document of version `version` has one name; the others have the field and the property, and an export takes the
    /// property's value for all languages first.
    fn is_one(self, version: u32) -> bool {
        version == 4 || (version == 2 && self == Name::Family)
    }

    /// A version 3 document with the name `field` and the property `value`, as a file of version `version` has it.
    fn document(self, field: &str, value: Option<&PropertyValue>, version: u32) -> Font {
        let mut font = Font::new(if self == Name::Family { field } else { "Kin" });
        font.source.format = SourceFormat::Glyphs;
        font.source.glyphs_version = Some(version);
        Arc::make_mut(&mut font.masters)[0].name = MASTER.into();
        let style = if self == Name::Style { field } else { "Text" };
        let mut instance = Instance { name: style.into(), ..Instance::default() };
        let properties: Vec<Property> =
            value.map(|v| Property { key: self.key().into(), value: v.clone(), extra: Extra::new() }).into_iter().collect();
        match self {
            Name::Family => Arc::make_mut(&mut font.info).properties = Properties(properties),
            Name::Style => instance.properties = Properties(properties),
        }
        font.instances = Arc::new(vec![instance]);
        glyphs::read(&glyphs::write(&font).unwrap()).unwrap()
    }

    /// Runs the command for `edit` and checks what it did. Returns the document.
    fn edited(self, s: &mut Session, edit: Edit, case: &str) -> Font {
        let before = s.font().unwrap().clone();
        let version = before.source.glyphs_version.unwrap();
        let (field, exported) = (self.field(&before).to_string(), self.exported(&before));
        let scope = if self == Name::Family { "font" } else { "instance" };
        let field_key = if self == Name::Family { "familyName" } else { "name" };
        let mut p = match edit {
            Edit::Field => json!({"scope": scope, "values": {(field_key): NEW}}),
            Edit::Property => json!({"scope": scope, "key": self.key(), "language": "dflt", "value": NEW}),
        };
        if self == Name::Style {
            p["targets"] = json!([0]);
        }
        run(s, if edit == Edit::Field { "font.info.set" } else { "font.info.setLocalizedValue" }, p);
        let font = s.font().unwrap().clone();
        let case = format!("{case}, {edit:?} edited in version {version}");
        // Without a value for all languages the export takes the field, and one that says what the field said goes with it.
        let unnamed = if self == Name::Style { MASTER } else { "" };
        let one = self.is_one(version) || field == exported || (field.is_empty() && exported == unnamed);
        if edit == Edit::Property || one {
            assert_eq!(self.exported(&font), NEW, "{case}: the export");
        } else {
            assert_eq!(self.exported(&font), exported, "{case}: the export goes by the property");
        }
        let new_field = edit == Edit::Field || self.is_one(version);
        assert_eq!(self.field(&font), if new_field { NEW } else { field.as_str() }, "{case}: the field");
        // Another language stays, but for one with the old name after a new one in the field.
        let others = |font: &Font| -> Vec<(String, String)> {
            self.values(font).into_iter().filter(|(language, text)| language == "DEU" && (edit == Edit::Property || *text != field)).collect()
        };
        let mut now = others(&font);
        now.retain(|(_, text)| edit == Edit::Property || text != NEW);
        assert_eq!(now, others(&before), "{case}: the other languages");
        font
    }

    /// Checks `after`, which `before` became with `lines` when it got the version `after` has.
    fn check(self, before: &Font, after: &Font, lines: &[String], case: &str) {
        let to = after.source.glyphs_version.unwrap();
        let of_name = |l: &&String| l.contains(self.key()) || l.contains("the name ") || l.contains("the family name ");
        let lines: Vec<&String> = lines.iter().filter(of_name).collect();
        let case = format!("{case}, in version {to}: {lines:?}");
        let (was, now) = (self.exported(before), self.exported(after));
        let filled = now != was;
        if filled {
            assert!(self.field(before).is_empty() && lines.iter().any(|l| l.contains("was empty and is")), "{case}: {was} is {now}");
        }
        if self.is_one(to) && !(self.field(after).is_empty() && self.values(after).is_empty()) {
            // Another language alone is no name of a version 2 file.
            let unnamed = to == 2 && self.field(after).is_empty();
            assert!(unnamed || self.field(after) == now, "{case}: the field `{}` and the export `{now}`", self.field(after));
        }
        let texts = |font: &Font| -> Vec<String> {
            let values = self.values(font).into_iter().map(|(_, text)| text);
            values.chain([self.field(font).to_string()]).filter(|text| !text.is_empty()).collect()
        };
        let there = texts(after);
        let gone: Vec<String> = texts(before).into_iter().filter(|text| !there.contains(text)).collect();
        if !gone.is_empty() {
            assert!(!lines.is_empty(), "{case}: {gone:?} are lost");
        } else if to != 2 && [String::new(), self.field(after).to_string()].contains(&self.field(before).to_string()) && !filled {
            assert!(lines.is_empty(), "{case}: nothing is lost");
        }
    }

    /// `font` saved in version `to` and opened again.
    fn saved(self, font: &Font, to: u32, case: &str) -> Font {
        let mut copy = font.clone();
        let mut lines = glyphs::set_format_version(&mut copy, to);
        let (copy, more) = glyphs::in_written_version(&copy);
        lines.extend(more);
        lines.extend(glyphs::info_losses(&copy));
        let compared = glyphs::read_back_losses(&copy, &|| false).unwrap();
        assert!(!compared.iter().any(|l| l.contains(": different when ")), "{case}, saved in version {to}: {compared:?}");
        let new = glyphs::read(&glyphs::write(&copy).unwrap()).unwrap();
        self.check(font, &new, &lines, &format!("{case}, saved"));
        new
    }

    fn cases(self) {
        let mut count = 0;
        for from in [2, 3, 4] {
            let mut documents: Vec<Font> = Vec::new();
            for value in values() {
                for field in ["", "Foon", "Anna"] {
                    let font = self.document(field, value.as_ref(), from);
                    // Version 2 has the field alone for a family, version 4 the property.
                    if documents.contains(&font) {
                        continue;
                    }
                    let case = format!("{self:?} `{}` with {:?}, version {from}", self.field(&font), self.values(&font));
                    for to in [2, 3, 4] {
                        let new = self.saved(&font, to, &case);
                        for edit in [Edit::Field, Edit::Property] {
                            for when in [When::BeforeTheSave, When::InTheNewVersion, When::AfterTheSave] {
                                self.edit_and_save(&font, &new, (edit, when), to, &case);
                                count += 1;
                            }
                        }
                    }
                    documents.push(font);
                }
            }
        }
        assert!(count > 500, "{count} cases");
    }

    /// The document `font`, which is `new` once it is saved in version `to`, with an edit at one of the three times.
    fn edit_and_save(self, font: &Font, new: &Font, (edit, when): (Edit, When), to: u32, case: &str) {
        let from = font.source.glyphs_version.unwrap();
        let mut s = Session::new();
        let opened = if when == When::AfterTheSave { new } else { font };
        s.add_document(opened.clone(), None).unwrap();
        if when == When::InTheNewVersion {
            if from == to {
                return;
            }
            let answer = run(&mut s, "font.settings.set", json!({"fileFormatVersion": to}));
            let lines: Vec<String> = answer["warnings"].as_array().into_iter().flatten().map(|l| l.as_str().unwrap().to_string()).collect();
            self.check(font, s.font().unwrap(), &lines, &format!("{case}, chosen"));
        }
        let case = format!("{case}, {when:?}");
        let edited = self.edited(&mut s, edit, &case);
        let file = self.saved(&edited, to, &case);
        if self.is_one(to) || when == When::AfterTheSave {
            assert_eq!(self.exported(&file), self.exported(&edited), "{case}, {edit:?} in version {to}");
        }
        if when == When::InTheNewVersion {
            // The version set back, the file is one of the version the document came from.
            run(&mut s, "font.settings.set", json!({"fileFormatVersion": from}));
            let back = s.font().unwrap().clone();
            assert_eq!(back.source.glyphs_kept_version, None);
            assert_eq!(self.exported(&back), self.exported(&edited), "{case}, {edit:?} in version {to}, back in {from}");
            self.saved(&back, from, &format!("{case}, back"));
        }
    }
}

/// What the property can say: for all languages under each of their tags, for others alone, twice, nothing.
fn values() -> Vec<Option<PropertyValue>> {
    let lists: [&[(&str, &str)]; 9] = [
        &[("dflt", "Anna")],
        &[("default", "Anna")],
        &[("ENG", "Anna")],
        &[("DEU", "Anna")],
        &[("DEU", "Berta"), ("ENG", "Anna")],
        &[("ENG", "Anna"), ("dflt", "Berta")],
        &[("dflt", "Anna"), ("DEU", "Berta")],
        &[("dflt", "Anna"), ("dflt", "Berta")],
        &[("dflt", ""), ("DEU", "Berta")],
    ];
    let localized = |(language, value): &(&str, &str)| Localized { language: (*language).into(), value: (*value).into(), extra: Extra::new() };
    let lists = lists.into_iter().map(|list| Some(PropertyValue::Localized(list.iter().map(localized).collect())));
    [None, Some(PropertyValue::Single("Anna".into()))].into_iter().chain(lists).collect()
}

#[test]
fn the_family_has_its_name_in_every_version_and_after_every_edit() {
    Name::Family.cases();
}

#[test]
fn an_instance_has_its_name_in_every_version_and_after_every_edit() {
    Name::Style.cases();
}

/// A version 4 file can have the name under the key of the older versions as well. It is the old one after a rename.
#[test]
fn a_new_name_goes_before_the_key_of_the_older_versions_in_a_version_4_file() {
    let german = PropertyValue::Localized(vec![Localized { language: "DEU".into(), value: "Fett".into(), extra: Extra::new() }]);
    let both = PropertyValue::Localized(vec![Localized { language: "dflt".into(), value: "Heavy".into(), extra: Extra::new() }]);
    for (value, name) in [(None, "Bold"), (Some(german), "Bold"), (Some(both), "Heavy")] {
        let mut font = Name::Style.document("", value.as_ref(), 4);
        let instance = &mut Arc::make_mut(&mut font.instances)[0];
        instance.name = name.into();
        instance.extra.insert(Family::Glyphs, "name", Plist::String(Str::new("Bold")));
        let font = glyphs::read(&glyphs::write(&font).unwrap()).unwrap();
        assert_eq!(Name::Style.field(&font), name, "{value:?}");
        assert!(font.instances[0].extra.get(Family::Glyphs, "name").is_some(), "{value:?}: the key stays as it was");
        for edit in [Edit::Field, Edit::Property] {
            let mut s = Session::new();
            s.add_document(font.clone(), None).unwrap();
            let edited = Name::Style.edited(&mut s, edit, &format!("{value:?}"));
            for to in [2, 3, 4] {
                let file = Name::Style.saved(&edited, to, &format!("{value:?}, {edit:?}"));
                assert_eq!((Name::Style.field(&file), Name::Style.exported(&file).as_str()), (NEW, NEW), "{value:?}, {edit:?}, version {to}");
            }
        }
    }
}

fn localized(values: &[(&str, &str)]) -> PropertyValue {
    let one = |(language, value): &(&str, &str)| Localized { language: (*language).into(), value: (*value).into(), extra: Extra::new() };
    PropertyValue::Localized(values.iter().map(one).collect())
}

/// A document with a family and an instance of two names each: `Foon` and `Bold` in the fields, `Anna` and `Heavy` for all
/// languages.
fn two_names(format: SourceFormat, version: u32) -> Font {
    let mut font = Font::new("Foon");
    font.source.format = format;
    font.source.glyphs_version = Some(version);
    Arc::make_mut(&mut font.masters)[0].name = MASTER.into();
    let list = |key: &str, text: &str| Properties(vec![Property { key: key.into(), value: localized(&[("dflt", text)]), extra: Extra::new() }]);
    Arc::make_mut(&mut font.info).properties = list("familyNames", "Anna");
    font.instances = Arc::new(vec![Instance { name: "Bold".into(), properties: list("styleNames", "Heavy"), ..Instance::default() }]);
    font
}

fn exported(font: &Font) -> (String, String) {
    (Name::Family.exported(font), Name::Style.exported(font))
}

fn fields(font: &Font) -> (&str, &str) {
    (Name::Family.field(font), Name::Style.field(font))
}

fn names(family: &str, style: &str) -> (String, String) {
    (family.into(), style.into())
}

fn temp(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-names-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The lines about names in the losses of a save.
fn name_lines(answer: &Value) -> Vec<String> {
    let entries = answer["losses"].as_array().into_iter().flatten();
    let items = entries.flat_map(|e| e["items"].as_array().cloned().unwrap_or_default());
    items.filter_map(|i| i.as_str().map(str::to_string)).filter(|l| l.contains("Family Names") || l.contains("Style Names")).collect()
}

/// Version 3 and a designspace have two places. A UFO keeps both whatever its version says, and a native file of an earlier build can
/// have two names in version 4.
#[test]
fn a_document_with_two_names_saved_as_version_4_exports_as_before_and_names_what_goes() {
    let dir = temp("two-names");
    let documents =
        [(SourceFormat::Native, Some(4)), (SourceFormat::Ufo, Some(4)), (SourceFormat::Glyphs, Some(3)), (SourceFormat::Designspace, None)];
    for (format, version) in documents {
        let mut font = two_names(format, 4);
        font.source.glyphs_version = version;
        let mut s = Session::new();
        s.add_document(font, None).unwrap();
        if format == SourceFormat::Ufo {
            run(&mut s, "font.info.setLocalizedValue", json!({"scope": "font", "key": "familyNames", "language": "dflt", "value": "Berta"}));
            assert_eq!(fields(s.font().unwrap()).0, "Foon", "a UFO has two places");
        }
        let names = exported(s.font().unwrap());
        let path = dir.join(format!("{format:?}.glyphs"));
        let answer = run(&mut s, "file.saveAs", json!({"path": path, "version": 4}));
        assert_eq!(name_lines(&answer).len(), 2, "{format:?}: {answer}");
        let mut s = Session::new();
        run(&mut s, "file.open", json!({"path": path}));
        let file = s.font().unwrap().clone();
        assert_eq!(exported(&file), names, "{format:?}");
        let again = run(&mut s, "file.saveAs", json!({"path": path, "version": 4}));
        assert!(name_lines(&again).is_empty(), "{format:?}: {again}");
    }
    // Font conversion saves without a command that prepares the document.
    let path = dir.join("converted.glyphs");
    let losses = glyphcraft_engine::io::save(&two_names(SourceFormat::Native, 4), &path, glyphcraft_engine::io::SaveFormat::Glyphs).unwrap().losses;
    assert_eq!(name_lines(&json!({"losses": losses})).len(), 2, "{losses:?}");
    let file = glyphs::read(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(exported(&file), names("Anna", "Heavy"));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A version 3 file has two names where the document has one.
#[test]
fn names_taken_from_a_font_of_another_version_are_those_it_exports_with() {
    let dir = temp("merge");
    let path = dir.join("Other.glyphs");
    std::fs::write(&path, glyphs::write(&two_names(SourceFormat::Glyphs, 3)).unwrap()).unwrap();
    // The instance is new to a document without one, and takes the place of another.
    for instances in [0, 1] {
        let mut font = Name::Family.document("Kin", None, 4);
        if instances == 0 {
            font.instances = Arc::default();
        }
        let mut s = Session::new();
        s.add_document(font, None).unwrap();
        let answer = run(&mut s, "document.mergeFromFile", json!({"path": path, "take": "all"}));
        let merged = s.font().unwrap().clone();
        let case = format!("{instances} instances before: {answer}");
        assert_eq!(exported(&merged), names("Anna", "Heavy"), "{case}");
        assert_eq!(fields(&merged), ("Anna", "Heavy"), "{case}");
        let lines = answer["warnings"].to_string();
        assert!(lines.contains("`Foon` is replaced by `Anna`") && lines.contains("`Bold` is replaced by `Heavy`"), "{case}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn names_another_program_changed_on_disk_are_one_in_a_version_4_document() {
    let dir = temp("disk");
    let path = dir.join("Test.glyphs");
    let mut font = two_names(SourceFormat::Glyphs, 3);
    let file = glyphs::write(&font).unwrap();
    font.instances = Arc::new(vec![Instance { name: "Text".into(), ..Instance::default() }]);
    Arc::make_mut(&mut font.info).properties = Properties::default();
    for accept in [json!("all"), json!([{"part": "instances"}])] {
        std::fs::write(&path, glyphs::write(&font).unwrap()).unwrap();
        let mut s = Session::new();
        run(&mut s, "file.open", json!({"path": path}));
        run(&mut s, "font.settings.set", json!({"fileFormatVersion": 4}));
        std::fs::write(&path, &file).unwrap();
        let answer = run(&mut s, "file.reviewExternalChanges", json!({"accept": accept}));
        let taken = s.font().unwrap();
        assert_eq!((Name::Style.field(taken), Name::Style.exported(taken).as_str()), ("Heavy", "Heavy"), "{accept}: {answer}");
        let family = if accept == json!("all") { "Anna" } else { "Foon" };
        assert_eq!((Name::Family.field(taken), Name::Family.exported(taken).as_str()), (family, family), "{accept}: {answer}");
        assert!(answer["warnings"].to_string().contains("`Bold` is replaced by `Heavy`"), "{accept}: {answer}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The two documents have the same default values, and only the fields of the version 3 file say something else. An export of both
/// is the same, so the document keeps its names, and none of them is listed as a change.
#[test]
fn a_font_with_the_same_default_values_and_other_fields_changes_no_name() {
    let dir = temp("same-default");
    let (path, other) = (dir.join("Test.glyphs"), dir.join("Other.glyphs"));
    let font = two_names(SourceFormat::Glyphs, 3);
    let mut changed = font.clone();
    changed.version_minor = 7;
    let (file, new) = (glyphs::write(&font).unwrap(), glyphs::write(&changed).unwrap());
    // A document of version 4 whose file still is one of version 3.
    let opened = || {
        std::fs::write(&path, &file).unwrap();
        let mut s = Session::new();
        run(&mut s, "file.open", json!({"path": path}));
        let lines = run(&mut s, "font.settings.set", json!({"fileFormatVersion": 4}))["warnings"].clone();
        assert_eq!(lines.as_array().unwrap().len(), 2, "{lines}");
        s
    };
    let check = |s: &Session, case: &str| {
        let font = s.font().unwrap();
        assert_eq!(font.version_minor, 7, "{case}");
        assert_eq!(exported(font), names("Anna", "Heavy"), "{case}");
        assert_eq!(fields(font), ("Anna", "Heavy"), "{case}");
        assert!(!case.contains("is replaced by"), "{case}");
    };

    std::fs::write(&other, &new).unwrap();
    let mut s = opened();
    let listed = run(&mut s, "document.compareWithFile", json!({"path": other}));
    let about: Vec<&Value> = listed["changes"].as_array().unwrap().iter().filter(|c| c["part"] == "info" || c["part"] == "instances").collect();
    assert_eq!(about.len(), 1, "{listed}");
    assert_eq!(about[0]["field"], "versionMinor", "{listed}");
    let answer = run(&mut s, "document.mergeFromFile", json!({"path": other, "take": "all"}));
    check(&s, &format!("merged: {answer}"));

    for accept in [json!("all"), json!([{"part": "info"}])] {
        let mut s = opened();
        std::fs::write(&path, &new).unwrap();
        let answer = run(&mut s, "file.reviewExternalChanges", json!({"accept": accept}));
        assert_eq!(answer["parts"], json!([{"part": "info", "conflict": false}]), "{answer}");
        check(&s, &format!("{accept}: {answer}"));
    }

    // Another field in the file is no change of the document's name, but the next save takes it out of the file.
    let mut s = opened();
    changed.version_minor = font.version_minor;
    changed.family_name = "Foo".into();
    std::fs::write(&path, glyphs::write(&changed).unwrap()).unwrap();
    for nth in 0..2 {
        let answer = run(&mut s, "file.reviewExternalChanges", json!({"accept": "all"}));
        assert_eq!(answer["parts"], json!([]), "{answer}");
        let said = answer["warnings"].to_string().contains("in the file, the family name `Foo` is replaced by `Anna`");
        assert_eq!(said, nth == 0, "said once: {answer}");
        assert!(s.doc().unwrap().modified());
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A native file of an earlier build can have two names in version 4. The document has the one an export takes from the start, says
/// so once and counts as changed until it is saved.
#[test]
fn a_native_file_with_two_names_opens_with_the_one_it_exports_with() {
    let dir = temp("native");
    let path = dir.join("Old.glyphcraft");
    let old = two_names(SourceFormat::Glyphs, 4);
    glyphcraft_engine::io::save(&old, &path, glyphcraft_engine::io::SaveFormat::Native).unwrap();
    let expected = exported(&old);
    assert_eq!(expected, names("Anna", "Heavy"));

    let mut s = Session::new();
    let answer = run(&mut s, "file.open", json!({"path": path}));
    let lines = answer["warnings"].to_string();
    assert!(lines.contains("`Foon` is replaced by `Anna`") && lines.contains("`Bold` is replaced by `Heavy`"), "{answer}");
    assert_eq!(fields(s.font().unwrap()), ("Anna", "Heavy"));
    assert_eq!(exported(s.font().unwrap()), expected);
    assert!(s.doc().unwrap().modified());

    run(&mut s, "file.generateInstances", json!({"instances": [0]}));
    assert_eq!(exported(s.font().unwrap()), expected, "the generated font");
    assert_eq!(fields(s.font().unwrap()), ("Anna", "Heavy"), "the generated font");

    let mut s = Session::new();
    run(&mut s, "file.open", json!({"path": path}));
    run(&mut s, "file.save", json!({}));
    let mut s = Session::new();
    let answer = run(&mut s, "file.open", json!({"path": path}));
    assert!(!answer["warnings"].to_string().contains("is replaced by"), "{answer}");
    assert!(!s.doc().unwrap().modified());
    assert_eq!(exported(s.font().unwrap()), expected);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The merge writes BASE without a document, and names what goes of its names as well.
#[test]
fn a_merge_of_files_names_what_goes_of_both() {
    let dir = temp("files");
    let (base, other, output) = (dir.join("Base.glyphcraft"), dir.join("Other.glyphs"), dir.join("Out.glyphcraft"));
    glyphcraft_engine::io::save(&two_names(SourceFormat::Glyphs, 4), &base, glyphcraft_engine::io::SaveFormat::Native).unwrap();
    let mut font = two_names(SourceFormat::Glyphs, 3);
    font.family_name = "Fred".into();
    Arc::make_mut(&mut font.info).properties =
        Properties(vec![Property { key: "familyNames".into(), value: localized(&[("dflt", "Berta")]), extra: Extra::new() }]);
    std::fs::write(&other, glyphs::write(&font).unwrap()).unwrap();
    let mut s = Session::new();
    let answer = run(&mut s, "source.merge", json!({"base": base, "other": other, "take": "all", "output": output}));
    let lines = answer["warnings"].to_string();
    assert!(lines.contains("`Foon` is replaced by `Anna`") && lines.contains("`Fred` is replaced by `Berta`"), "{answer}");
    // Both have the instance under the name Heavy, so nothing of it is taken from OTHER.
    assert_eq!(lines.matches("`Bold` is replaced by `Heavy`").count(), 1, "{answer}");
    run(&mut s, "file.open", json!({"path": output}));
    assert_eq!(exported(s.font().unwrap()), names("Berta", "Heavy"));
    assert_eq!(fields(s.font().unwrap()), ("Berta", "Heavy"));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Font Info refuses an empty name; an edit that leaves one, as a merge can, empties the default value too.
#[test]
fn an_instance_name_made_empty_is_empty_in_the_version_4_file() {
    let mut before = Name::Style.document("Bold", Some(&localized(&[("ENG", "Bold")])), 4);
    let mut font = before.clone();
    Arc::make_mut(&mut font.instances)[0].name = String::new();
    glyphs::follow_names(&mut before, &mut font);
    let file = glyphs::read(&glyphs::write(&font).unwrap()).unwrap();
    assert_eq!((Name::Style.field(&file), Name::Style.exported(&file).as_str()), ("", MASTER));
}

/// A default value that no family can have gives way to the field, and is named the first time alone.
#[test]
fn a_default_value_the_family_cannot_have_is_named_once() {
    let mut font = two_names(SourceFormat::Glyphs, 4);
    font.instances = Arc::default();
    Arc::make_mut(&mut font.info).properties =
        Properties(vec![Property { key: "familyNames".into(), value: localized(&[("dflt", "An\nna")]), extra: Extra::new() }]);
    let lines = glyphs::join_names(&mut font);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert_eq!(Name::Family.values(&font), vec![("dflt".to_string(), "Foon".to_string())]);
    assert!(glyphs::join_names(&mut font).is_empty());
}

/// The copy has none of the places the original has its name in, the key of the older versions included.
#[test]
fn a_copy_of_an_instance_has_its_own_name_alone() {
    let mut font = Name::Style.document("", Some(&localized(&[("dflt", "Bold"), ("dflt", "Heavy")])), 4);
    Arc::make_mut(&mut font.instances)[0].extra.insert(Family::Glyphs, "name", Plist::String(Str::new("Bold")));
    let mut s = Session::new();
    s.add_document(font, None).unwrap();
    run(&mut s, "font.instance.duplicate", json!({"instances": [0]}));
    let mut font = s.font().unwrap().clone();
    let copy = font.instances[1].clone();
    assert_eq!(copy.name, "Heavy copy");
    assert!(copy.extra.get(Family::Glyphs, "name").is_none());
    font.instances = Arc::new(vec![copy]);
    assert_eq!(Name::Style.exported(&font), "Heavy copy");
    assert!(glyphs::set_format_version(&mut font, 3).is_empty());
}
