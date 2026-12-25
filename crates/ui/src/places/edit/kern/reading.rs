//! Letters read from right to left: how a text of them stands on the paper, which forms they take, what stands beside a
//! pair, and the pairs one looks at first.
//!
//! A pair is kept as it stands, the left letter first, in both directions; `Order::reads` says which of the two is read
//! first. So whatever draws or measures a pair needs no direction, and the groups of a pair are the ones of the two
//! sides at the gap: the left letter's right side and the right letter's left side.
//!
//! - A pair with a letter read from right to left is kerned from right to left, signs included.
//! - Figures are read from left to right in every script. Beside a letter read from right to left they are not kerned.
//! - Two signs, or a sign and a figure, are kerned from left to right.
//!
//! Arabic letters take their joined forms by name (`reh-ar.fina`). A text of one's own is ordered as a line of an
//! application is, with the marks left out: fonts kern the letters as if there were none.

use std::collections::HashSet;
use std::sync::Arc;

use glyphcraft_engine::cmd::copy_of;
pub(super) use glyphcraft_engine::joined_letters::joined_form as form;
use glyphcraft_spacing::kerning::{Direction, GroupSide};
use glyphcraft_textlayout::{Item, KerningMode, Layout, Options, Text, layout};

use super::groups::base_of;
use super::values::Pair;
use crate::places::shared::doc::Doc;
use crate::places::shared::order::{Entry, Flow, Kind, Reads};
use crate::places::shared::scripts::{letter_name, plain_beside};
use crate::places::shared::store::View;

/// Arabic letters that join the letter before them only, from the Unicode Character Database, `ArabicShaping.txt`.
const JOIN_BEFORE: &[(u32, u32)] = &[
    (0x0622, 0x0625),
    (0x0627, 0x0627),
    (0x0629, 0x0629),
    (0x062F, 0x0632),
    (0x0648, 0x0648),
    (0x0671, 0x0673),
    (0x0675, 0x0677),
    (0x0688, 0x0699),
    (0x06C0, 0x06C0),
    (0x06C3, 0x06CB),
    (0x06CD, 0x06CD),
    (0x06CF, 0x06CF),
    (0x06D2, 0x06D3),
    (0x06D5, 0x06D5),
    (0x06EE, 0x06EF),
];
/// Arabic letters that join on both sides.
const JOIN_BOTH: &[(u32, u32)] = &[
    (0x0620, 0x0620),
    (0x0626, 0x0626),
    (0x0628, 0x0628),
    (0x062A, 0x062E),
    (0x0633, 0x0647),
    (0x0649, 0x064A),
    (0x066E, 0x066F),
    (0x0678, 0x0687),
    (0x069A, 0x06BF),
    (0x06C1, 0x06C2),
    (0x06CC, 0x06CC),
    (0x06CE, 0x06CE),
    (0x06D0, 0x06D1),
    (0x06FA, 0x06FC),
    (0x06FF, 0x06FF),
];
/// Signs that turn around in text read from right to left, each beside the one that takes its place.
const TURNED: [(char, char); 5] = [('(', ')'), ('[', ']'), ('{', '}'), ('\u{AB}', '\u{BB}'), ('\u{2039}', '\u{203A}')];

/// Hebrew pairs, in the order they are read: each letter of the first part before each of the second. The first ones
/// are open below at their left, or the second ones step back at their right.
const HEBREW: &[(&str, &str)] = &[
    ("רד", "אעלשצגנתטיוק"),
    ("ל", "אועיהכרד"),
    ("יו", "אלעשתם"),
    ("ק", "רולאיד"),
    ("גנ", "ויעאדר"),
    ("אעצ", "תוידרג"),
    ("ת", "יולא"),
    ("ךןףץרדותי", ".,"),
    ("לרדת", "\u{5BE}"),
];
/// Arabic pairs: the letters that do not join the one after them, before letters that are low, deep or lean over them.
const ARABIC: &[(&str, &str)] = &[("روزدذ", "اكلمعحهورينسفط"), ("روزدذ", ".\u{60C}")];

/// The scripts with pairs of their own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Script {
    Hebrew,
    Arabic,
}

/// The name without what follows the first dot.
pub fn plain(name: &str) -> &str {
    name.split_once('.').map_or(name, |(plain, _)| plain)
}

/// How the letter `name` is put into a text: a joining form as its letter, where the font has that one, so that the text
/// joins it.
pub(crate) fn typed_as(doc: &Doc, name: &Arc<str>) -> Arc<str> {
    let plain = plain(name);
    if form(name).is_some() && doc.font.glyph(plain).is_some() { plain.into() } else { Arc::clone(name) }
}

/// The character of a letter, or of the letter it is a form of.
fn char_of(doc: &Doc, name: &str) -> Option<char> {
    let code = |n: &str| doc.order.entry(n).and_then(|e| e.code);
    // Some fonts give the forms codes of their own.
    let letter = form(name).and_then(|_| code(plain(name)));
    letter.or_else(|| code(name)).or_else(|| code(plain(name))).and_then(char::from_u32)
}

fn within(ranges: &[(u32, u32)], c: char) -> bool {
    let u = u32::from(c);
    ranges.iter().any(|(from, to)| (*from..=*to).contains(&u))
}

/// What tells the letter that the glyph `name` is or is a form of, and whether it is joined to the letter before it and to
/// the one after it.
fn letter_of(doc: &Doc, name: &str) -> (String, (bool, bool)) {
    let of = |n: &str| doc.order.entry(n).and_then(|e| e.code).and_then(char::from_u32).and_then(letter_name);
    if let Some(joined) = form(name) {
        let plain = plain(name);
        return (of(plain).map_or_else(|| plain.to_string(), |(letter, _)| letter), joined);
    }
    of(name).map_or_else(|| (name.to_string(), (false, false)), |(letter, joined)| (letter, joined.unwrap_or_default()))
}

/// The letter whose form `name` is, one read from right to left whose side at a gap is free: such forms are kerned alike.
pub fn free_letter(doc: &Doc, name: &str, side: GroupSide) -> Option<String> {
    if doc.order.flow(name) != Flow::ToLeft {
        return None;
    }
    let (letter, (before, after)) = letter_of(doc, name);
    (!(if side == GroupSide::Right { before } else { after })).then_some(letter)
}

/// The other forms of the letters `names` whose side at a gap is free, as theirs is: what is kerned at that side as they
/// are. One that is made of another one of them, as a letter with dots is, is left out.
pub fn free_forms(doc: &Doc, names: &[Arc<str>], side: GroupSide) -> Vec<Arc<str>> {
    let letters: HashSet<String> = names.iter().filter_map(|n| free_letter(doc, n, side)).collect();
    if letters.is_empty() {
        return Vec::new();
    }
    let others = doc.order.entries.iter().filter(|e| e.kind != Kind::Mark && e.flow == Flow::ToLeft && !names.contains(&e.name));
    let found: Vec<_> = others.filter(|e| free_letter(doc, &e.name, side).is_some_and(|letter| letters.contains(&letter))).collect();
    let alone = |e: &&&Entry| e.base == e.name || !found.iter().any(|other| other.name == e.base);
    found.iter().filter(alone).map(|e| Arc::clone(&e.name)).collect()
}

/// Whether a letter can join the one before it and the one after it. A form does what it shows.
fn joins(doc: &Doc, name: &str) -> (bool, bool) {
    form(name).unwrap_or_else(|| match char_of(doc, name) {
        Some(c) if within(JOIN_BOTH, c) => (true, true),
        Some(c) if within(JOIN_BEFORE, c) => (true, false),
        _ => (false, false),
    })
}

/// The form of the letter `name` that joins as said, or the letter itself in a font without it.
fn formed(doc: &Doc, name: &Arc<str>, (before, after): (bool, bool)) -> Arc<str> {
    let suffix = match (before, after) {
        (true, true) => "medi",
        (true, false) => "fina",
        (false, true) => "init",
        (false, false) => return Arc::clone(name),
    };
    let form = format!("{name}.{suffix}");
    if doc.font.glyph(&form).is_some() { form.into() } else { Arc::clone(name) }
}

/// The ligature of lam with the alef after it, when the font has one.
fn lam_alef(doc: &Doc, lam: &str, alef: &Arc<str>, before: bool) -> Option<Arc<str>> {
    let is_alef = matches!(char_of(doc, alef), Some('\u{622}' | '\u{623}' | '\u{625}' | '\u{627}'));
    if form(lam).is_some() || char_of(doc, lam) != Some('\u{644}') || !is_alef {
        return None;
    }
    let name: Arc<str> = format!("lam_{alef}").into();
    doc.font.glyph(&name)?;
    Some(formed(doc, &name, (before, false)))
}

/// How the held pair is read; `None` when no font kerns it.
pub fn reads<'p>(view: &View, pair: &'p Pair) -> Option<Reads<'p>> {
    view.doc.order.reads(&pair.0, &pair.1)
}

/// Whether the pair is read from right to left.
pub fn to_left(view: &View, pair: &Pair) -> bool {
    reads(view, pair).is_some_and(|r| r.direction == Direction::Rtl)
}

/// The pair of two letters given in the order they are read.
pub fn pair(doc: &Doc, first: Arc<str>, second: Arc<str>) -> Pair {
    let left = [&first, &second].into_iter().any(|n| doc.order.flow(n) == Flow::ToLeft);
    if left { (second, first) } else { (first, second) }
}

/// The letter of a pair that is read first.
pub fn leader<'p>(doc: &Doc, pair: &'p Pair) -> &'p Arc<str> {
    let turned = doc.order.reads(&pair.0, &pair.1).is_some_and(|r| r.direction == Direction::Rtl);
    if turned { &pair.1 } else { &pair.0 }
}

/// Whether the two letters of a pair are joined: they meet, as they should.
pub fn joined(doc: &Doc, pair: &Pair) -> bool {
    let (first, second) = match doc.order.reads(&pair.0, &pair.1) {
        Some(r) if r.direction == Direction::Rtl => (r.first, r.second),
        _ => return false,
    };
    form(first).is_some_and(|f| f.1) && form(second).is_some_and(|f| f.0)
}

/// How a letter read from right to left is called: its character, with a bar where a form joins.
pub fn called(doc: &Doc, name: &str) -> String {
    let Some(c) = char_of(doc, name) else { return name.to_string() };
    let (before, after) = form(name).unwrap_or_default();
    let bar = |on: bool| if on { "\u{640}" } else { "" };
    format!("{}{c}{}", bar(before), bar(after))
}

/// A text as it stands on the paper.
#[derive(Debug, Default)]
pub struct Reading {
    /// Its letters from left to right.
    pub letters: Vec<Arc<str>>,
    /// The gaps between them in the order one reads: the place of the letter at the left of each.
    pub gaps: Vec<usize>,
}

impl Reading {
    /// A text without letters read from right to left stands as it is typed.
    pub fn of(view: &View, text: &str) -> Reading {
        let letters = view.doc.letters(text);
        let order = &view.doc.order;
        if order.to_left && letters.iter().any(|n| order.flow(n) == Flow::ToLeft) {
            let kept: Vec<Arc<str>> = letters.iter().filter(|n| order.entry(n).is_none_or(|e| e.kind != Kind::Mark)).cloned().collect();
            if let Some(line) = lay(view, &kept) {
                return turned(&view.doc, &kept, &line);
            }
        }
        let gaps = (0..letters.len().saturating_sub(1)).collect();
        Reading { letters, gaps }
    }

    /// The pair at the `at`-th gap.
    pub fn pair(&self, at: usize) -> Option<Pair> {
        let left = *self.gaps.get(at)?;
        Some((Arc::clone(self.letters.get(left)?), Arc::clone(self.letters.get(left + 1)?)))
    }
}

/// The line `letters` make, by the order in which an application sets mixed text.
fn lay(view: &View, letters: &[Arc<str>]) -> Option<Layout> {
    let doc = &view.doc;
    let master = view.weight().and_then(|w| w.nearest()).or_else(|| doc.font.masters.first().map(|m| m.id.as_str()))?;
    let mut text = Text::new();
    text.insert(0, letters.iter().map(|n| Item::glyph(n)).collect()).ok()?;
    // The first letter decides which way the whole text runs.
    let first = letters.iter().map(|n| doc.order.flow(n)).find(|f| *f != Flow::Either);
    let direction = if first == Some(Flow::ToLeft) { Direction::Rtl } else { Direction::Ltr };
    let options = Options { direction, kerning: KerningMode::None, single_line: true, bidi: true, ..Options::default() };
    layout(&doc.font, master, &text, &options).ok()
}

/// `letters`, in the order they are typed, as they stand in `line`: joined, and with the signs that turn around.
fn turned(doc: &Doc, letters: &[Arc<str>], line: &Layout) -> Reading {
    let left = |i: usize| line.run_direction(i) == Direction::Rtl;
    let meets = |i: usize| {
        let (Some(a), Some(b)) = (letters.get(i), letters.get(i + 1)) else { return false };
        left(i) && left(i + 1) && joins(doc, a).1 && joins(doc, b).0
    };
    let mut set: Vec<Option<Arc<str>>> = Vec::with_capacity(letters.len());
    let mut taken = false;
    for (i, name) in letters.iter().enumerate() {
        if std::mem::take(&mut taken) {
            set.push(None);
            continue;
        }
        let (before, after) = (i.checked_sub(1).is_some_and(meets), meets(i));
        let ligature = letters.get(i + 1).filter(|_| after).and_then(|next| lam_alef(doc, name, next, before));
        taken = ligature.is_some();
        let other = || {
            let c = char_of(doc, name).filter(|_| left(i) && form(name).is_none())?;
            let to = TURNED.iter().find_map(|(a, b)| {
                if c == *a {
                    Some(*b)
                } else if c == *b {
                    Some(*a)
                } else {
                    None
                }
            })?;
            doc.letter(to).cloned()
        };
        set.push(ligature.or_else(other).or_else(|| Some(formed(doc, name, (before, after)))));
    }
    let placed = line.visual_items(0).into_iter().filter_map(|i| Some((i, set.get(i)?.clone()?)));
    let (typed, letters): (Vec<usize>, Vec<Arc<str>>) = placed.unzip();
    let mut gaps: Vec<(usize, usize)> = typed.iter().zip(typed.iter().skip(1)).map(|(a, b)| *a.min(b)).enumerate().map(|(g, t)| (t, g)).collect();
    gaps.sort_unstable();
    Reading { letters, gaps: gaps.into_iter().map(|(_, g)| g).collect() }
}

/// The script of a pair read from right to left.
fn script_of(doc: &Doc, reads: &Reads<'_>) -> Option<Script> {
    let letter = [reads.first, reads.second].into_iter().find(|n| doc.order.flow(n) == Flow::ToLeft)?;
    match u32::from(char_of(doc, letter)?) {
        0x0590..=0x05FF | 0xFB1D..=0xFB4F => Some(Script::Hebrew),
        0x0600..=0x06FF | 0x0750..=0x077F | 0x0870..=0x08FF | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF => Some(Script::Arabic),
        _ => None,
    }
}

/// Two letters that stand beside a pair, the outer one first.
pub type Beside = [Option<Arc<str>>; 2];

/// The letters around a pair read from right to left, at its left and at its right: a straight and a round one of its
/// script ([`plain_beside`]). In Arabic these are alef and dal, and beh, which join where the form of the pair's letter
/// does; nothing follows a letter that ends a word.
pub fn around(doc: &Doc, reads: &Reads<'_>) -> (Beside, Beside) {
    let letter = |c: char| doc.letter(c).cloned();
    let held = [reads.first, reads.second].into_iter().find(|n| doc.order.flow(n) == Flow::ToLeft).and_then(|n| char_of(doc, n));
    let Some([straight, round]) = held.and_then(|c| plain_beside(doc, &c.to_string())) else { return ([None, None], [None, None]) };
    match script_of(doc, reads) {
        Some(Script::Arabic) => {
            let shown = |c: char, as_form: (bool, bool)| letter(c).map(|n| formed(doc, &n, as_form));
            let right =
                if form(reads.first).is_some_and(|f| f.0) { [letter(round), shown('ب', (false, true))] } else { [letter(straight), letter(round)] };
            let left = if form(reads.second).is_some_and(|f| f.1) {
                [letter(round), shown(straight, (true, false))]
            } else if doc.order.flow(reads.second) == Flow::ToLeft && joins(doc, plain(reads.second)) == (true, false) {
                [letter(round), letter(straight)]
            } else {
                [None, None]
            };
            (left, right)
        }
        _ => ([straight, round].map(letter), [straight, round].map(letter)),
    }
}

/// Whether a glyph is compared by shape with others when groups are looked for: a letter or a figure, or a joined form of a
/// letter, that is not made of another glyph. One that is goes along with that glyph if it is a form of it, as é is of e.
/// Else it is a letter of its own, and is compared: ø made of o and a stroke, or А as a copy of A.
pub fn has_own_shape(doc: &Doc, entry: &Entry) -> bool {
    let plain = matches!(entry.kind, Kind::Upper | Kind::Lower | Kind::Letter | Kind::Figure);
    if entry.base == entry.name {
        return plain || (entry.kind == Kind::Alternate && entry.flow == Flow::ToLeft && form(&entry.name).is_some());
    }
    // The stroke of an ø can be a mark, which makes it an accented letter in the lists.
    let cased = entry.code.is_some() && matches!(entry.kind.plain(), Kind::Upper | Kind::Lower);
    let is_copy = || doc.font.glyph(&entry.name).is_some_and(|glyph| copy_of(&doc.font, glyph).is_some());
    base_of(doc, &entry.name).is_none() && (cased || (plain && is_copy()))
}

/// Whether the font has letters of `script`.
pub fn has(doc: &Doc, script: Script) -> bool {
    let letters = match script {
        Script::Hebrew => ['ל', 'ר'],
        Script::Arabic => ['ا', 'ر'],
    };
    letters.into_iter().all(|c| doc.letter(c).is_some())
}

/// The common pairs of `script` the font has. An Arabic pair comes twice: with its first letter joined to one before it,
/// and with it alone.
pub fn common(doc: &Doc, script: Script) -> Vec<Pair> {
    let list = match script {
        Script::Hebrew => HEBREW,
        Script::Arabic => ARABIC,
    };
    let mut out: Vec<Pair> = Vec::new();
    for (firsts, seconds) in list {
        for first in firsts.chars().filter_map(|c| doc.letter(c)) {
            for second in seconds.chars().filter_map(|c| doc.letter(c)) {
                let next = formed(doc, second, (false, joins(doc, second).1));
                for before in [true, false] {
                    let before = before && joins(doc, first).0;
                    let pair = pair(doc, formed(doc, first, (before, false)), Arc::clone(&next));
                    if !out.contains(&pair) {
                        out.push(pair);
                    }
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use crate::places::edit::kern::tests::view_of;

    /// The line of a text, its gaps in the order one reads.
    fn set(view: &View, text: &str) -> (String, Vec<usize>) {
        let line = Reading::of(view, text);
        (line.letters.join(" "), line.gaps)
    }

    #[test]
    fn a_text_stands_as_an_application_sets_it() {
        let view = view_of(&[
            ("A", 'A'),
            ("V", 'V'),
            ("one", '1'),
            ("two", '2'),
            ("space", ' '),
            ("parenleft", '('),
            ("parenright", ')'),
            ("alef-hb", 'א'),
            ("resh-hb", 'ר'),
        ]);
        assert_eq!(set(&view, "AV1"), ("A V one".into(), vec![0, 1]));
        assert_eq!(set(&view, "רא"), ("alef-hb resh-hb".into(), vec![0]));
        assert_eq!(set(&view, "ראר"), ("resh-hb alef-hb resh-hb".into(), vec![1, 0]));
        assert_eq!(set(&view, "רא 12").0, "one two space alef-hb resh-hb");
        assert_eq!(set(&view, "AV רא").0, "A V space alef-hb resh-hb");
        assert_eq!(set(&view, "(ר)").0, "parenleft resh-hb parenright", "the signs turn around");
        assert_eq!(set(&view, ""), (String::new(), Vec::new()));
        assert_eq!(set(&view, "ר"), ("resh-hb".into(), Vec::new()));
    }

    #[test]
    fn arabic_letters_take_the_forms_the_font_has() {
        let view = view_of(&[
            ("alef-ar", 'ا'),
            ("alef-ar.fina", '\0'),
            ("beh-ar", 'ب'),
            ("beh-ar.init", '\0'),
            ("beh-ar.medi", '\0'),
            ("beh-ar.fina", '\0'),
            ("reh-ar", 'ر'),
            ("reh-ar.fina", '\0'),
            ("lam-ar", 'ل'),
            ("lam_alef-ar", '\0'),
            ("waw-ar", 'و'),
        ]);
        assert_eq!(set(&view, "بربا").0, "alef-ar.fina beh-ar.init reh-ar.fina beh-ar.init");
        assert_eq!(set(&view, "ببب").0, "beh-ar.fina beh-ar.medi beh-ar.init");
        assert_eq!(set(&view, "رلا").0, "lam_alef-ar reh-ar", "lam and alef are one letter");
        assert_eq!(set(&view, "بو").0, "waw-ar beh-ar.init", "without the form the letter itself");
        let list = common(&view.doc, Script::Arabic);
        let first: Vec<String> = list.iter().take(2).map(|p| format!("{} {}", p.0, p.1)).collect();
        assert_eq!(first, ["alef-ar reh-ar.fina", "alef-ar reh-ar"]);
        let deep: Pair = ("beh-ar.init".into(), "reh-ar.fina".into());
        let (left, right) = around(&view.doc, &reads(&view, &deep).unwrap());
        assert_eq!((left[1].as_deref(), right[1].as_deref()), (Some("alef-ar.fina"), Some("beh-ar.init")));
        assert!(joined(&view.doc, &("reh-ar.fina".into(), "beh-ar.init".into())) && !joined(&view.doc, &deep));
    }

    /// Reh has its left side free after a letter it is joined to; beh has it free alone and at the end. Forms are known by
    /// their names and by codes of their own.
    #[test]
    fn the_forms_of_a_letter_with_the_same_free_side_go_together() {
        let named = [("beh-ar", 'ب'), ("beh-ar.init", '\0'), ("beh-ar.medi", '\0'), ("beh-ar.fina", '\0'), ("reh-ar", 'ر'), ("reh-ar.fina", '\0')];
        let coded = [("uni0631", 'ر'), ("uniFEAE", '\u{FEAE}'), ("uni0628", 'ب'), ("uniFE91", '\u{FE91}'), ("uniFE90", '\u{FE90}')];
        let forms = |font: &[(&str, char)], of: &str, side: GroupSide| {
            free_forms(&view_of(font).doc, &[of.into()], side).iter().map(|n| n.to_string()).collect::<Vec<_>>()
        };
        assert_eq!(forms(&named, "reh-ar", GroupSide::Left), ["reh-ar.fina"]);
        assert_eq!(forms(&named, "reh-ar.fina", GroupSide::Left), ["reh-ar"], "from the form, the letter");
        assert!(forms(&named, "reh-ar", GroupSide::Right).is_empty(), "it is joined there");
        assert_eq!(forms(&named, "beh-ar", GroupSide::Left), ["beh-ar.fina"]);
        assert_eq!(forms(&named, "beh-ar", GroupSide::Right), ["beh-ar.init"]);
        assert!(forms(&named, "beh-ar.medi", GroupSide::Right).is_empty(), "a side that is joined takes no free one along");
        assert_eq!(forms(&coded, "uni0631", GroupSide::Left), ["uniFEAE"]);
        assert_eq!(forms(&coded, "uni0628", GroupSide::Right), ["uniFE91"]);
        assert!(forms(&[("n", 'n'), ("o", 'o')], "n", GroupSide::Right).is_empty());
    }

    #[test]
    fn figures_beside_hebrew_are_not_kerned_and_signs_go_with_it() {
        let view = view_of(&[("one", '1'), ("period", '.'), ("alef-hb", 'א'), ("comma", ',')]);
        let order = &view.doc.order;
        assert_eq!(order.reads("one", "alef-hb"), None);
        assert_eq!(order.reads("period", "alef-hb"), Some(Reads { direction: Direction::Rtl, first: "alef-hb", second: "period" }));
        assert_eq!(order.reads("period", "comma").map(|r| r.direction), Some(Direction::Ltr));
        assert_eq!(order.reads("one", "period").map(|r| r.direction), Some(Direction::Ltr));
    }
}
