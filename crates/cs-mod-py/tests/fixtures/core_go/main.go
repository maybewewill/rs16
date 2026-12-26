//go:build wasm

// What plugins can do with the server itself, in Go: each function does what the test of its topic
// expects. The plugin in Rust does the same.
package main

import (
	"fmt"
	"strings"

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

// Answers one of the sounds below.
func onSound() sdk.HookAction {
	if sdk.HookText(1) == "own/a.wav" && sdk.HookInt(1) == 3 {
		sent, err := sdk.Sound{Sample: "own/a.wav", Channel: 5, Pitch: 90}.Emit(sdk.NewPlayer(0))
		if !sent || err != nil {
			note("sounds", fmt.Sprint(sent, err))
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

func clockAtLoad() {
	for _, part := range []func(){useClock, useVault, countStats} {
		_, err := sdk.Scheduler{}.After(1.2, part)
		told("clock", err)
	}
}

func useClock() {
	const format = "%Y-%m-%d %H:%M:%S"
	then, err := sdk.LocalTime(1000600000)
	told("clock", err)
	text, err := sdk.FormatTime(format, then.Unix())
	told("clock", err)
	read, _, err := sdk.ParseTime(text, format)
	told("clock", err)
	now, err := sdk.Now()
	told("clock", err)
	same := read == then.Unix() && then.Format("2006-01-02 15:04:05") == text
	note("clock", fmt.Sprintf("%d %d %v %v", then.Year(), then.Month(), same, now.Year() > 2001))
}

func useVault() {
	bank := sdk.Vault("bank")
	now, err := sdk.Now()
	told("clock", err)
	told("clock", bank.Set("a", "1600"))
	told("clock", bank.Keep("vip", "yes"))
	a, _, err := bank.Get("a")
	told("clock", err)
	at, _, err := bank.Written("a")
	told("clock", err)
	kept, _, err := bank.Written("vip")
	told("clock", err)
	touched, err := bank.Touch("a")
	told("clock", err)
	gone, err := bank.Prune(now.Unix() + 100)
	told("clock", err)
	keys, err := bank.Keys()
	told("clock", err)
	removed, err := bank.Remove("vip")
	told("clock", err)
	fresh := at-now.Unix() < 5 && now.Unix()-at < 5
	note("clock", fmt.Sprintf("%s %v %d %v %d %s %v", a, fresh, kept, touched, gone, strings.Join(keys, ","), removed))
}

func countStats() {
	p, q := sdk.NewPlayer(0), sdk.NewPlayer(1)
	other, err := sdk.EntityAt(2)
	told("clock", err)
	told("clock", other.Set("health", float32(100)))
	q.SetArmor(0, sdk.ArmorNone)
	told("clock", p.ResetStats())
	told("clock", q.ResetStats())
	_, err = other.Damage(10, sdk.Harm{Attacker: p})
	told("clock", err)
	all, err := p.Stats(0, true)
	told("clock", err)
	from, err := q.StatsFrom(p)
	told("clock", err)
	against, err := p.StatsAgainst(q)
	told("clock", err)
	note("clock", fmt.Sprintf("%d %d %d %d %d", all.Hits, all.Damage, from.Damage, against.Kills, all.Deaths))
}

func filesAtLoad() {
	_, err := sdk.Scheduler{}.After(0.5, useFiles)
	told("files", err)
	_, err = sdk.Scheduler{}.After(0.7, useBytes)
	told("files", err)
}

func useFiles() {
	const day = "logs/day.txt"
	_, there, err := sdk.ReadFile(day)
	told("files", err)
	told("files", sdk.WriteFile(day, "x"+strings.Repeat("ö", 5000)+"ß"))
	size, _, _, err := sdk.FileInfo(day)
	told("files", err)
	told("files", sdk.AppendFile(day, "!"))
	text, _, err := sdk.ReadFile(day)
	told("files", err)
	home, _, err := sdk.ListFiles("")
	told("files", err)
	logs, _, err := sdk.ListFiles("logs")
	told("files", err)
	moved, err := sdk.RenameFile(day, "old.txt")
	told("files", err)
	gone, err := sdk.DeleteFile("logs")
	told("files", err)
	told("files", sdk.LogEvent("a line"))
	note("files", fmt.Sprintf("%v %d %v %d", there, size, strings.HasSuffix(text, "ß!"), len(text)))
	note("files", fmt.Sprintf("%s %s %v %v", strings.Join(home, ","), strings.Join(logs, ","), moved, gone))
	if sdk.WriteFile("../a.txt", "x") != nil {
		note("files", "refused")
	}
	cycle, _, err := sdk.ReadGameFile("mapcycle.txt")
	told("files", err)
	maps, _, err := sdk.ListGameFiles("maps")
	told("files", err)
	size, _, _, err = sdk.GameFileInfo("maps/de_own.nav")
	told("files", err)
	_, _, err = sdk.ReadGameFile("server.cfg")
	note("files", fmt.Sprintf("%s %s %d %v", cycle, strings.Join(maps, ","), size, err != nil))
	told("files", sdk.WriteFile("note.txt", "abc"))
	hash, err := sdk.Hash("abc", "md5")
	told("files", err)
	ofGame, err := sdk.HashGameFile("mapcycle.txt", "crc32")
	told("files", err)
	ofFile, err := sdk.HashFile("note.txt", "crc32")
	told("files", err)
	note("files", hash+" "+ofGame+" "+ofFile)
}

func useBytes() {
	many := make([]byte, 7000)
	for i := range many {
		many[i] = byte(i)
	}
	told("bytes", sdk.WriteBytes("own.dat", many, false))
	told("bytes", sdk.WriteBytes("own.dat", []byte{255, 0}, true))
	back, _, err := sdk.ReadBytes("own.dat")
	told("bytes", err)
	same := string(back) == string(many)+"\xff\x00"
	_, there, err := sdk.ReadBytes("none.dat")
	told("bytes", err)
	nav, _, err := sdk.ReadGameBytes("maps/de_own.nav")
	told("bytes", err)
	note("bytes", fmt.Sprintf("%v %v %s", same, !there, nav))
}

func closeParts(p sdk.Player) {
	told("hits", sdk.LetHit([]int{sdk.HitHead, sdk.HitRightLeg}, &p, &p))
	few, _ := p.CanHit(p)
	told("hits", sdk.LetHit(nil, nil, nil))
	all, _ := p.CanHit(p)
	note("hits", fmt.Sprintf("[%d, %d] %d", few[0], few[1], len(all)))
	_, err := p.CloseMenu()
	told("hits", err)
}

// Closes the first radio menu of the first player; the second one stands for another test.
func menuAtLoad() {
	_, err := sdk.Scheduler{}.Every(0.1, 0, func() {
		p := sdk.NewPlayer(0)
		open, there, _ := p.OpenMenu()
		if there && open.Title == "radio2" {
			closeParts(p)
		} else if there && open.Title == "radio1" {
			closed, _ := p.CloseMenu()
			_, still, _ := p.OpenMenu()
			note("menu", fmt.Sprintf("%v %d %v %v", open.Plugin == "", open.Page, closed, still))
		}
	})
	told("menu", err)
}

func useThings() {
	rack, err := sdk.CreateEntity("armoury_entity")
	told("things", err)
	told("things", rack.KeyValue("item", "4"))
	told("things", rack.KeyValue("count", "3"))
	_, err = rack.Spawn()
	told("things", err)
	item, count, err := rack.Armoury()
	told("things", err)
	told("things", rack.SetArmoury(18, 7))
	then, left, err := rack.Armoury()
	told("things", err)
	_, gift := rack.Hostage()
	hostage, err := sdk.CreateEntity("hostage_entity")
	told("things", err)
	_, err = hostage.Spawn()
	told("things", err)
	told("things", hostage.SetHostageLeader(rack))
	told("things", hostage.SetHostageNextUse(9))
	info, err := hostage.Hostage()
	told("things", err)
	note("things", fmt.Sprintf("%d %d %d %d %v %v %v",
		item, count, then, left, gift != nil, info.Leader == rack, info.NextUse))
	told("things", hostage.SetHostageLeader(0))
	info, err = hostage.Hostage()
	told("things", err)
	told("things", sdk.GiveKnives(false))
	given, err := sdk.KnivesGiven()
	told("things", err)
	note("things", fmt.Sprintf("%v %v", info.Leader == 0, given))
}

func serverAtLoad() {
	told("server", sdk.SetGameName("Own game"))
	told("server", sdk.OnPause(func() { note("server", "rest") }))
	told("server", sdk.OnUnpause(func() { note("server", "back") }))
	_, err := sdk.Scheduler{}.After(0.5, func() {
		name, err := sdk.GameName()
		told("server", err)
		own, err := sdk.IsDedicatedServer()
		told("server", err)
		note("server", fmt.Sprintf("%s %v", name, own))
	})
	told("server", err)
}

// These need no permission, or only entities.
func thingsAtLoad() {
	_, err := sdk.Scheduler{}.After(0.6, useThings)
	told("things", err)
	_, err = sdk.Scheduler{}.After(0.65, func() {
		for _, name := range []string{"cv47", "vest"} {
			i, _, err := sdk.FindItem(name)
			told("items", err)
			line := fmt.Sprintf("%d %s %s %d %s", i.ID, i.Name, i.Kind, i.Price, i.Ammo)
			note("items", strings.TrimSpace(line))
		}
		_, there, err := sdk.FindItem(2)
		told("items", err)
		note("items", fmt.Sprint(!there))
		all, err := sdk.Plugins()
		told("plugins", err)
		for _, p := range all {
			cvars := strings.Join(p.Cvars, ",")
			note("plugins", fmt.Sprintf("%s %s %s %s;", p.ID, p.Language, p.Status, cvars))
		}
	})
	told("things", err)
}

func actsAtLoad() {
	sdk.PrecacheModel("models/w_ak47.mdl")
	_, err := sdk.Scheduler{}.After(0.9, act)
	told("acts", err)
}

// In the hall of the test live_acts.
func act() {
	p := sdk.NewPlayer(0)
	at := func(e sdk.Entity) sdk.Vec3 {
		origin, _ := e.Get("origin")
		v, _ := origin.(sdk.Vec3)
		return v
	}
	e, err := sdk.CreateEntity("info_target")
	told("acts", err)
	told("acts", e.SetSize(sdk.Vec3{X: -8, Y: -8, Z: -8}, sdk.Vec3{X: 8, Y: 8, Z: 8}))
	told("acts", e.Set("origin", sdk.Vec3{Y: 300, Z: 50}))
	fell, err := e.DropToFloor()
	told("acts", err)
	note("acts", fmt.Sprintf("%v %.0f", fell, at(e).Z))
	walked, err := e.Walk(0, 10)
	told("acts", err)
	note("acts", fmt.Sprintf("%v %.0f", walked, at(e).X))
	told("acts", e.Set("model", "models/w_ak47.mdl"))
	walk, _, err := e.FindSequence("walk")
	told("acts", err)
	note("acts", fmt.Sprintf("%d %.0f %.0f %v", walk.Number, walk.FrameRate, walk.GroundSpeed, walk.Loops))
	told("acts", e.Play("walk", 1))
	turned, err := e.SetController(0, 45)
	told("acts", err)
	_, high, _, err := e.ModelBox(1)
	told("acts", err)
	note("acts", fmt.Sprintf("%.0f %.0f", turned, high.Z))
	told("acts", e.Use(nil, sdk.UseToggle, 0))
	told("acts", e.Touch(p))
	told("acts", e.Think())
	hurt, err := e.Damage(10, sdk.Harm{Attacker: p})
	told("acts", err)
	told("acts", sdk.RadiusDamage(sdk.Vec3{Z: 3000}, 10, 10, sdk.Harm{}))
	own, err := sdk.EntityAt(1)
	told("acts", err)
	told("acts", own.Set("origin", sdk.Vec3{Z: 100}))
	sees, err := p.CanSee(e)
	told("acts", err)
	told("acts", e.Set("origin", sdk.Vec3{X: 900, Z: 100}))
	hidden, err := p.CanSee(e)
	told("acts", err)
	_, err = p.InViewCone(sdk.Vec3{X: 1, Y: 2, Z: 3}, true)
	told("acts", err)
	note("acts", fmt.Sprintf("%v %v %v", sees, hidden, hurt))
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
	sdk.OnHook(sdk.HookEntitySound, sdk.PhasePre, 0, onSound)
	sdk.OnHook(sdk.HookLogEvent, sdk.PhasePost, 0, onLog)
	sdk.OnHook(sdk.HookMapKeyValues, sdk.PhasePre, 0, onMapKeys)
	sdk.OnHook(sdk.HookUserMessage, sdk.PhasePre, 0, beforeMessage)
	sdk.OnHook(sdk.HookUserMessage, sdk.PhasePost, 0, afterMessage)
	sdk.OnInit(func() int32 {
		actsAtLoad()
		filesAtLoad()
		serverAtLoad()
		thingsAtLoad()
		menuAtLoad()
		clockAtLoad()
		soundsAtLoad()
		eventsAtLoad()
		told("fields", sdk.ClassOnly("add_to_full_pack", "player"))
		mapAtLoad()
		messages()
		return 0
	})
}
