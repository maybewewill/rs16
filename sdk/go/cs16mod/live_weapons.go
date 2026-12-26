//go:build wasm

package cs16mod

// The weapons of players, and the planted bomb.

// Weapon is one weapon a player carries, by its CSW_* id.
type Weapon struct {
	Player Player
	ID     int32
}

// Weapon gives the carried weapon with this id, or the one in the hands for 0; found is false
// when the player has none.
func (p Player) Weapon(id int32) (weapon Weapon, found bool, err error) {
	var asked any
	if id != 0 {
		asked = id
	}
	all, err := liveAs[[]any]("player_weapon", p, asked)
	if err != nil || len(all) != 2 {
		return weapon, false, err
	}
	slot, _ := all[0].(int64)
	held, _ := all[1].(int64)
	return Weapon{Player{Slot: int32(slot)}, int32(held)}, true, nil
}

// HoldFire lets the weapon in the hands do nothing for so long.
func (p Player) HoldFire(seconds float32) error {
	_, err := Live("player_hold_fire", p, seconds)
	return err
}

func (w Weapon) number(name string) (int32, error) {
	n, err := liveAs[int64](name, w.Player, w.ID)
	return int32(n), err
}

func (w Weapon) set(name string, value any) error {
	_, err := Live(name, w.Player, w.ID, value)
	return err
}

func (w Weapon) Clip() (int32, error) { return w.number("weapon_clip") }

// Reserve is the ammunition beside the clip.
func (w Weapon) Reserve() (int32, error) { return w.number("weapon_reserve") }

func (w Weapon) Silenced() (bool, error) {
	n, err := w.number("weapon_silenced")
	return n != 0, err
}

func (w Weapon) Burst() (bool, error) {
	n, err := w.number("weapon_burst")
	return n != 0, err
}

// EntityNumber is the number AMX Mod X plugins know the weapon by.
func (w Weapon) EntityNumber() (int32, error) { return w.number("weapon_number") }

// Custom is the id given to register_custom_weapon, empty for a weapon of the game.
func (w Weapon) Custom() (string, error) {
	return liveAs[string]("weapon_custom", w.Player, w.ID)
}

func (w Weapon) SetClip(clip int32) error      { return w.set("weapon_set_clip", clip) }
func (w Weapon) SetReserve(amount int32) error { return w.set("weapon_set_reserve", amount) }
func (w Weapon) SetSilenced(on bool) error     { return w.set("weapon_set_silenced", on) }
func (w Weapon) SetBurst(on bool) error        { return w.set("weapon_set_burst", on) }

// Bomb is the planted bomb, 0 when there is none.
func Bomb() (Entity, error) { return liveAs[Entity]("bomb") }

// ExplodeTime is when the planted bomb goes off, in server time.
func (e Entity) ExplodeTime() (float32, error) { return liveAs[float32]("c4_explode_time", e) }

func (e Entity) SetExplodeTime(time float32) error {
	_, err := Live("c4_set_explode_time", e, time)
	return err
}

// SetDefusing with false throws away the time the defuser has spent.
func (e Entity) SetDefusing(on bool) error {
	_, err := Live("c4_set_defusing", e, on)
	return err
}

// Defuser is who defuses the planted bomb now.
func (e Entity) Defuser() (by Player, found bool, err error) {
	value, err := Live("c4_defuser", e)
	slot, found := value.(int64)
	return Player{Slot: int32(slot)}, found, err
}
