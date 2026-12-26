//go:build wasm

package cs16mod

// PluginInfo is a plugin of the server, in any language.
type PluginInfo struct {
	// ID is the id, or the file name of an AMX Mod X plugin.
	ID, Title, Version string
	// Language is python, rust, c++, go or amxx.
	Language string
	// Status is running, paused, stopped or error.
	Status string
	// Cvars are the names of the cvars it made.
	Cvars []string
}

// Plugins lists them in the order they were loaded, those of AMX Mod X last.
func Plugins() ([]PluginInfo, error) {
	all, err := liveAs[[]any]("plugins")
	plugins := make([]PluginInfo, 0, len(all))
	for _, one := range all {
		row, _ := one.([]any)
		if len(row) != 6 {
			continue
		}
		var words [5]string
		for i := range words {
			words[i], _ = row[i].(string)
		}
		plugin := PluginInfo{words[0], words[1], words[2], words[3], words[4], nil}
		cvars, _ := row[5].([]any)
		for _, cvar := range cvars {
			if name, ok := cvar.(string); ok {
				plugin.Cvars = append(plugin.Cvars, name)
			}
		}
		plugins = append(plugins, plugin)
	}
	return plugins, err
}
