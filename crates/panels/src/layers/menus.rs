//! The menus of a right click on the rows of Layers (21.2.16): what concerns the row as a whole, and only what can work.
//! A command changes the row that was clicked, or all that is selected when that row is one of them.

use egui::Response;
use glyphcraft_kit::controls::fresh;
use glyphcraft_kit::engine::model::{Layer, Shape};
use glyphcraft_kit::menu::{context_menu, menu_check, menu_line, menu_row, submenu};
use glyphcraft_kit::{Cx, Front, Label, Ui, Value, json, own};
use glyphcraft_widgets::acting::{any, chosen};
use glyphcraft_widgets::adjustments;
use glyphcraft_widgets::code_place::show_master;
use glyphcraft_widgets::files_in;
use glyphcraft_widgets::links;
use glyphcraft_widgets::shape_menu;

use super::editor::Editor;
use super::tree::{Key, Line, Place, Sort, What};
use super::{Here, Layers, act};

pub(super) const MENU: &str = "Row in Layers";

/// The menu of a master, which is about the selected glyphs when there are several. Where the glyph has no drawing in it yet,
/// only what gives it one.
pub(super) fn master(ui: &mut Ui, cx: &Cx<'_>, here: Option<&Here<'_>>, on: &Response, master: &str) {
    let Some(font) = cx.font() else { return };
    let many = here.map_or_else(|| any(cx), |_| chosen(cx).len() > 1);
    let missing = !many && here.is_none_or(|here| here.layer(master).is_none());
    if missing && (here.is_none() || font.masters.len() < 2) {
        return;
    }
    context_menu(ui, on, MENU, |ui| {
        let glyphs: Vec<String> = if many { chosen(cx).to_vec() } else { here.map(|here| here.glyph.name.clone()).into_iter().collect() };
        let backup = || ("layers.addBackupLayer", json!({"glyphs": glyphs, "master": master}));
        if !missing && menu_row(ui, "Keep Version", true) {
            let (command, params) = backup();
            cx.run(command, params);
        }
        if font.masters.len() > 1 {
            if !missing && menu_row(ui, "Copy to All Masters", true) {
                cx.run("edit.copyToAllMasters", json!({"glyphs": glyphs, "from": master}));
            }
            // What was there stays as a version: one step with what replaces it.
            submenu(ui, "Replace Drawing With", |ui| {
                let drawn = |other: &str| !missing || here.and_then(|here| here.layer(other)).is_some_and(|layer| !layer.shapes.is_empty());
                for other in font.masters.iter().filter(|other| other.id != master && drawn(&other.id)) {
                    if menu_row(ui, own(&other.name), true) {
                        let copy = json!({"glyphs": glyphs, "from": other.id, "to": master, "whole": true});
                        let copy = ("edit.copyLayerToLayer", copy);
                        act::as_one(cx, "Replace Drawing", if missing { vec![copy] } else { vec![backup(), copy] });
                    }
                }
                if missing {
                    return;
                }
                menu_line(ui);
                for (label, width) in [("Calculated from the Other Masters", false), ("Only the Calculated Width", true)] {
                    if menu_row(ui, label, true) {
                        let params = json!({"glyphs": glyphs, "layer": master, "metricsOnly": width});
                        act::as_one(cx, "Replace Drawing", vec![backup(), ("layers.reInterpolate", params)]);
                    }
                }
            });
        }
        if menu_row(ui, "Show in Font Info", true) {
            show_master(ui, cx, master);
        }
    });
}

/// The menu of a row of the open letter.
pub(super) fn row(panel: &mut Layers, ui: &mut Ui, cx: &Cx<'_>, here: &Here<'_>, line: &Line<'_>, on: &Response) {
    match (&line.key, &line.what) {
        (Key::Layer(id), What::Master(..)) => master(ui, cx, Some(here), on, id),
        (Key::Background(_), What::Background(layer)) => background(panel, ui, cx, here, line, layer, on),
        (_, What::Drawing(layer, Sort::Background)) => background(panel, ui, cx, here, line, layer, on),
        (Key::Layer(_), What::Drawing(layer, sort)) => drawing(panel, ui, cx, here, line, (layer, *sort), on),
        (Key::Shape(place, index), What::Shape(shape)) => self::shape(panel, ui, cx, here, line, (place, *index, shape), on),
        (Key::Attached(place, index), _) => attached(panel, ui, cx, here, line, (place, *index), on),
        (Key::Anchors(place), _) => anchors(ui, cx, here, place, on),
        (Key::Anchor(place, name), _) => context_menu(ui, on, MENU, |ui| {
            if menu_row(ui, "Rename", true) {
                panel.editor = Some(Editor::Name { key: line.key.clone(), name: name.clone() });
            }
            if menu_row(ui, "Delete", true) {
                cx.run("anchor.remove", act::at(here, place, json!({"anchors": [name]})));
            }
        }),
        (Key::Picture(place), What::Picture(image)) => context_menu(ui, on, MENU, |ui| {
            // *Trace Image* finds a picture by its layer alone, which doesn't name one on the background side of a drawing.
            if !place.background && menu_row(ui, "Trace\u{2026}", true) {
                // Its layer tells which picture is meant. The outline of one in a background goes into the drawing in front.
                act::click(panel, cx, here, line, egui::Modifiers::NONE);
                cx.desk(|_, stand| stand.filter = Some("filter.trace"));
                cx.open("23.1.1");
            }
            let of = || act::picture_at(here, place);
            trace_pages(ui, cx, here, place);
            let (adjusts, masks) = adjustments::takes(cx, &of());
            if adjusts {
                submenu(ui, "Add Adjustment", |ui| {
                    for (kind, label, _) in adjustments::KINDS {
                        if menu_row(ui, label, true) {
                            adjustments::add(cx, of(), kind);
                        }
                    }
                });
                if menu_row(ui, "Add Mask", masks) {
                    adjustments::add_mask(cx, of());
                }
            }
            if menu_row(ui, "Show in Links", true) {
                links::show(cx, of());
            }
            if menu_row(ui, "Relink\u{2026}", true) {
                links::relink_picture(cx, of());
            }
            if !image.locked && menu_row(ui, "Delete", true) {
                cx.run("edit.delete", act::at(here, place, json!({"image": true})));
            }
        }),
        (Key::Adjustment(..), _) => context_menu(ui, on, MENU, |ui| {
            if menu_row(ui, "Delete", true) {
                act::delete_row(panel, cx, here, line);
            }
        }),
        (Key::Versions(master), _) => context_menu(ui, on, MENU, |ui| {
            if menu_row(ui, "Keep Version", true) {
                cx.run("layers.addBackupLayer", json!({"glyphs": [here.glyph.name], "master": master}));
            }
            if menu_row(ui, "Delete All Versions", true) {
                let ids: Vec<&str> = here.drawings(Sort::Version).filter(|layer| layer.master == *master).map(|layer| layer.id.as_str()).collect();
                cx.run("layers.delete", json!({"glyphs": [here.glyph.name], "layers": ids}));
            }
        }),
        (Key::Set(range), What::Set(layers)) => context_menu(ui, on, MENU, |ui| {
            if menu_row(ui, "Rename", true) {
                panel.editor = Editor::of(here, line);
            }
            if range.is_empty() {
                return;
            }
            if menu_row(ui, "Change Range\u{2026}", true) {
                panel.editor = Editor::range_of(here, line);
            }
            if menu_row(ui, "Duplicate", true) {
                panel.editor = Some(Editor::copy_of(here, layers));
            }
            if menu_row(ui, "Delete", true) {
                act::delete_row(panel, cx, here, line);
            }
        }),
        (Key::Axis(_), _) => context_menu(ui, on, MENU, |ui| {
            if menu_row(ui, "Change Value\u{2026}", true) {
                panel.editor = Editor::of(here, line);
            }
            if menu_row(ui, "Delete", true) {
                act::delete_row(panel, cx, here, line);
            }
        }),
        _ => {}
    }
}

fn drawing(panel: &mut Layers, ui: &mut Ui, cx: &Cx<'_>, here: &Here<'_>, line: &Line<'_>, (layer, sort): (&Layer, Sort), on: &Response) {
    let glyph = &here.glyph.name;
    let own = || json!({"glyph": glyph, "layer": layer.id});
    let several = here.font.masters.len() > 1;
    context_menu(ui, on, MENU, |ui| {
        let calculate = |ui: &mut Ui| {
            for (label, width) in [("Calculate Again", false), ("Calculate Only the Width Again", true)] {
                if several && menu_row(ui, label, true) {
                    act::calculate(cx, own(), width, false);
                }
            }
        };
        match sort {
            Sort::Version => {
                if menu_row(ui, "Use as Master", true) {
                    act::use_as_master(cx, here, &layer.id);
                }
                submenu(ui, "Use As", |ui| {
                    let axes = !here.font.axes.is_empty();
                    if axes && menu_row(ui, "Intermediate Layer\u{2026}", true) {
                        panel.editor = Some(Editor::between(here, Some(&layer.id)));
                    }
                    if axes && menu_row(ui, "Alternate Shape\u{2026}", true) {
                        panel.editor = Some(Editor::alternate(here, vec![layer.id.clone()]));
                    }
                    // A master has one color drawing.
                    let taken = here.drawings(Sort::Color).any(|other| other.master == layer.master && other.info.attrs.full_color);
                    if !taken && menu_row(ui, "Color", true) {
                        cx.run("layer.convertToColor", own());
                    }
                });
                if menu_row(ui, "Rename", true) {
                    panel.editor = Editor::of(here, line);
                }
            }
            Sort::Between => {
                if menu_row(ui, "Change Place\u{2026}", true) {
                    panel.editor = Editor::of(here, line);
                }
                calculate(ui);
                if menu_row(ui, "Turn into Version", true) {
                    cx.run("layers.clearIntermediate", own());
                }
            }
            Sort::Alternate => {
                if menu_row(ui, "Keep Version", true) {
                    cx.run("layers.addBackupLayer", json!({"glyphs": [glyph], "master": layer.master, "from": layer.id}));
                }
                calculate(ui);
                // The row stands for the master in that shape.
                if menu_row(ui, "Show in Font Info", true) {
                    show_master(ui, cx, &layer.master);
                }
            }
            Sort::Axis => {
                let part = layer.info.attrs.smart_poles.iter().find_map(|pole| here.glyph.info.parts.iter().find(|p| p.name == pole.property));
                if let Some(part) = part
                    && menu_row(ui, "Change Value\u{2026}", true)
                {
                    panel.editor = Some(Editor::axis(part));
                }
            }
            Sort::Color | Sort::Background => {}
        }
        if sort != Sort::Alternate && menu_row(ui, "Delete", true) {
            act::delete_row(panel, cx, here, line);
        }
    });
}

/// Goes back to the page the picture of `place` was traced from, where the font keeps the work on it.
fn trace_pages(ui: &mut Ui, cx: &Cx<'_>, here: &Here<'_>, place: &Place) {
    let at = act::picture_at(here, place);
    if files_in::traced_image(here.font, &at).is_some() && menu_row(ui, "Open in Trace Pages", true) {
        files_in::trace_again(cx, at);
    }
}

fn background(panel: &mut Layers, ui: &mut Ui, cx: &Cx<'_>, here: &Here<'_>, line: &Line<'_>, layer: &Layer, on: &Response) {
    let Some(place) = line.place() else { return };
    context_menu(ui, on, MENU, |ui| {
        let glyph = &here.glyph.name;
        let params = |mut params: Value| {
            if let Some(map) = params.as_object_mut() {
                map.insert("glyph".to_owned(), json!(glyph));
                map.insert("layer".to_owned(), json!(layer.id));
                if place.background {
                    map.insert("side".to_owned(), json!("background"));
                }
            }
            params
        };
        let everywhere = !place.background && layer.is_for_all_masters();
        let master = if everywhere { here.master } else { layer.master.as_str() };
        trace_pages(ui, cx, here, &place);
        if menu_row(ui, "Rename", true) {
            panel.editor = Editor::of(here, line);
        }
        if menu_row(ui, "Duplicate", true) {
            let to = if everywhere { json!({"copy": true, "allMasters": true}) } else { json!({"copy": true, "master": master}) };
            cx.run("layers.moveBackground", params(to));
        }
        submenu(ui, "Show Behind", |ui| {
            let name = here.font.masters.iter().find(|one| one.id == master).map_or_else(|| Label::from("This Master"), |one| own(&one.name));
            if menu_check(ui, name, Some(!everywhere)) && everywhere {
                cx.run("layers.moveBackground", params(json!({"master": master})));
            }
            if here.font.masters.len() > 1 && menu_check(ui, "All Masters", Some(everywhere)) && !everywhere {
                cx.run("layers.moveBackground", params(json!({"allMasters": true})));
            }
        });
        // Only the one a drawing holds itself can change places with it.
        if place.background && menu_row(ui, "Swap with the Letter", true) {
            cx.run("path.swapWithBackground", json!({"glyph": glyph, "layer": layer.id}));
            cx.change_tab(|tab| tab.selection.clear());
        }
        if menu_row(ui, "Delete", true) {
            act::delete_row(panel, cx, here, line);
        }
    });
}

/// What the menu of a shape row is about: the clicked one, or all that are selected when it is one of them.
fn about(cx: &Cx<'_>, here: &Here<'_>, place: &Place, index: usize) -> Vec<usize> {
    let selected = if *place == here.place() { act::selected_shapes(cx, here) } else { Vec::new() };
    if selected.contains(&index) { selected } else { vec![index] }
}

fn shape(
    panel: &mut Layers,
    ui: &mut Ui,
    cx: &Cx<'_>,
    here: &Here<'_>,
    line: &Line<'_>,
    (place, index, shape): (&Place, usize, &Shape),
    on: &Response,
) {
    // The right click opens the drawing and selects what it is on.
    if on.secondary_clicked() && fresh(ui) && !about(cx, here, place, index).iter().any(|_| act::selected_shapes(cx, here).contains(&index)) {
        panel.own = true;
        act::click(panel, cx, here, line, egui::Modifiers::NONE);
    }
    let shapes = about(cx, here, place, index);
    let one = shapes.len() == 1;
    let locked = match shape {
        Shape::Path(path) => path.info.locked,
        Shape::Component(part) => part.info.locked,
        Shape::Image(_) | Shape::Raw(_) => false,
    };
    let remove = || ("edit.delete", act::at(here, place, json!({"shapes": shapes})));
    context_menu(ui, on, MENU, |ui| {
        match shape {
            Shape::Path(path) => {
                if one && !locked && menu_row(ui, "Isolate", true) {
                    act::isolate(cx, here, line);
                }
                if one && menu_row(ui, "Rename", true) {
                    panel.editor = Editor::of(here, line);
                }
                if menu_row(ui, "Duplicate", true) {
                    let by = (f64::from(here.font.units_per_em) / 50.0).round().max(1.0);
                    cx.run("selection.move", act::at(here, place, json!({"shapes": shapes, "dx": by, "dy": -by, "duplicate": true})));
                }
                let mask = path.info.attrs.mask;
                submenu(ui, "Mask", |ui| {
                    let paths = |extra: Value| {
                        let mut params = json!({"shapes": shapes});
                        if let (Some(params), Value::Object(extra)) = (params.as_object_mut(), extra) {
                            params.extend(extra);
                        }
                        act::at(here, place, params)
                    };
                    if menu_check(ui, "Not a Mask", Some(mask.is_none())) {
                        cx.run("path.setMask", paths(json!({"mask": false})));
                    }
                    // A drawing holds 1 for a mask that subtracts and 2 for one that intersects.
                    for (label, mode, own) in [("Subtract", "subtract", 1), ("Intersect", "intersect", 2)] {
                        if menu_check(ui, label, Some(mask == Some(own))) {
                            cx.run("path.setMask", paths(json!({"mode": mode})));
                        }
                    }
                });
                if !place.background && menu_row(ui, "Create Component\u{2026}", true) {
                    cx.open("23.2.8");
                }
            }
            Shape::Component(part) => {
                let base = part.glyph.to_string();
                let there = cx.font().is_some_and(|font| font.glyph(&base).is_some());
                if one && there && menu_row(ui, "Edit Component", true) {
                    act::isolate(cx, here, line);
                }
                if one && there && menu_row(ui, "Open in New Tab", true) {
                    shape_menu::open(cx, vec![base.clone()], here.master.to_owned());
                }
                if menu_row(ui, "Replace\u{2026}", true) {
                    panel.editor = Some(Editor::Replace { place: place.clone(), shapes: shapes.clone(), name: base.clone() });
                }
                if !locked && menu_row(ui, "Decompose", true) {
                    cx.run("component.decompose", act::at(here, place, json!({"components": shapes})));
                    cx.change_tab(|tab| tab.selection.clear());
                }
                if one && menu_row(ui, "Show All Glyphs That Use This", true) {
                    show_users(cx, base);
                }
            }
            Shape::Image(_) | Shape::Raw(_) => {}
        }
        if !locked && menu_row(ui, "Delete", true) {
            let (command, params) = remove();
            cx.run(command, params);
            cx.change_tab(|tab| tab.selection.clear());
        }
    });
}

/// The glyphs that use `name`, in the window of all glyphs.
fn show_users(cx: &Cx<'_>, name: String) {
    cx.desk(move |_, stand| {
        stand.overview.show_all();
        stand.overview.search.clear();
        stand.overview.uses = Some(name);
        stand.front = Front::Glyphs;
    });
}

/// A corner component, cap component, segment component or brush.
fn attached(panel: &mut Layers, ui: &mut Ui, cx: &Cx<'_>, here: &Here<'_>, line: &Line<'_>, (place, index): (&Place, usize), on: &Response) {
    let name = cx.font().and_then(|font| font.glyph(line.text.english())).map(|glyph| glyph.name.to_string());
    if on.secondary_clicked() && fresh(ui) {
        panel.own = true;
        act::click(panel, cx, here, line, egui::Modifiers::NONE);
    }
    context_menu(ui, on, MENU, |ui| {
        if let Some(name) = &name {
            if menu_row(ui, "Open in New Tab", true) {
                shape_menu::open(cx, vec![name.clone()], here.master.to_owned());
            }
            if menu_row(ui, "Show All Glyphs That Use This", true) {
                show_users(cx, name.clone());
            }
        }
        if menu_row(ui, "Delete", true) {
            cx.run("edit.delete", act::at(here, place, json!({"hints": [index]})));
            cx.change_tab(|tab| tab.selection.clear());
        }
    });
}

fn anchors(ui: &mut Ui, cx: &Cx<'_>, here: &Here<'_>, place: &Place, on: &Response) {
    let Some(layer) = here.layer(&place.layer) else { return };
    context_menu(ui, on, MENU, |ui| {
        if menu_row(ui, "Select All", true) {
            let names: Vec<String> = layer.parts(place.side()).anchors.iter().map(|anchor| anchor.name.to_string()).collect();
            act::select_in(cx, here, place, move |selection| {
                selection.clear();
                selection.anchors.extend(names);
            });
        }
        if !place.background && menu_row(ui, "Set Anchors", true) {
            // All masters; with Option, or on a layer that is no master, this one.
            if ui.input(|input| input.modifiers.alt) || !layer.is_master_layer() {
                cx.run("glyph.setAnchors", json!({"glyphs": [here.glyph.name], "layer": place.layer}));
            } else {
                cx.run("glyph.setAnchorsForAllMasters", json!({"glyphs": [here.glyph.name]}));
            }
        }
    });
}
