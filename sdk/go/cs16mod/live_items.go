//go:build wasm

package cs16mod

// ItemInfo is what the game knows of a weapon or a piece of equipment.
type ItemInfo struct {
	// ID is the number, CSW_* for a weapon.
	ID int
	// Name is the class of its entity, "" for night vision and ammo.
	Name string
	// Alias and OtherAlias are the names of the buy command, "" for what is not sold.
	Alias, OtherAlias string
	// Kind is pistol, grenade, smg, shotgun, machinegun, rifle, sniper, knife, c4, shield or
	// equipment.
	Kind string
	// What follows is 0 for what is no gun.
	Price, ClipPrice int
	// ClipBought is the rounds that come with one bought clip.
	ClipBought, Clip int
	// Reserve is the most rounds a player carries for it.
	Reserve int
	// Ammo is the name of its ammo, 762Nato.
	Ammo string
	// Slot and Position are where it stands in the list of the HUD.
	Slot, Position, Weight, Flags int
}

// FindItem finds one by its number or its name: ak47, weapon_ak47, cv47, item_kevlar, vest. It is false
// if the game has no such item.
func FindItem(item any) (ItemInfo, bool, error) {
	all, err := liveAs[[]any]("item_info", item)
	if err != nil || len(all) != 15 {
		return ItemInfo{}, false, err
	}
	text := func(at int) string {
		word, _ := all[at].(string)
		return word
	}
	number := func(at int) int {
		n, _ := all[at].(int64)
		return int(n)
	}
	return ItemInfo{
		ID: number(0), Name: text(1), Alias: text(2), OtherAlias: text(3), Kind: text(4),
		Price: number(5), ClipPrice: number(6), ClipBought: number(7), Clip: number(8),
		Reserve: number(9), Ammo: text(10),
		Slot: number(11), Position: number(12), Weight: number(13), Flags: number(14),
	}, true, nil
}
