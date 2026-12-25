//! The numbers of the axes and styles of an open document (`glyphcraft_model::ids`): what a command, undo and a preview do
//! to them.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_model::{Axis, AxisId, Font, Instance, PerAxis, StyleId};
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
        ("font.axes.add", json!({"tag": "opsz"}), vec![Some(0), Some(1), None], vec![Some(0), Some(1)]),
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
    run(&mut s, "font.axes.add", json!({"tag": "opsz"}));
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
    run(&mut s, "font.axes.add", json!({"tag": "opsz"}));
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
        ("font.axes.add", json!({"tag": "opsz"})),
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
    let steps = [("font.axes.add", json!({"tag": "opsz"})), ("font.axes.reorder", json!({"order": [2, 1, 0]}))];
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
    // saved for the last three.
    type Take = fn(&mut Session, &std::path::Path);
    fn accept(s: &mut Session, parts: Value) {
        run(s, "file.reviewExternalChanges", json!({ "accept": parts }));
    }
    let (regular, heavy) = (("Regular", [400.0, 100.0]), ("Heavy", [900.0, 75.0]));
    let (light, caption) = (("Light", [300.0, 110.0]), ("Caption", [650.0, 85.0]));
    let cases: [(&str, bool, Take, &[(&str, [f64; 2])]); 7] = [
        (
            "add a master",
            false,
            |s, _| drop(run(s, "font.master.addFromOtherFont", json!({"sources": [{"font": 1, "master": 0}]}))),
            &[regular, heavy, light],
        ),
        ("merge a file", false, |s, path| drop(run(s, "document.mergeFromFile", json!({"path": path, "take": "all"}))), &[heavy, caption]),
        (
            "a font between two",
            false,
            |s, _| {
                let title = |n: usize| s.documents()[n].title.clone();
                let two = json!({"a": title(0), "b": title(1), "amount": 0});
                run(s, "font.interpolateFonts", two);
            },
            &[regular, light],
        ),
        ("all of the file on disk", true, |s, _| accept(s, json!("all")), &[heavy, caption]),
        ("the masters on disk", true, |s, _| accept(s, json!([{"part": "masters"}])), &[heavy, light]),
        ("the styles on disk", true, |s, _| accept(s, json!([{"part": "instances"}])), &[regular, caption]),
        ("the axes on disk", true, |s, _| accept(s, json!([{"part": "axes"}])), &[regular, light]),
    ];
    let mut wrong = Vec::new();
    for (nth, (what, on_disk, take, expected)) in cases.into_iter().enumerate() {
        for mine in [Axes::Read, Axes::Reordered, Axes::Swapped] {
            for theirs in [Axes::Read, Axes::Reordered, Axes::Swapped] {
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
                open(&mut s, one_master("Second", heavy, caption, theirs), theirs);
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
                // What is written is the same again.
                let kept = dir.join("Kept.glyphcraft");
                run(&mut s, "file.saveAs", json!({ "path": kept, "force": true }));
                if places(&read(&kept)) != now {
                    wrong.push(format!("{what}, {mine:?} and {theirs:?}, saved: {:?}", places(&read(&kept))));
                }
                let _ = std::fs::remove_dir_all(&dir);
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
