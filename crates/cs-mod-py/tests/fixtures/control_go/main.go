//go:build wasm

// The scenario of live_control.rs in Go; the plugin in Rust does the same.
package main

import (
	"fmt"

	sdk "github.com/maybewewill/rs16/sdk/go/cs16mod"
)

func main() {}

func init() {
	sdk.OnInit(func() int32 {
		sdk.TimerAfter(4000, 1, 0)
		return 0
	})
	sdk.OnTimer(1, func(int32) sdk.HookAction {
		sdk.StorageSet("said", scenario())
		return sdk.Continue
	})
}

func scenario() string {
	bot, other := sdk.Player{Slot: 0}, sdk.Entity(2)
	if err := bot.TakeButtons(33); err != nil {
		return err.Error()
	}
	held, pressed, err := bot.TakenButtons()
	if err != nil {
		return err.Error()
	}
	if err := bot.TakeButtons(0); err != nil {
		return err.Error()
	}
	hidden, _ := bot.SetSees(other, false)
	sees, _ := bot.Sees(other)
	shown, _ := bot.SetSees(other, true)
	_, refused := bot.SetSees(sdk.Entity(1), false)
	return fmt.Sprint(held, " ", pressed, " ", hidden, " ", sees, " ", shown, " ", refused)
}
