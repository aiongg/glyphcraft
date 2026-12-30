//! What a person sees who watches an agent: the pointer and its rings, the keys, and the caption at the foot of the window.
//! All of it is drawn at the end of a pass over everything else, in every window of the system, and none of it is a control:
//! the caption reads the real mouse before anything else does, so it works beside an open dialog, and no request reaches it.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use craft::behavior::PointerButton;
use craft::ui::fonts::SEMIBOLD;
use craft::ui::runtime::motion;
use craft::ui::runtime::windows::WindowHost;
use egui::mutex::Mutex;
use egui::text::{LayoutJob, TextWrapping};
use egui::{
    Align2, Color32, Context, CornerRadius, Event, FontFamily, FontId, Galley, Id, LayerId, Order, Painter, Plugin, Pos2, RawInput, Rect, Sense,
    Shape, Stroke, StrokeKind, Ui, ViewportId, pos2, vec2,
};
use glyphcraft_kit::look::LIGHT;
use glyphcraft_kit::{Look, gap, size};

/// The height of the caption: two lines.
const CAPTION: f32 = 46.0;
/// The buttons in it.
const BUTTON: egui::Vec2 = vec2(72.0, 26.0);
/// The pointer from its tip to its tail, larger than that of the system: it is looked for from a distance.
const POINTER: f32 = 1.5;
/// How long a ring grows and a key stays, in seconds at the usual speed.
const RING: f64 = 0.55;
const KEY: f64 = 1.5;
/// The words of a key.
const KEY_WORDS: f32 = 20.0;
/// How many of the letters typed last are shown.
const TYPED: usize = 48;
/// In a lower window the keys would cover the buttons: the window of the font shows them then.
const LOW: f32 = 420.0;

/// Where the pointer is.
#[derive(Clone, Copy)]
struct Spot {
    viewport: ViewportId,
    at: Pos2,
    /// Where the inside of that window begins on the screen, when the system tells.
    origin: Option<Pos2>,
}

/// The way to where it is going, in the window it goes to.
#[derive(Clone, Copy)]
struct Way {
    from: Pos2,
    since: Instant,
    takes: f64,
}

struct Ring {
    viewport: ViewportId,
    at: Pos2,
    button: PointerButton,
    count: u8,
    since: Instant,
}

struct Label {
    viewport: ViewportId,
    words: String,
    since: Instant,
}

/// What the agent is about to do.
#[derive(Clone, Default)]
pub struct Caption {
    pub title: String,
    pub text: String,
    pub number: Option<u64>,
    pub of: Option<u64>,
}

#[derive(Clone, Copy, PartialEq)]
enum Act {
    Pause,
    Stop,
}

pub struct Scene {
    spot: Option<Spot>,
    way: Option<Way>,
    /// The button an agent holds down.
    pub down: Option<PointerButton>,
    rings: Vec<Ring>,
    label: Option<Label>,
    pub caption: Caption,
    pub speed: f64,
    pub paused: bool,
    pub stopped: bool,
    /// The place of the caption in each window that has one.
    captions: HashMap<ViewportId, Rect>,
    /// The person's own mouse.
    mouse: Option<(ViewportId, Pos2)>,
    /// The button of the caption the person's mouse is down on; the inner `None` is beside the buttons.
    pressed: Option<Option<Act>>,
    look: Look,
}

pub type Shared = Arc<Mutex<Scene>>;

impl Default for Scene {
    fn default() -> Scene {
        Scene {
            spot: None,
            way: None,
            down: None,
            rings: Vec::new(),
            label: None,
            caption: Caption::default(),
            speed: 1.0,
            paused: false,
            stopped: false,
            captions: HashMap::new(),
            mouse: None,
            pressed: None,
            look: LIGHT,
        }
    }
}

/// Where the inside of a window begins on the screen. Some systems don't tell where a window stands.
fn origin(host: &WindowHost, viewport: ViewportId) -> Option<Pos2> {
    host.facts(viewport).filter(|facts| facts.outer.is_some()).map(|facts| facts.inner.min)
}

fn since(then: Instant) -> f64 {
    motion::now().saturating_duration_since(then).as_secs_f64()
}

/// Slow at both ends.
pub fn eased(part: f64) -> f32 {
    let part = part.clamp(0.0, 1.0);
    (part * part * (3.0 - 2.0 * part)) as f32
}

impl Scene {
    /// Whether the next request waits for the person.
    pub fn waits(&self) -> bool {
        self.paused || self.mouse.is_some_and(|(viewport, at)| self.on_caption(viewport, at))
    }

    pub fn on_caption(&self, viewport: ViewportId, at: Pos2) -> bool {
        self.captions.get(&viewport).is_some_and(|caption| caption.contains(at))
    }

    /// Forgets the captions of closed windows, and notes where the window of the pointer stands now.
    pub fn look_around(&mut self, host: &WindowHost, there: impl Fn(ViewportId) -> bool) {
        self.captions.retain(|viewport, _| there(*viewport));
        if let Some(spot) = self.spot.as_mut().filter(|spot| there(spot.viewport)) {
            spot.origin = origin(host, spot.viewport).or(spot.origin);
        }
    }

    /// The pointer's place in the window `viewport`, now or at the end of its way.
    fn place_in(&self, viewport: ViewportId, own: Option<Pos2>) -> Option<Pos2> {
        let spot = self.spot?;
        let at = self.way.map_or(spot.at, |way| way.from.lerp(spot.at, eased(since(way.since) / way.takes)));
        if spot.viewport == viewport {
            return Some(at);
        }
        Some(at + (spot.origin? - own?))
    }

    /// Where a way to a place in `viewport` begins: where the pointer is, or the middle of the window when nobody knows.
    pub fn start_in(&self, host: &WindowHost, viewport: ViewportId) -> Option<Pos2> {
        let middle = || host.facts(viewport).map(|facts| (facts.inner.size() / 2.0).to_pos2());
        self.place_in(viewport, origin(host, viewport)).or_else(middle)
    }

    /// Sends the pointer to `to`, where it arrives after `takes` seconds.
    pub fn go(&mut self, host: &WindowHost, viewport: ViewportId, to: Pos2, takes: f64) {
        let from = self.start_in(host, viewport).unwrap_or(to);
        self.way = (takes > 0.0).then(|| Way { from, since: motion::now(), takes });
        self.spot = Some(Spot { viewport, at: to, origin: origin(host, viewport) });
    }

    pub fn ring(&mut self, viewport: ViewportId, at: Pos2, button: PointerButton, count: u64) {
        let count = u8::try_from(count.clamp(1, 3)).unwrap_or(1);
        self.rings.push(Ring { viewport, at, button, count, since: motion::now() });
    }

    /// Shows a key or a row of the menu. `font` is the window of the font, for a key that goes to a low window.
    pub fn say(&mut self, host: &WindowHost, viewport: ViewportId, font: Option<ViewportId>, words: String) {
        let low = host.facts(viewport).is_some_and(|facts| facts.inner.height() < LOW);
        let viewport = font.filter(|_| low).unwrap_or(viewport);
        self.label = Some(Label { viewport, words, since: motion::now() });
    }

    /// Shows one more piece of what is typed.
    pub fn add_typed(&mut self, piece: &str) {
        if let Some(label) = &mut self.label {
            label.words.push_str(&piece.replace(['\n', '\r'], "⏎"));
            let over = label.words.chars().count().saturating_sub(TYPED);
            if over > 0 {
                label.words = std::iter::once('…').chain(label.words.chars().skip(over.saturating_add(1))).collect();
            }
            label.since = motion::now();
        }
    }

    /// Keeps the room of the caption at the foot of a window.
    pub fn keep_room(&mut self, ui: &mut Ui) {
        self.look = Look::of(ui);
        let (room, _) = ui.allocate_exact_size(vec2(ui.available_width(), CAPTION), Sense::hover());
        let window = ui.ctx().content_rect();
        let caption = Rect::from_x_y_ranges(window.x_range(), room.top()..=window.bottom().max(room.bottom()));
        self.captions.insert(ui.ctx().viewport_id(), caption);
    }

    /// The buttons of a caption, from the right.
    fn buttons(&self, caption: Rect) -> Vec<(Act, Rect)> {
        if self.stopped {
            return Vec::new();
        }
        let right = pos2(caption.right() - gap::M - BUTTON.x / 2.0, caption.center().y);
        let stop = Rect::from_center_size(right, BUTTON);
        vec![(Act::Stop, stop), (Act::Pause, stop.translate(vec2(-BUTTON.x - gap::M, 0.0)))]
    }

    /// Reads the person's mouse. What it does on the caption goes no further.
    fn read(&mut self, viewport: ViewportId, events: &mut Vec<Event>) {
        events.retain(|event| match event {
            Event::PointerMoved(at) => {
                self.mouse = Some((viewport, *at));
                true
            }
            Event::PointerGone => {
                self.mouse = self.mouse.filter(|(there, _)| *there != viewport);
                true
            }
            Event::PointerButton { pos, pressed: true, .. } => {
                self.mouse = Some((viewport, *pos));
                let caption = self.captions.get(&viewport).copied().filter(|caption| caption.contains(*pos));
                self.pressed = caption.map(|caption| self.buttons(caption).into_iter().find(|(_, place)| place.contains(*pos)).map(|(act, _)| act));
                caption.is_none()
            }
            Event::PointerButton { pos, pressed: false, .. } => {
                let Some(act) = self.pressed.take() else { return true };
                let caption = self.captions.get(&viewport).copied();
                let over = caption.and_then(|caption| self.buttons(caption).into_iter().find(|(_, place)| place.contains(*pos)));
                match over.map(|(act, _)| act).filter(|over| Some(*over) == act) {
                    Some(Act::Pause) => self.paused = !self.paused,
                    Some(Act::Stop) => self.stopped = true,
                    None => {}
                }
                false
            }
            _ => true,
        });
    }

    fn color(&self, button: PointerButton) -> Color32 {
        if button == PointerButton::Primary { self.look.hold } else { self.look.unsaved }
    }

    /// Draws all of it into the window that is being drawn. `true` while something moves.
    fn draw(&mut self, ctx: &Context) -> bool {
        let viewport = ctx.viewport_id();
        let own = origin(&WindowHost::of(ctx), viewport);
        let layer = |name: &str| ctx.layer_painter(LayerId::new(Order::Debug, Id::unique(("glyphcraft.watching", name))));
        if let Some(caption) = self.captions.get(&viewport) {
            self.draw_caption(&layer("caption"), *caption);
        }
        let foot = self.captions.get(&viewport).map_or(ctx.content_rect().bottom(), |caption| caption.top());
        self.label = self.label.take().filter(|label| since(label.since) < KEY / self.speed);
        if let Some(label) = self.label.as_ref().filter(|label| label.viewport == viewport && !label.words.is_empty()) {
            self.draw_label(&layer("keys"), &label.words, pos2(ctx.content_rect().center().x, foot - gap::M));
        }
        self.rings.retain(|ring| since(ring.since) < RING / self.speed);
        let painter = layer("pointer");
        for ring in self.rings.iter().filter(|ring| ring.viewport == viewport) {
            self.draw_ring(&painter, ring);
        }
        if let Some(at) = self.place_in(viewport, own) {
            if let Some(button) = self.down {
                painter.circle_filled(at, 11.0, self.color(button).gamma_multiply(0.45));
            }
            draw_pointer(&painter, at, &self.look);
        }
        self.way = self.way.filter(|way| since(way.since) < way.takes);
        self.way.is_some() || !self.rings.is_empty() || self.label.is_some()
    }

    fn draw_ring(&self, painter: &Painter, ring: &Ring) {
        let part = since(ring.since) * self.speed / RING;
        for k in 0..ring.count {
            // The second ring of a double-click runs behind the first.
            let part = part - 0.22 * f64::from(k);
            if part <= 0.0 {
                continue;
            }
            let (radius, faded) = (7.0 + 24.0 * eased(part), 1.0 - (part * part) as f32);
            painter.circle_stroke(ring.at, radius, Stroke::new(5.0, self.look.paper.gamma_multiply(faded * 0.8)));
            painter.circle_stroke(ring.at, radius, Stroke::new(3.0, self.color(ring.button).gamma_multiply(faded)));
        }
    }

    fn draw_label(&self, painter: &Painter, words: &str, foot: Pos2) {
        let words = painter.layout_no_wrap(words.to_owned(), FontId::new(KEY_WORDS, FontFamily::Proportional), self.look.paper);
        let ground = Align2::CENTER_BOTTOM.anchor_size(foot, words.size() + vec2(28.0, 14.0));
        painter.rect(ground, CornerRadius::same(10), self.look.text.gamma_multiply(0.92), Stroke::new(1.0, self.look.paper), StrokeKind::Outside);
        painter.galley(ground.center() - words.size() / 2.0, words, self.look.paper);
    }

    fn draw_caption(&self, painter: &Painter, caption: Rect) {
        let look = &self.look;
        painter.rect_filled(caption, 0.0, look.frame);
        painter.hline(caption.x_range(), caption.top(), Stroke::new(1.0, look.split));
        let bold = |size: f32| FontId::new(size, FontFamily::Name(SEMIBOLD.into()));
        let plain = |size: f32| FontId::new(size, FontFamily::Proportional);

        let mut right = caption.right() - gap::M;
        for (act, place) in self.buttons(caption) {
            right = right.min(place.left() - gap::M);
            let goes_on = act == Act::Pause && self.paused;
            let under = self.mouse.is_some_and(|(viewport, at)| viewport == painter.ctx().viewport_id() && place.contains(at));
            let ground = if goes_on { look.fill } else { look.paper };
            painter.rect(place, size::RADIUS, ground, Stroke::new(1.0, look.edge), StrokeKind::Inside);
            if under {
                painter.rect_filled(place, size::RADIUS, look.hover);
            }
            let (words, ink) = match act {
                Act::Stop => ("Stop", look.bad),
                Act::Pause if goes_on => ("Go On", look.on_hold),
                Act::Pause => ("Pause", look.text),
            };
            painter.text(place.center(), Align2::CENTER_CENTER, words, bold(size::WORDS), ink);
        }
        let stands = if self.stopped {
            "Stopped"
        } else if self.paused {
            "Paused"
        } else if self.waits() {
            "Waits while the mouse is here"
        } else {
            ""
        };
        if !stands.is_empty() {
            let words = painter.text(pos2(right, caption.center().y), Align2::RIGHT_CENTER, stands, bold(size::WORDS), look.warn);
            right = words.left() - gap::M;
        }

        let left = caption.left() + gap::M;
        let fitted = |words: &str, font: FontId, ink: Color32, left: f32| -> Arc<Galley> {
            let mut job = LayoutJob::simple_singleline(words.replace('\n', " "), font, ink);
            job.wrap = TextWrapping::truncate_at_width((right - left).max(0.0));
            painter.layout_job(job)
        };
        let number = match (self.caption.number, self.caption.of) {
            (Some(number), Some(of)) => format!("{number} of {of}"),
            (Some(number), None) => number.to_string(),
            _ => String::new(),
        };
        let number = fitted(&number, bold(14.0), look.hold, left);
        let after = if number.size().x > 0.0 { left + number.size().x + gap::M } else { left };
        let title = if self.caption.title.is_empty() { "An agent uses this window" } else { &self.caption.title };
        let title = fitted(title, bold(14.0), look.text, after);
        let text = fitted(&self.caption.text, plain(13.0), look.quiet, left);
        let top = if self.caption.text.is_empty() { caption.center().y - title.size().y / 2.0 } else { caption.top() + 5.0 };
        painter.galley(pos2(left, top), number, look.hold);
        painter.galley(pos2(after, top), title, look.text);
        painter.galley(pos2(left, caption.bottom() - 5.0 - text.size().y), text, look.quiet);
    }
}

fn draw_pointer(painter: &Painter, tip: Pos2, look: &Look) {
    let points = |points: &[(f32, f32)]| points.iter().map(|(x, y)| tip + vec2(*x, *y) * POINTER).collect::<Vec<_>>();
    let edge = points(&[(0.0, 0.0), (0.0, 17.0), (3.9, 13.2), (6.6, 19.4), (9.2, 18.3), (6.6, 12.3), (12.0, 12.0)]);
    painter.add(Shape::closed_line(edge, Stroke::new(4.0, look.paper)));
    // It isn't convex: pieces that lie over each other fill it.
    for piece in
        [&[(0.0, 0.0), (0.0, 17.0), (6.0, 11.2)][..], &[(0.0, 0.0), (2.9, 14.2), (12.0, 12.0)], &[(2.8, 10.0), (6.6, 19.4), (9.2, 18.3), (5.4, 9.5)]]
    {
        painter.add(Shape::convex_polygon(points(piece), look.text, Stroke::NONE));
    }
}

/// Draws the scene in every window, and reads the person's mouse.
pub struct Watcher(pub Shared);

impl Plugin for Watcher {
    fn debug_name(&self) -> &'static str {
        "glyphcraft.watching"
    }

    fn input_hook(&mut self, _: &Context, input: &mut RawInput) {
        self.0.lock().read(input.viewport_id, &mut input.events);
    }

    fn on_end_pass(&mut self, ui: &mut Ui) {
        if self.0.lock().draw(ui.ctx()) {
            ui.ctx().request_repaint_of(ViewportId::ROOT);
        }
    }
}
