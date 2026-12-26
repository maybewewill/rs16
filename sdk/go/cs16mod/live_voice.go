//go:build wasm

package cs16mod

// Who hears whose voice, past the rules of the game (sv_alltalk, teams, the dead). What a player
// muted with its own client stays muted. It counts from the next look of the game on, every 0.3
// seconds.
const (
	VoiceNormal = 0
	// VoiceMuted: nobody hears the player.
	VoiceMuted = 1
	// VoiceAll: everybody hears the player.
	VoiceAll = 2
	// VoiceListenAll: the player hears everybody.
	VoiceListenAll = 4
)

// Voice is a sum of the flags above.
func (p Player) Voice() (int64, error) { return liveAs[int64]("voice_get", p) }

// SetVoice takes a sum of the flags above.
func (p Player) SetVoice(flags int) error {
	_, err := Live("voice_set", p, flags)
	return err
}

// LetHear decides for these two, before the flags.
func (p Player) LetHear(other Player, yes bool) error {
	_, err := Live("voice_let_hear", p, other, yes)
	return err
}

// HearByRules lets the rules decide for these two again.
func (p Player) HearByRules(other Player) error {
	_, err := Live("voice_let_hear", p, other, nil)
	return err
}
