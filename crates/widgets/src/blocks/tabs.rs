//! Segments side by side, one of them in hand: views of the same thing (*Languages*, *Countries*) or a choice of a few words.

use egui::{Align2, Key, Rect, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use glyphcraft_kit::controls::{Face, font_as, fresh, words_as_in};
use glyphcraft_kit::{Look, gap, icons, size};

use super::{edge, stop};

/// The track around the segments.
const TRACK: f32 = 2.0;

pub struct Tabs<'a> {
    name: &'a str,
    names: &'a [&'a str],
    now: Option<usize>,
    fitted: bool,
    icons: Option<&'a [&'a str]>,
}

impl<'a> Tabs<'a> {
    /// `name` says what they choose, to those who can't see them. They share the width there is.
    pub fn new(name: &'a str, names: &'a [&'a str], now: impl Into<Option<usize>>) -> Tabs<'a> {
        Tabs { name, names, now: now.into(), fitted: false, icons: None }
    }

    /// Only as wide as their words, for a row of a form.
    pub fn fitted(self) -> Tabs<'a> {
        Tabs { fitted: true, ..self }
    }

    /// A picture in place of the word of each, which then is what the pointer over it tells. Only for `fitted` ones.
    pub fn icons(self, icons: &'a [&'a str]) -> Tabs<'a> {
        Tabs { icons: Some(icons), fitted: true, ..self }
    }

    /// Gives the place of the one taken. ← and → go through them; Return stays with the dialog.
    pub fn show(self, ui: &mut Ui) -> Option<usize> {
        let look = Look::of(ui);
        let count = self.names.len().max(1);
        let bold = font_as(ui, Face::Bold, size::WORDS);
        let mut widths: Vec<f32> = Vec::with_capacity(count);
        if self.fitted {
            let wide = |name: &&str| ui.painter().layout_no_wrap((*name).to_owned(), bold.clone(), look.text).size().x.ceil() + 2.0 * gap::M;
            match self.icons {
                Some(_) => widths.resize(count, size::ICON + 2.0 * gap::S),
                None => widths.extend(self.names.iter().map(wide)),
            }
        }
        let width = if self.fitted { widths.iter().sum::<f32>() + 2.0 * TRACK } else { ui.available_width() };
        let (track, _) = ui.allocate_exact_size(vec2(width, size::CONTROL), Sense::hover());
        if !self.fitted {
            widths.resize(count, (track.width() - 2.0 * TRACK) / count as f32);
        }
        let keys = stop(ui, ui.scope_id().with(("tabs", self.name)), track);
        ui.painter().rect_filled(track, size::RADIUS, look.band);
        let mut taken = None;
        let mut left = track.left() + TRACK;
        for (at, (name, width)) in self.names.iter().zip(widths).enumerate() {
            let place = Rect::from_min_max(pos2(left, track.top() + TRACK), pos2(left + width, track.bottom() - TRACK));
            left += width;
            let on = self.now == Some(at);
            let tab = ui.interact(place, keys.id.with(at), Sense::CLICK);
            tab.widget_info(|| WidgetInfo::selected(Role::Tab, true, on, *name));
            if on {
                ui.painter().rect(place, size::RADIUS - TRACK, look.paper, Stroke::new(1.0, look.edge), StrokeKind::Inside);
            }
            let ink = if on || tab.hovered() { look.text } else { look.quiet };
            if let Some(icon) = self.icons.and_then(|icons| icons.get(at)) {
                icons::paint(ui.painter(), place.center(), icon, size::ICON, ink);
            } else {
                words_as_in(ui, place, name, if on { Face::Bold } else { Face::Plain }, size::WORDS, ink, Align2::CENTER_CENTER);
            }
            let tab = if self.icons.is_some() { tab.on_hover_text(*name) } else { tab };
            if tab.clicked() {
                taken = Some(at);
            }
        }
        if keys.ring {
            edge(ui, track, true);
        }
        if keys.has && fresh(ui) {
            let (back, on) = ui.input(|input| (input.key_pressed(Key::ArrowLeft), input.key_pressed(Key::ArrowRight)));
            let last = self.names.len().saturating_sub(1);
            taken = match self.now {
                Some(now) if on => Some(now.saturating_add(1).min(last)),
                Some(now) if back => Some(now.saturating_sub(1)),
                None if on || back => Some(0),
                _ => taken,
            };
        }
        taken.filter(|at| self.now != Some(*at))
    }
}
