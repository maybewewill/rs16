//! What is counted, and how sure a share of won rounds is.

/// What one team did in one half, or one side in all its halves.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SideStats {
    /// Rounds won as terrorists and as counter-terrorists.
    pub won: [u32; 2],
    /// Decided rounds played as terrorists and as counter-terrorists.
    pub played: [u32; 2],
    /// Rounds won by reaching the goal of the map, by killing the other team, by time.
    pub by: [u32; 3],
    pub kills: u32,
    pub deaths: u32,
    /// Those of [`deaths`](Self::deaths) without an enemy's hand: falls, water, the own grenade,
    /// the bomb.
    pub accidents: u32,
    pub headshots: u32,
    pub planted: u32,
    pub defused: u32,
    pub exploded: u32,
    pub hostages: u32,
    /// Times the VIP got away.
    pub vip: u32,
    /// Kills of somebody who had killed a team mate at most [`TRADE_SECS`] before.
    ///
    /// [`TRADE_SECS`]: crate::watch::TRADE_SECS
    pub trades: u32,
    /// Health that enemies lost to HE grenades.
    pub grenade_damage: f64,
    pub shots: u32,
    /// Shots while no living enemy was in a free line (world, doors, smoke), nor had been at a
    /// shot in the second before.
    pub unseen: u32,
    /// Shots like these at something that can break and is near: meant for it, so they are not in
    /// [`unseen`](Self::unseen), whatever they hit before it.
    pub at_things: u32,
    /// Those of [`unseen`](Self::unseen) that went right at an enemy behind the wall.
    pub unseen_at_enemy: u32,
    /// Seconds the bots were alive and free to move, and of these stuck.
    pub alive_secs: f64,
    pub stuck_secs: f64,
}

impl SideStats {
    pub fn add(&mut self, o: &Self) {
        for i in 0..2 {
            self.won[i] += o.won[i];
            self.played[i] += o.played[i];
        }
        for i in 0..3 {
            self.by[i] += o.by[i];
        }
        self.accidents += o.accidents;
        self.vip += o.vip;
        self.kills += o.kills;
        self.deaths += o.deaths;
        self.headshots += o.headshots;
        self.planted += o.planted;
        self.defused += o.defused;
        self.exploded += o.exploded;
        self.hostages += o.hostages;
        self.trades += o.trades;
        self.grenade_damage += o.grenade_damage;
        self.shots += o.shots;
        self.unseen += o.unseen;
        self.at_things += o.at_things;
        self.unseen_at_enemy += o.unseen_at_enemy;
        self.alive_secs += o.alive_secs;
        self.stuck_secs += o.stuck_secs;
    }

    pub fn rounds_won(&self) -> u32 {
        self.won[0] + self.won[1]
    }
}

/// How a round ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum End {
    Killed,
    Bomb,
    Defused,
    Hostages,
    VipAway,
    VipDead,
    Time,
    Other,
}

impl End {
    pub const ALL: [(Self, &'static str); 8] = [
        (Self::Killed, "a team dead"),
        (Self::Bomb, "bomb"),
        (Self::Defused, "defused"),
        (Self::Hostages, "hostages"),
        (Self::VipAway, "VIP away"),
        (Self::VipDead, "VIP dead"),
        (Self::Time, "time"),
        (Self::Other, "other"),
    ];

    /// The reason code of the round end hook.
    pub fn from_reason(reason: u8) -> Self {
        match reason {
            1 => Self::Bomb,
            2 => Self::VipAway,
            3 => Self::VipDead,
            7 => Self::Defused,
            8 | 9 => Self::Killed,
            11 => Self::Hostages,
            12..=15 => Self::Time,
            _ => Self::Other,
        }
    }

    /// The place in [`SideStats::by`].
    pub fn way(self) -> Option<usize> {
        match self {
            Self::Bomb | Self::Defused | Self::Hostages | Self::VipAway | Self::VipDead => Some(0),
            Self::Killed => Some(1),
            Self::Time => Some(2),
            Self::Other => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Round {
    /// 0 the terrorists, 1 the counter-terrorists.
    pub winner: Option<usize>,
    pub end: End,
    /// From the end of the freeze time.
    pub secs: f64,
}

/// A share of won rounds with its bounds (95 %), all 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Share {
    pub value: f64,
    pub low: f64,
    pub high: f64,
}

/// The share of the rounds won over groups of rounds `(won, played, stratum)`.
///
/// The rounds of a half are not independent: the money of one round goes on into the next. So the
/// spread between the halves of the same map and side is measured too, and where it is larger
/// than that of independent rounds, the rounds count for less.
pub fn share(groups: &[(u32, u32, usize)]) -> Option<Share> {
    let won: f64 = groups.iter().map(|g| f64::from(g.0)).sum();
    let n: f64 = groups.iter().map(|g| f64::from(g.1)).sum();
    if n == 0.0 {
        return None;
    }
    let mut strata: std::collections::BTreeMap<usize, Vec<(f64, f64)>> = Default::default();
    for &(w, played, stratum) in groups.iter().filter(|g| g.1 > 0) {
        strata
            .entry(stratum)
            .or_default()
            .push((f64::from(w), f64::from(played)));
    }
    // Variance of the number of won rounds, between halves against within rounds.
    let (mut between, mut within, mut free) = (0.0, 0.0, 0);
    for halves in strata.values().filter(|h| h.len() > 1) {
        let (w, m) = halves
            .iter()
            .fold((0.0, 0.0), |(w, m), h| (w + h.0, m + h.1));
        let p = w / m;
        let k = halves.len() as f64;
        between += halves.iter().map(|h| (h.0 - p * h.1).powi(2)).sum::<f64>() * k / (k - 1.0);
        within += m * p * (1.0 - p);
        free += halves.len() - 1;
    }
    // With few halves the spread between them is itself a guess.
    let effect = if free >= 8 && within > 0.0 {
        (between / within).max(1.0)
    } else {
        1.0
    };
    Some(wilson(won / n, n / effect))
}

/// The interval of Wilson: sound for few rounds and for shares near 0 and 1 too.
fn wilson(p: f64, n: f64) -> Share {
    const Z: f64 = 1.959_964;
    let z2 = Z * Z;
    let mid = (p + z2 / (2.0 * n)) / (1.0 + z2 / n);
    let half = Z / (1.0 + z2 / n) * (p * (1.0 - p) / n + z2 / (4.0 * n * n)).sqrt();
    Share {
        value: p,
        low: (mid - half).max(0.0),
        high: (mid + half).min(1.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_margin_of_sixty_rounds() {
        let s = share(&[(30, 60, 0)]).unwrap();
        assert_eq!(s.value, 0.5);
        assert!((s.low - 0.377).abs() < 0.002, "{s:?}");
        assert!((s.high - 0.623).abs() < 0.002, "{s:?}");
        // All rounds won is no proof of 100 %.
        let s = share(&[(10, 10, 0)]).unwrap();
        assert!((s.low - 0.722).abs() < 0.002 && s.high > 0.999, "{s:?}");
        assert!(share(&[(0, 0, 0)]).is_none());
    }

    #[test]
    fn halves_that_differ_much_make_the_margin_wider() {
        let even: Vec<_> = (0..20).map(|i| (7 + i % 2, 15, 0)).collect();
        let streaky: Vec<_> = (0..20).map(|i| ((i % 2) * 15, 15, 0)).collect();
        let (e, s) = (share(&even).unwrap(), share(&streaky).unwrap());
        assert!((e.value - s.value).abs() < 1e-9);
        assert!(s.high - s.low > 3.0 * (e.high - e.low), "{e:?} {s:?}");
        // The two sides of a map may differ: that is no spread.
        let sides: Vec<_> = (0..20)
            .map(|i| ((i % 2) * 15, 15, i as usize % 2))
            .collect();
        let d = share(&sides).unwrap();
        assert!(((d.high - d.low) - (e.high - e.low)).abs() < 0.01, "{d:?}");
    }
}
