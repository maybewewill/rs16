//! Members of game classes: by name (`get_ent_data`, `get_gamerules_int`) and by the offset they
//! have in the original game library (`get_pdata_int`). There is no such memory here: the game
//! answers for the members it has, and everything else is an error in the plugin.

use crate::gamedata::{self, Base, Kind, Member};
use crate::natives::AmxxNativeDispatch;
use crate::table::{NativeFn, StateFn};
use crate::vm::{AmxError, PawnVm};

type Res = Result<i32, AmxError>;

fn fail<T>(text: String) -> Result<T, AmxError> {
    Err(AmxError::Native(text))
}

/// The number the game's hooks know the rules of the game by.
const RULES: u16 = 0;

/// The member two parameters name: class and member.
fn described(vm: &PawnVm, p: i32, class: usize) -> Result<&'static Member, AmxError> {
    let (of, name) = (vm.param_string(p, class)?, vm.param_string(p, class + 1)?);
    if of.is_empty() || name.is_empty() {
        return fail(format!(
            "Either class (\"{of}\") or member (\"{name}\") is empty"
        ));
    }
    match gamedata::find(&of, &name) {
        Some(m) => Ok(m),
        None => fail(format!(
            "Could not find \"{name}\" member in class \"{of}\""
        )),
    }
}

/// A cell as a member of this type keeps it.
fn narrowed(m: &Member, value: i32) -> i32 {
    match (m.kind, m.unsigned) {
        (Kind::Boolean, _) => i32::from(value != 0),
        (Kind::Short, false) => i32::from(value as i16),
        (Kind::Short, true) => i32::from(value as u16),
        (Kind::Character, false) => i32::from(value as i8),
        (Kind::Character, true) => i32::from(value as u8),
        _ => value,
    }
}

/// A member of one entity or of the rules, asked for by name.
struct Named {
    ent: u16,
    member: &'static Member,
    element: usize,
}

impl AmxxNativeDispatch<'_, '_> {
    fn data_entity(&self, vm: &PawnVm, p: i32) -> Result<u16, AmxError> {
        let ent = vm.param(p, 1)?;
        let there = self.held_weapon(ent).is_some() || self.resolve_edict(ent).is_some();
        match u16::try_from(ent) {
            Ok(e) if e > 0 && there => Ok(e),
            _ => fail(format!("Invalid entity {ent}")),
        }
    }

    /// An entity to be put into a member; -1 empties it where that is allowed.
    fn data_value(&self, value: i32, may_be_none: bool) -> Res {
        let there = (value == -1 && may_be_none)
            || self.held_weapon(value).is_some()
            || self.resolve_edict(value).is_some();
        match there {
            true => Ok(value),
            false => fail(format!("Invalid entity {value}")),
        }
    }

    fn member_cell(&self, ent: u16, m: &Member, element: usize) -> Res {
        match self.hooks.ent_data(ent, self.eng, m.name, element) {
            Some(v) => Ok(v),
            None if ent == RULES => fail(format!("The rules have no \"{}\" now", m.name)),
            None => fail(format!("Entity {ent} has no \"{}\" now", m.name)),
        }
    }

    fn set_member_cell(&mut self, ent: u16, m: &Member, element: usize, value: i32) -> Res {
        let value = narrowed(m, value);
        match self
            .hooks
            .set_ent_data(ent, self.eng, m.name, element, value)
        {
            true => Ok(1),
            false => Self::unchangeable(ent, m),
        }
    }

    fn unchangeable<T>(ent: u16, m: &Member) -> Result<T, AmxError> {
        fail(match ent {
            RULES => format!("\"{}\" of the rules cannot be changed now", m.name),
            _ => format!("\"{}\" of entity {ent} cannot be changed now", m.name),
        })
    }

    fn member_text(&self, ent: u16, m: &Member, element: usize) -> Result<String, AmxError> {
        match self.hooks.ent_text(ent, m.name, element) {
            Some(text) => Ok(text),
            None => fail(format!("Entity {ent} has no \"{}\" now", m.name)),
        }
    }

    /// Returns how many bytes of the text fit.
    fn set_member_text(&mut self, ent: u16, m: &Member, element: usize, text: &str) -> Res {
        let room = match m.kind {
            Kind::String => (m.size - 1).max(0) as usize,
            _ => usize::MAX,
        };
        let mut end = text.len().min(room);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        match self.hooks.set_ent_text(ent, m.name, element, &text[..end]) {
            true => Ok(end as i32),
            false => Self::unchangeable(ent, m),
        }
    }

    // By offset. All offsets are bytes from here on.

    fn place(&self, vm: &PawnVm, p: i32, unit: i32) -> Result<(u16, i32), AmxError> {
        let ent = self.data_entity(vm, p)?;
        Ok((ent, vm.param(p, 2)?.saturating_mul(unit)))
    }

    fn member_at(&self, ent: u16, byte: i32) -> Option<(&'static Member, i32)> {
        if let Some((_, weapon)) = self.held_weapon(i32::from(ent)) {
            return gamedata::at(&gamedata::weapon(weapon), byte);
        }
        if self.valid_slot(i32::from(ent)).is_some() {
            return gamedata::at(gamedata::PLAYER, byte);
        }
        let id = self.resolve_edict(i32::from(ent))?;
        gamedata::at(gamedata::entity(&self.eng.ent(id)?.classname), byte)
    }

    fn known_at(&self, ent: u16, byte: i32) -> Result<(&'static Member, i32), AmxError> {
        match self.member_at(ent, byte) {
            Some(at) => Ok(at),
            None => fail(format!(
                "Offset {byte} (bytes) of entity {ent} is not known to this server"
            )),
        }
    }

    /// The member and its element when a whole cell of it begins here.
    fn whole(&self, ent: u16, byte: i32) -> Option<(&'static Member, usize)> {
        let (m, into) = self.member_at(ent, byte)?;
        let step = if m.kind == Kind::EHandle { 8 } else { 4 };
        let whole = m.stride() >= 4 && into % step == 0;
        whole.then_some((m, (into / step) as usize))
    }

    /// One byte of a member; `None` where the original has nothing.
    fn byte(&self, ent: u16, byte: i32) -> Result<Option<u8>, AmxError> {
        let Some((m, into)) = self.member_at(ent, byte) else {
            return Ok(None);
        };
        let width = m.stride().min(4);
        let value = match m.kind {
            Kind::String => {
                let text = self.member_text(ent, m, 0)?;
                let byte = text.as_bytes().get(into as usize);
                return Ok(Some(byte.copied().unwrap_or(0)));
            }
            Kind::EHandle => return fail(format!("\"{}\" cannot be read in parts", m.name)),
            _ => self.member_cell(ent, m, (into / width) as usize)?,
        };
        Ok(Some((value >> (8 * (into % width))) as u8))
    }

    fn set_byte(&mut self, ent: u16, byte: i32, new: u8) -> Result<(), AmxError> {
        // Room between members holds nothing, so there is nothing to lose.
        let Some((m, into)) = self.member_at(ent, byte) else {
            return Ok(());
        };
        if self.byte(ent, byte).is_ok_and(|old| old == Some(new)) {
            return Ok(());
        }
        if matches!(m.kind, Kind::String | Kind::EHandle) {
            return Self::unchangeable(ent, m);
        }
        let width = m.stride().min(4);
        let element = (into / width) as usize;
        let value = if width == 1 {
            i32::from(new)
        } else {
            let shift = 8 * (into % width);
            let old = self.member_cell(ent, m, element)?;
            old & !(0xFF << shift) | i32::from(new) << shift
        };
        self.set_member_cell(ent, m, element, value).map(|_| ())
    }

    /// `count` bytes as the memory of the original would hold them: the four `bool`s in one
    /// `get_pdata_int` that many plugins take apart with bit tests.
    fn bytes(&self, ent: u16, from: i32, count: i32) -> Res {
        let (mut value, mut any) = (0u32, false);
        for i in 0..count {
            let byte = self.byte(ent, from.saturating_add(i))?;
            any |= byte.is_some();
            value |= u32::from(byte.unwrap_or(0)) << (8 * i);
        }
        if !any {
            self.known_at(ent, from)?;
        }
        Ok(value as i32)
    }

    fn cell(&self, ent: u16, byte: i32) -> Res {
        match self.whole(ent, byte) {
            // The game counts the state first.
            Some((m, _)) if m.name == "m_signals" => {
                self.member_cell(ent, m, usize::from(byte == m.offset))
            }
            Some((m, element)) => self.member_cell(ent, m, element),
            None => self.bytes(ent, byte, 4),
        }
    }

    fn set_cells(&mut self, ent: u16, byte: i32, count: i32, value: i32) -> Res {
        if count == 4
            && let Some((m, element)) = self.whole(ent, byte)
        {
            return self.set_member_cell(ent, m, element, value);
        }
        if (0..count).all(|i| self.member_at(ent, byte.saturating_add(i)).is_none()) {
            self.known_at(ent, byte)?;
        }
        for i in 0..count {
            self.set_byte(ent, byte.saturating_add(i), (value >> (8 * i)) as u8)?;
        }
        Ok(1)
    }

    fn get_pdata(&self, vm: &PawnVm, p: i32) -> Res {
        let (ent, byte) = self.place(vm, p, 4)?;
        self.cell(ent, byte)
    }

    fn get_pdata_bytes(&self, vm: &PawnVm, p: i32, count: i32) -> Res {
        let (ent, byte) = self.place(vm, p, 1)?;
        self.bytes(ent, byte, count)
    }

    fn set_pdata(&mut self, vm: &PawnVm, p: i32, unit: i32, count: i32) -> Res {
        let (ent, byte) = self.place(vm, p, unit)?;
        self.set_cells(ent, byte, count, vm.param(p, 3)?)
    }

    fn get_pdata_vector(&self, vm: &mut PawnVm, p: i32) -> Res {
        let (ent, byte) = self.place(vm, p, 1)?;
        let out = vm.param(p, 3)?;
        for at in [0, 4, 8] {
            let value = self.cell(ent, byte.saturating_add(at))?;
            vm.write_cell(out + at, value)?;
        }
        Ok(1)
    }

    fn set_pdata_vector(&mut self, vm: &PawnVm, p: i32) -> Res {
        let (ent, byte) = self.place(vm, p, 1)?;
        let from = vm.param(p, 3)?;
        for at in [0, 4, 8] {
            self.set_cells(ent, byte.saturating_add(at), 4, vm.read_cell(from + at)?)?;
        }
        Ok(1)
    }

    /// The member that holds an entity here.
    fn holder(
        &self,
        ent: u16,
        byte: i32,
        handle: bool,
    ) -> Result<(&'static Member, usize), AmxError> {
        self.known_at(ent, byte)?;
        let fits =
            |m: &Member| m.kind == Kind::EHandle || (!handle && m.kind.base() == Base::Entity);
        match self.whole(ent, byte) {
            Some((m, element)) if fits(m) => Ok((m, element)),
            _ => fail(format!("Offset {byte} of entity {ent} holds no entity")),
        }
    }

    /// -1: nobody there. The game lets go of an entity that is gone, so an outdated handle (0 in
    /// the original) is never found.
    fn get_pdata_entity(&self, vm: &PawnVm, p: i32, handle: bool) -> Res {
        let (ent, byte) = self.place(vm, p, 1)?;
        let (m, element) = self.holder(ent, byte, handle)?;
        self.member_cell(ent, m, element)
    }

    fn set_pdata_entity(&mut self, vm: &PawnVm, p: i32, handle: bool) -> Res {
        let (ent, byte) = self.place(vm, p, 1)?;
        let value = self.data_value(vm.param(p, 3)?, false)?;
        let (m, element) = self.holder(ent, byte, handle)?;
        self.set_member_cell(ent, m, element, value)
    }

    fn text_at(&self, vm: &PawnVm, p: i32, by_ref: bool) -> Result<(u16, &Member), AmxError> {
        let (ent, byte) = self.place(vm, p, 1)?;
        let wanted = if by_ref {
            Kind::StringPtr
        } else {
            Kind::String
        };
        match self.known_at(ent, byte)? {
            (m, 0) if m.kind == wanted => Ok((ent, m)),
            _ => fail(format!(
                "Offset {byte} of entity {ent} holds no such string"
            )),
        }
    }

    fn get_pdata_string(&self, vm: &mut PawnVm, p: i32) -> Res {
        let (ent, m) = self.text_at(vm, p, vm.param_or(p, 5, 1)? != 0)?;
        let text = self.member_text(ent, m, 0)?;
        let (out, max) = (vm.param(p, 3)?, vm.param(p, 4)?.max(0));
        vm.set_amx_string(out, &text, max as usize)?;
        Ok(1)
    }

    fn set_pdata_string(&mut self, vm: &PawnVm, p: i32) -> Res {
        let (ent, m) = self.text_at(vm, p, vm.param_or(p, 4, 2)? != -1)?;
        let m = *m;
        self.set_member_text(ent, &m, 0, &vm.param_string(p, 3)?)?;
        Ok(1)
    }

    // By name. `class`: the parameter that names the class; 1 when no entity comes before it.

    fn named(
        &self,
        vm: &PawnVm,
        p: i32,
        class: usize,
        base: Base,
        element: usize,
    ) -> Result<Named, AmxError> {
        let ent = match class {
            1 => RULES,
            _ => self.data_entity(vm, p)?,
        };
        let member = described(vm, p, class)?;
        if member.kind.base() != base {
            return fail(format!("Data field is not {}-based", base.name()));
        }
        let at = vm.param_or(p, element, 0)?;
        if at > 0 && member.size == 0 {
            return fail(format!(
                "Member \"{}\" is not an array. Element {at} is invalid.",
                member.name
            ));
        }
        if at < 0 || (at > 0 && at >= member.size) {
            let most = (member.size - 1).max(0);
            return fail(format!(
                "Invalid element index {at}, value must be between 0 and {most}"
            ));
        }
        Ok(Named {
            ent,
            member,
            element: at as usize,
        })
    }

    fn get_data(&self, vm: &PawnVm, p: i32, class: usize, base: Base) -> Res {
        let n = self.named(vm, p, class, base, class + 2)?;
        self.member_cell(n.ent, n.member, n.element)
    }

    fn set_data(&mut self, vm: &PawnVm, p: i32, class: usize, base: Base) -> Res {
        let n = self.named(vm, p, class, base, class + 3)?;
        if matches!(n.member.kind, Kind::Class | Kind::Structure) {
            return fail(
                "Setting directly to a class or structure address is not available".to_string(),
            );
        }
        let mut value = vm.param(p, class + 2)?;
        if base == Base::Entity {
            value = self.data_value(value, true)?;
        }
        self.set_member_cell(n.ent, n.member, n.element, value)
    }

    // The game counts the numbers of a vector as elements of their own.

    fn get_data_vector(&self, vm: &mut PawnVm, p: i32, class: usize) -> Res {
        let n = self.named(vm, p, class, Base::Vector, class + 3)?;
        let out = vm.param(p, class + 2)?;
        for axis in 0..3 {
            let value = self.member_cell(n.ent, n.member, n.element * 3 + axis)?;
            vm.write_cell(out + axis as i32 * 4, value)?;
        }
        Ok(1)
    }

    fn set_data_vector(&mut self, vm: &PawnVm, p: i32, class: usize) -> Res {
        let n = self.named(vm, p, class, Base::Vector, class + 3)?;
        let from = vm.param(p, class + 2)?;
        for axis in 0..3 {
            let value = vm.read_cell(from + axis as i32 * 4)?;
            self.set_member_cell(n.ent, n.member, n.element * 3 + axis, value)?;
        }
        Ok(1)
    }

    fn get_data_string(&self, vm: &mut PawnVm, p: i32, class: usize) -> Res {
        let n = self.named(vm, p, class, Base::String, class + 4)?;
        let text = self.member_text(n.ent, n.member, n.element)?;
        let mut max = vm.param(p, class + 3)?.max(0);
        if n.member.size > 0 {
            max = max.min(n.member.size);
        }
        let out = vm.param(p, class + 2)?;
        Ok(vm.set_amx_string(out, &text, max as usize)? as i32)
    }

    fn set_data_string(&mut self, vm: &PawnVm, p: i32, class: usize) -> Res {
        let n = self.named(vm, p, class, Base::String, class + 3)?;
        let text = vm.param_string(p, class + 2)?;
        self.set_member_text(n.ent, n.member, n.element, &text)
    }
}

/// `find_ent_data_info`: the offset, and by reference type, elements and sign.
fn member_info(vm: &mut PawnVm, p: i32) -> Res {
    let m = described(vm, p, 1)?;
    let about = [m.kind as i32, m.size, i32::from(m.unsigned)];
    for (i, value) in (3..=vm.param_count(p)?).zip(about) {
        vm.write_cell(vm.param(p, i)?, value)?;
    }
    Ok(m.offset)
}

pub(crate) const STATE_NATIVES: &[(&str, StateFn)] = &[
    ("find_ent_data_info", |_, vm, p| member_info(vm, p)),
    ("find_gamerules_info", |_, vm, p| member_info(vm, p)),
    (
        "get_ent_data_size",
        |_, vm, p| Ok(described(vm, p, 1)?.size),
    ),
    ("get_gamerules_size", |_, vm, p| {
        Ok(described(vm, p, 1)?.size)
    }),
];

use Base::{Entity, Float, Integer};

pub(crate) const NATIVES: &[(&str, NativeFn)] = &[
    ("get_ent_data", |d, vm, p| d.get_data(vm, p, 2, Integer)),
    ("get_ent_data_float", |d, vm, p| d.get_data(vm, p, 2, Float)),
    ("get_ent_data_entity", |d, vm, p| {
        d.get_data(vm, p, 2, Entity)
    }),
    ("get_ent_data_vector", |d, vm, p| {
        d.get_data_vector(vm, p, 2)
    }),
    ("get_ent_data_string", |d, vm, p| {
        d.get_data_string(vm, p, 2)
    }),
    ("set_ent_data", |d, vm, p| d.set_data(vm, p, 2, Integer)),
    ("set_ent_data_float", |d, vm, p| d.set_data(vm, p, 2, Float)),
    ("set_ent_data_entity", |d, vm, p| {
        d.set_data(vm, p, 2, Entity)
    }),
    ("set_ent_data_vector", |d, vm, p| {
        d.set_data_vector(vm, p, 2)
    }),
    ("set_ent_data_string", |d, vm, p| {
        d.set_data_string(vm, p, 2)
    }),
    ("get_gamerules_int", |d, vm, p| {
        d.get_data(vm, p, 1, Integer)
    }),
    ("get_gamerules_float", |d, vm, p| {
        d.get_data(vm, p, 1, Float)
    }),
    ("get_gamerules_entity", |d, vm, p| {
        d.get_data(vm, p, 1, Entity)
    }),
    ("get_gamerules_vector", |d, vm, p| {
        d.get_data_vector(vm, p, 1)
    }),
    ("get_gamerules_string", |d, vm, p| {
        d.get_data_string(vm, p, 1)
    }),
    ("set_gamerules_int", |d, vm, p| {
        d.set_data(vm, p, 1, Integer)
    }),
    ("set_gamerules_float", |d, vm, p| {
        d.set_data(vm, p, 1, Float)
    }),
    ("set_gamerules_entity", |d, vm, p| {
        d.set_data(vm, p, 1, Entity)
    }),
    ("set_gamerules_vector", |d, vm, p| {
        d.set_data_vector(vm, p, 1)
    }),
    ("set_gamerules_string", |d, vm, p| {
        d.set_data_string(vm, p, 1)
    }),
    ("get_pdata_int", |d, vm, p| d.get_pdata(vm, p)),
    ("get_pdata_float", |d, vm, p| d.get_pdata(vm, p)),
    ("get_pdata_cbase", |d, vm, p| d.get_pdata(vm, p)),
    ("get_pdata_cbase_safe", |d, vm, p| d.get_pdata(vm, p)),
    ("set_pdata_int", |d, vm, p| d.set_pdata(vm, p, 4, 4)),
    ("set_pdata_float", |d, vm, p| d.set_pdata(vm, p, 4, 4)),
    ("set_pdata_cbase", |d, vm, p| d.set_pdata(vm, p, 4, 4)),
    // The offset of the others counts bytes.
    ("get_pdata_bool", |d, vm, p| {
        Ok(i32::from(d.get_pdata_bytes(vm, p, 1)? != 0))
    }),
    ("get_pdata_byte", |d, vm, p| d.get_pdata_bytes(vm, p, 1)),
    ("get_pdata_short", |d, vm, p| {
        Ok(i32::from(d.get_pdata_bytes(vm, p, 2)? as i16))
    }),
    ("get_pdata_vector", |d, vm, p| d.get_pdata_vector(vm, p)),
    ("get_pdata_ent", |d, vm, p| d.get_pdata_entity(vm, p, false)),
    ("get_pdata_ehandle", |d, vm, p| {
        d.get_pdata_entity(vm, p, true)
    }),
    ("get_pdata_string", |d, vm, p| d.get_pdata_string(vm, p)),
    ("set_pdata_bool", |d, vm, p| {
        let (ent, byte) = d.place(vm, p, 1)?;
        d.set_cells(ent, byte, 1, i32::from(vm.param(p, 3)? != 0))
    }),
    ("set_pdata_byte", |d, vm, p| d.set_pdata(vm, p, 1, 1)),
    ("set_pdata_short", |d, vm, p| d.set_pdata(vm, p, 1, 2)),
    ("set_pdata_vector", |d, vm, p| d.set_pdata_vector(vm, p)),
    ("set_pdata_ent", |d, vm, p| d.set_pdata_entity(vm, p, false)),
    ("set_pdata_ehandle", |d, vm, p| {
        d.set_pdata_entity(vm, p, true)
    }),
    ("set_pdata_string", |d, vm, p| d.set_pdata_string(vm, p)),
];
