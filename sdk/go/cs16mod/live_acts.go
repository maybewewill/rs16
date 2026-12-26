//go:build wasm

package cs16mod

// DmgBlast is the kind of damage of a grenade.
const DmgBlast = 1 << 6

// How an entity is used.
const (
	UseOff int32 = iota
	UseOn
	UseSet
	UseToggle
)

// Harm is who and what does the damage, and its kind, a sum of DMG_ numbers. Attacker and Inflictor
// are a Player, an Entity or nil; without an inflictor it is the attacker.
type Harm struct {
	Attacker  any
	Inflictor any
	Bits      int64
}

// Damage hurts a hostage, a breakable, a player, and says whether it was hurt.
func (e Entity) Damage(amount float32, by Harm) (bool, error) {
	return liveBool("ent_damage", e, amount, by.Attacker, by.Inflictor, by.Bits)
}

// RadiusDamage hurts all within radius as a grenade does: less far away, through walls, not in or
// out of water.
func RadiusDamage(origin Vec3, damage, radius float32, by Harm) error {
	_, err := Live("radius_damage", origin, damage, radius, by.Attacker, by.Inflictor, by.Bits)
	return err
}

// Use does what a player at a button does; by is that player, an entity or nil.
func (e Entity) Use(by any, how int32, value float32) error {
	_, err := Live("ent_use", e, by, how, value)
	return err
}

// Touch lets the game do what it does when other, a Player or an Entity, runs into the entity.
func (e Entity) Touch(other any) error {
	_, err := Live("ent_touch", e, other)
	return err
}

// Think lets the game do what the entity does at its nextthink.
func (e Entity) Think() error {
	_, err := Live("ent_think", e)
	return err
}

// DropToFloor says whether there was a floor within 256 units below.
func (e Entity) DropToFloor() (bool, error) { return liveBool("ent_drop", e) }

// Walk is a step on the ground in the direction yaw, stairs too. It is false without room.
func (e Entity) Walk(yaw, distance float32) (bool, error) {
	return liveBool("ent_walk", e, yaw, distance)
}

// Play plays a sequence of the model, by name or number, from its first frame. Speed 1 is as it was
// made.
func (e Entity) Play(sequence any, speed float32) error {
	_, err := Live("ent_play", e, sequence, speed)
	return err
}

// Sequence is a sequence of a model. FrameRate is how much of the 256 steps of frame pass in a
// second, GroundSpeed how fast it is made to walk.
type Sequence struct {
	Number      int64
	FrameRate   float32
	Loops       bool
	GroundSpeed float32
}

// FindSequence is false for a name the model does not have.
func (e Entity) FindSequence(name string) (Sequence, bool, error) {
	all, err := liveAs[[]any]("ent_sequence", e, name)
	if err != nil || len(all) != 4 {
		return Sequence{}, false, err
	}
	var s Sequence
	s.Number, _ = all[0].(int64)
	s.FrameRate, _ = all[1].(float32)
	s.Loops = all[2] == int64(1)
	s.GroundSpeed, _ = all[3].(float32)
	return s, true, nil
}

// SetController turns a part of the model, controller 0 to 3, and says where it is now.
func (e Entity) SetController(controller int32, value float32) (float32, error) {
	return liveAs[float32]("ent_controller", e, controller, value)
}

// ModelBox is the box around one sequence, or with -1 the one of the whole model. It is false if
// the model has none.
func (e Entity) ModelBox(sequence int32) (mins, maxs Vec3, ok bool, err error) {
	var of any
	if sequence >= 0 {
		of = sequence
	}
	all, err := liveAs[[]any]("ent_model_box", e, of)
	if err != nil || len(all) != 2 {
		return Vec3{}, Vec3{}, false, err
	}
	mins, _ = all[0].(Vec3)
	maxs, _ = all[1].(Vec3)
	return mins, maxs, true, nil
}

// CanSee says whether no wall is between the eyes of the entity and the eyes or the middle of the
// other, a Player or an Entity. Where it looks does not matter.
func (e Entity) CanSee(other any) (bool, error) { return liveBool("ent_can_see", e, other) }

// CanSee is the same for a player.
func (p Player) CanSee(other any) (bool, error) { return liveBool("ent_can_see", p, other) }

// InViewCone says whether a point is within what the entity sees at once, walls or not. Without
// height the point may be far above or below.
func (e Entity) InViewCone(point Vec3, height bool) (bool, error) {
	return liveBool("ent_in_cone", e, point, height)
}

// InViewCone is the same for a player.
func (p Player) InViewCone(point Vec3, height bool) (bool, error) {
	return liveBool("ent_in_cone", p, point, height)
}
