//! Cvars of the server.

use cs_mod_api::LiveValue;

use super::call::{Reply, with_func};
use super::{Answer, ask};
use crate::bridge::HostBridge;
use crate::player::Player;

/// One cvar by its name. Reading its value costs no call of the server: it comes from the copy the
/// callback has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cvar(String);

/// What a cvar was registered with.
#[derive(Debug, Clone, PartialEq)]
pub struct CvarInfo {
    pub default: String,
    pub description: String,
    /// `FCVAR_*` numbers.
    pub flags: i32,
    pub min: Option<f32>,
    pub max: Option<f32>,
}

fn limit(x: Option<f32>) -> LiveValue {
    x.map_or(LiveValue::None, LiveValue::from)
}

fn read_info(all: Vec<LiveValue>) -> Option<CvarInfo> {
    let number = |x: &LiveValue| match x {
        LiveValue::Float(x) => Some(*x),
        _ => None,
    };
    match all.as_slice() {
        [
            LiveValue::Text(default),
            LiveValue::Text(description),
            LiveValue::Int(flags),
            min,
            max,
        ] => Some(CvarInfo {
            default: default.clone(),
            description: description.clone(),
            flags: i32::try_from(*flags).ok()?,
            min: number(min),
            max: number(max),
        }),
        _ => None,
    }
}

impl Cvar {
    /// Makes a cvar; one that is there keeps its value. Works while the module is loaded.
    pub fn register(
        host: &mut impl HostBridge,
        name: &str,
        default: &str,
        description: &str,
        flags: i32,
        min: Option<f32>,
        max: Option<f32>,
    ) -> Answer<Self> {
        let args = [
            name.into(),
            default.into(),
            description.into(),
            flags.into(),
            limit(min),
            limit(max),
        ];
        ask::<()>(host, "cvar_create", &args)?;
        Ok(Self(name.to_ascii_lowercase()))
    }

    /// The cvar of this name, if the server has one.
    pub fn find(host: &mut impl HostBridge, name: &str) -> Answer<Option<Self>> {
        let cvar = Self(name.to_ascii_lowercase());
        if host.cvar_get_str(&cvar.0).is_some() {
            return Ok(Some(cvar));
        }
        let value: Option<String> = ask(host, "cvar_value", &[cvar.0.as_str().into()])?;
        Ok(value.map(|_| cvar))
    }

    pub fn name(&self) -> &str {
        &self.0
    }

    /// The value now; empty while the module is loaded.
    pub fn value(&self, host: &mut impl HostBridge) -> Answer<String> {
        if let Some(value) = host.cvar_get_str(&self.0) {
            return Ok(value);
        }
        // A protected one is not in the copy.
        let value: Option<String> = ask(host, "cvar_value", &[self.0.as_str().into()])?;
        Ok(value.unwrap_or_default())
    }

    /// The number at the front of the value, as the game reads it.
    pub fn float(&self, host: &mut impl HostBridge) -> Answer<f32> {
        Ok(number(&self.value(host)?))
    }

    pub fn int(&self, host: &mut impl HostBridge) -> Answer<i32> {
        Ok(self.float(host)? as i32)
    }

    pub fn bool(&self, host: &mut impl HostBridge) -> Answer<bool> {
        Ok(self.int(host)? != 0)
    }

    /// Sets it at once; a value outside the limits becomes the limit.
    pub fn set(&self, host: &mut impl HostBridge, value: &str) -> Answer<()> {
        ask(host, "cvar_set", &[self.0.as_str().into(), value.into()])
    }

    pub fn info(&self, host: &mut impl HostBridge) -> Answer<CvarInfo> {
        let all: Vec<LiveValue> = ask(host, "cvar_info", &[self.0.as_str().into()])?;
        read_info(all).ok_or_else(|| format!("there is no cvar `{}`", self.0))
    }

    /// The limits of its value; `None` for no limit on that side.
    pub fn set_bounds(
        &self,
        host: &mut impl HostBridge,
        min: Option<f32>,
        max: Option<f32>,
    ) -> Answer<()> {
        let args = [self.0.as_str().into(), limit(min), limit(max)];
        ask(host, "cvar_set_bounds", &args)
    }

    /// Takes `remove` away from the `FCVAR_*` flags and adds `add`.
    pub fn change_flags(&self, host: &mut impl HostBridge, remove: i32, add: i32) -> Answer<()> {
        let args = [self.0.as_str().into(), remove.into(), add.into()];
        ask(host, "cvar_set_flags", &args)
    }
}

/// The number at the front of a text: `30m` is 30, a word is 0.
fn number(text: &str) -> f32 {
    let text = text.trim();
    let end = text
        .char_indices()
        .find(|&(i, c)| !(c.is_ascii_digit() || c == '.' || i == 0 && c == '-'))
        .map_or(text.len(), |(i, _)| i);
    text[..end].parse().unwrap_or(0.0)
}

impl Cvar {
    /// `func(host, old, new)` whenever the value is another one; the number ends the watch.
    pub fn on_change<H: HostBridge>(
        &self,
        host: &mut H,
        mut func: impl FnMut(&mut H, &str, &str) + 'static,
    ) -> Answer<i64> {
        let args = vec![LiveValue::Text(self.0.clone())];
        let watch = with_func(host, "cvar_on_change", args, 1, move |host, args| {
            let _name: String = args.take().unwrap_or_default();
            let old: String = args.take().unwrap_or_default();
            let new: String = args.take().unwrap_or_default();
            func(host, &old, &new);
            Reply::Nothing
        })?;
        match watch {
            LiveValue::Int(watch) => Ok(watch),
            other => Err(format!("`cvar_on_change` answered with {other:?}")),
        }
    }

    /// Whether there was such a watch.
    pub fn off_change(host: &mut impl HostBridge, watch: i64) -> Answer<bool> {
        ask(host, "cvar_off_change", &[LiveValue::Int(watch)])
    }
}

impl Player {
    /// `func(host, player, value)` when the client has told what `name` is set to.
    pub fn query_cvar<H: HostBridge>(
        self,
        host: &mut H,
        name: &str,
        mut func: impl FnMut(&mut H, Player, &str) + 'static,
    ) -> Answer<()> {
        let player = LiveValue::Entity(i64::from(self.0) + 1);
        let args = vec![player, LiveValue::Text(name.into())];
        with_func(host, "player_query_cvar", args, 2, move |host, args| {
            let player = args.player();
            let _name: String = args.take().unwrap_or_default();
            let value: String = args.take().unwrap_or_default();
            func(host, player, &value);
            Reply::Nothing
        })
        .map(drop)
    }
}
