//go:build wasm

// The scenario of live_entities.rs in Go; the plugin in Rust does the same.
package main

import (
	"fmt"

	sdk "github.com/maybewewill/rs16/sdk/go/cs16mod"
)

func main() {}

func init() {
	sdk.OnInit(func() int32 {
		// Done when the map starts.
		if e, err := sdk.CreateEntity("info_target"); e != 0 || err != nil {
			return 1
		}
		if _, err := sdk.EntitiesByClass("info_target"); err == nil {
			return 2
		}
		sdk.TimerAfter(500, 1, 0)
		return 0
	})
	sdk.OnTimer(1, func(int32) sdk.HookAction {
		sdk.StorageSet("said", scenario())
		return sdk.Continue
	})
}

func scenario() string {
	var failed error
	check := func(err error) {
		if failed == nil {
			failed = err
		}
	}
	early, err := sdk.EntitiesByClass("info_target")
	check(err)
	e, err := sdk.CreateEntity("info_target")
	check(err)
	check(e.Set("origin", sdk.Vec3{X: 100, Z: 500}))
	check(e.Set("netname", "crate"))
	check(e.Set("iuser2", -7))
	check(e.Set("euser1", e))
	check(e.Set("solid", 2))
	check(e.SetSize(sdk.Vec3{X: -8, Y: -8, Z: -8}, sdk.Vec3{X: 8, Y: 8, Z: 8}))
	origin, err := e.Get("origin")
	check(err)
	name, err := e.Get("netname")
	check(err)
	number, err := e.Get("iuser2")
	check(err)
	itself, err := e.Get("euser1")
	check(err)
	near, err := sdk.EntitiesInSphere(sdk.Vec3{X: 90, Z: 500}, 50, "info_target")
	check(err)
	start, end := sdk.Vec3{Z: 500}, sdk.Vec3{X: 200, Z: 500}
	hit, err := sdk.TraceLineFull(start, end, sdk.IgnoreNothing, 0)
	check(err)
	miss, err := sdk.TraceLineFull(start, end, sdk.IgnoreNothing, e)
	check(err)
	check(e.Remove())
	if failed != nil {
		return failed.Error()
	}
	gone := e.Set("netname", "ghost")
	x := origin.(sdk.Vec3).X
	return fmt.Sprint(len(early), " ", x, " ", name, " ", number, " ", itself == any(e), " ",
		len(near) == 1 && near[0] == e, " ", hit.Entity == e, " ", miss.Entity == 0, " ",
		e.Valid(), " ", gone)
}
