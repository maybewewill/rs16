//! `gunsmoke`: the smoke a shot leaves at the muzzle of the gun on the screen.
//!
//! The command (client.dll `0x100515b0`, build 10210) toggles a byte that is 0 at the start. While
//! it is 1 every shot handler, only for the player whose gun is on the screen (`0x1004a000`), makes
//! its sprites with `sub_100017D0`, right after the view animation and before the shell. They leave
//! from an attachment of the view model along the aim, at 35 frames a second and without the
//! wobble, and take the velocity of the event with them.

use cs_proto48::event::EventArgs;
use glam::Vec3;

use crate::events::{WeaponFireFx, angle_vectors};
use crate::tempents::{FxRandom, RetailSmoke, puff_kind};

/// The rate every handler plays the sprites at.
const FRAMERATE: f32 = 35.0;

/// The speed, the scale, the grey and the [`puff_kind`] of one sprite.
type Puff = (i32, f32, u8, u8);

const PISTOL: u8 = puff_kind::PISTOL_SMOKE;
const RIFLE: u8 = puff_kind::RIFLE_SMOKE;
const PUFF: u8 = puff_kind::WALL_PUFF;

/// The attachment of the view model a weapon's smoke leaves from, and its sprites. `None` for the
/// Famas (`0x100063e0`) and the Galil (`0x10007c20`): their handlers never read the byte.
fn table(weapon: &str, silenced: bool) -> Option<(usize, &'static [Puff])> {
    const DUAL: &[Puff] = &[
        (0, 0.25, 10, PISTOL),
        (25, 0.3, 15, PUFF),
        (50, 0.2, 25, PUFF),
    ];
    const SMALL: &[Puff] = &[
        (0, 0.25, 10, PISTOL),
        (25, 0.3, 15, PUFF),
        (50, 0.2, 20, PUFF),
    ];
    const AUTO_SNIPER: &[Puff] = &[
        (3, 0.3, 35, RIFLE),
        (35, 0.35, 30, PUFF),
        (70, 0.3, 25, PUFF),
    ];
    let puffs: &[Puff] = match weapon {
        // `0x10003510`
        "ak47" => &[(3, 0.35, 20, RIFLE)],
        // `0x10003ca0`
        "awp" => &[
            (3, 0.5, 20, PISTOL),
            (40, 0.5, 15, PUFF),
            (80, 0.45, 10, PUFF),
        ],
        // `0x10004330`, `0x1000a3c0`
        "aug" | "m249" => &[(3, 0.26, 15, RIFLE)],
        // `0x10004af0`, `0x10005310`, `0x10005b80`
        "deagle" | "elite_left" | "elite_right" => DUAL,
        // `0x10006bc0`, `0x1000d250`
        "fiveseven" | "p228" => SMALL,
        // `0x10007400`, `0x1000e850`
        "g3sg1" | "sg550" => AUTO_SNIPER,
        // `0x10009550`: the burst and the shield change nothing.
        "glock18" => &[(0, 0.2, 10, PISTOL), (40, 0.4, 20, PUFF)],
        // `0x1000ab80`
        "m3" => &[
            (3, 0.5, 25, PISTOL),
            (25, 0.5, 20, PUFF),
            (50, 0.45, 15, PUFF),
            (75, 0.35, 7, PUFF),
        ],
        // `0x1000adb0`
        "m4a1" if silenced => &[(3, 0.3, 16, PISTOL)],
        "m4a1" => &[(3, 0.2, 16, RIFLE)],
        // `0x1000ca90`
        "mac10" => &[(2, 0.25, 8, PISTOL)],
        // `0x1000c300`, `0x10010b20`
        "mp5n" | "ump45" => &[(3, 0.25, 10, PISTOL)],
        // `0x1000da80`
        "p90" => &[(3, 0.16, 7, RIFLE)],
        // `0x1000f850`
        "scout" => &[
            (3, 0.45, 25, PISTOL),
            (35, 0.45, 20, PUFF),
            (70, 0.35, 15, PUFF),
        ],
        // `0x1000f090`
        "sg552" => &[(3, 0.2, 18, RIFLE)],
        // `0x10010360`
        "tmp" => &[(3, 0.2, 10, PISTOL)],
        // `0x100112b0`: on top of these scales comes one random number per shot. The silencer
        // changes nothing.
        "usp" => &[
            (0, 0.0, 7, PISTOL),
            (20, 0.1, 10, PUFF),
            (40, 0.0, 13, PUFF),
        ],
        // `0x10011bd0`
        "xm1014" => &[(3, 0.45, 15, PISTOL), (40, 0.35, 9, PUFF)],
        _ => return None,
    };
    let attachment = match weapon {
        "elite_right" => 1,
        // The muzzle without the silencer.
        "m4a1" if !silenced => 2,
        _ => 0,
    };
    Some((attachment, puffs))
}

/// The smoke of a shot, in the order the handler makes it. `attachments` are those of the view
/// model as it was last drawn.
pub(crate) fn smoke_of_shot(
    fx: &WeaponFireFx,
    args: &EventArgs,
    velocity: Vec3,
    attachments: &[Vec3; 4],
    rng: &mut FxRandom,
) -> Vec<RetailSmoke> {
    let Some((attachment, puffs)) = table(fx.weapon, args.bparam1 != 0) else {
        return Vec::new();
    };
    let direction = match fx.weapon {
        // These two take the vectors before they add the punch to the angles.
        "fiveseven" | "sg550" => angle_vectors(args.angles).0,
        _ => match &fx.bullets {
            Some(bullets) => bullets.forward,
            None => return Vec::new(),
        },
    };
    let mut origin = attachments[attachment];
    let mut more_scale = 0.0;
    if fx.weapon == "usp" {
        origin -= direction * 3.0;
        more_scale = rng.float(0.1, 0.25);
    }
    puffs
        .iter()
        .map(|&(speed, scale, grey, kind)| RetailSmoke {
            origin,
            direction,
            speed,
            scale: scale + more_scale,
            grey,
            kind,
            base_velocity: Some(velocity),
            wobble: false,
            framerate: FRAMERATE,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::events::{FxEnv, fev};
    use crate::hud::ClientEffects;
    use crate::precache::PrecacheTables;
    use crate::tempents::{ModelRef, NoWorld};
    use cs_proto48::messages::ResourceEntry;

    const ATTACHMENTS: [Vec3; 4] = [
        Vec3::new(100.0, 200.0, 50.0),
        Vec3::new(110.0, 210.0, 60.0),
        Vec3::new(120.0, 220.0, 70.0),
        Vec3::new(130.0, 230.0, 80.0),
    ];
    const VELOCITY: Vec3 = Vec3::new(100.0, -50.0, 20.0);
    const SHOOTER: u16 = 3;

    fn args() -> EventArgs {
        EventArgs {
            entindex: i32::from(SHOOTER),
            angles: Vec3::new(10.0, 30.0, 0.0),
            ..Default::default()
        }
    }

    /// The effects after one shot, seen by player `local` who watches `watched`.
    fn shoot(
        weapon: &str,
        args: EventArgs,
        on: bool,
        local: u16,
        watched: Option<u16>,
        seed: u64,
    ) -> ClientEffects {
        let mut precache = PrecacheTables::default();
        precache.add(&[ResourceEntry {
            res_type: crate::resources::res_type::EVENTSCRIPT,
            filename: format!("events/{weapon}.sc"),
            index: 1,
            download_size: 0,
            flags: 0,
            md5: None,
            reserved: None,
        }]);
        let entities = BTreeMap::new();
        let mut env = FxEnv::new(5.0, &precache, &entities, &NoWorld);
        env.local_player = local;
        env.watched = watched;
        let mut fx = ClientEffects::with_seed(seed);
        fx.gun_smoke = on;
        fx.gun_attachments = Some(ATTACHMENTS);
        fx.events.queue(fev::SERVER, 1, 0.0, 5.0, args, VELOCITY);
        assert_eq!(fx.update(&env, 800.0).len(), 1);
        fx
    }

    /// The origin, the speed along `forward`, the scale, the grey and the kind of every sprite.
    fn puffs(fx: &ClientEffects, forward: Vec3) -> Vec<(Vec3, f32, f32, u8, u8)> {
        let smoke = fx.tempents.active().iter();
        smoke
            .filter_map(|t| t.retail_puff.map(|p| (t, p.kind)))
            .map(|(t, kind)| {
                assert_eq!((t.framerate, t.render_amt), (35.0, 150.0));
                let own = t.velocity - VELOCITY * Vec3::new(0.9, 0.9, 0.5);
                let speed = own.dot(forward);
                assert!((own - forward * speed).length() < 1e-3, "{own} {forward}");
                (t.origin, speed, t.scale, t.render_color[0], kind)
            })
            .collect()
    }

    /// Fires `weapon` a few times and compares with the attachment and `(speed, scale, grey,
    /// kind)` of the binary: the speed takes 0 to 5 more unless it is 0, the scale up to half.
    fn check(weapon: &str, args: EventArgs, attachment: usize, want: &[Puff]) {
        let forward = angle_vectors(args.angles).0;
        for seed in 1..20 {
            let fx = shoot(weapon, args, true, SHOOTER, None, seed);
            let got = puffs(&fx, forward);
            assert_eq!(got.len(), want.len(), "{weapon}");
            for (got, want) in got.iter().zip(want) {
                assert_eq!(got.0, ATTACHMENTS[attachment], "{weapon}");
                let more = got.1 - want.0 as f32;
                let most = if want.0 == 0 { 0.0 } else { 5.0 };
                assert!((-1e-3..=most + 1e-3).contains(&more), "{weapon} {more}");
                assert!((want.1..=want.1 * 1.5).contains(&got.2), "{weapon}");
                assert_eq!((got.3, got.4), (want.2, want.3), "{weapon}");
            }
        }
    }

    #[test]
    fn every_gun_smokes_like_its_handler() {
        let silenced = EventArgs {
            bparam1: 1,
            ..args()
        };
        check("ak47", args(), 0, &[(3, 0.35, 20, 4)]);
        check("m4a1", args(), 2, &[(3, 0.2, 16, 4)]);
        check("m4a1", silenced, 0, &[(3, 0.3, 16, 3)]);
        check("glock18", args(), 0, &[(0, 0.2, 10, 3), (40, 0.4, 20, 2)]);
        check("xm1014", args(), 0, &[(3, 0.45, 15, 3), (40, 0.35, 9, 2)]);
        let awp = [(3, 0.5, 20, 3), (40, 0.5, 15, 2), (80, 0.45, 10, 2)];
        check("awp", args(), 0, &awp);
        let elite = [(0, 0.25, 10, 3), (25, 0.3, 15, 2), (50, 0.2, 25, 2)];
        check("elite_left", args(), 0, &elite);
        check("elite_right", args(), 1, &elite);
        let m3 = [
            (3, 0.5, 25, 3),
            (25, 0.5, 20, 2),
            (50, 0.45, 15, 2),
            (75, 0.35, 7, 2),
        ];
        check("m3", args(), 0, &m3);
        // How many sprites the handlers of the other guns make.
        for (weapon, count) in [
            ("aug", 1),
            ("deagle", 3),
            ("famas", 0),
            ("fiveseven", 3),
            ("g3sg1", 3),
            ("galil", 0),
            ("m249", 1),
            ("mac10", 1),
            ("mp5n", 1),
            ("p228", 3),
            ("p90", 1),
            ("scout", 3),
            ("sg550", 3),
            ("sg552", 1),
            ("tmp", 1),
            ("ump45", 1),
        ] {
            let fx = shoot(weapon, args(), true, SHOOTER, None, 1);
            assert_eq!(fx.tempents.active_retail_smoke_count(), count, "{weapon}");
        }
    }

    #[test]
    fn the_usp_smokes_behind_its_muzzle_with_one_random_scale() {
        let forward = angle_vectors(args().angles).0;
        for seed in 1..20 {
            // The silencer and the empty magazine change nothing.
            let args = EventArgs {
                bparam1: (seed % 2) as i32,
                bparam2: (seed / 2 % 2) as i32,
                ..args()
            };
            let fx = shoot("usp", args, true, SHOOTER, None, seed);
            let got = puffs(&fx, forward);
            assert_eq!(got.len(), 3);
            assert!(got.iter().all(|p| p.0 == ATTACHMENTS[0] - forward * 3.0));
            assert_eq!([got[0].3, got[1].3, got[2].3], [7, 10, 13]);
            assert_eq!([got[0].4, got[1].4, got[2].4], [3, 2, 2]);
            for (puff, more) in got.iter().zip([0.0, 0.1, 0.0]) {
                assert!((0.1 + more..=(0.25 + more) * 1.5).contains(&puff.2));
            }
        }
    }

    /// The Five-seveN and the SG-550 take the vectors before the punch, the others after it.
    #[test]
    fn the_punch_turns_the_smoke_of_all_but_two_guns() {
        let kicked = EventArgs {
            iparam1: -400,
            iparam2: 300,
            ..args()
        };
        let still = angle_vectors(kicked.angles).0;
        let turned = angle_vectors(kicked.angles + Vec3::new(-4.0, 3.0, 0.0)).0;
        for (weapon, forward) in [
            ("fiveseven", still),
            ("sg550", still),
            ("p228", turned),
            ("g3sg1", turned),
            ("m3", still),
        ] {
            let fx = shoot(weapon, kicked, true, SHOOTER, None, 4);
            assert!(puffs(&fx, forward).len() >= 3, "{weapon}");
        }
    }

    #[test]
    fn only_the_gun_on_the_screen_smokes_and_only_while_it_is_on() {
        let count = |on, local, watched| {
            shoot("ak47", args(), on, local, watched, 2)
                .tempents
                .active_retail_smoke_count()
        };
        assert_eq!(count(true, SHOOTER, None), 1);
        assert_eq!(count(false, SHOOTER, None), 0);
        assert_eq!(count(true, 7, None), 0, "another player's shot");
        assert_eq!(count(true, 7, Some(SHOOTER)), 1, "the watched player's");
        assert_eq!(count(true, SHOOTER, Some(7)), 0, "not the watched one's");
        // The smoke comes before the shell of the same shot.
        let on = shoot("ak47", args(), true, SHOOTER, None, 2);
        let shell = ModelRef::Client("models/rshell.mdl");
        assert!(on.tempents.active()[0].retail_puff.is_some());
        assert_eq!(on.tempents.active()[1].model, shell);
    }
}
