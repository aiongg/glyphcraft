//! What the reader does with GLIF files the format does not allow, one table of cases.
//!
//! The cases follow fontTools' `ufoLib` tests at 9d3adb44ed3ce295dd2f3ef78a2d4acb8f567efd (MIT;
//! see `NOTICE`): `Tests/ufoLib/GLIF1_test.py`, `GLIF2_test.py` and `glifLib_test.py`. ufoLib
//! refuses every file named "bad" there; here a file is refused only where a value the outline
//! needs is missing or not a number, and anything else is kept, named and not used.
//!
//! Accepted differences from ufoLib:
//! - A contour of one off-curve point, which ufoLib allows, is kept as written: it draws nothing.
//! - Off-curve points at the end of an open contour of a format 1 file, which ufoLib drops, keep
//!   the contour as written in both formats.
//! - An anchor in a format 1 file is read.
// Tests may unwrap and index, unlike shipped code.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing, clippy::string_slice)]

use super::*;

/// A pretty-printed file with this inside its `<glyph name="a">`.
fn glif(format: u32, body: &str) -> String {
    let root = xml::parse_element(&format!("<glyph name=\"a\" format=\"{format}\">{body}</glyph>")).unwrap();
    xml::Document::new(xmlplist::DECLARATION, root).write_pretty("  ")
}

fn written(g: &Glif) -> String {
    write(Head::of(g), &g.layer, g.format, &g.style).unwrap()
}

/// What the reader took from a file, in one line.
fn describe(g: &Glif) -> String {
    let id = |i: Option<&String>| i.map(|i| format!("#{i}")).unwrap_or_default();
    let color = |c: Option<&String>| c.map(|c| format!("@{c}")).unwrap_or_default();
    let l = &g.layer;
    let mut out: Vec<String> = Vec::new();
    if l.width != 0.0 {
        out.push(format!("width {}", l.width));
    }
    out.extend(l.info.vert_width.map(|h| format!("height {h}")));
    out.extend(g.unicodes.iter().map(|u| format!("U+{u:04X}")));
    out.extend(g.note.iter().map(|n| format!("note {n}")));
    out.extend(l.info.image.iter().map(|i| format!("image {}", i.path.as_deref().unwrap_or_default())));
    out.extend(l.info.guides.iter().map(|g| format!("guide {} {} {}{}{}", g.x, g.y, g.angle, id(g.identifier.as_ref()), color(g.color.as_ref()))));
    out.extend(l.anchors.iter().map(|a| format!("anchor {} {}{}{}", a.x, a.y, id(a.info.identifier.as_ref()), color(a.info.color.as_ref()))));
    for s in &l.shapes {
        out.push(match s {
            Shape::Path(p) => {
                let mut nodes = String::new();
                for n in &p.nodes {
                    nodes.push(match n.kind {
                        NodeKind::Line => 'l',
                        NodeKind::Curve => 'c',
                        NodeKind::QCurve => 'q',
                        NodeKind::OffCurve => 'o',
                    });
                    nodes.push_str(&id(n.info.identifier.as_ref()));
                }
                format!("{}{} {nodes}", if p.closed { "closed" } else { "open" }, id(p.info.identifier.as_ref()))
            }
            Shape::Component(c) => format!("component {}{}", c.glyph, id(c.info.identifier.as_ref())),
            Shape::Image(_) => "image shape".into(),
            Shape::Raw(_) => "raw".into(),
        });
    }
    out.extend(l.extra.of(Family::Ufo).map(|e| e.key.as_str().to_string()).filter(|k| k.starts_with('+')));
    out.extend(g.problems.iter().map(|p| format!("!{p:?}")));
    out.join("; ")
}

/// Points as `type` letters (`m`, `l`, `c`, `q`, `o`) in an outline of one contour.
fn contour(points: &str) -> String {
    let mut out = String::from("<outline><contour>");
    for (i, c) in points.chars().enumerate() {
        let kind = match c {
            'm' => " type=\"move\"",
            'l' => " type=\"line\"",
            'c' => " type=\"curve\"",
            'q' => " type=\"qcurve\"",
            'o' => "",
            c => panic!("{c}"),
        };
        out.push_str(&format!("<point x=\"{}\" y=\"{}\"{kind}/>", i * 10, i * i * 7));
    }
    out + "</contour></outline>"
}

/// How a case is written back.
#[derive(Clone, Copy, PartialEq)]
enum Back {
    /// Byte for byte.
    Same,
    /// Without what the format has no place for.
    Tidied,
}
use Back::{Same, Tidied};

/// (name, format, what the glyph holds, what the reader takes, how it is written back).
fn cases() -> Vec<(&'static str, u32, String, &'static str, Back)> {
    let c = contour;
    let line = |attrs: &str| format!("<outline><contour><point x=\"1\" y=\"2\" {attrs}/><point x=\"3\" y=\"9\" type=\"line\"/></contour></outline>");
    let image = |attrs: &str| format!("<image fileName=\"a.png\" {attrs}/>");
    vec![
        // Elements and attributes.
        ("an unknown element", 2, "<unknown/>".into(), "+unknown; !Unknown", Same),
        ("text in the glyph", 2, "Hello".into(), "!Dropped", Tidied),
        ("an unknown attribute of the advance", 2, "<advance width=\"500\" odd=\"1\"/>".into(), "width 500; !Unknown", Same),
        ("an unknown attribute of an advance of 0", 2, "<advance width=\"0\" odd=\"1\"/>".into(), "!Unknown", Same),
        ("an unknown attribute of a code point", 2, "<unicode hex=\"0041\" odd=\"1\"/>".into(), "U+0041; !Unknown", Same),
        ("an unknown attribute of the outline", 2, "<outline odd=\"1\"><component base=\"b\"/></outline>".into(), "component b; !Unknown", Same),
        ("an unknown attribute of an anchor", 2, "<anchor x=\"1\" y=\"2\" name=\"top\" odd=\"1\"/>".into(), "anchor 1 2; !Unknown", Same),
        ("an unknown attribute of a guideline", 2, "<guideline x=\"1\" odd=\"1\"/>".into(), "+guideline; !Unknown", Same),
        ("width and height", 2, "<advance height=\"800\" width=\"500\"/>".into(), "width 500; height 800", Same),
        ("a height alone", 2, "<advance height=\"800\"/>".into(), "height 800", Same),
        ("a height stated as 0", 2, "<advance height=\"0\" width=\"500\"/>".into(), "width 500; height 0", Same),
        ("two advances", 2, "<advance width=\"500\"/><advance width=\"700\"/>".into(), "width 500; +advance; !Repeated", Same),
        ("a second advance after one of 0", 2, "<advance width=\"0\"/><advance width=\"700\"/>".into(), "+advance; !Repeated", Same),
        ("two notes", 2, "<note>\none\n</note><note>\ntwo\n</note>".into(), "note one; +note; !Repeated", Same),
        ("two images", 2, "<image fileName=\"a.png\"/><image fileName=\"b.png\"/>".into(), "image a.png; +image; !Repeated", Same),
        (
            "two outlines",
            2,
            "<outline><component base=\"b\"/></outline><outline><component base=\"c\"/></outline>".into(),
            "component b; +outline; !Repeated",
            Same,
        ),
        (
            "two libs",
            2,
            "<lib><dict><key>a</key><string>1</string></dict></lib><lib><dict><key>b</key><string>2</string></dict></lib>".into(),
            "+lib; !Repeated",
            Same,
        ),
        ("two code points", 2, "<unicode hex=\"0041\"/><unicode hex=\"0061\"/>".into(), "U+0041; U+0061", Same),
        ("one code point twice", 2, "<unicode hex=\"0041\"/><unicode hex=\"0041\"/>".into(), "U+0041", Tidied),
        // Images.
        ("an image", 2, "<image fileName=\"a.png\" xScale=\"2\" color=\"1,0,0,.5\"/>".into(), "image a.png", Same),
        ("an image with its scale stated as 1", 2, image("xScale=\"1\" yOffset=\"0\""), "image a.png", Same),
        ("an image without a file name", 2, "<image xScale=\"2\"/>".into(), "+image; !Image", Same),
        ("an image with an empty file name", 2, "<image fileName=\"\"/>".into(), "+image; !Image", Same),
        ("an image scale that is not a number", 2, image("xScale=\"a\""), "+image; !Image", Same),
        ("an image offset that is not a number", 2, image("yOffset=\"a\""), "+image; !Image", Same),
        ("an image colour that is not a number", 2, image("color=\"1,1,1,x\""), "image a.png; !Color", Same),
        // Guidelines.
        ("a guideline with all three values", 2, "<guideline x=\"1\" y=\"2\" angle=\"3\"/>".into(), "guide 1 2 3", Same),
        ("a guideline without an angle", 2, "<guideline x=\"1\" y=\"2\"/>".into(), "guide 1 2 0", Same),
        ("a vertical guideline with all three values", 2, "<guideline x=\"5\" y=\"0\" angle=\"90\"/>".into(), "guide 5 0 90", Same),
        ("a guideline x that is not a number", 2, "<guideline x=\"a\" y=\"2\" angle=\"3\"/>".into(), "+guideline; !Guideline", Same),
        ("a guideline y that is not a number", 2, "<guideline x=\"1\" y=\"a\" angle=\"3\"/>".into(), "+guideline; !Guideline", Same),
        ("a guideline angle that is not a number", 2, "<guideline x=\"1\" y=\"2\" angle=\"a\"/>".into(), "+guideline; !Guideline", Same),
        ("a guideline angle of 360", 2, "<guideline x=\"1\" y=\"2\" angle=\"360\"/>".into(), "guide 1 2 0", Same),
        ("a guideline angle below 0", 2, "<guideline x=\"1\" y=\"2\" angle=\"-1\"/>".into(), "guide 1 2 359; !Angle", Same),
        ("a guideline angle above 360", 2, "<guideline x=\"1\" y=\"2\" angle=\"361\"/>".into(), "guide 1 2 1; !Angle", Same),
        ("a guideline colour with a component above 1", 2, "<guideline x=\"1\" color=\"2,0,0,0\"/>".into(), "guide 1 0 90; !Color", Same),
        ("a guideline with an empty identifier", 2, "<guideline x=\"1\" identifier=\"\"/>".into(), "guide 1 0 90; !Identifier", Same),
        // Anchors.
        (
            "an anchor with a colour and an identifier",
            2,
            "<anchor x=\"1\" y=\"2\" name=\"top\" color=\"0,1,0,1\" identifier=\"i\"/>".into(),
            "anchor 1 2#i@0,1,0,1",
            Same,
        ),
        (
            "an anchor with neither right",
            2,
            "<anchor x=\"1\" y=\"2\" name=\"top\" color=\"red\" identifier=\"&#x9;\"/>".into(),
            "anchor 1 2; !Identifier; !Color",
            Same,
        ),
        // The outline.
        ("an unknown element in the outline", 2, "<outline><unknown/></outline>".into(), "raw; !Unknown", Same),
        ("text beside the shapes", 2, "<outline>hello<component base=\"b\"/></outline>".into(), "component b; !Dropped", Tidied),
        ("an element in a component", 2, "<outline><component base=\"b\"><odd/></component></outline>".into(), "component b; !Dropped", Tidied),
        ("an unknown attribute of a component", 2, "<outline><component base=\"b\" odd=\"1\"/></outline>".into(), "component b; !Unknown", Same),
        (
            "a component with its scale stated as 1",
            2,
            "<outline><component base=\"b\" xScale=\"1\" xOffset=\"0.0\"/></outline>".into(),
            "component b",
            Same,
        ),
        ("an unknown element in a contour", 2, "<outline><contour><odd/></contour></outline>".into(), "raw; !Contour", Same),
        (
            "an element in a point",
            2,
            "<outline><contour><point x=\"1\" y=\"2\" type=\"line\"><odd/></point></contour></outline>".into(),
            "raw; !Contour",
            Same,
        ),
        ("an unknown attribute of a point", 2, line("type=\"line\" odd=\"1\""), "closed ll; !Unknown", Same),
        ("an unknown point type", 2, line("type=\"odd\""), "raw; !Contour", Same),
        ("an unknown value of smooth", 2, line("type=\"line\" smooth=\"maybe\""), "raw; !Contour", Same),
        ("smooth stated as no", 2, line("type=\"line\" smooth=\"no\""), "closed ll", Same),
        (
            "off-curve points stated as such",
            2,
            "<outline><contour><point x=\"1\" y=\"2\" type=\"offcurve\"/><point x=\"9\" y=\"4\" type=\"qcurve\"/></contour></outline>".into(),
            "closed oq",
            Same,
        ),
        ("a smooth off-curve point", 2, line("smooth=\"yes\""), "raw; !Contour", Same),
        ("a smooth move point", 2, line("type=\"move\" smooth=\"yes\""), "open ll", Same),
        // Point sequences.
        ("one move point", 2, c("m"), "open l", Same),
        ("one line point", 2, c("l"), "closed l", Same),
        ("one curve point", 2, c("c"), "closed l", Same),
        ("one off-curve point", 2, c("o"), "raw; !Contour", Same),
        ("a move point that is not first", 2, c("lm"), "raw; !Contour", Same),
        ("two move points", 2, c("mlm"), "raw; !Contour", Same),
        ("off-curve points before a move point", 2, c("oom"), "raw; !Contour", Same),
        ("a line after an off-curve point", 2, c("mol"), "raw; !Contour", Same),
        ("a curve after no off-curve point", 2, c("mc"), "open ll", Same),
        ("a curve after one off-curve point", 2, c("moc"), "open loq", Same),
        ("a curve after two off-curve points", 2, c("mooc"), "open looc", Same),
        ("a curve after three off-curve points", 2, c("moooc"), "raw; !Contour", Same),
        ("a first curve whose handles are last", 2, c("cloo"), "closed cloo", Same),
        ("a first curve with one handle at the end", 2, c("clo"), "closed qlo", Same),
        ("a first curve with no handle", 2, c("clooc"), "closed llooc", Same),
        ("a qcurve after no off-curve point", 2, c("mq"), "open ll", Same),
        ("a qcurve after one off-curve point", 2, c("moq"), "open loq", Same),
        ("a qcurve after three off-curve points", 2, c("moooq"), "open loooq", Same),
        ("a first qcurve whose handles are last", 2, c("qloo"), "closed qloo", Same),
        ("off-curve points alone", 2, c("oooo"), "closed oooo", Same),
        ("loose off-curve points at the end of an open contour", 2, c("mlo"), "raw; !Contour", Same),
        // The lib.
        ("a mark colour of three numbers", 2, "<lib><dict><key>public.markColor</key><string>1,0,0</string></dict></lib>".into(), "!Color", Same),
        // Format 1.
        ("a guideline in format 1", 1, "<guideline x=\"1\"/>".into(), "+guideline; !Unknown", Same),
        ("an image in format 1", 1, "<image fileName=\"a.png\"/>".into(), "+image; !Unknown", Same),
        (
            "an identifier in format 1",
            1,
            "<outline><contour identifier=\"i\"><point x=\"1\" y=\"2\" type=\"line\"/><point x=\"3\" y=\"4\" type=\"line\"/></contour></outline>"
                .into(),
            "closed ll; !Unknown",
            Same,
        ),
        ("loose off-curve points at the end of an open contour in format 1", 1, c("mlo"), "raw; !Contour", Same),
        ("two advances in format 1", 1, "<advance width=\"500\"/><advance width=\"700\"/>".into(), "width 500; +advance; !Repeated", Same),
    ]
}

#[test]
fn files_the_format_does_not_allow_are_kept_named_and_not_used() {
    let mut wrong: Vec<String> = Vec::new();
    for (name, format, body, want, back) in cases() {
        let text = glif(format, &body);
        let g = match read(&text, "a.glif", "m", "m") {
            Ok(g) => g,
            Err(e) => {
                wrong.push(format!("{name}: refused: {e}"));
                continue;
            }
        };
        let got = describe(&g);
        if got != want {
            wrong.push(format!("{name}: read as `{got}`, not `{want}`"));
        }
        let out = written(&g);
        if (out == text) != (back == Same) {
            wrong.push(format!("{name}: written as\n{out}\nfrom\n{text}"));
        }
        // What is written reads the same, but for what was left out.
        match read(&out, "a.glif", "m", "m") {
            Ok(again) => {
                let (again, got) = (describe(&again), got.replace("; !Dropped", "").replace("!Dropped", ""));
                if again != got {
                    wrong.push(format!("{name}: comes back as `{again}`, not `{got}`"));
                }
            }
            Err(e) => wrong.push(format!("{name}: does not come back: {e}")),
        }
    }
    assert!(wrong.is_empty(), "{} mismatches:\n{}", wrong.len(), wrong.join("\n"));
}

#[test]
fn values_an_outline_needs_refuse_the_file() {
    let component = |attrs: &str| format!("<outline><component {attrs}/></outline>");
    let point = |attrs: &str| format!("<outline><contour><point {attrs}/></contour></outline>");
    let mut cases: Vec<(String, String)> = [
        ("an advance width that is not a number", "<advance width=\"a\"/>"),
        ("an advance height that is not a number", "<advance width=\"1\" height=\"a\"/>"),
        ("a code point without hex", "<unicode/>"),
        ("a code point that is not hexadecimal", "<unicode hex=\"1.1\"/>"),
        ("an anchor without x", "<anchor y=\"1\" name=\"a\"/>"),
        ("an anchor without y", "<anchor x=\"1\" name=\"a\"/>"),
        ("an anchor x that is not a number", "<anchor x=\"a\" y=\"1\" name=\"a\"/>"),
        ("an anchor y that is not a number", "<anchor x=\"1\" y=\"a\" name=\"a\"/>"),
    ]
    .map(|(n, b)| (n.to_string(), b.to_string()))
    .into();
    cases.push(("a component without a base".into(), component("xScale=\"2\"")));
    for name in ["xScale", "xyScale", "yxScale", "yScale", "xOffset", "yOffset"] {
        cases.push((format!("a component {name} that is not a number"), component(&format!("base=\"b\" {name}=\"a\""))));
    }
    cases.push(("a point without x".into(), point("y=\"1\" type=\"line\"")));
    cases.push(("a point without y".into(), point("x=\"1\" type=\"line\"")));
    cases.push(("a point x that is not a number".into(), point("x=\"a\" y=\"1\" type=\"line\"")));
    cases.push(("a point y that is not a number".into(), point("x=\"1\" y=\"a\" type=\"line\"")));
    let accepted: Vec<&str> = cases.iter().filter(|(_, body)| read(&glif(2, body), "a.glif", "m", "m").is_ok()).map(|(n, _)| n.as_str()).collect();
    assert!(accepted.is_empty(), "read: {accepted:?}");
}

#[test]
fn a_file_without_a_glyph_name_or_with_an_unknown_attribute_of_the_glyph_is_named() {
    let problems = |start: &str| read(&format!("{start}<advance width=\"1\"/></glyph>"), "a.glif", "m", "m").unwrap().problems;
    assert_eq!(problems("<glyph name=\"\" format=\"2\">"), BTreeSet::from([Problem::Name]));
    assert_eq!(problems("<glyph format=\"2\">"), BTreeSet::from([Problem::Name]));
    assert_eq!(problems("<glyph name=\"a\" format=\"2\" odd=\"1\">"), BTreeSet::from([Problem::Unknown]));
    assert_eq!(problems("<glyph name=\"a\" format=\"2\" formatMinor=\"0\">"), BTreeSet::new());
}

/// An object of each kind with an identifier, as an element of the glyph or of the outline.
const KINDS: [&str; 5] = ["guideline", "anchor", "contour", "point", "component"];

fn object(kind: &str, id: &str, at: usize) -> (bool, String) {
    let id = format!("identifier=\"{id}\"");
    let line = |x: usize| format!("<point x=\"{x}\" y=\"{at}\" type=\"line\"/>");
    match kind {
        "guideline" => (false, format!("<guideline x=\"{at}\" {id}/>")),
        "anchor" => (false, format!("<anchor x=\"{at}\" y=\"5\" name=\"n{at}\" {id}/>")),
        "contour" => (true, format!("<contour {id}>{}{}</contour>", line(1), line(2))),
        "point" => (true, format!("<contour><point x=\"{at}\" y=\"9\" type=\"line\" {id}/>{}</contour>", line(3))),
        "component" => (true, format!("<component base=\"b{at}\" xOffset=\"{at}\" {id}/>")),
        kind => panic!("{kind}"),
    }
}

fn objects(list: &[(&str, &str)]) -> String {
    let made: Vec<(bool, String)> = list.iter().enumerate().map(|(i, (kind, id))| object(kind, id, i + 10)).collect();
    let part = |inside: bool| made.iter().filter(|(i, _)| *i == inside).map(|(_, t)| t.as_str()).collect::<String>();
    let outline = part(true);
    part(false) + &if outline.is_empty() { outline } else { format!("<outline>{outline}</outline>") }
}

/// Moves every object, so no kept start tag of one fits any more. A contour has no place of its
/// own: its identifier is dropped with its extra data.
fn move_all(l: &mut Layer) {
    l.info.guides.iter_mut().for_each(|g| g.x += 1.0);
    l.anchors.iter_mut().for_each(|a| a.x += 1.0);
    for s in &mut l.shapes {
        match s {
            Shape::Path(p) => {
                p.extra = Extra::new();
                p.nodes.iter_mut().for_each(|n| n.x += 1.0);
            }
            Shape::Component(c) => c.transform = Transform::Matrix([1.0, 0.0, 0.0, 1.0, 99.0, 1.0]),
            _ => {}
        }
    }
}

#[test]
fn an_identifier_used_twice_is_the_first_objects() {
    let mut wrong: Vec<String> = Vec::new();
    for (i, first) in KINDS.iter().enumerate() {
        for second in &KINDS[i..] {
            let name = format!("{first} and {second}");
            // The same identifier on both, and one of its own on each.
            for (ids, problem) in [(["same", "same"], true), (["one", "two"], false)] {
                let text = glif(2, &objects(&[(*first, ids[0]), (*second, ids[1])]));
                let mut g = read(&text, "a.glif", "m", "m").unwrap();
                let fields = describe(&g).matches('#').count();
                if (fields, g.problems.contains(&Problem::Identifier)) != (if problem { 1 } else { 2 }, problem) {
                    wrong.push(format!("{name} {ids:?}: {}", describe(&g)));
                }
                if written(&g) != text {
                    wrong.push(format!("{name} {ids:?}: written as\n{}", written(&g)));
                }
                move_all(&mut g.layer);
                let out = written(&g);
                if out.matches("identifier=").count() != fields {
                    wrong.push(format!("{name} {ids:?}: written after an edit as\n{out}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} mismatches:\n{}", wrong.len(), wrong.join("\n"));
}

#[test]
fn identifiers_the_format_does_not_allow_are_no_fields() {
    let long = "x".repeat(101);
    let mut wrong: Vec<String> = Vec::new();
    for (name, id, good) in [
        ("one character", "a", true),
        ("a space and a tilde", " ~", true),
        ("100 characters", &long[..100], true),
        ("empty", "", false),
        ("101 characters", long.as_str(), false),
        ("a tab", "a&#x9;b", false),
        ("a line feed", "a&#xA;b", false),
        ("a delete character", "a&#x7F;b", false),
        ("a letter beyond ASCII", "\u{e9}", false),
    ] {
        for kind in KINDS {
            let g = read(&glif(2, &objects(&[(kind, id)])), "a.glif", "m", "m").unwrap();
            if describe(&g).contains('#') != good || g.problems.contains(&Problem::Identifier) == good {
                wrong.push(format!("{name}, on a {kind}: {}", describe(&g)));
            }
            let mut g = g;
            move_all(&mut g.layer);
            if written(&g).contains("identifier=") != good {
                wrong.push(format!("{name}, on a {kind}, after an edit: {}", written(&g)));
            }
        }
    }
    assert!(wrong.is_empty(), "{} mismatches:\n{}", wrong.len(), wrong.join("\n"));
}

#[test]
fn colours_are_four_numbers_from_0_to_1() {
    let mut wrong: Vec<String> = Vec::new();
    for (color, good) in [
        ("1,0,0,1", true),
        ("1, 0, 0, 0.5", true),
        (".1,.2,.3,.4", true),
        ("0,0,0,0", true),
        ("", false),
        ("1 0 0 0", false),
        ("1 0, 0, 0", false),
        ("1, 0 0, 0", false),
        ("1, 0, 0", false),
        ("1, 0, 0, 0, 0", false),
        (", 0, 0, 0", false),
        ("1, , 0, 0", false),
        ("1, 0, 0, ", false),
        (", , , ", false),
        ("r, 1, 1, 1", false),
        ("1, 1, 1, a", false),
        ("2, 0, 0, 0", false),
        ("0, 0, 0, 2", false),
        ("-1, 0, 0, 0", false),
        ("0, 0, 0, -1", false),
        ("nan,0,0,1", false),
        ("inf,0,0,1", false),
    ] {
        for body in [
            format!("<guideline x=\"1\" color=\"{color}\"/>"),
            format!("<anchor x=\"1\" y=\"2\" name=\"a\" color=\"{color}\"/>"),
            format!("<image fileName=\"a.png\" color=\"{color}\"/>"),
        ] {
            let text = glif(2, &body);
            let mut g = read(&text, "a.glif", "m", "m").unwrap();
            if g.problems.contains(&Problem::Color) == good {
                wrong.push(format!("{body}: {}", describe(&g)));
            }
            if written(&g) != text {
                wrong.push(format!("{body}: written as\n{}", written(&g)));
            }
            move_all(&mut g.layer);
            g.layer.info.image.iter_mut().for_each(|i| i.transform = Transform::Matrix([2.0, 0.0, 0.0, 2.0, 0.0, 0.0]));
            if written(&g).contains("color=") != good {
                wrong.push(format!("{body}: written after an edit as\n{}", written(&g)));
            }
        }
    }
    assert!(wrong.is_empty(), "{} mismatches:\n{}", wrong.len(), wrong.join("\n"));
}

/// Objects copied in the model have the identifier of the one they were copied from, and a colour
/// may be any text: neither may make a file ufoLib refuses.
#[test]
fn copied_identifiers_and_colours_that_are_none_are_not_written() {
    let body = objects(&[("guideline", "g"), ("anchor", "a"), ("point", "p"), ("component", "c"), ("contour", "k")]);
    let mut g = read(&glif(2, &body), "a.glif", "m", "m").unwrap();
    let l = &mut g.layer;
    l.info.guides = [l.info.guides.clone(), l.info.guides.clone()].concat();
    l.anchors = [l.anchors.clone(), l.anchors.clone()].concat();
    l.shapes = [l.shapes.clone(), l.shapes.clone()].concat();
    l.anchors[1].info.color = Some("red".into());
    l.info.guides[1].color = Some("1,0".into());
    let out = written(&g);
    for id in ["g", "a", "p", "c", "k"] {
        assert_eq!(out.matches(&format!("identifier=\"{id}\"")).count(), 1, "{id}: {out}");
    }
    assert!(!out.contains("color="), "{out}");
    let back = read(&out, "a.glif", "m", "m").unwrap();
    assert!(back.problems.is_empty(), "{:?}", back.problems);
    assert_eq!((back.layer.info.guides.len(), back.layer.anchors.len(), back.layer.shapes.len()), (2, 2, 6));
}

/// The file's `curve` stays while the segment draws what it says; a handle more makes the node
/// kind decide.
#[test]
fn a_curve_with_one_handle_keeps_its_type_until_its_handles_change() {
    let text = glif(2, &contour("moc"));
    let mut g = read(&text, "a.glif", "m", "m").unwrap();
    let Shape::Path(p) = &mut g.layer.shapes[0] else { panic!() };
    p.nodes[2].x = 77.0;
    assert!(written(&g).contains("<point x=\"77\" y=\"28\" type=\"curve\"/>"), "{}", written(&g));
    let Shape::Path(p) = &mut g.layer.shapes[0] else { panic!() };
    p.nodes.insert(1, Node::new(5.0, 5.0, NodeKind::OffCurve));
    assert!(written(&g).contains("<point x=\"77\" y=\"28\" type=\"qcurve\"/>"), "{}", written(&g));
}

/// A glyph whose first advance, outline and lib were emptied keeps the file's second ones second.
#[test]
fn a_second_element_does_not_take_the_place_of_an_emptied_first() {
    let body = "<advance width=\"500\"/><advance width=\"700\"/><outline><component base=\"b\"/></outline><outline><component base=\"c\"/></outline>\
                <lib><dict><key>a</key><string>1</string></dict></lib><lib><dict><key>b</key><string>2</string></dict></lib>";
    let mut g = read(&glif(2, body), "a.glif", "m", "m").unwrap();
    g.layer.width = 0.0;
    g.layer.shapes.clear();
    g.layer.info.user_data = UserData::default();
    let back = read(&written(&g), "a.glif", "m", "m").unwrap();
    assert_eq!(back.layer.width, 0.0);
    assert!(back.layer.shapes.is_empty() && back.layer.info.user_data.0.is_empty(), "{}", written(&g));
}
