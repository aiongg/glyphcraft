//! Part of `extension_index`: what only this area uses of it.

pub use glyphcraft_engine_base::extension_index::*;

use std::path::{Path, PathBuf};

/// Largest screenshot shown, in bytes.
pub const MAX_SCREENSHOT_BYTES: usize = 8 << 20;
/// Most indexes in the user's list.
pub const MAX_INDEXES: usize = 64;

/// The sources of the user's list, one per non-empty line, in order, at most [`MAX_INDEXES`].
pub fn parse_sources(text: &str) -> Vec<IndexSource> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|l| match l.strip_prefix(MANUAL_PREFIX) {
            Some(rest) => IndexSource { location: rest.trim().to_string(), automatic_updates: false },
            None => IndexSource { location: l.to_string(), automatic_updates: true },
        })
        .filter(|s| !s.location.is_empty())
        .take(MAX_INDEXES)
        .collect()
}

/// Where an index or an entry's file is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Location {
    /// Fetched by the desktop app; may carry credentials.
    Https(String),
    /// Read from disk.
    Local(PathBuf),
}

impl Location {
    /// Reads a source line's location: an HTTPS URL, a `file://` URL or an absolute path.
    pub fn of_source(location: &str) -> Result<Location, String> {
        match scheme(location).map(str::to_ascii_lowercase).as_deref() {
            Some("https") => Ok(Location::Https(location.to_string())),
            Some("file") => Ok(Location::Local(PathBuf::from(location.split_once("://").map_or(location, |(_, p)| p)))),
            Some("http") => Err(format!("{}: only https:// indexes are fetched", redact(location))),
            Some(other) => Err(format!("{}: {other}:// is not read; give a full path or an https:// URL", redact(location))),
            None if Path::new(location).is_absolute() => Ok(Location::Local(PathBuf::from(location))),
            None => Err(format!("{}: give a full path or an https:// URL", redact(location))),
        }
    }

    /// Where `reference` (an entry's `url` or `screenshot`) points, relative to the index at
    /// `self`: a URL or absolute path as it is, else a path beside a local index or a URL beside
    /// an HTTPS one (which keeps the index's credentials).
    pub fn resolve(&self, reference: &str) -> Location {
        match scheme(reference).map(str::to_ascii_lowercase).as_deref() {
            Some("https") => return Location::Https(reference.to_string()),
            // A file:// reference reads from disk only for a local index; for an HTTPS index it
            // stays a URL, which the fetch refuses.
            Some(_) => {
                return match self {
                    Location::Local(_) => Location::Local(PathBuf::from(reference.split_once("://").map_or(reference, |(_, p)| p))),
                    Location::Https(_) => Location::Https(reference.to_string()),
                };
            }
            None => {}
        }
        match self {
            Location::Local(index) => {
                let path = PathBuf::from(reference);
                match index.parent() {
                    Some(dir) if path.is_relative() => Location::Local(dir.join(path)),
                    _ => Location::Local(path),
                }
            }
            Location::Https(index) => Location::Https(join_url(index, reference)),
        }
    }
}

/// `reference` resolved against the HTTPS URL `base`: from the host for `/path`, else beside
/// the base's last path segment.
fn join_url(base: &str, reference: &str) -> String {
    let base = base.split(['?', '#']).next().unwrap_or(base);
    let after_scheme = base.find("://").map_or(0, |i| i.saturating_add(3));
    let rest = base.get(after_scheme..).unwrap_or_default();
    let host_end = after_scheme.saturating_add(rest.find('/').unwrap_or(rest.len()));
    if reference.starts_with('/') {
        return format!("{}{reference}", base.get(..host_end).unwrap_or(base));
    }
    let dir_end = match base.rfind('/') {
        Some(i) if i >= host_end => i,
        _ => return format!("{base}/{reference}"),
    };
    format!("{}/{reference}", base.get(..dir_end).unwrap_or(base))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]
    use super::*;

    #[test]
    fn sources_locations_and_credentials() {
        let text = "  /srv/index.json\n\nmanual https://user:pa%40ss@example.com/ext/index.json\nhttp://plain.example\n";
        let sources = parse_sources(text);
        assert_eq!(sources.len(), 3);
        assert!(sources[0].automatic_updates && !sources[1].automatic_updates);
        assert_eq!(sources_text(&sources), "/srv/index.json\nmanual https://user:pa%40ss@example.com/ext/index.json\nhttp://plain.example");
        assert!(Location::of_source(&sources[2].location).unwrap_err().contains("https"));
        assert!(Location::of_source("relative/index.json").is_err());
        assert_eq!(redact(&sources[1].location), "https://example.com/ext/index.json");
        assert_eq!(redact("/a@b/index.json"), "/a@b/index.json");
        for (location, shown) in [
            ("https://user:pa/ss@example.com/i.json", "https://example.com/i.json"),
            ("https://user:pa?s#s@example.com/i.json", "https://example.com/i.json"),
            ("user:pass@example.com/i.json", "example.com/i.json"),
            ("https://user@example.com/i.json", "https://example.com/i.json"),
            ("https://example.com/@scope/i.json", "https://example.com/@scope/i.json"),
            ("https://example.com:8443/@scope/i.json", "https://example.com:8443/@scope/i.json"),
            ("https://[::1]:8443/@scope/i.json", "https://[::1]:8443/@scope/i.json"),
            ("file:///srv/a@b/i.json", "file:///srv/a@b/i.json"),
            ("https://user:pw@", "https://"),
        ] {
            assert_eq!(redact(location), shown, "{location}");
        }
        assert!(!Location::of_source("user:secret@example.com/i.json").unwrap_err().contains("secret"));
        assert_eq!(redact_lines("manual https://u:p@a.example/i\n/srv/i.json"), "manual https://a.example/i\n/srv/i.json");

        let remote = Location::of_source(&sources[1].location).unwrap();
        assert_eq!(remote.resolve("files/a.wasm"), Location::Https("https://user:pa%40ss@example.com/ext/files/a.wasm".into()));
        assert_eq!(remote.resolve("/top.wasm"), Location::Https("https://user:pa%40ss@example.com/top.wasm".into()));
        assert_eq!(remote.resolve("https://cdn.example/b.wasm"), Location::Https("https://cdn.example/b.wasm".into()));
        let local = Location::of_source("/srv/index.json").unwrap();
        assert_eq!(local.resolve("a.wasm"), Location::Local(PathBuf::from("/srv/a.wasm")));
        assert_eq!(local.resolve("file:///opt/b.wasm"), Location::Local(PathBuf::from("/opt/b.wasm")));
        let many = "/i.json\n".repeat(MAX_INDEXES + 5);
        assert_eq!(parse_sources(&many).len(), MAX_INDEXES);
    }
}
