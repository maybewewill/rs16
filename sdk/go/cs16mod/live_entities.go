//go:build wasm

package cs16mod

import "fmt"

// Entity is one entity: the place in the server's table with a number that no other entity had
// there. When the entity is gone every call is an error, also when the place has a new one. The
// zero value is no entity.
type Entity int64

// CreateEntity makes an entity of a class; 0 if another plugin forbids it, and while the module is
// loaded.
func CreateEntity(classname string) (Entity, error) { return liveAs[Entity]("ent_create", classname) }

// EntityAt is the entity that is at index now, or 0.
func EntityAt(index int32) (Entity, error) { return liveAs[Entity]("ent_handle", index) }

func EntitiesByClass(classname string) ([]Entity, error) {
	return entityList(liveAs[[]any]("ents_by_class", classname))
}

// EntitiesInSphere finds the entities within radius units; an empty classname is every class.
func EntitiesInSphere(origin Vec3, radius float32, classname string) ([]Entity, error) {
	var class any
	if classname != "" {
		class = classname
	}
	return entityList(liveAs[[]any]("ents_in_sphere", origin, radius, class))
}

func entityList(all []any, err error) ([]Entity, error) {
	out := make([]Entity, 0, len(all))
	for _, item := range all {
		if e, ok := item.(Entity); ok {
			out = append(out, e)
		}
	}
	return out, err
}

// SetEntities sets the same fields of many entities with one call, which is much cheaper than one
// call for each value. A row is an entity and its value for each of fields. It gives back the
// entities that are not there any more.
func SetEntities(fields []string, rows [][]any) ([]Entity, error) {
	names := make([]any, len(fields))
	for i, name := range fields {
		names[i] = name
	}
	all := make([]any, len(rows))
	for i, row := range rows {
		all[i] = row
	}
	return entityList(liveAs[[]any]("ents_set", names, all))
}

func (e Entity) Index() int32 { return int32(e & 0xffff) }

// Valid reports whether the entity is still there.
func (e Entity) Valid() bool {
	yes, err := liveAs[int64]("ent_valid", e)
	return err == nil && yes != 0
}

// Get reads a field by its name in the original's entvars_t: health, velocity, iuser1.
func (e Entity) Get(field string) (any, error) { return Live("ent_get", e, field) }

// Set sets a field. model, viewmodel and weaponmodel need a file that was precached.
func (e Entity) Set(field string, value any) error {
	_, err := Live("ent_set", e, field, value)
	return err
}

func (e Entity) SetSize(mins, maxs Vec3) error {
	_, err := Live("ent_set_size", e, mins, maxs)
	return err
}

// KeyValue gives the entity a key and value as in a map, before Spawn.
func (e Entity) KeyValue(key, value string) error {
	_, err := Live("ent_key_value", e, key, value)
	return err
}

// Spawn lets the game start the entity; false if it did not want to live.
func (e Entity) Spawn() (bool, error) {
	yes, err := liveAs[int64]("ent_spawn", e)
	return yes != 0, err
}

func (e Entity) Remove() error {
	_, err := Live("ent_remove", e)
	return err
}

// Tie lets the entity go when the plugin goes: when it is unloaded, loaded anew or stopped by an error.
func (e Entity) Tie() error {
	_, err := Live("ent_tie", e)
	return err
}

// GoesBack lets the entity go back in time with the game (Rewind). What a plugin made stays as it is without this.
func (e Entity) GoesBack() error {
	_, err := Live("ent_goes_back", e)
	return err
}

// What a trace goes through.
const (
	IgnoreNothing  int32 = 0
	IgnoreMonsters int32 = 1 // players and everything else that is no brush
	IgnoreMissile  int32 = 2 // like the flight of a missile
)

// Trace is what a trace hit. Fraction 1 is the whole way; the world is entity 0 of the server,
// which here has a handle like every other.
type Trace struct {
	Fraction   float32
	End        Vec3
	Normal     Vec3
	Entity     Entity
	Hitgroup   int64
	AllSolid   bool
	StartSolid bool
}

// TraceLineFull goes from start to end, past the entity skip (0 for none).
func TraceLineFull(start, end Vec3, ignore int32, skip Entity) (Trace, error) {
	return traceOf(liveAs[[]any]("trace_line", start, end, ignore, skip))
}

// TraceHullFull is the same with a box: hull 0 is a point, 1 a standing player, 2 a large monster, 3 a
// crouched player.
func TraceHullFull(start, end Vec3, hull, ignore int32, skip Entity) (Trace, error) {
	return traceOf(liveAs[[]any]("trace_hull", start, end, hull, ignore, skip))
}

// Line is where a trace starts and ends.
type Line struct{ Start, End Vec3 }

// TraceLines traces many lines with one call, which is much cheaper than one call for each.
func TraceLines(lines []Line, ignore int32, skip Entity) ([]Trace, error) {
	in := make([]any, len(lines))
	for i, line := range lines {
		in[i] = []any{line.Start, line.End}
	}
	all, err := liveAs[[]any]("trace_lines", in, ignore, skip)
	out := make([]Trace, 0, len(all))
	for _, item := range all {
		values, _ := item.([]any)
		t, wrong := traceOf(values, nil)
		if wrong != nil {
			return nil, wrong
		}
		out = append(out, t)
	}
	return out, err
}

// ContentsAt says what is in each of these places, as the numbers CONTENTS_*: -1 is air, -2 solid, -3
// water.
func ContentsAt(places []Vec3) ([]int32, error) {
	in := make([]any, len(places))
	for i, place := range places {
		in[i] = place
	}
	all, err := liveAs[[]any]("contents_at", in)
	out := make([]int32, len(all))
	for i, kind := range all {
		number, _ := kind.(int64)
		out[i] = int32(number)
	}
	return out, err
}

// RedirectBullet lets the bullet of the hook HookBullet go on from another place instead of hitting,
// with the distance it has left. The hook comes again for what it hits there, 8 times at most.
func RedirectBullet(start, direction Vec3) error {
	_, err := Live("redirect_bullet", start, direction)
	return err
}

func traceOf(all []any, err error) (Trace, error) {
	if err != nil {
		return Trace{}, err
	}
	if len(all) != 7 {
		return Trace{}, fmt.Errorf("a trace of %d values", len(all))
	}
	var t Trace
	t.Fraction, _ = all[0].(float32)
	t.End, _ = all[1].(Vec3)
	t.Normal, _ = all[2].(Vec3)
	t.Entity, _ = all[3].(Entity)
	t.Hitgroup, _ = all[4].(int64)
	t.AllSolid = all[5] == int64(1)
	t.StartSolid = all[6] == int64(1)
	return t, nil
}
