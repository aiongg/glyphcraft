//! The document area: a craft `Canvas` over the edit view.
//!
//! It runs every pass (the canvas is never memoized). The canvas folds the wheel, pinch, middle-button pan and its
//! view commands into the view and writes it back to `ViewState::canvas`. Its body paints [`layers::LAYERS`] through
//! the [`camera`], then craft's `ToolHost` runs the active tool ([`ActiveTool`]) on the canvas's pass: the tool gets
//! the background press, hover and keys and paints its feedback over the layers.

pub mod access;
pub mod anchor_editor;
pub mod annotation_editor;
pub mod badges;
pub mod bounding_box;
pub mod camera;
pub mod color;
pub mod compatibility;
pub mod hinting;
pub mod hoi;
pub mod images;
pub mod layers;
pub mod mark_cloud;
pub mod overlays;
pub mod paint;
pub mod reference_font;
pub mod reporters;
pub mod scroll_bars;
pub mod smart;
pub mod text;
pub mod tokens;
pub mod tools;

use craft::behavior::CanvasView;
use craft::behavior::CursorIcon;
use craft::behavior::kurbo::{Affine, Size};
use craft::keymap::Mods;
use craft::ui::canvas::{Canvas, CanvasTool, NavigationOptions, NoTool, ToolHost, ViewTarget, WheelScheme, canvas_space, tool_pass};
use craft::ui::contract::{Bind, ShowContainer as _, Tracked};
use craft::ui::runtime::env::Env;
use craft::ui::runtime::focus::NudgeMods;
use craft::ui::runtime::overlay;
use craft_ext::ui::runtime::access::{listening, report};
use egui::Ui;

use self::camera::Camera;
use self::layers::PaintCx;
use self::tokens::Tokens;
use crate::app::Msg;
use crate::app::models::canvas::CanvasModel;
use crate::app::models::text::TextModel;
use crate::shell::ChromeWords;

/// The View menu's display toggles (`view.show*`, `shell::view`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Display {
    pub nodes: bool,
    pub nodes_in_background: bool,
    pub extra_nodes: bool,
    /// An arrowhead in the middle of every segment (`view.showPathDirection`).
    pub path_direction: bool,
    pub metrics: bool,
    pub metrics_names: bool,
    /// The bands of the alignment zones in Edit (`view.showAlignmentZones`).
    pub alignment_zones: bool,
    pub background: bool,
    pub anchors: bool,
    pub bounding_box: bool,
    pub guides: bool,
    /// The rulers at the top and the left of the canvas of Edit (`view.showRulers`).
    pub rulers: bool,
    pub annotations: bool,
    pub fill_preview: bool,
    pub info: bool,
    /// The edited layer's PostScript hints (`view.showHints`).
    pub hints: bool,
    /// Every source layer of the edited glyph beside it (`view.showMasterCompatibility`).
    pub master_compatibility: bool,
    /// The edited glyph interpolated at the location the previews show, behind the edited layer.
    pub outline_at_location: bool,
    /// View › Show Image: placed images show (a side with no paths and no components shows its image regardless).
    pub image: bool,
    /// Edit › Keep Layer Selection in Sync: another master of a compatible glyph keeps the canvas selection.
    pub keep_layer_selection_in_sync: bool,
    /// Edit › Match When Editing: edits go to every compatible layer (`shell::every_weight`).
    pub match_when_editing: bool,
    /// The edited glyph's own color picture (`canvas::color`); off where the host paints the colors.
    pub color: bool,
    /// The Measurement tool writes the place of every point and the steps between them beside its ruler.
    pub coordinates: bool,
    /// The path of the edited layer that keeps the masters from matching, where its start node or its direction does.
    pub unlike: Option<Unlike>,
}

/// How a path of the edited layer differs from the same path in the other masters; `shape` is its place among the shapes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unlike {
    /// It runs the other way.
    Direction { shape: usize },
    /// It begins elsewhere: in the others at the node `begin` of this one.
    Start { shape: usize, begin: Option<usize> },
}

impl Default for Display {
    fn default() -> Self {
        Display {
            nodes: true,
            nodes_in_background: false,
            extra_nodes: false,
            path_direction: false,
            metrics: true,
            metrics_names: false,
            alignment_zones: true,
            background: true,
            anchors: true,
            bounding_box: false,
            guides: true,
            rulers: false,
            annotations: true,
            fill_preview: true,
            info: true,
            hints: false,
            master_compatibility: false,
            outline_at_location: false,
            image: true,
            keep_layer_selection_in_sync: false,
            match_when_editing: false,
            color: true,
            coordinates: true,
            unlike: None,
        }
    }
}

/// The tool in the canvas's active-tool slot: a craft `CanvasTool` that also hands over the engine commands its
/// gestures made. [`tools::bridge::ToolBridge`] fills the slot.
pub trait ActiveTool: CanvasTool {
    /// The messages the tool's gestures posted since the last call.
    fn take_sent(&mut self) -> Vec<Msg> {
        Vec::new()
    }

    /// The camera of the coming pass, before the host runs the tool: font units to screen points.
    fn set_camera(&mut self, _camera: Camera) {}

    /// The chosen tool's id, before each event the tool posts is handled: some tools take more keys than others.
    fn set_tool(&mut self, _tool: &'static str) {}

    /// Whether the canvas stands in a place, which reads the letters itself ([`CanvasProps::in_place`]).
    fn set_in_place(&mut self, _on: bool) {}

    /// Whether a popover or a menu is open over the window: Escape is its key then.
    fn set_covered(&mut self, _on: bool) {}

    /// Whether Delete is for another part of the window ([`CanvasProps::aside`]).
    fn set_aside(&mut self, _on: bool) {}

    /// Whether Delete or Backspace came to the canvas in the pass it was shown last, for the tool or for another part.
    fn heard_delete(&self) -> bool {
        false
    }

    /// Whether Delete came, new and alone, while it was for another part of the window.
    fn take_delete(&mut self) -> bool {
        false
    }

    /// The pointer's shape over the canvas in the coming pass ([`tools::ToolView::cursor`]).
    fn set_cursor(&mut self, _cursor: CursorIcon) {}

    /// Whether a button of the pointer is down in the coming pass, or comes up in it. When the press is not the
    /// tool's own, something else has the pointer (a ruler a guide is pulled out of), and the tool hears nothing.
    fn set_button_down(&mut self, _down: bool) {}

    /// The keys pressed since the last pass that [`tools::bridge::presses`] gives, first to last. craft hands on one nudge
    /// a pass, and a slow pass has several; Enter, Escape and the deletes come from it without the modifiers of the press.
    fn set_presses(&mut self, _presses: Vec<(glyphcraft_tools::Key, glyphcraft_tools::Modifiers)>) {}

    /// Whether Escape came, since the last call, for what has the pointer instead of the tool. craft gives a key the
    /// canvas has to its tool alone, so the tool hands it on.
    fn take_escape(&mut self) -> bool {
        false
    }

    /// Whether a frame of Crop Picture stands on the canvas in the coming pass: Enter and Escape are for it.
    fn set_cropping(&mut self, _cropping: bool) {}

    /// Whether Enter (`true`) or Escape (`false`) came for that frame, since the last call.
    fn take_crop_end(&mut self) -> Option<bool> {
        None
    }
}

impl ActiveTool for NoTool {}

/// What the document area reads and changes. The canvas is never memoized, so its props may hold the active tool
/// (`dyn`), which panel props may not.
pub struct CanvasProps<'a> {
    /// The canvas view: view state the canvas writes back.
    pub view: &'a mut CanvasView,
    /// The place of the edited glyph in the letter that `view` is of, while it is open there (`ViewState::place`).
    pub placed: Option<Affine>,
    pub model: &'a Tracked<CanvasModel>,
    pub tokens: &'a Tokens,
    pub display: Display,
    /// The background is the side being edited.
    pub edit_background: bool,
    /// The selection and the active tool's overlays.
    pub tools: &'a tools::ToolView,
    /// The edit view's text, laid out around the edited glyph.
    pub text: &'a Tracked<TextModel>,
    /// The Master Compatibility view.
    pub compatibility: &'a Tracked<crate::app::models::compatibility::CompatibilityModel>,
    /// The active-tool slot.
    pub tool: &'a mut dyn ActiveTool,
    /// What the overlay layers paint.
    pub overlays: &'a overlays::OverlayData,
    /// The text note being typed, with its field over the note.
    pub note: &'a mut Option<annotation_editor::NoteEdit>,
    /// The anchor name being typed, with its field at the anchor.
    pub anchor: &'a mut Option<anchor_editor::AnchorEdit>,
    /// The hint layers' model and state.
    pub hinting: hinting::HintPaint<'a>,
    /// The canvas stands in a place of the window with places: it has no scroll bars, and the place reads the letters.
    pub in_place: bool,
    /// Delete is for another part of the window, or for what is open over the canvas.
    pub aside: bool,
    /// Paints what the host shows behind the letters: on the ground, under every layer of the drawing.
    pub under: &'a dyn Fn(&egui::Painter, &Camera),
}

/// The arrows with every combination of modifiers are the tool's, also while nothing in the window has the keyboard: the
/// tools read Cmd, Ctrl and Alt with an arrow as steps, and text mode as the spacing and kerning shortcuts.
const ARROWS: NudgeMods = {
    let mut set = NudgeMods::NONE;
    let mut at = 0u8;
    while at < 16 {
        set = set.with(Mods { cmd: at & 1 != 0, ctrl: at & 2 != 0, alt: at & 4 != 0, shift: at & 8 != 0 });
        at += 1;
    }
    set
};

/// Shows the canvas; what the active tool's gestures posted goes to `sent`. Returns the id that holds the keyboard while
/// the canvas has it.
pub fn show(ui: &mut Ui, props: &mut CanvasProps<'_>, sent: &mut Vec<Msg>) -> egui::Id {
    let words = Env::of(ui).words::<ChromeWords>();
    let paint_words = Env::of(ui).words::<paint::CanvasWords>();
    let overlay_words = Env::of(ui).words::<overlays::OverlayWords>();
    let glyph = props.model.glyph.as_ref();
    // The document is the edited glyph's advance box from the ascender to the descender.
    let document = glyph.map(|g| Size::new(g.width.max(1.0), (g.ascender - g.descender).max(1.0)));
    let top = glyph.map_or(0.0, |g| g.ascender);
    // A tab's view has no rect until the canvas first draws it, and then fits the document; a text of several glyphs
    // is fitted whole after that.
    let fresh = !props.view.rect.is_positive();
    // The view scrolls freely: the document is the edited glyph alone, and the text around it reaches past it.
    let mut navigation = NavigationOptions::default();
    navigation.overscroll = true;
    if props.in_place {
        // The wheel moves the letters here as in the other places: as far, and sideways with Shift. A zoom keeps the point
        // under the pointer, also over a neighbour of the edited letter.
        navigation.zoom_at_pointer_off_document = true;
        navigation.wheel_line = ui.ctx().options(|o| o.input_options.line_scroll_speed);
        if ui.input(|i| i.modifiers.shift_only()) {
            navigation.wheel = WheelScheme::Acrobat;
        }
    }
    let mut canvas = Canvas::new(words.document.clone()).view(Bind::bound(&mut *props.view)).navigation(navigation).body_nudges(ARROWS);
    if let Some(size) = document {
        // In a place the letter stands among others on a paper without an edge: one scrolls as far as with any other tool.
        let target = if props.in_place { ViewTarget::unbounded(size.to_rect()) } else { ViewTarget::new(size) };
        canvas = canvas.document(target);
    }
    let (model, tokens, display, edit_background, tool_view, text, hinting) =
        (props.model, props.tokens, props.display, props.edit_background, props.tools, props.text, props.hinting);
    let (under, placed) = (props.under, props.placed);
    let overlay_data = props.overlays;
    let note = &mut *props.note;
    let anchor = &mut *props.anchor;
    let compatibility = props.compatibility;
    let tool = &mut *props.tool;
    tool.set_in_place(props.in_place);
    tool.set_aside(props.aside);
    // For Escape, which closes a panel that came out of its icon too, before it is the tool's.
    tool.set_covered(!overlay::open_popups(ui.ctx()).is_empty());
    tool.set_cursor(props.tools.cursor);
    tool.set_button_down(ui.input(|i| i.pointer.any_down() || i.pointer.any_released()));
    tool.set_presses(ui.input(|i| tools::bridge::presses(&i.raw.events)));
    let mut reply = None;
    let extent = scroll_bars::extent(document, text::text_rect(text, top, glyph.map_or(0.0, |g| g.descender)), top).filter(|_| !props.in_place);
    let mut scrolled = None;
    let mut shown_by = None;
    let shown = canvas.show(ui, |ui, body| {
        let Some(space) = canvas_space(&Env::of(ui).view()) else { return };
        let painter = ui.painter_at(space.view.rect);
        let camera = Camera::new(space.view, top).placed(placed);
        shown_by = Some(camera);
        let cx = PaintCx {
            painter: &painter,
            rect: space.view.rect,
            camera,
            model,
            tokens,
            display,
            edit_background,
            words: &paint_words,
            tools: tool_view,
            text,
            overlays: overlays::Painted { data: overlay_data, words: &overlay_words },
            hinting,
            compatibility,
        };
        layers::paint(&cx, under);
        if let Some(edit) = note.as_mut() {
            let placed = model.glyph.as_ref().and_then(|g| g.layer.info.annotations.get(edit.index)).map(|a| {
                let at = camera.to_screen(glyphcraft_geom::Point::new(a.x, a.y));
                (at, overlays::annotations::note_rect(a, &camera).width())
            });
            if let Some((at, width)) = placed.filter(|(at, width)| at.x.is_finite() && at.y.is_finite() && width.is_finite()) {
                let room = space.view.rect.right() - at.x;
                annotation_editor::show(ui, annotation_editor::EditorProps { note: edit, at, width, room });
            }
        }
        if let Some(edit) = anchor.as_mut() {
            let at = model.glyph.as_ref().and_then(|g| g.layer.anchors.iter().rfind(|a| a.name == edit.anchor));
            let at = at.map(|a| camera.to_screen(glyphcraft_geom::Point::new(a.x, a.y))).filter(|p| p.x.is_finite() && p.y.is_finite());
            if let Some(at) = at {
                anchor_editor::show(ui, anchor_editor::EditorProps { edit, at });
            }
        }
        tool.set_camera(camera);
        let on_bars =
            extent.is_some_and(|extent| scroll_bars::show(ui, words.scroll_bars.clone(), space.view, space.view.rect, extent, top, &mut scrolled));
        if !on_bars && let Some(pass) = tool_pass(&body.env) {
            reply = Some(ToolHost::new().run(ui, &pass, &mut *tool));
        }
    });
    if let (Some(camera), Some(glyph)) = (shown_by, glyph)
        && listening(&shown.response)
    {
        let words = Env::of(ui).words::<access::AccessWords>();
        let items = access::items(&words, glyph, display, &tool_view.selection, &camera, tokens);
        report(&shown.response, camera.view.rect, access::MAX_ITEMS, items);
    }
    // A secondary press the tool did not take, or the Menu key, opens the context menu (`shell::context_menu`).
    if let Some(at) = reply.as_ref().and_then(|r| r.context) {
        let params = serde_json::json!({ "x": at.at.x, "y": at.at.y, "alt": at.mods.alt });
        sent.push(Msg::Shell(craft::ui::runtime::commands::CommandRef::with_params("contextMenu.open", params)));
    }
    if let Some(view) = reply.and_then(|r| r.view) {
        *props.view = view;
    }
    if fresh
        && props.view.rect.is_positive()
        && let Some(g) = glyph
        && let Some(rect) = text::text_rect(props.text, g.ascender, g.descender)
    {
        crate::shell::view::fit(props.view, rect, top, props.tokens.fit_margin);
    }
    sent.extend(props.tool.take_sent());
    sent.extend(scrolled);
    shown.response.id
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests;
