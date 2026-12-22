// Tests may unwrap and index, unlike shipped code.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing, clippy::string_slice)]

use glyphcraft_hinting::PsHintKind;
use glyphcraft_model::{Component, Font, Node, NodeKind, Path, Shape};

use super::*;
use crate::Files;
use crate::ufo::{read_reporting, write};

const FILE: &str = "glyphs/S_.glif";

/// Three bars as otfautohint 5.0.1 writes them with `-w` (zones at 0 and 700, stems 80 and 90):
/// two hint changes, a bottom and a top ghost.
const S: &str = r#"<?xml version='1.0' encoding='UTF-8'?>
<glyph name="S" format="2">
  <advance width="450.5"/>
  <outline>
    <contour>
      <point x="60" y="0" type="line" name="hintRef0000"/>
      <point x="150" y="0" type="line"/>
      <point x="150" y="330" type="line"/>
      <point x="60" y="330" type="line"/>
    </contour>
    <contour>
      <point x="100" y="370" type="line" name="hintRef0001"/>
      <point x="190" y="370" type="line"/>
      <point x="190" y="700" type="line"/>
      <point x="100" y="700" type="line"/>
    </contour>
    <contour>
      <point x="300" y="0" type="line"/>
      <point x="390" y="0" type="line"/>
      <point x="390" y="240" type="line" name="hintRef0002"/>
      <point x="300" y="240" type="line"/>
    </contour>
  </outline>
  <lib>
    <dict>
      <key>com.adobe.type.autohint.v2</key>
      <dict>
        <key>hintSetList</key>
        <array>
          <dict>
            <key>pointTag</key>
            <string>hintRef0000</string>
            <key>stems</key>
            <array>
              <string>hstem 21 -21</string>
              <string>hstem 700 -20</string>
              <string>vstem 60 90</string>
              <string>vstem 300 90</string>
            </array>
          </dict>
          <dict>
            <key>pointTag</key>
            <string>hintRef0001</string>
            <key>stems</key>
            <array>
              <string>hstem 21 -21</string>
              <string>hstem 700 -20</string>
              <string>vstem 100 90</string>
              <string>vstem 300 90</string>
            </array>
          </dict>
          <dict>
            <key>pointTag</key>
            <string>hintRef0002</string>
            <key>stems</key>
            <array>
              <string>hstem 0 240</string>
              <string>hstem 700 -20</string>
              <string>vstem 100 90</string>
              <string>vstem 300 90</string>
            </array>
          </dict>
        </array>
        <key>id</key>
        <string>w450.5l600l1500l150330l60330l100370l190370l190700l100700l3000l3900l390240l300240</string>
      </dict>
    </dict>
  </lib>
</glyph>
"#;

fn text(b: &[u8]) -> String {
    String::from_utf8(b.to_vec()).unwrap()
}

/// A UFO whose `S` is the GLIF `glif`.
fn with(glif: &str) -> Files {
    let mut font = Font::new("PS Hints");
    font.glyph_mut("S").unwrap().layers.truncate(1);
    let mut files = write(&font).unwrap();
    assert!(files.contains_key(FILE));
    files.insert(FILE.into(), glif.as_bytes().to_vec());
    files
}

/// Reads `files`, checks that writing gives them back unchanged, and answers the font and its
/// warnings.
fn unchanged(files: &Files) -> (Font, Vec<String>) {
    let (font, warnings) = read_reporting(files).unwrap();
    let out = write(&font).unwrap();
    for (path, bytes) in files {
        assert_eq!(text(bytes), text(&out[path]), "{path}");
    }
    (font, warnings)
}

fn layer(font: &Font) -> &Layer {
    &font.glyph("S").unwrap().layers[0]
}

/// Each hint as (horizontal, kind, lower edge, upper edge), sorted.
fn stems(l: &Layer) -> Vec<String> {
    let mut out: Vec<String> = ps_hints(l)
        .unwrap()
        .iter()
        .map(|(_, h)| {
            let (a, b) = h.edges(l).unwrap();
            let kind = match h.kind {
                PsHintKind::Stem => "stem",
                PsHintKind::GhostTop => "top",
                PsHintKind::GhostBottom => "bottom",
            };
            format!("{} {kind} {a} {b}", if h.horizontal { "h" } else { "v" })
        })
        .collect();
    out.sort();
    out
}

#[test]
fn a_glif_otfautohint_wrote_opens_with_its_stems_and_ghosts_and_is_written_back_unchanged() {
    let (font, warnings) = unchanged(&with(S));
    assert!(warnings.is_empty(), "{warnings:?}");
    let l = layer(&font);
    assert_eq!(stems(l), ["h bottom 0 0", "h stem 0 240", "h top 700 700", "v stem 100 190", "v stem 300 390", "v stem 60 150"]);
    assert!(ps_hints(l).unwrap().iter().all(|(_, h)| matches!(h.origin, Edge::Node(_))), "the edges are linked to nodes");
    assert!(l.info.user_data.get(AUTOHINT).is_none() && is_current(l));
}

#[test]
fn a_dictionary_that_does_not_belong_to_the_glyph_gives_no_hints_and_a_warning() {
    let stem_list = |n: usize| (0..n).map(|i| format!("<string>vstem {i} 1</string>")).collect::<String>();
    for (from, to, why) in [
        ("x=\"390\" y=\"240\"", "x=\"391\" y=\"240\"".to_string(), "not the one that was hinted"),
        ("width=\"450.5\"", "width=\"450\"".to_string(), "not the one that was hinted"),
        ("name=\"hintRef0002\"", "name=\"other\"".to_string(), "a point the outline does not have"),
        ("hstem 0 240", "hstem 0".to_string(), "positions and widths"),
        ("hstem 0 240", "hstem 0 nan".to_string(), "positions and widths"),
        ("hstem 0 240", "stem 0 240".to_string(), "positions and widths"),
        ("<string>hstem 0 240</string>", stem_list(MAX_STEMS + 1), "more than"),
        ("    </contour>\n  </outline>", "    </contour>\n    <component base=\"A\"/>\n  </outline>".to_string(), "components"),
        ("<key>id</key>", "<key>formatVersion</key>\n        <string>2</string>\n        <key>id</key>".to_string(), "formatVersion"),
    ] {
        assert_eq!(S.matches(from).count(), 1, "{from}");
        let (font, warnings) = read_reporting(&with(&S.replace(from, &to))).unwrap();
        let l = layer(&font);
        assert!(!has_ps_hints(l), "{to}");
        assert!(l.info.user_data.get(AUTOHINT).is_some() && l.info.user_data.get(RECORD_KEY).is_none(), "{to}");
        assert!(warnings.iter().any(|w| w.contains("`S`") && w.contains(why)), "{to}: {warnings:?}");
    }
    // The dictionary stays in the file.
    let (_, warnings) = unchanged(&with(&S.replace("x=\"390\" y=\"240\"", "x=\"391\" y=\"240\"")));
    assert_eq!(warnings.len(), 1, "{warnings:?}");
}

#[test]
fn an_edited_outline_keeps_its_hints_and_loses_the_dictionary() {
    let (mut font, _) = read_reporting(&with(S)).unwrap();
    {
        let mut g = font.glyph_mut("S").unwrap();
        let Shape::Path(p) = &mut g.layers[0].shapes[2] else { panic!("a path") };
        p.nodes[2].y = 260.0;
        p.nodes[3].y = 260.0;
    }
    let files = write(&font).unwrap();
    let glif = text(&files[FILE]);
    assert!(!glif.contains(AUTOHINT) && !glif.contains(RECORD_KEY) && glif.contains("com.schriftgestaltung.hints"), "{glif}");
    let (font, warnings) = unchanged(&files);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert!(stems(layer(&font)).contains(&"h stem 0 260".to_string()));
}

#[test]
fn removed_hints_take_the_dictionary_with_them() {
    let (mut font, _) = read_reporting(&with(S)).unwrap();
    set_ps_hints(&mut font.glyph_mut("S").unwrap().layers[0], &[]).unwrap();
    let glif = text(&write(&font).unwrap()[FILE]);
    assert!(!glif.contains(AUTOHINT) && !glif.contains("com.schriftgestaltung.hints"), "{glif}");
}

#[test]
fn hints_the_glyph_has_of_its_own_come_first() {
    let own = "      <key>com.schriftgestaltung.hints</key>\n      <array>\n        <dict>\n          <key>horizontal</key>\n          <false/>\n          <key>name</key>\n          <string></string>\n          <key>options</key>\n          <integer>0</integer>\n          <key>place</key>\n          <array>\n            <integer>10</integer>\n            <integer>30</integer>\n          </array>\n          <key>stem</key>\n          <integer>-2</integer>\n          <key>type</key>\n          <string>Stem</string>\n        </dict>\n      </array>\n    </dict>\n  </lib>";
    let (font, warnings) = unchanged(&with(&S.replace("    </dict>\n  </lib>", own)));
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(stems(layer(&font)), ["v stem 10 40"]);
}

#[test]
fn the_autohinters_marks_name_points_and_write_read_write_is_stable() {
    let (mut font, _) = read_reporting(&with(&S.replace(" name=\"hintRef0001\"", " name=\"corner\""))).unwrap();
    let stem = |h: &[(f64, f64)], v: &[(f64, f64)]| Some(HintStems { h: h.to_vec(), v: v.to_vec(), counters: (false, v.len() == 3) });
    let marks = [
        HintMark { node: NodeRef::new(0, 0), stems: stem(&[(700.0, -20.0)], &[(60.0, 90.0)]), flex: false },
        HintMark { node: NodeRef::new(1, 0), stems: stem(&[(0.5, 239.75)], &[(60.0, 90.0), (100.0, 90.0), (300.0, 90.0)]), flex: false },
        HintMark { node: NodeRef::new(2, 1), stems: None, flex: true },
    ];
    let before = layer(&font).clone();
    set_autohint(&mut font.glyph_mut("S").unwrap().layers[0], &marks).unwrap();
    assert_eq!(stems(layer(&font)), ["h stem 0 240", "h top 700 700", "v stem 100 190", "v stem 300 390", "v stem 60 150"]);
    let files = write(&font).unwrap();
    let glif = text(&files[FILE]);
    for needle in [
        "<string>corner</string>",
        "<string>hstem 0.5 239.75</string>",
        "<string>vstem3 60 90 100 90 300 90</string>",
        "<key>flexList</key>",
        "x=\"390\" y=\"0\" type=\"line\" name=\"hintRef0002\"",
    ] {
        assert!(glif.contains(needle), "{needle}: {glif}");
    }
    assert!(!glif.contains("x=\"390\" y=\"240\" type=\"line\" name"), "the names of the earlier run go: {glif}");
    let (again, warnings) = unchanged(&files);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(stems(layer(&again)), stems(layer(&font)));

    // What cannot be written changes nothing.
    let mut twice = before.clone();
    let Shape::Path(p) = &mut twice.shapes[0] else { panic!("a path") };
    p.nodes[0].info.name = Some("corner".into());
    let mut composite = before.clone();
    composite.shapes.push(Shape::Component(Component::new("A", 0.0, 0.0)));
    let mut open = before.clone();
    let Shape::Path(p) = &mut open.shapes[0] else { panic!("a path") };
    p.closed = false;
    for bad in [twice, composite, open] {
        let mut l = bad.clone();
        assert!(set_autohint(&mut l, &marks).is_err());
        assert_eq!(l, bad);
    }
    let mut l = before.clone();
    assert!(set_autohint(&mut l, &[HintMark { node: NodeRef::new(7, 0), stems: None, flex: true }]).is_err());
    assert_eq!(l, before);
}

#[test]
fn the_specifications_example_reads_with_its_stem_and_ghost() {
    // UFO 3 › GLIF › the `period` of the example, its hint sets on named points.
    let points = [
        (237, 152, "", ""),
        (193, 187, "", ""),
        (134, 187, "curve", "hintSet0000"),
        (74, 187, "", ""),
        (30, 150, "", ""),
        (30, 88, "curve", ""),
        (30, 23, "", ""),
        (74, -10, "", ""),
        (134, -10, "curve", "hintSet0004"),
        (193, -10, "", ""),
        (237, 25, "", ""),
        (237, 88, "curve", ""),
    ];
    let outline: String = points
        .iter()
        .map(|(x, y, kind, name)| {
            let attr = |k: &str, v: &str| if v.is_empty() { String::new() } else { format!(" {k}=\"{v}\"") };
            format!("      <point x=\"{x}\" y=\"{y}\"{}{}/>\n", attr("type", kind), attr("name", name))
        })
        .collect();
    let glif = |id: &str| {
        let set = |tag: &str, stems: [&str; 2]| {
            let stems: String = stems.iter().map(|s| format!("              <string>{s}</string>\n")).collect();
            format!(
                "          <dict>\n            <key>pointTag</key>\n            <string>{tag}</string>\n            <key>stems</key>\n            <array>\n{stems}            </array>\n          </dict>\n"
            )
        };
        let sets = set("hintSet0000", ["hstem -10 197", "vstem 30 207"]) + &set("hintSet0004", ["hstem 11 -21", "vstem 30 207"]);
        format!(
            "<?xml version='1.0' encoding='UTF-8'?>\n<glyph name=\"S\" format=\"2\">\n  <advance width=\"268\"/>\n  <outline>\n    <contour>\n{outline}    </contour>\n  </outline>\n  <lib>\n    <dict>\n      <key>public.postscript.hints</key>\n      <dict>\n        <key>formatVersion</key>\n        <string>1</string>\n        <key>hintSetList</key>\n        <array>\n{sets}        </array>\n        <key>id</key>\n        <string>{id}</string>\n      </dict>\n    </dict>\n  </lib>\n</glyph>\n"
        )
    };
    let example = "w268c237,88 237,152 193,187c134,187 74,187 30,150c30,88 30,23 74,-10c134,-10 193,-10 237,25";
    let in_file_order = "w268 237,152 193,187c134,187 74,187 30,150c30,88 30,23 74,-10c134,-10 193,-10 237,25c237,88";
    for id in [example, in_file_order] {
        let (font, warnings) = unchanged(&with(&glif(id)));
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(stems(layer(&font)), ["h bottom -10 -10", "h stem -10 187", "v stem 30 237"]);
    }
    let (font, warnings) = unchanged(&with(&glif("w268")));
    assert!(!has_ps_hints(layer(&font)) && warnings.len() == 1, "{warnings:?}");
}

#[test]
fn the_id_is_the_one_otfautohint_writes() {
    let mut l = Layer::new("m01", 450.5);
    let bar = |x0: f64, y0: f64, x1: f64, y1: f64| {
        Shape::Path(Path::new(true, [(x0, y0), (x1, y0), (x1, y1), (x0, y1)].iter().map(|&(x, y)| Node::new(x, y, NodeKind::Line)).collect()))
    };
    l.shapes = vec![bar(300.0, 0.5, 390.0, 240.25)];
    assert_eq!(outline_id(&l, l.width, Form::Autohint).as_deref(), Some("w450.5l3000.5l3900.5l390240.25l300240.25"));
    // An `O` of two contours, written by otfautohint 5.0.1: 128 characters and more are hashed.
    let ring = |points: [(f64, f64); 12]| {
        let kind = |i: usize| if i.is_multiple_of(3) { NodeKind::Curve } else { NodeKind::OffCurve };
        Shape::Path(Path::new(true, points.iter().enumerate().map(|(i, &(x, y))| Node::new(x, y, kind(i))).collect()))
    };
    l.width = 600.0;
    l.shapes = vec![
        ring([
            (300.0, -10.0),
            (450.0, -10.0),
            (550.0, 120.0),
            (550.0, 350.0),
            (550.0, 580.0),
            (450.0, 710.0),
            (300.0, 710.0),
            (150.0, 710.0),
            (50.0, 580.0),
            (50.0, 350.0),
            (50.0, 120.0),
            (150.0, -10.0),
        ]),
        ring([
            (300.0, 70.0),
            (200.0, 70.0),
            (140.0, 170.0),
            (140.0, 350.0),
            (140.0, 530.0),
            (200.0, 630.0),
            (300.0, 630.0),
            (400.0, 630.0),
            (460.0, 530.0),
            (460.0, 350.0),
            (460.0, 170.0),
            (400.0, 70.0),
        ]),
    ];
    let id = "fd07c14dffd483ac378941c5ba52c4f1317b4d38570907c86241ccf149d0f1bac6187ab9f29f974cc9ba2fcda8fc20b0025bf0a8dd1421aa6c22dfb9219120b3";
    assert_eq!(outline_id(&l, l.width, Form::Autohint).as_deref(), Some(id));
}

#[test]
fn hints_move_to_a_layer_with_the_same_outline_only() {
    let (font, _) = read_reporting(&with(S)).unwrap();
    let from = layer(&font);
    let mut plain = from.clone();
    clear(&mut plain);
    set_ps_hints(&mut plain, &[]).unwrap();
    for n in paths_mut(&mut plain).flat_map(|p| p.nodes.iter_mut()) {
        n.info.name = None;
    }
    let mut same = plain.clone();
    assert!(take_autohint(&mut same, from) && is_current(&same));
    assert_eq!(stems(&same), stems(from));
    let mut wider = plain.clone();
    wider.width += 1.0;
    let before = wider.clone();
    assert!(!take_autohint(&mut wider, from));
    assert_eq!(wider, before);
}

#[test]
fn hints_of_a_replaced_outline_go_with_it() {
    let (font, _) = read_reporting(&with(S)).unwrap();
    let hinted = layer(&font).clone();
    let mut other = hinted.clone();
    clear(&mut other);
    other.info.hints.clear();

    // The same shapes: the hints still fit.
    let mut to = hinted.clone();
    assert!(!copy_hints(&mut to, &other));
    assert_eq!(to, hinted);

    // Another outline without hints: none are left, and neither is the TrueType program.
    paths_mut(&mut other).next().unwrap().nodes[0].x += 7.0;
    let mut to = hinted.clone();
    glyphcraft_hinting::imported::set_imported_program(&mut to, "SVTCA[0]".into());
    assert!(copy_hints(&mut to, &other));
    assert!(to.info.hints.is_empty() && to.info.user_data.get(RECORD_KEY).is_none());
    assert_eq!(glyphcraft_hinting::imported::imported_program(&to), glyphcraft_hinting::imported::ImportedProgram::Absent);

    // Another outline with hints brings its own, with nothing to tell.
    let mut from = other.clone();
    let own: Vec<_> = ps_hints(&hinted).unwrap().into_iter().map(|(_, h)| h).collect();
    set_ps_hints(&mut from, &own).unwrap();
    let mut to = hinted.clone();
    assert!(!copy_hints(&mut to, &from));
    assert_eq!(to.info.hints, from.info.hints);
    let mut bare = other;
    assert!(!copy_hints(&mut bare, &from));
    assert_eq!(bare.info.hints, from.info.hints);
}
