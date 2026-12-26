//! What a hook is about, field by field: the command of a player, what a client is told of its own
//! player, and what it is told of an entity.

use cs_amxx::subject::{Member, Subject};

use super::*;

pub(super) const FUNCTIONS: &[Function] = &[
    ("field_get", Permission::Entities, Live, |c| c.field_get()),
    ("field_set", Permission::Entities, Live, |c| c.field_set()),
];

const SOLID_BSP: u8 = 4;

/// Runs `ask`, the plugins of a hook, with `subject` for them to read and, if it `may` be, to
/// change. Gives back what has become of it.
pub(in crate::server_host) fn about<R>(
    core: &Arc<Mutex<ServerModHostCore>>,
    subject: Subject,
    may: bool,
    ask: impl FnOnce() -> R,
) -> (R, Option<Subject>) {
    let lock = || core.lock().unwrap_or_else(|e| e.into_inner());
    lock().subjects.push((subject, may));
    let result = ask();
    let subject = lock().subjects.pop();
    (result, subject.map(|s| s.0))
}

fn no_field(name: &str, subject: &Subject) -> LiveError {
    let names: Vec<&str> = subject.names().collect();
    let names = names.join(", ");
    LiveError::value(format!("there is no field `{name}` here, but {names}"))
}

fn outside() -> LiveError {
    LiveError::Now("only in the hooks run_usercmd, update_client_data and add_to_full_pack".into())
}

impl Call<'_, '_> {
    /// `field_get(name)`
    fn field_get(&mut self) -> Answer {
        let name = self.text(0)?;
        let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        let (subject, _) = core.subjects.last_mut().ok_or_else(outside)?;
        match subject.member(&name) {
            Some(member) => Ok(value_of(member)),
            None => Err(no_field(&name, subject)),
        }
    }

    /// `field_set(name, value)`: a model can be given by its name.
    fn field_set(&mut self) -> Answer {
        let name = self.text(0)?;
        let mut value = self.arg(1).clone();
        let model = matches!(name.as_str(), "modelindex" | "weaponmodel" | "viewmodel");
        if model && matches!(value, LiveValue::Text(_)) {
            let model = self.model(1)?;
            let index = self.eng.model_index(&model).unwrap_or(0);
            value = i64::from(index).into();
        }
        if let LiveValue::Entity(handle) = value {
            value = (handle & 0xffff).into();
        }
        let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        let (subject, may) = core.subjects.last_mut().ok_or_else(outside)?;
        if !*may {
            let why = "it is too late to change this: use the other phase of the hook";
            return Err(LiveError::Now(why.into()));
        }
        let mut changed = subject.clone();
        let Some(member) = changed.member(&name) else {
            return Err(no_field(&name, subject));
        };
        put(member, &value).map_err(|wanted| self.wrong(1, wanted))?;
        self.check_field(&name, &mut changed)?;
        *subject = changed;
        Ok(LiveValue::None)
    }

    /// Refuses what the original client could not draw or would stop over.
    fn check_field(&self, name: &str, subject: &mut Subject) -> Result<(), LiveError> {
        let refuse = |why: &str| Err(LiveError::value(format!("`{name}`: {why}")));
        let model = |index: i32| {
            let index = u16::try_from(index).ok();
            index.and_then(|index| self.eng.model_name(index))
        };
        let studio = |index: i32| index == 0 || model(index).is_some_and(|m| m.ends_with(".mdl"));
        match subject {
            Subject::Command(_) => Ok(()),
            Subject::Client(client) => match name {
                "viewmodel" if !studio(client.viewmodel) => refuse("no precached .mdl file"),
                _ => Ok(()),
            },
            Subject::Entity(state) => {
                let brush = model(state.modelindex.into())
                    .is_some_and(|m| m.starts_with('*') || m.ends_with(".bsp"));
                match name {
                    "number" | "entity_type" => refuse("the server needs this as it is"),
                    "modelindex" if model(state.modelindex.into()).is_none() => {
                        refuse("no precached model")
                    }
                    "weaponmodel" if !studio(state.weaponmodel.into()) => {
                        refuse("no precached .mdl file")
                    }
                    "modelindex" | "solid" if state.solid == SOLID_BSP && !brush => {
                        refuse("solid 4 needs a model of the map")
                    }
                    "modelindex" | "skin" if state.skin < 0 && !brush => {
                        refuse("only a model of the map can have a skin below 0")
                    }
                    "owner" if resolve_edict(self.eng, state.owner).is_none() => {
                        refuse("no such entity")
                    }
                    "aiment" if resolve_edict(self.eng, state.aiment).is_none() => {
                        refuse("no such entity")
                    }
                    "usehull" if state.usehull > 3 => refuse("0 to 3"),
                    "rendermode" if state.rendermode > 5 => refuse("0 to 5"),
                    _ => Ok(()),
                }
            }
        }
    }
}

fn value_of(member: Member<'_>) -> LiveValue {
    match member {
        Member::U8(x) => i64::from(*x).into(),
        Member::U16(x) => i64::from(*x).into(),
        Member::I16(x) => i64::from(*x).into(),
        Member::I32(x) => i64::from(*x).into(),
        Member::U32(x) => i64::from(*x).into(),
        Member::Bool(x) => (*x).into(),
        Member::Float(x) => (*x).into(),
        Member::Vector(x) => LiveValue::Vec3(x.to_array()),
        Member::Bytes(all) => LiveValue::List(all.iter().map(|x| i64::from(*x).into()).collect()),
        Member::Text(text) => LiveValue::Text(text.clone()),
    }
}

/// Writes `value`, or says what was wanted.
fn put(member: Member<'_>, value: &LiveValue) -> Result<(), &'static str> {
    fn whole<T: TryFrom<i64>>(value: &LiveValue, wanted: &'static str) -> Result<T, &'static str> {
        match value {
            LiveValue::Int(x) => T::try_from(*x).map_err(|_| wanted),
            _ => Err(wanted),
        }
    }
    match member {
        Member::U8(x) => *x = whole(value, "a whole number from 0 to 255")?,
        Member::U16(x) => *x = whole(value, "a whole number from 0 to 65535")?,
        Member::I16(x) => *x = whole(value, "a whole number from -32768 to 32767")?,
        Member::I32(x) => *x = whole(value, "a whole number of 32 bits")?,
        Member::U32(x) => *x = whole(value, "a whole number of 32 bits, not below 0")?,
        Member::Bool(x) => *x = whole::<i64>(value, "True or False")? != 0,
        Member::Float(x) => match value {
            LiveValue::Int(n) => *x = *n as f32,
            LiveValue::Float(n) if n.is_finite() => *x = *n,
            _ => return Err("a number"),
        },
        Member::Vector(x) => match value {
            LiveValue::Vec3(v) if Vec3::from_array(*v).is_finite() => *x = Vec3::from_array(*v),
            _ => return Err("three numbers"),
        },
        Member::Bytes(all) => {
            let wanted = "a list of whole numbers from 0 to 255, as many as it has";
            let given: Vec<u8> = match value {
                LiveValue::List(items) => {
                    let items = items.iter().map(|item| whole(item, wanted));
                    items.collect::<Result<_, _>>()?
                }
                // Three numbers of a script.
                LiveValue::Vec3(v) if v.iter().all(|x| (0.0..=255.0).contains(x)) => {
                    v.iter().map(|x| *x as u8).collect()
                }
                _ => return Err(wanted),
            };
            if given.len() != all.len() {
                return Err(wanted);
            }
            all.copy_from_slice(&given);
        }
        Member::Text(text) => match value {
            LiveValue::Text(new) if new.len() <= 255 && !new.contains('\0') => {
                *text = new.clone();
            }
            _ => return Err("a text of at most 255 bytes"),
        },
    }
    Ok(())
}
