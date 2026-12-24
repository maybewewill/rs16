//! What `r_norefresh`, `r_dynamic`, `r_drawentities`, `gl_wireframe` and `dev_overview` do to the
//! picture, on the map and the models of the demo pack.

use cs_assets::bsp::BspMap;
use cs_assets::scheme::SkyboxTextures;
use cs_cvar::CVarRegistry;
use glam::{Mat4, Vec3, Vec4};

use super::scene::{ModelHandle, ModelRegistry, RenderEntity, SceneFrame, ViewBasis};
use super::{RenderSettings, Renderer, SceneCvars, SceneDynamicData};
use crate::camera::Camera;

const SIZE: u32 = 128;

struct Film {
    renderer: Renderer,
    vfs: cs_vfs::Vfs,
    camera: Camera,
    styles: [f32; 64],
    settings: RenderSettings<'static>,
}

impl Film {
    fn new() -> Option<Self> {
        let vfs = cs_assets::demo_pack::build_instant_demo_pack().to_vfs();
        let map = BspMap::load(&vfs, "dm_rusthouse").expect("map");
        let Ok(mut renderer) = Renderer::new_headless(SIZE, SIZE) else {
            eprintln!("skipped: no GPU");
            return None;
        };
        renderer.load_map(&map, &SkyboxTextures::load(&vfs, &map.skyname));
        renderer.set_model_registry(ModelRegistry::from_precache(&[
            "",
            "maps/dm_rusthouse.bsp",
            "models/player.mdl",
        ]));
        let spawn = map.spawns.first().expect("spawn");
        Some(Self {
            renderer,
            vfs,
            camera: Camera {
                position: spawn.position + Vec3::new(0.0, 0.0, 28.0),
                yaw_deg: spawn.yaw_deg,
                pitch_deg: 0.0,
                roll_deg: 0.0,
            },
            styles: [1.0; 64],
            settings: RenderSettings::default(),
        })
    }

    /// The colours of a picture with a player 80 units in front of the eye.
    fn shoot(&mut self) -> Vec<[u8; 3]> {
        let ahead = self.camera.forward().with_z(0.0).normalize() * 80.0;
        let angles = Vec3::new(self.camera.pitch_deg, self.camera.yaw_deg, 0.0);
        self.renderer.set_entity_scene(Some(SceneFrame {
            time: 1.0,
            view: ViewBasis::from_angles(self.camera.position, angles),
            entities: vec![RenderEntity::new(
                3,
                ModelHandle(2),
                self.camera.position + ahead,
            )],
            shadows: Vec::new(),
            quads: Vec::new(),
        }));
        let scene = SceneDynamicData {
            vfs: Some(&self.vfs),
            lightstyles: &self.styles,
            ..Default::default()
        };
        self.renderer
            .render_frame(
                &self.camera,
                &self.settings,
                &scene,
                egui::TexturesDelta::default(),
                &[],
                1.0,
                None,
            )
            .expect("frame");
        let picture = self.renderer.readback_offscreen_rgba().expect("picture").2;
        let pixels = picture.as_chunks::<4>().0.iter();
        pixels.map(|p| [p[0], p[1], p[2]]).collect()
    }

    fn with(&mut self, cvars: &[(&str, &str)]) -> Vec<[u8; 3]> {
        let mut registry = CVarRegistry::new_with_defaults();
        for (name, value) in cvars {
            registry.set(name, *value);
        }
        self.settings.scene = SceneCvars::from_cvars(&registry);
        self.shoot()
    }
}

fn changed(a: &[[u8; 3]], b: &[[u8; 3]]) -> usize {
    a.iter().zip(b).filter(|(a, b)| a != b).count()
}

#[test]
fn the_defaults_are_those_of_the_cvars() {
    let registry = CVarRegistry::new_with_defaults();
    assert_eq!(SceneCvars::from_cvars(&registry), SceneCvars::default());
}

#[test]
fn r_norefresh_keeps_the_picture() {
    let _gpu = super::headless_gpu_test_lock();
    for msaa_samples in [1, 4] {
        let Some(mut film) = Film::new() else { return };
        film.settings.msaa_samples = msaa_samples;
        let first = film.with(&[]);
        film.camera.yaw_deg += 90.0;
        assert_eq!(changed(&film.with(&[("r_norefresh", "1")]), &first), 0);
        assert!(changed(&film.with(&[]), &first) > first.len() / 4);
    }
}

#[test]
fn r_dynamic_0_keeps_the_light_of_the_world() {
    let _gpu = super::headless_gpu_test_lock();
    let Some(mut film) = Film::new() else { return };
    let bright = film.with(&[("r_drawentities", "0")]);
    let off = [("r_dynamic", "0"), ("r_drawentities", "0")];
    film.styles = [0.0; 64];
    assert_eq!(changed(&film.with(&off), &bright), 0);
    let dark = film.with(&[("r_drawentities", "0")]);
    assert!(changed(&dark, &bright) > bright.len() / 4);
    film.styles = [1.0; 64];
    assert_eq!(changed(&film.with(&off), &dark), 0);
}

#[test]
fn r_novis_draws_the_whole_world() {
    let mut settings = RenderSettings::default();
    assert!(settings.culls_world());
    settings.scene.r_novis = true;
    assert!(!settings.culls_world());
}

#[test]
fn r_drawentities_leaves_models_out_or_shows_what_is_in_them() {
    let _gpu = super::headless_gpu_test_lock();
    let Some(mut film) = Film::new() else { return };
    let of = |film: &mut Film, value| film.with(&[("r_drawentities", value)]);
    let empty = of(&mut film, "0");
    let model = of(&mut film, "1");
    assert!(changed(&empty, &model) > 100, "the model is seen");
    assert_eq!(changed(&of(&mut film, "5"), &model), 0);
    let bones = of(&mut film, "2");
    let boxes = of(&mut film, "3");
    let over = of(&mut film, "4");
    for (name, picture) in [("bones", &bones), ("boxes", &boxes), ("over", &over)] {
        assert!(changed(picture, &empty) > 100, "{name}");
        assert!(changed(picture, &model) > 100, "{name}");
    }
    // The boxes are added to the picture of the model.
    let darker = |(a, b): (&[u8; 3], &[u8; 3])| (0..3).any(|i| a[i] < b[i]);
    assert_eq!(over.iter().zip(&model).filter(|&p| darker(p)).count(), 0);
}

#[test]
fn gl_wireframe_draws_the_edges_and_2_those_behind_too() {
    let _gpu = super::headless_gpu_test_lock();
    let Some(mut film) = Film::new() else { return };
    let plain = film.with(&[]);
    let tested = film.with(&[("gl_wireframe", "1")]);
    let all = film.with(&[("gl_wireframe", "2")]);
    let lines = changed(&tested, &plain);
    assert!((50..plain.len() / 4).contains(&lines), "{lines}");
    assert!(changed(&all, &plain) > lines + 50);
}

#[test]
fn the_overview_is_green_where_there_is_no_map() {
    let _gpu = super::headless_gpu_test_lock();
    let Some(mut film) = Film::new() else { return };
    let (min, max) = film.renderer.map_bounds().expect("bounds");
    assert!(max.x > min.x && max.y > min.y && max.z > min.z);
    let half = (max - min).max_element();
    film.camera = Camera {
        position: ((min + max) * 0.5).with_z(16_000.0),
        pitch_deg: 90.0,
        yaw_deg: 0.0,
        roll_deg: 0.0,
    };
    let (near, far) = (16_000.0 - max.z - 1.0, 16_000.0 - min.z + 1.0);
    let depth = 1.0 / (near - far);
    film.settings.overview = Some(Mat4::from_cols(
        Vec4::new(1.0 / half, 0.0, 0.0, 0.0),
        Vec4::new(0.0, 1.0 / half, 0.0, 0.0),
        Vec4::new(0.0, 0.0, depth, 0.0),
        Vec4::new(0.0, 0.0, near * depth, 1.0),
    ));
    let picture = film.with(&[]);
    let green = picture.iter().filter(|p| **p == [0, 255, 0]).count();
    assert_eq!(picture[0], [0, 255, 0]);
    let part = green as f32 / picture.len() as f32;
    assert!((0.4..0.98).contains(&part), "{part}");
}
