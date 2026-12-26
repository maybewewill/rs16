//go:build wasm

// A weapon of a plugin in Go; what happens with it is noted, as the plugin in Rust does.
package main

import (
	"fmt"

	sdk "github.com/maybewewill/rs16/sdk/go/cs16mod"
)

func main() {}

func told(err error) {
	if err != nil {
		sdk.StorageSet("error", err.Error())
	}
}

func init() {
	sdk.OnInit(func() int32 {
		// 26 is `CSW_DEAGLE`.
		gun := sdk.CustomWeapon{ID: "wasm_gun", Base: 26, Name: "Wasm", Clip: 4, Damage: 0.5}
		told(gun.Register())
		told(gun.OnShot(func(p sdk.Player) {
			sdk.StorageSet("shot", fmt.Sprint(p.Slot))
		}))
		told(gun.OnHit(func(_, victim sdk.Player, damage float32, _ int64) {
			sdk.StorageSet("hit", fmt.Sprintf("%d %t", victim.Slot, damage > 1))
		}))
		return 0
	})
}
