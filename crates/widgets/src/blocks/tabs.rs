//! One of several: segments side by side on a track, one of them in hand. It is the only look a choice of a few words has; the
//! pages of a window have [`crate::page_tabs`].

use egui::{Align2, Color32, Key, Rect, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use glyphcraft_kit::controls::{Face, font_as, fresh, pick, words, words_as_in};
use glyphcraft_kit::tongue::{Label, own};
use glyphcraft_kit::way::{self, Way};
use glyphcraft_kit::{Look, gap, icons, size};

use super::{Drawn, advance, edge, letter_at, stop, wide};

/// The track around the segments.
const TRACK: f32 = 2.0;

/// [`Tabs`] that share `width`; gives the place of the one picked.
pub fn segments<'l>(ui: &mut Ui, name: impl Into<Label<'l>>, now: usize, choices: &[impl Clone + Into<Label<'l>>], width: f32) -> Option<usize> {
    ui.allocate_ui(vec2(width, size::control()), |ui| Tabs::new(name, choices, now).show(ui)).inner
}

pub struct Tabs<'a> {
    name: Label<'a>,
    names: Vec<Label<'a>>,
    now: Option<usize>,
    fitted: bool,
    menu: bool,
    icons: Option<&'a [&'a str]>,
    letters: Option<(Drawn<'a>, &'a [&'a [&'a str]])>,
    off: &'a [usize],
    each: Option<f32>,
    derived: bool,
    drawn: Option<&'a Segment<'a>>,
}

/// Draws the segment of a place into its room in the color given.
pub type Segment<'a> = dyn Fn(&Ui, usize, Rect, Color32) + 'a;

impl<'a> Tabs<'a> {
    /// `name` says what they choose, to those who can't see them. They share the width there is. Sides of a letter keep their order
    /// in every language: those are shown in [`way::as_it_is`].
    pub fn new(name: impl Into<Label<'a>>, names: &[impl Clone + Into<Label<'a>>], now: impl Into<Option<usize>>) -> Tabs<'a> {
        Tabs {
            name: name.into(),
            names: names.iter().map(|name| name.clone().into()).collect(),
            now: now.into(),
            fitted: false,
            menu: false,
            icons: None,
            letters: None,
            off: &[],
            each: None,
            derived: false,
            drawn: None,
        }
    }

    /// Only as wide as their words, for a row of a form.
    pub fn fitted(self) -> Tabs<'a> {
        Tabs { fitted: true, ..self }
    }

    /// A menu takes their place where they don't fit side by side. Only for `fitted` ones with words.
    pub fn or_menu(self) -> Tabs<'a> {
        Tabs { menu: true, fitted: true, ..self }
    }

    /// A picture in place of the word of each, which then is what the pointer over it tells. Only for `fitted` ones.
    pub fn icons(self, icons: &'a [&'a str]) -> Tabs<'a> {
        Tabs { icons: Some(icons), fitted: true, ..self }
    }

    /// The same with pictures that are no icons.
    pub fn drawn(self, drawn: &'a Segment<'a>) -> Tabs<'a> {
        Tabs { drawn: Some(drawn), fitted: true, ..self }
    }

    /// The width of a segment with a picture, for a row that has little room: at least that of an icon.
    pub fn each(self, width: f32) -> Tabs<'a> {
        Tabs { each: Some(width.max(size::ICON)), ..self }
    }

    /// The app worked out which is chosen: all are pale, and a click on the chosen one gives it too, to make it one's own.
    pub fn derived(self, derived: bool) -> Tabs<'a> {
        Tabs { derived, ..self }
    }

    /// Letters of the font in place of the word of a segment, by the names of their glyphs, `""` for a space; a segment without any
    /// keeps its word. Only for `fitted` ones.
    pub fn letters(self, drawn: Option<Drawn<'a>>, letters: &'a [&'a [&'a str]]) -> Tabs<'a> {
        Tabs { letters: drawn.map(|drawn| (drawn, letters)), fitted: true, ..self }
    }

    /// Those that can't be taken now are gray.
    pub fn off(self, off: &'a [usize]) -> Tabs<'a> {
        Tabs { off, ..self }
    }

    fn pictured(&self) -> bool {
        self.icons.is_some() || self.drawn.is_some()
    }

    fn letters_of(&self, at: usize) -> Option<(Drawn<'a>, &'a [&'a str])> {
        let (drawn, letters) = self.letters?;
        letters.get(at).filter(|letters| !letters.is_empty()).map(|letters| (drawn, *letters))
    }

    /// Gives the place of the one taken. ← and → go through them; Return stays with the dialog.
    pub fn show(self, ui: &mut Ui) -> Option<usize> {
        let look = Look::of(ui);
        let count = self.names.len().max(1);
        let bold = font_as(ui, Face::Bold, size::WORDS);
        let mut widths: Vec<f32> = Vec::with_capacity(count);
        if self.fitted {
            let word =
                |name: &Label<'_>| ui.painter().layout_no_wrap(name.shown().to_owned(), bold.clone(), look.text).size().x.ceil() + 2.0 * gap::m();
            match self.pictured() {
                true => widths.resize(count, self.each.unwrap_or(size::ICON + 2.0 * gap::s())),
                false => widths.extend(self.names.iter().enumerate().map(|(at, name)| match self.letters_of(at) {
                    Some((drawn, letters)) => set(ui, None, drawn, letters, look.text).ceil() + 2.0 * gap::m(),
                    None => word(name),
                })),
            }
        }
        let width = if self.fitted { widths.iter().sum::<f32>() + 2.0 * TRACK } else { ui.available_width() };
        if self.menu && width > ui.available_width() {
            return pick(ui, self.name, self.now.unwrap_or(0), &self.names, size::STATE).filter(|at| self.now != Some(*at));
        }
        let (track, _) = ui.allocate_exact_size(vec2(width, size::control()), Sense::hover());
        if !self.fitted {
            widths.resize(count, (track.width() - 2.0 * TRACK) / count as f32);
        }
        let keys = stop(ui, ui.scope_id().with(("tabs", self.name.english())), track);
        ui.painter().rect_filled(track, size::RADIUS, look.band);
        let (mut taken, mut own) = (None, None);
        let way = Way::of(track);
        let mut left = track.left() + TRACK;
        for (at, (name, width)) in self.names.iter().zip(widths).enumerate() {
            let place = way.rect(Rect::from_min_max(pos2(left, track.top() + TRACK), pos2(left + width, track.bottom() - TRACK)));
            left += width;
            let on = self.now == Some(at);
            let off = self.off.contains(&at);
            let tab = ui.interact(place, keys.id.with(at), if off { Sense::HOVER } else { Sense::CLICK });
            tab.widget_info(|| WidgetInfo::selected(Role::Tab, !off, on, name.shown()));
            if on {
                ui.painter().rect(place, size::RADIUS - TRACK, look.paper, Stroke::new(1.0, look.edge), StrokeKind::Inside);
            }
            let ink = if off || (self.derived && !on && !tab.hovered()) {
                look.pale
            } else if self.derived && on {
                look.quiet
            } else if on || tab.hovered() {
                look.text
            } else {
                look.quiet
            };
            if let Some(drawn) = self.drawn {
                drawn(ui, at, place, ink);
            } else if let Some(icon) = self.icons.and_then(|icons| icons.get(at)) {
                icons::paint(ui.painter(), place.center(), icon, size::ICON, ink);
            } else if let Some((drawn, letters)) = self.letters_of(at) {
                set(ui, Some(place.shrink2(vec2(gap::m(), 0.0))), drawn, letters, ink);
            } else {
                words_as_in(ui, place, name, if on { Face::Bold } else { Face::Plain }, size::WORDS, ink, Align2::CENTER_CENTER);
            }
            let tab = if self.pictured() || self.letters_of(at).is_some() { tab.on_hover_text(name.shown()) } else { tab };
            if tab.clicked() {
                own = own.or((self.derived && on).then_some(at));
                taken = Some(at);
            }
        }
        if keys.ring {
            edge(ui, track, true);
        }
        if keys.has && fresh(ui) {
            let (back, on) = (way::key(Key::ArrowLeft), way::key(Key::ArrowRight));
            let (back, on) = ui.input(|input| (input.key_pressed(back), input.key_pressed(on)));
            let free = |at: &usize| !self.off.contains(at);
            taken = match self.now {
                Some(now) if on => (now.saturating_add(1)..self.names.len()).find(free),
                Some(now) if back => (0..now).rev().find(free),
                None if on || back => (0..self.names.len()).find(free),
                _ => taken,
            };
        }
        own.or(taken.filter(|at| self.now != Some(*at)))
    }
}

/// Letters of the font side by side, from the left of `place`; without it they are only measured. Gives their width. One without a
/// drawing is a pale letter of the window.
fn set(ui: &Ui, place: Option<Rect>, drawn: Drawn<'_>, letters: &[&str], ink: Color32) -> f32 {
    let em = size::LETTER;
    let part = em / f32::from(drawn.doc.font.units_per_em.max(1));
    let mut x = 0.0;
    for letter in letters {
        if letter.is_empty() {
            x += gap::xs();
        } else if let Some(width) = advance(drawn, letter).filter(|_| drawn.has(letter)) {
            if let Some(place) = place {
                letter_at(ui.painter(), drawn, letter, pos2(place.left() + x, place.center().y + em * 0.3), em, ink);
            }
            x += width as f32 * part;
        } else {
            if let Some(place) = place {
                way::as_it_is(|| words(ui, place.with_min_x(place.left() + x), own(*letter), Look::of(ui).pale));
            }
            x += wide(ui, letter, Face::Plain, size::WORDS);
        }
    }
    x
}
