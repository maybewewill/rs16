//go:build wasm

package cs16mod

// TakeButtons takes these buttons (bits as in IN_ATTACK) from the player before the game sees them;
// 0 gives them back. The player's own client does not know, so take attack, use and reload; one whose
// jump, duck or walking keys are taken is pulled back all the time.
func (p Player) TakeButtons(buttons uint16) error {
	_, err := Live("take_buttons", p, int64(buttons))
	return err
}

// TakenButtons is, of the taken buttons, those that are down and those pressed since the last question.
func (p Player) TakenButtons() (held, pressed uint16, err error) {
	both, err := liveAs[[]any]("taken_buttons", p)
	if err != nil || len(both) != 2 {
		return 0, 0, err
	}
	down, _ := both[0].(int64)
	once, _ := both[1].(int64)
	return uint16(down), uint16(once), nil
}

// Sees reports whether the player is told of the entity.
func (p Player) Sees(entity Entity) (bool, error) { return liveBool("sees", p, entity) }

// SetSees hides an entity from this player alone, with its sounds and shots, or shows it again.
func (p Player) SetSees(entity Entity, sees bool) (bool, error) {
	return liveBool("set_sees", p, entity, sees)
}

// Observe lets the player, alive or dead, leave the body and fly about freely from there until the
// next spawn. With keys jump and attack change the view as they do for the dead.
func (p Player) Observe(origin, angles Vec3, keys bool) (bool, error) {
	return liveBool("observe", p, origin, angles, keys)
}
