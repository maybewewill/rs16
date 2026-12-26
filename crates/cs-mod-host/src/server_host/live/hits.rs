//! Which parts of whom the shots of a player may hit.

use super::*;

/// Hit groups, 0 to 7.
const PARTS: i64 = 8;

pub(super) const FUNCTIONS: &[Function] = &[
    ("hits_let", Permission::Entities, Live, |c| c.hits_let()),
    ("hits_allowed", Permission::Entities, Live, |c| {
        let (attacker, target) = (c.player(0)?, c.player(1)?);
        let zones = c.eng.hit_zones(attacker, target);
        let parts = (0..PARTS).filter(|part| zones & 1 << part != 0);
        Ok(LiveValue::List(parts.map(LiveValue::Int).collect()))
    }),
];

/// The rules of the plugins go when they go.
#[derive(Default)]
pub(in crate::server_host) struct Hits {
    /// The number of a plugin that has made rules, a new one each time it is loaded.
    owners: Vec<(String, u32)>,
    gone: Vec<u32>,
    last: u32,
}

impl Hits {
    fn number(&mut self, mod_id: &str) -> u32 {
        if let Some((_, number)) = self.owners.iter().find(|(owner, _)| owner == mod_id) {
            return *number;
        }
        // 0 is for those of AMX Mod X.
        self.last += 1;
        self.owners.push((mod_id.to_string(), self.last));
        self.last
    }

    pub fn forget_mod(&mut self, mod_id: &str) {
        let of_it = self.owners.extract_if(.., |(owner, _)| owner == mod_id);
        self.gone.extend(of_it.map(|(_, number)| number));
    }
}

pub(super) fn tick(core_arc: &Arc<Mutex<ServerModHostCore>>, eng: &mut EngineApi<'_>) {
    let gone = {
        let mut core = core_arc.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::take(&mut core.classes.hits.gone)
    };
    for number in gone {
        eng.drop_hit_zones(number);
    }
}

impl Call<'_, '_> {
    /// `hits_let(parts, attacker, target)`: every part, every player without them.
    fn hits_let(&mut self) -> Answer {
        let zones = match self.arg(0) {
            LiveValue::None => 255,
            // What Python makes of three numbers.
            LiveValue::Vec3(three) if three.iter().all(|x| (0.0..8.0).contains(x)) => {
                three.iter().fold(0, |zones, &x| zones | 1 << x as u8)
            }
            _ => {
                let mut zones = 0;
                for part in self.list(0)? {
                    match part {
                        LiveValue::Int(part) if (0..PARTS).contains(part) => zones |= 1 << part,
                        _ => return Err(self.wrong(0, "a list of hit groups from 0 to 7")),
                    }
                }
                zones
            }
        };
        let (attacker, target) = (self.player_or_all(1)?, self.player_or_all(2)?);
        let owner = self.classes(|c| c.hits.number(self.mod_id));
        self.eng.set_hit_zones_for(owner, attacker, target, zones);
        Ok(LiveValue::None)
    }

    fn player_or_all(&self, at: usize) -> Result<Option<u8>, LiveError> {
        match self.arg(at) {
            LiveValue::None => Ok(None),
            _ => self.player(at).map(Some),
        }
    }
}
