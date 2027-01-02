//! The characters that are looked for in each script when nothing is typed yet.

/// The scripts whose letters can be suggested by comparing with fonts. Any other can be typed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Script {
    #[default]
    Latin,
    Greek,
    Cyrillic,
    Hebrew,
}

const FIGURES_AND_MARKS: &str = "0 1 2 3 4 5 6 7 8 9 . , ; : ! ? - – — ( ) [ ] & * § † ’ ‘ “ ” „ « » /";
const LATIN: &str = "a b c d e f g h i j k l m n o p q r s t u v w x y z \
    A B C D E F G H I J K L M N O P Q R S T U V W X Y Z \
    fi fl ff ffi ffl ſ ß æ œ ä ö ü é è ê à â ç ñ Ä Ö Ü É Æ $ £ %";
const GREEK: &str = "α β γ δ ε ζ η θ ι κ λ μ ν ξ ο π ρ σ ς τ υ φ χ ψ ω \
    Α Β Γ Δ Ε Ζ Η Θ Ι Κ Λ Μ Ν Ξ Ο Π Ρ Σ Τ Υ Φ Χ Ψ Ω \
    ά έ ή ί ό ύ ώ ϊ ϋ ἀ ἁ ἄ ἅ ἐ ἑ ἔ ἕ ἠ ἡ ἤ ἥ ἰ ἱ ἴ ἵ ὀ ὁ ὄ ὅ ὐ ὑ ὔ ὕ ὠ ὡ ὤ ὥ \
    ὰ ὲ ὴ ὶ ὸ ὺ ὼ ᾶ ῆ ῖ ῦ ῶ ᾳ ῃ ῳ ᾷ ῇ ῷ ἦ ἧ ἶ ἷ ὖ ὗ ὦ ὧ ῥ ·";
const CYRILLIC: &str = "а б в г д е ё ж з и й к л м н о п р с т у ф х ц ч ш щ ъ ы ь э ю я і ї є ґ ў ѣ \
    А Б В Г Д Е Ё Ж З И Й К Л М Н О П Р С Т У Ф Х Ц Ч Ш Щ Ъ Ы Ь Э Ю Я І Ї Є №";
const HEBREW: &str = "א ב ג ד ה ו ז ח ט י כ ך ל מ ם נ ן ס ע פ ף צ ץ ק ר ש ת ־ ׳ ״";

/// What type of a script has as one letter, in the order of reading. Any other letters in one piece of ink only touch.
const LIGATURES: [(Script, &str); 1] = [(Script::Latin, "ff fi fl ffi ffl fj ffj ft ct st ſt ſi ſl ſſ ſſi ſſl ch ck tz")];

/// Whether several characters are a ligature of one of the scripts.
pub fn is_ligature(text: &str) -> bool {
    LIGATURES.iter().any(|(_, all)| all.split_whitespace().any(|l| l == text))
}

impl Script {
    pub const ALL: [Script; 4] = [Script::Latin, Script::Greek, Script::Cyrillic, Script::Hebrew];

    /// The characters and ligatures to draw from each font. One of several characters (`fi`) is a
    /// ligature: the glyph for it, if the font has one.
    pub fn letters(self) -> impl Iterator<Item = &'static str> {
        let own = match self {
            Script::Latin => LATIN,
            Script::Greek => GREEK,
            Script::Cyrillic => CYRILLIC,
            Script::Hebrew => HEBREW,
        };
        own.split_whitespace().chain(FIGURES_AND_MARKS.split_whitespace())
    }

    /// The letter whose height is the x-height of a font in this script.
    pub fn measure(self) -> char {
        match self {
            Script::Latin => 'x',
            Script::Greek => 'ν',
            Script::Cyrillic => 'х',
            Script::Hebrew => 'ה',
        }
    }
}
