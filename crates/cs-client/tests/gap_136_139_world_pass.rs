//! GAP-136 / GAP-139 on a real (headless) GPU: a synthetic map is rendered through
//! `render_offscreen_pixels`, the same opaque / sky / translucent order the scene pass uses, and
//! the pixels are inspected.
//!
//! * The sky box is a real box, 0.57735 * zmax from the eye (`hw.dll` `0x102513c0`): it covers what
//!   stands outside of it, not what stands behind a `sky` surface, and only where one is seen.
//! * A `{` texture on the world is drawn solid.
//!
//! Skipped (with a note) when the machine has no GPU adapter unless `CS16_REQUIRE_RETAIL=1`.

use cs_assets::bsp::{
    BspMap, BspModel, BspVertex, Face, Leaf, LightmapAtlas, Node, Plane, RenderBatch, RenderMode,
    SURF_FLAG_ALPHATEST, SURF_FLAG_NO_LIGHTMAP, SURF_FLAG_WATER, TexInfo,
};
use cs_assets::scheme::{RgbaImageData, SkyboxTextures};
use cs_assets::wad::DecodedTexture;
use cs_client::camera::Camera;
use cs_client::render::bsp_renderer::BspDrawParams;
use cs_client::render::lighting::GpuLightsUniform;
use cs_client::render::render_offscreen_pixels;
use glam::Vec3;

const W: u32 = 64;
const H: u32 = 64;

fn headless() -> Option<(wgpu::Device, wgpu::Queue)> {
    let _gpu = cs_client::render::headless_gpu_test_lock();
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::LowPower,
        compatible_surface: None,
        force_fallback_adapter: false,
        apply_limit_buckets: false,
    }))
    .ok()?;
    pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("gap136-test-device"),
        required_features: wgpu::Features::empty(),
        required_limits: wgpu::Limits::default(),
        ..Default::default()
    }))
    .ok()
}

fn require() -> bool {
    std::env::var_os("CS16_REQUIRE_RETAIL").is_some_and(|v| v == "1")
}

fn solid(name: &str, rgb: [u8; 3]) -> DecodedTexture {
    let mut rgba = Vec::new();
    for _ in 0..16 * 16 {
        rgba.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
    }
    DecodedTexture {
        name: name.to_string(),
        width: 16,
        height: 16,
        rgba,
        alpha_test: false,
    }
}

fn sky_textures() -> SkyboxTextures {
    let face = || RgbaImageData {
        width: 4,
        height: 4,
        rgba: [0u8, 255, 0, 255].repeat(16),
    };
    SkyboxTextures {
        skyname: "test".into(),
        faces: std::array::from_fn(|_| face()),
    }
}

/// A wall quad at x = `wall_x` (spans y/z +-2 * x, facing the camera at the origin) and, when
/// `sky` is set, a `sky` quad at x = 100 (+-60) between the camera and the wall. The wall is
/// registered both-wound so back-face culling cannot hide it.
fn fixture(sky: bool, wall_x: f32, wall_rgb: [u8; 3]) -> BspMap {
    let leaf = |contents, num_mark_surfaces| Leaf {
        contents,
        vis_offset: -1,
        mins: [-4000; 3],
        maxs: [4000; 3],
        first_mark_surface: 0,
        num_mark_surfaces,
        ambient_levels: [0; 4],
    };
    let sky_quad = [
        Vec3::new(100.0, -60.0, -60.0),
        Vec3::new(100.0, 60.0, -60.0),
        Vec3::new(100.0, 60.0, 60.0),
        Vec3::new(100.0, -60.0, 60.0),
    ];
    let v = |p: Vec3| BspVertex {
        position: p.to_array(),
        normal: [-1.0, 0.0, 0.0],
        uv: [0.0, 0.0],
        lm_uv: [0.0, 0.0],
        alpha: 1.0,
        flags: SURF_FLAG_NO_LIGHTMAP,
    };
    let wall = [
        Vec3::new(1.0, -2.0, -2.0),
        Vec3::new(1.0, 2.0, -2.0),
        Vec3::new(1.0, 2.0, 2.0),
        Vec3::new(1.0, -2.0, 2.0),
    ]
    .map(|p| p * wall_x);
    let texinfo = |miptex| TexInfo {
        s_vec: Vec3::X,
        s_shift: 0.0,
        t_vec: Vec3::Y,
        t_shift: 0.0,
        miptex,
        flags: 0,
    };
    BspMap {
        name: "gap136".into(),
        skyname: "test".into(),
        entities: Vec::new(),
        spawns: Vec::new(),
        hostage_spawns: Vec::new(),
        brush_entities: Vec::new(),
        planes: vec![Plane {
            normal: Vec3::new(-1.0, 0.0, 0.0),
            dist: -100.0,
            plane_type: 0,
        }],
        vertices_raw: sky_quad.to_vec(),
        visibility: Vec::new(),
        nodes: vec![Node {
            plane: 0,
            children: [-2, -3],
            mins: [-4000; 3],
            maxs: [4000; 3],
            first_face: 0,
            num_faces: u16::from(sky),
        }],
        texinfos: vec![texinfo(0), texinfo(1)],
        faces: vec![Face {
            plane: 0,
            plane_side: 0,
            first_edge: 0,
            num_edges: 4,
            texinfo: 1,
            styles: [255; 4],
            lightmap_offset: -1,
        }],
        lighting: Vec::new(),
        clipnodes: Vec::new(),
        leafs: vec![leaf(-2, 0), leaf(-1, u16::from(sky)), leaf(-1, 0)],
        mark_surfaces: vec![0],
        edges: vec![[0, 1], [1, 2], [2, 3], [3, 0]],
        surf_edges: vec![0, 1, 2, 3],
        models: vec![BspModel {
            mins: Vec3::splat(-400.0),
            maxs: Vec3::splat(400.0),
            origin: Vec3::ZERO,
            head_nodes: [0; 4],
            vis_leafs: 0,
            first_face: 0,
            num_faces: i32::from(sky),
        }],
        textures: vec![solid("wall", wall_rgb), solid("sky", [0, 0, 255])],
        lightmap_atlas: LightmapAtlas {
            width: 4,
            height: 4,
            rgba: vec![255; 4 * 4 * 4],
            packed_faces: 0,
        },
        render_vertices: wall.iter().map(|&p| v(p)).collect(),
        render_indices: vec![0, 1, 2, 0, 2, 3, 0, 2, 1, 0, 3, 2],
        batches: vec![RenderBatch {
            texture_index: 0,
            render_mode: RenderMode::Normal,
            model_index: 0,
            first_index: 0,
            index_count: 12,
            water_fog: None,
        }],
    }
}

fn params(cam: &Camera, lights: GpuLightsUniform) -> BspDrawParams {
    BspDrawParams {
        view_proj: cam.proj_matrix_ex(W as f32, H as f32, 90.0, "widescreen", 4.0, 4096.0)
            * cam.view_matrix(),
        camera_pos: cam.position,
        gamma: 2.5,
        texgamma: 2.0,
        lightgamma: 2.5,
        brightness: 0.0,
        gl_overbright: false,
        gl_picmip: 0,
        gl_max_size: 512,
        gl_round_down: 3,
        software_mode: false,
        time_sec: 0.0,
        debug_mode: 0.0,
        wave_height: 0.0,
        fog: None,
        map_fog: None,
        r_vis: false,
        lights,
    }
}

fn pixel(px: &[u8], x: u32, y: u32) -> [u8; 4] {
    let i = ((y * W + x) * 4) as usize;
    [px[i], px[i + 1], px[i + 2], px[i + 3]]
}

fn render(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    map: &BspMap,
    lights: GpuLightsUniform,
) -> Vec<u8> {
    let cam = Camera {
        position: Vec3::ZERO,
        yaw_deg: 0.0,
        pitch_deg: 0.0,
        roll_deg: 0.0,
    };
    let (_, px) = render_offscreen_pixels(
        device,
        queue,
        map,
        &sky_textures(),
        &cam,
        W,
        H,
        &BspDrawParams {
            r_vis: !map.visibility.is_empty(),
            ..params(&cam, lights)
        },
    );
    assert_eq!(px.len(), (W * H * 4) as usize, "readback returned no frame");
    px
}

#[test]
fn the_sky_box_covers_what_stands_outside_of_it_and_only_where_a_sky_surface_is() {
    let Some((device, queue)) = headless() else {
        assert!(!require(), "CS16_REQUIRE_RETAIL=1 but no GPU adapter");
        eprintln!("SKIPPED sky box GPU test: no adapter");
        return;
    };
    // The sky surface is 60 of 100 units to each side: the corners of the picture see past it.
    let colours = |sky, wall_x| {
        let map = fixture(sky, wall_x, [255, 0, 0]);
        let px = render(&device, &queue, &map, Default::default());
        [pixel(&px, W / 2, H / 2), pixel(&px, 1, 1)].map(|[r, g, b, _]| {
            match [r, g, b].map(|c| c > 200) {
                [true, false, false] => "wall",
                [false, true, false] => "sky",
                [false, false, false] => "nothing",
                _ => panic!("{r},{g},{b}"),
            }
        })
    };
    // zmax is 4096, the box stands 2365 units from the eye.
    assert_eq!(colours(false, 200.0), ["wall", "wall"]);
    assert_eq!(colours(true, 200.0), ["wall", "wall"], "inside the box");
    assert_eq!(colours(true, 2300.0), ["wall", "wall"], "inside the box");
    assert_eq!(colours(true, 2400.0), ["sky", "wall"], "outside the box");
    assert_eq!(colours(false, 2400.0), ["wall", "wall"], "no sky surface");
    assert_eq!(colours(true, 9000.0), ["sky", "nothing"], "past zmax");
}

/// An eye in a leaf that sees no wall sees none (de_vertigo, the sky leaf at -1011 1179 -604); only
/// a leaf without a visible set sees the whole map.
#[test]
fn a_leaf_that_sees_no_wall_shows_none() {
    let Some((device, queue)) = headless() else {
        assert!(!require(), "CS16_REQUIRE_RETAIL=1 but no GPU adapter");
        eprintln!("SKIPPED visible set GPU test: no adapter");
        return;
    };
    let mut map = fixture(true, 200.0, [255, 0, 0]);
    map.texinfos[1].miptex = 0;
    map.models[0].vis_leafs = 2;
    map.visibility = vec![0, 1];
    let mut wall_seen = |vis_offset| {
        map.leafs[1].vis_offset = vis_offset;
        let px = render(&device, &queue, &map, Default::default());
        pixel(&px, W / 2, H / 2)[0] > 200
    };
    assert!(wall_seen(-1));
    assert!(!wall_seen(0));
}

/// hw.dll 0x1024b9b0: water is drawn when the eye is in front of its still surface, wherever its
/// waves turn the triangles.
#[test]
fn water_is_only_seen_from_its_own_side() {
    let Some((device, queue)) = headless() else {
        assert!(!require(), "CS16_REQUIRE_RETAIL=1 but no GPU adapter");
        eprintln!("SKIPPED water GPU test: no adapter");
        return;
    };
    let seen = |normal: Vec3| {
        let mut map = fixture(false, 200.0, [255, 0, 0]);
        for v in &mut map.render_vertices {
            v.flags |= SURF_FLAG_WATER;
            v.normal = normal.to_array();
        }
        let px = render(&device, &queue, &map, Default::default());
        pixel(&px, W / 2, H / 2)[0] > 200
    };
    assert!(seen(-Vec3::X));
    assert!(!seen(Vec3::X));
}

/// hw.dll 0x1024c2c0 turns the alpha test on for brushes with render mode 4 only: the clear part of
/// a `{` texture on the world hides what is behind it (as_oilrig, the steps at 478 -989 -334).
#[test]
fn a_brace_texture_on_the_world_has_no_holes() {
    let Some((device, queue)) = headless() else {
        assert!(!require(), "CS16_REQUIRE_RETAIL=1 but no GPU adapter");
        eprintln!("SKIPPED brace texture GPU test: no adapter");
        return;
    };
    let mut map = fixture(false, 200.0, [255, 0, 0]);
    let wall = &mut map.textures[0];
    wall.name = "{wall".into();
    wall.alpha_test = true;
    for texel in wall.rgba.as_chunks_mut::<4>().0 {
        texel[3] = 0;
    }
    map.batches[0].render_mode = RenderMode::AlphaTest;
    for v in &mut map.render_vertices {
        v.flags |= SURF_FLAG_ALPHATEST;
    }
    let px = render(&device, &queue, &map, Default::default());
    let [r, g, b, _] = pixel(&px, W / 2, H / 2);
    assert!(
        r > 200 && g < 60 && b < 60,
        "the sky shows through the wall: {r},{g},{b}"
    );
}
