//go:build wasm

package cs16mod

// Field reads a field of what the hook is about: in HookRunUsercmd the command of the player, in
// HookUpdateClientData what a client is told of its own player, in HookAddToFullPack what it is told
// of an entity. The guide has the names. Whole numbers are int64.
func Field(name string) (any, error) { return Live("field_get", name) }

// SetField changes it: the command in the hook before, the others in the hook after. A model can be
// given by its name. The server refuses what the original client could not draw.
func SetField(name string, value any) error {
	_, err := Live("field_set", name, value)
	return err
}
