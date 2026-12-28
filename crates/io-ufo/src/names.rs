//! The UFO specification's rule for turning a user name (a glyph or layer name) into a file
//! name, as fontTools' `ufoLib.filenames` implements it (MIT; see `NOTICE`).
//!
//! Characters that are illegal in file names on some system become `_`; an uppercase character
//! is followed by `_` so names that differ only in case do not collide on case-insensitive file
//! systems; a leading `.` becomes `_` (unless there is a prefix); a dot-separated part that is a
//! reserved device name on Windows gets a leading `_`; the result is cut to 255 bytes of UTF-8, the
//! most a file system takes (fontTools counts characters), with the prefix and suffix; and a name that already exists (compared without case) gets a
//! fifteen-digit counter.

use std::collections::HashSet;

const ILLEGAL: &[char] = &['"', '*', '+', '/', ':', '<', '>', '?', '[', '\\', ']', '(', ')', '|', '\x7f'];
const RESERVED: &[&str] = &[
    "aux", "clock$", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8", "com9", "con", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6",
    "lpt7", "lpt8", "lpt9", "nul", "prn",
];
/// Most bytes in a file name.
const MAX_LEN: usize = 255;
/// How many counters are tried before giving up on a name.
const MAX_TRIES: u64 = 1_000_000;

fn is_illegal(c: char) -> bool {
    c < ' ' || ILLEGAL.contains(&c)
}

/// Whether `part` (a file name without its extension, or one dot-separated part of a name) is a
/// device name Windows reserves, in any case.
pub fn is_reserved(part: &str) -> bool {
    RESERVED.contains(&part.to_lowercase().as_str())
}

/// `name` with a `_` before every dot-separated part that is a reserved device name.
pub fn escape_reserved(name: &str) -> String {
    name.split('.').map(|part| if is_reserved(part) { format!("_{part}") } else { part.to_string() }).collect::<Vec<_>>().join(".")
}

/// As much of the start of `name` as fits in `bytes`, in whole characters.
fn cut(name: &str, bytes: usize) -> &str {
    let end = name.char_indices().map(|(i, c)| i.saturating_add(c.len_utf8())).take_while(|end| *end <= bytes).last().unwrap_or(0);
    name.get(..end).unwrap_or_default()
}

/// The file name for `user_name`, given the names already taken, lowercased.
pub fn user_name_to_file_name(user_name: &str, existing: &HashSet<String>, prefix: &str, suffix: &str) -> Option<String> {
    let mut name = String::with_capacity(user_name.len() + 8);
    for (i, c) in user_name.chars().enumerate() {
        if i == 0 && c == '.' && prefix.is_empty() || is_illegal(c) {
            name.push('_');
        } else {
            name.push(c);
            if c.to_lowercase().ne(std::iter::once(c)) {
                name.push('_');
            }
        }
    }
    let room = MAX_LEN.saturating_sub(prefix.len() + suffix.len());
    // The `_` before a reserved part counts too.
    let mut keep = room;
    let name = loop {
        let escaped = escape_reserved(cut(&name, keep));
        match escaped.len().saturating_sub(room) {
            0 => break escaped,
            over => keep = keep.saturating_sub(over),
        }
    };
    let full = format!("{prefix}{name}{suffix}");
    if !existing.contains(&full.to_lowercase()) {
        return Some(full);
    }
    // Make room for the counter, then count.
    let stem = cut(&name, room.saturating_sub(15));
    (1..MAX_TRIES).map(|n| format!("{prefix}{stem}{n:015}{suffix}")).find(|f| !existing.contains(&f.to_lowercase()))
}

/// The `.glif` file name of a glyph.
pub fn glyph_file_name(glyph: &str, existing: &HashSet<String>) -> Option<String> {
    user_name_to_file_name(glyph, existing, "", ".glif")
}

/// The directory name of a non-default layer.
pub fn layer_dir_name(layer: &str, existing: &HashSet<String>) -> Option<String> {
    user_name_to_file_name(layer, existing, "glyphs.", "")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(name: &str) -> String {
        glyph_file_name(name, &HashSet::new()).unwrap()
    }

    #[test]
    fn the_specification_examples() {
        // The examples of the UFO 3 conventions page and of fontTools' doctests.
        assert_eq!(f("a"), "a.glif");
        assert_eq!(f("A"), "A_.glif");
        assert_eq!(f("AE"), "A_E_.glif");
        assert_eq!(f("Ae"), "A_e.glif");
        assert_eq!(f("ae"), "ae.glif");
        assert_eq!(f("aE"), "aE_.glif");
        assert_eq!(f("a.alt"), "a.alt.glif");
        assert_eq!(f("A.alt"), "A_.alt.glif");
        assert_eq!(f("A.Alt"), "A_.A_lt.glif");
        assert_eq!(f("A.aLt"), "A_.aL_t.glif");
        assert_eq!(f("A.alT"), "A_.alT_.glif");
        assert_eq!(f("T_H"), "T__H_.glif");
        assert_eq!(f("T_h"), "T__h.glif");
        assert_eq!(f("t_h"), "t_h.glif");
        assert_eq!(f("F_F_I"), "F__F__I_.glif");
        assert_eq!(f("f_f_i"), "f_f_i.glif");
        assert_eq!(f("Aacute_V.swash"), "A_acute_V_.swash.glif");
        assert_eq!(f(".notdef"), "_notdef.glif");
        assert_eq!(f("con"), "_con.glif");
        assert_eq!(f("CON"), "C_O_N_.glif");
        assert_eq!(f("con.alt"), "_con.alt.glif");
        assert_eq!(f("alt.con"), "alt._con.glif");
        assert_eq!(f("a/b"), "a_b.glif");
        assert_eq!(f("\u{c1}"), "\u{c1}_.glif");
    }

    #[test]
    fn clashes_get_a_counter() {
        let taken: HashSet<String> = ["a.glif".to_string()].into();
        assert_eq!(glyph_file_name("A", &HashSet::from(["a_.glif".to_string()])).unwrap(), "A_000000000000001.glif");
        assert_eq!(glyph_file_name("a", &taken).unwrap(), "a000000000000001.glif");
        assert_eq!(layer_dir_name("public.background", &HashSet::new()).unwrap(), "glyphs.public.background");
        assert_eq!(layer_dir_name(".hidden", &HashSet::new()).unwrap(), "glyphs..hidden");
    }

    #[test]
    fn long_names_are_cut() {
        let long = "a".repeat(300);
        let name = f(&long);
        assert_eq!(name.chars().count(), 255);
        assert!(name.ends_with(".glif"));
        // A cut name that is taken makes room for its counter.
        let second = glyph_file_name(&long, &HashSet::from([name])).unwrap();
        assert_eq!(second.chars().count(), 255);
        assert!(second.ends_with("a000000000000001.glif"), "{second}");
    }

    #[test]
    fn long_names_are_cut_by_bytes() {
        for name in ["\u{c4}".repeat(120), "\u{6f22}".repeat(85), "a".repeat(244) + ".con"] {
            let first = layer_dir_name(&name, &HashSet::new()).unwrap();
            let second = layer_dir_name(&name, &HashSet::from([first.to_lowercase()])).unwrap();
            assert!(first.len() <= 255 && first.len() > 250, "{first}");
            assert!(second.len() <= 255 && second.ends_with("000000000000001") && second != first, "{second}");
        }
    }

    /// From fontTools' `Tests/ufoLib/filenames_test.py` (MIT; see `NOTICE`): every ASCII
    /// character, and names that are taken, with a prefix and a suffix.
    #[test]
    fn ascii_and_clashes_as_ufolib_names_them() {
        let ascii: String = (0u8..0x80).map(char::from).collect();
        let want = "_".repeat(32)
            + " !_#$%&'____,-._0123456789_;_=__@A_B_C_D_E_F_G_H_I_J_K_L_M_N_O_P_Q_R_S_T_U_V_W_X_Y_Z____^_`abcdefghijklmnopqrstuvwxyz{_}~_";
        assert_eq!(user_name_to_file_name(&ascii, &HashSet::new(), "", "").as_deref(), Some(want.as_str()));

        let (prefix, suffix) = ("00000.", ".0000000000");
        let taken = "00000.aaaaa.0000000000";
        let counted = |n: usize| format!("00000.aaaaa{n:015}.0000000000");
        for (name, others, want) in [
            ("the plain name is taken", vec![], counted(1)),
            ("so is the first counter", vec![counted(1)], counted(2)),
            ("only the second counter is taken", vec![counted(2)], counted(1)),
        ] {
            let existing: HashSet<String> = others.into_iter().chain([taken.to_string()]).collect();
            assert_eq!(user_name_to_file_name("aaaaa", &existing, prefix, suffix), Some(want), "{name}");
        }
    }
}
