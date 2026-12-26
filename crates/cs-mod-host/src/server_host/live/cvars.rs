//! Cvars of the server: making them with their help, limits and flags, and reading what the
//! copy of the server does not show.

use std::collections::BTreeMap;

use cs_amxx::{TOO_LOW, change_cvar_flags};

use super::*;

pub(super) const FUNCTIONS: &[Function] = &[
    ("cvar_create", Permission::Cvars, Load, |c| c.cvar_create()),
    ("cvar_info", Permission::Cvars, Live, |c| c.cvar_info()),
    ("cvar_value", Permission::Cvars, Live, |c| c.cvar_value()),
    ("cvar_set", Permission::Cvars, Load, |c| c.cvar_set()),
    ("cvar_set_bounds", Permission::Cvars, Load, |c| {
        c.cvar_set_bounds()
    }),
    ("cvar_set_flags", Permission::Cvars, Load, |c| {
        c.cvar_set_flags()
    }),
];

/// `FCVAR_PROTECTED`: a password, which no other plugin reads.
const PROTECTED: i32 = 1 << 5;

/// What the host keeps of the cvars of its plugins.
#[derive(Default)]
pub(in crate::server_host) struct PluginCvars {
    /// Which plugin made a cvar: it may read it even when it is protected.
    owners: BTreeMap<String, String>,
    /// Which plugin set the limits of a cvar: they go with it.
    limited: BTreeMap<String, String>,
    /// Limits to take away with the next frame.
    dropped: Vec<String>,
}

impl PluginCvars {
    /// The plugin is unloaded: its cvars stay, their limits go.
    pub(in crate::server_host) fn forget(&mut self, mod_id: &str) {
        let Self {
            limited, dropped, ..
        } = self;
        limited.retain(|name, owner| {
            let gone = owner == mod_id;
            if gone {
                dropped.push(name.clone());
            }
            !gone
        });
    }

    /// The cvars this plugin made.
    pub(super) fn of(&self, mod_id: &str) -> impl Iterator<Item = &str> {
        let made = self.owners.iter().filter(move |(_, by)| *by == mod_id);
        made.map(|(name, _)| name.as_str())
    }

    /// Whether the cvar is one of the passwords.
    pub(in crate::server_host) fn protected(eng: &EngineApi<'_>, name: &str) -> bool {
        eng.cvar_flags(name).is_some_and(|f| f & PROTECTED != 0)
    }

    /// Whether `mod_id` may read the cvar: a protected one is only for who made it.
    pub(in crate::server_host) fn shows(
        &self,
        eng: &EngineApi<'_>,
        mod_id: &str,
        name: &str,
    ) -> bool {
        !Self::protected(eng, name) || self.owners.get(name).map(String::as_str) == Some(mod_id)
    }

    pub(in crate::server_host) fn take_dropped(&mut self) -> Vec<String> {
        std::mem::take(&mut self.dropped)
    }
}

impl Call<'_, '_> {
    /// A name as the registry keeps it.
    pub(super) fn cvar_name(&self, of: &str) -> Result<String, LiveError> {
        let name = self.text(0)?;
        let odd = |c: char| c.is_whitespace() || c.is_control() || c == '"' || c == ';';
        if name.is_empty() || name.chars().any(odd) {
            return Err(LiveError::value(format!(
                "{of}: `{name}` cannot be the name of a cvar"
            )));
        }
        Ok(name.to_ascii_lowercase())
    }

    fn lock_core(&self) -> std::sync::MutexGuard<'_, ServerModHostCore> {
        self.core.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Whether the plugin that calls made the cvar.
    fn made(&self, name: &str) -> bool {
        let core = self.lock_core();
        core.cvars_made.owners.get(name).map(String::as_str) == Some(self.mod_id)
    }

    /// The flags of a cvar that the plugin may see, or nothing when there is none.
    fn cvar_shown(&self, of: &str, name: &str) -> Result<Option<i32>, LiveError> {
        let Some(flags) = self.eng.cvar_flags(name) else {
            return Ok(None);
        };
        if flags & PROTECTED != 0 && !self.made(name) {
            return Err(LiveError::value(format!(
                "{of}: `{name}` is protected: only the plugin that made it reads it"
            )));
        }
        Ok(Some(flags))
    }

    pub(super) fn cvar_there(&self, of: &str, name: &str) -> Result<i32, LiveError> {
        self.cvar_shown(of, name)?
            .ok_or_else(|| LiveError::value(format!("{of}: there is no cvar `{name}`")))
    }

    fn limit(&self, at: usize) -> Result<Option<f32>, LiveError> {
        match self.arg(at) {
            LiveValue::None => Ok(None),
            _ => self.float(at).map(Some),
        }
    }

    fn limits(&self, of: &str, at: usize) -> Result<[Option<f32>; 2], LiveError> {
        let [low, high] = [self.limit(at)?, self.limit(at + 1)?];
        if let (Some(low), Some(high)) = (low, high)
            && low > high
        {
            return Err(LiveError::value(format!("{of}: {TOO_LOW}")));
        }
        Ok([low, high])
    }

    fn set_limits(&mut self, name: &str, limits: [Option<f32>; 2]) {
        self.eng.set_cvar_bounds(name, limits);
        let mod_id = self.mod_id.to_string();
        let mut core = self.lock_core();
        if limits == [None; 2] {
            core.cvars_made.limited.remove(name);
        } else {
            core.cvars_made.limited.insert(name.to_string(), mod_id);
        }
        drop(core);
        self.touched.cvars = true;
    }

    /// The flags of argument `at`.
    fn cvar_bits(&self, of: &str, at: usize) -> Result<i32, LiveError> {
        i32::try_from(self.int(at)?)
            .map_err(|_| LiveError::value(format!("{of}: the flags are FCVAR_* numbers")))
    }

    /// `register_cvar`: a cvar that is there keeps its value; the answer says whether it is new.
    fn cvar_create(&mut self) -> Answer {
        const OF: &str = "register_cvar";
        let name = self.cvar_name(OF)?;
        let (value, help) = (self.text(1)?, self.text(2)?);
        let flags = self.cvar_bits(OF, 3)?;
        let limits = self.limits(OF, 4)?;
        self.cvar_shown(OF, &name)?;
        let new = self.eng.register_cvar(&name, &value, flags);
        if new {
            self.eng.set_cvar_help(&name, &help);
            let mod_id = self.mod_id.to_string();
            self.lock_core()
                .cvars_made
                .owners
                .insert(name.clone(), mod_id);
            self.touched.cvars = true;
        }
        if limits != [None; 2] {
            self.set_limits(&name, limits);
        }
        Ok(LiveValue::Int(new.into()))
    }

    /// Default, help, flags, lower and upper limit; nothing for a cvar that is missing.
    fn cvar_info(&mut self) -> Answer {
        const OF: &str = "cvar_info";
        let name = self.cvar_name(OF)?;
        let Some(flags) = self.cvar_shown(OF, &name)? else {
            return Ok(LiveValue::None);
        };
        let (default, help) = self.eng.cvar_help(&name).unwrap_or_default();
        let [low, high] = self
            .eng
            .cvar_bounds(&name)
            .map(|b| b.map_or(LiveValue::None, LiveValue::Float));
        Ok(LiveValue::List(vec![
            LiveValue::Text(default),
            LiveValue::Text(help),
            LiveValue::Int(flags.into()),
            low,
            high,
        ]))
    }

    /// The value as it is now, also of a protected cvar of the plugin's own.
    fn cvar_value(&mut self) -> Answer {
        const OF: &str = "cvar_value";
        let name = self.cvar_name(OF)?;
        self.cvar_shown(OF, &name)?;
        let value = self.eng.cvar_str(&name);
        Ok(value.map_or(LiveValue::None, LiveValue::Text))
    }

    /// Sets it at once, so that the next read gives what the limits left of it.
    fn cvar_set(&mut self) -> Answer {
        const OF: &str = "set";
        let name = self.cvar_name(OF)?;
        let value = self.text(1)?;
        self.cvar_there(OF, &name)?;
        self.eng.set_cvar(&name, &value);
        self.touched.cvars = true;
        Ok(LiveValue::Int(1))
    }

    fn cvar_set_bounds(&mut self) -> Answer {
        const OF: &str = "set_bounds";
        let name = self.cvar_name(OF)?;
        let limits = self.limits(OF, 1)?;
        self.cvar_there(OF, &name)?;
        self.set_limits(&name, limits);
        Ok(LiveValue::Int(1))
    }

    /// Takes the flags of argument 2 away and adds those of argument 3.
    fn cvar_set_flags(&mut self) -> Answer {
        const OF: &str = "set_flags";
        let name = self.cvar_name(OF)?;
        let (remove, add) = (self.cvar_bits(OF, 1)?, self.cvar_bits(OF, 2)?);
        let flags = self.cvar_there(OF, &name)?;
        // Hiding the cvar of somebody else would take it from all who read it.
        if add & PROTECTED != 0 && flags & PROTECTED == 0 && !self.made(&name) {
            return Err(LiveError::value(format!(
                "{OF}: only the plugin that made `{name}` can protect it"
            )));
        }
        let done = change_cvar_flags(self.eng, &name, |old| old & !remove | add);
        self.touched.cvars = true;
        Ok(LiveValue::Int(done.into()))
    }
}
