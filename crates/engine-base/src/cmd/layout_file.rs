//! Part of `cmd::layout_file`: what more than one area uses of it.

use super::*;
use crate::params::Params;

/// Most characters of a face name given as `face`.
const MAX_FACE_NAME: usize = 256;

/// The face of a collection whose full name (name ID 4) or PostScript name (name ID 6) is
/// `name`; a number given as text is the face number.
pub fn face_by_name(p: &Params<'_>, bytes: &[u8], name: &str) -> Result<u32> {
    if let Ok(index) = name.parse::<u32>() {
        return Ok(index);
    }
    if name.len() > MAX_FACE_NAME {
        return Err(p.bad(format!("`face` is longer than {MAX_FACE_NAME} characters")));
    }
    use skrifa::raw::{FontData, FontRead};
    let count = crate::cmd::file_io::input_face_count(bytes)?;
    for face in 0..count {
        let font = crate::cmd::file_io::input_font(bytes, face)?;
        let Some(table) = font.get(*b"name") else { continue };
        let Ok(names) = skrifa::raw::tables::name::Name::read(FontData::new(table)) else { continue };
        let data = names.string_data();
        let found =
            names.name_record().iter().any(|r| matches!(r.name_id().to_u16(), 4 | 6) && r.string(data).is_ok_and(|s| s.chars().eq(name.chars())));
        if found {
            return Ok(face);
        }
    }
    Err(p.bad(format!("no face of the file has the full or PostScript name \"{name}\"")))
}
