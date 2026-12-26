//go:build wasm

// Looks at a floor, at an entity of another plugin and at the times. The plugin in Rust does the
// same.
package main

import (
	"fmt"

	sdk "github.com/maybewewill/rs16/sdk/go/cs16mod"
)

func main() {}

func init() {
	sdk.OnInit(func() int32 {
		sdk.TimerRepeat(500, 1, 0)
		return 0
	})
	sdk.OnTimer(1, func(int32) sdk.HookAction {
		sdk.StorageSet("said", look())
		return sdk.Continue
	})
}

func look() string {
	start, end := sdk.Vec3{X: -608, Y: -64, Z: 40}, sdk.Vec3{X: -608, Y: -64, Z: -40}
	said, err := sdk.TraceTexture(start, end, 0)
	if err != nil {
		return err.Error()
	}
	up, _ := sdk.TraceTexture(end, end, 0)
	said += fmt.Sprintf(" %q", up)
	made, _ := sdk.EntitiesByClass("info_target")
	for _, e := range made {
		maker, _ := e.Maker()
		said += " " + maker
	}
	starts, _ := sdk.EntitiesByClass("info_player_start")
	nobody, err := starts[0].Maker()
	said += fmt.Sprintf(" %q %v", nobody, err)
	times, _ := sdk.CallTimes()
	for _, t := range times {
		if t.Plugin == "looking_go" {
			said += fmt.Sprint(" ", t.What, " ", t.Calls, " ", t.Ms > 0 && t.Worst >= t.Ms)
		}
	}
	return said
}
