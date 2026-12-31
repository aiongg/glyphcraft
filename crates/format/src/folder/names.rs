//! The names of the files in a font's folder. A name is safe on every system: Windows and the Mac take `A` and `a` for the
//! same file, Windows has reserved names and characters, and what a glyph is called comes from files nobody vouches for.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use unicode_normalization::UnicodeNormalization as _;

/// Longest stem, in bytes: with the ending and what a save puts around it, a name stays below the 255 bytes a disk takes.
const MAX_STEM: usize = 160;

/// What the names have in common that one disk or another takes for the same: capitals and small letters, also those with
/// several forms (`σ` and `ς`), and characters written in several ways.
pub fn folded(name: &str) -> String {
    if name.is_ascii() {
        return name.to_ascii_lowercase();
    }
    name.nfkd().flat_map(char::to_lowercase).flat_map(char::to_uppercase).flat_map(char::to_lowercase).nfkd().collect()
}

/// Eight characters that stand for `name`.
fn mark(name: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in name.bytes() {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
    }
    format!("{:08x}", (hash >> 32) ^ (hash & 0xffff_ffff))
}

/// Whether Windows keeps the name `stem`, whatever comes after its first dot, for a device.
fn is_reserved(stem: &str) -> bool {
    let first = stem.split('.').next().unwrap_or_default().trim_end().to_ascii_lowercase();
    let port = |rest: &str| matches!(rest.chars().next(), Some('0'..='9' | '¹' | '²' | '³')) && rest.chars().count() == 1;
    matches!(first.as_str(), "con" | "prn" | "aux" | "nul" | "conin$" | "conout$")
        || first.strip_prefix("com").or_else(|| first.strip_prefix("lpt")).is_some_and(port)
}

/// `name` as the name of a file without its ending; with `capitals`, a `_` after each. Nothing but `name` counts, so a file
/// keeps its name whatever else the font gets.
fn stem(name: &str, capitals: bool) -> String {
    let mut out = String::with_capacity(name.len().saturating_add(8));
    for (at, c) in name.chars().enumerate() {
        match c {
            '.' if at == 0 => out.push('_'),
            '"' | '*' | '/' | ':' | '<' | '>' | '?' | '\\' | '|' => out.push('_'),
            c if c.is_control() => out.push('_'),
            c => {
                out.push(c);
                if capitals && c.is_uppercase() {
                    out.push('_');
                }
            }
        }
    }
    if is_reserved(&out) {
        out.insert(out.find('.').unwrap_or(out.len()), '_');
    }
    // Accents and jamo, which the Mac may write as other characters that look the same, and what cannot be seen.
    let mut unsure = name.chars().any(|c| !c.is_ascii() && (!c.is_alphanumeric() || matches!(c, '\u{1100}'..='\u{11ff}' | '\u{3164}' | '\u{ffa0}')));
    if out.len() > MAX_STEM {
        let end = (0..=MAX_STEM).rev().find(|end| out.is_char_boundary(*end)).unwrap_or(0);
        out.truncate(end);
        unsure = true;
    }
    if unsure || out.is_empty() {
        out.push('-');
        out.push_str(&mark(name));
    }
    out
}

/// The names of the glyphs' files without their ending, in the order of `names`: `A_`, `a`, `_notdef`. Of two that a disk
/// could take for one (`A` and `a_`), the second by name gets a mark that stands for it.
pub fn glyph_files(names: &[&str]) -> Vec<String> {
    let mut by_name: Vec<usize> = (0..names.len()).collect();
    by_name.sort_by_key(|at| names.get(*at));
    let mut out: Vec<String> = names.iter().map(|name| stem(name, true)).collect();
    let mut taken = HashSet::with_capacity(names.len());
    let second: Vec<usize> = by_name.into_iter().filter(|at| out.get(*at).is_some_and(|stem| !taken.insert(folded(stem)))).collect();
    for at in second {
        let (Some(name), Some(stem)) = (names.get(at), out.get_mut(at)) else { continue };
        let marked = format!("{stem}-{}", mark(name));
        let mut free = marked.clone();
        let mut n = 1usize;
        while !taken.insert(folded(&free)) {
            n = n.saturating_add(1);
            free = format!("{marked}-{n}");
        }
        *stem = free;
    }
    out
}

/// Names given out one after the other. A name that is there already gets `.2`, `.3` and so on.
pub struct Names {
    taken: HashSet<String>,
    /// The last number tried for a stem.
    counts: BTreeMap<String, usize>,
}

impl Names {
    /// `taken` are names of files that are not to be written over.
    pub fn beside<'n>(taken: impl Iterator<Item = &'n str>) -> Names {
        Names { taken: taken.map(folded).collect(), counts: BTreeMap::new() }
    }

    pub fn next(&mut self, prefix: &str, name: &str, ending: &str) -> String {
        let stem = stem(&format!("{prefix}{name}"), false);
        let count = self.counts.entry(folded(&stem)).or_insert(0);
        loop {
            *count = count.saturating_add(1);
            let file = if *count == 1 { format!("{stem}{ending}") } else { format!("{stem}.{count}{ending}") };
            if self.taken.insert(folded(&file)) {
                return file;
            }
        }
    }
}

type Held = BTreeMap<String, Arc<[u8]>>;

/// `files` split into those whose paths can be paths below a folder on every system, and the others.
pub fn portable(files: &Held) -> (Held, Held) {
    let (mut own, mut other) = (Held::new(), Held::new());
    let (mut taken, mut folders) = (HashSet::new(), HashSet::new());
    let safe = |part: &str| !part.is_empty() && !part.ends_with(['.', ' ']) && !part.starts_with('.') && stem(part, false) == part;
    for (path, bytes) in files {
        let lower = folded(path);
        let above: Vec<String> = lower.match_indices('/').filter_map(|(at, _)| lower.get(..at)).map(str::to_string).collect();
        let fits = path.len() <= 1024 && path.split('/').all(safe) && !taken.contains(&lower) && !folders.contains(&lower);
        if fits && above.iter().all(|folder| !taken.contains(folder)) {
            taken.insert(lower);
            folders.extend(above);
            own.insert(path.clone(), Arc::clone(bytes));
        } else {
            other.insert(path.clone(), Arc::clone(bytes));
        }
    }
    (own, other)
}
