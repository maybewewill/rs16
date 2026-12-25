//! The rings around the player: how far the noise they just made can be heard.

use cs_clientcore::sound::SoundStart;

use crate::audio::mixer::hearing_distance;

/// Seconds a ring grows, and until it is gone.
const GROW_SECS: f64 = 0.5;
const GONE_SECS: f64 = 0.85;
/// Noises as far as each other within this time are one ring, for the shots of a rifle.
const SAME_SECS: f64 = 0.11;
/// Twice as wide as a map can be.
const MOST: f32 = 16_384.0;

/// How far a sound of `maker` can be heard by others, `None` for one that is no noise of theirs.
/// It is asked about the sounds the server, the events of the weapons and the movement start: those
/// others hear too. What only the player hears (the gun in the hands, menus, the radio) comes from
/// elsewhere, but for the clicks of the Geiger counter.
pub(super) fn reach(sound: &SoundStart, maker: Option<u16>) -> Option<f32> {
    let own = maker == Some(sound.entity) && sound.entity > 0;
    if !own || sound.is_stop() || sound.is_alter() || sound.pitch == 0 {
        return None;
    }
    let name = sound.name.as_deref()?;
    if name.starts_with("player/geiger") {
        return None;
    }
    let (volume, attenuation) = if sound.from_demo {
        (sound.attenuation, sound.volume)
    } else {
        (sound.volume, sound.attenuation)
    };
    // One without an end is over the rim at once.
    let reach = hearing_distance(volume, attenuation).min(MOST);
    (reach > 0.0).then_some(reach)
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Noise {
    since: f64,
    reach: f32,
}

/// The last few noises.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Noises {
    list: [Option<Noise>; 8],
    next: usize,
}

impl Noises {
    pub fn start(&mut self, reach: f32, now: f64) {
        let same = |n: &Noise| {
            (now - SAME_SECS..=now).contains(&n.since) && (n.reach / reach - 1.0).abs() < 0.05
        };
        if self.list.iter().flatten().any(same) {
            return;
        }
        self.list[self.next] = Some(Noise { since: now, reach });
        self.next = (self.next + 1) % self.list.len();
    }

    pub fn rings(&self, now: f64) -> impl Iterator<Item = (f32, f32)> {
        self.list.iter().flatten().filter_map(move |noise| {
            let age = now - noise.since;
            if !(0.0..GONE_SECS).contains(&age) {
                return None;
            }
            let grown = 1.0 - (1.0 - (age / GROW_SECS).min(1.0)).powi(3);
            let left = 1.0 - (age / GONE_SECS).powi(2);
            Some((noise.reach * grown as f32, left as f32))
        })
    }
}
