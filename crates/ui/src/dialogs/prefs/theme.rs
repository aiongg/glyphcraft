//! The themes as pictures, one set for light and one for dark. A press picks a theme; a right click on one that came from
//! a file offers to remove it.

use craft::theme::{Appearance, Contrast, Mode, Size, TextSize, ThemeId, Variants, builtins, resolve};
use craft::theme_store::AppearanceAction;
use egui::{Align2, Rect, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use serde_json::json;

use super::Asked;
use super::table::{Item, State};
use super::words::PrefsWords;
use crate::app::{GlyphCraftApp, Msg};
use crate::places::kit::panel::{self, MenuRow};
use crate::places::kit::{self, Icon, Way};
use crate::places::looks;
use crate::places::tokens::{Look, font, part};

/// The size of a picture, the line with the name under it, and the room between tiles.
const WIDE: f32 = 128.0;
const HIGH: f32 = 64.0;
const NAME: f32 = 20.0;
const GAP: f32 = 8.0;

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

/// The tiles for the light or the dark theme, as `item` says.
pub fn show(ui: &mut Ui, tiles: &Tiles, item: Item, state: &State, w: &PrefsWords, sent: &mut Vec<Msg>, asked: &mut Vec<Asked>) {
    let dark = item == Item::DarkTheme;
    let now = if dark { &state.shown.theme.dark } else { &state.shown.theme.light };
    let set = if dark { w.dark.as_str() } else { w.light.as_str() };
    let fitting: Vec<&Tile> =
        tiles.tiles.iter().filter(|tile| if dark { tile.variants != Variants::LightOnly } else { tile.variants != Variants::DarkOnly }).collect();
    let wide = ui.available_width();
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let per = (((wide + GAP) / (WIDE + GAP)).floor() as usize).max(1);
    for chunk in fitting.chunks(per) {
        // A name too long for one line under its picture takes a second one, and the whole row is as high.
        let text = Look::of(ui).text;
        let names: Vec<_> = chunk.iter().map(|tile| kit::lay_lines(ui.painter(), &tile.name, font(part::TEXT), text, WIDE)).collect();
        let below = names.iter().map(|laid| laid.size().y).fold(NAME, f32::max).min(2.0 * NAME);
        let row = ui.allocate_space(vec2(wide, HIGH + below + GAP)).1;
        let way = Way::of(row);
        let mut left = row.left();
        for (tile, laid) in chunk.iter().zip(names) {
            let at = Rect::from_min_size(pos2(left, row.top()), vec2(WIDE, HIGH + below));
            left += WIDE + GAP;
            let at = way.rect(at);
            let name = w.in_set.fill(&[("color", &tile.name), ("set", set)]);
            let id = ui.scope_id().with(("prefs.theme", dark, tile.id.as_str()));
            let response = ui.interact(at, id, Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            let chosen = *now == tile.id;
            response.widget_info(|| WidgetInfo::selected(Role::Button, true, chosen, &name));
            // A very long name is cut after its second line; the tooltip has all of it.
            let response = response.on_hover_text(tile.name.as_str());
            let picture = Rect::from_min_size(at.min, vec2(WIDE, HIGH));
            let [in_light, in_dark] = &tile.looks;
            paint(ui, picture, if dark { in_dark } else { in_light }, chosen, response.has_focus());
            let start = if way.turns() { at.right() - laid.size().x } else { at.left() };
            ui.painter().with_clip_rect(ui.clip_rect().intersect(at)).galley(pos2(start, picture.bottom() + 2.0), laid, text);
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

/// A theme in small: its pane, its paper with letters on it, its accent.
fn paint(ui: &Ui, at: Rect, theme: &Look, chosen: bool, focused: bool) {
    let here = Look::of(ui);
    let way = Way::of(at);
    let painter = ui.painter();
    painter.rect_filled(at, here.radius, theme.pane);
    let paper = Rect::from_min_max(pos2(at.left() + 30.0, at.top() + 10.0), pos2(at.right() - 8.0, at.bottom() - 8.0));
    let paper = way.rect(paper);
    painter.rect_filled(paper, 2.0, theme.paper);
    kit::say(ui, paper.center(), Align2::CENTER_CENTER, "Aa", font(22.0), theme.ink);
    for (nth, colour) in [theme.text, theme.quiet, theme.hold].into_iter().enumerate() {
        #[allow(clippy::cast_precision_loss)]
        let top = at.top() + 14.0 + 10.0 * nth as f32;
        let mark = Rect::from_min_size(pos2(at.left() + 8.0, top), vec2(16.0, 4.0));
        painter.rect_filled(way.rect(mark), 2.0, colour);
    }
    let edge = if chosen { Stroke::new(2.0, here.hold) } else { Stroke::new(1.0, here.edge) };
    painter.rect_stroke(at, here.radius, edge, StrokeKind::Inside);
    if focused {
        painter.rect_stroke(at.expand(2.0), here.radius, Stroke::new(1.0, here.hold), StrokeKind::Outside);
    }
    if chosen {
        let sign = way.rect(Rect::from_min_size(pos2(at.right() - 20.0, at.top() + 4.0), vec2(16.0, 16.0)));
        painter.circle_filled(sign.center(), 8.0, here.hold);
        kit::icon::paint(painter, sign.shrink(2.0), Icon::Check, 12.0, here.on_hold);
    }
}
