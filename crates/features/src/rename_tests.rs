//! Renames followed into feature code: what is rewritten, what is reported, what is refused.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use glyphcraft_model::feature_text::UFO_FEATURES;
use glyphcraft_model::{Family, Instance, Master, Param, Params};
use glyphcraft_plist::{Array, Value};

use super::*;

fn entry(name: &str, code: &str) -> Snippet {
    Snippet { name: name.into(), code: code.into(), ..Snippet::default() }
}

fn font(prefixes: Vec<Snippet>, classes: Vec<Snippet>, features: Vec<Snippet>) -> Font {
    let mut f = Font::new("T");
    f.features = Arc::new(Features { prefixes, classes, features });
    f
}

fn glyphs(f: &mut Font, renames: &[(&str, &str)], scope: Scope) -> Result<CodeUses, String> {
    let names: Vec<String> = f.glyphs.iter().map(|g| g.name.clone()).chain(renames.iter().map(|(a, _)| a.to_string())).collect();
    let known: HashSet<&str> = names.iter().map(String::as_str).collect();
    let map: HashMap<&str, &str> = renames.iter().copied().collect();
    rename_in_code(f, &Subject::Glyphs { known: &known, map: &map }, scope)
}

fn rename_entry(f: &mut Font, kind: EntryKind, index: usize, to: &str, scope: Scope) -> Result<CodeUses, String> {
    rename_in_code(f, &Subject::Entry { entry: EntryRef { kind, index }, to }, scope)
}

fn number(f: &mut Font, from: &str, to: &str) -> CodeUses {
    rename_in_code(f, &Subject::Number { from, to }, Scope::HandWritten).unwrap()
}

fn uses(list: &[GlyphReference]) -> Vec<(&str, &str)> {
    list.iter().map(|r| (r.name.as_str(), r.place.as_str())).collect()
}

#[test]
fn a_glyph_rename_leaves_longer_names_comments_strings_and_automatic_entries() {
    let code = "# a a.sc\nsub a a.sc by a_a;\nsub a' lookup a a by @a;\npos a ${a:width};\nfeatureNames { name \"a\"; };";
    let automatic = Snippet { automatic: true, ..entry("liga", "sub a b by a_b;") };
    let mut f = font(vec![entry("a", "lookup a { sub a by b; } a;")], vec![entry("a", "a @a a.sc")], vec![entry("calt", code), automatic]);
    let r = glyphs(&mut f, &[("a", "a.alt")], Scope::HandWritten).unwrap();
    assert_eq!(f.features.prefixes[0], entry("a", "lookup a { sub a.alt by b; } a;"));
    assert_eq!(f.features.classes[0], entry("a", "a.alt @a a.sc"));
    let new = "# a a.sc\nsub a.alt a.sc by a_a;\nsub a.alt' lookup a a.alt by @a;\npos a.alt ${a.alt:width};\nfeatureNames { name \"a\"; };";
    assert_eq!(f.features.features[0].code, new);
    assert_eq!(f.features.features[1].code, "sub a b by a_b;");
    assert_eq!(uses(&r.updated), [("a", "prefix `a`, line 1"), ("a", "class `a`, line 1"), ("a", "feature `calt`, lines 2, 3, 4")]);
    assert_eq!(uses(&r.still_used), [("a", "feature `liga`, line 1")]);

    // Every entry, for a file that Update will not run on.
    let r = glyphs(&mut f, &[("a", "x")], Scope::All).unwrap();
    assert_eq!(f.features.features[1].code, "sub x b by a_b;");
    assert_eq!(uses(&r.updated), [("a", "feature `liga`, line 1")]);
}

#[test]
fn a_class_rename_reaches_references_definitions_and_predicates() {
    let code = "sub @Up by @Up.sc;\nsub [$[name in class(Up) and note contains \"class(Up)\"]] by @Low; # @Up";
    let mut f = font(vec![entry("P", "@Both = [@Up @Low];")], vec![entry("Up", "A B"), entry("Low", "a b")], vec![entry("smcp", code)]);
    let r = rename_entry(&mut f, EntryKind::Class, 0, "Caps", Scope::HandWritten).unwrap();
    assert_eq!(f.features.classes[0], entry("Caps", "A B"));
    assert_eq!(f.features.prefixes[0].code, "@Both = [@Caps @Low];");
    let new = "sub @Caps by @Up.sc;\nsub [$[name in class(Caps) and note contains \"class(Up)\"]] by @Low; # @Up";
    assert_eq!(f.features.features[0].code, new);
    assert_eq!(uses(&r.updated), [("Up", "prefix `P`, line 1"), ("Up", "feature `smcp`, lines 1, 2")]);
    assert!(r.still_used.is_empty(), "{:?}", r.still_used);

    // A name no predicate can spell stays there and is reported.
    let r = rename_entry(&mut f, EntryKind::Class, 0, ".caps", Scope::HandWritten).unwrap();
    assert!(f.features.features[0].code.starts_with("sub @.caps by @Up.sc;\nsub [$[name in class(Caps)"));
    assert_eq!(uses(&r.still_used), [("Caps", "feature `smcp`")]);
}

#[test]
fn a_new_name_the_code_defines_is_refused_and_a_name_still_taken_is_left() {
    let mut f = font(
        vec![entry("P", "@Caps = [A];\nlookup L { sub A by B; } L;")],
        vec![entry("Up", "A"), entry("Up", "B")],
        vec![entry("ss01", "sub @Up by C;")],
    );
    let before = f.clone();
    let e = rename_entry(&mut f, EntryKind::Class, 0, "Caps", Scope::HandWritten).unwrap_err();
    assert!(e.contains("`@Caps`") && e.contains("prefix `P`"), "{e}");
    assert_eq!(f, before);
    // Without rewriting there is nothing to refuse.
    let r = rename_entry(&mut f.clone(), EntryKind::Class, 0, "Caps", Scope::Nothing).unwrap();
    assert_eq!(uses(&r.still_used), [("Up", "feature `ss01`, line 1")]);

    let r = rename_entry(&mut f, EntryKind::Class, 0, "Other", Scope::HandWritten).unwrap();
    assert_eq!((f.features.classes[0].name.as_str(), f.features.features[0].code.as_str()), ("Other", "sub @Up by C;"));
    assert_eq!(uses(&r.still_used), [("Up", "feature `ss01`, line 1")], "the second class keeps the name");

    // A prefix named after no lookup of its own may take the name of one.
    rename_entry(&mut f, EntryKind::Prefix, 0, "L", Scope::HandWritten).unwrap();
    assert_eq!(f.features.prefixes[0].name, "L");
}

#[test]
fn a_feature_rename_follows_into_aalt_and_a_prefix_rename_into_the_lookup_it_defines() {
    let shared = "lookup Shared useExtension {\n  sub a by b;\n} Shared;\nfeature test { lookup Shared; } test;";
    let mut f = font(
        vec![entry("Shared", shared)],
        vec![],
        vec![entry("aalt", "feature smcp;\nfeature salt;"), entry("smcp", "sub a' lookup Shared b;\nsub smcp by feature;")],
    );
    let r = rename_entry(&mut f, EntryKind::Feature, 1, "c2sc", Scope::HandWritten).unwrap();
    assert_eq!(f.features.features[0].code, "feature c2sc;\nfeature salt;");
    assert_eq!(f.features.features[1], entry("c2sc", "sub a' lookup Shared b;\nsub smcp by feature;"));
    assert_eq!(uses(&r.updated), [("smcp", "feature `aalt`, line 1")]);

    let r = rename_entry(&mut f, EntryKind::Prefix, 0, "Common", Scope::HandWritten).unwrap();
    assert_eq!(f.features.prefixes[0].code, shared.replace("Shared", "Common"));
    assert_eq!(f.features.features[1].code, "sub a' lookup Common b;\nsub smcp by feature;");
    assert_eq!(uses(&r.updated), [("Shared", "prefix `Shared`, lines 1, 3, 4"), ("Shared", "feature `c2sc`, line 1")]);

    // A prefix may be called what a lookup may not.
    let r = rename_entry(&mut f, EntryKind::Prefix, 0, "Common lookups", Scope::HandWritten).unwrap();
    assert_eq!(f.features.prefixes[0], entry("Common lookups", &shared.replace("Shared", "Common")));
    assert_eq!(uses(&r.still_used), [("Common", "prefix `Common`"), ("Common", "feature `c2sc`")]);

    // A block of the old tag in an entry keeps the feature, so its references stay.
    let mut f = font(vec![entry("P", "feature smcp { sub a by b; } smcp;")], vec![], vec![entry("aalt", "feature smcp;"), entry("smcp", "")]);
    let r = rename_entry(&mut f, EntryKind::Feature, 1, "c2sc", Scope::HandWritten).unwrap();
    assert_eq!(f.features.features[0].code, "feature smcp;");
    assert_eq!(uses(&r.still_used), [("smcp", "feature `aalt`, line 1")]);
}

#[test]
fn a_number_rename_reaches_names_and_expressions_but_no_property() {
    let code = "pos A $pad;\npos B ${ pad*2 - pad2 };\npos pad ${pad:width + pad};\n# $pad\npos C $pad2;";
    let mut f = font(vec![], vec![], vec![entry("kern", code)]);
    let r = number(&mut f, "pad", "gap");
    assert_eq!(f.features.features[0].code, "pos A $gap;\npos B ${ gap*2 - pad2 };\npos pad ${pad:width + gap};\n# $pad\npos C $pad2;");
    assert_eq!(uses(&r.updated), [("pad", "feature `kern`, lines 1, 2, 3")]);

    // In a glyph's token `width` is the glyph's, so the number cannot be read there by that name.
    let r = number(&mut f, "gap", "width");
    assert_eq!(f.features.features[0].code, "pos A $width;\npos B ${ width*2 - pad2 };\npos pad ${pad:width + gap};\n# $pad\npos C $pad2;");
    assert_eq!(uses(&r.still_used), [("gap", "feature `kern`")]);
    // No token reads a setting.
    let r = number(&mut f, "pad2", ".pad");
    assert!(r.updated.is_empty());
    assert_eq!(uses(&r.still_used), [("pad2", "feature `kern`")]);
    // `width` in a glyph's token is no use of the number.
    let r = number(&mut f, "width", "w");
    assert_eq!(f.features.features[0].code, "pos A $w;\npos B ${ w*2 - pad2 };\npos pad ${pad:width + gap};\n# $pad\npos C $pad2;");
    assert_eq!(uses(&r.updated), [("width", "feature `kern`, lines 1, 2")]);
}

#[test]
fn code_past_the_size_limit_refuses_the_rename() {
    let big = format!("sub a by b;{}", " ".repeat(MAX_ENTRY_BYTES));
    let mut f = font(vec![], vec![], vec![entry("ss01", "sub a by c;"), entry("ss02", &big)]);
    let before = f.clone();
    let e = glyphs(&mut f, &[("a", "x")], Scope::HandWritten).unwrap_err();
    assert!(e.contains("feature `ss02`"), "{e}");
    assert_eq!(f, before, "nothing is rewritten");
    let r = glyphs(&mut f, &[("a", "x")], Scope::All).unwrap();
    assert_eq!(f.features.features[0].code, "sub x by c;");
    assert_eq!(uses(&r.still_used), [("a", "feature `ss02`")]);

    // Code that fits until the longer names are in.
    let full = format!("a{}", " ".repeat(MAX_ENTRY_BYTES - 1));
    let mut f = font(vec![], vec![entry("Full", &full)], vec![]);
    assert!(glyphs(&mut f, &[("a", "a.alt")], Scope::HandWritten).unwrap_err().contains("class `Full`"));
    assert_eq!(f.features.classes[0].code, full);
}

#[test]
fn a_masters_own_feature_file_follows_and_still_counts() {
    let default = "@Up = [A B];\nfeature ss01 { sub @Up by C; } ss01;";
    let mut f = font(vec![entry("", default)], vec![], vec![]);
    let own = "@Up = [A];\nfeature ss01 { sub @Up by C; } ss01;";
    let pair = vec![Value::String(default.into()), Value::String(own.into())];
    let mut bold = Master { id: "m1".into(), name: "Bold".into(), ..Master::default() };
    bold.extra.push(Family::Ufo, UFO_FEATURES, Value::Array(Array { items: pair, ..Default::default() }));
    Arc::make_mut(&mut f.masters).push(bold);
    let r = glyphs(&mut f, &[("A", "A.alt")], Scope::HandWritten).unwrap();
    let master = f.masters.last().unwrap();
    assert_eq!(master_code(&f, master), MasterCode::Own("@Up = [A.alt];\nfeature ss01 { sub @Up by C; } ss01;"));
    assert_eq!(uses(&r.updated)[1], ("A", "the features.fea of master `Bold`, line 1"));
}

#[test]
fn a_new_label_for_a_prefix_without_a_lookup_leaves_a_masters_own_file_counting() {
    for scope in [Scope::HandWritten, Scope::Nothing] {
        let mut f = font(vec![entry("Languagesystems", "languagesystem DFLT dflt;")], vec![], vec![]);
        let shared = glyphcraft_model::feature_text::write(&f.features);
        let own = "languagesystem latn dflt;";
        let pair = vec![Value::String(shared.into()), Value::String(own.into())];
        let mut bold = Master { id: "m1".into(), name: "Bold".into(), ..Master::default() };
        bold.extra.push(Family::Ufo, UFO_FEATURES, Value::Array(Array { items: pair, ..Default::default() }));
        Arc::make_mut(&mut f.masters).push(bold);
        rename_entry(&mut f, EntryKind::Prefix, 0, "Scripts", scope).unwrap();
        assert_eq!(master_code(&f, f.masters.last().unwrap()), MasterCode::Own(own), "{scope:?}");
    }
}

#[test]
fn instance_parameters_that_use_the_old_name_are_reported() {
    let mut f = font(vec![], vec![entry("Up", "A"), entry("Low", "a")], vec![]);
    let param = |name: &str, value: &str| Param::new(name, Value::String(value.into()));
    let params = vec![
        param("Replace Class", "@Up; A B"),
        param("Add Feature", "ss01; sub @Up by C;"),
        param("Remove Classes", "Low"),
        param("Add Class", "Up2; A"),
    ];
    Arc::make_mut(&mut f.instances).push(Instance { name: "Bold".into(), params: Params(params), ..Instance::default() });
    let r = rename_entry(&mut f, EntryKind::Class, 0, "Caps", Scope::HandWritten).unwrap();
    assert_eq!(uses(&r.still_used), [("Up", "parameter `Replace Class` of instance `Bold`"), ("Up", "parameter `Add Feature` of instance `Bold`")]);
}

#[test]
fn places_list_a_limited_number_of_lines() {
    let code = "sub a by b;\n".repeat(MAX_LISTED_LINES + 3);
    let mut f = font(vec![], vec![], vec![entry("ss01", &code)]);
    let r = glyphs(&mut f, &[("a", "x")], Scope::HandWritten).unwrap();
    assert!(r.updated[0].place.ends_with(", 19, 20 and 3 more"), "{}", r.updated[0].place);
}
