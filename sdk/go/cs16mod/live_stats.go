//go:build wasm

package cs16mod

// Stats are what a player did.
type Stats struct {
	Kills     int
	Deaths    int
	Headshots int
	// Kills of the own team.
	TeamKills int
	Shots     int
	Hits      int
	Damage    int
	// Hits by place: anywhere, head, chest, stomach, left arm, right arm, left leg, right leg.
	Body [8]int
	// The weapon asked for, or the one used last; 0 for none.
	Weapon int
}

func stats(name string, args ...any) (Stats, error) {
	all, err := liveAs[[]any](name, args...)
	if err != nil || len(all) != 9 {
		return Stats{}, err
	}
	n := func(i int) int { x, _ := all[i].(int64); return int(x) }
	s := Stats{
		Kills: n(0), Deaths: n(1), Headshots: n(2), TeamKills: n(3),
		Shots: n(4), Hits: n(5), Damage: n(6), Weapon: n(8),
	}
	body, _ := all[7].([]any)
	for i := range min(len(body), len(s.Body)) {
		x, _ := body[i].(int64)
		s.Body[i] = int(x)
	}
	return s, nil
}

// Stats are the numbers with one weapon, or with 0 all, on the map or, with round, since the last
// spawn.
func (p Player) Stats(weapon int32, round bool) (Stats, error) {
	var with any
	if weapon != 0 {
		with = weapon
	}
	return stats("player_stats", p, with, round)
}

// StatsAgainst is what the player did to other, a Player, or with nil to all, since its last spawn.
func (p Player) StatsAgainst(other any) (Stats, error) {
	return stats("player_stats_against", p, other)
}

// StatsFrom is what other, a Player, or with nil all, did to the player since its last spawn.
func (p Player) StatsFrom(other any) (Stats, error) { return stats("player_stats_from", p, other) }

// ResetStats lets all numbers of the player start at 0 again, for every plugin but those of AMXX.
func (p Player) ResetStats() error {
	_, err := Live("player_stats_reset", p)
	return err
}
