//go:build wasm

// The classes in Go: each function does what the test of its class expects. The plugin in Rust
// does the same.
package main

import (
	"fmt"

	sdk "github.com/maybewewill/rs16/sdk/go/cs16mod"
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

var skins = sdk.Skins{Command: "/skins", Field: "points"}

func openSkins() {
	told("skins", skins.Open("Skins"))
	told("skins", skins.Add(sdk.Skin{Name: "Arctic", Model: "arctic"}))
	told("skins", skins.Add(sdk.Skin{Name: "Vip", Model: "vip", Price: 5000}))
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
		given, _ := skins.Give(p, "Vip", "")
		owns, _ := skins.Owns(p, "Vip", "")
		taken, _ := skins.Take(p, "Vip", "")
		left, err := skins.Owns(p, "Vip", "")
		told("skins", err)
		if given && owns && taken && !left {
			note("skins", "own")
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

func props() {
	c4 := sdk.Prop{Model: "models/w_c4.mdl", Name: "c4", Size: sdk.Vec3{X: 40, Y: 40, Z: 40}}
	told("props", c4.Open())
	told("props", c4.OnTouch(func(_ sdk.Player, e sdk.Entity) {
		note("props", "touch")
		told("props", e.Remove())
		if all, err := c4.All(); err == nil && len(all) == 0 {
			note("props", "gone")
		}
	}))
	told("props", c4.OnArrive(func(sdk.Entity) { note("props", "arrived") }))
	_, err := sdk.Scheduler{}.After(1, func() {
		e, err := c4.Add(sdk.Vec3{Y: 9000}, 0)
		told("props", err)
		told("props", c4.Move(e, []sdk.Vec3{{Y: 8000}}, 0.5, false))
		if all, err := c4.All(); err == nil && len(all) == 1 && all[0] == e {
			note("props", "one")
		}
		_, err = sdk.Scheduler{}.After(1, func() {
			at, err := sdk.Entity(1).Get("origin")
			told("props", err)
			told("props", e.Set("origin", at))
		})
		told("props", err)
	})
	told("props", err)
}

func shops() {
	tank := sdk.PlayerClass{Name: "Tank", Health: 500, Armor: 100, Glow: [3]uint8{0, 0, 255},
		Weapons: []string{"m249", "deagle"}, Menu: "/class", Voice: 80}
	told("shops", tank.Open())
	told("shops", tank.OnBegin(func(p sdk.Player) { p.Say("a tank") }))
	told("shops", tank.Ability("Boom", "use", 60, func(p sdk.Player) sdk.Reply {
		p.Say("boom")
		return nil
	}))
	free := func(sdk.Player) sdk.Reply { return nil }
	shop := sdk.Shop{Command: "/shop", Title: "Shop", Dead: true}
	told("shops", shop.Open())
	told("shops", shop.Item(sdk.Item{Name: "For tanks", Class: "Tank"}, free))
	told("shops", shop.Item(sdk.Item{Name: "Tank"}, func(p sdk.Player) sdk.Reply {
		told("shops", tank.Give(p))
		has, _ := tank.Has(p)
		return has
	}))
	classes := sdk.Shop{Command: "/classes", Title: "Classes", Field: "points", Dead: true}
	told("shops", classes.Open())
	told("shops", classes.Item(sdk.Item{Name: "Free"}, free))
	told("shops", classes.Item(sdk.Item{Name: "Reason"}, func(sdk.Player) sdk.Reply { return "not today" }))
}

func modes() {
	mode := sdk.GameMode{Name: "Tanks", Countdown: 1, Infect: true, Auto: true}
	told("modes", mode.Open())
	told("modes", mode.Side(sdk.Side{Name: "others", Team: "ct"}))
	told("modes", mode.Side(sdk.Side{Name: "tanks", Class: "Tank", Team: "t", First: 0.75}))
	told("modes", mode.OnRound(func() { note("modes", "round") }))
	told("modes", mode.OnCountdown(func(left int) { note("modes", fmt.Sprint("left", left)) }))
	told("modes", mode.OnBegin(func() {
		note("modes", "begin")
		var one, by int32
		for slot := int32(0); slot < 4; slot++ {
			switch side, _ := mode.SideOf(sdk.NewPlayer(slot)); side {
			case "others":
				one = slot
			case "tanks":
				by = slot
			}
		}
		sdk.NewPlayer(one).Damage(by, 9000, 0)
	}))
	told("modes", mode.OnInfect(func(_, _ sdk.Player) { note("modes", "infect") }))
	told("modes", mode.OnEnd(func(side string) {
		note("modes", "end-"+side)
		_, err := mode.Stop()
		told("modes", err)
	}))
}

func camera() {
	eye := sdk.Camera{Name: "eye"}
	told("camera", eye.Open())
	told("camera", eye.OnEnd(func(sdk.Player) { note("camera", "end") }))
	_, err := sdk.Scheduler{}.After(1, func() {
		p := sdk.NewPlayer(0)
		way := []sdk.Vec3{{Z: 500}, {X: 9, Z: 500}}
		there, err := eye.Fly(p, way, 0.5, sdk.Vec3{}, false)
		told("camera", err)
		stopped, err := eye.Stop(p)
		told("camera", err)
		again, err := eye.Fly(p, way, 0.5, nil, false)
		told("camera", err)
		note("camera", yes(there && stopped && again, nil))
	})
	told("camera", err)
}

func init() {
	sdk.OnInit(func() int32 {
		tasks()
		data()
		openSkins()
		zones()
		props()
		shops()
		modes()
		camera()
		return 0
	})
}
