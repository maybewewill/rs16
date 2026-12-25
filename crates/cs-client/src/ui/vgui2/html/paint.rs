//! Shows the picture of a page.

use std::sync::Arc;

use cs_vfs::Vfs;
use egui::{Color32, Id, Pos2, Rect, Sense, Vec2};

use super::HtmlDoc;
use super::canvas::Canvas;
pub(super) use super::canvas::color32;
use super::fonts::{Fonts, Loader};
use super::layout::{Item, Measure, Page};
use crate::ui::vgui2::VguiRuntime;

/// The link at a place of the page: it has to be over a line of its text.
pub(super) fn link_at(page: &Page, at: Pos2, loader: &mut Loader<'_>) -> Option<usize> {
    let mut found = None;
    for item in &page.items {
        if let Item::Text {
            x, y, width, style, ..
        } = item
            && style.link.is_some()
        {
            let m = loader.metrics(&style.font);
            let min = Pos2::new(*x as f32, (y - m.ascent) as f32);
            let size = Vec2::new(*width as f32, (m.ascent + m.descent) as f32);
            if Rect::from_min_size(min, size).contains(at) {
                found = style.link;
            }
        }
    }
    found
}

/// What a picture shows. It is made again when something of this changes.
#[derive(Clone, PartialEq)]
pub(super) struct Shown {
    /// The number of the page, see [`HtmlDoc`].
    pub page: u64,
    pub width: i32,
    /// The part of the page: its corner and its size.
    pub from: [i32; 2],
    pub size: [i32; 2],
    pub hot: Option<usize>,
}

/// A picture in parts that the graphics card takes, each with its place: from and to.
type Parts = Vec<([usize; 4], egui::TextureHandle)>;

fn load(ctx: &egui::Context, canvas: &Canvas) -> Parts {
    let [width, height] = canvas.size.map(|side| side as usize);
    let most = ctx.input(|i| i.max_texture_side).max(1);
    let mut parts = Vec::new();
    for top in (0..height).step_by(most) {
        for left in (0..width).step_by(most) {
            let (right, bottom) = ((left + most).min(width), (top + most).min(height));
            let rows = (top..bottom).flat_map(|y| &canvas.pixels[y * width..][left..right]);
            let image =
                egui::ColorImage::new([right - left, bottom - top], rows.copied().collect());
            let options = egui::TextureOptions::LINEAR;
            let texture = ctx.load_texture("page", image, options);
            parts.push(([left, top, right, bottom], texture));
        }
    }
    parts
}

/// Paints a part of the page into `area`. Another size is stretched, as the original does it.
pub(super) fn show(
    painter: &egui::Painter,
    id: Id,
    area: Rect,
    shown: Shown,
    back: Color32,
    page: &Page,
    loader: &mut Loader<'_>,
) {
    let ctx = painter.ctx();
    if shown.hot.is_some() {
        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let id = id.with("picture");
    let scale = area.size() / Vec2::new(shown.size[0] as f32, shown.size[1] as f32);
    let old = ctx.data(|d| d.get_temp::<(Shown, Arc<Parts>)>(id));
    let parts = match old {
        Some((have, parts)) if have == shown => parts,
        _ => {
            let mut canvas = Canvas::new(shown.size, back);
            canvas.page(page, shown.from.map(|v| -v), loader, shown.hot);
            let parts = Arc::new(load(ctx, &canvas));
            ctx.data_mut(|d| d.insert_temp(id, (shown, parts.clone())));
            parts
        }
    };
    let whole = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
    for ([left, top, right, bottom], texture) in parts.iter() {
        let corner = |x: usize, y: usize| area.min + Vec2::new(x as f32, y as f32) * scale;
        let area = Rect::from_min_max(corner(*left, *top), corner(*right, *bottom));
        painter.image(texture.id(), area, whole, Color32::WHITE);
    }
}

/// Paints `doc` as wide as `ui` is, and gives the address of a link that was clicked.
pub fn paint_html_doc_vgui(
    ui: &mut egui::Ui,
    doc: &HtmlDoc,
    _runtime: &mut VguiRuntime,
    vfs: Option<&Vfs>,
) -> Option<String> {
    let shared = Fonts::of(ui.ctx());
    let mut fonts = shared.lock().ok()?;
    let mut loader = Loader {
        fonts: &mut fonts,
        vfs,
    };
    let room = ui.available_width().round().clamp(1.0, 16_384.0) as i32;
    let page = doc.page(room, &mut loader);
    let size = Vec2::new(page.width.min(room) as f32, page.height as f32);
    let (area, response) = ui.allocate_exact_size(size, Sense::click());
    let area = Rect::from_min_size(area.min.round(), size);
    let seen = area.intersect(ui.clip_rect());
    let seen = Rect::from_min_max(seen.min.floor(), seen.max.ceil());
    if !seen.is_positive() {
        return None;
    }
    let pointer = response.hover_pos();
    let hot = pointer.and_then(|at| link_at(&page, at - area.min.to_vec2(), &mut loader));
    let from = seen.min - area.min;
    let shown = Shown {
        page: doc.number,
        width: room,
        from: [from.x as i32, from.y as i32],
        size: [seen.width() as i32, seen.height() as i32],
        hot,
    };
    let back = color32(doc.background().unwrap_or([0; 4]));
    let id = response.id;
    show(ui.painter(), id, seen, shown, back, &page, &mut loader);
    let link = hot.filter(|_| response.clicked())?;
    doc.links.get(link).cloned()
}
