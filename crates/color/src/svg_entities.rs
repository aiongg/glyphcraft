//! How far an SVG file's XML entities expand, worked out before the XML parser sees the file. The
//! parser copies an entity's text into place at every reference and bounds only references inside
//! entities, so a small file that names one large entity many times would take any amount of memory.

use std::collections::HashMap;

use crate::{ColorError, MAX_SVG_EXPANDED_BYTES};

/// Most references times declarations: the parser searches the list of declarations at each
/// reference.
const MAX_ENTITY_WORK: usize = 50_000_000;
/// How deep the parser follows entities inside entities; a file with deeper ones is refused.
const MAX_ENTITY_DEPTH: usize = 10;

/// Refuses text whose entity references expand to more than [`MAX_SVG_EXPANDED_BYTES`], or that
/// has too many of them for its declarations. Never counts less than the parser would copy.
pub(crate) fn check(text: &str) -> Result<(), ColorError> {
    let entities = declared(text);
    if entities.is_empty() {
        // Without declarations the parser refuses any reference but the predefined ones.
        return Ok(());
    }
    let count = references(text).count();
    if count.saturating_mul(entities.len()) > MAX_ENTITY_WORK {
        return Err(ColorError::BadSvg(format!("it has {count} entity references to {} declarations", entities.len())));
    }
    // Each entity's length with the entities it names expanded, one level more in each round.
    let mut sizes: HashMap<&str, usize> = entities.iter().map(|(name, e)| (*name, e.len)).collect();
    if entities.values().any(|e| !e.names.is_empty()) {
        for _ in 0..MAX_ENTITY_DEPTH {
            sizes = entities.iter().map(|(name, e)| (*name, e.names.iter().fold(e.len, |sum, n| sum.saturating_add(size(&sizes, n))))).collect();
        }
    }
    // The references outside the declarations: those inside are part of the sizes.
    let mut named: HashMap<&str, usize> = HashMap::new();
    references(text).for_each(|name| *named.entry(name).or_default() += 1);
    for name in entities.values().flat_map(|e| &e.names) {
        if let Some(n) = named.get_mut(name) {
            *n = n.saturating_sub(1);
        }
    }
    let expanded = named.iter().fold(0usize, |sum, (name, n)| sum.saturating_add(size(&sizes, name).saturating_mul(*n)));
    if expanded > MAX_SVG_EXPANDED_BYTES {
        return Err(ColorError::BadSvg(format!("its entities expand to more than {MAX_SVG_EXPANDED_BYTES} bytes")));
    }
    Ok(())
}

fn size(sizes: &HashMap<&str, usize>, name: &str) -> usize {
    sizes.get(name).copied().unwrap_or(0)
}

/// An entity declaration's value: its length and the entities it names.
#[derive(Default)]
struct Entity<'a> {
    len: usize,
    names: Vec<&'a str>,
}

/// The entities `text` declares, by name. Declarations of one name are added together, since a
/// comment can hold one the parser does not see.
fn declared(text: &str) -> HashMap<&str, Entity<'_>> {
    let mut out: HashMap<&str, Entity<'_>> = HashMap::new();
    for rest in text.split("<!ENTITY").skip(1) {
        let rest = rest.trim_start();
        let rest = rest.strip_prefix('%').map_or(rest, str::trim_start);
        let Some((name, rest)) = rest.split_once(|c: char| c.is_ascii_whitespace()) else { continue };
        let rest = rest.trim_start();
        // An entity kept in another file has no text here, and the parser reads none for it.
        let Some(quote) = rest.chars().next().filter(|c| matches!(c, '"' | '\'')) else { continue };
        let value = rest.get(1..).unwrap_or_default();
        let value = value.split_once(quote).map_or(value, |(value, _)| value);
        let entity = out.entry(name).or_default();
        entity.len = entity.len.saturating_add(value.len());
        entity.names.extend(references(value));
    }
    out
}

/// The names of the entity references in `text`, without character references and the five
/// predefined entities.
fn references(text: &str) -> impl Iterator<Item = &str> {
    text.split('&')
        .skip(1)
        .filter_map(|rest| rest.split_once(';'))
        .map(|(name, _)| name)
        .filter(|name| !name.starts_with('#') && !matches!(*name, "amp" | "lt" | "gt" | "apos" | "quot"))
}

#[cfg(test)]
mod tests {
    use super::check;

    fn file(entities: &str, content: &str) -> String {
        format!("<!DOCTYPE svg [{entities}]><svg xmlns=\"http://www.w3.org/2000/svg\">{content}</svg>")
    }

    #[test]
    fn entities_that_expand_past_the_limit_are_refused_before_parsing() {
        let long = format!("<!ENTITY e \"{}\">", "x".repeat(100_000));
        // 100,000 bytes named 1,000 times is over 64 MiB; 100 times is not.
        assert!(check(&file(&long, &"&e;".repeat(1_000))).is_err());
        assert!(check(&file(&long, &format!("<g id=\"{}\"/>", "&e;".repeat(1_000)))).is_err());
        assert!(check(&file(&long, &"&e;".repeat(100))).is_ok());

        // Each entity names the one before it ten times.
        let mut nested = String::from("<!ENTITY e0 'lol'>");
        for i in 1..9 {
            nested.push_str(&format!("<!ENTITY e{i} '{}'>", format!("&e{};", i - 1).repeat(10)));
        }
        assert!(check(&file(&nested, "&e8;")).is_err());
        assert!(check(&file(&nested, "&e3;")).is_ok());
        // An entity that names itself.
        assert!(check(&file("<!ENTITY a '&a;&a;&a;&a;&a;&a;&a;&a;&a;&a;'>", "&a;")).is_err());

        // Many declarations and many references: the parser would search the one for each other.
        let many: String = (0..10_000).map(|i| format!("<!ENTITY n{i} 'v'>")).collect();
        assert!(check(&file(&many, &"&n9999;".repeat(10_000))).is_err());
    }

    #[test]
    fn the_entities_drawing_programs_write_are_accepted() {
        let namespaces = "<!ENTITY ns_svg \"http://www.w3.org/2000/svg\"><!ENTITY st0 'fill:#ff0000;stroke:none'>";
        assert!(check(&file(namespaces, &"<path style=\"&st0;\" d=\"M0 0\"/>".repeat(5_000))).is_ok());
        // Predefined entities and character references declare nothing.
        assert!(check(&file("", &"&amp;&#65;".repeat(100_000))).is_ok());
    }
}
