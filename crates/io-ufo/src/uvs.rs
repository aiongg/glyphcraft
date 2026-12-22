//! `public.unicodeVariationSequences` of the masters' font libs. The default master's is the
//! font's list; a master whose lib says the same holds a copy of it, and one that says something
//! else keeps it as user data.

use std::sync::Arc;

use glyphcraft_model::{
    Font, Master, VARIATION_SEQUENCES_KEY as KEY, effective_variation_sequences, is_ufo_family, variation_sequences_from_value,
    variation_sequences_to_value,
};
use glyphcraft_plist::{Dict, Value};

/// Types the default master's key into the font's list, and drops the copies of it from every
/// master's user data. A value of another form stays user data; the reply says so.
pub(crate) fn read(font: &mut Font, default_id: &str) -> Option<String> {
    let value = font.masters.iter().find(|m| m.id == default_id)?.user_data.get(KEY)?;
    let Some(list) = variation_sequences_from_value(value) else {
        return Some(format!("`{KEY}` is not a list of variation sequences: it is kept as it is and not compiled"));
    };
    for m in Arc::make_mut(&mut font.masters).iter_mut() {
        let same = m.user_data.get(KEY).and_then(variation_sequences_from_value).is_some_and(|own| own == list);
        if same {
            m.user_data.0.entries.retain(|(k, _)| k.as_str() != KEY);
        }
    }
    Arc::make_mut(&mut font.info).variation_sequences = list;
    None
}

/// Puts the font's sequences into the lib of the default master, and of a master whose file
/// held a copy. In a font that is not from UFO sources the list includes those the glyph names
/// stand for. A kept value that says the same stays as written.
pub(crate) fn write(lib: &mut Dict, font: &Font, master: &Master, is_default: bool) {
    // The master's own value, kept as user data, is written with the rest of it. On the default
    // master that is a value of another form, which the font's list replaces once it has entries.
    let own = master.user_data.get(KEY).is_some();
    if (own && !is_default) || !(is_default || lib.get(KEY).is_some()) {
        return;
    }
    let list: Vec<_> = if is_ufo_family(font.source.format) {
        font.info.variation_sequences.clone()
    } else {
        effective_variation_sequences(font).into_iter().map(|(s, _)| s).collect()
    };
    if own && list.is_empty() {
        return;
    }
    if lib.get(KEY).and_then(variation_sequences_from_value).is_some_and(|kept| kept == list) {
        return;
    }
    let value: Option<Value> = variation_sequences_to_value(&list);
    crate::ufo::patch(lib, KEY, value);
}
