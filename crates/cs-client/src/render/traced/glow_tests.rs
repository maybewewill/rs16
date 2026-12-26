//! The light of everything that glows and is no shot: it comes from where the thing is drawn, has
//! its colour, is gone with it and stays on its side of a wall.
//!
//! Skipped (with a note) when the machine has no GPU adapter or no game.

use cs_clientcore::VisibleEntity;
use cs_clientcore::entities::ef;
use cs_clientcore::tempents::DynamicLight;
use cs_clientcore::{ClientEffects, EntityKind, ModelKind as CoreModelKind, SoundStart};
use cs_proto48::delta::GoldSrcEntityState;
use glam::Vec3;

use super::shot_tests::{Stand, game, renderer, tables, view_of};
use crate::render::SceneDynamicData;
use crate::render::fx_renderer::{FxBeam, FxTex};
use crate::render::lighting::DLightPool;
use crate::render::scene::{
    EntRenderMode, Glow, GlowShape, ModelHandle, ModelRegistry, RenderEntity, SceneFrame,
    ViewBasis, fx_blend,
};
use crate::view::{FIRST_TEMPENT, ViewBuilder, ViewInputs, flashlight};

const HERE: Vec3 = Vec3::new(-150.0, 0.0, 0.0);
const THERE: Vec3 = Vec3::new(150.0, 0.0, 0.0);

/// Shows a scene to an eye in the same room and to one behind the wall.
fn check(stand: &mut Stand, name: &str, color: Vec3, scene: &SceneDynamicData<'_>) {
    let none = SceneDynamicData::default();
    let dark = stand.settle(HERE, 0.0);
    // What is drawn itself adds to this picture and not to the light alone.
    let lit = stand.picture_of(HERE, 0.0, scene);
    let after = stand.picture_of(HERE, 0.0, &none);
    let more = lit - dark;
    println!("{name}: {dark} {more} {}", after - dark);
    assert!(more.dot(color) > 1.0, "{name}: no light, {more}");
    for (a, b) in [(0, 1), (1, 2), (0, 2)] {
        if color[a] > color[b] * 2.0 {
            assert!(more[a] > more[b] * 1.2, "{name}: not its colour, {more}");
        } else if color[b] > color[a] * 2.0 {
            assert!(more[b] > more[a] * 1.2, "{name}: not its colour, {more}");
        }
    }
    assert!(
        (after - dark).abs().max_element() < 1.0,
        "{name}: it stays, {dark} and {after}"
    );
    let dark = stand.settle(THERE, 180.0);
    let behind = stand.picture_of(THERE, 180.0, scene);
    assert!(
        (behind - dark).abs().max_element() < 0.7,
        "{name}: it shines through the wall, {dark} and {behind}"
    );
}

#[test]
fn each_shape_of_light_lights_its_own_room() {
    let _gpu = crate::render::headless_gpu_test_lock();
    let at = Vec3::new(-60.0, 40.0, -20.0);
    let point = |power| Glow::point(at, 3.0, power);
    let red = Vec3::new(20_000.0, 1000.0, 1000.0);
    let blue = Vec3::new(red.z, red.y, red.x);
    let glows = [
        ("point", red, point(red)),
        (
            "line",
            red,
            Glow {
                shape: GlowShape::Line(at - Vec3::Y * 150.0),
                ..point(red)
            },
        ),
        (
            "ring",
            blue,
            Glow {
                shape: GlowShape::Ring(30.0),
                ..point(blue)
            },
        ),
        (
            "flashlight",
            Vec3::ONE,
            flashlight(HERE + Vec3::Z * 20.0, Vec3::X, Vec3::ZERO, false),
        ),
    ];
    for level in 1..=4 {
        let Some(renderer) = renderer(level) else {
            return;
        };
        let mut stand = Stand::new(renderer);
        for (name, color, glow) in &glows {
            let scene = SceneDynamicData {
                glows: std::slice::from_ref(glow),
                ..SceneDynamicData::default()
            };
            check(
                &mut stand,
                &format!("level {level}, {name}"),
                color.normalize(),
                &scene,
            );
        }
        // Light of the engine and of plugins (`TE_DLIGHT`).
        let mut lights = DLightPool::default();
        lights.add_light(DynamicLight {
            key: 0,
            entity_light: false,
            origin: at,
            radius: 200.0,
            color: [0, 255, 0],
            die: f64::MAX,
            decay: 0.0,
        });
        let scene = SceneDynamicData {
            lights: lights.pack_uniform(HERE),
            ..SceneDynamicData::default()
        };
        check(
            &mut stand,
            &format!("level {level}, plugin light"),
            Vec3::Y,
            &scene,
        );
        // The flashlight takes the place of the light the engine has for it.
        let torch = [flashlight(HERE, -Vec3::X, at, true)];
        let dark = stand.settle(HERE, 0.0);
        let scene = SceneDynamicData {
            glows: &torch,
            ..scene
        };
        let lit = stand.picture_of(HERE, 0.0, &scene);
        let green = (lit - dark).y - (lit - dark).x;
        assert!(green < 1.0, "level {level}: two lights for a flashlight");
    }
}

#[test]
fn sprites_and_beams_light_from_where_they_are_drawn() {
    let _gpu = crate::render::headless_gpu_test_lock();
    let Some(vfs) = game() else {
        return;
    };
    // Number 0 is no model.
    let names = [
        "",
        "sprites/fexplo.spr",
        "sprites/ledglow.spr",
        "sprites/laserbeam.spr",
        "sprites/smokepuff.spr",
    ]
    .map(String::from);
    let at = Vec3::new(-40.0, 20.0, -20.0);
    let sprite = |model: u16, mode, scale| {
        let mut e = RenderEntity::new(FIRST_TEMPENT, ModelHandle(model), at);
        e.rendermode = mode;
        e.scale = scale;
        e.renderamt = 255;
        e.frame = if model == 1 { 6.0 } else { 0.0 };
        e
    };
    let beam = |tex, end: Vec3, width| FxBeam {
        tex,
        ..FxBeam::flat(at, at + end, width, [1.0, 0.6, 0.07, 1.0], true)
    };
    let red = Vec3::X;
    let gold = Vec3::new(1.0, 0.4, 0.1).normalize();
    for level in [2, 4] {
        let Some(renderer) = renderer(level) else {
            return;
        };
        let mut stand = Stand::new(renderer);
        stand
            .renderer
            .set_model_registry(ModelRegistry::from_precache(&names));
        let sprites = [
            (
                "explosion",
                gold,
                sprite(1, EntRenderMode::TransAdd, 1.0),
                true,
            ),
            (
                "lamp of a bomb",
                red,
                sprite(2, EntRenderMode::Glow, 0.3),
                true,
            ),
            (
                "smoke",
                red,
                sprite(4, EntRenderMode::TransAlpha, 1.0),
                false,
            ),
        ];
        for (name, color, e, gives) in sprites {
            let none = SceneDynamicData {
                vfs: Some(&vfs),
                ..SceneDynamicData::default()
            };
            let show = |entities| SceneFrame {
                entities,
                time: 1.0,
                view: ViewBasis::from_angles(HERE, Vec3::ZERO),
                shadows: Vec::new(),
                quads: Vec::new(),
            };
            stand.settle(HERE, 0.0);
            stand.renderer.set_entity_scene(Some(show(vec![e.clone()])));
            let _ = stand.picture_of(HERE, 0.0, &none);
            let lamps = stand.renderer.traced_lamps().to_vec();
            println!("level {level}, {name}: {lamps:?}");
            assert_eq!(lamps.len(), usize::from(gives), "{name}");
            assert!(
                lamps.iter().all(|l| l.distance(at) < 12.0),
                "{name}: {lamps:?}"
            );
            // Behind the eye it is not drawn and still lights what the eye sees.
            let mut behind = e;
            behind.origin = HERE - Vec3::X * 60.0;
            stand.renderer.set_entity_scene(None);
            let dark = stand.settle(HERE, 0.0);
            stand.renderer.set_entity_scene(Some(show(vec![behind])));
            let more = stand.picture_of(HERE, 0.0, &none) - dark;
            println!("level {level}, {name} behind the eye: {more}");
            assert_eq!(more.dot(color) > 0.3, gives, "{name}: {more}");
            stand.renderer.set_entity_scene(None);
        }
        let beams = [
            ("laser", beam(FxTex::Model(3), Vec3::Y * 80.0, 3.0)),
            ("tracer", beam(FxTex::Dot, Vec3::Y * 80.0, 1.0)),
            ("spark", beam(FxTex::Dot, Vec3::Y * 4.0, 1.0)),
        ];
        for (name, beam) in beams {
            let scene = SceneDynamicData {
                vfs: Some(&vfs),
                beams: std::slice::from_ref(&beam),
                ..SceneDynamicData::default()
            };
            let dark = stand.settle(HERE, 0.0);
            let more = stand.picture_of(HERE, 0.0, &scene) - dark;
            let lamps = stand.renderer.traced_lamps().to_vec();
            println!("level {level}, {name}: {more} {lamps:?}");
            assert!(more.dot(gold) > 0.05, "{name}: no light, {more}");
            assert_eq!(lamps.len(), if name == "spark" { 1 } else { 9 }, "{name}");
            let far = |l: &Vec3| (l.x - at.x).abs() + (l.z - at.z).abs();
            assert!(lamps.iter().all(|l| far(l) < 1.0), "{name}: {lamps:?}");
        }
    }
}

#[test]
fn a_sprite_that_strobes_gives_light_only_while_it_is_drawn() {
    let _gpu = crate::render::headless_gpu_test_lock();
    let (Some(vfs), Some(renderer)) = (game(), renderer(1)) else {
        return;
    };
    let mut stand = Stand::new(renderer);
    let names = ["", "sprites/ledglow.spr"].map(String::from);
    let models = ModelRegistry::from_precache(&names);
    stand.renderer.set_model_registry(models);
    let none = SceneDynamicData {
        vfs: Some(&vfs),
        ..SceneDynamicData::default()
    };
    let view = ViewBasis::from_angles(HERE, Vec3::ZERO);
    for mode in [EntRenderMode::Glow, EntRenderMode::TransAdd] {
        let (mut on, mut off) = (0, 0);
        // `kRenderFxStrobeSlow`, `kRenderFxStrobeFaster`, `kRenderFxFlickerFast`
        for fx in [9, 11, 13] {
            let mut e =
                RenderEntity::new(FIRST_TEMPENT, ModelHandle(1), Vec3::new(-40.0, 20.0, -20.0));
            e.rendermode = mode;
            e.renderamt = 255;
            e.renderfx = fx;
            for i in 0..20 {
                let time = 1.0 + i as f32 * 0.13;
                let drawn = fx_blend(&e, time, &view) > 0;
                stand.renderer.set_entity_scene(Some(SceneFrame {
                    entities: vec![e.clone()],
                    time,
                    view,
                    shadows: Vec::new(),
                    quads: Vec::new(),
                }));
                let _ = stand.picture_of(HERE, 0.0, &none);
                let lamps = stand.renderer.traced_lamps().len();
                assert_eq!(lamps, usize::from(drawn), "{mode:?} {fx} at {time}");
                on += usize::from(drawn);
                off += usize::from(!drawn);
            }
        }
        assert!(on > 10 && off > 10, "{on} and {off}");
    }
}

#[test]
fn what_players_and_plugins_do_gives_light_where_it_is() {
    let Some(vfs) = game() else {
        return;
    };
    let player = "models/player/leet/leet.mdl";
    let mut builder = ViewBuilder::new();
    builder.set_world_context(None, Some(vfs));
    let tables = tables(&[player]);
    let mut fx = ClientEffects::default();
    let origin = Vec3::new(-150.0, 60.0, -20.0);
    let mut view_at = |builder: &mut ViewBuilder, now: f64, effects: u32, shell: bool| {
        let shooter = VisibleEntity {
            number: 2,
            kind: EntityKind::Player,
            model: CoreModelKind::Studio,
            modelindex: 2,
            origin,
            // A third of the look to 30 degrees below, as the server sends it.
            angles: Vec3::new(-10.0, 90.0, 0.0),
            frame: 0.0,
            sequence: 0,
            rendermode: 0,
            renderamt: 255,
            renderfx: if shell { 19 } else { 0 },
            rendercolor: if shell { [0, 255, 0] } else { [255; 3] },
            local_player: false,
            studio_lerp: true,
            latched: Default::default(),
            state: GoldSrcEntityState {
                effects: effects as _,
                framerate: 1.0,
                ..Default::default()
            },
        };
        let inputs = ViewInputs {
            now,
            frametime: 1.0 / 60.0,
            traced: true,
            default_fov: 90.0,
            ..ViewInputs::default()
        };
        view_of(builder, &tables, &mut fx, None, Some(shooter), 0.0, &inputs).glows
    };
    assert!(view_at(&mut builder, 2.0, 0, false).is_empty());

    let glows = view_at(&mut builder, 2.1, ef::DIMLIGHT as _, false);
    assert_eq!(glows.len(), 1);
    let GlowShape::Cone(way, _) = glows[0].shape else {
        panic!("no cone: {glows:?}");
    };
    // Down the way the player looks, from before the face.
    let look = Vec3::new(0.0, 30f32.to_radians().cos(), -0.5);
    assert!(way.distance(look) < 0.01, "{way}");
    assert!(glows[0].at.distance(origin + Vec3::Z * 17.0) < 16.0);
    assert_eq!(glows[0].instead, Some(origin));

    let glows = view_at(&mut builder, 2.2, 0, true);
    assert_eq!(glows.len(), 1);
    assert!(matches!(glows[0].shape, GlowShape::Line(_)));
    assert!(glows[0].power.y > 100.0 && glows[0].power.x == 0.0);

    let at = Vec3::new(10.0, 20.0, 30.0);
    let mut bang = SoundStart::by_name("weapons/flashbang-1.wav", 0, 1, at, 1.0, 1.0, 100);
    builder.hear(&bang, 2.3);
    bang.name = Some("weapons/he_bounce-1.wav".into());
    builder.hear(&bang, 2.3);
    let first = view_at(&mut builder, 2.31, 0, false);
    assert_eq!(first.len(), 1);
    assert!(first[0].at.distance(at) < 3.0);
    let later = view_at(&mut builder, 2.4, 0, false);
    assert!(later[0].power.x < first[0].power.x * 0.5);
    assert!(view_at(&mut builder, 2.5, 0, false).is_empty());
}
