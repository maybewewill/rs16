//go:build wasm

package cs16mod

// Skins are models for players and weapons behind one command for the chat. The server keeps what
// each player chooses.
//
//	skins := cs16mod.Skins{Command: "/skins"}
//	// While the plugin is loaded:
//	skins.Open("Skins")
//	skins.Add(cs16mod.Skin{Name: "Arctic", Model: "arctic", Team: "t"})
type Skins struct {
	Command string
	// Data and Field are what prices are paid with: a whole number in PlayerData, which has to be
	// open already; Data is empty for the plugin's own. Without a Field it is the money of the game.
	Data, Field string
}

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
	// Price is paid once in the menu, then the player keeps the skin; 0 is for everybody.
	Price int
	// Prize: only Give hands it out.
	Prize bool
}

func (s Skins) Open(title string) error {
	var currency any
	if s.Field != "" {
		currency = []any{orNil(s.Data), s.Field}
	}
	_, err := Live("skins_open", s.Command, title, currency)
	return err
}

func (s Skins) Add(skin Skin) error {
	_, err := Live("skins_add", s.Command, skin.Name, orNil(skin.Model), orNil(skin.Weapon),
		orNil(skin.View), orNil(skin.Hand), orNil(skin.World), orNil(skin.Team), orNil(skin.Access),
		skin.Price, skin.Prize)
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

// Give makes the skin theirs from now on; whether it was not before.
func (s Skins) Give(p Player, name, weapon string) (bool, error) {
	return liveBool("skins_give", s.Command, p, name, orNil(weapon))
}

// Take takes the skin away; whether they had it. It works also for the name of a skin that the
// plugin does not have any more.
func (s Skins) Take(p Player, name, weapon string) (bool, error) {
	return liveBool("skins_take", s.Command, p, name, orNil(weapon))
}

// Owns is always true for a skin without a price.
func (s Skins) Owns(p Player, name, weapon string) (bool, error) {
	return liveBool("skins_owns", s.Command, p, name, orNil(weapon))
}
