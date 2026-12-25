//! The themes as pictures, one set for light and one for dark. A press picks a theme; a right click on one that came from
//! a file offers to remove it.

use craft::theme::{Appearance, Contrast, Mode, Size, TextSize, ThemeId, Variants, builtins, resolve};
use craft::theme_store::AppearanceAction;
use egui::{Align2, CornerRadius, Rect, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use serde_json::json;

use super::Asked;
use super::table::{Item, State};
use super::words::PrefsWords;
use crate::app::{GlyphCraftApp, Msg};
use crate::places::kit::panel::{self, MenuRow};
use crate::places::kit::{self, Icon, Way};
use crate::places::looks;
use crate::places::tokens::{Look, bold, font, part};

/// The height of a picture, the line with the name under it, and the room between tiles.
const HIGH: f32 = 64.0;
const NAME: f32 = 20.0;
const GAP: f32 = 10.0;
/// The room above a row of pictures for the outline of the chosen one, and left free at the end of a row.
const ABOVE: f32 = 4.0;
const END: f32 = 8.0;
/// The widths of the strip at the start of a picture and of the pane at its end.
const STRIP: f32 = 12.0;
const PANE: f32 = 30.0;
/// The check before the name of the chosen theme, with the room after it.
const SIGN: f32 = 16.0;

/// What a tile shows of one theme.
struct Tile {
    id: ThemeId,
    name: String,
    variants: Variants,
    /// In light and in dark.
    looks: [Look; 2],
    /// It came from a file, so it can be removed.
    installed: bool,
}

/// The tiles, made again when the library of themes changed.
#[derive(Default)]
pub struct Tiles {
    /// The window is narrow, so a row holds three.
    pub narrow: bool,
    of: Option<u64>,
    tiles: Vec<Tile>,
}

impl Tiles {
    pub fn sync(&mut self, app: &GlyphCraftApp) {
        let Some(suite) = &app.suite else {
            self.tiles.clear();
            return;
        };
        let library = suite.library_generation();
        if self.of == Some(library) {
            return;
        }
        self.of = Some(library);
        self.tiles = suite
            .all_themes()
            .into_iter()
            .map(|def| {
                let looks = [Mode::Light, Mode::Dark].map(|mode| {
                    let appearance =
                        Appearance { mode, contrast: Contrast::Standard, size: Size::Compact, text_size: TextSize::Small, reduced_motion: false };
                    let resolved = resolve(&def, appearance, None);
                    looks::from_tokens(&resolved.tokens, resolved.variant_used, Contrast::Standard)
                });
                let installed = def.id.as_str() != crate::places::theme::ID && !builtins().iter().any(|b| b.id == def.id);
                Tile { id: def.id.clone(), name: def.name.clone(), variants: def.variants, looks, installed }
            })
            .collect();
    }
}

/// The tiles for the light or the dark theme, as `item` says: four in a row, three in a narrow window.
pub fn show(ui: &mut Ui, tiles: &Tiles, item: Item, state: &State, w: &PrefsWords, sent: &mut Vec<Msg>, asked: &mut Vec<Asked>) {
    let dark = item == Item::DarkTheme;
    let now = if dark { &state.shown.theme.dark } else { &state.shown.theme.light };
    let set = if dark { w.dark.as_str() } else { w.light.as_str() };
    let fitting: Vec<&Tile> =
        tiles.tiles.iter().filter(|tile| if dark { tile.variants != Variants::LightOnly } else { tile.variants != Variants::DarkOnly }).collect();
    let wide = ui.available_width();
    let per: u8 = if tiles.narrow { 3 } else { 4 };
    let each = ((wide - END - GAP * f32::from(per - 1)) / f32::from(per)).max(STRIP + PANE + 16.0);
    for chunk in fitting.chunks(usize::from(per)) {
        // A name too long for one line under its picture takes a second one, and the whole row is as high.
        let here = Look::of(ui);
        let names: Vec<_> = chunk
            .iter()
            .map(|tile| {
                let chosen = *now == tile.id;
                let (face, colour) = if chosen { (bold(part::SMALL), here.text) } else { (font(part::SMALL), here.quiet) };
                let room = each - if chosen { SIGN } else { 0.0 };
                kit::lay_lines(ui.painter(), &tile.name, face, colour, room)
            })
            .collect();
        let below = names.iter().map(|laid| laid.size().y).fold(NAME, f32::max).min(2.0 * NAME);
        let row = ui.allocate_space(vec2(wide, ABOVE + HIGH + 5.0 + below + GAP)).1;
        let way = Way::of(row);
        let mut left = row.left();
        for (tile, laid) in chunk.iter().zip(names) {
            let at = Rect::from_min_size(pos2(left, row.top() + ABOVE), vec2(each, HIGH + 5.0 + below));
            left += each + GAP;
            let at = way.rect(at);
            let name = w.in_set.fill(&[("color", &tile.name), ("set", set)]);
            let id = ui.scope_id().with(("prefs.theme", dark, tile.id.as_str()));
            let response = ui.interact(at, id, Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            let chosen = *now == tile.id;
            response.widget_info(|| WidgetInfo::selected(Role::Button, true, chosen, &name));
            // A very long name is cut after its second line; the tooltip has all of it.
            let response = response.on_hover_text(tile.name.as_str());
            let picture = Rect::from_min_size(at.min, vec2(each, HIGH));
            let [in_light, in_dark] = &tile.looks;
            paint(ui, picture, if dark { in_dark } else { in_light }, chosen, response.has_focus());
            let top = picture.bottom() + 5.0;
            let sign = if chosen { SIGN } else { 0.0 };
            if chosen {
                let at_start = Rect::from_min_size(pos2(at.left(), top), vec2(12.0, 14.0));
                let turned = if way.turns() { at_start.translate(vec2(at.width() - 12.0, 0.0)) } else { at_start };
                kit::icon::paint(ui.painter(), turned, Icon::Check, 12.0, here.hold);
            }
            let start = if way.turns() { at.right() - sign - laid.size().x } else { at.left() + sign };
            // The colour of the words under the pointer is that of a chosen one.
            let colour = if chosen || response.hovered() { here.text } else { here.quiet };
            ui.painter().with_clip_rect(ui.clip_rect().intersect(at)).galley_with_override_text_color(pos2(start, top), laid, colour);
            if response.clicked() && !chosen {
                sent.extend(item.write(&json!(tile.id.as_str()), state));
            }
            if tile.installed {
                let rows = [MenuRow::new("remove", w.remove_theme.as_str())];
                if panel::context_menu(ui, &response, &name, &rows) == Some("remove") {
                    asked.push(Asked::Library(AppearanceAction::Remove(tile.id.clone())));
                }
            }
        }
    }
}

/// A theme in small: the strip of its frame, a letter on its paper over a line of its accent, and a pane with lines of
/// words.
fn paint(ui: &Ui, at: Rect, theme: &Look, chosen: bool, focused: bool) {
    let here = Look::of(ui);
    let way = Way::of(at);
    let painter = ui.painter();
    painter.rect_filled(at, here.radius, theme.paper);
    // The two ends have the corners of the picture at their outer side.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let round = here.radius.clamp(0.0, 127.0) as u8;
    let first = CornerRadius { nw: round, sw: round, ne: 0, se: 0 };
    let last = CornerRadius { nw: 0, sw: 0, ne: round, se: round };
    let (first, last) = if way.turns() { (last, first) } else { (first, last) };
    let strip = Rect::from_min_size(at.min, vec2(STRIP, at.height()));
    painter.rect_filled(way.rect(strip), first, theme.frame);
    let pane = Rect::from_min_max(pos2(at.right() - PANE, at.top()), at.max);
    painter.rect_filled(way.rect(pane), last, theme.pane);
    let middle = way.rect(Rect::from_min_max(pos2(strip.right(), at.top()), pos2(pane.left(), at.bottom())));
    kit::say(ui, middle.center(), Align2::CENTER_CENTER, "a", font(34.0), theme.ink);
    painter.rect_filled(Rect::from_min_max(pos2(middle.left(), middle.bottom() - 3.0), middle.max), 0.0, theme.hold);
    for (top, colour) in [(9.0, theme.text), (17.0, theme.quiet), (25.0, theme.quiet)] {
        let mark = Rect::from_min_size(pos2(pane.left() + 5.0, at.top() + top), vec2(PANE - 10.0, 3.0));
        painter.rect_filled(way.rect(mark), 2.0, colour);
    }
    painter.rect_stroke(at, here.radius, Stroke::new(1.0, theme.edge), StrokeKind::Outside);
    if chosen {
        painter.rect_stroke(at.expand(2.0), here.radius + 2.0, Stroke::new(2.0, theme.hold), StrokeKind::Outside);
    }
    if focused {
        // Outside the outline of the chosen one, so both show.
        let out = if chosen { 5.0 } else { 2.0 };
        painter.rect_stroke(at.expand(out), here.radius + out, Stroke::new(1.0, here.hold), StrokeKind::Outside);
    }
}
