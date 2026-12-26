//! What the server says about itself, and its maps.

use super::*;

pub(super) const FUNCTIONS: &[Function] = &[
    ("server_info", Permission::Cvars, Live, |c| {
        let key = c.text(0)?;
        Ok(or_none(c.eng.server_info(&key)))
    }),
    ("server_info_set", Permission::Cvars, Load, |c| {
        let (key, value) = (c.text(0)?, c.text(1)?);
        let set = c.eng.set_server_info(&key, &value);
        c.touched.cvars = true;
        done(set)
    }),
    ("local_info", Permission::Cvars, Live, |c| {
        let key = c.text(0)?;
        Ok(or_none(c.eng.local_info(&key)))
    }),
    ("local_info_set", Permission::Cvars, Load, |c| {
        let (key, value) = (c.text(0)?, c.text(1)?);
        done(c.eng.set_local_info(&key, &value))
    }),
    ("map_valid", Permission::Cvars, Live, |c| {
        let name = c.text(0)?;
        Ok(c.eng.map_exists(&name).into())
    }),
];

fn or_none(value: Option<&str>) -> LiveValue {
    value.map_or(LiveValue::None, |v| v.to_string().into())
}

fn done(result: Result<(), &'static str>) -> Answer {
    result.map_err(|why| LiveError::value(why.trim_end()))?;
    Ok(LiveValue::None)
}
