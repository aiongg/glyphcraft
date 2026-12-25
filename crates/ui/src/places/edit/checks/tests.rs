//! The panel Checks, as a person uses it.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use std::sync::Arc;
use std::time::Duration;

use craft::host::{Host, Picked, ScriptedFiles};
use egui::{Rect, pos2};
use glyphcraft_model::{Node, NodeKind, Path, Shape};
use serde_json::{Value, json};

use super::found::{large, troubled};
use crate::app::APP;
use crate::places::release::work::Desk;
use crate::places::testing::{found, go, hover, press, rect, said, started, steps, written};
use crate::shell::font_info_tabs::{EntryKey, EntryKind};
use crate::testing::TestApp;

/// A path that is open is left out of the files.
const FAULT: &str = "Open paths";
/// A point on another one changes nothing in them.
const DETAIL: &str = "Duplicate nodes";
/// A hole that runs the same way as the shape around it is filled.
const DIRECTION: &str = "Wrong path direction";

/// Edit at `held`, with an open path in each of `letters`, in every weight.
fn faulty(letters: &[&str], held: &str) -> TestApp {
    changed(letters, held, |path| path.closed = false)
}

/// Edit at `held`, with a point that lies on another one in each of `letters`, in every weight.
fn untidy(letters: &[&str], held: &str) -> TestApp {
    changed(letters, held, |path| {
        if let Some(first) = path.nodes.first().cloned() {
            path.nodes.insert(0, first);
        }
    })
}

fn changed(letters: &[&str], held: &str, change: impl Fn(&mut Path)) -> TestApp {
    let mut t = started();
    for name in letters {
        t.app
            .session
            .edit("another drawing", |font| {
                let mut glyph = font.glyph_mut(name)?;
                for layer in &mut glyph.layers {
                    if let Some(Shape::Path(path)) = layer.shapes.first_mut() {
                        change(path);
                    }
                }
                Ok(())
            })
            .unwrap();
    }
    go(&mut t, json!({"place": "edit", "glyph": held, "tool": "select"}));
    t
}

/// Opens the panel, or closes it.
fn toggle(t: &mut TestApp, show: bool) {
    t.ok("engine.execute", json!({"command": "window.togglePanel", "params": {"panel": "edit.checks", "show": show}}));
    t.frames(3);
}

/// Opens the panel at the whole font.
fn open(t: &mut TestApp) {
    toggle(t, true);
    about(t, "Font");
}

/// Runs frames until `done`, or for half a minute; the checks run on other threads.
fn wait(t: &mut TestApp, mut done: impl FnMut(&mut TestApp) -> bool) -> bool {
    for _ in 0..600 {
        if done(t) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
        t.frames(2);
    }
    false
}

fn closed(t: &TestApp, name: &str) -> bool {
    let layers = &t.app.session.font().unwrap().glyph(name).unwrap().layers;
    layers.iter().filter(|layer| layer.is_master_layer()).all(|layer| matches!(&layer.shapes[0], Shape::Path(path) if path.closed))
}

/// The buttons called just `name`, with the places they stand at.
fn buttons(t: &mut TestApp, name: &str) -> Vec<(Value, Rect)> {
    let all = t.ok("ui.elements", json!({"role": "button", "limit": 2000}));
    let at = |e: &Value, i: usize| e["rect"][i].as_f64().unwrap() as f32;
    let place = |e: &Value| Rect::from_min_max(pos2(at(e, 0), at(e, 1)), pos2(at(e, 2), at(e, 3)));
    let named = all["elements"].as_array().unwrap().iter().filter(|e| e["label"] == name);
    named.map(|e| (e.clone(), place(e))).collect()
}

fn click(t: &mut TestApp, (button, _): (Value, Rect)) {
    assert_eq!(button["enabled"], true, "{button}");
    t.ok("ui.click", json!({"element": button["id"]}));
    t.frames(4);
}

/// Presses the one of the three segments called `name`.
fn about(t: &mut TestApp, name: &str) {
    let (_, files) = buttons(t, "Files").remove(0);
    let beside = |at: &Rect| (at.top() - files.top()).abs() < 1.0;
    let segment = buttons(t, name).into_iter().find(|(_, at)| beside(at)).unwrap();
    click(t, segment);
}

/// Opens the menu of the panel: its dots are the lowest ones over the segments; other panels have dots of their own.
fn panel_menu(t: &mut TestApp) {
    let (_, files) = buttons(t, "Files").remove(0);
    let over = |at: &Rect| at.top() < files.top() && at.left() < files.right() + 40.0 && at.right() > files.left();
    let dots = buttons(t, "Panel Menu").into_iter().filter(|(_, at)| over(at)).max_by(|a, b| a.1.top().total_cmp(&b.1.top()));
    click(t, dots.unwrap());
}

/// Presses the icon `name` of the row `row`, which shows while the pointer is on it.
fn icon(t: &mut TestApp, row: &str, name: &str) {
    let row = rect(t, row);
    hover(t, row.center());
    t.frames(2);
    let icon = buttons(t, name).into_iter().find(|(_, at)| row.contains(at.center())).unwrap();
    click(t, icon);
}

/// Whether Fix All in the bottom row can be pressed.
fn fix_all(t: &mut TestApp) -> bool {
    buttons(t, "Fix All").iter().any(|(button, _)| button["enabled"] == true)
}

/// Whether the row `row` shows, with the number `count`.
fn counts(t: &mut TestApp, row: &str, count: usize) -> bool {
    found(t, row).is_some_and(|at| written(t, at).contains(&count.to_string()))
}

fn held(t: &TestApp) -> Arc<str> {
    t.app.places.as_ref().unwrap().glyph_of(&t.app.view.state, false)
}

/// Nobody is made to wait for minutes, or to lose the window for want of memory, by opening the panel. The held letter
/// is looked at alone when the list is about it.
#[test]
fn a_large_font_is_checked_only_when_one_asks() {
    let mut t = faulty(&["n"], "n");
    assert!(!large(t.app.session.font().unwrap()));
    t.app
        .session
        .edit("very many glyphs", |font| {
            for i in 0..10_000 {
                font.add_glyph(&format!("many{i:05}"), vec![], 500.0)?;
            }
            Ok(())
        })
        .unwrap();
    assert!(large(t.app.session.font().unwrap()));
    open(&mut t);
    let unchecked = |t: &TestApp| t.frames.texts().iter().any(|run| run.text == "Not checked");
    for segment in ["Files", "Font"] {
        about(&mut t, segment);
        t.frames(10);
        assert!(unchecked(&t), "{segment}");
    }
    assert!(found(&mut t, FAULT).is_none());
    about(&mut t, "Glyph");
    assert!(wait(&mut t, |t| counts(t, FAULT, 2)), "the held letter was looked at");
    about(&mut t, "Font");
    t.frames(10);
    assert!(found(&mut t, FAULT).is_none() && unchecked(&t), "and nothing else");
    press(&mut t, "Check Again");
    assert!(wait(&mut t, |t| found(t, FAULT).is_some()), "the font was looked at");
    t.frames(20);
    assert!(!fix_all(&mut t), "Fix All is not tried");
    // Another font, and nothing begins by itself again.
    t.ok("engine.execute", json!({"command": "spacing.setWidth", "params": {"glyphs": ["o"], "value": 700}}));
    t.frames(10);
    assert!(unchecked(&t));
}

/// The dot at the icon counts the faults of the held letter as the list does: none of another letter, none that is ignored,
/// and nothing that makes no file wrong.
#[test]
fn the_dot_counts_the_faults_of_one_letter() {
    let count = |t: &mut TestApp, name: &str| troubled(&mut t.app.session, &Desk::alone(), &name.into()).unwrap();
    let mut t = faulty(&["n", "o"], "n");
    assert_eq!((count(&mut t, "n"), count(&mut t, "h")), (2, 0), "one in each weight");
    t.ok("engine.execute", json!({"command": "audit.ignoreIssue", "params": {"check": "check.outlines.openPath", "glyph": "n"}}));
    assert_eq!((count(&mut t, "n"), count(&mut t, "o")), (0, 2));
    assert_eq!(count(&mut untidy(&["n"], "n"), "n"), 0);
}

/// The icon of the closed panel says how many faults the held letter has, and only its title at a letter without one.
#[test]
fn the_icon_of_checks_says_that_the_held_glyph_has_a_fault() {
    const SAID: &str = "Checks: 2 problems in this glyph";
    let mut t = faulty(&["n", "o"], "n");
    assert!(wait(&mut t, |t| found(t, SAID).is_some()), "one in each weight");
    go(&mut t, json!({"place": "edit", "glyph": "h"}));
    assert_eq!(found(&mut t, "Checks:"), None, "those of n are not those of h");
    assert!(found(&mut t, "Checks").is_some());
    go(&mut t, json!({"place": "edit", "glyph": "o"}));
    assert!(wait(&mut t, |t| found(t, SAID).is_some()));
}

/// Whoever follows the dot finds the list at the held glyph; whoever was sent to the font finds that.
#[test]
fn checks_opens_at_the_held_glyph_when_it_has_a_fault() {
    let mut t = faulty(&["n", "o"], "n");
    // The faults are known a little later: they are looked for away from the window.
    let reopened = |t: &mut TestApp, count: usize| {
        toggle(t, false);
        // The panel beside its icon shows until it has faded out.
        t.frames(30);
        toggle(t, true);
        counts(t, FAULT, count)
    };
    assert!(wait(&mut t, |t| reopened(t, 2)), "those of n");
    about(&mut t, "Font");
    toggle(&mut t, false);
    go(&mut t, json!({"place": "edit", "glyph": "h"}));
    assert!(wait(&mut t, |t| reopened(t, 4)), "h has none");
    toggle(&mut t, false);
    go(&mut t, json!({"place": "edit", "glyph": "n", "checks": "font"}));
    toggle(&mut t, true);
    assert!(counts(&mut t, FAULT, 4), "as asked");
}

#[test]
fn a_fault_shows_its_glyphs_leads_there_and_is_repaired_in_one_step() {
    let mut t = faulty(&["n", "o"], "h");
    open(&mut t);
    // One in each letter and weight.
    assert!(wait(&mut t, |t| counts(t, FAULT, 4)));
    press(&mut t, FAULT);
    let row = rect(&mut t, FAULT);
    let under = |at: &Rect| at.top() >= row.bottom() - 1.0 && at.top() < row.bottom() + row.height() && row.x_range().contains(at.center().x);
    let glyph = buttons(&mut t, "o").into_iter().find(|(_, at)| under(at)).unwrap();
    click(&mut t, glyph);
    assert_eq!(&*held(&t), "o", "a press on the glyph holds it");
    let before = steps(&t);
    icon(&mut t, FAULT, "Fix");
    assert!(wait(&mut t, |t| closed(t, "n") && closed(t, "o")));
    assert_eq!(steps(&t), before + 1);
    assert!(wait(&mut t, |t| found(t, FAULT).is_none()), "what is repaired leaves the list");
}

/// Edit at h, with a node of o that lies on another one in Regular alone: without it the weights no longer match.
fn uneven(letters: &[&str]) -> TestApp {
    let mut t = untidy(letters, "h");
    t.app
        .session
        .edit("a node in each weight", |font| {
            for (layer, halfway) in font.glyph_mut("o")?.layers.iter_mut().zip([0.0, 0.5]) {
                if let Some(Shape::Path(path)) = layer.shapes.first_mut() {
                    let (a, b) = (path.nodes[0].clone(), &path.nodes[1]);
                    let node = Node::new(a.x + (b.x - a.x) * halfway, a.y + (b.y - a.y) * halfway, NodeKind::Line);
                    path.nodes.insert(1, node);
                }
            }
            Ok(())
        })
        .unwrap();
    t
}

/// Whether the row `row` has Fix under the pointer, which rests on it afterwards.
fn fixes(t: &mut TestApp, row: &str) -> bool {
    let row = rect(t, row);
    hover(t, row.center());
    t.frames(2);
    buttons(t, "Fix").into_iter().any(|(_, at)| row.contains(at.center()))
}

/// Also while a macro takes the repair down.
#[test]
fn a_repair_says_how_many_glyphs_it_repaired_and_why_the_others_stay() {
    for recorded in [false, true] {
        let mut t = uneven(&["n"]);
        if recorded {
            t.ok("ui.menu.invoke", json!({"command": "script.recordMacro"}));
            go(&mut t, json!({"place": "edit", "glyph": "h", "tool": "select"}));
        }
        open(&mut t);
        assert!(wait(&mut t, |t| counts(t, DETAIL, 3)), "two of n, one of o");
        icon(&mut t, DETAIL, "Fix");
        let words = "Fixed in 1 glyph. Not fixed in 1: the masters would no longer match.";
        assert!(wait(&mut t, |t| said(t) == words), "recorded: {recorded}, {}", said(&mut t));
    }
}

/// Handles that cross have no repair at all. That of the node would be taken back, which the trial finds out; the row says why.
#[test]
fn a_row_has_fix_only_where_something_can_be_repaired() {
    use NodeKind::{Curve, Line, OffCurve};
    const CROSSED: &str = "Crossed handles";
    let mut t = uneven(&[]);
    t.app
        .session
        .edit("handles that cross", |font| {
            let nodes =
                [(0.0, -200.0, Line), (100.0, -200.0, Line), (100.0, 0.0, Line), (0.0, 100.0, OffCurve), (51.0, 50.0, OffCurve), (0.0, 0.0, Curve)];
            for layer in &mut font.glyph_mut("n")?.layers {
                layer.shapes = vec![Shape::Path(Path::new(true, nodes.map(|(x, y, kind)| Node::new(x, y, kind)).to_vec()))];
            }
            Ok(())
        })
        .unwrap();
    open(&mut t);
    assert!(wait(&mut t, |t| counts(t, CROSSED, 2)));
    assert!(!fixes(&mut t, CROSSED));
    assert!(wait(&mut t, |t| !fixes(t, DETAIL)));
    t.frames.advance(2.0);
    t.frames(3);
    assert!(t.frames.texts().iter().any(|run| run.text.starts_with("Not fixed: the masters would no longer match")));
}

/// A node of o is smooth in Regular and in Bold and makes a corner between them: its line names the glyph and both masters,
/// and a press shows the place halfway, with a ring around the node.
#[test]
fn a_kink_is_named_with_its_masters_and_leads_to_the_place_between_them() {
    use NodeKind::Line;
    let corners = [(20.0, 100.0), (70.0, 100.0), (70.0, 150.0), (20.0, 150.0)];
    let square = |corners: &[(f64, f64)]| Path::new(true, corners.iter().map(|&(x, y)| Node::new(x, y, Line)).collect());
    assert!(ring_at_a_kink(None), "a ring around the node");
    assert!(ring_at_a_kink(Some([square(&corners), square(&corners)])), "with a second path that blends");
    assert!(!ring_at_a_kink(Some([square(&corners), square(&corners[..3])])), "no ring where the letter has no drawing");
}

/// Presses the line of a kink in o, which has the paths `beside` next to the one that kinks, and looks where it leads. Whether
/// the column of the place between the drawings has a ring.
fn ring_at_a_kink(beside: Option<[Path; 2]>) -> bool {
    use NodeKind::{Curve, Line, OffCurve};
    const KINK: &str = "Kink between masters";
    let mut t = started();
    let bow = |before: (f64, f64), after: (f64, f64)| {
        let ends = [(200.0, 100.0, OffCurve), (200.0, 200.0, Curve), (-100.0, 200.0, Line), (-100.0, 100.0, OffCurve)];
        let nodes = [(0.0, 0.0, Curve), (after.0, after.1, OffCurve)].into_iter().chain(ends).chain([(before.0, before.1, OffCurve)]);
        Path::new(true, nodes.map(|(x, y, kind)| Node::new(x, y, kind)).collect())
    };
    let drawn = [bow((-10.0, 0.0), (200.0, 0.0)), bow((-187.9385, -68.404), (9.396926, 3.420201))];
    t.app
        .session
        .edit("bows", |font| {
            for (i, (layer, path)) in font.glyph_mut("o")?.layers.iter_mut().zip(drawn).enumerate() {
                // So narrow that the node is near the middle of its column, with the outline or without.
                layer.width = 100.0;
                let more = beside.as_ref().map(|paths| paths[i].clone());
                layer.shapes = std::iter::once(path).chain(more).map(Shape::Path).collect();
            }
            Ok(())
        })
        .unwrap();
    go(&mut t, json!({"place": "edit", "glyph": "n", "tool": "select"}));
    open(&mut t);
    assert!(wait(&mut t, |t| counts(t, KINK, 1)));
    press(&mut t, KINK);
    t.frames(2);
    let row = rect(&mut t, KINK);
    let under = |at: &Rect| at.top() >= row.bottom() - 1.0 && at.top() < row.bottom() + row.height() && row.x_range().contains(at.center().x);
    let line = buttons(&mut t, "o").into_iter().find(|(_, at)| under(at)).unwrap();
    assert!(written(&t, line.1).contains(&"Regular – Bold".to_string()), "{:?}", written(&t, line.1));
    click(&mut t, line);
    t.frames(6);
    let first = t.ok("ui.inspect", json!({}))["places"]["first"].clone();
    assert_eq!((&first["place"], &first["glyph"]), (&json!("weights"), &json!("o")), "{first}");
    let slot = &t.app.places.as_ref().unwrap();
    let view = slot.view_of(&t.app.view.state, false).unwrap();
    let held = view.weight().unwrap();
    assert_eq!(held.location, [500.0], "halfway from 100 to 900");
    t.frames.record_paint();
    t.frame();
    let mut paint = t.frames.take_paint().unwrap();
    paint.textures_delta.clear();
    // The button stands in the middle of the column; the drawings beside it may have rings of their own.
    let column = rect(&mut t, "Draw Here").x_range();
    paint.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Circle(c) if c.radius == 13.0 && column.contains(c.center.x)))
}

/// An o whose hole is drawn the same way round as the shape around it, in both weights.
#[test]
fn fix_all_opens_a_hole_in_one_step_and_goes() {
    let mut t = started();
    t.app
        .session
        .edit("a hole", |font| {
            for layer in &mut font.glyph_mut("o")?.layers {
                let mut inner = layer.shapes[0].clone();
                if let Shape::Path(path) = &mut inner {
                    path.nodes.iter_mut().for_each(|node| (node.x, node.y) = (node.x * 0.5 + 125.0, node.y * 0.5 + 125.0));
                }
                layer.shapes.push(inner);
            }
            Ok(())
        })
        .unwrap();
    go(&mut t, json!({"place": "edit", "glyph": "o", "tool": "select"}));
    open(&mut t);
    assert!(wait(&mut t, fix_all));
    assert!(counts(&mut t, DIRECTION, 2), "one in each weight");
    let before = steps(&t);
    press(&mut t, "Fix All");
    assert_eq!(steps(&t), before + 1);
    let shapes = |t: &TestApp| t.app.session.font().unwrap().glyph("o").unwrap().layers.iter().map(|l| l.shapes.len()).max();
    assert_eq!(shapes(&t), Some(2), "nothing melted");
    assert!(!fix_all(&mut t), "off until the font was looked at again, and where nothing can be repaired");
    assert!(wait(&mut t, |t| found(t, DIRECTION).is_none()));
}

/// A new font has the alphabet, most of it not drawn: one row that leads to those letters.
#[test]
fn letters_without_a_drawing_are_one_row_and_no_fault() {
    let mut t = started();
    go(&mut t, json!({"place": "edit", "glyph": "n", "tool": "select"}));
    open(&mut t);
    let count = crate::places::release::letters::empty(&t.app.session).len();
    assert!(count > 1);
    assert!(wait(&mut t, |t| counts(t, "Empty glyphs", count)));
    assert_eq!(buttons(&mut t, "Empty glyphs").len(), 1);
    press(&mut t, "Empty glyphs");
    t.frames(3);
    assert_eq!(t.app.places.as_ref().unwrap().first.place, "glyphs");
}

/// Under Glyph the buttons of a row are about the held glyph alone; under Font about all of its kind.
#[test]
fn a_fault_is_ignored_in_one_glyph_or_in_all_and_comes_back_with_the_ignored() {
    let mut t = faulty(&["n", "o"], "n");
    open(&mut t);
    assert!(wait(&mut t, |t| counts(t, FAULT, 4)));
    about(&mut t, "Glyph");
    assert!(counts(&mut t, FAULT, 2));
    icon(&mut t, FAULT, "Ignore");
    assert!(wait(&mut t, |t| found(t, FAULT).is_none()));
    about(&mut t, "Font");
    assert!(counts(&mut t, FAULT, 2), "that of o stays");
    icon(&mut t, FAULT, "Ignore");
    assert!(wait(&mut t, |t| found(t, FAULT).is_none()));

    panel_menu(&mut t);
    press(&mut t, "Show Ignored");
    assert!(wait(&mut t, |t| found(t, FAULT).is_some()));
    icon(&mut t, FAULT, "Stop Ignoring");
    assert!(wait(&mut t, |t| counts(t, FAULT, 4)));
}

/// Stop Ignoring on the row of a letter takes back what was ignored for the whole font alone: the own entry of another
/// letter stays.
#[test]
fn stop_ignoring_in_one_glyph_keeps_the_entries_of_the_others() {
    let mut t = faulty(&["n", "o"], "n");
    open(&mut t);
    assert!(wait(&mut t, |t| counts(t, FAULT, 4)));
    about(&mut t, "Glyph");
    assert!(counts(&mut t, FAULT, 2));
    icon(&mut t, FAULT, "Ignore");
    assert!(wait(&mut t, |t| found(t, FAULT).is_none()));
    about(&mut t, "Font");
    icon(&mut t, FAULT, "Ignore");
    assert!(wait(&mut t, |t| found(t, FAULT).is_none()));

    go(&mut t, json!({"place": "edit", "glyph": "o"}));
    about(&mut t, "Glyph");
    panel_menu(&mut t);
    press(&mut t, "Show Ignored");
    assert!(wait(&mut t, |t| found(t, FAULT).is_some()));
    icon(&mut t, FAULT, "Stop Ignoring");
    t.frames(20);
    let listed = t.app.session.execute("audit.listIgnored", &json!({})).unwrap();
    let entries = listed["entries"].as_array().unwrap();
    assert_eq!(entries.iter().map(|e| e["glyph"].as_str()).collect::<Vec<_>>(), [Some("n")], "{listed}");
}

#[test]
fn what_makes_no_file_wrong_shows_but_has_no_part_in_fix_all() {
    let mut t = untidy(&["n"], "n");
    open(&mut t);
    assert!(wait(&mut t, |t| counts(t, DETAIL, 2)));
    t.frames(20);
    assert!(!fix_all(&mut t), "although the point could be taken out");
}

#[test]
fn the_report_is_saved_as_what_its_name_ends_in() {
    let mut t = faulty(&["n"], "n");
    let path = std::env::temp_dir().join(format!("glyphcraft-checks-{}.txt", std::process::id()));
    t.app.host =
        Arc::new(Host::builder(APP).files(Arc::new(ScriptedFiles::answering([Picked::Saved { path: path.clone(), file_type: None }]))).build());
    open(&mut t);
    assert!(wait(&mut t, |t| found(t, FAULT).is_some()));
    panel_menu(&mut t);
    press(&mut t, "Save Report");
    assert!(wait(&mut t, |_| path.exists()));
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("check.outlines.openPath"), "{text}");
    let _ = std::fs::remove_file(&path);
}

/// Features opens at the entry with the fault, though another one was chosen there last, and its code shows the place.
#[test]
fn a_missing_letter_in_the_code_leads_to_its_line() {
    let mut t = started();
    for (tag, code) in [("ss01", "sub n by o;"), ("ss02", "sub h by o;\nsub n by nope;")] {
        t.ok("engine.execute", json!({"command": "font.features.addFeature", "params": {"tag": tag, "code": code}}));
    }
    let index = |t: &TestApp, tag: &str| t.app.session.font().unwrap().features.features.iter().position(|e| e.name == tag).unwrap();
    let key = |t: &TestApp, tag: &str| EntryKey { kind: EntryKind::Feature, name: tag.into(), index: index(t, tag) };
    t.app.view.font_info.features.selected = vec![key(&t, "ss01")];
    go(&mut t, json!({"place": "edit", "glyph": "n", "tool": "select"}));
    open(&mut t);
    assert!(wait(&mut t, |t| found(t, "Missing glyphs in features").is_some()));
    press(&mut t, "Missing glyphs in features");
    t.frames(8);
    assert_eq!(t.app.places.as_ref().unwrap().first.place, "features");
    let view = &t.app.view.font_info.features;
    assert_eq!(view.selected, [key(&t, "ss02")]);
    assert!(view.jump.is_none(), "the code showed and took the place");
}

#[test]
fn a_mark_the_features_leave_apart_is_a_row() {
    let mut t = started();
    let run = |t: &mut TestApp, command: &str, params: Value| {
        t.ok("engine.execute", json!({"command": command, "params": params}));
    };
    run(&mut t, "glyph.addGlyphs", json!({"text": "acutecomb"}));
    for layer in crate::places::testing::masters(&t.app.session) {
        run(&mut t, "path.addRectangle", json!({"glyph": "acutecomb", "layer": layer, "x": 60, "y": 540, "width": 80, "height": 80}));
        for (glyph, name) in [("acutecomb", "_top"), ("n", "top")] {
            run(&mut t, "anchor.add", json!({"glyph": glyph, "layer": layer, "name": name, "x": 100, "y": 500}));
        }
    }
    assert!(super::unattached::unattached(&mut t.app.session).is_empty());
    // Written by hand, for another glyph: n is left out.
    let code = "markClass acutecomb <anchor 100 500> @TOP;\npos base o <anchor 200 500> mark @TOP;";
    run(&mut t, "font.features.addFeature", json!({"tag": "mark", "code": code}));
    let found = super::unattached::unattached(&mut t.app.session);
    assert_eq!(found.iter().map(|(base, mark)| (&**base, &**mark)).collect::<Vec<_>>(), [("n", "acutecomb")]);
}

/// A check that finds more than a hundred places names their glyphs all the same.
#[test]
fn a_check_with_many_results_shows_its_glyphs() {
    use NodeKind::{Curve, Line, OffCurve};
    const EXTREMES: &str = "Missing extremes";
    let mut t = started();
    t.app
        .session
        .edit("many bows", |font| {
            let bow = |i: u32| {
                let x = f64::from(i) * 40.0;
                [Node::new(x + 5.0, 80.0, OffCurve), Node::new(x + 35.0, 80.0, OffCurve), Node::new(x + 40.0, 0.0, Curve)]
            };
            let ends = [Node::new(4_800.0, -200.0, Line), Node::new(0.0, -200.0, Line), Node::new(0.0, 0.0, Line)];
            for layer in &mut font.glyph_mut("n")?.layers {
                layer.shapes = vec![Shape::Path(Path::new(true, (0..120).flat_map(bow).chain(ends.clone()).collect()))];
            }
            Ok(())
        })
        .unwrap();
    go(&mut t, json!({"place": "edit", "glyph": "o", "tool": "select"}));
    open(&mut t);
    assert!(wait(&mut t, |t| found(t, EXTREMES).is_some()));
    press(&mut t, EXTREMES);
    t.frames(3);
    let row = rect(&mut t, EXTREMES);
    let under = |at: &Rect| at.top() >= row.bottom() - 1.0 && at.top() < row.bottom() + row.height() && row.x_range().contains(at.center().x);
    let glyph = buttons(&mut t, "n").into_iter().find(|(_, at)| under(at)).unwrap();
    click(&mut t, glyph);
    assert_eq!(&*held(&t), "n");
}
