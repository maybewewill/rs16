//go:build wasm

package cs16mod

// Shop is a menu of things with prices.
//
//	shop := cs16mod.Shop{Command: "/shop", Title: "Shop"}
//	// While the plugin is loaded:
//	shop.Open()
//	shop.Item(cs16mod.Item{Name: "100 health", Price: 1000}, func(p cs16mod.Player) cs16mod.Reply {
//		p.SetHealth(100)
//		return nil
//	})
type Shop struct {
	// Command opens it in the chat.
	Command, Title string
	// Data and Field are what players pay with: a whole number in PlayerData, which has to be open
	// already; Data is empty for the plugin's own. Without a Field it is the money of the game.
	Data, Field string
	// Dead: the dead may buy, too.
	Dead bool
}

// Item is something to buy.
type Item struct {
	Name  string
	Price int
	// PerRound and PerMap are how often one player can buy it; 0 is without a limit.
	PerRound, PerMap int
	// Team is "t" or "ct".
	Team string
	// Access is letters of admin flags.
	Access string
	// Class is the name of a PlayerClass of this plugin.
	Class string
}

func (s Shop) Open() error {
	var currency any
	if s.Field != "" {
		currency = []any{orNil(s.Data), s.Field}
	}
	_, err := Live("shop_open", s.Title, s.Command, currency, s.Dead)
	return err
}

// Item adds something to buy; fn hands it out. When it gives back false or a text for the player,
// the price is given back.
func (s Shop) Item(i Item, fn func(Player) Reply) error {
	call := func(args []any) Reply { return fn(playerArg(args, 0)) }
	_, err := liveFunc("shop_item", 3, call, s.Command, i.Name, i.Price, i.PerRound, i.PerMap,
		orNil(i.Team), orNil(i.Access), orNil(i.Class))
	return err
}

func (s Shop) Show(p Player) error {
	_, err := Live("shop_show", s.Command, p)
	return err
}

// Buy is as if the player had chosen it in the menu, with the next frame.
func (s Shop) Buy(p Player, item string) error {
	_, err := Live("shop_buy", s.Command, p, item)
	return err
}
