//! What a person sees who watches an agent: the pointer and its rings, the keys, and the caption at the foot of the window.
//! All of it is drawn at the end of a pass over everything else, in every window of the system, and none of it is a control:
//! the caption reads the real mouse before anything else does, so it works beside an open dialog, and no request reaches it.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use craft::behavior::PointerButton;
use craft::keymap::egui::platform;
use craft::keymap::{Chord, Key, Mods};
use craft::ui::fonts::SEMIBOLD;
use craft::ui::runtime::motion;
use craft::ui::runtime::windows::WindowHost;
use egui::mutex::Mutex;
use egui::text::{LayoutJob, TextWrapping};
use egui::{
    Align2, Color32, Context, CornerRadius, Event, FontFamily, FontId, Galley, Id, LayerId, Order, Painter, Plugin, Pos2, RawInput, Rect, Sense,
    Shape, Stroke, StrokeKind, Ui, Vec2, ViewportId, pos2, vec2,
};
use glyphcraft_kit::look::LIGHT;
use glyphcraft_kit::{Look, Way as Reading, gap, size, t};

/// The height of the caption: two lines.
const CAPTION: f32 = 46.0;
/// The buttons in it.
const BUTTON: egui::Vec2 = vec2(72.0, 26.0);
/// The pointer from its tip to its tail, larger than that of the system: it is looked for from a distance.
const POINTER: f32 = 1.5;
/// How long a ring grows and a key stays, in seconds at the usual speed.
const RING: f64 = 0.55;
const KEY: f64 = 1.5;
/// How long held keys stay once they are let go: a click is over before one has read them.
const LET_GO: f64 = 0.3;
/// How far a way of the pointer bends, as a part of its length, and from which length on.
const BENDS: std::ops::RangeInclusive<f32> = 0.025..=0.065;
const BENDS_FROM: f32 = 40.0;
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
    /// How far its middle lies beside the straight line.
    bend: Vec2,
    since: Instant,
    takes: f64,
}

impl Way {
    fn at(&self, to: Pos2, part: f32) -> Pos2 {
        self.from.lerp(to, part) + self.bend * (part * std::f32::consts::PI).sin()
    }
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

/// The keys an agent holds down.
#[derive(Default)]
struct Held {
    viewport: ViewportId,
    mods: Mods,
    keys: Vec<Key>,
    /// What was held until a moment ago.
    gone: Option<Label>,
}

impl Held {
    fn words(&self, ctx: &Context) -> String {
        let platform = platform(ctx);
        let keys = self.keys.iter().map(|key| Chord::new(Mods::NONE, *key).display(platform));
        let parts: Vec<String> = self.mods.parts(platform).into_iter().map(str::to_owned).chain(keys).collect();
        parts.join(if platform.is_mac() { "" } else { "+" })
    }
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
    held: Held,
    /// How many uneven numbers were given.
    uneven: u32,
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
            held: Held::default(),
            uneven: 0,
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

/// The keys for a low window are shown in that of the font.
fn window_of_keys(host: &WindowHost, viewport: ViewportId, font: Option<ViewportId>) -> ViewportId {
    let low = host.facts(viewport).is_some_and(|facts| facts.inner.height() < LOW);
    font.filter(|_| low).unwrap_or(viewport)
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
        let at = self.way.map_or(spot.at, |way| way.at(spot.at, eased(since(way.since) / way.takes)));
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
        let bend = if takes > 0.0 { self.bend(host, viewport, from, to) } else { Vec2::ZERO };
        self.way = (takes > 0.0).then(|| Way { from, bend, since: motion::now(), takes });
        self.spot = Some(Spot { viewport, at: to, origin: origin(host, viewport) });
    }

    /// A number from 0 to 1, another one each time.
    pub fn uneven(&mut self) -> f64 {
        self.uneven = self.uneven.wrapping_add(1);
        ((f64::from(self.uneven) * 12.9898).sin() * 43758.5453).rem_euclid(1.0)
    }

    /// A hand goes in a flat arc, to one side or the other, and stays in the window.
    fn bend(&mut self, host: &WindowHost, viewport: ViewportId, from: Pos2, to: Pos2) -> Vec2 {
        let far = from.distance(to);
        let (much, side) = (self.uneven() as f32, if self.uneven() < 0.5 { 1.0 } else { -1.0 });
        let Some(facts) = host.facts(viewport).filter(|_| far >= BENDS_FROM) else { return Vec2::ZERO };
        let window = Rect::from_min_size(Pos2::ZERO, facts.inner.size());
        let bend = (to - from).rot90() * side * egui::lerp(BENDS, much);
        let stays = |bend: Vec2| {
            let way = Way { from, bend, since: motion::now(), takes: 1.0 };
            // It can come from another window.
            (1..10u8).map(|k| f32::from(k) / 10.0).all(|part| window.contains(way.at(to, part)) || !window.contains(from.lerp(to, part)))
        };
        [bend, -bend].into_iter().find(|bend| stays(*bend)).unwrap_or(Vec2::ZERO)
    }

    pub fn ring(&mut self, viewport: ViewportId, at: Pos2, button: PointerButton, count: u64) {
        let count = u8::try_from(count.clamp(1, 3)).unwrap_or(1);
        self.rings.push(Ring { viewport, at, button, count, since: motion::now() });
    }

    /// Shows a key or a row of the menu. `font` is the window of the font, for a key that goes to a low window.
    pub fn say(&mut self, host: &WindowHost, viewport: ViewportId, font: Option<ViewportId>, words: String) {
        self.label = Some(Label { viewport: window_of_keys(host, viewport, font), words, since: motion::now() });
    }

    /// Shows the keys that are held from now on, until they are let go.
    pub fn hold(&mut self, host: &WindowHost, viewport: ViewportId, font: Option<ViewportId>, mods: Mods, key: Option<Key>) {
        self.held.mods = mods;
        self.held.keys.retain(|held| Some(*held) != key);
        self.held.keys.extend(key);
        if !mods.is_none() || key.is_some() {
            self.held.viewport = window_of_keys(host, viewport, font);
            self.label = None;
        }
    }

    /// The modifier keys are let go at the end of a request, unless a button or another key stays down.
    pub fn let_mods_go(&mut self, ctx: &Context) {
        if self.down.is_none() && self.held.keys.is_empty() {
            self.let_go(ctx, None);
        }
    }

    /// Lets go of one key, or of all with the modifier keys.
    pub fn let_go(&mut self, ctx: &Context, key: Option<Key>) {
        let words = self.held.words(ctx);
        match key {
            Some(key) => self.held.keys.retain(|held| *held != key),
            None => (self.held.mods, self.held.keys) = (Mods::NONE, Vec::new()),
        }
        if !words.is_empty() {
            self.held.gone = Some(Label { viewport: self.held.viewport, words, since: motion::now() });
        }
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

    /// The buttons of a caption, from its end.
    fn buttons(&self, caption: Rect) -> Vec<(Act, Rect)> {
        if self.stopped {
            return Vec::new();
        }
        let right = pos2(caption.right() - gap::m() - BUTTON.x / 2.0, caption.center().y);
        let stop = Rect::from_center_size(right, BUTTON);
        let way = Reading::of(caption);
        vec![(Act::Stop, way.rect(stop)), (Act::Pause, way.rect(stop.translate(vec2(-BUTTON.x - gap::m(), 0.0))))]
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
        self.held.gone = self.held.gone.take().filter(|gone| since(gone.since) < LET_GO / self.speed);
        let held = Label { viewport: self.held.viewport, words: self.held.words(ctx), since: motion::now() };
        let held = if held.words.is_empty() { self.held.gone.as_ref() } else { Some(&held) };
        // A key pressed beside held ones is shown first.
        if let Some(label) = self.label.as_ref().or(held).filter(|label| label.viewport == viewport && !label.words.is_empty()) {
            self.draw_label(&layer("keys"), &label.words, pos2(ctx.content_rect().center().x, foot - gap::m()));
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
        self.way.is_some() || !self.rings.is_empty() || self.label.is_some() || self.held.gone.is_some()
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

        // Counted from the left; `way` turns it.
        let way = Reading::of(caption);
        let mut right = caption.right() - gap::m();
        for (act, place) in self.buttons(caption) {
            right = right.min(way.rect(place).left() - gap::m());
            let goes_on = act == Act::Pause && self.paused;
            let under = self.mouse.is_some_and(|(viewport, at)| viewport == painter.ctx().viewport_id() && place.contains(at));
            let ground = if goes_on { look.fill } else { look.paper };
            painter.rect(place, size::RADIUS, ground, Stroke::new(1.0, look.edge), StrokeKind::Inside);
            if under {
                painter.rect_filled(place, size::RADIUS, look.hover);
            }
            let (words, ink) = match act {
                Act::Stop => (t("Stop"), look.bad),
                Act::Pause if goes_on => (t("Go On"), look.on_hold),
                Act::Pause => (t("Pause"), look.text),
            };
            painter.text(place.center(), Align2::CENTER_CENTER, words, bold(size::WORDS), ink);
        }
        let stands = if self.stopped {
            t("Stopped")
        } else if self.paused {
            t("Paused")
        } else if self.waits() {
            t("Waits while the mouse is here")
        } else {
            ""
        };
        if !stands.is_empty() {
            let at = way.pos(pos2(right, caption.center().y));
            let words = painter.text(at, way.anchor(Align2::RIGHT_CENTER), stands, bold(size::WORDS), look.warn);
            right -= words.width() + gap::m();
        }

        let left = caption.left() + gap::m();
        let fitted = |words: &str, font: FontId, ink: Color32, left: f32| -> Arc<Galley> {
            let mut job = LayoutJob::simple_singleline(words.replace('\n', " "), font, ink);
            job.wrap = TextWrapping::truncate_at_width((right - left).max(0.0));
            painter.layout_job(job)
        };
        let number = match (self.caption.number, self.caption.of) {
            (Some(number), Some(of)) => glyphcraft_kit::fill!("{number} of {of}", number, of).shown().to_owned(),
            (Some(number), None) => number.to_string(),
            _ => String::new(),
        };
        let number = fitted(&number, bold(14.0), look.hold, left);
        let after = if number.size().x > 0.0 { left + number.size().x + gap::m() } else { left };
        let title = if self.caption.title.is_empty() { t("An agent uses this window") } else { &self.caption.title };
        let title = fitted(title, bold(14.0), look.text, after);
        let text = fitted(&self.caption.text, plain(13.0), look.quiet, left);
        let top = if self.caption.text.is_empty() { caption.center().y - title.size().y / 2.0 } else { caption.top() + 5.0 };
        let foot = caption.bottom() - 5.0 - text.size().y;
        for (x, y, line, ink) in [(left, top, number, look.hold), (after, top, title, look.text), (left, foot, text, look.quiet)] {
            painter.galley(way.rect(Rect::from_min_size(pos2(x, y), line.size())).min, line, ink);
        }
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
