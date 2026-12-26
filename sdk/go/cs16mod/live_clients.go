//go:build wasm

package cs16mod

// Clients: commands, what they have set, what they see and hear.

// What a plugin reads about a player. All of them ask the server.

func (p Player) flag(name string) (bool, error) {
	n, err := liveAs[int64](name, p)
	return n != 0, err
}

func (p Player) whole(name string) (int32, error) {
	n, err := liveAs[int64](name, p)
	return int32(n), err
}

func (p Player) UserID() (int32, error)       { return p.whole("player_userid") }
func (p Player) Authorized() (bool, error)    { return p.flag("player_authorized") }
func (p Player) Connecting() (bool, error)    { return p.flag("player_connecting") }
func (p Player) IsHLTV() (bool, error)        { return p.flag("player_hltv") }
func (p Player) Godmode() (bool, error)       { return p.flag("player_godmode") }
func (p Player) Noclip() (bool, error)        { return p.flag("player_noclip") }
func (p Player) Footsteps() (bool, error)     { return p.flag("player_footsteps") }
func (p Player) Submodel() (int32, error)     { return p.whole("player_submodel") }
func (p Player) Model() (string, error)       { return liveAs[string]("player_model", p) }
func (p Player) Gravity() (float32, error)    { return liveAs[float32]("player_gravity", p) }
func (p Player) Maxspeed() (float32, error)   { return liveAs[float32]("player_maxspeed", p) }
func (p Player) InBuyzone() (bool, error)     { return p.flag("player_in_buyzone") }
func (p Player) CanPlant() (bool, error)      { return p.flag("player_can_plant") }
func (p Player) VIP() (bool, error)           { return p.flag("player_vip") }
func (p Player) HasShield() (bool, error)     { return p.flag("player_has_shield") }
func (p Player) HasPrimary() (bool, error)    { return p.flag("player_has_primary") }
func (p Player) HasBomb() (bool, error)       { return p.flag("player_has_bomb") }
func (p Player) Zones() (int32, error)        { return p.whole("player_zones") }
func (p Player) FOV() (int32, error)          { return p.whole("player_fov") }
func (p Player) Zoom() (int32, error)         { return p.whole("player_zoom") }
func (p Player) TeamKiller() (bool, error)    { return p.flag("player_team_killer") }
func (p Player) HostageKills() (int32, error) { return p.whole("player_hostage_kills") }

// Buttons is the buttons (the IN_ bits) of the command that ran last.
func (p Player) Buttons() (int32, error) { return p.whole("player_buttons") }

// OldButtons is in its think the buttons of the command before: what is new was just pressed.
func (p Player) OldButtons() (int32, error) { return p.whole("player_old_buttons") }

// TimeConnected is the seconds since it connected.
func (p Player) TimeConnected() (float32, error) {
	return liveAs[float32]("player_time_connected", p)
}

func (p Player) TimeInGame() (float32, error) {
	return liveAs[float32]("player_time_in_game", p)
}

func (p Player) LastActivity() (float32, error) {
	return liveAs[float32]("player_last_activity", p)
}

func (p Player) set(name string, value any) error {
	_, err := Live(name, p, value)
	return err
}

// SetZoom takes a `CS_*_ZOOM`; keep holds it over shots and reloads.
func (p Player) SetZoom(kind int32, keep bool) error {
	_, err := Live("player_set_zoom", p, kind, keep)
	return err
}

func (p Player) SetVIP(vip bool) error        { return p.set("player_set_vip", vip) }
func (p Player) SetHasBomb(has bool) error    { return p.set("player_set_has_bomb", has) }
func (p Player) SetSubmodel(body int32) error { return p.set("player_set_submodel", body) }

// SetTeamKiller sets the mark and takes subtract frags, as cs_set_user_tked does.
func (p Player) SetTeamKiller(on bool, subtract int32) error {
	_, err := Live("player_set_team_killer", p, on, subtract)
	return err
}

func (p Player) SetHostageKills(kills int32) error {
	return p.set("player_set_hostage_kills", kills)
}

func (p Player) SetLastActivity(time float32) error {
	return p.set("player_set_last_activity", time)
}

// Rendering gives the fields of SetRendering as they are now.
func (p Player) Rendering() (fx int32, color Vec3, mode, amount int32, err error) {
	all, err := liveAs[[]any]("player_rendering", p)
	if err != nil || len(all) != 4 {
		return fx, color, mode, amount, err
	}
	number := func(at int) int32 {
		n, _ := all[at].(int64)
		return int32(n)
	}
	color, _ = all[1].(Vec3)
	return number(0), color, number(2), number(3), nil
}

// LastAttacker is who hurt the player last (found is false for nobody or the world).
func (p Player) LastAttacker() (by Player, found bool, weapon, hitplace int32, err error) {
	all, err := liveAs[[]any]("player_last_attacker", p)
	if err != nil || len(all) != 3 {
		return by, false, 0, 0, err
	}
	slot, found := all[0].(int64)
	w, _ := all[1].(int64)
	h, _ := all[2].(int64)
	return Player{Slot: int32(slot)}, found, int32(w), int32(h), nil
}

// AimingAt is what the player looks at, up to distance units away; hit is 0 for nothing.
func (p Player) AimingAt(distance float32) (hit Entity, hitgroup int32, far float32, err error) {
	all, err := liveAs[[]any]("player_aim", p, distance)
	if err != nil || len(all) != 3 {
		return hit, 0, 0, err
	}
	hit, _ = all[0].(Entity)
	group, _ := all[1].(int64)
	far, _ = all[2].(float32)
	return hit, int32(group), far, nil
}

// Hears reports whether this player hears the voice of other.
func (p Player) Hears(other Player) (bool, error) {
	n, err := liveAs[int64]("player_hears", p, other)
	return n != 0, err
}

func (p Player) SetHears(other Player, listen bool) error {
	_, err := Live("player_set_hears", p, other, listen)
	return err
}

// Info is a key of its userinfo, "" when it has none.
func (p Player) Info(key string) (string, error) { return liveAs[string]("player_info", p, key) }

func (p Player) SetInfo(key, value string) error {
	_, err := Live("player_set_info", p, key, value)
	return err
}

// SetFlags replaces the admin flags, given as letters.
func (p Player) SetFlags(letters string) error    { return p.set("player_set_flags", letters) }
func (p Player) AddFlags(letters string) error    { return p.set("player_add_flags", letters) }
func (p Player) RemoveFlags(letters string) error { return p.set("player_remove_flags", letters) }

// AddAdmin takes what a line of users.ini has; the password and account letters may be empty.
// It takes effect when the player comes.
func AddAdmin(auth, access, password, account string) error {
	_, err := Live("admin_add", auth, access, password, account)
	return err
}

// FlushAdmins takes every admin off the list, the ones of the server's files too.
func FlushAdmins() error {
	_, err := Live("admin_flush")
	return err
}
