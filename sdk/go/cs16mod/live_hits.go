//go:build wasm

package cs16mod

// Which parts of whom the shots of a player may hit. The rules of an attacker end when they leave.
const (
	HitRest = iota
	HitHead
	HitChest
	HitStomach
	HitLeftArm
	HitRightArm
	HitLeftLeg
	HitRightLeg
)

// LetHit lets shots hit only these parts; nil is every part, an empty slice none. Without an
// attacker or a target (nil) it goes for every player who is there now, not for those who join
// later. A shot that meets a closed part ends there.
func LetHit(parts []int, attacker, target *Player) error {
	var list any
	if parts != nil {
		all := make([]any, len(parts))
		for i, part := range parts {
			all[i] = part
		}
		list = all
	}
	_, err := Live("hits_let", list, playerOrNil(attacker), playerOrNil(target))
	return err
}

// CanHit gives the parts of target that shots of the player hit.
func (p Player) CanHit(target Player) ([]int, error) {
	all, err := liveAs[[]any]("hits_allowed", p, target)
	parts := make([]int, 0, len(all))
	for _, part := range all {
		if n, ok := part.(int64); ok {
			parts = append(parts, int(n))
		}
	}
	return parts, err
}
