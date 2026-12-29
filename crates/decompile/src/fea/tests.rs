use glyphcraft_compile::var::compile_variable;
use glyphcraft_compile::{Options, compile_ttf};
use glyphcraft_model::{Axis, Font, Glyph, GlyphTable, Layer, Localized, Master, Path, PerAxis, Shape, Snippet, Target};

use super::*;

fn entry(name: &str, code: &str) -> Snippet {
    Snippet { name: name.into(), code: code.into(), ..Default::default() }
}

/// A font with the extra glyphs the feature code below names.
fn glyphs() -> Font {
    let mut f = Font::new("Layout Back");
    for name in ["f_i", "a.sc", "b.sc", "c.sc", "a.alt", "acutecomb"] {
        f.add_glyph(name, vec![], 600.0).unwrap();
    }
    f
}

/// The glyph names a compiled font opens with, by glyph id.
fn names(bytes: &[u8]) -> Vec<String> {
    crate::decompile(bytes, None).unwrap().font.glyphs.iter().map(|g| g.name.clone()).collect()
}

fn summary(bytes: &[u8]) -> LayoutSummary {
    layout_summary(bytes, &names(bytes), &[]).unwrap()
}

/// Opens `bytes`, then compiles the opened document again.
fn round_trip(bytes: &[u8]) -> (Decompiled, Vec<u8>) {
    let d = crate::decompile(bytes, None).unwrap();
    let again = compile_ttf(&d.font, &Options::default()).unwrap().bytes;
    (d, again)
}

fn code<'a>(list: &'a [Snippet], name: &str) -> &'a str {
    list.iter().find(|s| s.name == name).map(|s| s.code.as_str()).unwrap_or_else(|| panic!("no entry {name} in {list:#?}"))
}

#[test]
fn reconstructed_feature_code_compiles_back_to_the_same_layout() {
    let mut f = glyphs();
    let features = Arc::make_mut(&mut f.features);
    features.prefixes.push(entry(
        "shared",
        "markClass acutecomb <anchor 0 500> @TOP;\n\
         table GDEF { GlyphClassDef [A a b c f i a.sc b.sc c.sc a.alt], [f_i], [acutecomb], ; } GDEF;\n\
         lookup ALTS { sub a by a.sc; sub b by b.sc; } ALTS;\n\
         lookup SWASH { sub a by a.alt; } SWASH;",
    ));
    features.features.push(entry("liga", "sub f i by f_i;"));
    let mut ss01 = entry("ss01", "lookup ALTS;");
    ss01.labels.push(Localized { language: "dflt".into(), value: "Small a and b".into(), extra: Default::default() });
    ss01.labels.push(Localized { language: "DEU".into(), value: "Kleine a und b".into(), extra: Default::default() });
    features.features.push(ss01);
    features.features.push(entry("salt", "lookup ALTS;"));
    features.features.push(entry("calt", "sub a' lookup SWASH b;"));
    // A lookup flag the mark writer never uses keeps the attachment feature code.
    features.features.push(entry("mark", "lookupflag IgnoreLigatures;\npos base [a b] <anchor 250 500> mark @TOP;"));
    let bytes = compile_ttf(&f, &Options::default()).unwrap().bytes;

    let (d, again) = round_trip(&bytes);
    let fea = &d.font.features;
    let prefixes: Vec<&str> = fea.prefixes.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(prefixes, [LANGUAGESYSTEMS, PREFIX]);
    assert!(code(&fea.prefixes, LANGUAGESYSTEMS).starts_with("languagesystem DFLT dflt;"), "{fea:#?}");
    let prefix = code(&fea.prefixes, PREFIX);
    // The lookup two features use, and the one a contextual rule calls, are in the prefix.
    assert!(prefix.contains("sub a by a.sc;") && prefix.contains("sub a by a.alt;"), "{prefix}");
    assert!(prefix.contains("markClass [acutecomb] <anchor 0 500>") && prefix.contains("table GDEF {"), "{prefix}");
    // A lookup only one feature uses is written in the feature, which needs no script statements.
    let liga = code(&fea.features, "liga");
    assert!(liga.starts_with("lookup ") && liga.contains("sub f i by f_i;") && !liga.contains("script"), "{liga}");
    for tag in ["ss01", "salt"] {
        let c = code(&fea.features, tag);
        assert!(c.starts_with("lookup ") && !c.contains('{'), "{tag}: {c}");
    }
    assert!(code(&fea.features, "calt").contains("sub a' lookup "), "{fea:#?}");
    assert!(code(&fea.features, "mark").contains("pos base [a b] <anchor 250 500> mark @MC_"), "{fea:#?}");
    let ss01 = fea.features.iter().find(|s| s.name == "ss01").unwrap();
    assert_eq!(
        ss01.labels.iter().map(|l| (l.language.as_str(), l.value.as_str())).collect::<Vec<_>>(),
        [("dflt", "Small a and b"), ("DEU", "Kleine a und b")]
    );
    // Only the attachment whose flag no anchor can give back is reported.
    let about: Vec<&String> = d.warnings.iter().filter(|w| ["GSUB", "GDEF", "GPOS", "feature code"].iter().any(|t| w.contains(t))).collect();
    assert!(matches!(about.as_slice(), [w] if w.contains("GPOS lookup 0 (its lookup flag 0x0004")), "{:?}", d.warnings);

    // Compiled again: the same lookups, at the same indices, in the same features.
    assert_eq!(summary(&again), summary(&bytes));
}

/// A `GPOS` of one lookup of type 4 or 6 in `mark`: the marks `m` in classes 0 and 2 of three, and
/// the glyphs `on` with anchors for classes 0, 1 and 2, and for class 1 alone.
fn with_a_class_without_marks(font: &[u8], kind: u16, m: [u16; 2], on: [u16; 2]) -> Vec<u8> {
    let tag = |t: &[u8; 4]| [u16::from_be_bytes([t[0], t[1]]), u16::from_be_bytes([t[2], t[3]])];
    let mut list = vec![1, 0, 10, 30, 44]; // version, scripts, features, lookups
    list.push(1);
    list.extend(tag(b"DFLT"));
    list.extend([8, 4, 0, 0, 0xFFFF, 1, 0]); // the script, its default language with feature 0
    list.push(1);
    list.extend(tag(b"mark"));
    list.extend([8, 0, 1, 0]); // the feature, with lookup 0
    // The flag IgnoreLigatures, which keeps the lookup feature code.
    list.extend([1, 4, kind, 4, 1, 8]);
    list.extend([1, 12, 20, 3, 28, 50]); // coverages, three classes, marks, the glyphs they go on
    list.extend([1, 2, m[0], m[1], 1, 2, on[0], on[1]]);
    list.extend([2, 0, 10, 2, 16, 1, 0, 500, 1, 10, 510]);
    list.extend([2, 14, 20, 26, 0, 32, 0, 1, 250, 500, 1, 260, 510, 1, 270, 520, 1, 280, 530]);
    let mut b = write_fonts::FontBuilder::new();
    b.add_raw(write_fonts::types::Tag::new(b"GPOS"), list.into_iter().flat_map(u16::to_be_bytes).collect::<Vec<u8>>());
    b.copy_missing_tables(FontRef::new(font).unwrap());
    b.build()
}

/// What attaches in the first lookup: the mark, the glyph it goes on, and both anchors.
fn attachments(bytes: &[u8]) -> Vec<(String, String, [i16; 4])> {
    use skrifa::raw::tables::gpos::{AnchorTable, PositionSubtables};
    let names = names(bytes);
    let font = FontRef::new(bytes).unwrap();
    let list = font.gpos().unwrap().lookup_list().unwrap();
    let lookup = list.lookups().get(0).unwrap();
    let at = |a: AnchorTable| [a.x_coordinate(), a.y_coordinate()];
    let mut out = Vec::new();
    let mut add = |mark: u16, on: u16, m: [i16; 2], o: [i16; 2]| {
        out.push((names[usize::from(mark)].clone(), names[usize::from(on)].clone(), [m[0], m[1], o[0], o[1]]));
    };
    match lookup.subtables().unwrap() {
        PositionSubtables::MarkToBase(subtables) => {
            for st in subtables.iter().map(Result::unwrap) {
                let (marks, bases) = (st.mark_array().unwrap(), st.base_array().unwrap());
                for (mark, rec) in st.mark_coverage().unwrap().iter().zip(marks.mark_records()) {
                    for (on, row) in st.base_coverage().unwrap().iter().zip(bases.base_records().iter()) {
                        if let Some(o) = row.unwrap().base_anchors(bases.offset_data()).get(usize::from(rec.mark_class())) {
                            add(mark.to_u16(), on.to_u16(), at(rec.mark_anchor(marks.offset_data()).unwrap()), at(o.unwrap()));
                        }
                    }
                }
            }
        }
        PositionSubtables::MarkToMark(subtables) => {
            for st in subtables.iter().map(Result::unwrap) {
                let (marks, others) = (st.mark1_array().unwrap(), st.mark2_array().unwrap());
                for (mark, rec) in st.mark1_coverage().unwrap().iter().zip(marks.mark_records()) {
                    for (on, row) in st.mark2_coverage().unwrap().iter().zip(others.mark2_records().iter()) {
                        if let Some(o) = row.unwrap().mark2_anchors(others.offset_data()).get(usize::from(rec.mark_class())) {
                            add(mark.to_u16(), on.to_u16(), at(rec.mark_anchor(marks.offset_data()).unwrap()), at(o.unwrap()));
                        }
                    }
                }
            }
        }
        _ => panic!("another kind of lookup"),
    }
    out.sort();
    out
}

/// Feature code has no mark class without marks: a rule that names one does not compile.
#[test]
fn a_mark_class_without_marks_is_left_out_and_the_others_attach_as_before() {
    let mut f = glyphs();
    f.add_glyph("gravecomb", vec![], 0.0).unwrap();
    let plain = compile_ttf(&f, &Options::default()).unwrap().bytes;
    let order = names(&plain);
    let gid = |name: &str| u16::try_from(order.iter().position(|n| n == name).unwrap()).unwrap();
    let sorted = |a: &str, b: &str| [gid(a).min(gid(b)), gid(a).max(gid(b))];
    let marks = sorted("acutecomb", "gravecomb");
    for (kind, on, rule) in [(4, sorted("a", "b"), "pos base "), (6, marks, "pos mark ")] {
        let bytes = with_a_class_without_marks(&plain, kind, marks, on);
        assert_eq!(attachments(&bytes).len(), 2);
        let (d, again) = round_trip(&bytes);
        let mark = code(&d.font.features.features, "mark");
        assert_eq!((mark.matches(rule).count(), mark.matches(" mark @MC_").count()), (1, 2), "{mark}");
        assert_eq!(attachments(&again), attachments(&bytes), "{mark}");
    }
}

#[test]
fn pair_kerning_comes_back_as_kerning_and_contextual_kerning_as_code() {
    let mut f = glyphs();
    Arc::make_mut(&mut f.kerning).ltr.set("m01", "A", "V", -80.0);
    Arc::make_mut(&mut f.kerning).ltr.set("m01", "T", "o", -40.0);
    let features = Arc::make_mut(&mut f.features);
    features.prefixes.push(entry("context", "lookup TIGHT { pos T -20; } TIGHT;"));
    features.features.push(entry("kern", "pos T' lookup TIGHT o;"));
    let bytes = compile_ttf(&f, &Options::default()).unwrap().bytes;

    let (d, again) = round_trip(&bytes);
    assert_eq!(d.font.kerning.ltr.get("m01", "A", "V"), Some(-80.0));
    let kern = code(&d.font.features.features, "kern");
    // The contextual rule stays code; the generated kerning goes after it, where the pairs were.
    let (rule, marker) = (kern.find("pos T' lookup "), kern.find(AUTOMATIC_CODE));
    assert!(rule.is_some() && marker > rule, "{kern}");
    assert!(!kern.contains("pos A V"), "{kern}");
    assert!(!d.warnings.iter().any(|w| w.contains("contextual kerning")), "{:?}", d.warnings);
    assert_eq!(summary(&again), summary(&bytes));
}

#[test]
fn kerning_the_document_cannot_hold_stays_feature_code() {
    let mut f = glyphs();
    Arc::make_mut(&mut f.features).features.push(entry("kern", "pos A V <0 10 -80 0>;"));
    let bytes = compile_ttf(&f, &Options::default()).unwrap().bytes;

    let (d, again) = round_trip(&bytes);
    // Kerning and code both would kern the pair twice, so only the code is kept.
    assert!(d.font.kerning.is_empty(), "{:?}", d.font.kerning);
    assert!(code(&d.font.features.features, "kern").contains("pos A V <0 10 -80 0>;"), "{:#?}", d.font.features);
    assert!(d.warnings.iter().any(|w| w.contains("stays feature code")), "{:?}", d.warnings);
    assert_eq!(summary(&again), summary(&bytes));
}

/// The value of every pair of glyphs that is kerned in some script, by script and glyph names.
fn kerned_pairs(bytes: &[u8]) -> BTreeMap<(String, String, String), i32> {
    let names = names(bytes);
    let pairs = glyphcraft_features::evaluate::PairEvaluator::new(bytes).unwrap();
    let mut out = BTreeMap::new();
    for script in pairs.scripts() {
        for (a, first) in names.iter().enumerate() {
            for (b, second) in names.iter().enumerate() {
                let value = pairs.value(script, a as u16, b as u16);
                if value != 0 {
                    out.insert((script.to_string(), first.clone(), second.clone()), value);
                }
            }
        }
    }
    out
}

/// Right-to-left pairs move the glyph as well as its advance. Whatever scripts a font kerns, and
/// whatever they share, its kerning comes back with its groups, and exports as it was.
#[test]
fn kerning_comes_back_whatever_the_direction_of_its_scripts() {
    type Pairs = &'static [(&'static str, &'static str, f64)];
    struct Case {
        font: &'static str,
        ltr: &'static [Pairs],
        rtl: &'static [Pairs],
        /// A glyph that is in a group afterwards.
        grouped: Option<&'static str>,
    }
    const LATIN: Pairs = &[("@MMK_L_T", "@MMK_R_o", -50.0), ("T", "e", 0.0), ("A", "V", -80.0)];
    const LATIN_STOPS: Pairs = &[("@MMK_L_T", "@MMK_R_stop", -70.0), ("@MMK_L_stop", "@MMK_R_quote", -30.0)];
    const ARABIC: Pairs = &[("reh", "waw", -15.0)];
    const ARABIC_GROUPS: Pairs = &[("@MMK_R_reh", "@MMK_L_waw", -20.0), ("reh.fina", "waw", 0.0)];
    const ARABIC_STOPS: Pairs = &[("@MMK_R_reh", "@MMK_L_stop", -40.0)];
    const HEBREW: Pairs = &[("vav", "yod", -25.0)];
    let case = |font, ltr, rtl, grouped| Case { font, ltr, rtl, grouped };
    let table = [
        case("Latin", &[LATIN, LATIN_STOPS], &[], Some("T")),
        case("Latin and one Arabic pair", &[LATIN, LATIN_STOPS], &[ARABIC], Some("T")),
        case("Arabic", &[], &[ARABIC], None),
        case("Arabic groups", &[], &[ARABIC_GROUPS, ARABIC_STOPS], Some("uni0631")),
        case("Arabic and stops for every script", &[LATIN_STOPS], &[ARABIC_GROUPS], Some("uni0631")),
        case("stops kerned both ways", &[LATIN, LATIN_STOPS], &[ARABIC_GROUPS, ARABIC_STOPS], Some("T")),
        case("Hebrew", &[], &[HEBREW], None),
        case("Arabic and Hebrew", &[], &[ARABIC_GROUPS, HEBREW], Some("uni0631")),
        case("all of them", &[LATIN, LATIN_STOPS], &[ARABIC_GROUPS, ARABIC_STOPS, HEBREW], Some("T")),
    ];
    for Case { font, ltr, rtl, grouped } in table {
        let mut f = glyphs();
        for (name, cp) in [
            ("period", 0x2E),
            ("comma", 0x2C),
            ("quoteright", 0x2019),
            ("quotedblright", 0x201D),
            ("reh", 0x631),
            ("zain", 0x632),
            ("waw", 0x648),
            ("vav", 0x5D5),
            ("yod", 0x5D9),
        ] {
            f.add_glyph(name, vec![cp], 400.0).unwrap();
        }
        f.add_glyph("reh.fina", vec![], 400.0).unwrap();
        // The right side of a glyph is the first of a left-to-right pair, its left side of a
        // right-to-left one. The stops have other members on each side.
        for (group, left, right) in [
            ("T", "", "T Y"),
            ("o", "o e", ""),
            ("stop", "period comma quoteright", "period comma"),
            ("quote", "quoteright quotedblright", ""),
            ("reh", "reh zain reh.fina", ""),
            ("waw", "", "waw reh"),
        ] {
            for name in left.split_whitespace() {
                f.glyph_mut(name).unwrap().kern_groups.left.get_or_insert_with(|| group.into());
            }
            for name in right.split_whitespace() {
                f.glyph_mut(name).unwrap().kern_groups.right.get_or_insert_with(|| group.into());
            }
        }
        let kerning = Arc::make_mut(&mut f.kerning);
        for (first, second, value) in ltr.iter().copied().flatten() {
            kerning.ltr.set("m01", first, second, *value);
        }
        for (first, second, value) in rtl.iter().copied().flatten() {
            kerning.rtl.set("m01", first, second, *value);
        }
        Arc::make_mut(&mut f.features).features.push(entry("fina", "sub reh by reh.fina;"));
        let bytes = compile_ttf(&f, &Options::default()).unwrap().bytes;
        let before = kerned_pairs(&bytes);
        assert!(!before.is_empty(), "{font}");

        let (d, again) = round_trip(&bytes);
        assert_eq!(
            (d.font.kerning.ltr.0.is_empty(), d.font.kerning.rtl.0.is_empty()),
            (ltr.is_empty(), rtl.is_empty()),
            "{font}: {:?}",
            d.font.kerning
        );
        assert!(!d.warnings.iter().any(|w| w.contains("stays feature code") || w.contains("kern differently")), "{font}: {:?}", d.warnings);
        assert!(!d.font.features.features.iter().any(|s| s.name == "kern" && s.code.contains("pos ")), "{font}: {:#?}", d.font.features);
        if let Some(name) = grouped {
            let groups = &d.font.glyph(name).unwrap().kern_groups;
            assert!(groups.left.is_some() || groups.right.is_some(), "{font}: {name} is in no group");
        }
        assert_eq!(kerned_pairs(&again), before, "{font}");
    }
}

/// The same for a variable font: the placement varies with the advance.
#[test]
fn right_to_left_kerning_of_a_variable_font_comes_back_at_every_master() {
    use glyphcraft_spacing::kerning::{Direction, KernIndex};

    let mut f = variable_source();
    Arc::make_mut(&mut f.features).features.clear();
    for (name, cp) in [("reh", 0x631), ("waw", 0x648)] {
        f.add_glyph(name, vec![cp], 400.0).unwrap();
    }
    let kerning = Arc::make_mut(&mut f.kerning);
    for (master, latin, arabic) in [("thin", -10.0, 0.0), ("black", -50.0, -35.0)] {
        kerning.ltr.set(master, "a", "b", latin);
        kerning.rtl.set(master, "reh", "waw", arabic);
    }
    let bytes = compile_variable(&f, None, &Options::default(), &Default::default()).unwrap().compiled.bytes;
    let d = crate::decompile(&bytes, None).unwrap();
    assert!(!d.warnings.iter().any(|w| w.contains("stays feature code")), "{:?}", d.warnings);
    let index = KernIndex::new(&d.font);
    let value = |direction, first: &str, second: &str| -> Vec<f64> {
        d.font.masters.iter().map(|m| index.lookup(direction, &m.id, first, second).unwrap().map_or(0.0, |p| p.value)).collect()
    };
    assert_eq!(value(Direction::Ltr, "a", "b"), [-10.0, -50.0]);
    assert_eq!(value(Direction::Rtl, "uni0631", "uni0648"), [0.0, -35.0]);
}

/// A value that moves the glyph otherwise than its advance, or in a left-to-right script, is no
/// kerning the document can hold.
#[test]
fn a_placement_that_is_no_right_to_left_kerning_stays_feature_code() {
    for code in [
        "script arab; pos reh waw <-20 0 -15 0>;",
        "script arab; pos reh waw <-15 0 0 0>;",
        "script latn; pos A V <-15 0 -15 0>;",
        "script latn; pos A V <-15 0 -15 0>; script arab; pos reh waw <-15 0 -15 0>;",
    ] {
        let mut f = glyphs();
        for (name, cp) in [("reh", 0x631), ("waw", 0x648)] {
            f.add_glyph(name, vec![cp], 400.0).unwrap();
        }
        Arc::make_mut(&mut f.features).features.push(entry("kern", code));
        let (d, again) = round_trip(&compile_ttf(&f, &Options::default()).unwrap().bytes);
        assert!(d.font.kerning.is_empty(), "{code}: {:?}", d.font.kerning);
        // The lookups stand in the feature, or before it when more than one script has them.
        let features = &d.font.features;
        assert!(features.features.iter().any(|s| s.name == "kern"), "{code}: {features:#?}");
        let pairs = features.prefixes.iter().chain(&features.features).map(|s| s.code.matches("pos ").count()).sum::<usize>();
        assert_eq!(pairs, code.matches("pos ").count(), "{code}: {features:#?}");
        assert!(!kerned_pairs(&again).is_empty() || code.contains("-15 0 0 0"), "{code}");
    }
}

#[test]
fn a_feature_after_a_shared_lookup_keeps_the_lookup_order() {
    // liga's lookup comes first, then one ss01 and salt share, then calt's: liga's lookup has
    // to go into the prefix before the shared one, and calt's stays in calt.
    let mut f = glyphs();
    let features = Arc::make_mut(&mut f.features);
    features.features.push(entry("liga", "sub f i by f_i;"));
    features.features.push(entry("ss01", "lookup SHARED { sub a by a.sc; } SHARED;"));
    features.features.push(entry("salt", "lookup SHARED;"));
    features.features.push(entry("calt", "sub b by b.sc;"));
    let bytes = compile_ttf(&f, &Options::default()).unwrap().bytes;

    let (d, again) = round_trip(&bytes);
    let fea = &d.font.features;
    let prefix = code(&fea.prefixes, PREFIX);
    assert!(prefix.contains("sub f i by f_i;") && prefix.contains("sub a by a.sc;"), "{prefix}");
    assert!(code(&fea.features, "calt").contains("sub b by b.sc;"), "{fea:#?}");
    assert!(code(&fea.features, "liga").starts_with("lookup ") && !code(&fea.features, "liga").contains('{'), "{fea:#?}");
    assert_eq!(summary(&again), summary(&bytes));
}

#[test]
fn lookups_that_call_each_other_in_a_loop_open_with_the_call_commented_out() {
    use write_fonts::tables::gsub as ws;
    use write_fonts::tables::layout as wl;
    use write_fonts::types::{GlyphId16 as WGid, Tag as WTag};

    let base = compile_ttf(&glyphs(), &Options::default()).unwrap().bytes;
    let n = names(&base);
    let a = WGid::new(n.iter().position(|x| x == "a").unwrap() as u16);
    let call = |target: u16| {
        let cov: wl::CoverageTable = [a].into_iter().collect();
        ws::SubstitutionLookup::ChainContextual(wl::Lookup::new(
            wl::LookupFlag::empty(),
            vec![wl::ChainedSequenceContext::format_3(vec![], vec![cov], vec![], vec![wl::SequenceLookupRecord::new(0, target)]).into()],
        ))
    };
    let gsub = ws::Gsub::new(
        wl::ScriptList::new(vec![wl::ScriptRecord::new(WTag::new(b"DFLT"), wl::Script::new(Some(wl::LangSys::new(vec![0])), vec![]))]),
        wl::FeatureList::new(vec![wl::FeatureRecord::new(WTag::new(b"calt"), wl::Feature::new(None, vec![0]))]),
        ws::SubstitutionLookupList::new(vec![call(1), call(0)]),
    );
    let mut b = write_fonts::FontBuilder::new();
    b.add_table(&gsub).unwrap();
    b.copy_missing_tables(skrifa::raw::FontRef::new(&base).unwrap());
    let looped = b.build();

    let d = crate::decompile(&looped, None).unwrap();
    assert!(!d.font.features.features.is_empty());
    assert!(d.warnings.iter().any(|w| w.contains("cannot be defined before it")), "{:?}", d.warnings);
    let all: String = d.font.features.prefixes.iter().chain(&d.font.features.features).map(|s| s.code.as_str()).collect();
    assert!(all.contains("# sub a' lookup "), "{all}");
}

#[test]
fn a_font_without_features_opens_without_feature_entries() {
    let bytes = compile_ttf(&Font::new("Plain"), &Options::default()).unwrap().bytes;
    let d = crate::decompile(&bytes, None).unwrap();
    assert!(d.font.features.features.is_empty() && d.font.features.classes.is_empty(), "{:#?}", d.font.features);
    assert!(!d.warnings.iter().any(|w| w.contains("feature code")), "{:?}", d.warnings);
}

/// A font with `lookups` in GSUB, `calt` using lookup 0 and `liga` lookup 2.
fn with_gsub(base: &[u8], lookups: Vec<write_fonts::tables::gsub::SubstitutionLookup>) -> Vec<u8> {
    use write_fonts::tables::gsub as ws;
    use write_fonts::tables::layout as wl;
    use write_fonts::types::Tag as WTag;
    let gsub = ws::Gsub::new(
        wl::ScriptList::new(vec![wl::ScriptRecord::new(WTag::new(b"DFLT"), wl::Script::new(Some(wl::LangSys::new(vec![0, 1])), vec![]))]),
        wl::FeatureList::new(vec![
            wl::FeatureRecord::new(WTag::new(b"calt"), wl::Feature::new(None, vec![0])),
            wl::FeatureRecord::new(WTag::new(b"liga"), wl::Feature::new(None, vec![2])),
        ]),
        ws::SubstitutionLookupList::new(lookups),
    );
    let mut b = write_fonts::FontBuilder::new();
    b.add_table(&gsub).unwrap();
    b.copy_missing_tables(skrifa::raw::FontRef::new(base).unwrap());
    b.build()
}

#[test]
fn layout_the_feature_compiler_refuses_opens_as_code_that_exports() {
    use write_fonts::tables::gsub as ws;
    use write_fonts::tables::layout as wl;
    use write_fonts::types::GlyphId16 as WGid;

    let base = compile_ttf(&glyphs(), &Options::default()).unwrap().bytes;
    let n = names(&base);
    let g = |name: &str| WGid::new(n.iter().position(|x| x == name).unwrap() as u16);
    let flag = wl::LookupFlag::empty();
    // calt calls a lookup without subtables; liga has the same components twice in one set.
    let call: wl::CoverageTable = [g("a")].into_iter().collect();
    let calt = ws::SubstitutionLookup::ChainContextual(wl::Lookup::new(
        flag,
        vec![wl::ChainedSequenceContext::format_3(vec![], vec![call], vec![], vec![wl::SequenceLookupRecord::new(0, 1)]).into()],
    ));
    let empty = ws::SubstitutionLookup::Single(wl::Lookup::new(flag, vec![]));
    let lig = |to: &str| ws::Ligature::new(g(to), vec![g("i")]);
    let liga = ws::SubstitutionLookup::Ligature(wl::Lookup::new(
        flag,
        vec![ws::LigatureSubstFormat1::new([g("f")].into_iter().collect(), vec![ws::LigatureSet::new(vec![lig("f_i"), lig("a.alt")])])],
    ));
    let d = crate::decompile(&with_gsub(&base, vec![calt, empty, liga]), None).unwrap();
    let all: String = d.font.features.prefixes.iter().chain(&d.font.features.features).map(|s| format!("{}\n", s.code)).collect();
    assert!(all.contains("ignore sub a';") && all.contains("sub f i by f_i;") && !all.contains("by a.alt"), "{all}");
    compile_ttf(&d.font, &Options::default()).unwrap();

    // A substitution into a glyph id the font does not have: the entries open turned off.
    let past = WGid::new(n.len() as u16 + 5);
    let single =
        |to: WGid| ws::SubstitutionLookup::Single(wl::Lookup::new(flag, vec![ws::SingleSubst::format_2([g("a")].into_iter().collect(), vec![to])]));
    let mut kerned = glyphs();
    Arc::make_mut(&mut kerned.kerning).ltr.set("m01", "A", "V", -80.0);
    let base = compile_ttf(&kerned, &Options::default()).unwrap().bytes;
    let d = crate::decompile(&with_gsub(&base, vec![single(past), single(g("b")), single(g("c"))]), None).unwrap();
    let fea = &d.font.features;
    assert!(fea.features.iter().chain(&fea.prefixes).all(|s| s.disabled != (s.name == LANGUAGESYSTEMS)), "{fea:#?}");
    assert!(d.warnings.iter().any(|w| w.contains("glyph ids the font does not have")), "{:?}", d.warnings);
    assert_eq!(d.font.kerning.ltr.get("m01", "A", "V"), Some(-80.0));
    compile_ttf(&d.font, &Options::default()).unwrap();
}

#[test]
fn a_rule_whose_every_call_names_a_missing_lookup_opens_as_an_ignore_rule() {
    use write_fonts::tables::gsub as ws;
    use write_fonts::tables::layout as wl;
    use write_fonts::types::GlyphId16 as WGid;

    let base = compile_ttf(&glyphs(), &Options::default()).unwrap().bytes;
    let n = names(&base);
    let g = |name: &str| WGid::new(n.iter().position(|x| x == name).unwrap() as u16);
    let flag = wl::LookupFlag::empty();
    // calt's one rule calls lookup 9, which the lookup list (of three) does not have.
    let call: wl::CoverageTable = [g("a")].into_iter().collect();
    let calt = ws::SubstitutionLookup::ChainContextual(wl::Lookup::new(
        flag,
        vec![wl::ChainedSequenceContext::format_3(vec![], vec![call], vec![], vec![wl::SequenceLookupRecord::new(0, 9)]).into()],
    ));
    let single = ws::SubstitutionLookup::Single(wl::Lookup::new(flag, vec![ws::SingleSubst::format_2([g("a")].into_iter().collect(), vec![g("b")])]));
    let lig = ws::Ligature::new(g("f_i"), vec![g("i")]);
    let liga = ws::SubstitutionLookup::Ligature(wl::Lookup::new(
        flag,
        vec![ws::LigatureSubstFormat1::new([g("f")].into_iter().collect(), vec![ws::LigatureSet::new(vec![lig])])],
    ));
    let d = crate::decompile(&with_gsub(&base, vec![calt, single, liga]), None).unwrap();
    let all: String = d.font.features.prefixes.iter().chain(&d.font.features.features).map(|s| format!("{}\n", s.code)).collect();
    assert!(all.contains("ignore sub a';") && all.contains("does not exist"), "{all}");
    compile_ttf(&d.font, &Options::default()).unwrap();
}

#[test]
fn a_kern_entry_turned_back_on_kerns_each_pair_once() {
    use write_fonts::tables::gsub as ws;
    use write_fonts::tables::layout as wl;
    use write_fonts::types::{GlyphId16 as WGid, Tag as WTag};

    // A pair value the kerning cannot hold (a y placement), and a contextual rule after it, so
    // the kern feature keeps an entry.
    let mut f = glyphs();
    let features = Arc::make_mut(&mut f.features);
    features.prefixes.push(entry("context", "lookup TIGHT { pos T -20; } TIGHT;"));
    features.features.push(entry("kern", "pos A V <0 10 -80 0>;\npos T' lookup TIGHT o;"));
    let base = compile_ttf(&f, &Options::default()).unwrap().bytes;
    // A substitution into a glyph id the font does not have turns every entry off on open.
    let n = names(&base);
    let a = WGid::new(n.iter().position(|x| x == "a").unwrap() as u16);
    let past = WGid::new(n.len() as u16 + 5);
    let single = ws::SubstitutionLookup::Single(wl::Lookup::new(
        wl::LookupFlag::empty(),
        vec![ws::SingleSubst::format_2([a].into_iter().collect(), vec![past])],
    ));
    let gsub = ws::Gsub::new(
        wl::ScriptList::new(vec![wl::ScriptRecord::new(WTag::new(b"DFLT"), wl::Script::new(Some(wl::LangSys::new(vec![0])), vec![]))]),
        wl::FeatureList::new(vec![wl::FeatureRecord::new(WTag::new(b"calt"), wl::Feature::new(None, vec![0]))]),
        ws::SubstitutionLookupList::new(vec![single]),
    );
    let mut b = write_fonts::FontBuilder::new();
    b.add_table(&gsub).unwrap();
    b.copy_missing_tables(skrifa::raw::FontRef::new(&base).unwrap());
    let bytes = b.build();

    let mut d = crate::decompile(&bytes, None).unwrap();
    let fea = &d.font.features;
    assert!(fea.features.iter().chain(&fea.prefixes).all(|s| s.disabled != (s.name == LANGUAGESYSTEMS)), "{fea:#?}");
    // The kerning read stays, so the kern entry keeps the contextual rule but not the pairs.
    assert_eq!(d.font.kerning.ltr.get("m01", "A", "V"), Some(-80.0));
    let kern = code(&fea.features, "kern");
    assert!(kern.contains(AUTOMATIC_CODE) && kern.contains("pos T'") && !kern.contains("pos A V"), "{kern}");
    assert!(d.warnings.iter().any(|w| w.contains("kerning read from them stays")), "{:?}", d.warnings);

    // Every entry back on except the one that names the missing glyph: the export kerns A V once.
    let fea = Arc::make_mut(&mut d.font.features);
    for s in fea.classes.iter_mut().chain(fea.prefixes.iter_mut()).chain(fea.features.iter_mut()) {
        s.disabled = s.name == "calt";
    }
    let again = compile_ttf(&d.font, &Options::default()).unwrap().bytes;
    let back = crate::decompile(&again, None).unwrap();
    assert_eq!(back.font.kerning.ltr.get("m01", "A", "V"), Some(-80.0));
    assert!(code(&back.font.features.features, "kern").contains("pos T'"), "{:#?}", back.font.features);
}

/// A rule on a glyph whose name feature code cannot hold turns the entries off, but the list of
/// scripts names no glyph: the generated kerning and marks still reach Hebrew text, each once.
#[test]
fn the_language_systems_stay_on_when_a_glyph_name_turns_the_other_entries_off() {
    use glyphcraft_features::evaluate::PairEvaluator;
    use glyphcraft_model::Anchor;

    let mut f = glyphs();
    for (name, cp, width) in [("uni05D0.0", 0x05D0, 600.0), ("uni05D1", 0x05D1, 550.0), ("uni05B7", 0x05B7, 0.0)] {
        f.add_glyph(name, vec![cp], width).unwrap();
    }
    {
        let mut alef = f.glyph_mut("uni05D0.0").unwrap();
        // Else the glyph database gives the file the name its code point has.
        alef.info.production = Some("uni05D0.0".into());
        alef.layers[0].anchors.push(Anchor::new("bottom", 310.0, 0.0));
    }
    f.glyph_mut("uni05B7").unwrap().layers[0].anchors.push(Anchor::new("_bottom", 40.0, 10.0));
    let kerning = Arc::make_mut(&mut f.kerning);
    kerning.ltr.set("m01", "A", "V", -80.0);
    kerning.rtl.set("m01", "uni05D0.0", "uni05D1", -50.0);
    let features = Arc::make_mut(&mut f.features);
    features.prefixes.push(entry("systems", "languagesystem DFLT dflt;\nlanguagesystem hebr dflt;"));
    features.features.push(entry("ss01", "sub uni05D0.0 by uni05D1;"));
    let mut bytes = compile_ttf(&f, &Options::default()).unwrap().bytes;
    // The compiler writes no such name, so it goes into the finished file.
    let at = bytes.windows(9).position(|w| w == b"uni05D0.0").unwrap();
    bytes[at..at + 9].copy_from_slice(b"uni05D0#0");

    let (d, again) = round_trip(&bytes);
    let fea = &d.font.features;
    assert!(d.font.glyph("uni05D0#0").is_some() && code(&fea.features, "ss01").contains("uni05D0#0"), "{fea:#?}");
    assert!(fea.features.iter().chain(&fea.prefixes).all(|s| s.disabled != (s.name == LANGUAGESYSTEMS)), "{fea:#?}");
    assert!(code(&fea.prefixes, LANGUAGESYSTEMS).contains("languagesystem hebr dflt;"), "{fea:#?}");
    assert!(d.warnings.iter().any(|w| w.contains("except its list of scripts and languages") && w.contains("uni05D0#0")), "{:?}", d.warnings);

    let font = FontRef::new(&again).unwrap();
    let gpos = font.gpos().unwrap();
    let (scripts, list) = (gpos.script_list().unwrap(), gpos.feature_list().unwrap());
    let hebrew = scripts.script_records().iter().find(|r| r.script_tag() == Tag::new(b"hebr")).unwrap();
    let system = hebrew.script(scripts.offset_data()).unwrap().default_lang_sys().unwrap().unwrap();
    let tags: Vec<String> = system.feature_indices().iter().map(|i| list.feature_records()[usize::from(i.get())].feature_tag().to_string()).collect();
    assert_eq!(tags, ["kern", "mark"]);
    let gid = |cp: u32| u16::try_from(font.cmap().unwrap().map_codepoint(cp).unwrap().to_u32()).unwrap();
    let pairs = PairEvaluator::new(&again).unwrap();
    assert_eq!(pairs.value(Tag::new(b"hebr"), gid(0x05D0), gid(0x05D1)), -50);
    assert_eq!(pairs.value(Tag::new(b"latn"), gid(0x41), gid(0x56)), -80);
}

/// Thin (wght 100) and Black (900) with the glyphs the variable feature code below names.
pub(crate) fn variable_source() -> Font {
    let mut f = Font::new("Variable Code");
    f.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
    f.masters = Arc::new(vec![
        Master { id: "thin".into(), name: "Thin".into(), location: PerAxis::as_read(vec![100.0]), ..Master::default() },
        Master { id: "black".into(), name: "Black".into(), location: PerAxis::as_read(vec![900.0]), ..Master::default() },
    ]);
    let layer = |master: &str, width: f64| {
        let mut l = Layer::new(master, width);
        l.id = master.into();
        l.shapes = vec![Shape::Path(Path::rect(0.0, 0.0, width / 2.0, 700.0))];
        l
    };
    let glyph = |name: &str, unicode: u32, thin: f64, black: f64| {
        let mut g = Glyph::new(name);
        g.unicodes = if unicode == 0 { Vec::new() } else { vec![unicode] };
        g.layers = vec![layer("thin", thin), layer("black", black)];
        Arc::new(g)
    };
    f.glyphs = GlyphTable::from_glyphs(vec![
        glyph("a", 0x61, 300.0, 500.0),
        glyph("b", 0x62, 300.0, 500.0),
        glyph("a_b", 0, 600.0, 1000.0),
        glyph("acutecomb", 0x301, 100.0, 140.0),
    ]);
    let features = Arc::make_mut(&mut f.features);
    features.prefixes.push(entry(
        "shared",
        "markClass acutecomb <anchor 0 500> @TOP;\n\
         table GDEF { GlyphClassDef [a b], [a_b], [acutecomb], ; LigatureCaretByPos a_b (300 wght=900:340); } GDEF;",
    ));
    features.features.push(entry("cpsp", "pos a <0 0 (50 wght=900:80) 0>;\npos a b <0 0 (10 wght=900:40) 0>;"));
    // A lookup flag the mark writer never uses keeps the attachment feature code.
    features.features.push(entry("mark", "lookupflag IgnoreLigatures;\npos base a <anchor (250 wght=900:300) 500> mark @TOP;"));
    f
}

/// Wght 500 is normalized 0.5 and no master, as only `b` has an intermediate layer there; the value there is not halfway
/// between the masters'.
#[test]
fn a_value_that_peaks_between_the_masters_keeps_its_value_there() {
    let mut f = variable_source();
    let mut brace = Layer::new("thin", 380.0);
    brace.id = "b-500".into();
    brace.info.attrs.coordinates = PerAxis::as_read(vec![Some(500.0)]);
    brace.shapes = vec![Shape::Path(Path::rect(0.0, 0.0, 190.0, 700.0))];
    f.glyph_mut("b").unwrap().layers.push(brace);
    Arc::make_mut(&mut f.features).features.push(entry("ss01", "pos a <0 0 (50 wght=500:75 wght=900:80) 0>;"));
    let bytes = compile_variable(&f, None, &Options::default(), &Default::default()).unwrap().compiled.bytes;
    let d = crate::decompile(&bytes, None).unwrap();
    let ss01 = code(&d.font.features.features, "ss01");
    assert!(ss01.contains("<0 0 (50 wght=1n:80 wght=0.5n:75) 0>"), "{ss01}");
    // The values that change at the masters only are written without it.
    assert!(code(&d.font.features.features, "cpsp").contains("(50 wght=1n:80)"));
}

#[test]
fn variable_values_in_feature_code_open_as_variable_values_at_the_masters() {
    let bytes = compile_variable(&variable_source(), None, &Options::default(), &Default::default()).unwrap().compiled.bytes;
    let d = crate::decompile(&bytes, None).unwrap();
    let fea = &d.font.features;
    // The black master is at normalized 1; each value is its default and the value there.
    let cpsp = code(&fea.features, "cpsp");
    assert!(cpsp.contains("<0 0 (50 wght=1n:80) 0>"), "{cpsp}");
    assert!(cpsp.contains("<0 0 (10 wght=1n:40) 0>"), "{cpsp}");
    assert!(code(&fea.features, "mark").contains("<anchor (250 wght=1n:300) 500>"), "{fea:#?}");
    assert!(code(&fea.prefixes, PREFIX).contains("LigatureCaretByPos a_b (300 wght=1n:340)"), "{fea:#?}");
    assert!(!d.warnings.iter().any(|w| w.contains("variation index") || w.contains("device table")), "{:?}", d.warnings);
    // The caret's anchor varies with it.
    let carets: Vec<f64> = d.font.glyph("a_b").unwrap().layers.iter().flat_map(|l| &l.anchors).filter(|a| a.name == "caret_1").map(|a| a.x).collect();
    assert_eq!(carets, [300.0, 340.0]);

    // Compiled again, the code gives the same variable values.
    let again = compile_variable(&d.font, None, &Options::default(), &Default::default()).unwrap().compiled.bytes;
    let reopened = crate::decompile(&again, None).unwrap();
    assert_eq!(reopened.font.features, d.font.features);
}

/// P12.layout.1: a variable font opened with variable values in its feature code exports as a
/// static font at a master and at an instance between them.
#[test]
fn an_opened_variable_font_with_variable_feature_code_exports_static_fonts() {
    let mut source = variable_source();
    Arc::make_mut(&mut source.features).features.retain(|f| f.name != "mark");
    let bytes = compile_variable(&source, None, &Options::default(), &Default::default()).unwrap().compiled.bytes;
    let mut font = crate::decompile(&bytes, None).unwrap().font;
    assert!(code(&font.features.features, "cpsp").contains("wght=1n:80"), "{:#?}", font.features);
    let middle = font.masters[0].location.values().zip(font.masters[1].location.values()).map(|(a, b)| (a + b) / 2.0).collect::<Vec<f64>>();
    font.instances = Arc::new(vec![glyphcraft_model::Instance {
        name: "Medium".into(),
        weight_class: Some(glyphcraft_model::StyleClass::Number(500.0)),
        location: font.axes.at(middle),
        ..Default::default()
    }]);
    let master = |i: usize| Target::Master(font.masters[i].id.clone());
    // The advance `a` gets alone, and the one it gets before `b`.
    for (target, numbers) in [(master(0), ["50", "10"]), (Target::Instance(0), ["65", "25"]), (master(1), ["80", "40"])] {
        let made = glyphcraft_compile::compile(&font, &target, glyphcraft_compile::Flavour::TrueType, &Options::default());
        let made = made.unwrap_or_else(|e| panic!("{target:?}: {e:?}"));
        let opened = crate::decompile(&made.bytes, None).unwrap().font;
        let text = code(&opened.features.features, "cpsp");
        let words: Vec<&str> = text.split(|c: char| !c.is_ascii_alphanumeric()).collect();
        assert!(numbers.iter().all(|n| words.contains(n)) && !text.contains("wght"), "{target:?}: {text}");
    }
}

/// Each lookup a record adds names the substitute glyph of the next record, so each round finds one
/// more record that stays. Past the rounds, or the work they share, every record stays; one that
/// nothing names converts otherwise.
#[test]
fn records_that_name_one_another_take_a_bounded_number_of_rounds() {
    let names: Vec<String> = (0..300).map(|i| format!("g{i}")).collect();
    // (records in the chain, units of work, records left to convert)
    for (chain, units, convert) in [(10u16, write::MAX_LAYOUT_WORK, 1), (200, write::MAX_LAYOUT_WORK, 0), (10, 1_500, 0)] {
        // One glyph by the glyph `delta` after it.
        let sub = |glyph: u16, delta: u16| (1, 1, vec![1, 6, delta, 1, 1, glyph]);
        // Lookup 0 names glyph 11; record `k` adds lookup `k`, glyph 11 + `k` by the one before it.
        let mut lookups = vec![sub(1, 10)];
        lookups.extend((1..=chain).map(|k| sub(11 + k, 0xFFFF)));
        lookups.push(sub(2, 3));
        let mut records: Vec<((u16, u16), u16)> = (1..=chain).map(|k| ((11 + k, 10 + k), k)).collect();
        records.push(((2, 5), chain + 1));
        let bytes = write::tests::gsub(&lookups);
        let mut alternates = crate::feature_variations::tests::plan_of(&records);
        let mut leaving = Leaving { alternates: &mut alternates, layers: HashSet::new(), work: Work { units, ..Work::default() } };
        let made =
            rebuild(&FontRef::new(&bytes).unwrap(), &names, &[], &mut GivenBack::default(), false, &crate::anchors::Found::default(), &mut leaving)
                .unwrap();
        assert_eq!(alternates.len(), convert, "{chain} records, {units} units");
        // Every lookup is written but that of a record that converts.
        let rules = code(&made.features.prefixes, PREFIX).matches("sub g").count();
        assert_eq!(rules, lookups.len() - convert, "{chain} records, {units} units");
    }
}
