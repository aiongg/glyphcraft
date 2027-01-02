//! `--only model`: the text a recognition model read, laid over the page without fonts, with and without the places it gives.
//!
//! `--pages` has a picture, its right text and for each model a file `<page>.<model>.tsv` with the lines
//! `L line state text` (state 0: right, 1: letters differ, 2: only spaces) and `C line x y chance other character`, where `other` is 1
//! if a second model reads something else there. What is right is measured as in [`crate::boxes`], with the rule that only ligatures
//! are one letter. One line of output for each letter: a script counts them.

use std::path::Path;

use glyphcraft_geom::Point;
use glyphcraft_scan::reading::{Joins, Reading, SaidLine};

use crate::boxes::{is_one, is_same, letters, nearest};
use crate::pages::{self, Faces, Known};

struct Model {
    name: String,
    lines: Vec<SaidLine>,
    state: Vec<u8>,
    /// For each character whether the other model reads something else.
    other: Vec<Vec<bool>>,
}

fn model(path: &Path, name: &str) -> Result<Model, String> {
    let mut out = Model { name: name.to_string(), lines: Vec::new(), state: Vec::new(), other: Vec::new() };
    for row in std::fs::read_to_string(path).map_err(|e| e.to_string())?.lines() {
        let part: Vec<&str> = row.split('\t').collect();
        let number = |i: usize| part.get(i).and_then(|v| v.parse::<f64>().ok()).unwrap_or_default();
        if part[0] == "L" {
            out.lines.push(SaidLine { text: part.get(3).unwrap_or(&"").to_string(), by_model: true, seen: Vec::new() });
            out.state.push(number(2) as u8);
            out.other.push(Vec::new());
        } else if let (Some(line), Some(other)) = (out.lines.last_mut(), out.other.last_mut()) {
            line.seen.push((Point::new(number(2), number(3)), number(4)));
            other.push(number(5) > 0.0);
        }
    }
    Ok(out)
}

pub fn scan(path: &Path, fonts: &Path) -> Result<(), String> {
    let (page, kind, script, picture, text) = pages::scanned(path)?;
    let read = |faces| -> Result<Reading, String> {
        let mut reading = pages::compared(faces, kind, script, None, fonts);
        reading.set_joins(Joins::Cut);
        reading.add(picture.clone(), Default::default(), Default::default(), &|| false).map_err(|e| format!("{page}: {e}"))?;
        Ok(reading)
    };
    let mut best = read(Faces::Bench)?;
    best.paste(0, &text, &|| false).map_err(|e| e.to_string())?;
    let (x, truth) = (best.x_height(), letters(&best));
    let plain = read(Faces::None)?;
    let right: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    println!("page\t{page}\t{} letters\t{} lines\t{} in the text", truth.iter().map(Vec::len).sum::<usize>(), plain.lines(0).len(), right.len());

    let mut all = Vec::new();
    let stem = format!("{page}.");
    for file in std::fs::read_dir(path.parent().ok_or("no folder")?).map_err(|e| e.to_string())?.flatten() {
        let name = file.file_name().to_string_lossy().into_owned();
        if let Some(name) = name.strip_prefix(&stem).and_then(|n| n.strip_suffix(".tsv")) {
            all.push(model(&file.path(), name)?);
        }
    }
    all.push(Model {
        name: "right-text".into(),
        lines: right.iter().map(|t| SaidLine { text: (*t).to_string(), ..SaidLine::default() }).collect(),
        state: vec![0; right.len()],
        other: vec![Vec::new(); right.len()],
    });
    for model in &all {
        for places in [false, true] {
            for corrected in [false, true] {
                if model.name == "right-text" && (places || corrected) {
                    continue;
                }
                let line = |(k, l): (usize, &SaidLine)| match right.get(k) {
                    Some(t) if corrected && model.state[k] == 1 => SaidLine { text: (*t).to_string(), ..SaidLine::default() },
                    _ if places => l.clone(),
                    _ => SaidLine { seen: Vec::new(), ..l.clone() },
                };
                let said: Vec<SaidLine> = model.lines.iter().enumerate().map(line).collect();
                let mut reading = plain.clone();
                reading.say_lines(0, &said, &|| false).map_err(|e| e.to_string())?;
                let way =
                    format!("{page}\t{}\t{}\t{}", model.name, if places { "places" } else { "-" }, if corrected { "corrected" } else { "read" });
                tell(&way, &reading, &truth, model, x);
            }
        }
    }
    Ok(())
}

fn tell(way: &str, reading: &Reading, truth: &[Vec<Known>], model: &Model, x: f64) {
    let found = letters(reading);
    let all: Vec<&Known> = found.iter().flatten().collect();
    let long_s = |name: &str| name.replace('ſ', "s");
    // By the address of the letter found: right, and right when ſ counts as s.
    let mut good: Vec<(*const Known, bool)> = Vec::new();
    for (k, line) in truth.iter().enumerate() {
        for (place, letter) in line.iter().enumerate() {
            let own = nearest(&all, letter.1);
            let one = own.is_some_and(|own| is_one(own, line, place, x));
            let boxed = one || own.is_some_and(|own| is_same(letter.1, own.1, x));
            let named = one || own.is_some_and(|own| own.0 == letter.0);
            let folded = named || own.is_some_and(|own| long_s(&own.0) == long_s(&letter.0));
            if let Some(own) = own.filter(|_| boxed && folded) {
                good.push((std::ptr::from_ref(own), named));
            }
            let name = own.map_or("", |own| own.0.as_str());
            println!("t\t{way}\t{k}\t{}\t{name}\t{}\t{}\t{}", letter.0, u8::from(boxed), u8::from(named), u8::from(folded));
        }
    }
    for (k, (own, line)) in found.iter().zip(reading.lines(0)).enumerate() {
        let characters = reading.characters(0, k);
        let seen = model.lines.get(k).map(|l| l.seen.as_slice()).unwrap_or_default();
        let other = model.other.get(k).map(Vec::as_slice).unwrap_or_default();
        for (n, (letter, shown)) in own.iter().zip(line.letters.iter()).enumerate() {
            let chars = characters.get(n).copied().flatten().map_or(0..0, |(at, count)| at..at + count);
            let chance = chars.clone().filter_map(|i| seen.get(i)).map(|s| s.1).fold(1.0, f64::min);
            let differ = chars.clone().any(|i| other.get(i).copied().unwrap_or(false));
            let state = good.iter().filter(|g| std::ptr::eq(g.0, letter)).map(|g| if g.1 { 2 } else { 1 }).max().unwrap_or(0);
            println!("f\t{way}\t{k}\t{}\t{state}\t{:.3}\t{chance:.4}\t{}", letter.0, shown.doubt, u8::from(differ));
        }
        println!("l\t{way}\t{k}\t{}\t{}\t{}", model.state.get(k).copied().unwrap_or(0), line.missing.len(), reading.left_over(0, k));
    }
}
