//! 5.5.4 What Korean syllables consist of: their letters in six layouts, with the vowel at the right, below or on both
//! sides, each without and with a final. ㄲ, ㅐ and ㄺ are glyphs of their own, made of the 24 letters; ㅘ and its kind stand
//! in two places.

use glyphcraft_geom::Rect;
use glyphcraft_glyphdata::hangul::{self, Role};
use glyphcraft_glyphdata::{GlyphData, code_point_name, parse_code_point_name};
use glyphcraft_model::{Font, Glyph};

use crate::build::{Form, Made, Part, Recipe, Source};

/// The box the largest syllables fill, in thousandths of the em. All boxes here are measured in it.
const FACE: Rect = Rect::new(40.0, -80.0, 930.0, 830.0);

pub(crate) struct Hangul<'d> {
    data: &'d GlyphData,
}

/// Where a vowel stands.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Right,
    Below,
    Both,
}

impl Side {
    fn of(vowel: u32) -> Side {
        match char::from_u32(vowel) {
            Some('ㅗ' | 'ㅛ' | 'ㅜ' | 'ㅠ' | 'ㅡ') => Side::Below,
            Some('ㅘ' | 'ㅙ' | 'ㅚ' | 'ㅝ' | 'ㅞ' | 'ㅟ' | 'ㅢ') => Side::Both,
            _ => Side::Right,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Side::Right => "right",
            Side::Below => "below",
            Side::Both => "both",
        }
    }
}

/// Where in the syllables of a kind a letter stands, from the general to the specific. `vowel` is that of the syllable.
fn places(role: Role, vowel: u32, closed: bool) -> Vec<String> {
    let side = Side::of(vowel).name();
    let end = if closed { "final" } else { "open" };
    let letter = char::from_u32(vowel).unwrap_or_default();
    match role {
        Role::Initial => vec!["initial".into(), format!("initial/{side}"), format!("initial/{side}/{end}"), format!("initial/{side}/{end}/{letter}")],
        Role::Vowel => vec!["vowel".into(), format!("vowel/{side}"), format!("vowel/{side}/{end}")],
        Role::Final => vec!["final".into(), format!("final/{side}"), format!("final/{side}/{letter}")],
    }
}

/// Letters that behave alike beside others.
fn kin(letter: u32) -> &'static str {
    match char::from_u32(letter) {
        Some('ㅊ' | 'ㅎ') => "tall",
        Some('ㄱ' | 'ㅋ') => "open below",
        Some('ㄴ' | 'ㄷ' | 'ㄹ' | 'ㅌ') => "flat below",
        Some('ㅁ' | 'ㅂ' | 'ㅍ') => "square",
        Some('ㅅ' | 'ㅈ') => "legs",
        Some('ㅇ') => "round",
        Some('ㅏ' | 'ㅑ') => "branch right",
        Some('ㅓ' | 'ㅕ') => "branch left",
        Some('ㅐ' | 'ㅒ') => "two stems, joined",
        Some('ㅔ' | 'ㅖ') => "two stems",
        Some('ㅗ' | 'ㅛ') => "branch up",
        Some('ㅜ' | 'ㅠ') => "branch down",
        Some('ㅡ') => "bar",
        Some('ㅣ') => "stem",
        _ => "pair",
    }
}

fn is_tall(letter: u32) -> bool {
    kin(letter) == "tall"
}

/// From where to where a vowel at the right reaches across.
fn across(vowel: u32) -> (f64, f64) {
    match kin(vowel) {
        "branch right" => (670.0, 925.0),
        "branch left" => (635.0, 860.0),
        "two stems, joined" => (585.0, 860.0),
        "two stems" => (533.0, 860.0),
        _ => (788.0, 860.0),
    }
}

/// From where to where the initial and a vowel below it reach in height, by the layout.
fn heights(low: u32, side: Side, closed: bool, tall: bool) -> ((f64, f64), (f64, f64)) {
    let (initial, vowel) = match (kin(low), side, closed) {
        ("branch up", Side::Below, false) => ((305.0, 770.0), (45.0, 290.0)),
        ("branch up", Side::Below, true) => ((450.0, 790.0), (275.0, 435.0)),
        ("branch up", _, false) => ((330.0, 745.0), (95.0, 310.0)),
        ("branch up", _, true) => ((470.0, 785.0), (290.0, 455.0)),
        ("branch down", Side::Below, false) => ((385.0, 785.0), (-75.0, 350.0)),
        ("branch down", Side::Below, true) => ((455.0, 795.0), (215.0, 425.0)),
        ("branch down", _, false) => ((345.0, 760.0), (-65.0, 310.0)),
        ("branch down", _, true) => ((475.0, 790.0), (225.0, 445.0)),
        (_, Side::Below, false) => ((200.0, 750.0), (60.0, 128.0)),
        (_, Side::Below, true) => ((395.0, 785.0), (285.0, 353.0)),
        (_, _, false) => ((235.0, 745.0), (90.0, 158.0)),
        (_, _, true) => ((410.0, 780.0), (300.0, 368.0)),
    };
    // The stroke on top of ㅊ and ㅎ takes height, which the letter gets from above and below.
    if !tall {
        return (initial, vowel);
    }
    let gap = if kin(low) == "branch up" { 35.0 } else { 0.0 };
    ((initial.0 - 40.0, (initial.1 + 60.0).min(828.0)), (vowel.0, vowel.1 - gap))
}

impl<'d> Hangul<'d> {
    pub(crate) fn new(data: &'d GlyphData) -> Self {
        Hangul { data }
    }

    fn part(&self, letter: u32, frame: Rect, places: Vec<String>) -> Part {
        let made = hangul::made_of(letter).map_or(Made::Drawn, |two| Made::Shared(Box::new(self.pair(two))));
        Part { letter: code_point_name(letter), kin: kin(letter), places, frame, blank: (self.data.nice_name(letter), Some(letter)), made }
    }

    /// A letter made of two that stand beside each other.
    fn pair(&self, [first, second]: [u32; 2]) -> Recipe {
        let frames = if Side::of(first) == Side::Right && first >= 'ㅏ' as u32 {
            // The branch of ㅏ meets the stem of ㅣ; that of ㅓ points away from it.
            let (x1, stem) = if kin(first) == "branch right" { (545.0, 530.0) } else { (520.0, 585.0) };
            [Rect::new(330.0, -38.0, x1, 805.0), Rect::new(stem, -78.0, stem + 72.0, 827.0)]
        } else {
            let high = |letter: u32| if is_tall(letter) { (30.0, 770.0) } else { (60.0, 700.0) };
            let frame = |x0: f64, x1: f64, letter: u32| Rect::new(x0, high(letter).0, x1, high(letter).1);
            [frame(75.0, 470.0, first), frame(500.0, 895.0, second)]
        };
        let layout = Some("hangul/pair".to_string());
        let parts = [first, second].into_iter().zip(frames).map(|(letter, frame)| self.part(letter, frame, Vec::new())).collect();
        Recipe { layout, script: "hangul", face: FACE, parts }
    }

    fn syllable(&self, of: hangul::Syllable) -> Recipe {
        let (side, closed) = (Side::of(of.vowel), of.last.is_some());
        let (tall, double) = (is_tall(of.initial), hangul::made_of(of.initial).is_some());
        let of_vowel = places(Role::Vowel, of.vowel, closed);
        let mut parts = Vec::new();
        let left = |from: f64| if double { from - 20.0 } else { from };
        let upright = (if closed { 300.0 } else { -78.0 }, 827.0);
        match (side, hangul::made_of(of.vowel)) {
            (Side::Both, Some([low, right])) => {
                let (x0, x1) = across(right);
                let (high, wide) = heights(low, side, closed, tall);
                let below = Rect::new(45.0, wide.0, x0 - 35.0, wide.1);
                let beside = Rect::new(x0, upright.0, x1, upright.1);
                let two = vec![self.part(low, below, of_vowel.clone()), self.part(right, beside, of_vowel.clone())];
                parts.push(self.part(of.initial, Rect::new(left(85.0), high.0, x0 - 60.0, high.1), Vec::new()));
                parts.push(Part { made: Made::Apart(two), ..self.part(of.vowel, below.union(beside), of_vowel) });
            }
            (Side::Below, _) => {
                let (high, wide) = heights(of.vowel, side, closed, tall);
                parts.push(self.part(of.initial, Rect::new(left(130.0), high.0, 800.0, high.1), Vec::new()));
                parts.push(self.part(of.vowel, Rect::new(50.0, wide.0, 870.0, wide.1), of_vowel));
            }
            _ => {
                let (x0, x1) = across(of.vowel);
                let high = match (closed, tall) {
                    (false, false) => (100.0, 745.0),
                    (false, true) => (120.0, 815.0),
                    (true, false) => (315.0, 775.0),
                    (true, true) => (275.0, 827.0),
                };
                // The branch of ㅓ points into the room beside the initial.
                let gap = if kin(of.vowel) == "branch left" { 40.0 } else { 60.0 };
                parts.push(self.part(of.initial, Rect::new(left(85.0), high.0, x0 - gap, high.1), Vec::new()));
                parts.push(self.part(of.vowel, Rect::new(x0, upright.0, x1, upright.1), of_vowel));
            }
        }
        if let Some(initial) = parts.first_mut() {
            initial.places = places(Role::Initial, of.vowel, closed);
        }
        if let Some(last) = of.last {
            let top = match side {
                Side::Right => 245.0,
                Side::Below => 200.0,
                Side::Both => 208.0,
            };
            let (x0, x1) = if side == Side::Below { (135.0, 785.0) } else { (165.0, 815.0) };
            let more = if hangul::made_of(last).is_some() { 30.0 } else { 0.0 };
            parts.push(self.part(last, Rect::new(x0 - more, -75.0, x1 + more, top), places(Role::Final, of.vowel, closed)));
        }
        let layout = Some(format!("hangul/{}/{}", side.name(), if closed { "final" } else { "open" }));
        Recipe { layout, script: "hangul", face: FACE, parts }
    }

    /// ㅘ or one of its kind by itself.
    fn both(&self, [low, right]: [u32; 2]) -> Recipe {
        let (x0, x1) = across(right);
        let (_, wide) = heights(low, Side::Both, false, false);
        let below = self.part(low, Rect::new(45.0, wide.0, x0 - 35.0, wide.1 + 60.0), Vec::new());
        let beside = self.part(right, Rect::new(x0, -78.0, x1, 827.0), Vec::new());
        Recipe { layout: Some("hangul/vowel on both sides".into()), script: "hangul", face: FACE, parts: vec![below, beside] }
    }
}

impl Source for Hangul<'_> {
    fn recipe(&self, glyph: &Glyph) -> Option<Recipe> {
        let known = || parse_code_point_name(&glyph.name).or_else(|| self.data.record(&glyph.name).filter(|_| glyph.name.ends_with("-ko"))?.unicode);
        let code = glyph.unicodes.first().copied().or_else(known)?;
        if let Some(of) = hangul::syllable(code) {
            return Some(self.syllable(of));
        }
        let two = hangul::made_of(code)?;
        Some(if Side::of(code) == Side::Both { self.both(two) } else { self.pair(two) })
    }

    /// A jamo of the block Hangul Jamo is the form for its role: `kiyeokCho-ko` that of every initial ㄱ. An ending that is an
    /// example syllable says more: `kiyeokCho-ko.man` is the initial ㄱ of syllables like 만.
    fn stands_for(&self, _font: &Font, glyph: &Glyph) -> Vec<Form> {
        let form = |letter: u32, places: Vec<String>| vec![Form { letter: code_point_name(letter), places }];
        let role_place = |role: Role| match role {
            Role::Initial => "initial".to_string(),
            Role::Vowel => "vowel".to_string(),
            Role::Final => "final".to_string(),
        };
        if let Some(code) = glyph.unicodes.first().copied().or_else(|| parse_code_point_name(&glyph.name)) {
            if hangul::is_letter(code) {
                return form(code, Vec::new());
            }
            return hangul::jamo(code).map(|(letter, role)| form(letter, vec![role_place(role)])).unwrap_or_default();
        }
        let (base, end) = glyph.name.split_once('.').map_or((glyph.name.as_str(), None), |(base, end)| (base, Some(end)));
        let Some((letter, role)) = hangul::named(base) else { return Vec::new() };
        match (role, end) {
            (None, None) => form(letter, Vec::new()),
            (Some(role), None) => form(letter, vec![role_place(role)]),
            (Some(role), Some(end)) => {
                let example = self.data.record(&format!("{end}-ko")).and_then(|record| record.unicode).and_then(hangul::syllable);
                let Some(example) = example.filter(|of| role != Role::Final || of.last.is_some()) else { return Vec::new() };
                // For the layout of the example, and more so for the vowel it has.
                let of_example = places(role, example.vowel, example.last.is_some());
                let general = if role == Role::Final { 1 } else { 2 };
                form(letter, of_example.into_iter().skip(general).collect())
            }
            (None, Some(_)) => Vec::new(),
        }
    }
}
