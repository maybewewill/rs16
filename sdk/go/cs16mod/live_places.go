//go:build wasm

package cs16mod

// Place is one of the named places of the map, which /edit makes and configs/places/<map>.toml
// keeps. Others may have the same name.
type Place struct {
	ID   int64
	Kind string // box, point, spawn or model
	Name string
	At   Vec3 // the lower corner of a box
	Max  Vec3 // the upper corner of a box
	Yaw  float32
	Note string // what it is for, in the words of who made it
	What string // the team of a spawn: t, ct or empty for both; the file of a model
}

// Places gives the places with this name in the order of the file, all of the map for an empty one.
func Places(name string) ([]Place, error) {
	var wanted any
	if name != "" {
		wanted = name
	}
	rows, err := liveAs[[]any]("place_list", wanted)
	out := make([]Place, 0, len(rows))
	for _, item := range rows {
		row, ok := item.([]any)
		if !ok || len(row) != 8 {
			continue
		}
		var p Place
		p.ID, _ = row[0].(int64)
		p.Kind, _ = row[1].(string)
		p.Name, _ = row[2].(string)
		p.At, _ = row[3].(Vec3)
		p.Max, _ = row[4].(Vec3)
		p.Yaw, _ = row[5].(float32)
		p.What, _ = row[6].(string)
		p.Note, _ = row[7].(string)
		out = append(out, p)
	}
	return out, err
}

// row is the place as the server reads it, without its number.
func (p Place) row() []any {
	var upper any
	if p.Kind == "box" {
		upper = p.Max
	}
	return []any{p.Kind, p.Name, p.At, upper, p.Yaw, p.What}
}

// AddPlace makes a place and gives its number; ID and Note do not count. This and all below need
// the permission files; other plugins see the change at once, the next map only after SavePlaces.
func AddPlace(p Place) (int64, error) {
	return liveAs[int64]("place_add", p.row()...)
}

// ChangePlace puts something else under the number p.ID. The note stays.
func ChangePlace(p Place) error {
	_, err := Live("place_change", append([]any{p.ID}, p.row()...)...)
	return err
}

// NotePlace writes down what a place is for: at most 96 characters.
func NotePlace(id int64, note string) error {
	_, err := Live("place_note", id, note)
	return err
}

// RemovePlace says whether there was a place with this number.
func RemovePlace(id int64) (bool, error) {
	was, err := liveAs[int64]("place_remove", id)
	return was != 0, err
}

// SavePlaces writes the file of the map and gives its name.
func SavePlaces() (string, error) {
	return liveAs[string]("place_save")
}

// UnsavedPlaces says whether there are changes that no file has yet.
func UnsavedPlaces() (bool, error) {
	unsaved, err := liveAs[int64]("place_unsaved")
	return unsaved != 0, err
}
