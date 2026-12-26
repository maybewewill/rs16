//! The things on the radar and their signs.

use cs_clientcore::HudState;
use egui::{Color32, Pos2, Rect, Vec2};
use glam::Vec3;

use super::ink::{Ink, Letter};
use super::lens::Lens;
use super::motion::{CROSS_SECS, Crew, LOST_SECS};
use super::{Colors, RadarSettings};
use crate::ui::hud::{
    HudExtrasContext, HudView, RADAR_BLINK_SECS, RADAR_FAST_BLINK_SECS, radar_is_bomb_or_vip_blip,
};

/// Another height than the player's from here on, as on the original radar.
const OTHER_FLOOR: f32 = 128.0;

/// The colours of the players of a team: the five of CS2 in its order with their first letters,
/// then ones for bigger teams, as far from each other, from the ground and from the red of the
/// enemies as they get.
const MATES: [(Color32, Option<Letter>); 16] = [
    (Color32::from_rgb(248, 246, 45), Some(Letter::Y)),
    (Color32::from_rgb(192, 54, 153), Some(Letter::P)),
    (Color32::from_rgb(29, 162, 132), Some(Letter::G)),
    (Color32::from_rgb(136, 206, 245), Some(Letter::B)),
    (Color32::from_rgb(255, 155, 37), Some(Letter::O)),
    (Color32::from_rgb(205, 160, 255), None),
    (Color32::from_rgb(20, 45, 255), None),
    (Color32::from_rgb(35, 250, 130), None),
    (Color32::from_rgb(255, 185, 190), None),
    (Color32::from_rgb(120, 70, 10), None),
    (Color32::from_rgb(10, 240, 230), None),
    (Color32::from_rgb(35, 175, 0), None),
    (Color32::from_rgb(190, 200, 150), None),
    (Color32::from_rgb(25, 115, 175), None),
    (Color32::from_rgb(145, 135, 35), None),
    (Color32::from_rgb(160, 20, 55), None),
];
/// The player in the middle of a team that has more players than there are colours.
const MYSELF: Color32 = Color32::from_rgb(250, 250, 250);
/// The colours of the teams in CS2.
const TERRORIST: Color32 = Color32::from_rgb(255, 221, 35);
const COUNTER_TERRORIST: Color32 = Color32::from_rgb(30, 210, 255);
const CARRIER: Color32 = Color32::from_rgb(242, 138, 52);
const VIP: Color32 = Color32::from_rgb(255, 214, 90);
const RED: Color32 = Color32::from_rgb(226, 50, 78);
const ENEMY: Color32 = Color32::from_rgb(255, 25, 25);
const SITE: Color32 = Color32::from_rgb(255, 204, 0);
const HOSTAGE: Color32 = Color32::from_rgb(40, 74, 128);
const DARK: Color32 = Color32::from_rgb(20, 14, 10);
/// Around a sign, to lift it off the map.
const SHADE: Color32 = Color32::from_black_alpha(120);

/// What stands for a living player of the team.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Mate {
    pub color: Color32,
    pub letter: Option<Letter>,
    pub yaw: Option<f32>,
    pub carrier: bool,
    pub vip: bool,
    /// Marked with `trackplayer`.
    pub marked: bool,
    /// On the radio or talking, the lit half of the blinking.
    pub speaks: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum BlipKind {
    Mate(Mate),
    /// A teammate died here; `left` goes from 1 to 0.
    Cross {
        color: Color32,
        left: f32,
    },
    /// To be seen in the picture right now.
    Enemy,
    /// An enemy was here a moment ago; `left` goes from 1 to 0.
    Lost {
        left: f32,
    },
    Hostage,
    KilledHostage,
    Bomb {
        planted: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Blip {
    pub kind: BlipKind,
    pub at: Vec3,
}

/// The player's team as the radar draws it.
pub(super) struct Team<'a> {
    state: &'a HudState,
    pub name: &'a str,
    /// The number of the player in the middle.
    pub me: u8,
    crew: Crew,
    colors: Colors,
    enemies: bool,
    tracked: u32,
}

impl<'a> Team<'a> {
    pub fn of(hud: &HudView<'a>, extras: &HudExtrasContext<'a>, settings: &RadarSettings) -> Self {
        let (me, name) = match extras.watched {
            Some(watched) => {
                let player = hud.hud.players.get(&watched.number);
                (watched.number, player.map_or("", |p| p.team.as_str()))
            }
            None => (extras.local_number, extras.local_team.unwrap_or_default()),
        };
        Self {
            state: hud.hud,
            name,
            me,
            crew: Crew::of(hud.hud, me, name),
            colors: settings.colors,
            enemies: settings.enemies,
            tracked: extras.tracked_players,
        }
    }

    fn color(&self, number: u8) -> (Color32, Option<Letter>) {
        let of_team = if self.name.eq_ignore_ascii_case("CT") {
            COUNTER_TERRORIST
        } else {
            TERRORIST
        };
        // Nobody shares the colour of the player: a team too big for that has one for the others.
        let own = MATES.get(self.crew.place_of(number));
        let own = own.filter(|_| self.crew.size() <= MATES.len());
        match (self.colors, own) {
            (Colors::Team, _) => (of_team, None),
            (_, None) if number == self.me => (MYSELF, None),
            (_, None) => (of_team, None),
            (Colors::Letters, Some((color, letter))) => (*color, *letter),
            (Colors::Each, Some((color, _))) => (*color, None),
        }
    }

    pub fn mate(&self, number: u8, yaw: Option<f32>, now: f64) -> Mate {
        let attrib = self.state.players.get(&number).map_or(0, |p| p.attrib);
        let special = radar_is_bomb_or_vip_blip(attrib, Some(self.name));
        let carrier = special && attrib & 2 != 0;
        let (color, letter) = self.color(number);
        let bit = u32::from(number).wrapping_sub(1);
        let blink = self.state.player_blinks.get(&number);
        Mate {
            color: if carrier { CARRIER } else { color },
            letter,
            yaw,
            carrier,
            vip: special && !carrier,
            marked: self.tracked.checked_shr(bit).unwrap_or(0) & 1 != 0,
            speaks: blink.is_some_and(|b| b.step(now, RADAR_BLINK_SECS)),
        }
    }
}

/// Tells everything the radar shows besides the player: living teammates, the bomb on the ground
/// for Terrorists, hostages for Counter-Terrorists and killed ones for all, like the original
/// (`client.dll` `0x1004d9e0`), the crosses of teammates, and the enemies the player saw.
pub(super) fn blips(
    hud: &HudView<'_>,
    extras: &HudExtrasContext<'_>,
    team: &Team<'_>,
    mut show: impl FnMut(Blip),
) {
    let state = hud.hud;
    let motion = extras.anim.map(|a| &a.radar);
    for cross in motion.iter().flat_map(|m| &m.crosses) {
        let left = 1.0 - (hud.now - cross.since) / CROSS_SECS;
        let color = if team.crew.has_mate(cross.number) {
            Some(team.color(cross.number).0)
        } else {
            team.enemies.then_some(ENEMY)
        };
        if let Some(color) = color.filter(|_| left > 0.0) {
            show(Blip {
                kind: BlipKind::Cross {
                    color,
                    left: left.min(1.0) as f32,
                },
                at: cross.at,
            });
        }
    }
    for sighting in motion
        .iter()
        .filter(|_| team.enemies)
        .flat_map(|m| m.enemies.values())
    {
        let left = 1.0 - (hud.now - sighting.last) / LOST_SECS;
        let kind = if sighting.now {
            BlipKind::Enemy
        } else {
            BlipKind::Lost {
                left: left.clamp(0.0, 1.0) as f32,
            }
        };
        show(Blip {
            kind,
            at: sighting.at,
        });
    }
    for dot in state.hostages.values() {
        let kind = if dot.killed {
            let lit = dot.blink.step(hud.now, RADAR_FAST_BLINK_SECS);
            lit.then_some(BlipKind::KilledHostage)
        } else {
            let own = team.name.eq_ignore_ascii_case("CT");
            (own && dot.blink.is_running()).then_some(BlipKind::Hostage)
        };
        if let Some(kind) = kind {
            show(Blip {
                kind,
                at: dot.origin,
            });
        }
    }
    if let Some((at, planted)) = state.bomb
        && team.name.eq_ignore_ascii_case("TERRORIST")
        && state.bomb_blink.is_running()
    {
        show(Blip {
            kind: BlipKind::Bomb { planted },
            at,
        });
    }
    for number in team.crew.mates() {
        let track = motion.and_then(|m| m.tracks.get(&number));
        let told = state.radar.get(&number).copied();
        let told = told.filter(|_| extras.watched.is_none());
        let Some(at) = track.map(|t| t.at).or(told) else {
            continue;
        };
        if state.players[&number].attrib & 1 != 0 {
            continue;
        }
        show(Blip {
            kind: BlipKind::Mate(team.mate(number, track.and_then(|t| t.yaw), hud.now)),
            at,
        });
    }
}

/// White, as wide as the disc, with a long thin point: where the player looks. `foot` is where it
/// begins, in radii of the disc.
fn draw_cap(ink: &mut Ink, at: Pos2, r: f32, ahead: Vec2, foot: f32) {
    let row = |along: f32, half: f32, part: f32| (r * along, r * half, part);
    let rows = [
        (foot * r - 1.0, 0.88 * r, 0.0),
        (foot * r, 0.88 * r, 1.0),
        row(0.66, 0.72, 1.0),
        row(0.88, 0.42, 1.0),
        row(1.1, 0.19, 1.0),
        row(1.32, 0.09, 0.9),
        row(2.15, 0.06, 0.0),
    ];
    ink.spindle(at, ahead, &rows, Color32::WHITE);
}

/// Half the height of the letter of a bomb place with its ground.
fn site_half(lens: &Lens) -> f32 {
    (lens.half * 0.062).max(6.0)
}

/// The letters of the bomb places, at the rim when a place is outside. The second makes room for
/// the first: places can lie above each other, or far away in the same direction.
pub(super) fn draw_sites(ink: &mut Ink, lens: &Lens, sites: impl Iterator<Item = (Vec3, Letter)>) {
    let half = site_half(lens);
    let mut first = None;
    for (at, letter) in sites {
        let mut at = lens.hold(lens.offset(at), half);
        if let Some(first) = first {
            at = beside(lens, first, at, half);
        }
        first.get_or_insert(at);
        draw_site(ink, lens.center + at, half, letter);
    }
}

/// `at`, moved away from `first` until both can be read.
pub(super) fn beside(lens: &Lens, first: Vec2, at: Vec2, half: f32) -> Vec2 {
    let apart = half * 2.0;
    let way = at - first;
    if way.length() >= apart {
        return at;
    }
    let way = if way.length() > 0.01 {
        way.normalized()
    } else {
        Vec2::DOWN
    };
    let moved = first + way * apart;
    if lens.beyond(moved, half + 2.0) <= 1.0 {
        return moved;
    }
    // No room further out: along the rim.
    let along = first.normalized().rot90();
    let along = if along.dot(way) < 0.0 { -along } else { along };
    lens.hold(first + along * apart, half)
}

/// The letter of a bomb place on a small dark ground.
fn draw_site(ink: &mut Ink, at: Pos2, half: f32, letter: Letter) {
    let (near, cut) = (half * 0.82, half * 0.3);
    let corners = [
        Vec2::new(near, half - cut),
        Vec2::new(near - cut, half),
        Vec2::new(cut - near, half),
        Vec2::new(-near, half - cut),
        Vec2::new(-near, cut - half),
        Vec2::new(cut - near, -half),
        Vec2::new(near - cut, -half),
        Vec2::new(near, cut - half),
    ];
    let ground = Color32::from_rgb(17, 17, 17).gamma_multiply(0.72);
    ink.area(&corners.map(|c| at + c), 0.0, ground);
    ink.letter(letter, at, half * 1.12, (half * 0.26).max(1.3), SITE);
}

/// The sign of the bomb: its case with the keys and the wire.
fn draw_charge(ink: &mut Ink, at: Pos2, r: f32, color: Color32) {
    let case = Rect::from_center_size(at + Vec2::new(0.0, r * 0.12), Vec2::new(r * 1.7, r));
    let corners = [
        case.left_top(),
        case.right_top(),
        case.right_bottom(),
        case.left_bottom(),
    ];
    ink.path(&corners, true, (r * 0.24).max(1.0), color);
    let line = at + Vec2::new(-r * 0.4, r * 0.12);
    ink.segment(line, line + Vec2::new(r * 0.5, 0.0), r * 0.3, color);
    let wire = [
        case.right_top() + Vec2::new(-r * 0.5, 0.0),
        case.right_top() + Vec2::new(-r * 0.4, -r * 0.4),
        case.right_top() + Vec2::new(r * 0.05, -r * 0.4),
    ];
    ink.path(&wire, false, (r * 0.2).max(1.0), color);
}

/// The square of the player with the bomb.
fn draw_carrier(ink: &mut Ink, at: Pos2, r: f32, color: Color32) {
    let (half, cut) = (r * 0.94, r * 0.28);
    let near = half - cut;
    let bend = cut * 0.3;
    let corner = |x: f32, y: f32| {
        let (sx, sy) = (x.signum(), y.signum());
        [
            at + Vec2::new(sx * half, sy * near),
            at + Vec2::new(sx * (half - bend), sy * (half - bend)),
            at + Vec2::new(sx * near, sy * half),
        ]
    };
    let [a, b, c] = corner(1.0, 1.0);
    let [d, e, f] = corner(-1.0, 1.0);
    let [g, h, i] = corner(-1.0, -1.0);
    let [j, k, l] = corner(1.0, -1.0);
    let square = [a, b, c, f, e, d, g, h, i, l, k, j];
    ink.area(&square, 1.2, SHADE);
    ink.area(&square, 0.0, color);
    draw_charge(
        ink,
        at + Vec2::new(0.0, r * 0.14),
        r * 0.66,
        DARK.gamma_multiply(0.75),
    );
}

/// The sign of a living player of the team, the own one too.
pub(super) fn draw_player(ink: &mut Ink, at: Pos2, r: f32, mate: &Mate, ahead: Option<Vec2>) {
    if mate.speaks || mate.marked {
        let ring = if mate.speaks { Color32::WHITE } else { RED };
        ink.disc(at, r + 3.0, ring);
    }
    if mate.carrier {
        draw_carrier(ink, at, r, mate.color);
    } else {
        ink.disc(at, r + 1.2, SHADE);
        ink.disc(at, r, mate.color);
        if mate.vip {
            ink.ring(at, r * 0.82, r * 0.36, VIP);
        }
        if let Some(letter) = mate.letter {
            // Behind the cap there is less room.
            let back = ahead.map_or(Vec2::ZERO, |ahead| ahead * -r * 0.22);
            ink.letter(letter, at + back, r * 0.95, (r * 0.24).max(1.2), DARK);
        }
    }
    if let Some(ahead) = ahead {
        draw_cap(ink, at, r, ahead, if mate.carrier { 0.55 } else { 0.46 });
    }
}

/// A triangle on the rim for a player outside of the panel.
fn draw_arrow(ink: &mut Ink, at: Pos2, r: f32, ahead: Vec2, color: Color32) {
    let side = ahead.rot90() * r * 1.3;
    let foot = at - ahead * r * 1.0;
    let corners = [at + ahead * r * 1.4, foot + side, foot - side];
    ink.area(&corners, 1.0, SHADE);
    ink.area(&corners, 0.0, color);
}

/// Points up or down over or under a sign: its player is on another floor.
fn draw_floor(ink: &mut Ink, at: Pos2, r: f32, dz: f32) {
    if dz.abs() <= OTHER_FLOOR {
        return;
    }
    let up = -dz.signum();
    let foot = at + Vec2::new(0.0, up * (r + 3.0));
    let half = Vec2::new(r * 0.8, 0.0);
    let bend = [
        foot - half,
        foot + Vec2::new(0.0, up * r * 0.5),
        foot + half,
    ];
    ink.path(&bend, false, 3.2, SHADE);
    ink.path(&bend, false, 1.5, Color32::from_gray(225));
}

fn draw_cross(ink: &mut Ink, at: Pos2, r: f32, color: Color32, alpha: f32) {
    for (width, color) in [(r * 0.55 + 2.0, SHADE), (r * 0.55, color)] {
        for d in [Vec2::new(r * 1.1, r), Vec2::new(r * 1.1, -r)] {
            ink.segment(at - d, at + d, width, color.gamma_multiply(alpha));
        }
    }
}

fn draw_hostage(ink: &mut Ink, at: Pos2, r: f32) {
    ink.disc(at, r + 1.2, SHADE);
    ink.disc(at, r, Color32::from_gray(238));
    ink.disc(at - Vec2::new(0.0, r * 0.32), r * 0.3, HOSTAGE);
    let shoulders = [(-0.5, 0.58), (-0.36, 0.16), (0.36, 0.16), (0.5, 0.58)];
    let shoulders = shoulders.map(|(x, y)| at + Vec2::new(x, y) * r);
    ink.area(&shoulders, 0.0, HOSTAGE);
}

pub(super) fn draw_blip(ink: &mut Ink, lens: &Lens, hud: &HudView<'_>, blip: &Blip, r: f32) {
    let dz = blip.at.z - hud.origin.z;
    if let BlipKind::Mate(mate) = &blip.kind {
        let ahead = mate
            .yaw
            .map(|yaw| lens.turn(glam::Vec2::from_angle(yaw.to_radians())));
        if let Some((at, out)) = lens.on_rim(blip.at) {
            // Nobody has told where one out of sight looks: the triangle points at them then.
            draw_arrow(ink, at, r, ahead.unwrap_or(out), mate.color);
        } else {
            let (at, _) = lens.place(blip.at, r - 2.0);
            draw_player(ink, at, r, mate, ahead);
            draw_floor(ink, at, r, dz);
        }
        return;
    }
    let (at, outside) = lens.place(blip.at, r);
    let r = if outside { r * 0.8 } else { r };
    match blip.kind {
        BlipKind::Mate(_) => {}
        BlipKind::Cross { color, left } => {
            // Whole at first, gone in the last third.
            draw_cross(ink, at, r * 0.95, color, (left * 3.0).min(1.0) * 0.95);
        }
        BlipKind::Enemy => {
            ink.disc(at, r + 1.2, SHADE);
            ink.disc(at, r, ENEMY);
            draw_floor(ink, at, r, dz);
        }
        BlipKind::Lost { left } => {
            // Whole at first, gone in the last half.
            let part = (left * 2.0).min(1.0) * 0.8;
            for (width, color) in [(r * 0.5 + 2.0, SHADE), (r * 0.5, ENEMY)] {
                let color = color.gamma_multiply(part);
                ink.letter(Letter::Question, at, r * 2.0, width, color);
            }
        }
        BlipKind::Hostage => {
            draw_hostage(ink, at, r);
            draw_floor(ink, at, r, dz);
        }
        BlipKind::KilledHostage => draw_cross(ink, at, r * 0.95, RED, 1.0),
        BlipKind::Bomb { planted } => {
            let period = if planted { 1.0 } else { 1.4 };
            let beat = (hud.now / period).fract() as f32;
            let color = if planted { RED } else { CARRIER };
            let lit = if planted {
                ink.ring(
                    at,
                    r * (1.0 + beat * 2.2),
                    1.6,
                    color.gamma_multiply(1.0 - beat),
                );
                1.0 - beat * 0.35
            } else if beat < 0.6 {
                1.0
            } else {
                0.3
            };
            let case = Rect::from_center_size(at, Vec2::new(r * 2.5, r * 2.1));
            let ground = [
                case.left_top(),
                case.right_top(),
                case.right_bottom(),
                case.left_bottom(),
            ];
            ink.area(&ground, 0.0, SHADE.gamma_multiply(lit));
            draw_charge(ink, at, r, color.gamma_multiply(lit));
            draw_floor(ink, at, r, dz);
        }
    }
}
