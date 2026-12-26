//go:build wasm

// What plugins can do with the server itself, in Go: each function does what the test of its topic
// expects. The plugin in Rust does the same.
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

func messages() {
	told("messages", sdk.MessageOnly("StatusIcon"))
	_, err := sdk.Scheduler{}.After(0.5, send)
	told("messages", err)
}

func send() {
	p := sdk.NewPlayer(0)
	icon := func(hooks bool, values ...any) {
		m := sdk.Message{Name: "StatusIcon", Values: append([]any{1}, values...), To: p, Hooks: hooks}
		told("messages", m.Send())
	}
	// Only told of it afterwards: a plugin is not asked about its own messages.
	icon(true, "own", 1, 2, 3)
	icon(false, "silent")
	told("messages", sdk.Message{Name: "Health", Values: []any{5}, To: p, Hooks: true}.Send())
	light := []any{27, sdk.Vec3{}, 20, 255, 0, 0, 50, 10}
	told("messages", sdk.Message{Name: "temp_entity", Values: light, To: sdk.Vec3{}}.Send())
	if (sdk.Message{Name: "Health", Values: []any{256}}).Send() != nil {
		note("messages", "refused")
	}
}

func beforeMessage() sdk.HookAction {
	values, err := sdk.MessageValues()
	told("messages", err)
	// From the game.
	if len(values) > 1 && (values[1] == "c4" || values[1] == "buyzone") {
		return sdk.Continue
	}
	if len(values) > 1 && values[1] == "held" {
		return sdk.Supercede
	}
	note("messages", fmt.Sprintf("%s %d %d", sdk.HookText(0), sdk.HookInt(0), len(values)))
	told("messages", sdk.SetMessageValue(1, "heat"))
	return sdk.Continue
}

func afterMessage() sdk.HookAction {
	values, _ := sdk.MessageValues()
	for _, name := range []string{"own", "heat", "held", "silent"} {
		if len(values) > 1 && values[1] == name {
			note("messages", "after_"+name)
		}
	}
	return sdk.Continue
}

func soundsAtLoad() {
	sdk.PrecacheSound("own/a.wav")
	_, err := sdk.Scheduler{}.After(0.5, func() {
		p := sdk.NewPlayer(0)
		own := sdk.Sound{Sample: "own/a.wav"}
		high := sdk.Sound{Sample: "own/a.wav", Channel: 3, Volume: 0.5, Attenuation: 2, Pitch: 140}
		for _, sound := range []sdk.Sound{high, own, {Sample: "missing.wav"}} {
			sent, err := sound.Emit(p)
			told("sounds", err)
			note("sounds", fmt.Sprint(sent))
		}
		own.Volume = 2
		if _, err := own.Emit(p); err != nil {
			note("sounds", "refused")
		}
	})
	told("sounds", err)
}

func mapAtLoad() {
	_, err := sdk.Scheduler{}.After(0.5, func() {
		all, err := sdk.EntitiesByClass("info_player_deathmatch")
		told("map", err)
		for _, e := range all {
			name, _ := e.Get("targetname")
			if text, _ := name.(string); text != "" {
				note("map", text)
			}
		}
		told("map", sdk.SetLights("b"))
		told("map", sdk.SetLights(""))
	})
	told("map", err)
}

func onMapKeys() sdk.HookAction {
	keys, err := sdk.MapKeys()
	told("map", err)
	if keys["origin"] == "256 0 64" {
		note("map", fmt.Sprintf("%d %s", len(keys), sdk.HookText(0)))
		told("map", sdk.SetMapKey("targetname", "first"))
		if sdk.RemoveMapKey("classname") != nil {
			note("map", "refused")
		}
	}
	return sdk.Continue
}

func eventsAtLoad() {
	told("events", sdk.ClassOnly("think", "lamp"))
	_, err := sdk.Scheduler{}.After(0.5, func() {
		for _, class := range []string{"fan", "lamp"} {
			e, err := sdk.CreateEntity("info_target")
			told("events", err)
			told("events", e.Set("classname", class))
			told("events", e.Set("nextthink", float32(0.1)))
		}
	})
	told("events", err)
}

func onThink() sdk.HookAction {
	note("events", sdk.HookText(0))
	now, err := sdk.NewPlayer(0).Buttons()
	if before, e := sdk.NewPlayer(0).OldButtons(); err == nil && e == nil {
		note("events", fmt.Sprintf("holds_%d", now|before))
	}
	return sdk.Continue
}

func onLog() sdk.HookAction {
	if parts := sdk.LogParts(); len(parts) > 1 {
		note("events", parts[1])
	}
	return sdk.Continue
}

func onPack() sdk.HookAction {
	told("fields", sdk.SetField("rendermode", 4))
	told("fields", sdk.SetField("renderamt", 77))
	if _, err := sdk.Field("nothing"); err != nil && sdk.SetField("skin", -1) != nil {
		if _, there := sdk.StorageGet("fields"); !there {
			note("fields", "refused")
		}
	}
	return sdk.Continue
}

func onClientData() sdk.HookAction {
	told("fields", sdk.SetField("fov", float32(55)))
	return sdk.Continue
}

func init() {
	sdk.OnHook(sdk.HookAddToFullPack, sdk.PhasePost, 0, onPack)
	sdk.OnHook(sdk.HookUpdateClientData, sdk.PhasePost, 0, onClientData)
	sdk.OnHook(sdk.HookThink, sdk.PhasePre, 0, onThink)
	sdk.OnHook(sdk.HookLogEvent, sdk.PhasePost, 0, onLog)
	sdk.OnHook(sdk.HookMapKeyValues, sdk.PhasePre, 0, onMapKeys)
	sdk.OnHook(sdk.HookUserMessage, sdk.PhasePre, 0, beforeMessage)
	sdk.OnHook(sdk.HookUserMessage, sdk.PhasePost, 0, afterMessage)
	sdk.OnInit(func() int32 {
		soundsAtLoad()
		eventsAtLoad()
		told("fields", sdk.ClassOnly("add_to_full_pack", "player"))
		mapAtLoad()
		messages()
		return 0
	})
}
