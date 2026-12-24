//! Characters for which nothing is drawn.

/// Joiners, fillers and signs that steer a text or choose a variant. Signs of the same general category that are drawn,
/// such as the Arabic number sign (U+0600), are not among them.
const STEERS: [(u32, u32); 19] = [
    (0x00AD, 0x00AD),
    (0x034F, 0x034F),
    (0x061C, 0x061C),
    (0x115F, 0x1160),
    (0x17B4, 0x17B5),
    (0x180B, 0x180F),
    (0x200B, 0x200F),
    (0x202A, 0x202E),
    (0x2060, 0x206F),
    (0x2800, 0x2800),
    (0x3164, 0x3164),
    (0xFE00, 0xFE0F),
    (0xFEFF, 0xFEFF),
    (0xFFA0, 0xFFA0),
    (0xFFF9, 0xFFFB),
    (0x1BCA0, 0x1BCA3),
    (0x1D173, 0x1D17A),
    (0xE0000, 0xE007F),
    (0xE0100, 0xE01EF),
];

/// Whether nothing is to be drawn for a character: spaces, controls, joiners, fillers and the signs that steer a text.
pub fn is_blank(code: u32) -> bool {
    STEERS.iter().any(|(from, to)| (*from..=*to).contains(&code)) || char::from_u32(code).is_some_and(|c| c.is_whitespace() || c.is_control())
}
