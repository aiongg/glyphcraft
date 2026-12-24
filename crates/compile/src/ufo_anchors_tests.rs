#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_components::propagate::PROPAGATE_ANCHORS_PARAM;
use glyphcraft_model::SourceFormat;
use glyphcraft_model::plist::openstep::parse_value;

use super::*;

fn list(text: &str) -> Value {
    parse_value(text).unwrap()
}

fn font(own: Option<&str>, fonts: Option<&str>) -> Font {
    let mut f = Font::new("Lists");
    if let Some(text) = own {
        Arc::make_mut(&mut f.masters)[0].user_data.0.insert(FILTERS_KEY, list(text));
    }
    if let Some(text) = fonts {
        Arc::make_mut(&mut f.info).user_data.0.insert(FILTERS_KEY, list(text));
    }
    f
}

/// The names in the first master's filter list; `None` without a list.
fn names(f: &Font) -> Option<Vec<String>> {
    let items = &f.masters[0].user_data.get(FILTERS_KEY)?.as_array()?.items;
    Some(items.iter().map(|e| e.as_dict().unwrap().get("name").unwrap().as_str().unwrap().to_string()).collect())
}

/// Whatever filter list a source has, its UFO passes the same anchors on, and the source that is made of the UFO again
/// has the list it had.
#[test]
fn the_filter_list_gets_the_entry_and_loses_it_again() {
    for (own, fonts, want) in [
        (None, None, vec!["propagateAnchors"]),
        (Some("({name = flattenComponents;})"), None, vec!["flattenComponents", "propagateAnchors"]),
        (None, Some("({name = flattenComponents;})"), vec!["flattenComponents", "propagateAnchors"]),
        (Some("({name = propagateAnchors; exclude = (A);})"), None, vec!["propagateAnchors", "propagateAnchors"]),
    ] {
        let before = font(own, fonts);
        let mut f = before.clone();
        assert!(keep_passed_anchors(&mut f, true), "{own:?} {fonts:?}");
        assert_eq!(names(&f).unwrap(), want);
        f.source.format = SourceFormat::Ufo;
        let id = f.masters[0].id.clone();
        assert!(crate::PassedAnchors::of(&f, &id).reach("A"), "{own:?} {fonts:?}");
        assert!(!keep_passed_anchors(&mut f, true), "a UFO saved again");
        assert!(keep_passed_anchors(&mut f, false));
        let kept = own.or(fonts).map(list);
        assert_eq!(f.masters[0].user_data.get(FILTERS_KEY), kept.as_ref(), "{own:?} {fonts:?}");
    }
}

/// Nothing is written where nothing is passed on, where the list says it already, or where it is no list.
#[test]
fn a_filter_list_that_needs_nothing_is_left_alone() {
    for own in ["({name = propagateAnchors;})", "({name = \"Propagate Anchors\"; pre = 1;}, {name = flattenComponents;})", "broken"] {
        let mut f = font(Some(own), None);
        assert!(!keep_passed_anchors(&mut f, true), "{own}");
        assert_eq!(f.masters[0].user_data.get(FILTERS_KEY), Some(&list(own)));
    }
    let mut off = font(None, None);
    Arc::make_mut(&mut off.info).params.set(PROPAGATE_ANCHORS_PARAM, Value::Bool(false));
    assert!(!keep_passed_anchors(&mut off, true) && names(&off).is_none());
    // A UFO that passes nothing on stays so in whatever it becomes.
    let mut ufo = font(None, None);
    ufo.source.format = SourceFormat::Ufo;
    assert!(!keep_passed_anchors(&mut ufo, true) && !keep_passed_anchors(&mut ufo, false) && names(&ufo).is_none());
}
