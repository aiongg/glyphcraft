//! What a project compile of `font.compile` works out from a UFO beside the metrics
//! (P12.compile.12): code points two glyph names share, the Unicode range and code page bits,
//! the underline of a UFO that states none, the CFF version and full name, and the outlines of
//! a CID-keyed font. Unless a test says otherwise, the expected values were read from fonts
//! AFDKO's makeotf 5.0.1 built from the same UFOs.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use glyphcraft_engine::Session;
use serde_json::{Value, json};
use skrifa::raw::TableProvider;
use skrifa::raw::ps::cff::CffFontRef;
use skrifa::raw::ps::cs::CommandSink;
use skrifa::raw::types::{Fixed, Tag};
use skrifa::{FontRef, GlyphId, MetadataProvider};

const FEATURES: &str = "languagesystem DFLT dflt;\n";

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-project-values-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn plist(body: &str) -> String {
    format!("<?xml version='1.0' encoding='UTF-8'?>\n<plist version=\"1.0\">\n{body}\n</plist>\n")
}

/// The font information of the UFOs: version 2.5, a full name, no underline values.
fn info() -> BTreeMap<&'static str, String> {
    [
        ("familyName", "<string>Synth</string>"),
        ("styleName", "<string>Light</string>"),
        ("postscriptFontName", "<string>Synth-Light</string>"),
        ("postscriptFullName", "<string>Synth Light Full</string>"),
        ("unitsPerEm", "<integer>1000</integer>"),
        ("versionMajor", "<integer>2</integer>"),
        ("versionMinor", "<integer>5</integer>"),
    ]
    .into_iter()
    .map(|(k, v)| (k, v.to_string()))
    .collect()
}

/// A UFO to write: its glyphs, all but the space the same box with an edge at 450.257, without
/// code points.
struct Ufo<'a> {
    glyphs: &'a [&'a str],
    info: BTreeMap<&'static str, String>,
    features: &'a str,
    /// Further `lib.plist` entries, and `groups.plist` as a dictionary.
    lib: String,
    groups: Option<String>,
}

impl<'a> Ufo<'a> {
    fn new(glyphs: &'a [&'a str]) -> Self {
        Ufo { glyphs, info: info(), features: FEATURES, lib: String::new(), groups: None }
    }

    fn write(&self, dir: &Path) -> PathBuf {
        let ufo = dir.join("font.ufo");
        std::fs::create_dir_all(ufo.join("glyphs")).unwrap();
        let write = |file: &str, text: String| std::fs::write(ufo.join(file), text).unwrap();
        write("metainfo.plist", plist("<dict><key>creator</key><string>org.example</string><key>formatVersion</key><integer>3</integer></dict>"));
        let body: String = self.info.iter().map(|(k, v)| format!("<key>{k}</key>{v}")).collect();
        write("fontinfo.plist", plist(&format!("<dict>{body}</dict>")));
        write("layercontents.plist", plist("<array><array><string>public.default</string><string>glyphs</string></array></array>"));
        let (mut contents, mut order) = (String::new(), String::new());
        for (i, name) in self.glyphs.iter().enumerate() {
            contents.push_str(&format!("<key>{name}</key><string>g{i}.glif</string>"));
            order.push_str(&format!("<string>{name}</string>"));
            let outline = if *name == "space" {
                ""
            } else {
                r#"<contour><point x="50" y="0" type="line"/><point x="50" y="700" type="line"/><point x="450.257" y="700" type="line"/><point x="450.257" y="0" type="line"/></contour>"#
            };
            write(
                &format!("glyphs/g{i}.glif"),
                format!(
                    "<?xml version='1.0' encoding='UTF-8'?>\n<glyph name=\"{name}\" format=\"2\"><advance width=\"500\"/><outline>{outline}</outline></glyph>\n"
                ),
            );
        }
        write("glyphs/contents.plist", plist(&format!("<dict>{contents}</dict>")));
        write("lib.plist", plist(&format!("<dict><key>public.glyphOrder</key><array>{order}</array>{}</dict>", self.lib)));
        if let Some(groups) = &self.groups {
            write("groups.plist", plist(groups));
        }
        write("features.fea", self.features.to_string());
        ufo
    }

    /// `font.compile` of the UFO to one CFF font with `params`; the font and the result, or the
    /// error when nothing was built.
    fn compile(&self, name: &str, params: Value) -> Result<(Vec<u8>, Value), String> {
        let dir = temp(name);
        let ufo = self.write(&dir);
        let mut s = Session::new();
        s.execute("file.open", &json!({ "path": ufo, "keepGlyphNames": true })).unwrap();
        let out = dir.join("out.otf");
        let mut all = json!({"formats": ["otf"], "destination": out, "timestamp": 0});
        for (k, v) in params.as_object().unwrap() {
            all[k] = v.clone();
        }
        let result = s.execute("font.compile", &all).map_err(|e| e.to_string());
        let built = std::fs::read(&out);
        std::fs::remove_dir_all(&dir).unwrap();
        let result = result?;
        built.map(|bytes| (bytes, result.clone())).map_err(|_| result.to_string())
    }

    /// A project compile with these option words.
    fn project(&self, name: &str, options: &[&str]) -> (Vec<u8>, Value) {
        self.compile(name, json!({ "projectOptions": options })).unwrap_or_else(|e| panic!("{name}: {e}"))
    }
}

/// Code point → glyph name.
fn cmap(bytes: &[u8]) -> Vec<(u32, String)> {
    let font = FontRef::new(bytes).unwrap();
    let names = font.glyph_names();
    let mut out: Vec<(u32, String)> = font.charmap().mappings().map(|(c, g)| (c, names.get(g).unwrap().to_string())).collect();
    out.sort();
    out
}

fn pairs(expected: &[(u32, &str)]) -> Vec<(u32, String)> {
    expected.iter().map(|(c, n)| (*c, n.to_string())).collect()
}

/// The `ulUnicodeRange` and `ulCodePageRange` words.
fn os2_bits(bytes: &[u8]) -> ([u32; 4], [u32; 2]) {
    let font = FontRef::new(bytes).unwrap();
    let os2 = font.os2().unwrap();
    (
        [os2.ul_unicode_range_1(), os2.ul_unicode_range_2(), os2.ul_unicode_range_3(), os2.ul_unicode_range_4()],
        [os2.ul_code_page_range_1().unwrap(), os2.ul_code_page_range_2().unwrap()],
    )
}

/// The underline position and thickness of `post`, and the strikeout thickness of `OS/2`.
fn underline(bytes: &[u8]) -> (i16, i16, i16) {
    let font = FontRef::new(bytes).unwrap();
    let post = font.post().unwrap();
    (post.underline_position().to_i16(), post.underline_thickness().to_i16(), font.os2().unwrap().y_strikeout_size())
}

/// The CFF table's full name, and its strings that are not standard ones.
fn cff_strings(bytes: &[u8]) -> (Option<String>, Vec<String>) {
    let font = FontRef::new(bytes).unwrap();
    let table = font.table_data(Tag::new(b"CFF ")).unwrap();
    let cff = CffFontRef::new_cff(table.as_bytes(), 0, None).unwrap();
    let index = cff.strings().unwrap();
    let strings = (0..index.count() as usize).filter_map(|i| index.get(i)).map(|s| String::from_utf8_lossy(s).into_owned()).collect();
    (cff.metadata().unwrap().full_name().map(str::to_string), strings)
}

/// The points of glyph `gid` as its charstring states them, fractions kept.
fn points(bytes: &[u8], gid: u32) -> Vec<(f32, f32)> {
    #[derive(Default)]
    struct Pen(Vec<(f32, f32)>);
    impl CommandSink for Pen {
        fn move_to(&mut self, x: Fixed, y: Fixed) {
            self.0.push((x.to_f32(), y.to_f32()));
        }
        fn line_to(&mut self, x: Fixed, y: Fixed) {
            self.0.push((x.to_f32(), y.to_f32()));
        }
        fn curve_to(&mut self, _: Fixed, _: Fixed, _: Fixed, _: Fixed, x: Fixed, y: Fixed) {
            self.line_to(x, y);
        }
        fn close(&mut self) {}
    }
    let font = FontRef::new(bytes).unwrap();
    let table = font.table_data(Tag::new(b"CFF ")).unwrap();
    let cff = CffFontRef::new_cff(table.as_bytes(), 0, None).unwrap();
    let gid = GlyphId::new(gid);
    let subfont = cff.subfont(cff.subfont_index(gid).unwrap_or(0), &[]).unwrap();
    let mut pen = Pen::default();
    cff.evaluate_charstring(&subfont, gid, &[], &mut pen).unwrap();
    pen.0
}

#[test]
fn a_listed_glyph_name_gives_its_code_point_up_to_the_glyph_named_uni_for_it() {
    let glyphs = [".notdef", "space", "A", "Delta", "uni2206"];
    let (bytes, result) = Ufo::new(&glyphs).project("uni", &[]);
    assert_eq!(cmap(&bytes), pairs(&[(0x20, "space"), (0x41, "A"), (0x2206, "uni2206")]));
    let warnings = result["fonts"][0]["warnings"].to_string() + &result["warnings"].to_string();
    assert!(warnings.contains("uniXXXX") && warnings.contains("Delta"), "{result}");

    // The legacy double mapping still gives it its second code point, and `uni00AD` keeps its own.
    let glyphs = [".notdef", "space", "A", "Delta", "uni2206", "hyphen", "uni00AD"];
    let (bytes, _) = Ufo::new(&glyphs).project("uni-double", &["legacy-double-mapping"]);
    assert_eq!(
        cmap(&bytes),
        pairs(&[(0x20, "space"), (0x2D, "hyphen"), (0x41, "A"), (0xA0, "space"), (0xAD, "uni00AD"), (0x394, "Delta"), (0x2206, "uni2206")])
    );

    // Only a `uniXXXX` name takes it: with `u2206` both glyphs claim the code point.
    let error = Ufo::new(&[".notdef", "space", "A", "Delta", "u2206"]).compile("u", json!({"projectOptions": []})).unwrap_err();
    assert!(error.contains("U+2206") && error.contains("Delta") && error.contains("u2206"), "{error}");
}

#[test]
fn the_goadb_decides_between_a_listed_name_and_a_uni_name() {
    let build = |name: &str, glyphs: &[&str], lines: &str, options: &[&str]| {
        let dir = temp(&format!("{name}-goadb"));
        let goadb = dir.join("GlyphOrderAndAliasDB");
        std::fs::write(&goadb, format!(".notdef .notdef\nspace space\nA A\n{lines}")).unwrap();
        let mut words = vec!["release"];
        words.extend(options);
        let (bytes, _) = Ufo::new(glyphs).compile(name, json!({"projectOptions": words, "goadb": goadb})).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        cmap(&bytes)
    };
    let both = [".notdef", "space", "A", "Delta", "uni2206"];
    // Code points of its own keep a glyph out of the contest.
    assert_eq!(
        build("own", &both, "Delta Delta uni0042\nuni2206 uni2206 uniE000\n", &[]),
        pairs(&[(0x20, "space"), (0x41, "A"), (0x42, "Delta"), (0xE000, "uni2206")])
    );
    // The name alone takes the code point, even when that glyph is mapped elsewhere.
    assert_eq!(build("elsewhere", &both, "Delta Delta\nuni2206 uni2206 uniE000\n", &[]), pairs(&[(0x20, "space"), (0x41, "A"), (0xE000, "uni2206")]));
    // The final name counts when the glyphs are renamed.
    assert_eq!(
        build("final", &[".notdef", "space", "A", "Delta", "inc"], "Delta Delta\nuni2206 inc\n", &[]),
        pairs(&[(0x20, "space"), (0x41, "A"), (0x2206, "uni2206")])
    );
    // A glyph with code points in the file is not mapped twice.
    assert_eq!(
        build("double", &[".notdef", "space", "A", "Delta"], "Delta Delta uni0042\n", &["legacy-double-mapping"]),
        pairs(&[(0x20, "space"), (0x41, "A"), (0x42, "Delta"), (0xA0, "space")])
    );
}

#[test]
fn the_range_and_code_page_bits_are_counted_and_the_sources_are_not_read() {
    let letters: Vec<String> = ('A'..='Z').chain('a'..='z').map(String::from).collect();
    let mut glyphs = vec![".notdef"];
    glyphs.extend(letters.iter().map(String::as_str).take(43));
    let mut ufo = Ufo::new(&glyphs);
    ufo.info.insert("openTypeOS2UnicodeRanges", "<array><integer>5</integer></array>".into());
    ufo.info.insert("openTypeOS2CodePageRanges", "<array><integer>2</integer></array>".into());
    assert_eq!(os2_bits(&ufo.project("ranges-43", &[]).0), ([1, 0, 0, 0], [1, 0]));
    ufo.glyphs = &glyphs[..43];
    assert_eq!(os2_bits(&ufo.project("ranges-42", &[]).0), ([0; 4], [1, 0]), "42 of 128 characters are too few");
    ufo.features = "languagesystem DFLT dflt;\ntable OS/2 { UnicodeRange 1 3; CodePageRange 1250; } OS/2;\n";
    assert_eq!(os2_bits(&ufo.project("ranges-code", &[]).0), ([0xA, 0, 0, 0], [2, 0]), "the feature code's bits win");
    // An ordinary compile writes the bits the source states.
    ufo.features = FEATURES;
    assert_eq!(os2_bits(&ufo.compile("ranges-ordinary", json!({})).unwrap().0), ([1 << 5, 0, 0, 0], [1 << 2, 0]));
}

#[test]
fn a_ufo_without_underline_values_gets_the_cff_defaults_at_any_em() {
    let glyphs = [".notdef", "space", "A"];
    // Position −100 and thickness 50 are the CFF defaults; `post` holds the top edge.
    for (name, upm) in [("underline-1000", 1000), ("underline-2048", 2048)] {
        let mut ufo = Ufo::new(&glyphs);
        ufo.info.insert("unitsPerEm", format!("<integer>{upm}</integer>"));
        assert_eq!(underline(&ufo.project(name, &[]).0), (-75, 50, 50), "{upm} units per em");
    }
    // Each value on its own; −75 is also what the UFO reader gives a UFO without a position.
    let mut ufo = Ufo::new(&glyphs);
    ufo.info.insert("postscriptUnderlineThickness", "<integer>80</integer>".into());
    assert_eq!(underline(&ufo.project("underline-thickness", &[]).0), (-60, 80, 80));
    let mut ufo = Ufo::new(&glyphs);
    ufo.info.insert("postscriptUnderlinePosition", "<integer>-75</integer>".into());
    assert_eq!(underline(&ufo.project("underline-position", &[]).0), (-50, 50, 50));
    // An ordinary compile keeps ufo2ft's shares of the em.
    let mut ufo = Ufo::new(&glyphs);
    ufo.info.insert("unitsPerEm", "<integer>2048</integer>".into());
    let (position, thickness, _) = underline(&ufo.compile("underline-ordinary", json!({})).unwrap().0);
    assert_eq!((position, thickness), (-154, 102));
}

#[test]
fn the_cff_full_name_and_version_are_those_the_ufo_states() {
    let glyphs = [".notdef", "space", "A"];
    let build = |name: &str, without: &[&str], params: Value| {
        let mut ufo = Ufo::new(&glyphs);
        ufo.info.retain(|k, _| !without.contains(k));
        cff_strings(&ufo.compile(name, params).unwrap().0)
    };
    let project = || json!({"projectOptions": []});
    let has = |strings: &[String], text: &str| strings.iter().any(|s| s == text);

    let (full, strings) = build("cff-all", &[], project());
    assert_eq!(full.as_deref(), Some("Synth Light Full"));
    assert!(has(&strings, "2.5"), "{strings:?}");
    let (_, strings) = build("cff-major", &["versionMinor"], project());
    assert!(has(&strings, "2"), "{strings:?}");
    let (_, strings) = build("cff-minor", &["versionMajor"], project());
    assert!(has(&strings, "5"), "{strings:?}");
    let nothing = ["postscriptFullName", "versionMajor", "versionMinor"];
    let (full, strings) = build("cff-none", &nothing, project());
    assert_eq!(full, None);
    assert_eq!(strings, ["Synth"], "only the family name");

    // An ordinary compile makes up both.
    let (full, strings) = build("cff-ordinary", &nothing, json!({}));
    assert_eq!(full.as_deref(), Some("Synth Light"));
    assert!(has(&strings, "0.0"), "{strings:?}");
}

/// A CID-keyed UFO of the made-up `Test-Latin1-2` collection with `count` glyphs, glyph n being
/// CID n, in one sub-font, and a Unicode CMap that maps U+0041 to CID 1 and what `ranges` says.
fn cid_compile(name: &str, count: usize, ranges: &str, params: Value) -> Vec<u8> {
    let names: Vec<String> = (0..count).map(|i| if i == 0 { ".notdef".to_string() } else { format!("cid{i:05}") }).collect();
    let glyphs: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut ufo = Ufo::new(&glyphs);
    let cids: String = glyphs.iter().enumerate().map(|(i, g)| format!("<key>{g}</key><integer>{i}</integer>")).collect();
    ufo.lib = format!(
        "<key>com.adobe.type.ROS</key><string>Test-Latin1-2</string>\
         <key>com.adobe.type.CIDFontName</key><string>Synth-Light</string>\
         <key>com.adobe.type.postscriptCIDMap</key><dict>{cids}</dict>\
         <key>com.adobe.type.postscriptFDArray</key><array><dict><key>FontName</key><string>Synth-Light-A</string></dict></array>"
    );
    let members: String = glyphs.iter().map(|g| format!("<string>{g}</string>")).collect();
    ufo.groups = Some(format!("<dict><key>FDArraySelect.0.A</key><array>{members}</array></dict>"));
    let dir = temp(&format!("{name}-cmap"));
    let file = dir.join("UniTest-UTF32-H");
    std::fs::write(
        &file,
        format!(
            "/CIDSystemInfo 3 dict dup begin /Registry (Test) def /Ordering (Latin1) def /Supplement 2 def end def\n\
             /CMapName /UniTest-UTF32-H def\n1 begincidchar\n<00000041> 1\nendcidchar\n{ranges}\n"
        ),
    )
    .unwrap();
    let mut params = params;
    params["cidCmap"] = json!(file);
    let (bytes, _) = ufo.compile(name, params).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    bytes
}

#[test]
fn a_cid_keyed_project_compile_keeps_two_decimals_and_the_cff_strings() {
    let bytes = cid_compile("cid", 3, "", json!({"projectOptions": []}));
    let drawn = points(&bytes, 1);
    // The CFF table stores 400.26 in 16.16 bits.
    let right = drawn.iter().map(|p| p.0).fold(0.0, f32::max);
    assert!((right - 450.26).abs() < 0.001, "{drawn:?}");
    let (full, strings) = cff_strings(&bytes);
    assert_eq!(full.as_deref(), Some("Synth Light Full"));
    assert!(strings.iter().any(|s| s == "2.5"), "{strings:?}");

    let ordinary = cid_compile("cid-ordinary", 3, "", json!({}));
    let right = points(&ordinary, 1).iter().map(|p| p.0).fold(0.0, f32::max);
    assert_eq!(right, 450.0, "an ordinary CID-keyed compile rounds to units");
}

#[test]
fn a_cid_keyed_fonts_macintosh_script_tells_the_chinese_code_page() {
    // An ideograph and 15 Bopomofo letters.
    let ranges = "1 begincidchar\n<00004E00> 3\nendcidchar\n1 begincidrange\n<00003105> <00003113> 4\nendcidrange";
    let unicode = [0, 0x0808_0000, 0, 0];
    let bytes = cid_compile("cid-traditional", 19, ranges, json!({"projectOptions": []}));
    assert_eq!(os2_bits(&bytes), (unicode, [0x0010_0001, 0]));
    let bytes = cid_compile("cid-simplified", 19, ranges, json!({"projectOptions": [], "cidMacScript": 25}));
    assert_eq!(os2_bits(&bytes), (unicode, [0x0004_0001, 0]));
}

/// An ordinary compile of a UFO takes ufo2ft's embedding default, preview and print; a stated
/// value, an empty one included, is kept.
#[test]
fn a_ufo_without_an_embedding_type_is_preview_and_print() {
    let glyphs = [".notdef", "space", "A"];
    for (name, stated, fs_type) in
        [("fstype-none", None, 4), ("fstype-editable", Some("<array><integer>3</integer></array>"), 8), ("fstype-installable", Some("<array/>"), 0)]
    {
        let mut ufo = Ufo::new(&glyphs);
        if let Some(value) = stated {
            ufo.info.insert("openTypeOS2Type", value.to_string());
        }
        let bytes = ufo.compile(name, json!({})).unwrap().0;
        assert_eq!(FontRef::new(&bytes).unwrap().os2().unwrap().fs_type(), fs_type, "{name}");
    }
}
