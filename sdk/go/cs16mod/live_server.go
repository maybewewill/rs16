//go:build wasm

package cs16mod

// ServerInfo is a key of serverinfo, which everybody can ask the server for; nil without it.
func ServerInfo(key string) (any, error) { return Live("server_info", key) }

// SetServerInfo changes the cvar of this name, too, if there is one. An empty value takes the key
// out.
func SetServerInfo(key, value string) error {
	_, err := Live("server_info_set", key, value)
	return err
}

// LocalInfo is a key of localinfo, which only the server and its plugins see; nil without it. It
// lasts until the server ends.
func LocalInfo(key string) (any, error) { return Live("local_info", key) }

// SetLocalInfo sets a key of localinfo. An empty value takes it out.
func SetLocalInfo(key, value string) error {
	_, err := Live("local_info_set", key, value)
	return err
}

// IsMapValid says whether the server has this map.
func IsMapValid(name string) (bool, error) { return liveBool("map_valid", name) }

// IsDedicatedServer is false in a game that a player hosts in its own client.
func IsDedicatedServer() (bool, error) { return liveBool("server_dedicated") }

// GameName is what the list of servers shows as the game.
func GameName() (string, error) { return liveAs[string]("game_name") }

// SetGameName takes at most 63 bytes. The name lasts until the module is unloaded; an empty one
// gives the game its own again.
func SetGameName(name string) error {
	_, err := Live("game_name_set", name)
	return err
}

// OnPause calls fn before this module is paused.
func OnPause(fn func()) error { return hear("on_pause", fn) }

// OnUnpause calls fn when this module goes on after a pause.
func OnUnpause(fn func()) error { return hear("on_unpause", fn) }

func hear(call string, fn func()) error {
	_, err := liveFunc(call, 0, func([]any) Reply { fn(); return nil })
	return err
}
