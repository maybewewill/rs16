//go:build wasm

package cs16mod

// Commands: of a player's client, in a player's name, the plugins' own and whom an admin means.

// ClientCmd makes the client run text as typed into its console.
func (p Player) ClientCmd(text string) error {
	_, err := Live("player_client_cmd", p, text)
	return err
}

// RunCommand makes the server take the words as a command the player has sent.
func (p Player) RunCommand(words ...string) error {
	args := []any{p}
	for _, word := range words {
		args = append(args, word)
	}
	_, err := Live("player_run_command", args...)
	return err
}

// HasAccess says whether the player may use a command that needs flags; who may not is told so.
func (p Player) HasAccess(flags uint32) (bool, error) {
	n, err := liveAs[int64]("command_access", p, int64(flags))
	return n != 0, err
}

// AddCommand lists a command of this plugin for Commands. It works while the module is loaded.
func AddCommand(name string, console bool, description string, flags uint32) error {
	_, err := Live("command_add", name, console, description, int64(flags))
	return err
}

// Commands lists the commands of every plugin: name, description, flags, console, plugin.
func Commands() ([]any, error) { return liveAs[[]any]("commands") }

// The flags of FindTarget, as AMX Mod X's cmd_target.
const (
	TargetObeyImmunity uint32 = 1 << iota
	TargetAllowSelf
	TargetOnlyAlive
	TargetNoBots
)

// FindTarget gives the one player word names, or nothing and the admin reads why. The admin may
// be nil for the server's console.
func FindTarget(admin *Player, word string, flags uint32) (any, error) {
	return Live("find_target", playerOrNil(admin), word, int64(flags))
}

// ShowActivity tells the players what an admin has done, as amx_show_activity says.
func ShowActivity(admin *Player, text string) error {
	_, err := Live("show_activity", playerOrNil(admin), text)
	return err
}

func playerOrNil(player *Player) any {
	if player == nil {
		return nil
	}
	return *player
}
