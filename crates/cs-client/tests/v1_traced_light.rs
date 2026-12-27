//! `r_rtx 3` on a map made in code: a dark passage with a patch of sun on the floor.
//!
//! * The light in the air is not drawn: black things stay black behind the sun beam, and a gun
//!   held before it stays clear.
//! * What a lamp gives is measured right: a driver that gets the shader of the fit wrong makes
//!   the game draw as always, which is an error here.
//! * Water the map draws thin hides no more of the ground than in the normal picture.
//!
//! Skipped (with a note) when the machine has no GPU adapter.
#![cfg(feature = "rtx")]

use cs_assets::bsp::BspMap;
use cs_assets::demo_pack::build_instant_demo_pack;
use cs_assets::scheme::{RgbaImageData, SkyboxTextures};
use cs_assets::test_maps::{Block, Fill, MapSource, Thing};
use cs_client::camera::Camera;
use cs_client::render::mdl_renderer::{StudioInstance, viewmodel_transform_with_angles};
use cs_client::render::scene::{
    EntRenderMode, ModelHandle, ModelRegistry, RenderEntity, SceneFrame, ViewBasis,
};
use cs_client::render::{RenderSettings, Renderer, SceneDynamicData};
use cs_vfs::Vfs;
use glam::Vec3;

const W: u32 = 320;
const H: u32 = 200;
/// `renderamt` of the water.
const THIN: u8 = 40;

/// The passage runs along x. Only the hole in its roof lets the sun in, straight from above. In a
/// court beside it lies the water.
fn passage(lamp: bool) -> BspMap {
    let mut source = MapSource::room([-64.0, -128.0, -64.0], [800.0, 900.0, 320.0]);
    for (from, to) in [(-64.0, 250.0), (400.0, 800.0)] {
        source.block(Block::solid([from, -128.0, 96.0], [to, 160.0, 128.0]).texture("black"));
    }
    source
        .block(Block::solid([-64.0, 128.0, -64.0], [800.0, 160.0, 320.0]).texture("black"))
        .block(Block::solid([700.0, -128.0, -64.0], [800.0, 128.0, 96.0]).texture("black"))
        .block(Block::solid([-64.0, -128.0, -64.0], [800.0, -100.0, 96.0]).texture("black"))
        .thing(Thing::at("info_player_start", 0.0, 0.0, -20.0))
        .thing(
            Thing::at("light_environment", 0.0, 0.0, 200.0)
                .key("_light", "255 255 255 200")
                .key("angles", "-90 0 0")
                .key("pitch", "-90"),
        )
        .thing(
            Thing::new("func_water")
                .key("rendermode", 2)
                .key("renderamt", THIN)
                .block(Block::new(
                    [100.0, 300.0, -64.0],
                    [700.0, 800.0, -40.0],
                    Fill::Water,
                )),
        );
    if lamp {
        source.block(Block::solid([500.0, 880.0, -30.0], [700.0, 900.0, 90.0]).texture("~lamp"));
    }
    let vfs = Vfs::from_memory([]);
    let mut map = BspMap::parse("passage", &source.compile(), &vfs).expect("a map");
    for tex in &mut map.textures {
        let paint = match tex.name.as_str() {
            "black" => [0, 0, 0, 255],
            "~lamp" => [255, 250, 240, 255],
            "!water" => [40, 60, 255, 255],
            _ => [150, 150, 150, 255],
        };
        for p in tex.rgba.as_chunks_mut::<4>().0 {
            *p = paint;
        }
    }
    bake(&mut map);
    map
}

/// Light on the walls as the original compiler would leave it: the ground under the open sky is in
/// the sun, the passage is dark.
fn bake(map: &mut BspMap) {
    for f in 0..map.faces.len() {
        let (at, Some(shape)) = (map.faces[f].lightmap_offset, map.face_shape(f)) else {
            continue;
        };
        if at < 0 {
            continue;
        }
        let up = map.planes[usize::from(map.faces[f].plane)].normal.z.abs() > 0.9;
        let [w, h] = shape.extents.map(|e| (e / 16.0) as usize + 1);
        let (s, t) = (shape.texinfo.s_vec, shape.texinfo.t_vec);
        for i in 0..w * h {
            let along = [i % w, i / w].map(|k| k as f32 * 16.0);
            let p = shape.verts[0].0 * (Vec3::ONE - s.abs() - t.abs())
                + s * (along[0] + shape.texture_mins[0] - shape.texinfo.s_shift)
                + t * (along[1] + shape.texture_mins[1] - shape.texinfo.t_shift);
            let open = p.y > 160.0 || (250.0..400.0).contains(&p.x) || p.z > 128.0;
            let light = match (open, up) {
                (true, true) => 230,
                (true, false) => 60,
                _ => 8,
            };
            let at = at as usize + i * 3;
            map.lighting[at..at + 3].fill(light);
        }
    }
}

fn sky() -> SkyboxTextures {
    SkyboxTextures {
        skyname: "test".into(),
        faces: std::array::from_fn(|_| RgbaImageData {
            width: 4,
            height: 4,
            rgba: [90u8, 120, 160, 255].repeat(16),
        }),
    }
}

struct Shot {
    eye: Vec3,
    pitch: f32,
    yaw: f32,
    gun: bool,
    water: bool,
}

/// The picture at `r_rtx 0` (level 0) or `r_rtx 3` with this quality.
fn picture(renderer: &mut Renderer, vfs: &Vfs, level: i32, shot: &Shot) -> Vec<[u8; 3]> {
    let cam = Camera {
        position: shot.eye,
        yaw_deg: shot.yaw,
        pitch_deg: shot.pitch,
        roll_deg: 0.0,
    };
    let mut water = RenderEntity::new(1, ModelHandle(2), Vec3::ZERO);
    water.rendermode = EntRenderMode::from_raw(2);
    water.renderamt = THIN;
    water.solid = 4;
    renderer.set_entity_scene(Some(SceneFrame {
        time: 1.0,
        view: ViewBasis::from_angles(shot.eye, Vec3::new(shot.pitch, shot.yaw, 0.0)),
        entities: if shot.water { vec![water] } else { Vec::new() },
        shadows: Vec::new(),
        quads: Vec::new(),
    }));
    let scene = SceneDynamicData {
        vfs: Some(vfs),
        viewmodel: shot.gun.then(|| StudioInstance {
            model_path: "models/v_ak47.mdl",
            transform: viewmodel_transform_with_angles(
                shot.eye - Vec3::Z,
                shot.yaw,
                shot.pitch,
                0.0,
                Vec3::ZERO,
                true,
            ),
            flip_winding: true,
            ..StudioInstance::default()
        }),
        ..SceneDynamicData::default()
    };
    let mut settings = RenderSettings::default();
    renderer.set_traced_light(level);
    let mut frames = 0;
    while frames < 40 {
        settings.time_sec += 0.05;
        renderer
            .render_frame(&cam, &settings, &scene, Default::default(), &[], 1.0, None)
            .expect("a frame");
        if renderer.traced_light_is_preparing() {
            std::thread::sleep(std::time::Duration::from_millis(20));
        } else {
            frames += 1;
        }
    }
    assert_eq!(renderer.take_traced_light_trouble(), None);
    let (_, _, rgba) = renderer.readback_offscreen_rgba().expect("a picture");
    let pixels = rgba.as_chunks::<4>().0;
    pixels.iter().map(|p| [p[0], p[1], p[2]]).collect()
}

/// Mean of the pixels `which` names, one number per colour.
fn mean(picture: &[[u8; 3]], which: impl Fn(usize) -> bool) -> Vec3 {
    let all: Vec<Vec3> = (0..picture.len())
        .filter(|i| which(*i))
        .map(|i| Vec3::from(picture[i].map(f32::from)))
        .collect();
    assert!(all.len() > 200, "only {} pixels", all.len());
    all.iter().sum::<Vec3>() / all.len() as f32
}

#[test]
fn no_haze_lies_over_the_picture_and_thin_water_stays_thin() {
    let _gpu = cs_client::render::headless_gpu_test_lock();
    let Ok(mut renderer) = Renderer::new_headless(W, H) else {
        eprintln!("SKIPPED traced light test: no adapter");
        return;
    };
    if !renderer.can_trace_light() {
        eprintln!("SKIPPED traced light test: a graphics card of software");
        return;
    }
    let vfs = build_instant_demo_pack().to_vfs();
    let map = passage(false);
    renderer.load_map(&map, &sky());
    let mut models = ModelRegistry::from_precache(&[
        String::new(),
        "maps/passage.bsp".to_string(),
        "*1".to_string(),
    ]);
    let bounds: Vec<_> = map.models.iter().map(|m| (m.mins, m.maxs)).collect();
    models.set_brush_bounds(&bounds);
    renderer.set_model_registry(models);

    let mut shot = Shot {
        eye: Vec3::new(0.0, 0.0, 0.0),
        pitch: 0.0,
        yaw: 0.0,
        gun: false,
        water: false,
    };
    let sunny = |i: usize| {
        let (x, y) = (i as u32 % W, i as u32 / W);
        (140..180).contains(&x) && (128..138).contains(&y)
    };
    let end = |i: usize| {
        let (x, y) = (i as u32 % W, i as u32 / W);
        (130..190).contains(&x) && (85..99).contains(&y)
    };
    let empty = picture(&mut renderer, &vfs, 4, &shot);
    let patch = mean(&empty, sunny);
    let wall = mean(&empty, end);
    shot.gun = true;
    let armed = picture(&mut renderer, &vfs, 4, &shot);
    let gun = |i: usize| {
        let off = |k: usize| armed[i][k].abs_diff(empty[i][k]);
        i as u32 / W > H / 2 && (0..3).any(|k| off(k) > 6)
    };
    let mut steel: Vec<u8> = (0..armed.len())
        .filter(|i| gun(*i))
        .map(|i| armed[i][1])
        .collect();
    steel.sort_unstable();
    let steel = steel[steel.len() * 9 / 10];
    println!("patch {patch}, black wall {wall}, gun {steel}");

    let mut over = Shot {
        eye: Vec3::new(100.0, 400.0, 100.0),
        pitch: 40.0,
        yaw: 20.0,
        gun: false,
        water: false,
    };
    let middle = |i: usize| (W * 80..W * 120).contains(&(i as u32));
    let mut change = [0, 4].map(|level| {
        over.water = false;
        let dry = mean(&picture(&mut renderer, &vfs, level, &over), middle);
        over.water = true;
        let wet = mean(&picture(&mut renderer, &vfs, level, &over), middle);
        println!("level {level}: dry {dry}, wet {wet}");
        (wet - dry).abs().max_element()
    });
    change[0] = change[0].max(1.0);
    println!("water changes the picture by {change:?}");

    assert!(patch.min_element() > 100.0, "no sun on the floor: {patch}");
    // With the light in the air the wall had 3.3, and the gun 11 with the floor mirrored in it.
    assert!(wall.max_element() < 2.4, "haze before a black wall: {wall}");
    assert!(steel < 10, "haze over the gun: {steel}");
    assert!(
        change[1] < change[0] * 1.6 + 8.0,
        "thin water hides the ground: {change:?}"
    );
}

#[test]
fn lamps_are_measured_right() {
    let _gpu = cs_client::render::headless_gpu_test_lock();
    let Ok(mut renderer) = Renderer::new_headless(W, H) else {
        eprintln!("SKIPPED traced lamp test: no adapter");
        return;
    };
    if !renderer.can_trace_light() {
        eprintln!("SKIPPED traced lamp test: a graphics card of software");
        return;
    }
    let vfs = build_instant_demo_pack().to_vfs();
    renderer.load_map(&passage(true), &sky());
    let shot = Shot {
        eye: Vec3::new(600.0, 600.0, 100.0),
        pitch: 0.0,
        yaw: 90.0,
        gun: false,
        water: false,
    };
    // It says so itself when the fit gives what no lamp can.
    picture(&mut renderer, &vfs, 4, &shot);
}
