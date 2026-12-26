//go:build wasm

// Says which places the map has, then changes them. The plugin in Rust does the same.
package main

import (
	"fmt"

	sdk "github.com/maybewewill/rs16/sdk/go/cs16mod"
)

func main() {}

func init() {
	sdk.OnInit(func() int32 {
		sdk.TimerAfter(500, 1, 0)
		return 0
	})
	sdk.OnTimer(1, func(int32) sdk.HookAction {
		sdk.StorageSet("said", places())
		sdk.StorageSet("near", near())
		did, err := change()
		if err != nil {
			did = err.Error()
		}
		sdk.StorageSet("did", did)
		return sdk.Continue
	})
}

func near() string {
	here := sdk.Vec3{X: 10, Y: 20, Z: 36}
	two, err := sdk.PlacesNear("", here, 2, 5)
	start, _ := sdk.PlacesNear("start", here, 9, 0)
	if err != nil || len(two) != 2 || len(start) != 1 {
		return fmt.Sprint(err, two, start)
	}
	_, there := sdk.PlaceByID(two[1].ID)
	_, none := sdk.PlaceByID(12345)
	_, seen := sdk.PlaceInView(sdk.NewPlayer(0))
	if now, _ := sdk.PlacesRevision(); now == 0 || seen {
		none = true
	}
	return fmt.Sprint(two[0].Name, " ", two[1].Name, ", ", start[0].Name, ", ", there, " ", none)
}

func change() (string, error) {
	gate := sdk.Place{Kind: "box", Name: "door", Max: sdk.Vec3{X: 8, Y: 8, Z: 8}}
	id, err := sdk.AddPlace(gate)
	if err != nil {
		return "", err
	}
	if err := sdk.NotePlace(id, "opens at noon"); err != nil {
		return "", err
	}
	gate.ID, gate.Name, gate.Max.Z = id, "gate", 64
	if err := sdk.ChangePlace(gate); err != nil {
		return "", err
	}
	start := sdk.Place{Kind: "spawn", Name: "start", At: sdk.Vec3{X: 1, Y: 2, Z: 36}, Yaw: 90, What: "t"}
	if _, err := sdk.AddPlace(start); err != nil {
		return "", err
	}
	flags, err := sdk.Places("flag")
	if err != nil {
		return "", err
	}
	gone, _ := sdk.RemovePlace(flags[0].ID)
	again, _ := sdk.RemovePlace(flags[0].ID)
	before, _ := sdk.UnsavedPlaces()
	if _, err := sdk.SavePlaces(); err != nil {
		return "", err
	}
	gate.Name = "two words"
	_, wrong := sdk.AddPlace(gate)
	last, err := sdk.UnsavedPlaces()
	return fmt.Sprint(gone, " ", again, " ", before, " ", last, " ", wrong != nil), err
}

func places() string {
	all, err := sdk.Places("")
	if err != nil {
		return err.Error()
	}
	shop, _ := sdk.Places("shop")
	said := fmt.Sprint(len(all), " ", len(shop))
	for _, p := range all {
		word := p.What
		switch p.Kind {
		case "box":
			word = fmt.Sprint(p.At.X, " to ", p.Max.X)
		case "point":
			word = fmt.Sprint("turned ", p.Yaw)
		case "spawn":
			word = fmt.Sprint(p.At.Z, " for ", p.What)
		}
		said += ", " + p.Name + " " + word + " [" + p.Note + "]"
	}
	return said
}
