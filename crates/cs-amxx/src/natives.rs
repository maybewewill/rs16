//! AMX Mod X natives, Counter-Strike hook trait, and shared host state.
//!
//! Clean-room GPL-3.0-or-later implementation citing AMX Mod X (`amxmodx.cpp`, `string.cpp`,
//! `float.cpp`, `newmenus.cpp`, `CLang.cpp`, `modules/nvault/amxxapi.cpp`, `modules/csx/`,
//! `cstrike`, `fun`, `engine`, `fakemeta`, `hamsandwich` `ham_const.inc`, read 2026-11-26)
//! and ReAPI (`reapi_gamedll.inc`, `reapi_gamedll_const.inc`, read 2026-11-26).

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Arc;

use cs_engine::consts::{FL_FAKECLIENT, FL_GODMODE, FL_PROXY};
use cs_engine::{EdictId, EngineApi, MsgDest};
use cs_mod_api::services::{
    LANG_SERVER, PluginRuntimeKind, RpcExportEntry, SharedPlatformServices,
};
use cs_mod_api::{AdminFlags, RpcValue};
use cs_proto48::usermsg::CsUserMsg;
use glam::Vec3;
use tracing::warn;

use crate::containers::{ContainerStore, Handles};
use crate::csx::MapStats;
use crate::cvars::CvarStore;
use crate::fakemeta::FakemetaState;
use crate::files::{AmxxFs, FileStore};
use crate::format::PlayerIdent;
use crate::ham::{HamItemInfo, HamState, HamValue};
use crate::hud::HudChannels;
use crate::json::JsonStore;
use crate::lifecycle::{AutoConfig, Configs};
use crate::logevents::LogEvents;
use crate::menus::Menus;
use crate::messages::{ActiveEventCtx, ActiveMessageCtx, MessageBuilder};
use crate::players::{AdminEntry, Arrival};
use crate::plugins::{PluginCalls, call_registered_pure};
use crate::regex::Expression;
use crate::runtime::{AmxxPlugin, PerfTimer};
use crate::table::Native;
use crate::textparse::ParserStore;
use crate::vm::{AmxError, NativeDispatch, PawnVm};

pub(crate) mod base;

/// AMX Mod X forward return codes (`amxconst.inc`).
pub const PLUGIN_CONTINUE: i32 = 0;
pub const PLUGIN_HANDLED: i32 = 1;
pub const PLUGIN_HANDLED_MAIN: i32 = 2;

/// First unique command ID (`cid`) assigned by `register_clcmd` / `register_concmd` /
/// `register_srvcmd`. Kept disjoint from 0-based `get_concmd(index, ...)` enumeration indices so
/// direct `get_concmd(cid, ...)` lookups (e.g. `amxmisc.inc` `cmd_access`) never collide with
/// `for (i = 0; i < get_concmdsnum(...); i++)` loops.
pub const CMD_CID_BASE: i32 = 10_000;

/// Hamsandwich forward return codes (`ham_const.inc`).
pub const HAM_IGNORED: i32 = 1;
pub const HAM_HANDLED: i32 = 2;
pub const HAM_OVERRIDE: i32 = 3;
pub const HAM_SUPERCEDE: i32 = 4;

/// `CreateMultiForward` execution modes (`amxconst.inc`).
pub const ET_IGNORE: i32 = 0;
pub const ET_STOP: i32 = 1;
pub const ET_STOP2: i32 = 2;
pub const ET_CONTINUE: i32 = 3;

/// `CreateMultiForward` parameter types (`amxconst.inc`).
pub const FP_CELL: i32 = 0;
pub const FP_FLOAT: i32 = 1;
pub const FP_STRING: i32 = 2;
pub const FP_ARRAY: i32 = 4;

/// `newmenus.inc` special item callback codes.
pub const MENU_MORE: i32 = -1;
pub const MENU_BACK: i32 = -2;
pub const MENU_EXIT: i32 = -3;

/// `client_print` destination constants (`amxconst.inc`).
pub const PRINT_NOTIFY: i32 = 1;
pub const PRINT_CONSOLE: i32 = 2;
pub const PRINT_CHAT: i32 = 3;
pub const PRINT_CENTER: i32 = 4;

/// `cs_set_user_armor` / `cs_get_user_armor` armor types (`cstrike.inc`).
pub const CS_ARMOR_NONE: i32 = 0;
pub const CS_ARMOR_KEVLAR: i32 = 1;
pub const CS_ARMOR_VESTHELM: i32 = 2;

/// ReAPI `rg_give_item` give types (`reapi_gamedll_const.inc`).
pub const GT_APPEND: i32 = 0;
pub const GT_REPLACE: i32 = 1;
pub const GT_DROP_AND_REPLACE: i32 = 2;

/// ReAPI `rg_add_account` account modes (`reapi_gamedll_const.inc`).
pub const AS_ADD: i32 = 0;
pub const AS_SET: i32 = 1;

/// ReAPI `get_member` / `set_member` field identifiers (`reapi_gamedll_const.inc`, read 2026-11-26).
pub mod reapi_member {
    pub const M_I_ACCOUNT: i32 = 1;
    pub const M_I_KEVLAR: i32 = 2;
    pub const M_B_HAS_DEFUSER: i32 = 3;
    pub const M_B_HAS_NIGHTVISION: i32 = 4;
    pub const M_I_TEAM: i32 = 5;
    pub const M_I_DEATHS: i32 = 6;
    pub const M_I_CLIP: i32 = 7;
    pub const M_I_FRAGS: i32 = 8;
    pub const M_FL_MAXSPEED: i32 = 9;
    pub const M_B_HAS_C4: i32 = 10;
}

/// Exclusive upper bound of valid `enum Ham` IDs (`HAM_LAST_ENTRY_DONT_USE_ME_LOL` in
/// `plugins/include/ham_const.inc`).
pub const HAM_LAST_ENTRY: i32 = 481;

/// Hamsandwich virtual hook identifiers (`plugins/include/ham_const.inc`, read 2026-11-28).
///
/// Discriminants match the exact canonical AMX Mod X `enum Ham` table so real compiled `.amxx`
/// plugins register and dispatch authentic hook IDs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum HamFunction {
    Spawn = 0,
    Precache = 1,
    Keyvalue = 2,
    ObjectCaps = 3,
    Activate = 4,
    SetObjectCollisionBox = 5,
    Classify = 6,
    DeathNotice = 7,
    TraceAttack = 8,
    TakeDamage = 9,
    TakeHealth = 10,
    Killed = 11,
    BloodColor = 12,
    TraceBleed = 13,
    IsTriggered = 14,
    GetToggleState = 17,
    AddPoints = 18,
    AddPointsToTeam = 19,
    AddPlayerItem = 20,
    RemovePlayerItem = 21,
    GiveAmmo = 22,
    IsAlive = 32,
    IsPlayer = 37,
    TeamId = 39,
    Think = 41,
    Touch = 42,
    Use = 43,
    Blocked = 44,
    Respawn = 45,
    Center = 48,
    EyePosition = 49,
    EarPosition = 50,
    BodyTarget = 51,
    PlayerJump = 55,
    PlayerDuck = 56,
    PlayerPreThink = 57,
    PlayerPostThink = 58,
    PlayerGetGunPosition = 59,
    PlayerShouldFadeOnDeath = 60,
    PlayerImpulseCommands = 61,
    PlayerUpdateClientData = 62,
    ItemAddToPlayer = 63,
    ItemAddDuplicate = 64,
    ItemCanDeploy = 65,
    ItemDeploy = 66,
    ItemCanHolster = 67,
    ItemHolster = 68,
    ItemUpdateItemInfo = 69,
    ItemPreFrame = 70,
    ItemPostFrame = 71,
    ItemDrop = 72,
    ItemKill = 73,
    ItemAttachToPlayer = 74,
    ItemPrimaryAmmoIndex = 75,
    ItemSecondaryAmmoIndex = 76,
    ItemUpdateClientData = 77,
    ItemGetWeaponPtr = 78,
    ItemItemSlot = 79,
    WeaponExtractAmmo = 80,
    WeaponExtractClipAmmo = 81,
    WeaponAddWeapon = 82,
    WeaponPlayEmptySound = 83,
    WeaponResetEmptySound = 84,
    WeaponSendWeaponAnim = 85,
    WeaponIsUsable = 86,
    WeaponPrimaryAttack = 87,
    WeaponSecondaryAttack = 88,
    WeaponReload = 89,
    WeaponWeaponIdle = 90,
    WeaponRetireWeapon = 91,
    WeaponShouldWeaponIdle = 92,
    WeaponUseDecrement = 93,
    CsRestart = 97,
    CsRoundRespawn = 98,
    CsItemCanDrop = 99,
    CsItemGetMaxSpeed = 100,
    CsWeaponSendWeaponAnim = 186,
    CsPlayerResetMaxSpeed = 187,
    CsPlayerIsBot = 188,
    CsPlayerGetAutoaimVector = 189,
    CsPlayerBlind = 190,
    CsPlayerOnTouchingWeapon = 191,
    CsItemIsWeapon = 415,
    ItemGetItemInfo = 419,
}

impl HamFunction {
    /// The game has a place where hooks of this function run.
    pub(crate) fn is_called(self) -> bool {
        use HamFunction::*;
        matches!(
            self,
            Spawn
                | Killed
                | TakeDamage
                | TraceAttack
                | Touch
                | Think
                | Blocked
                | Use
                | PlayerPreThink
                | PlayerPostThink
                | PlayerJump
                | PlayerDuck
                | ItemAddToPlayer
                | ItemAttachToPlayer
                | ItemDeploy
                | ItemHolster
                | WeaponPrimaryAttack
                | WeaponSecondaryAttack
                | WeaponReload
                | WeaponWeaponIdle
                | WeaponSendWeaponAnim
                | CsWeaponSendWeaponAnim
                | CsRoundRespawn
                | CsPlayerResetMaxSpeed
        )
    }
}

impl TryFrom<i32> for HamFunction {
    type Error = ();

    fn try_from(value: i32) -> Result<Self, Self::Error> {
        match value {
            0 => Ok(Self::Spawn),
            1 => Ok(Self::Precache),
            2 => Ok(Self::Keyvalue),
            3 => Ok(Self::ObjectCaps),
            4 => Ok(Self::Activate),
            5 => Ok(Self::SetObjectCollisionBox),
            6 => Ok(Self::Classify),
            7 => Ok(Self::DeathNotice),
            8 => Ok(Self::TraceAttack),
            9 => Ok(Self::TakeDamage),
            10 => Ok(Self::TakeHealth),
            11 => Ok(Self::Killed),
            12 => Ok(Self::BloodColor),
            13 => Ok(Self::TraceBleed),
            14 => Ok(Self::IsTriggered),
            17 => Ok(Self::GetToggleState),
            18 => Ok(Self::AddPoints),
            19 => Ok(Self::AddPointsToTeam),
            20 => Ok(Self::AddPlayerItem),
            21 => Ok(Self::RemovePlayerItem),
            22 => Ok(Self::GiveAmmo),
            32 => Ok(Self::IsAlive),
            37 => Ok(Self::IsPlayer),
            39 => Ok(Self::TeamId),
            41 => Ok(Self::Think),
            42 => Ok(Self::Touch),
            43 => Ok(Self::Use),
            44 => Ok(Self::Blocked),
            45 => Ok(Self::Respawn),
            48 => Ok(Self::Center),
            49 => Ok(Self::EyePosition),
            50 => Ok(Self::EarPosition),
            51 => Ok(Self::BodyTarget),
            55 => Ok(Self::PlayerJump),
            56 => Ok(Self::PlayerDuck),
            57 => Ok(Self::PlayerPreThink),
            58 => Ok(Self::PlayerPostThink),
            59 => Ok(Self::PlayerGetGunPosition),
            60 => Ok(Self::PlayerShouldFadeOnDeath),
            61 => Ok(Self::PlayerImpulseCommands),
            62 => Ok(Self::PlayerUpdateClientData),
            63 => Ok(Self::ItemAddToPlayer),
            64 => Ok(Self::ItemAddDuplicate),
            65 => Ok(Self::ItemCanDeploy),
            66 => Ok(Self::ItemDeploy),
            67 => Ok(Self::ItemCanHolster),
            68 => Ok(Self::ItemHolster),
            69 => Ok(Self::ItemUpdateItemInfo),
            70 => Ok(Self::ItemPreFrame),
            71 => Ok(Self::ItemPostFrame),
            72 => Ok(Self::ItemDrop),
            73 => Ok(Self::ItemKill),
            74 => Ok(Self::ItemAttachToPlayer),
            75 => Ok(Self::ItemPrimaryAmmoIndex),
            76 => Ok(Self::ItemSecondaryAmmoIndex),
            77 => Ok(Self::ItemUpdateClientData),
            78 => Ok(Self::ItemGetWeaponPtr),
            79 => Ok(Self::ItemItemSlot),
            80 => Ok(Self::WeaponExtractAmmo),
            81 => Ok(Self::WeaponExtractClipAmmo),
            82 => Ok(Self::WeaponAddWeapon),
            83 => Ok(Self::WeaponPlayEmptySound),
            84 => Ok(Self::WeaponResetEmptySound),
            85 => Ok(Self::WeaponSendWeaponAnim),
            86 => Ok(Self::WeaponIsUsable),
            87 => Ok(Self::WeaponPrimaryAttack),
            88 => Ok(Self::WeaponSecondaryAttack),
            89 => Ok(Self::WeaponReload),
            90 => Ok(Self::WeaponWeaponIdle),
            91 => Ok(Self::WeaponRetireWeapon),
            92 => Ok(Self::WeaponShouldWeaponIdle),
            93 => Ok(Self::WeaponUseDecrement),
            97 => Ok(Self::CsRestart),
            98 => Ok(Self::CsRoundRespawn),
            99 => Ok(Self::CsItemCanDrop),
            100 => Ok(Self::CsItemGetMaxSpeed),
            186 => Ok(Self::CsWeaponSendWeaponAnim),
            187 => Ok(Self::CsPlayerResetMaxSpeed),
            188 => Ok(Self::CsPlayerIsBot),
            189 => Ok(Self::CsPlayerGetAutoaimVector),
            190 => Ok(Self::CsPlayerBlind),
            191 => Ok(Self::CsPlayerOnTouchingWeapon),
            415 => Ok(Self::CsItemIsWeapon),
            419 => Ok(Self::ItemGetItemInfo),
            _ => Err(()),
        }
    }
}

/// Style parameters captured by `set_hudmessage` / `set_dhudmessage`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HudMessageStyle {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub x: f32,
    pub y: f32,
    pub effects: u8,
    pub fxtime: f32,
    pub holdtime: f32,
    pub fadein: f32,
    pub fadeout: f32,
    pub channel: i8,
    pub dhud: bool,
}

impl Default for HudMessageStyle {
    fn default() -> Self {
        Self {
            r: 200,
            g: 100,
            b: 0,
            x: -1.0,
            y: 0.35,
            effects: 0,
            fxtime: 6.0,
            holdtime: 12.0,
            fadein: 0.1,
            fadeout: 0.2,
            channel: -1,
            dhud: false,
        }
    }
}

/// Counter-Strike gameplay hooks implemented by `cs-game` (or [`NoCsHooks`] in standalone hosts).
pub trait AmxxCsHooks {
    fn get_user_money(&self, slot: u8) -> i32;
    /// `cs_set_user_money`: sets the account and tells the player's HUD (`Money`, with the
    /// `flash` of the change); the implementation is the only sender of that message.
    fn set_user_money(&mut self, slot: u8, eng: &mut EngineApi<'_>, amount: i32, flash: bool);
    fn get_user_team(&self, slot: u8) -> i32;
    /// `cs_set_user_team`: sets the team and the player model (`CsInternalModel`: 0 the game's
    /// choice, -1 as it is); with `tell` every client hears of it (`TeamInfo`, the scoreboard).
    fn set_user_team(
        &mut self,
        slot: u8,
        eng: &mut EngineApi<'_>,
        team: i32,
        model: i32,
        tell: bool,
    );
    /// The `CsInternalModel` the player wears, 0 for one AMXX has no number for.
    fn get_user_model_id(&self, _slot: u8) -> i32 {
        0
    }
    fn get_user_deaths(&self, slot: u8) -> i32;
    /// `cs_set_user_deaths`: sets the deaths; with `scoreboard` every client gets the player's
    /// `ScoreInfo` line.
    fn set_user_deaths(&mut self, slot: u8, eng: &mut EngineApi<'_>, deaths: i32, scoreboard: bool);
    fn give_item(&mut self, slot: u8, eng: &mut EngineApi<'_>, item: &str) -> bool;
    fn strip_user_weapons(&mut self, slot: u8, eng: &mut EngineApi<'_>);
    fn get_user_armor(&self, slot: u8, eng: &EngineApi<'_>) -> i32;
    fn set_user_armor(&mut self, slot: u8, eng: &mut EngineApi<'_>, armor: i32, armor_type: i32);

    /// `set_user_health` / `set_pev(pev_health)` of a player: the game keeps its own copy of the
    /// health, so the write goes through it (0 HP or less kills). `false`: not handled, the
    /// caller writes the entity variable.
    fn set_user_health(&mut self, _slot: u8, _eng: &mut EngineApi<'_>, _hp: f32) -> bool {
        false
    }
    /// `set_pev(pev_health)` of a player (fakemeta): the field is written and the game's copy
    /// follows, a value of 0 or less does not kill. `false`: not handled.
    fn set_pev_health(&mut self, _slot: u8, _eng: &mut EngineApi<'_>, _hp: f32) -> bool {
        false
    }
    /// `set_user_maxspeed` / `set_pev(pev_maxspeed)` of a player (a value `<= 0` restores the
    /// game's speed). `false`: not handled.
    fn set_user_maxspeed(&mut self, _slot: u8, _eng: &mut EngineApi<'_>, _speed: f32) -> bool {
        false
    }

    // --- Phase 15 ReAPI / Hamsandwich / Weapon Extensions ---
    fn round_respawn(&mut self, _slot: u8, _eng: &mut EngineApi<'_>) -> bool {
        false
    }
    fn add_account(&mut self, slot: u8, eng: &mut EngineApi<'_>, delta: i32, flash: bool) {
        let next = self
            .get_user_money(slot)
            .saturating_add(delta)
            .clamp(0, 16_000);
        self.set_user_money(slot, eng, next, flash);
    }
    fn remove_all_items(&mut self, slot: u8, eng: &mut EngineApi<'_>, _remove_suit: bool) {
        self.strip_user_weapons(slot, eng);
    }
    /// `pev->weapons` of a player: one bit for each weapon id.
    fn user_weapons(&self, _slot: u8) -> u32 {
        0
    }
    fn set_user_weapons(&mut self, _slot: u8, _bits: u32) {}
    fn get_active_weapon(&self, _slot: u8) -> (i32, i32, i32) {
        (0, 0, 0)
    }
    fn get_weapon_clip(&self, _slot: u8, _weapon_id: u8) -> i32 {
        0
    }
    fn set_weapon_clip(&mut self, _slot: u8, _weapon_id: u8, _clip: i32) {}
    fn get_user_bpammo(&self, _slot: u8, _weapon_id: u8) -> i32 {
        0
    }
    fn set_user_bpammo(
        &mut self,
        _slot: u8,
        _eng: &mut EngineApi<'_>,
        _weapon_id: u8,
        _amount: i32,
    ) {
    }
    fn get_member(&self, _ent_index: u16, _eng: &EngineApi<'_>, _member: i32) -> i32 {
        0
    }
    fn set_member(
        &mut self,
        _ent_index: u16,
        _eng: &mut EngineApi<'_>,
        _member: i32,
        _val: i32,
    ) -> bool {
        false
    }
    fn execute_ham(
        &mut self,
        _func: HamFunction,
        _ent_index: u16,
        _eng: &mut EngineApi<'_>,
        _args: &[i32],
    ) -> i32 {
        0
    }
    /// The Ham functions that take or return more than numbers; `None`: not here, or not now.
    fn run_ham(
        &mut self,
        _func: HamFunction,
        _ent: u16,
        _eng: &mut EngineApi<'_>,
        _args: &[HamValue],
        _trace: Option<&cs_engine::EntTrace>,
    ) -> Option<HamValue> {
        None
    }
    /// `GetItemInfo` of a weapon.
    fn weapon_item_info(&self, _weapon_id: u8) -> Option<HamItemInfo> {
        None
    }

    /// The cost, the cost and the size of a bought clip, the size of the gun's clip, the most
    /// rounds and the ammo type of a weapon (`WeaponInfoStruct`).
    fn weapon_info(&self, _weapon_id: u8) -> Option<[i32; 6]> {
        None
    }

    // --- GAP-203 Extended cstrike / fun / engine / amxmodx hooks ---
    fn get_user_defuse(&self, _slot: u8) -> bool {
        false
    }
    fn set_user_defuse(&mut self, _slot: u8, _eng: &mut EngineApi<'_>, _has: bool) {}
    fn get_user_nvg(&self, _slot: u8) -> bool {
        false
    }
    fn set_user_nvg(&mut self, _slot: u8, _eng: &mut EngineApi<'_>, _has: bool) {}
    fn get_user_model(&self, slot: u8, eng: &EngineApi<'_>) -> String {
        eng.client_key(slot, "model").unwrap_or("").to_string()
    }
    fn set_user_model(&mut self, slot: u8, eng: &mut EngineApi<'_>, model: &str) {
        eng.set_client_key(slot, "model", model);
    }
    fn reset_user_model(&mut self, _slot: u8, _eng: &mut EngineApi<'_>) {}
    fn get_user_buyzone(&self, _slot: u8) -> bool {
        false
    }
    fn get_user_hasprim(&self, _slot: u8) -> bool {
        false
    }
    fn get_user_vip(&self, _slot: u8) -> bool {
        false
    }
    /// `cs_set_user_vip`; `model` and `scoreboard`: whether these change as well.
    fn set_user_vip(
        &mut self,
        _slot: u8,
        _eng: &mut EngineApi<'_>,
        _vip: bool,
        _model: bool,
        _scoreboard: bool,
    ) {
    }
    fn get_user_shield(&self, _slot: u8) -> bool {
        false
    }
    fn get_user_plant(&self, _slot: u8) -> bool {
        false
    }
    fn get_weapon_silen(&self, _slot: u8, _weapon_id: u8) -> bool {
        false
    }
    fn set_weapon_silen(&mut self, _slot: u8, _weapon_id: u8, _silen: bool) {}
    fn get_weapon_burst(&self, _slot: u8, _weapon_id: u8) -> bool {
        false
    }
    fn set_weapon_burst(&mut self, _slot: u8, _weapon_id: u8, _burst: bool) {}
    fn get_user_frags(&self, slot: u8, eng: &EngineApi<'_>) -> i32 {
        eng.ent(eng.client_edict(slot))
            .map_or(0, |v| v.frags as i32)
    }
    fn set_user_frags(&mut self, slot: u8, eng: &mut EngineApi<'_>, frags: i32) {
        if let Some(v) = eng.ent_mut(eng.client_edict(slot)) {
            v.frags = frags as f32;
        }
    }
    fn set_user_footsteps(&mut self, _slot: u8, _eng: &mut EngineApi<'_>, _silent: bool) {}
    fn slap_user(&mut self, _slot: u8, _eng: &mut EngineApi<'_>, _power: i32, _rnd: bool) -> bool {
        false
    }
    fn reset_max_speed(&mut self, _slot: u8, _eng: &mut EngineApi<'_>) -> bool {
        false
    }
    /// `engclient_cmd`: the game handles a command as if the client had sent it.
    fn run_client_command(&mut self, _slot: u8, _eng: &mut EngineApi<'_>, _argv: &[String]) {}
    /// A member of a player or a weapon by its name in the original; `None` when it is not known.
    fn ent_data(
        &self,
        _ent: u16,
        _eng: &EngineApi<'_>,
        _member: &str,
        _element: usize,
    ) -> Option<i32> {
        None
    }
    /// Changes such a member; `false` when it is not known.
    fn set_ent_data(
        &mut self,
        _ent: u16,
        _eng: &mut EngineApi<'_>,
        _member: &str,
        _element: usize,
        _value: i32,
    ) -> bool {
        false
    }
    /// A member that holds text, by its name in the original.
    fn ent_text(&self, _ent: u16, _member: &str, _element: usize) -> Option<String> {
        None
    }
    /// Changes such a member; `false` when it is not known or cannot be changed now.
    fn set_ent_text(&mut self, _ent: u16, _member: &str, _element: usize, _text: &str) -> bool {
        false
    }
    fn use_entity(&mut self, _used: u16, _activator: u16, _eng: &mut EngineApi<'_>) -> bool {
        false
    }
    /// The game makes entities of this class.
    fn knows_class(&self, _classname: &str) -> bool {
        false
    }
    /// Spawns an entity a plugin made, with the keys it gave it.
    fn spawn_created(
        &mut self,
        _id: EdictId,
        _eng: &mut EngineApi<'_>,
        _classname: &str,
        _keys: &[(String, String)],
    ) -> bool {
        false
    }
    /// Runs an entity's think now.
    fn entity_think(&mut self, _id: EdictId, _eng: &mut EngineApi<'_>) -> bool {
        false
    }
    /// `touched` is touched by `other` now.
    fn entity_touch(
        &mut self,
        _touched: EdictId,
        _other: EdictId,
        _eng: &mut EngineApi<'_>,
    ) -> bool {
        false
    }
    fn get_timeleft(&self, _eng: &EngineApi<'_>) -> i32 {
        0
    }
    fn send_hud_message(
        &mut self,
        slot: Option<u8>,
        eng: &mut EngineApi<'_>,
        _style: &HudMessageStyle,
        text: &str,
    ) {
        if let Some(s) = slot {
            eng.center_print(s, text);
        } else {
            eng.print_all(text);
        }
    }
}

/// Default no-op implementation of [`AmxxCsHooks`] for non-CS games or standalone VM hosts.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoCsHooks;

impl AmxxCsHooks for NoCsHooks {
    fn get_user_money(&self, _slot: u8) -> i32 {
        0
    }
    fn set_user_money(&mut self, slot: u8, eng: &mut EngineApi<'_>, amount: i32, flash: bool) {
        // No game keeps the account here: only the HUD is told.
        let _ = eng.send_usermsg(
            MsgDest::One(slot),
            &CsUserMsg::Money {
                amount: amount.clamp(0, 16_000),
                flash,
            },
        );
    }
    fn get_user_team(&self, _slot: u8) -> i32 {
        0
    }
    fn set_user_team(
        &mut self,
        _slot: u8,
        _eng: &mut EngineApi<'_>,
        _team: i32,
        _model: i32,
        _tell: bool,
    ) {
    }
    fn get_user_deaths(&self, _slot: u8) -> i32 {
        0
    }
    fn set_user_deaths(
        &mut self,
        _slot: u8,
        _eng: &mut EngineApi<'_>,
        _deaths: i32,
        _scoreboard: bool,
    ) {
    }
    fn give_item(&mut self, _slot: u8, _eng: &mut EngineApi<'_>, _item: &str) -> bool {
        false
    }
    fn strip_user_weapons(&mut self, _slot: u8, _eng: &mut EngineApi<'_>) {}
    fn get_user_armor(&self, _slot: u8, _eng: &EngineApi<'_>) -> i32 {
        0
    }
    fn set_user_armor(
        &mut self,
        _slot: u8,
        _eng: &mut EngineApi<'_>,
        _armor: i32,
        _armor_type: i32,
    ) {
    }
}

/// Bridge allowing `.amxx` dynamic natives and `ExecuteForward` to invoke non-AMXX plugins
/// (e.g. `.wasm` / `.py` mods hosted by `cs-mod-host`) synchronously over the shared bus.
pub trait AmxxExternalRpc: Send + Sync {
    fn call_external_rpc(&self, fn_name: &str, args: &[RpcValue]) -> Option<RpcValue>;
    fn emit_external_event(&self, event_name: &str, args: &[RpcValue]);
}

/// Per-player statistics stored for `csx.inc` (`get_stats` / `get_user_stats` / `get_statsnum`)
/// and synchronized into the shared [`LeaderboardStore`](cs_mod_api::services::LeaderboardStore)
/// under table `"csx"`.
#[derive(Debug, Clone, Default)]
pub struct CsxPlayerStats {
    pub kills: i32,
    pub deaths: i32,
    pub headshots: i32,
    pub teamkills: i32,
    pub shots: i32,
    pub hits: i32,
    pub damage: i32,
    pub bodyhits: [i32; 8],
    /// Defusions begun, bombs defused, planted and exploded.
    pub objectives: [i32; 4],
    pub name: String,
    pub authid: String,
}

/// Metadata registered via `register_plugin`.
#[derive(Debug, Clone, Default)]
pub struct PluginMeta {
    pub file_name: String,
    pub title: String,
    pub version: String,
    pub author: String,
    pub url: String,
    pub description: String,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub(crate) struct RegisteredCommand {
    pub cid: i32,
    pub plugin_idx: usize,
    pub command: String,
    pub callback: String,
    pub flags: i32,
    pub info: String,
    pub info_ml: bool,
    /// Shown by `amx_help`; a command registered with the access -1 is not.
    pub listed: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct RegisteredMessage {
    pub handle: i32,
    pub plugin_idx: usize,
    pub msg_id: i32,
    pub callback: String,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub(crate) struct RegisteredHam {
    pub handle: i32,
    pub plugin_idx: usize,
    pub func_id: i32,
    pub function: Option<HamFunction>,
    pub classname: String,
    pub callback: String,
    pub post: bool,
    pub enabled: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct EngineThinkHook {
    pub handle: i32,
    pub plugin_idx: usize,
    pub classname: String,
    pub callback: String,
}

#[derive(Debug, Clone)]
pub(crate) struct EngineTouchHook {
    pub handle: i32,
    pub plugin_idx: usize,
    pub touched: String,
    pub toucher: String,
    pub callback: String,
}

/// Shared AMX Mod X host state kept separately from the plugin VMs to allow disjoint mutable
/// borrowing during native execution.
pub struct AmxxHostState {
    pub plugin_metas: Vec<PluginMeta>,
    pub services: SharedPlatformServices,
    pub lang_search_dirs: Vec<PathBuf>,
    pub external_rpc: Option<Arc<dyn AmxxExternalRpc>>,
    pub entities: crate::entities::SharedEntityMemory,
    pub(crate) calls: PluginCalls,
    /// The calls of plugins since somebody listens: the plugin, the function, the microseconds.
    pub(crate) heard: Option<Vec<(usize, String, u64)>>,
    /// Files, folders and the vault plugins have open.
    pub(crate) files: FileStore,
    pub(crate) fs: AmxxFs,
    pub(crate) localinfo: HashMap<String, String>,
    pub(crate) error_logs: Vec<String>,
    pub(crate) parsers: ParserStore,
    pub(crate) game_configs: crate::gameconfig::GameConfigs,
    pub(crate) json: JsonStore,
    pub(crate) regexes: Handles<Expression>,
    /// Translation keys by their number (`CreateLangKey`).
    pub(crate) lang_keys: Vec<String>,
    pub(crate) cvars: CvarStore,
    pub(crate) log_events: LogEvents,
    pub(crate) map_stats: MapStats,
    pub(crate) impulses: Vec<crate::engine::Impulse>,
    /// `admins_push`.
    pub(crate) admin_entries: Vec<AdminEntry>,
    pub(crate) arrivals: [Arrival; 32],
    pub(crate) hud_channels: [HudChannels; 32],
    /// How many `CreateHudSyncObj` gave out.
    pub(crate) hud_objects: i32,
    pub(crate) auto_configs: Vec<AutoConfig>,
    pub(crate) configs: Configs,
    pub(crate) clcmds: Vec<RegisteredCommand>,
    pub(crate) concmds: Vec<RegisteredCommand>,
    pub(crate) srvcmds: Vec<RegisteredCommand>,
    pub(crate) next_cmd_id: i32,
    pub(crate) command_access: crate::commands::CommandAccess,
    /// Classes of all entities the map names, also of those the game did not keep.
    pub(crate) map_classes: std::collections::HashSet<String>,
    pub(crate) tasks: Vec<crate::tasks::Task>,
    pub(crate) next_task_handle: i32,
    pub(crate) events: Vec<crate::events::EventHook>,
    pub(crate) messages: Vec<RegisteredMessage>,
    pub(crate) next_msg_handle: i32,
    pub(crate) msg_blocks: HashMap<i32, i32>,
    pub(crate) active_message: Option<ActiveMessageCtx>,
    pub(crate) active_event: Option<ActiveEventCtx>,
    pub(crate) msg_builder: Option<MessageBuilder>,
    pub(crate) ham_hooks: Vec<RegisteredHam>,
    pub(crate) next_ham_handle: i32,
    pub(crate) ham: HamState,
    pub(crate) client_cvars: crate::client_cvars::Queries,
    pub(crate) containers: ContainerStore,
    pub(crate) fakemeta: FakemetaState,
    pub(crate) menus: Menus,
    pub(crate) cameras: [Option<crate::camera::Camera>; 32],
    pub(crate) map_key: Option<crate::engine::MapKey>,
    pub(crate) engine_thinks: Vec<EngineThinkHook>,
    pub(crate) next_think_hook_id: i32,
    pub(crate) engine_touches: Vec<EngineTouchHook>,
    pub(crate) next_touch_hook_id: i32,
    pub(crate) hud_style: HudMessageStyle,
    pub(crate) dhud_style: HudMessageStyle,
    pub(crate) csx_stats: BTreeMap<String, CsxPlayerStats>,
    pub(crate) slot_csx_keys: [Option<String>; 32],
    pub(crate) pending_server_cmds: Vec<String>,
    pub(crate) server_prints: Vec<String>,
    pub(crate) amx_logs: Vec<String>,
    pub(crate) current_argv: Vec<String>,
    pub(crate) connected_slots: [bool; 32],
    pub(crate) authorized_slots: [bool; 32],
    pub(crate) admin_flags: [i32; 32],
    pub(crate) armor_types: [i32; 32],
    pub(crate) silent_footsteps: [bool; 32],
    pub(crate) last_attackers: [(i32, i32, i32); 32],
    pub(crate) rng_state: u64,
    /// Name, id and team of every client, for `%n`, `%N` and the logs.
    pub(crate) players: [PlayerIdent; 32],
    /// `SetGlobalTransTarget`: the language of `%l`.
    pub(crate) global_lang_target: i32,
    pub(crate) started: PerfTimer,
}

impl std::fmt::Debug for AmxxHostState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AmxxHostState")
            .field("plugin_metas", &self.plugin_metas)
            .field("cvars", &self.cvars)
            .field("tasks_len", &self.tasks.len())
            .field("ham_hooks_len", &self.ham_hooks.len())
            .finish()
    }
}

impl Default for AmxxHostState {
    fn default() -> Self {
        Self::new()
    }
}

impl AmxxHostState {
    pub fn new() -> Self {
        Self::with_services(SharedPlatformServices::new())
    }

    /// Everything plugins registered or opened goes; what outlives a map stays: cvars, the
    /// dictionaries, the vaults, the statistics of the server.
    pub(crate) fn forget_map(&mut self) {
        let old = std::mem::replace(self, Self::with_services(self.services.clone()));
        self.plugin_metas = old.plugin_metas;
        self.lang_search_dirs = old.lang_search_dirs;
        self.external_rpc = old.external_rpc;
        // The host shares it with the other plugins and empties it.
        self.entities = old.entities;
        self.fs = old.fs;
        self.localinfo = old.localinfo;
        self.error_logs = old.error_logs;
        self.lang_keys = old.lang_keys;
        self.cvars = old.cvars;
        self.cvars.forget_plugins();
        self.csx_stats = old.csx_stats;
        self.server_prints = old.server_prints;
        self.amx_logs = old.amx_logs;
        self.admin_flags = old.admin_flags;
        self.rng_state = old.rng_state;
        self.started = old.started;
    }

    pub fn with_services(services: SharedPlatformServices) -> Self {
        Self {
            plugin_metas: Vec::new(),
            services,
            lang_search_dirs: Vec::new(),
            external_rpc: None,
            entities: Default::default(),
            heard: None,
            calls: PluginCalls::default(),
            files: FileStore::default(),
            fs: AmxxFs::default(),
            localinfo: HashMap::new(),
            error_logs: Vec::new(),
            parsers: ParserStore::default(),
            game_configs: Default::default(),
            json: JsonStore::default(),
            regexes: crate::regex::store(),
            lang_keys: Vec::new(),
            cvars: CvarStore::default(),
            log_events: LogEvents::default(),
            impulses: Vec::new(),
            map_stats: MapStats::default(),
            admin_entries: Vec::new(),
            arrivals: Default::default(),
            hud_channels: Default::default(),
            hud_objects: 0,
            auto_configs: Vec::new(),
            configs: Configs::None,
            clcmds: Vec::new(),
            concmds: Vec::new(),
            srvcmds: Vec::new(),
            command_access: Default::default(),
            map_classes: Default::default(),
            next_cmd_id: CMD_CID_BASE,
            tasks: Vec::new(),
            next_task_handle: 1,
            events: Vec::new(),
            messages: Vec::new(),
            next_msg_handle: 1,
            msg_blocks: HashMap::new(),
            active_message: None,
            active_event: None,
            msg_builder: None,
            ham_hooks: Vec::new(),
            next_ham_handle: 1,
            ham: HamState::default(),
            client_cvars: Default::default(),
            containers: ContainerStore::new(),
            fakemeta: FakemetaState::new(),
            menus: Menus::default(),
            cameras: [None; 32],
            map_key: None,
            engine_thinks: Vec::new(),
            next_think_hook_id: 1,
            engine_touches: Vec::new(),
            next_touch_hook_id: 1,
            hud_style: HudMessageStyle::default(),
            dhud_style: HudMessageStyle {
                dhud: true,
                ..HudMessageStyle::default()
            },
            csx_stats: BTreeMap::new(),
            slot_csx_keys: std::array::from_fn(|_| None),
            pending_server_cmds: Vec::new(),
            server_prints: Vec::new(),
            amx_logs: Vec::new(),
            current_argv: Vec::new(),
            connected_slots: [false; 32],
            authorized_slots: [false; 32],
            admin_flags: [0; 32],
            armor_types: [0; 32],
            silent_footsteps: [false; 32],
            last_attackers: [(0, 0, 0); 32],
            rng_state: 0x9E37_79B9_7F4A_7C15,
            players: Default::default(),
            global_lang_target: LANG_SERVER,
            started: PerfTimer::start(),
        }
    }

    /// Returns recorded `server_print` lines.
    pub fn server_prints(&self) -> &[String] {
        &self.server_prints
    }

    /// Returns recorded `log_amx` lines.
    pub fn amx_logs(&self) -> &[String] {
        &self.amx_logs
    }

    /// Sets admin flags bitmask (`get_user_flags`) for 0-based `slot`, synchronized with shared
    /// [`AdminRegistry`](cs_mod_api::services::AdminRegistry).
    pub fn set_user_flags(&mut self, slot: u8, flags: i32) {
        if let Some(f) = self.admin_flags.get_mut(usize::from(slot)) {
            *f = flags;
        }
        let mut svc = self.services.lock();
        svc.admins
            .set_slot_flags(slot, AdminFlags::from_bits(flags as u32));
    }

    /// Adds (`|=`) admin flag bits onto `slot` (AMXX `set_user_flags` semantics).
    pub fn add_user_flags(&mut self, slot: u8, flags: i32) {
        let cur = self.effective_user_flags(slot);
        let next = if flags == -1 { cur } else { cur | flags };
        self.set_user_flags(slot, next);
    }

    /// Removes (`&= !`) admin flag bits from `slot` (AMXX `remove_user_flags` semantics; `-1` clears all).
    pub fn remove_user_flags(&mut self, slot: u8, flags: i32) {
        let cur = self.effective_user_flags(slot);
        let next = if flags == -1 { 0 } else { cur & !flags };
        self.set_user_flags(slot, next);
    }

    pub(crate) fn all_commands(&self) -> impl Iterator<Item = &RegisteredCommand> {
        self.clcmds
            .iter()
            .chain(self.concmds.iter())
            .chain(self.srvcmds.iter())
    }

    pub(crate) fn next_rng_u64(&mut self) -> u64 {
        let mut x = self.rng_state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng_state = x;
        x
    }

    /// Fast predicate checking whether any `register_message` hook or `set_msg_block` rule exists
    /// for `msg_id`.
    pub fn has_message_hook_or_block(&self, msg_id: i32) -> bool {
        self.msg_blocks.contains_key(&msg_id) || self.messages.iter().any(|m| m.msg_id == msg_id)
    }

    /// Fast predicate checking whether any `register_event` hook exists for `event_name`.
    pub fn has_event_hook(&self, event_name: &str) -> bool {
        self.events.iter().any(|e| e.event == event_name)
    }

    /// Reads effective admin flags for `slot` from shared `AdminRegistry` (falling back to local).
    pub fn effective_user_flags(&self, slot: u8) -> i32 {
        let local = self
            .admin_flags
            .get(usize::from(slot))
            .copied()
            .unwrap_or(0);
        let shared = self.services.lock().admins.player_flags(slot).bits() as i32;
        if shared != 0 && shared != AdminFlags::USER.bits() as i32 {
            shared
        } else if local != 0 {
            local
        } else {
            shared
        }
    }

    pub(crate) fn read_rpc_param(&self, idx: i32) -> i32 {
        let Ok(i) = usize::try_from(idx - 1) else {
            return 0;
        };
        let svc = self.services.lock();
        svc.rpc
            .current_call_frame()
            .and_then(|f| f.get(i))
            .map_or(0, |v| match v {
                RpcValue::Int(n) => *n,
                RpcValue::Float(f) => f.to_bits() as i32,
                _ => 0,
            })
    }

    pub(crate) fn read_rpc_param_f(&self, idx: i32) -> i32 {
        let Ok(i) = usize::try_from(idx - 1) else {
            return 0;
        };
        let svc = self.services.lock();
        svc.rpc
            .current_call_frame()
            .and_then(|f| f.get(i))
            .map_or(0, |v| match v {
                RpcValue::Float(f) => f.to_bits() as i32,
                RpcValue::Int(n) => *n,
                _ => 0,
            })
    }

    pub(crate) fn read_rpc_string(&self, idx: i32) -> String {
        let Ok(i) = usize::try_from(idx - 1) else {
            return String::new();
        };
        let svc = self.services.lock();
        svc.rpc
            .current_call_frame()
            .and_then(|f| f.get(i))
            .and_then(|v| match v {
                RpcValue::Str(s) => Some(s.clone()),
                _ => None,
            })
            .unwrap_or_default()
    }

    pub(crate) fn write_rpc_string(&mut self, idx: i32, src: &str, max_len: usize) -> i32 {
        let clipped: String = src.chars().take(max_len).collect();
        let len = clipped.len() as i32;
        let Ok(i) = usize::try_from(idx - 1) else {
            return 0;
        };
        let mut svc = self.services.lock();
        if let Some(frame) = svc.rpc.current_call_frame_mut() {
            if i >= frame.len() {
                frame.resize(i + 1, RpcValue::Int(0));
            }
            frame[i] = RpcValue::Str(clipped);
        }
        len
    }

    /// Derives a stable key for `csx.inc` leaderboard storage (`*sid` -> `name` -> `slot:N`).
    pub fn csx_key_for_slot(&mut self, eng: &EngineApi<'_>, slot: u8) -> String {
        let name = eng.client_key(slot, "name").unwrap_or("").to_string();
        let authid = if eng.is_fake_client(slot) {
            format!("BOT_{slot}")
        } else if !eng.client_auth_id(slot).is_empty() {
            eng.client_auth_id(slot).to_string()
        } else if !name.is_empty() {
            name.clone()
        } else {
            format!("slot:{slot}")
        };
        if let Some(entry) = self.slot_csx_keys.get_mut(usize::from(slot)) {
            *entry = Some(authid.clone());
        }
        let stats = self.csx_stats.entry(authid.clone()).or_default();
        if !name.is_empty() {
            stats.name = name;
        }
        stats.authid = authid.clone();
        authid
    }

    /// The weapon and clip a client has now; fewer rounds in the same weapon are a shot.
    pub(crate) fn weapon_seen(&mut self, eng: &EngineApi<'_>, slot: u8, weapon: i32, clip: i32) {
        if self.map_stats.weapon(usize::from(slot) + 1, weapon, clip) {
            let key = self.csx_key_for_slot(eng, slot);
            let stats = self.csx_stats.entry(key).or_default();
            stats.shots = stats.shots.saturating_add(1);
        }
    }

    /// Counts what a player did with the bomb, by its place in [`CsxPlayerStats::objectives`].
    /// Who has no other statistics yet gets a rank by it.
    pub(crate) fn record_objective(&mut self, eng: &EngineApi<'_>, slot: u8, what: usize) {
        let key = self.csx_key_for_slot(eng, slot);
        let stats = self.csx_stats.entry(key).or_default();
        stats.objectives[what] = stats.objectives[what].saturating_add(1);
        self.record_csx_score(eng, slot);
    }

    fn record_csx_score(&mut self, eng: &EngineApi<'_>, slot: u8) {
        let key = self.csx_key_for_slot(eng, slot);
        let st = self.csx_stats.entry(key.clone()).or_default();
        let score = f64::from(st.kills - st.deaths) + f64::from(st.damage) * 0.0001;
        let payload = format!(
            "{{\"name\":\"{}\",\"k\":{},\"d\":{},\"hs\":{},\"dmg\":{}}}",
            st.name.replace('"', "'"),
            st.kills,
            st.deaths,
            st.headshots,
            st.damage
        );
        let mut svc = self.services.lock();
        svc.leaderboards.upsert("csx", key, score, payload);
    }

    /// Updates `csx` damage counters and upserts into shared `LeaderboardStore` (`"csx"`).
    pub fn record_csx_damage(
        &mut self,
        eng: &EngineApi<'_>,
        attacker_slot: Option<u8>,
        damage: i32,
        hitplace: i32,
    ) {
        let Some(att) = attacker_slot else {
            return;
        };
        let key = self.csx_key_for_slot(eng, att);
        let (score, payload) = {
            let st = self.csx_stats.entry(key.clone()).or_default();
            st.hits = st.hits.saturating_add(1);
            st.damage = st.damage.saturating_add(damage.max(0));
            if let Ok(hb) = usize::try_from(hitplace)
                && hb < st.bodyhits.len()
            {
                st.bodyhits[hb] = st.bodyhits[hb].saturating_add(1);
            }
            let score = f64::from(st.kills - st.deaths) + f64::from(st.damage) * 0.0001;
            let payload = format!(
                "{{\"name\":\"{}\",\"k\":{},\"d\":{},\"hs\":{},\"dmg\":{}}}",
                st.name.replace('"', "'"),
                st.kills,
                st.deaths,
                st.headshots,
                st.damage
            );
            (score, payload)
        };
        let mut svc = self.services.lock();
        svc.leaderboards.upsert("csx", key, score, payload);
    }

    /// Updates `csx` kill/death counters and upserts both players into shared `LeaderboardStore` (`"csx"`).
    pub fn record_csx_death(
        &mut self,
        eng: &EngineApi<'_>,
        killer_slot: Option<u8>,
        victim_slot: u8,
        hitplace: i32,
        team_kill: bool,
    ) {
        if let Some(k) = killer_slot {
            let key = self.csx_key_for_slot(eng, k);
            let (score, payload) = {
                let st = self.csx_stats.entry(key.clone()).or_default();
                if team_kill {
                    st.teamkills = st.teamkills.saturating_add(1);
                } else {
                    st.kills = st.kills.saturating_add(1);
                    if hitplace == 1 {
                        st.headshots = st.headshots.saturating_add(1);
                    }
                }
                let score = f64::from(st.kills - st.deaths) + f64::from(st.damage) * 0.0001;
                let payload = format!(
                    "{{\"name\":\"{}\",\"k\":{},\"d\":{},\"hs\":{},\"dmg\":{}}}",
                    st.name.replace('"', "'"),
                    st.kills,
                    st.deaths,
                    st.headshots,
                    st.damage
                );
                (score, payload)
            };
            let mut svc = self.services.lock();
            svc.leaderboards.upsert("csx", key, score, payload);
        }

        let vkey = self.csx_key_for_slot(eng, victim_slot);
        let (vscore, vpayload) = {
            let st = self.csx_stats.entry(vkey.clone()).or_default();
            st.deaths = st.deaths.saturating_add(1);
            let score = f64::from(st.kills - st.deaths) + f64::from(st.damage) * 0.0001;
            let payload = format!(
                "{{\"name\":\"{}\",\"k\":{},\"d\":{},\"hs\":{},\"dmg\":{}}}",
                st.name.replace('"', "'"),
                st.kills,
                st.deaths,
                st.headshots,
                st.damage
            );
            (score, payload)
        };
        let mut svc = self.services.lock();
        svc.leaderboards.upsert("csx", vkey, vscore, vpayload);
    }
}

/// Native call context connecting one running [`PawnVm`] to [`AmxxHostState`], [`EngineApi`],
/// [`AmxxCsHooks`], and sibling plugins for synchronous cross-plugin natives/forwards.
pub struct AmxxNativeDispatch<'a, 'e> {
    pub plugin_idx: usize,
    pub state: &'a mut AmxxHostState,
    pub eng: &'a mut EngineApi<'e>,
    pub hooks: &'a mut dyn AmxxCsHooks,
    pub peers: &'a mut [AmxxPlugin],
}

impl NativeDispatch for AmxxNativeDispatch<'_, '_> {
    fn call_native(
        &mut self,
        vm: &mut PawnVm,
        native_idx: usize,
        native_name: &str,
        params_addr: i32,
    ) -> Result<i32, AmxError> {
        let Some(native) = crate::table::find(native_name) else {
            let resolved = {
                let svc = self.state.services.lock();
                svc.rpc.resolve_fn(native_name).cloned()
            };
            if let Some(entry) = resolved {
                return self.invoke_dynamic_native(vm, params_addr, entry);
            }
            return self.filtered_native(vm, native_idx, native_name);
        };
        self.state.containers.caller = self.plugin_idx;
        match native {
            Native::Host(f) => f(self, vm, params_addr),
            Native::State(f) => f(self.state, vm, params_addr),
            Native::Peers(f) => f(self.state, self.peers, vm, params_addr),
        }
    }
}

impl AmxxNativeDispatch<'_, '_> {
    pub(crate) fn valid_slot(&self, player_id: i32) -> Option<u8> {
        if player_id >= 1 && player_id <= i32::from(self.eng.max_clients()) {
            Some((player_id - 1) as u8)
        } else {
            None
        }
    }

    pub(crate) fn connected_slot(&self, player_id: i32) -> Option<u8> {
        let slot = self.valid_slot(player_id)?;
        if self.eng.is_client_active(slot) || self.state.connected_slots[usize::from(slot)] {
            Some(slot)
        } else {
            None
        }
    }

    pub(crate) fn slot_edict(&self, player_id: i32) -> Option<EdictId> {
        self.valid_slot(player_id).map(|s| self.eng.client_edict(s))
    }

    pub(crate) fn resolve_edict(&self, index: i32) -> Option<EdictId> {
        if index < 0 || index > i32::from(u16::MAX) {
            return None;
        }
        let idx = index as u16;
        if idx == 0 {
            return Some(self.eng.world());
        }
        if idx <= u16::from(self.eng.max_clients()) {
            return Some(self.eng.client_edict((idx - 1) as u8));
        }
        self.eng.entity_ids().into_iter().find(|id| id.index == idx)
    }

    fn native_register_plugin(
        &mut self,
        vm: &mut PawnVm,
        params_addr: i32,
    ) -> Result<i32, AmxError> {
        let title = vm.param_string(params_addr, 1)?;
        let version = vm.param_string(params_addr, 2)?;
        let author = vm.param_string(params_addr, 3)?;
        let more = |i| match vm.param_count(params_addr)? {
            n if n >= i => vm.param_string(params_addr, i),
            _ => Ok(String::new()),
        };
        let (url, description) = (more(4)?, more(5)?);
        if let Some(meta) = self.state.plugin_metas.get_mut(self.plugin_idx) {
            meta.title = title;
            meta.version = version;
            meta.author = author;
            meta.url = url;
            meta.description = description;
        }
        Ok(self.plugin_idx as i32)
    }

    fn native_register_message(
        &mut self,
        vm: &mut PawnVm,
        params_addr: i32,
    ) -> Result<i32, AmxError> {
        let msg_id = vm.param(params_addr, 1)?;
        let callback = vm.param_string(params_addr, 2)?;
        if vm.find_public(&callback).is_none() {
            let text = format!("Could not find function \"{callback}\"");
            return Err(AmxError::Native(text));
        }
        let shown =
            u8::try_from(msg_id).is_ok_and(|n| crate::messages::ENGINE_MESSAGES.contains(&n));
        if msg_id < i32::from(cs_proto48::usermsg::USERMSG_BASE_ID) && !shown {
            warn!(msg_id, callback = %callback, "register_message: hooks never see this message");
        }
        if self.state.next_msg_handle <= 0 {
            self.state.next_msg_handle = 1;
        }
        let handle = self.state.next_msg_handle;
        self.state.next_msg_handle = self.state.next_msg_handle.wrapping_add(1).max(1);
        self.state.messages.push(RegisteredMessage {
            handle,
            plugin_idx: self.plugin_idx,
            msg_id,
            callback,
        });
        Ok(handle)
    }

    fn native_get_user_msgid(
        &mut self,
        vm: &mut PawnVm,
        params_addr: i32,
    ) -> Result<i32, AmxError> {
        let name = vm.param_string(params_addr, 1)?;
        if let Some(id) = self.eng.usermsg_registry().id_for_name(&name) {
            return Ok(i32::from(id));
        }
        let reg = cs_proto48::usermsg::UserMsgRegistry::cs16_default();
        Ok(reg.id_for_name(&name).map_or(0, i32::from))
    }

    // --- lang.inc ---
    // --- csx.inc ---
    fn native_get_stats(&mut self, vm: &mut PawnVm, params_addr: i32) -> Result<i32, AmxError> {
        let argc = vm.param_count(params_addr)?;
        let index = vm.param(params_addr, 1)?;
        let stats_addr = vm.param(params_addr, 2)?;
        let bodyhits_addr = vm.param(params_addr, 3)?;
        let Ok(idx0) = usize::try_from(index) else {
            return Ok(0);
        };
        let (entry_opt, total) = {
            let svc = self.state.services.lock();
            (
                svc.leaderboards.get_by_rank("csx", idx0 + 1),
                svc.leaderboards.count("csx"),
            )
        };
        let Some(entry) = entry_opt else {
            return Ok(0);
        };
        let csx = self
            .state
            .csx_stats
            .get(&entry.key)
            .cloned()
            .unwrap_or_else(|| CsxPlayerStats {
                kills: entry.score.round() as i32,
                name: entry.key.clone(),
                authid: entry.key.clone(),
                ..Default::default()
            });
        write_csx_arrays(vm, stats_addr, bodyhits_addr, &csx)?;
        if argc >= 5 {
            let name_addr = vm.param(params_addr, 4)?;
            let name_len = vm.param(params_addr, 5)?.max(0) as usize;
            if name_len > 0 {
                vm.set_amx_string(name_addr, &csx.name, name_len)?;
            }
        }
        if argc >= 7 {
            let auth_addr = vm.param(params_addr, 6)?;
            let auth_len = vm.param(params_addr, 7)?.max(0) as usize;
            if auth_len > 0 {
                vm.set_amx_string(auth_addr, &csx.authid, auth_len)?;
            }
        }
        let next = idx0 + 1;
        Ok(if next < total { next as i32 } else { 0 })
    }

    fn native_get_user_stats(
        &mut self,
        vm: &mut PawnVm,
        params_addr: i32,
    ) -> Result<i32, AmxError> {
        let id = vm.param(params_addr, 1)?;
        let stats_addr = vm.param(params_addr, 2)?;
        let bodyhits_addr = vm.param(params_addr, 3)?;
        let Some(slot) = self.valid_slot(id) else {
            return Ok(0);
        };
        let key = self.state.csx_key_for_slot(self.eng, slot);
        let rank_opt = {
            let svc = self.state.services.lock();
            svc.leaderboards.rank("csx", &key)
        };
        let Some((entry, _)) = rank_opt else {
            return Ok(0);
        };
        let csx = self.state.csx_stats.get(&key).cloned().unwrap_or_default();
        write_csx_arrays(vm, stats_addr, bodyhits_addr, &csx)?;
        Ok(entry.rank as i32)
    }

    /// `get_stats2(index, stats[4], authid[], authidlen)`: the next index, 0 at the end.
    pub(crate) fn get_objectives(&mut self, vm: &mut PawnVm, p: i32) -> Result<i32, AmxError> {
        let Ok(index) = usize::try_from(vm.param(p, 1)?) else {
            return Ok(0);
        };
        let (entry, total) = {
            let svc = self.state.services.lock();
            let boards = &svc.leaderboards;
            (boards.get_by_rank("csx", index + 1), boards.count("csx"))
        };
        let Some(entry) = entry else {
            return Ok(0);
        };
        let stats = self.state.csx_stats.get(&entry.key);
        let done = stats.map_or([0; 4], |s| s.objectives);
        crate::containers::write_cells(vm, vm.param(p, 2)?, &done)?;
        if vm.param_or(p, 4, 0)? > 0 {
            let id = stats.map_or(&entry.key, |s| &s.authid);
            crate::players::put(vm, p, 3, id.as_bytes())?;
        }
        let next = index + 1;
        Ok(if next < total { next as i32 } else { 0 })
    }

    /// `get_user_stats2(index, stats[4])`: the rank, 0 without one.
    pub(crate) fn get_user_objectives(&mut self, vm: &mut PawnVm, p: i32) -> Result<i32, AmxError> {
        let slot = self.player(vm, p, 1)?;
        let key = self.state.csx_key_for_slot(self.eng, slot);
        let rank = self.state.services.lock().leaderboards.rank("csx", &key);
        let Some((entry, _)) = rank else {
            return Ok(0);
        };
        let done = self
            .state
            .csx_stats
            .get(&key)
            .map_or([0; 4], |s| s.objectives);
        crate::containers::write_cells(vm, vm.param(p, 2)?, &done)?;
        Ok(entry.rank as i32)
    }

    // --- nvault.inc ---
    // --- reapi subset ---
    fn native_rg_give_item(&mut self, vm: &mut PawnVm, params_addr: i32) -> Result<i32, AmxError> {
        let argc = vm.param_count(params_addr)?;
        let id = vm.param(params_addr, 1)?;
        let item = vm.param_string(params_addr, 2)?;
        let give_type = if argc >= 3 {
            vm.param(params_addr, 3)?
        } else {
            GT_APPEND
        };
        let Some(slot) = self.valid_slot(id) else {
            return Ok(0);
        };
        if give_type == GT_REPLACE || give_type == GT_DROP_AND_REPLACE {
            self.hooks.remove_all_items(slot, self.eng, false);
        }
        Ok(i32::from(self.hooks.give_item(slot, self.eng, &item)))
    }

    fn native_rg_add_account(
        &mut self,
        vm: &mut PawnVm,
        params_addr: i32,
    ) -> Result<i32, AmxError> {
        let argc = vm.param_count(params_addr)?;
        let id = vm.param(params_addr, 1)?;
        let amount = vm.param(params_addr, 2)?;
        let mode = if argc >= 3 {
            vm.param(params_addr, 3)?
        } else {
            AS_ADD
        };
        let track = if argc >= 4 {
            vm.param(params_addr, 4)? != 0
        } else {
            true
        };
        let Some(slot) = self.valid_slot(id) else {
            return Ok(0);
        };
        if mode == AS_SET {
            self.hooks.set_user_money(slot, self.eng, amount, track);
        } else {
            self.hooks.add_account(slot, self.eng, amount, track);
        }
        Ok(1)
    }

    // --- Dynamic Inter-Plugin Natives & Multi-Forwards ---
    fn invoke_dynamic_native(
        &mut self,
        vm: &mut PawnVm,
        params_addr: i32,
        entry: RpcExportEntry,
    ) -> Result<i32, AmxError> {
        let argc = vm.param_count(params_addr)?;
        let mut raw_params = Vec::with_capacity(argc);
        for i in 1..=argc {
            raw_params.push(vm.param(params_addr, i)?);
        }

        match entry.runtime {
            PluginRuntimeKind::Amxx => self.call_registered(vm, params_addr, &entry),
            PluginRuntimeKind::Host | PluginRuntimeKind::Wasm | PluginRuntimeKind::Python => {
                let mut rpc_args = Vec::with_capacity(argc * 2);
                for &raw in &raw_params {
                    rpc_args.push(RpcValue::Int(raw));
                }
                for &raw in &raw_params {
                    if raw >= 0
                        && raw % 4 == 0
                        && let Ok(s) = vm.get_amx_string(raw)
                        && !s.is_empty()
                        && is_plausible_amx_string(&s)
                    {
                        rpc_args.push(RpcValue::Str(s));
                    }
                }
                let host_res = {
                    let svc = self.state.services.lock();
                    svc.rpc.call_host_fn(&entry.fn_name, &rpc_args)
                };
                let res = host_res.or_else(|| {
                    self.state
                        .external_rpc
                        .clone()
                        .and_then(|ext| ext.call_external_rpc(&entry.fn_name, &rpc_args))
                });
                match res {
                    Some(RpcValue::Int(n)) => Ok(n),
                    Some(RpcValue::Float(f)) => Ok(f.to_bits() as i32),
                    Some(RpcValue::Str(s)) => {
                        if argc >= 2
                            && let Some(&out_addr) = raw_params.get(argc - 2)
                            && let Some(&cap) = raw_params.last()
                            && out_addr >= 0
                            && cap > 0
                        {
                            let written = vm.set_amx_string(out_addr, &s, cap as usize)?;
                            Ok(written as i32)
                        } else {
                            Ok(s.len() as i32)
                        }
                    }
                    Some(RpcValue::Bytes(b)) => Ok(b.len() as i32),
                    None => Ok(0),
                }
            }
        }
    }

    fn native_get_user_name(&mut self, vm: &mut PawnVm, params_addr: i32) -> Result<i32, AmxError> {
        let id = vm.param(params_addr, 1)?;
        let out_addr = vm.param(params_addr, 2)?;
        let max_len = vm.param(params_addr, 3)?.max(0) as usize;
        let name = if id == 0 {
            self.eng
                .cvar_str("hostname")
                .unwrap_or_else(|| "Counter-Strike 1.6".to_string())
        } else if let Some(slot) = self.valid_slot(id) {
            self.eng.client_key(slot, "name").unwrap_or("").to_string()
        } else {
            String::new()
        };
        let written = vm.set_amx_string(out_addr, &name, max_len)?;
        Ok(written as i32)
    }

    fn native_get_user_authid(
        &mut self,
        vm: &mut PawnVm,
        params_addr: i32,
    ) -> Result<i32, AmxError> {
        let id = vm.param(params_addr, 1)?;
        let out_addr = vm.param(params_addr, 2)?;
        let max_len = vm.param(params_addr, 3)?.max(0) as usize;
        let authid = if let Some(slot) = self.valid_slot(id) {
            // The id the server derived at connect; never a client-writable userinfo key.
            let id = self.eng.client_auth_id(slot);
            if self.eng.is_fake_client(slot) {
                "BOT".to_string()
            } else if id.is_empty() {
                "STEAM_ID_PENDING".to_string()
            } else {
                id.to_string()
            }
        } else {
            String::new()
        };
        let written = vm.set_amx_string(out_addr, &authid, max_len)?;
        Ok(written as i32)
    }

    fn native_get_user_ip(&mut self, vm: &mut PawnVm, params_addr: i32) -> Result<i32, AmxError> {
        let id = vm.param(params_addr, 1)?;
        let out_addr = vm.param(params_addr, 2)?;
        let max_len = vm.param(params_addr, 3)?.max(0) as usize;
        let argc = vm.param_count(params_addr)?;
        let without_port = if argc >= 4 {
            vm.param(params_addr, 4)? != 0
        } else {
            false
        };
        // The transport address the server sees, never the client-writable `ip` userinfo.
        let ip = if let Some(slot) = self.valid_slot(id) {
            if self.eng.is_fake_client(slot) {
                // A bot has no transport address; AMXX reports the local one.
                if without_port {
                    "127.0.0.1"
                } else {
                    "127.0.0.1:27005"
                }
                .to_string()
            } else if without_port {
                self.eng.client_ip(slot)
            } else {
                self.eng.client_ip_port(slot)
            }
        } else {
            String::new()
        };
        let written = vm.set_amx_string(out_addr, &ip, max_len)?;
        Ok(written as i32)
    }

    fn native_get_user_team(&mut self, vm: &mut PawnVm, params_addr: i32) -> Result<i32, AmxError> {
        let id = vm.param(params_addr, 1)?;
        let argc = vm.param_count(params_addr)?;
        let team = self
            .valid_slot(id)
            .map_or(0, |slot| self.hooks.get_user_team(slot));
        if argc >= 3 {
            let out_addr = vm.param(params_addr, 2)?;
            let max_len = vm.param(params_addr, 3)?.max(0) as usize;
            let name = match team {
                1 => "TERRORIST",
                2 => "CT",
                3 => "SPECTATOR",
                _ => "UNASSIGNED",
            };
            vm.set_amx_string(out_addr, name, max_len)?;
        }
        Ok(team)
    }

    pub(crate) fn native_get_user_weapon(
        &mut self,
        vm: &mut PawnVm,
        params_addr: i32,
    ) -> Result<i32, AmxError> {
        let id = vm.param(params_addr, 1)?;
        let argc = vm.param_count(params_addr)?;
        let (wid, clip, ammo) = self
            .valid_slot(id)
            .map_or((0, 0, 0), |slot| self.hooks.get_active_weapon(slot));
        if argc >= 2 {
            let clip_addr = vm.param(params_addr, 2)?;
            let _ = vm.write_cell(clip_addr, clip);
        }
        if argc >= 3 {
            let ammo_addr = vm.param(params_addr, 3)?;
            let _ = vm.write_cell(ammo_addr, ammo);
        }
        Ok(wid)
    }

    /// Runs the hooks of a function that a plugin calls by `ExecuteHamB`; each one sees the
    /// parameters as the hooks before it left them.
    pub(crate) fn register_ham_hook_inner(
        &mut self,
        vm: &PawnVm,
        func_id: i32,
        classname: String,
        callback: String,
        post: bool,
    ) -> Result<i32, AmxError> {
        if !(0..HAM_LAST_ENTRY).contains(&func_id) {
            let text = format!("Function out of bounds.  Got: {func_id}  Max: {HAM_LAST_ENTRY}");
            return Err(AmxError::Native(text));
        }
        if vm.find_public(&callback).is_none() {
            return Err(AmxError::Native(format!("Function {callback} not found.")));
        }
        let function = HamFunction::try_from(func_id).ok();
        if !function.is_some_and(HamFunction::is_called) {
            warn!(
                plugin_idx = self.plugin_idx, func_id, classname = %classname, callback = %callback,
                "RegisterHam: this server never calls this function"
            );
        }
        if self.state.next_ham_handle <= 0 {
            self.state.next_ham_handle = 1;
        }
        let handle = self.state.next_ham_handle;
        self.state.next_ham_handle = self.state.next_ham_handle.wrapping_add(1).max(1);
        self.state.ham_hooks.push(RegisteredHam {
            handle,
            plugin_idx: self.plugin_idx,
            func_id,
            function,
            classname,
            callback,
            post,
            enabled: true,
        });
        Ok(handle)
    }

    fn native_register_ham(&mut self, vm: &mut PawnVm, params_addr: i32) -> Result<i32, AmxError> {
        let argc = vm.param_count(params_addr)?;
        let func_id = vm.param(params_addr, 1)?;
        let classname = vm.param_string(params_addr, 2)?;
        let callback = vm.param_string(params_addr, 3)?;
        let post = if argc >= 4 {
            vm.param(params_addr, 4)? != 0
        } else {
            false
        };
        self.register_ham_hook_inner(vm, func_id, classname, callback, post)
    }
}

fn write_csx_arrays(
    vm: &mut PawnVm,
    stats_addr: i32,
    bodyhits_addr: i32,
    csx: &CsxPlayerStats,
) -> Result<(), AmxError> {
    let vals = [
        csx.kills,
        csx.deaths,
        csx.headshots,
        csx.teamkills,
        csx.shots,
        csx.hits,
        csx.damage,
        csx.kills - csx.deaths,
    ];
    for (i, &v) in vals.iter().enumerate() {
        vm.write_cell(stats_addr + (i as i32) * 4, v)?;
    }
    for (i, &v) in csx.bodyhits.iter().enumerate() {
        vm.write_cell(bodyhits_addr + (i as i32) * 4, v)?;
    }
    Ok(())
}

fn is_plausible_amx_string(s: &str) -> bool {
    s.bytes()
        .all(|b| b >= 0x20 || matches!(b, b'\n' | b'\r' | b'\t' | 0x01 | 0x03 | 0x04))
}

pub(crate) fn parse_cvar_i32(s: &str) -> i32 {
    let t = s.trim();
    t.parse::<i32>()
        .or_else(|_| {
            t.parse::<f32>()
                .ok()
                .filter(|f| f.is_finite())
                .map(|f| f as i32)
                .ok_or(())
        })
        .unwrap_or(0)
}

pub(crate) fn parse_cvar_f32(s: &str) -> f32 {
    s.trim()
        .parse::<f32>()
        .ok()
        .filter(|f| f.is_finite())
        .unwrap_or(0.0)
}

pub(crate) fn format_amxx_float(v: f32) -> String {
    if v.fract() == 0.0 {
        format!("{v:.1}")
    } else {
        format!("{v}")
    }
}

pub(crate) fn read_amx_vec3(vm: &PawnVm, addr: i32) -> Result<Vec3, AmxError> {
    let x = f32::from_bits(vm.read_cell(addr)? as u32);
    let y = f32::from_bits(vm.read_cell(addr + 4)? as u32);
    let z = f32::from_bits(vm.read_cell(addr + 8)? as u32);
    Ok(Vec3::new(x, y, z))
}

pub(crate) fn write_amx_vec3(vm: &mut PawnVm, addr: i32, v: Vec3) -> Result<(), AmxError> {
    vm.write_cell(addr, v.x.to_bits() as i32)?;
    vm.write_cell(addr + 4, v.y.to_bits() as i32)?;
    vm.write_cell(addr + 8, v.z.to_bits() as i32)?;
    Ok(())
}

/// Runs a registered native for a caller that has no engine at hand (a `.wasm` plugin inside its
/// own call): only natives on the plugin host's own state work.
pub(crate) struct PureRpcDispatch<'a> {
    pub plugin_idx: usize,
    pub state: &'a mut AmxxHostState,
    pub peers: &'a mut [AmxxPlugin],
}

impl NativeDispatch for PureRpcDispatch<'_> {
    fn call_native(
        &mut self,
        vm: &mut PawnVm,
        _native_idx: usize,
        name: &str,
        params_addr: i32,
    ) -> Result<i32, AmxError> {
        self.state.containers.caller = self.plugin_idx;
        match crate::table::find(name) {
            Some(Native::State(f)) => f(self.state, vm, params_addr),
            Some(Native::Peers(f)) => f(self.state, self.peers, vm, params_addr),
            Some(Native::Host(_)) => Err(AmxError::Native(format!(
                "{name} needs the game, which a call from another plugin host does not have"
            ))),
            None => {
                let entry = self.state.services.lock().rpc.resolve_fn(name).cloned();
                match entry {
                    Some(e) if e.runtime == PluginRuntimeKind::Amxx => call_registered_pure(
                        self.state,
                        self.peers,
                        self.plugin_idx,
                        vm,
                        params_addr,
                        &e,
                    ),
                    _ => Err(AmxError::InvalidNative(name.to_string())),
                }
            }
        }
    }
}
