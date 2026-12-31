//! 5.5.4 What Korean syllables consist of: their letters in six layouts, with the vowel at the right, below or on both
//! sides, each without and with a final. ㄲ, ㅐ and ㄺ are glyphs of their own, made of the 24 letters; ㅘ and its kind stand
//! in two places.

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use glyphcraft_geom::Rect;
use glyphcraft_glyphdata::hangul::{self, Role};
use glyphcraft_glyphdata::{GlyphData, code_point_name, parse_code_point_name};
use glyphcraft_model::{Font, Glyph};

use crate::build::{Form, Made, Offered, Part, Recipe, Source};

/// The box all boxes here are measured in, with the same room at its left and right: the largest syllables fill it, and only the
/// branch of ㅏ reaches a little further.
const FACE: Rect = Rect::new(37.0, -80.0, 883.0, 830.0);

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
        Role::Initial => vec![
            "initial".into(),
            format!("initial/{side}"),
            format!("initial/{side}/{end}"),
            format!("initial/{side}/{letter}"),
            format!("initial/{side}/{end}/{letter}"),
        ],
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

/// The consonants as they fill a box, for the tables below: ㄱㅋ, ㄴㄷㄹㅌ, ㅁㅂ, ㅍ, ㅅㅈ, ㅇ, ㅊㅎ, and those made of two.
fn class(letter: u32) -> usize {
    match (kin(letter), char::from_u32(letter)) {
        ("open below", _) => 0,
        ("flat below", _) => 1,
        (_, Some('ㅍ')) => 3,
        ("square", _) => 2,
        ("legs", _) => 4,
        ("round", _) => 5,
        ("tall", _) => 6,
        _ => 7,
    }
}

type ByClass = [f64; 8];

fn at(table: ByClass, class: usize) -> f64 {
    table.get(class).copied().unwrap_or_default()
}

/// From where to where an initial reaches across, beside a vowel at the right, above one below it, and above ㅘ and its kind.
fn initial_across(right: Option<&str>, low: bool, class: usize) -> (f64, f64) {
    const LEFT_ALONE: ByClass = [136.0, 153.0, 150.0, 125.0, 92.0, 138.0, 96.0, 113.0];
    const RIGHT_ALONE: ByClass = [764.0, 776.0, 765.0, 791.0, 824.0, 778.0, 820.0, 804.0];
    const LEFT: ByClass = [60.0, 88.0, 86.0, 43.0, 40.0, 63.0, 46.0, 48.0];
    const LEFT_ABOVE: ByClass = [85.0, 105.0, 100.0, 75.0, 58.0, 82.0, 58.0, 62.0];
    let Some(right) = right else { return (at(LEFT_ALONE, class), at(RIGHT_ALONE, class)) };
    let to: ByClass = match (right, low) {
        ("branch right", false) => [512.0, 545.0, 504.0, 605.0, 585.0, 517.0, 575.0, 610.0],
        // The branch of ㅓ points into the letter, or to it.
        ("branch left", false) => [500.0, 520.0, 499.0, 595.0, 590.0, 505.0, 585.0, 520.0],
        ("two stems, joined", false) => [442.0, 478.0, 430.0, 500.0, 505.0, 447.0, 500.0, 500.0],
        ("two stems", false) => [437.0, 455.0, 428.0, 500.0, 500.0, 440.0, 498.0, 455.0],
        (_, false) => [528.0, 590.0, 520.0, 635.0, 613.0, 542.0, 616.0, 640.0],
        ("branch right" | "branch left", true) => [547.0, 563.0, 550.0, 588.0, 590.0, 560.0, 594.0, 606.0],
        ("two stems, joined" | "two stems", true) => [463.0, 480.0, 460.0, 494.0, 505.0, 477.0, 503.0, 515.0],
        (_, true) => [565.0, 585.0, 570.0, 610.0, 615.0, 582.0, 620.0, 630.0],
    };
    let more = match (right, low) {
        ("stem", false) => 12.0,
        ("stem", true) => 18.0,
        ("two stems, joined" | "two stems", true) => -10.0,
        _ => 0.0,
    };
    (at(if low { LEFT_ABOVE } else { LEFT }, class) + more, at(to, class))
}

/// From where to where an initial reaches in height. `low` is the vowel below it; over a `dense` final it stands higher.
fn initial_high(low: Option<u32>, side: Side, closed: bool, dense: bool, class: usize) -> (f64, f64) {
    // How far ㅁ reaches, and how far the leg of ㄱ comes down.
    let (y0, y1, leg) = match (low.map(kin), side, closed) {
        (Some("branch up"), Side::Below, false) => (313.0, 757.0, 230.0),
        (Some("branch down"), Side::Below, false) => (411.0, 780.0, 335.0),
        (Some(_), Side::Below, false) => (305.0, 755.0, 200.0),
        (Some("branch up"), Side::Below, true) => (474.0, 798.0, 448.0),
        (Some("branch down"), Side::Below, true) => (475.0, 798.0, 422.0),
        (Some(_), Side::Below, true) => (477.0, 800.0, 408.0),
        (Some("branch up"), _, false) => (357.0, 747.0, 318.0),
        (Some("branch down"), _, false) => (440.0, 777.0, 384.0),
        (Some(_), _, false) => (372.0, 750.0, 315.0),
        (Some("branch up"), _, true) => (476.0, 784.0, 450.0),
        (Some("branch down"), _, true) => (486.0, 784.0, 440.0),
        (Some(_), _, true) => (477.0, 785.0, 405.0),
        (None, _, false) => (147.0, 745.0, 95.0),
        (None, _, true) => (352.0, 764.0, 300.0),
    };
    // By how much the others go beyond ㅁ.
    let down: ByClass = match (low, closed) {
        (Some(_), true) => [0.0, -15.0, 0.0, -10.0, -16.0, -19.0, -68.0, -4.0],
        (_, true) => [0.0, -8.0, 0.0, -16.0, -40.0, -6.0, -60.0, -16.0],
        _ => [0.0, -15.0, 0.0, 0.0, -20.0, -17.0, -65.0, 0.0],
    };
    let up: ByClass = [-6.0, 3.0, 0.0, -9.0, 5.0, 10.0, 54.0, -5.0];
    let rise = if dense { (46.0, 8.0) } else { (0.0, 0.0) };
    let foot = if class == 0 { leg } else { y0 + at(down, class) };
    (foot + rise.0, (y1 + at(up, class) + rise.1).min(828.0))
}

/// From where to where the vowel `low` reaches in height, under the initial `letter` from `y0` to `y1` and over a final up to
/// `last`.
fn low_high(low: u32, side: Side, (letter, y0, y1): (u32, f64, f64), last: Option<f64>, dense: bool) -> (f64, f64) {
    let both = side == Side::Both;
    // What ㄱ leaves open below lets the vowel come up, and ㅊ and ㅎ press it down.
    let by_class = |open: f64, tall: f64| match kin(letter) {
        "open below" => open,
        "tall" => tall,
        _ => 0.0,
    };
    let rise = if dense { 50.0 } else { 0.0 };
    match kin(low) {
        "branch up" => {
            let foot = match (last, both) {
                (Some(last), false) => last + 82.0 + by_class(26.0, -30.0),
                (Some(last), true) => last + 92.0 + by_class(12.0, -28.0),
                (None, true) => 110.0,
                (None, false) => 38.0,
            };
            // It meets the letter, and goes up beside the leg of ㄱ.
            let into = match char::from_u32(letter) {
                Some('ㄱ') => 0.36 * (y1 - y0),
                Some('ㅋ') => 0.18 * (y1 - y0),
                _ => 10.0,
            };
            (foot, y0 + into)
        }
        "branch down" => {
            let top = match (last.is_some(), both) {
                (false, false) => 302.0 + by_class(56.0, -40.0),
                (false, true) => 360.0 + by_class(44.0, -44.0),
                (true, false) => 386.0 + by_class(54.0, -34.0),
                (true, true) => 408.0 + by_class(52.0, -28.0),
            };
            (last.map_or(if both { -50.0 } else { -78.0 }, |last| last - 10.0), top + rise)
        }
        _ => {
            let foot = match (last.is_some(), both) {
                (false, false) => 42.0 + by_class(9.0, -7.0),
                (false, true) => 125.0 + by_class(20.0, -15.0),
                (true, false) => 313.0 + by_class(44.0, -35.0),
                (true, true) => 325.0 + by_class(33.0, -33.0),
            };
            (foot + rise, foot + rise + 69.0)
        }
    }
}

/// From where to where a vowel at the right reaches across, by itself and beside one below the initial.
fn right_across(vowel: u32, low: bool) -> (f64, f64) {
    match (kin(vowel), low) {
        ("branch right", _) => (662.0, 891.0),
        ("branch left", false) => (532.0, 794.0),
        ("branch left", true) => (640.0, 794.0),
        ("two stems, joined", false) => (540.0, 819.0),
        ("two stems, joined", true) => (548.0, 814.0),
        ("two stems", false) => (478.0, 819.0),
        ("two stems", true) => (536.0, 815.0),
        (_, false) => (708.0, 791.0),
        (_, true) => (705.0, 788.0),
    }
}

/// Whether a final has so many strokes one above the other that it gets more height.
fn is_dense(last: u32) -> bool {
    hangul::basics(last).iter().any(|at| hangul::BASIC.get(*at).copied().and_then(char::from_u32).is_some_and(|c| "ㄹㅂㅌㅎㅊ".contains(c)))
}

/// The box of a final.
fn final_box(last: u32, side: Side, right: Option<&str>) -> Rect {
    const LEFT: ByClass = [164.0, 184.0, 184.0, 151.0, 138.0, 166.0, 146.0, 128.0];
    const RIGHT: ByClass = [752.0, 782.0, 752.0, 777.0, 812.0, 761.0, 797.0, 812.0];
    const FOOT: ByClass = [-78.0, -64.0, -66.0, -69.0, -74.0, -76.0, -76.0, -78.0];
    const TOP: ByClass = [244.0, 246.0, 256.0, 262.0, 262.0, 264.0, 288.0, 266.0];
    let class = class(last);
    let (x0, x1) = match right {
        None => (at(LEFT, class) - 24.0, at(RIGHT, class) + 6.0),
        Some("branch right") => (at(LEFT, class), at(RIGHT, class)),
        Some(_) => (at(LEFT, class) + 20.0, at(RIGHT, class) + 24.0),
    };
    let top = if is_dense(last) { 314.0 } else { at(TOP, class) };
    Rect::new(x0, at(FOOT, class), x1, if side == Side::Right { top } else { top - 28.0 })
}

impl<'d> Hangul<'d> {
    pub(crate) fn new(data: &'d GlyphData) -> Self {
        Hangul { data }
    }

    fn part(&self, letter: u32, frame: Rect, places: Vec<String>) -> Part {
        let made = hangul::made_of(letter).map_or(Made::Drawn, |two| Made::Shared(Box::new(self.pair(two))));
        let blank = (self.data.nice_name(letter), Some(letter));
        Part { letter: code_point_name(letter), kin: kin(letter), places, passed: Vec::new(), frame, blank, made }
    }

    /// A letter made of two that stand beside each other.
    fn pair(&self, [first, second]: [u32; 2]) -> Recipe {
        let frames = if Side::of(first) == Side::Right && first >= 'ㅏ' as u32 {
            // The branch of ㅏ meets the stem of ㅣ; that of ㅓ points away from it.
            let (x0, x1) = if kin(first) == "branch right" { (538.0, 746.0) } else { (455.0, 638.0) };
            [Rect::new(x0, -32.0, x1, 806.0), Rect::new(739.0, -78.0, 819.0, 827.0)]
        } else {
            let high = |letter: u32| if kin(letter) == "tall" { (60.0, 770.0) } else { (60.0, 700.0) };
            let frame = |x0: f64, x1: f64, letter: u32| Rect::new(x0, high(letter).0, x1, high(letter).1);
            [frame(65.0, 445.0, first), frame(475.0, 855.0, second)]
        };
        let layout = Some("hangul/pair".to_string());
        let places = [format!("pair/left/{}", shown(second)), format!("pair/right/{}", shown(first))];
        let parts =
            [first, second].into_iter().zip(frames).zip(places).map(|((letter, frame), place)| self.part(letter, frame, vec![place])).collect();
        Recipe { layout, script: "hangul", face: FACE, parts }
    }

    fn syllable(&self, of: hangul::Syllable) -> Recipe {
        let (side, closed) = (Side::of(of.vowel), of.last.is_some());
        let of_vowel = places(Role::Vowel, of.vowel, closed);
        let (low, right) = match (side, hangul::made_of(of.vowel)) {
            (Side::Both, Some([low, right])) => (Some(low), Some(right)),
            (Side::Below, _) => (Some(of.vowel), None),
            _ => (None, Some(of.vowel)),
        };
        let right_kin = right.map(kin);
        let last = of.last.map(|last| (last, final_box(last, side, right_kin)));
        let dense = of.last.is_some_and(is_dense);
        let shape = class(of.initial);
        let (x0, x1) = initial_across(right_kin, low.is_some(), shape);
        let (y0, y1) = initial_high(low, side, closed, dense, shape);
        let mut parts = vec![self.part(of.initial, Rect::new(x0, y0, x1, y1), places(Role::Initial, of.vowel, closed))];
        let below = low.map(|low| {
            let (foot, top) = low_high(low, side, (of.initial, y0, y1), last.map(|(_, frame)| frame.y1), dense);
            // The stem of ㅜ stands close to that of ㄴ, so it ends above it.
            let near = right.is_some() && kin(low) == "branch down" && of.last.and_then(char::from_u32) == Some('ㄴ');
            let foot = if near { foot + 25.0 } else { foot };
            let to = match right_kin {
                None => 870.0,
                Some("branch right" | "branch left") => 612.0,
                Some("stem") => 652.0,
                Some(_) => 515.0,
            };
            Rect::new(if right.is_some() { 45.0 } else { 50.0 }, foot, to, top)
        });
        let beside = right.map(|right| {
            let (x0, x1) = right_across(right, low.is_some());
            let foot = match last {
                None => -78.0,
                // ㄴ is open where the vowel comes down.
                Some((last, _)) if char::from_u32(last) == Some('ㄴ') => 165.0,
                Some((_, frame)) => frame.y1 + 42.0,
            };
            Rect::new(x0, foot, x1, 827.0)
        });
        match (low.zip(below), right.zip(beside)) {
            (Some((low, below)), Some((right, beside))) => {
                let with = format!("vowel/both/{}", shown(low));
                let mut beside_low = self.part(right, beside, of_vowel.clone());
                beside_low.places.push(with.clone());
                beside_low.passed.push(with);
                let two = vec![self.part(low, below, of_vowel.clone()), beside_low];
                parts.push(Part { made: Made::Apart(two), ..self.part(of.vowel, below.union(beside), of_vowel) });
            }
            (one, other) => parts.extend(one.or(other).map(|(_, frame)| self.part(of.vowel, frame, of_vowel))),
        }
        parts.extend(last.map(|(last, frame)| self.part(last, frame, places(Role::Final, of.vowel, closed))));
        let layout = Some(format!("hangul/{}/{}", side.name(), if closed { "final" } else { "open" }));
        Recipe { layout, script: "hangul", face: FACE, parts }
    }

    /// ㅘ or one of its kind by itself.
    fn both(&self, [low, right]: [u32; 2]) -> Recipe {
        let (x0, x1) = right_across(right, true);
        let (foot, top) = match kin(low) {
            "branch up" => (110.0, 425.0),
            "branch down" => (-50.0, 360.0),
            _ => (125.0, 194.0),
        };
        let below = self.part(low, Rect::new(45.0, foot, x0 - 45.0, top), Vec::new());
        let with = format!("vowel/both/{}", shown(low));
        let mut beside = self.part(right, Rect::new(x0, -78.0, x1, 827.0), vec![with.clone()]);
        beside.passed.push(with);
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
        let form = |letter: u32, places: Vec<String>| vec![Form { letter: code_point_name(letter), places, from: None, boxes: Vec::new() }];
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
                let places = match role {
                    Role::Final => of_example.into_iter().skip(1).collect(),
                    // The layout with and without its vowel; not the vowel in both kinds of syllable.
                    _ => of_example.into_iter().skip(2).filter(|place| place.contains("/open") || place.contains("/final")).collect(),
                };
                form(letter, places)
            }
            (None, Some(_)) => Vec::new(),
        }
    }

    fn places_of(&self, letter: &str) -> Vec<Offered> {
        static OFFERED: OnceLock<HashMap<String, Vec<Offered>>> = OnceLock::new();
        OFFERED.get_or_init(|| self.offered()).get(letter).cloned().unwrap_or_default()
    }
}

/// A vowel or consonant as it stands in a place.
fn shown(letter: u32) -> char {
    char::from_u32(letter).unwrap_or_default()
}

/// Counts `part` and what it consists of: `passed` are places of the glyph that holds it.
fn count(part: &Part, passed: &[String], found: &mut HashSet<(String, String)>) {
    for place in part.places.iter().chain(passed) {
        found.insert((part.letter.clone(), place.clone()));
    }
    match &part.made {
        Made::Drawn => {}
        Made::Shared(recipe) => recipe.parts.iter().for_each(|inner| count(inner, &part.passed, found)),
        Made::Apart(parts) => parts.iter().for_each(|inner| count(inner, passed, found)),
    }
}

/// Where a place sorts among those of its letter, what it is called and how the name of a form ends. `None` for one that
/// isn't offered.
fn offer(place: &str) -> Option<((u8, u8, u8, String), String, String)> {
    let mut steps = place.split('/');
    let role = steps.next()?;
    let (side, third, fourth) = (steps.next(), steps.next(), steps.next());
    // A form is named by what the other letter is called: `with_yeo`.
    let stem = |letter: &str| {
        let code = letter.chars().next().map(u32::from);
        code.map_or_else(String::new, |code| hangul::stem(code).map_or_else(|| code_point_name(code), str::to_string))
    };
    if role == "pair" {
        let other = third?;
        let (at, word, ending) = if side? == "left" { (0, "Left of", "left") } else { (1, "Right of", "right") };
        return Some(((3, at, 0, other.into()), format!("{word} {other}"), format!("{ending}_{}", stem(other))));
    }
    // The vowel together with the end of the syllable is too narrow to offer.
    if fourth.is_some() {
        return None;
    }
    let order = match role {
        "initial" => 0,
        "vowel" => 1,
        "final" => 2,
        _ => return None,
    };
    let Some(side) = side else {
        // Every initial or vowel is as good as every one of its places.
        return (role == "final").then(|| ((order, 0, 0, String::new()), "As Final".into(), "last".into()));
    };
    let (at, words) = match (side, role) {
        ("right", "vowel") => (1, "At the Right"),
        ("below", "vowel") => (2, "Below"),
        ("both", "vowel") => (3, "On Both Sides"),
        ("right", _) => (1, "Vowel at Right"),
        ("below", _) => (2, "Vowel Below"),
        ("both", _) => (3, "Vowel on Both Sides"),
        _ => return None,
    };
    let (depth, name, ending, with) = match third {
        None => (0, words.to_string(), side.to_string(), String::new()),
        Some("open") => (1, format!("{words}, No Final"), format!("{side}_open"), String::new()),
        Some("final") => (2, format!("{words}, with Final"), format!("{side}_final"), String::new()),
        Some(letter) => (3, format!("With {letter}"), format!("with_{}", stem(letter)), letter.to_string()),
    };
    Some(match role {
        "final" => ((order, at, depth, with.clone()), format!("As Final, {name}").replace(", With ", ", with "), format!("last_{ending}")),
        _ => ((order, at, depth, with), name, ending),
    })
}

impl Hangul<'_> {
    /// The places of every letter in all syllables, with how many have it there.
    fn offered(&self) -> HashMap<String, Vec<Offered>> {
        let mut counts: HashMap<(String, String), usize> = HashMap::new();
        let mut found = HashSet::new();
        for code in 0xac00..=0xd7a3_u32 {
            let Some(of) = hangul::syllable(code) else { continue };
            found.clear();
            self.syllable(of).parts.iter().for_each(|part| count(part, &[], &mut found));
            for key in found.drain() {
                let n = counts.entry(key).or_default();
                *n = n.saturating_add(1);
            }
        }
        let mut sorted: HashMap<String, Vec<_>> = HashMap::new();
        for ((letter, place), count) in counts {
            if let Some((order, name, ending)) = offer(&place) {
                let group = if order.2 == 3 || order.0 == 3 { "With" } else { "" };
                let group = if place.starts_with("pair/") {
                    ""
                } else if order.0 == 2 && order.2 == 3 {
                    "As Final, with"
                } else {
                    group
                };
                sorted.entry(letter).or_default().push((order, Offered { place, name, ending, group, count }));
            }
        }
        let in_order = |(letter, mut places): (String, Vec<((u8, u8, u8, String), Offered)>)| {
            places.sort_by(|a, b| a.0.cmp(&b.0));
            (letter, places.into_iter().map(|(_, offered)| offered).collect())
        };
        sorted.into_iter().map(in_order).collect()
    }
}
