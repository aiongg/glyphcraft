//! What becomes of all that a window has of a font when the font changes: a table over the kinds of change, each made at once, taken
//! back, made again, shown first and then kept or withdrawn, and made while another font is in front.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use std::collections::BTreeMap;
use std::sync::Arc;

use glyphcraft_model::{Axis, Font, Master, PerAxis};
use glyphcraft_textlayout::Text as Typed;
use glyphcraft_tools::{Item as Part, Selection};

use crate::edit::{EditAct, Waits};
use crate::stand::Stand;
use crate::tabs::TabAct;
use crate::testing::{DOC, Window, at, each_layer, font, letters, paths, with_glyphs};
use crate::texts::{Own, Spot, Text, spell};
use crate::{Action, Facts, Layout, Shown, reduce};

/// A thing of the window and what is to be read of it.
type Reading = BTreeMap<&'static str, String>;
/// The font after a change, and the glyphs that change renamed.
type Step = (Arc<Font>, &'static [(&'static str, &'static str)]);

const GLYPHS: [(&str, &[(&str, &str)]); 4] = [("A", &[]), ("B", &[("b2", "m1")]), ("C", &[("c2", "m0")]), ("D", &[])];

fn typed(names: &str, cursor: usize) -> Typed {
    let mut text = Typed::new();
    text.replace(0..0, letters(names)).unwrap();
    text.set_cursor(cursor);
    text
}

/// A window that has a thing of every kind, each told apart from the others by what it names.
fn window(font: &Arc<Font>) -> Window {
    let mut window = Window::new(font);
    window.layout = Layout { first: Shown::Edit, second: Some(Shown::Screen), linked: false };
    let bold = Stand::at_master(font, "m1").unwrap();
    let rows = [bold.clone(), at(&[100.0, 50.0])].map(|at| Own::new(Some(at), None));
    window.texts(vec![Text::new(letters("AB"), at(&[400.0, 30.0]), 80.0), Text::new(letters("C\nB"), Stand::home(font), 80.0).with_own(rows)]);
    let spot = Spot { text: window.text(0), item: 1, nth: 0 };
    window.edit(EditAct::Hold { spot, letter: Some("B".into()) });
    window.edit(EditAct::Wait(Waits::Letter("B".into())));
    window.act(&Action::Go { doc: DOC, second: true, to: bold, visit: None });
    window.act(&Action::Glyph { doc: DOC, second: true, glyph: "B".into(), one: true, passes: true });
    window.tab(TabAct::New { text: typed("ABC", 1), shows: true });
    let first = window.state.doc(DOC).unwrap().tabs().live().id();
    window.tab(TabAct::Master("m1".into()));
    window.tab(TabAct::ItemLayers(vec![(1, Some("b2".into()))]));
    window.tab(TabAct::Layers(vec![("C".into(), Some("c2".into()))]));
    window.tab(TabAct::Rows(vec!["b2".into()]));
    let selection = Selection::from_items([Part::Point(0, 0), Part::Point(0, 1)]);
    window.tab(TabAct::Select { tab: None, selection, focus: None, image: false, ahead: false });
    window.tab(TabAct::New { text: typed("B", 0), shows: true });
    window.tab(TabAct::Show(Some(first)));
    window.tab(TabAct::Cells { selected: vec!["A".into(), "B".into()], anchor: Some("B".into()) });
    window
}

fn stand(at: &Stand) -> String {
    let values: Vec<String> = at.values().iter().map(f64::to_string).collect();
    [values.join(","), at.master().unwrap_or_default().into()].join(" ").trim().to_string()
}

fn read(window: &Window) -> Reading {
    let doc = window.state.doc(DOC).unwrap();
    let (edit, screen, tabs) = (doc.desk(false).edit().unwrap(), doc.desk(true), doc.tabs());
    let none = || "-".to_string();
    let texts: Vec<&Text> = edit.texts().texts().collect();
    let tab = |tab: &crate::tabs::Tab| {
        let item = |i| {
            let name = tab.text.item_glyph(i).unwrap_or("?");
            tab.text.layer(i).map_or(name.to_string(), |layer| format!("{name}={layer}"))
        };
        format!("{}: {}", tab.glyph.as_deref().unwrap_or("-"), (0..tab.text.len()).map(item).collect::<Vec<_>>().join(" "))
    };
    let live = tabs.live();
    let target = live.selected.target().map_or_else(none, |target| format!("{} {}", target.glyph, target.layer));
    BTreeMap::from([
        ("letters", texts.iter().map(|text| spell(text.items.items()).replace(['/', ' '], "")).collect::<Vec<_>>().join("|")),
        ("lines", texts.iter().flat_map(|text| text.places()).map(stand).collect::<Vec<_>>().join(" | ")),
        ("held", format!("{:?} {}", edit.held().map(|spot| spot.item), edit.letter().map_or("-", |name| name))),
        ("waits", edit.waits().map_or_else(none, |waits| if let Waits::Letter(name) = waits { name.to_string() } else { none() })),
        ("screen", format!("{}{}", screen.glyph(), if screen.picked() { " picked" } else { "" })),
        ("stands", stand(screen.at())),
        ("tabs", tabs.tabs().iter().map(tab).collect::<Vec<_>>().join("; ")),
        ("picks", live.layers.iter().map(|(name, layer)| format!("{name}={layer}")).collect::<Vec<_>>().join(" ")),
        ("rows", live.rows.join(" ")),
        ("master", live.master.clone().unwrap_or_default()),
        ("selected", format!("{target}: {}", live.selected.selection.points.len())),
        ("cells", format!("{} from {}", tabs.selected().join(" "), tabs.anchor().unwrap_or("-"))),
    ])
}

/// What reads otherwise than in `before`.
fn other(before: &Reading, window: &Window) -> Vec<(&'static str, String)> {
    read(window).into_iter().filter(|(what, now)| before[what] != *now).collect()
}

fn base() -> Arc<Font> {
    let font = font(&["wght", "opsz"], &[&[100.0, 18.0], &[900.0, 18.0], &[100.0, 72.0]]);
    Arc::new(drawn(with_glyphs(&font, &GLYPHS)))
}

/// `font` with the same paths in every layer that has none.
fn drawn(font: Font) -> Font {
    let paths = paths();
    each_layer(&font, |layer| {
        if layer.shapes.is_empty() {
            layer.shapes = paths.to_vec();
        }
    })
}

fn masters(base: &Font, change: impl FnOnce(&mut Vec<Master>)) -> Font {
    let mut font = base.clone();
    change(Arc::make_mut(&mut font.masters));
    font
}

/// The base with the axes at these places of its list, a new one for a place it has none at.
fn axes(base: &Font, tags: &[&str], place: [Option<usize>; 3]) -> Font {
    let new = |tag: &str| Axis { name: tag.into(), tag: tag.into(), ..Axis::default() };
    let list: Vec<Axis> = tags.iter().zip(place).map(|(tag, from)| from.map_or_else(|| new(tag), |i| base.axes[i].clone())).collect();
    let mut font = base.clone();
    *font.axes.edit() = list;
    let added: Vec<_> = font.axes.iter().map(|axis| axis.id).filter(|id| base.axes.place(*id).is_none()).collect();
    for master in Arc::make_mut(&mut font.masters) {
        added.iter().for_each(|id| master.location.set(*id, 100.0));
    }
    font
}

struct Row {
    what: &'static str,
    steps: Vec<Step>,
    /// What reads otherwise after the change, and what still does once it is taken back.
    after: &'static [(&'static str, &'static str)],
    undone: &'static [(&'static str, &'static str)],
}

fn row(
    what: &'static str,
    steps: Vec<(Font, &'static [(&'static str, &'static str)])>,
    after: &'static [(&'static str, &'static str)],
    undone: &'static [(&'static str, &'static str)],
) -> Row {
    Row { what, steps: steps.into_iter().map(|(font, renames)| (Arc::new(drawn(font)), renames)).collect(), after, undone }
}

fn table(base: &Font) -> Vec<Row> {
    let [a, b, c, d] = GLYPHS;
    let glyphs = |glyphs: &[(&str, &[(&str, &str)])]| with_glyphs(base, glyphs);
    let e = ("E", b.1);
    // What names a letter that is gone goes over to the one that shows instead, and Undo does not lead it back.
    const GONE: &[(&str, &str)] =
        &[("cells", "A from -"), ("held", "Some(1) -"), ("rows", ""), ("screen", "A"), ("selected", "C c2: 0"), ("tabs", "C: A C"), ("waits", "-")];
    let without_bold = || {
        let mut font = masters(base, |masters| drop(masters.remove(1)));
        font = with_glyphs(&font, &[a, ("B", &[]), c, d]);
        font
    };
    let anew = || {
        let mut font = masters(base, |_| {});
        font.axes = font.axes.iter().cloned().collect();
        font
    };
    vec![
        row("a letter is removed", vec![(glyphs(&[a, c, d]), &[])], GONE, GONE),
        row(
            "a letter has another name",
            vec![(glyphs(&[a, e, c, d]), &[("B", "E")])],
            &[
                ("cells", "A E from E"),
                ("held", "Some(1) E"),
                ("letters", "AE|C\nE"),
                ("screen", "E picked"),
                ("selected", "E b2: 2"),
                ("tabs", "E: A E=b2 C; E: E"),
                ("waits", "E"),
            ],
            &[],
        ),
        row(
            "two letters swap their names",
            vec![(glyphs(&[("B", a.1), ("A", b.1), c, d]), &[("A", "B"), ("B", "A")])],
            &[
                ("cells", "B A from A"),
                ("held", "Some(1) A"),
                ("letters", "BA|C\nA"),
                ("screen", "A picked"),
                ("selected", "A b2: 2"),
                ("tabs", "A: B A=b2 C; A: A"),
                ("waits", "A"),
            ],
            &[],
        ),
        row(
            "a letter is removed, and another one gets its name and has a layer called as its",
            vec![(glyphs(&[a, ("B", b.1), c]), &[("D", "B")])],
            GONE,
            // The text of Edit named the gone letter, and so the other one while that had its name.
            &[
                ("cells", "A from -"),
                ("held", "Some(1) -"),
                ("letters", "AD|C\nD"),
                ("rows", ""),
                ("screen", "A"),
                ("selected", "C c2: 0"),
                ("tabs", "C: A C"),
                ("waits", "-"),
            ],
        ),
        row(
            "each letter gets the name of the next, and the last is removed",
            vec![(glyphs(&[("B", a.1), ("C", b.1), d]), &[("A", "B"), ("B", "C")])],
            &[
                ("cells", "B C from C"),
                ("held", "Some(1) C"),
                ("letters", "BC|C\nC"),
                ("picks", ""),
                ("screen", "C picked"),
                ("selected", "C b2: 2"),
                ("tabs", "C: B C=b2; C: C"),
                ("waits", "C"),
            ],
            &[("letters", "AB|B\nB"), ("picks", ""), ("tabs", "B: A B=b2; B: B")],
        ),
        row(
            "a letter has another name, and then is removed",
            vec![(glyphs(&[a, e, c, d]), &[("B", "E")]), (glyphs(&[a, c, d]), &[])],
            &[
                ("cells", "A from -"),
                ("held", "Some(1) -"),
                ("letters", "AE|C\nE"),
                ("rows", ""),
                ("screen", "A"),
                ("selected", "C c2: 0"),
                ("tabs", "C: A C"),
                ("waits", "-"),
            ],
            GONE,
        ),
        row("the letters stand in another order", vec![(glyphs(&[d, c, b, a]), &[])], &[], &[]),
        row(
            "a layer that a letter of a text shows is removed",
            vec![(glyphs(&[a, ("B", &[]), c, d]), &[])],
            &[("rows", ""), ("selected", "B m1: 0"), ("tabs", "B: A B=m1 C; B: B")],
            &[("rows", ""), ("selected", "B m1: 0"), ("tabs", "B: A B=m1 C; B: B")],
        ),
        row(
            "a layer that is picked for a letter is removed",
            vec![(glyphs(&[a, b, ("C", &[]), d]), &[])],
            &[("picks", "C=m0")],
            &[("picks", "C=m0")],
        ),
        row(
            "a letter that a layer is picked for is removed",
            vec![(glyphs(&[a, b, d]), &[])],
            &[("tabs", "B: A B=b2; B: B")],
            &[("tabs", "B: A B=b2; B: B")],
        ),
        row(
            "a letter gets the name of one that is gone, and a layer called as its was",
            vec![(glyphs(&[a, b, ("D", c.1)]), &[]), (glyphs(&[a, b, c]), &[("D", "C")])],
            &[("picks", ""), ("tabs", "B: A B=b2; B: B")],
            // The text of Edit named the gone letter, and so the other one while that had its name.
            &[("letters", "AB|D\nB"), ("picks", ""), ("tabs", "B: A B=b2; B: B")],
        ),
        row(
            "a master is removed, and its layers with it",
            vec![(without_bold(), &[])],
            &[("lines", "100,30 | 100,18 | 100,50"), ("rows", ""), ("selected", "B m0: 0"), ("stands", "100,18"), ("tabs", "B: A B C; B: B")],
            &[("rows", ""), ("selected", "B m1: 0"), ("tabs", "B: A B C; B: B")],
        ),
        row(
            "a master goes elsewhere",
            vec![(masters(base, |masters| masters[1].location = PerAxis::as_read(vec![800.0, 18.0])), &[])],
            &[("lines", "400,30 | 800,18 m1 | 100,50"), ("stands", "800,18 m1")],
            &[],
        ),
        row(
            "a master goes past a line and on, in two steps",
            vec![
                (masters(base, |masters| masters[1].location = PerAxis::as_read(vec![300.0, 18.0])), &[]),
                (masters(base, |masters| masters[1].location = PerAxis::as_read(vec![700.0, 18.0])), &[]),
            ],
            &[("lines", "300,30 | 700,18 m1 | 100,50"), ("stands", "700,18 m1")],
            &[],
        ),
        row("the masters stand in another order", vec![(masters(base, |masters| masters.reverse()), &[])], &[], &[]),
        row(
            "the axes stand in another order",
            vec![(axes(base, &["opsz", "wght"], [Some(1), Some(0), None]), &[])],
            &[("lines", "30,400 | 18,900 m1 | 50,100"), ("stands", "18,900 m1")],
            &[],
        ),
        row(
            "an axis is removed",
            vec![(axes(base, &["wght"], [Some(0), None, None]), &[])],
            &[("lines", "400 | 900 m1 | 100"), ("stands", "900 m1")],
            &[],
        ),
        row(
            "an axis is new",
            vec![(axes(base, &["wdth", "wght", "opsz"], [None, Some(0), Some(1)]), &[])],
            &[("lines", "100,400,30 | 100,900,18 m1 | 100,100,50"), ("stands", "100,900,18 m1")],
            &[],
        ),
        row("the same font is read from its file again", vec![(anew(), &[])], &[], &[]),
    ]
}

fn expected(list: &[(&'static str, &str)]) -> Vec<(&'static str, String)> {
    list.iter().map(|(what, now)| (*what, (*now).to_string())).collect()
}

fn back(renames: &[(&'static str, &'static str)]) -> Vec<(&'static str, &'static str)> {
    renames.iter().map(|(from, to)| (*to, *from)).collect()
}

#[test]
fn what_the_window_has_of_a_font_goes_along_with_each_change() {
    let base = base();
    for Row { what, steps, after, undone } in table(&base) {
        let mut window = window(&base);
        let (start, begun) = (read(&window), window.state.clone());
        let visit = window.desk(true).visit();
        let fonts: Vec<&Arc<Font>> = std::iter::once(&base).chain(steps.iter().map(|(font, _)| font)).collect();
        for round in ["done", "done again"] {
            for (i, (font, renames)) in steps.iter().enumerate() {
                window.tell(fonts[i], font, renames, false);
            }
            assert_eq!(other(&start, &window), expected(after), "{what}: {round}");
            for (i, (font, renames)) in steps.iter().enumerate().rev() {
                window.tell(font, fonts[i], &back(renames), false);
            }
            assert_eq!(other(&start, &window), expected(undone), "{what}: {round} and undone");
        }
        assert_eq!(window.desk(true).visit(), visit, "{what}: nobody went anywhere");

        // While it is shown only the places come along, whatever was shown before it, and the numbers of what is selected.
        for kept in [true, false] {
            window.state = begun.clone();
            // A change that is withdrawn leaves the font as it was, so no other can follow it.
            for (i, (font, renames)) in steps.iter().enumerate().take(if kept { steps.len() } else { 1 }) {
                let odd = Arc::new(with_glyphs(&masters(&base, |masters| masters[1].location = PerAxis::as_read(vec![120.0, 18.0])), &[GLYPHS[3]]));
                let names = |window: &Window| {
                    Reading::from_iter(read(window).into_iter().filter(|(what, _)| !["lines", "stands", "selected"].contains(what)))
                };
                let before = names(&window);
                window.tell(fonts[i], &odd, &[], true);
                window.tell(fonts[i], font, renames, true);
                assert_eq!(names(&window), before, "{what}: shown");
                if kept {
                    window.tell(fonts[i], font, renames, false);
                } else {
                    window.tell(fonts[i], fonts[i], &[], false);
                }
            }
            assert_eq!(other(&start, &window), expected(if kept { after } else { &[] }), "{what}: shown, then kept: {kept}");
        }
    }
}

/// A font that is not in front, and one that shows beside it: the change is told for the one alone, and nothing of the font in front
/// is needed for it. One that is closed takes all along.
#[test]
fn a_change_counts_for_its_font_alone() {
    const FRONT: u64 = DOC + 1;
    let base = base();
    for Row { what, steps, after, .. } in table(&base) {
        let mut window = window(&base);
        let start = read(&window);
        window.act(&Action::Opened { doc: FRONT, first: "A".into() });
        let front = window.state.doc(FRONT).unwrap().clone();
        let mut before = Arc::clone(&base);
        for (font, renames) in &steps {
            let renames = renames.iter().map(|(from, to)| ((*from).to_string(), (*to).to_string())).collect();
            let change = crate::Change { before, after: Arc::clone(font), renames, open: false, first: "A".into() };
            let facts = Facts { layout: window.layout, font: None, data: None, font_step: 0 };
            let action = Action::Changed { doc: DOC, change };
            window.state = reduce(&window.state, &action, &facts).unwrap_or_else(|| window.state.clone());
            assert_eq!(window.state.doc(FRONT), Some(&front), "{what}");
            let closed = reduce(&window.state, &Action::Closed { doc: DOC }, &facts).unwrap();
            assert_eq!((closed.doc(DOC), closed.doc(FRONT)), (None, Some(&front)));
            assert!(reduce(&closed, &action, &facts).is_none(), "{what}: the font is closed");
            before = Arc::clone(font);
        }
        assert_eq!(other(&start, &window), expected(after), "{what}: not in front");
    }
}

/// A line that is being dragged when its font changes under it stays where it shows, with its letters by the names they have now. It
/// shows where the font of the last preview has room, not that from the beginning.
#[test]
fn a_change_of_the_font_ends_a_drag() {
    let base = base();
    let renamed = Arc::new(with_glyphs(&base, &[GLYPHS[0], ("E", GLYPHS[1].1), GLYPHS[2], GLYPHS[3]]));
    let heavier = |to: f64| Arc::new(masters(&base, |masters| masters[1].location = PerAxis::as_read(vec![to, 18.0])));
    let (shown, after) = (heavier(1200.0), heavier(1300.0));
    for (shown, after, renames, to, letters) in [
        (None, &renamed, &[("B", "E")][..], 600.0, "/A /E "),
        (None, &after, &[][..], 600.0, "/A /B "),
        (Some(&shown), &after, &[][..], 1100.0, "/A /B "),
    ] {
        let mut window = window(&base);
        if let Some(shown) = shown {
            window.tell(&base, shown, &[], true);
        }
        let text = window.text(0);
        window.edit(EditAct::Drag { text, row: window.row(text, 0), to: at(&[to, 30.0]), visit: None });
        window.tell(&base, after, renames, shown.is_some());
        assert_eq!((window.places(text), window.stack().dragged()), (vec![vec![to, 30.0]], None));
        assert_eq!(spell(window.stack().get(text).unwrap().items.items()), letters);
    }
}
