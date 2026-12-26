//go:build wasm

package cs16mod

// Orders for bots. Under every order a bot still shoots at the enemies it sees. An order ends with
// BotFree, with the bot's death, with the round, and when the player it is about is dead or gone.
// False: the bot cannot, for it is dead or no way leads there.

// BotGo lets the bot go there and stay.
func (p Player) BotGo(pos Vec3) (bool, error) { return liveBool("bot_go", p, pos) }

// BotHold lets the bot watch from there; no noise lures it away.
func (p Player) BotHold(pos Vec3) (bool, error) { return liveBool("bot_hold", p, pos) }

// BotHoldHere lets the bot watch from where it is.
func (p Player) BotHoldHere() (bool, error) { return liveBool("bot_hold", p) }

// BotAttack sends the bot after this player of the other team until they are dead.
func (p Player) BotAttack(target Player) (bool, error) { return liveBool("bot_attack", p, target) }

func (p Player) BotFollow(leader Player) (bool, error) { return liveBool("bot_follow", p, leader) }

// BotFree lets the bot think for itself again; true if it had an order.
func (p Player) BotFree() (bool, error) { return liveBool("bot_free", p) }

// BotBuy buys by the name of a buy command (ak47, vesthelm, hegren), with the bot's money and in its
// buy zone, and the bot buys nothing itself this round. True if it paid.
func (p Player) BotBuy(item string) (bool, error) { return liveBool("bot_buy", p, item) }

// BotTask is what the bot is doing, in one word (the guide has them all); empty for a human.
func (p Player) BotTask() (string, error) { return liveAs[string]("bot_task", p) }
