//go:build wasm

package cs16mod

// Prop is a kind of thing with a model, of which there may be many. They go when a round starts,
// with the map and with the plugin.
//
//	loot := cs16mod.Prop{Model: "models/w_ak47.mdl"}
//	// While the plugin is loaded:
//	loot.Open()
//	loot.OnTouch(func(p cs16mod.Player, e cs16mod.Entity) { /* give it and e.Remove() */ })
//	// Later:
//	loot.Add(cs16mod.Vec3{0, 0, 64}, 90)
type Prop struct {
	Model string
	// Name is needed for two kinds with the same model; without one it is the model.
	Name string
	// Solid: players cannot walk through it.
	Solid bool
	// Falls: it falls to the ground.
	Falls bool
	// Size is width, depth and height, 32 each when it is left out. The middle of its bottom is
	// where the thing is.
	Size Vec3
	// Animation is the name of a sequence of the model.
	Animation string
	// Keep: it stays when a round starts.
	Keep bool
}

func (k Prop) key() string {
	if k.Name == "" {
		return k.Model
	}
	return k.Name
}

func (k Prop) Open() error {
	var size any
	if k.Size != (Vec3{}) {
		size = k.Size
	}
	_, err := Live("prop_open", k.key(), k.Model, k.Solid, k.Falls, size, orNil(k.Animation), k.Keep)
	return err
}

func entityArg(args []any, at int) Entity {
	if at < len(args) {
		if e, ok := args[at].(Entity); ok {
			return e
		}
	}
	return 0
}

func (k Prop) withPlayer(name string, fn func(Player, Entity)) error {
	call := func(args []any) Reply {
		fn(playerArg(args, 0), entityArg(args, 1))
		return nil
	}
	_, err := liveFunc(name, 1, call, k.key())
	return err
}

// OnTouch tells once for each time a player comes to it.
func (k Prop) OnTouch(fn func(Player, Entity)) error { return k.withPlayer("prop_touch", fn) }

// OnUse tells when a player looks at it from near and presses the key to use things.
func (k Prop) OnUse(fn func(Player, Entity)) error { return k.withPlayer("prop_use", fn) }

// OnArrive tells when it is at the end of its way.
func (k Prop) OnArrive(fn func(Entity)) error {
	call := func(args []any) Reply {
		fn(entityArg(args, 0))
		return nil
	}
	_, err := liveFunc("prop_arrive", 1, call, k.key())
	return err
}

// Add gives 0 when another plugin was against it.
func (k Prop) Add(at Vec3, yaw float32) (Entity, error) {
	return liveAs[Entity]("prop_add", k.key(), at, yaw)
}

func (k Prop) All() ([]Entity, error) {
	return entityList(liveAs[[]any]("prop_all", k.key()))
}

// Clear removes all of them.
func (k Prop) Clear() error {
	_, err := Live("prop_clear", k.key())
	return err
}

// Animate plays a sequence of the model by its name. Speed 1 is as it was made.
func (k Prop) Animate(e Entity, animation string, speed float32) error {
	_, err := Live("prop_animate", k.key(), e, animation, speed)
	return err
}

// Move moves it along a curve through these places in this time, and turns it that way. Again:
// from the last back to the first, without an end.
func (k Prop) Move(e Entity, points []Vec3, seconds float32, again bool) error {
	all := make([]any, len(points))
	for i, p := range points {
		all[i] = p
	}
	_, err := Live("prop_move", k.key(), e, all, seconds, again)
	return err
}

// Stop lets it stay where it is. False when it did not move.
func (k Prop) Stop(e Entity) (bool, error) { return liveBool("prop_stop", k.key(), e) }
