//go:build wasm

package cs16mod

import (
	"encoding/binary"
	"errors"
	"fmt"
	"math"
	"unsafe"
)

// Calls the server answers in the middle of a callback. Each topic has its own file,
// live_<topic>.go. An error has the reason in words: a permission the manifest does not list, a
// wrong argument, an entity that is gone.

//go:wasmimport cs16_mod live_call
func rawLiveCall(name unsafe.Pointer, nameLen int32, args unsafe.Pointer, argsLen int32) int32

//go:wasmimport cs16_mod live_result
func rawLiveResult(out unsafe.Pointer, cap int32) int32

// Live calls a function of the server by name. Arguments are nil, bool, int, int32, int64,
// float32, string, Vec3, Entity, Player and []any; answers are nil, int64, float32, string, Vec3,
// Entity and []any.
func Live(name string, args ...any) (any, error) {
	var in []byte
	for _, arg := range args {
		var err error
		if in, err = appendLive(in, arg); err != nil {
			return nil, err
		}
	}
	nameAt, nameLen := strArg(name)
	size := rawLiveCall(nameAt, nameLen, unsafe.Pointer(unsafe.SliceData(in)), int32(len(in)))
	if size < 0 {
		why, _ := readString(512, rawLiveResult)
		return nil, errors.New(why)
	}
	out := make([]byte, size)
	rawLiveResult(unsafe.Pointer(unsafe.SliceData(out)), size)
	value, _, err := readLive(out)
	return value, err
}

// liveAs calls name and expects an answer of type T; nil is the zero value.
func liveAs[T any](name string, args ...any) (T, error) {
	var none T
	value, err := Live(name, args...)
	if err != nil || value == nil {
		return none, err
	}
	if typed, ok := value.(T); ok {
		return typed, nil
	}
	return none, fmt.Errorf("`%s` answered with something else: %v", name, value)
}

func appendLive(out []byte, value any) ([]byte, error) {
	number := func(tag byte, x int64) []byte {
		return binary.LittleEndian.AppendUint64(append(out, tag), uint64(x))
	}
	float := func(out []byte, x float32) []byte {
		return binary.LittleEndian.AppendUint32(out, math.Float32bits(x))
	}
	switch x := value.(type) {
	case nil:
		return append(out, 0), nil
	case bool:
		if x {
			return number(1, 1), nil
		}
		return number(1, 0), nil
	case int:
		return number(1, int64(x)), nil
	case int32:
		return number(1, int64(x)), nil
	case int64:
		return number(1, x), nil
	case float32:
		return float(append(out, 2), x), nil
	case string:
		out = binary.LittleEndian.AppendUint32(append(out, 3), uint32(len(x)))
		return append(out, x...), nil
	case []byte:
		out = binary.LittleEndian.AppendUint32(append(out, 7), uint32(len(x)))
		return append(out, x...), nil
	case Vec3:
		return float(float(float(append(out, 4), x.X), x.Y), x.Z), nil
	case []any:
		out = binary.LittleEndian.AppendUint32(append(out, 5), uint32(len(x)))
		for _, item := range x {
			var err error
			if out, err = appendLive(out, item); err != nil {
				return nil, err
			}
		}
		return out, nil
	case Entity:
		if x == 0 {
			return append(out, 0), nil
		}
		return number(6, int64(x)), nil
	case Player:
		return number(6, int64(x.EdictIndex())), nil
	}
	return nil, fmt.Errorf("%T cannot go into a live call", value)
}

// liveSizes has the bytes after each tag; those of a text, a list and of bytes are its length.
var liveSizes = [...]int{0, 8, 4, 4, 12, 4, 8, 4}

var errLiveAnswer = errors.New("the answer cannot be read")

// readLive reads one value and gives the bytes after it.
func readLive(in []byte) (any, []byte, error) {
	if len(in) == 0 {
		return nil, nil, errLiveAnswer
	}
	tag, in := in[0], in[1:]
	if int(tag) >= len(liveSizes) || len(in) < liveSizes[tag] {
		return nil, nil, errLiveAnswer
	}
	size := liveSizes[tag]
	head, rest := in[:size], in[size:]
	word := func(at int) uint32 { return binary.LittleEndian.Uint32(head[at:]) }
	switch tag {
	case 0:
		return nil, rest, nil
	case 1:
		return int64(binary.LittleEndian.Uint64(head)), rest, nil
	case 2:
		return math.Float32frombits(word(0)), rest, nil
	case 3, 7:
		n := int(word(0))
		if n < 0 || n > len(rest) {
			return nil, nil, errLiveAnswer
		}
		if tag == 7 {
			return rest[:n:n], rest[n:], nil
		}
		return string(rest[:n]), rest[n:], nil
	case 4:
		return Vec3{
			X: math.Float32frombits(word(0)),
			Y: math.Float32frombits(word(4)),
			Z: math.Float32frombits(word(8)),
		}, rest, nil
	case 5:
		all := []any{}
		for n := word(0); n > 0; n-- {
			var item any
			var err error
			if item, rest, err = readLive(rest); err != nil {
				return nil, nil, err
			}
			all = append(all, item)
		}
		return all, rest, nil
	}
	return Entity(binary.LittleEndian.Uint64(head)), rest, nil
}
