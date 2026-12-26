//go:build wasm

package cs16mod

// GameMode has sides, a countdown, a winner and a rule for the dead. One mode runs at a time;
// while it does, the ends of rounds are its own.
//
//	mode := cs16mod.GameMode{Name: "Infection", Countdown: 10, Infect: true, TimeWins: "humans"}
//	// While the plugin is loaded:
//	mode.Open()
//	mode.Side(cs16mod.Side{Name: "humans", Team: "ct"})
//	mode.Side(cs16mod.Side{Name: "zombies", Class: "Zombie", Team: "t", First: 1})
//	// Later:
//	mode.Start()
type GameMode struct {
	Name string
	// Countdown has the seconds after the freeze time until the sides are made.
	Countdown float32
	// TimeWins is the side that wins when the time of the round is over; empty for nobody.
	TimeWins string
	// Respawn has the seconds until the dead come back, 0 for never.
	Respawn float32
	// RespawnAs is the side they come back on; empty for their own.
	RespawnAs string
	// Infect: whom a side with First would kill joins it instead.
	Infect bool
	// Always: the round goes on when only one side has living players.
	Always bool
	// Auto: it starts with every map.
	Auto bool
	// RoundEnds: the game ends rounds as usual, too.
	RoundEnds bool
}

// Side is a side of a mode. What is empty is as in the game.
type Side struct {
	Name string
	// Class is the name of a PlayerClass of this plugin.
	Class string
	// Team is t or ct.
	Team string
	// First is how many players begin on it: a number, or a part of all below 1. The others begin
	// on the first side with 0.
	First float32
	// Text and Sound are what everybody reads and hears when it wins.
	Text, Sound string
}

func (m GameMode) Open() error {
	_, err := Live("mode_open", m.Name, m.Countdown, orNil(m.TimeWins), m.Respawn,
		orNil(m.RespawnAs), m.Infect, !m.Always, m.Auto, m.RoundEnds)
	return err
}

func (m GameMode) Side(s Side) error {
	_, err := Live("mode_side", m.Name, s.Name, orNil(s.Class), orNil(s.Team), s.First,
		orNil(s.Text), orNil(s.Sound))
	return err
}

func (m GameMode) on(name string, fn func(args []any)) error {
	call := func(args []any) Reply {
		fn(args)
		return nil
	}
	_, err := liveFunc(name, 1, call, m.Name)
	return err
}

// OnRound: a round starts.
func (m GameMode) OnRound(fn func()) error {
	return m.on("mode_on_round", func([]any) { fn() })
}

// OnCountdown is called each second of the countdown with what is left. Without it the server
// shows the number.
func (m GameMode) OnCountdown(fn func(left int)) error {
	return m.on("mode_on_countdown", func(args []any) {
		left, _ := args[0].(int64)
		fn(int(left))
	})
}

// OnBegin: the sides are made.
func (m GameMode) OnBegin(fn func()) error {
	return m.on("mode_on_begin", func([]any) { fn() })
}

// OnInfect: a player has joined the side of the other one.
func (m GameMode) OnInfect(fn func(p, by Player)) error {
	return m.on("mode_on_infect", func(args []any) { fn(playerArg(args, 0), playerArg(args, 1)) })
}

// OnEnd: the round is over; the side that has won, or an empty name.
func (m GameMode) OnEnd(fn func(side string)) error {
	return m.on("mode_on_end", func(args []any) {
		side, _ := args[0].(string)
		fn(side)
	})
}

// Start starts it with a new round. An error when another mode runs.
func (m GameMode) Start() error {
	_, err := Live("mode_start", m.Name)
	return err
}

// Stop gives the rounds back to the game. False when it did not run.
func (m GameMode) Stop() (bool, error) { return liveBool("mode_stop", m.Name) }

func (m GameMode) Running() (bool, error) { return liveBool("mode_running", m.Name) }

// Win ends the round; side is empty for a draw. What is empty of the others is as the side has it.
func (m GameMode) Win(side, text, sound string) (bool, error) {
	return liveBool("mode_win", m.Name, orNil(side), orNil(text), orNil(sound))
}

// Put changes the side of a player.
func (m GameMode) Put(p Player, side string) error {
	_, err := Live("mode_put", m.Name, p, side)
	return err
}

// SideOf is empty before the sides are made.
func (m GameMode) SideOf(p Player) (string, error) {
	side, err := Live("mode_side_of", m.Name, p)
	name, _ := side.(string)
	return name, err
}
