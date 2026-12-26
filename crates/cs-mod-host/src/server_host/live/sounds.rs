//! Sounds that everybody near hears.

use super::*;
use crate::natives::{SOUND_ATTENUATION, SOUND_PITCH};

pub(super) const FUNCTIONS: &[Function] =
    &[("sound_emit", Permission::Sound, Live, |c| c.sound_emit())];

impl Call<'_, '_> {
    /// `sound_emit(entity, sample, channel, volume, attenuation, pitch)`; what is left out is as the
    /// game plays most sounds. Whether it went out: not if a plugin stopped it, or the clients do
    /// not have it. In a hook in the middle of the game it goes out when the game is back.
    fn sound_emit(&mut self) -> Answer {
        let id = self.entity(0)?;
        let sound = PluginSound {
            sample: self.text(1)?,
            channel: self.sound_number(2, 0.0, 0.0, 7.0)? as u8,
            volume: self.sound_number(3, 1.0, 0.0, 1.0)?,
            attenuation: self.sound_number(4, SOUND_ATTENUATION, 0.0, 4.0)?,
            pitch: self.sound_number(5, SOUND_PITCH.into(), 1.0, 255.0)? as u8,
        };
        if self.game.is_none() && self.asking() {
            let there = self.eng.sound_index(&sound.sample).is_some();
            if there {
                let op = EngineOp::EmitSound {
                    ent_index: id.index,
                    channel: sound.channel,
                    sample: sound.sample,
                    volume: sound.volume,
                    attenuation: sound.attenuation,
                    pitch: sound.pitch,
                };
                apply_ops_core(self.core, None, self.eng, self.mod_id, vec![op]);
            }
            return Ok(there.into());
        }
        let sent = emit_plugin_sound(self.core, self.game.as_deref_mut(), self.eng, id, &sound);
        Ok(sent.into())
    }

    fn sound_number(&self, at: usize, usual: f32, least: f32, most: f32) -> Result<f32, LiveError> {
        let number = match self.arg(at) {
            LiveValue::None => usual,
            _ => self.float(at)?,
        };
        if (least..=most).contains(&number) {
            return Ok(number);
        }
        Err(self.wrong(at, &format!("between {least} and {most}")))
    }
}
