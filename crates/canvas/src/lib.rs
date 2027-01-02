//! 18.1 A tab with lines: its letters, one of them open with outline and nodes, and the foot below. The canvas has points of
//! its own, y downwards; the camera says which of them stands at the upper left and how large one is on the screen.
//!
//! | Module | Holds |
//! |---|---|
//! | [`plan`] | where every letter stands |
//! | `accents` | accents on the letters before them |
//! | `camera` | what is seen: fitting a letter or the lines, moving, zooming |
//! | `letters` | painting the lines |
//! | `open` | painting the open letter |
//! | `behind` | what lies behind it: ground, heights, zones, guides, background, other drawings |
//! | `linked` | the nodes linked to a guide, and where they stood before it was moved |
//! | `images` | the picture behind the letter |
//! | `strip` | the finished letters at the foot |
//! | `parts` | its outline, components and anchors |
//! | `cloud` | the accents on a selected anchor |
//! | `curvature` | how tight its curves are, as strokes on them |
//! | `nodes` | its nodes and handles |
//! | `input` | clicks and keys that move the view or open a letter |
//! | `grips` | what a drag of a guide would do |
//! | `hand` | the drawing tools |
//! | `editing` | the bar over the page while a component, a background or another drawing is open |
//! | `drop` | files dragged onto the page |
//! | [`edit`] | cut, copy, paste, delete and select all in the open letter |
//! | `notes` | notes beside the letter, and typing one |
//! | `matching` | the other masters beside the open letter |
//! | `squares` | the square and the grid behind a character |
//! | `faults` | mistakes in the drawing, and masters that don't match |
//! | `menu` | the menus at a right click |
//! | `naming` | the field for the name of an anchor |
//! | `marks` | what a tool asks to draw |
//! | [`lone`] | the tools on a letter that stands in no tab, in a font of a window's own |
//! | `pairs` | group members and the measurement line at the text cursor |
//! | `typing` | the Text tool |
//! | `gaps` | the three numbers under a gap, with the Text tool |
//! | `change` | what a drag of one of them writes |
//! | `put` | glyphs typed and dragged into the open background |
//! | `foot` | the foot of the tab |
//! | `alone` | the preview in a window of its own |
//! | `features` | the features the lines are set with, and their menu |
#![forbid(unsafe_code)]

mod accents;
mod alone;
mod behind;
mod camera;
mod change;
mod cloud;
mod curvature;
mod dimensions;
mod drop;
pub mod edit;
#[cfg(test)]
mod edit_tests;
mod editing;
mod faults;
mod features;
pub use features::read_features;
mod foot;
mod gaps;
mod grips;
mod hand;
#[cfg(test)]
mod held_tests;
mod hints;
mod images;
mod input;
mod inside;
mod lean;
mod letters;
mod linked;
pub mod lone;
mod marks;
mod matching;
mod measure;
mod menu;
mod naming;
mod nodes;
mod notes;
mod open;
mod pairs;
mod parts;
pub mod plan;
mod put;
mod squares;
mod standing;
mod stems;
mod strip;
mod typing;
mod widths;

use egui::Rect;
use glyphcraft_kit::engine::model::LayerSide;
use glyphcraft_kit::{Cx, Direction, Fit, Look, Part, PartDef, RowDef, RowState, Tool, Ui, Value, json, size};

use plan::Plan;

pub fn part() -> Box<dyn Part> {
    Box::new(Canvas::default())
}

/// The parts of the canvas that are windows.
pub const PARTS: [PartDef; 1] = [PartDef::new(foot::WINDOW, || Box::new(alone::Alone::default()))];

/// 1.2.6 Set tension: the rows of the keys ⌃⌥1 to ⌃⌥8, which give the selected curves one of the eight steps of Fit Curve.
macro_rules! fit_step {
    ($step:literal) => {
        RowDef::new(concat!("path.fit-step-", $step), |cx| fit_curve(cx, $step)).when(in_tab)
    };
}

fn fit_curve(cx: &Cx<'_>, step: u8) {
    if cx.tool() == Tool::Text {
        return;
    }
    let Some((tab, layer)) = cx.tab().zip(cx.layer()) else { return };
    let Some(glyph) = tab.open_letter().filter(|_| !tab.selection.points.is_empty()) else { return };
    let points = &tab.selection.points;
    cx.run("fitCurve.applyStep", json!({ "glyph": glyph, "layer": layer, "side": cx.side().as_str(), "points": points, "step": step }));
}

/// The menu rows the canvas carries out.
pub const ROWS: [RowDef; 40] = [
    fit_step!(1),
    fit_step!(2),
    fit_step!(3),
    fit_step!(4),
    fit_step!(5),
    fit_step!(6),
    fit_step!(7),
    fit_step!(8),
    RowDef::new("view.zoom-in", |cx| cx.change_tab(|tab| camera::zoom_middle(tab, 1.25))).when(in_tab),
    RowDef::new("view.zoom-out", |cx| cx.change_tab(|tab| camera::zoom_middle(tab, 0.8))).when(in_tab),
    RowDef::new("view.zoom-to-letter", |cx| cx.change_tab(|tab| tab.fit = Some(Fit::Letter))).when(in_tab),
    RowDef::new("view.zoom-to-all-lines", |cx| cx.change_tab(|tab| tab.fit = Some(Fit::AllLines))).when(in_tab),
    RowDef::new(TO_SELECTION, |cx| cx.desk(|_, stand| stand.wish = Some(TO_SELECTION)))
        .when(|cx| if cx.tool() != Tool::Text && cx.tab().is_some_and(|tab| !tab.selection.is_empty()) { RowState::ON } else { RowState::OFF }),
    RowDef::new("edit.add-placeholder", |cx| {
        cx.desk(|desk, stand| {
            if let glyphcraft_kit::Front::Tab(id) = stand.front
                && let Some(tab) = desk.tab_mut(id)
            {
                if stand.tool != Tool::Text {
                    tab.enter_text();
                }
                tab.insert_placeholder();
                stand.tool = Tool::Text;
            }
        });
    })
    .when(|cx| if cx.letter().is_some() { in_tab(cx) } else { RowState::OFF }),
    RowDef::new("view.actual-size", |cx| cx.change_tab(camera::actual_size)).when(in_tab),
    RowDef::new("view.direction.automatic", |cx| turn(cx, Direction::Automatic)).when(|cx| turned(cx, Direction::Automatic)),
    RowDef::new("view.direction.left-to-right", |cx| turn(cx, Direction::LeftToRight)).when(|cx| turned(cx, Direction::LeftToRight)),
    RowDef::new("view.direction.right-to-left", |cx| turn(cx, Direction::RightToLeft)).when(|cx| turned(cx, Direction::RightToLeft)),
    RowDef::new("view.direction.top-to-bottom", |cx| turn(cx, Direction::TopToBottom)).when(|cx| turned(cx, Direction::TopToBottom)),
    RowDef::new(METRICS, |cx| cx.switch(METRICS, !cx.is_on(METRICS))).when(|cx| ticked(cx, METRICS)),
    RowDef::new(CHARACTER_SQUARE, |cx| cx.switch(CHARACTER_SQUARE, !cx.is_on(CHARACTER_SQUARE))).when(|cx| ticked(cx, CHARACTER_SQUARE)),
    RowDef::new(NUMBERS, |cx| cx.switch(NUMBERS, !cx.is_on(NUMBERS))).when(|cx| ticked(cx, NUMBERS)),
    RowDef::new(GUIDES, |cx| cx.switch(GUIDES, !cx.is_on(GUIDES))).when(|cx| ticked(cx, GUIDES)),
    RowDef::new(ANCHORS, |cx| cx.switch(ANCHORS, !cx.is_on(ANCHORS))).when(|cx| ticked(cx, ANCHORS)),
    RowDef::new(SELECTION_BOX, |cx| cx.switch(SELECTION_BOX, !cx.is_on(SELECTION_BOX))).when(|cx| ticked(cx, SELECTION_BOX)),
    RowDef::new(NODE_NUMBERS, |cx| cx.switch(NODE_NUMBERS, !cx.is_on(NODE_NUMBERS))).when(|cx| ticked(cx, NODE_NUMBERS)),
    RowDef::new(IMAGE, |cx| cx.switch(IMAGE, !cx.is_on(IMAGE))).when(|cx| ticked(cx, IMAGE)),
    RowDef::new(NOTES, |cx| cx.switch(NOTES, !cx.is_on(NOTES))).when(|cx| ticked(cx, NOTES)),
    RowDef::new(BACKGROUND, |cx| cx.switch(BACKGROUND, !cx.is_on(BACKGROUND))).when(|cx| ticked(cx, BACKGROUND)),
    RowDef::new(DIRECTION, |cx| cx.switch(DIRECTION, !cx.is_on(DIRECTION))).when(|cx| ticked(cx, DIRECTION)),
    RowDef::new(PIXELS, |cx| cx.switch(PIXELS, !cx.is_on(PIXELS))).when(|cx| ticked(cx, PIXELS)),
    RowDef::new(CURVATURE, |cx| cx.switch(CURVATURE, !cx.is_on(CURVATURE))).when(|cx| ticked(cx, CURVATURE)),
    RowDef::new(COMPATIBILITY, |cx| cx.switch(COMPATIBILITY, !cx.is_on(COMPATIBILITY))).when(|cx| ticked(cx, COMPATIBILITY)),
    RowDef::new(MISTAKES, |cx| cx.switch(MISTAKES, !cx.is_on(MISTAKES))).when(|cx| ticked(cx, MISTAKES)),
    RowDef::new(HINTS, |cx| cx.switch(HINTS, !cx.is_on(HINTS))).when(|cx| ticked(cx, HINTS)),
    RowDef::new(STEMS, |cx| cx.switch(STEMS, !cx.is_on(STEMS))).when(|cx| ticked(cx, STEMS)),
    RowDef::new(COUNTERS, |cx| cx.switch(COUNTERS, !cx.is_on(COUNTERS))).when(|cx| ticked(cx, COUNTERS)),
    RowDef::new(MEASUREMENT_LINE, |cx| cx.switch(MEASUREMENT_LINE, !cx.is_on(MEASUREMENT_LINE))).when(|cx| ticked(cx, MEASUREMENT_LINE)),
    RowDef::new(GROUP_MEMBERS, |cx| cx.switch(GROUP_MEMBERS, !cx.is_on(GROUP_MEMBERS))).when(|cx| ticked(cx, GROUP_MEMBERS)),
    RowDef::new(PREVIEW, |cx| cx.switch(PREVIEW, !cx.is_on(PREVIEW))).when(|cx| ticked(cx, PREVIEW)),
];
const TO_SELECTION: &str = "view.zoom-to-selection";
pub(crate) const METRICS: &str = "view.show-metrics";
/// The square behind a character; on at the start.
pub const CHARACTER_SQUARE: &str = "view.show-character-square";
/// Left side, width and right side under every letter.
pub(crate) const NUMBERS: &str = "view.show-spacing-numbers";
pub(crate) const GUIDES: &str = "view.show-guides";
/// On at the start, like the box around the selection.
pub const ANCHORS: &str = "view.show-anchors";
pub const SELECTION_BOX: &str = "view.show-selection-box";
/// Counts the nodes of each path from its first.
pub(crate) const NODE_NUMBERS: &str = "view.show-node-numbers";
/// On at the start. Off, a picture still shows in a letter without a drawing.
pub const IMAGE: &str = "view.show-image";
pub(crate) const NOTES: &str = "view.show-notes";
pub(crate) const BACKGROUND: &str = "view.show-background";
pub(crate) const DIRECTION: &str = "view.show-path-direction";
pub(crate) const CURVATURE: &str = "view.show-curvature";
pub(crate) const PIXELS: &str = glyphcraft_widgets::pixels::SWITCH;
pub(crate) const COMPATIBILITY: &str = "view.show-master-compatibility";
pub(crate) const MISTAKES: &str = "view.show-mistakes";
pub(crate) const HINTS: &str = "view.show-hints";
pub(crate) const STEMS: &str = "view.show-stems";
pub(crate) const COUNTERS: &str = "view.show-counters";
pub(crate) const MEASUREMENT_LINE: &str = "view.show-measurement-line";
pub(crate) const GROUP_MEMBERS: &str = "view.show-group-members";
pub(crate) const PREVIEW: &str = "view.show-preview";
/// The setting that keeps the choice between Upright Box and Slanted Box.
pub(crate) const SLANTED_BOX: &str = "appearance.slantedBox";

/// The direction of the text in the tab in front.
fn turn(cx: &Cx<'_>, way: Direction) {
    cx.change_tab(move |tab| tab.direction = way);
}

fn turned(cx: &Cx<'_>, way: Direction) -> RowState {
    cx.tab().map_or(RowState::OFF, |tab| RowState { enabled: true, checked: Some(tab.direction == way) })
}

fn in_tab(cx: &Cx<'_>) -> RowState {
    if cx.tab().is_some() { RowState::ON } else { RowState::OFF }
}

fn ticked(cx: &Cx<'_>, row: &str) -> RowState {
    RowState { enabled: true, checked: Some(cx.is_on(row)) }
}

#[derive(Default)]
struct Canvas {
    plan: plan::Kept,
    hand: hand::Held,
    /// What the line of the Measure tool crosses.
    measured: glyphcraft_widgets::Asked,
    /// The cuts of the open letter.
    cuts: glyphcraft_widgets::Asked,
    moving: dimensions::Moving,
    /// The accents that fit the selected anchors.
    accents: glyphcraft_widgets::Asked,
    faults: faults::Faults,
    features: features::Shaped,
    level: pairs::Level,
    hints: glyphcraft_widgets::Asked,
    stems: stems::Stems,
    strip: strip::Strip,
    /// The pixels behind the open letter.
    pixels: glyphcraft_widgets::pixels::Pixels,
    /// How the masters of the open letter match.
    matching: glyphcraft_widgets::Asked,
    /// What each guide that shows distances crosses.
    guides: Vec<glyphcraft_widgets::Asked>,
    /// Where the text cursor stood in the last frame, to follow it when it moves.
    caret: Option<(glyphcraft_kit::TabId, glyphcraft_kit::Caret)>,
    /// The component that is open, and how many glyphs use it.
    uses: Option<(String, usize)>,
    /// The open letter of the last frame.
    open: Option<(glyphcraft_kit::TabId, glyphcraft_kit::Place)>,
    /// The letter whose mask was open in the last frame.
    mask: Option<(glyphcraft_kit::TabId, String)>,
    /// The drawing the selection was last seen in.
    chosen: Option<open::Drawing>,
    /// Where the open letter stood in the window in the last frame.
    stood: Option<Stood>,
    /// The lines of the last frame.
    before: std::sync::Weak<Plan>,
    /// The press that is down moves the page.
    pans: bool,
    /// Where the open component stood in its letter before the press.
    stays: Option<kurbo::Affine>,
    /// The pass whose keys and clicks were taken: the dock may draw the page several times in one.
    taken: Option<u64>,
    /// What a drag of the guide under the pointer would do.
    grip: Option<grips::Grip>,
    /// The handle under the pointer, or the one that is dragged.
    handle: Option<glyphcraft_widgets::gripped::Handle>,
    /// The linked guide and the letter before a drag.
    linked: linked::Before,
    /// The panel that lay over the page in the last frame.
    cover: Option<(Option<Rect>, f32)>,
    /// The room between the rows of the last frame.
    apart: Option<f64>,
    /// How the lines lay in the window the last time no button was down.
    spans: Option<camera::Span>,
    /// Whether the last frame had lines or columns.
    flow: Option<(glyphcraft_kit::TabId, plan::Flow)>,
    /// The numbers under the gaps, with the Text tool.
    gaps: gaps::Gaps,
    /// Whether Slanted Box is chosen.
    slanted: glyphcraft_widgets::Asked,
}

/// The open letter on the screen: its master, and its origin from the upper left of the page.
struct Stood {
    at: (glyphcraft_kit::TabId, glyphcraft_kit::Place),
    master: String,
    origin: (f64, f64),
}

/// What the parts of the canvas draw with.
pub(crate) struct Page<'a> {
    pub cx: &'a Cx<'a>,
    pub plan: &'a Plan,
    pub camera: glyphcraft_kit::state::Camera,
    pub room: Rect,
    pub look: Look,
    /// Where the open component stays while a drag goes on.
    pub stays: Option<kurbo::Affine>,
    /// The kerning of the font.
    pub kerning: Option<&'a glyphcraft_spacing::kerning::KernIndex>,
    /// What stands under the gaps of the text.
    pub gaps: Option<&'a gaps::Out>,
    /// The box of an italic letter leans, instead of standing upright between dashed guides.
    pub slanted: bool,
}

/// Whether the keyboard belongs to this widget. `Response::has_focus` is also false while another window is in front.
pub(crate) fn has_keys(response: &egui::Response) -> bool {
    response.ctx.memory(|memory| memory.has_focus(response.id))
}

/// Says that a field on the page holds a text for `glyph` while it has the keys: one that goes with its glyph is told of then. Call
/// [`glyphcraft_kit::give`] when its text is entered or given up.
pub(crate) fn holds_for(field: &egui::Response, glyph: &str) {
    if has_keys(field) {
        glyphcraft_kit::hold(glyphcraft_kit::Held::For(glyph.to_owned()));
    }
}

/// Whether the pointer drags something. Not yet at the press: a number or a mark that is taken away then can't be clicked.
pub(crate) fn drags(ui: &egui::Ui) -> bool {
    ui.input(|input| input.pointer.any_down() && input.pointer.is_decidedly_dragging())
}

impl Page<'_> {
    /// The layer of the open letter that is worked on, and its side.
    pub fn drawing(&self, letter: &plan::Letter) -> (String, LayerSide) {
        (self.cx.layer().unwrap_or(&letter.master).to_owned(), self.cx.side())
    }
}

/// `params` of a command or query about one side of a layer.
pub(crate) fn sided(mut params: Value, side: LayerSide) -> Value {
    if let Some(map) = params.as_object_mut().filter(|_| !side.is_outline()) {
        map.insert("side".to_owned(), side.as_str().into());
    }
    params
}

/// Opens the dialog for the size of a shape after a click with Rectangle or Ellipse.
fn size_of_shape(cx: &Cx<'_>, hand: &hand::Held) {
    let Some(mut asked) = hand.borrow_mut().asks.take() else { return };
    let command = match asked.get("command").and_then(|command| command.as_str()) {
        Some("path.addEllipse") => "path.addEllipse",
        Some("path.addRectangle") => "path.addRectangle",
        _ => return,
    };
    let params = asked.get_mut("params").map(std::mem::take).unwrap_or_default();
    cx.desk(move |_, stand| stand.shape = Some(glyphcraft_kit::state::NewShape { command, params }));
    cx.open("23.1.3");
}

/// Tells the tab what the features made of the letters one works at, and opens a ligature rather than one of its parts.
fn see(cx: &Cx<'_>, tab: &glyphcraft_kit::state::Tab, plan: &Plan, uses: &mut Option<(String, usize)>) {
    let inside = tab.inside().last().map(|inside| &inside.glyph);
    if uses.as_ref().map(|(name, _)| name) != inside {
        *uses = inside.zip(cx.font()).map(|(name, font)| (name.clone(), glyphcraft_widgets::shape_menu::all_users(font, name).len()));
    }
    if let Some(font) = cx.font().filter(|font| tab.undone(|name| font.glyph(name).is_some())) {
        let names: std::collections::HashSet<String> = font.glyphs.iter().map(|glyph| glyph.name.to_string()).collect();
        cx.change_tab(move |tab| tab.drop_undone(|name| names.contains(name)));
    }
    let open = tab.open_place();
    let first = open.and_then(|open| Some(glyphcraft_kit::Place { letter: plan.letter(open)?.1.part_of?, ..open }));
    if let Some(first) = first {
        cx.change_tab(move |tab| tab.open_at(first));
    }
    let glyphcraft_kit::Caret { line, at } = tab.caret();
    let beside = [at.checked_sub(1), Some(at)].into_iter().flatten().map(|letter| glyphcraft_kit::Place { line, letter });
    let stands = |place: Option<glyphcraft_kit::Place>| Some(plan.letter(place?)?.1.stands());
    let before = at.checked_sub(1).map(|letter| glyphcraft_kit::Place { line, letter });
    let shown = glyphcraft_kit::state::Shown {
        stands: stands(open.or_else(|| tab.letter_at_cursor())) == Some(true),
        pair_stands: [stands(before), stands(Some(glyphcraft_kit::Place { line, letter: at }))],
        letters: plan.shown(tab, open.into_iter().chain(beside)),
        right_to_left: plan.reads_left(line, at),
        columns: plan.flow.columns(),
        behind: open.and_then(|open| Some((open, plan.behind_ligature(open)?))),
        uses: uses.clone(),
        large: tab.shown.large,
    };
    if tab.shown != shown {
        cx.change_tab(move |tab| tab.shown = shown);
    }
}

impl Part for Canvas {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let (Some(tab), Some(doc)) = (cx.tab(), cx.doc()) else { return };
        let all = ui.max_rect();
        let (rest, foot) = all.split_top_bottom_at_y(all.bottom() - size::foot());
        let strip = if cx.is_on(PREVIEW) && !cx.stand.preview_out { self.strip.height(rest.height()) } else { 0.0 };
        let (room, strip) = rest.split_top_bottom_at_y(rest.bottom() - strip);
        let compiled = self.features.of_tab(ui, cx);
        // From the press to the release the open letter stays where it is: an accent stands by its own anchor, and would
        // move away under the pointer that moves that anchor.
        let held = !cx.types_line()
            && tab.open_place().is_some()
            && ui.input(|input| {
                let arrows = [egui::Key::ArrowLeft, egui::Key::ArrowRight, egui::Key::ArrowUp, egui::Key::ArrowDown];
                input.pointer.primary_down() || input.pointer.primary_released() || arrows.iter().any(|key| input.key_down(*key))
            });
        // While numbers stand under the lines, these are far enough apart for them, at any zoom.
        let numbers = cx.is_on(NUMBERS).then_some(plan::NUMBERS_ROOM);
        let numbers = numbers.into_iter().chain(cx.types_line().then(|| gaps::needs(cx, tab))).reduce(f64::max);
        let under = |scale: f64| numbers.filter(|_| scale > 0.0).map_or(0.0, |room| room / scale);
        let extent = (f64::from(room.width()), f64::from(room.height()));
        // A letter of a column that lies on its side stands up while it is drawn.
        let upright = tab.open_place().filter(|_| !cx.types_line());
        let before = self.plan.last();
        let reach = |glyph: &str, master: &str| {
            let path = cx.letters.outline(doc, glyph, master).filter(|path| !path.elements().is_empty())?;
            let bounds = kurbo::Shape::bounding_box(&*path);
            Some((bounds.y0, bounds.y1))
        };
        let apart = under(tab.camera.map_or(1.0, |camera| camera.scale));
        let mut plan = self.plan.of((doc, &reach), tab, (extent, apart), upright, compiled.as_ref(), held);
        see(cx, tab, &plan, &mut self.uses);
        // Turned between lines and columns, the page is another one: the letter or the lines are brought into the window.
        let turned = self.flow.replace((tab.id, plan.flow)).is_some_and(|(id, flow)| id == tab.id && flow != plan.flow);
        let fit = tab.fit.or_else(|| turned.then(|| if upright.is_some() { Fit::Letter } else { Fit::AllLines }));
        let cover = glyphcraft_kit::cx::cover(ui);
        // The window draws the floating control bar over the foot of this room.
        glyphcraft_kit::cx::set_canvas_room(ui, room);
        let floor = glyphcraft_kit::cx::floor(ui);
        let covered = camera::covered(room, cover, floor);
        let [left, right, hidden] = covered;
        // What no panel covers: only that counts for what is fitted, centered or scrolled into view.
        let free = Rect::from_x_y_ranges(room.left() + left as f32..=room.right() - right as f32, room.top()..=room.bottom() - hidden as f32);
        if let Some(fit) = fit.filter(|_| numbers.is_some()) {
            // Once more with the room that belongs to the zoom found.
            let scale = camera::fitted(tab, &plan, cx.font(), fit, free).scale;
            plan = self.plan.of((doc, &reach), tab, (extent, under(scale)), upright, compiled.as_ref(), held);
        }
        let mut camera = match (fit, tab.camera) {
            (Some(fit), _) => camera::fitted(tab, &plan, cx.font(), fit, free),
            (None, Some(before)) => {
                let large = camera::large(Some(tab), &plan, cx.font(), &before);
                if plan.flow.columns() {
                    // Columns stand beside the panel, and go back when it closes.
                    let across = Rect::from_min_size(free.min, egui::vec2(free.height().max(1.0), free.width().max(1.0)));
                    plan.flow.canvas_camera(camera::moved_in(plan.flow.plan_camera(before.beside_panels()), large, across))
                } else {
                    let whole = glyphcraft_kit::state::Camera { covered: [0.0; 2], under: 0.0, ..before };
                    glyphcraft_kit::state::Camera { covered: [left, right], under: hidden, ..camera::moved_in(whole, large, room) }.beside_panels()
                }
            }
            (None, None) => camera::beginning(&plan, free),
        };
        if cx.tool() != Tool::Text && tab.placeholders_wait() {
            cx.change_tab(glyphcraft_kit::state::Tab::fill_placeholders);
        }
        // As it looks at the plan, and only at the part beside an open panel: `x` along the lines, `y` across them.
        let mut seen = plan.flow.plan_camera(camera);
        // The row in the middle of the window stays where it is when the room between the rows changes.
        let spread = self.apart.replace(apart).is_some_and(|last| last.to_bits() != apart.to_bits());
        if spread && fit.is_none() && !tab.came_back && seen.y != 0.0 {
            let middle = seen.y + seen.room[1] / 2.0 / seen.scale;
            let at = before.rows.iter().position(|row| row.bottom >= middle);
            if let Some((old, new)) = at.and_then(|at| before.rows.get(at).zip(plan.rows.get(at))) {
                seen.y += new.top - old.top;
            }
        }
        let caret = cx.types_line().then(|| (tab.id, tab.caret()));
        if let Some((x, row)) = plan.caret(tab.caret().line, tab.caret().at).filter(|_| fit.is_none() && caret.is_some() && caret != self.caret) {
            // With the numbers under the gap.
            let below = numbers.unwrap_or(0.0).min(gaps::needs(cx, tab)) / 2.0 / camera.scale;
            // With what stands over the line: `showing` leaves half the margin itself.
            let over = (plan::HEADING - plan::MARGIN / 2.0) / camera.scale;
            // It stands above a column, and beside nothing.
            let (before_it, above) = if plan.flow.columns() { (over, 0.0) } else { (0.0, over) };
            seen = camera::showing(seen, (x - before_it, row.head - above, x, row.bottom + below));
            // Who types sees the start of the line again as soon as there is room for it.
            if self.before.upgrade().is_none_or(|before| !std::sync::Arc::ptr_eq(&before, &plan)) {
                seen = camera::at_start(seen, x);
            }
        }
        // A panel or the control bar that came to lie over the letter in hand, or over the cursor.
        let foot_covered = (hidden > 0.0).then(|| Rect::from_x_y_ranges(room.x_range(), room.bottom() - hidden as f32..=room.bottom()));
        if self.cover.replace((cover, floor)).is_some_and(|before| before != (cover, floor)) && fit.is_none() {
            let letter = tab.open_place().filter(|_| caret.is_none()).and_then(|place| plan.letter(place));
            let cursor = caret.and_then(|(_, at)| plan.caret(at.line, at.at));
            let place = letter
                .map(|(row, letter)| (letter.left(), row.head, letter.left() + letter.advance, row.deep))
                .or(cursor.map(|(x, row)| (x, row.head, x, row.bottom)));
            if let Some(place) = place {
                let whole = Page {
                    cx,
                    plan: &plan,
                    camera: plan.flow.canvas_camera(seen).with_covered(covered),
                    room,
                    look: Look::of(ui),
                    stays: None,
                    kerning: None,
                    gaps: None,
                    slanted: false,
                };
                let area = whole.area((place.0, place.1), (place.2, place.3));
                if cover.into_iter().chain(foot_covered).any(|over| area.intersects(over)) {
                    seen = camera::showing(seen, place);
                }
            }
        }
        // A letter that was put into the line, not clicked in it, can stand outside the window.
        let open = tab.open_place().map(|place| (tab.id, place));
        let other_lines = self.before.upgrade().is_none_or(|before| !std::sync::Arc::ptr_eq(&before, &plan));
        if caret.is_none()
            && fit.is_none()
            && open != self.open
            && other_lines
            && self.open.is_some_and(|(id, _)| id == tab.id)
            && let Some((row, letter)) = open.and_then(|(_, place)| plan.letter(place))
        {
            seen = camera::showing(seen, (letter.left(), row.head, letter.left() + letter.advance, row.deep));
        }
        // A change of the font can give the lines another room. The open letter stays where it is, except at the beginning of the
        // page, where what stands over the first line needs that room.
        let stays = open.filter(|_| fit.is_none() && !tab.came_back && !spread && open == self.open).map(|(_, place)| place);
        if let Some(((old_row, old), (row, new))) = stays.and_then(|place| before.letter(place).zip(plan.letter(place)))
            && (old_row.scale, &old.master) == (row.scale, &new.master)
            && (seen.y != 0.0 || camera::large(Some(tab), &plan, cx.font(), &plan.flow.canvas_camera(seen)))
        {
            seen.y += new.baseline - old.baseline;
        }
        // A line scrolled along goes back to its start when it has come to fit: by another size or zoom, a wider window, or
        // letters taken out. While a button is down, nothing moves.
        if fit.is_none() && !ui.input(|input| input.pointer.any_down()) {
            let now = camera::Span::of(tab.id, &plan, &seen);
            if let Some(before) = self.spans.replace(now)
                && now.made_room(&before)
            {
                seen = now.from_start(seen);
            }
        }
        camera = plan.flow.canvas_camera(seen).with_covered(covered);
        // Another master gives the letters before it other widths, and so does a letter put in beside it. The open letter
        // stays where it is, the others move.
        let letter = open.and_then(|(_, place)| plan.letter(place)).map(|(_, letter)| letter);
        if fit.is_none()
            && let Some((stood, letter)) = self.stood.as_ref().zip(letter)
            && (Some(stood.at) == open && stood.master != letter.master || tab.holds_open && stood.at.0 == tab.id)
        {
            let (x, y) = plan.flow.to_canvas(letter.origin().0, letter.origin().1);
            camera.x = x - stood.origin.0 / camera.scale;
            camera.y = y - stood.origin.1 / camera.scale;
        }
        self.gaps.stay(cx, &plan, &mut camera);
        self.stood = open.zip(letter).map(|(at, letter)| {
            let (x, y) = plan.flow.to_canvas(letter.origin().0, letter.origin().1);
            let origin = ((x - camera.x) * camera.scale, (y - camera.y) * camera.scale);
            Stood { at, master: letter.master.clone(), origin }
        });
        self.open = open;
        self.before = std::sync::Arc::downgrade(&plan);
        self.caret = caret;
        let chosen = self.slanted.get_of_app(ui, cx, "settings.get", &json!({ "id": SLANTED_BOX }));
        let slanted = chosen.is_some_and(|setting| setting["value"] == true);
        let mut page = Page { cx, plan: &plan, camera, room, look: Look::of(ui), stays: None, kerning: self.plan.kerning(), gaps: None, slanted };
        // The same for a component that its anchors place in the letter.
        if held {
            page.stays = self.stays;
        } else {
            self.stays = page.worked().and_then(|worked| worked.way).map(|way| way.place());
        }
        inside::keep(&page, &self.hand, &mut self.mask);
        if !held {
            open::keep_selected(&page, &mut self.chosen);
        }
        let large = page.large();
        if tab.shown.large != large {
            cx.change_tab(move |tab| tab.shown.large = large);
        }
        if cx.stand.wish == Some(TO_SELECTION) {
            let to = open::selected_place(&page).and_then(|frame| camera::framed(&page, frame));
            cx.desk(move |desk, stand| {
                stand.wish = None;
                if let (glyphcraft_kit::Front::Tab(id), Some(to)) = (stand.front, to)
                    && let Some(tab) = desk.tab_mut(id)
                {
                    tab.camera = Some(to);
                }
            });
        }
        let response = ui.interact(room, ui.scope_id().with("canvas"), egui::Sense::click_and_drag());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Canvas, true, glyphcraft_kit::t("Canvas")));
        if has_keys(&response) {
            // A menu that closes gives the keyboard back to what it was opened on; the tools take keys only while nothing has it.
            response.surrender_focus();
        }
        let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(room).id_salt("lines"));
        inner.set_clip_rect(room.intersect(ui.clip_rect()));
        self.pans = input::pans(ui, &response, cx.tool(), self.pans);
        input::cursor(ui, &response, cx.tool(), self.pans);
        let bare = input::space(ui, cx.tool(), self.pans);
        if let Some(tint) = editing::ground(&page) {
            inner.painter().rect_filled(room, 0.0, tint);
        }
        let out = self.gaps.find(&inner, &page);
        page.gaps = Some(&out);
        letters::paint(&inner, &page, bare);
        pairs::members(&inner, &page);
        self.level.show(&mut inner, &page);
        letters::edge(&inner, &page);
        let mut typing = false;
        if !bare {
            matching::paint(&inner, &page, &self.matching);
            cloud::paint(&inner, &page, &self.accents);
            let selected = self.hand.borrow().image_selected(tab);
            if let Some(place) = cx.stand.width_point_made
                && let Some(glyph) = tab.open_letter().map(str::to_owned)
            {
                let hand = self.hand.clone();
                cx.work(move |session, desk, stand| {
                    stand.width_point_made = None;
                    stand.width_point = Some(place);
                    if let glyphcraft_kit::Front::Tab(id) = stand.front
                        && let Some(tab) = desk.tab_mut(id)
                    {
                        tab.selection = Default::default();
                    }
                    hand.borrow_mut().take_width_point(session, &glyph, place);
                    None
                });
            }
            let width = self.hand.borrow().width_point(tab);
            if cx.stand.width_point != width {
                cx.desk(move |_, stand| stand.width_point = width);
            }
            // A picture that was selected before lets go only now.
            let taken = selected && !cx.stand.picture;
            if cx.stand.adjustment.is_some() && (taken || !tab.selection.is_empty() || response.clicked()) {
                cx.desk(|_, stand| stand.adjustment = None);
            }
            if cx.stand.picture != selected {
                cx.desk(move |_, stand| stand.picture = selected);
            }
            images::paint(&inner, &page, selected);
            squares::paint(&inner, &page);
            let pixels = (&mut self.pixels, self.strip.styled.grid);
            open::paint(&inner, &page, &self.hand.borrow(), &self.hints, &self.linked, pixels);
            typing = notes::write(&mut inner, &page, &self.hand) | naming::show(&mut inner, &page, &self.hand) | self.stems.show(&mut inner, &page);
            self.faults.show(&mut inner, &page, &self.hand);
            standing::show(&mut inner, &page, self.hand.borrow().cut_locked.as_ref());
            measure::guides(&inner, &page, &mut self.guides);
            dimensions::marks(&inner, &page, &self.cuts);
            dimensions::moves(&inner, &page, &mut self.moving, &self.hand.borrow().overlays);
            measure::paint(&inner, &page, &self.measured, &self.hand.borrow().overlays);
        }
        if let Some(frame) = input::zoom_frame(ui, &page).filter(|_| response.dragged() && !self.pans) {
            inner.painter().rect(frame, 0.0, page.look.hand.gamma_multiply(0.08), egui::Stroke::new(1.0, page.look.hand), egui::StrokeKind::Middle);
        }
        let takes = self.taken.replace(ui.ctx().cumulative_pass_nr()) != Some(ui.ctx().cumulative_pass_nr());
        typing |= self.gaps.busy();
        self.gaps.show(&mut inner, &page, &out, takes && glyphcraft_kit::controls::fresh(ui));
        typing |= self.gaps.busy();
        if takes {
            drop::take(ui, &page);
            input::take(&inner, &response, &page, &self.hand, typing, self.pans);
            size_of_shape(cx, &self.hand);
        }
        typing::changed(&inner, &page);
        grips::show(&inner, &page, response.hovered() || response.is_pointer_button_down_on(), &mut self.grip);
        grips::tell(&inner, &page, response.hovered(), &self.hand.borrow().overlays, &mut self.handle);
        drop::paint(&inner, &page);
        put::cursor(&inner, &page);
        put::dragged(&inner, &page);
        menu::show(ui, &response, &page, &self.hand);
        editing::follow_alone(&page);
        editing::show(ui, &page);
        letters::heading(ui, &page);
        if let Some(compiled) = &compiled {
            letters::waiting(ui, &page, compiled);
        }
        if strip.is_positive() {
            self.strip.show(ui, strip, &page, tab, false);
        }
        let foot = Rect::from_min_max(foot.min, all.max);
        glyphcraft_kit::theme::as_window(ui, foot, |ui| {
            foot::show(ui, foot, &Page { look: Look::of(ui), ..page }, &mut self.features, &mut self.strip.styled)
        });
        let before = tab.camera;
        if before != Some(camera) || fit.is_some() || tab.came_back || tab.holds_open {
            // What a click did to the camera in this frame counts more.
            cx.change_tab(move |tab| {
                if tab.camera == before {
                    tab.camera = Some(camera);
                }
                if tab.fit == fit {
                    tab.fit = None;
                }
                tab.came_back = false;
                tab.holds_open = false;
            });
        }
    }
}
