//! What an export style takes along when it or a master moves on the axes.

use glyphcraft_fontinfo::editor;
use glyphcraft_model::{Axes, Font, Instance, PerAxis, StyleClass};

use super::instance_masters::classes_at;

fn place(location: &PerAxis<f64>, axes: &Axes) -> Vec<f64> {
    (0..axes.len()).map(|i| location.design(axes, i)).collect()
}

fn same(a: &[f64], b: &[f64]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() <= 1e-9 * (1.0 + a.abs().max(b.abs())))
}

/// The weight class a style gets on its own at `location`, if the font has a weight axis. `None` inside stands for the normal
/// weight, which is not written down.
pub(super) fn weight_at(font: &Font, location: &[f64]) -> Option<Option<StyleClass>> {
    let class = classes_at(font, location).0?;
    Some((editor::weight_class(Some(&class)) != editor::weight_class(None)).then_some(class))
}

/// `font` without the styles at `which`. Where the font has no map of its axes, styles state it through their classes, so
/// one that moves must not speak for its own place.
fn without(font: &Font, which: &[usize]) -> Font {
    let mut rest = font.clone();
    let mut at = 0_usize;
    std::sync::Arc::make_mut(&mut rest.instances).retain(|_| {
        let stays = !which.contains(&at);
        at = at.saturating_add(1);
        stays
    });
    rest
}

/// Gives the styles at `which`, which have moved since `before`, the weight class of their new places where they had that of
/// their old ones. A class that says something else was chosen by a person and stays.
pub(super) fn weight_classes_follow(before: &Font, font: &mut Font, which: &[usize]) {
    let (was, is) = (without(before, which), without(font, which));
    let mut changes = Vec::new();
    for &i in which {
        let Some(old) = before.instances.get(i).filter(|old| old.kind.is_none() && old.params.get("weightClass").is_none()) else {
            continue;
        };
        let Some(derived) = weight_at(&was, &place(&old.location, &before.axes)) else { continue };
        let held = editor::weight_class(old.weight_class.as_ref());
        if held.is_none() || held != editor::weight_class(derived.as_ref()) {
            continue;
        }
        let Some(now) = font.instances.get(i).map(|now| place(&now.location, &font.axes)) else { continue };
        let Some(next) = weight_at(&is, &now) else { continue };
        if editor::weight_class(next.as_ref()) != held {
            changes.push((i, next));
        }
    }
    for (i, class) in changes {
        if let Some(now) = std::sync::Arc::make_mut(&mut font.instances).get_mut(i) {
            now.weight_class = class;
        }
    }
}

/// Moves the styles that stand exactly on a master that has moved since `before`. A style stays where another master still
/// stands at its place, and where it stands on none.
pub(super) fn styles_follow_masters(before: &Font, font: &mut Font) {
    let mut moved: Vec<(Vec<f64>, Vec<f64>)> = Vec::new();
    let mut stayed: Vec<Vec<f64>> = Vec::new();
    for old in before.masters.iter() {
        let Some(new) = font.masters.iter().find(|m| m.id == old.id) else { continue };
        let (from, to) = (place(&old.location, &before.axes), place(&new.location, &font.axes));
        if same(&from, &to) { stayed.push(from) } else { moved.push((from, to)) }
    }
    if moved.is_empty() {
        return;
    }
    let follows = |style: &Instance| {
        if style.kind.is_some() {
            return None;
        }
        let at = place(&style.location, &before.axes);
        if stayed.iter().any(|one| same(one, &at)) {
            return None;
        }
        moved.iter().find(|(from, _)| same(from, &at)).map(|(_, to)| to.clone())
    };
    let going: Vec<(usize, Vec<f64>)> = font.instances.iter().enumerate().filter_map(|(i, style)| Some((i, follows(style)?))).collect();
    let which: Vec<usize> = going.iter().map(|(i, _)| *i).collect();
    for (i, to) in going {
        let location = font.axes.at(to);
        if let Some(style) = std::sync::Arc::make_mut(&mut font.instances).get_mut(i) {
            style.location = location;
        }
    }
    weight_classes_follow(before, font, &which);
}
