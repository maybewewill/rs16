//go:build wasm

package cs16mod

// Sound is a sound for a player or an entity to make; PrecacheSound it while the module is loaded.
// What is left at 0 is as the game plays most sounds.
//
//	cs16mod.Sound{Sample: "weapons/c4_beep1.wav", Pitch: 140}.Emit(player)
type Sound struct {
	Sample string
	// 0 to 7: a new sound ends the one on the same channel of the entity, except on 0.
	Channel int
	// Up to 1, which is usual.
	Volume float32
	// 0.8 is usual, up to 4 for next to it only. For everywhere, use a very small number.
	Attenuation float32
	// 1 to 255, 100 is usual: below lower and slower, above higher and faster.
	Pitch int
}

// Emit lets a Player or an Entity make the sound. It says whether it went out: not if a plugin
// stopped it, or the clients do not have it. In a hook in the middle of the game, like
// HookEntitySound, it goes out when the game is back.
func (s Sound) Emit(from any) (bool, error) {
	or := func(set bool, x any) any {
		if set {
			return x
		}
		return nil
	}
	return liveBool("sound_emit", from, s.Sample, s.Channel, or(s.Volume != 0, s.Volume),
		or(s.Attenuation != 0, s.Attenuation), or(s.Pitch != 0, s.Pitch))
}
