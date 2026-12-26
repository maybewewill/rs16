//! What a map says about its places: where the bomb is planted, where hostages and the VIP are
//! brought, where the teams begin.

use cs_assets::bsp::{BspMap, Entity};
use cs_assets::nav::NavFile;
use glam::{Vec2, Vec3};

use super::ink::Letter;

/// The letters of the bomb places, each with a point inside. The entities do not name them, or
/// wrongly; these are painted on the walls and floors of the map. Only `de_nuke` has no such sign:
/// A above and B below it is what players' guides for this version say
/// (<https://www.warzonecs.com/en/articles/cs16-maps-list>, read 2026-12-25). For `de_inferno` the
/// guides contradict each other, some have A and B the other way round before `CS:GO`; the rest of
/// the maps of the game have neither a sign nor a guide that is about this version. Their places
/// have an outline without a letter; to name them, add a line with the point of A and that of B:
/// - `de_inferno`: `[1984.0, 456.0, 193.0]`, `[288.0, 2784.0, 192.0]`
/// - `de_prodigy`: `[1968.0, -84.0, -400.0]`, `[1660.0, -1272.0, -464.0]`
/// - `de_storm`: `[-1760.0, 2150.0, -84.0]`, `[1339.0, 1404.0, -84.0]`
/// - `de_survivor`: `[-380.0, -136.0, 200.0]`, `[2576.0, -408.0, 156.0]`
/// - `de_vertigo`: `[-2280.0, 752.0, 48.0]`, `[-312.0, 208.0, 40.0]`
const LETTERS: [(&str, [[f32; 3]; 2]); 10] = [
    (
        "de_airstrip",
        [[256.0, -288.0, 32.0], [-2400.0, -2720.0, 32.0]],
    ),
    (
        "de_aztec",
        [[-536.0, -1512.0, -192.0], [-2048.0, 1056.0, -192.0]],
    ),
    (
        "de_cbble",
        [[-2800.0, -1744.0, 128.0], [1072.0, -1040.0, -160.0]],
    ),
    ("de_chateau", [[128.0, 152.0, -8.0], [2232.0, 1220.0, 32.0]]),
    ("de_dust", [[1952.0, 608.0, 80.0], [352.0, -1656.0, 128.0]]),
    (
        "de_dust2",
        [[1152.0, 2464.0, 144.0], [-1536.0, 2688.0, 48.0]],
    ),
    (
        "de_nuke",
        [[680.0, -776.0, -368.0], [648.0, -904.0, -720.0]],
    ),
    (
        "de_piranesi",
        [[-240.0, -640.0, 136.0], [-1728.0, 2400.0, 240.0]],
    ),
    (
        "de_torn",
        [[-2064.0, -100.0, -408.0], [660.0, -308.0, -228.0]],
    ),
    (
        "de_train",
        [[264.0, -1280.0, -292.0], [1296.0, -160.0, -164.0]],
    ),
];
/// How far around a point without a brush the game counts (`OLD_BOMB_TARGET_RADIUS` and
/// `MAX_HOSTAGES_RESCUE_RADIUS` of the game library).
const POINT_RADIUS: f32 = 256.0;
/// From one of the points a team begins at.
const SPAWN_RADIUS: f32 = 200.0;
/// The origin of a player who touches a brush with the side or the feet.
const REACH: Vec3 = Vec3::new(16.0, 16.0, 36.0);

/// How far from a corner the outline of a zone begins to turn, and its longest straight piece.
const CORNER: f32 = 56.0;
const PIECE: f32 = 48.0;
/// Pieces of one side at most: a map may say that a place is larger than the world.
const MOST_PIECES: f32 = 1000.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Purpose {
    Bomb,
    /// Hostages and the VIP.
    Rescue,
}

type Bounds = [Vec3; 2];

/// Brushes that touch each other.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Zone {
    pub purpose: Purpose,
    pub letter: Option<Letter>,
    parts: Vec<Bounds>,
    /// Its outline from above with round corners, mostly one loop: the points and the way out of
    /// it there.
    pub outline: Vec<Vec<[Vec2; 2]>>,
    /// The middle of all of it.
    pub middle: Vec3,
}

impl Zone {
    fn holds(&self, at: Vec3, reach: Vec3) -> bool {
        let inside =
            |[min, max]: &Bounds| at.cmpge(*min - reach).all() && at.cmple(*max + reach).all();
        self.parts.iter().any(inside)
    }
}

#[derive(Debug, Clone, Default)]
pub struct MapPlaces {
    pub(super) zones: Vec<Zone>,
    terrorists: Vec<Vec3>,
    counter_terrorists: Vec<Vec3>,
}

impl MapPlaces {
    /// `nav` is the file of the map for bots, which has names for places.
    pub fn of(map: &BspMap, nav: Option<&NavFile>) -> Self {
        let entities = |class: &'static str| {
            let mut all = map.entities.iter().filter(move |e| e.classname() == class);
            std::iter::from_fn(move || all.next())
        };
        let brushes = |class: &'static str| {
            entities(class).filter_map(|e| {
                let model: usize = e.get("model")?.strip_prefix('*')?.parse().ok()?;
                let model = map.models.get(model)?;
                let origin = origin(e).unwrap_or_default();
                Some([model.mins + origin, model.maxs + origin])
            })
        };
        let points = |class: &'static str| entities(class).filter_map(origin);
        // The points count on maps without a brush for it.
        let parts = |class: &'static str, point: &'static str| -> Vec<Bounds> {
            let parts: Vec<_> = brushes(class).collect();
            if parts.is_empty() {
                let around = Vec3::splat(POINT_RADIUS);
                points(point).map(|at| [at - around, at + around]).collect()
            } else {
                parts
            }
        };
        let mut zones = Vec::new();
        for (purpose, parts) in [
            (Purpose::Bomb, parts("func_bomb_target", "info_bomb_target")),
            (
                Purpose::Rescue,
                parts("func_hostage_rescue", "info_hostage_rescue"),
            ),
            (Purpose::Rescue, brushes("func_vip_safetyzone").collect()),
        ] {
            zones.extend(joined(parts).into_iter().map(|parts| zone(purpose, parts)));
        }
        let known = LETTERS
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(&map.name));
        if let Some((_, points)) = known {
            let points = points.map(Vec3::from_array);
            name_bombs(&mut zones, |zone| points.map(|p| zone.holds(p, Vec3::ZERO)));
        } else if let Some(nav) = nav {
            let areas = |name: &str| -> Vec<Vec3> {
                // 0 is an area without a name.
                let place = |id: u16| nav.places.get(usize::from(id).checked_sub(1)?);
                let is_named = |id: u16| place(id).is_some_and(|p| p.eq_ignore_ascii_case(name));
                let named = nav.areas.iter().filter(|a| is_named(a.place_id));
                named.map(|a| a.center()).collect()
            };
            let areas = [areas("BombsiteA"), areas("BombsiteB")];
            name_bombs(&mut zones, |zone| {
                areas
                    .each_ref()
                    .map(|a| a.iter().any(|at| zone.holds(*at, REACH)))
            });
        }
        Self {
            zones,
            terrorists: points("info_player_deathmatch").collect(),
            counter_terrorists: points("info_player_start").collect(),
        }
    }

    /// What the place of a player is called, as far as the map tells it.
    pub(super) fn name_at(&self, at: Vec3) -> Option<&'static str> {
        if let Some(zone) = self.zones.iter().find(|z| z.holds(at, REACH)) {
            return Some(match (zone.purpose, zone.letter) {
                (Purpose::Rescue, _) => "Rescue zone",
                (Purpose::Bomb, Some(Letter::A)) => "Bombsite A",
                (Purpose::Bomb, Some(Letter::B)) => "Bombsite B",
                (Purpose::Bomb, _) => "Bombsite",
            });
        }
        let near = |spawns: &[Vec3]| spawns.iter().any(|s| s.distance(at) < SPAWN_RADIUS);
        if near(&self.counter_terrorists) {
            Some("CT spawn")
        } else {
            near(&self.terrorists).then_some("T spawn")
        }
    }
}

/// Gives the two bomb places their letters: `is` tells for `A` and `B` whether a place is that
/// one. A wrong letter would be worse than none, so there is none in doubt: when there are not
/// exactly two places, or not one for each letter.
fn name_bombs(zones: &mut [Zone], is: impl Fn(&Zone) -> [bool; 2]) {
    let mut bombs: Vec<&mut Zone> = zones
        .iter_mut()
        .filter(|z| z.purpose == Purpose::Bomb)
        .collect();
    let [first, second] = &mut bombs[..] else {
        return;
    };
    let letters = match (is(first), is(second)) {
        ([true, false], [false, true]) => [Letter::A, Letter::B],
        ([false, true], [true, false]) => [Letter::B, Letter::A],
        _ => return,
    };
    (first.letter, second.letter) = (Some(letters[0]), Some(letters[1]));
}

fn origin(entity: &Entity) -> Option<Vec3> {
    let mut parts = entity.get("origin")?.split_whitespace().map(str::parse);
    let mut next = || parts.next()?.ok().filter(|v: &f32| v.is_finite());
    Some(Vec3::new(next()?, next()?, next()?))
}

fn touch(a: &Bounds, b: &Bounds) -> bool {
    a[0].cmple(b[1] + 1.0).all() && b[0].cmple(a[1] + 1.0).all()
}

/// The brushes in groups that hang together.
fn joined(parts: Vec<Bounds>) -> Vec<Vec<Bounds>> {
    let mut groups: Vec<Vec<Bounds>> = Vec::new();
    for part in parts {
        let mut group = vec![part];
        for other in std::mem::take(&mut groups) {
            if other.iter().any(|o| touch(o, &part)) {
                group.extend(other);
            } else {
                groups.push(other);
            }
        }
        groups.push(group);
    }
    groups
}

fn zone(purpose: Purpose, parts: Vec<Bounds>) -> Zone {
    let min = parts.iter().fold(Vec3::INFINITY, |v, p| v.min(p[0]));
    let max = parts.iter().fold(Vec3::NEG_INFINITY, |v, p| v.max(p[1]));
    Zone {
        purpose,
        letter: None,
        outline: loops(sides(&parts)).iter().map(|l| rounded(l)).collect(),
        middle: (min + max) * 0.5,
        parts,
    }
}

/// The sides of the brushes that are not inside another one.
fn sides(parts: &[Bounds]) -> Vec<[Vec2; 2]> {
    let mut out = Vec::new();
    for (i, [min, max]) in parts.iter().enumerate() {
        for axis in 0..2 {
            let across = 1 - axis;
            for (side, just_outside) in [(min[across], -2.0), (max[across], 2.0)] {
                // What is left of this side, from start to end.
                let mut left = vec![(min[axis], max[axis])];
                for (j, [from, to]) in parts.iter().enumerate() {
                    let beyond = side + just_outside;
                    if i == j || beyond < from[across] || beyond > to[across] {
                        continue;
                    }
                    left = left
                        .into_iter()
                        .flat_map(|(a, b)| [(a, b.min(from[axis])), (a.max(to[axis]), b)])
                        .filter(|(a, b)| b - a > 1.0)
                        .collect();
                }
                out.extend(left.into_iter().map(|(a, b)| {
                    let point = |along: f32| {
                        if axis == 0 {
                            Vec2::new(along, side)
                        } else {
                            Vec2::new(side, along)
                        }
                    };
                    [point(a), point(b)]
                }));
            }
        }
    }
    out
}

/// Puts the sides one after the other: the corners of each loop.
fn loops(mut sides: Vec<[Vec2; 2]>) -> Vec<Vec<Vec2>> {
    let mut out = Vec::new();
    while let Some([first, mut end]) = sides.pop() {
        let mut corners = vec![first, end];
        while end.distance(first) > 4.0 {
            let next = sides
                .iter()
                .position(|side| side.iter().any(|p| p.distance(end) <= 4.0));
            let Some(next) = next else {
                break;
            };
            let [a, b] = sides.swap_remove(next);
            end = if a.distance(end) <= 4.0 { b } else { a };
            corners.push(end);
        }
        corners.pop();
        out.push(corners);
    }
    out
}

/// Cuts the corners round and the sides into short pieces, for the rim of the radar may cross them.
fn rounded(corners: &[Vec2]) -> Vec<[Vec2; 2]> {
    let count = corners.len();
    let area: f32 = (0..count)
        .map(|i| corners[i].perp_dot(corners[(i + 1) % count]))
        .sum();
    let outer = |way: Vec2| -way.perp() * area.signum();
    let mut out = Vec::new();
    for i in 0..count {
        let [before, at, after] = [i + count - 1, i, i + 1].map(|i| corners[i % count]);
        let cut = (before.distance(at).min(at.distance(after)) * 0.3).min(CORNER);
        let (a, b) = (
            (at - before).normalize_or_zero(),
            (after - at).normalize_or_zero(),
        );
        let (from, to) = (at - a * cut, at + b * cut);
        const STEPS: u8 = 5;
        for step in 0..=STEPS {
            let t = f32::from(step) / f32::from(STEPS);
            let point = from.lerp(at, t).lerp(at.lerp(to, t), t);
            out.push([point, outer(a.lerp(b, t)).normalize_or_zero()]);
        }
        let next = corners[(i + 2) % count];
        let cut = (at.distance(after).min(after.distance(next)) * 0.3).min(CORNER);
        let end = after - b * cut;
        let pieces = (to.distance(end) / PIECE).ceil().clamp(1.0, MOST_PIECES) as usize;
        out.extend((1..pieces).map(|n| [to.lerp(end, n as f32 / pieces as f32), outer(b)]));
    }
    out
}
