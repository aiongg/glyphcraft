//! Which forms Han characters take. One file has those of every language; its `GSUB` table lists them by language, and what
//! it has for no language in particular is what egui draws, which tells no language. So the table is changed in memory: the
//! entry for no language leads to the one that is wanted.

use std::sync::OnceLock;

use glyphcraft_engine::model::param_tables::code_page_of;
use glyphcraft_engine::model::plist::Value;
use glyphcraft_engine::model::{Font, Params, master_lists};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Han {
    Simplified,
    Traditional,
    HongKong,
    Japanese,
    Korean,
}

impl Han {
    const ALL: [Han; 5] = [Han::Simplified, Han::Traditional, Han::HongKong, Han::Japanese, Han::Korean];

    /// Its tag in the tables of a font.
    pub fn tag(self) -> &'static [u8; 4] {
        match self {
            Han::Simplified => b"ZHS ",
            Han::Traditional => b"ZHT ",
            Han::HongKong => b"ZHH ",
            Han::Japanese => b"JAN ",
            Han::Korean => b"KOR ",
        }
    }

    fn of_tag(tag: &str) -> Option<Han> {
        Han::ALL.into_iter().find(|han| han.tag().starts_with(tag.trim_end().as_bytes()) && tag.trim_end().len() == 3)
    }

    /// The language of the app, for its own texts.
    pub fn of_app() -> Han {
        static APP: OnceLock<Han> = OnceLock::new();
        *APP.get_or_init(|| {
            use craft::i18n::Han as Forms;
            match sys_locale::get_locale().as_deref().and_then(craft::i18n::han) {
                Some(Forms::Traditional) => Han::Traditional,
                Some(Forms::HongKong) => Han::HongKong,
                Some(Forms::Japanese) => Han::Japanese,
                Some(Forms::Korean) => Han::Korean,
                _ => Han::Simplified,
            }
        })
    }

    /// The language `font` is made for: by its character collection, else by its only East Asian code page, else by the only
    /// East Asian language it has a family name in. `None` when none of them tells.
    pub fn of_font(font: &Font) -> Option<Han> {
        let params = || std::iter::once(&font.info.params).chain(font.masters.first().map(|master| &master.params));
        params().find_map(collection).or_else(|| params().find_map(|params| only(pages(params)))).or_else(|| {
            let names = font.info.properties.get("familyNames")?;
            only(master_lists::other_languages(names).filter_map(|name| Han::of_tag(&name.language)))
        })
    }
}

fn collection(params: &Params) -> Option<Han> {
    let name = params.get("ROS")?.as_str()?;
    let known = [("Japan", Han::Japanese), ("GB1", Han::Simplified), ("CNS1", Han::Traditional), ("Korea", Han::Korean), ("-KR", Han::Korean)];
    known.into_iter().find(|(part, _)| name.contains(part)).map(|(_, han)| han)
}

fn pages(params: &Params) -> impl Iterator<Item = Han> {
    let items = params.get(master_lists::CODE_PAGES).and_then(Value::as_array).map(|list| list.items.as_slice()).unwrap_or_default();
    items.iter().take(64).filter_map(|item| {
        let number = item.as_num().map(|number| number.as_f64() as i64).or_else(|| item.as_str()?.trim().parse().ok())?;
        match code_page_of(number) {
            932 => Some(Han::Japanese),
            936 => Some(Han::Simplified),
            949 | 1361 => Some(Han::Korean),
            950 => Some(Han::Traditional),
            _ => None,
        }
    })
}

/// The one of `found`, unless there are several different ones.
fn only(mut found: impl Iterator<Item = Han>) -> Option<Han> {
    let first = found.next()?;
    found.all(|other| other == first).then_some(first)
}

/// Lets the entry for no language of every script in `GSUB` lead to the forms of `han`. A font without them stays as it is.
pub fn prefer(font: &mut [u8], han: Han) {
    let word = |font: &[u8], at: usize| Some(usize::from(u16::from_be_bytes(*font.get(at..)?.first_chunk()?)));
    let long = |font: &[u8], at: usize| usize::try_from(u32::from_be_bytes(*font.get(at..)?.first_chunk()?)).ok();
    let table = (0..word(font, 4).unwrap_or(0)).map(|nth| 12 + 16 * nth).find(|at| font.get(*at..*at + 4) == Some(b"GSUB"));
    let Some(gsub) = table.and_then(|at| long(font, at + 8)) else { return };
    let Some(scripts) = word(font, gsub.saturating_add(4)).map(|offset| gsub + offset) else { return };
    for nth in 0..word(font, scripts).unwrap_or(0) {
        let Some(script) = word(font, scripts + 2 + 6 * nth + 4).map(|offset| scripts + offset) else { return };
        let mut languages = (0..word(font, script + 2).unwrap_or(0)).map(|nth| script + 4 + 6 * nth);
        let wanted = languages.find(|at| font.get(*at..*at + 4) == Some(han.tag().as_slice())).and_then(|at| font.get(at + 4..at + 6));
        if let Some(wanted) = wanted.map(<[u8]>::to_vec)
            && let Some(none) = font.get_mut(script..script + 2)
        {
            none.copy_from_slice(&wanted);
        }
    }
}
