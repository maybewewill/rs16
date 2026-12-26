//go:build wasm

package cs16mod

import (
	"fmt"
	"strconv"
	"strings"
)

// Cvars of the server.

// Cvar is one cvar by its name. Reading its value costs no call of the server: it comes from the
// copy the callback has.
type Cvar string

// CvarInfo is what a cvar was registered with. A nil limit is no limit on that side.
type CvarInfo struct {
	Default, Description string
	Flags                int32
	Min, Max             *float32
}

// RegisterCvar makes a cvar; one that is there keeps its value. min and max are nil for no limit.
// It works while the module is loaded.
func RegisterCvar(name, value, description string, flags int32, min, max *float32) (Cvar, error) {
	_, err := Live("cvar_create", name, value, description, flags, limitArg(min), limitArg(max))
	return Cvar(strings.ToLower(name)), err
}

// FindCvar gives the cvar of this name, or "" if the server has none.
func FindCvar(name string) (Cvar, error) {
	cvar := Cvar(strings.ToLower(name))
	if _, there := CvarString(string(cvar)); there {
		return cvar, nil
	}
	value, err := Live("cvar_value", string(cvar))
	if err != nil || value == nil {
		return "", err
	}
	return cvar, nil
}

func limitArg(limit *float32) any {
	if limit == nil {
		return nil
	}
	return *limit
}

// Value is the value now; empty while the module is loaded.
func (c Cvar) Value() (string, error) {
	if value, there := CvarString(string(c)); there {
		return value, nil
	}
	// A protected one is not in the copy.
	return liveAs[string]("cvar_value", string(c))
}

// Float is the number at the front of the value.
func (c Cvar) Float() (float32, error) {
	value, err := c.Value()
	value = strings.TrimSpace(value)
	end := 0
	for end < len(value) && (value[end] >= '0' && value[end] <= '9' || value[end] == '.' ||
		end == 0 && value[end] == '-') {
		end++
	}
	number, _ := strconv.ParseFloat(value[:end], 32)
	return float32(number), err
}

func (c Cvar) Int() (int32, error) {
	number, err := c.Float()
	return int32(number), err
}

func (c Cvar) Bool() (bool, error) {
	number, err := c.Int()
	return number != 0, err
}

// Set sets it at once; a value outside the limits becomes the limit.
func (c Cvar) Set(value string) error {
	_, err := Live("cvar_set", string(c), value)
	return err
}

func (c Cvar) Info() (CvarInfo, error) {
	all, err := liveAs[[]any]("cvar_info", string(c))
	if err != nil {
		return CvarInfo{}, err
	}
	if len(all) != 5 {
		return CvarInfo{}, fmt.Errorf("there is no cvar `%s`", c)
	}
	var info CvarInfo
	info.Default, _ = all[0].(string)
	info.Description, _ = all[1].(string)
	flags, _ := all[2].(int64)
	info.Flags = int32(flags)
	if x, there := all[3].(float32); there {
		info.Min = &x
	}
	if x, there := all[4].(float32); there {
		info.Max = &x
	}
	return info, nil
}

// SetBounds sets the limits of the value; nil for no limit on that side.
func (c Cvar) SetBounds(min, max *float32) error {
	_, err := Live("cvar_set_bounds", string(c), limitArg(min), limitArg(max))
	return err
}

// ChangeFlags takes remove away from the FCVAR_* flags and adds add.
func (c Cvar) ChangeFlags(remove, add int32) error {
	_, err := Live("cvar_set_flags", string(c), remove, add)
	return err
}

// OnChange calls fn whenever the value is another one; the number ends the watch.
func (c Cvar) OnChange(fn func(old, new string)) (int64, error) {
	run := func(args []any) Reply {
		if len(args) == 3 {
			old, _ := args[1].(string)
			now, _ := args[2].(string)
			fn(old, now)
		}
		return nil
	}
	watch, err := liveFunc("cvar_on_change", 1, run, string(c))
	id, _ := watch.(int64)
	return id, err
}

// OffCvarChange says whether there was such a watch.
func OffCvarChange(watch int64) (bool, error) {
	n, err := liveAs[int64]("cvar_off_change", watch)
	return n != 0, err
}

// QueryCvar calls fn when the client has told what name is set to.
func (p Player) QueryCvar(name string, fn func(p Player, value string)) error {
	run := func(args []any) Reply {
		if len(args) == 3 {
			value, _ := args[2].(string)
			fn(playerArg(args, 0), value)
		}
		return nil
	}
	_, err := liveFunc("player_query_cvar", 2, run, p, name)
	return err
}
