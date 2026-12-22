//! One isometric mark for the toolbar and native window.
use super::*;

const TOOLBAR_SIZE: f32 = 32.;

pub fn window_icon() -> IconData {
    const SIZE: u32 = 96;
    IconData {
        width: SIZE,
        height: SIZE,
        rgba: brand::cube_rgba(SIZE as usize),
    }
}

pub fn draw_logo(p: &Painter, center: Pos2) {
    let ctx = p.ctx();
    let size = (TOOLBAR_SIZE * ctx.pixels_per_point()).round() as usize;
    let key = Id::unique(("uv3D logo", size));
    let texture = ctx
        .data(|d| d.get_temp::<TextureHandle>(key))
        .unwrap_or_else(|| {
            let image = ColorImage::from_rgba_unmultiplied([size; 2], &brand::cube_rgba(size));
            let texture = ctx.load_texture("uv3D", image, TextureOptions::LINEAR);
            ctx.data_mut(|d| d.insert_temp(key, texture.clone()));
            texture
        });
    p.image(
        texture.id(),
        Rect::from_center_size(center, Vec2::splat(TOOLBAR_SIZE)),
        Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
        Color32::WHITE,
    );
}
