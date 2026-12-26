//go:build wasm

package cs16mod

// Hud is a text with a name that does not overwrite those of other plugins. The original client
// shows four at once; the server gives out the places.
//
//	score := cs16mod.NewHud("score")
//	score.Y = 0.1
//	score.Show(player, "3 : 1", 5)
type Hud struct {
	Name string
	// X and Y go from 0 (left, top) to 1; -1 is the middle.
	X, Y float32
	// Color is red, green and blue.
	Color [3]uint8
	// Priority says who gets a place when all four are taken: the higher one.
	Priority int
	// Effect is "flicker", or "type" for letter by letter with FadeIn as the time of one letter.
	Effect          string
	FadeIn, FadeOut float32
}

// NewHud is a white text in the middle.
func NewHud(name string) Hud {
	return Hud{Name: name, X: -1, Y: -1, Color: [3]uint8{255, 255, 255}}
}

func (h Hud) args(p *Player) []any {
	color := Vec3{float32(h.Color[0]), float32(h.Color[1]), float32(h.Color[2])}
	args := []any{h.Name, h.X, h.Y, color, h.Priority, orNil(h.Effect), h.FadeIn, h.FadeOut}
	if p == nil {
		return append(args, nil)
	}
	return append(args, *p)
}

func (h Hud) show(p *Player, text string, seconds float32) (bool, error) {
	args := append(h.args(p), text)
	if seconds > 0 {
		args = append(args, seconds)
	}
	return liveBool("hud_show", args...)
}

// Show shows the text to a player. It takes the place of the one before with this name. When
// seconds is 0 it stays until Clear. False while all four places have texts of higher priority; it
// comes when there is one.
func (h Hud) Show(p Player, text string, seconds float32) (bool, error) {
	return h.show(&p, text, seconds)
}

// ShowAll shows the text to all players.
func (h Hud) ShowAll(text string, seconds float32) (bool, error) {
	return h.show(nil, text, seconds)
}

func (h Hud) Clear(p Player) error {
	_, err := Live("hud_clear", h.args(&p)...)
	return err
}

func (h Hud) ClearAll() error {
	_, err := Live("hud_clear", h.args(nil)...)
	return err
}
