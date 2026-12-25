//! Behaviour tests of the syntax extensions: each lowering compiles to the tables its standard
//! spelling gives, and offsets map back to the written code.

use glyphcraft_fea::{CompileRequest, Compiled, GlyphOrder, Tag, VirtualFiles};
use read_fonts::tables::gsub::Gsub;
use read_fonts::{FontData, FontRead};

use super::{FileState, TopLevel, lower, lower_after, top_level};

const GLYPHS: &[&str] = &[
    ".notdef",
    "a",
    "b",
    "c",
    "d",
    "e",
    "f",
    "i",
    "idotaccent",
    "A",
    "Alpha",
    "tonos",
    "acutecomb",
    "acutecomb.case",
    "gravecomb",
    "gravecomb.case",
];

fn static_text(code: &str) -> String {
    lower(code, false).unwrap().0
}

fn compile(code: &str) -> Compiled {
    let files = VirtualFiles::new("features.fea", code).unwrap();
    let order = GlyphOrder::new(GLYPHS.iter().map(|g| g.to_string()).collect()).unwrap();
    glyphcraft_fea::compile(&CompileRequest::new(&files, &order)).unwrap_or_else(|d| panic!("{code}\n{d:?}"))
}

fn gsub(code: &str) -> Vec<u8> {
    compile(code).gsub.unwrap()
}

/// Lowers `written` for a static target and compiles it: the same `GSUB` as `standard`.
fn same_gsub(written: &str, standard: &str) {
    let lowered = static_text(written);
    assert_eq!(gsub(&lowered), gsub(standard), "lowered:\n{lowered}");
}

/// The lookup indices of feature `tag`, and the number of lookups.
fn feature_lookups(gsub: &[u8], tag: &[u8; 4]) -> (Vec<u16>, u16) {
    let table = Gsub::read(FontData::new(gsub)).unwrap();
    let list = table.feature_list().unwrap();
    let mut indices: Vec<u16> = list
        .feature_records()
        .iter()
        .filter(|r| r.feature_tag() == read_fonts::types::Tag::new(tag))
        .flat_map(|r| r.feature(list.offset_data()).unwrap().lookup_list_indices().iter().map(|i| i.get()).collect::<Vec<_>>())
        .collect();
    indices.sort_unstable();
    indices.dedup();
    (indices, table.lookup_list().unwrap().lookup_count())
}

fn messages(code: &str, variable: bool) -> Vec<String> {
    lower(code, variable).unwrap_err().into_iter().map(|d| d.message).collect()
}

#[test]
fn code_without_extensions_is_unchanged_with_an_identity_map() {
    let code = "languagesystem DFLT dflt;\n@A = [a b];\nfeature liga { sub f i by c; # a comment with { and ;\n} liga;\ninclude(dir/x;y.fea);";
    let (text, map) = lower(code, false).unwrap();
    assert_eq!(text, code);
    assert!(map.is_identity());
}

#[test]
fn feature_code_delete_and_its_short_form_lower_to_sub_by_null() {
    // featureCode.delete, featureCode.deleteLowering
    let written = "feature ccmp {\n  delete tonos;\n  del acutecomb;\n} ccmp;";
    assert_eq!(static_text(written), "feature ccmp {\n  sub tonos by NULL;\n  sub acutecomb by NULL;\n} ccmp;");
    same_gsub(written, "feature ccmp { sub tonos by NULL; sub acutecomb by NULL; } ccmp;");
}

#[test]
fn feature_code_delete_contextual_keeps_the_context() {
    // featureCode.deleteContextual
    let written = "feature ccmp { delete tonos' Alpha; } ccmp;";
    assert_eq!(static_text(written), "feature ccmp { sub tonos' Alpha by NULL; } ccmp;");
    same_gsub(written, "feature ccmp { sub tonos' Alpha by NULL; } ccmp;");
}

#[test]
fn delete_without_a_glyph_is_an_error_at_the_keyword() {
    let code = "feature ccmp { delete; } ccmp;";
    let errors = lower(code, false).unwrap_err();
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].span, 15..21);
    assert!(errors[0].file.is_empty());
}

#[test]
fn a_glyph_named_like_a_keyword_is_not_rewritten() {
    let code = "@delete = [a b];\nfeature ccmp { sub a by del; } ccmp;\nlookup del { sub b by c; } del;";
    assert_eq!(static_text(code), code);
}

#[test]
fn feature_code_standalone_lookup_keeps_its_place_and_stays_out_of_the_feature() {
    // featureCode.standaloneLookup, featureCode.standaloneLowering
    let written = "feature ccmp {\n  sub a by b;\n  standalone lookup demo {\n    sub acutecomb by acutecomb.case;\n  } demo;\n  sub A acutecomb' lookup demo;\n} ccmp;";
    let lowered = static_text(written);
    assert_eq!(
        lowered,
        "feature ccmp {\n  sub a by b;\n  } ccmp;\nlookup demo {\n    sub acutecomb by acutecomb.case;\n  } demo;\nfeature ccmp {\n  sub A acutecomb' lookup demo;\n} ccmp;"
    );
    let table = gsub(&lowered);
    // Lookups in file order: a → b, demo, the contextual rule. The feature skips demo.
    assert_eq!(feature_lookups(&table, b"ccmp"), (vec![0, 2], 3));
    assert_eq!(
        table,
        gsub(
            "feature ccmp { sub a by b; } ccmp;\nlookup demo { sub acutecomb by acutecomb.case; } demo;\nfeature ccmp { sub A acutecomb' lookup demo; } ccmp;"
        )
    );
}

#[test]
fn feature_code_standalone_lowering_repeats_script_language_and_lookupflag() {
    // featureCode.standaloneLowering
    let written = "languagesystem DFLT dflt;\nlanguagesystem latn dflt;\nfeature locl {\nscript latn;\nlanguage TRK;\nlookupflag IgnoreMarks;\nsub i by idotaccent;\nstandalone lookup x useExtension {\nsub a by b;\n};\nsub i' lookup x a;\n} locl;";
    let lowered = static_text(written);
    assert_eq!(
        lowered,
        "languagesystem DFLT dflt;\nlanguagesystem latn dflt;\nfeature locl {\nscript latn;\nlanguage TRK;\nlookupflag IgnoreMarks;\nsub i by idotaccent;\n} locl;\nlookup x useExtension { lookupflag IgnoreMarks;\nsub a by b;\n} x;\nfeature locl { script latn; language TRK; lookupflag IgnoreMarks;\nsub i' lookup x a;\n} locl;"
    );
    let compiled = compile(&lowered);
    let locl = compiled.features.iter().find(|f| f.tag == Tag::new(b"locl")).unwrap();
    assert!(locl.language_systems.contains(&(Tag::new(b"latn"), Tag::new(b"TRK "))), "{:?}", locl.language_systems);
    assert_eq!(feature_lookups(compiled.gsub.as_deref().unwrap(), b"locl"), (vec![0, 2], 3));
}

#[test]
fn a_script_statement_resets_the_flags_the_split_repeats() {
    let written = "feature ccmp { lookupflag IgnoreMarks; script latn; standalone lookup x { sub a by b; } x; } ccmp;";
    let lowered = static_text(written);
    assert!(lowered.contains("lookup x { sub a by b; } x;"), "{lowered}");
    assert!(lowered.ends_with("feature ccmp { script latn; } ccmp;"), "{lowered}");
}

/// The flags of each lookup.
fn lookup_flags(gsub: &[u8]) -> Vec<u16> {
    let at = |i: usize| u16::from_be_bytes([gsub[i], gsub[i + 1]]);
    let list = usize::from(at(8));
    (0..usize::from(at(list))).map(|i| at(list + usize::from(at(list + 2 + 2 * i)) + 2)).collect()
}

#[test]
fn the_flags_in_force_before_a_standalone_lookup_hold_in_it_and_after_it() {
    let systems = ["", "languagesystem latn dflt;", "languagesystem latn dflt; languagesystem cyrl dflt;", "languagesystem latn DEU;"];
    let statements = ["", "lookupflag IgnoreMarks;", "script latn;", "script cyrl;", "language DEU;"];
    let mut bodies = vec![
        "language dflt; lookupflag IgnoreMarks; script latn;".to_string(),
        "lookupflag IgnoreMarks; lookupflag; script latn;".to_string(),
        "script latn; lookup k { lookupflag IgnoreMarks; sub b by a; script latn; sub d by a; } k;".to_string(),
        "lookup k { sub b by a; script latn; lookupflag IgnoreMarks; sub d by a; } k; script latn;".to_string(),
    ];
    for a in statements {
        for b in statements {
            bodies.extend(["", "script latn;"].iter().map(|c| format!("{a} {b} {c}")));
        }
    }
    // With the language behind the lookup it is moved before the feature block, which stays whole.
    for behind in ["sub e by f;", "sub e by f; language TRK; sub a by c;"] {
        for system in systems {
            for body in &bodies {
                let written = format!("{system} feature ccmp {{ {body} sub a by b; standalone lookup x {{ sub c by d; }} x; {behind} }} ccmp;");
                let lowered = static_text(&written);
                // In the feature, a lookup block has the flags in force too.
                let mut want = lookup_flags(&gsub(&written.replace("standalone ", "")));
                if lowered.find("lookup x") < lowered.find("feature ccmp") {
                    let x = want.remove(want.len() - behind.matches("sub").count() - 1);
                    want.insert(0, x);
                }
                assert_eq!(lookup_flags(&gsub(&lowered)), want, "{written}\n{lowered}");
            }
        }
    }
}

#[test]
fn a_feature_block_starts_in_the_first_language_system_of_the_texts_before_it() {
    let feature = "feature ccmp { lookupflag IgnoreMarks; script latn; standalone lookup x { sub a by b; } x; } ccmp;";
    let reopened = |systems: &[&str]| {
        let mut state = FileState::default();
        for text in systems {
            lower_after(text, false, &mut state).unwrap();
        }
        lower_after(feature, false, &mut state).unwrap().0.contains("script latn; lookupflag IgnoreMarks;")
    };
    assert!(reopened(&["languagesystem thai dflt;", "languagesystem latn dflt;"]));
    assert!(!reopened(&["languagesystem latn dflt;", "languagesystem latn DEU;"]));
    assert!(reopened(&["languagesystem \"latn\" \"dflt\";"]));
    assert!(!reopened(&["languagesystem latn dflt;", "languagesystem DFLT dflt;"]));
    // A block has the systems declared before it only.
    assert!(!reopened(&[]));
}

#[test]
fn a_class_defined_under_several_languages_is_defined_once() {
    let written = "feature locl { script latn; language DEU NLD; @x = [a b]; lookup n { @y = [c]; sub @y by d; } n; sub @x by c; } locl;";
    let lowered = static_text(written);
    assert_eq!((lowered.matches("@x = [a b];").count(), lowered.matches("@y = [c];").count()), (1, 1), "{lowered}");
    assert_eq!(lowered.matches("sub @x by c;").count(), 2, "{lowered}");
    assert_eq!(lowered.matches("lookup n;").count(), 1, "{lowered}");
}

#[test]
fn the_top_level_of_a_prefix_is_read_without_comments_and_nested_statements() {
    let code = "# feature dlig { } dlig;\nlanguagesystem DFLT dflt;\nfeature liga useExtension { sub a by b; } liga;\nfeature kern;\nlookup x { sub a by b; } x;\ntable name { nameid 1 \"feature smcp { }\"; } name;";
    let found = top_level(code);
    assert_eq!(found.features.iter().map(String::as_str).collect::<Vec<_>>(), ["liga"]);
    assert!(found.languagesystem && !top_level("lookup x { sub languagesystem by b; } x;").languagesystem);
    assert_eq!(top_level("feature"), TopLevel::default());
}

#[test]
fn feature_code_standalone_redundant_outside_a_feature() {
    // featureCode.standaloneRedundant
    let written = "standalone lookup demo { sub a by b; } demo;\nfeature ccmp { sub c' lookup demo; } ccmp;";
    let lowered = static_text(written);
    assert_eq!(lowered, "lookup demo { sub a by b; } demo;\nfeature ccmp { sub c' lookup demo; } ccmp;");
    same_gsub(written, &lowered);
}

#[test]
fn standalone_must_introduce_a_lookup_block() {
    assert_eq!(messages("feature ccmp { standalone sub a by b; } ccmp;", false).len(), 1);
    assert_eq!(messages("feature ccmp { standalone lookup demo; } ccmp;", false).len(), 1);
    assert_eq!(messages("table GDEF { standalone lookup x { sub a by b; } x; } GDEF;", false).len(), 1);
}

#[test]
fn feature_code_optional_lookup_end_name() {
    // featureCode.optionalLookupEndName
    let written = "lookup one { sub a by b; };\nfeature liga { lookup two { sub c by d; } ; } liga;";
    let lowered = static_text(written);
    assert_eq!(lowered, "lookup one { sub a by b; } one;\nfeature liga { lookup two { sub c by d; } two ; } liga;");
    same_gsub(written, "lookup one { sub a by b; } one;\nfeature liga { lookup two { sub c by d; } two; } liga;");
}

#[test]
fn feature_code_multiple_languages_pass_through_and_apply_to_each() {
    // featureCode.multipleLanguages, featureCode.multipleLanguagesCompiler
    let written = "languagesystem latn dflt;\nfeature locl {\nscript latn;\nlanguage AZE CRT TRK;\nsub i by idotaccent;\n} locl;";
    // The compiler reads one tag per statement: each language gets the statement and the rules.
    let (text, map) = lower(written, false).unwrap();
    assert_eq!(
        text,
        "languagesystem latn dflt;\nfeature locl {\nscript latn;\nlanguage AZE;\nsub i by idotaccent;\n\nlanguage CRT;\nsub i by idotaccent;\n\nlanguage TRK;\nsub i by idotaccent;\n} locl;"
    );
    let rule = text.find("sub i").unwrap();
    assert_eq!(map.source_range(rule..rule + 5), written.find("sub i").unwrap()..written.find("sub i").unwrap() + 5);
    // A named lookup is written once and referred to by the other languages.
    let named = "feature locl {\nscript latn;\nlanguage AZE TRK exclude_dflt;\nlookup dotted {\n  sub i by idotaccent;\n} dotted;\nsub a by b;\nscript cyrl;\nsub c by d;\n} locl;";
    assert_eq!(
        static_text(named),
        "feature locl {\nscript latn;\nlanguage AZE exclude_dflt;\nlookup dotted {\n  sub i by idotaccent;\n} dotted;\nsub a by b;\n\nlanguage TRK exclude_dflt;\nlookup dotted;\nsub a by b;\nscript cyrl;\nsub c by d;\n} locl;"
    );
    let compiled = compile(&text);
    // Each language has its own copy of the rules, so its own locl record.
    let systems: Vec<(Tag, Tag)> = compiled.features.iter().filter(|f| f.tag == Tag::new(b"locl")).flat_map(|f| f.language_systems.clone()).collect();
    for lang in [b"AZE ", b"CRT ", b"TRK "] {
        assert!(systems.contains(&(Tag::new(b"latn"), Tag::new(lang))), "{lang:?}: {systems:?}");
    }
}

#[test]
fn feature_code_multiple_substitution_classes_pair_members_by_position() {
    // featureCode.multipleSubstitutionClasses
    let written = "@Sym = [a b];\n@SymL = [c d];\n@SymR = [e f];\nfeature ccmp { sub @Sym by @SymL @SymR; } ccmp;";
    assert_eq!(static_text(written), written);
    same_gsub(written, "feature ccmp { sub a by c e; sub b by d f; } ccmp;");
    let contextual = "@Sym = [a b];\n@SymL = [c d];\n@SymR = [e f];\nfeature ccmp { sub A @Sym' A by @SymL @SymR; } ccmp;";
    assert_eq!(static_text(contextual), contextual);
    assert!(compile(contextual).gsub.is_some());
}

#[test]
fn feature_code_multiple_substitution_singletons_repeat() {
    // featureCode.multipleSubstitutionSingletons
    let named = "@Sym = [a b];\n@SymL = [c d];\n@One = [e];\nfeature ccmp { sub @Sym by @SymL @One; } ccmp;";
    assert_eq!(static_text(named), "@Sym = [a b];\n@SymL = [c d];\n@One = [e];\nfeature ccmp { sub @Sym by @SymL e; } ccmp;");
    same_gsub(named, "feature ccmp { sub a by c e; sub b by d e; } ccmp;");
    let inline = "@Sym = [a b];\n@SymL = [c d];\nfeature ccmp { sub @Sym by [ e ] @SymL; } ccmp;";
    assert_eq!(static_text(inline), "@Sym = [a b];\n@SymL = [c d];\nfeature ccmp { sub @Sym by e @SymL; } ccmp;");
    same_gsub(inline, "feature ccmp { sub a by e c; sub b by e d; } ccmp;");
    // A single substitution keeps its class.
    let single = "feature ccmp { sub [a] by [b]; } ccmp;";
    assert_eq!(static_text(single), single);
}

#[test]
fn feature_code_lookupflag_replaces_the_previous_flags() {
    // featureCode.lookupflagReplaces
    let written = "feature liga { lookupflag IgnoreMarks; sub a by b; lookupflag RightToLeft; sub c by d; } liga;";
    assert_eq!(static_text(written), written);
    same_gsub(written, "feature liga { lookupflag IgnoreMarks; sub a by b; lookupflag 1; sub c by d; } liga;");
}

#[test]
fn feature_code_empty_lookupflag_clears_all_flags() {
    // featureCode.emptyLookupflag
    let written = "feature liga { lookupflag IgnoreMarks; sub a by b; lookupflag; sub c by d; } liga;";
    assert_eq!(static_text(written), "feature liga { lookupflag IgnoreMarks; sub a by b; lookupflag 0; sub c by d; } liga;");
    same_gsub(written, "feature liga { lookupflag IgnoreMarks; sub a by b; lookupflag 0; sub c by d; } liga;");
}

#[test]
fn ifdef_variable_blocks_are_kept_for_the_target_they_name() {
    // featureCode.ifdefVariable, featureCode.ifndefVariable (static and variable halves)
    let code = "feature ss01 {\n#ifdef VARIABLE\nsub a by b;\n#endif\n#ifndef VARIABLE\nsub a by c;\n#endif\n} ss01;";
    assert_eq!(lower(code, false).unwrap().0, "feature ss01 {\n\n#ifndef VARIABLE\nsub a by c;\n#endif\n} ss01;");
    assert_eq!(lower(code, true).unwrap().0, "feature ss01 {\n#ifdef VARIABLE\nsub a by b;\n#endif\n\n} ss01;");
    same_gsub(code, "feature ss01 { sub a by c; } ss01;");
}

#[test]
fn an_unterminated_block_ends_with_its_enclosing_block() {
    let code = "feature ss01 {\n#ifndef VARIABLE\nsub a by c;\n} ss01;\nfeature ss02 { sub b by d; } ss02;";
    assert_eq!(lower(code, true).unwrap().0, "feature ss01 {\n} ss01;\nfeature ss02 { sub b by d; } ss02;");
    assert_eq!(lower(code, false).unwrap().0, code);
}

#[test]
fn other_directives_are_errors_at_the_directive() {
    let code = "#ifdef BOLD\nsub a by b;\n#endif";
    let errors = lower(code, false).unwrap_err();
    assert_eq!(errors.first().map(|e| e.span.clone()), Some(0..11));
    assert_eq!(messages("#ifdef VARIABLE\n#else\n#endif", true).len(), 1);
    assert_eq!(messages("#ifndef VARIABLE\n#ifdef VARIABLE\n#endif\n#endif", false).len(), 2);
    assert_eq!(messages("sub a by b;\n#endif", false).len(), 1);
    // A comment that only starts with the same letters is a comment.
    assert!(lower("# ifdef is not a directive\n#ifdefault\n#endiff", false).is_ok());
}

#[test]
fn offsets_of_the_lowered_text_map_back_to_the_written_code() {
    let code = "#ifdef VARIABLE\nsub x by y;\n#endif\nfeature ccmp {\n  delete tonos;\n  standalone lookup demo { sub a by b; };\n  lookupflag;\n  sub A tonos' lookup demo;\n} ccmp;";
    let (text, map) = lower(code, false).unwrap();
    for needle in ["feature ccmp", "tonos", "sub a by b", "lookupflag", "sub A tonos'", "\n} ccmp;"] {
        let out = text.find(needle).unwrap();
        let input = code.find(needle).unwrap();
        assert_eq!(map.source_offset(out), input, "{needle}");
    }
    // Inserted text points at the code it stands for.
    let null = text.find("NULL").unwrap();
    assert_eq!(map.source_offset(null), code.find("tonos;").unwrap() + "tonos".len());
}

#[test]
fn nesting_is_capped_without_recursion() {
    let deep = format!("feature ccmp {{ sub a by {}b; }} ccmp;", "[".repeat(200));
    let errors = lower(&deep, false).unwrap_err();
    assert_eq!(errors.len(), 1);
    let flat = format!("@A = [{}];", "[]".repeat(10_000));
    assert!(lower(&flat, false).is_ok());
}

#[test]
fn many_standalone_lookups_in_a_long_named_feature_stop_at_the_size_cap() {
    let tag = "x".repeat(1 << 20);
    let mut code = format!("feature {tag} {{ lookupflag {tag}; ");
    for i in 0..20 {
        code.push_str(&format!("standalone lookup l{i} {{ sub a by b; }} l{i}; "));
    }
    code.push_str(&format!("}} {tag};"));
    let errors = lower(&code, false).unwrap_err();
    assert!(errors.iter().any(|e| e.message.contains("grows past")), "{errors:?}");
}

#[test]
fn the_text_of_an_anonymous_block_is_not_read_as_code() {
    let code = "anon sbit {\n delete { \"x #ifdef OTHER\n} sbit;\nfeature ccmp { delete a; } ccmp;";
    let want = code.replace("delete a;", "sub a by NULL;");
    assert_eq!(static_text(code), want);
}

/// The lookup indices of feature `tag` for `language` of the script `latn`.
fn latin_lookups(gsub: &[u8], tag: &[u8; 4], language: &[u8; 4]) -> Vec<u16> {
    use read_fonts::types::Tag;
    let table = Gsub::read(FontData::new(gsub)).unwrap();
    let scripts = table.script_list().unwrap();
    let record = scripts.script_records().iter().find(|r| r.script_tag() == Tag::new(b"latn")).unwrap();
    let script = record.script(scripts.offset_data()).unwrap();
    let language = script.lang_sys_records().iter().find(|r| r.lang_sys_tag() == Tag::new(language)).unwrap();
    let system = language.lang_sys(script.offset_data()).unwrap();
    let features = table.feature_list().unwrap();
    let mut out = Vec::new();
    for index in system.feature_indices() {
        let record = features.feature_records().get(usize::from(index.get())).unwrap();
        if record.feature_tag() == Tag::new(tag) {
            out.extend(record.feature(features.offset_data()).unwrap().lookup_list_indices().iter().map(|i| i.get()));
        }
    }
    out
}

#[test]
fn a_language_after_a_standalone_lookup_keeps_the_rules_before_it() {
    // featureCode.standaloneLowering: splitting the block would leave `a` by `b` out of German.
    let written = "languagesystem DFLT dflt;\nlanguagesystem latn dflt;\nfeature ccmp {\nscript latn;\nsub a by b;\nstandalone lookup x {\ndelete c;\n};\nsub d' lookup x c;\nlanguage DEU;\nsub e by f;\n} ccmp;";
    let (lowered, map) = lower(written, false).unwrap();
    assert_eq!(
        lowered,
        "languagesystem DFLT dflt;\nlanguagesystem latn dflt;\nlookup x {\nsub c by NULL;\n} x;\nfeature ccmp {\nscript latn;\nsub a by b;\nlookup gcLookupBreak0 { } gcLookupBreak0; \nsub d' lookup x c;\nlanguage DEU;\nsub e by f;\n} ccmp;"
    );
    assert_eq!(latin_lookups(&gsub(&lowered), b"ccmp", b"DEU ").len(), 3);
    for needle in ["feature ccmp", "sub a by b", "sub d'", "sub e by f"] {
        assert_eq!(map.source_offset(lowered.find(needle).unwrap()), written.find(needle).unwrap(), "{needle}");
    }
    assert_eq!(map.source_offset(lowered.find("c by NULL").unwrap()), written.find("c;\n}").unwrap());
    // Flags the lookup sets stay in effect after it, as they do after any lookup in a feature.
    let flags =
        static_text("feature ccmp { standalone lookup x { lookupflag IgnoreMarks; sub a by b; } x; sub c by d; language DEU; sub e by f; } ccmp;");
    assert_eq!(
        flags,
        "lookup x { lookupflag IgnoreMarks; sub a by b; } x;\nfeature ccmp {  lookupflag IgnoreMarks; sub c by d; language DEU; sub e by f; } ccmp;"
    );
}

#[test]
fn a_condition_covers_the_rules_after_a_standalone_lookup_too() {
    let written = "feature ccmp { condition 600 < wght; sub a by b; standalone lookup x { sub c by d; } x; sub e' lookup x c; } ccmp;";
    assert_eq!(
        lower(written, true).unwrap().0,
        "lookup x { sub c by d; } x;\nfeature ccmp { condition 600 < wght; sub a by b; lookup gcLookupBreak0 { } gcLookupBreak0;  sub e' lookup x c; } ccmp;"
    );
}

#[test]
fn languages_written_out_repeat_the_rules_of_a_condition() {
    let written = "feature locl { language A B; sub a by b; condition 600 < wght; sub c by d; } locl;";
    for variable in [false, true] {
        assert_eq!(
            lower(written, variable).unwrap().0,
            "feature locl { language A; sub a by b; condition 600 < wght; sub c by d; \ncondition;\nlanguage B; sub a by b; condition 600 < wght; sub c by d; \ncondition 600 < wght;} locl;"
        );
    }
}

/// The flags of the lookups `ccmp` has for a language, in the order they apply in.
fn latin_flags(code: &str, language: &[u8; 4]) -> Vec<u16> {
    let table = gsub(code);
    let flags = lookup_flags(&table);
    let mut lookups = latin_lookups(&table, b"ccmp", language);
    lookups.sort_unstable();
    lookups.into_iter().map(|i| flags[usize::from(i)]).collect()
}

#[test]
fn a_repeated_rule_has_the_flags_it_has_for_the_first_language() {
    // `lookupflag` with other flags in each place, so that a flag from the wrong place shows.
    let before = ["", "lookupflag IgnoreMarks;", "lookup k { lookupflag IgnoreMarks; sub f by a; } k;"];
    let parts = [
        "sub a by b;",
        "lookupflag RightToLeft;",
        "lookupflag 0;",
        "lookup n { lookupflag IgnoreLigatures; sub c by d; } n;",
        "lookup n { sub c by d; } n;",
        // The compiler allows other flags in a named lookup only behind its last rule.
        "lookup n { sub c by d; lookupflag IgnoreBaseGlyphs; } n;",
    ];
    for before in before {
        for (i, first) in parts.iter().enumerate() {
            for second in parts.iter().skip(if i > 2 { 0 } else { i + 1 }).filter(|p| i < 3 || !p.starts_with("lookup n")) {
                for flags in ["", "lookupflag RightToLeft;", "lookupflag 0;"] {
                    let body = format!("{first} {second} sub i by a; {flags} sub A by a;");
                    let code = |tags: &str| {
                        static_text(&format!(
                            "languagesystem latn dflt; feature ccmp {{ script latn; {before} language {tags} exclude_dflt; {body} }} ccmp;"
                        ))
                    };
                    let (alone, repeated) = (code("AZE"), code("AZE CRT TRK"));
                    let want = latin_flags(&alone, b"AZE ");
                    for language in [b"AZE ", b"CRT ", b"TRK "] {
                        assert_eq!(latin_flags(&repeated, language), want, "{repeated}");
                    }
                }
            }
        }
    }
}

/// What the lookups `ccmp` has for a language make of `glyph` (all single substitutions), in order.
fn latin_result(code: &str, language: &[u8; 4], glyph: &str) -> String {
    use read_fonts::tables::gsub::{SingleSubst, SubstitutionSubtables};
    let table = gsub(code);
    let mut lookups = latin_lookups(&table, b"ccmp", language);
    lookups.sort_unstable();
    let gsub = Gsub::read(FontData::new(&table)).unwrap();
    let list = gsub.lookup_list().unwrap();
    let mut id = GLYPHS.iter().position(|g| *g == glyph).unwrap() as u16;
    for index in lookups {
        let SubstitutionSubtables::Single(tables) = list.lookups().get(usize::from(index)).unwrap().subtables().unwrap() else { panic!("{code}") };
        let new = tables.iter().find_map(|table| match table.unwrap() {
            SingleSubst::Format1(t) => {
                t.coverage().unwrap().get(read_fonts::types::GlyphId16::new(id)).map(|_| id.wrapping_add_signed(t.delta_glyph_id()))
            }
            SingleSubst::Format2(t) => {
                t.coverage().unwrap().get(read_fonts::types::GlyphId16::new(id)).map(|i| t.substitute_glyph_ids()[usize::from(i)].get().to_u16())
            }
        });
        id = new.unwrap_or(id);
    }
    GLYPHS[usize::from(id)].to_string()
}

/// `code` lowered for the static font at a weight.
fn at_weight(code: &str, weight: f64) -> String {
    use crate::fea_variable::{FeatureAxes, FeatureAxis, LowerTarget, lower_variable_syntax};
    let range = glyphcraft_model::AxisRange { minimum: 400.0, default: 400.0, maximum: 900.0 };
    let axis = FeatureAxis { tag: "wght".into(), name: "Weight".into(), internal: range, external: range, map: Vec::new() };
    let axes = FeatureAxes { axes: vec![axis], masters: Vec::new(), part: None };
    lower_variable_syntax(&static_text(code), &axes, &LowerTarget::Static(vec![weight])).unwrap().text
}

#[test]
fn every_language_of_a_statement_applies_the_lookups_in_the_order_they_are_written() {
    let bodies = [
        "sub a by b; lookup n { sub b by c; } n;",
        "sub b by c; lookup n { sub a by b; } n;",
        "lookup n { sub b by c; } n; sub a by b;",
        "sub a by b; lookup n { sub b by c; } n; sub c by d;",
        // The block ends the lookup before it, also without rules.
        "sub a by b; lookup n { sub e by f; } n; sub b by c;",
        "sub a by b; lookup n { } n; sub b by c;",
        "sub a by b; lookup n { sub e by f; } n; @x = [e]; lookup m { sub i by f; } m; sub b by c;",
        "sub a by b; lookup n { sub b by c; } n; lookup m { sub c by d; } m; sub d by e; lookup n;",
        "sub a by b; lookup n { lookupflag IgnoreMarks; sub b by c; } n; sub c by d;",
        "@x = [a]; sub @x by b; lookup n { @y = [b]; sub @y by c; } n; sub c by d;",
        // Conditions behind the block, around it and before it.
        "sub a by b; lookup n { sub b by c; } n; condition 600 < wght; sub c by d; condition; sub d by e;",
        "sub a by b; condition 600 < wght; lookup n { sub b by c; } n;",
        "condition 600 < wght; sub a by b; condition; lookup n { sub b by c; } n; sub c by d;",
        "condition 600 < wght; lookupflag IgnoreMarks; sub a by b; condition; lookup n { sub b by c; } n; sub c by d;",
    ];
    for body in bodies {
        for weight in [400.0, 700.0] {
            let code = |tags: &str| at_weight(&format!("feature ccmp {{ script latn; language {tags} exclude_dflt; {body} }} ccmp;"), weight);
            let (alone, all) = (code("AZE"), code("AZE CRT TRK"));
            for language in [b"AZE ", b"CRT ", b"TRK "] {
                assert_eq!(latin_flags(&all, language), latin_flags(&alone, b"AZE "), "{body} at {weight}\n{all}");
                for glyph in ["a", "b", "c", "d", "e", "i"] {
                    assert_eq!(latin_result(&all, language, glyph), latin_result(&alone, b"AZE ", glyph), "{glyph}: {body} at {weight}\n{all}");
                }
            }
        }
    }
}

#[test]
fn a_class_defined_again_has_the_same_members_for_every_language() {
    for (before, body) in [
        // Twice behind the statement, and once ahead of it.
        ("", "@x = [a]; sub @x by c; @x = [b]; sub @x by d;"),
        ("@x = [a];", "sub @x by c; @x = [b]; sub @x by d;"),
        // Changed in a named block, and behind it.
        ("@x = [a];", "sub @x by c; lookup n { @x = [b]; sub @x by d; } n; sub i by f; @x = [e]; sub @x by i;"),
        ("", "lookup n { @x = [b]; sub a by b; } n; sub @x by c; @x = [e]; sub @x by i;"),
    ] {
        let code = |tags: &str| static_text(&format!("{before} feature ccmp {{ script latn; language {tags} exclude_dflt; {body} }} ccmp;"));
        let (alone, all) = (code("AZE"), code("AZE CRT TRK"));
        for language in [b"AZE ", b"CRT ", b"TRK "] {
            for glyph in ["a", "b", "e", "i"] {
                assert_eq!(latin_result(&all, language, glyph), latin_result(&alone, b"AZE ", glyph), "{glyph}: {before} {body}\n{all}");
            }
        }
    }
    // Also a class of an earlier text of the file.
    let mut state = FileState::default();
    lower_after("@x = [a];", false, &mut state).unwrap();
    let (text, _) = lower_after("feature ccmp { language AZE CRT; sub @x by c; @x = [b]; sub @x by d; } ccmp;", false, &mut state).unwrap();
    assert!(text.contains("language CRT;\n@x = [a]; sub @x by c; @x = [b]; sub @x by d;"), "{text}");
}

#[test]
fn a_mark_class_under_several_languages_is_defined_once() {
    let text = static_text("feature mark { language AZE CRT; markClass acute <anchor 0 0> @TOP; pos base a <anchor 1 2> mark @TOP; } mark;");
    assert_eq!((text.matches("markClass").count(), text.matches("pos base").count()), (1, 2), "{text}");
}

#[test]
fn a_named_block_behind_other_rules_is_one_lookup_for_every_language() {
    // `liga` names the block too: a copy of it would apply a second time where both features do.
    let lowered = static_text(
        "feature ccmp { script latn; language AZE CRT exclude_dflt; sub a by b; lookup n { sub b by c; } n; } ccmp;\n\
         feature liga { script latn; language CRT exclude_dflt; lookup n; } liga;",
    );
    assert_eq!(
        lowered,
        "feature ccmp { script latn; language AZE exclude_dflt; sub a by b; \nlanguage CRT exclude_dflt; sub a by b; \n\
         language AZE exclude_dflt;\nlookup n { sub b by c; } n; \nlanguage CRT exclude_dflt;\nlookup n; } ccmp;\n\
         feature liga { script latn; language CRT exclude_dflt; lookup n; } liga;"
    );
    let table = gsub(&lowered);
    assert_eq!(latin_lookups(&table, b"ccmp", b"AZE "), [0, 2]);
    assert_eq!(latin_lookups(&table, b"ccmp", b"CRT "), [1, 2]);
    assert_eq!(latin_lookups(&table, b"liga", b"CRT "), [2]);
    // The `language` statements stay outside a condition that only the block is under.
    assert_eq!(
        static_text("feature locl { language A B; sub a by b; condition 600 < wght; lookup n { sub b by c; } n; } locl;"),
        "feature locl { language A; sub a by b; condition 600 < wght; \ncondition;\nlanguage B; sub a by b; condition 600 < wght; \n\
         condition 600 < wght;\ncondition;\nlanguage A;\ncondition 600 < wght;\nlookup n { sub b by c; } n; \n\
         condition;\nlanguage B;\ncondition 600 < wght;\nlookup n; } locl;"
    );
}

#[test]
fn a_standalone_lookup_moved_before_its_feature_still_ends_the_lookup_before_it() {
    let block = "standalone lookup x { sub e by f; } x;";
    let bodies = [
        "sub a by b; {} sub b by c;",
        // Another kind of rule between them, which this weight does not have.
        "sub a by b; {} condition 600 < wght; sub c' d by i; condition; sub b by c;",
        // The same flags in other words.
        "lookupflag 264; sub a by b; {} lookupflag IgnoreMarks; sub b by c;",
        // A `script` statement that changes nothing.
        "sub a by b; {} script latn; sub b by c;",
    ];
    for body in bodies {
        let body = body.replace("{}", block);
        let moved = at_weight(&format!("feature ccmp {{ script latn; {body} language TRK; sub d by e; }} ccmp;"), 400.0);
        assert!(moved.trim_start().starts_with("lookup x") && !moved.contains("standalone"), "{moved}");
        assert_eq!(latin_result(&moved, b"TRK ", "a"), "c", "{moved}");
    }
    // Also in each repeat, under a name of its own.
    let both = static_text(&format!(
        "feature ccmp {{ script latn; language AZE CRT TRK exclude_dflt; sub a by b; {block} sub b by c; language DEU; sub d by e; }} ccmp;"
    ));
    assert_eq!(both.matches("{ } gcLookupBreak").count(), 3, "{both}");
    for language in [b"AZE ", b"CRT ", b"TRK "] {
        assert_eq!(latin_result(&both, language, "a"), "c", "{both}");
    }
    let text = |before: &str| static_text(&format!("feature ccmp {{ {before} {block} sub b by c; language TRK; sub d by e; }} ccmp;"));
    // An included file may have rules.
    assert!(text("include(rules.fea);").contains("gcLookupBreak0"));
    assert!(!text("lookupflag 8; lookup n { sub a by b; } n;").contains("gcLookupBreak"));
    // The names keep clear of the code's own.
    let named = text("sub a by b; lookup gcLookupBreak0 { sub i by f; } gcLookupBreak0;");
    assert!(named.contains("lookup gcLookupBreak_0 { } gcLookupBreak_0;"), "{named}");
}

#[test]
fn a_made_up_block_is_not_named_in_the_debug_table() {
    let lowered =
        static_text("feature ccmp { script latn; sub a by b; standalone lookup x { sub e by f; } x; sub b by c; language TRK; sub d by e; } ccmp;");
    let files = VirtualFiles::new("features.fea", &lowered).unwrap();
    let order = GlyphOrder::new(GLYPHS.iter().map(|g| g.to_string()).collect()).unwrap();
    let compiled = glyphcraft_fea::compile(&CompileRequest { debug_lookups: true, ..CompileRequest::new(&files, &order) }).unwrap();
    let origins = compiled.lookup_debug.unwrap().gsub;
    let names: Vec<_> = origins.iter().map(|origin| origin.name.as_deref()).collect();
    assert_eq!(names, [Some("x"), None, None, None], "{lowered}");
    let place = origins[2].place.as_ref().unwrap();
    let line = lowered.lines().nth(place.line - 1).unwrap();
    assert!(line.get(place.column - 1..).is_some_and(|rest| rest.starts_with("sub b by c;")), "{place:?} in {lowered}");
}

#[test]
fn a_repeat_restores_the_flags_under_the_conditions_they_were_set_under() {
    // (target, code, lowered)
    let cases = [
        (
            false,
            "lookupflag 1; language A B; sub a by b; lookupflag 0; sub c by d;",
            "lookupflag 1; language A; sub a by b; lookupflag 0; sub c by d; \nlanguage B; lookupflag 1; sub a by b; lookupflag 0; sub c by d; ",
        ),
        // A static font may have the rules of the condition or not: with them their flags hold.
        (
            false,
            "condition 600 < wght; lookupflag 1; condition; language A B; lookupflag 2; sub a by b;",
            "condition 600 < wght; lookupflag 1; condition; language A; lookupflag 2; sub a by b; \ncondition;\nlookupflag 0;\ncondition 600 < wght;\nlookupflag 1;\ncondition;\nlanguage B; lookupflag 2; sub a by b; ",
        ),
        // The variable font's code is the same: `fea_variable.rs` says what its blocks cannot.
        (
            true,
            "lookupflag 1; language A B; sub a by b; condition 600 < wght; lookupflag 2; sub c by d; condition; sub e by f;",
            "lookupflag 1; language A; sub a by b; condition 600 < wght; lookupflag 2; sub c by d; condition; sub e by f; \ncondition;\nlanguage B; lookupflag 1; sub a by b; condition 600 < wght; lookupflag 2; sub c by d; condition; sub e by f; \ncondition;",
        ),
        // The same flags at both ends need no statement.
        (
            false,
            "lookupflag 1; language A B; lookupflag 2; sub a by b; lookupflag 1; sub c by d;",
            "lookupflag 1; language A; lookupflag 2; sub a by b; lookupflag 1; sub c by d; \nlanguage B; lookupflag 2; sub a by b; lookupflag 1; sub c by d; ",
        ),
    ];
    for (variable, body, want) in cases {
        assert_eq!(lower(&format!("feature locl {{ {body} }} locl;"), variable).unwrap().0, format!("feature locl {{ {want}}} locl;"), "{body}");
    }
}

#[test]
fn a_language_in_a_lookup_block_makes_the_next_script_clear_the_flags() {
    let code = "feature locl { script latn; lookupflag 2; lookup L { language TRK; sub a by b; } L; script latn; \
                language AAA BBB; sub c by d; lookupflag 4; sub e by f; } locl;";
    let text = lower(code, false).unwrap().0;
    assert!(text.contains("language BBB; lookupflag 0;"), "{text}");
}

#[test]
fn a_one_member_class_of_an_earlier_text_repeats_too() {
    // featureCode.multipleSubstitutionSingletons: a class entry is a text of its own.
    let mut classes = FileState::new(["a", "halant-deva"]);
    lower_after("@One = [ e\n];", false, &mut classes).unwrap();
    lower_after("@Alias = @One;\n@Halant = [halant-deva];\n@Range = [a - c];", false, &mut classes).unwrap();
    let text = lower_after("feature ccmp { sub @Sym by @SymL @Alias @Halant @Range; } ccmp;", false, &mut classes).unwrap().0;
    assert_eq!(text, "feature ccmp { sub @Sym by @SymL e halant-deva @Range; } ccmp;");
}
