//! The numbers of the axes and styles of an open document (`glyphcraft_model::ids`): what a command, undo and a preview do
//! to them.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_model::{Axis, AxisId, AxisRule, Font, Glyph, Instance, Layer, PerAxis, StyleId};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// A font with the axes Weight and Width and the styles Light and Bold.
fn opened() -> Session {
    let mut f = Font::new("Test Sans");
    let axis = |name: &str, tag: &str| Axis { name: name.into(), tag: tag.into(), ..Axis::default() };
    let style = |name: &str, at: f64| Instance { name: name.into(), location: PerAxis::as_read(vec![at, 100.0]), ..Instance::default() };
    f.axes = vec![axis("Weight", "wght"), axis("Width", "wdth")].into();
    for m in Arc::make_mut(&mut f.masters) {
        m.location = PerAxis::as_read(vec![400.0, 100.0]);
    }
    f.instances = Arc::new(vec![style("Light", 300.0), style("Bold", 700.0)]);
    let mut s = Session::new();
    s.add_document(f, None).unwrap();
    s
}

fn axes(s: &Session) -> Vec<AxisId> {
    s.font().unwrap().axes.iter().map(|axis| axis.id).collect()
}

fn styles(s: &Session) -> Vec<StyleId> {
    s.font().unwrap().instances.iter().map(|style| style.style_id).collect()
}

/// The place of each of `now` in `before`; `None` for one that is new.
fn which<T: PartialEq>(before: &[T], now: &[T]) -> Vec<Option<usize>> {
    now.iter().map(|one| before.iter().position(|was| was == one)).collect()
}

#[test]
fn an_axis_and_a_style_stay_the_same_ones_through_every_command() {
    // The command, and which of the axes and styles from before it leaves where.
    let cases = [
        ("font.axes.reorder", json!({"order": [1, 0]}), vec![Some(1), Some(0)], vec![Some(0), Some(1)]),
        ("font.axes.set", json!({"axis": 0, "name": "Boldness", "tag": "BOLD"}), vec![Some(0), Some(1)], vec![Some(0), Some(1)]),
        ("font.axes.add", json!({"tag": "opsz", "value": 0}), vec![Some(0), Some(1), None], vec![Some(0), Some(1)]),
        ("font.axes.remove", json!({"axis": 0}), vec![Some(1)], vec![Some(0), Some(1)]),
        ("font.instance.set", json!({"instances": [0], "styleName": "Thin"}), vec![Some(0), Some(1)], vec![Some(0), Some(1)]),
        ("font.instance.duplicate", json!({"instances": [1], "to": 0}), vec![Some(0), Some(1)], vec![None, Some(0), Some(1)]),
        ("font.instance.remove", json!({"instances": [0]}), vec![Some(0), Some(1)], vec![Some(1)]),
    ];
    for (id, params, of_axes, of_styles) in cases {
        let mut s = opened();
        let before = (axes(&s), styles(&s));
        run(&mut s, id, params);
        let after = (axes(&s), styles(&s));
        assert_eq!((which(&before.0, &after.0), which(&before.1, &after.1)), (of_axes, of_styles), "{id}");
        run(&mut s, "edit.undo", json!({}));
        assert_eq!((axes(&s), styles(&s)), before, "{id}, undone");
        run(&mut s, "edit.redo", json!({}));
        assert_eq!((axes(&s), styles(&s)), after, "{id}, done again");
    }
}

#[test]
fn a_new_axis_is_one_axis_in_all_previews_and_never_one_that_was_there() {
    let mut s = opened();
    let mut seen = axes(&s);
    let new = |s: &Session| *axes(s).last().unwrap();
    run(&mut s, "font.axes.add", json!({"tag": "opsz", "value": 0}));
    seen.push(new(&s));
    run(&mut s, "edit.undo", json!({}));

    // A change that is taken back uses its numbers up, as one that is kept.
    for keep in [false, true] {
        s.begin("Add Axis").unwrap();
        s.preview("font.axes.add", &json!({"tag": "GRAD"})).unwrap();
        let first = new(&s);
        s.preview("font.axes.add", &json!({"tag": "XHGT"})).unwrap();
        assert_eq!(new(&s), first, "the same new axis in every preview");
        assert!(!seen.contains(&first), "keep {keep}: {first:?} was given before, {seen:?}");
        seen.push(first);
        if keep {
            assert!(s.commit().unwrap());
            assert_eq!(new(&s), first);
        } else {
            s.cancel().unwrap();
        }
    }
    run(&mut s, "font.axes.add", json!({"tag": "opsz", "value": 0}));
    assert!(!seen.contains(&new(&s)));
}

/// Every master and style by its name, with its value on each axis by the tag of the axis.
fn places(s: &Session) -> Vec<(String, BTreeMap<String, f64>)> {
    let font = s.font().unwrap();
    let place = |values: &[f64]| font.axes.iter().zip(values).map(|(axis, value)| (axis.tag.clone(), *value)).collect();
    let masters = font.masters.iter().map(|m| (m.name.clone(), place(&m.location.in_order(&font.axes))));
    masters.chain(font.instances.iter().map(|i| (i.name.clone(), place(&i.location.in_order(&font.axes))))).collect()
}

/// [`opened`], saved, and the file as another program wrote it since with `steps`.
fn changed_elsewhere(name: &str, steps: &[(&str, Value)]) -> (Session, PathBuf) {
    let dir = std::env::temp_dir().join(format!("glyphcraft-ids-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Test.glyphcraft");
    let mut s = opened();
    run(&mut s, "file.saveAs", json!({ "path": path }));
    let mut other = read(&path);
    for (id, params) in steps {
        run(&mut other, id, params.clone());
    }
    run(&mut other, "file.save", json!({}));
    (s, path)
}

fn read(path: &std::path::Path) -> Session {
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": path }));
    s
}

#[test]
fn what_another_version_changed_keeps_its_number_and_what_it_added_gets_one() {
    let steps = [
        ("font.instance.set", json!({"instances": [1], "styleName": "Heavy"})),
        ("font.instance.duplicate", json!({"instances": [0], "to": 2})),
        ("font.axes.set", json!({"axis": 1, "name": "Set Width"})),
        ("font.axes.add", json!({"tag": "opsz", "value": 0})),
        ("font.axes.reorder", json!({"order": [1, 2, 0]})),
    ];
    let (mut s, path) = changed_elsewhere("merge", &steps);
    let before = (axes(&s), styles(&s));
    run(&mut s, "document.mergeFromFile", json!({"path": path, "take": "all"}));
    assert_eq!(which(&before.0, &axes(&s)), [Some(1), None, Some(0)]);
    let now = which(&before.1, &styles(&s));
    assert_eq!((now[0], now.len()), (Some(0), 3), "Light is the style it was: {now:?}");
    assert_eq!(places(&s), places(&read(&path)));
    let all = styles(&s);
    assert!(all.iter().enumerate().all(|(i, id)| *id != StyleId::default() && !all[..i].contains(id)), "{all:?}");
    run(&mut s, "edit.undo", json!({}));
    assert_eq!((axes(&s), styles(&s)), before);
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

/// A review takes a list of the file as it is, so nothing says which style is which: none is taken for one that was there.
#[test]
fn the_styles_taken_from_the_file_on_disk_are_new_ones() {
    let steps = [("font.instance.remove", json!({"instances": [0]})), ("font.instance.duplicate", json!({"instances": [0], "to": 1}))];
    for accept in [json!("all"), json!([{"part": "instances"}])] {
        let (mut s, path) = changed_elsewhere("review", &steps);
        let before = (axes(&s), styles(&s));
        run(&mut s, "file.reviewExternalChanges", json!({"accept": accept}));
        assert_eq!(which(&before.1, &styles(&s)), [None, None], "{accept}");
        assert_eq!(axes(&s), before.0, "{accept}: the axes were not taken");
        assert_eq!(places(&s), places(&read(&path)), "{accept}");
        let all = styles(&s);
        assert!(all[0] != all[1] && !all.contains(&StyleId::default()), "{accept}: {all:?}");
        run(&mut s, "edit.undo", json!({}));
        assert_eq!((axes(&s), styles(&s)), before, "{accept}, undone");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}

/// Without numbers in the file its axes are told by their tags.
#[test]
fn an_axis_taken_from_the_file_on_disk_is_the_one_with_its_tag() {
    let steps = [("font.axes.add", json!({"tag": "opsz", "value": 0})), ("font.axes.reorder", json!({"order": [2, 1, 0]}))];
    let (mut s, path) = changed_elsewhere("review-axes", &steps);
    let before = axes(&s);
    run(&mut s, "file.reviewExternalChanges", json!({"accept": "all"}));
    assert_eq!(which(&before, &axes(&s)), [None, Some(1), Some(0)]);
    assert_eq!(places(&s), places(&read(&path)));
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

/// How the axes of a font came to be in their order, which says what numbers they have.
#[derive(Clone, Copy, Debug)]
enum Axes {
    /// Weight and Width, as the file has them.
    Read,
    /// The same, after somebody put them in that order.
    Reordered,
    /// Width and Weight, as the file has them.
    Swapped,
}

/// A font with one master and one style, at these weights and widths.
fn one_master(family: &str, (master, at): (&str, [f64; 2]), (style, there): (&str, [f64; 2]), axes: Axes) -> Font {
    let mut f = Font::new(family);
    let mut list = vec![("Weight", "wght"), ("Width", "wdth")];
    let swapped = !matches!(axes, Axes::Read);
    let place = |[weight, width]: [f64; 2]| PerAxis::as_read(if swapped { vec![width, weight] } else { vec![weight, width] });
    if swapped {
        list.reverse();
    }
    f.axes = list.into_iter().map(|(name, tag)| Axis { name: name.into(), tag: tag.into(), ..Axis::default() }).collect();
    let one = &mut Arc::make_mut(&mut f.masters)[0];
    (one.name, one.location) = (master.into(), place(at));
    f.instances = Arc::new(vec![Instance { name: style.into(), location: place(there), ..Instance::default() }]);
    f
}

/// The letter only the other font has.
const LETTER: &str = "wynn.test";

/// What a layer says of one axis: the place of an intermediate one, and the ends of the range of an alternate one.
type Says = (Option<f64>, Option<f64>, Option<f64>);

/// The layers of [`LETTER`] beside its master's, told apart by their widths, with what they say of the weight and of the width.
const SPECIAL: [(f64, [Says; 2]); 3] = [
    (510.0, [(Some(500.0), None, None), (None, None, None)]),
    (520.0, [(None, None, None), (Some(80.0), None, None)]),
    (530.0, [(None, Some(600.0), None), (None, None, Some(90.0))]),
];

fn letter(font: &Font, axes: Axes) -> Glyph {
    let master = font.masters[0].id.as_str();
    let mut glyph = Glyph::new(LETTER);
    glyph.layers.push(Layer::new(master, 500.0));
    for (width, mut says) in SPECIAL {
        if !matches!(axes, Axes::Read) {
            says.reverse();
        }
        let mut layer = Layer { id: format!("special-{width}"), ..Layer::new(master, width) };
        if says.iter().any(|(at, ..)| at.is_some()) {
            layer.info.attrs.coordinates = PerAxis::as_read(says.iter().map(|(at, ..)| *at).collect());
        } else {
            layer.info.attrs.axis_rules = PerAxis::as_read(says.iter().map(|&(_, min, max)| AxisRule { min, max }).collect());
        }
        glyph.layers.push(layer);
    }
    glyph
}

/// What the layers of [`LETTER`] say, by the tags of the axes; none without the letter.
fn special(s: &Session) -> Vec<(f64, BTreeMap<String, Says>)> {
    let font = s.font().unwrap();
    let says = |layer: &Layer, place: usize| {
        let rule = layer.info.attrs.axis_rules.at_place(&font.axes, place);
        (layer.info.attrs.coordinates.at_place(&font.axes, place), rule.min, rule.max)
    };
    let layers = font.glyph(LETTER).into_iter().flat_map(|glyph| &glyph.layers).filter(|layer| !layer.is_master_layer());
    let by_tag = |layer: &Layer| font.axes.iter().enumerate().map(|(place, axis)| (axis.tag.clone(), says(layer, place))).collect();
    let mut all: Vec<_> = layers.map(|layer| (layer.width, by_tag(layer))).collect();
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    all
}

/// Adds `f` to the documents, with its axes in the order somebody put them in.
fn open(s: &mut Session, f: Font, axes: Axes) {
    s.add_document(f, None).unwrap();
    if let Axes::Reordered = axes {
        run(s, "font.axes.reorder", json!({"order": [1, 0]}));
    }
}

/// Two fonts each count their axes from one, so one axis has two numbers, or two axes the same one. Whatever is taken from another
/// font has to stand where it does there, however the numbers came about in either.
#[test]
fn what_comes_from_another_font_stands_at_its_own_place() {
    // What is done with the other font, which is the second document and the file `path`; `path` is also where the first one is
    // saved where the file on disk is taken from.
    type Take = fn(&mut Session, &std::path::Path);
    fn accept(s: &mut Session, parts: Value) {
        run(s, "file.reviewExternalChanges", json!({ "accept": parts }));
    }
    let (regular, heavy) = (("Regular", [400.0, 100.0]), ("Heavy", [900.0, 75.0]));
    let (light, caption) = (("Light", [300.0, 110.0]), ("Caption", [650.0, 85.0]));
    fn copied(s: &mut Session) -> Value {
        run(s, "document.activate", json!({"index": 1}));
        let text = run(s, "edit.copy", json!({"glyphs": [LETTER]}))["json"].clone();
        run(s, "document.activate", json!({"index": 0}));
        text
    }
    // The last says whether the letter of the other font comes along.
    #[allow(clippy::type_complexity)]
    let cases: [(&str, bool, Take, &[(&str, [f64; 2])], bool); 10] = [
        (
            "add a master",
            false,
            |s, _| drop(run(s, "font.master.addFromOtherFont", json!({"sources": [{"font": 1, "master": 0}]}))),
            &[regular, heavy, light],
            false,
        ),
        ("merge a file", false, |s, path| drop(run(s, "document.mergeFromFile", json!({"path": path, "take": "all"}))), &[heavy, caption], true),
        (
            "a font between two",
            false,
            |s, _| {
                let title = |n: usize| s.documents()[n].title.clone();
                let two = json!({"a": title(0), "b": title(1), "amount": 0});
                run(s, "font.interpolateFonts", two);
            },
            &[regular, light],
            false,
        ),
        (
            "paste a letter",
            false,
            |s, _| {
                let text = copied(s);
                run(s, "edit.paste", json!({ "json": text }));
            },
            &[regular, light],
            true,
        ),
        (
            "paste a letter by its name",
            false,
            |s, _| {
                let text = copied(s);
                run(s, "edit.pasteSpecial", json!({"mode": "sameName", "json": text}));
            },
            &[regular, light],
            true,
        ),
        (
            "use a letter of the comparison",
            false,
            |s, _| {
                let row = json!({"category": "glyph", "key": LETTER});
                run(s, "compareFonts.useRight", json!({"left": {"document": 0}, "right": {"document": 1}, "row": row}));
            },
            &[regular, light],
            true,
        ),
        ("all of the file on disk", true, |s, _| accept(s, json!("all")), &[heavy, caption], true),
        ("the masters on disk", true, |s, _| accept(s, json!([{"part": "masters"}])), &[heavy, light], false),
        ("the styles on disk", true, |s, _| accept(s, json!([{"part": "instances"}])), &[regular, caption], false),
        (
            "the axes on disk",
            true,
            |s, _| {
                // Only what the file has otherwise can be accepted.
                let listed = run(s, "file.reviewExternalChanges", json!({}))["parts"].clone();
                if listed.as_array().unwrap().iter().any(|one| one["part"] == "axes") {
                    accept(s, json!([{"part": "axes"}]));
                }
            },
            &[regular, light],
            false,
        ),
    ];
    let mut wrong = Vec::new();
    for (nth, (what, on_disk, take, expected, comes)) in cases.into_iter().enumerate() {
        for mine in [Axes::Read, Axes::Reordered, Axes::Swapped] {
            for theirs in [Axes::Read, Axes::Reordered, Axes::Swapped] {
                // Use Left and Use Right refuse such layers when the axes of the two fonts are not in the same order.
                if what.contains("comparison") && matches!(mine, Axes::Swapped) != matches!(theirs, Axes::Swapped) {
                    continue;
                }
                let dir = std::env::temp_dir().join(format!("glyphcraft-ids-two-{nth}-{mine:?}-{theirs:?}-{}", std::process::id()));
                std::fs::create_dir_all(&dir).unwrap();
                let path = dir.join("Test.glyphcraft");
                let first = one_master("First", regular, light, mine);
                let mut s = Session::new();
                if on_disk {
                    s.add_document(first, None).unwrap();
                    run(&mut s, "file.saveAs", json!({ "path": path }));
                    if let Axes::Reordered = mine {
                        run(&mut s, "font.axes.reorder", json!({"order": [1, 0]}));
                    }
                } else {
                    open(&mut s, first, mine);
                }
                let mut second = one_master("Second", heavy, caption, theirs);
                if comes {
                    let letter = letter(&second, theirs);
                    second.glyphs.push(letter);
                }
                open(&mut s, second, theirs);
                let file = if on_disk { dir.join("Other.glyphcraft") } else { path.clone() };
                run(&mut s, "file.saveAs", json!({ "path": file }));
                if on_disk {
                    std::fs::copy(&file, &path).unwrap();
                }
                run(&mut s, "document.activate", json!({"index": 0}));
                take(&mut s, &path);
                let expected: Vec<(String, BTreeMap<String, f64>)> = expected
                    .iter()
                    .map(|(name, [weight, width])| (name.to_string(), BTreeMap::from([("wght".into(), *weight), ("wdth".into(), *width)])))
                    .collect();
                let now = places(&s);
                if now != expected {
                    wrong.push(format!("{what}, {mine:?} and {theirs:?}: {now:?}"));
                }
                let says = |[weight, width]: [Says; 2]| BTreeMap::from([("wght".to_string(), weight), ("wdth".to_string(), width)]);
                let expected = SPECIAL.into_iter().filter(|_| comes).map(|(width, on)| (width, says(on)));
                let layers = special(&s);
                if layers != expected.collect::<Vec<_>>() {
                    wrong.push(format!("{what}, {mine:?} and {theirs:?}: {layers:?}"));
                }
                // What is written is the same again.
                let kept = dir.join("Kept.glyphcraft");
                run(&mut s, "file.saveAs", json!({ "path": kept, "force": true }));
                let again = read(&kept);
                if (places(&again), special(&again)) != (now, layers) {
                    wrong.push(format!("{what}, {mine:?} and {theirs:?}, saved: {:?}, {:?}", places(&again), special(&again)));
                }
                let _ = std::fs::remove_dir_all(&dir);
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A letter comes back from the file as it was saved, onto the axes as they are since: in another order, one of them taken out and
/// added again, or with another tag.
#[test]
fn a_letter_from_before_stands_on_the_axes_there_are_now() {
    #[allow(clippy::type_complexity)]
    let changes: [(&str, &[(&str, Value)], &str); 4] = [
        ("nothing", &[], "wdth"),
        ("reordered", &[("font.axes.reorder", json!({"order": [1, 0]}))], "wdth"),
        ("added again", &[("font.axes.remove", json!({"axis": 1})), ("font.axes.add", json!({"tag": "wdth", "value": 0}))], "wdth"),
        ("another tag", &[("font.axes.set", json!({"axis": 1, "name": "Breadth", "tag": "BRDT"}))], "BRDT"),
    ];
    for (what, steps, width) in changes {
        for command in ["file.revertGlyph", "document.takeFrom"] {
            let mut font = one_master("First", ("Regular", [400.0, 100.0]), ("Light", [300.0, 110.0]), Axes::Read);
            let letter = letter(&font, Axes::Read);
            font.glyphs.push(letter);
            let mut s = Session::new();
            s.add_document(font, None).unwrap();
            run(&mut s, "glyph.removeGlyph", json!({"glyphs": [LETTER]}));
            for (id, params) in steps {
                run(&mut s, id, params.clone());
            }
            run(&mut s, command, json!({"glyphs": [LETTER]}));
            let says = |[on_weight, on_width]: [Says; 2]| BTreeMap::from([("wght".to_string(), on_weight), (width.to_string(), on_width)]);
            let expected: Vec<_> = SPECIAL.into_iter().map(|(advance, on)| (advance, says(on))).collect();
            assert_eq!(special(&s), expected, "{what}, {command}");
        }
    }
}

/// Every style of the document has a number of its own also after it went back to a saved state that was read from the disk.
#[test]
fn going_back_to_a_state_from_the_disk_leaves_no_style_without_a_number() {
    let (mut s, path) = changed_elsewhere("back", &[("font.instance.set", json!({"instances": [1], "styleName": "Heavy"}))]);
    run(&mut s, "font.axes.set", json!({"axis": 0, "name": "Boldness"}));
    let before = styles(&s);
    run(&mut s, "file.reviewExternalChanges", json!({"accept": "all"}));
    run(&mut s, "file.revertToSaved", json!({}));
    let now = styles(&s);
    assert!(now.len() == 2 && now[0] != now[1] && !now.contains(&StyleId::default()), "{before:?}, {now:?}");
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

/// [`opened`] with the letter in it, and an empty folder for its files.
fn with_the_letter(name: &str) -> (Session, PathBuf) {
    let dir = std::env::temp_dir().join(format!("glyphcraft-ids-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut font = opened().font().unwrap().clone();
    let letter = letter(&font, Axes::Read);
    font.glyphs.push(letter);
    let mut s = Session::new();
    s.add_document(font, None).unwrap();
    (s, dir)
}

/// The recovered copy and the file it belongs to each count their axes and styles from one, here in two orders.
#[test]
fn a_recovered_document_goes_back_to_its_file_with_the_numbers_it_has() {
    let (mut work, dir) = with_the_letter("recovered");
    let write = |name: &str, s: &Session| {
        let path = dir.join(name);
        std::fs::write(&path, glyphcraft_engine::recovery::encode(s.font().unwrap()).unwrap()).unwrap();
        path
    };
    let original = write("Original.glyphcraft", &work);
    run(&mut work, "font.axes.reorder", json!({"order": [1, 0]}));
    run(&mut work, "font.instance.set", json!({"instances": [1], "styleName": "Heavy"}));
    run(&mut work, "font.instance.duplicate", json!({"instances": [1], "to": 0}));
    let copy = write("Copy.glyphcraft", &work);

    let mut s = Session::new();
    run(&mut s, "file.openRecovered", json!({"path": copy, "original": original}));
    let before = (axes(&s), styles(&s));
    run(&mut s, "file.revertToSaved", json!({}));
    let saved = read(&original);
    assert_eq!((places(&s), special(&s)), (places(&saved), special(&saved)));
    assert_eq!(which(&before.0, &axes(&s)), [Some(1), Some(0)]);
    let now = styles(&s);
    assert_eq!(which(&before.1, &now), [Some(1), None], "Light is the style it was, and Bold is none of the others");
    assert!(now[0] != now[1] && !now.contains(&StyleId::default()), "{now:?}");
    run(&mut s, "edit.undo", json!({}));
    assert_eq!((axes(&s), styles(&s)), before);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Version 2 has the place of a layer in its name alone, in the order of the axes.
#[test]
fn a_layer_whose_name_says_its_place_in_the_old_order_gets_another_in_version_2() {
    let mut font = opened().font().unwrap().clone();
    let mut between = Layer { id: "between".into(), ..Layer::new(font.masters[0].id.as_str(), 510.0) };
    between.info.name = Some("{550, 80}".into());
    between.info.attrs.coordinates = PerAxis::as_read(vec![Some(550.0), Some(80.0)]);
    let mut glyph = Glyph::new(LETTER);
    glyph.layers.extend([Layer::new(font.masters[0].id.as_str(), 500.0), between]);
    font.glyphs.push(glyph);
    font.source.glyphs_version = Some(2);
    let mut s = Session::new();
    s.add_document(font, None).unwrap();
    let reported = |s: &Session| {
        let lost = glyphcraft_io_glyphs::info_losses(s.font().unwrap());
        lost.iter().any(|line| line.starts_with("intermediate layers whose place version 2 cannot say"))
    };
    assert!(!reported(&s), "the name says the place");
    run(&mut s, "font.axes.reorder", json!({"order": [1, 0]}));
    assert!(!reported(&s), "the file gets a name with the new order");
    let text = glyphcraft_io_glyphs::write(s.font().unwrap()).unwrap();
    assert!(text.contains("name = \"{80, 550}\";"), "{text}");
}

/// A save into another layer reads the file again, and what it read becomes the saved state of the document.
#[test]
fn a_save_into_another_layer_leaves_the_places_in_the_file_and_in_the_saved_state() {
    let (mut s, dir) = with_the_letter("layer");
    let path = dir.join("Test.designspace");
    run(&mut s, "file.saveAs", json!({ "path": path, "force": true }));
    let on_disk = |path: &std::path::Path| {
        let s = read(path);
        (places(&s), special(&s))
    };
    // The layer the save adds says nothing of the axes.
    #[allow(clippy::type_complexity)]
    let but_drafts = |(places, mut layers): (Vec<_>, Vec<(f64, BTreeMap<String, Says>)>)| {
        layers.retain(|(width, _)| *width != 500.0);
        (places, layers)
    };
    let expected = on_disk(&path);
    #[allow(clippy::type_complexity)]
    // After the revert: an axis that was removed is there again, and the new one that had its tag is not that one.
    let changes: [(&[(&str, Value)], [Option<usize>; 2]); 2] = [
        (&[("font.axes.reorder", json!({"order": [1, 0]}))], [Some(1), Some(0)]),
        (&[("font.axes.remove", json!({"axis": 1})), ("font.axes.add", json!({"tag": "wdth", "value": 0}))], [Some(0), None]),
    ];
    for (steps, stand) in changes {
        let mut s = read(&path);
        for (id, params) in steps {
            run(&mut s, id, params.clone());
        }
        let before = (axes(&s), styles(&s));
        run(&mut s, "file.save", json!({"layer": "drafts"}));
        assert_eq!((axes(&s), styles(&s)), before);
        assert_eq!(but_drafts(on_disk(&path)), but_drafts(expected.clone()), "the file, {steps:?}");
        run(&mut s, "file.revertToSaved", json!({}));
        assert_eq!(but_drafts((places(&s), special(&s))), but_drafts(expected.clone()), "the saved state, {steps:?}");
        assert_eq!(which(&before.0, &axes(&s)), stand, "{steps:?}");
        assert_eq!(styles(&s), before.1, "{steps:?}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Each side of the text of a glyph is what its file holds, with the values in the order of the axes there.
#[test]
fn the_text_of_a_glyph_in_a_review_has_the_values_as_a_file_has_them() {
    let (mut s, dir) = with_the_letter("text");
    let path = dir.join("Test.glyphcraft");
    run(&mut s, "file.saveAs", json!({ "path": path }));
    run(&mut s, "font.axes.reorder", json!({"order": [1, 0]}));
    let review = run(&mut s, "file.reviewExternalChanges", json!({"glyph": LETTER}));
    let lines = review["text"].as_array().unwrap();
    let side =
        |other: &str| lines.iter().filter(|line| line["op"] != other).map(|line| line["text"].as_str().unwrap()).collect::<Vec<_>>().join("\n");
    let stored = |path: &std::path::Path| {
        let s = read(path);
        serde_json::to_string_pretty(s.font().unwrap().glyph(LETTER).unwrap()).unwrap()
    };
    assert_eq!(side("-"), stored(&path), "the file");
    let kept = dir.join("Kept.glyphcraft");
    run(&mut s, "file.saveAs", json!({ "path": kept }));
    assert_eq!(side("+"), stored(&kept), "the document");
    assert_ne!(side("-"), side("+"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// An axis that was removed and added again is another one than that of the saved state, and what comes from the file stands on it.
#[test]
fn what_is_accepted_from_disk_stands_on_an_axis_that_was_added_again() {
    for accept in [json!("all"), json!([{"part": "masters"}, {"part": "instances"}, {"glyph": LETTER}])] {
        let mut font = one_master("First", ("Regular", [400.0, 90.0]), ("Light", [300.0, 110.0]), Axes::Read);
        let letter = letter(&font, Axes::Read);
        font.glyphs.push(letter);
        let dir = std::env::temp_dir().join(format!("glyphcraft-ids-again-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Test.glyphcraft");
        let mut s = Session::new();
        s.add_document(font, None).unwrap();
        run(&mut s, "file.saveAs", json!({ "path": path }));

        let mut other = read(&path).font().unwrap().clone();
        Arc::make_mut(&mut other.masters)[0].name = "Book".into();
        Arc::make_mut(&mut other.instances)[0].name = "Thin".into();
        other.glyphs.get_mut(LETTER).unwrap().layers.iter_mut().for_each(|layer| layer.width += 1.0);
        std::fs::write(&path, glyphcraft_engine::recovery::encode(&other).unwrap()).unwrap();

        run(&mut s, "font.axes.remove", json!({"axis": 1}));
        run(&mut s, "font.axes.add", json!({"tag": "wdth", "value": 0}));
        let before = axes(&s);
        run(&mut s, "file.reviewExternalChanges", json!({"accept": accept}));
        let there = read(&path);
        assert_eq!((places(&s), special(&s)), (places(&there), special(&there)), "{accept}");
        assert_eq!(axes(&s), before, "{accept}");
        let kept = dir.join("Kept.glyphcraft");
        run(&mut s, "file.saveAs", json!({ "path": kept }));
        let again = read(&kept);
        assert_eq!((places(&again), special(&again)), (places(&there), special(&there)), "{accept}, saved");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
