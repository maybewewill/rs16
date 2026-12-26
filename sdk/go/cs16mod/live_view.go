//go:build wasm

package cs16mod

// ViewEntity is the entity the player looks through; its own, if there is no other.
func (p Player) ViewEntity() (Entity, error) { return liveAs[Entity]("view_get", p) }

// AttachView lets the player look through this entity, which needs a model, until it is gone.
func (p Player) AttachView(to Entity) error {
	_, err := Live("view_set", p, to)
	return err
}

// SetCamera shows the player itself from outside: "behind", "left" (over the shoulder) or "above".
// It is false if there is no room for one more entity.
func (p Player) SetCamera(where string) (bool, error) { return liveBool("view_camera", p, where) }

// ViewAngles is where the player looks: pitch (down is more), yaw and roll.
func (p Player) ViewAngles() (Vec3, error) { return liveAs[Vec3]("player_view_angles", p) }

// LookDir is the way the player looks, of length one.
func (p Player) LookDir() (Vec3, error) { return liveAs[Vec3]("player_look_dir", p) }

// ResetView lets the player look through its own eyes again.
func (p Player) ResetView() error {
	_, err := Live("view_set", p, nil)
	return err
}
