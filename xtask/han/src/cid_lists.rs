//! `cargo run -p glyphcraft-han-data -- cid-lists <folder>`: the numbers of the characters in the public collections for
//! Chinese, Japanese and Korean, into `crates/cid-lists/data/cid-lists.bin`. The folder is a checkout of cmap-resources
//! (github.com/adobe-type-tools/cmap-resources). The codes come from `cid2code.txt` of each collection, the last CID of each
//! supplement from its identity CMaps (`CMap/<collection>-<supplement>`).

use std::collections::BTreeMap;
use std::path::Path;

use glyphcraft_cid_lists::{Codes, List, REGISTRY, read, write};

const OUT: &str = "crates/cid-lists/data/cid-lists.bin";
const LICENSE: &str = "crates/cid-lists/data/LICENSE-cmap-resources.txt";
/// The ordering, its newest supplement, the column with its characters, and the column with their older forms.
const SOURCES: &[(&str, u32, &str, Option<&str>)] = &[
    ("Japan1", 7, "UniJIS2004-UTF32", Some("UniJIS-UTF32")),
    ("GB1", 6, "UniGB-UTF32", None),
    ("CNS1", 7, "UniCNS-UTF32", None),
    ("Korea1", 2, "UniKS-UTF32", None),
    ("KR", 9, "UniAKR-UTF32", None),
    ("Manga1", 0, "UniManga-UTF32", None),
];

fn text(path: &Path) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// The characters of the column `name`, and those of its vertical forms (a `v` behind the code).
fn column(table: &str, name: &str) -> Result<[BTreeMap<u32, u32>; 2], String> {
    let mut rows = table.lines().filter(|line| !line.starts_with('#'));
    let place = rows.next().and_then(|head| head.split('\t').position(|title| title.trim() == name));
    let place = place.ok_or_else(|| format!("no column {name}"))?;
    let mut out = [BTreeMap::new(), BTreeMap::new()];
    for row in rows {
        let mut fields = row.split('\t');
        let Some(cid) = fields.next().and_then(|cid| cid.trim().parse::<u32>().ok()) else { continue };
        let Some(codes) = fields.nth(place.saturating_sub(1)).map(str::trim).filter(|codes| *codes != "*") else { continue };
        for code in codes.split(',') {
            let (hex, vertical) = code.strip_suffix('v').map_or((code, false), |hex| (hex, true));
            let number = u32::from_str_radix(hex, 16).map_err(|_| format!("{name}: {code} of CID {cid} is no code"))?;
            let [flat, upright] = &mut out;
            if (if vertical { upright } else { flat }).insert(number, cid).is_some() {
                return Err(format!("{name}: {code} has two CIDs"));
            }
        }
    }
    Ok(out)
}

/// The last CID of an identity CMap: `<5a00> <5a13> 23040` ends at 23059.
fn last(cmap: &str) -> Option<u32> {
    let hex = |part: &str| u32::from_str_radix(part.strip_prefix('<')?.strip_suffix('>')?, 16).ok();
    let ends = cmap.lines().filter_map(|line| {
        let mut parts = line.split_whitespace();
        let (from, to, cid) = (hex(parts.next()?)?, hex(parts.next()?)?, parts.next()?.parse::<u32>().ok()?);
        cid.checked_add(to.checked_sub(from)?)
    });
    ends.max()
}

pub fn run(root: &Path, args: &[&str]) -> Result<(), String> {
    let [folder] = args else { return Err("usage: cargo run -p glyphcraft-han-data -- cid-lists <checkout of cmap-resources>".into()) };
    let folder = Path::new(folder);
    let mut lists = Vec::new();
    for (ordering, newest, name, older) in SOURCES {
        let own = folder.join(format!("{REGISTRY}-{ordering}-{newest}"));
        let table = text(&own.join("cid2code.txt"))?;
        let [codes, vertical] = column(&table, name)?;
        let before: Codes = match older {
            Some(older) => column(&table, older)?[0].iter().filter(|(code, cid)| codes.get(code) != Some(cid)).map(|(c, i)| (*c, *i)).collect(),
            None => Codes::new(),
        };
        let supplements = (0..=*newest).map(|supplement| {
            let name = format!("{REGISTRY}-{ordering}-{supplement}");
            last(&text(&own.join("CMap").join(&name))?).ok_or_else(|| format!("{name} has no CIDs"))
        });
        let list = List {
            ordering: (*ordering).to_string(),
            last: supplements.collect::<Result<_, String>>()?,
            codes: codes.into_iter().collect(),
            vertical: vertical.into_iter().collect(),
            before,
        };
        println!(
            "{ordering}: {} characters, {} vertical, {} older forms, last CIDs {:?}",
            list.codes.len(),
            list.vertical.len(),
            list.before.len(),
            list.last
        );
        lists.push(list);
    }
    let made = write(&lists);
    if read(&made).as_ref() != Some(&lists) {
        return Err("the file does not read back".into());
    }
    println!("{} bytes", made.len());
    std::fs::write(root.join(OUT), made).map_err(|e| format!("{OUT}: {e}"))?;
    std::fs::write(root.join(LICENSE), text(&folder.join("LICENSE.md"))?).map_err(|e| format!("{LICENSE}: {e}"))
}
