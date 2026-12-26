//go:build wasm

package cs16mod

import "fmt"

// Hostages, the weapons that lie in a map and the boxes that players drop. Reading needs no
// permission, changing entities. Times are server times.

// Hostage is what the game knows of a hostage_entity.
type Hostage struct {
	// Number is the number in the map, from 1.
	Number int
	// Leader is whom it follows, 0 for nobody.
	Leader  Entity
	LastUse float32
	// NextUse: before this time a player cannot use it.
	NextUse float32
}

// Hostage reads a hostage_entity.
func (e Entity) Hostage() (Hostage, error) {
	all, err := liveAs[[]any]("hostage", e)
	if err != nil {
		return Hostage{}, err
	}
	if len(all) != 4 {
		return Hostage{}, fmt.Errorf("hostage: the server answered with something else")
	}
	var h Hostage
	number, _ := all[0].(int64)
	h.Number = int(number)
	h.Leader, _ = all[1].(Entity)
	h.LastUse, _ = all[2].(float32)
	h.NextUse, _ = all[3].(float32)
	return h, nil
}

// SetHostageLeader makes the hostage follow somebody, or nobody with 0.
func (e Entity) SetHostageLeader(leader Entity) error {
	var of any
	if leader != 0 {
		of = leader
	}
	_, err := Live("hostage_set_leader", e, of)
	return err
}

// SetHostageLastUse sets when it was used.
func (e Entity) SetHostageLastUse(time float32) error {
	_, err := Live("hostage_set_last_use", e, time)
	return err
}

// SetHostageNextUse sets when it can be used again.
func (e Entity) SetHostageNextUse(time float32) error {
	_, err := Live("hostage_set_next_use", e, time)
	return err
}

func twoNumbers(name string, e Entity) (first, second int, there bool, err error) {
	all, err := liveAs[[]any](name, e)
	if err != nil || len(all) != 2 {
		return 0, 0, false, err
	}
	a, _ := all[0].(int64)
	b, _ := all[1].(int64)
	return int(a), int(b), true, nil
}

// Armoury says what an armoury_entity gives and how many there are of it.
func (e Entity) Armoury() (item, count int, err error) {
	item, count, _, err = twoNumbers("armoury", e)
	return item, count, err
}

// SetArmoury changes that; a count below 0 leaves the number as it is.
func (e Entity) SetArmoury(item, count int) error {
	var number any
	if count >= 0 {
		number = count
	}
	_, err := Live("armoury_set", e, item, number)
	return err
}

// BoxWeapon is the first weapon in a weaponbox and the rounds in its clip; there is false when only
// ammo is in the box.
func (e Entity) BoxWeapon() (id, clip int, there bool, err error) {
	return twoNumbers("box_weapon", e)
}

// KnivesGiven says whether players get a knife when they spawn.
func KnivesGiven() (bool, error) { return liveBool("knives_get") }

// GiveKnives holds until the map changes.
func GiveKnives(yes bool) error {
	_, err := Live("knives_set", yes)
	return err
}
