//go:build wasm

package cs16mod

// Camera is the view of a player on a way through the map.
//
//	intro := cs16mod.Camera{Name: "intro"}
//	// While the plugin is loaded:
//	intro.Open()
//	// Later: eight seconds along a curve, with the eyes on one place.
//	way := []cs16mod.Vec3{{0, 0, 500}, {800, 0, 400}}
//	intro.Fly(player, way, 8, cs16mod.Vec3{400, 0, 0}, false)
type Camera struct{ Name string }

func (c Camera) Open() error {
	_, err := Live("camera_open", c.Name)
	return err
}

// OnEnd tells when the way is over and the player has their own view again.
func (c Camera) OnEnd(fn func(Player)) error {
	_, err := liveFunc("camera_end", 1, forPlayer(fn), c.Name)
	return err
}

// Fly goes along a curve through these places in this time; with one place it stays there.
// LookAt is a Vec3 or an Entity; with nil the camera looks where it flies.
func (c Camera) Fly(p Player, points []Vec3, seconds float32, lookAt any, again bool) (bool, error) {
	all := make([]any, len(points))
	for i, point := range points {
		all[i] = point
	}
	return liveBool("camera_fly", c.Name, p, all, seconds, lookAt, again)
}

// Stop gives the player their own view again. False when this camera did not fly.
func (c Camera) Stop(p Player) (bool, error) { return liveBool("camera_stop", c.Name, p) }
