#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing, clippy::string_slice)]

use glyphcraft_fea::{Diagnostic, Severity};
use glyphcraft_glyphquery::predicate::Predicate;
use glyphcraft_model::{Features, Font, Localized, Snippet};

use super::*;
use crate::GlyphMetric;

/// Token values for the tests: the glyphs it exports and its number values.
struct Values {
    target: Target,
    glyphs: Vec<String>,
    numbers: Vec<(&'static str, f64)>,
}

impl Values {
    fn of(font: &Font) -> Self {
        Values { target: Target::Master("m01".into()), glyphs: font.glyphs.iter().map(|g| g.name.clone()).collect(), numbers: Vec::new() }
    }
}

impl TargetValues for Values {
    fn target(&self) -> &Target {
        &self.target
    }
    fn number_value(&self, name: &str) -> Option<f64> {
        self.numbers.iter().find(|(n, _)| *n == name).map(|(_, v)| *v)
    }
    fn glyph_metric(&self, _: &str, _: GlyphMetric) -> Option<f64> {
        None
    }
    fn anchor(&self, _: &str, _: &str) -> Option<(f64, f64)> {
        None
    }
    fn glyphs(&self) -> &[String] {
        &self.glyphs
    }
    fn select(&self, _: &Predicate) -> Result<Vec<String>, String> {
        Err("no predicates in these tests".into())
    }
}

fn snippet(name: &str, code: &str) -> Snippet {
    Snippet { name: name.into(), code: code.into(), ..Snippet::default() }
}

fn label(language: &str, value: &str) -> Localized {
    Localized { language: language.into(), value: value.into(), extra: Default::default() }
}

fn assembled(font: &Font, entries: &Features) -> Assembly {
    assemble(font, entries, &Target::Master("m01".into()), &Values::of(font)).unwrap()
}

/// The (line, column) of byte `offset` of `text`, both from 1.
fn line_column(text: &str, offset: usize) -> (usize, usize) {
    let before = &text[..offset];
    let line = before.matches('\n').count() + 1;
    let column = offset - before.rfind('\n').map_or(0, |i| i + 1) + 1;
    (line, column)
}

#[test]
fn assembly_equals_the_oracle_feature_file() {
    let font = Font::new("Assembly");
    let mut entries = Features::default();
    entries.classes.push(Snippet { automatic: true, ..snippet("Uppercase", "A B C") });
    entries.classes.push(snippet("@Lowercase", "a b"));
    entries.classes.push(Snippet { disabled: true, ..snippet("Old", "x") });
    entries.prefixes.push(Snippet { automatic: true, ..snippet("Languagesystems", "languagesystem DFLT dflt;\nlanguagesystem latn dflt;\n") });
    entries.prefixes.push(snippet("Defs", "lookup L1 {\n  sub a by b;\n} L1;"));
    entries.prefixes.push(Snippet { disabled: true, ..snippet("Off", "# nothing") });
    entries.features.push(Snippet { automatic: true, ..snippet("liga", "sub f i by f_i;") });
    let labels = vec![label("dflt", "Alt \"one\" \\ two"), label("DEU", "Alternativen"), label("ZHT", "x")];
    entries.features.push(Snippet { labels, ..snippet("ss01", "sub a by a.ss01;") });
    entries.features.push(snippet("kern", "pos A V -50;"));
    entries.features.push(Snippet { disabled: true, ..snippet("smcp", "sub a by a.sc;") });

    let assembly = assembled(&font, &entries);
    // glyphsLib's `_to_ufo_features(font, minimal=True)` for the same entries.
    let oracle = "# automatic\n@Uppercase = [ A B C\n];\n\n@Lowercase = [ a b\n];\n\n# Prefix: Languagesystems\n# automatic\nlanguagesystem DFLT dflt;\nlanguagesystem latn dflt;\n\n\n# Prefix: Defs\nlookup L1 {\n  sub a by b;\n} L1;\n\nfeature liga {\n# automatic\nsub f i by f_i;\n} liga;\n\nfeature ss01 {\nfeatureNames {\n  name \"Alt \\0022one\\0022 \\005c two\";\n  name 3 1 0x407 \"Alternativen\";\n  name 3 1 0x404 \"x\";\n};\nsub a by a.ss01;\n} ss01;\n\nfeature kern {\npos A V -50;\n# Automatic Code\n\n} kern;\n";
    assert_eq!(assembly.expanded_text(), oracle);
    // One file per enabled entry, classes first, disabled entries left out.
    assert_eq!(assembly.files.len(), 8);
    assert!(
        assembly.files.root_text().starts_with("include(entries/class-0.fea);\n\ninclude(entries/class-1.fea);\n\ninclude(entries/prefix-0.fea);")
    );
    assert!(assembly.map.path_of(EntryRef { kind: EntryKind::Class, index: 2 }).is_none());

    // A kern feature that has the marker, or is automatic, gets none added.
    let mut marked = Features::default();
    marked.features.push(snippet("kern", "pos A V -50;\n# Automatic Code\npos V A -20;"));
    assert_eq!(assembled(&font, &marked).expanded_text(), "feature kern {\npos A V -50;\n# Automatic Code\npos V A -20;\n} kern;\n");

    // A label in a language without a Windows id is left out; no labels left, no block.
    let mut unknown = Features::default();
    unknown.features.push(Snippet { labels: vec![label("XYZ", "Unknown"), label("ENG", "")], ..snippet("ss02", "sub b by b.ss02;") });
    assert_eq!(assembled(&font, &unknown).expanded_text(), "feature ss02 {\nsub b by b.ss02;\n} ss02;\n");

    assert_eq!(assembled(&font, &Features::default()).expanded_text(), "");
}

#[test]
fn lines_of_the_entries_are_found_in_the_expanded_text() {
    let font = Font::new("Lines");
    let mut entries = Features::default();
    entries.prefixes.push(snippet("Returns", "# one\r# two\r\n# three\r"));
    entries.features.push(snippet("liga", "sub f i by f_i;\nsub f l by f_l;"));
    entries.features.push(snippet("ss01", "sub a by b;"));
    let assembly = assembled(&font, &entries);
    let expanded = assembly.expanded_text();
    // As the compiler counts lines: a carriage return alone ends one too.
    let split = |text: &str| -> Vec<String> { text.replace("\r\n", "\n").replace('\r', "\n").split('\n').map(str::to_string).collect() };
    let all = split(&expanded);
    let lines = ExpandedLines::new(&assembly.files);
    let mut found = 0;
    for (file, text) in assembly.files.iter().filter(|(f, _)| *f != ROOT_FILE) {
        for (i, line) in split(text).iter().enumerate().filter(|(_, l)| !l.is_empty()) {
            assert_eq!(all.get(lines.line(file, i + 1).unwrap() - 1), Some(line), "{file}:{}", i + 1);
            found += 1;
        }
    }
    assert_eq!(found, 11, "{expanded}");
    assert_eq!(lines.line(ROOT_FILE, 1), Some(1));
    assert_eq!(lines.line("other.fea", 1), None);
}

#[test]
fn a_diagnostic_after_a_token_maps_to_the_stored_line_and_column() {
    let font = Font::new("Map");
    let stored = "sub a by b;\npos A $pad;\nsub c by d e;";
    let mut entries = Features::default();
    entries.classes.push(snippet("Uppercase", "A B"));
    entries.features.push(snippet("liga", stored));
    let values = Values { numbers: vec![("pad", 120.0)], ..Values::of(&font) };
    let assembly = assemble(&font, &entries, &Target::Master("m01".into()), &values).unwrap();
    let entry = EntryRef { kind: EntryKind::Feature, index: 0 };
    let path = assembly.map.path_of(entry).unwrap().to_string();
    let file = assembly.files.get(&path).unwrap();

    let at = file.find("d e").unwrap();
    let diagnostic = Diagnostic::at(path.clone(), at..at + 3, Severity::Error, "glyph `d` is not in the font");
    let mapped = assembly.map.map(diagnostic);
    let place = mapped.place.expect("the span is in the entry's code");
    assert_eq!(place.entry, entry);
    assert_eq!(&stored[place.range.clone()], "d e");
    assert_eq!(line_column(stored, place.range.start), (3, 10));

    // Text the assembler wrote around the code belongs to no entry.
    let head = file.find("feature liga").unwrap();
    assert_eq!(assembly.map.locate(&path, head..head + 7), None);
    assert_eq!(assembly.map.locate("features.fea", 0..1), None);
}

#[test]
fn kerning_groups_the_code_uses_are_defined_first() {
    let mut font = Font::new("Groups");
    for (glyph, right, left) in
        [("A", Some("A"), None), ("B", Some("A"), None), ("C", Some("O"), None), ("V", None, Some("V")), ("W", None, Some("V"))]
    {
        let mut g = font.glyph_mut(glyph).unwrap();
        g.kern_groups.right = right.map(str::to_string);
        g.kern_groups.left = left.map(str::to_string);
    }
    let mut entries = Features::default();
    entries.classes.push(snippet("MMK_R_W", "W"));
    entries.features.push(snippet("kern", "pos @MMK_L_A @MMK_R_V -40;\npos @MMK_L_A @MMK_R_W -10;\npos @MMK_L_X a 5;"));
    // B is not exported by this target.
    let mut values = Values::of(&font);
    values.glyphs.retain(|g| g != "B");
    let assembly = assemble(&font, &entries, &Target::Master("m01".into()), &values).unwrap();
    let text = assembly.expanded_text();
    // Only the groups the code uses and no class entry defines; O is unused and X is empty.
    assert!(text.starts_with("@MMK_L_A = [A];\n@MMK_R_V = [V W];\n\n@MMK_R_W = [ W\n];\n\n"), "{text}");
    assert!(!text.contains("@MMK_L_O"));
    assert!(!text.contains("@MMK_L_X ="));
    assert_eq!(assembly.files.root_text().lines().next(), Some("include(entries/kerning-groups.fea);"));
}

#[test]
fn offset_maps_compose_through_two_passes() {
    // Pass 1 replaced the token `$x` of "ab $x cd" by "100": "ab 100 cd".
    let mut first = OffsetMap::default();
    first.push(0..3, 0..3);
    first.push(3..6, 3..5);
    first.push(6..9, 5..8);
    // Pass 2 deleted "ab ": "100 cd".
    let mut second = OffsetMap::default();
    second.push(0..0, 0..3);
    second.push(0..6, 3..9);
    let map = OffsetMap::compose(&first, &second);
    // "cd" maps byte for byte, the token's value to the whole token.
    assert_eq!(map.source_range(4..6), 6..8);
    assert_eq!(map.source_range(1..2), 3..5);
    assert_eq!(map.source_range(0..3), 3..5);
    assert_eq!(map.source_offset(6), 8);
    // The identity on either side gives the other map.
    assert_eq!(OffsetMap::compose(&OffsetMap::identity(), &second), second);
    assert_eq!(OffsetMap::compose(&first, &OffsetMap::identity()), first);
    assert_eq!(OffsetMap::identity().source_range(5..9), 5..9);
}

#[test]
fn pass_errors_and_limits_change_nothing() {
    let font = Font::new("Limits");
    let mut entries = Features::default();
    entries.features.push(snippet("liga", &"a".repeat(MAX_ENTRY_BYTES + 1)));
    assert!(matches!(assembled_err(&font, &entries), FeatureError::Limit { .. }));

    // A disabled entry is not read at all.
    entries.features[0].disabled = true;
    assert_eq!(assembled(&font, &entries).files.len(), 1);
}

fn assembled_err(font: &Font, entries: &Features) -> FeatureError {
    assemble(font, entries, &Target::Master("m01".into()), &Values::of(font)).unwrap_err()
}

#[test]
fn a_standalone_lookup_in_a_feature_entry_is_not_registered_in_the_feature() {
    let font = Font::new("Standalone");
    let stored = "sub a by b;\nstandalone lookup demo {\n  sub c by d;\n} demo;\nsub e' lookup demo f;";
    let mut entries = Features::default();
    entries.features.push(snippet("ccmp", stored));
    let assembly = assembled(&font, &entries);
    let text = assembly.expanded_text();
    let lookup = text.find("lookup demo {").unwrap();
    // The feature block is closed before the lookup and reopened after it.
    let closed = text[..lookup].rfind("} ccmp;").expect("the feature closes before the lookup");
    assert!(text[..closed].contains("feature ccmp {"));
    assert!(text[lookup..].contains("feature ccmp {"));
    assert!(!text.contains("standalone"));

    // The lookup's code still maps back to the stored entry.
    let entry = EntryRef { kind: EntryKind::Feature, index: 0 };
    let path = assembly.map.path_of(entry).unwrap().to_string();
    let file = assembly.files.get(&path).unwrap();
    let at = file.find("sub c by d").unwrap();
    let place = assembly.map.locate(&path, at..at + 10).unwrap();
    assert_eq!(&stored[place.range], "sub c by d");
}

#[test]
fn a_kerning_group_with_letters_outside_ascii_is_defined() {
    let mut font = Font::new("Groups");
    font.glyph_mut("A").unwrap().kern_groups.right = Some("\u{410}+".into());
    font.glyph_mut("B").unwrap().kern_groups.right = Some("\u{410}".into());
    let mut entries = Features::default();
    entries.features.push(snippet("kern", "pos @MMK_L_\u{410} B -40;"));
    let text = assembled(&font, &entries).expanded_text();
    assert!(text.starts_with("@MMK_L_\u{410} = [B];\n\n"), "{text}");
}

#[test]
fn a_one_member_class_entry_repeats_in_a_feature() {
    let font = Font::new("Singletons");
    let mut entries = Features::default();
    entries.classes.push(snippet("Many", "a b"));
    entries.classes.push(snippet("Out", "c d"));
    entries.classes.push(snippet("One", "e"));
    entries.features.push(snippet("ccmp", "sub @Many by @Out @One;"));
    let text = assembled(&font, &entries).expanded_text();
    assert!(text.contains("sub @Many by @Out e;"), "{text}");
}

/// Files of format version 2 name a stylistic set in the feature's notes (fontc's
/// `parse_legacy_stylistic_set_name`, `glyphs-reader/src/font.rs` at 4504578, Apache-2.0, and
/// glyphsLib's `builder/features.py`).
#[test]
fn a_stylistic_set_named_in_its_notes_has_the_name() {
    let font = Font::new("Noted");
    let named = |name: &str| format!("feature ss01 {{\nfeatureNames {{\n  name \"{name}\";\n}};\nsub a by b;\n}} ss01;\n");
    let plain = "feature ss01 {\nsub a by b;\n} ss01;\n".to_string();
    let block = "featureNames {\n  name \"Block g\";\n  name 3 1 0x407 \"Block\";\n};";
    let cases: [(&str, String, String); 8] = [
        ("a name", "Name: Alternate g".into(), named("Alternate g")),
        ("a name above other notes", "Name: Alternate g\nfoo".into(), named("Alternate g")),
        ("a name to escape", "Name: One \"g\" \\ two".into(), named("One \\0022g\\0022 \\005c two")),
        ("a whole block", format!("about\n{block}\nfoo"), format!("feature ss01 {{\n{block}\nsub a by b;\n}} ss01;\n")),
        ("an empty name", "Name: ".into(), plain.clone()),
        ("a name further down", "foo\nName: Alternate g".into(), plain.clone()),
        ("an open block", "featureNames { name \"x\"".into(), plain.clone()),
        ("other notes", "foo".into(), plain),
    ];
    let mut wrong = Vec::new();
    for (case, notes, want) in cases {
        let mut entries = Features::default();
        entries.features.push(Snippet { notes, ..snippet("ss01", "sub a by b;") });
        let got = assembled(&font, &entries).expanded_text();
        if got != want {
            wrong.push(format!("{case}: {got:?}, expected {want:?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));

    // A label takes the place of the notes.
    let mut entries = Features::default();
    entries.features.push(Snippet { notes: "Name: Old".into(), labels: vec![label("dflt", "New")], ..snippet("ss01", "sub a by b;") });
    assert_eq!(assembled(&font, &entries).expanded_text(), named("New"));
}
