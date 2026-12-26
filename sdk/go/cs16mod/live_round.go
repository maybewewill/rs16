//go:build wasm

package cs16mod

// The round and the map.

func roundNumber(name string) (int32, error) {
	n, err := liveAs[int64](name)
	return int32(n), err
}

// RoundTimeLeft is the seconds left on the round clock.
func RoundTimeLeft() (float32, error) { return liveAs[float32]("round_time_left") }

func RoundFreeze() (bool, error) {
	n, err := roundNumber("round_freeze")
	return n != 0, err
}

// RoundNumber is 1 in the first round.
func RoundNumber() (int32, error) { return roundNumber("round_number") }

func CTScore() (int32, error) { return roundNumber("round_ct_score") }

func TScore() (int32, error) { return roundNumber("round_t_score") }

// RoundWinner is 1 terrorists, 2 counter-terrorists, 0 draw; found is false while the round is
// played.
func RoundWinner() (winner int32, found bool, err error) {
	value, err := Live("round_winner")
	n, found := value.(int64)
	return int32(n), found, err
}

// RoundBomb is carried, dropped, planted, defused or exploded, empty without a bomb.
func RoundBomb() (string, error) {
	value, err := Live("round_bomb")
	state, _ := value.(string)
	return state, err
}

// EndRound ends the round: 1 terrorists, 2 counter-terrorists, 0 draw. Everybody reads the text in
// the middle. It is false when the round is over already or a plugin does not let it end. While a
// GameMode runs use its Win: this does nothing then.
func EndRound(winner int32, text string) (bool, error) {
	return liveBool("end_round", winner, text)
}

// MapTimeLeft is the seconds until mp_timelimit ends the map, 0 without a limit.
func MapTimeLeft() (int32, error) { return roundNumber("map_time_left") }

// MapObjectives is what the map has to do: 1 bomb, 2 hostages, 4 VIP, 8 escape.
func MapObjectives() (int32, error) { return roundNumber("map_objectives") }
