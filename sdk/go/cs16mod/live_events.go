//go:build wasm

package cs16mod

import "unsafe"

// ClassOnly says that the hook of this module is only for entities of this class, and of others named
// the same way: "think", "touch" (either of the two), "entity_use", "entity_sound", "set_model",
// "spawn_entity" and "map_key_values", while the module is loaded. Without it the server calls the
// module for each entity.
func ClassOnly(hook, classname string) error {
	_, err := Live("class_only", hook, classname)
	return err
}

// LogParts has the parts of the line in the hook HookLogEvent, which is whole in HookText(0):
// Team "CT" scored "3" with "5" players has seven.
func LogParts() []string {
	buf := make([]byte, 4096)
	n := rawHookArgBytes(unsafe.Pointer(&buf[0]), int32(len(buf)))
	if n <= 0 || int(n) > len(buf) {
		return nil
	}
	value, _, err := readLive(buf[:n])
	all, _ := value.([]any)
	if err != nil {
		return nil
	}
	parts := make([]string, 0, len(all))
	for _, part := range all {
		text, _ := part.(string)
		parts = append(parts, text)
	}
	return parts
}
