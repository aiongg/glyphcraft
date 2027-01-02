//! The frame of every dialog and every question: title bar, distances, buttons, height. Nothing else calls craft's dialog.
//!
//! A dialog is a window of the system with only its close button. A question has no title bar: it hangs under the title bar of
//! the window it is about, its first line in bold. Both are as high as their content, and never higher than the screen.

use std::sync::Arc;
use std::time::Duration;

use craft::host::target::WindowChrome;
use craft::theme::{CustomVariant, States, Tokens, Variant, VariantLook, variant::Tone};
use craft::ui::buttons::Button as CraftButton;
use craft::ui::buttons::button::ButtonStyleKey;
use craft::ui::contract::overlay::{FloatPlace, Place};
use craft::ui::contract::{Bind, BodyCx, LeastWidth, Overlay, Props as _, Show as _, ShowContainer as _, SizeLimits};
use craft::ui::dialog::Dialog as CraftDialog;
use craft::ui::runtime::env::Env;
use craft::ui::runtime::measure;
use craft::ui::runtime::memory::SaveKey;
use craft::ui::runtime::overlay::CloseReason;
use craft::ui::runtime::windows::WindowSpec;
use craft::ui::sections::{DialogRole, FooterButton};
use egui::{Align2, Context, Event, Frame, Key, Margin, Rect, ScrollArea, Style, Ui, UiBuilder, ViewportCommand, pos2, vec2};
use glyphcraft_kit::dialog::{Button, Dialog, Given, Labels, Role, groups_apart, passed_on, rows_apart};
use glyphcraft_kit::{Room, Way, handbook, size};

use crate::fit;

/// The window of the filters (23.1.1).
const FILTER: &str = "23.1.1";
/// What the title bar of a dialog and the bars of the system take of the height of the screen.
const BARS: f32 = 100.0;
/// What a dialog has above and under its content, its buttons included.
const AROUND: f32 = 90.0;
/// What the bold line of a question takes more.
const ASKED: f32 = 34.0;
/// The height of a screen the system doesn't tell.
const SCREEN: f32 = 800.0;
/// How often a new window of the filters is looked at before it is left where it is, and how long between two looks.
const LOOKS: u8 = 30;
const LOOK: Duration = Duration::from_millis(30);
/// How many frames a new window is told which buttons its title bar has: the first can come before the window is there.
const TOLD: u64 = 3;
/// How long, in seconds, what a dialog shows stays as low as it became, and since the last key, before its window gets lower:
/// while one types, it doesn't go up and down.
const STILL: f64 = 0.25;
const TYPED: f64 = 0.8;
/// How long, in seconds, the system can take to give a window the height it was asked for. Another height after that was made by
/// hand.
const TAKES: f64 = 0.5;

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
    fit: Fit,
    labels: Labels,
    /// How high its content is.
    high: f32,
    /// What its content is drawn with, to measure it from outside.
    style: Option<Arc<Style>>,
    /// How often a new window of the filters is still looked at, to put it beside the drawing.
    looks: u8,
}

/// How the window of a dialog follows the height of its content.
#[derive(Clone, Copy, Default)]
struct Fit {
    /// The height the window had in the last frame.
    was: f32,
    /// The height a person gave it: it gets no lower than that by itself.
    by_hand: f32,
    /// The height the system was asked for last. It is asked once for each, because it can refuse.
    asked: f32,
    /// When it was asked.
    at: f64,
    /// The height the content needs, and since when.
    needs: f32,
    since: f64,
    /// When the last key was pressed.
    typed: f64,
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
    // It takes no room where it is asked from: the little a scope takes is too much in a window that is full, which the frame
    // then lays out again and again.
    let mut at = ui.new_child(UiBuilder::new().id_salt(("dialog", dialog.key)));
    framed(&mut at, dialog, options, body)
}

/// The height of the screen this window is on, without the bars of the system.
fn screen(ctx: &Context) -> f32 {
    let screen = ctx.input(|input| input.viewport().monitor_size).map_or(SCREEN, |size| size.y);
    (screen - BARS).max(BARS)
}

fn framed(ui: &mut Ui, dialog: &Dialog, options: &mut dyn FnMut(&mut Ui), body: &mut Body<'_>) -> Shown {
    let ctx = ui.ctx().clone();
    // The system shows a window after its first frame. A dialog that opened during that frame would then lie under it.
    if !dialog.question && ctx.cumulative_frame_nr() == 0 {
        ctx.request_repaint();
        return Shown { picked: None, closed: None };
    }
    let (opener, now, id) = (ctx.viewport_id(), ctx.cumulative_pass_nr(), ui.scope_id());
    let mut kept = ctx.data(|data| data.get_temp::<Open>(id)).filter(|kept| kept.frame.saturating_add(1) >= now);
    if kept.is_none() && dialog.question {
        to_front(&ctx);
    }
    let first = kept.is_none();
    let mut state = kept.take().unwrap_or_default();
    let high = state.high;
    state.frame = now;
    if first && dialog.key == FILTER {
        state.looks = LOOKS;
    }

    let labels = state.labels.clone();
    let body = &mut |ui: &mut Ui, inner: Option<&mut BodyCx<'_>>| {
        let ctx = ui.ctx().clone();
        labels.share(&ctx, || body(ui, inner));
    };

    let title_bar = Env::of(ui).tokens.tokens().size.bar.title;
    let highest = if dialog.question { ctx.content_rect().height() - title_bar - groups_apart() } else { screen(&ctx) };
    let room = highest - if dialog.question { AROUND + size::row(ASKED) } else { AROUND };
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
    let shown = CraftDialog::new(dialog.title.shown().to_owned()).opened(Bind::bound(&mut open));
    let shown = if dialog.question {
        // In the middle of what is below the title bar.
        let middle = ctx.content_rect().center() + vec2(0.0, title_bar / 2.0);
        let place = Place::Float(FloatPlace::corner_at(middle, Align2::CENTER_CENTER));
        shown.title_rule(false).closable(false).overlay(|overlay| overlay.place(place))
    } else {
        let limits = |overlay: Overlay| {
            let most = SizeLimits { max: Some(vec2(SizeLimits::BOUND, highest)), ..overlay.size_limits };
            // The body scrolls below: craft keeps the height it measured first, and would scroll one that got lower.
            overlay.size_limits(most).window_from_content().body_scroll(false)
        };
        let shown = shown.resizable(matches!(dialog.room, Room::Size(_))).overlay(limits);
        let shown = if dialog.aside { shown.overlay(Overlay::modeless) } else { shown };
        // A filter changes the letters while it is open: its window opens beside them, and again where it was left.
        let shown = if dialog.key == FILTER {
            let here = ctx.content_rect();
            let way = Way::of(here);
            let beside = way.pos(pos2(here.right() - groups_apart(), here.top() + BARS));
            shown.remember(SaveKey::named("glyphcraft.window_filter")).first_place(beside, way.anchor(Align2::RIGHT_TOP))
        } else {
            shown
        };
        // Filling the window leaves the title to the system, and takes the distance to the edges away, which `roomy` gives back.
        shown.fills_os_window().roomy(false).viewport_with(WindowSpec::dialog().chrome(WindowChrome::Native))
    };
    let (losing, footer): (Vec<_>, Vec<_>) =
        dialog.buttons.iter().enumerate().partition(|(_, button)| matches!(button.role, Role::Loses | Role::Aside));
    let places: Vec<usize> = footer.iter().map(|(at, _)| *at).collect();
    let returns = footer.iter().any(|(_, button)| button.role == Role::Action && button.ready);
    let shown = if dialog.buttons.is_empty() {
        shown
    } else {
        shown.buttons(footer.into_iter().map(|(_, button)| at_foot(button))).close_on_enter(returns).footer(|ui, foot| {
            if let Some(page) = handbook::of(dialog.key)
                && glyphcraft_kit::controls::help_button(ui)
                && let Err(e) = handbook::open(page)
            {
                log::warn!("{e}");
            }
            for (at, button) in &losing {
                let look = CraftButton::new(button.words.shown().to_owned()).enabled(button.ready).least_width(LeastWidth::DialogButton);
                let look = if button.role == Role::Loses { look.variant(LOSES) } else { look };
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
        if apart && !measuring {
            fit::on_screen(ui.ctx());
            // The frame knows a "first place" only for what hangs in a window: its own window is moved there.
            if state.looks > 0 {
                state.looks = if fit::beside(ui.ctx(), opener, groups_apart(), BARS) { 0 } else { state.looks - 1 };
                ui.ctx().request_repaint_after(LOOK);
            }
        }
        if apart && !measuring && ui.ctx().cumulative_pass_nr() < TOLD {
            ui.ctx().send_viewport_cmd(ViewportCommand::EnableButtons { close: true, minimized: false, maximize: false });
        }
        let under = groups_apart() - Env::of(ui).tokens.tokens().space.gap.section;
        // craft puts the content right under the bold line of a question.
        let over = if dialog.question { rows_apart() } else { 0.0 };
        Frame::new().inner_margin(Margin { top: over as i8, bottom: under.max(0.0) as i8, ..Margin::ZERO }).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = rows_apart();
            if measuring {
                ui.set_width(width);
                if matches!(dialog.room, Room::Size(_)) {
                    ui.set_max_height(most);
                }
                let ctx = ui.ctx().clone();
                unseen(&ctx, || body(ui, Some(inner)));
                return;
            }
            // As it is before the body, which may set the spacing of its own: measured again with that, the height flips.
            let style = Arc::clone(ui.style());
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
            // The window follows its content, unless it is as high as the screen or a person made it lower.
            let stays = apart && (state.fit.by_hand > 0.0 || ui.ctx().content_rect().height() > highest - 1.0);
            if stays && state.high > given + 1.0 {
                let scrolled = ScrollArea::vertical().max_height(given).auto_shrink([false, true]).show(ui, |ui| {
                    fit::hints(&ui.ctx().clone(), || body(ui, Some(inner)));
                });
                state.high = scrolled.content_size.y;
            } else {
                match needs {
                    Some(_) if !apart => ui.set_height(given),
                    _ if matches!(dialog.room, Room::Size(_)) => ui.set_max_height(given),
                    _ => {}
                }
                let top = ui.cursor().top();
                fit::hints(&ui.ctx().clone(), || body(ui, Some(inner)));
                state.high = ui.min_rect().bottom() - top;
            }
            if let Some(needs) = needs.filter(|_| apart) {
                state.fit.follow(ui, needs, given, highest);
            }
            state.style = Some(style);
        });
    });
    let key = passed_on(&ctx);
    let action = || dialog.buttons.iter().position(|button| button.role == Role::Action && button.ready).filter(|_| key == Some(Key::Enter));
    let picked = lost.or_else(|| shown.picked.and_then(|at| places.get(at)).copied()).or_else(action);
    let closed = shown.closed.or_else(|| (key == Some(Key::Escape)).then_some(CloseReason::Escape));
    // craft measures a content again only when it sees a change, and an answer that came late is none to it: a message would
    // stand across the buttons. The frame is laid out once more, and measured with it.
    if high > 0.0 && (state.high - high).abs() > 1.0 && matches!(dialog.room, Room::Wide(_)) {
        ctx.request_discard("what a dialog shows has another height");
    }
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
        Role::Other | Role::Loses | Role::Aside => DialogRole::Other,
    };
    FooterButton::new(button.words.shown().to_owned(), role).enabled(button.ready)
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

impl Fit {
    /// Makes the window as high as what it shows `needs`, more or less than the height it is `given` now. It gets higher at once,
    /// and lower when nothing moves any more.
    fn follow(&mut self, ui: &Ui, needs: f32, given: f32, highest: f32) {
        let window = ui.ctx().content_rect().size();
        let (now, key) = ui.input(|input| {
            let key = input.events.iter().any(|event| matches!(event, Event::Text(_) | Event::Paste(_) | Event::Key { pressed: true, .. }));
            (input.time, key)
        });
        if key {
            self.typed = now;
        }
        if (needs - self.needs).abs() > 1.0 {
            (self.needs, self.since) = (needs, now);
        }
        if self.was == 0.0 {
            self.at = now;
        } else if (window.y - self.was).abs() > 1.0 && now > self.at + TAKES {
            self.by_hand = window.y;
        }
        self.was = window.y;

        let fits = (window.y + needs - given).max(self.by_hand).min(highest);
        if (window.y - fits).abs() <= 1.0 {
            self.asked = fits;
            return;
        }
        if (self.asked - fits).abs() <= 1.0 {
            return;
        }
        let wait = (self.since + STILL).max(self.typed + TYPED) - now;
        if fits < window.y && wait > 0.0 {
            ui.ctx().request_repaint_after(Duration::from_secs_f64(wait));
            return;
        }
        (self.asked, self.at) = (fits, now);
        ui.ctx().send_viewport_cmd(ViewportCommand::InnerSize(vec2(window.x, fits)));
    }
}

#[cfg(test)]
mod tests {
    use craft::host::target::ShellInfo;
    use craft::ui::InstallSpec;
    use craft::window::system::NoWindows;
    use egui::{RawInput, ViewportId};

    use super::*;

    /// Unsaved work is offered at the start (23.7.1). A dialog that opens in the first frame of the window lies under it, where
    /// nobody sees it, and keeps the window from clicks.
    #[test]
    fn a_dialog_waits_until_its_window_is_there() {
        let ctx = Context::default();
        // As the app does before its first frame: craft's dialogs need the table of its commands.
        craft::ui::install(&ctx, InstallSpec::new(ShellInfo::default(), Arc::new(NoWindows))).unwrap();
        let dialog = Dialog::new("recover", "Recover Work", 420.0, vec![Button::action("Recover 1")]);
        let mut shown = Vec::new();
        for _ in 0..4 {
            let mut drawn = false;
            let mut output = ctx.run_ui(RawInput::default(), |ui| {
                let _ = given(ui, &dialog, &mut |_| drawn = true);
            });
            output.textures_delta.clear();
            let again = output.viewport_output.get(&ViewportId::ROOT).is_some_and(|out| out.repaint_delay.is_zero());
            shown.push((drawn, again));
        }
        assert_eq!(shown.first(), Some(&(false, true)), "not in the first frame, which asks for the next one");
        assert!(shown.iter().skip(1).all(|(drawn, _)| *drawn), "{shown:?}");
    }
}
