//go:build wasm

package cs16mod

// Scheduler makes tasks: functions that run later. They end with the map; one that is made while
// the plugin is loaded starts again with every map.
//
//	cs16mod.Scheduler{}.After(5, func() { cs16mod.PrintAll("five seconds") })
//	cs16mod.Scheduler{Name: "count"}.Every(1, 10, count)
type Scheduler struct {
	// Name: a new task takes the place of the old one with its name.
	Name string
	// Keep: the task goes on after a map change with the time that was left.
	Keep bool
}

// Task is one task; TaskNamed finds it by its name.
type Task struct{ which any }

func TaskNamed(name string) Task { return Task{name} }

func (s Scheduler) options(player any) []any {
	var name any
	if s.Name != "" {
		name = s.Name
	}
	return []any{player, name, s.Keep}
}

func (s Scheduler) task(name string, player any, fn func([]any) Reply, start ...any) (Task, error) {
	id, err := liveFunc(name, 1, fn, append(start, s.options(player)...)...)
	return Task{id}, err
}

// After runs fn once, after this time.
func (s Scheduler) After(seconds float32, fn func()) (Task, error) {
	return s.task("task_after", nil, func([]any) Reply { fn(); return nil }, seconds)
}

// AfterFor is After for a player: the task ends when they leave.
func (s Scheduler) AfterFor(p Player, seconds float32, fn func(Player)) (Task, error) {
	run := func(args []any) Reply { fn(playerArg(args, 0)); return nil }
	return s.task("task_after", p, run, seconds)
}

// Every runs fn again and again in this distance; times 0 is without end.
func (s Scheduler) Every(seconds float32, times int, fn func()) (Task, error) {
	return s.task("task_every", nil, func([]any) Reply { fn(); return nil }, seconds, times)
}

// EveryFor is Every for a player: the task ends when they leave.
func (s Scheduler) EveryFor(p Player, seconds float32, times int, fn func(Player)) (Task, error) {
	run := func(args []any) Reply { fn(playerArg(args, 0)); return nil }
	return s.task("task_every", p, run, seconds, times)
}

// NextFrame runs fn once, with the next frame.
func (s Scheduler) NextFrame(fn func()) (Task, error) { return s.After(0, fn) }

func liveBool(name string, args ...any) (bool, error) {
	yes, err := liveAs[int64](name, args...)
	return yes != 0, err
}

// Cancel is false when the task has ended already.
func (t Task) Cancel() (bool, error) { return liveBool("task_cancel", t.which) }

// Change lets the task run after this time, and from then on in this distance.
func (t Task) Change(seconds float32) (bool, error) {
	return liveBool("task_change", t.which, seconds)
}

func (t Task) Exists() (bool, error) { return liveBool("task_exists", t.which) }

// Left is the seconds until the task runs next; 0 when there is none.
func (t Task) Left() (float32, error) { return liveAs[float32]("task_left", t.which) }
