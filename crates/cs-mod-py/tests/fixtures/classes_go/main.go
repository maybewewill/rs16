//go:build wasm

// The classes in Go: each function does what the test of its class expects. The plugin in Rust
// does the same.
package main

import (
	"fmt"

	sdk "github.com/cs16-rs/cs16-rs/sdk/go/cs16mod"
)

func main() {}

func note(key, word string) {
	before, _ := sdk.StorageGet(key)
	sdk.StorageSet(key, before+word+" ")
}

func told(key string, err error) {
	if err != nil {
		note(key, err.Error())
	}
}

func tasks() {
	runs := 0
	_, err := sdk.Scheduler{}.Every(0.1, 3, func() {
		runs++
		note("tasks", fmt.Sprintf("tick%d", runs))
	})
	told("tasks", err)
	// Asked for in a task, for a player.
	_, err = sdk.Scheduler{}.After(1, bound)
	told("tasks", err)
}

func bound() {
	_, err := sdk.Scheduler{}.AfterFor(sdk.NewPlayer(0), 0, func(p sdk.Player) {
		note("tasks", fmt.Sprintf("slot%d", p.Slot))
	})
	told("tasks", err)
	task, err := sdk.Scheduler{Name: "door"}.After(9, func() { note("tasks", "never") })
	told("tasks", err)
	door := sdk.TaskNamed("door")
	there, _ := door.Exists()
	left, _ := task.Left()
	gone, _ := task.Cancel()
	still, _ := door.Exists()
	note("tasks", fmt.Sprintf("%t Some(%.1f) %t", there, left, gone && !still))
	if _, err = (sdk.Scheduler{}).After(-1, bound); err != nil {
		note("tasks", "refused")
	}
}

var (
	own  sdk.PlayerData
	bank = sdk.PlayerData{Name: "bank"}
)

func data() {
	told("data", own.Open(sdk.Fields{"points": 0, "skin": "none"}))
	told("data", bank.Open(sdk.Fields{"share": float32(0.25)}))
	_, err := sdk.Scheduler{}.After(0.9, values)
	told("data", err)
}

func values() {
	p := sdk.NewPlayer(0)
	points, err := own.Int(p, "points")
	told("data", err)
	skin, err := own.Text(p, "skin")
	told("data", err)
	note("data", fmt.Sprintf("%d %s", points, skin))
	told("data", own.Set(p, "points", 5))
	told("data", own.Set(p, "skin", "pirate"))
	told("data", own.Add(p, "points", 10))
	told("data", bank.Add(p, "share", float32(0.25)))
	points, _ = own.Int(p, "points")
	skin, _ = own.Text(p, "skin")
	share, _ := bank.Float(p, "share")
	saved, _ := own.Saved(p)
	note("data", fmt.Sprintf("%d %s %g %t", points, skin, share, saved))
	if own.Set(p, "points", "many") != nil {
		note("data", "refused")
	}
}

var skins = sdk.Skins{Command: "/skins"}

func openSkins() {
	told("skins", skins.Open("Skins"))
	told("skins", skins.Add(sdk.Skin{Name: "Arctic", Model: "arctic"}))
	_, err := sdk.Scheduler{}.After(0.8, func() {
		p := sdk.NewPlayer(0)
		if name, err := skins.Chosen(p, ""); err == nil && name == "" {
			note("skins", "none")
		}
		told("skins", skins.Choose(p, "Arctic", ""))
		name, err := skins.Chosen(p, "")
		told("skins", err)
		note("skins", name)
		told("skins", skins.Show(p))
		if skins.Choose(p, "Arctic", "ak47") != nil {
			note("skins", "refused")
		}
	})
	told("skins", err)
}

func yes(ok bool, err error) string {
	if ok && err == nil {
		return "true"
	}
	return "false"
}

func zones() {
	zone := sdk.Zone{Name: "home"}
	hello := sdk.NewHud("hello")
	hello.X, hello.Y, hello.Priority = 0.5, 0.1, 3
	told("zones", zone.OnEnter(func(sdk.Player) {
		if at, _ := zone.Time(); at > 1 {
			note("zones", "enter")
		}
	}))
	told("zones", zone.OnLeave(func(sdk.Player) { note("zones", "leave") }))
	told("zones", zone.OnInside(30, func(sdk.Player) { note("zones", "inside") }))
	_, err := sdk.Scheduler{}.After(1, func() {
		p := sdk.NewPlayer(0)
		first, err := zone.AddRound(sdk.Vec3{}, 9000, 0)
		told("zones", err)
		note("zones", yes(zone.Has(p)))
		far, err := zone.Add(sdk.Vec3{X: 1, Y: 1, Z: 1}, sdk.Vec3{X: 2, Y: 2, Z: 2})
		told("zones", err)
		note("zones", yes(zone.Remove(far)))
		told("zones", zone.Show(p, 1, 255, 0, 0))
		_, err = zone.Resize(first, 0, 1, &sdk.Vec3{})
		told("zones", err)
		_, err = hello.Show(p, "hello", 5)
		told("zones", err)
		_, err = sdk.Scheduler{}.After(0.5, func() { told("zones", hello.ClearAll()) })
		told("zones", err)
	})
	told("zones", err)
}

func init() {
	sdk.OnInit(func() int32 {
		tasks()
		data()
		openSkins()
		zones()
		return 0
	})
}
