//! 21.2.1 to 21.2.12 The menus at a right click: on a node, an outline, a component, an accent, a guide, a note, beside the
//! drawing, on another letter and between two letters. Here is what lies under the pointer, and the rows of a letter in the
//! line; the other rows are those of `glyphcraft_widgets::shape_menu`, which *Layers* shows too.

use egui::{Context, PointerButton, Response, Ui};
use glyphcraft_editing::marks::{ImageSizes, ps_marks, scene_image};
use glyphcraft_editing::selection::selected_segments;
use glyphcraft_editing::target::{self, EditTarget, SceneOptions};
use glyphcraft_geom::{Point, Shape as _};
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::engine::kept_pages;
use glyphcraft_kit::engine::links::Linked;
use glyphcraft_kit::engine::model::attach::used_glyph;
use glyphcraft_kit::engine::model::glyphdata::GlyphData;
use glyphcraft_kit::engine::model::shown_metrics::shown_metrics;
use glyphcraft_kit::engine::model::{Font, Image, Layer, LayerSide, Shape};
use glyphcraft_kit::list::{self, Node};
use glyphcraft_kit::menu::context_menu;
use glyphcraft_kit::state::PictureAt;
use glyphcraft_kit::{Caret, Cx, Front, Place, Stand, Tool, Value, json, plain};
use glyphcraft_tools::bbox::{knob_points, shown_box};
use glyphcraft_tools::handles::{gradient_knobs, selected_paths};
use glyphcraft_tools::hint_drag::HintLayout;
use glyphcraft_tools::hit::{Hit, hit_test_with_corners, stroke_test};
use glyphcraft_tools::selection::path_points;
use glyphcraft_tools::width_drag::WidthDrag;
use glyphcraft_tools::{Item, Scene, Selection};
use glyphcraft_widgets::code_place::{RuleAsked, show_rule};
use glyphcraft_widgets::forms;
use glyphcraft_widgets::linked::To;
use glyphcraft_widgets::shape_menu::{self, Act, Line, Right, all_users, draw, line, rows_of, tidy, whole};

use crate::hand::{Held, NEAR, note_at};
use crate::images::MARK;
use crate::lean::Lean;
use crate::naming::Naming;
use crate::{ANCHORS, GUIDES, HINTS, IMAGE, METRICS, NOTES, Page, SELECTION_BOX, typing};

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
        if cx.types_line() {
            text_clicked(page, held, x, y);
        } else {
            letter_clicked(page, held, (x, y), at);
        }
        ui.ctx().request_repaint();
    }
    let right = held.borrow().right.clone();
    let Some(Clicked { mut right, place, several }) = right else { return };
    let asked = held.borrow().places.clone();
    let ctx = ui.ctx().clone();
    context_menu(ui, response, "Canvas", |ui| {
        if several.is_empty() {
            forms::places(&asked, ui, cx, &mut right);
        }
        let text = matches!(right.number, "21.2.11" | "21.2.12");
        let lines = if text { text_rows(cx, &right, &several) } else { shape_menu::rows(cx, &right, ui.input(|input| input.modifiers.alt)) };
        match draw(ui, cx, &right, &lines) {
            Some("add-anchor") => {
                if let Some([x, y]) = right.at {
                    held.borrow_mut().naming = Some(Naming::add(&right.glyph, (&right.layer, right.side), Point::new(x, y)));
                }
            }
            Some("edit-anchor-name") => {
                let name = cx.tab().and_then(|tab| tab.selection.anchors.first().cloned());
                let font = cx.font().zip(name);
                held.borrow_mut().naming = font.and_then(|(font, name)| Naming::of(font, &right.glyph, (&right.layer, right.side), &name));
            }
            Some("make-ligature") => make_ligature(cx, several.clone()),
            Some("set-contextual-alternate") => {
                // Between two letters it is about the pair, else about the one letter that was clicked or is open.
                let asked = if right.number == "21.2.12" {
                    at_cursor(cx).map(|pair| RuleAsked::Between { pair })
                } else {
                    place.or_else(|| cx.tab()?.open_place()).and_then(|place| of_letter(cx, place))
                };
                if let Some(asked) = asked {
                    show_rule(ui, cx, asked);
                }
            }
            Some("select-all") => typing::edit(&ctx, cx, "edit.select-all"),
            Some(clip @ ("cut" | "copy" | "paste" | "delete")) if !several.is_empty() => typing::edit(&ctx, cx, &format!("edit.{clip}")),
            Some(clip @ ("cut" | "copy" | "paste" | "delete")) => letters(&ctx, cx, &right.glyph, place, clip),
            Some(form) if !several.is_empty() => {
                let last = cx.tab().and_then(|tab| tab.selected_letters().concat().last().copied());
                forms::add_to_line(cx, several.clone(), last, form);
            }
            // Without a place it is the open letter.
            Some(form) => forms::add_to_line(cx, vec![right.glyph.clone()], place.or_else(|| cx.tab()?.open_place()), form),
            None => {}
        }
    });
}

/// The two letters at the cursor of the Text tool, as they were typed.
fn at_cursor(cx: &Cx<'_>) -> Option<[String; 2]> {
    let tab = cx.tab().filter(|_| cx.types_line())?;
    let Caret { line, at } = tab.caret();
    let letter = |letter| tab.letter(Place { line, letter }).map(str::to_owned);
    Some([letter(at.checked_sub(1)?)?, letter(at)?])
}

/// The letter at `place` as the one that changes, with its neighbors as they were typed.
fn of_letter(cx: &Cx<'_>, place: Place) -> Option<RuleAsked> {
    let tab = cx.tab()?;
    let typed = |letter| tab.letter(Place { line: place.line, letter }).map(str::to_owned);
    let next = place.letter.checked_add(1).and_then(typed);
    Some(RuleAsked::For { letter: typed(place.letter)?, next, previous: place.letter.checked_sub(1).and_then(typed) })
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
    let Some((line, at, gap)) = page.gap_at(x, y) else { return };
    let between = (gap - x).abs() * page.camera.scale <= PAIR;
    let place = page.plan.letter_at(x, y);
    let caret = match place.filter(|_| !between) {
        // The letter is the one before the cursor then, so that what is pasted follows it.
        Some(place) => Caret { line: place.line, at: place.letter.saturating_add(1) },
        None => Caret { line, at },
    };
    page.cx.change_tab(move |tab| {
        tab.set_caret(caret);
        tab.leave_text();
    });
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
            focus: hand.focus.clone().filter(|_| tab.alone().is_some()),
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
    let Some(mut scene) = seen(font, data.as_deref(), &edited, stand) else { return Ok(false) };
    scene.hide_shapes(&session.hidden_shapes);
    scene.focus.clone_from(&focus);
    // Anywhere on a stroke's ink is on its path.
    let hit = hit_test_with_corners(&scene, view, at, NEAR).or_else(|| stroke_test(&scene, at, false));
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
        right.shape = match hit.hit {
            Hit::Component { shape } => Some(shape),
            _ => None,
        };
        right.locked = match hit.hit {
            Hit::Segment { shape, .. } | Hit::Component { shape } => Some(shape).filter(|shape| match scene.layer.shapes.get(*shape) {
                Some(Shape::Path(path)) => path.info.locked,
                Some(Shape::Component(component)) => component.info.locked,
                _ => false,
            }),
            _ => None,
        };
        right.line = match hit.hit {
            Hit::Guide { guide } => Some(To::Guide(guide)),
            _ => None,
        };
        right.segment = match hit.hit {
            Hit::Segment { shape, node, .. } => Some([shape, node]),
            _ => None,
        };
        if matches!(hit.hit, Hit::Node { .. } | Hit::Handle { .. }) {
            right.at = Some([hit.at.x, hit.at.y]);
        }
    } else {
        right.number = if picture.is_some() { PICTURE } else { "21.2.10" };
        right.line = height_at(font, &scene, stand, right, view, at).map(To::Height);
        right.scan_behind = scan_behind(font, right, at);
        right.traces_behind = traces_behind(font, right, at);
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
    right.lines = selected_segments(&scene, selection).into_iter().map(|(shape, node)| [shape, node]).collect();
    // The other rows of the menu of a path are about whole paths, also when only a line of one is selected.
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
    Ok(hit.is_some() || hint.is_some() || right.line.is_some() || picture == Some(false))
}

/// The scan behind the letter on whose page somebody worked in Trace Pages. Of several the one that shows at `at`, else the first.
fn scan_behind(font: &Font, right: &Right, at: Point) -> Option<PictureAt> {
    let layers = font.glyph(&right.glyph)?.layers.iter().filter(|layer| layer.info.visible);
    let own = |layer: &Layer| layer.id == right.layer && right.side == LayerSide::Foreground;
    let behind = layers.filter(|layer| layer.lies_behind(&right.master) || own(layer)).flat_map(|layer| {
        let sides = [(LayerSide::Foreground, false), (LayerSide::Background, true)];
        sides.into_iter().filter_map(move |(side, background)| Some((layer, layer.image_on(side)?, background)))
    });
    let scans: Vec<_> = behind.filter(|(_, image, _)| kept_pages::of_image(font, image).is_some()).collect();
    let (layer, _, background) = scans.iter().find(|(_, image, _)| shows_at(image, at)).or(scans.first())?;
    Some(PictureAt { glyph: right.glyph.clone(), layer: layer.id.clone(), background: *background })
}

/// Whether something of `image` shows at `at`.
fn shows_at(image: &Image, at: Point) -> bool {
    match image.shown_outline() {
        Some(outline) => outline.contains(at),
        None => Linked::of(image).and_then(|linked| linked.size).is_some_and(|(width, height)| {
            let to_font = image.transform.affine();
            let on = to_font.inverse() * at;
            to_font.determinant().abs() > 1e-18 && (0.0..=width).contains(&on.x) && (0.0..=height).contains(&on.y)
        }),
    }
}

/// Whether the picture that *Trace Image* takes for the letter is the one meant at `at`: it shows there, or is the scan that
/// *Open in Trace Pages* is about. Of several pictures it takes the first, so the others have no row.
fn traces_behind(font: &Font, right: &Right, at: Point) -> bool {
    let taken = || {
        let glyph = font.glyph(&right.glyph)?;
        let layer = glyph.picture_layer(glyph.layers.iter().find(|layer| layer.id == right.layer)?)?;
        let scan = right.scan_behind.as_ref().is_some_and(|scan| scan.layer == layer.id && !scan.background);
        Some(scan || shows_at(layer.info.image.as_ref()?, at))
    };
    taken().unwrap_or(false)
}

/// The height of the letter whose line lies at `at`.
fn height_at(font: &Font, scene: &Scene<'_>, stand: &Stand, right: &Right, view: &glyphcraft_tools::View, at: Point) -> Option<usize> {
    let (glyph, master) = (font.glyph(&right.glyph)?, font.master(&right.master).ok()?);
    let (left, end) = (scene.layer.width.min(0.0), scene.layer.width.max(0.0));
    let on = |y: f64| view.units(NEAR) >= (y - at.y).abs();
    // In an italic master the line may lean with the box.
    let lean = Lean::of(font, master, Some(glyph));
    let within = |y: f64| [0.0, lean.map_or(0.0, |lean| lean.at(y))].iter().any(|moved| (left..=end).contains(&(at.x - moved)));
    let lines = shown_metrics(font, master, glyph, None).into_iter().filter(|line| stand.on.contains(METRICS) && within(line.y));
    lines.filter(|line| on(line.y) && !line.from_param).min_by(|a, b| (a.y - at.y).abs().total_cmp(&(b.y - at.y).abs()))?.index
}

/// What of the open letter lies under a press.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Touched {
    /// Something that can be selected or dragged.
    Thing,
    /// Only the picture behind it.
    Picture,
    Nothing,
}

/// What of the drawing `edited` a press at `at` meets, with the handles of what is selected.
pub(crate) fn touched(
    session: &mut Session,
    stand: &Stand,
    (edited, focus): (&EditTarget, Option<&[usize]>),
    selection: &Selection,
    view: &glyphcraft_tools::View,
    at: Point,
) -> Touched {
    if ps_marks(session, edited, stand.on.contains(HINTS), HintLayout::default()).hit(view, at, NEAR).is_some() {
        return Touched::Thing;
    }
    let data = session.glyph_data().ok();
    let scene = session.font().ok().and_then(|font| seen(font, data.as_deref(), edited, stand));
    let Some(mut scene) = scene else { return Touched::Nothing };
    scene.hide_shapes(&session.hidden_shapes);
    scene.focus = focus.map(<[usize]>::to_vec);
    let near = |knob: Point| (knob - at).hypot() <= view.units(NEAR);
    let on_knob = || {
        let of_box =
            shown_box(&scene, selection).filter(|_| stand.on.contains(SELECTION_BOX) && (selection.len() > 1 || !selection.shapes.is_empty()));
        of_box.is_some_and(|frame| knob_points(frame, view.units(1.0)).into_iter().any(|(_, knob)| near(knob)))
            || gradient_knobs(&scene.layer, &selected_paths(selection), edited.side).iter().any(|knob| near(knob.at))
            || WidthDrag::at(&scene.layer, view, at, NEAR, None, Default::default).is_some()
    };
    let on_note = || stand.on.contains(NOTES) && note_at(&scene.layer, view, at, selection).is_some();
    if hit_test_with_corners(&scene, view, at, NEAR).is_some() || stroke_test(&scene, at, false).is_some() || on_note() || on_knob() {
        return Touched::Thing;
    }
    drop(scene);
    // A locked picture can't be selected.
    if picture_at(session, edited, stand, view, at) == Some(false) { Touched::Picture } else { Touched::Nothing }
}

/// The drawing as it is seen: without the guides whose scope leaves the letter out, and without anchors while they are off.
pub(crate) fn seen<'f>(font: &'f Font, data: Option<&GlyphData>, edited: &EditTarget, stand: &Stand) -> Option<Scene<'f>> {
    target::scene(
        font,
        data,
        edited,
        SceneOptions { guides: stand.on.contains(GUIDES), anchors: stand.on.contains(ANCHORS) && edited.focus.is_none(), ..SceneOptions::default() },
    )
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
        // Between two letters no letter is meant.
        "cut" | "copy" if right.number == "21.2.12" => line(row.label, None),
        "cut" => line(row.label, Some(Act::Own("cut"))),
        "copy" => line(row.label, Some(Act::Own("copy"))),
        "select-all" => line(row.label, Some(Act::Own("select-all"))),
        "delete" => line(row.label, Some(Act::Own("delete"))),
        // The clipboard goes to the cursor, which only the Text tool has.
        "paste" => line(row.label, (cx.tool() == Tool::Text).then_some(Act::Own("paste"))),
        "add-form" => {
            let rows = forms::place_rows(&right.forms).unwrap_or_else(|| forms::rows(font, std::slice::from_ref(glyph)));
            line(row.label, Some(Act::Rows(rows)))
        }
        "add-guides-on-all-stems" => stem_guides(font, right, std::slice::from_ref(glyph), row.label),
        "open-in-new-tab" => line(row.label, Some(Act::Open(vec![glyph.clone()]))),
        "show-in-glyphs-view" => line(row.label, Some(Act::Show(vec![glyph.clone()]))),
        "show-all-glyphs-that-use-this" => {
            let found = all_users(font, glyph);
            line(row.label, (!found.is_empty()).then_some(Act::Open(found)))
        }
        "autohint" => line(row.label, Some(Act::Run("hint.ps.autohintGlyph", json!({ "glyphs": [glyph], "layer": right.layer })))),
        "remove-hints" => line(row.label, Some(Act::Run("hint.ps.clearGlyphHints", json!({ "glyphs": [glyph], "layers": [right.layer] })))),
        "export" | "lock" | "color-label" => whole(font, std::slice::from_ref(glyph), row.label, slug),
        "set-contextual-alternate" => {
            let can = right.number != "21.2.12" || at_cursor(cx).is_some();
            line(row.label, can.then_some(Act::Own("set-contextual-alternate")))
        }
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
        "select-all" => own("select-all"),
        "make-ligature" => {
            let one_line = cx.tab()?.selected_letters().len() == 1;
            line(row.label, (one_line && (2..=JOINED).contains(&several.len())).then_some(Act::Own("make-ligature")))
        }
        "add-form" => line(row.label, Some(Act::Rows(forms::rows(cx.font()?, several)))),
        "add-guides-on-all-stems" => stem_guides(cx.font()?, right, several, row.label),
        slug @ ("export" | "lock" | "color-label") => whole(cx.font()?, several, row.label, slug),
        "open-in-new-tab" => line(row.label, Some(Act::Open(several.to_vec()))),
        "show-in-glyphs-view" => line(row.label, Some(Act::Show(several.to_vec()))),
        "autohint" => line(row.label, Some(Act::Run("hint.ps.autohintGlyph", json!({ "glyphs": several, "layer": right.layer })))),
        "remove-hints" => line(row.label, Some(Act::Run("hint.ps.clearGlyphHints", json!({ "glyphs": several, "layers": [right.layer] })))),
        _ => None,
    }
}

/// Guides on the stems of the letters, in the master of the line. Gray when none of them can get one: all are locked or
/// have no closed path.
fn stem_guides(font: &Font, right: &Right, glyphs: &[String], label: &'static str) -> Option<Line> {
    let can = |name: &String| {
        let glyph = font.glyph(name).filter(|glyph| !glyph.info.locked);
        let layer = glyph.and_then(|glyph| glyph.layers.iter().find(|layer| layer.id == right.layer));
        layer.is_some_and(|layer| layer.shapes.iter().any(|shape| matches!(shape, Shape::Path(path) if path.closed && !path.info.locked)))
    };
    let params = json!({ "glyphs": glyphs, "layers": [right.layer] });
    line(label, glyphs.iter().any(can).then_some(Act::Run("guide.addPowerGuides", params)))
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
        let said = if new { format!("Made {glyph}") } else { format!("The font has {glyph} already") };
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
