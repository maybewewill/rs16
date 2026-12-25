//go:build wasm

package cs16mod

// Functions of the plugin that the server calls back: what a live call gets where the guide says
// `func`.

// Reply is what a function can give back to the server: nil, a bool, or a string with the reason
// for a no, which the player gets to read.
type Reply any

const (
	callLast = 1 // this was the last call: the function is not needed any more
	callDrop = 2 // only forget the function
)

var (
	liveFuncs    = map[int32]func(args []any) Reply{}
	lastLiveFunc int32
)

// liveFunc makes the live call name with fn in the place at of the arguments. The answer is what
// the server says, or the number of the function when it says nothing.
func liveFunc(name string, at int, fn func(args []any) Reply, args ...any) (any, error) {
	lastLiveFunc++
	id := lastLiveFunc
	liveFuncs[id] = fn
	all := append(append(append([]any{}, args[:at]...), id), args[at:]...)
	answer, err := Live(name, all...)
	if err != nil {
		delete(liveFuncs, id)
		return nil, err
	}
	if answer == nil {
		return int64(id), nil
	}
	return answer, nil
}

// playerArg reads the argument at as a player; what the server names by an index alone is one.
func playerArg(args []any, at int) Player {
	if at < len(args) {
		if e, ok := args[at].(Entity); ok {
			return NewPlayer(int32(e) - 1)
		}
	}
	return NewPlayer(0)
}

//go:wasmexport cs_mod_call
func csModCall(cbID, flags, size int32) int32 {
	fn := liveFuncs[cbID]
	if flags&(callLast|callDrop) != 0 {
		delete(liveFuncs, cbID)
	}
	if fn == nil || flags&callDrop != 0 {
		return 0
	}
	in, _ := readString(int(size), rawLiveResult)
	var args []any
	for rest := []byte(in); len(rest) > 0; {
		var value any
		var err error
		if value, rest, err = readLive(rest); err != nil {
			return 0
		}
		args = append(args, value)
	}
	switch reply := fn(args).(type) {
	case bool:
		if reply {
			return 1
		}
		return 2
	case string:
		p, n := strArg(reply)
		rawHookSetOverrideStr(p, n)
		return 3
	}
	return 0
}

// orNil is the text for a live call, where an empty one stands for nothing.
func orNil(text string) any {
	if text == "" {
		return nil
	}
	return text
}
