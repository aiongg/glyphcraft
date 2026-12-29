//! `cargo run -p glyphcraft-han-data -- han-readings <folder>`: how the ideographs are read in Mandarin, Cantonese, Japanese and Korean, from the
//! Unihan database, into `crates/glyphdata/data/han-readings.bin`. The folder holds the unpacked `Unihan.zip` of the Unicode
//! Character Database. The layout of the file is described in `crates/glyphdata/src/readings.rs`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use glyphcraft_glyphdata::readings::folded;

const OUT: &str = "crates/glyphdata/data/han-readings.bin";
const FILE: &str = "Unihan_Readings.txt";

/// The readings in the value of a field; none for a field that is not taken.
fn readings(field: &str, value: &str) -> Vec<String> {
    let words = value.split_whitespace();
    match field {
        // `yǒng`, `EI YOU`
        "kMandarin" | "kJapaneseOn" | "kJapaneseKun" => words.map(str::to_owned).collect(),
        // `wing5`
        "kCantonese" => words.map(|word| word.trim_end_matches(|c: char| c.is_ascii_digit()).to_owned()).collect(),
        // `영:0E`
        "kHangul" => words.filter_map(|word| word.split(':').next()).map(str::to_owned).collect(),
        // `131.140:háng 408.120:xíng`: every reading of a character in use, where kMandarin has the most frequent one.
        "kTGHZ2013" => words.filter_map(|word| word.rsplit(':').next()).flat_map(|list| list.split(',')).map(str::to_owned).collect(),
        _ => Vec::new(),
    }
}

fn push_number(out: &mut Vec<u8>, mut number: u32) {
    while number > 0x7F {
        out.push((number & 0x7F) as u8 | 0x80);
        number >>= 7;
    }
    out.push(number as u8);
}

pub fn run(root: &Path, args: &[&str]) -> Result<(), String> {
    let [folder] = args else { return Err("usage: cargo run -p glyphcraft-han-data -- han-readings <folder with the Unihan files>".into()) };
    let path = Path::new(folder).join(FILE);
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut all: BTreeMap<String, BTreeSet<u32>> = BTreeMap::new();
    for line in text.lines().filter(|line| !line.starts_with('#')) {
        let mut fields = line.split('\t');
        let (Some(code), Some(field), Some(value)) = (fields.next(), fields.next(), fields.next()) else { continue };
        let Some(code) = code.strip_prefix("U+").and_then(|hex| u32::from_str_radix(hex, 16).ok()) else { continue };
        for reading in readings(field, value) {
            all.entry(folded(&reading)).or_default().insert(code);
        }
    }
    all.remove("");
    if all.is_empty() {
        return Err(format!("no readings in {}", path.display()));
    }
    let mut out = Vec::new();
    for (reading, codes) in &all {
        out.push(u8::try_from(reading.len()).map_err(|_| format!("`{reading}` is too long"))?);
        out.extend(reading.as_bytes());
        push_number(&mut out, codes.len() as u32);
        let mut last = 0;
        for code in codes {
            push_number(&mut out, code - last);
            last = *code;
        }
    }
    println!("{} readings, {} bytes", all.len(), out.len());
    std::fs::write(root.join(OUT), out).map_err(|e| format!("{OUT}: {e}"))
}
