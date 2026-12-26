//! One small map for each kind of map people play, and for the odd ones a server has to survive.
//! The names have the prefix real maps of that kind have.

use glam::Vec3;

use super::compiler::{Block, Fill, MapSource, Thing};

/// Half a standing player and a little air: what a spawn point has under it.
const STAND: f32 = 37.0;
const CT: &str = "info_player_start";
const T: &str = "info_player_deathmatch";

/// A map of our own, with the name it is mounted under.
#[derive(Debug, Clone)]
pub struct TestMap {
    pub name: &'static str,
    pub source: MapSource,
}

type Maker = fn() -> MapSource;

/// Every map of this module.
pub fn all() -> Vec<TestMap> {
    let maps: [(&'static str, Maker); 20] = [
        ("kz_tower", kz_tower),
        ("surf_ramps", surf_ramps),
        ("bhop_blocks", bhop_blocks),
        ("deathrun_traps", deathrun_traps),
        ("aim_crates", aim_crates),
        ("fy_racks", fy_racks),
        ("35hp_box", knives_35hp),
        ("hns_yard", hns_yard),
        ("jail_cells", jail_cells),
        ("zm_barricades", zm_barricades),
        ("awp_edge", huge),
        ("de_dark", dark),
        ("de_lamps", many_lamps),
        ("de_oddlight", odd_light),
        ("de_oneteam", one_team),
        ("de_crowd", crowd),
        ("de_fourbombs", four_bombs),
        ("de_train2", train_and_car),
        ("de_nowad", no_wad),
        ("de_voices", voices),
    ];
    maps.into_iter()
        .map(|(name, make)| TestMap {
            name,
            source: make(),
        })
        .collect()
}

/// `count` spawn points in rows of eight along x, from `at` on.
fn spawns(map: &mut MapSource, class: &str, count: usize, at: Vec3, yaw: i32) {
    for n in 0..count {
        let x = at.x + (n % 8) as f32 * 64.0;
        let y = at.y + (n / 8) as f32 * 64.0;
        map.thing(Thing::at(class, x, y, at.z + STAND).key("angles", format!("0 {yaw} 0")));
    }
}

/// A button that is pressed with the use key and comes back.
fn button(target: &str, mins: impl Into<Vec3>, maxs: impl Into<Vec3>) -> Thing {
    Thing::new("func_button")
        .key("target", target)
        .key("spawnflags", 1)
        .key("wait", 1)
        .block(Block::solid(mins, maxs).texture("button"))
}

/// A tower to climb: steps of 44 units around a shaft, every tenth a ladder of 160; water at
/// the bottom; a button at the first step starts the clock and one at the top stops it.
pub fn kz_tower() -> MapSource {
    let mut map = MapSource::room((-512.0, -512.0, 0.0), (512.0, 512.0, 3000.0));
    map.block(Block::new(
        (-512.0, -512.0, 0.0),
        (512.0, 512.0, 96.0),
        Fill::Water,
    ));
    // The deck where everybody starts, in the middle of the ring of steps.
    map.block(Block::solid((-224.0, -224.0, 0.0), (224.0, 224.0, 112.0)));
    spawns(&mut map, CT, 6, Vec3::new(-190.0, -100.0, 112.0), 0);
    spawns(&mut map, T, 6, Vec3::new(-190.0, 100.0, 112.0), 0);

    let ring: Vec<(f32, f32)> = (0..16)
        .map(|n| {
            let along = (n % 4) as f32 * 160.0 - 320.0;
            match n / 4 {
                0 => (along, -320.0),
                1 => (320.0, along),
                2 => (-along, 320.0),
                _ => (-320.0, -along),
            }
        })
        .collect();
    let mut top = 112.0;
    for step in 0..50 {
        let (x, y) = ring[step % ring.len()];
        let ladder = step % 10 == 9;
        let below = top;
        top += if ladder { 160.0 } else { 44.0 };
        let bottom = if ladder { below } else { top - 16.0 };
        map.block(
            Block::solid((x - 48.0, y - 48.0, bottom), (x + 48.0, y + 48.0, top)).texture("step"),
        );
        if ladder {
            // On the side of the shaft, so that it is reached from the step before.
            let (from, to) = if x.abs() > y.abs() {
                let face = x - 48.0 * x.signum();
                (
                    Vec3::new(face - 4.0, y - 16.0, below),
                    Vec3::new(face + 4.0, y + 16.0, top),
                )
            } else {
                let face = y - 48.0 * y.signum();
                (
                    Vec3::new(x - 16.0, face - 4.0, below),
                    Vec3::new(x + 16.0, face + 4.0, top),
                )
            };
            map.thing(Thing::new("func_ladder").volume(from, to));
        }
        let post = |target| {
            let at = (x - 8.0, y + 32.0, top);
            button(target, at, (x + 8.0, y + 40.0, top + 40.0))
        };
        match step {
            0 => map.thing(post("counter_start")),
            49 => map.thing(post("counter_off")),
            _ => &mut map,
        };
    }
    map
}

/// Two ramps too steep to stand on, one after the other; who falls is brought back to the start.
pub fn surf_ramps() -> MapSource {
    let mut map = MapSource::room((-1024.0, -3072.0, 0.0), (1024.0, 3072.0, 2048.0));
    map.block(Block::solid(
        (-256.0, -3072.0, 1400.0),
        (256.0, -2700.0, 1432.0),
    ));
    map.block(Block::solid(
        (-512.0, 2700.0, 600.0),
        (512.0, 3072.0, 632.0),
    ));
    let mut ramp = |x: f32, y: (f32, f32), ridge: f32| {
        map.block(
            Block::solid((x - 256.0, y.0, ridge - 512.0), (x + 256.0, y.1, ridge))
                .cut((2.0, 0.0, 1.0), (x, 0.0, ridge))
                .cut((-2.0, 0.0, 1.0), (x, 0.0, ridge))
                .texture("ramp"),
        );
    };
    ramp(0.0, (-2600.0, -200.0), 1400.0);
    ramp(256.0, (0.0, 2600.0), 1150.0);
    spawns(&mut map, CT, 4, Vec3::new(-220.0, -3000.0, 1432.0), 90);
    spawns(&mut map, T, 4, Vec3::new(-220.0, -2900.0, 1432.0), 90);
    map.thing(
        Thing::new("trigger_push")
            .key("angles", "0 90 0")
            .key("speed", 400)
            .volume((-64.0, -2740.0, 1432.0), (64.0, -2700.0, 1500.0)),
    );
    map.thing(
        Thing::at("info_teleport_destination", 0.0, -2850.0, 1470.0)
            .key("targetname", "start")
            .key("angles", "0 90 0"),
    );
    map.thing(
        Thing::new("trigger_teleport")
            .key("target", "start")
            .volume((-1024.0, -3072.0, 0.0), (1024.0, 3072.0, 64.0)),
    );
    map
}

/// Blocks that hold a player for a moment only: doors that sink when they are touched, and doors
/// a trigger above them opens a little later. Below them a teleport back to the start.
pub fn bhop_blocks() -> MapSource {
    let mut map = MapSource::room((-256.0, -256.0, 0.0), (256.0, 3200.0, 640.0));
    map.block(Block::solid((-256.0, -256.0, 0.0), (256.0, 128.0, 256.0)));
    map.block(Block::solid((-256.0, 2944.0, 0.0), (256.0, 3200.0, 256.0)));
    spawns(&mut map, CT, 6, Vec3::new(-200.0, -200.0, 256.0), 90);
    spawns(&mut map, T, 6, Vec3::new(-200.0, -100.0, 256.0), 90);
    map.thing(
        Thing::at("info_teleport_destination", 0.0, 0.0, 256.0 + STAND)
            .key("targetname", "start")
            .key("angles", "0 90 0"),
    );
    map.thing(
        Thing::new("trigger_teleport")
            .key("target", "start")
            .volume((-256.0, 128.0, 0.0), (256.0, 2944.0, 64.0)),
    );
    for n in 0..16 {
        let y = 208.0 + n as f32 * 176.0;
        let block = Block::solid((-40.0, y - 40.0, 240.0), (40.0, y + 40.0, 256.0));
        let door = Thing::new("func_door")
            .key("angles", "90 0 0")
            .key("speed", 200)
            .key("lip", -48)
            .key("wait", 1)
            .block(block.texture("bhop"));
        if n % 2 == 0 {
            map.thing(door);
            continue;
        }
        let name = format!("block{n}");
        map.thing(door.key("targetname", &name));
        map.thing(
            Thing::new("trigger_multiple")
                .key("target", &name)
                .key("delay", 0.1)
                .key("wait", 0.5)
                .volume((-40.0, y - 40.0, 256.0), (40.0, y + 40.0, 260.0)),
        );
    }
    map
}

/// A run with five traps; the terrorists work them with buttons from a gallery beside it.
pub fn deathrun_traps() -> MapSource {
    let mut map = MapSource::room((-256.0, 0.0, -256.0), (640.0, 3000.0, 512.0));
    let floor = |y: (f32, f32)| Block::solid((-256.0, y.0, -64.0), (256.0, y.1, 0.0));
    for y in [(0.0, 700.0), (900.0, 1700.0), (1900.0, 3000.0)] {
        map.block(floor(y));
    }
    // The gallery, behind glass.
    map.block(Block::solid((272.0, 0.0, -256.0), (640.0, 3000.0, 0.0)));
    map.block(Block::solid((256.0, 0.0, -256.0), (272.0, 3000.0, 32.0)));
    map.thing(
        Thing::new("func_wall")
            .key("rendermode", 2)
            .key("renderamt", 80)
            .block(Block::solid((256.0, 0.0, 32.0), (272.0, 3000.0, 256.0)).texture("glass")),
    );
    spawns(&mut map, CT, 16, Vec3::new(-224.0, 64.0, 0.0), 90);
    spawns(&mut map, T, 4, Vec3::new(400.0, 64.0, 0.0), 90);
    for (n, y) in [800.0, 1200.0, 1800.0, 2200.0, 2600.0].iter().enumerate() {
        let at = (300.0, y - 8.0, 0.0);
        map.thing(button(&format!("trap{n}"), at, (316.0, y + 8.0, 48.0)));
    }
    map.thing(
        Thing::new("func_door")
            .key("targetname", "trap0")
            .key("angles", "90 0 0")
            .key("speed", 400)
            .key("wait", 3)
            .key("lip", -100)
            .block(floor((700.0, 900.0))),
    );
    map.thing(
        Thing::new("trigger_hurt")
            .key("targetname", "trap1")
            .key("spawnflags", 2)
            .key("dmg", 200)
            .volume((-256.0, 1150.0, 0.0), (256.0, 1250.0, 96.0)),
    );
    map.thing(
        Thing::new("func_breakable")
            .key("targetname", "trap2")
            .key("material", 0)
            .key("spawnflags", 1)
            .block(floor((1700.0, 1900.0)).texture("glass")),
    );
    map.thing(
        Thing::new("func_rotating")
            .key("targetname", "trap3")
            .key("speed", 200)
            .key("dmg", 100)
            .turns_around(0.0, 2200.0, 40.0)
            .block(Block::solid((-240.0, 2190.0, 32.0), (240.0, 2210.0, 48.0))),
    );
    map.thing(
        Thing::new("multi_manager")
            .key("targetname", "trap4")
            .key("wall4", 0)
            .key("boom4", 0.5)
            .key("wall4#1", 3),
    );
    map.thing(
        Thing::new("func_wall_toggle")
            .key("targetname", "wall4")
            .key("spawnflags", 1)
            .block(Block::solid((-256.0, 2590.0, 0.0), (256.0, 2610.0, 128.0))),
    );
    map.thing(
        Thing::at("env_explosion", 0.0, 2560.0, 32.0)
            .key("targetname", "boom4")
            .key("iMagnitude", 120)
            .key("spawnflags", 2),
    );
    map.thing(
        Thing::new("trigger_hurt")
            .key("dmg", 500)
            .volume((-256.0, 0.0, -256.0), (256.0, 3000.0, -200.0)),
    );
    map
}

/// Two sides, a few crates, nothing to do but shoot: weapons come with the spawn.
pub fn aim_crates() -> MapSource {
    let mut map = MapSource::room((-512.0, -1024.0, 0.0), (512.0, 1024.0, 512.0));
    for (x, y) in [
        (0.0, 0.0),
        (-300.0, 300.0),
        (300.0, -300.0),
        (0.0, 600.0),
        (0.0, -600.0),
    ] {
        map.block(
            Block::solid((x - 48.0, y - 48.0, 0.0), (x + 48.0, y + 48.0, 96.0)).texture("crate"),
        );
    }
    spawns(&mut map, CT, 16, Vec3::new(-224.0, -960.0, 0.0), 90);
    spawns(&mut map, T, 16, Vec3::new(-224.0, 896.0, 0.0), 270);
    map.thing(Thing::at("info_map_parameters", 0.0, 0.0, 200.0).key("buying", 3));
    map.thing(
        Thing::at("game_player_equip", 0.0, 0.0, 220.0)
            .key("weapon_knife", 1)
            .key("weapon_deagle", 1)
            .key("ammo_50ae", 5),
    );
    map
}

/// Weapons on the ground, one rack of each kind.
pub fn fy_racks() -> MapSource {
    let mut map = MapSource::room((-768.0, -768.0, 0.0), (768.0, 768.0, 384.0));
    spawns(&mut map, CT, 16, Vec3::new(-224.0, -704.0, 0.0), 90);
    spawns(&mut map, T, 16, Vec3::new(-224.0, 640.0, 0.0), 270);
    map.thing(Thing::at("info_map_parameters", 0.0, 0.0, 200.0).key("buying", 3));
    for item in 0..19 {
        let x = (item % 7) as f32 * 160.0 - 480.0;
        let y = (item / 7) as f32 * 160.0 - 160.0;
        map.thing(
            Thing::at("armoury_entity", x, y, 24.0)
                .key("item", item)
                .key("count", 5),
        );
    }
    map
}

/// Knives and 35 health: everything is taken away at the spawn, and 65 health with it.
pub fn knives_35hp() -> MapSource {
    let mut map = MapSource::room((-512.0, -512.0, 0.0), (512.0, 512.0, 256.0));
    for (class, y, yaw) in [(CT, -448.0, 90), (T, 448.0, 270)] {
        spawns(&mut map, class, 8, Vec3::new(-224.0, y, 0.0), yaw);
        for n in 0..8 {
            // One for each place, so that everybody is hurt once.
            let x = n as f32 * 64.0 - 224.0;
            map.thing(
                Thing::new("trigger_multiple")
                    .key("target", "take_health")
                    .key("wait", 600)
                    .volume((x - 8.0, y - 8.0, 8.0), (x + 8.0, y + 8.0, 24.0)),
            );
        }
    }
    map.thing(
        Thing::at("game_player_hurt", 0.0, 0.0, 100.0)
            .key("targetname", "take_health")
            .key("dmg", 65),
    );
    map.thing(Thing::at("player_weaponstrip", 0.0, 0.0, 110.0).key("targetname", "strip"));
    map.thing(Thing::at("game_player_equip", 0.0, 0.0, 120.0).key("weapon_knife", 1));
    map.thing(Thing::at("info_map_parameters", 0.0, 0.0, 130.0).key("buying", 3));
    map
}

/// Places to hide: a wall with a ladder, a window to break, crates to climb.
pub fn hns_yard() -> MapSource {
    let mut map = MapSource::room((-768.0, -768.0, 0.0), (768.0, 768.0, 512.0));
    map.block(Block::solid((-256.0, 200.0, 0.0), (256.0, 232.0, 256.0)));
    map.thing(Thing::new("func_ladder").volume((-16.0, 192.0, 0.0), (16.0, 200.0, 256.0)));
    map.block(Block::solid((-256.0, 232.0, 224.0), (256.0, 480.0, 256.0)));
    for (n, height) in [48.0, 96.0, 144.0].into_iter().enumerate() {
        let x = 400.0 + n as f32 * 80.0;
        map.block(Block::solid((x, -80.0, 0.0), (x + 80.0, 0.0, height)).texture("crate"));
    }
    map.thing(
        Thing::new("func_breakable")
            .key("material", 0)
            .key("health", 20)
            .block(Block::solid((-256.0, 460.0, 0.0), (256.0, 468.0, 224.0)).texture("glass")),
    );
    spawns(&mut map, CT, 8, Vec3::new(-224.0, -700.0, 0.0), 90);
    spawns(&mut map, T, 8, Vec3::new(-224.0, -200.0, 0.0), 90);
    map
}

/// Four cells; one button of the guards opens all of them.
pub fn jail_cells() -> MapSource {
    let mut map = MapSource::room((-512.0, -512.0, 0.0), (512.0, 512.0, 256.0));
    map.block(Block::solid((-512.0, 200.0, 128.0), (512.0, 216.0, 256.0)));
    for n in 0..5 {
        let x = n as f32 * 256.0 - 512.0;
        let (from, to) = ((x - 8.0).max(-512.0), (x + 8.0).min(512.0));
        map.block(Block::solid((from, 216.0, 0.0), (to, 512.0, 256.0)));
    }
    for n in 0..4 {
        let x = n as f32 * 256.0 - 504.0;
        map.block(Block::solid((x, 200.0, 0.0), (x + 88.0, 216.0, 128.0)));
        map.block(Block::solid(
            (x + 152.0, 200.0, 0.0),
            (x + 240.0, 216.0, 128.0),
        ));
        map.thing(
            Thing::new("func_door")
                .key("targetname", "cells")
                .key("angles", "-90 0 0")
                .key("speed", 200)
                .key("wait", -1)
                .key("lip", 8)
                .block(
                    Block::solid((x + 88.0, 204.0, 0.0), (x + 152.0, 212.0, 128.0)).texture("bars"),
                ),
        );
        for m in 0..2 {
            let at = Vec3::new(x + 80.0 + m as f32 * 72.0, 400.0, 0.0);
            spawns(&mut map, T, 1, at, 270);
        }
    }
    spawns(&mut map, CT, 4, Vec3::new(-224.0, -448.0, 0.0), 90);
    map.thing(button("cells", (-8.0, -300.0, 0.0), (8.0, -284.0, 48.0)));
    map.thing(
        Thing::at("armoury_entity", 200.0, -448.0, 24.0)
            .key("item", 4)
            .key("count", 4),
    );
    map
}

/// A house whose doors are nailed up with boards that break.
pub fn zm_barricades() -> MapSource {
    let mut map = MapSource::room((-768.0, -768.0, 0.0), (768.0, 768.0, 384.0));
    for (from, to) in [
        ((-288.0, -288.0), (-48.0, -272.0)),
        ((48.0, -288.0), (288.0, -272.0)),
        ((-288.0, 272.0), (-48.0, 288.0)),
        ((48.0, 272.0), (288.0, 288.0)),
        ((-288.0, -272.0), (-272.0, 272.0)),
        ((272.0, -272.0), (288.0, 272.0)),
    ] {
        map.block(Block::solid((from.0, from.1, 0.0), (to.0, to.1, 128.0)));
    }
    map.block(Block::solid((-288.0, -288.0, 128.0), (288.0, 288.0, 144.0)));
    for y in [-288.0, 272.0] {
        for n in 0..4 {
            let z = n as f32 * 32.0;
            map.thing(
                Thing::new("func_breakable")
                    .key("material", 1)
                    .key("health", 200)
                    .block(
                        Block::solid((-48.0, y, z), (48.0, y + 16.0, z + 28.0)).texture("boards"),
                    ),
            );
        }
    }
    spawns(&mut map, CT, 16, Vec3::new(-224.0, -64.0, 0.0), 90);
    spawns(&mut map, T, 8, Vec3::new(-224.0, -700.0, 0.0), 90);
    map
}

/// As wide as coordinates go; the walls end where a coordinate of the protocol does.
pub fn huge() -> MapSource {
    let mut map = MapSource::room((-4064.0, -4064.0, -512.0), (4064.0, 4064.0, 1024.0));
    for n in 0..8 {
        let at = n as f32 * 900.0 - 3200.0;
        map.block(
            Block::solid((at, -at - 100.0, -512.0), (at + 200.0, -at + 100.0, -300.0))
                .texture("crate"),
        );
    }
    spawns(&mut map, CT, 16, Vec3::new(-4000.0, -4000.0, -512.0), 45);
    spawns(&mut map, T, 16, Vec3::new(3552.0, 3900.0, -512.0), 225);
    map
}

/// The room most of the odd maps are made of.
fn plain_room() -> MapSource {
    let mut map = MapSource::room((-512.0, -512.0, 0.0), (512.0, 512.0, 256.0));
    map.block(Block::solid((-64.0, -64.0, 0.0), (64.0, 64.0, 64.0)).texture("crate"));
    map
}

fn both_teams(map: &mut MapSource) {
    spawns(map, CT, 8, Vec3::new(-224.0, -448.0, 0.0), 90);
    spawns(map, T, 8, Vec3::new(-224.0, 448.0, 0.0), 270);
}

/// Built without the light step: no light in the file at all.
pub fn dark() -> MapSource {
    let mut map = plain_room();
    map.dark = true;
    both_teams(&mut map);
    map
}

/// Sixty lamps with names. There are 32 styles for lamps that switch, so they share them.
pub fn many_lamps() -> MapSource {
    let mut map = plain_room();
    both_teams(&mut map);
    for n in 0..60u8 {
        let style = 32 + n % 32;
        let x = f32::from(n % 10) * 96.0 - 480.0;
        let y = f32::from(n / 10) * 96.0 - 240.0;
        map.block(Block::solid((x, y, 192.0), (x + 32.0, y + 32.0, 200.0)).style(style));
        map.thing(
            Thing::at("light", x + 16.0, y + 16.0, 180.0)
                .key("targetname", format!("lamp{n}"))
                .key("style", style)
                .key("spawnflags", n % 2)
                .key("_light", "255 255 200 150"),
        );
    }
    let mut all = Thing::new("multi_manager").key("targetname", "all_lamps");
    for n in 0..16 {
        all = all.key(&format!("lamp{n}"), 0);
    }
    map.thing(all);
    map.thing(button("all_lamps", (200.0, 0.0, 0.0), (216.0, 16.0, 48.0)));
    map
}

/// Light styles no compiler makes: four on one face, with numbers above the 64 there are.
pub fn odd_light() -> MapSource {
    let mut map = plain_room();
    both_teams(&mut map);
    map.block(
        Block::solid((200.0, 200.0, 0.0), (264.0, 264.0, 64.0))
            .style(63)
            .style(64)
            .style(200),
    );
    map.thing(
        Thing::at("light", 200.0, 200.0, 200.0)
            .key("targetname", "odd")
            .key("style", 200),
    );
    map
}

/// Spawn points for the terrorists only, and only two.
pub fn one_team() -> MapSource {
    let mut map = plain_room();
    spawns(&mut map, T, 2, Vec3::new(-224.0, 448.0, 0.0), 270);
    map
}

/// One spawn point for each team, on a server for 32.
pub fn crowd() -> MapSource {
    let mut map = plain_room();
    spawns(&mut map, CT, 1, Vec3::new(0.0, -448.0, 0.0), 90);
    spawns(&mut map, T, 1, Vec3::new(0.0, 448.0, 0.0), 270);
    map
}

/// Four bomb places, one in every corner.
pub fn four_bombs() -> MapSource {
    let mut map = MapSource::room((-1024.0, -1024.0, 0.0), (1024.0, 1024.0, 256.0));
    spawns(&mut map, CT, 8, Vec3::new(-224.0, -200.0, 0.0), 90);
    spawns(&mut map, T, 8, Vec3::new(-224.0, 200.0, 0.0), 270);
    for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        let middle = Vec3::new(x * 800.0, y * 800.0, 0.0);
        map.thing(Thing::new("func_bomb_target").volume(
            middle - Vec3::new(128.0, 128.0, 0.0),
            middle + Vec3::new(128.0, 128.0, 128.0),
        ));
    }
    for (team, y) in [(2, -200.0), (1, 200.0)] {
        map.thing(
            Thing::new("func_buyzone")
                .key("team", team)
                .volume((-300.0, y - 100.0, 0.0), (300.0, y + 100.0, 128.0)),
        );
    }
    map
}

/// A train on a round track and a car on a road, both with their controls.
pub fn train_and_car() -> MapSource {
    let mut map = MapSource::room((-1024.0, -1024.0, 0.0), (1024.0, 1024.0, 512.0));
    spawns(&mut map, CT, 8, Vec3::new(-224.0, -64.0, 0.0), 90);
    spawns(&mut map, T, 8, Vec3::new(-224.0, 64.0, 0.0), 270);
    let mut track = |name: &str, half: f32| {
        let corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
        for (n, (x, y)) in corners.into_iter().enumerate() {
            map.thing(
                Thing::at("path_track", x * half, y * half, 16.0)
                    .key("targetname", format!("{name}{n}"))
                    .key("target", format!("{name}{}", (n + 1) % 4)),
            );
        }
    };
    track("rail", 800.0);
    track("road", 500.0);
    for (class, controls, name, path, half) in [
        (
            "func_tracktrain",
            "func_traincontrols",
            "train",
            "rail0",
            800.0,
        ),
        (
            "func_vehicle",
            "func_vehiclecontrols",
            "car",
            "road0",
            500.0,
        ),
    ] {
        let at = Vec3::new(-half, -half, 16.0);
        map.thing(
            Thing::new(class)
                .key("targetname", name)
                .key("target", path)
                .key("speed", 200)
                .key("startspeed", 100)
                .key("wheels", 96)
                .key("height", 4)
                .turns_around(at.x, at.y, at.z)
                .block(Block::solid(
                    at + Vec3::new(-64.0, -40.0, -8.0),
                    at + Vec3::new(64.0, 40.0, 8.0),
                )),
        );
        map.thing(Thing::new(controls).key("target", name).volume(
            at + Vec3::new(-32.0, -24.0, 8.0),
            at + Vec3::new(32.0, 24.0, 80.0),
        ));
    }
    map
}

/// Everything of a map that talks, each at the end of a straight walk from the start in the middle:
/// east and north a button and a door that are locked, west and south open ones. In the corners are
/// buttons that let the ambient sound and the two speakers with groups of their own talk, and one
/// that opens the locks. The third speaker has a group of Half-Life's.
pub fn voices() -> MapSource {
    let mut map = MapSource::room((-512.0, -512.0, 0.0), (512.0, 512.0, 256.0));
    spawns(&mut map, CT, 1, Vec3::ZERO, 0);
    spawns(&mut map, T, 1, Vec3::new(0.0, 96.0, 0.0), 0);

    map.thing(Thing::at("multisource", 0.0, 0.0, 200.0).key("targetname", "power"));
    // One button for a wall, a square one for a corner.
    let on_wall = |x: f32| button("nothing", (x, -16.0, 40.0), (x + 12.0, 16.0, 72.0));
    let in_corner = |target, x: f32, y: f32| {
        let at = |v: f32| if v < 0.0 { -512.0 } else { 496.0 };
        let (x, y) = (at(x), at(y));
        button(target, (x, y, 40.0), (x + 16.0, y + 16.0, 72.0))
    };
    let door = |y: f32| {
        // It rises too little for anybody to walk under it.
        Thing::new("func_door")
            .key("angles", "-90 0 0")
            .key("speed", 50)
            .key("wait", 3)
            .key("lip", 72)
            .block(Block::solid((-48.0, y, 0.0), (48.0, y + 8.0, 96.0)).texture("door"))
    };
    let locked = |thing: Thing, sentence| {
        thing
            .key("master", "power")
            .key("locked_sound", 2)
            .key("locked_sentence", sentence)
    };
    let open = |thing: Thing, sentence| {
        thing
            .key("unlocked_sound", 3)
            .key("unlocked_sentence", sentence)
    };
    map.thing(locked(on_wall(500.0), 1));
    map.thing(locked(door(500.0), 2));
    map.thing(open(on_wall(-512.0), 1));
    map.thing(open(door(-508.0), 2));
    map.thing(in_corner("hello", 1.0, 1.0));
    map.thing(in_corner("say_danger", -1.0, 1.0));
    map.thing(in_corner("say_warning", -1.0, -1.0));
    map.thing(in_corner("power", 1.0, -1.0));

    map.thing(
        Thing::at("ambient_generic", 0.0, -256.0, 128.0)
            .key("targetname", "hello")
            .key("message", "!BA_HELLO0")
            .key("health", 7)
            // Medium radius, silent at the start, not looping.
            .key("spawnflags", 4 + 16 + 32),
    );
    let speaker = |x, y, health| Thing::at("speaker", x, y, 200.0).key("health", health);
    map.thing(speaker(0.0, 256.0, 5).key("preset", 1));
    for (name, group, health, x) in [("danger", "DR", 5, -256.0), ("warning", "WE", 10, 256.0)] {
        map.thing(
            speaker(x, 0.0, health)
                .key("targetname", name)
                .key("message", group),
        );
        // A speaker that waits for its turn is only stopped by a use: off and on again.
        for (state, word) in [(0, "off"), (1, "on")] {
            map.thing(
                Thing::at("trigger_relay", x, 0.0, 180.0)
                    .key("targetname", format!("{name}_{word}"))
                    .key("target", name)
                    .key("triggerstate", state),
            );
        }
        map.thing(
            Thing::at("multi_manager", x, 0.0, 160.0)
                .key("targetname", format!("say_{name}"))
                .key(&format!("{name}_off"), 0)
                .key(&format!("{name}_on"), 0.2),
        );
    }
    map
}

/// Its pictures are in a wad file nobody has.
pub fn no_wad() -> MapSource {
    let mut map = plain_room();
    both_teams(&mut map);
    map.world_keys.push((
        "wad".to_string(),
        r"\old\tools\nobody_has_this.wad".to_string(),
    ));
    map.wad_textures.push("crate".to_string());
    map
}
