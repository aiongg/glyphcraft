//! The countries and the languages used in them, from the Unicode CLDR, into `data/countries.txt`:
//! `cargo run -p glyphcraft-glyphdata --example countries -- <CLDR checkout>`, at the release `xtask/glyphsets.toml` pins.
//! It reads `common/supplemental/supplementalData.xml` (the languages of each territory, and the continents) and
//! `common/main/*.xml` (the names).
// A tool for developers may stop with a message.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::path::Path;

/// A language without an official status in a country is listed when at least this share of the people there use it.
const WIDELY_USED_PERCENT: f64 = 20.0;
/// Languages listed below that limit, by country: those of the indigenous peoples of Taiwan CLDR counts there.
const ALSO: &[(&str, &[&str])] = &[("TW", &["trv"])];
/// Countries called by CLDR's short name, as their character sets are.
const SHORT_NAMES: &[&str] = &["HK", "MO"];
/// The continents.
const CONTINENTS: &[&str] = &["150", "142", "002", "019", "009"];
/// What CLDR files under Oceania only because it belongs nowhere else (Antarctica and remote islands).
const OUTLYING: &str = "QO";

fn attribute<'x>(tag: &'x str, name: &str) -> Option<&'x str> {
    let start = tag.find(&format!(" {name}=\""))? + name.len() + 3;
    tag[start..].split('"').next()
}

/// The start tags `<name …>` in `xml`, each with the text up to the next `<`.
fn tags<'x>(xml: &'x str, name: &str) -> Vec<(&'x str, &'x str)> {
    let open = format!("<{name} ");
    let mut parts = xml.split(open.as_str());
    let before = parts.next().unwrap_or_default().len();
    let mut at = before;
    let mut out = Vec::new();
    for part in parts {
        let tag = &xml[at + open.len() - 1..];
        let end = tag.find('>').expect("a tag ends");
        out.push((&tag[..end], tag[end + 1..].split('<').next().unwrap_or_default()));
        at += open.len() + part.len();
    }
    out
}

fn between<'x>(xml: &'x str, open: &str, close: &str) -> &'x str {
    xml.split(open).nth(1).and_then(|rest| rest.split(close).next()).unwrap_or_default()
}

/// The names a locale file gives the territories: the usual one of each, and the others.
fn names(xml: &str) -> HashMap<String, (String, Vec<String>)> {
    let mut out: HashMap<String, (String, Vec<String>)> = HashMap::new();
    for (tag, text) in tags(between(xml, "<territories>", "</territories>"), "territory") {
        let code = attribute(tag, "type").expect("a territory has a code");
        let text = text.replace("&amp;", "&");
        // CLDR writes ↑↑↑ where a locale takes the name of its parent.
        if text.contains('↑') {
            continue;
        }
        let (name, others) = out.entry(code.to_string()).or_default();
        match attribute(tag, "alt") {
            None => *name = text,
            Some("short") if SHORT_NAMES.contains(&code) => others.insert(0, text),
            Some(_) => others.push(text),
        }
    }
    for code in SHORT_NAMES {
        if let Some((name, others)) = out.get_mut(*code)
            && !others.is_empty()
        {
            std::mem::swap(name, &mut others[0]);
        }
    }
    out.retain(|_, (name, _)| !name.is_empty());
    out
}

fn main() {
    let folder = std::env::args().nth(1).expect("usage: countries <CLDR checkout>");
    let common = Path::new(&folder).join("common");
    let read = |path: &str| std::fs::read_to_string(common.join(path)).unwrap_or_else(|e| panic!("{path}: {e}"));
    let supplemental = read("supplemental/supplementalData.xml");
    let english = names(&read("main/en.xml"));

    // Each territory's continent, down through the regions between.
    let mut within: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (tag, _) in tags(between(&supplemental, "<territoryContainment>", "</territoryContainment>"), "group") {
        if attribute(tag, "status").is_none() && attribute(tag, "grouping").is_none() {
            let inside = attribute(tag, "contains").unwrap_or_default().split(' ');
            within.entry(attribute(tag, "type").unwrap()).or_default().extend(inside);
        }
    }
    let mut continent: HashMap<&str, &str> = HashMap::new();
    for own in CONTINENTS {
        let mut open = vec![*own];
        while let Some(region) = open.pop() {
            match within.get(region).filter(|_| region != OUTLYING) {
                Some(inside) => open.extend(inside),
                None => drop(continent.insert(region, own)),
            }
        }
    }

    let mut locales: HashMap<String, HashMap<String, (String, Vec<String>)>> = HashMap::new();
    let mut lines = Vec::new();
    for territory in between(&supplemental, "<territoryInfo>", "</territoryInfo>").split("<territory ").skip(1) {
        let head = format!(" {}", territory.split('>').next().unwrap());
        let code = attribute(&head, "type").unwrap();
        let (Some(place), Some((name, others))) = (continent.get(code), english.get(code)) else {
            println!("left out: {code}");
            continue;
        };
        let also = ALSO.iter().find(|(own, _)| *own == code).map_or(&[][..], |(_, ids)| ids);
        let languages: Vec<&str> = tags(territory, "languagePopulation")
            .into_iter()
            .filter_map(|(tag, _)| {
                let id = attribute(tag, "type")?;
                let share: f64 = attribute(tag, "populationPercent")?.parse().ok()?;
                (attribute(tag, "officialStatus").is_some() || share >= WIDELY_USED_PERCENT || also.contains(&id)).then_some(id)
            })
            .collect();
        // What the country is called in its languages.
        let mut own_names: Vec<String> = Vec::new();
        for id in languages.iter().filter(|id| **id != "en") {
            let locale = locales
                .entry((*id).to_string())
                .or_insert_with(|| std::fs::read_to_string(common.join(format!("main/{id}.xml"))).map(|xml| names(&xml)).unwrap_or_default());
            if let Some((own, _)) = locale.get(code)
                && own != name
                && !own_names.contains(own)
            {
                own_names.push(own.clone());
            }
        }
        lines.push(format!("{code}\t{place}\t{name}\t{}\t{}\t{}", others.join("|"), own_names.join("|"), languages.join(" ")));
    }
    lines.sort();
    let mut out = String::from(
        "# Unicode CLDR release-48-2. Unicode License v3 (LICENSE-CLDR.txt). Made by crates/glyphdata/examples/countries.rs.\n\
         # A continent: @code, name. A country: code, continent, name, other names, names in its languages, languages.\n",
    );
    for code in CONTINENTS {
        writeln!(out, "@{code}\t{}", english[*code].0).unwrap();
    }
    for line in &lines {
        writeln!(out, "{line}").unwrap();
    }
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/countries.txt");
    std::fs::write(&path, out).unwrap();
    println!("{} countries in {}", lines.len(), path.display());
}
