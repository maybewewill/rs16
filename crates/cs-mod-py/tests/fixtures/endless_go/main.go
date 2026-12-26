//go:build wasm

// Never comes back from its timer.
package main

import sdk "github.com/maybewewill/rs16/sdk/go/cs16mod"

func main() {}

func init() {
	sdk.OnInit(func() int32 {
		sdk.TimerAfter(500, 1, 0)
		return 0
	})
	sdk.OnTimer(1, func(int32) sdk.HookAction {
		sdk.StorageSet("began", "yes")
		for n := 0; ; n++ {
			if n < 0 {
				sdk.StorageSet("ended", "yes")
			}
		}
	})
}
