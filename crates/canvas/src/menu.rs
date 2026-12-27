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
use crate::{GUIDES, HINTS, IMAGE, NOTES, Page, typing};

/// How near to the place between two letters a click means the pair, in points.
const PAIR: f64 = 6.0;
/// The menu of the picture behind the letter.
const PICTURE: &str = "21.2.8";
/// What was right-clicked, with the letter in the line for the menus of the text.
#[derive(Clone, Debug, Default)]
pub(crate) struct Clicked {
    right: Right,
    place: Option<Place>,
    /// The letters selected in the text, as they show, when one of several was clicked.
    several: Vec<String>,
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
    let Some(Clicked { right, place, several }) = right else { return };
    let ctx = ui.ctx().clone();
    context_menu(ui, response, "Canvas", |ui| {
        let text = matches!(right.number, "21.2.11" | "21.2.12");
        let lines = if text { text_rows(cx, &right, &several) } else { shape_menu::rows(cx, &right, ui.input(|input| input.modifiers.alt)) };
        match draw(ui, cx, &right, &lines) {
            Some("add-anchor") => {
                if let Some([x, y]) = right.at {
                    held.borrow_mut().naming = Some(Naming::add(&right.glyph, (&right.layer, right.side), Point::new(x, y)));
                }
            }
            Some("make-ligature") => make_ligature(cx, several.clone()),
            Some(clip @ ("cut" | "copy" | "paste" | "delete")) if !several.is_empty() => typing::edit(&ctx, cx, &format!("edit.{clip}")),
            Some(clip @ ("cut" | "copy" | "paste" | "delete")) => letters(&ctx, cx, &right.glyph, place, clip),
            Some(form) if !several.is_empty() => {
                let last = cx.tab().and_then(|tab| tab.selected_letters().concat().last().copied());
                add_form(cx, several.clone(), last, form);
            }
            Some(form) => add_form(cx, vec![right.glyph.clone()], place, form),
            None => {}
        }
    });
}

/// With the Text tool: the pair at the cursor, or the letter under the pointer.
fn text_clicked(page: &Page<'_>, held: &Held, x: f64, y: f64) {
    let selected: Vec<Place> = page.cx.tab().map(|tab| tab.selected_letters().concat()).unwrap_or_default();
    if let Some(place) = page.plan.letter_at(x, y).filter(|place| selected.len() > 1 && selected.contains(place)) {
        // A ligature shows as one letter.
        let shown = selected.iter().filter_map(|place| page.plan.letter(*place)).filter(|(_, letter)| letter.part_of.is_none());
        let several = shown.map(|(_, letter)| letter.glyph.clone()).collect();
        held.borrow_mut().right = other(page, place).map(|clicked| Clicked { several, ..clicked });
        return;
    }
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
        None => Some(Clicked { right: Right { number: "21.2.12", ..Right::default() }, place: None, several: Vec::new() }),
    };
    held.borrow_mut().right = found;
}

/// The menu of a letter that isn't open.
fn other(page: &Page<'_>, place: Place) -> Option<Clicked> {
    let (_, letter) = page.plan.letter(place)?;
    let right =
        Right { number: "21.2.11", glyph: letter.glyph.clone(), layer: letter.master.clone(), master: letter.master.clone(), ..Right::default() };
    Some(Clicked { right, place: Some(place), several: Vec::new() })
}

fn letter_clicked(page: &Page<'_>, held: &Held, (x, y): (f64, f64), at: egui::Pos2) {
    let cx = page.cx;
    let under = page.plan.letter_at(x, y);
    let open = cx.tab().and_then(|tab| tab.open_place());
    let elsewhere = under.filter(|place| Some(*place) != open);
    let Some(worked) = page.worked() else {
        held.borrow_mut().right = elsewhere.and_then(|place| other(page, place));
        return;
    };
    let (origin, row) = (page.origin(&worked), worked.row);
    let view = glyphcraft_tools::View::new(row.scale * page.camera.scale, Point::new(f64::from(origin.x), f64::from(origin.y)));
    let at = view.to_font(Point::new(f64::from(at.x), f64::from(at.y)));
    let (glyph, master, (layer, side)) = (worked.glyph, worked.letter.master.clone(), page.drawing(worked.letter));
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
        hand.right = Some(Clicked { right, place: None, several: Vec::new() });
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
    scene.hide_shapes(&session.hidden_shapes);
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
    // The rows of the menu of a path are about whole paths, also when only a line of one is selected.
    let mut whole = selection.clone();
    if right.number == "21.2.2" {
        let shapes: std::collections::BTreeSet<usize> = selection.points.iter().map(|(shape, _)| *shape).collect();
        whole.points.extend(shapes.into_iter().flat_map(|shape| path_points(&scene, shape).points));
    }
    drop(scene);
    if let Some(Hit::Node { shape, node }) =
        hit.as_ref().map(|hit| &hit.hit).filter(|_| right.layer == right.master && right.side == LayerSide::Foreground)
    {
        let kinks = session.query("interpolation.kinks", &json!({ "glyphs": [right.glyph] })).unwrap_or_default();
        let kinks = kinks.get("glyphs").and_then(|glyphs| glyphs.get(0)).and_then(|glyph| glyph.get("kinks")).and_then(Value::as_array).cloned();
        let here = |kink: &Value| kink.get("shape") == Some(&json!(shape)) && kink.get("node") == Some(&json!(node));
        right.kink = kinks.unwrap_or_default().iter().any(here).then_some([*shape, *node]);
    }
    right.ask(session, &whole, object, focus.as_deref())?;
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
fn text_rows(cx: &Cx<'_>, right: &Right, several: &[String]) -> Vec<Option<Line>> {
    tidy(rows_of(right.number).iter().filter_map(|node| match node {
        Node::Line => Some(None),
        Node::Row(row) if row.later => None,
        Node::Row(row) if !several.is_empty() => several_row(cx, right, several, row).map(Some),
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
        "add-form" => line(row.label, Some(Act::Rows(form_rows(font, std::slice::from_ref(glyph), &row.rows)))),
        "open-in-new-tab" => line(row.label, Some(Act::Open(vec![glyph.clone()]))),
        "show-all-glyphs-that-use-this" => {
            let found = all_users(font, glyph);
            line(row.label, (!found.is_empty()).then_some(Act::Open(found)))
        }
        "autohint" => line(row.label, Some(Act::Run("hint.ps.autohintGlyph", json!({ "glyphs": [glyph], "layer": right.layer })))),
        "remove-hints" => line(row.label, Some(Act::Run("hint.ps.clearGlyphHints", json!({ "glyphs": [glyph], "layers": [right.layer] })))),
        "export" | "lock" | "color-label" => whole(font, std::slice::from_ref(glyph), row.label, slug),
        "use-another-form-here" => line(row.label, Some(Act::Dialog("23.3.9"))),
        // Make Ligature needs several letters.
        _ => None,
    }
}

/// A row about several selected letters.
fn several_row(cx: &Cx<'_>, right: &Right, several: &[String], row: &'static list::MenuRow) -> Option<Line> {
    /// The most letters one ligature joins.
    const JOINED: usize = 16;
    let own = |id| line(row.label, Some(Act::Own(id)));
    match row.id.rsplit('.').next().unwrap_or("") {
        "cut" => own("cut"),
        "copy" => own("copy"),
        "paste" => own("paste"),
        "delete" => own("delete"),
        "make-ligature" => {
            let one_line = cx.tab()?.selected_letters().len() == 1;
            line(row.label, (one_line && (2..=JOINED).contains(&several.len())).then_some(Act::Own("make-ligature")))
        }
        "add-form" => line(row.label, Some(Act::Rows(form_rows(cx.font()?, several, &row.rows)))),
        slug @ ("export" | "lock" | "color-label") => whole(cx.font()?, several, row.label, slug),
        "open-in-new-tab" => line(row.label, Some(Act::Open(several.to_vec()))),
        "autohint" => line(row.label, Some(Act::Run("hint.ps.autohintGlyph", json!({ "glyphs": several, "layer": right.layer })))),
        "remove-hints" => line(row.label, Some(Act::Run("hint.ps.clearGlyphHints", json!({ "glyphs": several, "layers": [right.layer] })))),
        _ => None,
    }
}

/// Makes one glyph of the letters. Its feature is switched on in the tab: who makes a ligature expects to see it.
fn make_ligature(cx: &Cx<'_>, letters: Vec<String>) {
    cx.work(move |session, desk, stand| {
        let made = match session.execute("glyph.makeLigature", &json!({ "letters": letters })) {
            Ok(made) => made,
            Err(e) => return Some(plain(&e)),
        };
        let (glyph, feature) = (made.get("glyph").and_then(Value::as_str)?, made.get("feature").and_then(Value::as_str)?);
        if let Front::Tab(id) = stand.front
            && let Some(tab) = desk.tab_mut(id)
        {
            if !tab.features.on.iter().any(|on| on == feature) {
                tab.features.on.push(feature.to_owned());
            }
            let caret = tab.caret();
            tab.set_caret(caret);
        }
        let new = made.get("made").and_then(Value::as_bool) == Some(true);
        Some(if new { format!("Made {glyph}") } else { format!("The font has {glyph} already") })
    });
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

fn form_rows(font: &Font, glyphs: &[String], rows: &'static [Node]) -> Vec<Option<Line>> {
    let rows = rows.iter().filter_map(|node| {
        let Node::Row(row) = node else { return Some(None) };
        if !row.rows.is_empty() {
            return line(row.label, Some(Act::Rows(form_rows(font, glyphs, &row.rows)))).map(Some);
        }
        let slug = row.id.rsplit('.').next().unwrap_or("");
        let ending = COPIES.iter().chain(&SMALL).find(|(own, _)| *own == slug).map(|(_, ending)| *ending);
        let act = match slug {
            "other" => Some(Act::Dialog("23.2.1")),
            "small-capital" => Some(Act::Own(slug_of(slug)?)),
            "alternate" => Some(Act::Own(slug_of(slug)?)),
            // A form the font has is not made again.
            _ => ending.filter(|ending| !lacking(font, glyphs, ending).is_empty()).and_then(|_| Some(Act::Own(slug_of(slug)?))),
        };
        line(row.label, act).map(Some)
    });
    tidy(rows)
}

fn slug_of(slug: &str) -> Option<&'static str> {
    let own = ["small-capital", "alternate"];
    COPIES.iter().chain(&SMALL).map(|(own, _)| *own).chain(own).find(|own| *own == slug)
}

/// The letters whose form with this ending the font doesn't have yet.
fn lacking(font: &Font, glyphs: &[String], ending: &str) -> Vec<String> {
    // A space among several letters needs no form.
    let several = glyphs.len() > 1;
    glyphs.iter().filter(|glyph| !(several && *glyph == "space") && font.glyph(&format!("{glyph}.{ending}")).is_none()).cloned().collect()
}

/// Makes the form of one or more letters. The new ones stand in the line after `place`; a single one is open when a drawing
/// tool is on, several are selected.
fn add_form(cx: &Cx<'_>, glyphs: Vec<String>, place: Option<Place>, form: &'static str) {
    cx.work(move |session, desk, stand| {
        let mut own: Vec<String> = Vec::new();
        for glyph in glyphs {
            if !own.contains(&glyph) {
                own.push(glyph);
            }
        }
        let without = |session: &Session, ending: &str| session.font().map(|font| lacking(font, &own, ending)).unwrap_or_default();
        let names = |session: &Session| -> Vec<String> {
            session.font().map(|font| font.glyphs.iter().map(|glyph| glyph.name.to_string()).collect()).unwrap_or_default()
        };
        let before: std::collections::HashSet<String> = names(session).into_iter().collect();
        let (command, params) = if let Some((_, ending)) = SMALL.iter().find(|(own, _)| *own == form) {
            ("glyph.addSubSuperscripts", json!({ "glyphs": without(session, ending), "suffix": ending, "feature": ending }))
        } else if let Some((_, ending)) = COPIES.iter().find(|(own, _)| *own == form) {
            ("glyph.duplicateGlyph", json!({ "glyphs": without(session, ending), "suffix": ending }))
        } else if form == "alternate" {
            ("glyph.makeAlternate", json!({ "glyphs": own }))
        } else {
            ("glyph.addSmallCaps", json!({ "glyphs": own }))
        };
        if let Err(e) = session.execute(command, &params) {
            return Some(plain(&e));
        }
        let mut new: Vec<String> = names(session).into_iter().filter(|name| !before.contains(name)).collect();
        // In the order of the letters they were made from: a form has the name of its letter, a point and its ending.
        new.sort_by_key(|new| {
            own.iter().position(|glyph| new.strip_prefix(glyph.as_str()).is_some_and(|rest| rest.starts_with('.'))).unwrap_or(usize::MAX)
        });
        let said = match new.as_slice() {
            [] => return Some(if own.len() > 1 { "The font already has these forms" } else { "The font already has this form" }.to_owned()),
            [one] => format!("Added {one}"),
            many => format!("Added {} glyphs", many.len()),
        };
        if let (Some(place), Front::Tab(id)) = (place, stand.front)
            && let Some(tab) = desk.tab_mut(id)
        {
            let (line, first) = (place.line, place.letter.saturating_add(1));
            if tab.lines().get(line).is_some_and(|line| first <= line.letters.len()) {
                let several = new.len() > 1;
                let mut at = first;
                for letter in new {
                    tab.insert_added(Place { line, letter: at }, letter);
                    at = at.saturating_add(1);
                }
                if stand.tool != Tool::Text {
                    tab.open_at(Place { line, letter: first });
                } else if several {
                    tab.select_text(Caret { line, at: first }, Caret { line, at });
                } else {
                    tab.set_caret(Caret { line, at });
                }
            }
        }
        Some(said)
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
            let cut = move |tab: &mut glyphcraft_kit::state::Tab| {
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
            };
            cx.change_tab(move |tab| tab.as_one(cut));
        }
        _ => {}
    }
}
