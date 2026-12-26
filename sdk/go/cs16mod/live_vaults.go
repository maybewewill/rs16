//go:build wasm

package cs16mod

// Vault has values with a name that know how old they are. It is there from the first use on, for
// all plugins, those of AMXX too (nvault), and outlives the server.
type Vault string

// Get is false if there is no such value.
func (v Vault) Get(key string) (string, bool, error) {
	value, err := Live("vault_get", string(v), key)
	text, ok := value.(string)
	return text, ok, err
}

// Set writes a value with the time of now.
func (v Vault) Set(key, value string) error {
	_, err := Live("vault_set", string(v), key, value)
	return err
}

// Keep writes a value that has no time: Prune leaves it.
func (v Vault) Keep(key, value string) error {
	_, err := Live("vault_set", string(v), key, value, true)
	return err
}

// Remove is false if the value was not there.
func (v Vault) Remove(key string) (bool, error) { return liveBool("vault_remove", string(v), key) }

// Keys are the names of the values in their order, at most 4096.
func (v Vault) Keys() ([]string, error) {
	all, err := liveAs[[]any]("vault_keys", string(v))
	keys := make([]string, 0, len(all))
	for _, key := range all {
		if key, ok := key.(string); ok {
			keys = append(keys, key)
		}
	}
	return keys, err
}

// Written is when the value was written, in seconds since 1970, and 0 if it has no time. It is
// false if there is no such value.
func (v Vault) Written(key string) (int64, bool, error) {
	value, err := Live("vault_written", string(v), key)
	at, ok := value.(int64)
	return at, ok, err
}

// Touch gives a value the time of now. It is false if there is no such value.
func (v Vault) Touch(key string) (bool, error) { return liveBool("vault_touch", string(v), key) }

// Prune removes the values written before a time, in seconds since 1970, and says how many.
func (v Vault) Prune(before int64) (int64, error) {
	return liveAs[int64]("vault_prune", string(v), before)
}
