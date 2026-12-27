//! When the rays of a settled sun shadow may rest (`sun_edges` in `live.wgsl`), on a map made in
//! code: a room with a hole in its roof, the sun straight above, and a crate that can be moved.
//!
//! Skipped (with a note) when the machine has no GPU adapter.

use cs_assets::bsp::BspMap;
use cs_assets::scheme::{RgbaImageData, SkyboxTextures};
use cs_assets::test_maps::{Block, MapSource, Thing};
use glam::Vec3;

use super::live::SunSpot;
use crate::camera::Camera;
use crate::render::scene::{ModelHandle, ModelRegistry, RenderEntity, SceneFrame, ViewBasis};
use crate::render::{RenderSettings, Renderer, SceneDynamicData};

const W: usize = 320;
const H: usize = 200;
/// Longer than anything is remembered.
const SETTLED: usize = 40;

fn room() -> BspMap {
    let mut source = MapSource::room([-256.0, -256.0, -64.0], [256.0, 256.0, 320.0]);
    source
        .block(Block::solid(
            [-256.0, -256.0, 128.0],
            [-100.0, 256.0, 144.0],
        ))
        .block(Block::solid([100.0, -256.0, 128.0], [256.0, 256.0, 144.0]))
        .thing(Thing::at("info_player_start", 0.0, 0.0, -20.0))
        .thing(
            Thing::at("light_environment", 0.0, 0.0, 200.0)
                .key("_light", "255 255 255 200")
                .key("angles", "-90 0 0")
                .key("pitch", "-90"),
        )
        .thing(
            Thing::new("func_wall").block(Block::solid([-16.0, -16.0, 0.0], [16.0, 16.0, 32.0])),
        );
    let vfs = cs_vfs::Vfs::from_memory([]);
    let mut map = BspMap::parse("room", &source.compile(), &vfs).expect("a map");
    for tex in &mut map.textures {
        for p in tex.rgba.as_chunks_mut::<4>().0 {
            *p = [150, 150, 150, 255];
        }
    }
    map.lighting.fill(120);
    map
}

struct Film {
    renderer: Renderer,
    settings: RenderSettings<'static>,
}

impl Film {
    fn new() -> Option<Self> {
        let Ok(mut renderer) = Renderer::new_headless(W as u32, H as u32) else {
            eprintln!("SKIPPED resting rays test: no adapter");
            return None;
        };
        if !renderer.can_trace_light() {
            eprintln!("SKIPPED resting rays test: a graphics card of software");
            return None;
        }
        let map = room();
        let sky = SkyboxTextures {
            skyname: "test".into(),
            faces: std::array::from_fn(|_| RgbaImageData {
                width: 4,
                height: 4,
                rgba: [90u8, 120, 160, 255].repeat(16),
            }),
        };
        renderer.load_map(&map, &sky);
        let names = ["", "maps/room.bsp", "*1"].map(String::from);
        let mut models = ModelRegistry::from_precache(&names);
        let bounds: Vec<_> = map.models.iter().map(|m| (m.mins, m.maxs)).collect();
        models.set_brush_bounds(&bounds);
        renderer.set_model_registry(models);
        renderer.set_traced_light(4);
        renderer.wait_for_traced_light(true);
        let settings = RenderSettings::default();
        Some(Self { renderer, settings })
    }

    /// This many pictures with the crate there, then what is known of the sun for every pixel.
    fn run(&mut self, pictures: usize, crate_at: Vec3) -> SunSpot {
        let (eye, pitch) = (Vec3::new(-20.0, 0.0, 100.0), 50.0);
        let camera = Camera {
            position: eye,
            yaw_deg: 0.0,
            pitch_deg: pitch,
            roll_deg: 0.0,
        };
        let mut thing = RenderEntity::new(1, ModelHandle(2), crate_at);
        thing.solid = 4;
        for _ in 0..pictures {
            self.settings.time_sec += 0.01;
            self.renderer.set_entity_scene(Some(SceneFrame {
                time: self.settings.time_sec,
                view: ViewBasis::from_angles(eye, Vec3::new(pitch, 0.0, 0.0)),
                entities: vec![thing.clone()],
                shadows: Vec::new(),
                quads: Vec::new(),
            }));
            let scene = SceneDynamicData::default();
            self.renderer
                .render_frame(
                    &camera,
                    &self.settings,
                    &scene,
                    Default::default(),
                    &[],
                    1.0,
                    None,
                )
                .expect("a picture");
        }
        assert_eq!(self.renderer.take_traced_light_trouble(), None);
        let r = &self.renderer;
        r.live.sun_spots(&r.device, &r.queue).expect("light")
    }
}

/// Mean change of soft edges with the last picture: in the blocks whose turn it was to rest, and
/// in the others.
fn change(spots: &SunSpot) -> [f32; 2] {
    let mut sum = [(0.0, 0); 2];
    for i in 0..W * H {
        let (now, before) = (spots.now[i], spots.before[i]);
        if (0.1..0.9).contains(&before) {
            let turn = (i % W / 8 + i / W / 8 + spots.frame as usize) & 1;
            sum[1 - turn].0 += (now - before).abs();
            sum[1 - turn].1 += 1;
        }
    }
    println!("soft edges, resting and not: {sum:?}");
    sum.map(|(all, count)| {
        assert!(count > 60, "only {count} pixels of soft edges");
        all / count as f32
    })
}

#[test]
fn a_still_scene_rests_and_a_thing_near_the_way_to_the_sun_wakes_it() {
    let _gpu = crate::render::headless_gpu_test_lock();
    let Some(mut film) = Film::new() else {
        return;
    };
    // The crate is where the map has it.
    let [resting, busy] = change(&film.run(SETTLED, Vec3::ZERO));
    assert!(busy > 0.002, "nothing to see in this test: {busy}");
    assert!(resting < busy * 0.1, "no rest: {resting} and {busy}");

    // Beside the edge of the roof, high over the floor.
    let [resting, busy] = change(&film.run(SETTLED, Vec3::new(80.0, 0.0, 60.0)));
    assert!(
        resting > busy * 0.4,
        "asleep below a thing: {resting} and {busy}"
    );
}

#[test]
fn a_shadow_comes_and_goes_with_its_thing() {
    let _gpu = crate::render::headless_gpu_test_lock();
    let Some(mut film) = Film::new() else {
        return;
    };
    let places = [
        Vec3::new(20.0, -30.0, 20.0),
        Vec3::new(24.0, -14.0, 20.0),
        Vec3::new(28.0, 40.0, 20.0),
        // Home again: no longer a thing that moves.
        Vec3::ZERO,
    ];
    let settled = places.map(|at| film.run(SETTLED, at).now);
    film.run(SETTLED, places[0]);
    for i in 1..places.len() {
        let late = film.run(1, places[i]).now;
        let mut off = (0.0, 0, 0);
        for p in 0..W * H {
            let (was, is) = (settled[i - 1][p], settled[i][p]);
            if (was - is).abs() > 0.9 {
                let wrong = (late[p] - is).abs();
                off = (off.0 + wrong, off.1 + 1, off.2 + usize::from(wrong > 0.35));
            }
        }
        let mean = off.0 / off.1 as f32;
        println!(
            "step {i}: {} pixels changed, {mean} off, {} late",
            off.1, off.2
        );
        assert!(off.1 > 300, "only {} pixels changed", off.1);
        assert!(mean < 0.055, "step {i}: the shadow is {mean} behind");
        assert!(off.2 * 50 < off.1, "step {i}: {} pixels are late", off.2);
        film.run(SETTLED, places[i]);
    }
}
