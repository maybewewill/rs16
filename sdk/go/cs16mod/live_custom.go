//go:build wasm

package cs16mod

// Weapons of plugins. Permission `entities`.

// CustomWeapon is a weapon of the plugin's own on the base of one of the game. A field left at
// zero is as the base weapon has it.
type CustomWeapon struct {
	ID   string
	Base int32
	Name string

	VModel, PModel, WModel              string
	FireSound, ReloadSound, DeploySound string

	// Damage, FireRate, Recoil, Spread and Knockback are factors against the base weapon.
	Damage, FireRate, Recoil, Spread, Knockback float32

	Clip, Reserve, Price int32
	ReloadTime           float32 // seconds
	Speed                float32 // units per second
}

// Register tells the server about the weapon; do it while the plugin starts.
func (w CustomWeapon) Register() error {
	args := []any{w.ID, w.Base}
	text := func(key, value string) {
		if value != "" {
			args = append(args, key, value)
		}
	}
	text("name", w.Name)
	text("v_model", w.VModel)
	text("p_model", w.PModel)
	text("w_model", w.WModel)
	text("fire_sound", w.FireSound)
	text("reload_sound", w.ReloadSound)
	text("deploy_sound", w.DeploySound)
	ratio := func(key string, value float32) {
		if value != 0 {
			args = append(args, key, value)
		}
	}
	ratio("damage", w.Damage)
	ratio("fire_rate", w.FireRate)
	ratio("recoil", w.Recoil)
	ratio("spread", w.Spread)
	ratio("knockback", w.Knockback)
	ratio("reload_time", w.ReloadTime)
	ratio("speed", w.Speed)
	whole := func(key string, value int32) {
		if value != 0 {
			args = append(args, key, value)
		}
	}
	whole("clip", w.Clip)
	whole("reserve", w.Reserve)
	whole("price", w.Price)
	_, err := Live("custom_weapon_add", args...)
	return err
}

// OnShot calls fn after every shot of the weapon.
func (w CustomWeapon) OnShot(fn func(p Player)) error {
	run := func(args []any) Reply {
		fn(playerArg(args, 0))
		return nil
	}
	_, err := liveFunc("custom_weapon_on_shot", 1, run, w.ID)
	return err
}

// OnHit calls fn for every player the weapon hurts.
func (w CustomWeapon) OnHit(fn func(attacker, victim Player, damage float32, hitGroup int64)) error {
	run := func(args []any) Reply {
		if len(args) == 4 {
			damage, _ := args[2].(float32)
			hitGroup, _ := args[3].(int64)
			fn(playerArg(args, 0), playerArg(args, 1), damage, hitGroup)
		}
		return nil
	}
	_, err := liveFunc("custom_weapon_on_hit", 1, run, w.ID)
	return err
}

// BuyCustomWeapon takes the price and gives the weapon; false without the money.
func (p Player) BuyCustomWeapon(id string) (bool, error) {
	sold, err := liveAs[int64]("custom_weapon_buy", p, id)
	return sold != 0, err
}
