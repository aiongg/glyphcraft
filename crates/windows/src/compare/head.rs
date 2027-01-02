//! The list of the parts at the left and the menus of the fonts at the top.

use egui::{Align, Align2, FontId, Rect, Role, Sense, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use glyphcraft_kit::controls::{icon_button, words_in};
use glyphcraft_kit::menu::{menu_button, menu_check, menu_line, menu_row, menu_words, submenu};
use glyphcraft_kit::{Label, Look, Way, fill, gap, icons, own, size, t, tongue, way};

use super::data::{From, GLYPHS, Made, SECTIONS};
use super::draw::{BLUE, ORANGE};
use super::{Compare, Deed, Side};

/// The height of a row of the list and of the menus of the fonts.
const ROW: f32 = 30.0;
/// What stays free at the sides of the right part, and the height of its head.
pub const SIDE: f32 = 16.0;
const HEAD: f32 = 52.0;
/// The room of the glyph's name before the columns of a family.
pub fn label_width(width: f32) -> f32 {
    (width * 0.13).clamp(72.0, 100.0)
}

pub fn list(ui: &mut Ui, rect: Rect, compare: &Compare, made: Option<&Made>, deeds: &mut Vec<Deed>) {
    let (look, way) = (Look::of(ui), Way::of(rect));
    ui.painter().rect_filled(rect, 0.0, look.band);
    ui.painter().vline(way.x(rect.right() - 0.5), rect.y_range(), look.rule());
    for (at, (name, icon)) in SECTIONS.into_iter().enumerate() {
        let row =
            Rect::from_min_size(rect.min + vec2(gap::s(), 10.0 + at as f32 * size::row(ROW)), vec2(rect.width() - 2.0 * gap::s(), size::row(ROW)));
        let response = ui.interact(row, ui.scope_id().with(("section", at)), Sense::click());
        let on = compare.section == at;
        response.widget_info(|| WidgetInfo::selected(Role::Button, true, on, t(name)));
        if on {
            ui.painter().rect_filled(row, size::RADIUS, look.ink.gamma_multiply(0.12));
        } else if response.hovered() {
            ui.painter().rect_filled(row, size::RADIUS, look.hover);
        }
        if response.has_focus() {
            ring(ui, row);
        }
        let middle = pos2(row.left() + 9.0 + size::ICON / 2.0, row.center().y);
        icons::paint(ui.painter(), way.pos(middle), icon, size::ICON, if on { look.text } else { look.icon });
        let mut room = Rect::from_min_max(pos2(row.left() + 9.0 + size::ICON + 9.0, row.top()), pos2(row.right() - 9.0, row.bottom()));
        if let Some(made) = made {
            let (count, font) = (count(compare, made, at), FontId::proportional(size::SMALL));
            let wide = ui.painter().layout_no_wrap(count.clone(), font.clone(), look.quiet).size().x;
            words_in(ui, way.rect(room), own(count), font, look.quiet, Align2::RIGHT_CENTER);
            room.max.x -= wide + gap::s();
        }
        words_in(ui, way.rect(room), name, FontId::proportional(size::WORDS), look.text, Align2::LEFT_CENTER);
        if response.clicked() {
            deeds.push(Deed::Section(at));
        }
    }
    let foot = Rect::from_min_max(pos2(rect.left(), rect.bottom() - size::control() - 2.0 * gap::s()), rect.max).shrink(gap::s());
    let mut foot = ui.new_child(UiBuilder::new().max_rect(foot).id_salt("foot").layout(way::from_start(Align::Center)));
    if icon_button(&mut foot, "export", "Save Report…", made.is_some()) {
        deeds.push(Deed::Save);
    }
}

fn count(compare: &Compare, made: &Made, section: usize) -> String {
    let count = match section {
        GLYPHS if made.columns.len() > 2 => made.glyphs.iter().filter(|glyph| glyph.missing() || glyph.differs(compare.value)).count(),
        GLYPHS => made.glyphs.iter().filter(|glyph| glyph.listed(compare.on)).count(),
        section => made.rows.get(section).map_or(0, Vec::len),
    };
    format!("{}{}", tongue::with(|tongue| tongue.count(count)), if made.more { "+" } else { "" })
}

/// The ring around what Tab went to.
pub fn ring(ui: &Ui, rect: Rect) {
    ui.painter().rect_stroke(rect, size::RADIUS, egui::Stroke::new(2.0, Look::of(ui).hold), egui::StrokeKind::Inside);
}

/// What a column is called: the file or the family, the version and the master.
pub fn names(compare: &Compare, side: &Side) -> (String, Label<'static>, String) {
    let docs = compare.docs.borrow();
    let files = compare.files.borrow();
    let (font, file) = match &side.from {
        From::Open(id) => {
            let doc = docs.iter().find(|doc| doc.id == *id);
            (doc.map(|doc| &doc.font), doc.and_then(|doc| doc.path.as_ref()?.file_name()))
        }
        From::File(path) => (files.get(path), path.file_name()),
    };
    let Some(font) = font else { return (String::new(), own(""), String::new()) };
    let master = font.masters.iter().find(|master| master.id.as_str() == side.master).map(|master| master.name.to_string());
    let name = file.map_or_else(|| font.family_name.clone(), |file| file.to_string_lossy().into_owned());
    // Beside an open font with changes, its own file has the same name.
    let saved = matches!(&side.from, From::File(path) if docs.iter().any(|doc| doc.changed && doc.path.as_ref() == Some(path)));
    let version = if saved { "Saved File".into() } else { own(format!("{}.{:03}", font.version_major, font.version_minor)) };
    (name, version, master.unwrap_or_default())
}

/// What the arrow and the menu that take from each of two columns say: the font's name, and what else tells it from the
/// other one.
pub fn take_words(compare: &Compare) -> [Label<'static>; 2] {
    let of = |at: usize| compare.sides.get(at).map(|side| (side, names(compare, side)));
    let stem = |name: &str| std::path::Path::new(name).file_stem().map_or_else(|| name.to_owned(), |stem| stem.to_string_lossy().into_owned());
    [0, 1].map(|at| {
        let (Some((side, (name, _, master))), other) = (of(at), of(1 - at)) else { return own("") };
        let name = stem(&name);
        match other {
            Some((_, (other, ..))) if stem(&other) == name => match side.from {
                From::File(_) => "Take from Saved File".into(),
                From::Open(_) => fill!("Take from {name}", name = format!("{name} {master}")),
            },
            _ => fill!("Take from {name}", name),
        }
    })
}

/// The open fonts and the files with their masters, and Choose File. `now` is the column the menu is of.
fn fonts_menu(ui: &mut Ui, compare: &Compare, now: Option<&Side>, column: Option<usize>, deeds: &mut Vec<Deed>) {
    let docs = compare.docs.borrow();
    let files = compare.files.borrow();
    let mut all: Vec<(From, String, Vec<(String, String)>)> = Vec::new();
    let masters = |font: &glyphcraft_kit::engine::model::Font| {
        font.masters.iter().map(|master| (master.id.to_string(), master.name.to_string())).collect::<Vec<_>>()
    };
    for doc in docs.iter() {
        let version = format!("{}.{:03}", doc.font.version_major, doc.font.version_minor);
        all.push((From::Open(doc.id), format!("{} {version}", doc.title), masters(&doc.font)));
    }
    let mut paths: Vec<_> = files.iter().collect();
    paths.sort_by(|a, b| a.0.cmp(b.0));
    for (path, font) in paths {
        let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        all.push((From::File(path.clone()), name, masters(font)));
    }
    let mut put = None;
    for (from, name, masters) in &all {
        let here = now.filter(|side| side.from == *from).map(|side| side.master.as_str());
        match masters.as_slice() {
            [(id, _)] => {
                if menu_check(ui, own(name), Some(here.is_some())) {
                    put = Some(Side { from: from.clone(), master: id.clone() });
                }
            }
            masters => submenu(ui, own(name), |ui| {
                for (id, master) in masters {
                    if menu_check(ui, own(master), Some(here == Some(id.as_str()))) {
                        put = Some(Side { from: from.clone(), master: id.clone() });
                    }
                }
            }),
        }
    }
    menu_line(ui);
    if menu_row(ui, "Choose File…", true) {
        deeds.push(Deed::Choose(column));
    }
    if let Some(side) = put {
        deeds.push(column.map_or_else(|| Deed::Add(side.clone()), |at| Deed::Put(at, side.clone())));
    }
}

/// The menu of one column in `rect`, where that stands on the screen. With two fonts it has the dot of its color.
fn font_field(ui: &mut Ui, rect: Rect, compare: &Compare, at: usize, dot: Option<egui::Color32>, deeds: &mut Vec<Deed>) {
    let Some(side) = compare.sides.get(at) else { return };
    let (name, version, master) = names(compare, side);
    let detail = format!("{version} · {master}");
    let mut inner = ui.new_child(UiBuilder::new().max_rect(rect).id_salt(("font", at)).layout(way::from_start(Align::Center)));
    menu_words(&mut inner, own(format!("{name}  {detail}")), "", rect.width(), |ui| fonts_menu(ui, compare, Some(side), Some(at), deeds));
    let (look, way) = (Look::of(ui), Way::of(rect));
    let mut left = rect.left() + gap::s();
    if let Some(dot) = dot {
        ui.painter().circle_filled(way.pos(pos2(left + 4.0, rect.center().y)), 4.5, dot);
        left += 9.0 + gap::s();
    }
    let room = Rect::from_min_max(pos2(left, rect.top()), pos2(rect.right() - 24.0, rect.bottom()));
    let font = FontId::proportional(size::WORDS);
    // A column of a family is told by its file and master.
    let mut name = match dot {
        Some(_) => name,
        None => format!("{name} {master}"),
    };
    let mut wide = ui.painter().layout_no_wrap(name.clone(), font.clone(), look.text).size().x;
    // Where a column of a family is too narrow for both, the master tells the masters of one font apart, the file
    // different fonts.
    let one = compare.sides.iter().all(|other| other.from == side.from);
    if dot.is_none() && wide > room.width() && !one {
        name = names(compare, side).0;
    }
    if dot.is_none() && wide > room.width() && one && !master.is_empty() {
        name = master;
        wide = ui.painter().layout_no_wrap(name.clone(), font.clone(), look.text).size().x;
    }
    words_in(ui, way.rect(room), own(name), font, look.text, Align2::LEFT_CENTER);
    if dot.is_some() && wide + gap::s() < room.width() {
        let after = room.with_min_x(room.left() + wide + gap::s());
        words_in(ui, way.rect(after), own(detail), FontId::proportional(size::SMALL), look.quiet, Align2::LEFT_CENTER);
    }
}

/// The menus at the top of the right part; gives where it ends.
pub fn fonts(ui: &mut Ui, main: Rect, compare: &Compare, deeds: &mut Vec<Deed>) -> f32 {
    let way = Way::of(main);
    let row = Rect::from_min_size(main.min + vec2(SIDE, gap::m()), vec2((main.width() - 2.0 * SIDE).max(0.0), size::row(ROW)));
    let button = |x: f32| Rect::from_center_size(pos2(x, row.center().y), vec2(size::control(), size::control()));
    let child = |ui: &mut Ui, rect: Rect, salt: &str| ui.new_child(UiBuilder::new().max_rect(way.rect(rect)).id_salt(salt));
    if compare.sides.len() <= 2 {
        let plus = button(row.right() - size::control() / 2.0);
        let room = plus.left() - gap::s() - row.left();
        let swap_room = size::control() + 2.0 * gap::s();
        let wide = ((room - swap_room) / 2.0).max(0.0);
        let first = Rect::from_min_size(row.min, vec2(wide, size::row(ROW)));
        let second = Rect::from_min_size(pos2(first.right() + swap_room, row.top()), vec2(wide, size::row(ROW)));
        font_field(ui, way.rect(first), compare, 0, Some(BLUE), deeds);
        if compare.sides.len() == 2 {
            font_field(ui, way.rect(second), compare, 1, Some(ORANGE), deeds);
        } else {
            let mut empty = child(ui, second, "empty");
            menu_words(&mut empty, "Choose File…", "Choose File…", wide, |ui| fonts_menu(ui, compare, None, None, deeds));
        }
        let mut swap = child(ui, button(first.right() + swap_room / 2.0), "swap");
        if icon_button(&mut swap, "swap", "Swap Sides", compare.sides.len() == 2) {
            deeds.push(Deed::Swap);
        }
        let mut add = child(ui, plus, "add");
        menu_button(&mut add, "plus", "Add Font", true, |ui| fonts_menu(ui, compare, None, None, deeds));
    } else {
        let label = label_width(main.width() - 2.0 * SIDE);
        let mut add = child(ui, button(row.left() + label / 2.0), "add");
        menu_button(&mut add, "plus", "Add Font", compare.sides.len() < super::MOST_COLUMNS, |ui| fonts_menu(ui, compare, None, None, deeds));
        let wide = (row.width() - label).max(0.0) / compare.sides.len().max(1) as f32;
        for at in 0..compare.sides.len() {
            let field = Rect::from_min_size(pos2(row.left() + label + at as f32 * wide, row.top()), vec2((wide - gap::s()).max(0.0), size::row(ROW)));
            font_field(ui, way.rect(field), compare, at, None, deeds);
            if ui.rect_contains_pointer(way.rect(field)) {
                let place = way.rect(Rect::from_min_size(pos2(field.right() - 48.0, field.top() + 3.0), vec2(size::control(), size::control())));
                ui.painter().rect_filled(place, size::RADIUS, Look::of(ui).paper);
                let mut remove = ui.new_child(UiBuilder::new().max_rect(place).id_salt(("remove", at)));
                if icon_button(&mut remove, "minus", "Remove Column", true) {
                    deeds.push(Deed::Remove(at));
                }
            }
        }
    }
    main.top() + size::row(HEAD)
}
