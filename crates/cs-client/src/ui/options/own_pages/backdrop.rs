//! What the crosshair is shown before: a view of a map, drawn from the files of the player while
//! the page is open.

use std::collections::BTreeMap;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Weak};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::{Mutex, PoisonError};

use crate::render::driver_thread;
use crate::render::gamma::{GoldSrcGammaConfig, display_gamma};
use cs_vfs::Vfs;
use egui::{ColorImage, TextureHandle, TextureOptions};

/// A map with a place that has a bright wall, a dark corner and the sky: `x y z`, pitch and yaw.
type View = (&'static str, [f32; 5]);

const VIEWS: [View; 10] = [
    ("de_dust2", [-448.0, -896.0, 196.0, -4.0, 120.0]),
    ("de_dust", [-448.0, -1600.0, 132.0, -4.0, 120.0]),
    ("de_inferno", [-1472.0, 560.0, 4.0, -4.0, 240.0]),
    ("de_nuke", [912.0, -1712.0, -168.0, -4.0, 0.0]),
    ("de_aztec", [-2952.0, -8.0, -272.0, -4.0, 120.0]),
    ("de_train", [-1760.0, 1568.0, -164.0, -4.0, 0.0]),
    ("de_cbble", [-2160.0, -1528.0, 56.0, -4.0, 240.0]),
    ("cs_italy", [-768.0, -1856.0, -180.0, -4.0, 60.0]),
    ("cs_office", [-1320.0, -688.0, -150.0, -4.0, 300.0]),
    ("cs_assault", [96.0, 1184.0, 24.0, -4.0, 120.0]),
];

#[derive(Default)]
pub(super) struct Backdrop {
    /// The chosen view of `found`, or one past them for none.
    pub at: usize,
    /// Which maps there are, asked once while the page is open.
    found: Option<Vec<View>>,
    files: Option<Arc<Vfs>>,
    /// The pictures of the maps, `None` of one that could not be drawn.
    done: BTreeMap<&'static str, Option<TextureHandle>>,
    /// The one picture that is being drawn now.
    waiting: Option<(&'static str, Receiver<ColorImage>)>,
}

impl Backdrop {
    /// Names to choose from.
    pub(super) fn names(&mut self, vfs: Option<&Vfs>) -> Vec<String> {
        let found = self.found.get_or_insert_with(|| {
            let there = |(map, _): &View| vfs.is_some_and(|v| v.exists(&format!("maps/{map}.bsp")));
            let native = !cfg!(target_arch = "wasm32");
            VIEWS.into_iter().filter(|v| native && there(v)).collect()
        });
        self.at = self.at.min(found.len());
        let names = found.iter().map(|(map, _)| (*map).to_owned());
        names.chain(["None".to_owned()]).collect()
    }

    /// The picture of the chosen map once it is there. It is drawn by another thread with a
    /// device of its own, so that neither the page nor a running game waits for it.
    pub(super) fn picture(
        &mut self,
        ctx: &egui::Context,
        vfs: Option<&Vfs>,
        size: [u32; 2],
    ) -> Option<&TextureHandle> {
        if let Some((map, picture)) = &self.waiting {
            match picture.try_recv() {
                Ok(image) => {
                    let texture = ctx.load_texture(*map, image, TextureOptions::LINEAR);
                    self.done.insert(map, Some(texture));
                    self.waiting = None;
                }
                Err(TryRecvError::Disconnected) => {
                    self.done.insert(map, None);
                    self.waiting = None;
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        let (map, camera) = *self.found.as_ref()?.get(self.at)?;
        if !self.done.contains_key(map) && self.waiting.is_none() {
            let vfs = vfs?;
            let files = self.files.get_or_insert_with(|| Arc::new(vfs.clone()));
            // Closing the page frees the files, and then nothing more is drawn.
            let (files, ctx, (send, receive)) = (Arc::downgrade(files), ctx.clone(), channel());
            let gamma = display_gamma();
            let worker = move || {
                if let Some(image) = draw(&files, map, camera, size, gamma) {
                    // The page may be closed by now.
                    let _ = send.send(image);
                }
                ctx.request_repaint();
            };
            match driver_thread::run(worker) {
                Ok(()) => self.waiting = Some((map, receive)),
                Err(_) => drop(self.done.insert(map, None)),
            }
        }
        self.done.get(map)?.as_ref()
    }

    /// Frees everything but the choice.
    pub(super) fn close(&mut self) {
        *self = Self {
            at: self.at,
            ..Self::default()
        };
    }
}

#[cfg(target_arch = "wasm32")]
fn draw(
    _: &Weak<Vfs>,
    _: &str,
    _: [f32; 5],
    _: [u32; 2],
    _: GoldSrcGammaConfig,
) -> Option<ColorImage> {
    None
}

#[cfg(not(target_arch = "wasm32"))]
fn draw(
    files: &Weak<Vfs>,
    map: &str,
    [x, y, z, pitch_deg, yaw_deg]: [f32; 5],
    [width, height]: [u32; 2],
    gamma: GoldSrcGammaConfig,
) -> Option<ColorImage> {
    use crate::camera::Camera;
    use crate::render::{RenderSettings, Renderer, SceneDynamicData};
    use cs_assets::{bsp::BspMap, scheme::SkyboxTextures};

    // One at a time, also when the page is opened again before the last one is done: drivers do not
    // like devices made and freed side by side.
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    let vfs = &*files.upgrade()?;
    let failed = |error: String| tracing::warn!(map, error, "no view for the crosshair");
    let world = BspMap::load(vfs, map)
        .map_err(|e| failed(e.to_string()))
        .ok()?;
    let sky = SkyboxTextures::load(vfs, &world.skyname);
    let mut renderer = Renderer::new_headless(width, height).map_err(failed).ok()?;
    renderer.load_map(&world, &sky);
    let camera = Camera {
        position: glam::Vec3::new(x, y, z),
        yaw_deg,
        pitch_deg,
        roll_deg: 0.0,
    };
    let settings = RenderSettings {
        gamma: gamma.gamma,
        texgamma: gamma.texgamma,
        lightgamma: gamma.lightgamma,
        brightness: gamma.brightness,
        msaa_samples: 4,
        ..RenderSettings::default()
    };
    let scene = SceneDynamicData {
        vfs: Some(vfs),
        ..SceneDynamicData::default()
    };
    renderer.render_frame(
        &camera,
        &settings,
        &scene,
        Default::default(),
        &[],
        1.0,
        None,
    )?;
    let (width, height, pixels) = renderer.readback_offscreen_rgba()?;
    let pixels = pixels.as_chunks::<4>().0;
    let pixels = pixels
        .iter()
        .map(|p| egui::Color32::from_rgb(p[0], p[1], p[2]));
    let size = [width as usize, height as usize];
    Some(ColorImage::new(size, pixels.collect()))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::render::gamma::{display_gamma_key, publish_display_gamma};

    /// Asks for the picture until the thread has answered.
    fn wait(backdrop: &mut Backdrop, ctx: &egui::Context, vfs: &Vfs) -> Option<[usize; 2]> {
        for _ in 0..3000 {
            let size = backdrop
                .picture(ctx, Some(vfs), [416, 168])
                .map(TextureHandle::size);
            if backdrop.waiting.is_none() {
                return size;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("the thread does not answer");
    }

    #[test]
    fn without_a_map_there_is_no_picture() {
        let ctx = egui::Context::default();
        let mut backdrop = Backdrop::default();
        assert_eq!(backdrop.names(None), ["None"]);
        assert!(backdrop.picture(&ctx, None, [416, 168]).is_none());
        assert!(backdrop.waiting.is_none());
        backdrop.close();
        let broken = Vfs::from_memory([("maps/de_nuke.bsp".to_owned(), vec![30; 40])]);
        assert_eq!(backdrop.names(Some(&broken)), ["de_nuke", "None"]);
        assert_eq!(wait(&mut backdrop, &ctx, &broken), None);
        // It is not tried again before the page is opened again.
        assert!(backdrop.picture(&ctx, Some(&broken), [416, 168]).is_none());
        assert!(backdrop.waiting.is_none());
    }

    #[test]
    fn every_view_is_a_picture_and_closing_frees_it() {
        let Some(dir) = std::env::var_os("CS16_GAMEDIR") else {
            eprintln!("SKIPPED: CS16_GAMEDIR not set");
            return;
        };
        let _gpu = crate::render::headless_gpu_test_lock();
        let vfs = Vfs::discover(Some(dir.as_ref()), cs_vfs::VfsConfig::default()).expect("files");
        let ctx = egui::Context::default();
        let mut backdrop = Backdrop::default();
        let names = backdrop.names(Some(&vfs));
        let mut game = display_gamma();
        game.gamma = 1.9;
        publish_display_gamma(game);
        let key = display_gamma_key();
        for (at, name) in names[..names.len() - 1].iter().enumerate() {
            backdrop.at = at;
            let size = wait(&mut backdrop, &ctx, &vfs);
            assert_eq!(size, Some([416, 168]), "{name}");
        }
        assert_eq!(backdrop.done.len(), names.len() - 1);
        // The pictures of the game keep the gamma of the game.
        assert_eq!(display_gamma_key(), key);
        backdrop.close();
        assert!(backdrop.done.is_empty() && backdrop.files.is_none());
        assert_eq!(backdrop.at, names.len() - 2);
    }
}
