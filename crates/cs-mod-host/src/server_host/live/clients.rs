//! Clients: commands, what they have set, what they see and hear.

use cs_amxx::natives_modules::parse_amxx_flags;
use cs_engine::consts::{FL_GODMODE, FL_PROXY, MOVETYPE_NOCLIP};
use cs_mod_api::AdminFlags;
use cs_mod_api::services::{AdminEntry, AdminRegistry};

use cs_amxx::csx::MapStats;

use super::*;
use crate::own_models;

/// What a client is asked about: it needs no permission, as the old fields of a player.
pub(super) fn is_read(name: &str) -> bool {
    READS.iter().any(|f| f.0 == name)
}

/// One function of the table. Its errors start with the name the plugin knows it by.
macro_rules! player_fn {
    ($live:literal, $name:literal, $permission:ident, |$c:ident| $body:block) => {
        ($live, Permission::$permission, Live, |call| {
            fn answer($c: &mut Call<'_, '_>) -> Answer {
                $body
            }
            named($name, answer(call))
        })
    };
}

macro_rules! read {
    ($live:literal, $name:literal, |$c:ident, $slot:ident| $body:expr) => {
        player_fn!($live, $name, Entities, |$c| {
            let $slot = $c.known_player(0)?;
            $body
        })
    };
}

fn named(name: &str, answer: Answer) -> Answer {
    answer.map_err(|e| match e {
        LiveError::Value(why) => LiveError::value(format!("player.{name}: {why}")),
        e => e,
    })
}

const fn flag(on: bool) -> Answer {
    Ok(LiveValue::Int(on as i64))
}

const fn number(x: i64) -> Answer {
    Ok(LiveValue::Int(x))
}

pub(super) const READS: &[Function] = &[
    read!("player_userid", "userid", |c, s| number(
        c.eng.client_userid(s).into()
    )),
    read!("player_authorized", "authorized", |c, s| flag(
        c.track(s).authorized
    )),
    read!("player_connecting", "connecting", |c, s| flag(
        c.track(s).connecting
    )),
    read!("player_time_connected", "time_connected", |c, s| c
        .since(c.track(s).connected)),
    read!("player_time_in_game", "time_in_game", |c, s| c
        .since(c.track(s).entered)),
    read!("player_hltv", "is_hltv", |c, s| flag(
        c.vars_of(s, |v| v.flags & FL_PROXY != 0)
    )),
    read!("player_godmode", "godmode", |c, s| flag(
        c.vars_of(s, |v| v.flags & FL_GODMODE != 0)
    )),
    player_fn!("player_buttons", "buttons", Entities, |c| {
        c.held(|v| v.button)
    }),
    player_fn!("player_old_buttons", "old_buttons", Entities, |c| {
        c.held(|v| v.oldbuttons)
    }),
    read!("player_view_angles", "view_angles", |c, s| Ok(
        LiveValue::Vec3(c.vars_of(s, |v| v.v_angle.to_array()))
    )),
    read!("player_look_dir", "look_dir", |c, s| {
        let (ahead, ..) = cs_pm::pm::math::angle_vectors(c.vars_of(s, |v| v.v_angle));
        Ok(LiveValue::Vec3(ahead.to_array()))
    }),
    read!("player_noclip", "noclip", |c, s| flag(
        c.vars_of(s, |v| v.movetype == MOVETYPE_NOCLIP)
    )),
    read!("player_gravity", "gravity", |c, s| c.gravity(s)),
    read!("player_maxspeed", "maxspeed", |c, s| Ok(LiveValue::Float(
        c.vars_of(s, |v| v.max_speed)
    ))),
    read!("player_submodel", "submodel", |c, s| number(
        c.vars_of(s, |v| i64::from(v.body))
    )),
    read!("player_rendering", "rendering", |c, s| c.rendering(s)),
    read!("player_footsteps", "footsteps", |c, s| flag(!c.silent(s))),
    read!("player_model", "model", |c, s| {
        let folder = c.with_hooks_or_none(|eng, h| h.get_user_model(s, eng));
        Ok(LiveValue::Text(own_models::name(&folder).to_string()))
    }),
    read!("player_in_buyzone", "in_buyzone", |c, s| flag(
        c.with_hooks(|_, h| h.get_user_buyzone(s))
    )),
    read!("player_can_plant", "can_plant", |c, s| flag(
        c.with_hooks(|_, h| h.get_user_plant(s))
    )),
    read!("player_vip", "vip", |c, s| flag(
        c.with_hooks(|_, h| h.get_user_vip(s))
    )),
    read!("player_has_shield", "has_shield", |c, s| flag(
        c.with_hooks(|_, h| h.get_user_shield(s))
    )),
    read!("player_has_primary", "has_primary", |c, s| flag(
        c.with_hooks(|_, h| h.get_user_hasprim(s))
    )),
    read!("player_has_bomb", "has_bomb", |c, s| flag(
        c.member(s, "m_bHasC4")? != 0
    )),
    read!("player_zones", "zones", |c, s| number(
        c.member(s, "m_signals")?.into()
    )),
    read!("player_fov", "fov", |c, s| number(
        c.member(s, "m_iFOV")?.into()
    )),
    read!("player_zoom", "zoom", |c, s| number(
        cs_amxx::zoom_of(c.member(s, "m_iFOV")?).into()
    )),
    read!("player_team_killer", "team_killer", |c, s| flag(
        c.member(s, "m_bJustKilledTeammate")? != 0
    )),
    read!("player_hostage_kills", "hostage_kills", |c, s| number(
        c.member(s, "m_iHostagesKilled")?.into()
    )),
    read!("player_last_activity", "last_activity", |c, s| c
        .member_seconds(s, "m_fLastMovement")),
    read!("player_last_attacker", "last_attacker", |c, s| c
        .last_attacker(s)),
    player_fn!("player_aim", "aiming_at", Entities, |c| { c.player_aim() }),
    player_fn!("player_hears", "hears", Entities, |c| {
        let (receiver, sender) = (c.known_player(0)?, c.known_player(1)?);
        flag(c.eng.voice_get_client_listening(receiver, sender))
    }),
    player_fn!("player_info", "info", Entities, |c| { c.player_info() }),
];

/// A plugin cannot fill the memory with admins.
const MAX_ADMINS: usize = 4096;

pub(super) const FUNCTIONS: &[Function] = &[
    // `admins_push` and `admins_flush`.
    ("admin_add", Permission::Admins, Load, |c| {
        c.add_admin().map_err(|e| match e {
            LiveError::Value(why) => LiveError::value(format!("mod.add_admin: {why}")),
            e => e,
        })
    }),
    ("admin_flush", Permission::Admins, Load, |c| {
        c.admins(|a| a.clear_entries());
        Ok(LiveValue::None)
    }),
    player_fn!("player_set_hears", "set_hears", Entities, |c| {
        let (receiver, sender) = (c.known_player(0)?, c.known_player(1)?);
        let listen = match c.arg(2) {
            LiveValue::None => true,
            _ => c.int(2)? != 0,
        };
        // Kept, or the game would work it out anew a moment later.
        c.eng.let_hear(receiver, sender, Some(listen));
        flag(c.eng.voice_set_client_listening(receiver, sender, listen))
    }),
    player_fn!("player_set_info", "set_info", Entities, |c| {
        c.player_set_info()
    }),
    player_fn!("player_set_flags", "set_flags", Admins, |c| {
        c.admin_flags(|_, new| new)
    }),
    player_fn!("player_add_flags", "add_flags", Admins, |c| {
        c.admin_flags(|old, new| old | new)
    }),
    player_fn!("player_remove_flags", "remove_flags", Admins, |c| {
        c.admin_flags(|old, new| old & !new)
    }),
    // `player.zoom = n` and `player.set_zoom(n, keep)`.
    player_fn!("player_set_zoom", "set_zoom", Entities, |c| {
        let slot = c.known_player(0)?;
        let kind = i32::try_from(c.int(1)?).unwrap_or(i32::MAX);
        let keep = !matches!(c.arg(2), LiveValue::None) && c.int(2)? != 0;
        let set = c.with_hooks(|eng, h| cs_amxx::set_zoom(eng, h, slot, kind, i32::from(!keep)));
        set.map_err(LiveError::value)?;
        c.changed(slot)
    }),
    player_fn!("player_set_vip", "set_vip", Entities, |c| {
        let (slot, vip) = (c.known_player(0)?, c.int(1)? != 0);
        c.with_hooks(|eng, h| h.set_user_vip(slot, eng, vip, true, true));
        c.changed(slot)
    }),
    player_fn!("player_set_has_bomb", "set_has_bomb", Entities, |c| {
        let (slot, has) = (c.known_player(0)?, c.int(1)? != 0);
        c.in_reach()?;
        let done = match c.the_game_mut() {
            Some((g, eng)) => cs_hooks::set_bomb(g, eng, slot, has),
            None => false,
        };
        if has && !done {
            return Err(LiveError::value(
                "only a living player whose class may have a bomb can carry it",
            ));
        }
        c.changed(slot)
    }),
    player_fn!("player_set_team_killer", "set_team_killer", Entities, |c| {
        c.set_team_killer()
    }),
    player_fn!(
        "player_set_hostage_kills",
        "set_hostage_kills",
        Entities,
        |c| {
            let kills = c.int(1)?.clamp(0, i32::MAX.into()) as i32;
            c.set_member("m_iHostagesKilled", kills)
        }
    ),
    player_fn!(
        "player_set_last_activity",
        "set_last_activity",
        Entities,
        |c| {
            let time = c.float(1)?;
            c.set_member("m_fLastMovement", time.to_bits() as i32)
        }
    ),
    player_fn!("player_set_submodel", "set_submodel", Entities, |c| {
        let slot = c.known_player(0)?;
        let body = u8::try_from(c.int(1)?).map_err(|_| c.wrong(1, "a number from 0 to 255"))?;
        if let Some(v) = c.eng.ent_mut(c.eng.client_edict(slot)) {
            v.body = body;
        }
        c.changed(slot)
    }),
];

/// When each client came, who hurt it last and what it did, for what plugins ask.
#[derive(Default)]
pub(in super::super) struct PlayerTracks {
    tracks: [Track; 32],
    pub(in super::super) stats: MapStats,
}

#[derive(Clone, Copy, Default)]
pub(super) struct Track {
    userid: i32,
    connecting: bool,
    authorized: bool,
    connected: f64,
    entered: f64,
    attacker: Option<u8>,
    weapon: i32,
    hitplace: i32,
}

impl PlayerTracks {
    fn of(&mut self, slot: u8) -> Option<&mut Track> {
        self.tracks.get_mut(usize::from(slot))
    }

    /// Bots come and go without the hooks of a connection: a new userid is a new one.
    pub(in super::super) fn sync(&mut self, eng: &EngineApi<'_>) {
        for slot in 0..eng.max_clients() {
            if eng.is_fake_client(slot) && eng.is_client_active(slot) {
                let userid = eng.client_userid(slot);
                if self.of(slot).is_some_and(|t| t.userid != userid) {
                    self.connect(slot, userid, eng.clock());
                    self.put_in(slot, eng.clock());
                }
            }
        }
    }

    /// The connection starts.
    pub(in super::super) fn connect(&mut self, slot: u8, userid: i32, now: f64) {
        self.stats.joined(usize::from(slot) + 1);
        if let Some(track) = self.of(slot) {
            *track = Track {
                userid,
                connecting: true,
                connected: now,
                ..Track::default()
            };
        }
    }

    pub(in super::super) fn put_in(&mut self, slot: u8, now: f64) {
        self.stats.joined(usize::from(slot) + 1);
        if let Some(track) = self.of(slot) {
            if !track.connecting {
                // A bot is put in without connecting first.
                track.connected = now;
            }
            track.authorized = true;
            track.connecting = false;
            track.entered = now;
        }
    }

    /// The connection is accepted: the client's id counts from now.
    pub(in super::super) fn authorize(&mut self, slot: u8) {
        if let Some(track) = self.of(slot) {
            track.authorized = true;
        }
    }

    pub(in super::super) fn gone(&mut self, slot: u8) {
        if let Some(track) = self.of(slot) {
            *track = Track::default();
        }
    }

    pub(in super::super) fn hurt(&mut self, slot: u8, by: Option<u8>, weapon: i32, hitplace: i32) {
        if let Some(track) = self.of(slot) {
            (track.attacker, track.weapon, track.hitplace) = (by, weapon, hitplace);
        }
    }
}

impl Call<'_, '_> {
    /// The slot of a player argument (its entity number) who is on the server.
    pub(super) fn known_player(&self, at: usize) -> Result<u8, LiveError> {
        let number = match self.arg(at) {
            LiveValue::Int(x) | LiveValue::Entity(x) => x & 0xffff,
            _ => return Err(self.wrong(at, "a player")),
        };
        let max = i64::from(self.eng.max_clients());
        if !(1..=max).contains(&number) {
            return Err(LiveError::value(format!("Invalid player id {number}")));
        }
        let slot = (number - 1) as u8;
        if !self.eng.client_auth_id(slot).is_empty() {
            return Ok(slot);
        }
        let playing = self.the_game().is_some_and(|g| {
            g.players
                .get(usize::from(slot))
                .is_some_and(Option::is_some)
        });
        if playing {
            return Ok(slot);
        }
        Err(LiveError::value(format!(
            "Player {number} is not connected"
        )))
    }

    fn track(&self, slot: u8) -> Track {
        let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        core.tracks.of(slot).map(|t| *t).unwrap_or_default()
    }

    fn gravity(&self, slot: u8) -> Answer {
        // 0 means the normal pull, as `get_user_gravity` reads it.
        let g = self.vars_of(slot, |v| v.gravity);
        Ok(LiveValue::Float(if g == 0.0 { 1.0 } else { g }))
    }

    fn member_seconds(&mut self, slot: u8, member: &str) -> Answer {
        let bits = self.member(slot, member)? as u32;
        Ok(LiveValue::Float(f32::from_bits(bits)))
    }

    fn last_attacker(&self, slot: u8) -> Answer {
        let track = self.track(slot);
        let by = track
            .attacker
            .map_or(LiveValue::None, |a| LiveValue::Int(a.into()));
        Ok(LiveValue::List(vec![
            by,
            LiveValue::Int(track.weapon.into()),
            LiveValue::Int(track.hitplace.into()),
        ]))
    }

    /// `cs_set_user_tked`. Written as a field (no third argument) it only sets the mark; as a
    /// function it takes `subtract` frags too, one if not told.
    fn set_team_killer(&mut self) -> Answer {
        let slot = self.known_player(0)?;
        let on = match self.arg(1) {
            LiveValue::None => true,
            _ => self.int(1)? != 0,
        };
        let subtract = match self.arg(2) {
            _ if self.args.len() < 3 => 0,
            // Nobody asked for a frag when the mark goes.
            LiveValue::None => i32::from(on),
            _ => self.int(2)?.clamp(0, 1000) as i32,
        };
        self.set_member("m_bJustKilledTeammate", i32::from(on))?;
        if subtract > 0 {
            self.with_hooks(|eng, h| {
                let frags = h.get_user_frags(slot, eng);
                h.set_user_frags(slot, eng, frags - subtract);
            });
        }
        self.changed(slot)
    }

    fn since(&self, start: f64) -> Answer {
        Ok(LiveValue::Float((self.eng.clock() - start).max(0.0) as f32))
    }

    fn vars_of<R: Default>(&self, slot: u8, read: impl FnOnce(&cs_engine::EntVars) -> R) -> R {
        let vars = self.eng.ent(self.eng.client_edict(slot));
        vars.map(read).unwrap_or_default()
    }

    /// Buttons of a player; who is not there holds none.
    fn held(&self, read: impl FnOnce(&cs_engine::EntVars) -> i32) -> Answer {
        match self.known_player(0) {
            Ok(slot) => number(self.vars_of(slot, read).into()),
            Err(why) => match self.arg(0) {
                LiveValue::Int(x) | LiveValue::Entity(x)
                    if (1..=i64::from(self.eng.max_clients())).contains(&(x & 0xffff)) =>
                {
                    number(0)
                }
                _ => Err(why),
            },
        }
    }

    fn silent(&self, slot: u8) -> bool {
        self.the_game().is_some_and(|g| {
            let player = g.players.get(usize::from(slot)).and_then(Option::as_ref);
            player.is_some_and(|p| p.silent_footsteps)
        })
    }

    /// A member of the player of the game, by the name of the original.
    fn member(&mut self, slot: u8, name: &str) -> Result<i32, LiveError> {
        let ent = u16::from(slot) + 1;
        let value = self.with_hooks(|eng, h| h.ent_data(ent, eng, name, 0));
        value.ok_or_else(|| LiveError::value("the game has no player of this slot".to_string()))
    }

    fn set_member(&mut self, name: &str, value: i32) -> Answer {
        let slot = self.known_player(0)?;
        let ent = u16::from(slot) + 1;
        if !self.with_hooks(|eng, h| h.set_ent_data(ent, eng, name, 0, value)) {
            return Err(LiveError::value(
                "the game has no player of this slot".to_string(),
            ));
        }
        self.changed(slot)
    }

    fn changed(&mut self, slot: u8) -> Answer {
        self.touched.client(slot);
        Ok(LiveValue::None)
    }

    fn rendering(&self, slot: u8) -> Answer {
        let (fx, color, mode, amount) = self.vars_of(slot, |v| {
            let color = [0, 1, 2].map(|i| f32::from(v.rendercolor[i]));
            (
                i64::from(v.renderfx),
                color,
                i64::from(v.rendermode),
                i64::from(v.renderamt as i32),
            )
        });
        Ok(LiveValue::List(vec![
            LiveValue::Int(fx),
            LiveValue::Vec3(color),
            LiveValue::Int(mode),
            LiveValue::Int(amount),
        ]))
    }

    /// What it looks at: the player, the entity or nothing, the place of a hit, and how far.
    fn player_aim(&mut self) -> Answer {
        let slot = self.known_player(0)?;
        let range = match self.arg(1) {
            LiveValue::None => 9999.0,
            _ => self.float(1)?,
        };
        let Some((hit, hitgroup, far)) = cs_amxx::aim(self.eng, slot, range) else {
            return Ok(LiveValue::None);
        };
        // A player as one, and the walls of the map as nothing.
        let clients = u16::from(self.eng.max_clients());
        let hit = match hit {
            Some(id) if id.index == 0 => LiveValue::None,
            Some(id) if id.index <= clients => classes::player_value((id.index - 1) as u8),
            hit => entity_value(hit),
        };
        Ok(LiveValue::List(vec![
            hit,
            LiveValue::Int(hitgroup.into()),
            LiveValue::Float(far),
        ]))
    }

    /// The key of the userinfo, and whether this plugin may reach it.
    fn info_key(&self, at: usize) -> Result<String, LiveError> {
        let key = self.text(at)?;
        let field = self.eng.cvar_str("amx_password_field").unwrap_or_default();
        // `_pw` carries an admin's password, `password` the server's.
        let secret = ["_pw", "password", &field]
            .iter()
            .any(|s| key.eq_ignore_ascii_case(s));
        if secret && !self.may(Permission::Admins) {
            return Err(LiveError::Permission(Permission::Admins));
        }
        Ok(key)
    }

    fn may(&self, permission: Permission) -> bool {
        let core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        let granted = core.mods.get(self.mod_id);
        granted.is_some_and(|m| m.package.manifest.permissions.contains(permission))
    }

    fn player_info(&mut self) -> Answer {
        let slot = self.known_player(0)?;
        let key = self.info_key(1)?;
        let value = self.eng.client_key(slot, &key).unwrap_or("");
        Ok(LiveValue::Text(value.to_string()))
    }

    fn player_set_info(&mut self) -> Answer {
        let slot = self.known_player(0)?;
        let (key, value) = (self.info_key(1)?, self.text(2)?);
        let set = self.eng.set_client_info(slot, &key, &value);
        set.map_err(|why| LiveError::value(format!("the key `{key}` cannot be set: {why}")))?;
        self.changed(slot)
    }

    /// Replaces, adds or takes away admin flags, as letters or as bits. It goes through the
    /// AMX Mod X machine when there is one, so that its plugins see the same.
    fn admins<R>(&mut self, run: impl FnOnce(&mut AdminRegistry) -> R) -> R {
        let core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        let services = core.services.clone();
        drop(core);
        let mut services = services.lock();
        run(&mut services.admins)
    }

    fn add_admin(&mut self) -> Answer {
        let auth = self.text(0)?;
        let access = self.text(1)?;
        let optional = |c: &mut Self, at| match c.arg(at) {
            LiveValue::None => Ok(String::new()),
            _ => c.text(at),
        };
        let password = optional(self, 2)?;
        let account = optional(self, 3)?;
        if auth.is_empty() || auth.len() > 64 {
            return Err(self.wrong(0, "a name, SteamID or address of 1 to 64 bytes"));
        }
        if access.is_empty() || !access.chars().all(|l| l.is_ascii_lowercase()) {
            return Err(self.wrong(1, "access letters from a to z"));
        }
        if password.len() > 64 {
            return Err(self.wrong(2, "a password of at most 64 bytes"));
        }
        if !account.chars().all(|l| "abcdek".contains(l)) {
            return Err(self.wrong(3, "account letters of users.ini: a b c d e k"));
        }
        let entry = AdminEntry::of(&auth, &password, &access, &account);
        let full = self.admins(|a| {
            let full = a.entries().len() >= MAX_ADMINS;
            if !full {
                a.set_entry(entry);
            }
            full
        });
        if full {
            return Err(LiveError::value("the list of admins is full".to_string()));
        }
        Ok(LiveValue::None)
    }

    fn admin_flags(&mut self, with: fn(u32, u32) -> u32) -> Answer {
        let slot = self.known_player(0)?;
        let given = match self.arg(1) {
            LiveValue::Text(letters) => parse_amxx_flags(letters) as u32,
            _ => self.int(1)? as u32,
        };
        let (amxx, services) = {
            let core = self.core.lock().unwrap_or_else(|e| e.into_inner());
            (core.amxx.clone(), core.services.clone())
        };
        match amxx.as_ref().and_then(|a| a.try_lock().ok()) {
            Some(mut amxx) => {
                let old = amxx.user_flags(slot) as u32;
                amxx.set_user_flags(slot, with(old, given) as i32);
            }
            None => {
                let mut services = services.lock();
                let old = services.admins.player_flags(slot).bits();
                services
                    .admins
                    .set_slot_flags(slot, AdminFlags::from_bits(with(old, given)));
            }
        }
        self.changed(slot)
    }
}
