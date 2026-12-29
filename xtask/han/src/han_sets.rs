//! `cargo run -p glyphcraft-han-data -- han-sets <folder>`: the characters of the sets for China, Hong Kong, Japan and Taiwan, from the Unihan
//! database, into `crates/glyphdata/data/han-sets.txt`. The folder holds the unpacked `Unihan.zip` of the Unicode Character
//! Database.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::Path;

const OUT: &str = "crates/glyphdata/data/han-sets.txt";

/// A set: its id, and which values of which Unihan fields put a character into it.
type Source = (&'static str, &'static [(&'static str, fn(&str) -> bool)]);

fn every(_: &str) -> bool {
    true
}

/// A year says the character is on the list; a code point, that another form of it is.
fn year(value: &str) -> bool {
    value.starts_with("20")
}

/// The first level of Big5, its frequently used characters.
fn big5_level_1(value: &str) -> bool {
    u16::from_str_radix(value, 16).is_ok_and(|code| (0xA440..=0xC67E).contains(&code))
}

const SETS: &[Source] = &[
    ("china", &[("kTGH", every)]),
    ("hong-kong", &[("kHKGlyph", every)]),
    ("japan", &[("kJis0", every), ("kJoyoKanji", year), ("kJinmeiyoKanji", every)]),
    ("taiwan", &[("kBigFive", big5_level_1)]),
];

/// Characters put into a set besides those of its fields: 彞 is among Taiwan's common characters (the Ministry of
/// Education's list of 1982), of which Big5 has only the variant 彝 in its first level.
const ADDED: &[(&str, u32)] = &[("taiwan", 0x5F5E)];

const FILES: &[&str] = &["Unihan_OtherMappings.txt", "Unihan_DictionaryLikeData.txt"];

pub fn run(root: &Path, args: &[&str]) -> Result<(), String> {
    let [folder] = args else { return Err("usage: cargo run -p glyphcraft-han-data -- han-sets <folder with the Unihan files>".into()) };
    let mut sets: Vec<BTreeSet<u32>> = SETS.iter().map(|_| BTreeSet::new()).collect();
    for ((id, _), set) in SETS.iter().zip(&mut sets) {
        set.extend(ADDED.iter().filter(|(to, _)| to == id).map(|(_, code)| *code));
    }
    let mut version = String::new();
    for file in FILES {
        let path = Path::new(folder).join(file);
        let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        for line in text.lines() {
            if let Some(found) = line.strip_prefix("# Unicode Version ") {
                version = found.trim().to_string();
                continue;
            }
            let mut fields = line.split('\t');
            let (Some(code), Some(field), Some(value)) = (fields.next(), fields.next(), fields.next()) else { continue };
            let Some(code) = code.strip_prefix("U+").and_then(|hex| u32::from_str_radix(hex, 16).ok()) else { continue };
            for ((_, wanted), set) in SETS.iter().zip(&mut sets) {
                if wanted.iter().any(|(name, takes)| *name == field && takes(value)) {
                    set.insert(code);
                }
            }
        }
    }
    let mut out = format!("# Unihan {version}. Unicode License v3 (LICENSE-Unicode.txt). Made by `cargo run -p glyphcraft-han-data -- han-sets`.\n");
    for ((id, _), set) in SETS.iter().zip(&sets) {
        if set.is_empty() {
            return Err(format!("no character for `{id}`: is this the Unihan folder?"));
        }
        let mut ranges: Vec<(u32, u32)> = Vec::new();
        for &code in set {
            match ranges.last_mut() {
                Some((_, last)) if last.saturating_add(1) == code => *last = code,
                _ => ranges.push((code, code)),
            }
        }
        let _ = write!(out, "@{id}");
        for (i, (first, last)) in ranges.iter().enumerate() {
            out.push(if i % 12 == 0 { '\n' } else { ' ' });
            let _ = if first == last { write!(out, "{first:X}") } else { write!(out, "{first:X}-{last:X}") };
        }
        out.push('\n');
        println!("{id}: {} characters", set.len());
    }
    std::fs::write(root.join(OUT), out).map_err(|e| format!("{OUT}: {e}"))
}
