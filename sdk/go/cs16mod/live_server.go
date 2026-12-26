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
