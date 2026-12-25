//! How a theme becomes a [`Look`]: the one place where the colours craft has no token for are mixed.
//!
//! The theme GlyphCraft brings its own values for all of them ([`LIGHT`], [`DARK`]). For every other theme, and in high
//! contrast, each colour comes from craft's resolved tokens or is mixed from them, and what has to be read is moved away
//! from its ground until it can be: words by craft's least text contrast (4.5, 7 in high contrast), letters by 7.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};

use craft::theme::{ColorToken as T, Contrast, Mode, Rgba, Tokens, contrast_ratio, ensure_contrast, over, relative_luminance, text_contrast_min};
use craft::ui::runtime::env::Env;
use egui::{Color32, Painter, Ui};

use super::theme;
use super::tokens::{DARK, LIGHT, Look};

/// The least contrast of the letters on their paper.
const LETTERS: f64 = 7.0;
/// The least contrast of the letters of a weight nobody drew: lighter, but still a shape to judge.
const BETWEEN: f64 = 3.0;
/// The shades of the height lines between the paper and the letters: the first that has [`ON_PANE`] on the pane.
const LEVELS: [f32; 5] = [0.205, 0.25, 0.3, 0.35, 0.4];
/// The least contrast of a height line on the pane.
const ON_PANE: f64 = 1.12;
/// The largest corner a control gets; a theme of capsules asks for more than any control has.
const ROUNDEST: f32 = 14.0;
/// How many looks are remembered. One takes about 200 bytes.
const REMEMBERED: usize = 256;

/// The looks made so far. A look is made once for each different set of colours and never freed, so that places can hold
/// it as they like. Past [`REMEMBERED`] the oldest is forgotten, not the newest refused: the theme of the moment always
/// shows, and only one that comes back after many others is made a second time.
#[derive(Default)]
struct Looks {
    by_key: HashMap<u64, &'static Look>,
    made: VecDeque<&'static Look>,
}

impl Looks {
    /// The look of the token set `key`, made with `make` the first time.
    fn get(&mut self, key: u64, make: impl FnOnce() -> Look) -> &'static Look {
        if let Some(look) = self.by_key.get(&key) {
            return look;
        }
        let look = make();
        // Sets that differ only in sizes, motion or colours no place uses share a look.
        let kept = match self.made.iter().find(|made| ***made == look) {
            Some(made) => *made,
            None => {
                let made: &'static Look = Box::leak(Box::new(look));
                if self.made.len() >= REMEMBERED {
                    self.made.pop_front();
                }
                self.made.push_back(made);
                made
            }
        };
        if self.by_key.len() >= REMEMBERED {
            self.by_key.clear();
        }
        self.by_key.insert(key, kept);
        kept
    }
}

thread_local! {
    static LOOKS: RefCell<Looks> = RefCell::default();
}

/// The look of the theme `ui` is drawn in.
pub(super) fn of(ui: &Ui) -> &'static Look {
    of_env(&Env::of(ui))
}

/// The look of the window `painter` draws in, for a drawing that is handed no `Ui`.
pub(super) fn of_painter(painter: &Painter) -> &'static Look {
    of_env(&Env::of_root(painter.ctx()))
}

fn of_env(env: &Env) -> &'static Look {
    let view = env.view();
    LOOKS.with_borrow_mut(|looks| looks.get(env.tokens.key(), || from_tokens(env.tokens.tokens(), view.mode(), view.contrast())))
}

/// The look of `tokens`, resolved in `mode` under `contrast`.
pub fn from_tokens(tokens: &Tokens, mode: Mode, contrast: Contrast) -> Look {
    let own = if mode == Mode::Dark { &DARK } else { &LIGHT };
    let is_ours = contrast == Contrast::Standard && theme::pins(own).iter().all(|(token, colour)| tokens.color(*token) == *colour);
    let look = if is_ours { *own } else { mixed(tokens, mode, contrast) };
    let radius = tokens.shape.radius.control.clamp(0.0, ROUNDEST);
    Look {
        radius,
        radius_chip: (radius - 1.0).max(0.0),
        radius_track: if radius > 0.0 { radius + 1.0 } else { 0.0 },
        radius_menu: tokens.shape.radius.surface.clamp(0.0, ROUNDEST),
        ..look
    }
}

/// `a` with the share `t` of `b`.
fn mix(a: Rgba, b: Rgba, t: f32) -> Rgba {
    let ([ar, ag, ab, _], [br, bg, bb, _]) = (a.0, b.0);
    // A float cast to u8 stops at the ends of its range.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let channel = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * t).round() as u8;
    Rgba([channel(ar, br), channel(ag, bg), channel(ab, bb), u8::MAX])
}

fn colour(c: Rgba) -> Color32 {
    let [r, g, b, a] = c.0;
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

/// `wanted` moved until it has `least` contrast on every one of `grounds`; `extreme`, which has, where no shade of
/// `wanted` does.
fn readable(wanted: Rgba, grounds: &[Rgba], least: f64, extreme: Rgba) -> Rgba {
    let moved = grounds.iter().fold(wanted, |c, ground| ensure_contrast(c, *ground, least));
    if grounds.iter().all(|ground| contrast_ratio(moved, *ground) >= least) { moved } else { extreme }
}

/// `wanted` as a ground on `pane`, taken back towards `pane` until every one of `words` keeps its contrast on it.
fn ground(wanted: Rgba, pane: Rgba, words: &[(Rgba, f64)]) -> Rgba {
    let steps = [0.0, 0.25, 0.5, 0.75].map(|t| mix(wanted, pane, t));
    steps.into_iter().find(|c| words.iter().all(|(word, least)| contrast_ratio(*word, *c) >= *least)).unwrap_or(pane)
}

/// White or black: the one on the side of `words`, unless only the other can be read on `pane`.
fn extreme(words: Rgba, pane: Rgba, least: f64) -> Rgba {
    let light = relative_luminance(words) > relative_luminance(pane);
    let (first, second) = if light { (Rgba::WHITE, Rgba::BLACK) } else { (Rgba::BLACK, Rgba::WHITE) };
    if contrast_ratio(first, pane) >= least || contrast_ratio(first, pane) >= contrast_ratio(second, pane) { first } else { second }
}

fn mixed(tokens: &Tokens, mode: Mode, contrast: Contrast) -> Look {
    let dark = mode == Mode::Dark;
    let high = contrast == Contrast::High;
    let least = text_contrast_min(contrast);
    // A ground words stand on only while something is held or under the pointer.
    let passing = least * 0.8;

    // Grounds. A bar or a paper on the other side of the words than the pane takes the pane's colour: the same words
    // stand on all three.
    let pane = tokens.color(T::SurfacePanel).with_alpha(u8::MAX);
    let on_pane = |token: T| over(tokens.color(token), pane);
    let end = extreme(on_pane(T::TextNormal), pane, least);
    let same_side = |c: Rgba| if contrast_ratio(end, c) >= least { c } else { pane };
    let frame = same_side(on_pane(T::SurfaceChrome));
    let paper = same_side(on_pane(T::SurfaceSunken));
    let grounds = [frame, pane, paper];
    let word = |token: T| readable(on_pane(token), &grounds, least, end);

    // Words, letters, the accent.
    let text = word(T::TextNormal);
    let quiet = word(T::TextMuted);
    let ink = readable(text, &[paper], LETTERS, end);
    let hold = word(T::AccentIndicator);
    let on_hold = over(tokens.color(T::TextOnAccentIndicator), hold);
    let on_hold = readable(on_hold, &[hold], least, extreme(on_hold, hold, least));
    let hover = ground(on_pane(T::StateHover), pane, &[(text, passing), (quiet, BETWEEN)]);
    let soft = ground(on_pane(T::AccentSoft), pane, &[(text, passing), (hold, BETWEEN)]);
    let icon = mix(text, quiet, 0.5);

    // Lines, dots and pale letters: shades between the paper and the letters, stronger in high contrast.
    let shade = |t: f32| mix(paper, ink, if high { (t * 1.6).min(1.0) } else { t });
    let [pale, track] = if dark { [0.28, 0.27] } else { [0.24, 0.23] };
    let between = readable(shade(0.545), &[paper], if high { least } else { BETWEEN }, end);
    // The heights go on over the pane of the line in use, which in some themes is as dark as they are.
    let level = LEVELS.map(shade).into_iter().find(|c| contrast_ratio(*c, pane) >= ON_PANE).unwrap_or_else(|| shade(LEVELS[0]));
    let accent = |t: f32| mix(paper, hold, t);
    let warn = tokens.color(T::StatusWarnSolid);

    Look {
        dark,
        frame: colour(frame),
        pane: colour(pane),
        paper: colour(paper),
        ink: colour(ink),
        text: colour(text),
        quiet: colour(quiet),
        icon: colour(icon),
        line: colour(on_pane(T::LineDivider)),
        split: colour(on_pane(T::LineBorder)),
        edge: colour(on_pane(T::LineControlEdge)),
        hover: colour(hover),
        hold: colour(hold),
        soft: colour(soft),
        on_hold: colour(on_hold),
        hair: colour(shade(0.093)),
        level: colour(level),
        pale: colour(shade(pale)),
        between: colour(between),
        side: colour(accent(if dark { 0.34 } else { 0.28 })),
        side_rest: colour(shade(0.078)),
        wider: colour(mix(paper, warn, 0.45)),
        track: colour(shade(track)),
        dot: colour(shade(0.42)),
        dot_drawn: colour(icon),
        bad: colour(word(T::StatusBadText)),
        warn: colour(word(T::StatusWarnText)),
        good: colour(word(T::StatusGoodText)),
        unsaved: colour(warn),
        marks: [T::StatusWarnSolid, T::StatusBadSolid, T::StatusGoodSolid].map(|token| colour(tokens.color(token))),
        shade: colour(tokens.color(T::SurfaceShadow)),
        veil: colour(tokens.color(T::SurfaceScrim)),
        ..if dark { DARK } else { LIGHT }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
mod tests {
    use craft::theme::{Appearance, Size, TextSize, ThemeDef, builtins, resolve};

    use super::*;

    fn rgba(c: Color32) -> Rgba {
        Rgba(c.to_srgba_unmultiplied())
    }

    fn look(theme: &ThemeDef, mode: Mode, contrast: Contrast) -> Look {
        let appearance = Appearance { mode, contrast, size: Size::Compact, text_size: TextSize::Small, reduced_motion: false };
        let resolved = resolve(theme, appearance, None);
        from_tokens(&resolved.tokens, resolved.variant_used, contrast)
    }

    /// Every theme of the family, and ours, in light and dark, in standard and high contrast: words and letters can be
    /// read on every ground they stand on.
    #[test]
    fn words_and_letters_can_be_read_in_every_theme() {
        let ours = theme::own().unwrap();
        for def in builtins().iter().chain([&*ours.def]) {
            for (mode, contrast) in
                [(Mode::Light, Contrast::Standard), (Mode::Dark, Contrast::Standard), (Mode::Light, Contrast::High), (Mode::Dark, Contrast::High)]
            {
                let l = look(def, mode, contrast);
                let least = text_contrast_min(contrast);
                let check = |what: &str, word: Color32, on: Color32, least: f64| {
                    let ratio = contrast_ratio(rgba(word), rgba(on));
                    assert!(ratio >= least, "{} {mode:?} {contrast:?}: {what} has {ratio:.2} of {least}", def.name);
                };
                for (ground, on) in [("frame", l.frame), ("pane", l.pane), ("paper", l.paper)] {
                    for (word, c) in [("text", l.text), ("quiet", l.quiet), ("hold", l.hold), ("bad", l.bad), ("warn", l.warn), ("good", l.good)] {
                        check(&format!("{word} on {ground}"), c, on, least);
                    }
                }
                check("a letter on paper", l.ink, l.paper, LETTERS);
                check("a letter between two weights", l.between, l.paper, BETWEEN);
                check("words on the accent", l.on_hold, l.hold, least);
                check("words under the pointer", l.text, l.hover, 3.5);
                check("words of what is held", l.text, l.soft, 3.5);
                check("the accent of what is held", l.hold, l.soft, BETWEEN);
                // The heights show more than the lines beside them, on the paper and on the band of the line in use, and less than
                // a letter nobody drew.
                let seen = |c: Color32, on: Color32| contrast_ratio(rgba(c), rgba(on));
                assert!(seen(l.level, l.paper) > seen(l.hair, l.paper), "{} {mode:?} {contrast:?}", def.name);
                assert!(seen(l.level, l.pane) > 1.1 && seen(l.level, l.paper) < seen(l.between, l.paper), "{} {mode:?} {contrast:?}", def.name);
                assert!(l.pale != l.paper && l.hair != l.paper && l.side != l.side_rest, "{}", def.name);
            }
        }
    }

    /// The look the window was designed with comes out of our theme unchanged; in high contrast it is a stronger one.
    #[test]
    fn our_theme_gives_the_designed_look() {
        let ours = theme::own().unwrap();
        assert_eq!(look(&ours.def, Mode::Light, Contrast::Standard), LIGHT);
        assert_eq!(look(&ours.def, Mode::Dark, Contrast::Standard), DARK);
        assert_ne!(look(&ours.def, Mode::Light, Contrast::High), LIGHT);
    }

    /// More looks than are remembered, as when a colour is dragged: each shows its own colours, the last one too.
    #[test]
    fn the_newest_look_shows_past_the_limit() {
        let mut looks = Looks::default();
        for n in 0..(REMEMBERED as u32 * 3) {
            let [_, r, g, b] = n.to_be_bytes();
            let paper = colour(Rgba([r, g, b, u8::MAX]));
            let made = looks.get(u64::from(n), || Look { paper, ..LIGHT });
            assert_eq!(made.paper, paper);
            assert!(std::ptr::eq(made, looks.get(u64::from(n), || panic!("made twice"))));
        }
        assert!(looks.made.len() <= REMEMBERED && looks.by_key.len() <= REMEMBERED);
        let last = **looks.made.back().unwrap();
        let _ = looks.get(u64::MAX, || last);
        assert_eq!(looks.made.iter().filter(|made| ***made == last).count(), 1, "equal looks are one");
    }

    /// A colour of its own anywhere in a place would stay as it is under another theme.
    #[test]
    fn no_place_has_a_colour_of_its_own() {
        const MAKERS: [&str; 8] = ["from_rgb", "from_gray", "from_black", "from_white", "rgb(", "hex_color!", "from_hex", "Color32::from"];
        const NAMED: [&str; 14] =
            ["WHITE", "BLACK", "GRAY", "DARK_GRAY", "LIGHT_GRAY", "RED", "DARK_RED", "GREEN", "BLUE", "YELLOW", "ORANGE", "BROWN", "GOLD", "PURPLE"];
        fn walk(dir: &std::path::Path, found: &mut Vec<String>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(&path, found);
                    continue;
                }
                let name = path.file_name().unwrap().to_string_lossy().into_owned();
                if ["tokens.rs", "looks.rs"].contains(&name.as_str()) || name.ends_with("tests.rs") || name == "testing.rs" {
                    continue;
                }
                let text = std::fs::read_to_string(&path).unwrap();
                let code = text.split("\nmod tests {").next().unwrap_or_default();
                for (n, line) in code.lines().enumerate().filter(|(_, line)| !line.trim_start().starts_with("//")) {
                    let named = NAMED.iter().any(|name| line.contains(&format!("Color32::{name}")));
                    // `"#1a2b3c"`; a comment of feature code, `"# …"`, and a number, `"#{index}"`, have no digit there.
                    let written = line.split("\"#").skip(1).any(|rest| rest.starts_with(|c: char| c.is_ascii_hexdigit()));
                    if named || written || MAKERS.iter().any(|maker| line.contains(maker)) {
                        found.push(format!("{}:{}: {}", path.display(), n + 1, line.trim()));
                    }
                }
            }
        }
        let mut found = Vec::new();
        walk(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/places"), &mut found);
        assert!(found.is_empty(), "take these from Look:\n{}", found.join("\n"));
    }
}
