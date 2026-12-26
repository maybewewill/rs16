//! What the radar remembers from one picture to the next.

use std::collections::BTreeMap;

use cs_clientcore::HudState;
use cs_clientcore::sound::SoundStart;
use glam::Vec3;

use super::RadarSettings;
use super::lens::RANGE;
use super::noise::{self, Noises};
use crate::ui::hud::screen_fade_alpha;
use crate::view::PlayerPose;

/// Seconds without a step after which the dots start anew.
const FORGET_SECS: f64 = 1.5;
/// Seconds until the cross of a dead teammate is gone.
pub(super) const CROSS_SECS: f64 = 7.0;
/// Seconds until the place where an enemy was seen last is forgotten.
pub(super) const LOST_SECS: f64 = 5.0;
/// The player saw an enemy die when they saw them this many seconds before.
const DEATH_SEEN_SECS: f64 = 0.3;
/// The alpha of a fade of the screen from which on nobody is recognized through it.
const BLIND: f32 = 64.0;
/// Seconds in which the zoom goes most of the way out and back.
const ZOOM_OUT_SECS: f64 = 0.12;
const ZOOM_BACK_SECS: f64 = 2.5;
/// Seconds the server leaves at least between two positions of a teammate.
const MESSAGE_SECS: f64 = 1.0;
/// A teammate who moved this far since the last message is due for the next one (the server sends
/// one after 64 units), and this many seconds later the server no longer tells about them.
const SILENT_WAY: f32 = 128.0;
const SILENT_SECS: f64 = 2.5;
/// Seconds in which a dot goes over to the entity of its player.
const CATCH_UP_SECS: f64 = 0.06;
/// A dot that is further off than this was not carried there by its player's feet.
const JUMP: f32 = 700.0;

/// Where the dot of a teammate is on its way.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Track {
    pub at: Vec3,
    /// Known while the player is in the frame.
    pub yaw: Option<f32>,
    /// The last position the server told.
    told: Vec3,
    from: Vec3,
    to: Vec3,
    started: f64,
    takes: f64,
    /// When the entity was last where the server had told, or the server told something new.
    agreed: f64,
}

impl Track {
    fn new(at: Vec3, told: Vec3, now: f64) -> Self {
        Self {
            at,
            yaw: None,
            told,
            from: at,
            to: at,
            started: now,
            takes: MESSAGE_SECS,
            agreed: now,
        }
    }

    /// Whether the server has stopped telling where the player is, for example when everybody
    /// became everybody's enemy. Then the entity gives nothing away either.
    fn is_silent(&mut self, pose: &PlayerPose, told: Vec3, now: f64) -> bool {
        if told != self.told || (pose.origin - told).length() < SILENT_WAY {
            self.agreed = now;
        }
        now - self.agreed > SILENT_SECS
    }

    fn follow(&mut self, pose: &PlayerPose, told: Vec3, now: f64, dt: f64) {
        let way = pose.origin - self.at;
        self.at = if way.length() > JUMP {
            pose.origin
        } else {
            pose.origin - way * (-dt / CATCH_UP_SECS).exp() as f32
        };
        self.yaw = Some(pose.yaw);
        // Without the entity the dot goes on from here, and only with a newer message.
        (self.told, self.from, self.to, self.started) = (told, self.at, self.at, now);
    }

    fn listen(&mut self, told: Vec3, now: f64) {
        self.yaw = None;
        if told != self.told {
            self.told = told;
            if (told - self.at).length() > JUMP {
                self.at = told;
            }
            // The next message comes about as late as this one.
            self.takes = (now - self.started).clamp(0.1, MESSAGE_SECS);
            (self.from, self.to, self.started) = (self.at, told, now);
        }
        let done = ((now - self.started) / self.takes).clamp(0.0, 1.0) as f32;
        self.at = self.from.lerp(self.to, done);
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Cross {
    pub number: u8,
    pub at: Vec3,
    pub since: f64,
}

/// Where the player saw an enemy last.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Sighting {
    pub at: Vec3,
    pub last: f64,
    /// They are still to be seen.
    pub now: bool,
}

/// Whose radar it is.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Eyes {
    pub number: u8,
    pub origin: Vec3,
    /// A spectator looks through them. The messages of the server are for the spectator then, not
    /// for this player.
    pub watched: bool,
}

/// The dots of the teammates between two pictures: the server tells where one is once a second,
/// and only what is in sight has an entity. And the noise the player made, and the enemies they saw.
#[derive(Debug, Clone, Default)]
pub struct RadarMotion {
    pub(super) tracks: BTreeMap<u8, Track>,
    pub(super) crosses: Vec<Cross>,
    pub(super) enemies: BTreeMap<u8, Sighting>,
    /// The zoom with `cl_radar_scale_dynamic`.
    pub(super) zoom: Option<f32>,
    noises: Noises,
    eyes: Eyes,
    /// What the server had told of players before the spectator began to watch this one.
    told_before: BTreeMap<u8, Vec3>,
    hud_resets: u32,
    last: f64,
    /// Seconds between the last two steps.
    dt: f64,
}

impl RadarMotion {
    /// A sound that starts now, told before the mixer drops it for its volume or for want of a
    /// device. `own` is the number of the player here; for a spectator the noise of the one they
    /// watch is shown.
    pub fn hear(&mut self, sound: &SoundStart, own: Option<u16>, now: f64) {
        let watched = self.eyes.watched.then_some(u16::from(self.eyes.number));
        let maker = watched.or(own);
        if let Some(reach) = noise::reach(sound, maker) {
            self.noises.start(reach, now);
        }
    }

    /// Where the player was in the last step.
    pub fn me(&self) -> Vec3 {
        self.eyes.origin
    }

    /// The rings of those noises: the radius of each in the world now, and how much of its colour
    /// is left.
    pub fn rings(&self, now: f64) -> impl Iterator<Item = (f32, f32)> {
        self.noises.rings(now)
    }

    /// The next picture.
    pub fn step(
        &mut self,
        settings: &RadarSettings,
        hud: &HudState,
        eyes: Eyes,
        poses: &[PlayerPose],
        now: f64,
    ) {
        // Also after a time without the radar: what it knew is old.
        let other = (eyes.number, eyes.watched) != (self.eyes.number, self.eyes.watched);
        if !(self.last..self.last + FORGET_SECS).contains(&now)
            || self.hud_resets != hud.hud_resets
            || other
        {
            let told_before = if eyes.watched && other {
                hud.radar.clone()
            } else {
                std::mem::take(&mut self.told_before)
            };
            *self = Self {
                hud_resets: hud.hud_resets,
                told_before,
                ..Self::default()
            };
        }
        self.eyes = eyes;
        let dt = now - std::mem::replace(&mut self.last, now);
        self.dt = dt;
        let team = hud.players.get(&eyes.number).map_or("", |p| &p.team);
        let crew = Crew::of(hud, eyes.number, team);
        self.tracks.retain(|n, _| crew.has_mate(*n));
        for number in crew.mates() {
            if hud.players[&number].attrib & 1 != 0 {
                if let Some(track) = self.tracks.remove(&number) {
                    self.crosses.push(Cross {
                        number,
                        at: track.at,
                        since: now,
                    });
                }
                continue;
            }
            let pose = poses.iter().find(|p| p.number == number);
            let told = hud.radar.get(&number).copied();
            let told = if eyes.watched {
                // The dead are told nothing, but what they see of the team may be shown.
                let news = told.filter(|at| self.told_before.get(&number) != Some(at));
                pose.map(|p| p.origin).or(news)
            } else {
                told
            };
            // A server that does not tell where teammates are wants no radar.
            let Some(told) = told else {
                self.tracks.remove(&number);
                continue;
            };
            let first = pose.map_or(told, |p| p.origin);
            let track = self
                .tracks
                .entry(number)
                .or_insert_with(|| Track::new(first, told, now));
            match pose {
                Some(pose) if track.is_silent(pose, told, now) => {
                    let agreed = track.agreed;
                    *track = Track::new(told, told, now);
                    track.agreed = agreed;
                }
                Some(pose) => track.follow(pose, told, now, dt),
                None => track.listen(told, now),
            }
        }
        self.look(hud, team, poses, now);
        self.crosses.retain(|c| now - c.since < CROSS_SECS);
        self.fit(settings, hud, team, eyes.origin);
    }

    /// Takes the enemies who are to be seen in the picture. Only [`PlayerPose::seen`] counts:
    /// where an enemy is that the client has but does not show is not looked at.
    fn look(&mut self, hud: &HudState, team: &str, poses: &[PlayerPose], now: f64) {
        let fade = hud.screen_fade.as_ref();
        let blind = fade.is_some_and(|fade| screen_fade_alpha(fade, now) > BLIND);
        let is_enemy = |other: &str| {
            let sides = ["CT", "TERRORIST"];
            let side = |team: &str| sides.iter().position(|s| s.eq_ignore_ascii_case(team));
            matches!((side(team), side(other)), (Some(a), Some(b)) if a != b)
        };
        self.enemies.retain(|number, sighting| {
            let Some(player) = hud.players.get(number).filter(|p| is_enemy(&p.team)) else {
                return false;
            };
            sighting.now = false;
            if player.attrib & 1 != 0 {
                if now - sighting.last < DEATH_SEEN_SECS {
                    self.crosses.push(Cross {
                        number: *number,
                        at: sighting.at,
                        since: now,
                    });
                }
                return false;
            }
            now - sighting.last < LOST_SECS
        });
        if blind {
            return;
        }
        for pose in poses.iter().filter(|p| p.seen) {
            let player = hud.players.get(&pose.number);
            if player.is_some_and(|p| p.attrib & 1 == 0 && is_enemy(&p.team)) {
                let sighting = Sighting {
                    at: pose.origin,
                    last: now,
                    now: true,
                };
                self.enemies.insert(pose.number, sighting);
            }
        }
    }

    /// `cl_radar_scale_dynamic`: as far out as teammates and the bomb need to be on the panel, at
    /// once, and slowly back.
    fn fit(&mut self, settings: &RadarSettings, hud: &HudState, team: &str, me: Vec3) {
        if !settings.dynamic {
            self.zoom = None;
            return;
        }
        let bomb = hud
            .bomb
            .filter(|_| team.eq_ignore_ascii_case("TERRORIST") && hud.bomb_blink.is_running());
        let held = self.tracks.values().map(|t| t.at);
        let far = held
            .chain(bomb.map(|(at, _)| at))
            .map(|at| (at - me).truncate().length())
            .fold(1.0, f32::max);
        // The least the cvar can be.
        let wanted = (RANGE * 0.92 / far).clamp(0.25, settings.zoom.max(0.25));
        self.zoom = Some(self.zoom.map_or(wanted, |zoom| {
            let secs = if wanted < zoom {
                ZOOM_OUT_SECS
            } else {
                ZOOM_BACK_SECS
            };
            wanted + (zoom - wanted) * (-self.dt / secs).exp() as f32
        }));
    }
}

/// The players of a team by their numbers, dead ones too.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Crew {
    /// Bit `n` for player `n`.
    all: u64,
    me: u8,
}

impl Crew {
    pub fn of(hud: &HudState, local_number: u8, team: &str) -> Self {
        let mut all = 0;
        for (number, player) in &hud.players {
            if *number < 64 && !team.is_empty() && player.team.eq_ignore_ascii_case(team) {
                all |= 1 << number;
            }
        }
        Self {
            all,
            me: local_number,
        }
    }

    pub fn has_mate(self, number: u8) -> bool {
        number != self.me && number < 64 && self.all >> number & 1 != 0
    }

    /// All but the player.
    pub fn mates(self) -> impl Iterator<Item = u8> {
        (0..64).filter(move |n| self.has_mate(*n))
    }

    /// How many the team has, the player and the dead with them.
    pub fn size(self) -> usize {
        self.all.count_ones() as usize
    }

    /// How many of the team come before a player: the same in every client.
    pub fn place_of(self, number: u8) -> usize {
        let before = (1u64 << number.min(63)) - 1;
        (self.all & before).count_ones() as usize
    }
}
