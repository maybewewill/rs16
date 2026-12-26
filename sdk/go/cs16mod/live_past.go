//go:build wasm

package cs16mod

// Rewind sends the whole server back in time, or shows one player the last seconds through other
// eyes. The server keeps the past from Keep on.
//
//	cs16mod.Rewind{}.Keep(30)    // in OnInit
//	cs16mod.Rewind{}.Back(6, 2)  // six seconds, twice as fast
type Rewind struct{}

// Keep sets how many seconds the server keeps for this plugin, at most 60; 0 for none any more.
func (Rewind) Keep(seconds float32) error {
	_, err := Live("past_keep", seconds)
	return err
}

// Kept is how many seconds the game could go back now.
func (Rewind) Kept() (float32, error) { return liveAs[float32]("past_kept") }

// Back lets everybody see the game run backwards, speed seconds in each, then it goes on from
// there. The answer is how far it goes back, which may be half a second more, or 0 when it cannot.
func (Rewind) Back(seconds, speed float32) (float32, error) {
	return liveAs[float32]("past_back", seconds, speed)
}

// Left is the seconds that are left on the way back; 0 when the game runs forwards.
func (Rewind) Left() (float32, error) { return liveAs[float32]("past_left") }

// Stop ends the way back here, and the game goes on.
func (Rewind) Stop() (bool, error) { return liveBool("past_stop") }

// Watch shows p, who should be dead or a spectator, seconds of the past that began ago seconds
// before now through the eyes of through. Attack and jump end it.
func (Rewind) Watch(p, through Player, seconds, ago, speed float32) (bool, error) {
	return liveBool("past_watch", p, through, seconds, ago, speed)
}

// Watching is the seconds that p will still see of the past; 0 for one who sees the present.
func (Rewind) Watching(p Player) (float32, error) { return liveAs[float32]("past_watching", p) }

// Unwatch lets p see the present again.
func (Rewind) Unwatch(p Player) (bool, error) { return liveBool("past_unwatch", p) }
