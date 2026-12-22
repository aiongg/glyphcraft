//! The font's variation sequences, kept in its user data under
//! `public.unicodeVariationSequences`, the UFO lib's key.

use std::borrow::Cow;

use glyphcraft_model::{Font, FontInfo, UserData, VARIATION_SEQUENCES_KEY as KEY, variation_sequences_from_value, variation_sequences_to_value};

/// Types the user data key; a value of another form stays user data.
pub(crate) fn take(info: &mut FontInfo) {
    let Some(list) = info.user_data.get(KEY).and_then(variation_sequences_from_value) else { return };
    info.variation_sequences = list;
    info.user_data.0.entries.retain(|(k, _)| k.as_str() != KEY);
}

/// The font user data as written: with the key when the font lists sequences.
pub(crate) fn user_data<'a>(font: &Font, user: Cow<'a, UserData>) -> Cow<'a, UserData> {
    let Some(value) = variation_sequences_to_value(&font.info.variation_sequences) else { return user };
    let mut out = user.into_owned();
    out.0.entries.retain(|(k, _)| k.as_str() != KEY);
    out.0.insert(KEY, value);
    Cow::Owned(out)
}
