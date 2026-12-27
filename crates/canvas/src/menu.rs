//! 21.2.1 to 21.2.12 The menus at a right click: on a node, an outline, a component, an accent, a guide, a note, beside the
//! drawing, on another letter and between two letters. Here is what lies under the pointer, and the rows of a letter in the
//! line; the other rows are those of `glyphcraft_widgets::shape_menu`, which *Layers* shows too.

use egui::{Context, PointerButton, Response, Ui};
use glyphcraft_editing::marks::{ImageSizes, ps_marks, scene_image};
use glyphcraft_editing::target::{self, EditTarget, SceneOptions};
use glyphcraft_geom::Point;
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::engine::model::attach::used_glyph;
use glyphcraft_kit::engine::model::glyphdata::GlyphData;
use glyphcraft_kit::engine::model::{Font, LayerSide, Shape};
use glyphcraft_kit::list::{self, Node};
use glyphcraft_kit::menu::context_menu;
use glyphcraft_kit::{Caret, Cx, Front, Place, Stand, Tool, Value, json, plain};
use glyphcraft_tools::hint_drag::HintLayout;
use glyphcraft_tools::hit::{Hit, hit_test_with_corners};
use glyphcraft_tools::selection::path_points;
use glyphcraft_tools::{Item, Scene, Selection};
use glyphcraft_widgets::shape_menu::{self, Act, Line, Right, all_users, draw, line, rows_of, tidy, whole};

use crate::hand::{Held, NEAR, note_at};
use crate::images::MARK;
use crate::naming::Naming;
use crate::{GUIDES, HINTS, IMAGE, NOTES, Page};

/// How near to the place between two letters a click means the pair, in points.
const PAIR: f64 = 6.0;
/// The menu of the picture behind the letter.
const PICTURE: &str = "21.2.8";
/// What was right-clicked, with the letter in the line for the menus of the text.
#[derive(Clone, Debug, Default)]
pub(crate) struct Clicked {
    right: Right,
    place: Option<Place>,
}

/// Finds what lies under a right click and selects it, and shows the menu.
pub(crate) fn show(ui: &mut Ui, response: &Response, page: &Page<'_>, held: &Held) {
    let cx = page.cx;
    let pressed = ui.input(|input| input.pointer.button_pressed(PointerButton::Secondary).then(|| input.pointer.interact_pos()).flatten());
    if let Some(at) = pressed.filter(|at| response.contains_pointer() && page.room.contains(*at)) {
        held.borrow_mut().right = None;
        let (x, y) = page.canvas(at);
        if cx.tool() == Tool::Text {
            text_clicked(page, held, x, y);
        } else {
            letter_clicked(page, held, (x, y), at);
        }
        ui.ctx().request_repaint();
    }
    let right = held.borrow().right.clone();
    let Some(Clicked { right, place }) = right else { return };
    let ctx = ui.ctx().clone();
    context_menu(ui, response, "Canvas", |ui| {
        let text = matches!(right.number, "21.2.11" | "21.2.12");
        let lines = if text { text_rows(cx, &right) } else { shape_menu::rows(cx, &right, ui.input(|input| input.modifiers.alt)) };
        match draw(ui, cx, &right, &lines) {
            Some("add-anchor") => {
                if let Some([x, y]) = right.at {
                    held.borrow_mut().naming = Some(Naming::add(&right.glyph, (&right.layer, right.side), Point::new(x, y)));
                }
            }
            Some(clip @ ("cut" | "copy" | "paste" | "delete")) => letters(&ctx, cx, &right.glyph, place, clip),
            Some(form) => add_form(cx, &right.glyph, place, form),
            None => {}
        }
    });
}

/// With the Text tool: the pair at the cursor, or the letter under the pointer.
fn text_clicked(page: &Page<'_>, held: &Held, x: f64, y: f64) {
    let Some((line, at)) = page.plan.gap_at(x, y) else { return };
    let between = page.plan.caret(line, at).is_some_and(|(gap, _)| (gap - x).abs() * page.camera.scale <= PAIR);
    let place = page.plan.letter_at(x, y);
    let caret = match place.filter(|_| !between) {
        // The letter is the one before the cursor then, so that what is pasted follows it.
        Some(place) => Caret { line: place.line, at: place.letter.saturating_add(1) },
        None => Caret { line, at },
    };
    page.cx.change_tab(move |tab| tab.set_caret(caret));
    let found = match place.filter(|_| !between) {
        Some(place) => other(page, place),
        None => Some(Clicked { right: Right { number: "21.2.12", ..Right::default() }, place: None }),
    };
    held.borrow_mut().right = found;
}

/// The menu of a letter that isn't open.
fn other(page: &Page<'_>, place: Place) -> Option<Clicked> {
    let (row, letter) = page.plan.letter(place)?;
    let right = Right { number: "21.2.11", glyph: letter.glyph.clone(), layer: row.master.clone(), master: row.master.clone(), ..Right::default() };
    Some(Clicked { right, place: Some(place) })
}

fn letter_clicked(page: &Page<'_>, held: &Held, (x, y): (f64, f64), at: egui::Pos2) {
    let cx = page.cx;
    let under = page.plan.letter_at(x, y);
    let open = cx.tab().and_then(|tab| tab.open_place());
    let elsewhere = under.filter(|place| Some(*place) != open);
    let Some((row, letter)) = open.and_then(|open| page.plan.letter(open)) else {
        held.borrow_mut().right = elsewhere.and_then(|place| other(page, place));
        return;
    };
    let origin = page.screen(letter.x, letter.baseline);
    let view = glyphcraft_tools::View::new(row.scale * page.camera.scale, Point::new(f64::from(origin.x), f64::from(origin.y)));
    let at = view.to_font(Point::new(f64::from(at.x), f64::from(at.y)));
    let (glyph, master, (layer, side)) = (letter.glyph.clone(), row.master.clone(), page.drawing(row));
    let elsewhere = elsewhere.and_then(|place| other(page, place));
    let held = std::rc::Rc::clone(held);
    cx.work(move |session, desk, stand| {
        let mut hand = held.borrow_mut();
        if hand.busy {
            return None;
        }
        let Front::Tab(id) = stand.front else { return None };
        let tab = desk.tab_mut(id)?;
        let mut right = Right { glyph, layer, side, master, at: Some([at.x, at.y]), ..Right::default() };
        let mut selection = tab.selection.clone();
        match under_pointer(session, stand, (&mut right, at), &mut selection, &view, hand.focus.clone()) {
            Ok(true) => {}
            Ok(false) => {
                if elsewhere.is_some() {
                    hand.right = elsewhere;
                    return None;
                }
            }
            Err(e) => return Some(e),
        }
        let target = EditTarget {
            glyph: Some(right.glyph.clone()),
            layer: Some(right.layer.clone()),
            master: Some(right.master.clone()),
            side: right.side,
            focus: None,
        };
        tab.selection = hand.take_selection(session, target, view, selection);
        if right.number == PICTURE {
            hand.take_picture(session, &right.glyph, at);
        }
        hand.right = Some(Clicked { right, place: None });
        None
    });
}

/// Fills in what lies at `at` and what the engine offers for it. `false` when nothing lies there.
fn under_pointer(
    session: &mut Session,
    stand: &Stand,
    (right, at): (&mut Right, Point),
    selection: &mut Selection,
    view: &glyphcraft_tools::View,
    focus: Option<Vec<usize>>,
) -> Result<bool, String> {
    let edited = EditTarget {
        glyph: Some(right.glyph.clone()),
        layer: Some(right.layer.clone()),
        master: Some(right.master.clone()),
        side: right.side,
        focus: None,
    };
    // The label of a hint lies beside the drawing and is asked first, as with the Select tool.
    let hint = ps_marks(session, &edited, stand.on.contains(HINTS), HintLayout::default()).hit(view, at, NEAR);
    let data = session.glyph_data().ok();
    let font = session.font().map_err(|e| plain(&e))?;
    let Some(mut scene) = seen(font, data.as_deref(), &edited, stand.on.contains(GUIDES)) else { return Ok(false) };
    scene.focus.clone_from(&focus);
    let hit = hit_test_with_corners(&scene, view, at, NEAR);
    // A note is taken like with the Select tool: what lies on the outline comes first.
    let hit = hit.filter(|_| hint.is_none());
    let note = note_at(&scene.layer, view, at, selection).filter(|_| hint.is_none() && hit.is_none() && stand.on.contains(NOTES));
    if let Some(note) = note {
        if !selection.contains(&Item::Annotation(note)) {
            *selection = Selection::from_items([Item::Annotation(note)]);
        }
        right.number = "21.2.9";
        return Ok(true);
    }
    // `true` when it is locked.
    let picture = if hint.is_none() && hit.is_none() { picture_at(session, &edited, stand, view, at) } else { None };
    if let Some(hint) = &hint {
        if !selection.contains(&Item::Hint(hint.index)) {
            *selection = Selection::from_items([Item::Hint(hint.index)]);
        }
        right.number = "21.2.7";
    } else if let Some(hit) = &hit {
        if !hit.selected_in(selection) {
            *selection = match hit.hit {
                Hit::Segment { shape, .. } => path_points(&scene, shape),
                _ => Selection::from_items(hit.items()),
            };
        }
        right.number = match &hit.hit {
            Hit::Node { .. } | Hit::Handle { .. } | Hit::Implied { .. } | Hit::ExtraNode { .. } => "21.2.1",
            Hit::Segment { .. } => "21.2.2",
            Hit::Component { .. } => "21.2.3",
            Hit::Attachment { .. } => "21.2.4",
            Hit::Anchor { .. } => "21.2.5",
            Hit::Guide { .. } => "21.2.6",
        };
        right.part = match &hit.hit {
            Hit::Component { shape } => match scene.layer.shapes.get(*shape) {
                Some(Shape::Component(component)) => Some(component.glyph.to_string()),
                _ => None,
            },
            Hit::Attachment { hint } => scene.layer.info.hints.get(*hint).and_then(used_glyph).map(|(_, name)| name.to_owned()),
            _ => None,
        };
        if matches!(hit.hit, Hit::Node { .. } | Hit::Handle { .. }) {
            right.at = Some([hit.at.x, hit.at.y]);
        }
    } else {
        right.number = if picture.is_some() { PICTURE } else { "21.2.10" };
        *selection = Selection::new();
    }
    let object = match (&hint, &hit) {
        (Some(hint), _) => Some(json!({ "kind": "hint", "index": hint.index })),
        (None, Some(hit)) => {
            let mut object = json!(hit.hit);
            if let Some(object) = object.as_object_mut() {
                object.insert("at".to_owned(), json!([hit.at.x, hit.at.y]));
            }
            Some(object)
        }
        (None, None) => picture.map(|_| json!({ "kind": "image" })),
    };
    drop(scene);
    if let Some(Hit::Node { shape, node }) =
        hit.as_ref().map(|hit| &hit.hit).filter(|_| right.layer == right.master && right.side == LayerSide::Foreground)
    {
        let kinks = session.query("interpolation.kinks", &json!({ "glyphs": [right.glyph] })).unwrap_or_default();
        let kinks = kinks.get("glyphs").and_then(|glyphs| glyphs.get(0)).and_then(|glyph| glyph.get("kinks")).and_then(Value::as_array).cloned();
        let here = |kink: &Value| kink.get("shape") == Some(&json!(shape)) && kink.get("node") == Some(&json!(node));
        right.kink = kinks.unwrap_or_default().iter().any(here).then_some([*shape, *node]);
    }
    right.ask(session, selection, object, focus.as_deref())?;
    // A locked picture lies behind the letters beside it, too.
    Ok(hit.is_some() || hint.is_some() || picture == Some(false))
}

/// The drawing as it is seen: without the guides whose scope leaves the letter out.
pub(crate) fn seen<'f>(font: &'f Font, data: Option<&GlyphData>, edited: &EditTarget, guides: bool) -> Option<Scene<'f>> {
    target::scene(font, data, edited, SceneOptions { guides, ..SceneOptions::default() })
}

/// Whether the picture behind the letter is locked, when it or the mark for its missing file lies at `at`.
fn picture_at(session: &Session, edited: &EditTarget, stand: &Stand, view: &glyphcraft_tools::View, at: Point) -> Option<bool> {
    let image = scene_image(session, edited, stand.on.contains(IMAGE), &mut ImageSizes::default()).filter(|image| image.shown)?;
    let on_mark = || {
        let (corner, at) = (view.to_screen(image.geom.affine * Point::ZERO), view.to_screen(at));
        let side = f64::from(MARK);
        (0.0..=side).contains(&(at.x - corner.x)) && (0.0..=side).contains(&(corner.y - at.y))
    };
    (image.geom.covers(at) || (image.geom.size.is_none() && on_mark())).then_some(image.geom.locked)
}

/// The rows of a letter in the line, and of the place between two.
fn text_rows(cx: &Cx<'_>, right: &Right) -> Vec<Option<Line>> {
    tidy(rows_of(right.number).iter().filter_map(|node| match node {
        Node::Line => Some(None),
        Node::Row(row) if row.later => None,
        Node::Row(row) => text_row(cx, right, row).map(Some),
    }))
}

fn text_row(cx: &Cx<'_>, right: &Right, row: &'static list::MenuRow) -> Option<Line> {
    let slug = row.id.rsplit('.').next().unwrap_or("");
    let font = cx.font()?;
    let glyph = &right.glyph;
    match slug {
        "cut" => line(row.label, Some(Act::Own("cut"))),
        "copy" => line(row.label, Some(Act::Own("copy"))),
        "delete" => line(row.label, Some(Act::Own("delete"))),
        // The clipboard goes to the cursor, which only the Text tool has.
        "paste" => line(row.label, (cx.tool() == Tool::Text).then_some(Act::Own("paste"))),
        "add-form" => line(row.label, Some(Act::Rows(form_rows(font, glyph, &row.rows)))),
        "open-in-new-tab" => line(row.label, Some(Act::Open(vec![glyph.clone()]))),
        "show-all-glyphs-that-use-this" => {
            let found = all_users(font, glyph);
            line(row.label, (!found.is_empty()).then_some(Act::Open(found)))
        }
        "autohint" => line(row.label, Some(Act::Run("hint.ps.autohintGlyph", json!({ "glyphs": [glyph], "layer": right.layer })))),
        "remove-hints" => line(row.label, Some(Act::Run("hint.ps.clearGlyphHints", json!({ "glyphs": [glyph], "layers": [right.layer] })))),
        "export" | "lock" | "color-label" => whole(font, glyph, row.label, slug),
        "use-another-form-here" => line(row.label, Some(Act::Dialog("23.3.9"))),
        // Make Ligature needs several letters, which can't be selected in a line yet.
        _ => None,
    }
}

/// The ending of a form that starts as a copy of the letter, by its row.
const COPIES: [(&str, &str); 15] = [
    ("start-of-a-word", "init"),
    ("middle-of-a-word", "medi"),
    ("end-of-a-word", "fina"),
    ("tabular", "tf"),
    ("old-style", "osf"),
    ("tabular-old-style", "tosf"),
    ("lining", "lf"),
    ("capital-form", "case"),
    ("vertical-form", "vert"),
    ("left", "left"),
    ("right", "right"),
    ("top", "top"),
    ("bottom", "bottom"),
    ("middle", "middle"),
    ("around", "around"),
];

/// The small figures: their ending, which is also their feature.
const SMALL: [(&str, &str); 4] =
    [("above-the-fraction-bar", "numr"), ("below-the-fraction-bar", "dnom"), ("superscript", "sups"), ("subscript", "subs")];

fn form_rows(font: &Font, glyph: &str, rows: &'static [Node]) -> Vec<Option<Line>> {
    let rows = rows.iter().filter_map(|node| {
        let Node::Row(row) = node else { return Some(None) };
        if !row.rows.is_empty() {
            return line(row.label, Some(Act::Rows(form_rows(font, glyph, &row.rows)))).map(Some);
        }
        let slug = row.id.rsplit('.').next().unwrap_or("");
        let ending = COPIES.iter().chain(&SMALL).find(|(own, _)| *own == slug).map(|(_, ending)| *ending);
        let act = match slug {
            "other" => Some(Act::Dialog("23.2.1")),
            "small-capital" => Some(Act::Own(slug_of(slug)?)),
            "alternate" => Some(Act::Own(slug_of(slug)?)),
            // A form the font has is not made again.
            _ => ending.filter(|ending| font.glyph(&format!("{glyph}.{ending}")).is_none()).and_then(|_| Some(Act::Own(slug_of(slug)?))),
        };
        line(row.label, act).map(Some)
    });
    tidy(rows)
}

fn slug_of(slug: &str) -> Option<&'static str> {
    let own = ["small-capital", "alternate"];
    COPIES.iter().chain(&SMALL).map(|(own, _)| *own).chain(own).find(|own| *own == slug)
}

/// Makes the form. It stands in the line after its letter, and is open when a drawing tool is on.
fn add_form(cx: &Cx<'_>, glyph: &str, place: Option<Place>, form: &'static str) {
    let name = glyph.to_owned();
    cx.work(move |session, desk, stand| {
        let names = |session: &Session| -> Vec<String> {
            session.font().map(|font| font.glyphs.iter().map(|glyph| glyph.name.to_string()).collect()).unwrap_or_default()
        };
        let before: std::collections::HashSet<String> = names(session).into_iter().collect();
        let (command, params) = if let Some((_, ending)) = SMALL.iter().find(|(own, _)| *own == form) {
            ("glyph.addSubSuperscripts", json!({ "glyphs": [name], "suffix": ending, "feature": ending }))
        } else if let Some((_, ending)) = COPIES.iter().find(|(own, _)| *own == form) {
            ("glyph.duplicateGlyph", json!({ "glyphs": [name], "suffix": ending }))
        } else if form == "alternate" {
            ("glyph.makeAlternate", json!({ "glyphs": [name] }))
        } else {
            ("glyph.addSmallCaps", json!({ "glyphs": [name] }))
        };
        if let Err(e) = session.execute(command, &params) {
            return Some(plain(&e));
        }
        let Some(new) = names(session).into_iter().find(|name| !before.contains(name)) else {
            return Some("The font already has this form".to_owned());
        };
        if let (Some(place), Front::Tab(id)) = (place, stand.front)
            && let Some(tab) = desk.tab_mut(id)
        {
            let at = place.letter.saturating_add(1);
            if tab.lines().get(place.line).is_some_and(|line| at <= line.letters.len()) {
                tab.insert_added(Place { line: place.line, letter: at }, new.clone());
                if stand.tool == Tool::Text {
                    tab.set_caret(Caret { line: place.line, at: at.saturating_add(1) });
                } else {
                    tab.open_at(Place { line: place.line, letter: at });
                }
            }
        }
        Some(format!("Added {new}"))
    });
}

/// Cut, Copy, Paste and Delete for the letter in the line.
fn letters(ctx: &Context, cx: &Cx<'_>, glyph: &str, place: Option<Place>, clip: &str) {
    if matches!(clip, "cut" | "copy") {
        let character = cx.font().and_then(|font| font.glyph(glyph)).and_then(|glyph| glyph.unicodes.first().copied()).and_then(char::from_u32);
        match character {
            Some(character) => ctx.copy_text(character.to_string()),
            None => {
                cx.say(format!("{glyph} has no character, so there is no text to copy"));
                return;
            }
        }
    }
    match clip {
        "paste" => glyphcraft_kit::controls::ask_paste(ctx),
        "cut" | "delete" => {
            let Some(place) = place else { return };
            cx.change_tab(move |tab| {
                let open = tab.open_place();
                let Some(line) = tab.line_mut(place.line).filter(|line| place.letter < line.letters.len()) else { return };
                line.remove(place.letter);
                // The open letter stays open when one before it goes.
                if let Some(open) = open.filter(|open| open.line == place.line && open.letter > place.letter) {
                    let kept = tab.selection.clone();
                    tab.open_at(Place { line: open.line, letter: open.letter.saturating_sub(1) });
                    tab.selection = kept;
                }
                tab.set_caret(Caret { line: place.line, at: place.letter });
            });
        }
        _ => {}
    }
}
