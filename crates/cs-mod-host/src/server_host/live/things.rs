//! Hostages, the weapons that lie in a map and the boxes that players drop.

use super::*;

pub(super) const READS: &[Function] = &[
    ("hostage", Permission::Entities, Live, |c| c.hostage()),
    ("armoury", Permission::Entities, Live, |c| {
        let ent = c
            .of_class(0, &["armoury_entity"], "an armoury_entity")?
            .index;
        let (item, count) = c
            .with_hooks(|eng, h| cs_amxx::armoury(eng, h, ent))
            .map_err(LiveError::Value)?;
        Ok(LiveValue::List(vec![item.into(), count.into()]))
    }),
    ("box_weapon", Permission::Entities, Live, |c| {
        let id = c.of_class(0, &["weaponbox"], "a weaponbox")?;
        let packed = cs_amxx::encode_packed_weapon(id.index) as u16;
        let weapon = c
            .entity_member(packed, "m_iId")
            .zip(c.entity_member(packed, "m_iClip"));
        Ok(weapon.map_or(LiveValue::None, |(id, clip)| {
            LiveValue::List(vec![id.into(), clip.into()])
        }))
    }),
    ("knives_get", Permission::Entities, Live, |c| {
        Ok((c.entity_member(0, "NoKnivesMode") != Some(1)).into())
    }),
];

pub(super) const FUNCTIONS: &[Function] = &[
    ("hostage_set_leader", Permission::Entities, Live, |c| {
        let leader = match c.arg(1) {
            LiveValue::None => -1,
            _ => c.entity(1)?.index.into(),
        };
        c.set_hostage("m_hTargetEnt", leader)
    }),
    ("hostage_set_last_use", Permission::Entities, Live, |c| {
        let time = c.float(1)?;
        c.set_hostage("m_flPathAcquired", time.to_bits() as i32)
    }),
    ("hostage_set_next_use", Permission::Entities, Live, |c| {
        let time = c.float(1)?;
        c.set_hostage("m_flNextChange", time.to_bits() as i32)
    }),
    ("armoury_set", Permission::Entities, Live, |c| {
        c.set_armoury()
    }),
    ("knives_set", Permission::Entities, Live, |c| {
        let off = c.int(0)? == 0;
        c.with_hooks(|eng, h| h.set_ent_data(0, eng, "NoKnivesMode", 0, off.into()));
        Ok(LiveValue::None)
    }),
];

/// What anybody may ask.
pub(super) fn is_read(name: &str) -> bool {
    READS.iter().any(|f| f.0 == name)
}

impl Call<'_, '_> {
    fn of_class(&self, at: usize, classes: &[&str], wanted: &str) -> Result<EdictId, LiveError> {
        let id = self.entity(at)?;
        match classes.iter().any(|class| self.is_class(id, class)) {
            true => Ok(id),
            false => Err(LiveError::value(format!(
                "entity {} is not {wanted}",
                id.index
            ))),
        }
    }

    fn hostage_at(&self, at: usize) -> Result<EdictId, LiveError> {
        self.of_class(at, &["hostage_entity", "monster_scientist"], "a hostage")
    }

    /// A member of an entity, or of the rules for number 0.
    fn entity_member(&mut self, ent: u16, member: &str) -> Option<i32> {
        self.with_hooks(|eng, h| h.ent_data(ent, eng, member, 0))
    }

    /// `[number in the map, whom it follows, when it was used last, when it can be used again]`
    fn hostage(&mut self) -> Answer {
        let ent = self.hostage_at(0)?.index;
        let leader = self.entity_member(ent, "m_hTargetEnt").filter(|&of| of > 0);
        let all = self.eng.entity_ids();
        let leader = leader.and_then(|of| all.into_iter().find(|id| i32::from(id.index) == of));
        let mut time = |member| {
            let bits = self.entity_member(ent, member).unwrap_or_default();
            LiveValue::Float(f32::from_bits(bits as u32))
        };
        let (last, next) = (time("m_flPathAcquired"), time("m_flNextChange"));
        let number = self
            .entity_member(ent, "m_iHostageIndex")
            .unwrap_or_default();
        Ok(LiveValue::List(vec![
            number.into(),
            match leader {
                // A player goes by its number alone.
                Some(id) if id.index <= 32 => LiveValue::Entity(id.index.into()),
                leader => entity_value(leader),
            },
            last,
            next,
        ]))
    }

    fn set_hostage(&mut self, member: &str, value: i32) -> Answer {
        let ent = self.hostage_at(0)?.index;
        if !self.with_hooks(|eng, h| h.set_ent_data(ent, eng, member, 0, value)) {
            let why = format!("the hostage {ent} cannot be changed now");
            return Err(LiveError::value(why));
        }
        self.touched.entity(ent);
        Ok(LiveValue::None)
    }

    /// `armoury_set(entity, item, count)`: nothing leaves the count as it is.
    fn set_armoury(&mut self) -> Answer {
        let id = self.of_class(0, &["armoury_entity"], "an armoury_entity")?;
        let item = i32::try_from(self.int(1)?).unwrap_or_default();
        let count = match self.arg(2) {
            LiveValue::None => -1,
            _ => match i32::try_from(self.int(2)?) {
                Ok(count @ 0..) => count,
                _ => return Err(self.wrong(2, "a number from 0 up")),
            },
        };
        self.with_hooks(|eng, h| cs_amxx::set_armoury(eng, h, id, item, count))
            .map_err(LiveError::Value)?;
        self.touched.entity(id.index);
        Ok(LiveValue::None)
    }
}
