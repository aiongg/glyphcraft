//! The document area's tab strip: one entry per Edit View tab (`shell::tabs`), after Font View.

use craft::ui::contract::{PlainData, Tracked};

use super::ProjectCx;

/// Most glyphs a tab title shows; more end in the strip's "more" mark.
pub const TITLE_GLYPHS: usize = 4;

/// One Edit View tab as the strip shows it.
#[derive(PlainData, Clone, Debug, Default, PartialEq)]
pub struct TabEntry {
    pub id: u64,
    /// The first [`TITLE_GLYPHS`] glyphs the tab shows, as text; empty when it shows none.
    pub title: String,
    /// The tab shows more glyphs than `title`.
    pub more: bool,
}

#[derive(PlainData, Clone, Debug, Default, PartialEq)]
pub struct TabsModel {
    pub tabs: Vec<TabEntry>,
    /// The showing tab's id; `None` while Font View shows.
    pub active: Option<u64>,
}

pub fn project(model: &mut Tracked<TabsModel>, cx: &mut ProjectCx<'_>) {
    let font = cx.session.font().ok();
    let view = cx.view;
    let tabs = view
        .tabs()
        .tabs()
        .iter()
        .map(|tab| {
            let glyphs = crate::shell::tabs::tab_glyphs(font, tab);
            let first = glyphs.iter().take(TITLE_GLYPHS).map(String::as_str);
            let title = font.map(|font| glyphcraft_engine::text_session::text_of(font, first)).unwrap_or_default();
            TabEntry { id: tab.id(), title, more: glyphs.len() > TITLE_GLYPHS }
        })
        .collect();
    super::set(model, TabsModel { tabs, active: view.tabs().active() });
}
