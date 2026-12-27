//! The light of shots (`GunFlash`): on a map made in code, and with the guns of an installed game.
//!
//! Skipped (with a note) when the machine has no GPU adapter or no game.

use std::collections::BTreeMap;

use cs_assets::bsp::BspMap;
use cs_assets::mdl::StudioModel;
use cs_assets::scheme::{RgbaImageData, SkyboxTextures};
use cs_assets::test_maps::{Block, MapSource, Thing};
use cs_clientcore::{
    ClientEffects, EmitResult, EntityKind, ModelKind as CoreModelKind, PrecacheEntry,
    PrecacheTables, VisibleEntity,
};
use cs_pm::collision::{CONTENTS_EMPTY, Hull, WorldCollision};
use cs_proto48::delta::{GoldSrcClientData, GoldSrcEntityState};
use cs_vfs::Vfs;
use glam::Vec3;

use crate::camera::Camera;
use crate::render::mdl_renderer::{StudioInstance, viewmodel_transform_with_angles};
use crate::render::scene::{GunFlash, angle_vectors};
use crate::render::{RenderSettings, Renderer, SceneDynamicData};
use crate::view::{FrameView, ViewBuilder, ViewInputs};

const W: u32 = 160;
const H: u32 = 100;

/// Two rooms without any light of their own and without a door between them.
fn rooms() -> BspMap {
    let mut source = MapSource::room([-256.0, -256.0, -64.0], [256.0, 256.0, 128.0]);
    source
        .block(Block::solid([-256.0, -256.0, 112.0], [256.0, 256.0, 128.0]))
        .block(Block::solid([-8.0, -256.0, -64.0], [8.0, 256.0, 112.0]))
        .thing(Thing::at("info_player_start", -100.0, 0.0, -20.0));
    let mut map = BspMap::parse("rooms", &source.compile(), &Vfs::from_memory([])).expect("a map");
    for tex in &mut map.textures {
        for p in tex.rgba.as_chunks_mut::<4>().0 {
            *p = [150, 150, 150, 255];
        }
    }
    map.lighting.fill(30);
    map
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

pub fn renderer(level: i32) -> Option<Renderer> {
    let Ok(mut renderer) = Renderer::new_headless(W, H) else {
        eprintln!("SKIPPED light of shots: no adapter");
        return None;
    };
    if !renderer.can_trace_light() {
        eprintln!("SKIPPED light of shots: a graphics card of software");
        return None;
    }
    renderer.load_map(&rooms(), &sky());
    renderer.set_traced_light(level);
    renderer.wait_for_traced_light(true);
    Some(renderer)
}

pub struct Stand {
    pub renderer: Renderer,
    time: f32,
}

impl Stand {
    pub fn new(renderer: Renderer) -> Self {
        let time = 1.0;
        Self { renderer, time }
    }

    fn picture(&mut self, eye: Vec3, yaw: f32, flashes: &[GunFlash]) -> Vec3 {
        let scene = SceneDynamicData {
            flashes,
            ..SceneDynamicData::default()
        };
        self.picture_of(eye, yaw, &scene)
    }

    /// The mean colour of a picture.
    pub fn picture_of(&mut self, eye: Vec3, yaw: f32, scene: &SceneDynamicData<'_>) -> Vec3 {
        let camera = Camera {
            position: eye,
            yaw_deg: yaw,
            pitch_deg: 0.0,
            roll_deg: 0.0,
        };
        self.time += 1.0 / 60.0;
        let settings = RenderSettings {
            time_sec: self.time,
            ..RenderSettings::default()
        };
        self.renderer
            .render_frame(
                &camera,
                &settings,
                scene,
                Default::default(),
                &[],
                1.0,
                None,
            )
            .expect("a picture");
        assert_eq!(self.renderer.take_traced_light_trouble(), None);
        let (w, h, rgba) = self.renderer.readback_offscreen_rgba().expect("pixels");
        let sum = rgba.as_chunks::<4>().0.iter().fold(Vec3::ZERO, |sum, p| {
            sum + Vec3::new(p[0].into(), p[1].into(), p[2].into())
        });
        sum / (w * h) as f32
    }

    pub fn settle(&mut self, eye: Vec3, yaw: f32) -> Vec3 {
        (0..40).fold(Vec3::ZERO, |_, _| self.picture(eye, yaw, &[]))
    }
}

fn flash(at: Vec3, from: Vec3) -> [GunFlash; 1] {
    [GunFlash {
        at,
        gun: (u16::MAX, 0),
        from,
        scale: 0.4,
        strength: 1.0,
    }]
}

#[test]
fn a_shot_lights_its_room_for_a_moment_and_not_the_one_behind_the_wall() {
    let _gpu = crate::render::headless_gpu_test_lock();
    let (here, there) = (Vec3::new(-150.0, 0.0, 0.0), Vec3::new(150.0, 0.0, 0.0));
    let shot = flash(Vec3::new(-50.0, 10.0, -5.0), Vec3::new(-90.0, 0.0, 0.0));
    // The barrel sticks through the wall.
    let stuck = flash(Vec3::new(20.0, 10.0, -5.0), Vec3::new(-30.0, 0.0, 0.0));
    for level in 1..=4 {
        let Some(renderer) = renderer(level) else {
            return;
        };
        let mut stand = Stand::new(renderer);
        for (name, shot) in [("shot", &shot), ("through the wall", &stuck)] {
            let dark = stand.settle(here, 0.0);
            let lit = stand.picture(here, 0.0, shot);
            let after = stand.picture(here, 0.0, &[]);
            println!("level {level}, {name}: {dark} {lit} {after}");
            let more = lit - dark;
            assert!(more.x > 15.0, "level {level}, {name}: no light, {more}");
            assert!(more.x > more.z * 1.2, "level {level}: not warm, {more}");
            assert!(
                (after - dark).abs().max_element() < 1.0,
                "level {level}, {name}: it stays, {dark} and {after}"
            );
            let dark = stand.settle(there, 180.0);
            let behind = stand.picture(there, 180.0, shot);
            println!("level {level}, {name}, behind the wall: {dark} {behind}");
            assert!(
                (behind - dark).abs().max_element() < 0.7,
                "level {level}, {name}: it shines through, {dark} and {behind}"
            );
        }
    }
}

pub fn game() -> Option<Vfs> {
    let vfs = Vfs::discover(None, cs_vfs::VfsConfig::default()).ok();
    let vfs = vfs.filter(|v| StudioModel::load(v, "models/v_ak47.mdl").is_ok());
    if vfs.is_none() {
        eprintln!("SKIPPED light at the barrels: no game (set CS16_GAMEDIR)");
    }
    vfs
}

const GUNS: [&str; 24] = [
    "ak47",
    "aug",
    "awp",
    "deagle",
    "elite",
    "famas",
    "fiveseven",
    "g3sg1",
    "galil",
    "glock18",
    "m249",
    "m3",
    "m4a1",
    "mac10",
    "mp5",
    "p228",
    "p90",
    "scout",
    "sg550",
    "sg552",
    "tmp",
    "ump45",
    "usp",
    "xm1014",
];
const TURN: f32 = 3.0; // 180 degrees a second

pub fn tables(names: &[&str]) -> PrecacheTables {
    let mut out = PrecacheTables::default();
    for (i, name) in (2u16..).zip(names) {
        let name = name.to_string();
        out.models.insert(
            i,
            PrecacheEntry {
                name,
                download_size: 0,
                flags: 0,
            },
        );
    }
    out
}

/// Draws what the view shows, and tells where the lights stood.
fn draw(renderer: &mut Renderer, vfs: &Vfs, view: &FrameView, eye: Vec3, yaw: f32) -> Vec<Vec3> {
    let gun = view.viewmodel.as_ref().map(|vm| {
        let place = &view.refdef;
        StudioInstance {
            model_path: &vm.path,
            transform: viewmodel_transform_with_angles(
                place.gun_origin + view.viewmodel_lag,
                place.gun_angles.y,
                place.gun_angles.x,
                place.gun_angles.z,
                Vec3::ZERO,
                vm.right_hand,
            ),
            sequence: vm.sequence,
            body: vm.body,
            animtime: vm.animtime,
            now: view.scene.time,
            flip_winding: vm.right_hand,
            ..StudioInstance::default()
        }
    });
    let camera = Camera {
        position: eye,
        yaw_deg: yaw,
        pitch_deg: 0.0,
        roll_deg: 0.0,
    };
    let settings = RenderSettings {
        time_sec: view.scene.time,
        ..RenderSettings::default()
    };
    renderer.set_entity_scene(Some(view.scene.clone()));
    let scene = SceneDynamicData {
        vfs: Some(vfs),
        viewmodel: gun,
        flashes: &view.flashes,
        ..SceneDynamicData::default()
    };
    renderer
        .render_frame(
            &camera,
            &settings,
            &scene,
            Default::default(),
            &[],
            1.0,
            None,
        )
        .expect("a picture");
    renderer.traced_lamps().to_vec()
}

pub fn view_of(
    builder: &mut ViewBuilder,
    tables: &PrecacheTables,
    fx: &mut ClientEffects,
    data: Option<GoldSrcClientData>,
    shooter: Option<VisibleEntity>,
    yaw: f32,
    inputs: &ViewInputs,
) -> FrameView {
    let emitted = EmitResult {
        entities: shooter.into_iter().collect(),
        ..EmitResult::default()
    };
    let angles = Vec3::new(0.0, yaw, 0.0);
    let (view, models) = builder.build_parts(
        tables,
        fx,
        &BTreeMap::new(),
        data,
        Some(0),
        None,
        emitted,
        Vec::new(),
        angles,
        inputs,
    );
    drop(models);
    view
}

#[test]
fn the_light_of_a_gun_in_the_hands_stays_at_its_barrel() {
    let _gpu = crate::render::headless_gpu_test_lock();
    let Some(vfs) = game() else {
        return;
    };
    let Some(renderer) = renderer(1) else {
        return;
    };
    let mut stand = Stand::new(renderer);
    stand.settle(Vec3::ZERO, 0.0);
    let mut renderer = stand.renderer;
    let mut seen = 0;
    for gun in GUNS {
        let path = format!("models/v_{gun}.mdl");
        let model = StudioModel::load(&vfs, &path).expect("a view model");
        let silencer = model
            .sequences
            .iter()
            .any(|s| s.events.iter().any(|e| e.event == 5021));
        let shots = model.sequences.iter().enumerate().filter_map(|(i, s)| {
            let first = s
                .events
                .iter()
                .find(|e| matches!(e.event, 5001 | 5011 | 5021 | 5031))?;
            Some((i, first.event))
        });
        for (sequence, event) in shots.collect::<Vec<_>>() {
            for right_hand in [true, false] {
                let mut builder = ViewBuilder::new();
                builder.set_world_context(None, Some(game().expect("a game")));
                let tables = tables(&[path.as_str()]);
                let mut fx = ClientEffects::default();
                let quiet = gun == "tmp" || silencer && event == 5001;
                for i in 0..4 {
                    let yaw = i as f32 * TURN;
                    let data = GoldSrcClientData {
                        health: 100.0,
                        // The suit: without it there is no gun.
                        weapons: 1 << 31,
                        fov: 90.0,
                        viewmodel: 2,
                        origin: Vec3::new(-150.0 + i as f32 * 4.0, 0.0, 0.0),
                        ..GoldSrcClientData::default()
                    };
                    let inputs = ViewInputs {
                        now: 2.0 + f64::from(i) / 60.0,
                        frametime: 1.0 / 60.0,
                        right_hand,
                        draw_viewmodel: true,
                        traced: true,
                        default_fov: 90.0,
                        cl_lw: true,
                        predicted_view_anims: if i == 1 {
                            vec![(sequence as i32, 0)]
                        } else {
                            Vec::new()
                        },
                        ..ViewInputs::default()
                    };
                    let view = view_of(
                        &mut builder,
                        &tables,
                        &mut fx,
                        Some(data),
                        None,
                        yaw,
                        &inputs,
                    );
                    if quiet || i == 0 {
                        assert!(
                            view.flashes.is_empty(),
                            "{gun} {sequence}: light in picture {i}"
                        );
                        continue;
                    }
                    // An event of the first frame plays in this picture or in the next.
                    if i == 1 && view.flashes.is_empty() {
                        continue;
                    }
                    assert_eq!(view.flashes.len(), 1, "{gun} {sequence} in picture {i}");
                    renderer.set_model_registry(builder.models().clone());
                    let lamps = draw(&mut renderer, &vfs, &view, view.refdef.eye, yaw);
                    let off = lamps[0].distance(view.flashes[0].at);
                    let way = lamps[0].distance(view.refdef.eye);
                    assert!(
                        off < 1.0,
                        "{gun} {sequence} in picture {i}: {off} units away"
                    );
                    assert!(
                        (5.0..70.0).contains(&way),
                        "{gun} {sequence}: {way} from the eye"
                    );
                    seen += 1;
                }
            }
        }
    }
    println!("{seen} pictures of shots");
    assert!(seen > 200, "only {seen}");
}

#[test]
fn the_light_of_another_players_gun_stays_at_its_barrel() {
    let _gpu = crate::render::headless_gpu_test_lock();
    let Some(vfs) = game() else {
        return;
    };
    let Some(renderer) = renderer(1) else {
        return;
    };
    let mut stand = Stand::new(renderer);
    stand.settle(Vec3::ZERO, 0.0);
    let mut renderer = stand.renderer;
    let player = "models/player/leet/leet.mdl";
    let model = StudioModel::load(&vfs, player).expect("a player");
    let sequence = |name: &str| model.sequences.iter().position(|s| s.label == name);
    let mut seen = 0;
    for gun in GUNS {
        let weapon = format!("models/p_{gun}.mdl");
        let shots: &[&str] = match gun {
            "elite" => &["ref_shoot_dualpistols", "ref_shoot2_dualpistols"],
            "ak47" | "galil" => &["ref_shoot_ak47"],
            "deagle" | "fiveseven" | "glock18" | "p228" | "usp" => &["ref_shoot_onehanded"],
            "m3" | "xm1014" => &["ref_shoot_shotgun"],
            "m249" => &["ref_shoot_m249"],
            "mp5" | "ump45" | "p90" => &["ref_shoot_mp5"],
            "awp" | "scout" | "g3sg1" | "sg550" => &["ref_shoot_rifle"],
            _ => &["ref_shoot_carbine"],
        };
        for shot in shots {
            let mut builder = ViewBuilder::new();
            builder.set_world_context(None, Some(game().expect("a game")));
            let tables = tables(&[player, weapon.as_str()]);
            let mut fx = ClientEffects::default();
            for i in 0..3 {
                let origin = Vec3::new(-150.0 + i as f32 * 4.0, 60.0, -20.0);
                let shooter = VisibleEntity {
                    number: 2,
                    kind: EntityKind::Player,
                    model: CoreModelKind::Studio,
                    modelindex: 2,
                    origin,
                    angles: Vec3::new(0.0, i as f32 * TURN - 90.0, 0.0),
                    frame: 0.0,
                    sequence: sequence(shot).unwrap_or_else(|| panic!("no {shot}")) as u16,
                    rendermode: 0,
                    renderamt: 255,
                    renderfx: 0,
                    rendercolor: [255; 3],
                    local_player: false,
                    studio_lerp: true,
                    latched: Default::default(),
                    state: GoldSrcEntityState {
                        weaponmodel: 3,
                        animtime: 2.0,
                        framerate: 1.0,
                        ..Default::default()
                    },
                };
                let inputs = ViewInputs {
                    now: 2.004 + f64::from(i) / 60.0,
                    frametime: 1.0 / 60.0,
                    traced: true,
                    default_fov: 90.0,
                    ..ViewInputs::default()
                };
                let view = view_of(
                    &mut builder,
                    &tables,
                    &mut fx,
                    None,
                    Some(shooter),
                    0.0,
                    &inputs,
                );
                assert_eq!(view.flashes.len(), 1, "{gun} {shot} in picture {i}");
                renderer.set_model_registry(builder.models().clone());
                // From the side, so that the renderer draws the player.
                let lamps = draw(
                    &mut renderer,
                    &vfs,
                    &view,
                    Vec3::new(-230.0, 0.0, 0.0),
                    20.0,
                );
                let off = lamps[0].distance(view.flashes[0].at);
                let way = lamps[0].distance(origin);
                assert!(off < 1.0, "{gun} {shot} in picture {i}: {off} units away");
                assert!(
                    (15.0..80.0).contains(&way),
                    "{gun} {shot}: {way} from the player"
                );
                seen += 1;
            }
        }
    }
    println!("{seen} pictures of shots");
    assert!(seen >= GUNS.len() * 3, "only {seen}");
}

/// The picture after the first shot of a gun in the hands. The gun looks along +X.
fn own_shot(vfs: Vfs, path: &str, drawn: bool, fov: f32, traced: bool) -> (ViewBuilder, FrameView) {
    let model = StudioModel::load(&vfs, path).expect("a view model");
    let fires = |s: &cs_assets::mdl::MdlSequence| s.events.iter().any(|e| e.event == 5001);
    let sequence = model.sequences.iter().position(fires).expect("a shot");
    let mut builder = ViewBuilder::new();
    builder.set_world_context(None, Some(vfs));
    let tables = tables(&[path]);
    let mut fx = ClientEffects::default();
    let mut picture = |i: u8| {
        let data = GoldSrcClientData {
            health: 100.0,
            weapons: 1 << 31,
            fov,
            viewmodel: 2,
            origin: Vec3::new(-150.0, 0.0, 0.0),
            ..GoldSrcClientData::default()
        };
        let inputs = ViewInputs {
            now: 2.0 + f64::from(i) / 60.0,
            frametime: 1.0 / 60.0,
            draw_viewmodel: drawn,
            traced,
            default_fov: 90.0,
            cl_lw: true,
            predicted_view_anims: if i == 1 {
                vec![(sequence as i32, 0)]
            } else {
                Vec::new()
            },
            ..ViewInputs::default()
        };
        let (data, tables) = (Some(data), &tables);
        view_of(&mut builder, tables, &mut fx, data, None, 0.0, &inputs)
    };
    picture(0);
    picture(1);
    let view = picture(2);
    (builder, view)
}

#[test]
fn a_gun_that_is_not_drawn_lights_from_where_its_barrel_would_be() {
    let _gpu = crate::render::headless_gpu_test_lock();
    let (Some(vfs), Some(renderer)) = (game(), renderer(1)) else {
        return;
    };
    let mut stand = Stand::new(renderer);
    stand.settle(Vec3::ZERO, 0.0);
    for gun in ["awp", "scout", "g3sg1", "sg550", "ak47", "deagle"] {
        let path = format!("models/v_{gun}.mdl");
        let shot =
            |drawn, fov, traced| own_shot(game().expect("a game"), &path, drawn, fov, traced);
        let (_, shown) = shot(true, 90.0, true);
        assert!(shown.viewmodel.is_some());
        let want = shown.flashes[0].at;
        for (drawn, fov) in [(true, 40.0), (true, 10.0), (false, 90.0), (false, 40.0)] {
            if drawn && ["ak47", "deagle"].contains(&gun) {
                continue;
            }
            let (builder, view) = shot(drawn, fov, true);
            assert!(view.viewmodel.is_none(), "{gun} {fov}");
            assert_eq!(view.flashes.len(), 1, "{gun} {fov}");
            stand.renderer.set_model_registry(builder.models().clone());
            let lamps = draw(&mut stand.renderer, &vfs, &view, view.refdef.eye, 0.0);
            let off = lamps[0].distance(want);
            println!("{gun} {fov}: {} from the eye", want - view.refdef.eye);
            assert!(off < 1.0, "{gun} {fov}: {off} units away");
            assert!(shot(drawn, fov, false).1.flashes.is_empty());
        }
    }
}

#[test]
fn a_gun_without_attachments_lights_from_where_its_flash_is() {
    let _gpu = crate::render::headless_gpu_test_lock();
    let (Some(vfs), Some(renderer)) = (game(), renderer(1)) else {
        return;
    };
    let mut stand = Stand::new(renderer);
    stand.settle(Vec3::ZERO, 0.0);
    let path = "models/v_ak47.mdl";
    let bare = || {
        let mut bytes = vfs.read_bytes(path).expect("a gun");
        // `numattachments` of `studiohdr_t`
        bytes[212..216].fill(0);
        Vfs::from_memory([(path.to_string(), bytes)])
    };
    let model = StudioModel::load(&bare(), path).expect("a gun");
    assert!(model.attachments.is_empty());
    let (builder, view) = own_shot(bare(), path, true, 90.0, true);
    stand.renderer.clear_model_caches();
    stand.renderer.set_model_registry(builder.models().clone());
    let lamps = draw(&mut stand.renderer, &bare(), &view, view.refdef.eye, 0.0);
    let from_eye = lamps[0] - view.refdef.eye;
    println!("{from_eye} from the eye");
    // Where `resolve_viewmodel_muzzle_pos` has the flash.
    assert!(lamps[0].distance(view.flashes[0].at) < 1.0);
    assert!(from_eye.x > 20.0 && from_eye.y < -4.0, "{from_eye}");
}

/// The player stands behind a low wall and shoots over it.
#[test]
fn a_shot_over_a_ledge_lights_before_the_ledge() {
    let _gpu = crate::render::headless_gpu_test_lock();
    let (Some(vfs), Some(renderer)) = (game(), renderer(1)) else {
        return;
    };
    let mut stand = Stand::new(renderer);
    let player = "models/player/leet/leet.mdl";
    let model = StudioModel::load(&vfs, player).expect("a player");
    let sequence = |name: &str| model.sequences.iter().position(|s| s.label == name);
    for (shot, ducked) in [("ref_shoot_ak47", false), ("crouch_shoot_ak47", true)] {
        let mut builder = ViewBuilder::new();
        builder.set_world_context(None, Some(game().expect("a game")));
        let tables = tables(&[player, "models/p_ak47.mdl"]);
        let mut fx = ClientEffects::default();
        let origin = Vec3::new(-150.0, 60.0, -20.0);
        let shooter = VisibleEntity {
            number: 2,
            kind: EntityKind::Player,
            model: CoreModelKind::Studio,
            modelindex: 2,
            origin,
            angles: Vec3::new(0.0, -90.0, 0.0),
            frame: 0.0,
            sequence: sequence(shot).unwrap_or_else(|| panic!("no {shot}")) as u16,
            rendermode: 0,
            renderamt: 255,
            renderfx: 0,
            rendercolor: [255; 3],
            local_player: false,
            studio_lerp: true,
            latched: Default::default(),
            state: GoldSrcEntityState {
                weaponmodel: 3,
                animtime: 2.0,
                framerate: 1.0,
                usehull: i32::from(ducked) as _,
                ..Default::default()
            },
        };
        let inputs = ViewInputs {
            now: 2.004,
            frametime: 1.0 / 60.0,
            traced: true,
            default_fov: 90.0,
            ..ViewInputs::default()
        };
        let shooter = Some(shooter);
        let view = view_of(&mut builder, &tables, &mut fx, None, shooter, 0.0, &inputs);
        let flash = view.flashes[0];
        let eye = origin.z + if ducked { 12.0 } else { 17.0 };
        assert_eq!(flash.from.z, eye);
        // The ledge is as high as it can be without being in the way of eye and barrel.
        let top = (flash.at.z.min(eye) - 2.0).floor();
        assert!(
            top > origin.z + 2.0,
            "{shot}: the barrel is at {}",
            flash.at
        );
        let y = f32::midpoint(origin.y, flash.at.y).floor();
        println!("{shot}: barrel {}, ledge {top} high at {y}", flash.at);
        let mut source = MapSource::room([-256.0, -256.0, -64.0], [256.0, 256.0, 128.0]);
        source
            .block(Block::solid(
                [-256.0, y - 2.0, -64.0],
                [256.0, y + 2.0, top],
            ))
            .thing(Thing::at("info_player_start", -100.0, 0.0, -20.0));
        let map = BspMap::parse("ledge", &source.compile(), &Vfs::from_memory([])).expect("a map");
        let hit = |from| {
            let world = WorldCollision::from_bsp(&map);
            world.trace_world(from, flash.at, Hull::Point).fraction < 1.0
        };
        assert!(hit(origin) && !hit(flash.from));
        stand.renderer.load_map(&map, &sky());
        stand.settle(Vec3::ZERO, 0.0);
        let renderer = &mut stand.renderer;
        renderer.set_model_registry(builder.models().clone());
        let lamps = draw(renderer, &vfs, &view, Vec3::new(-230.0, 0.0, 0.0), 20.0);
        assert!(lamps[0].distance(flash.at) < 1.0, "{shot}: {}", lamps[0]);
    }
}

/// On roofs, on slopes and under the open sky of real maps: what a barrel sees from near gets
/// brighter.
#[test]
fn every_shot_lights_what_is_near_its_barrel() {
    const NEAR: f32 = 100.0;
    let _gpu = crate::render::headless_gpu_test_lock();
    let Some(vfs) = game() else {
        return;
    };
    let Ok(mut renderer) = Renderer::new_headless(W, H) else {
        return;
    };
    if !renderer.can_trace_light() {
        return;
    }
    renderer.set_traced_light(4);
    renderer.wait_for_traced_light(true);
    let (mut slopes, mut open, mut places) = (0, 0, 0);
    let mut faint = Vec::new();
    for name in ["cs_assault", "de_dust2", "de_aztec", "cs_backalley"] {
        let map = BspMap::load(&vfs, name).expect("a map");
        let world = WorldCollision::from_bsp(&map);
        renderer.load_map(&map, &SkyboxTextures::load(&vfs, &map.skyname));
        let (mins, maxs) = world.model_bounds(0).expect("the world");
        let (mut here, mut sloped, mut at) = (0, 0, 0u32);
        while here < 24 && at < 60_000 {
            at += 1;
            // Places all over the map, the same in every run.
            let part = |base: f32| (at as f32 * base).fract();
            let from =
                mins + (maxs - mins) * Vec3::new(part(0.754_88), part(0.569_84), part(0.430_16));
            if world.point_contents(from, Hull::Point) != CONTENTS_EMPTY {
                continue;
            }
            let floor = world.trace_world(from, from - Vec3::Z * 4000.0, Hull::Point);
            let up = floor.plane_normal.z;
            let slope = up < 0.99;
            // Half of them on slopes.
            if floor.fraction >= 1.0 || up < 0.7 || (!slope && here - sloped >= 12) {
                continue;
            }
            let eye = floor.end_pos + Vec3::Z * 60.0;
            let yaw = part(0.324_72) * 360.0;
            let (forward, right, _) = angle_vectors(Vec3::new(20.0, yaw, 0.0));
            let barrel = eye + forward * 28.0 + right * 6.0 - Vec3::Z * 8.0;
            let clear = |a: Vec3, b: Vec3| world.trace_world(a, b, Hull::Point).fraction >= 1.0;
            if world.point_contents(eye, Hull::Point) != CONTENTS_EMPTY || !clear(eye, barrel) {
                continue;
            }
            let camera = Camera {
                position: eye,
                yaw_deg: yaw,
                pitch_deg: 20.0,
                roll_deg: 0.0,
            };
            let settings = RenderSettings::default();
            let back =
                (camera.proj_matrix(W as f32, H as f32, settings.fov_deg, settings.aspect_mode)
                    * camera.view_matrix())
                .inverse();
            let mut seen = Vec::new();
            for (x, y) in (4..H)
                .step_by(8)
                .flat_map(|y| (4..W).step_by(8).map(move |x| (x, y)))
            {
                let (u, v) = (
                    x as f32 / W as f32 * 2.0 - 1.0,
                    1.0 - y as f32 / H as f32 * 2.0,
                );
                let way = (back.project_point3(Vec3::new(u, v, 0.5)) - eye).normalize();
                let hit = world.trace_world(eye, eye + way * 300.0, Hull::Point);
                let p = hit.end_pos + hit.plane_normal;
                let to = barrel - p;
                if hit.fraction < 1.0
                    && to.length() < NEAR
                    && to.normalize().dot(hit.plane_normal) > 0.4
                    && world.point_contents(p, Hull::Point) == CONTENTS_EMPTY
                    && clear(p, barrel)
                {
                    seen.push((y * W + x) as usize);
                }
            }
            if seen.len() < 6 {
                continue;
            }
            let shot = GunFlash {
                gun: (u16::MAX, 0),
                scale: 0.2,
                ..flash(barrel, eye)[0]
            };
            let mut light = |flashes: &[GunFlash]| {
                let scene = SceneDynamicData {
                    vfs: Some(&vfs),
                    flashes,
                    ..SceneDynamicData::default()
                };
                renderer
                    .render_frame(
                        &camera,
                        &settings,
                        &scene,
                        Default::default(),
                        &[],
                        1.0,
                        None,
                    )
                    .expect("a picture");
                let rgba = renderer.readback_offscreen_rgba().expect("pixels").2;
                let pixels = rgba.as_chunks::<4>().0;
                let sum = |&i: &usize| pixels[i][..3].iter().map(|&c| f32::from(c)).sum::<f32>();
                seen.iter().map(|i| sum(i) / 3.0).sum::<f32>() / seen.len() as f32
            };
            let before = (0..12).fold(0.0, |_, _| light(&[]));
            let more = light(&[shot]) - before;
            let sky = super::sun::sees_sky(&map, eye, eye + Vec3::Z * 8192.0);
            (here, places) = (here + 1, places + 1);
            (sloped, slopes) = (sloped + i32::from(slope), slopes + i32::from(slope));
            open += i32::from(sky);
            eprintln!(
                "{name} {eye:.0} yaw {yaw:.0} slope {slope} sky {sky}: {before:.0} +{more:.1}"
            );
            if more < 2.0 {
                faint.push(format!("{name} {eye} yaw {yaw}: {before} +{more}"));
            }
        }
    }
    eprintln!("{places} places, {slopes} on slopes, {open} under the sky");
    assert!(places > 60 && slopes > 15 && open > 15);
    assert!(faint.is_empty(), "{faint:#?}");
}
