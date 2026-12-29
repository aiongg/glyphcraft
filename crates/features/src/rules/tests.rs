#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing, clippy::string_slice)]

use std::collections::BTreeSet;

use super::edit::{self, Beside, Change, Edited, Parts, Target};
use super::holds::Exceptions;
use super::sets::Sets;
use super::*;

const FEATURE: EntryRef = EntryRef { kind: EntryKind::Feature, index: 0 };

fn entry(name: &str, code: &str) -> Snippet {
    Snippet { name: name.into(), code: code.into(), ..Snippet::default() }
}

fn rules_of(code: &str) -> EntryRules {
    read(FEATURE, &entry("calt", code), "feature:calt:", MAX_RULES)
}

fn texts(code: &str, items: &[Item]) -> Vec<String> {
    items.iter().map(|i| code[i.span.clone()].to_string()).collect()
}

/// Each rule as `kind before | input | after > results`.
fn shapes(code: &str) -> Vec<String> {
    rules_of(code)
        .rules
        .iter()
        .map(|r| {
            let part = |items: &[Item]| texts(code, items).join(" ");
            let p = &r.pattern;
            format!("{} {} | {} | {} > {}", r.kind.label(), part(&p.before), part(&p.input), part(&p.after), part(&r.results))
        })
        .collect()
}

#[test]
fn every_kind_of_rule_is_read() {
    let code = "sub a by b;\nsub f i by f_i;\nsub f_i by f i;\nsub a from [a.alt b];\nsub a by NULL;\ndelete b;\n\
                sub [x y] a' @Tall by a.alt;\nignore sub a b' c;\nsub a' lookup up b;\nrsub a b' c by d;\nlookup up;\ninclude(more.fea);\n";
    assert_eq!(
        shapes(code),
        [
            "single  | a |  > b",
            "ligature  | f i |  > f_i",
            "multiple  | f_i |  > f i",
            "alternates  | a |  > [a.alt b]",
            "delete  | a |  > ",
            "delete  | b |  > ",
            "contextual [x y] | a | @Tall > a.alt",
            "exception a | b | c > ",
            "contextual  | a | b > ",
            "contextual a | b | c > d",
            "lookup  |  |  > ",
            "text  |  |  > ",
        ]
    );
    let rules = rules_of(code).rules;
    assert_eq!(rules[6].change, Some(RuleKind::Single));
    assert_eq!(rules[6].pattern.after[0].class.as_deref(), Some("Tall"));
    assert_eq!((rules[8].change, rules[8].pattern.input[0].lookups.clone()), (None, vec!["up".to_string()]));
    assert!(rules[9].reverse);
    assert_eq!(&code[rules[10].span.clone()], "lookup up;");
}

#[test]
fn moving_and_spacing_rules_are_read_with_their_amounts() {
    let code = "pos a -20;\npos a b <0 0 -30 0>;\nenum pos @A b 5;\npos cursive a <anchor 0 0> <anchor NULL>;\n\
                pos base a <anchor 1 2> mark @TOP <anchor 3 4> mark @LOW;\npos a' 10 b;\npos a (wght=100:1 wght=900:9);\n";
    let read = rules_of(code);
    let kinds: Vec<_> = read.rules.iter().map(|r| r.position.map(Position::label)).collect();
    let want = ["single", "pair", "pair", "cursive", "markToBase", "contextual", "single"];
    assert_eq!(kinds, want.map(Some));
    let amounts = |n: usize| read.rules[n].amounts.iter().map(|a| (&code[a.span.clone()], a.item, a.mark.as_deref())).collect::<Vec<_>>();
    assert_eq!(amounts(1), [("<0 0 -30 0>", Some(1), None)]);
    assert!(read.rules[2].each);
    assert_eq!(amounts(4), [("<anchor 1 2>", Some(0), Some("TOP")), ("<anchor 3 4>", Some(0), Some("LOW"))]);
    assert_eq!(amounts(6), [("(wght=100:1 wght=900:9)", Some(0), None)]);
}

#[test]
fn a_rule_knows_its_language_lookup_flags_condition_and_build() {
    let code = "sub a by b;\nlookup one {\n  lookupflag IgnoreMarks;\n  sub b by c;\n} one;\nscript latn;\nlanguage TRK AZE exclude_dflt;\nsub c by d;\n\
                #ifdef VARIABLE\ncondition 500 < wght;\nsub d by e;\n#endif\ncondition;\nsub e by f;\n";
    let read = rules_of(code);
    let place = |n: usize| read.rules[n].place.clone();
    assert_eq!((place(0).feature.as_deref(), place(0).script.clone()), (Some("calt"), None));
    assert_eq!((place(1).lookup.as_deref(), place(1).flags.as_str()), (Some("one"), "IgnoreMarks"));
    assert_eq!((place(2).script.as_deref(), place(2).languages.join(" ")), (Some("latn"), "TRK AZE".to_string()));
    // `script` ends the flags.
    assert_eq!(place(2).flags, "");
    assert_eq!((place(3).condition.as_deref(), place(3).build), (Some("500 < wght"), Build::Variable));
    assert_eq!((place(4).condition.clone(), place(4).build), (None, Build::Every));
}

/// Equal statements under other lookup flags or in another build are other rules: a twin put in or taken out above
/// one leaves its id alone.
#[test]
fn equal_rules_under_other_flags_or_builds_have_their_own_ids() {
    for around in ["lookupflag IgnoreMarks;\nsub a by b;\n", "#ifdef VARIABLE\nsub a by b;\n#endif\n", "#ifndef VARIABLE\nsub a by b;\n#endif\n"] {
        let alone = rules_of(around).rules;
        let beside = rules_of(&format!("sub a by b;\n{around}")).rules;
        assert_eq!(alone[0].id, beside[1].id, "{around}");
        assert_ne!(beside[0].id, alone[0].id, "{around}");
    }
}

#[test]
fn an_id_stays_when_other_code_changes_and_equal_rules_differ() {
    let before = rules_of("sub a by b;\nsub c by d;\nsub c by d;\n").rules;
    let after = rules_of("# new\nsub x by y;\n\nsub  c  by  d ;\nsub a by b;\nlookup l { sub c by d; } l;\n").rules;
    assert_eq!(before[0].id, after[2].id);
    assert_eq!(before[1].id, after[1].id);
    assert_eq!(before[2].id, format!("{}.2", before[1].id));
    // The same words in a lookup are another rule.
    assert_ne!(before[1].id, after[3].id);
}

#[test]
fn rules_between_the_marks_have_a_maker_and_a_mark_without_an_end_marks_nothing() {
    let code = "sub a by b;\n# GlyphCraft rules: Features\nsub b by c;\n# GlyphCraft rules end\n# GlyphCraft rules: Joins\nsub c by d;\n";
    let read = rules_of(code);
    let makers: Vec<_> = read.rules.iter().map(|r| r.maker.as_deref()).collect();
    assert_eq!(makers, [None, Some("Features"), None]);
}

#[test]
fn sets_follow_classes_ranges_and_mark_classes() {
    let mut features = Features::default();
    features.classes.push(entry("Low", "a b"));
    features.classes.push(entry("Loop", "@Loop a"));
    let code = "@All = [@Low one.a-one.c $[any] ];\nmarkClass [x y] <anchor 0 0> @TOP;\nmarkClass z <anchor 0 0> @TOP;\n\
                sub @All by [@Low nope];\nsub @Loop' @TOP by @Missing;\n";
    features.features.push(entry("calt", code));
    let read = vec![(FEATURE, read(FEATURE, &features.features[0], "", MAX_RULES))];
    let token = |t: &str| (t == "$[any]").then(|| vec!["t".to_string()]);
    let known = |_: &str| false;
    let mut sets = Sets::new(&features, &read, &known, &token);
    let mut of = |item: &Item| {
        let set = sets.item(FEATURE, code, item);
        (set.names.join(" "), set.complete)
    };
    let rules = &read[0].1.rules;
    assert_eq!(of(&rules[0].pattern.input[0]), ("a b one.a one.b one.c t".to_string(), true));
    assert_eq!(of(&rules[1].pattern.input[0]), ("a".to_string(), false));
    assert_eq!(of(&rules[1].pattern.after[0]), ("x y z".to_string(), true));
    assert_eq!(of(&rules[1].results[0]), (String::new(), false));
}

#[test]
fn hostile_code_is_read_without_harm() {
    for code in [
        "sub",
        "sub ;",
        "sub [a b",
        "} } ; { ; }",
        "sub ' a by b;",
        "sub a' b c' by d;",
        "ignore sub , ;",
        "pos <<<;",
        "pos mark;",
        "enum;",
        "lookup {",
        "lookup;",
        "script;",
        "condition",
        "foo { bar { sub a by b; } } foo;",
        "# GlyphCraft rules end",
        "table GDEF { sub a by b; } GDEF;",
        "sub é by \u{1F600};",
        "anon x { sub a by b; # GlyphCraft rules: A\n } x;",
    ] {
        let read = rules_of(code);
        for rule in &read.rules {
            assert!(code.get(rule.span.clone()).is_some(), "{code}");
        }
    }
    // Deep braces and many rules end at the limits.
    assert!(rules_of(&"lookup a { ".repeat(50_000)).rules.is_empty());
    let many = read(FEATURE, &entry("calt", &"sub a by b;".repeat(20)), "", 5);
    assert_eq!((many.rules.len(), many.truncated), (5, true));
    assert_eq!(rules_of(&format!("sub {} by b;", "a ".repeat(MAX_ITEMS + 1))).rules[0].kind, RuleKind::Text);
}

// ── Writing ─────────────────────────────────────────────────────────────────────────────────────

fn names(list: &str) -> Vec<String> {
    list.split_whitespace().map(str::to_string).collect()
}

/// `before | input | after > results`, one word a letter.
fn parts(shape: &str) -> Parts {
    let (letters, results) = shape.split_once('>').unwrap();
    let mut of = letters.split('|');
    let mut next = || names(of.next().unwrap());
    Parts { before: next(), input: next(), after: next(), results: names(results), ..Parts::default() }
}

const EVERY: Target = Target::Language { script: None, language: None };

fn added(code: &str, shape: &str, target: &Target) -> String {
    let Edited { code: out, rule } = edit::add(code, &rules_of(code), &parts(shape), target, "Features").unwrap();
    assert!(out[rule.clone()].starts_with("sub ") && out[rule].ends_with(';'));
    // Taking the rule out again gives the code there was.
    let read = rules_of(&out);
    let at = read.rules.iter().position(|r| r.maker.as_deref() == Some("Features") && !code.contains(&out[r.span.clone()]));
    if !code.contains(MARK) && target == &EVERY {
        assert_eq!(edit::remove(&out, &read, &BTreeSet::from([at.unwrap()])).unwrap().trim_end(), code.trim_end());
    }
    out
}

const HAND: &str = "# Ligatures\r\n@x = [a  b];\r\n\r\n# why\r\nsub f  i by f_i; # fi\r\n\tsub a' lookup up @x;\r\nscript latn;\r\n  language TRK;\r\nsub i by i.TRK;";

#[test]
fn a_new_rule_goes_before_or_behind_the_code_by_hand_and_leaves_it_as_it_is() {
    let general = added(HAND, "| a | > b", &EVERY);
    assert_eq!(
        general,
        HAND.replace("@x;\r\nscript", "@x;\r\n\t# GlyphCraft rules: Features\r\n\tsub a by b;\r\n\t# GlyphCraft rules end\r\nscript")
    );
    let around = added(HAND, "b | a | > c", &EVERY);
    assert_eq!(around, HAND.replace("# why", "# GlyphCraft rules: Features\r\nsub b a' by c;\r\n# GlyphCraft rules end\r\n# why"));
    assert_eq!(added("", "| a | > b", &EVERY), "# GlyphCraft rules: Features\nsub a by b;\n# GlyphCraft rules end");
    assert_eq!(added("# only words", "| a | > b", &EVERY), "# only words\n# GlyphCraft rules: Features\nsub a by b;\n# GlyphCraft rules end");
}

#[test]
fn rules_of_one_maker_share_a_block_in_an_order_that_works() {
    let mut code = String::new();
    for shape in ["| a | > b", "| f i | > f_i", "x | a | > c", "| f f i | > f_f_i", "x y | a | > d", "| c | > d", "| f_i | > f i"] {
        code = added(&code, shape, &EVERY);
    }
    let rules: Vec<&str> = code.lines().collect();
    assert_eq!(
        rules,
        [
            "# GlyphCraft rules: Features",
            "sub x y a' by d;",
            "sub x a' by c;",
            "sub f f i by f_f_i;",
            "sub f i by f_i;",
            "sub f_i by f i;",
            "sub a by b;",
            "sub c by d;",
            "# GlyphCraft rules end",
        ]
    );
    // Code by hand behind the block: a general rule goes behind it, not into the block.
    let code = "# GlyphCraft rules: Features\nsub x a' by c;\n# GlyphCraft rules end\nsub a' y by d;\n";
    let code = added(code, "| a | > b", &EVERY);
    assert_eq!(code.matches(MARK_END).count(), 2);
    assert!(code.find("sub a' y by d;").unwrap() < code.find("sub a by b;").unwrap());
}

#[test]
fn a_rule_for_a_language_goes_to_its_rules() {
    let trk = Target::Language { script: Some("latn"), language: Some("TRK") };
    assert!(added(HAND, "| a | > b", &trk).ends_with("sub i by i.TRK;\r\n# GlyphCraft rules: Features\r\nsub a by b;\r\n# GlyphCraft rules end"));
    let code = "sub a by b;\nscript latn;\nlookupflag IgnoreMarks;\nlanguage DEU;\nsub c by d;\nscript cyrl;\nsub d by a;\n";
    let out = added(code, "| a | > c", &trk);
    let want = "sub c by d;\nlanguage TRK;\n# GlyphCraft rules: Features\nlookupflag 0;\nsub a by c;\nlookupflag IgnoreMarks;\n# GlyphCraft rules end\nscript cyrl;";
    assert!(out.contains(want), "{out}");
    let out = added("sub a by b;", "| a | > c", &trk);
    assert_eq!(out, "sub a by b;\nscript latn;\nlanguage TRK;\n# GlyphCraft rules: Features\nsub a by c;\n# GlyphCraft rules end");
    // Outside of the condition the code ends in.
    let out = added("#ifdef VARIABLE\ncondition 500 < wght;\nsub a by b;\n#endif\n", "| a | > c", &trk);
    assert!(out.contains("#endif\ncondition;\nscript latn;\nlanguage TRK;\n"), "{out}");
}

fn changed(code: &str, change: Change) -> Result<String, String> {
    edit::change(code, &rules_of(code).rules[0], &change).map(|e| e.code)
}

#[test]
fn a_change_keeps_the_text_of_the_other_parts() {
    let to = |list: &str| Some(names(list));
    let code = "# one\nsubstitute  @x  a'   [b  c] by # note\n a.alt ; # two\n";
    let result = changed(code, Change { results: to("b"), ..Change::default() }).unwrap();
    assert_eq!(result, "# one\nsubstitute  @x  a'   [b  c] by # note\n b ; # two\n");
    let both = changed(code, Change { input: to("c d"), after: to("@y"), ..Change::default() }).unwrap();
    assert_eq!(both, "# one\nsubstitute  @x  c' d'   @y by # note\n a.alt ; # two\n");
    // Losing the letters around it would lose the comment inside it.
    let bare = Change { before: Some(Vec::new()), after: Some(Vec::new()), ..Change::default() };
    assert!(changed(code, bare.clone()).unwrap_err().contains("comment"));
    assert_eq!(changed("sub x a' by b;", bare).unwrap(), "sub a by b;");
    assert_eq!(changed("sub a by b;", Change { before: to("x"), ..Change::default() }).unwrap(), "sub x a' by b;");
    assert_eq!(changed("sub a' by b;", Change { results: to("c"), ..Change::default() }).unwrap(), "sub a' by c;");
    assert_eq!(
        changed("sub a by b;", Change { choice: Some(true), results: Some(vec!["[b c]".to_string()]), ..Change::default() }).unwrap(),
        "sub a from [b c];"
    );
    assert_eq!(changed("rsub x a' by b;", Change { results: Some(Vec::new()), ..Change::default() }).unwrap(), "rsub x a' by NULL;");
    assert_eq!(changed("sub a' lookup up x;", Change { after: to("y"), ..Change::default() }).unwrap(), "sub a' lookup up y;");
    for refused in ["pos a 10;", "lookup up;", "feature smcp;", "sub a' lookup up x;", "ignore sub a b', c d';", "ignore pos a b';"] {
        assert!(changed(refused, Change { input: to("c"), ..Change::default() }).is_err(), "{refused}");
    }
    assert!(changed("sub f i by f_i;", Change { results: to("a b"), ..Change::default() }).is_err());
}

#[test]
fn taking_out_and_moving_leave_comments_and_neighbors() {
    let code = "# head\nsub a by b; # why\n  sub b by c;\n\nsub c by d; sub d by a;\n";
    let without = |at: &[usize]| edit::remove(code, &rules_of(code), &at.iter().copied().collect()).unwrap();
    assert_eq!(without(&[0]), "# head\n# why\n  sub b by c;\n\nsub c by d; sub d by a;\n");
    assert_eq!(without(&[1]), "# head\nsub a by b; # why\n\nsub c by d; sub d by a;\n");
    assert_eq!(without(&[2]), "# head\nsub a by b; # why\n  sub b by c;\n\nsub d by a;\n");
    assert_eq!(without(&[3]), "# head\nsub a by b; # why\n  sub b by c;\n\nsub c by d;\n");
    let moved = |code: &str, at: usize, beside: Beside| edit::move_rule(FEATURE, &entry("calt", code), &rules_of(code), at, beside).map(|e| e.code);
    assert_eq!(moved("sub a by b;\nsub b by c;\nsub c by d;\n", 0, Beside::Below(2)).unwrap(), "sub b by c;\nsub c by d;\nsub a by b;\n");
    assert_eq!(moved("sub a by b;\nsub b by c;\nsub c by d;", 2, Beside::Above(0)).unwrap(), "sub c by d;\nsub a by b;\nsub b by c;\n");
    assert!(moved("sub a by b;\nlookup l { sub b by c; } l;\n", 0, Beside::Below(1)).is_err());
    // A rule by hand never ends up between the marks of the app.
    let code = "sub a by b;\n# GlyphCraft rules: X\nsub b by c;\n# GlyphCraft rules end\n";
    assert_eq!(moved(code, 0, Beside::Below(1)).unwrap(), "# GlyphCraft rules: X\nsub b by c;\n# GlyphCraft rules end\nsub a by b;\n");
}

#[test]
fn a_letter_is_written_as_feature_code_needs_it() {
    assert_eq!(edit::letter("mark").as_deref(), Some("\\mark"));
    assert_eq!(edit::letter("@Low").as_deref(), Some("@Low"));
    for bad in ["", "a b", "a;", "@", "@a}", "1a", "a'"] {
        assert_eq!(edit::letter(bad), None, "{bad}");
    }
    assert!(Parts { exception: true, input: names("a"), ..Parts::default() }.text().is_err());
    assert!(parts("| | > b").text().is_err());
}

/// The rules of `code` once its exceptions hold as far as they can.
fn settled(code: &str, by_hand: bool) -> Vec<String> {
    let mut code = code.to_string();
    for _ in 0..20 {
        let features = Features { features: vec![entry("calt", &code)], ..Features::default() };
        let read = read_all(&features);
        let (known, token) = (|_: &str| true, |_: &str| None::<Vec<String>>);
        let mut sets = Sets::new(&features, &read, &known, &token);
        let step = Exceptions::new(FEATURE, &code, &read[0].1, &mut sets).settle(&|_| by_hand);
        let Some(step) = step else {
            return rules_of(&code).rules.iter().map(|r| code[r.span.clone()].to_string()).collect();
        };
        code = step.code;
    }
    panic!("no end: {code}");
}

#[test]
fn a_replacement_joins_the_exceptions_before_it_where_nothing_else_changes() {
    let app = |rules: &str| format!("# GlyphCraft rules: X\n{rules}\n# GlyphCraft rules end\n");
    let (keep, plain) = ("ignore sub a' b;", "sub a by c;");
    let marked = [keep, "sub a' by c;"];
    assert_eq!(settled(&app(&format!("{keep}\n{plain}")), false), marked);
    assert_eq!(settled(&format!("lookup up {{\n{}}} up;\n", app(&format!("{keep}\n{plain}"))), false), marked);
    let several = "ignore sub a' b;\nignore sub d' b;\nsub [a d] by [c e];";
    assert_eq!(settled(&app(several), false)[2], "sub [a d]' by [c e];");
    let class = format!("@Two = [a d];\nignore sub @Two' b;\n{}", app("sub d by e;"));
    assert_eq!(settled(&class, false)[1], "sub d' by e;");
    // Past a rule by hand for other letters, but not past one for the same.
    let past = |between: &str| settled(&format!("{}{between}\n{}", app(keep), app(plain)), false);
    assert_eq!(past("sub d by e;"), [keep, "sub a' by c;", "sub d by e;"]);
    assert_eq!(past("sub a by d;"), [keep, "sub a by d;", plain]);
    // In one lookup it would not see the letter the contextual rule makes.
    assert_eq!(past("sub x' y by a;"), [keep, "sub x' y by a;", plain]);
    // Another lookup, language or flag, and a rule that moves: the exception is not for them.
    for apart in ["lookup up {\nREST} up;\n", "script latn;\nlanguage TRK;\nREST", "lookupflag IgnoreMarks;\nREST"] {
        assert_eq!(settled(&format!("{keep}\n{}", apart.replace("REST", &app(plain))), true), [keep, plain], "{apart}");
    }
    assert_eq!(settled(&app(&format!("ignore pos a' b;\n{plain}")), true)[1], plain);
    // By hand only when asked, and marks go only where the app set them.
    let hand = format!("{keep}\n{plain}\n");
    assert_eq!((settled(&hand, false), settled(&hand, true)), (vec![keep.to_string(), plain.to_string()], marked.map(String::from).to_vec()));
    assert_eq!((settled(&app("sub a' by c;"), false), settled("sub a' by c;", true)), (vec![plain.to_string()], vec!["sub a' by c;".to_string()]));
}

// ── Names, rules that are off, the start and end of a word ──────────────────────────────────────

/// The code with its rule at `at` switched off, and that code with it switched on again.
fn off_and_on(code: &str, at: usize) -> (String, String) {
    let off = edit::switch(code, &rules_of(code).rules[at], true).unwrap().code;
    let read = rules_of(&off);
    assert!(read.rules[at].is_off(), "{off}");
    assert_eq!(read.rules.len(), rules_of(code).rules.len(), "{off}");
    assert_eq!(read.rules[at].id, rules_of(code).rules[at].id, "a rule keeps its id");
    let on = edit::switch(&off, &read.rules[at], false).unwrap().code;
    (off, on)
}

#[test]
fn a_rule_switched_off_and_on_gives_the_same_code_to_the_byte() {
    let ways = [
        ("sub a' b by c;\nsub b by c;\n", 0),
        ("  sub [a\n    b]' c\n  by d; # why\nsub b by c;", 0),
        ("sub [a\r\n b]' c by d;\r\nsub b by c;\r\n", 0),
        // Live code before and behind it on its line.
        ("sub b by c; sub a' b by c; sub c by d;\n", 1),
        ("script latn; sub a' b by c;", 0),
        // Another rule that is off behind it on its line.
        ("sub b' a by c; # GlyphCraft off: sub a' b by c;\n", 0),
        ("# GlyphCraft rule: One\nsub a' b by c;\n", 0),
    ];
    for (code, at) in ways {
        let (off, on) = off_and_on(code, at);
        assert_eq!(on, code, "{off}");
        assert!(tokenize(&off).len() < tokenize(code).len(), "{off}");
    }
}

#[test]
fn a_name_goes_with_its_rule_and_leaves_no_trace() {
    let code = "sub a' b by c;\n  sub b' a by c;\n";
    let named = edit::set_name(code, &rules_of(code).rules[1], Some("Short b")).unwrap().code;
    assert_eq!(named, "sub a' b by c;\n  # GlyphCraft rule: Short b\n  sub b' a by c;\n");
    let read = rules_of(&named);
    assert_eq!((read.rules[0].name.clone(), read.rules[1].name.as_ref().unwrap().text.as_str()), (None, "Short b"));
    let moved = edit::move_rule(FEATURE, &entry("calt", &named), &read, 1, Beside::Above(0)).unwrap().code;
    assert_eq!(rules_of(&moved).rules[0].name.as_ref().unwrap().text, "Short b", "{moved}");
    assert_eq!(edit::set_name(&named, &read.rules[1], None).unwrap().code, code);
    assert_eq!(edit::remove(&named, &read, &BTreeSet::from([1])).unwrap(), "sub a' b by c;\n");
}

#[test]
fn the_start_and_end_of_a_word_read_back_as_one_rule() {
    let some = |names: &[&str]| -> Vec<String> { names.iter().map(|n| n.to_string()).collect() };
    for (start, end) in [(true, false), (false, true), (true, true)] {
        for (before, after) in [(some(&[]), some(&[])), (some(&["[a b]"]), some(&[])), (some(&[]), some(&["@Low"])), (some(&["a"]), some(&["b"]))] {
            for skips_marks in [true, false] {
                let edges = words::Edges { start, end, skips_marks };
                let parts = Parts {
                    before: before.clone(),
                    input: some(&["f"]),
                    after: after.clone(),
                    results: some(&["f.short"]),
                    edges,
                    lookup: "wordEdge1".into(),
                    ..Parts::default()
                };
                let code = format!("sub x by y;\n{}\nsub y by x;\n", parts.text().unwrap());
                let read = rules_of(&code);
                assert_eq!(read.rules.len(), 3, "{code}");
                let rule = &read.rules[1];
                assert_eq!((rule.edges, rule.change), (edges, Some(RuleKind::Single)), "{code}");
                assert_eq!((texts(&code, &rule.pattern.before), texts(&code, &rule.pattern.after)), (before.clone(), after.clone()), "{code}");
                assert_eq!(read.rules[2].place.flags, "", "{code}");
                assert_eq!(off_and_on(&code, 1).1, code);
            }
        }
    }
}

// ── What earlier rules take ─────────────────────────────────────────────────────────────────────

/// What earlier rules take of the rule at `at`: `never` or not, whether it is known, and `rule: before | input | after`.
fn taken_of(code: &str, at: usize) -> (bool, bool, Vec<String>) {
    let class = |name: &str, code: &str| entry(name, code);
    let classes = vec![class("WordLetters", "a b c d f x y f.short f.alt"), class("InsideWord", "@WordLetters quoteright")];
    let features = Features { classes, features: vec![entry("calt", code)], ..Features::default() };
    let read = read_all(&features);
    let (known, token) = (|_: &str| true, |t: &str| Some(if t.contains("Mark") { vec!["acutecomb".to_string()] } else { Vec::new() }));
    let mut sets = Sets::new(&features, &read, &known, &token);
    let rules = &read[0].1.rules;
    let all = taken::taken(&features, &read, &mut sets, &|_| true);
    let taken = &all[rules[at].id.as_str()];
    let of = |by: &taken::By| {
        let n = rules.iter().position(|r| r.id == by.rule.id).unwrap();
        format!("{n}: {} | {} | {}", by.before.join(" "), by.input.join(" "), by.after.join(" "))
    };
    (taken.never, taken.why.is_none(), taken.by.iter().map(of).collect())
}

#[test]
fn a_rule_that_an_earlier_one_leaves_nothing_of_is_never_used() {
    // In one lookup, an exception and a wider rule.
    assert_eq!(taken_of("sub [a b] f' by f.short;\nsub a f' x by f.alt;", 1), (true, true, vec!["0: a | f | x".into()]));
    assert_eq!(taken_of("ignore sub a f';\nsub a f' by f.alt;", 1), (true, true, vec!["0: a | f | ".into()]));
    // By several rules, one glyph each.
    let two = "sub a f' by f.short;\nsub b f' by f.short;\nsub [a b] f' by f.alt;";
    assert_eq!(taken_of(two, 2), (true, true, vec!["0: a |  | ".into(), "1: b |  | ".into()]));
    // From another lookup.
    assert_eq!(taken_of("sub f by f.short;\nsub a f' by f.alt;", 1), (true, true, vec!["0: a | f | ".into()]));
}

#[test]
fn a_rule_with_something_left_is_not_reported() {
    // One glyph of two, a narrower rule, a rule below it, one that is off.
    assert_eq!(taken_of("sub a f' by f.short;\nsub [a b] f' by f.alt;", 1), (false, true, vec!["0: a |  | ".into()]));
    assert_eq!(taken_of("sub a f' x by f.short;\nsub a f' by f.alt;", 1), (false, true, vec![]));
    assert_eq!(taken_of("sub a f' by f.alt;\nsub f' by f.short;", 0), (false, true, vec![]));
    assert_eq!(taken_of("# GlyphCraft off: sub f' by f.short;\nsub a f' by f.alt;", 1), (false, true, vec![]));
    // Corners that two rules leave between them.
    assert_eq!(taken_of("sub a f' x by f.short;\nsub b f' y by f.short;\nsub [a b] f' [x y] by f.alt;", 2), (false, true, vec![]));
    // An exception holds in its own lookup only.
    assert!(!taken_of("ignore sub a f';\nlookup one { sub x by y; } one;\nsub a f' by f.alt;", 2).0);
}

#[test]
fn what_is_not_certain_is_said() {
    let unsure = |code: &str, at: usize| assert_eq!((taken_of(code, at).0, taken_of(code, at).1), (false, false), "{code}");
    // The f comes back, before or in between.
    unsure("sub f by f.short;\nsub x f.short' by f;\nsub y by x;\nsub a f' by f.alt;", 3);
    unsure("sub [f x] by [f.short f];\nsub a f' by f.alt;", 1);
    // A named lookup, a language, a condition, flags, lookups that stand elsewhere, code that is not understood.
    unsure("lookup one { sub f by f.short; } one;\nsub a f' by f.alt;", 1);
    unsure("sub f' a by f.short;\nscript latn;\nlanguage TRK;\nsub f' a by f.alt;", 1);
    unsure("sub a f' by f.short;\nlookupflag IgnoreMarks;\nsub a f' by f.alt;", 1);
    unsure("lookup one;\nsub a f' by f.alt;", 1);
    unsure("nonsense f;\nsub a f' by f.alt;", 1);
    unsure("sub a @Gone by b;\nsub @Gone f' by f.alt;", 1);
}

#[test]
fn the_end_of_a_word_is_compared_like_a_glyph() {
    let end = |after: &str, result: &str, n: usize| {
        let after = if after.is_empty() { Vec::new() } else { vec![after.to_string()] };
        let edges = words::Edges { end: true, start: false, skips_marks: true };
        let (input, results, lookup) = (vec!["f".to_string()], vec![result.to_string()], format!("wordEdge{n}"));
        Parts { input, after, results, edges, lookup, ..Parts::default() }.text().unwrap()
    };
    let both = |a: &str, b: &str| format!("{a}\n{b}\n");
    assert_eq!(taken_of(&both(&end("[x y]", "f.short", 1), &end("x", "f.alt", 2)), 1), (true, true, vec!["0:  | f | x <end>".into()]));
    // A hyphen ends a word, and an apostrophe perhaps does not.
    assert_eq!(taken_of(&both(&end("", "f.short", 1), "sub f' hyphen by f.alt;"), 1), (true, true, vec!["0:  | f | hyphen".into()]));
    assert_eq!(taken_of(&both(&end("", "f.short", 1), "sub f' quoteright by f.alt;"), 1), (false, true, vec![]));
    // The rule for the end of a word passes over marks, the other one does not.
    assert_eq!(taken_of(&both("sub f' x by f.short;", &end("x", "f.alt", 1)), 1), (false, true, vec![]));
}

/// 200 rules of 300 glyphs on each side: no work for each pair of glyphs.
#[test]
fn many_wide_rules_are_compared_quickly() {
    let set = |from: usize| (from..from + 300).map(|n| format!("g{n}")).collect::<Vec<_>>().join(" ");
    let code: String = (0..200).map(|n| format!("sub [{}] [{}]' [{}] by f.alt;\n", set(n), set(n + 1_000), set(n + 2_000))).collect();
    let start = std::time::Instant::now();
    assert!(taken_of(&code, 199).1);
    assert!(start.elapsed() < std::time::Duration::from_secs(5), "{:?}", start.elapsed());
}
