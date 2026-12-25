//! The overview picture of the map under the radar.

use std::cell::OnceCell;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use cs_assets::scheme::{RgbaImageData, load_overview_image_rgba};
use cs_assets::vgui_scripts::OverviewSpec;
use cs_vfs::Vfs;
use egui::epaint::{Mesh, Vertex};
use egui::{Color32, ColorImage, Pos2, Shape, TextureHandle, TextureOptions};

use super::edge::Edges;
use super::lens::{Lens, picture_half};
use crate::ui::hud_extras::OverviewMapTex;

/// What the radar makes of the overview picture of a map before it can draw it well.
#[derive(Debug, Default)]
pub(super) struct Made {
    /// The picture in halves of its size, for a panel that shows more than one texel on a pixel.
    smaller: Vec<ColorImage>,
    edges: Edges,
}

impl Made {
    pub fn of(spec: &OverviewSpec, picture: &RgbaImageData) -> Self {
        let texels = picture.rgba.as_chunks::<4>().0;
        let size = [picture.width as usize, picture.height as usize];
        let full = texels.iter().map(|p| p[3] >= 128).collect();
        Self {
            smaller: smaller_pictures(picture),
            edges: Edges::of(size, full, |at| spec.world_to_overview_uv(at)),
        }
    }

    fn read(vfs: &Vfs, spec: &OverviewSpec) -> Self {
        let picture = load_overview_image_rgba(vfs, &spec.image);
        picture.map_or_else(|_| Self::default(), |picture| Self::of(spec, &picture))
    }
}

pub(super) struct Ready {
    smaller: Vec<TextureHandle>,
    pub edges: Edges,
}

/// It is made once, beside the game, when the radar is on for the first time. Until then the
/// picture is drawn as it is.
#[derive(Default)]
pub struct Prepared {
    work: OnceCell<Receiver<Made>>,
    ready: OnceCell<Ready>,
}

impl Prepared {
    /// `vfs` has the file of the picture; without it only what is there already counts.
    pub(super) fn get(
        &self,
        ctx: &egui::Context,
        vfs: Option<&Vfs>,
        spec: &OverviewSpec,
    ) -> Option<&Ready> {
        if self.ready.get().is_none() {
            let made = self.take(vfs?, spec)?;
            self.set(ctx, made);
        }
        self.ready.get()
    }

    /// Gives what is made as soon as it is.
    fn take(&self, vfs: &Vfs, spec: &OverviewSpec) -> Option<Made> {
        // The browser has no threads.
        if cfg!(target_arch = "wasm32") {
            return Some(Made::read(vfs, spec));
        }
        let work = self.work.get_or_init(|| {
            let (tell, made) = channel();
            let (vfs, spec) = (vfs.clone(), spec.clone());
            let work = move || _ = tell.send(Made::read(&vfs, &spec));
            let thread = std::thread::Builder::new().name("radar picture".into());
            // Without a thread `tell` is gone, and with it the hope for more than the picture.
            _ = thread.spawn(work);
            made
        });
        match work.try_recv() {
            Ok(made) => Some(made),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Made::default()),
        }
    }

    pub(super) fn set(&self, ctx: &egui::Context, made: Made) {
        let load = |image: ColorImage| {
            let name = format!("cs16_radar_{}", image.size[0]);
            ctx.load_texture(name, image, TextureOptions::LINEAR)
        };
        self.ready.get_or_init(|| Ready {
            smaller: made.smaller.into_iter().map(load).collect(),
            edges: made.edges,
        });
    }
}

fn smaller_pictures(picture: &RgbaImageData) -> Vec<ColorImage> {
    let mut size = [picture.width as usize, picture.height as usize];
    let mut texels: Vec<Color32> = picture
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| Color32::from_rgba_unmultiplied(p[0], p[1], p[2], p[3]))
        .collect();
    let mut out = Vec::new();
    while size[0].min(size[1]) >= 128 && texels.len() == size[0] * size[1] {
        let half = [size[0] / 2, size[1] / 2];
        let mut smaller = Vec::with_capacity(half[0] * half[1]);
        for y in 0..half[1] {
            for x in 0..half[0] {
                let mut sum = [2u16; 4];
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let texel = texels[(y * 2 + dy) * size[0] + x * 2 + dx].to_array();
                    for (s, c) in sum.iter_mut().zip(texel) {
                        *s += u16::from(c);
                    }
                }
                let [r, g, b, a] = sum.map(|s| (s / 4) as u8);
                smaller.push(Color32::from_rgba_premultiplied(r, g, b, a));
            }
        }
        (size, texels) = (half, smaller);
        out.push(ColorImage::new(size, texels.clone()));
    }
    out
}

/// The overview picture, in the size that fits.
pub(super) fn draw_overview(
    painter: &egui::Painter,
    lens: &Lens,
    map: &OverviewMapTex,
    ready: Option<&Ready>,
    alpha: f32,
) {
    let spec = &map.spec;
    let texels = |t: &TextureHandle| {
        let world = picture_half(spec);
        t.size()[0] as f32 / (world[0].max(world[1]) * 2.0) * lens.units_per_pixel
    };
    // The smallest one that still has nearly a texel for every pixel.
    let smaller = ready.map_or(&[][..], |r| &r.smaller);
    let texture = smaller
        .iter()
        .rev()
        .find(|t| texels(t) >= 0.8)
        .unwrap_or(&map.texture);
    let uv = |at| spec.world_to_overview_uv(at);
    draw_picture(painter, lens, texture, uv, alpha);
}

pub(super) fn draw_picture(
    painter: &egui::Painter,
    lens: &Lens,
    texture: &TextureHandle,
    uv: impl Fn([f32; 2]) -> [f32; 2],
    alpha: f32,
) {
    let mut mesh = Mesh::with_texture(texture.id());
    for (pos, uv) in lens.picture(uv) {
        mesh.vertices.push(Vertex {
            pos,
            uv: Pos2::from(uv),
            color: Color32::from_gray(225).gamma_multiply(alpha),
        });
    }
    for i in 2..mesh.vertices.len() as u32 {
        mesh.add_triangle(0, i - 1, i);
    }
    painter.add(Shape::mesh(mesh));
}
