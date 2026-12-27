//! Part of `font_record`: what no area uses of it.

pub use glyphcraft_engine_glyphs::font_record::*;

use glyphcraft_model::Font;

/// A row of [`list`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub name: String,
    pub kind: Kind,
    pub bytes: usize,
    /// The value reads and keeps the limits.
    pub readable: bool,
}

/// What the record holds, at most [`MAX_VALUES`] of each kind.
pub fn list(font: &Font) -> Vec<Row> {
    let mut rows = Vec::new();
    for kind in KINDS {
        let Some(shelf) = shelf(&font.info.user_data, kind) else { continue };
        rows.extend(shelf.entries.iter().take(MAX_VALUES).map(|(name, stored)| Row {
            name: name.as_str().to_string(),
            kind,
            bytes: stored.as_str().map_or(0, str::len),
            readable: read(stored).is_some(),
        }));
    }
    rows
}

/// Whose value `name` is, also when it cannot be read.
pub fn kind_of(font: &Font, name: &str) -> Option<Kind> {
    held(&font.info.user_data, name)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use serde_json::json;

    use std::sync::Arc;

    use glyphcraft_model::UserData;
    use glyphcraft_model::fc_keys::RECORD;
    use glyphcraft_model::plist::{Str, Value as Plist};

    use super::*;

    fn stored(data: &mut UserData, kind: Kind, name: &str, text: &str) {
        let shelf = dict_at(&mut data.0, RECORD).and_then(|r| dict_at(r, kind.id())).unwrap();
        shelf.insert(name, Plist::String(Str::new(text)));
    }

    #[test]
    fn what_a_file_holds_is_read_only_within_the_limits() {
        let deep = format!("{}1{}", "[".repeat(MAX_DEPTH + 1), "]".repeat(MAX_DEPTH + 1));
        let deepest = format!("{}1{}", "[".repeat(100_000), "]".repeat(100_000));
        let many = format!("[{}1]", "1,".repeat(MAX_PARTS));
        let long = format!("\"{}\"", "x".repeat(MAX_VALUE_BYTES));
        for hostile in ["", "{", "{\"a\":}", "1 2", deep.as_str(), deepest.as_str(), many.as_str(), long.as_str()] {
            let mut font = Font::new("Test");
            let data = &mut Arc::make_mut(&mut font.info).user_data;
            stored(data, Kind::Made, "sets", hostile);
            stored(data, Kind::Made, "texts", "[1]");
            assert_eq!(get(&font, "sets"), None);
            assert_eq!(get(&font, "texts"), Some((Kind::Made, json!([1]))), "the others still read");
            assert_eq!(list(&font).iter().map(|r| r.readable).collect::<Vec<_>>(), [false, true]);
            let data = &mut Arc::make_mut(&mut font.info).user_data;
            assert_eq!(put(data, Kind::Made, "sets", &json!({"a": 1})), Ok(true), "a new value replaces it");
        }
        // Something else where the record or a shelf should be.
        for other in [Plist::String(Str::new("x")), Plist::Dict([("made".into(), Plist::String(Str::new("x")))].into_iter().collect())] {
            let mut font = Font::new("Test");
            Arc::make_mut(&mut font.info).user_data.0.insert(RECORD, other);
            assert_eq!((get(&font, "sets"), list(&font)), (None, Vec::new()));
            assert_eq!(put(&mut Arc::make_mut(&mut font.info).user_data, Kind::Made, "sets", &json!(1)), Ok(true));
            assert_eq!(get(&font, "sets"), Some((Kind::Made, json!(1))));
        }
    }

    #[test]
    fn the_record_goes_with_its_last_value_and_leaves_other_data_alone() {
        let mut data = UserData::default();
        data.0.insert("org.example", Plist::String(Str::new("kept")));
        let before = data.clone();
        assert_eq!(put(&mut data, Kind::Made, "a", &json!(1)), Ok(true));
        assert_eq!(put(&mut data, Kind::Noted, "b", &json!(2)), Ok(true));
        assert!(put(&mut data, Kind::Noted, "a", &json!(1)).is_err(), "a name is of one kind");
        assert_eq!(put(&mut data, Kind::Made, "a", &json!(1)), Ok(false));
        assert_eq!((remove(&mut data, "a"), remove(&mut data, "a"), remove(&mut data, "b")), (Some(Kind::Made), None, Some(Kind::Noted)));
        assert_eq!(data, before);
    }

    #[test]
    fn all_values_together_have_a_limit() {
        let mut data = UserData::default();
        let big = json!("x".repeat(MAX_VALUE_BYTES - 2));
        for i in 0..4 {
            assert_eq!(put(&mut data, Kind::Made, &format!("v{i}"), &big), Ok(true));
        }
        assert!(put(&mut data, Kind::Made, "v4", &json!(1)).is_err());
        assert_eq!(put(&mut data, Kind::Made, "v0", &json!(1)), Ok(true), "a value may get shorter");
        let mut data = UserData::default();
        for i in 0..MAX_VALUES {
            assert_eq!(put(&mut data, Kind::Noted, &format!("v{i}"), &json!(i)), Ok(true));
        }
        assert!(put(&mut data, Kind::Made, "more", &json!(1)).is_err());
        assert!(["", "a b", "é", "n".repeat(MAX_NAME + 1).as_str()].into_iter().all(|name| check_name(name).is_err()));
    }
}
