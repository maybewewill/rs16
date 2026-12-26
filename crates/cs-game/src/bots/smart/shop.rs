//! Shopping, and weapons for mates who cannot buy one.

use cs_bot::buy::weapon_cost;

use super::*;

/// How far a thrown weapon gets, and how near is too near to throw it.
const THROW: std::ops::Range<f32> = 40.0..260.0;

pub(super) fn shop(
    g: &mut GameState,
    eng: &mut EngineApi<'_>,
    slot: usize,
    side: usize,
    dice: &mut Dice,
) {
    let Some(p) = g.players[slot].as_ref() else {
        return;
    };
    let cant = if side == 0 {
        g.rules.t_cant_buy()
    } else {
        g.rules.ct_cant_buy()
    };
    if cant || p.signals.state() & SIGNAL_BUY == 0 {
        return;
    }
    let inv = build_inventory_snapshot(p);
    let s = &g.bots.smarts;
    let team = || s.players.iter().filter(|p| p.side == side);
    let rank = team()
        .filter(|p| !p.mate.human && usize::from(p.mate.id) < slot)
        .count();
    let purse = Purse {
        side: bot_team(side),
        money: p.money,
        primary: inv.primary,
        secondary: inv.secondary,
        armor: p.armor,
        helmet: p.kevlar == player::ArmorType::VestHelm,
        kit: p.has_defuser,
        grenades: [inv.he_count, inv.flash_count, inv.smoke_count],
        bomb_map: g.rules.map_has_bomb_target(),
        vip_map: s.map.as_ref().is_some_and(|m| {
            m.goals
                .iter()
                .any(|g| g.kind == cs_bot::smart::map::GoalKind::Safety)
        }),
        sniper: rank % 4 == 1,
        kits: team().filter(|p| p.mate.kit).count(),
        first_round: p.money <= 1000,
        allowed: &g.bots.settings.weapon_restrictions,
    };
    let list = money::shop(&purse, s.crews[side].budget, &s.sides[side].skill, dice);
    for item in list {
        let alias = item.to_buy_command();
        if !crate::buy::internal_stopped(g, eng, slot as u8, alias) {
            player::client_command(g, eng, slot as u8, &[alias.to_string()]);
        }
    }
}

/// Who has money for a second rifle throws the first one to a mate who cannot buy any, bot or
/// person. Returns whether it did.
pub(super) fn give_to_mate(
    g: &mut GameState,
    eng: &mut EngineApi<'_>,
    slot: usize,
    side: usize,
) -> bool {
    let s = &g.bots.smarts;
    let Some(p) = g.players[slot].as_ref() else {
        return false;
    };
    let gun = build_inventory_snapshot(p)
        .primary
        .filter(|w| money::worth(*w) >= 80 && !w.is_sniper());
    let Some(gun) = gun else { return false };
    let enough = p.money >= weapon_cost(gun) + 300;
    let shop_open = p.signals.state() & SIGNAL_BUY != 0;
    if !enough || !shop_open || p.is_vip || s.sides[side].skill.teamwork < 0.5 {
        return false;
    }
    let Some(me) = s.players.iter().find(|p| usize::from(p.mate.id) == slot) else {
        return false;
    };
    let from = me.mate.pos;
    let mut poor: Vec<(f32, Id, Vec3)> = s
        .players
        .iter()
        .filter(|m| m.side == side && usize::from(m.mate.id) != slot)
        .filter(|m| m.mate.primary.is_none() && m.mate.money < 1500 && !m.mate.vip)
        .filter(|m| !s.gifts.contains(&m.mate.id))
        .map(|m| (m.mate.pos.distance(from), m.mate.id, m.mate.pos))
        .filter(|(far, _, to)| {
            THROW.contains(far) && EngineNavWorld(eng).trace_line(from, *to).fraction >= 1.0
        })
        .collect();
    poor.sort_by(|a, b| a.0.total_cmp(&b.0));
    let Some((_, mate, to)) = poor.first().copied() else {
        return false;
    };
    let Some(info) = crate::weapons::info::weapon_info(to_weapon_id(gun)) else {
        return false;
    };
    let id = eng.client_edict(slot as u8);
    let (yaw, _) = Smart::angles(from, to);
    if let Some(v) = eng.ent_mut(id) {
        v.v_angle = Vec3::new(0.0, yaw, 0.0);
        v.angles = Vec3::new(0.0, yaw, 0.0);
    }
    let name = Some(info.entity_name);
    if crate::inventory::drop_player_item(g, eng, slot as u8, name).is_none() {
        return false;
    }
    g.bots.smarts.gifts.push(mate);
    true
}
