//go:build wasm

package cs16mod

// Message is a message of the game or, as temp_entity, weapon_anim, room_type and intermission, of
// the engine. The server refuses what the original client could not read.
//
//	cs16mod.Message{Name: "ScreenFade", Values: []any{4096, 1024, 0, 255, 0, 0, 120}, To: player}.Send()
//
// The hook is HookUserMessage with the name of the message in HookText(0) and the slot of its
// player, or -1, in HookInt(0). MessageOnly keeps the other messages away.
type Message struct {
	Name string
	// Numbers, texts, a Vec3 for three coordinates, the name of a precached model for its number.
	Values []any
	// A Player, a []any of them, a Vec3 for everybody who can see this place, or nil for everybody.
	To any
	// Everybody who can hear something from the place, not only who can see it.
	Heard bool
	// It may get lost: for effects that nobody misses.
	Unreliable bool
	// Other plugins hear of it as if the game had sent it.
	Hooks bool
}

func (m Message) Send() error {
	values := m.Values
	if values == nil {
		values = []any{}
	}
	_, err := Live("message_send", m.Name, values, m.To, !m.Unreliable, m.Heard, m.Hooks)
	return err
}

// MessageOnly says that the hook of this module is for this message, and for others named the same
// way. While the module is loaded.
func MessageOnly(name string) error {
	_, err := Live("message_only", name)
	return err
}

// MessageValues has the values of the message, in the hook.
func MessageValues() ([]any, error) { return liveAs[[]any]("message_args") }

// SetMessageValue changes a value of the message, in the hook before it is sent.
func SetMessageValue(index int, value any) error {
	_, err := Live("message_set", index, value)
	return err
}
