//go:build wasm

package cs16mod

// PlayerData is values with names for each player. They are saved under the id of the player; who
// has none (a bot, everybody on a LAN server) keeps them until they leave. With a Name every
// plugin can open them, without one they belong to this plugin.
//
//	var data cs16mod.PlayerData
//	// While the plugin is loaded: the fields with their defaults, which also give the types.
//	data.Open(cs16mod.Fields{"points": 0, "skin": ""})
//	// Later:
//	data.Add(player, "points", 10)
type PlayerData struct{ Name string }

// Fields are names with their defaults.
type Fields map[string]any

func (d PlayerData) store() any {
	if d.Name == "" {
		return nil
	}
	return d.Name
}

// Open declares the fields.
func (d PlayerData) Open(fields Fields) error {
	args := []any{d.store()}
	for name, value := range fields {
		args = append(args, name, value)
	}
	_, err := Live("data_open", args...)
	return err
}

// Int, Float, Text and Bool read a field.
func (d PlayerData) Int(p Player, field string) (int64, error) {
	return liveAs[int64]("data_get", d.store(), p, field)
}

func (d PlayerData) Float(p Player, field string) (float32, error) {
	return liveAs[float32]("data_get", d.store(), p, field)
}

func (d PlayerData) Text(p Player, field string) (string, error) {
	return liveAs[string]("data_get", d.store(), p, field)
}

func (d PlayerData) Bool(p Player, field string) (bool, error) {
	return liveBool("data_get", d.store(), p, field)
}

func (d PlayerData) Set(p Player, field string, value any) error {
	_, err := Live("data_set", d.store(), p, field, value)
	return err
}

// Add adds to a number.
func (d PlayerData) Add(p Player, field string, amount any) error {
	_, err := Live("data_add", d.store(), p, field, amount)
	return err
}

// Saved tells whether the values are there when the player comes again.
func (d PlayerData) Saved(p Player) (bool, error) {
	return liveBool("data_saved", d.store(), p)
}
