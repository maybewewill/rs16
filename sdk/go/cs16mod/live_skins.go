//go:build wasm

package cs16mod

// Skins are models for players and weapons behind one command for the chat. The server keeps what
// each player chooses.
//
//	skins := cs16mod.Skins{Command: "/skins"}
//	// While the plugin is loaded:
//	skins.Open("Skins")
//	skins.Add(cs16mod.Skin{Name: "Arctic", Model: "arctic", Team: "t"})
type Skins struct{ Command string }

// Skin is a player model, or models for a weapon. What is empty is as usual.
type Skin struct {
	Name string
	// Model is the folder in models/player.
	Model string
	// Weapon is a name like ak47.
	Weapon string
	// View is the weapon as the player sees it, Hand as the others see it, World on the ground.
	View, Hand, World string
	// Team is t, ct, or empty for both.
	Team string
	// Access has letters of admin flags; empty for everybody.
	Access string
}

func (s Skins) Open(title string) error {
	_, err := Live("skins_open", s.Command, title)
	return err
}

func (s Skins) Add(skin Skin) error {
	_, err := Live("skins_add", s.Command, skin.Name, orNil(skin.Model), orNil(skin.Weapon),
		orNil(skin.View), orNil(skin.Hand), orNil(skin.World), orNil(skin.Team), orNil(skin.Access))
	return err
}

// Show opens the menu.
func (s Skins) Show(p Player) error {
	_, err := Live("skins_show", s.Command, p)
	return err
}

// Choose chooses for the player: name empty is the usual look, weapon empty the player model.
func (s Skins) Choose(p Player, name, weapon string) error {
	_, err := Live("skins_choose", s.Command, p, orNil(name), orNil(weapon))
	return err
}

// Chosen is the name of what the player chose, empty for the usual look.
func (s Skins) Chosen(p Player, weapon string) (string, error) {
	name, err := Live("skins_chosen", s.Command, p, orNil(weapon))
	text, _ := name.(string)
	return text, err
}
