//! The frame of every dialog and every question: title bar, distances, buttons, height. Nothing else calls craft's dialog.
//!
//! A dialog is a window of the system with only its close button. A question has no title bar: it hangs under the title bar of
//! the window it is about, its first line in bold. Both are as high as their content, and never higher than the screen.

use std::sync::Arc;

use craft::host::target::WindowChrome;
use craft::theme::{CustomVariant, States, Tokens, Variant, VariantLook, variant::Tone};
use craft::ui::buttons::Button as CraftButton;
use craft::ui::buttons::button::ButtonStyleKey;
use craft::ui::contract::overlay::{FloatPlace, Place};
use craft::ui::contract::{Bind, BodyCx, LeastWidth, Overlay, Props as _, Show as _, ShowContainer as _, SizeLimits};
use craft::ui::dialog::Dialog as CraftDialog;
use craft::ui::runtime::env::Env;
use craft::ui::runtime::measure;
use craft::ui::runtime::overlay::CloseReason;
use craft::ui::runtime::windows::WindowSpec;
use craft::ui::sections::{DialogRole, FooterButton};
use egui::{Align2, Context, Frame, Key, Margin, Rect, ScrollArea, Style, Ui, UiBuilder, ViewportCommand, pos2, vec2};
use glyphcraft_kit::Room;
use glyphcraft_kit::dialog::{Button, Dialog, GROUPS, Given, ROWS, Role, passed_on};

/// What the title bar of a dialog and the bars of the system take of the height of the screen.
const BARS: f32 = 100.0;
/// What a dialog has above and under its content, its buttons included.
const AROUND: f32 = 90.0;
/// What the bold line of a question takes more.
const ASKED: f32 = 34.0;
/// The height of a screen the system doesn't tell.
const SCREEN: f32 = 800.0;
/// How many frames a new window is told which buttons its title bar has: the first can come before the window is there.
const TOLD: u64 = 3;

/// The content. The body is `None` while it is only measured.
pub(crate) type Body<'a> = dyn FnMut(&mut Ui, Option<&mut BodyCx<'_>>) + 'a;

/// What a person did with a dialog in this frame.
pub(crate) struct Shown {
    /// The place of the button that was pressed among those given.
    pub picked: Option<usize>,
    pub closed: Option<CloseReason>,
}

/// What the frame remembers of a dialog while it is open.
#[derive(Clone, Default)]
struct Open {
    /// The frame it was last shown in.
    frame: u64,
    /// The height it asked the system for last.
    grown: f32,
    /// How high its content is.
    high: f32,
    /// What its content is drawn with, to measure it from outside.
    style: Option<Arc<Style>>,
}

fn loses_look(tokens: &Tokens) -> VariantLook {
    let mut look = Variant::SECONDARY.resolve(tokens);
    let red = Tone::Bad.ink(tokens);
    look.text = States { rest: red, hover: red, pressed: red, ..look.text };
    look
}

/// The look of the button that loses something.
const LOSES: Variant = Variant::Custom(CustomVariant::new::<ButtonStyleKey>("glyphcraft.loses", loses_look));

/// Shows a dialog that a part or the shell opens by itself.
pub(crate) fn given(ui: &mut Ui, dialog: &Dialog, body: &mut dyn FnMut(&mut Ui)) -> Given {
    let shown = show(ui, dialog, &mut |_| {}, &mut |ui, _| body(ui));
    match shown.picked {
        Some(at) => Given::Button(at),
        None if shown.closed.is_some() => Given::Closed,
        None => Given::Nothing,
    }
}

/// Shows a dialog for one frame. `options` stands at the left in the row of its buttons.
pub(crate) fn show(ui: &mut Ui, dialog: &Dialog, options: &mut dyn FnMut(&mut Ui), body: &mut Body<'_>) -> Shown {
    // By its key: craft counts dialogs, and one that follows another would get the window and the size of that one.
    ui.push_id(("dialog", dialog.key), |ui| framed(ui, dialog, options, body)).inner
}

/// The height of the screen this window is on, without the bars of the system.
fn screen(ctx: &Context) -> f32 {
    let screen = ctx.input(|input| input.viewport().monitor_size).map_or(SCREEN, |size| size.y);
    (screen - BARS).max(BARS)
}

fn framed(ui: &mut Ui, dialog: &Dialog, options: &mut dyn FnMut(&mut Ui), body: &mut Body<'_>) -> Shown {
    let ctx = ui.ctx().clone();
    let (opener, now, id) = (ctx.viewport_id(), ctx.cumulative_pass_nr(), ui.scope_id());
    let mut kept = ctx.data(|data| data.get_temp::<Open>(id)).filter(|kept| kept.frame.saturating_add(1) >= now);
    if kept.is_none() && dialog.question {
        to_front(&ctx);
    }
    let first = kept.is_none();
    let mut state = kept.take().unwrap_or_default();
    state.frame = now;

    let title_bar = Env::of(ui).tokens.tokens().size.bar.title;
    let highest = if dialog.question { ctx.content_rect().height() - title_bar - GROUPS } else { screen(&ctx) };
    let room = highest - if dialog.question { AROUND + ASKED } else { AROUND };
    let (width, most) = match dialog.room {
        Room::Size([width, height]) => (width, height.min(room)),
        Room::Wide(width) => (width, room),
    };
    let most = most.max(0.0);
    // craft measures again only when it sees a change, which a list that fills its room doesn't show.
    let needs = state.style.clone().filter(|_| matches!(dialog.room, Room::Size(_))).map(|style| {
        measure::run(&ctx, || {
            let place = Rect::from_min_size(ui.max_rect().min, vec2(width, most));
            let mut inner = ui.new_child(UiBuilder::new().max_rect(place).sizing_pass().invisible().id_salt("needs"));
            inner.set_style(style);
            inner.set_width(width);
            unseen(&ctx, || body(&mut inner, None));
            inner.min_rect().height()
        })
    });

    // Without a state of its own the dialog would remember that it was closed, and not open a second time.
    let mut open = true;
    let mut lost = None;
    let shown = CraftDialog::new(dialog.title.clone()).opened(Bind::bound(&mut open));
    let shown = if dialog.question {
        let under = pos2(ctx.content_rect().center().x, ctx.content_rect().top() + title_bar);
        let place = Place::Float(FloatPlace::corner_at(under, Align2::CENTER_TOP));
        shown.title_rule(false).closable(false).overlay(|overlay| overlay.place(place))
    } else {
        let limits = |overlay: Overlay| {
            let most = SizeLimits { max: Some(vec2(SizeLimits::BOUND, highest)), ..overlay.size_limits };
            overlay.size_limits(most).window_from_content()
        };
        let shown = shown.resizable(matches!(dialog.room, Room::Size(_))).overlay(limits);
        // Filling the window leaves the title to the system, and takes the distance to the edges away, which `roomy` gives back.
        shown.fills_os_window().roomy(false).viewport_with(WindowSpec::dialog().chrome(WindowChrome::Native))
    };
    let (losing, footer): (Vec<_>, Vec<_>) = dialog.buttons.iter().enumerate().partition(|(_, button)| button.role == Role::Loses);
    let places: Vec<usize> = footer.iter().map(|(at, _)| *at).collect();
    let returns = footer.iter().any(|(_, button)| button.role == Role::Action && button.ready);
    let shown = if dialog.buttons.is_empty() {
        shown
    } else {
        shown.buttons(footer.into_iter().map(|(_, button)| at_foot(button))).close_on_enter(returns).footer(|ui, foot| {
            for (at, button) in &losing {
                let look = CraftButton::new(button.words.clone()).variant(LOSES).enabled(button.ready).least_width(LeastWidth::DialogButton);
                if look.show(ui).clicked() {
                    lost = Some(*at);
                    foot.request_close_as(CloseReason::Activated);
                }
            }
            options(ui);
        })
    };
    let _ = passed_on(&ctx);
    let shown = shown.show(ui, |ui, inner| {
        let measuring = measure::active(ui.ctx());
        let apart = ui.ctx().viewport_id() != opener;
        if apart && !measuring && ui.ctx().cumulative_pass_nr() < TOLD {
            ui.ctx().send_viewport_cmd(ViewportCommand::EnableButtons { close: true, minimized: false, maximize: false });
        }
        let under = GROUPS - Env::of(ui).tokens.tokens().space.gap.section;
        // craft puts the content right under the bold line of a question.
        let over = if dialog.question { ROWS } else { 0.0 };
        Frame::new().inner_margin(Margin { top: over as i8, bottom: under.max(0.0) as i8, ..Margin::ZERO }).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = ROWS;
            if measuring {
                ui.set_width(width);
                if matches!(dialog.room, Room::Size(_)) {
                    ui.set_max_height(most);
                }
                let ctx = ui.ctx().clone();
                unseen(&ctx, || body(ui, Some(inner)));
                return;
            }
            // craft gives the body a height without an end; the window shows what lies in the clip.
            let given = match needs {
                // What hangs in its window has the height it needs: no window of its own grows with it.
                Some(needs) if !apart => needs.min(most),
                _ => ui.available_height().min(ui.clip_rect().bottom() - under - ui.cursor().top()).max(0.0),
            };
            match dialog.room {
                Room::Size(_) if apart => {}
                _ => ui.set_width(width),
            }
            let full = apart && ui.ctx().content_rect().height() > highest - 1.0;
            if full && state.high > given + 1.0 {
                let scrolled = ScrollArea::vertical().max_height(given).auto_shrink([false, true]).show(ui, |ui| body(ui, Some(inner)));
                state.high = scrolled.content_size.y;
            } else {
                match needs {
                    Some(_) if !apart => ui.set_height(given),
                    _ if matches!(dialog.room, Room::Size(_)) => ui.set_max_height(given),
                    _ => {}
                }
                let top = ui.cursor().top();
                body(ui, Some(inner));
                state.high = ui.min_rect().bottom() - top;
            }
            if let Some(needs) = needs.filter(|_| apart) {
                grow(ui, needs, given, highest, &mut state.grown);
            }
            state.style = Some(Arc::clone(ui.style()));
        });
    });
    let key = passed_on(&ctx);
    let action = || dialog.buttons.iter().position(|button| button.role == Role::Action && button.ready).filter(|_| key == Some(Key::Enter));
    let picked = lost.or_else(|| shown.picked.and_then(|at| places.get(at)).copied()).or_else(action);
    let closed = shown.closed.or_else(|| (key == Some(Key::Escape)).then_some(CloseReason::Escape));
    ctx.data_mut(|data| data.insert_temp(id, state));
    // What was measured first is only known now.
    if first {
        ctx.request_repaint();
    }
    Shown { picked, closed }
}

/// Draws what is only measured. It is drawn more than once in a frame, which egui would report in the window as a mistake.
fn unseen(ctx: &Context, draw: impl FnOnce()) {
    let warned = ctx.options_mut(|options| std::mem::replace(&mut options.warn_on_id_clash, false));
    draw();
    ctx.options_mut(|options| options.warn_on_id_clash = warned);
}

fn at_foot(button: &Button) -> FooterButton {
    let role = match button.role {
        Role::Cancel => DialogRole::Cancel,
        Role::Action => DialogRole::Accept,
        Role::Other | Role::Loses => DialogRole::Other,
    };
    FooterButton::new(button.words.clone(), role).enabled(button.ready)
}

/// Brings the window a question hangs in to the front, when another window of the app is in front of it.
fn to_front(ctx: &Context) {
    let (here, any) = ctx.input(|input| {
        let focused = |viewport: &egui::ViewportInfo| viewport.focused == Some(true);
        (focused(input.viewport()), input.raw.viewports.values().any(focused))
    });
    if any && !here {
        ctx.send_viewport_cmd(ViewportCommand::Focus);
    }
}

/// Makes the window of a dialog higher when what it shows came after it had opened and `needs` more than the height it is
/// `given`. Asked once for each height in `grown`, because the system can refuse; a window never gets lower by itself.
fn grow(ui: &Ui, needs: f32, given: f32, highest: f32, grown: &mut f32) {
    if needs <= *grown + 1.0 {
        return;
    }
    *grown = needs;
    if needs > given + 1.0 {
        let window = ui.ctx().content_rect().size();
        let height = (window.y + needs - given).min(highest);
        ui.ctx().send_viewport_cmd(ViewportCommand::InnerSize(vec2(window.x, height)));
    }
}
