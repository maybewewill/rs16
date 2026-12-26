//go:build wasm

// The scenario of live_bots.rs in Go; the plugin in Rust does the same.
package main

import (
	"fmt"
	"strings"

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
	bot, other, home := sdk.Player{Slot: 0}, sdk.Player{Slot: 1}, sdk.Vec3{Z: 64}
	var said []string
	for _, order := range []func() (bool, error){
		func() (bool, error) { return bot.BotGo(home) },
		bot.BotHoldHere,
		func() (bool, error) { return bot.BotHold(home) },
		func() (bool, error) { return bot.BotAttack(other) },
		func() (bool, error) { return bot.BotFollow(other) },
	} {
		taken, err := order()
		if err != nil {
			return err.Error()
		}
		task, err := bot.BotTask()
		if err != nil {
			return err.Error()
		}
		said = append(said, fmt.Sprint(taken, " ", task))
	}
	first, _ := bot.BotFree()
	again, _ := bot.BotFree()
	_, refused := bot.BotBuy("a car")
	return strings.Join(append(said, fmt.Sprint(first, " ", again), refused.Error()), " ")
}
