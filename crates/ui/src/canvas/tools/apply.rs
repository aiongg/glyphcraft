//! The app side of the tools: input in, the toolbox's answer carried out in order.
//!
//! 1. [`sync`] drops what no longer applies: what an edit removed or a view option hides, a gesture whose interaction ended
//!    elsewhere (an undo). After an undo or redo that changed the glyph the selection is the one it had then. With another
//!    glyph, layer or side nothing is selected, or what Keep Layer Selection in Sync takes along ([`moved`]).
//! 2. The toolbox runs with the edited glyph's scene, the selection and the canvas's view as it is now.
//! 3. [`apply`] carries out the actions: a drag is `Preview::Begin`, `Preview::Update`s, then `Preview::Commit` (one
//!    undo step) or `Preview::Cancel` (the font and the selection as they were). Commands go out as `Msg::Run`, or as
//!    the shell or tool message their id names; the Primitives tool's `dialog.primitiveMeasurements` opens that dialog.

use craft::behavior::CanvasView;
use craft::behavior::kurbo::{Affine, Point as KPoint, Rect as KRect};
use craft::ui::runtime::commands::CommandRef;
use glyphcraft_engine::Session;
use glyphcraft_engine::cmd::corner_made;
use glyphcraft_engine::cmd::transform::tool_origin;
use glyphcraft_engine::model::{Font, Path};
use glyphcraft_geom::Point;
use glyphcraft_tools::bbox::{Grab, grab_at};
use glyphcraft_tools::{
    Action, Context, Hit, Item, Key, KeyEvent, Modifiers, Output, PointerEvent, PointerKind, Rulers, Scene, Selection, ToolSettings, Toolbox, View,
    ViewChange, guide_drag, hit_test_with_corners, pick_test,
};
use glyphcraft_window::tabs::Selected;
use serde_json::Value;

use super::tokens::ToolTokens;
use super::{Over, ToolInput, scene};
use crate::app::{GlyphCraftApp, Msg, Preview, timing};
use crate::canvas::camera::Camera;
use crate::shell::compatibility::carried;
use crate::shell::every_weight::{self, Follows};
use crate::shell::tabs::{self, Was};
use crate::shell::view::ZOOM_RANGE;

/// Most pointer events one control request may carry.
pub const MAX_POINTER_EVENTS: usize = 10_000;

/// The camera of the canvas as it is now: the canvas view the last pass left, the edited glyph's ascender at the top.
pub fn camera(app: &GlyphCraftApp) -> Camera {
    let top = app.models.canvas.glyph.as_ref().map_or(0.0, |g| g.ascender);
    Camera::new(app.view.canvas, top).placed(app.view.place())
}

/// The tools' view of `camera`: font units to screen points, for distances measured on screen.
pub fn tools_view(camera: &Camera) -> View {
    let letter = camera.letter();
    let origin = letter.to_screen(KPoint::ZERO);
    let view = View::new(letter.scale(), Point::new(f64::from(origin.x), f64::from(origin.y)));
    camera.by.map_or(view, |by| view.placed(by))
}

/// The settings the tools work with on `scene`: distances from the tokens, arrow steps and curve tension from the font, drag
/// aids from the user settings, and the origin of the transformations.
fn settings(session: &Session, font: &Font, app: &GlyphCraftApp, scene: &Scene<'_>) -> ToolSettings {
    let t = ToolTokens::standard();
    let curve_tension = super::active_master(font, &app.view)
        .map_or(glyphcraft_tools::rapid::DEFAULT_TENSION, |m| glyphcraft_engine::cmd::tension::master_tension(font, &m.id));
    let origin = if app.tools.toolbox.goes_about_origin() {
        let data = session.glyph_data().ok();
        tool_origin(&app.view.palette.transform.origin_param(), font, data.as_deref(), scene, &app.view.selected().selection)
    } else {
        Default::default()
    };
    ToolSettings {
        hit_tolerance: f64::from(t.hit_tolerance),
        snap_distance: if app.tools.options.snap { f64::from(t.snap_distance) } else { 0.0 },
        drag_threshold: f64::from(t.drag_threshold),
        bounding_box: app.view.display.bounding_box,
        origin,
        tunni_lines: app.overlays.switches.tunni_lines,
        curve_tension,
        tt_direction: app.view.hinting.instructor.direction,
        rulers: rulers(app),
        options: app.tools.options,
        ..ToolSettings::default()
    }
    .with_font(font)
    .with_drag_aids(|id| session.settings().get(id).ok())
}

/// The inner edges of the rulers at two sides of the canvas of Edit, while they show; the window with panels has none.
fn rulers(app: &GlyphCraftApp) -> Option<Rulers> {
    let edge = app.view.canvas.rect.min + egui::Vec2::splat(crate::places::shared::rulers::band());
    (app.places.is_some() && app.view.display.rulers && edge.is_finite()).then(|| Rulers { left: f64::from(edge.x), top: f64::from(edge.y) })
}

/// What a Select tool has at `pos` (font units).
fn over(toolbox: &Toolbox, cx: &Context<'_>, pos: Point) -> Over {
    if toolbox.active_id() == glyphcraft_tools::hint::ID {
        let hint = cx.scene.ps_hints.hit(&cx.view, pos, cx.settings.hit_tolerance);
        return if hint.is_some() { Over::Hint } else { Over::Nothing };
    }
    if !matches!(toolbox.active_id(), "select" | glyphcraft_tools::all_layers::ID) {
        return Over::Nothing;
    }
    // The handles of the box take a press before what lies under them.
    if toolbox.active_id() == "select"
        && let Some((_, Grab::Knob(knob))) = grab_at(cx, pos)
    {
        return if knob.is_side() { Over::Side { level: knob.side().0 == 0 } } else { Over::Nothing };
    }
    let tolerance = cx.settings.hit_tolerance;
    let locked = || hit_test_with_corners(cx.scene, &cx.view, pos, tolerance);
    let Some(found) = pick_test(cx.scene, &cx.view, pos, tolerance, true).or_else(locked) else { return Over::Nothing };
    match found.hit {
        Hit::Guide { guide } => guide_drag::guide(cx.scene, guide).map_or(Over::Nothing, |g| Over::Guide { angle: g.angle, locked: found.locked }),
        Hit::Node { .. } | Hit::Handle { .. } | Hit::Anchor { .. } | Hit::Component { .. } => Over::Thing { locked: found.locked || cx.scene.locked },
        _ => Over::Nothing,
    }
}

/// A segment of a path, by the nodes it begins and ends at.
struct Segment {
    path: Path,
    shape: usize,
    start: usize,
    end: usize,
}

/// The segment a Select tool has at `pos` (font units).
fn segment(toolbox: &Toolbox, cx: &Context<'_>, pos: Point) -> Option<Segment> {
    if !matches!(toolbox.active_id(), "select" | glyphcraft_tools::all_layers::ID) {
        return None;
    }
    let Hit::Segment { shape, node, start, .. } = pick_test(cx.scene, &cx.view, pos, cx.settings.hit_tolerance, true)?.hit else { return None };
    Some(Segment { path: cx.scene.path(shape)?.clone(), shape, start, end: node })
}

/// The first and the last node of the corner that was cut, when `segment` is a part of it: a double click on the arc of a
/// round corner selects the corner, and not the whole path.
fn cut_corner(app: &GlyphCraftApp, segment: &Segment) -> Option<Selection> {
    let Segment { path, shape, start, end } = segment;
    let corner = corner_made::corner_at(app.session.font().ok()?, path, *start)?;
    let len = path.nodes.len();
    // How far a node is from the first one of the corner, over the start of the path.
    let from = |node: usize| (node + len).checked_sub(corner.start)?.checked_rem(len);
    let (begins, ends, last) = (from(*start)?, from(*end)?, from(corner.end)?);
    (begins < ends && ends <= last).then(|| Selection::from_items([Item::Point(*shape, corner.start), Item::Point(*shape, corner.end)]))
}

/// Runs `f` with the toolbox and the context of the edited glyph.
fn with_tool<R>(app: &mut GlyphCraftApp, f: impl FnOnce(&mut Toolbox, &Context<'_>) -> R) -> Result<R, String> {
    sync(app);
    let view = tools_view(&camera(app));
    let marks = crate::canvas::hinting::ps_marks(&mut app.session, &app.view);
    crate::canvas::smart::update(&mut app.tools.smart, &app.session, &app.view, &app.view.selected().selection);
    let font = app.session.font().map_err(|e| e.to_string())?;
    let mut scene =
        scene(font, app.session.glyph_data().ok().as_deref(), &app.view, app.view.selected().focus.as_ref()).ok_or("no glyph is being edited")?;
    scene.ps_hints = marks;
    scene.smart_handles.clone_from(&app.tools.smart.handles);
    scene.smart_sizes.clone_from(&app.tools.smart.sizes);
    scene.hoi = crate::app::models::hoi::marks(font, &app.view);
    super::hide_handles(&mut scene, app);
    scene.suggest = crate::canvas::overlays::suggest::suggest(&app.session, font, &app.view, app.overlays.switches.suggest);
    let settings = settings(&app.session, font, app, &scene);
    let cx = Context { scene: &scene, view, selection: &app.view.selected().selection, settings };
    Ok(f(&mut app.tools.toolbox, &cx))
}

/// A right click with the Higher-Order Interpolation tool: whether a knob lies at `pos` (font units). A knob that is
/// not picked becomes the only pick.
pub fn pick_knob(app: &mut GlyphCraftApp, pos: Point) -> bool {
    if !crate::canvas::hoi::active(&app.view) {
        return false;
    }
    let hit = |_: &mut Toolbox, cx: &Context<'_>| cx.scene.hoi.as_ref().and_then(|m| m.hit(pos, cx.view.units(cx.settings.hit_tolerance)));
    let Ok(Some(knob)) = with_tool(app, hit) else { return false };
    if !app.tools.toolbox.hoi_picks().contains(&knob) {
        for kind in [PointerKind::Down, PointerKind::Up] {
            let ev = PointerEvent { kind, pos, mods: Modifiers::NONE };
            if let Ok(out) = with_tool(app, |toolbox, cx| toolbox.pointer(cx, &ev)) {
                let _ = apply(app, out);
            }
        }
    }
    true
}

/// Ends what the tools have open where they no longer work, and takes up the glyph that shows. Whatever empties the
/// toolbox comes here first, so nothing is added to another font.
pub(crate) fn take_up(app: &mut GlyphCraftApp) {
    app.hear();
    let mut target = super::target(&app.session, &app.view);
    let document = app.session.active().map(|d| d.id);
    // Where the tools worked last, which a tab that comes to the front does not bring back with its selection.
    let drawn_in = std::mem::replace(&mut app.tools.document, document);
    let drawn_at = std::mem::replace(&mut app.tools.drawn_at, target.clone());
    let elsewhere = drawn_in != document;
    let moved = elsewhere || drawn_at != target;
    let mut left = std::mem::take(&mut app.tools.ended);
    if moved {
        // Another font, glyph, layer or side: a gesture in progress ends without touching the new one.
        left.extend(app.tools.toolbox.cancel());
        app.compat_press = None;
        if app.tools.before.take().is_some() && app.session.interaction().is_some() {
            let _ = app.session.cancel();
            app.hear();
            target = super::target(&app.session, &app.view);
        }
    }
    if !other_tabs_show(app) && !super::belongs_to(&app.view, app.view.selected(), target.as_ref()) {
        // Only a change that is still open shows another drawing than the state is in, which goes there with what is selected.
        app.tab(tabs::selects(None, Selected::default(), false));
    }
    finish(app, left, elsewhere);
}

/// Whether the tabs of another font show than the one in use: what is selected in them is not for the tools now.
fn other_tabs_show(app: &GlyphCraftApp) -> bool {
    app.view.tab_views.document().is_some_and(|shown| app.session.active().is_none_or(|doc| doc.id != shown))
}

/// In the live tab, which was `was`, another drawing may be edited now: the nodes that were selected are remembered for theirs, and
/// what Keep Layer Selection in Sync takes along is selected here.
pub(crate) fn moved(app: &mut GlyphCraftApp, was: &Was) {
    if app.view.tabs().live_id() != was.tab() {
        // It went behind, which [`Tools::park`](super::Tools::park) saw to.
        return;
    }
    if app.view.selected().target() == was.target() {
        if was.was_elsewhere() && was.target().is_some() {
            // One change took the drawing away and the next one brought it back: nobody saw another.
            let Selected { selection, focus, image, .. } = was.selected().copy();
            app.edit_selected(|selected| (selected.selection, selected.focus, selected.image) = (selection, focus, image));
            follow(app);
        }
        return;
    }
    if let Some(target) = was.target() {
        app.tools.remember(app.view.tab_views.document(), &target.glyph, was.selected());
    }
    app.tools.past.leave(&app.session, was.tab());
    app.tools.vetted = Selection::new();
    if let Some(selection) = carried(app, was) {
        app.select(selection);
    }
}

/// A copy of what is selected, in line with the font as it is now. [`put`] selects what becomes of it.
fn in_line(app: &mut GlyphCraftApp) -> Selected {
    app.hear();
    let mut selected = app.view.selected().copy();
    bring(app, &mut selected);
    selected
}

/// Brings `selected` in line with the font ([`Past::follow`](glyphcraft_editing::past::Past::follow)).
fn bring(app: &mut GlyphCraftApp, selected: &mut Selected) {
    let tab = app.view.tabs().live_id();
    let target = super::target(&app.session, &app.view);
    if super::belongs_to(&app.view, selected, target.as_ref()) {
        app.tools.follow(&app.session, tab, target.as_ref(), selected);
    } else {
        app.tools.past.read_steps(&app.session, tab);
    }
}

/// Selects what `selected` has, where that is something else than what is selected.
fn put(app: &mut GlyphCraftApp, selected: Selected) {
    let now = app.view.selected();
    let ahead = app.tools.past.expects();
    // While a change is open the state holds what was selected before it, for when it is withdrawn.
    let anew = now.is_from_before() && app.session.interaction().is_none();
    if anew || ahead != now.is_ahead() || !selected.same_as(now) {
        app.tab(tabs::selects(None, selected, ahead));
    }
}

/// Selects `selection`, whose numbers are of the drawing the command makes that runs next. Undo brings back what is
/// selected now. A view posts [`ViewMsg::SelectForNext`](crate::app::ViewMsg::SelectForNext) right before the command.
pub(crate) fn select_for_next(app: &mut GlyphCraftApp, selection: Selection) {
    let mut selected = in_line(app);
    app.tools.past.expect_next(selection.clone());
    selected.selection = selection;
    put(app, selected);
}

/// The command [`select_for_next`] selected for has run or failed. When it changed nothing, what was selected
/// before is selected again.
pub(crate) fn settle(app: &mut GlyphCraftApp) {
    if app.tools.past.expects() {
        let mut selected = app.view.selected().copy();
        app.tools.past.settle(&mut selected.selection);
        put(app, selected);
    }
}

/// Lets go of the placed image, which can't be selected any more.
pub fn drop_image(app: &mut GlyphCraftApp) {
    app.select_image(false);
    app.tools.past.image_gone();
}

/// Brings the tools in line with the app before they see an event.
pub fn sync(app: &mut GlyphCraftApp) {
    crate::canvas::compatibility::sync(app);
    take_up(app);
    if app.tools.before.is_some() && app.session.interaction().is_none() {
        // The interaction ended elsewhere: the gesture ends, and [`follow`] brings back what was selected when it began.
        let _ = app.tools.toolbox.cancel();
        app.tools.before = None;
    }
    if other_tabs_show(app) {
        return;
    }
    let mut selected = in_line(app);
    let revision = glyphcraft_editing::selection::revision(&app.session);
    let shown = super::scene_options(&app.view);
    if revision != app.tools.checked || app.tools.shown != Some(shown) {
        app.tools.checked = revision;
        app.tools.shown = Some(shown);
        // After an edit, undo or redo, drop the addresses that no longer resolve, and at any time what is hidden.
        if let Ok(font) = app.session.font()
            && let Some(mut scene) = scene(font, app.session.glyph_data().ok().as_deref(), &app.view, None)
        {
            app.tools.toolbox.follow(&scene);
            glyphcraft_editing::selection::retain_valid(&scene, &mut selected.selection, &mut selected.focus);
            glyphcraft_editing::selection::retain_shown(&mut scene, &mut selected.selection, selected.focus.as_ref());
        }
    } else if selected.selection != app.tools.vetted
        && let Ok(font) = app.session.font()
        && let Some(scene) = scene(font, app.session.glyph_data().ok().as_deref(), &app.view, None)
    {
        // A panel or a command selected something else: what is locked stays out, whoever selects.
        selected.selection.retain_free(&scene);
    }
    app.tools.left(&mut selected);
    if selected.selection != app.tools.vetted {
        app.tools.vetted.clone_from(&selected.selection);
    }
    if app.tools.toolbox.base_id() != app.view.tool
        && let Ok(switch) = app.tools.toolbox.select(app.view.tool)
    {
        put(app, selected);
        let _ = apply(app, switch.output);
        selected = in_line(app);
    }
    if !selected.selection.hints.is_empty() {
        // Hidden hints cannot be acted on; hints an edit removed are no longer selected. Corner components are
        // selected whatever Show Hints says.
        let marks = crate::canvas::hinting::ps_marks(&mut app.session, &app.view);
        let corners: Vec<usize> = match app.session.font() {
            Ok(font) => scene(font, app.session.glyph_data().ok().as_deref(), &app.view, None)
                .map(|scene| {
                    selected.selection.hints.iter().copied().filter(|&i| glyphcraft_tools::attachment::is_selectable(&scene.layer, i)).collect()
                })
                .unwrap_or_default(),
            Err(_) => Vec::new(),
        };
        selected.selection.hints.retain(|i| corners.contains(i) || (marks.shown && marks.get(*i).is_some()));
    }
    app.tools.left(&mut selected);
    put(app, selected);
    let base = app.tools.toolbox.base_id();
    app.active_tool.set_tool(base);
}

/// Brings the selection in line with the font without checking it: before a command runs and after it.
pub fn follow(app: &mut GlyphCraftApp) {
    let selected = in_line(app);
    put(app, selected);
}

/// Adds what leaving finished, such as a contour drawn so far. Its command names the glyph and the layer but not the
/// document, so it is not run once another one shows.
fn finish(app: &mut GlyphCraftApp, mut left: Output, elsewhere: bool) {
    left.actions.retain(|action| matches!(action, Action::Run { .. }));
    if left.actions.is_empty() {
        return;
    }
    if elsewhere {
        app.status = glyphcraft_editing::selection::NOT_ADDED.to_string();
        app.status_failed = true;
        return;
    }
    // It is a tool's work, for the master it was drawn in. What it adds is not selected where one is now.
    let by_tool = std::mem::replace(&mut app.tools.by_tool, true);
    let selection = app.view.selected().selection.clone();
    if let Some(error) = apply(app, left).pop() {
        app.status = error;
        app.status_failed = true;
    }
    app.select(selection);
    app.tools.by_tool = by_tool;
}

/// Hands `input` to the toolbox and carries out its answer; the shortcut of a macro or a filter module runs that
/// instead. Returns the errors, in order.
pub fn input(app: &mut GlyphCraftApp, input: ToolInput) -> Vec<String> {
    let key = match &input {
        ToolInput::Key(ev) => Some(ev.key),
        _ => None,
    };
    app.tools.by_key = key == Some(glyphcraft_tools::Key::Backspace) && app.tools.drawing();
    app.tools.by_tool = key.is_none() || app.tools.by_key;
    let errors = carry_out(app, input);
    (app.tools.by_tool, app.tools.by_key) = (false, false);
    errors
}

fn carry_out(app: &mut GlyphCraftApp, input: ToolInput) -> Vec<String> {
    if let ToolInput::Key(ev) = &input
        && let Some(errors) = crate::app::shortcuts::canvas_key(app, ev)
    {
        return errors;
    }
    if let ToolInput::Pointer(ev) = &input
        && crate::canvas::annotation_editor::takes(app, ev.kind)
    {
        return Vec::new();
    }
    let taken = match &input {
        ToolInput::Pointer(ev) => crate::canvas::compatibility::pointer(app, ev),
        ToolInput::Key(ev) => crate::canvas::compatibility::key(app, ev),
        ToolInput::Modifiers(_) => None,
    };
    if let Some(errors) = taken {
        return errors;
    }
    if crate::canvas::text::text_mode(&app.view) {
        return crate::canvas::text::input::input(app, input);
    }
    if let ToolInput::Key(ev) = input {
        let ev = as_seen(app, ev);
        if let Some(errors) = crate::canvas::hinting::badges::key(app, &ev) {
            return errors;
        }
        if let Some(errors) = crate::canvas::images::key(app, &ev) {
            return errors;
        }
        let out = match with_tool(app, |toolbox, cx| toolbox.key(cx, &ev)) {
            Ok(out) => out,
            Err(e) => return vec![e],
        };
        if !out.handled
            && let Some(result) = crate::canvas::text::input::escape_to_text(app, &ev)
        {
            return result.err().into_iter().collect();
        }
        return apply(app, out);
    }
    let out = match input {
        ToolInput::Pointer(ev) => {
            if let Some(errors) = crate::canvas::color::knobs::pointer(app, ev) {
                return errors;
            }
            if let Some(errors) = crate::canvas::images::pointer(app, ev) {
                return errors;
            }
            app.tools.mods = ev.mods;
            if let Some(errors) = crate::canvas::hinting::badges::pointer(app, &ev) {
                return errors;
            }
            let looks = matches!(ev.kind, PointerKind::Move | PointerKind::Down);
            let twice = ev.kind == PointerKind::DoubleClick;
            let done = with_tool(app, |toolbox, cx| {
                let segment = if twice { segment(toolbox, cx, ev.pos) } else { None };
                let out = toolbox.pointer(cx, &ev);
                (out, looks.then(|| over(toolbox, cx, ev.pos)), segment)
            });
            done.map(|(mut out, now, segment)| {
                app.tools.over = now.unwrap_or(app.tools.over);
                if let Some(corner) = segment.and_then(|segment| cut_corner(app, &segment)) {
                    for action in &mut out.actions {
                        if let Action::Select { selection } = action {
                            selection.clone_from(&corner);
                        }
                    }
                }
                out
            })
        }
        ToolInput::Modifiers(mods) => {
            if app.tools.mods == mods {
                return Vec::new();
            }
            app.tools.mods = mods;
            // Building the context costs a scene; most modifier changes need none.
            if !app.tools.toolbox.reacts_to(mods) {
                return Vec::new();
            }
            with_tool(app, |toolbox, cx| toolbox.modifiers(cx, mods))
        }
        ToolInput::Key(ev) => with_tool(app, |toolbox, cx| toolbox.key(cx, &ev)),
    };
    let errors = match out {
        Ok(out) => apply(app, out),
        Err(e) => vec![e],
    };
    crate::canvas::overlays::after_input(app, &input);
    errors
}

/// Whether the toolbox takes the key `ev` now, and what that did: `None` when the key is not the tools'.
pub fn key(app: &mut GlyphCraftApp, ev: KeyEvent) -> Option<Vec<String>> {
    if let Some(errors) = crate::canvas::compatibility::key(app, &ev) {
        return Some(errors);
    }
    if crate::canvas::text::text_mode(&app.view) {
        return crate::canvas::text::input::takes_key(&ev).then(|| crate::canvas::text::input::input(app, ToolInput::Key(ev)));
    }
    let ev = as_seen(app, ev);
    if let Some(errors) = crate::canvas::hinting::badges::key(app, &ev) {
        return Some(errors);
    }
    if let Some(errors) = crate::canvas::images::key(app, &ev) {
        return Some(errors);
    }
    let out = with_tool(app, |toolbox, cx| toolbox.key(cx, &ev)).ok()?;
    if !out.handled {
        return crate::canvas::text::input::escape_to_text(app, &ev).map(|result| result.err().into_iter().collect());
    }
    Some(apply(app, out))
}

/// Carries out a tool's actions in order. Returns the errors.
pub fn apply(app: &mut GlyphCraftApp, out: Output) -> Vec<String> {
    let out = crate::canvas::overlays::unless_locked(app, out);
    let mut errors = Vec::new();
    for mut action in out.actions {
        if let Action::Run { invocation } | Action::Preview { invocation } = &mut action {
            let mut command = CommandRef::with_params(std::mem::take(&mut invocation.id), invocation.params.take());
            every_weight::on_this_layer(app, &mut command);
            (invocation.id, invocation.params) = (command.id, command.params);
        }
        let ran = match &action {
            Action::Run { invocation } => Some((invocation.id.clone(), invocation.params.clone())),
            _ => None,
        };
        let msg = match action {
            // In Edit the options bar has the size of the shape a click makes.
            Action::Run { invocation } if invocation.id == crate::dialogs::primitive_measurements::CLICK && app.places.is_some() => {
                match crate::dialogs::primitive_measurements::sized(&invocation.params, &app.tools.options) {
                    Some(command) => Msg::Run(command),
                    None => continue,
                }
            }
            // A Primitives click asks for the shape's size before anything runs.
            Action::Run { invocation } if invocation.id == crate::dialogs::primitive_measurements::CLICK => {
                if let Err(e) = crate::dialogs::primitive_measurements::open_for_click(app, &invocation.params) {
                    app.status = e.clone();
                    errors.push(e);
                }
                continue;
            }
            Action::Begin { label } => Msg::Preview(Preview::Begin(label)),
            Action::Preview { invocation } => Msg::Preview(Preview::Update(CommandRef::with_params(invocation.id, invocation.params))),
            Action::Commit => Msg::Preview(Preview::Commit),
            Action::Cancel => Msg::Preview(Preview::Cancel),
            Action::Run { invocation } => GlyphCraftApp::route(CommandRef::with_params(invocation.id, invocation.params)),
            Action::Select { selection } => {
                app.select(selection);
                continue;
            }
            Action::View { change } => {
                view_change(app, &change);
                continue;
            }
        };
        let begin = matches!(msg, Msg::Preview(Preview::Begin(_)));
        match app.apply_msg(msg) {
            Err(e) => {
                errors.push(e);
                if begin {
                    // The tool cannot drag without an interaction: end its gesture and skip the previews that follow.
                    let _ = app.tools.toolbox.cancel();
                    break;
                }
            }
            Ok(()) => {
                if let Some((id, params)) = ran {
                    crate::canvas::annotation_editor::after_tool_run(app, &id, &params);
                }
            }
        }
    }
    errors
}

/// Carries out one step of an interaction.
pub fn preview(app: &mut GlyphCraftApp, step: Preview) -> Result<(), String> {
    match step {
        Preview::Begin(label) => {
            if super::target(&app.session, &app.view).is_none() {
                return Err("no glyph is being edited".into());
            }
            follow(app);
            app.session.begin(&label).map_err(|e| e.to_string())?;
            app.tools.before = Some(app.view.tab().selected.clone());
            app.tools.left_out = None;
            Ok(())
        }
        Preview::Update(command) => {
            // Turning and scaling with a tool reach every weight as they do in Properties, and so does what it adds.
            let matches = command.id != "command.batch" && every_weight::follows(&command.id) == Some(Follows::Matches);
            let every = if matches {
                every_weight::everywhere(app, &command)
            } else {
                every_weight::adding(app, &command).or_else(|| every_weight::on_used(app, &command))
            };
            app.tools.left_out = every.as_ref().and_then(every_weight::Everywhere::notice);
            let asked = command.id.clone();
            let command = every.map_or(command, |every| every.command);
            let mut params = if command.params.is_null() { serde_json::json!({}) } else { command.params.clone() };
            super::options::off_grid(app, &command.id, &mut params);
            let value = timing::time("preview", || app.session.preview(&command.id, &params)).map_err(|e| format!("{}: {e}", command.id))?;
            // Of a command made on every weight, the edited one tells what is selected.
            let own = if command.id == asked { Some(&value) } else { value.pointer("/results/0") };
            adopt(app, own.unwrap_or(&value));
            Ok(())
        }
        Preview::Commit => {
            app.tools.before = None;
            let left_out = app.tools.left_out.take();
            let committed = app.session.commit();
            follow(app);
            committed.map_err(|e| e.to_string())?;
            if let Some(left_out) = left_out {
                app.status = left_out;
            }
            Ok(())
        }
        Preview::Cancel => {
            app.tools.left_out = None;
            let before = app.tools.before.take();
            if app.session.interaction().is_some() {
                app.session.cancel().map_err(|e| e.to_string())?;
            }
            if let Some(before) = before {
                app.hear();
                // Another drawing may be edited since, which has none of that.
                let here = before.target() == app.view.selected().target();
                after_command(app, here.then(|| before.selection.clone()));
            }
            Ok(())
        }
    }
}

/// Makes `tool` the toolbox's tool; a gesture in progress is cancelled.
pub fn select_tool(app: &mut GlyphCraftApp, tool: &'static str) -> Result<(), String> {
    take_up(app);
    // The tool that is left adds what it has drawn to the layer as it is now, which an Undo or a script in the same pass
    // may have changed. Where another layer shows meanwhile, [`take_up`] has ended the gesture.
    if let Ok(font) = app.session.font()
        && let Some(scene) = scene(font, app.session.glyph_data().ok().as_deref(), &app.view, None)
    {
        app.tools.toolbox.follow(&scene);
    }
    let switch = app.tools.toolbox.select(tool)?;
    apply(app, switch.output).pop().map_or(Ok(()), Err)
}

/// Takes the `selection` a command returned, when it belongs to the edited layer and side; without one the selection
/// follows what the command did.
pub fn adopt(app: &mut GlyphCraftApp, value: &Value) {
    app.hear();
    let target = super::target(&app.session, &app.view);
    let font = app.session.font().ok();
    let selection = font.zip(target).and_then(|(font, target)| glyphcraft_editing::selection::returned_selection(font, value, &target));
    // What was set for a batch before it ran knows more than the replies of its steps.
    let ahead = value.get("selection").is_none() && app.tools.past.expects();
    after_command(app, selection.filter(|_| !ahead));
}

fn after_command(app: &mut GlyphCraftApp, selection: Option<Selection>) {
    app.hear();
    let mut selected = app.view.selected().copy();
    let given = selection.is_some();
    if let Some(selection) = selection {
        app.tools.past.expect_next(selection.clone());
        selected.selection = selection;
    }
    bring(app, &mut selected);
    if given {
        app.tools.past.accept();
    } else {
        app.tools.past.settle(&mut selected.selection);
    }
    bring(app, &mut selected);
    put(app, selected);
}

/// Moves the canvas view as a tool asked: the one that the rest of this pass's input was measured in, and that of the place
/// the canvas is drawn in, which has it from then on.
fn view_change(app: &mut GlyphCraftApp, change: &ViewChange) {
    let camera = camera(app);
    let change = in_letter(change, camera.by);
    move_view(&mut app.view.canvas, &change, camera.top);
    crate::places::frame::view_moved(app, &change);
}

/// `change` with its points in the units of the letter in the line, whose view it is. `by`: the place in it of the edited
/// glyph, whose units the tools count in.
fn in_letter(change: &ViewChange, by: Option<Affine>) -> ViewChange {
    match (change, by) {
        (&ViewChange::Zoom { factor, at }, Some(by)) => ViewChange::Zoom { factor, at: by * at },
        (&ViewChange::ZoomToRect { x, y, width, height }, Some(by)) if width > 0.0 && height > 0.0 => {
            let room = by.transform_rect_bbox(KRect::new(x, y, x + width, y + height));
            ViewChange::ZoomToRect { x: room.x0, y: room.y0, width: room.width(), height: room.height() }
        }
        _ => change.clone(),
    }
}

/// The key a tool gets for the arrow `key` on a glyph that stands by `by` in the letter in the line: the arrow whose
/// direction in the glyph's own units goes nearest to that of `key` on the screen. So a step stays a whole number of its own
/// units, and different arrows stay different. Any other key is itself.
fn turned(key: Key, by: Affine) -> Key {
    static ARROWS: [(Key, f64, f64); 4] = [(Key::Right, 1.0, 0.0), (Key::Up, 0.0, 1.0), (Key::Left, -1.0, 0.0), (Key::Down, 0.0, -1.0)];
    let Some((at, &(_, to_x, to_y))) = ARROWS.iter().enumerate().find(|(_, arrow)| arrow.0 == key) else { return key };
    let [xx, yx, xy, yy, _, _] = by.as_coeffs();
    let mut best: Option<(Key, f64)> = None;
    // Halfway between two arrows the axis of the key itself wins, so that no two keys go the same way.
    for (own, x, y) in [0, 2, 1, 3].into_iter().filter_map(|on| ARROWS.get((at + on) % ARROWS.len())) {
        let (dx, dy) = (xx * x + xy * y, yx * x + yy * y);
        let near = (dx * to_x + dy * to_y) / dx.hypot(dy);
        if near.is_finite() && best.is_none_or(|(_, most)| near > most + 1e-6) {
            best = Some((*own, near));
        }
    }
    best.map_or(key, |(own, _)| own)
}

/// `ev` as the tools get it: an arrow goes where it points on the screen ([`turned`]).
fn as_seen(app: &GlyphCraftApp, ev: KeyEvent) -> KeyEvent {
    app.view.place().map_or(ev, |by| KeyEvent { key: turned(ev.key, by), ..ev })
}

/// `view` after `change`, whose points are in the units of the letter in the line. `top`: the font y at the top of its
/// document ([`Camera`]).
pub fn move_view(view: &mut CanvasView, change: &ViewChange, top: f64) {
    let camera = Camera::new(*view, top);
    match *change {
        ViewChange::Pan { dx, dy } => {
            if dx.is_finite() && dy.is_finite() {
                view.center -= view.unmap_vec(egui::vec2(dx as f32, dy as f32));
            }
        }
        ViewChange::Zoom { factor, at } => {
            let zoom = view.zoom * factor;
            if !zoom.is_finite() {
                return;
            }
            // Keep `at` where it is on screen.
            let doc = camera.font_to_doc() * KPoint::new(at.x, at.y);
            let before = view.to_screen(doc);
            view.zoom = zoom.clamp(*ZOOM_RANGE.start(), *ZOOM_RANGE.end());
            let after = view.to_screen(doc);
            view.center += view.unmap_vec(after - before);
        }
        ViewChange::ZoomToRect { x, y, width, height } => {
            let size = view.rect.size();
            if !(width > 0.0 && height > 0.0 && width.is_finite() && height.is_finite()) || size.x <= 0.0 || size.y <= 0.0 {
                return;
            }
            let zoom = (f64::from(size.x) / width).min(f64::from(size.y) / height);
            view.zoom = zoom.clamp(*ZOOM_RANGE.start(), *ZOOM_RANGE.end());
            view.center = camera.font_to_doc() * KPoint::new(x + width / 2.0, y + height / 2.0);
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    #[test]
    fn an_arrow_goes_where_it_points_on_the_screen() {
        use Key::{Down, Left, Right, Up};
        let turn = |degrees: f64| Affine::rotate(degrees.to_radians());
        // The place, then what Right, Up, Left and Down become.
        let rows = [
            (Affine::IDENTITY, [Right, Up, Left, Down]),
            (Affine::new([0.5, 0.0, 0.0, 0.5, 120.0, 30.0]), [Right, Up, Left, Down]),
            (Affine::new([-1.0, 0.0, 0.0, 1.0, 400.0, 0.0]), [Left, Up, Right, Down]),
            (Affine::new([1.0, 0.0, 0.0, -1.0, 0.0, 0.0]), [Right, Down, Left, Up]),
            (turn(30.0), [Right, Up, Left, Down]),
            (turn(45.0), [Right, Up, Left, Down]),
            (turn(90.0), [Down, Right, Up, Left]),
            (turn(135.0), [Left, Down, Right, Up]),
            (turn(180.0), [Left, Down, Right, Up]),
            (turn(-90.0), [Up, Left, Down, Right]),
            (Affine::new([1.0, 0.0, 0.9, 1.0, 0.0, 0.0]), [Right, Up, Left, Down]),
        ];
        for (by, expected) in rows {
            assert_eq!([Right, Up, Left, Down].map(|key| turned(key, by)), expected, "{by:?}");
            assert_eq!(turned(Key::Escape, by), Key::Escape);
        }
    }

    #[test]
    fn a_view_change_of_a_placed_glyph_moves_the_view_of_its_letter() {
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let view = CanvasView::new(rect, KPoint::new(300.0, 400.0), 0.5);
        let by = Affine::translate((40.0, 90.0)) * Affine::rotate(30f64.to_radians());
        let changed = |change: &ViewChange| {
            let mut to = view;
            move_view(&mut to, &in_letter(change, Some(by)), 800.0);
            Camera::new(to, 800.0).placed(Some(by))
        };
        let before = Camera::new(view, 800.0).placed(Some(by));
        let at = Point::new(120.0, 60.0);
        let zoomed = changed(&ViewChange::Zoom { factor: 2.0, at });
        assert_eq!(zoomed.view.zoom, 1.0);
        assert!((zoomed.to_screen(at) - before.to_screen(at)).length() < 0.01, "what is under the pointer stays there");
        let fitted = changed(&ViewChange::ZoomToRect { x: 100.0, y: 50.0, width: 200.0, height: 80.0 });
        assert!((fitted.to_screen(Point::new(200.0, 90.0)) - rect.center()).length() < 0.01, "its middle is in the middle");
        for corner in [(100.0, 50.0), (300.0, 50.0), (300.0, 130.0), (100.0, 130.0)] {
            assert!(rect.expand(0.01).contains(fitted.to_screen(corner.into())), "{corner:?}");
        }
        let empty = ViewChange::ZoomToRect { x: 100.0, y: 50.0, width: 0.0, height: 80.0 };
        assert_eq!(changed(&empty), before, "a box without a width zooms to nothing");
    }
}
