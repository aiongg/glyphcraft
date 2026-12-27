//! Which style a bold or an italic belongs to: the rule behind name ID 1 of an exported font and the style-map
//! family of a designspace instance.

/// What `style` is called without the words its flags say, and whether it has a word for each of them: the last
/// `Regular` (when neither bold nor italic), `Bold` (when bold) and `Italic` or `Oblique` (when italic) are taken out
/// (glyphsLib's `_get_linked_style`).
fn without_flag_words(style: &str, mut bold: bool, mut italic: bool) -> (String, bool) {
    let mut regular = !(bold || italic);
    let mut kept = Vec::new();
    for part in style.split_whitespace().rev() {
        if part == "Regular" && regular {
            regular = false;
        } else if part == "Bold" && bold {
            bold = false;
        } else if (part == "Italic" || part == "Oblique") && italic {
            italic = false;
        } else {
            kept.push(part);
        }
    }
    kept.reverse();
    (kept.join(" "), !bold && !italic)
}

/// The words of `style` left once those its flags say are taken out.
pub fn linked_style_words(style: &str, bold: bool, italic: bool) -> String {
    without_flag_words(style, bold, italic).0
}

/// The words that follow the family name in the style-linked family of `style`; empty for the family of Regular.
///
/// `link` is the instance's Link Style. `Regular` on a bold or an italic is the family of Regular, whatever the style is
/// called. No link takes the base from the style's name: *Condensed Bold* is the bold of *Condensed*. A bold or an italic
/// whose name doesn't say so, such as *SemiBold*, names no base and belongs to Regular.
pub fn linked_base(style: &str, bold: bool, italic: bool, link: Option<&str>) -> String {
    match link.filter(|l| !l.is_empty()) {
        Some("Regular") if bold || italic => String::new(),
        Some(l) if l != "Regular" => l.to_string(),
        _ => match without_flag_words(style, bold, italic) {
            (words, true) => words,
            (_, false) => String::new(),
        },
    }
}
