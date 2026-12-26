//go:build wasm

package cs16mod

// PlayerClass is what a player can take and do. What is zero is as in the game.
//
//	zombie := cs16mod.PlayerClass{Name: "Zombie", Health: 1500, Weapons: []string{}}
//	// While the plugin is loaded:
//	zombie.Open()
//	zombie.Ability("Leap", "use", 8, func(p cs16mod.Player) cs16mod.Reply { return nil })
//	// Later:
//	zombie.Give(player)
type PlayerClass struct {
	Name          string
	Health, Armor float32
	// Speed is usually 250 with the knife, Gravity 1.
	Speed, Gravity float32
	// Model is the folder in models/player, or "zombie": the server's own zombie, with claws.
	Model string
	// Glow is red, green and blue.
	Glow [3]uint8
	// KnifeDamage is what each hit with the knife takes.
	KnifeDamage float32
	// Knife is the file of the knife as the player sees it.
	Knife string
	// Weapons are those they may have, like ak47: nil for all, an empty list for the knife only.
	Weapons []string
	// OneLife: it is not theirs any more in the next life.
	OneLife bool
	// Menu is a command for the chat; the classes with the same one are in one menu.
	Menu string
	// Team is t, ct, or empty for both.
	Team string
	// Access has letters of admin flags; empty for everybody.
	Access string
	// Voice is the pitch of their cries, 100 is usual. With less they groan, too. 0 is 60 for the
	// model "zombie" and 100 for all others.
	Voice float32
}

func (c PlayerClass) Open() error {
	number := func(x float32) any {
		if x == 0 {
			return nil
		}
		return x
	}
	var glow, weapons any
	if c.Glow != [3]uint8{} {
		glow = Vec3{float32(c.Glow[0]), float32(c.Glow[1]), float32(c.Glow[2])}
	}
	if c.Weapons != nil {
		list := []any{}
		for _, w := range c.Weapons {
			list = append(list, w)
		}
		weapons = list
	}
	_, err := Live("class_open", c.Name, number(c.Health), number(c.Armor), number(c.Speed),
		number(c.Gravity), orNil(c.Model), glow, number(c.KnifeDamage), weapons, !c.OneLife,
		orNil(c.Menu), orNil(c.Team), orNil(c.Access), orNil(c.Knife), number(c.Voice))
	return err
}

func (c PlayerClass) on(name string, fn func(Player)) error {
	call := func(args []any) Reply {
		fn(playerArg(args, 0))
		return nil
	}
	_, err := liveFunc(name, 1, call, c.Name)
	return err
}

// OnBegin: a player becomes one of them.
func (c PlayerClass) OnBegin(fn func(Player)) error { return c.on("class_begin", fn) }

// OnEnd: a player is not one of them any more.
func (c PlayerClass) OnEnd(fn func(Player)) error { return c.on("class_end", fn) }

// OnSpawn: one of them begins a new life.
func (c PlayerClass) OnSpawn(fn func(Player)) error { return c.on("class_spawn", fn) }

// Ability is what they can do with a key: use, reload, attack2 or duck. When fn gives back false,
// it does not have to wait cooldown seconds for the next time.
func (c PlayerClass) Ability(name, key string, cooldown float32, fn func(Player) Reply) error {
	call := func(args []any) Reply { return fn(playerArg(args, 0)) }
	_, err := liveFunc("class_ability", 2, call, c.Name, name, orNil(key), cooldown)
	return err
}

// Give makes the player one of them, at once.
func (c PlayerClass) Give(p Player) error {
	_, err := Live("class_set", c.Name, p)
	return err
}

// Take makes the player as in the game again. False when they were not one of them.
func (c PlayerClass) Take(p Player) (bool, error) { return liveBool("class_remove", c.Name, p) }

func (c PlayerClass) Has(p Player) (bool, error) { return liveBool("class_has", c.Name, p) }

// Show opens the menu that the class is in.
func (c PlayerClass) Show(p Player) error {
	_, err := Live("class_show", c.Name, p)
	return err
}

// Leap jumps where the player looks, 600 and 300 are a good start. False in the air.
func (p Player) Leap(speed, up float32) (bool, error) {
	return liveBool("player_leap", p, speed, up)
}
