//go:build wasm

package cs16mod

// TraceTexture gives the texture that the line from start to end meets, as the map calls it: of the
// world, or of entity if that has a brush model. It is empty if there is none.
func TraceTexture(start, end Vec3, entity Entity) (string, error) {
	return liveAs[string]("trace_texture", start, end, entity)
}

// Maker gives the plugin that made the entity; empty for what is of the map or of the game.
func (e Entity) Maker() (string, error) { return liveAs[string]("ent_maker", e) }

// CallTime is about the calls of one plugin for one reason in the last whole second.
type CallTime struct {
	Plugin string
	What   string // the name of the hook, timer, command, menu; of an AMXX plugin the public function
	Calls  int64
	Ms     float32 // for each frame, without what other plugins did meanwhile
	Worst  float32 // milliseconds of the longest call
}

// CallTimes says how long the plugins take, the most expensive call first. The server measures from
// the first question on, so the list is empty for a second, and stops 5 seconds after the last one.
func CallTimes() ([]CallTime, error) {
	rows, err := liveAs[[]any]("call_times")
	out := make([]CallTime, 0, len(rows))
	for _, item := range rows {
		row, ok := item.([]any)
		if !ok || len(row) != 5 {
			continue
		}
		var t CallTime
		t.Plugin, _ = row[0].(string)
		t.What, _ = row[1].(string)
		t.Calls, _ = row[2].(int64)
		t.Ms, _ = row[3].(float32)
		t.Worst, _ = row[4].(float32)
		out = append(out, t)
	}
	return out, err
}
