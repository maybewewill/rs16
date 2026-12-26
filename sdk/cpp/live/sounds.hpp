// Sounds that everybody near hears.

#pragma once

namespace cs16 {

/// A sound for a player or an entity to make; cs16_precache_sound it while the plugin is loaded.
///
///     cs16::Sound("weapons/c4_beep1.wav").pitch(140).emit(player);
class Sound {
public:
    explicit Sound(StrView sample) : sample_(sample) {}

    /// 0 to 7: a new sound ends the one on the same channel of the entity, except on 0.
    Sound &channel(int32_t channel) { return channel_ = channel, *this; }
    /// 0 to 1, which is usual.
    Sound &volume(float volume) { return volume_ = volume, *this; }
    /// 0 is heard everywhere, 0.8 is usual, up to 4 for next to it only.
    Sound &attenuation(float attenuation) { return attenuation_ = attenuation, *this; }
    /// 1 to 255: below 100 lower and slower, above higher and faster.
    Sound &pitch(int32_t pitch) { return pitch_ = pitch, *this; }

    /// `integer()` is 1 if it went out: not if a plugin stopped it, or the clients do not have it.
    /// In a hook in the middle of the game, like `entity_sound`, it goes out when the game is back.
    live::Answer emit(Player player) const { return send(live::Args().entity(player.edict_index())); }
    live::Answer emit(Entity entity) const { return send(live::Args().entity(entity.handle)); }

private:
    live::Answer send(live::Args args) const {
        args.text(sample_).integer(channel_).number(volume_).number(attenuation_).integer(pitch_);
        return {"sound_emit", args};
    }

    StrView sample_;
    int32_t channel_ = 0;
    float volume_ = 1.0f;
    float attenuation_ = 0.8f;
    int32_t pitch_ = 100;
};

} // namespace cs16
