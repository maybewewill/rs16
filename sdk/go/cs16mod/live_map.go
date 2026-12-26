//go:build wasm

package cs16mod

// MapKeys has the keys and values of the entity in the hook HookMapKeyValues, before it is made. Its
// class is in HookText(0), its number in HookInt(0).
func MapKeys() (map[string]string, error) {
	texts, err := liveAs[[]any]("map_keys")
	keys := map[string]string{}
	for i := 0; i+1 < len(texts); i += 2 {
		key, _ := texts[i].(string)
		keys[key], _ = texts[i+1].(string)
	}
	return keys, err
}

// SetMapKey changes or adds a key in that hook, RemoveMapKey takes one away.
func SetMapKey(key, value string) error {
	_, err := Live("map_key_set", key, value)
	return err
}

func RemoveMapKey(key string) error {
	_, err := Live("map_key_set", key, nil)
	return err
}

// SetLights sets the light of the whole map from a, dark, to z, bright, one letter for a tenth of a
// second. An empty pattern gives the map its own light back.
func SetLights(pattern string) error { return SetLightStyle(0, pattern) }

// SetLightStyle does the same for one light style, 0 to 63: lamps of the map can have their own.
func SetLightStyle(style int, pattern string) error {
	var light any
	if pattern != "" {
		light = pattern
	}
	_, err := Live("light_style", light, style)
	return err
}
