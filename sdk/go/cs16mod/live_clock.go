//go:build wasm

package cs16mod

import "time"

// The clock of a module in Go knows no time zone; these are the date and the time of the server.

// Now is the time of the server's clock, in its time zone.
func Now() (time.Time, error) { return moment(nil) }

// LocalTime is another time, in seconds since 1970, in the time zone of the server.
func LocalTime(unix int64) (time.Time, error) { return moment(unix) }

func moment(at any) (time.Time, error) {
	all, err := liveAs[[]any]("clock_now", at)
	if err != nil || len(all) != 9 {
		return time.Time{}, err
	}
	n := func(i int) int { x, _ := all[i].(int64); return int(x) }
	unix, _ := all[0].(int64)
	shown := time.Date(n(1), time.Month(n(2)), n(3), n(4), n(5), n(6), 0, time.UTC)
	zone := time.FixedZone("", int(shown.Unix()-unix))
	return time.Unix(unix, 0).In(zone), nil
}

// FormatTime writes a time by the letters of C's strftime: %Y-%m-%d %H:%M.
func FormatTime(format string, unix int64) (string, error) {
	return liveAs[string]("clock_format", format, unix)
}

// ParseTime reads a time by the same letters; what the text does not say is as now. It is false if
// the text is no such time.
func ParseTime(text, format string) (int64, bool, error) {
	value, err := Live("clock_parse", text, format)
	unix, ok := value.(int64)
	return unix, ok, err
}
