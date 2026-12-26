//go:build wasm

package cs16mod

// Zone is the places of the plugin with one name, boxes and round ones, that know who is in them.
//
//	heal := cs16mod.Zone{Name: "heal"}
//	// While the plugin is loaded:
//	heal.OnInside(1, func(p cs16mod.Player) { /* once a second */ })
//	// Later:
//	heal.Add(cs16mod.Vec3{0, 0, 0}, cs16mod.Vec3{128, 128, 96})
type Zone struct{ Name string }

func forPlayer(fn func(Player)) func([]any) Reply {
	return func(args []any) Reply {
		fn(playerArg(args, 0))
		return nil
	}
}

func (z Zone) OnEnter(fn func(Player)) error {
	_, err := liveFunc("zone_enter", 1, forPlayer(fn), z.Name)
	return err
}

// OnLeave also tells when the player dies or leaves the server.
func (z Zone) OnLeave(fn func(Player)) error {
	_, err := liveFunc("zone_leave", 1, forPlayer(fn), z.Name)
	return err
}

// OnInside runs again and again for each player inside, the first time when they come.
func (z Zone) OnInside(every float32, fn func(Player)) error {
	_, err := liveFunc("zone_inside", 1, forPlayer(fn), z.Name, every)
	return err
}

// Add makes a box between two corners until the map ends, and gives its number.
func (z Zone) Add(a, b Vec3) (int64, error) {
	return liveAs[int64]("zone_add", z.Name, a, b)
}

// AddRound makes a round place. Up and down it has no end when height is 0.
func (z Zone) AddRound(center Vec3, radius, height float32) (int64, error) {
	var end any
	if height > 0 {
		end = height
	}
	return liveAs[int64]("zone_add_round", z.Name, center, radius, end)
}

// Resize lets a round place grow or shrink to this radius in this time, and move to center if
// there is one. False when it is gone.
func (z Zone) Resize(place int64, radius, seconds float32, center *Vec3) (bool, error) {
	var to any
	if center != nil {
		to = *center
	}
	return liveBool("zone_resize", z.Name, place, radius, seconds, to)
}

func (z Zone) Remove(place int64) (bool, error) {
	return liveBool("zone_remove", z.Name, place)
}

func (z Zone) Has(p Player) (bool, error) {
	return liveBool("zone_has", z.Name, p)
}

func (z Zone) Players() ([]Player, error) {
	found, err := liveAs[[]any]("zone_players", z.Name)
	var players []Player
	for at := range found {
		players = append(players, playerArg(found, at))
	}
	return players, err
}

// Time is, in OnEnter and OnLeave, when the player crossed the edge, in seconds of the server's
// time and exact to a thousandth, however fast they are. Elsewhere it is the time now.
func (z Zone) Time() (float64, error) {
	time, err := liveAs[int64]("zone_time", z.Name)
	return float64(time) / 1e6, err
}

// Show draws the edges that are near the player, for nobody else.
func (z Zone) Show(p Player, seconds float32, r, g, b uint8) error {
	_, err := Live("zone_show", z.Name, p, seconds, Vec3{float32(r), float32(g), float32(b)})
	return err
}
