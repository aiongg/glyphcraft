//! `file.exportWebPage` on fonts built in code and compiled first, as an export does it: what the page links, offers and
//! says, and that no name from a font becomes markup.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_model::{Axis, Font, Instance, Master, Node, NodeKind, PerAxis, Shape, StyleClass};
use serde_json::{Value, json};

const PAGE: &str = "file.exportWebPage";
/// The elements the page is made of. A `<` in a name that got through would begin another one, or one more of these.
const ELEMENTS: [&str; 27] = [
    "!DOCTYPE", "html", "head", "meta", "title", "style", "body", "nav", "div", "label", "input", "span", "b", "bdi", "select", "option", "em",
    "details", "summary", "main", "form", "textarea", "button", "h2", "small", "p", "pre",
];

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn folder(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-web-page-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A font with a box for each of `letters` and `styles`, each a name and its place on the axes. `masters` has the places of the drawings
/// on `axes`; without axes it is empty.
fn font(family: &str, letters: &str, axes: &[(&str, &str)], masters: &[&[f64]], styles: &[(&str, &[f64])]) -> Session {
    let mut f = Font::new(family);
    f.glyphs.retain(|glyph| glyph.name == ".notdef");
    for (name, tag) in axes {
        f.axes.edit().push(Axis { name: (*name).into(), tag: (*tag).into(), ..Default::default() });
    }
    {
        let all = Arc::make_mut(&mut f.masters);
        let metric_values = all[0].metric_values.clone();
        for (nth, at) in masters.iter().enumerate() {
            let location = PerAxis::as_read(at.to_vec());
            if nth == 0 {
                all[0].location = location;
            } else {
                all.push(Master {
                    id: format!("w{nth}"),
                    name: format!("Master {nth}"),
                    location,
                    metric_values: metric_values.clone(),
                    ..Default::default()
                });
            }
        }
    }
    for master in f.masters.iter().skip(1).map(|master| master.id.clone()).collect::<Vec<_>>() {
        let mut notdef = f.glyph_mut(".notdef").unwrap();
        let mut layer = notdef.layers[0].clone();
        (layer.id, layer.master) = (master.clone(), master);
        notdef.layers.push(layer);
    }
    Arc::make_mut(&mut f.instances).clear();
    for (name, at) in styles {
        Arc::make_mut(&mut f.instances).push(Instance { name: (*name).into(), location: PerAxis::as_read(at.to_vec()), ..Instance::default() });
    }
    for c in letters.chars() {
        let name = format!("uni{:04X}", u32::from(c));
        f.add_glyph(&name, vec![u32::from(c)], 600.0).unwrap();
        for (nth, layer) in f.glyph_mut(&name).unwrap().layers.iter_mut().enumerate() {
            let wide = 300.0 + 60.0 * nth as f64;
            let corners = [(50.0, 0.0), (wide, 0.0), (wide, 700.0), (50.0, 700.0)].map(|(x, y)| Node::new(x, y, NodeKind::Line));
            layer.shapes.push(Shape::Path(glyphcraft_model::Path::new(true, corners.to_vec())));
        }
    }
    let mut s = Session::new();
    s.add_document(f, None).unwrap();
    s
}

/// Writes the fonts of `s` in `format` and gives the paths of the files.
fn compile(s: &mut Session, dir: &Path, format: &str, containers: &[&str]) -> Vec<String> {
    let made = run(s, "font.compile", json!({ "formats": [format], "containers": containers, "destination": dir, "timestamp": 0 }));
    let files = made["fonts"].as_array().unwrap().iter().flat_map(|font| font["files"].as_array().unwrap());
    files.map(|file| file["path"].as_str().unwrap().to_string()).collect()
}

/// Runs the command and gives its reply with the page, after checks that hold for every page: no script, no handler and no
/// element but its own.
fn page(s: &mut Session, params: Value) -> (Value, String) {
    let out = run(s, PAGE, params);
    let html = std::fs::read_to_string(out["path"].as_str().unwrap()).unwrap();
    assert_eq!(out["bytes"], html.len());
    for tag in html.split('<').skip(1) {
        let tag = tag.split('>').next().unwrap();
        let name = tag.trim_start_matches('/').split([' ', '\n']).next().unwrap();
        assert!(ELEMENTS.contains(&name), "<{tag}>");
        // Between the quotes stand values, in which anything may be written.
        let handler = tag.split('"').step_by(2).flat_map(str::split_whitespace).any(|part| part.starts_with("on"));
        assert!(!handler, "<{tag}>");
    }
    (out, html)
}

fn count(html: &str, what: &str) -> usize {
    html.matches(what).count()
}

#[test]
fn one_style_in_several_formats_is_one_entry_that_links_the_woff2() {
    let dir = folder("one");
    let mut s = font("Harbor", "Harbo", &[], &[], &[("Regular", &[])]);
    let files = compile(&mut s, &dir, "ttf", &["plain", "woff", "woff2"]);
    assert_eq!(files.len(), 3);
    let (out, html) = page(&mut s, json!({ "files": files }));
    assert_eq!((&out["name"], &out["fonts"], &out["warnings"]), (&json!("Harbor-Test.html"), &json!(1), &json!([])));
    assert_eq!(Path::new(out["path"].as_str().unwrap()).parent(), Some(dir.as_path()));
    let link = Path::new(files.iter().find(|file| file.ends_with(".woff2")).unwrap()).file_name().unwrap().to_str().unwrap();
    assert!(html.contains(&format!("@font-face{{font-family:f0;src:url(\"{link}\") format(\"woff2\")}}")), "{html}");
    assert!(!html.contains("font-family:f1") && !html.contains(".ttf"));
    assert!(html.contains("<title>Harbor</title>"));
    // No sentence can be set in five letters, so the sample is those letters, after the name, which they can set.
    assert!(html.contains(">\nHarbor\nHabor</textarea>"), "{html}");
    assert!(!html.contains("class=\"axis"), "a static font has no steps");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn each_style_has_a_face_of_its_own_and_the_upright_regular_is_chosen() {
    let dir = folder("several");
    let mut s = font("Harbor", "Harbo", &[("Weight", "wght")], &[&[100.0], &[700.0]], &[("Bold", &[700.0]), ("Regular", &[400.0])]);
    s.edit("weights", |font| {
        for style in Arc::make_mut(&mut font.instances) {
            style.weight_class = Some(StyleClass::Number(if style.name == "Bold" { 700.0 } else { 400.0 }));
        }
        Ok(())
    })
    .unwrap();
    let mut files = compile(&mut s, &dir, "ttf", &["plain"]);
    files.extend(compile(&mut s, &dir, "variable", &["plain"]));
    let (out, html) = page(&mut s, json!({ "files": files }));
    assert_eq!(out["fonts"], 3);
    for (nth, name) in ["Bold", "Regular", "Variable"].iter().enumerate() {
        assert!(html.contains(&format!("body:has(#style-{nth}:checked){{--face:f{nth};")), "{html}");
        let on = if *name == "Regular" { " checked" } else { "" };
        assert!(html.contains(&format!("id=\"style-{nth}\"{on}>")), "{name}: {html}");
        assert_eq!(count(&html, &format!("<bdi>{name}</bdi></b>")), 1, "{name}");
    }
    assert!(html.contains("body:has(#style-2:checked) .axes-2{display:flex}"), "only the variable font shows its steps");
    assert!(html.contains("font-family: &quot;Harbor VF&quot;"), "{html}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_variable_font_has_the_places_of_its_styles_as_steps_and_even_ones_on_an_axis_without() {
    let dir = folder("variable");
    let axes = [("Weight", "wght"), ("Width", "wdth")];
    let styles: [(&str, &[f64]); 3] = [("Light", &[100.0, 100.0]), ("Regular", &[400.0, 100.0]), ("Bold", &[700.0, 100.0])];
    let mut s = font("Harbor", "Harbo", &axes, &[&[100.0, 100.0], &[700.0, 100.0], &[100.0, 60.0]], &styles);
    let files = compile(&mut s, &dir, "variable", &["plain", "woff2"]);
    let (out, html) = page(&mut s, json!({ "files": files }));
    assert_eq!(out["fonts"], 1);
    let steps = |axis: usize| -> Vec<String> {
        let start = format!("body:has(#a0-{axis}-");
        let rules = html.split(start.as_str()).skip(1);
        rules.map(|rule| rule.split_once(&format!("--a0-{axis}:")).unwrap().1.split('}').next().unwrap().to_string()).collect()
    };
    assert_eq!(steps(0), ["100", "400", "700"]);
    assert_eq!(steps(1), ["60", "70", "80", "90", "100"]);
    assert!(html.contains("--axes:\"wght\" var(--a0-0),\"wdth\" var(--a0-1)"), "{html}");
    assert!(html.contains("<em><bdi>Weight</bdi></em>") && html.contains("<em><bdi>Width</bdi></em>"));
    assert!(!html.contains("type=\"range\""));
    // Its styles are the rows, since there is no file for each.
    assert!(html.contains("<bdi>Regular</bdi> 400</small>") && html.contains("&quot;wght&quot; 400,&quot;wdth&quot; 100"), "{html}");
    assert!(html.contains("font-weight: 100 700;") && html.contains("font-stretch: 60% 100%;"), "{html}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A hidden axis has no steps, and the rows still show each style at its place on it.
#[test]
fn a_hidden_axis_keeps_the_styles_apart() {
    let dir = folder("hidden");
    let axes = [("Weight", "wght"), ("Width", "wdth")];
    let styles: [(&str, &[f64]); 2] = [("Regular", &[100.0, 100.0]), ("Narrow", &[100.0, 60.0])];
    let mut s = font("Harbor", "Harbo", &axes, &[&[100.0, 100.0], &[700.0, 100.0], &[100.0, 60.0]], &styles);
    s.edit("hidden", |font| {
        for axis in font.axes.edit().iter_mut().filter(|axis| axis.tag == "wdth") {
            axis.hidden = true;
        }
        Ok(())
    })
    .unwrap();
    let files = compile(&mut s, &dir, "variable", &["plain"]);
    let (_, html) = page(&mut s, json!({ "files": files }));
    assert!(html.contains("<bdi>Weight</bdi>") && !html.contains("<bdi>Width</bdi>"), "{html}");
    for width in [100, 60] {
        assert_eq!(count(&html, &format!("--axes:&quot;wght&quot; 100,&quot;wdth&quot; {width}\"")), 1, "{html}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_font_without_latin_letters_shows_its_own_and_the_page_is_read_as_its_language_is() {
    let dir = folder("scripts");
    let mut s = font("Harbor", "абвгд", &[], &[], &[("Regular", &[])]);
    let files = compile(&mut s, &dir, "ttf", &["plain"]);
    let (_, html) = page(&mut s, json!({ "files": files }));
    assert!(html.contains("<html lang=\"en\" dir=\"ltr\">") && html.contains(">\nабвгд</textarea>"), "{html}");

    let mut s = font("Harbor", "אבגד", &[], &[], &[("Regular", &[])]);
    let files = compile(&mut s, &dir.join("rtl"), "ttf", &["plain"]);
    let (_, html) = page(&mut s, json!({ "files": files, "language": "he", "words": { "styles": "סגנונות" } }));
    assert!(html.contains("<html lang=\"he\" dir=\"rtl\">") && html.contains("<h2>סגנונות</h2>"), "{html}");
    // The language of the page does not choose among the forms of the font, and each line has its own direction.
    assert!(html.contains("<textarea class=\"f own\" lang=\"\" dir=\"auto\"") && html.contains(">\nאבגד</textarea>"), "{html}");

    // Marks come first in the order of the characters, and they would stand on nothing there.
    let mut s = font("Harbor", "\u{610}\u{618}ابجد\u{64E}", &[], &[], &[("Regular", &[])]);
    let files = compile(&mut s, &dir.join("marks"), "ttf", &["plain"]);
    let (_, html) = page(&mut s, json!({ "files": files }));
    assert!(html.contains(">\nابجد</textarea>"), "{html}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn features_a_reader_turns_on_or_off_are_switches_by_name() {
    let dir = folder("features");
    let mut s = font("Harbor", "Harbo", &[], &[], &[("Regular", &[])]);
    let (a, b, o) = ("uni0061", "uni0062", "uni006F");
    run(&mut s, "font.features.addFeature", json!({ "tag": "ccmp", "code": format!("sub {a} {b} by {o};") }));
    run(&mut s, "font.features.addFeature", json!({ "tag": "liga", "code": format!("sub {a} {o} by {b};") }));
    for nth in 1..=20 {
        let named = if nth == 1 { "featureNames { name \"Round a\"; };\n" } else { "" };
        run(&mut s, "font.features.addFeature", json!({ "tag": format!("ss{nth:02}"), "code": format!("{named}sub {a} by {b};") }));
    }
    let files = compile(&mut s, &dir, "ttf", &["plain"]);
    let (_, html) = page(&mut s, json!({ "files": files, "featureNames": { "ss02": "Flat a" } }));
    assert_eq!(count(&html, "type=\"checkbox\" id=\"g"), 21, "{html}");
    assert!(html.contains("font-feature-settings:\"liga\" var(--g0),\"ss01\" var(--g1),"), "{html}");
    assert!(html.contains("id=\"g0\" checked>") && html.contains("body:has(#g0:not(:checked)){--g0:0}"));
    assert!(html.contains("id=\"g1\"><span><bdi>Round a</bdi>") && html.contains("body:has(#g1:checked){--g1:1}"), "{html}");
    assert!(html.contains("id=\"g2\"><span><bdi>Flat a</bdi>"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn names_never_become_markup() {
    let dir = folder("names");
    let family = "Rock \"n\" </style><script>alert(1)</script>";
    let mut s = font(family, "abo", &[], &[], &[("Fat \" onclick=\"x\" <b>'\\", &[]), ("Thin", &[])]);
    run(&mut s, "font.features.addFeature", json!({ "tag": "ss01", "code": "sub uni0061 by uni0062;" }));
    let files = compile(&mut s, &dir, "ttf", &["plain"]);
    let wild = "\"><img src=x onerror=\"y\">";
    let params =
        json!({ "files": files, "featureNames": { "ss01": wild }, "sample": "</textarea>\r\n<script>", "line": wild, "words": { "text": wild } });
    let (out, html) = page(&mut s, params);
    assert_eq!(out["fonts"], 2);
    assert!(html.contains("&lt;script&gt;alert(1)") && html.contains("&lt;b&gt;"), "the names are there to read: {html}");
    assert!(html.contains(">\n&lt;/textarea&gt;\n&lt;script&gt;</textarea>"), "{html}");
    assert_eq!((count(&html, "</style>"), count(&html, "</textarea>")), (1, 1));
    let style = html.split_once("<style>").unwrap().1.split_once("</style>").unwrap().0;
    assert!(!style.contains("Rock \"") && !style.contains("onclick="), "no name is in the style sheet but in a link: {style}");
    // In the CSS to copy, a quote does not end the name.
    assert!(html.contains("font-family: &quot;Rock \\&quot;n\\&quot; \\3c /style&gt;"), "{html}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn more_than_nine_styles_are_a_list() {
    let dir = folder("list");
    let names: Vec<String> = (0..10).map(|nth| format!("Cut {nth}")).collect();
    let styles: Vec<(&str, &[f64])> = names.iter().map(|name| (name.as_str(), &[] as &[f64])).collect();
    let mut s = font("Harbor", "Harbo", &[], &[], &styles);
    let files = compile(&mut s, &dir, "ttf", &["plain"]);
    let (_, html) = page(&mut s, json!({ "files": files }));
    assert_eq!((count(&html, "<option value="), count(&html, " selected>"), count(&html, "name=\"style\"")), (10, 1, 0), "{html}");
    assert!(html.contains("body:has(#style option[value=\"9\"]:checked){--face:f9;"));
    let (_, html) = page(&mut s, json!({ "files": files[..9] }));
    assert_eq!((count(&html, "<option"), count(&html, "name=\"style\"")), (0, 9));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A file that is gone or is no font costs only itself. Without any the page of the last export stays as it was.
#[test]
fn files_that_cannot_be_read_are_left_out_and_without_any_nothing_is_written() {
    let dir = folder("missing");
    let mut s = font("Harbor", "Harbo", &[], &[], &[("Regular", &[])]);
    let mut files = compile(&mut s, &dir, "ttf", &["plain"]);
    let bad = dir.join("Bad.woff2");
    std::fs::write(&bad, "no font").unwrap();
    let lost = [dir.join("Gone.ttf"), bad].map(|path| path.to_str().unwrap().to_string());
    let ttf = files[0].clone();
    files.extend(lost.clone());
    let (out, html) = page(&mut s, json!({ "files": files }));
    assert_eq!((&out["fonts"], out["warnings"].as_array().unwrap().len()), (&json!(1), 2), "{out}");
    assert!(!html.contains("Gone") && !html.contains("Bad"));

    let old = dir.join("Harbor-Test.html");
    std::fs::write(&old, "old").unwrap();
    assert!(s.execute(PAGE, &json!({ "files": lost, "output": old })).is_err());
    assert_eq!(std::fs::read(&old).unwrap(), b"old");
    let before = std::fs::read(&ttf).unwrap();
    assert!(s.execute(PAGE, &json!({ "files": [ttf], "output": ttf })).is_err(), "never over a font");
    assert_eq!(std::fs::read(&ttf).unwrap(), before);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_page_in_another_folder_links_the_way_to_the_fonts() {
    let dir = folder("beside");
    let mut s = font("Harbor", "Harbo", &[], &[], &[("Regular", &[])]);
    let files = compile(&mut s, &dir.join("web fonts"), "ttf", &["plain"]);
    let file = Path::new(&files[0]).file_name().unwrap().to_str().unwrap();
    std::fs::create_dir_all(dir.join("page")).unwrap();
    let (_, html) = page(&mut s, json!({ "files": files, "output": dir.join("page").join("try.html") }));
    assert!(html.contains(&format!("src:url(\"../web%20fonts/{file}\")")), "{html}");
    let _ = std::fs::remove_dir_all(&dir);
}
