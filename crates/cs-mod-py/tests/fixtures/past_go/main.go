//go:build wasm

// The scenario of live_past.rs in Go; the plugin in Rust does the same.
package main

import (
	"fmt"

	sdk "github.com/maybewewill/rs16/sdk/go/cs16mod"
)

func main() {}

var past sdk.Rewind

func init() {
	sdk.OnInit(func() int32 {
		sdk.TimerAfter(7000, 1, 0)
		if past.Keep(10) != nil {
			return 1
		}
		return 0
	})
	sdk.OnTimer(1, func(int32) sdk.HookAction {
		sdk.StorageSet("said", scenario())
		return sdk.Continue
	})
}

func scenario() string {
	bot, other := sdk.Player{Slot: 0}, sdk.Player{Slot: 1}
	// A bot has no screen.
	watch, err := past.Watch(bot, other, 1, 1, 1)
	if err != nil {
		return err.Error()
	}
	watching, _ := past.Watching(bot)
	unwatch, _ := past.Unwatch(bot)
	kept, _ := past.Kept()
	back, _ := past.Back(1, 4)
	again, _ := past.Back(1, 4)
	left, _ := past.Left()
	stop, _ := past.Stop()
	refused := past.Keep(-1)
	return fmt.Sprint(watch, " ", watching > 0, " ", unwatch, " ", kept > 2, " ",
		back >= 1 && back < 1.6, " ", again > 0, " ", left > 0, " ", stop, " ", refused)
}
