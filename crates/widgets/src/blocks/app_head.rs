//! The head of what is about the app: its icon, a large name and a quiet line under it.

use egui::{Align, ColorImage, Id, Layout, RichText, TextureHandle, TextureOptions, Ui, vec2};
use glyphcraft_kit::{Label, Look, gap, size, way};

const ICON: &[u8] = include_bytes!("../../../../assets/app-icon/hicolor/256x256/apps/ai.storyteller.glyphcraft.png");

/// The app's icon; `None` when it can't be read.
fn icon(ui: &Ui) -> Option<TextureHandle> {
    let id = Id::unique("app icon");
    if let Some(kept) = ui.data(|data| data.get_temp::<TextureHandle>(id)) {
        return Some(kept);
    }
    let image = image::load_from_memory_with_format(ICON, image::ImageFormat::Png).ok()?.into_rgba8();
    let side = [usize::try_from(image.width()).ok()?, usize::try_from(image.height()).ok()?];
    let image = ColorImage::from_rgba_unmultiplied(side, image.as_raw());
    let texture = ui.ctx().load_texture("app icon", image, TextureOptions::LINEAR);
    ui.data_mut(|data| data.insert_temp(id, texture.clone()));
    Some(texture)
}

/// `side` is how large the icon is.
pub fn app_head<'l>(ui: &mut Ui, name: impl Into<Label<'l>>, under: impl Into<Label<'l>>, side: f32) {
    let (name, under) = (name.into(), under.into());
    let look = Look::of(ui);
    ui.horizontal(|ui| {
        if let Some(icon) = icon(ui) {
            ui.add(egui::Image::new((icon.id(), vec2(side, side))));
            ui.add_space(gap::m());
        }
        ui.with_layout(way::layout(Layout::top_down(Align::Min)), |ui| {
            ui.spacing_mut().item_spacing.y = gap::xs();
            ui.add_space((side / 2.0 - size::LETTER_LARGE).max(0.0));
            ui.label(RichText::new(name.shown()).size(size::LETTER_LARGE * 0.75).strong().color(look.text));
            ui.label(RichText::new(under.shown()).size(size::WORDS).color(look.quiet));
        });
    });
}
