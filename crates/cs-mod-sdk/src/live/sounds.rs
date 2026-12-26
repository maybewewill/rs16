//! Sounds that everybody near hears.

use cs_mod_api::LiveValue;

use super::{Answer, ask};
use crate::bridge::HostBridge;

/// A sound for a player or an entity to make; `precache_sound` it while the module is loaded.
///
/// ```ignore
/// Sound::new("weapons/c4_beep1.wav").pitch(140).emit(host, player)?;
/// ```
#[derive(Debug, Clone)]
pub struct Sound {
    sample: String,
    channel: LiveValue,
    volume: LiveValue,
    attenuation: LiveValue,
    pitch: LiveValue,
}

impl Sound {
    pub fn new(sample: &str) -> Self {
        Self {
            sample: sample.to_string(),
            channel: LiveValue::None,
            volume: LiveValue::None,
            attenuation: LiveValue::None,
            pitch: LiveValue::None,
        }
    }

    /// 0 to 7: a new sound ends the one on the same channel of the entity, except on 0.
    pub fn channel(mut self, channel: u8) -> Self {
        self.channel = channel.into();
        self
    }

    /// 0 to 1, which is usual.
    pub fn volume(mut self, volume: f32) -> Self {
        self.volume = volume.into();
        self
    }

    /// 0 is heard everywhere, 0.8 is usual, up to 4 for next to it only.
    pub fn attenuation(mut self, attenuation: f32) -> Self {
        self.attenuation = attenuation.into();
        self
    }

    /// 1 to 255: below 100 lower and slower, above higher and faster.
    pub fn pitch(mut self, pitch: u8) -> Self {
        self.pitch = pitch.into();
        self
    }

    /// Whether it went out: not if a plugin stopped it, or the clients do not have it. In a hook in
    /// the middle of the game, like `EntitySound`, it goes out when the game is back.
    pub fn emit(self, host: &mut impl HostBridge, from: impl Into<LiveValue>) -> Answer<bool> {
        let Self {
            sample,
            channel,
            volume,
            attenuation,
            pitch,
        } = self;
        let args = [
            from.into(),
            sample.into(),
            channel,
            volume,
            attenuation,
            pitch,
        ];
        ask(host, "sound_emit", &args)
    }
}
