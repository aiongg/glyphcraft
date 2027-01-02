//! The languages a name can have in the exported font, by the tags the font file knows them by.

use glyphcraft_kit::{Label, own, t};
use glyphcraft_widgets::finder::Choice;

/// Tag and name, by name.
const NAMES: &[(&str, &str)] = &[
    ("AFK", "Afrikaans"),
    ("SQI", "Albanian"),
    ("ARA", "Arabic"),
    ("HVE", "Armenian"),
    ("ASM", "Assamese"),
    ("AZE", "Azerbaijani"),
    ("EUQ", "Basque"),
    ("BEL", "Belarusian"),
    ("BEN", "Bengali"),
    ("BRE", "Breton"),
    ("BGR", "Bulgarian"),
    ("CAT", "Catalan"),
    ("ZHH", "Chinese (Hong Kong)"),
    ("ZHS", "Chinese (Simplified)"),
    ("ZHT", "Chinese (Traditional)"),
    ("CRT", "Crimean Tatar"),
    ("HRV", "Croatian"),
    ("CSY", "Czech"),
    ("DAN", "Danish"),
    ("NLD", "Dutch"),
    ("ENG", "English"),
    ("ETI", "Estonian"),
    ("FOS", "Faroese"),
    ("FIN", "Finnish"),
    ("FLE", "Flemish"),
    ("FRA", "French"),
    ("FRI", "Frisian"),
    ("KAT", "Georgian"),
    ("DEU", "German"),
    ("ELL", "Greek"),
    ("GRN", "Greenlandic"),
    ("GUJ", "Gujarati"),
    ("HAU", "Hausa"),
    ("IWR", "Hebrew"),
    ("HIN", "Hindi"),
    ("HUN", "Hungarian"),
    ("ISL", "Icelandic"),
    ("IRI", "Irish"),
    ("ITA", "Italian"),
    ("JPN", "Japanese"),
    ("KAN", "Kannada"),
    ("KAZ", "Kazakh"),
    ("KHM", "Khmer"),
    ("KOK", "Konkani"),
    ("KOR", "Korean"),
    ("LAO", "Lao"),
    ("LVI", "Latvian"),
    ("LTH", "Lithuanian"),
    ("LSB", "Lower Sorbian"),
    ("MKD", "Macedonian"),
    ("MLY", "Malay"),
    ("MLR", "Malayalam"),
    ("MTS", "Maltese"),
    ("MAR", "Marathi"),
    ("MNG", "Mongolian"),
    ("NEP", "Nepali"),
    ("NOB", "Norwegian"),
    ("ORI", "Odia"),
    ("PAS", "Pashto"),
    ("PLK", "Polish"),
    ("PTG", "Portuguese"),
    ("PAN", "Punjabi"),
    ("ROM", "Romanian"),
    ("MOL", "Romanian (Moldova)"),
    ("RMS", "Romansh"),
    ("RUS", "Russian"),
    ("SAN", "Sanskrit"),
    ("SRB", "Serbian"),
    ("SKY", "Slovak"),
    ("SLV", "Slovenian"),
    ("ESP", "Spanish"),
    ("SVE", "Swedish"),
    ("TAM", "Tamil"),
    ("TAT", "Tatar"),
    ("TEL", "Telugu"),
    ("THA", "Thai"),
    ("TIB", "Tibetan"),
    ("TRK", "Turkish"),
    ("UKR", "Ukrainian"),
    ("USB", "Upper Sorbian"),
    ("URD", "Urdu"),
    ("UYG", "Uyghur"),
    ("UZB", "Uzbek"),
    ("VIT", "Vietnamese"),
    ("WEL", "Welsh"),
];

/// The language a tag stands for, in English; the tag itself where it is unknown.
pub fn name(tag: &str) -> &str {
    NAMES.iter().find(|(known, _)| *known == tag).map_or(tag, |(_, name)| name)
}

/// [`name`] in the language of the window.
pub fn shown(tag: &str) -> Label<'_> {
    NAMES.iter().find(|(known, _)| *known == tag).map_or_else(|| own(tag), |(_, name)| Label::from(*name))
}

/// The languages that are not in `taken`, for the search behind a **+**.
pub fn choices(taken: &[&str]) -> Vec<Choice> {
    let free = NAMES.iter().filter(|(tag, _)| !taken.contains(tag));
    free.map(|(tag, name)| Choice { key: (*tag).to_owned(), name: t(name).to_owned(), also: format!("{tag} {name}"), what: String::new() }).collect()
}
